//! Every string the billing settings produce, in one file.
//!
//! `provisioning::copy` is the shape and the reason is its: copy is reviewed
//! and replaced as a set, and copy scattered through handlers is copy nobody
//! can read as copy.
//!
//! **Who reads these.** Both of them are start-up refusals, so the reader is
//! an operator at a terminal — not a customer at a form. They name variables,
//! because naming the variable is the whole of the remedy.
//!
//! The one string on this path a *customer* reads is
//! [`super::super::auth::copy::NO_SIGNUP_HERE`], which lives with the rest of
//! the door's words.

use super::{names, URL_ENV};
use crate::auth::policy::{Way, METHODS_ENV};

/// A billing URL that is not an address a browser can open.
///
/// Three facts in order, as `token_is_too_short` has them: what is wrong,
/// what it is for, what to do.
pub fn not_an_address(given: &str) -> String {
    format!(
        "{URL_ENV} is `{given}`, which is not an address a browser can open. It is where somebody \
         is sent to pay for an organisation, so it has to be an absolute https:// or http:// URL. \
         Set one, or unset {URL_ENV} to sell no organisations here."
    )
}

/// A deployment that offers signup and an allowlist that cannot finish one.
///
/// **The production incident, written as the refusal that would have stopped
/// it.** `FIRETOWER_AUTH_METHODS` is a ceiling the administrator cannot step
/// outside, so an allowlist written before `code+password` existed makes
/// signup a door that takes an address, creates an account and then refuses
/// at the next step — with nothing to say what went wrong except a sentence
/// about an administrator the person has never met.
///
/// It names both variables because it is about the pair of them, and it
/// offers both remedies because either one is a deployment somebody meant.
pub fn signup_has_no_door(allowed: &[Way]) -> String {
    format!(
        "{URL_ENV} is set, so this Firetower offers to sell organisations — and {METHODS_ENV} is \
         `{}`, which does not include `{}`. Somebody signing up would get as far as choosing a \
         password and then be refused, because that is the way in an account with no password \
         walks. Add `{}` to {METHODS_ENV}, or unset {URL_ENV} to sell no organisations here.",
        names(allowed),
        Way::CodeThenPassword.name(),
        Way::CodeThenPassword.name(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The refusal quotes what was actually set, so an operator reading a
    /// container log does not have to go and look it up.
    #[test]
    fn the_address_refusal_quotes_the_value() {
        let said = not_an_address("firetower.com/new");
        assert!(said.contains("firetower.com/new"), "{said}");
        assert!(said.contains(URL_ENV), "{said}");
    }

    /// And the allowlist refusal quotes the list, in the canonical order
    /// rather than whatever order the variable happened to be typed in.
    #[test]
    fn the_allowlist_refusal_quotes_the_list() {
        let said = signup_has_no_door(&[Way::PasswordCode, Way::Password]);
        assert!(
            said.contains("`password, password+code`"),
            "the ways, in `Way::EVERY`'s order: {said}"
        );
        assert!(
            said.contains(METHODS_ENV) && said.contains(URL_ENV),
            "{said}"
        );
    }
}
