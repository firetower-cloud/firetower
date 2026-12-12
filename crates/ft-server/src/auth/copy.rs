//! Every string a person reads out of the sign-in path, in one file.
//!
//! Here rather than beside the handler that returns it, for the reason the
//! engineering brief gives: copy is reviewed and replaced as a set, and copy
//! scattered through handlers is copy nobody can read as copy. `mail::copy`
//! is the same file for the mail path and the precedent for this one.
//!
//! **Two audiences, and they are kept apart.** The first half is read by
//! somebody trying to get in, who may have no idea how this deployment is
//! configured and cannot be told to go and fix it. The second is read by an
//! administrator in the Sign-in pane, who can — so those name the setting,
//! the variable and the role.
//!
//! The message a code arrives in is in `mail::copy`, with the rest of what
//! this Firetower sends.

use super::policy::{Step, Way};

/* ── Read by somebody signing in ──────────────────────────────────────── */

/// A code asked for by an account with no address to send it to.
///
/// Reachable on a self-hosted install whose first administrator came from
/// `ADMIN_USERNAME`/`ADMIN_INITIAL_PASSWORD` and was never asked for an
/// address. It names who can fix it, because the person reading it cannot:
/// they are not signed in, and `PUT /auth/email` is behind the door they are
/// standing at.
///
/// **It says the password still works, because it does.** `api::auth::login`
/// admits an account with no address rather than refusing one it cannot send
/// a code to — otherwise this message would be a dead end on the one account
/// that could add the address. A client that falls back from here to
/// `POST /auth/login` gets in; so does one that never came here.
pub const NO_ADDRESS_TO_SEND_TO: &str =
    "This account has no email address, so no code can be sent. Your password \
     alone will sign you in until an administrator adds one.";

/// The relay refused, or was unreachable.
///
/// **The transport's own error is not in here.** `535 5.7.8 Error:
/// authentication failed` is worth everything to the administrator reading
/// the log and nothing to the person at the door, and it describes a server
/// they have no access to. The log line beside this carries it verbatim.
pub const COULD_NOT_SEND: &str =
    "The code could not be sent. This Firetower's mail server is not working. \
     Tell an administrator.";

/// More codes than one window allows.
///
/// The same shape as the password lockout's message beside it, deliberately:
/// two speed bumps on one door should not read as two different kinds of
/// problem.
pub const TOO_MANY_CODES: &str = "Too many codes sent. Wait a few minutes and try again.";

/// A code that does not match, with guesses left.
pub const WRONG_CODE: &str = "That isn't the code that was sent.";

/// The last guess.
///
/// Says what to do rather than how long to wait, because starting again is
/// the remedy and it works immediately: the account is not shut.
pub const OUT_OF_GUESSES: &str = "Too many wrong codes. Enter your password again for a new one.";

/// A code past its ten minutes.
pub const CODE_EXPIRED: &str = "That code has expired. Enter your password again for a new one.";

/// A challenge this process does not know about.
///
/// Four causes and one sentence: never existed, already used, replaced by a
/// newer code, or lost to a restart. They are indistinguishable from the
/// outside and the remedy is the same for all four, so naming them would be
/// four ways of saying "start again".
pub const CHALLENGE_UNKNOWN: &str = "This sign-in has expired. Enter your password again.";

/// A password sent to `POST /auth/login` on a deployment that asks for a code.
///
/// Reached by a client too old to know about the second step. It says what
/// the deployment wants rather than naming an endpoint, because a person
/// reads this too.
pub const NEEDS_A_CODE: &str =
    "This Firetower sends a sign-in code by email. Update Firetower on this device to sign in.";

/// A code asked for on a deployment that does not send them.
///
/// Reached by a client that did not read `/bootstrap`, or by one whose
/// deployment changed under it. Says what this Firetower does rather than
/// what the caller did wrong, because the second is not actionable.
pub const NO_CODE_NEEDED: &str = "This Firetower signs in with a password. There is no code.";

