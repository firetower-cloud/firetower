//! Every sentence a person reads out of the rented-machine routes, in one
//! file.
//!
//! Here rather than beside the handler that returns it, for the reason
//! `auth::copy` and `mail::copy` are: copy is reviewed and replaced as a
//! set, and copy scattered through handlers is copy nobody can read as copy.
//!
//! **Firetower Cloud's own words are never in here and never reach a
//! screen.** `machines::cloud::said` trims what the other side said down to
//! something a log line can hold, and it stops there. A message written for
//! whoever operates the hosted service, arriving in front of a customer who
//! pressed a button, is how an interface starts quoting stack traces.
//!
//! The one exception is the **card's own reason** on a declined payment,
//! which the prototype puts in the mono line beside the dialog — the issuer
//! is the only party who knows why, and `insufficient_funds` is more use
//! than any sentence this side could write. That is drawn by the app from a
//! structured field, not by pasting a sentence from here.

/// Not an administrator.
///
/// Says what the rule is rather than only that it was broken, because the
/// person reading it cannot change their own role and the useful next step
/// is knowing who can. It does not name anybody: who the administrators are
/// is a list this request was not entitled to.
pub const ONLY_AN_ADMINISTRATOR_RENTS: &str = "Only an administrator can rent a machine.";

/// Authentication is off, so there is nobody to be an administrator.
///
/// A different sentence from the one above because it is a different fact
/// and has a different fix: nothing about this account is wrong, the
/// deployment has no accounts.
pub const NOBODY_IS_SIGNED_IN_TO_RENT: &str =
    "Renting needs a signed-in administrator. This Firetower has sign-in switched off.";

/// Firetower Cloud could not be reached, or answered with something this
/// build cannot read.
///
/// **Worth trying again**, and it says so, because the alternative is
/// somebody pressing it once and concluding the feature is broken. Not
/// "try again later": the verb is on screen and pressing it is the whole
/// instruction.
pub const COULD_NOT_REACH: &str = "Firetower Cloud did not answer. Try again.";

/// It answered, and refused.
///
/// Deliberately vague about why, and that is not evasion: the reasons are an
/// unpaid subscription and a suspended installation, neither of which the
/// person at the keyboard can fix from this screen and both of which name
/// something about the account that this route has not checked it may
/// disclose.
///
/// **The second sentence is the one that changes behaviour.** This and
/// [`COULD_NOT_REACH`] are the two failures that look identical on screen
/// and want opposite things from the reader — one is worth pressing again
/// and this one is not — so each says which it is rather than leaving the
/// difference to a status code nobody reads.
pub const REFUSED: &str = "Firetower Cloud refused this machine. Trying again will not change it.";

/// A size that is not in the catalogue.
///
/// Reachable by a stale screen — somebody left the sheet open across a
/// catalogue change — so it says what to do rather than treating it as a
/// malformed request.
pub const NO_SUCH_SIZE: &str = "That size is no longer for sale. Pick another.";

/// The subscription's machine ceiling.
///
/// Carries the number, because the number is the only useful thing to say
/// about a ceiling and this side does not otherwise know it.
///
/// Leads with what they *have* rather than with what is allowed: at the
/// moment this is read, "you have three" and "three is the most" are the
/// same fact, and the first is the one somebody can act on.
pub fn limit_reached(limit: u32) -> String {
    format!("You have {limit} rented machines, which is all this subscription allows.")
}

/// A lease this installation does not have.
///
/// Reachable by a second browser tab that released the machine a moment ago,
/// which is the ordinary way to arrive here. It is the past tense on purpose:
/// nothing is wrong now.
pub const NO_SUCH_MACHINE: &str = "That machine is already gone.";

#[cfg(test)]
mod tests {
    use super::*;

    /// **The habits `desktop/STYLE.md` and the copy guidance name as tells.**
    ///
    /// Checked rather than remembered, because these strings are read by
    /// somebody who has just spent money or just failed to, and the register
    /// slips in exactly that moment.
    #[test]
    fn nothing_here_apologises_hedges_or_pads() {
        let all: [&str; 6] = [
            ONLY_AN_ADMINISTRATOR_RENTS,
            NOBODY_IS_SIGNED_IN_TO_RENT,
            COULD_NOT_REACH,
            REFUSED,
            NO_SUCH_SIZE,
            NO_SUCH_MACHINE,
        ];
        for line in all.iter().copied().chain([limit_reached(3).as_str()]) {
            let lower = line.to_lowercase();
            for tell in [
                "please",
                "simply",
                "just ",
                "sorry",
                "unfortunately",
                "oops",
                "unable to",
                "an error occurred",
                "something went wrong",
                "try again later",
            ] {
                assert!(
                    !lower.contains(tell),
                    "{line:?} contains {tell:?}, which is the register this file exists to keep out"
                );
            }
            // A sentence, because every one of these can land under the word
            // *Refused* in a scheduled run's history — the same reason
            // `api::sessions` rewrote its own.
            assert!(
                line.chars().next().is_some_and(|c| c.is_uppercase()),
                "{line:?} does not start as a sentence"
            );
            assert!(line.ends_with('.'), "{line:?} does not end as a sentence");
        }
    }

    /// A ceiling without its number is not worth saying.
    #[test]
    fn the_ceiling_says_what_it_is() {
        assert!(limit_reached(3).contains('3'));
    }
}
