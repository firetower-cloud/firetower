//! What this deployment asks of somebody signing in, and who decided it.
//!
//! Two layers, in a fixed order, and the order is the whole design:
//!
//! 1. **The operator's allowlist**, from `FIRETOWER_AUTH_METHODS`, read before
//!    the database is open and carried on [`crate::auth::Policy`] beside the
//!    rest of what the environment fixes. What whoever runs the container
//!    permits.
//! 2. **The administrator's choice**, in the `auth_policy` row. What the
//!    organisation requires of its people, changed in the interface with no
//!    restart.
//!
//! The effective policy is the **intersection**, computed by [`effective`] on
//! every evaluation and never written back into the row. A floor folded into
//! storage would survive a restart that removed it from the environment, which
//! is the failure this ordering exists to prevent — so removing the allowlist
//! removes it from behaviour, immediately and everywhere.
//!
//! ## What this does not decide
//!
//! **A trusted proxy is not a way in, and deliberately so.** A request
//! identified by `FIRETOWER_TRUSTED_PROXY_HEADER` opens no session, walks no
//! sequence and is never asked for a password — identity came from something
//! in front, which is the whole point of the mode. So nothing here can permit
//! or forbid it, and `FIRETOWER_AUTH_METHODS` narrows the password door only.
//! `/bootstrap` reports `proxy` beside the ways for exactly that reason: it is
//! a second answer to "how do I get in", not one of these.
//!
//! The same is true of `FIRETOWER_AUTH=none`, which names nobody.
//!
//! ## Why it is swappable at all
//!
//! It was not. Everything about authentication was read from the environment
//! once at start-up, so a way in configured in the database would have been
//! invisible to the door. [`SignIn`] follows the in-house precedent of
//! [`crate::providers::Connections`] instead: the stored half is read once and
//! then **replaced whole** rather than mutated, so a reader holding the old
//! `Arc` is never looking at a half-written policy, and the write path is the
//! only thing that refreshes it.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use utoipa::ToSchema;

/// Which ways in the operator permits. Optional; naming none permits all.
///
/// `FIRETOWER_AUTH_METHODS=password+code,google` is what a hosted deployment
/// sets. The administrator chooses within it and cannot step outside it.
pub const METHODS_ENV: &str = "FIRETOWER_AUTH_METHODS";

/// One way in, from first step to last.
///
/// **A way is a sequence, not a method, and that distinction is the feature.**
/// [`Way::PasswordCode`] is a single way meaning *a password, then a code
/// emailed to the address on the account*. It is not "password or code". A set
/// of interchangeable methods cannot say the difference, so there is no type
/// here that can hold `password` and `code` as peers and no name on the wire
/// that splits in two. The whole sequence travels as one token, in storage, in
/// `/bootstrap` and in the interface.
///
/// What a way is made of is [`Way::steps`], which is ordered. Nothing asks
/// "is a password permitted" — that question has no answer worth having. It
/// asks which ways are permitted, and each answer carries its own order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
pub enum Way {
    /// A username and a password, and nothing else. What every installation
    /// has today, and what an operator can forbid.
    #[serde(rename = "password")]
    Password,
    /// A password, **then** an emailed code. One way in with two steps.
    #[serde(rename = "password+code")]
    PasswordCode,
    /// Google, which proves the address as a side effect of working.
    ///
    /// **Wired, and it was not.** What stood here said *modelled and not
    /// wired — there is no OIDC exchange, no `id_token` handling and no
    /// registered-client table anywhere in this build*. All three are here
    /// now: `crate::oauth::google` is the exchange and the `id_token`, and
    /// the client is the operator's two environment variables rather than a
    /// table — see [`google_client_registered`] for why it is deliberately
    /// not a table.
    ///
    /// **It is still off on every installation that does not configure
    /// it**, by the same two gates as before and not by this arm:
    /// [`Reachable::google`] is false with no client registered, so
    /// [`Way::completable`] is false, so `/bootstrap` never names it.
    #[serde(rename = "google")]
    Google,
    /// An emailed code, **then** a password the person chooses. The first
    /// sign-in of an account that has never had one.
    ///
    /// **The only way in this product whose first step is a code**, and the
    /// exception is argued where the rule is written — see [`Step::Code`].
    /// In one line: an account that has never had a password has no weaker
    /// credential for a code to stand in front of, so there is nothing for
    /// the code to be a downgrade from.
    ///
    /// It is what closes the bootstrap paradox `crate::invitations` names. A
    /// brand-new person could not sign in, so could not be sent a code, so
    /// could not prove their address — and the answer was a password the
    /// server minted and an administrator read out. This is the way in that
    /// an account with no password can walk, so there is no longer a
    /// credential passing through a third person.
    ///
    /// **Who may walk it is a fact in the database, not a check here.**
    /// `users.has_had_a_password` is `true` for every account that has ever
    /// had one, set by a trigger on any write of `password_hash` and refused
    /// back to `false`, so an administrator resetting or clearing a password
    /// cannot reopen this. `20261217120000_a_password_once_set_is_never_unset.sql`
    /// is where that is enforced.
    #[serde(rename = "code+password")]
    CodeThenPassword,
    /// An emailed code, and nothing else. Repeatable, and it ends in a
    /// session.
    ///
    /// **The second way whose first step is a code, and it is not the
    /// exception [`Way::CodeThenPassword`] is.** That one is argued on
    /// [`Step::Code`] as *an account that has never had a password has no
    /// weaker credential for a code to stand in front of*, and it ends by
    /// giving the account the password it was missing. This one ends in a
    /// session and may be walked again tomorrow, so on an account that holds
    /// a password it genuinely **is** the downgrade that rule forbids:
    /// whoever reads the mailbox is in, password or no password.
    ///
    /// **So the rule is not bent — the deployment is.** A Firetower where
    /// this stands is one where a password is not a credential anybody has,
    /// because nothing here ever issues one. That is Firetower Cloud, and it
    /// is the whole of the argument:
    ///
    /// | | |
    /// |---|---|
    /// | it is **off unless somebody asks for it** | [`on_by_default`] answers `false`, so a self-hosted installation that configures nothing never stands it — see the argument there |
    /// | it is **never the only way in by accident** | an operator permits it in `FIRETOWER_AUTH_METHODS` beside whatever else they want standing |
    /// | it **says what it costs** | an administrator permitting it next to `password` is told, by `copy::a_code_is_a_whole_way_in` |
    ///
    /// The third is the one worth reading twice. An administrator who
    /// permits this beside `password` has made every account on their
    /// installation reachable by its mailbox, and the pane says so in those
    /// words rather than leaving it to be worked out.
    ///
    /// **It is not [`Way::CodeThenPassword`] with the last step deleted**,
    /// although that is nearly what the handlers are. The difference is who
    /// may walk it: that way is for an account that has never had a
    /// password and this one is for everybody, which is
    /// [`Way::only_without_a_password`] and is read off the steps rather
    /// than off the name.
    #[serde(rename = "code")]
    Code,
}

/// What a person is asked for, at one step of a [`Way`].
///
/// Separate from `Way` because a step is not a way. `Code` is the one that
/// makes the distinction load-bearing: it is the second step of
/// [`Way::PasswordCode`] and it is not a way in at all, so a type that held
/// both meanings would be the set-of-methods model again under a new name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// A username and a password, kept here. Needs nothing to exist first.
    Password,
    /// Eight digits, emailed to the address on the account.
    ///
    /// **The rule this used to state, and the one case that breaks it.**
    /// What was written here was: *never the first step of anything. No link
    /// and no code ever signs anybody in on its own — signing in is a
    /// password and then a code, or Google — so there is no `Way` whose
    /// first step is this one.*
    ///
    /// [`Way::CodeThenPassword`] makes that false, and it is said here
    /// rather than quietly deleted, because this repository has produced
    /// around fifteen assertions that could not fail by letting a comment
    /// and the code drift until nobody could tell which was the decision.
    ///
    /// **What changed.** A code may come first on an account that has
    /// **never had a password**, and on no other.
    ///
    /// **Why that one case is not the rule failing.** The rule is not about
    /// codes, it is about *downgrades*: a code that signs somebody in on its
    /// own turns mailbox access into account access, which is strictly
    /// weaker than the password it skipped. An account that has never had a
    /// password has nothing to skip. There is no weaker credential being
    /// stood in front of, and the way does not end in a session — it ends in
    /// the person choosing the password that was missing, which is the
    /// account becoming *stronger* than it was.
    ///
    /// **What stops it applying anywhere else**, which is the half that has
    /// to be structural rather than remembered:
    ///
    /// | | |
    /// |---|---|
    /// | the `Way` | [`Way::only_without_a_password`] is read off the steps, so a way whose first step is a code can never be offered to an account with one |
    /// | the account | `users.has_had_a_password` is `true` from the moment any `password_hash` is written, by a database trigger, and the same trigger refuses it back to `false` |
    /// | the statement | `accounts::set_first_password` carries `WHERE NOT has_had_a_password`, so the race resolves in the database |
    /// | the upgrade | the column is `not null default true`, so every account that already exists reads as *has had one* with no backfill to forget |
    ///
    /// An administrator clearing or resetting a password does not reopen
    /// this, and that is the difference between *has no password now* and
    /// *has never had one* — the first is a state somebody can put an
    /// account back into, and the second is not.
    Code,
    Google,
    /// A password this account does not have yet, chosen by the person it
    /// belongs to.
    ///
    /// **Not [`Step::Password`], and the difference is not pedantry.** That
    /// one is a username and a password *checked* against what is kept here,
    /// and it is a credential standing in front of a session. This one takes
    /// no username — the person has already been named by the code that
    /// reached their mailbox — and checks nothing, because there is nothing
    /// yet to check. Writing them as one step would make
    /// [`Way::starts_with_password`] and the door's whole password path
    /// reason about a step that cannot answer them.
    SetPassword,
}

impl Step {
    /// What has to exist before this step can be completed.
    ///
    /// `None` for a password, which is kept here and asks nothing of the
    /// outside world. The other two are the whole of why [`Way::completable`]
    /// exists: a code needs something to send it with, and Google needs an
    /// application registered with Google.
    pub const fn needs(self) -> Option<&'static str> {
        match self {
            Step::Password | Step::SetPassword => None,
            Step::Code => Some("a way to send mail"),
            Step::Google => Some("a registered Google client"),
        }
    }

    /// Whether what this step needs is here.
    fn reached(self, there: &Reachable) -> bool {
        match self {
            Step::Password | Step::SetPassword => true,
            Step::Code => there.mail,
            Step::Google => there.google,
        }
    }
}

/// What this deployment has, for deciding which ways in can be completed.
///
/// **One struct and one rule, rather than a check per way.** The emailed code
/// is gated on a mail path and Google will be gated on a registered client,
/// and both are the same question — *can somebody actually finish this?* —
/// asked of a different step. Written separately they would be ad-hoc checks
/// in separate tickets, which is how a list of ways ends up honest about one
/// and lying about another.
#[derive(Debug, Clone, Copy, Default)]
pub struct Reachable {
    /// Whether mail can be relied on: configured **and** proven by a test
    /// send that got through. A relay that looks right and delivers nothing
    /// is a locked door on a deployment whose sequence needs a code.
    pub mail: bool,
    /// Whether there is a Google application registered for this
    /// installation — a client id and secret in the environment. See
    /// [`google_client_registered`].
    pub google: bool,
}

impl Reachable {
    /// What this deployment can complete, right now.
    ///
    /// **The only place either question is answered**, so adding a provider
    /// is one arm here rather than a new check wherever ways in are listed.
    ///
    /// Each arm is its own function, and each has a test that drives the real
    /// thing rather than the field — a hardcoded arm is invisible to a test
    /// that supplies its own value.
    pub async fn of(state: &crate::AppState) -> Self {
        Self {
            mail: mail_is_available(state).await,
            google: google_client_registered(state).await,
        }
    }