/// Where a code went, with enough of the address hidden to be worth hiding.
///
/// **The first character and the domain.** The question somebody is asking is
/// *did it go where I think it did* — a wrong domain is the common mistake
/// and the first letter settles which of two accounts it was. The rest is
/// withheld because this is shown to whoever got the password right, who is
/// not necessarily the owner of the mailbox.
pub fn sent_to(address: &str) -> String {
    match address.split_once('@') {
        Some((local, domain)) => {
            let first: String = local.chars().take(1).collect();
            format!("{first}•••@{domain}")
        }
        // Not an address. `set_email` will not store one of these, so this is
        // a row somebody wrote by hand; it is masked completely rather than
        // shown.
        None => "•••".to_string(),
    }
}

/* ── Read by somebody setting up an invited account ───────────────────── */
//
// `code+password`, which is the one way in that asks for nothing before the
// code. Three of the four below are written for a person who has never seen
// this product and has one email in front of them, and the fourth is for an
// operator.
//
// **Two of them cover several states on purpose**, which is the opposite of
// what the four refusals above do. There the caller had already got a
// password right, so naming the exact problem told them nothing they could
// not already work out. Here the caller has proved nothing, and a refusal
// that varied with what was found would tell anybody who can reach the port
// which addresses have been invited to this Firetower.
// `invitations::copy::NOT_OUTSTANDING` is the established shape and says
// why.

/// A code that will not open a first sign-in.
///
/// **Seven states, one sentence**: no account at that address, an account
/// that already has a password, an account switched off, no live code, a
/// code that expired, a wrong code, and a wrong code that was the last
/// guess.
///
/// They are one sentence because the remedy is one remedy. Everything here
/// is fixed by asking for another code, the control that does it is on the
/// same screen, and the four this path *could* distinguish are exactly the
/// four that would say whether the address is one we know.
///
/// It names the control rather than describing it, so the sentence and the
/// button agree.
pub const NOT_THE_FIRST_CODE: &str = "That code is wrong or has expired. Send another code.";

/// The setting-up has run out between the code and the password.
///
/// The handle is spent on first use, lasts ten minutes, and does not survive
/// a restart of the control plane. All three land here, and all three are
/// answered by starting again — which costs one more email and nothing else.
pub const FIRST_SIGNIN_OVER: &str =
    "This sign-in has expired. Start again with your email address.";

/// The account stopped being one a first password can be set on, while
/// somebody was choosing one.
///
/// An administrator reset its password, switched it off, or changed its
/// address. **Said plainly rather than hidden**, because by this point the
/// person has read a code out of the mailbox on the account: there is nobody
/// left to keep it from.
///
/// It does not name which of the three, because all three are an
/// administrator's doing and the remedy is the same person either way.
pub const ALREADY_HAS_A_PASSWORD: &str =
    "This account has changed since your code was sent. Ask an administrator to set it up again.";

/// A first sign-in asked for on a deployment that does not offer one.
///
/// Reached by a client that did not read `/bootstrap`, by one whose
/// deployment changed under it, and on any deployment whose relay is not
/// working — the way needs mail that has been proved, like the code step
/// does.
///
/// **It points at a person rather than at a setting.** There is no mail pane
/// and no sign-in pane in either client, so naming one would send somebody
/// looking for a screen that does not exist; the remedy that works is an
/// administrator adding the account with a password.
pub const NO_FIRST_SIGNIN_HERE: &str =
    "This Firetower doesn't set up accounts with a code. Ask an administrator for a password.";

/// Signing up asked for on a deployment that does not sign anybody up.
///
/// **Every self-hosted Firetower is one**, so this is the ordinary answer
/// rather than a fault — and it is nearly unreachable, because a client only
/// draws the way in when `/bootstrap` carries a `billingUrl`. What reaches it
/// is a deployment that changed under an open door, a client that did not
/// read `/bootstrap`, and a cloud deployment whose relay has stopped being
/// proved.
///
/// **It points at a person, on [`NO_FIRST_SIGNIN_HERE`]'s reasoning**, and at
/// a different one: there is nothing a stranger can do here on their own, and
/// the remedy that works on a Firetower with no signup is an invitation from
/// somebody already in it. "Somebody here" rather than "an administrator"
/// because the reader has no account yet and no administrator to name —
/// whoever told them about this Firetower is who they can ask.
pub const NO_SIGNUP_HERE: &str =
    "This Firetower doesn't sign anybody up. Ask somebody here to invite you.";

