//! What this deployment will accept, and who decided it.
//!
//! Two layers, in a fixed order, and the order is the whole design:
//!
//! 1. **The operator's allowlist**, from `FIRETOWER_AUTH_METHODS`, read before
//!    the database is open. What whoever runs the container permits.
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
//! ## Why this is swappable at all
//!
//! It was not. `Policy` was read from the environment once at start-up, before
//! the database opened, and `/bootstrap`'s `authModes` was a deliberate
//! immutable copy of it — so any way in configured in the database was
//! invisible to the door. [`Policy`] follows the in-house precedent of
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
///
/// Spelt as the specification spells it. `architecture.md` §2 sketched
/// `FIRETOWER_AUTH_METHODS_ALLOWED` alongside a minimum-factor count, and
/// `spec.md` §5 replaced both with this one name and this one mechanism.
pub const METHODS_ENV: &str = "FIRETOWER_AUTH_METHODS";

/// One way in, from first step to last.
///
/// **A way is a sequence, not a method, and that distinction is the feature.**
/// [`Way::PasswordCode`] is a single way meaning *a password, then a code
/// emailed to the address on the account*. It is not "password or code". A set
/// of interchangeable methods cannot say the difference, and reading it as one
/// is the mistake that has already been made once in this feature's history —
/// so there is no type here that can hold `password` and `code` as peers and
/// no name on the wire that splits in two. The whole sequence travels as one
/// token, in storage, in `/bootstrap` and in the interface.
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
    #[serde(rename = "google")]
    Google,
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
    /// Never the first step of anything. *No link and no code ever signs
    /// anybody in on its own* — signing in is a password and then a code, or
    /// Google — so there is no `Way` whose first step is this one.
    Code,
    Google,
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
            Step::Password => None,
            Step::Code => Some("a way to send mail"),
            Step::Google => Some("a registered Google client"),
        }
    }

    /// Whether what this step needs is here.
    fn reached(self, there: &Reachable) -> bool {
        match self {
            Step::Password => true,
            Step::Code => there.mail,
            Step::Google => there.google,
        }
    }
}

/// What this deployment has, for deciding which ways in can be completed.
///
/// **One struct and one rule, rather than a check per ticket.** T1 gates the
/// emailed code on a mail path, T4 will gate Google on a registered client,
/// and both are the same question — *can somebody actually finish this?* —
/// asked of a different step. Written separately they would be three ad-hoc
/// checks in three tickets, which is how `auth_modes` ends up honest about one
/// way in and lying about another.
#[derive(Debug, Clone, Copy, Default)]
pub struct Reachable {
    /// Whether mail can be relied on: configured **and** proven by a test
    /// send that got through. A relay that looks right and delivers nothing
    /// is a locked door on a deployment whose sequence needs a code.
    pub mail: bool,
    /// Whether there is a Google application registered for this
    /// installation.
    pub google: bool,
}

impl Reachable {
    /// What this deployment can complete, right now.
    ///
    /// **The only place either question is answered**, so adding a provider
    /// is one arm here rather than a new check wherever ways in are listed.
    ///
    /// Each arm is its own function, and each has a test that drives the real
    /// thing rather than the field. That is not tidiness: this function
    /// shipped with `mail` hardcoded `true` and T1's call in a comment, and
    /// nothing failed — because every test set the field directly, so no
    /// assertion anywhere said the arm was *read*. QA found it by driving a
    /// stack with no relay and watching `password+code` be advertised anyway.
    /// A hardcoded arm is invisible to a test that supplies its own value.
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
}

/// Whether mail can be relied on: configured **and** proved by a test send.
///
/// `mail::available`'s own doc comment named this caller before either half
/// existed — *"what a later ticket asks before offering a method that needs
/// mail, so the door never draws a control that cannot work"*.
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
/// **`false`, and knowably so.** There is no registered-client table, no
/// ID-token validation and no code path that could complete a Google sign-in
/// anywhere in this build, so answering anything else would advertise a button
/// that does nothing. T4 replaces the body; the tests either side of it are
/// what say the arm is read.
async fn google_client_registered(_state: &crate::AppState) -> bool {
    false
}