    /// Everything is here. For tests, and for the day both arms are real.
    pub fn all() -> Self {
        Self {
            mail: true,
            google: true,
        }
    }

    /// A deployment that can send email and has registered no Google
    /// client — which is every self-hosted installation with a working
    /// relay.
    pub fn with_mail() -> Self {
        Self {
            mail: true,
            google: false,
        }
    }
}

/// Whether mail can be relied on: configured **and** proved by a test send.
///
/// [`crate::mail::available`]'s own doc comment named this caller before
/// either half existed — *"what a later ticket asks before offering a method
/// that needs mail, so the door never draws a control that cannot work"*.
///
/// **An error reads as unavailable, and is said out loud.** The question is
/// whether to offer somebody a code; offering one we cannot confirm we can
/// send is the harm, and a database this cannot read is a database
/// `/bootstrap` has worse problems with.
async fn mail_is_available(state: &crate::AppState) -> bool {
    match crate::mail::available(state.db.pool(), &state.vault, &state.mail).await {
        Ok(yes) => yes,
        Err(e) => {
            tracing::warn!("could not tell whether mail works, so assuming not: {e:#}");
            false
        }
    }
}

/// Whether there is a Google application registered for this installation.
///
/// **The operator's environment, and nothing in the database.** It was a
/// hardcoded `false` with its own note saying *the next ticket replaces the
/// body*; this is that ticket. What replaces it is
/// `FIRETOWER_GOOGLE_CLIENT_ID` and `FIRETOWER_GOOGLE_CLIENT_SECRET`, read
/// once at start-up into [`crate::AppState::google`] — the shape
/// `crate::billing::Billing` already has for `FIRETOWER_BILLING_URL`, and
/// for its reason: a credential an operator put in the container is not
/// something an administrator should be able to change from a pane.
///
/// **There is deliberately no registered-client *table*.** One was modelled
/// in the note this replaces, and it would be a second place for a hosted
/// deployment's identity to live — one an administrator could edit, and one
/// that would survive the variable leaving the container. The allowlist
/// makes the same argument one layer up and it is the same answer:
/// configuration that must not outlive the environment is read from the
/// environment.
///
/// A self-hosted installation sets neither variable, so this answers `false`
/// there, `Way::Google` is never completable, and the button is never drawn.
async fn google_client_registered(state: &crate::AppState) -> bool {
    state.google.is_some()
}

impl Way {
    /// Every way this build knows, in the order a door should offer them.
    ///
    /// Canonical rather than cosmetic: it is the order `/bootstrap` reports
    /// and the order the interface lists, so the answer never depends on how
    /// somebody happened to type an environment variable or on what order a
    /// `text[]` came back in.
    pub const EVERY: &'static [Way] = &[
        Way::Password,
        Way::PasswordCode,
        Way::CodeThenPassword,
        Way::Code,
        Way::Google,
    ];

    /// The one name for this way, everywhere.
    pub const fn name(self) -> &'static str {
        match self {
            Way::Password => "password",
            Way::PasswordCode => "password+code",
            Way::CodeThenPassword => "code+password",
            Way::Code => "code",
            Way::Google => "google",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        Way::EVERY.iter().copied().find(|w| w.name() == text)
    }

    /// What this way asks for, in order.
    pub const fn steps(self) -> &'static [Step] {
        match self {
            Way::Password => &[Step::Password],
            Way::PasswordCode => &[Step::Password, Step::Code],
            Way::CodeThenPassword => &[Step::Code, Step::SetPassword],
            Way::Code => &[Step::Code],
            Way::Google => &[Step::Google],
        }
    }

    /// Whether a password is the first thing this way asks for.
    ///
    /// Asked by the door, which checks one password for however many
    /// password-bearing ways are permitted. Deliberately not `contains
    /// Step::Password` spelt at the call site: that spelling invites
    /// `contains Step::Code` beside it, and the pair of them is the set model.
    pub fn starts_with_password(self) -> bool {
        self.steps().first() == Some(&Step::Password)
    }

    /// Whether this way asks for a password the person **already has**.
    ///
    /// The half of walkability that an account with no password fails: there
    /// is nothing it could type at a [`Step::Password`], so a way holding one
    /// is closed to it whatever else the way does.
    ///
    /// **[`Step::SetPassword`] is not this and is nearly its opposite.** That
    /// step is a password being *chosen*, and a way holding it exists
    /// precisely for an account that has none.
    ///
    /// **Not [`Way::starts_with_password`], which it agrees with across all
    /// five ways today.** That one asks what the door draws *first*, for a
    /// screen that collects one password for however many password-bearing
    /// ways are standing; this one asks whether the way can be walked at all
    /// without one. A way spelled `[Code, Password]` would answer no to that
    /// one and yes to this. The step is the fact and the opening is a
    /// correlation — which is the rewrite [`Way::only_without_a_password`]
    /// already carries the whole argument for, and the reason this is not
    /// spelled as that function with a different name.
    pub fn asks_for_a_password(self) -> bool {
        self.steps().contains(&Step::Password)
    }

    /// Whether this way may **only** be walked by an account that has never
    /// had a password.
    ///
    /// **Read off [`Step::SetPassword`], and it used to be read off the
    /// first step being a code.** That spelling was right for exactly as
    /// long as `code+password` was the only way that opened with one, and
    /// [`Way::Code`] makes it wrong: a bare code is walkable by anybody,
    /// and the old reading would have put it in this class and hidden it
    /// from every account on the deployment it was added for.
    ///
    /// The rewrite is said here rather than quietly applied, because this
    /// repository has produced around fifteen assertions that could not
    /// fail by letting a comment and the code drift.
    ///
    /// **Why the last step is the honest question.** What makes
    /// `code+password` unwalkable by an account with a password is not that
    /// it starts with a code — it is that it **ends by setting a first
    /// password**, and an account that has one has no first password to
    /// set. The step is the fact; the opening was a correlation. So a way
    /// is in this class exactly when it contains the step that only exists
    /// for an account with no password, which is a property a way added
    /// later answers correctly without being touched.
    ///
    /// **Not a check on a person.** It says which *ways* are in this class;
    /// which *accounts* may walk them is `users.has_had_a_password`, which
    /// is a database fact with a trigger behind it.
    /// `api::auth::first_signin` is where the two meet.
    pub fn only_without_a_password(self) -> bool {
        self.steps().contains(&Step::SetPassword)
    }

    /// Whether somebody with no account anywhere could walk this way in
    /// from an address alone.
    ///
    /// **What `FIRETOWER_BILLING_URL` needs to exist before it can offer to
    /// sell anybody anything.** A deployment that takes a stranger's address
    /// and has no way to finish has dead-ended them at the one step they
    /// cannot work around, and `billing::Billing::from_env` refuses to start
    /// into it. That check used to name [`Way::CodeThenPassword`], because
    /// it was the only way with this shape.
    ///
    /// Read off the first step rather than listed, so the next way that
    /// opens with a code answers correctly without this being touched —
    /// which is the mistake the named version made and this one is written
    /// to avoid.
    ///
    /// **Not [`Way::only_without_a_password`], which it used to be spelt
    /// as.** Those two were the same set until [`Way::Code`] and are now
    /// different questions: this one asks *can a stranger get in*, and that
    /// one asks *is this way closed to everybody who already has a
    /// password*. `code` answers yes to the first and no to the second,
    /// which is the whole of what it is.
    ///
    /// **Google is not in this set**, and the omission is deliberate rather
    /// than an oversight. It signs a stranger in and creates their account
    /// on the way, so it is a door for somebody with no account — but it
    /// does not take an *address*, which is what `POST /auth/signup` and the
    /// code steps after it are. A deployment standing `google` alone has no
    /// email signup to dead-end anybody in.
    pub fn a_stranger_can_walk(self) -> bool {
        self.steps().first() == Some(&Step::Code)
    }

    /// Whether finishing this way proves the person holds the address on
    /// their account.
    ///
    /// **This is what `require_proven_email` is a statement about.** A code
    /// that arrived in a mailbox and came back is a demonstration of control
    /// over that mailbox; Google asserting an address is the same thing with
    /// somebody else doing the asking. A password is not — it proves an
    /// account, and says nothing at all about the address written beside it.
    ///
    /// Expressed over the steps rather than per way, for [`Way::completable`]'s
    /// reason: a way added later is a step with an answer, not a third branch
    /// that has to agree with two others.
    pub fn proves_email(self) -> bool {
        self.steps()
            .iter()
            .any(|s| matches!(s, Step::Code | Step::Google))
    }

    /// Whether anything in this build can finish this way at all.
    ///
    /// **A different question from [`Way::completable`], and the difference
    /// is what this function exists for.** That one asks whether *this
    /// deployment* has what a way needs — a relay, a registered client — and
    /// its answer can change without a new binary, which is why it takes a
    /// [`Reachable`]. This one asks whether the code that finishes the way
    /// is here: the handlers on the server and the screens on the clients.
    /// Nothing an operator can configure moves it.
    ///
    /// **It is a ceiling on the other one**, so every caller that already
    /// asks *can somebody walk through this door* gets the answer for free:
    /// `/bootstrap` will not advertise a way nothing can finish,
    /// [`SignIn::password_way`] will not choose one, and the write path
    /// already refuses a policy where nothing can be finished.
    ///
    /// ## Why this is not just `Reachable::google`
    ///
    /// It was, and that was an accident waiting. `google_client_registered`
    /// answered a hardcoded `false`, and on the day it stopped, `google`
    /// would have become completable on any deployment with a registered
    /// client while there was still no OIDC exchange on the server and no
    /// Google screen in either client. That is the exact failure this build
    /// shipped once, with `password+code`: a way the policy permitted, the
    /// server insisted on, and no client could walk, which locked an owner
    /// out of his own Firetower. The two facts are separated here so that
    /// wiring the deployment's half cannot accidentally claim the build's.
    ///
    /// **Flip the arm in the same commit that adds the handler**, and the
    /// whole product follows. That has now happened for both of the arms
    /// that were false.
    ///
    /// ## Every arm is `true` today, and that is worth saying out loud
    ///
    /// `google` was the last `false`, and this release wires it. So this
    /// function currently answers `true` for every way and no test can
    /// distinguish it from a function that returns `true` — which is a guard
    /// with nothing behind it, and this repository's own defining defect.
    ///
    /// It is kept rather than deleted, and the reason is the direction of
    /// the next change rather than this one. A way is added to [`Way::EVERY`]
    /// before its handler exists — that is how both of the last two were
    /// built — and the arm here is where the half-built state is declared.
    /// Delete it and the next way is advertised by `/bootstrap` the moment
    /// somebody names it in an environment variable.
    ///
    /// **What holds it:** `a_way_added_before_its_handler_is_never_offered`
    /// below drives `completable` over a way whose arm is `false`, through
    /// a parameter rather than through this `match`, so the mechanism is
    /// exercised on a build where no real way is in that state.
    pub const fn implemented(self) -> bool {
        match self {
            // `POST /auth/login`, and the password form on both clients.
            Way::Password => true,
            // `POST /auth/challenge` and `POST /auth/challenge/answer`, and
            // the code step on both clients.
            Way::PasswordCode => true,
            // `POST /auth/first-signin`, its two follow-ons, and the
            // address, code and password steps on both clients.
            Way::CodeThenPassword => true,
            // `POST /auth/code` and `POST /auth/code/answer`, and the one
            // page both clients draw for them.
            Way::Code => true,
            // `POST /auth/google/start` and `GET /auth/google/callback`,
            // and the button on that same page.
            Way::Google => true,
        }
    }

    /// Every way this build can actually finish.
    pub fn every_implemented() -> Vec<Way> {
        Way::EVERY
            .iter()
            .copied()
            .filter(|w| w.implemented())
            .collect()
    }

    /// Whether somebody could actually finish this way in.
    ///
    /// **A way is advertised only if it can be completed**, and a way is
    /// completable only if this build implements it and every one of its
    /// steps is reachable. Expressing the second half over [`Step`] rather
    /// than over `Way` is what makes it general: `password+code` is gated on
    /// a mail path without this function ever naming mail.
    ///
    /// [`Way::implemented`] is in front of it so that a way with no code
    /// behind it can never be advertised, however well configured the
    /// deployment is. The two are different questions — see that function.
    pub fn completable(self, there: &Reachable) -> bool {
        completable_when(self.implemented(), self.steps(), there)
    }

    /// The first step of this way that cannot be completed, if any.
    ///
    /// For a refusal that has to say *what* is missing rather than that
    /// something is. The first rather than all of them because a way is
    /// walked in order, and the first thing somebody would hit is the thing
    /// to fix.
    pub fn blocked_by(self, there: &Reachable) -> Option<Step> {
        self.steps().iter().copied().find(|s| !s.reached(there))
    }
}