/// More signups from one network address than a window allows.
///
/// **It names the network, which is the one fact that stops this reading as
/// an accusation.** Whoever sees it may be signing up for the first time: a
/// colleague two desks away used the allowance, and a sentence that said
/// only "too many signups" would send them looking for a mistake of their
/// own that does not exist. `crate::auth::signups` is what the limit is and
/// why it is keyed where it is.
///
/// **It gives the wait rather than "a few minutes"**, which is where it
/// parts from [`TOO_MANY_CODES`] beside it. The shape is deliberately the
/// same — two speed bumps on one door should not read as two kinds of
/// problem — but fifteen minutes is not a few, and somebody who comes back
/// in three and is refused again has been told something untrue. The figure
/// is the window itself rather than a number written here, so it cannot
/// drift from the limit, and it is the longest they could wait rather than
/// an average: it is always enough.
pub fn too_many_signups(wait: std::time::Duration) -> String {
    format!(
        "Too many signups from this network. Try again in {}.",
        in_minutes(wait)
    )
}

/// More first-sign-in codes from one network address than a window allows.
///
/// **[`too_many_signups`]'s sentence, and that is the point.** The two
/// refusals are the same kind of thing — one network address has used up
/// what this deployment will do for it, and the remedy is the clock — so
/// they are built from one shape and one wait. Somebody who meets both while
/// setting a company up should not have to work out whether they are two
/// different problems.
///
/// **It names the network for that one's reason**, which lands harder here:
/// the reader was *invited*, so their colleagues are on this network by
/// definition and one of them is the likeliest cause. A sentence saying only
/// "too many codes" would send an invited person looking for a mistake of
/// their own that does not exist.
///
/// **Codes rather than sign-in codes or setup codes**, because the screen
/// this is drawn on calls it a code: the button under it says *Send another
/// code* and the refusal beside it says *That code is wrong or has expired*.
/// Three names for one thing on one screen is how a person starts wondering
/// which one they have got.
///
/// **No remedy beyond the wait, deliberately**, which is where it parts from
/// [`NO_FIRST_SIGNIN_HERE`] above. That one points at an administrator
/// because waiting will never fix it. This one an administrator cannot fix
/// and the clock can, so naming one would send somebody to ask for something
/// nobody can give them.
///
/// The figure is the window itself rather than a number written here, so it
/// cannot drift from the limit. `crate::auth::first_signins` is what the
/// bound is, and how many colleagues accepting at once it is set to let
/// through.
pub fn too_many_first_codes(wait: std::time::Duration) -> String {
    format!(
        "Too many codes from this network. Try again in {}.",
        in_minutes(wait)
    )
}

/// A wait, as the longest a person could be asked to hold.
///
/// **Rounded up, and shared by the two refusals above** rather than written
/// out in each. Quoting a shorter time than the window means somebody who
/// comes back when they were told to is refused again, which is the one way
/// either sentence can be wrong; a part-minute window rounds to the minute
/// above for the same reason. Two copies of this arithmetic is two chances
/// for one of them to round the other way.
fn in_minutes(wait: std::time::Duration) -> String {
    let minutes = wait.as_secs().div_ceil(60);
    let unit = if minutes == 1 { "minute" } else { "minutes" };
    format!("{minutes} {unit}")
}

/// An allowlist that permits only the first sign-in.
///
/// **Read by an operator at start-up, and it refuses to come up**, which is
/// [`nothing_this_build_can_finish`]'s line for a neighbouring reason: a
/// deployment whose only permitted way is `code+password` is one that every
/// account with a password is locked out of, and no relay coming back and no
/// administrator opening a screen will change that.
///
/// It is not covered by that function. `code+password` *is* implemented, so
/// the build can finish it perfectly well; what it cannot do is let anybody
/// in who has ever had a password, which is everybody on an installation
/// that has been running.
pub fn nothing_an_existing_account_can_walk() -> String {
    format!(
        "{} permits only {}, which only an account that has never had a password can use. \
         Everybody else would be locked out. Permit {} beside it.",
        super::policy::METHODS_ENV,
        Way::CodeThenPassword.name(),
        any_of(&walkable_with_a_password()),
    )
}

