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
         `{}`, which has no way in somebody with no account can walk. They would type their \
         address and then be refused. Add `{}` to {METHODS_ENV}, or unset {URL_ENV} to sell no \
         organisations here.",
        names(allowed),
        any_of(&strangers_can_walk()),
    )
}

/// The ways this build can finish that somebody with no account can walk.
///
/// Derived rather than written down, which is `auth::copy`'s
/// `walkable_with_a_password` one file along and is why this refusal did not
/// have to be touched when `code` was added — only the list it is built
/// from.
fn strangers_can_walk() -> Vec<Way> {
    Way::every_implemented()
        .into_iter()
        .filter(|w| w.a_stranger_can_walk())
        .collect()
}

/// *a*, *a or b* — the choice form, which is `auth::copy::any_of`'s rule and
/// is re-stated here rather than imported because that one is `pub` to its
/// own module's audience and this is a different refusal to a different
/// reader.
fn any_of(ways: &[Way]) -> String {
    let said: Vec<&str> = ways.iter().map(|w| w.name()).collect();
    match said.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_string(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
    }
}

/// A deployment that offers to sell organisations with nowhere to sell them.
///
/// **The second half of the same trade `signup_has_no_door` names**, and the
/// third thing this one variable decides. `URL_ENV` turns on the signup line,
/// the *Set one up* control and the Billing row; what actually takes money is
/// Firetower Cloud, reached over two other variables. With the first set and
/// the second pair not, somebody signs up, presses the button, fills in their
/// organisation's name — and gets a 404, because the route that would create
/// it is not mounted.
///
/// Refused at boot rather than warned about, for `signup_has_no_door`'s
/// reason: nothing is waiting to come right. Both remedies are named, because
/// either one is a deployment somebody meant.
pub fn nowhere_to_sell() -> String {
    format!(
        "{URL_ENV} is set, so this Firetower offers to sell organisations — and {} and {} are not, \
         so there is nowhere to sell them. Somebody would sign up, press the button and get a 404 \
         at the step that creates the organisation. Set both, or unset {URL_ENV} to sell no \
         organisations here.",
        crate::billing::cloud::URL_ENV,
        crate::billing::cloud::TOKEN_ENV,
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