/// The rule behind [`Way::completable`], with both of its inputs supplied.
///
/// **Split out so the `implemented` half can be driven.** Every arm of
/// [`Way::implemented`] answers `true` in this build — see the note there —
/// so a test written over real ways cannot tell `completable` from one that
/// never consults it. This takes the answer as a parameter, so the state
/// every future way passes through on its way in (named, orderable,
/// storable, no handler yet) is exercised on a build that has no way in it.
///
/// Called by nothing else. It is not a second rule: `completable` is this
/// function with its first argument bound, which is `challenge::open_for`'s
/// shape and for the same reason — a test that passes its own value is
/// exercising the comparison production runs, not a branch written for it.
fn completable_when(implemented: bool, steps: &[Step], there: &Reachable) -> bool {
    implemented && steps.iter().all(|s| s.reached(there))
}

/// Put ways into [`Way::EVERY`]'s order, with no repeats.
pub fn canonical(ways: impl IntoIterator<Item = Way>) -> Vec<Way> {
    let asked: Vec<Way> = ways.into_iter().collect();
    Way::EVERY
        .iter()
        .copied()
        .filter(|w| asked.contains(w))
        .collect()
}

/// Read the operator's allowlist out of the environment.
///
/// Called by [`crate::auth::from_env`], which is the one place this
/// deployment's authentication environment is read — so the two settings that
/// interact with each other are refused together, before the process has done
/// anything.
pub(super) fn allowed_from_env(list: Option<String>) -> Result<Option<Arc<[Way]>>> {
    let Some(list) = list.filter(|l| !l.trim().is_empty()) else {
        return Ok(None);
    };

    let ways = list
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|name| {
            Way::parse(name).with_context(|| {
                format!(
                    "{METHODS_ENV}: `{name}` is not a way in. The ways are {}. \
                     `password+code` is one entry — a password and then an emailed \
                     code — rather than two, and it is not `code`, which is an \
                     emailed code and nothing else.",
                    names(Way::EVERY)
                )
            })
        })
        .collect::<Result<Vec<Way>>>()?;

    // Fail closed, the way a header trusted from nowhere already does. A
    // variable that parsed to nothing is a deployment that thinks it has
    // restricted sign-in and has instead described a door nobody can open.
    if ways.is_empty() {
        bail!("{METHODS_ENV} is set and names no way in. Unset it to permit all of them.");
    }

    // **An allowlist of ways this build has no code for is the same locked
    // door, one step further on.** It parses, it is spelt right, and the
    // deployment comes up serving a `/bootstrap` nobody can act on.
    //
    // Refused here rather than warned about at boot, which is the line
    // `SignIn::locked_out` takes one layer down. The two conditions look
    // alike and are not: a relay that is not configured yet can start working
    // without a new binary, so refusing to start over it would be a container
    // nobody can get into to fix. A way with no handler and no screen cannot
    // come right while this process is running, so there is nothing to wait
    // for — and the person who set the variable is the person reading this.
    //
    // **Only when nothing in the list works.** `password,google` has a door
    // in it, and refusing to boot over the second entry would shut a
    // deployment that is fine.
    let ceiling = canonical(ways);
    if !ceiling.iter().any(|w| w.implemented()) {
        bail!("{}", super::copy::nothing_this_build_can_finish(&ceiling));
    }

    // **An allowlist of nothing but the first sign-in is the same locked
    // door wearing the one way in that works.** `code+password` is
    // implemented, so the check above is satisfied and the deployment comes
    // up — and every account that has ever had a password is shut out of it,
    // which on any installation that has been running is everybody.
    //
    // Refused here rather than warned about, on `nothing_this_build_can
    // _finish`'s line and not `locked_out`'s: a relay that is not configured
    // yet can start working without a new binary, and this cannot. No
    // account that is locked out by this will ever stop being locked out by
    // it, because the thing that locks them out is a password they already
    // have.
    //
    // **Only when it is the whole list.** `password,code+password` has a
    // door in it for everybody.
    if ceiling
        .iter()
        .filter(|w| w.implemented())
        .all(|w| w.only_without_a_password())
    {
        bail!("{}", super::copy::nothing_an_existing_account_can_walk());
    }
    for way in ceiling.iter().copied().filter(|w| !w.implemented()) {
        tracing::warn!("{}", super::copy::not_wired_here(way));
    }

    Ok(Some(Arc::from(ceiling)))
}

/// The `auth_policy` row, as the administrator last wrote it.
///
/// Held behind one `Arc` and replaced whole — see [`SignIn`].
///
/// **An opinion per way, not one exclusive set.** A way in neither list has no
/// opinion recorded, and the default decides. That third state is what lets a
/// write name one way without disturbing another, which makes a whole-set
/// write unrepresentable rather than merely discouraged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stored {
    /// Ways the administrator has permitted.
    pub permitted: Arc<[Way]>,
    /// Ways the administrator has forbidden.
    ///
    /// Kept apart from `permitted` rather than inferred from its absence,
    /// because *absent* has to keep meaning **no opinion**: a deployment whose
    /// administrator has said nothing is signed into by whatever the operator
    /// permits, and that default must never be written down here.
    pub forbidden: Arc<[Way]>,
    /// Whether every way in has to prove the address on the account.
    ///
    /// Read by [`standing`]'s caller at the write path rather than by the
    /// door — see [`SignIn::would_not_prove`] for why it is a constraint on
    /// the policy and not a gate on a person.
    pub require_proven_email: bool,
    pub google_domains: Arc<[String]>,
    /// In hours. `None` is the built-in lifetime.
    ///
    /// **Stored and not yet read.** Honouring it needs the sliding expiry in
    /// `accounts::session_holder` decided as well as the lifetime at
    /// `open_session`, and a setting honoured in one of those two and not the
    /// other is worse than one that is not offered: shortening it would give a
    /// short session that slid back out to thirty days on its first request.
    /// The column is here because the row is being created once; nothing
    /// draws a control for it.
    pub session_hours: Option<i32>,
    pub updated_by: Option<String>,
    pub updated_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl Stored {
    /// What this row becomes once a change is applied.
    ///
    /// **The one place a change is turned into a row**, used both to preview
    /// it for the handler's refusals and to write it — so what is validated
    /// and what is stored cannot drift apart.
    pub fn with(&self, change: &Change) -> Stored {
        let keep = |held: &[Way], added: &[Way], removed: &[Way]| -> Arc<[Way]> {
            Arc::from(canonical(
                held.iter()
                    .chain(added)
                    .copied()
                    .filter(|w| !removed.contains(w)),
            ))
        };
        Stored {
            permitted: keep(&self.permitted, &change.permit, &change.forbid),
            forbidden: keep(&self.forbidden, &change.forbid, &change.permit),
            require_proven_email: change
                .require_proven_email
                .unwrap_or(self.require_proven_email),
            google_domains: match &change.google_domains {
                Some(domains) => Arc::from(domains.clone()),
                None => self.google_domains.clone(),
            },
            session_hours: self.session_hours,
            updated_by: self.updated_by.clone(),
            updated_at: self.updated_at,
        }
    }

    /// What the administrator has said about this way, if anything.
    pub fn opinion(&self, way: Way) -> Option<bool> {
        if self.forbidden.contains(&way) {
            Some(false)
        } else if self.permitted.contains(&way) {
            Some(true)
        } else {
            None
        }
    }
}

/// What is actually accepted: the operator's allowlist and the
/// administrator's opinions, in that order.
///
/// A free function over plain values, so the rule can be read and tested
/// without a database — which is what it is for. Every question about what
/// this deployment accepts comes through here.
///
/// **The allowlist is the ceiling.** Nothing outside it is ever accepted,
/// whatever the row says, and the row is never rewritten to match — so
/// removing the allowlist from the environment removes it from behaviour, with
/// the same row in place. That ordering is the whole reason this is computed
/// rather than stored.
///
/// **Inside the ceiling, each way is decided on its own**, which is what makes
/// a one-row change in the pane a one-way change here:
///
/// | The administrator | |
/// |---|---|
/// | forbade it | no |
/// | permitted it | yes |
/// | said nothing | the default below |
///
/// **And the default turns on whether an allowlist exists at all**, which is
/// what makes both deployment shapes work from a cold start:
///
/// - **No allowlist** — `password` and nothing else, which is exactly what
///   every installation did before any of this existed. **This is the whole
///   upgrade story**: a deployment that configures nothing has an empty row,
///   no allowlist, and signs in with a password.
/// - **An allowlist** — everything it permits. A freshly provisioned hosted
///   container is signed into before its administrator has opened a screen,
///   and the default is never written into the row to achieve it.
///
/// If that leaves nothing, the allowlist wins and says so. Reachable only by
/// an operator changing `FIRETOWER_AUTH_METHODS` under a running deployment —
/// the write path refuses to *create* it — and the alternative was refusing to
/// start, which would brick the container at the moment the operator is least
/// able to get in and undo it.
pub fn effective(allowed: Option<&[Way]>, disabled: bool, stored: &Stored) -> Vec<Way> {
    let standing = standing(allowed, disabled, stored);
    if !standing.is_empty() || disabled {
        return standing;
    }

    let ceiling: &[Way] = allowed.unwrap_or(Way::EVERY);
    tracing::warn!(
        permitted = %names(ceiling),
        forbidden = %names(&stored.forbidden),
        "nothing this deployment permits is left standing. Falling back to what \
         {METHODS_ENV} permits — open Sign-in and choose again.",
    );
    canonical(ceiling.iter().copied())
}

/// The same answer, **without the last-resort fallback**.
///
/// What the write path checks, and it has to be this rather than
/// [`effective`]: the fallback exists so a deployment cannot be bricked from
/// outside, and validating against it would let an administrator forbid every
/// way in, be told it was fine, and have the fallback quietly un-forbid them.
/// A locked door has to be refused where it is created, where somebody can
/// still choose otherwise.
pub fn standing(allowed: Option<&[Way]>, disabled: bool, stored: &Stored) -> Vec<Way> {
    // Nothing stands in front of this Firetower, so there is no way in to
    // describe. `modes` answers `open` for this and the gate admits anyone.
    if disabled {
        return Vec::new();
    }

    let ceiling: &[Way] = allowed.unwrap_or(Way::EVERY);
    let narrowed = allowed.is_some();

    canonical(ceiling.iter().copied().filter(|w| {
        stored
            .opinion(*w)
            .unwrap_or(if narrowed { true } else { on_by_default(*w) })
    }))
}