/* ── Read by an administrator, in the Sign-in pane ────────────────────── */

pub const ONLY_AN_ADMINISTRATOR_MAY_CHANGE: &str =
    "only an administrator can change how people sign in";

/// A way the operator's allowlist does not contain.
///
/// **Leads with what would work**, then says who can change the rest. The
/// reader may have no shell and nobody to ask, so the live permitted list
/// comes first, the **role** is named as well as the variable so somebody who
/// cannot act knows who can, and the mechanism is last where a reader who
/// does not need it can stop early.
pub fn not_permitted_here(refused: Way, permitted: &[Way]) -> String {
    format!(
        "{} is not permitted on this deployment. It permits {}. An operator sets that in {}.",
        refused.name(),
        and_then(permitted),
        super::policy::METHODS_ENV,
    )
}

/// A policy with nothing left standing.
///
/// **The consequence before the remedy**, which is the entire reason this
/// refusal exists: the person reading it is one request away from locking
/// themselves out, and *including you* is what makes that land.
pub const NO_WAY_IN: &str =
    "That would leave nobody a way to sign in, including you. Permit at least one.";

/// A policy whose only standing way is one nobody with a password can walk.
///
/// **The locked door `NO_WAY_IN` cannot see.** That one asks whether
/// *anything* is standing, which was a sufficient question for exactly as
/// long as every implemented way could be walked by an account that has a
/// password. `code+password` is the first that cannot, so a policy forbidding
/// `password` and `password+code` leaves something standing and locks out
/// every account on the installation — recoverable only by an operator
/// setting `FIRETOWER_AUTH_METHODS` and restarting.
///
/// **The consequence before the remedy**, which is `NO_WAY_IN`'s shape and
/// for its reason: the person reading this is one request away from locking
/// themselves out, and *including you* is what makes that land. The middle
/// sentence is the part they cannot work out: two of the names differ only
/// by their word order, and this is the difference.
///
/// **Naming `code+password` is always accurate here**, which is worth
/// knowing before somebody generalises the sentence. The handler reaches
/// this only after the blocked-step check has passed, so at least one
/// standing way *is* completable — and a completable standing way that is
/// not walkable with a password can only be one whose first step is a code.
pub fn only_a_first_signin_would_stand() -> String {
    format!(
        "That would leave nobody with a password a way to sign in, including you. {} is only \
         for an account that has never had one. Permit {} beside it.",
        Way::CodeThenPassword.name(),
        any_of(&walkable_with_a_password()),
    )
}

/// The ways this build can finish that an account with a password can walk.
///
/// Derived rather than written down, so the day Google is wired it joins the
/// remedy in both refusals without either being touched.
fn walkable_with_a_password() -> Vec<Way> {
    Way::every_implemented()
        .into_iter()
        .filter(|w| !w.only_without_a_password())
        .collect()
}

/// Everything permitted needs something this deployment has not got.
///
/// Names the way and the missing thing. "That will not work" with neither is
/// a refusal somebody can only guess their way out of.
pub fn nothing_usable(blocked: &[(Way, Step)]) -> String {
    let said = blocked
        .iter()
        .filter_map(|(way, step)| {
            step.needs()
                .map(|needs| format!("{} needs {needs}", way.name()))
        })
        .collect::<Vec<_>>()
        .join("; ");
    format!("{said}. Permit a way that works, or set that up first.")
}

/// One way, permitted and forbidden in the same breath.
pub fn both_ways(way: Way) -> String {
    format!(
        "{} is both permitted and forbidden here. Say one.",
        way.name()
    )
}