impl Way {
    /// Every way this build knows, in the order a door should offer them.
    ///
    /// Canonical rather than cosmetic: it is the order `/bootstrap` reports
    /// and the order the interface lists, so the answer never depends on how
    /// somebody happened to type an environment variable or on what order a
    /// `text[]` came back in.
    ///
    /// Password-bearing first, because a deployment that has a password is a
    /// deployment where the password form is the thing somebody came to use;
    /// the single-step alternatives follow it.
    pub const EVERY: &'static [Way] = &[Way::Password, Way::PasswordCode, Way::Google];

    /// The one name for this way, everywhere.
    pub const fn name(self) -> &'static str {
        match self {
            Way::Password => "password",
            Way::PasswordCode => "password+code",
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
            Way::Google => &[Step::Google],
        }
    }

    /// Whether a password is the first thing this way asks for.
    ///
    /// Asked by the interface, which draws one password form for however many
    /// password-bearing ways are permitted. Deliberately not `contains
    /// Step::Password` spelt at the call site: that spelling invites
    /// `contains Step::Code` beside it, and the pair of them is the set model.
    pub fn starts_with_password(self) -> bool {
        self.steps().first() == Some(&Step::Password)
    }

    /// Whether somebody could actually finish this way in.
    ///
    /// **A way is advertised only if it can be completed**, and a way is
    /// completable only if every one of its steps is. That is the whole rule,
    /// and expressing it over [`Step`] rather than over `Way` is what makes it
    /// general: `password+code` is gated on a mail path without this function
    /// ever naming mail, and a provider added later is one arm of
    /// [`Step::reached`].
    ///
    /// Deliberately **not** `needs_mail`, which this replaces. That spelling
    /// answered "is this one of mine" for the mail subsystem and invited a
    /// `needs_google` beside it — two predicates that between them would have
    /// to agree with this one.
    pub fn completable(self, there: &Reachable) -> bool {
        self.steps().iter().all(|s| s.reached(there))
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

/// Put ways into [`Way::EVERY`]'s order, with no repeats.
pub fn canonical(ways: impl IntoIterator<Item = Way>) -> Vec<Way> {
    let asked: Vec<Way> = ways.into_iter().collect();
    Way::EVERY
        .iter()
        .copied()
        .filter(|w| asked.contains(w))
        .collect()
}

/// What the operator fixed, read from the environment before anything else.
///
/// Separate from [`Policy`] because it is read before the database is open —
/// it is the check that can refuse to start, and it should refuse before the
/// process has done anything. Cheap to clone and holds no connection.
#[derive(Clone, Debug)]
pub struct Floor {
    /// True when `FIRETOWER_AUTH=none`. Sessions are then not consulted.
    pub(crate) disabled: bool,
    /// Which ways the operator permits, where they named any.
    ///
    /// `None` is "they named none", which is *every* way rather than no way.
    /// Never `Some(empty)` — [`load`] refuses a variable that is set to
    /// nothing usable rather than reading it as a locked door.
    allowed: Option<Arc<[Way]>>,
}

impl Floor {
    /// Nothing is asked of anybody. Only reachable by asking for it.
    pub fn open() -> Self {
        Self {
            disabled: true,
            allowed: None,
        }
    }

    /// Whether anything at all stands in front of the API.
    ///
    /// The one question start-up asks before binding an address the rest of
    /// the world can reach.
    pub fn is_open(&self) -> bool {
        self.disabled
    }

    /// Which ways the operator permits, where they named any.
    ///
    /// The interface reads this to know whether to say so: a pane that drew
    /// *not on its own* with no allowlist set would be explaining a
    /// constraint nobody had imposed.
    pub fn allowed(&self) -> Option<&[Way]> {
        self.allowed.as_deref()
    }
}

/// Read the operator's half from the environment.
pub fn load() -> Result<Floor> {
    let allowed = match std::env::var(METHODS_ENV) {
        Ok(list) if !list.trim().is_empty() => {
            let ways = list
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|name| {
                    Way::parse(name).with_context(|| {
                        format!(
                            "{METHODS_ENV}: `{name}` is not a way in. The ways are {}. \
                             `password+code` is one entry — a password and then an emailed \
                             code — rather than two.",
                            Way::EVERY
                                .iter()
                                .map(|w| w.name())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    })
                })
                .collect::<Result<Vec<Way>>>()?;

            // Fail closed, the way a header trusted from nowhere already does
            // below. A variable that parsed to nothing is a deployment that
            // thinks it has restricted sign-in and has instead described a
            // door nobody can open.
            if ways.is_empty() {
                bail!("{METHODS_ENV} is set and names no way in. Unset it to permit all of them.");
            }
            Some(Arc::from(canonical(ways)))
        }
        _ => None,
    };

    let disabled = matches!(
        std::env::var(super::MODE_ENV).map(|v| v.trim().to_ascii_lowercase()),
        Ok(ref v) if v == "none" || v == "off" || v == "disabled"
    );

    Ok(Floor { disabled, allowed })
}

/// The `auth_policy` row, as the administrator last wrote it.
///
/// Held behind one `Arc` and replaced whole — see [`Policy`].
///
/// **An opinion per way, not one exclusive set.** A way in neither list has no
/// opinion recorded, and the default decides. That third state is what lets a
/// write name one way without disturbing another, which is what makes the
/// whole-set write QA found unrepresentable rather than merely corrected — see
/// the migration `20261129160000_auth_policy_per_way`.
#[derive(Debug, Clone, Default)]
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
    pub require_proven_email: bool,
    pub google_domains: Arc<[String]>,
    /// In hours. `None` is the built-in lifetime. Stored and not yet read —
    /// see the migration.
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
///   every installation did before any of this existed.
/// - **An allowlist** — everything it permits. A freshly provisioned hosted
///   container is signed into before its administrator has opened a screen,
///   and the default is never written into the row to achieve it. An operator
///   who names a list has already made the choice an administrator would
///   otherwise have to repeat.
///
/// If that leaves nothing, the allowlist wins and says so. Reachable only by
/// an operator changing `FIRETOWER_AUTH_METHODS` under a running deployment —
/// the write path refuses to *create* it — and the alternative was refusing to
/// start, which would brick the container at the moment the operator is least
/// able to get in and undo it.
pub fn effective(floor: &Floor, stored: &Stored) -> Vec<Way> {
    let standing = standing(floor, stored);
    if !standing.is_empty() || floor.disabled {
        return standing;
    }

    let ceiling: &[Way] = floor.allowed.as_deref().unwrap_or(Way::EVERY);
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
pub fn standing(floor: &Floor, stored: &Stored) -> Vec<Way> {
    // Nothing stands in front of this Firetower, so there is no way in to
    // describe. `modes` answers `open` for this and the gate admits from
    // loopback alone.
    if floor.disabled {
        return Vec::new();
    }

    let ceiling: &[Way] = floor.allowed.as_deref().unwrap_or(Way::EVERY);
    let narrowed = floor.allowed.is_some();

    canonical(ceiling.iter().copied().filter(|w| {
        stored
            .opinion(*w)
            .unwrap_or(if narrowed { true } else { *w == Way::Password })
    }))
}

fn names(ways: &[Way]) -> String {
    ways.iter().map(|w| w.name()).collect::<Vec<_>>().join(", ")
}

/// What the deployment will accept, now — and after the next write, without a
/// restart.
///
/// Cloned freely: the stored half is one `Arc` behind one lock, and
/// [`Policy::choose`] replaces it rather than editing it. That is
/// [`crate::providers::Connections`]'s shape, down to the write path being the
/// only thing that refreshes the cache, and it is deliberately not an
/// improvement on it — one cache pattern in this codebase is worth more than
/// two good ones.
#[derive(Clone)]
pub struct Policy {
    floor: Floor,
    pool: sqlx::PgPool,
    stored: Arc<tokio::sync::RwLock<Arc<Stored>>>,
}

impl Policy {
    pub fn new(floor: Floor, pool: sqlx::PgPool) -> Self {
        Self {
            floor,
            pool,
            stored: Arc::new(tokio::sync::RwLock::new(Arc::new(Stored::default()))),
        }
    }

    /// A policy that asks for nothing of anybody.
    ///
    /// For a fixture that needs an `AppState` and never goes near the door,
    /// and for `FIRETOWER_AUTH=none`. It does not read the row — an open
    /// deployment has no way in to describe — so it is also the one
    /// constructor that cannot fail.
    pub fn open(pool: sqlx::PgPool) -> Self {
        Self::new(Floor::open(), pool)
    }

    /// Made and filled in one step.
    ///
    /// The migration guarantees the row is there, so a failure here is a
    /// database that cannot be read at all — which start-up would rather hear
    /// about now than the door would at the first knock.
    pub async fn opened(floor: Floor, pool: sqlx::PgPool) -> Result<Self> {
        let it = Self::new(floor, pool);
        it.refresh().await?;
        Ok(it)
    }

    /// Read the row and replace the cached value.
    pub async fn refresh(&self) -> Result<()> {
        let stored = self.read().await?;
        *self.stored.write().await = Arc::new(stored);
        Ok(())
    }

    async fn read(&self) -> Result<Stored> {
        use sqlx::Row;

        let row = sqlx::query(
            "SELECT ways, ways_forbidden, require_proven_email, google_domains,
                    session_hours, updated_by, updated_at
               FROM auth_policy
              WHERE singleton",
        )
        .fetch_optional(&self.pool)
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
    pub fn floor(&self) -> &Floor {
        &self.floor
    }

    /// The administrator's half, as last read.
    pub async fn stored(&self) -> Arc<Stored> {
        self.stored.read().await.clone()
    }

    /// Which ways in are accepted, right now.
    pub async fn ways(&self) -> Vec<Way> {
        let stored = self.stored().await;
        effective(&self.floor, &stored)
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
    /// `modes` and [`Policy::ways`]: `ways` is what policy permits, and the
    /// pane shows that so an administrator sees their own decision; this is
    /// what the door can offer, and it is what the clients render.
    pub async fn modes(&self, there: &Reachable) -> Vec<&'static str> {
        if self.floor.disabled {
            return vec!["open"];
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
        // an unfinishable way is what QA found: a door that asks for a
        // password and then a code that can never be sent, with nothing else
        // offered, locks every account out at once. A way the administrator
        // narrowed away but the operator still allows is at least a door
        // somebody can walk through, and it is loud.
        let ceiling: &[Way] = self.floor.allowed.as_deref().unwrap_or(Way::EVERY);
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
    /// **`spec.md` §2 A3** — *a deployment whose only permitted sequence
    /// requires mail, with no mail available, fails to start rather than
    /// booting into a locked door.* It belongs here rather than beside the
    /// mail subsystem because the question is about policy and only this
    /// module can answer it; `Reachable` is the half the mail subsystem owns.
    ///
    /// Said at boot, where an operator reads it while deploying, rather than
    /// discovered by the first person who tries to sign in.
    pub async fn locked_out(&self, there: &Reachable) -> Option<Vec<(Way, Step)>> {
        if self.floor.disabled {
            return None;
        }
        let ceiling: &[Way] = self.floor.allowed.as_deref().unwrap_or(Way::EVERY);
        // The ceiling rather than what is standing, because the fallback in
        // `modes` will reach for the ceiling — so a deployment is only
        // genuinely shut if nothing the operator permits can be finished
        // either.
        let blocked: Vec<(Way, Step)> = canonical(ceiling.iter().copied())
            .into_iter()
            .filter_map(|w| w.blocked_by(there).map(|s| (w, s)))
            .collect();
        (blocked.len() == ceiling.len()).then_some(blocked)
    }

    /// Which permitted ways can be completed, and which cannot.
    ///
    /// For the write path, which refuses a policy nobody could use.
    pub async fn unusable(&self, there: &Reachable) -> Vec<(Way, Step)> {
        self.ways()
            .await
            .into_iter()
            .filter_map(|w| w.blocked_by(there).map(|s| (w, s)))
            .collect()
    }

    /// In words, for the log line at start-up.
    pub async fn describe(&self) -> String {
        if self.floor.disabled {
            return "nothing — anyone who can reach the port is in".to_string();
        }
        let said = names(&self.ways().await);
        match self.floor.allowed() {
            Some(_) => format!("{said} (limited by {METHODS_ENV})"),
            None => said,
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
    /// silently overwriting the other — which the whole-set write it replaces
    /// could not offer.
    ///
    /// **Not where the allowlist is enforced.** That is the handler's,
    /// because a refusal needs an `ApiError` with a code the interface can
    /// switch on, and because `docs/which-surface.md` is explicit that the
    /// surface rule is not a security boundary. See
    /// `api::auth::change_sign_in_policy`.
    pub async fn apply(&self, change: &Change, by: Option<&str>) -> Result<()> {
        use sqlx::Row;

        let mut tx = self
            .pool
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
        let names =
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
        .bind(names(&next.permitted))
        .bind(names(&next.forbidden))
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
/// **A change, not a replacement, and that is the whole fix for a defect QA
/// reproduced.** The pane is shown the *effective* policy — already narrowed
/// by the operator's allowlist — so a whole-set write from it folded the
/// allowlist into storage: toggling Google on a narrowed deployment deleted
/// `password` from the row, invisibly, until the variable left the container.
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

/// Floors for tests elsewhere in the crate, which cannot reach the fields.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// A password and nothing else: every installation before any of this
    /// existed, and the gate's ordinary case.
    pub fn signing_in() -> Floor {
        Floor {
            disabled: false,
            allowed: None,
        }
    }

    /// An operator who has named what they permit.
    pub fn permitting(ways: &[Way]) -> Floor {
        Floor {
            disabled: false,
            allowed: Some(Arc::from(canonical(ways.iter().copied()))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor(allowed: Option<&[Way]>) -> Floor {
        match allowed {
            Some(ways) => testing::permitting(ways),
            None => testing::signing_in(),
        }
    }

    /// An administrator who has said yes to these and no to the rest, which
    /// is what the old exclusive-set row meant.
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

    /// **The whole point of the type.** A way is one token however it travels,
    /// so nothing downstream can split `password+code` into two choices.
    #[test]
    fn a_sequence_is_one_name_and_survives_a_round_trip() {
        for way in Way::EVERY {
            assert_eq!(Way::parse(way.name()), Some(*way));
            let json = serde_json::to_string(way).unwrap();
            assert_eq!(json, format!("\"{}\"", way.name()));
            assert_eq!(serde_json::from_str::<Way>(&json).unwrap(), *way);
        }
        assert_eq!(Way::parse("password+code"), Some(Way::PasswordCode));
        // The two spellings that would mean the sequence had been split.
        assert_eq!(Way::parse("code"), None, "a code is a step, never a way in");
        assert_eq!(Way::parse("password,code"), None);
        assert_eq!(Way::parse("password+google"), None);
    }

    /// And the order is readable, which is what makes it a sequence rather
    /// than a pair.
    #[test]
    fn password_then_code_is_in_that_order() {
        assert_eq!(
            Way::PasswordCode.steps(),
            &[Step::Password, Step::Code],
            "a password, and then a code"
        );
        assert!(Way::PasswordCode.starts_with_password());
        assert!(!Way::Google.starts_with_password());
    }

    /// D5. A self-hoster who sets nothing gets exactly what they have today.
    #[test]
    fn no_allowlist_and_no_choice_is_todays_behaviour() {
        assert_eq!(
            effective(&floor(None), &Stored::default()),
            vec![Way::Password]
        );
    }

    /// And may still permit password on its own, which is the other half of
    /// D5 — their VPN is not ours to take a decision about.
    #[test]
    fn no_allowlist_permits_password_alone() {
        assert_eq!(
            effective(&floor(None), &chose(&[Way::Password])),
            vec![Way::Password]
        );
    }

    /// A hosted container boots usable before its administrator has opened a
    /// screen: no choice yet means whatever the operator permits.
    #[test]
    fn an_allowlist_with_no_choice_is_the_allowlist() {
        let hosted = floor(Some(&[Way::PasswordCode, Way::Google]));
        assert_eq!(
            effective(&hosted, &Stored::default()),
            vec![Way::PasswordCode, Way::Google]
        );
    }

    /// D2, in the layer the handler and the pane both read.
    #[test]
    fn the_allowlist_narrows_a_choice_and_password_alone_falls_out() {
        let hosted = floor(Some(&[Way::PasswordCode, Way::Google]));
        assert_eq!(
            effective(
                &hosted,
                &chose(&[Way::Password, Way::PasswordCode, Way::Google])
            ),
            vec![Way::PasswordCode, Way::Google],
            "password on its own is not permitted here; password-then-code is"
        );
    }

    /// The floor is never folded into the stored row, so taking it out of the
    /// environment takes it out of behaviour — with the same row in place.
    #[test]
    fn removing_the_allowlist_restores_what_the_administrator_chose() {
        let chosen = chose(&[Way::Password, Way::PasswordCode, Way::Google]);
        assert_eq!(
            effective(&floor(Some(&[Way::PasswordCode])), &chosen),
            vec![Way::PasswordCode]
        );
        assert_eq!(
            effective(&floor(None), &chosen),
            vec![Way::Password, Way::PasswordCode, Way::Google],
            "the row was never rewritten, so the floor leaving restores it whole"
        );
    }

    /// Case 3. Loud, and not a locked door.
    #[test]
    fn a_choice_the_allowlist_no_longer_permits_falls_back_to_the_allowlist() {
        let tightened = floor(Some(&[Way::Google]));
        assert_eq!(
            effective(&tightened, &chose(&[Way::Password])),
            vec![Way::Google],
            "tightening the allowlist under a running deployment must not brick it"
        );
    }

    /// Never empty for a deployment that asks anything of anybody — which is
    /// what stops the door drawing a form for a way nobody may use.
    #[test]
    fn there_is_always_a_way_in() {
        let choices: [Option<Vec<Way>>; 6] = [
            None,
            Some(vec![Way::Password]),
            Some(vec![Way::PasswordCode]),
            Some(vec![Way::Password, Way::PasswordCode]),
            Some(vec![Way::PasswordCode, Way::Google]),
            Some(vec![]),
        ];
        let floors = [
            None,
            Some(vec![Way::Password]),
            Some(vec![Way::PasswordCode, Way::Google]),
            Some(Way::EVERY.to_vec()),
        ];
        for f in &floors {
            for c in &choices {
                let stored = match c.as_deref() {
                    Some(ways) => chose(ways),
                    None => Stored::default(),
                };
                assert!(
                    !effective(&floor(f.as_deref()), &stored).is_empty(),
                    "floor {f:?} and choice {c:?} left no way in"
                );
            }
        }
    }

    /// Order comes from [`Way::EVERY`], not from the caller, so two
    /// deployments configured the same way draw the same door.
    #[test]
    fn the_order_is_ours_rather_than_the_variables() {
        assert_eq!(
            canonical([Way::Google, Way::PasswordCode, Way::Password]),
            vec![Way::Password, Way::PasswordCode, Way::Google]
        );
        assert_eq!(canonical([Way::Google, Way::Google]), vec![Way::Google]);
    }

    /// D8, as a test rather than a grep. `proxy` was a way in and is not a
    /// name this build can produce, parse or store.
    #[test]
    fn nothing_is_told_about_a_proxy() {
        assert_eq!(Way::parse("proxy"), None);
        for way in Way::EVERY {
            assert_ne!(way.name(), "proxy");
        }
        for f in [None, Some(&[Way::PasswordCode][..])] {
            for c in [None, Some(&[Way::Password][..])] {
                let stored = match c {
                    Some(ways) => chose(ways),
                    None => Stored::default(),
                };
                assert!(!effective(&floor(f), &stored)
                    .iter()
                    .any(|w| w.name() == "proxy"));
            }
        }
    }

    // ── A way is advertised only if it can be completed ───────────────

    /// **The rule, and it is over steps rather than over ways.** That is what
    /// makes `password+code` gated on mail without the rule naming mail, and
    /// what makes a provider added later one arm rather than a fourth check.
    #[test]
    fn a_way_is_completable_only_if_every_step_of_it_is() {
        let nothing = Reachable::default();
        let mail_only = Reachable {
            mail: true,
            google: false,
        };

        // A password is kept here and needs nothing, on any deployment.
        for there in [nothing, mail_only, Reachable::all()] {
            assert!(Way::Password.completable(&there));
            assert_eq!(Way::Password.blocked_by(&there), None);
        }

        // The second step is what gates the sequence.
        assert!(!Way::PasswordCode.completable(&nothing));
        assert_eq!(Way::PasswordCode.blocked_by(&nothing), Some(Step::Code));
        assert!(Way::PasswordCode.completable(&mail_only));

        assert!(!Way::Google.completable(&mail_only));
        assert_eq!(Way::Google.blocked_by(&mail_only), Some(Step::Google));
        assert!(Way::Google.completable(&Reachable::all()));
    }

    /// And the blocked step says what is missing, because a refusal that does
    /// not is one somebody can only guess their way out of.
    #[test]
    fn a_blocked_step_says_what_it_needs() {
        assert_eq!(Step::Password.needs(), None);
        assert_eq!(Step::Code.needs(), Some("a way to send mail"));
        assert_eq!(Step::Google.needs(), Some("a registered Google client"));
    }

    /// **The defect this closes.** A hosted instance permits Google from its
    /// first boot, because that is what the operator allowlist says — and
    /// until there is a client to sign in with, advertising it would draw a
    /// button that does nothing.
    #[tokio::test]
    async fn a_permitted_way_that_cannot_be_finished_is_not_advertised() {
        let hosted = testing::permitting(&[Way::PasswordCode, Way::Google]);
        let (_db, policy) = opened(hosted).await;

        assert_eq!(
            policy.ways().await,
            vec![Way::PasswordCode, Way::Google],
            "both are permitted, which is the administrator's half"
        );

        assert_eq!(
            policy
                .modes(&Reachable {
                    mail: true,
                    google: false
                })
                .await,
            vec!["password+code"],
            "and only one of them can be walked through"
        );

        // Both, once there is a client.
        assert_eq!(
            policy.modes(&Reachable::all()).await,
            vec!["password+code", "google"]
        );
    }

    /// **Permitted is a larger question than advertised, and the two are
    /// reported separately on purpose.** The pane shows what the
    /// administrator chose; the door shows what it can offer. Collapsing them
    /// would leave a pane unable to say *you permitted this and it needs
    /// mail*.
    #[tokio::test]
    async fn what_is_permitted_is_not_narrowed_by_what_is_reachable() {
        let (_db, policy) = opened(testing::signing_in()).await;
        policy
            .apply(
                &Change {
                    permit: vec![Way::Password, Way::PasswordCode],
                    forbid: vec![Way::Google],
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap();

        let no_mail = Reachable::default();
        assert_eq!(
            policy.ways().await,
            vec![Way::Password, Way::PasswordCode],
            "both are still policy"
        );
        assert_eq!(
            policy.modes(&no_mail).await,
            vec!["password"],
            "and the door offers the one that works"
        );
        assert_eq!(
            policy.unusable(&no_mail).await,
            vec![(Way::PasswordCode, Step::Code)]
        );
    }

    /// Nothing completable is reported rather than hidden, and the door is
    /// told what is permitted anyway.
    ///
    /// An empty `auth_modes` is not a smaller answer, it is no answer: the
    /// clients fall through to drawing a password form, and that guess is the
    /// one thing `/bootstrap` exists to stop. The write path refuses to
    /// *create* this state, so it only happens when something a policy
    /// depended on went away under a running process.
    #[tokio::test]
    async fn a_policy_nothing_can_complete_still_tells_the_door_something() {
        let (_db, policy) = opened(testing::permitting(&[Way::Google])).await;
        assert_eq!(policy.ways().await, vec![Way::Google]);
        assert_eq!(
            policy.modes(&Reachable::default()).await,
            vec!["google"],
            "offering a way that fails beats offering nothing to draw"
        );
    }

    /// Open is answered before any of this: there is no way in to complete.
    #[tokio::test]
    async fn an_open_deployment_is_not_asked_what_it_can_complete() {
        let (_db, policy) = opened(Floor::open()).await;
        assert_eq!(policy.modes(&Reachable::default()).await, vec!["open"]);
    }

    /// An open deployment describes no way in: there is nothing to ask for.
    #[test]
    fn open_asks_for_nothing() {
        let open = Floor::open();
        assert!(open.is_open());
        assert!(effective(&open, &Stored::default()).is_empty());
    }

    // ── Against a real database ───────────────────────────────────────
    //
    // The three above are the rule; these are the cache. What `effective`
    // decides is worthless if the value it decides over is a start-up
    // snapshot, which is exactly what this feature exists to stop being
    // true.

    async fn opened(floor: Floor) -> (crate::db::Db, Policy) {
        let db = crate::db::Db::open_for_test().await.unwrap();
        let policy = Policy::opened(floor, db.pool().clone()).await.unwrap();
        (db, policy)
    }

    /// **D1, at the layer the door reads.** A write changes what `modes`
    /// answers, in the same process, with nothing restarted.
    #[tokio::test]
    async fn a_write_changes_what_the_door_is_told_with_no_restart() {
        let (_db, policy) = opened(testing::signing_in()).await;

        assert_eq!(
            policy.modes(&Reachable::all()).await,
            vec!["password"],
            "the seeded row"
        );

        // A real id, because `updated_by` is a foreign key: who changed the
        // way everybody signs in is not a string somebody can make up.
        let admin = crate::accounts::Accounts::new(_db.pool().clone())
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();

        policy
            .apply(
                &Change {
                    permit: vec![Way::PasswordCode, Way::Google],
                    forbid: vec![Way::Password],
                    require_proven_email: Some(true),
                    google_domains: Some(vec!["westlabs.com".to_string()]),
                },
                Some(admin.id.as_str()),
            )
            .await
            .unwrap();

        assert_eq!(
            policy.modes(&Reachable::all()).await,
            vec!["password+code", "google"]
        );
        let stored = policy.stored().await;
        assert!(stored.require_proven_email);
        assert_eq!(&*stored.google_domains, ["westlabs.com".to_string()]);
        assert_eq!(stored.updated_by.as_deref(), Some(admin.id.as_str()));
        assert!(stored.updated_at.is_some());
    }

    /// The cache is replaced rather than edited, so a reader that took a copy
    /// before the write is looking at a whole old policy rather than at a
    /// half-written one.
    ///
    /// `Connections`'s property, asserted here because this is the second
    /// place in the codebase to have it and the pattern is the point.
    #[tokio::test]
    async fn a_reader_holding_the_old_value_still_sees_a_whole_one() {
        let (_db, policy) = opened(testing::signing_in()).await;
        let before = policy.stored().await;

        policy
            .apply(
                &Change {
                    permit: vec![Way::Google],
                    forbid: vec![Way::Password, Way::PasswordCode],
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap();

        assert!(
            before.permitted.is_empty(),
            "the copy taken first is untouched"
        );
        assert_eq!(policy.ways().await, vec![Way::Google]);
        assert!(!Arc::ptr_eq(&before, &policy.stored().await));
    }

    /// **The floor is never written down.** The row holds what the
    /// administrator asked for, whole, and the narrowing happens on the way
    /// out — which is what makes removing the allowlist from the environment
    /// remove it from behaviour.
    #[tokio::test]
    async fn the_stored_row_keeps_the_whole_choice_and_not_the_intersection() {
        let allowed = [Way::PasswordCode, Way::Google];
        let (db, policy) = opened(testing::permitting(&allowed)).await;

        policy
            .apply(
                &Change {
                    permit: vec![Way::Password, Way::PasswordCode],
                    forbid: vec![Way::Google],
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap();

        // Narrowed on the way out.
        assert_eq!(policy.ways().await, vec![Way::PasswordCode]);
        // And whole in the row.
        assert_eq!(
            &*policy.stored().await.permitted,
            &[Way::Password, Way::PasswordCode][..],
        );

        // So the same row, read by a process the operator has untightened,
        // gives the administrator their choice back.
        let untightened = Policy::opened(testing::signing_in(), db.pool().clone())
            .await
            .unwrap();
        assert_eq!(
            untightened.ways().await,
            vec![Way::Password, Way::PasswordCode]
        );
    }

    /// A row written by a newer build is read for what this one understands
    /// rather than refused, so a downgrade is recoverable.
    #[test]
    fn a_way_this_build_does_not_know_is_skipped() {
        assert_eq!(
            parse_stored(&[
                "password+code".to_string(),
                "webauthn".to_string(),
                "google".to_string()
            ]),
            vec![Way::PasswordCode, Way::Google]
        );
    }
}