/// What stands on a deployment whose administrator has said nothing and
/// whose operator has named no allowlist.
///
/// **`password`, because that is what every installation did before any of
/// this existed**, and the upgrade story depends on it: an empty row, no
/// allowlist, a password.
///
/// **And `code+password`, which is the one addition and is argued here
/// rather than in the `unwrap_or` it used to be spelt in.** The alternative
/// was leaving it off and making an administrator turn it on. That reads
/// safer and is worse: an invitation creates an account with no password, so
/// a deployment where this way is off is a deployment where inviting
/// somebody produces an account nobody can ever get into — and there is no
/// pane in either client to turn it on with.
///
/// **It costs nothing on a deployment that has never invited anybody**,
/// which is the claim worth checking rather than taking. The way can only be
/// walked by an account whose `users.has_had_a_password` is false; the
/// column is `not null default true`, so on every installation that upgrades
/// into this release that set is empty, and `accounts::create_invited_user`
/// is the only thing in the product that can add to it. A door with nothing
/// behind it is not a door.
///
/// **And it is still off wherever a code cannot be sent.** This answers what
/// the *administrator* permits; [`Way::completable`] is what decides whether
/// it is offered, and it needs `mail::available` — configured and proven.
/// So the visible difference at `/bootstrap` appears only on a deployment
/// with a working relay, which is already the only kind that can invite
/// anybody.
///
/// An administrator who wants it off forbids it, and that is recorded as an
/// opinion like any other.
///
/// ## And `code` is **not** on by default, which is the self-hoster's guard
///
/// [`Way::Code`] is a session from a mailbox and nothing else, so an
/// installation where it stands is one where every account is reachable by
/// whoever reads its email. On Firetower Cloud that is the product. On a
/// self-hosted installation it would be a door that appeared on somebody's
/// sign-in screen because they upgraded.
///
/// **The argument that carried `code+password` does not carry this one**,
/// and that is the comparison worth making rather than taking. That way is
/// on by default because the set of accounts that can walk it is empty on
/// every installation that upgrades — `users.has_had_a_password` is `not
/// null default true` — so a door with nothing behind it is not a door. This
/// way can be walked by **every** account on the installation. There is no
/// equivalent fact making it harmless, so there is no equivalent default.
///
/// It stands where an operator names it in `FIRETOWER_AUTH_METHODS`, which
/// is a deliberate act with a container restart behind it, or where an
/// administrator permits it in the pane and is told what it costs —
/// `copy::a_code_is_a_whole_way_in`.
///
/// `policy::tests::a_self_hosted_installation_is_not_offered_a_bare_code` is
/// what holds this, and it is the assertion to read before changing the line
/// below.
const fn on_by_default(way: Way) -> bool {
    matches!(way, Way::Password | Way::CodeThenPassword)
}

fn names(ways: &[Way]) -> String {
    ways.iter().map(|w| w.name()).collect::<Vec<_>>().join(", ")
}

/// What the deployment will accept, now — and after the next write, without a
/// restart.
///
/// Cloned freely: the stored half is one `Arc` behind one lock, and
/// [`SignIn::apply`] replaces it rather than editing it. That is
/// [`crate::providers::Connections`]'s shape, down to the write path being the
/// only thing that refreshes the cache, and it is deliberately not an
/// improvement on it — one cache pattern in this codebase is worth more than
/// two good ones.
///
/// **Named for what it governs rather than called `Policy`.**
/// [`crate::auth::Policy`] is the environment's half — what the gate enforces
/// on every request, fixed for the life of the process. This is the stored
/// half, which only the door consults and which changes while the process
/// runs. Two types called `Policy` in one module tree is how somebody reaches
/// for the one that cannot answer their question.
#[derive(Clone)]
pub struct SignIn {
    /// The environment's half, carried whole rather than copied field by
    /// field: `disabled` and the allowlist are read together in
    /// `auth::from_env`, where the refusals that relate them live.
    policy: super::Policy,
    pool: crate::db::Pool,
    stored: Arc<tokio::sync::RwLock<Arc<Stored>>>,
}

impl SignIn {
    pub fn new(policy: super::Policy, pool: crate::db::Pool) -> Self {
        Self {
            policy,
            pool,
            stored: Arc::new(tokio::sync::RwLock::new(Arc::new(Stored::default()))),
        }
    }

    /// Made and filled in one step.
    ///
    /// The migration guarantees the row is there, so a failure here is a
    /// database that cannot be read at all — which start-up would rather hear
    /// about now than the door would at the first knock.
    pub async fn opened(policy: super::Policy, pool: crate::db::Pool) -> Result<Self> {
        let it = Self::new(policy, pool);
        it.refresh().await?;
        Ok(it)
    }

    /// Read the row and replace the cached value.
    pub async fn refresh(&self) -> Result<()> {
        let stored = self.read().await?;
        *self.stored.write().await = Arc::new(stored);
        Ok(())
    }

    /// The row.
    async fn read(&self) -> Result<Stored> {
        use sqlx::Row;

        // **Unguarded: this is the question "how does anybody get into this
        // deployment", asked of a table with no organisation on it.**
        //
        // `auth_policy` carries no `org_id`, so the row-level-security loop
        // wrote no policy for this read to be outside of — one door lets
        // everybody into one installation. What the guard *would* do is
        // refuse it: the default path holds every statement to a resolved
        // organisation and declines the ones it cannot resolve, and this is
        // read at start-up before an installation has necessarily claimed
        // itself, and from the door, which has no principal at all. Refusing
        // there would mean a brand-new deployment could not be told how to
        // sign in to itself.
        //
        // Same shape and same reason as `mail::read`, which is the neighbour
        // this follows.
        let row = sqlx::query(
            "SELECT ways, ways_forbidden, require_proven_email, google_domains,
                    session_hours, updated_by, updated_at
               FROM auth_policy
              WHERE singleton",
        )
        .fetch_optional(&self.pool.unguarded())
        .await
        .context("reading the sign-in policy")?;

        // No row is the same answer as a row nobody has written: no opinion
        // about anything. The migration seeds one, so this is a database
        // somebody has edited.
        let Some(row) = row else {
            return Ok(Stored::default());
        };

        Ok(Stored {
            permitted: Arc::from(parse_stored(&row.get::<Vec<String>, _>("ways"))),
            forbidden: Arc::from(parse_stored(&row.get::<Vec<String>, _>("ways_forbidden"))),
            require_proven_email: row.get("require_proven_email"),
            google_domains: Arc::from(row.get::<Vec<String>, _>("google_domains")),
            session_hours: row.get("session_hours"),
            updated_by: row.get("updated_by"),
            updated_at: row.get("updated_at"),
        })
    }

    /// The operator's half, which never changes while the process is running.
    pub fn floor(&self) -> &super::Policy {
        &self.policy
    }

    /// The administrator's half, as last read.
    pub async fn stored(&self) -> Arc<Stored> {
        self.stored.read().await.clone()
    }

    /// Which ways in are accepted, right now.
    pub async fn ways(&self) -> Vec<Way> {
        let stored = self.stored().await;
        effective(self.policy.allowed(), self.policy.is_disabled(), &stored)
    }

    /// The password-bearing way this door walks, if it has one.
    ///
    /// **One way, not a set, and that is what the door needs.** A password
    /// arrives at `POST /auth/login` with nothing to say which sequence it is
    /// the first step of, so the deployment decides: if `password+code` is
    /// standing it is the sequence, and a bare password is not a way in here.
    /// Offering both at once would mean the stricter one could always be
    /// skipped by asking for the weaker, which is not two ways in — it is one,
    /// with a decoration.
    ///
    /// `password+code` wins over `password` for that reason, and because it
    /// is the only ordering under which permitting it changes anything.
    ///
    /// **Only what can be completed, and this is the line that stops a broken
    /// relay from being a locked building.** A deployment that permits
    /// `password+code` and whose mail stops working would otherwise refuse
    /// every bare password *and* be unable to send a code — every account
    /// shut at once, by something nobody changed, with the remedy behind the
    /// door. So an incompletable sequence falls through to the step that can
    /// be walked, which is what [`SignIn::modes`] already advertises in the
    /// same state.
    ///
    /// It is a weakening and it is **loud**: `api::auth::login` says so on
    /// every sign-in it affects. The alternative is not a stricter deployment,
    /// it is no deployment.
    pub async fn password_way(&self, there: &Reachable) -> Option<Way> {
        let ways = self.ways().await;
        [Way::PasswordCode, Way::Password]
            .into_iter()
            .find(|w| ways.contains(w) && w.completable(there))
    }