/// Requiring a proven address while a way that cannot prove one stands.
///
/// **The one refusal that explains the setting**, because the setting is the
/// only one here whose name does not say what it does to the row below it.
/// Somebody ticking *require a proven email address* on a deployment that
/// signs in with a bare password is asking for two things that cannot both be
/// true, and the useful answer names the way that is in the way and the one
/// that would do instead.
pub fn would_not_prove(ways: &[Way]) -> String {
    let (subject, verb) = match ways.len() {
        1 => (ways[0].name().to_string(), "doesn't"),
        _ => (and_then(ways), "don't"),
    };
    format!(
        "A proven address means every way in proves one, and {subject} {verb}. \
         Permit {} instead, or leave this off.",
        Way::PasswordCode.name(),
    )
}

/// Permitting a way that needs an address, to an administrator who has none.
///
/// Refused rather than warned, because the person it would shut out is the
/// person making the change: there is nobody else to notice and undo it.
pub const NO_ADDRESS_OF_YOUR_OWN: &str =
    "A code goes to your own address, and your account has none. Add one in Account first.";

/// Other accounts that no code can reach.
///
/// A warning rather than a refusal. Refusing on their behalf would make the
/// change impossible to make on an installation with one dormant account, and
/// an administrator can set an address for each of them.
///
/// **It says what actually happens, which is not what the first draft said.**
/// That one read "will not be able to sign in", and they can: `api::auth::login`
/// admits an account with no address on its password alone, because refusing
/// would shut out the one account that could add the address. What an
/// administrator needs to know is that the second step does not apply to
/// those accounts — a warning that overstates the consequence is one they
/// act on wrongly.
pub fn others_without_an_address(count: i64) -> String {
    let (people, have) = if count == 1 {
        ("person", "has")
    } else {
        ("people", "have")
    };
    format!(
        "{count} {people} here {have} no email address, so they will sign in with a \
         password and no code until one is set."
    )
}

/// An allowlist with nothing in it this build can finish.
///
/// **Read by an operator at start-up, and it refuses to come up.** That is a
/// harder line than [`crate::auth::policy::SignIn::locked_out`] takes one
/// layer down, where a deployment whose relay has stopped answering is
/// warned about rather than shut — because that one can come right without a
/// new binary and this one cannot. A way with no code behind it will not
/// start working while the container is up, so the operator reading this is
/// the only person who can fix it and they are reading it now.
///
/// Says what would happen rather than what is wrong with the value: *nobody
/// could sign in* is the fact that makes somebody act.
pub fn nothing_this_build_can_finish(named: &[Way]) -> String {
    format!(
        "{} permits only {}, which this build cannot finish, so nobody could sign in. \
         Permit {} instead.",
        super::policy::METHODS_ENV,
        and_then(named),
        any_of(&Way::every_implemented()),
    )
}

/// One way in an allowlist that has other, working ways beside it.
///
/// A warning rather than a refusal: there is a door somebody can walk
/// through, and refusing to start over a line in a list that changes nothing
/// would be the container-that-will-not-come-up this codebase argues against
/// elsewhere. The last sentence is what stops an operator reading this as
/// the deployment being broken.
pub fn not_wired_here(way: Way) -> String {
    format!(
        "{} permits {}, which this build cannot finish. It is not offered to anybody \
         signing in. The rest of the list still is.",
        super::policy::METHODS_ENV,
        way.name(),
    )
}

/// The same list as [`and_then`], where the reader is being offered a choice
/// rather than told a fact: *a*, *a or b*, *a, b or c*.
///
/// Two of these because the conjunction is the difference between a list of
/// what is true and a list of what to pick. *Permit password and
/// password+code instead* reads as an instruction to permit both.
pub fn any_of(ways: &[Way]) -> String {
    let said: Vec<&str> = ways.iter().map(|w| w.name()).collect();
    match said.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_string(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
    }
}

pub fn not_a_domain(value: &str) -> String {
    format!("{value} is not a domain")
}

/// A list, in the English the rest of the copy uses: *a*, *a and b*,
/// *a, b and c*.
///
/// Lower-case names throughout, deliberately: they are the values a caller
/// sent, quoted back, and that is what makes the message useful in a
/// terminal.
pub fn and_then(ways: &[Way]) -> String {
    let said: Vec<&str> = ways.iter().map(|w| w.name()).collect();
    match said.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_masked_to_its_first_letter_and_its_domain() {
        assert_eq!(sent_to("kevin@gmail.com"), "k•••@gmail.com");
        assert_eq!(sent_to("k@acme.test"), "k•••@acme.test");
        assert_eq!(sent_to("not-an-address"), "•••");
        assert_eq!(sent_to("@acme.test"), "•••@acme.test");
    }

    #[test]
    fn a_list_reads_as_english() {
        assert_eq!(and_then(&[]), "");
        assert_eq!(and_then(&[Way::Password]), "password");
        assert_eq!(
            and_then(&[Way::Password, Way::Google]),
            "password and google"
        );
        assert_eq!(
            and_then(&[Way::Password, Way::PasswordCode, Way::Google]),
            "password, password+code and google"
        );
    }

    /// Singular and plural, because the refusal is read in both and a
    /// `{n} way(s)` would be the only place in the product that did that.
    /// The conjunction is the difference between a fact and a choice, so the
    /// two list helpers are held apart rather than left to read alike.
    #[test]
    fn a_choice_reads_as_a_choice() {
        assert_eq!(any_of(&[]), "");
        assert_eq!(any_of(&[Way::Password]), "password");
        assert_eq!(
            any_of(&[Way::Password, Way::PasswordCode]),
            "password or password+code"
        );
        assert_eq!(
            any_of(&[Way::Password, Way::PasswordCode, Way::Google]),
            "password, password+code or google"
        );
        assert!(nothing_this_build_can_finish(&[Way::Google])
            .ends_with("Permit password, password+code or code+password instead."));
    }

    /// The wait the signup refusal quotes is the window, and it is a
    /// sentence rather than a count.
    ///
    /// **The upper bound, rounded up.** Somebody told to come back in a
    /// shorter time than the window would be refused again, which is the one
    /// way this sentence can be wrong; a part-minute window rounds to the
    /// minute above for the same reason.
    #[test]
    fn the_signup_refusal_quotes_the_window_it_is_measured_in() {
        use std::time::Duration;

        assert_eq!(
            too_many_signups(crate::auth::signups::WINDOW),
            "Too many signups from this network. Try again in 15 minutes."
        );
        assert_eq!(
            too_many_signups(Duration::from_secs(60)),
            "Too many signups from this network. Try again in 1 minute."
        );
        assert!(
            too_many_signups(Duration::from_secs(61)).contains("2 minutes"),
            "a wait of a minute and a second is quoted short, so somebody \
             coming back when they were told to is refused again"
        );
    }

    /// The two network-keyed refusals read as one pair, and quote the two
    /// windows they are actually measured in.
    ///
    /// **Compared with each other rather than written out twice**, which is
    /// the property worth holding: they are drawn on two screens by one
    /// person setting a company up, and the day somebody rewrites one of
    /// them the other has to move with it or stop being a pair. Only the
    /// noun differs.
    #[test]
    fn the_two_network_refusals_are_one_sentence_with_one_noun_changed() {
        use std::time::Duration;

        assert_eq!(
            too_many_first_codes(crate::auth::first_signins::WINDOW),
            "Too many codes from this network. Try again in 15 minutes."
        );
        assert_eq!(
            too_many_first_codes(crate::auth::signups::WINDOW).replace("codes", "signups"),
            too_many_signups(crate::auth::signups::WINDOW),
            "the two refusals a caller behind one address can meet have              stopped reading as the same kind of thing"
        );

        // The wait is the window's, and rounded the one way that cannot
        // send somebody back before they are let in.
        assert_eq!(
            too_many_first_codes(Duration::from_secs(60)),
            "Too many codes from this network. Try again in 1 minute."
        );
        assert!(
            too_many_first_codes(Duration::from_secs(61)).contains("2 minutes"),
            "a wait of a minute and a second is quoted short, so somebody              coming back when they were told to is refused again"
        );
    }

    #[test]
    fn the_proven_address_refusal_agrees_with_itself() {
        assert!(would_not_prove(&[Way::Password]).contains("password doesn't"));
        assert!(
            would_not_prove(&[Way::Password, Way::Google]).contains("password and google don't")
        );
    }
}