    /// How a client may sign in here, for `/bootstrap`.
    ///
    /// Said out loud so a native client can choose its path without guessing:
    /// a password form shown to a deployment that holds no passwords is a dead
    /// end, and a browser round trip demanded of a laptop install is rude. The
    /// client asks before it asks *you* for anything.
    ///
    /// Each entry is a whole way, so `password+code` arrives as one string and
    /// a client cannot read the sequence as two choices.
    ///
    /// **Only what can actually be completed.** A way that is permitted and
    /// cannot be finished — Google with no registered client, a code with no
    /// mail path — is left out, because a door that draws a control nobody can
    /// use is worse than one that draws fewer. This is the difference between
    /// this and [`SignIn::ways`]: `ways` is what policy permits, and the pane
    /// shows that so an administrator sees their own decision; this is what
    /// the door can offer, and it is what the clients render.
    ///
    /// **`proxy` is appended rather than being one of these.** It is a second
    /// answer to "how do I get in" and not a way — see the module
    /// documentation — and it has always been reported here.
    pub async fn modes(&self, there: &Reachable) -> Vec<&'static str> {
        let mut said = self.ways_offered(there).await;
        if self.policy.names_a_proxy() {
            said.push("proxy");
        }
        if said.is_empty() {
            said.push("open");
        }
        said
    }

    /// Whether anybody could prove they hold an email address here.
    ///
    /// **What an invitation needs before it is offered.** Membership follows
    /// a proven address (`crate::invitations`), so on a deployment where
    /// nothing can reach `users.email_proven_at` every invitation would wait
    /// for ever with nothing to say so. `api::invitations::invite` asks this
    /// first and points at creating the account directly instead.
    ///
    /// **Asked of what the door actually offers, not of what is permitted.**
    /// [`SignIn::ways`] is the administrator's decision and can include a
    /// sequence this deployment cannot finish; [`SignIn::modes`] is what
    /// somebody can walk, including the fallback that fires when nothing
    /// standing is completable. It is the second that decides whether
    /// anybody ever proves anything, and reading the first would offer
    /// invitations on a deployment whose relay stopped answering — the state
    /// `password_way` already falls back out of, loudly.
    ///
    /// Expressed over [`Way::proves_email`] rather than naming
    /// `password+code`, for that function's reason: Google is a way that
    /// proves an address too, and the day it is implemented this answers
    /// correctly without being touched.
    ///
    /// **And `completable` as well as offered, which is not belt and
    /// braces.** [`SignIn::ways_offered`] has a last-resort branch: when
    /// nothing the operator permits can be finished either, it returns the
    /// permitted ways anyway rather than an empty list, because an empty
    /// list makes a client guess and `/bootstrap` exists to stop that. So a
    /// deployment with `FIRETOWER_AUTH_METHODS=password+code` and no relay
    /// is offered `password+code` by a door nobody can walk through — and
    /// without this clause invitations would be written on the one
    /// deployment where literally nobody can sign in.
    pub async fn can_prove_an_address(&self, there: &Reachable) -> bool {
        self.offered_ways(there)
            .await
            .into_iter()
            .any(|w| w.proves_email() && w.completable(there) && !w.only_without_a_password())
    }

    /// Whether **the `code+password` walk** is offered here.
    ///
    /// **Its name is broader than what it asks, and that cost an owner his
    /// invite flow.** It read *whether an account that has never had a
    /// password could get in here, and prove its address on the way* — a
    /// question [`Way::Code`] and [`Way::Google`] both answer yes to, and
    /// which this does not ask. What it asks is `only_without_a_password`,
    /// which is `code+password` and nothing else, and the two were the same
    /// set until 0.92.0 wired the other two ways.
    ///
    /// `api::invitations::invite` was reading it for the broad question and
    /// is the caller that moved, to
    /// [`SignIn::can_prove_an_address_with_no_password`]. The two that are
    /// left want this narrow one and are correct as they stand:
    ///
    /// | | |
    /// |---|---|
    /// | `api::auth::first_signin_is_offered` | these **are** the `code+password` endpoints. A walk started where the third step cannot be finished is the shipped defect `Way::implemented` exists for |
    /// | `api::auth::signup_is_offered` | a signup is an address, an account with no password, and `code+password` after it. A deployment standing `code` signs a stranger up through `POST /auth/code` instead, which makes its own account |
    ///
    /// It is deliberately **not** rewritten as `offers(Way::CodeThenPassword,
    /// there)`, which it is exactly equal to while that is the only way
    /// holding [`Step::SetPassword`]. Read off the step, a sixth way of that
    /// shape is answered correctly here without this being touched; named,
    /// it would not be.
    pub async fn can_walk_a_first_signin(&self, there: &Reachable) -> bool {
        self.offered_ways(there)
            .await
            .into_iter()
            .any(|w| w.only_without_a_password() && w.completable(there))
    }

    /// Whether an account that has **never had a password** could get in
    /// here, and prove its address on the way.
    ///
    /// **A different question from [`SignIn::can_prove_an_address`], and
    /// which of the two is asked depends on who is at the address.** An
    /// invitation completes when the address is proven, and the account an
    /// invitation makes has no password:
    ///
    /// | the address | what has to be walkable |
    /// |---|---|
    /// | is on an account with a password | a way that proves an address and that such an account can walk — [`SignIn::can_prove_an_address`] |
    /// | is on no account at all | this one |
    ///
    /// Reading one question for both would be wrong in both directions. A
    /// deployment standing only `code+password` would accept an invitation
    /// to an existing colleague's address and leave it waiting for ever,
    /// which is exactly what `copy::NO_WAY_TO_PROVE_AN_ADDRESS` exists to
    /// prevent; and a deployment standing only `password+code` would refuse
    /// to invite a stranger it could in fact have got all the way in.
    ///
    /// **The two terms, and why neither is [`Way::only_without_a_password`].**
    /// That is what `api::invitations::invite` used to ask here, through
    /// [`SignIn::can_walk_a_first_signin`], and it names `code+password`
    /// rather than describing anything about the account:
    ///
    /// | | |
    /// |---|---|
    /// | [`Way::proves_email`] | an invitation completes on `users.email_proven_at` and on nothing else |
    /// | `!`[`Way::asks_for_a_password`] | the account has none, so a way that asks for one is closed to it |
    ///
    /// `code` and `google` both pass both, and **that is a fact about the
    /// reads rather than an inference from the names**:
    /// `accounts::account_a_code_may_sign_in` is the one statement behind
    /// each of them — `api::auth::code_signin` and `api::auth::google_account`
    /// — and it carries no password term at all, by its own documentation:
    /// *`code+password` is for an account that has never had a password;
    /// `Way::Code` is for anybody*. Both finish at `accounts::prove_email`,
    /// which is where `invitations::complete_for` runs.
    ///
    /// **What it cost while it was wrong.** On
    /// `FIRETOWER_AUTH_METHODS=code,google` the old reading answered false,
    /// so inviting an address with no account was refused with
    /// `copy::NO_WAY_IN_FOR_A_NEW_ACCOUNT` — which points at *Add a person*,
    /// a pane the People pane does not draw where an address can be proven.
    /// A dead end with a signpost to a door that is not there.
    pub async fn can_prove_an_address_with_no_password(&self, there: &Reachable) -> bool {
        self.offered_ways(there)
            .await
            .into_iter()
            .any(|w| w.proves_email() && w.completable(there) && !w.asks_for_a_password())
    }

    /// Whether an account with no password that gets in here **ends up
    /// choosing one**.
    ///
    /// **Asked by one caller, and it is a sentence in a mailbox.** The
    /// invitation sent to an address with no account used to say *You choose
    /// your own password*, which was true of every deployment that could
    /// reach it while `code+password` was the only way an account with no
    /// password could walk. It is false on a deployment standing `code` or
    /// `google`, where the walk ends in a session and no password is ever
    /// asked for. `invitations::copy::invited` branches on this.
    ///
    /// **`all` over the ways rather than `any`, and the difference is a
    /// deployment standing both.** With `code+password` and `code` both
    /// offered the client draws the passwordless door — `signin.ts`'s
    /// `atTheDoor` — so the person walks `code` and never chooses a password.
    /// An `any` here would promise one. So the sentence is only said where
    /// **every** way in for such an account ends by setting a password, which
    /// is the default self-hosted shape and is where it is true.
    ///
    /// Empty is false: a deployment where no such account can get in at all
    /// cannot send this message, because
    /// [`SignIn::can_prove_an_address_with_no_password`] refused the
    /// invitation before it was written.
    pub async fn a_first_signin_ends_in_a_password(&self, there: &Reachable) -> bool {
        let ways: Vec<Way> = self
            .offered_ways(there)
            .await
            .into_iter()
            .filter(|w| w.proves_email() && w.completable(there) && !w.asks_for_a_password())
            .collect();
        !ways.is_empty() && ways.iter().all(|w| w.only_without_a_password())
    }

    /// Whether this deployment offers **this** way, as `/bootstrap` reports
    /// it.
    ///
    /// **Not `ways().contains(w) && w.completable(there)`**, which is what
    /// the two handlers that need this were written as first and is subtly
    /// the wrong question. [`SignIn::ways_offered`] has a last-resort
    /// branch: when nothing the administrator left standing can be
    /// completed, it offers what the **operator** permits and can be
    /// finished, loudly, rather than an empty list that makes a client
    /// guess. A door asked the narrower question refuses in exactly that
    /// state — so `/bootstrap` would name a way, the client would draw it,
    /// and the handler behind it would answer *this Firetower doesn't sign
    /// in with a code*.
    ///
    /// That is the defect this codebase already shipped once, with
    /// `password+code`, and it is the reason `Way::implemented` exists. One
    /// source of truth for *what is offered*, and this is it.
    ///
    /// `can_prove_an_address` and `can_walk_a_first_signin` are the same
    /// question asked of a class of ways rather than of one; this is the
    /// one-way form, for the two doors that are each about a single way.
    pub async fn offers(&self, way: Way, there: &Reachable) -> bool {
        self.offered_ways(there).await.contains(&way) && way.completable(there)
    }

    /// [`SignIn::ways_offered`] as `Way`s rather than as names.
    ///
    /// The two questions above both want to ask something of a way, and
    /// `ways_offered` answers in the strings `/bootstrap` reports. Parsing
    /// them back is a round trip through a format that exists for the wire.
    async fn offered_ways(&self, there: &Reachable) -> Vec<Way> {
        self.ways_offered(there)
            .await
            .into_iter()
            .filter_map(Way::parse)
            .collect()
    }

    /// The ways half of [`SignIn::modes`], without the proxy or the fallback.
    async fn ways_offered(&self, there: &Reachable) -> Vec<&'static str> {
        if self.policy.is_disabled() {
            return Vec::new();
        }
        let ways = self.ways().await;
        let offered: Vec<Way> = ways
            .iter()
            .copied()
            .filter(|w| w.completable(there))
            .collect();

        if !offered.is_empty() {
            return offered.into_iter().map(Way::name).collect();
        }

        // **Nothing the administrator left standing can be completed.** The
        // write path refuses to *create* this, so reaching it means something
        // a policy depended on went away under a running process — a relay
        // that stopped being proved, a client that was removed.
        //
        // Fall back to a way the **operator** permits that does work, if
        // there is one, rather than to what is merely permitted. Advertising
        // an unfinishable way is a door that asks for a password and then a
        // code that can never be sent, with nothing else offered, which locks
        // every account out at once. A way the administrator narrowed away but
        // the operator still allows is at least a door somebody can walk
        // through, and it is loud.
        let ceiling: &[Way] = self.policy.allowed().unwrap_or(Way::EVERY);
        let works: Vec<Way> = canonical(ceiling.iter().copied())
            .into_iter()
            .filter(|w| w.completable(there))
            .collect();
        if !works.is_empty() {
            tracing::warn!(
                standing = %names(&ways),
                offering = %names(&works),
                "nothing this organisation permits can be completed. Offering what \
                 {METHODS_ENV} permits and this deployment can finish — open Sign-in \
                 and choose again."
            );
            return works.into_iter().map(Way::name).collect();
        }

        // Nothing anywhere works. Start-up refuses to boot into this, so it is
        // only reachable by a change under a running process. An empty list is
        // not a smaller answer, it is no answer — the clients fall through to
        // drawing a password form, and that guess is the one thing
        // `/bootstrap` exists to stop — so what is permitted is said, and the
        // door will fail at the step that is missing with a true sentence.
        tracing::error!(
            permitted = %names(&ways),
            "no way in to this Firetower can be completed. Nobody can sign in."
        );
        if ways.is_empty() {
            return vec![Way::Password.name()];
        }
        ways.into_iter().map(Way::name).collect()
    }

    /// Whether anybody could sign in at all, for start-up to refuse.
    ///
    /// Said at boot, where an operator reads it while deploying, rather than
    /// discovered by the first person who tries to sign in.
    ///
    /// **The ceiling rather than what is standing**, because the fallback in
    /// [`SignIn::modes`] will reach for the ceiling — so a deployment is only
    /// genuinely shut if nothing the operator permits can be finished either.
    /// And `None` whenever a proxy names people, for the same reason `proxy`
    /// is in `modes`: that is a door, and it is not one of these.
    pub async fn locked_out(&self, there: &Reachable) -> Option<Vec<(Way, Step)>> {
        if self.policy.is_disabled() || self.policy.names_a_proxy() {
            return None;
        }
        let ceiling: &[Way] = self.policy.allowed().unwrap_or(Way::EVERY);
        let blocked: Vec<(Way, Step)> = canonical(ceiling.iter().copied())
            .into_iter()
            .filter_map(|w| w.blocked_by(there).map(|s| (w, s)))
            .collect();
        (blocked.len() == ceiling.len()).then_some(blocked)
    }

    /// The standing ways that would not prove the address, if this row were
    /// in force.
    ///
    /// **`require_proven_email` is a constraint on the policy, not a gate on
    /// a person, and this function is the whole of that decision.**
    ///
    /// The alternative — refusing to sign somebody in whose address is not
    /// yet proven — was considered and rejected. Nothing in Firetower has
    /// ever proven an address, so on the day an administrator turned the
    /// setting on *every* account would fail that check at once, including
    /// theirs, with the remedy on the far side of the door. That is the
    /// failure the mail layer already argued about an unproven relay, and a
    /// setting whose first use locks a company out of its own Firetower is
    /// not a setting.
    ///
    /// So the requirement is enforced one layer up, where there is somebody
    /// present who can choose otherwise: **a way that cannot prove an address
    /// may not stand while it is on**, and the write path refuses the
    /// combination. What is left is self-discharging — the only standing ways
    /// prove as they work, so everybody becomes proven on their next sign-in
    /// and nobody is ever refused for not being proven yet.
    ///
    /// `users.email_proven_at` is where the fact lands, and is what a later
    /// ticket reads to decide whether an invitation may follow an address.
    ///
    /// ## This is one of two halves, and the next person will find the other
    ///
    /// **What is enforced here is the API.** An administrator cannot store a
    /// policy that would shut anybody out, because this refuses it.
    ///
    /// **`FIRETOWER_AUTH_METHODS` goes around it**, and nothing can stop it:
    /// an operator who sets `password+code` has narrowed the ceiling without
    /// calling any handler, so `standing` answers `[PasswordCode]` over an
    /// untouched row and no write path was involved. Two states follow, and
    /// both are *tolerated* rather than refused, because refusing either
    /// shuts a container nobody can then get into:
    ///
    /// | | what happens |
    /// |---|---|
    /// | the relay stops being proved | [`SignIn::password_way`] falls back to the password, loudly |
    /// | an account has no address | `api::auth::login` admits it on the password, loudly |
    ///
    /// The second is bounded by a fact rather than by care:
    /// `accounts::create_user` refuses an empty address and
    /// `accounts::set_email` refuses one too, so **`create_first_admin` is
    /// the only path in the product that can produce an addressless
    /// account** — at most one per installation, at first boot, and it stops
    /// being addressless the moment anybody sets one. An addressless account
    /// cannot be created deliberately, and the set can only shrink.
    ///
    /// The residual is real and is written down rather than argued away: on a
    /// deployment configured for `password+code`, that one account signs in
    /// on a password alone until it is given an address, and whoever holds
    /// that password bypasses the second step. `api::auth::SignInPolicy`'s
    /// `accountsWithoutAnAddress` is how an administrator sees it. Closing it
    /// at the source means `create_first_admin` asking for an address, which
    /// is the setup flow and a separate ticket.
    pub fn would_not_prove(&self, next: &Stored) -> Vec<Way> {
        if !next.require_proven_email {
            return Vec::new();
        }
        standing(self.policy.allowed(), self.policy.is_disabled(), next)
            .into_iter()
            .filter(|w| !w.proves_email())
            .collect()
    }

    /// In words, for the log line at start-up.
    pub async fn describe(&self) -> String {
        let said = self.policy.describe_identity();
        let ways = names(&self.ways().await);
        match (said, self.policy.allowed().is_some()) {
            (Some(proxy), _) if ways.is_empty() => proxy,
            (Some(proxy), true) => format!("{ways} (limited by {METHODS_ENV}), or {proxy}"),
            (Some(proxy), false) => format!("{ways}, or {proxy}"),
            (None, _) if ways.is_empty() => {
                "nothing — anyone who can reach the port is in".to_string()
            }
            (None, true) => format!("{ways} (limited by {METHODS_ENV})"),
            (None, false) => ways,
        }
    }

    /// Apply a change, and replace the cached policy.
    ///
    /// The writer refreshes, rather than every caller remembering to — which
    /// is `Connections::create`'s shape and the reason a stale cache is not a
    /// thing anybody can cause from a handler.
    ///
    /// **Read, modify and write in one transaction**, with the row locked.
    /// A change names only the ways it means, so two administrators editing
    /// different rows of the pane at the same time both land rather than one
    /// silently overwriting the other.
    ///
    /// **Not where the allowlist is enforced.** That is the handler's, because
    /// a refusal needs an `ApiError` with a code the interface can switch on.
    /// See `api::auth::change_sign_in_policy`.
    pub async fn apply(&self, change: &Change, by: Option<&str>) -> Result<()> {
        use sqlx::Row;

        // Unguarded for [`SignIn::read`]'s reason: the row is the
        // deployment's, carries no organisation, and has no policy to be held
        // to. The transaction is for the `FOR UPDATE` below rather than for
        // the guard.
        let unguarded = self.pool.unguarded();
        let mut tx = unguarded
            .begin()
            .await
            .context("saving the sign-in policy")?;

        let row = sqlx::query(
            "SELECT ways, ways_forbidden, require_proven_email, google_domains
               FROM auth_policy
              WHERE singleton
                FOR UPDATE",
        )
        .fetch_optional(&mut *tx)
        .await
        .context("reading the sign-in policy to change it")?;

        let held = match row {
            Some(row) => Stored {
                permitted: Arc::from(parse_stored(&row.get::<Vec<String>, _>("ways"))),
                forbidden: Arc::from(parse_stored(&row.get::<Vec<String>, _>("ways_forbidden"))),
                require_proven_email: row.get("require_proven_email"),
                google_domains: Arc::from(row.get::<Vec<String>, _>("google_domains")),
                ..Default::default()
            },
            None => Stored::default(),
        };

        // **The same function the handler validated with.** What is checked
        // and what is stored cannot drift apart because there is one of them.
        let next = held.with(change);
        let spelt =
            |ways: &[Way]| -> Vec<String> { ways.iter().map(|w| w.name().to_string()).collect() };

        sqlx::query(
            "INSERT INTO auth_policy
                 (singleton, ways, ways_forbidden, require_proven_email,
                  google_domains, updated_by, updated_at)
             VALUES (true, $1, $2, $3, $4, $5, now())
             ON CONFLICT (singleton) DO UPDATE
                SET ways = $1,
                    ways_forbidden = $2,
                    require_proven_email = $3,
                    google_domains = $4,
                    updated_by = $5,
                    updated_at = now()",
        )
        .bind(spelt(&next.permitted))
        .bind(spelt(&next.forbidden))
        .bind(next.require_proven_email)
        .bind(&*next.google_domains)
        .bind(by)
        .execute(&mut *tx)
        .await
        .context("saving the sign-in policy")?;

        tx.commit().await.context("saving the sign-in policy")?;

        self.refresh().await
    }
}

/// What an administrator is changing about the ways in.
///
/// **A change, not a replacement, and that is the whole shape.** The pane is
/// shown the *effective* policy — already narrowed by the operator's
/// allowlist — so a whole-set write from it would fold the allowlist into
/// storage: toggling Google on a narrowed deployment would delete `password`
/// from the row, invisibly, until the variable left the container.
///
/// There is no field here for a whole set. A caller names the ways it means,
/// every other way keeps whatever opinion it had, and **a client that cannot
/// see a way cannot touch it** — which is a property of the type rather than
/// of any particular screen being careful.
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub permit: Vec<Way>,
    pub forbid: Vec<Way>,
    /// `None` leaves it as it was, for the same reason: a caller that does not
    /// show a field must not be able to clear it.
    pub require_proven_email: Option<bool>,
    pub google_domains: Option<Vec<String>>,
}

/// Stored names, with anything this build does not know skipped and said.
///
/// `providers::Connections::reload`'s rule: refusing to start would make a
/// downgrade unrecoverable for somebody who had turned on a way a later
/// version offered.
fn parse_stored(names: &[String]) -> Vec<Way> {
    let mut out = Vec::new();
    for name in names {
        match Way::parse(name) {
            Some(way) => out.push(way),
            None => tracing::warn!(
                way = %name,
                "the sign-in policy names a way in this build does not know; skipping it"
            ),
        }
    }
    canonical(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An administrator who has said yes to these and no to the rest.
    fn chose(ways: &[Way]) -> Stored {
        Stored::default().with(&Change {
            permit: ways.to_vec(),
            forbid: Way::EVERY
                .iter()
                .copied()
                .filter(|w| !ways.contains(w))
                .collect(),
            ..Default::default()
        })
    }

    /// Signing in, with nobody having narrowed anything.
    fn plain() -> (Option<&'static [Way]>, bool) {
        (None, false)
    }

    /// **The whole point of the type.** A way is one token however it
    /// travels, so nothing downstream can split `password+code` into two
    /// choices.
    #[test]
    fn a_sequence_is_one_name_and_survives_a_round_trip() {
        for way in Way::EVERY {
            assert_eq!(Way::parse(way.name()), Some(*way), "{}", way.name());
            let json = serde_json::to_string(way).expect("a way serialises");
            assert_eq!(
                json,
                format!("\"{}\"", way.name()),
                "the name on the wire and the name in storage are one name"
            );
        }

        assert_eq!(Way::PasswordCode.name(), "password+code");
        assert_eq!(Way::parse("password+code"), Some(Way::PasswordCode));
        assert_eq!(
            Way::PasswordCode.steps(),
            &[Step::Password, Step::Code],
            "and the order is part of it"
        );

        // **`code` is a way in now, and it was `None` here.** The assertion
        // that stood said *a code is a step, not a way in*, which was true
        // of a build with no passwordless door. `Way::Code` is that door,
        // and the three names are held apart rather than left to read
        // alike: the spelling is the whole of what tells an operator which
        // of them they have asked for.
        assert_eq!(Way::parse("code"), Some(Way::Code));
        assert_eq!(Way::Code.steps(), &[Step::Code]);
        assert_eq!(
            Way::CodeThenPassword.steps(),
            &[Step::Code, Step::SetPassword]
        );
        assert_ne!(Way::Code, Way::CodeThenPassword);
        assert_ne!(Way::Code, Way::PasswordCode);
    }

    /// **The upgrade story, as one assertion.** A deployment that has
    /// configured nothing signs in with a password, and the one other way
    /// silence permits is the one no existing account can use.
    ///
    /// **It is not `[Password]` any more and that is a decision rather than
    /// a drift.** `code+password` is on by default — `on_by_default` carries
    /// the argument — so `standing` names it here. What makes that still the
    /// upgrade story is the two assertions under it: nothing is *offered*
    /// without a relay, and the way is unwalkable by every account that
    /// exists, because `users.has_had_a_password` is true for all of them.
    #[test]
    fn an_installation_that_has_configured_nothing_signs_in_with_a_password() {
        let (allowed, off) = plain();
        let nothing = Stored::default();
        assert_eq!(
            standing(allowed, off, &nothing),
            vec![Way::Password, Way::CodeThenPassword]
        );
        assert_eq!(
            effective(allowed, off, &nothing),
            vec![Way::Password, Way::CodeThenPassword]
        );

        // **What an installation nobody has configured actually offers.**
        // `code+password` opens with a code, so it needs a relay that has
        // been proved, and a deployment that has configured nothing has
        // none. `/bootstrap` therefore answers exactly what it answered
        // before this release.
        let bare = Reachable::default();
        assert_eq!(
            standing(allowed, off, &nothing)
                .into_iter()
                .filter(|w| w.completable(&bare))
                .collect::<Vec<_>>(),
            vec![Way::Password],
            "with no mail there is nothing to offer but the password, which \
             is every installation that upgrades into this release"
        );

        // And where there *is* a relay, the extra way is the one that can
        // only ever be walked by an account with no password.
        assert!(
            Way::CodeThenPassword.only_without_a_password(),
            "if this ever stops being true, the default above hands every \
             account a way in that skips their password"
        );
    }

    /// The three states a way can be in, and the third one is the useful one.
    #[test]
    fn a_way_with_no_opinion_recorded_falls_to_the_default() {
        let (allowed, off) = plain();

        // Permitted explicitly.
        let said_yes = Stored::default().with(&Change {
            permit: vec![Way::PasswordCode],
            ..Default::default()
        });
        assert_eq!(said_yes.opinion(Way::PasswordCode), Some(true));
        assert_eq!(
            standing(allowed, off, &said_yes),
            vec![Way::Password, Way::PasswordCode, Way::CodeThenPassword],
            "password and code+password still have no opinion, so they still \
             fall to the default"
        );

        // Forbidden explicitly.
        let said_no = said_yes.with(&Change {
            forbid: vec![Way::Password],
            ..Default::default()
        });
        assert_eq!(said_no.opinion(Way::Password), Some(false));
        assert_eq!(
            standing(allowed, off, &said_no),
            vec![Way::PasswordCode, Way::CodeThenPassword],
            "forbidding one way that is on by default leaves the other one \
             standing. The three states are per way"
        );

        // Nothing said at all.
        assert_eq!(Stored::default().opinion(Way::Google), None);
    }

    /// **A change names one way and leaves the others alone**, which is what
    /// makes a whole-set write unrepresentable rather than merely
    /// discouraged.
    #[test]
    fn a_change_touches_only_the_ways_it_names() {
        let held = chose(&[Way::Password, Way::PasswordCode]);
        assert_eq!(held.opinion(Way::Google), Some(false));

        let next = held.with(&Change {
            permit: vec![Way::Google],
            ..Default::default()
        });
        assert_eq!(
            next.opinion(Way::Password),
            Some(true),
            "turning Google on must not take password with it — the defect this \
             shape exists to make impossible"
        );
        assert_eq!(next.opinion(Way::PasswordCode), Some(true));
        assert_eq!(next.opinion(Way::Google), Some(true));
    }

    /// **The allowlist is a ceiling and is never written down**, so removing
    /// it from the environment removes it from behaviour with the same row in
    /// place.
    #[test]
    fn an_allowlist_narrows_without_being_stored() {
        // An administrator who permitted everything, on a deployment whose
        // operator allows only a password.
        let open_minded = chose(&[Way::Password, Way::PasswordCode, Way::Google]);
        let narrow: &[Way] = &[Way::Password];

        assert_eq!(
            standing(Some(narrow), false, &open_minded),
            vec![Way::Password],
            "nothing outside the allowlist is accepted, whatever the row says"
        );

        // The variable leaves the container. The row has not changed.
        assert_eq!(
            standing(None, false, &open_minded),
            vec![Way::Password, Way::PasswordCode, Way::Google],
            "the administrator's choice was kept rather than folded away"
        );
    }

    /// With an allowlist, a way nobody has an opinion about is permitted —
    /// which is what makes a freshly provisioned container usable before an
    /// administrator has opened a screen.
    #[test]
    fn an_allowlist_also_moves_what_silence_means() {
        let silent = Stored::default();
        let hosted: &[Way] = &[Way::PasswordCode, Way::Google];
        assert_eq!(
            standing(Some(hosted), false, &silent),
            vec![Way::PasswordCode, Way::Google]
        );
        assert_eq!(
            standing(None, false, &silent),
            vec![Way::Password, Way::CodeThenPassword],
            "and with no allowlist the same silence means a password, plus the \
             first sign-in that no account with one can use"
        );
    }

    /// **`standing` refuses a locked door where `effective` cannot afford
    /// to.** The write path checks the first so an administrator is stopped
    /// before they create one; a running process falls back rather than
    /// bricking.
    #[test]
    fn forbidding_everything_stands_at_nothing_and_falls_back_anyway() {
        let shut = chose(&[]);
        assert!(
            standing(None, false, &shut).is_empty(),
            "the write path has to be able to see a locked door"
        );
        assert_eq!(
            effective(None, false, &shut),
            vec![
                Way::Password,
                Way::PasswordCode,
                Way::CodeThenPassword,
                Way::Code,
                Way::Google
            ],
            "a running process offers what the operator permits rather than nothing"
        );

        // And the fallback is the *ceiling*, not everything.
        let narrow: &[Way] = &[Way::Password];
        assert_eq!(effective(Some(narrow), false, &shut), vec![Way::Password]);
    }

    /// **An allowlist of nothing but the first sign-in refuses to start.**
    ///
    /// `code+password` is implemented, so the check that refuses a ceiling
    /// this build cannot finish is satisfied and the deployment would come
    /// up — with every account that has ever had a password locked out of
    /// it, which on any installation that has been running is everybody.
    ///
    /// Refused at boot rather than warned about, on
    /// `nothing_this_build_can_finish`'s line: nothing an operator can do
    /// later makes it work, because what locks those accounts out is a
    /// password they already have.
    ///
    /// The control is the same entry with a door beside it, which must
    /// still start.
    #[test]
    fn an_allowlist_of_only_the_first_signin_is_refused() {
        let refused = allowed_from_env(Some("code+password".to_string()))
            .expect_err("a building nobody with a password can enter");
        let said = format!("{refused:#}");
        assert!(said.contains("code+password"), "{said}");
        assert!(
            said.contains("never had a password"),
            "it has to say who it is for, or an operator cannot tell this \
             from a typo: {said}"
        );

        // The control: a door beside it, and it starts.
        let fine = allowed_from_env(Some("password,code+password".to_string()))
            .expect("there is a way in for everybody here")
            .expect("an allowlist");
        assert_eq!(&*fine, &[Way::Password, Way::CodeThenPassword]);
    }

    /// **An allowlist of `code` alone starts, and an allowlist of
    /// `code+password` alone does not.**
    ///
    /// The pair is the test, and writing only the first half would have let
    /// the mutation through. `allowed_from_env` refuses a ceiling where
    /// every implemented way is [`Way::only_without_a_password`], because
    /// that is a building every account with a password is locked out of.
    /// Two ways open with a code and **only one of them is in that class**:
    /// `code+password` ends by setting a first password, which an account
    /// that has one cannot do; `code` ends in a session, which anybody can
    /// have.
    ///
    /// Reading the class off the *first* step rather than off
    /// [`Step::SetPassword`] puts both of them in it, and the visible
    /// consequence is this: a deployment configured
    /// `FIRETOWER_AUTH_METHODS=code` refuses to boot, with a refusal
    /// telling the operator that only an account which has never had a
    /// password could use it — which is the opposite of true.
    #[test]
    fn an_allowlist_of_a_bare_code_is_a_door_everybody_can_walk() {
        let fine = allowed_from_env(Some("code".to_string()))
            .expect("every account on the installation can walk a bare code")
            .expect("an allowlist");
        assert_eq!(&*fine, &[Way::Code]);

        assert!(
            !Way::Code.only_without_a_password(),
            "a bare code ends in a session, which an account with a password \
             can have — putting it in this class locks that deployment out \
             at boot"
        );

        // The half that must stay refused, and the reason the class exists.
        let refused = allowed_from_env(Some("code+password".to_string()))
            .expect_err("a building nobody with a password can enter");
        assert!(
            Way::CodeThenPassword.only_without_a_password(),
            "{refused:#}"
        );

        // And the two are told apart by their last step rather than by
        // their first, which is what this is really asserting.
        assert_eq!(
            Way::Code.steps().first(),
            Way::CodeThenPassword.steps().first()
        );
        assert_ne!(
            Way::Code.steps().last(),
            Way::CodeThenPassword.steps().last()
        );
    }

    /// Nothing stands in front of an open deployment, and the fallback does
    /// not invent a way in for it.
    #[test]
    fn authentication_being_off_leaves_no_way_to_describe() {
        let shut = chose(&[]);
        assert!(standing(None, true, &shut).is_empty());
        assert!(
            effective(None, true, &shut).is_empty(),
            "`open` is the answer, and a fallback here would describe a door \
             that is not there"
        );
    }

    /// **Which ways an account that has never had a password can walk**, and
    /// which of those prove its address.
    ///
    /// The set an invitation to an address with **no account** depends on:
    /// that account is made with no password, so a way holding
    /// [`Step::Password`] is closed to it, and an invitation completes on
    /// `users.email_proven_at` and nothing else.
    ///
    /// **Asserted as a named list rather than by re-running the rule.** A
    /// loop filtering `Way::EVERY` by the same two predicates the product
    /// filters by is a test that agrees with itself; the list is a known
    /// answer, so a change to any way's steps, to `proves_email`, or to
    /// `asks_for_a_password` moves it and reddens this.
    ///
    /// **One thing here is deliberately not tested, and saying so is the
    /// point.** [`Way::asks_for_a_password`] is
    /// `steps().contains(&Step::Password)` and
    /// [`Way::starts_with_password`] is `steps().first() == Password`, and
    /// across all five ways **no input distinguishes them** — a way spelled
    /// `[Code, Password]` would, and none exists. So there is no assertion
    /// below claiming the two differ: it would pass against either spelling
    /// and read as coverage. The choice is argued at the definition instead.
    #[test]
    fn an_account_with_no_password_gets_in_by_a_code_or_by_google() {
        let can: Vec<Way> = Way::EVERY
            .iter()
            .copied()
            .filter(|w| w.proves_email() && !w.asks_for_a_password())
            .collect();
        assert_eq!(
            can,
            vec![Way::CodeThenPassword, Way::Code, Way::Google],
            "the three ways in for an account that has never had a password"
        );

        // **And each exclusion by its own reason**, because the two terms
        // reject different ways and a list alone cannot say which did what.
        assert!(
            !Way::Password.proves_email(),
            "a password proves an account, not the address beside it"
        );
        assert!(
            Way::PasswordCode.proves_email() && Way::PasswordCode.asks_for_a_password(),
            "password+code proves an address and is still no use here: the \
             account has no password to open it with"
        );
        assert!(
            !Way::Code.asks_for_a_password(),
            "a bare code asks for nothing the account has not got, which is \
             what makes it the way in on a deployment with no password door"
        );
        assert!(
            !Way::Google.asks_for_a_password(),
            "and Google asks for nothing from this Firetower at all"
        );

        // **The pair that is the whole defect.** `only_without_a_password`
        // is what `api::invitations::invite` used to filter by, and it is a
        // strictly smaller set — `code` and `google` are in one and not the
        // other. A deployment standing either was refused an invitation to
        // an address it could in fact have got all the way in.
        let narrower: Vec<Way> = Way::EVERY
            .iter()
            .copied()
            .filter(|w| w.only_without_a_password())
            .collect();
        assert_eq!(narrower, vec![Way::CodeThenPassword]);
        assert!(
            can.iter().any(|w| !narrower.contains(w)),
            "if these ever become the same set again, the two questions have \
             collapsed and one of them is wrong"
        );

        // **`proves_email` is inert in that filter today, and this is what
        // says so rather than letting it read as covered.** Every way that
        // can be walked without a password happens to prove an address, so
        // deleting the term from
        // `SignIn::can_prove_an_address_with_no_password` changes no answer
        // and **no mutation of the product can redden it** — measured, as
        // arm S8. It is kept because it is a guard against a way that does
        // not exist yet: one that sets a first password with nothing
        // proving the address in front of it, which would hand somebody a
        // membership at an address nobody has demonstrated they hold.
        //
        // This assertion fails on the day that way is added, which is the
        // day the term starts doing work. Whoever sees it red should read
        // that predicate rather than delete this.
        for way in Way::EVERY {
            if !way.asks_for_a_password() {
                assert!(
                    way.proves_email(),
                    "{} can be walked with no password and proves no address. \
                     The `proves_email` term in \
                     `can_prove_an_address_with_no_password` is load-bearing \
                     from now on",
                    way.name()
                );
            }
        }
    }

    /// **Which ways prove an address, expressed over steps.** This is what
    /// `require_proven_email` is a statement about.
    #[test]
    fn a_way_proves_an_address_when_one_of_its_steps_does() {
        assert!(
            !Way::Password.proves_email(),
            "a password proves an account and says nothing about the address \
             written beside it"
        );
        assert!(Way::PasswordCode.proves_email());
        assert!(Way::Google.proves_email());
        assert!(
            Way::Code.proves_email(),
            "a code that came back out of a mailbox is a demonstration of \
             control over it, whatever else the way does or does not ask for"
        );

        // Which is the same question the steps answer, so a way added later
        // cannot disagree with this list.
        for way in Way::EVERY {
            assert_eq!(
                way.proves_email(),
                way.steps()
                    .iter()
                    .any(|s| matches!(s, Step::Code | Step::Google)),
                "{}",
                way.name()
            );
        }
    }

    /// A way is only offered if every one of its steps can be completed, and
    /// the refusal names the first step that cannot.
    #[test]
    fn a_way_is_completable_only_if_every_step_is() {
        let nothing = Reachable::default();
        assert!(Way::Password.completable(&nothing));
        assert!(!Way::PasswordCode.completable(&nothing));
        assert_eq!(Way::PasswordCode.blocked_by(&nothing), Some(Step::Code));
        assert_eq!(Way::Google.blocked_by(&nothing), Some(Step::Google));

        assert!(!Way::Code.completable(&nothing));
        assert_eq!(Way::Code.blocked_by(&nothing), Some(Step::Code));

        let with_mail = Reachable::with_mail();
        assert!(Way::PasswordCode.completable(&with_mail));
        assert_eq!(Way::PasswordCode.blocked_by(&with_mail), None);
        assert!(
            Way::Code.completable(&with_mail),
            "a bare code needs a relay and nothing else"
        );
        assert!(
            !Way::Google.completable(&with_mail),
            "a relay is not a registered Google client"
        );

        assert!(Way::EVERY.iter().all(|w| w.completable(&Reachable::all())));
    }

    /// **A way that is named before its handler exists is never offered.**
    ///
    /// This is the half of [`Way::completable`] that no real way can
    /// exercise any more: every arm of [`Way::implemented`] answers `true`
    /// in this build, so a test written over `Way::EVERY` cannot tell
    /// `implemented() && …` from `…` alone. Mutating the `&&` away passes
    /// every other assertion in this module.
    ///
    /// So the rule is driven where both of its inputs can be supplied. The
    /// state modelled is the one every way so far has passed through on its
    /// way in — named, canonical, storable, and with nothing on the server
    /// that can finish it — which `google` was in the release before this
    /// one and `code+password` was in the release before that.
    #[test]
    fn a_way_added_before_its_handler_is_never_offered() {
        let everything = Reachable::all();

        // A deployment with everything a way could need, running a build
        // that cannot finish it.
        assert!(
            !completable_when(false, &[Step::Google], &everything),
            "a registered client does not conjure a sign-in handler"
        );
        assert!(
            !completable_when(false, &[Step::Password], &everything),
            "and neither does a step that needs nothing at all — which is \
             the case a check written over `Reachable` alone would miss"
        );

        // The control, and without it every assertion above would pass
        // against a function that returned `false`.
        assert!(completable_when(true, &[Step::Google], &everything));
        assert!(completable_when(
            true,
            &[Step::Password],
            &Reachable::default()
        ));

        // And the other half still bites: implemented is a ceiling, not a
        // replacement.
        assert!(!completable_when(
            true,
            &[Step::Google],
            &Reachable::with_mail()
        ));
    }

    /// What this build can finish, and what the answer is a ceiling on.
    ///
    /// **Two ways of being unavailable, held apart.** `password+code` is
    /// implemented and may be unreachable — a deployment with no relay.
    /// `google` is reachable the moment somebody registers a client and is
    /// not implemented at all. Only the second is a fact about the binary,
    /// and only the second can never come right while a container is up.
    #[test]
    fn a_way_with_no_code_behind_it_is_never_completable() {
        assert!(Way::Password.implemented());
        assert!(
            Way::PasswordCode.implemented(),
            "the second step is wired on the server and drawn by both clients"
        );
        assert!(
            Way::CodeThenPassword.implemented(),
            "three endpoints on the server, and the address, code and password \
             steps on both clients"
        );
        assert!(
            Way::Code.implemented(),
            "two endpoints on the server, and one page on both clients"
        );
        assert!(
            Way::Google.implemented(),
            "`crate::oauth::google` is the exchange, and the button is on \
             the same page"
        );

        // **Every way this build knows, which is the state to notice.**
        // `google` was the last arm answering `false` and this release
        // wires it, so `implemented` is currently an identity and cannot
        // fail on any real way. `a_way_added_before_its_handler_is_never_
        // offered` is what holds the mechanism; this is what will go red
        // the day somebody adds a sixth way and forgets the arm.
        assert_eq!(Way::every_implemented(), Way::EVERY.to_vec());

        // **The ceiling, not a parallel rule**, asked of the one way that
        // still has an unmet need on a deployment with no Google client.
        assert!(
            !Way::Google.completable(&Reachable::with_mail()),
            "a relay is not a registered client"
        );
    }

    /// **A self-hosted installation is never offered a bare code**, which is
    /// the regression this whole release is shaped around.
    ///
    /// Signing in with an emailed code and nothing else turns mailbox access
    /// into account access for **every** account on the installation. That is
    /// the product on Firetower Cloud and it would be a door that appeared on
    /// somebody's screen because they upgraded.
    ///
    /// Three claims, and each one has to hold on its own:
    ///
    /// 1. **Silence does not stand it.** An installation that has configured
    ///    nothing permits what it always permitted.
    /// 2. **A working relay does not stand it.** `code+password` appears on
    ///    a self-hosted installation the day its relay is proved; this must
    ///    not come with it.
    /// 3. **The upgrade changes nothing.** What stands before this release
    ///    and after it is the same list.
    #[test]
    fn a_self_hosted_installation_is_not_offered_a_bare_code() {
        let (allowed, off) = plain();
        let untouched = Stored::default();

        assert!(
            !on_by_default(Way::Code),
            "`code` on by default is every account on every self-hosted \
             installation reachable by its mailbox, on upgrade, with nobody \
             asked"
        );
        assert!(
            !standing(allowed, off, &untouched).contains(&Way::Code),
            "a self-hoster who has configured nothing has it standing"
        );
        assert!(
            !effective(allowed, off, &untouched).contains(&Way::Code),
            "and the running process does not fall back into it either"
        );

        // A self-hosted installation with a proved relay, which is the one
        // that gains `code+password` and must not gain this.
        let offered: Vec<Way> = standing(allowed, off, &untouched)
            .into_iter()
            .filter(|w| w.completable(&Reachable::with_mail()))
            .collect();
        assert_eq!(
            offered,
            vec![Way::Password, Way::CodeThenPassword],
            "the relay buys the invited person's first sign-in and nothing \
             else"
        );

        // And with no relay, exactly what every installation did before any
        // of this existed.
        assert_eq!(
            standing(allowed, off, &untouched)
                .into_iter()
                .filter(|w| w.completable(&Reachable::default()))
                .collect::<Vec<_>>(),
            vec![Way::Password],
        );

        // **The control.** Every assertion above would pass against a build
        // where `Way::Code` did not exist or could never be stood at all,
        // which is not the claim: it is standable, by an operator who asks
        // for it.
        let hosted: &[Way] = &[Way::Code, Way::Google];
        assert_eq!(
            standing(Some(hosted), off, &untouched),
            vec![Way::Code, Way::Google],
            "the cloud's own allowlist has to work, or this test is \
             asserting that the feature was not built"
        );
        assert!(Way::Code.completable(&Reachable::with_mail()));
    }

    /// An administrator can permit it, and that is a decision rather than a
    /// default.
    ///
    /// The pair with the test above: *off unless asked for* is only a
    /// meaningful guarantee if asking works. `copy::a_code_is_a_whole_way_in`
    /// is what the pane says when they do.
    #[test]
    fn an_administrator_can_permit_a_bare_code_and_is_told_what_it_costs() {
        let (allowed, off) = plain();
        let asked = Stored::default().with(&Change {
            permit: vec![Way::Code],
            ..Default::default()
        });

        assert_eq!(asked.opinion(Way::Code), Some(true));
        assert_eq!(
            standing(allowed, off, &asked),
            vec![Way::Password, Way::CodeThenPassword, Way::Code],
            "permitting one way leaves the defaults beside it alone"
        );

        let said = super::super::copy::a_code_is_a_whole_way_in();
        assert!(said.contains("email"), "{said}");
        assert!(
            said.contains("password"),
            "it has to say what it does to the accounts that have one: {said}"
        );
    }

    /// The hole this ticket was asked to look at: an allowlist nobody can
    /// walk through.
    ///
    /// `FIRETOWER_AUTH_METHODS=google` parses, is spelt right, and describes
    /// a deployment that comes up and admits nobody. It is refused where the
    /// variable is read, at start-up, before the process has done anything.
    #[test]
    fn an_allowlist_of_ways_this_build_cannot_finish_is_refused() {
        // **`google` is no longer the example, because it is wired now.**
        // Every way this build knows is implemented, so there is no real
        // name that reaches this refusal — which is the same hole
        // `a_way_added_before_its_handler_is_never_offered` covers one
        // layer down, and it is said here rather than left as a test that
        // quietly stopped testing anything.
        //
        // What is still reachable, and is what an operator actually types,
        // is a name this build has never heard of.
        let unknown = format!(
            "{:#}",
            allowed_from_env(Some("passkey".into())).expect_err("not a way in")
        );
        assert!(
            unknown.contains("passkey") && unknown.contains("not a way in"),
            "{unknown}"
        );
        assert!(
            unknown.contains("code") && unknown.contains("password+code"),
            "the refusal has to say what the ways are: {unknown}"
        );

        // **The refusal itself, driven over its own argument.** The
        // condition is *nothing in the list is implemented*, and no list of
        // real names satisfies it any more, so the sentence is asserted
        // where it is built. `nothing_this_build_can_finish` is what
        // `allowed_from_env` raises.
        let said = super::super::copy::nothing_this_build_can_finish(&[Way::Google]);
        assert!(
            said.contains("google") && said.contains("nobody could sign in"),
            "the refusal has to say what would happen: {said}"
        );

        // **The control, and it is the half that decides this is a rule
        // rather than a ban on one word.** A list with a door in it comes
        // up — refusing to boot over one entry would shut a deployment
        // that is fine.
        let mixed = allowed_from_env(Some("password,google".into()))
            .expect("a list with a door in it comes up")
            .expect("named");
        assert_eq!(&*mixed, &[Way::Password, Way::Google]);

        // And the cloud's own, which is the list this release exists for.
        let cloud = allowed_from_env(Some("code,google".into()))
            .expect("the hosted deployment's allowlist")
            .expect("named");
        assert_eq!(&*cloud, &[Way::Code, Way::Google]);
    }

    /// Ways come back in one order whatever order they went in, with no
    /// repeats.
    #[test]
    fn ways_are_canonical_however_they_arrive() {
        assert_eq!(
            canonical([Way::Google, Way::Password, Way::Google]),
            vec![Way::Password, Way::Google]
        );
        assert_eq!(canonical([]), Vec::<Way>::new());
    }

    /// The environment, including the two refusals it can make.
    #[test]
    fn the_operators_allowlist_is_read_or_refused() {
        assert!(allowed_from_env(None).expect("unset is fine").is_none());
        assert!(allowed_from_env(Some("  ".into()))
            .expect("empty is unset")
            .is_none());

        let read = allowed_from_env(Some(" password+code , google ".into()))
            .expect("a list a hosted deployment sets")
            .expect("named");
        assert_eq!(&*read, &[Way::PasswordCode, Way::Google]);

        // **`password,code` is a real list now and no longer a typo.** It
        // used to be refused with *`code` is a step, not a way in*; what
        // reaches that refusal is a name this build does not know.
        let both = allowed_from_env(Some("password,code".into()))
            .expect("two ways, and a deployment may permit both")
            .expect("named");
        assert_eq!(&*both, &[Way::Password, Way::Code]);

        let misspelt =
            allowed_from_env(Some("password,password-code".into())).expect_err("not a way in");
        let said = format!("{misspelt:#}");
        assert!(
            said.contains("password+code") && said.contains("rather than two"),
            "the refusal has to say what the right spelling is: {said}"
        );
        assert!(
            said.contains("not `code`"),
            "and that the one-word name is a different way rather than a \
             short form of this one: {said}"
        );

        // Fail closed. A variable that parsed to nothing is a deployment that
        // thinks it has restricted sign-in and has described a door nobody
        // can open.
        assert!(allowed_from_env(Some(",,".into())).is_err());
    }

    /// A name a later release knows is skipped, not refused — a downgrade has
    /// to be recoverable.
    #[test]
    fn a_way_this_build_does_not_know_is_skipped() {
        assert_eq!(
            parse_stored(&["password".into(), "passkey".into()]),
            vec![Way::Password]
        );
    }
}
