//! Every string a person reads out of the organisation-creation path, in one
//! file.
//!
//! `invitations::copy`, `mail::copy` and `auth::copy` are the established
//! shape, and the reason is theirs: copy is reviewed and replaced as a set,
//! and copy scattered through handlers is copy nobody can read as copy.
//!
//! **Who reads these.** There is no screen behind this endpoint in this
//! release and there cannot be one for a customer, because no customer may
//! create an organisation — see [`super`]. So the reader is an operator, at a
//! terminal or in the output of their own provisioning script, and the copy
//! is written for somebody who can change a deployment rather than for
//! somebody filling in a form.
//!
//! Lower case and no full stop where a refusal reads as a clause, which is
//! the house style (`api::users`'s "only an administrator can do that"); a
//! whole sentence where it says more than one thing.

use super::{MINIMUM_TOKEN, TOKEN_ENV};

/// The one refusal for every way the credential can fail.
///
/// **One sentence outward, three in the log.** `Permitted` has arms for *the
/// variable is unset*, *the credential is wrong* and *the header arrived
/// twice*, and the operator needs to know which. The caller does not: a
/// response that distinguished "this deployment does not create
/// organisations" from "that is not the credential" would tell somebody
/// probing the port whether there is a secret here worth guessing at.
///
/// `api::auth::login`'s one message for "no such user" and "wrong password"
/// is the precedent, and `org::of_membership` is the same decision made
/// structurally. The operator's half goes to `tracing` — see
/// `api::organizations::create_organization`, which is the only caller.
///
/// **It does not say how to turn it on.** Naming the variable to an
/// unauthenticated caller would be handing a stranger the instructions for
/// the one door on this deployment that needs no account. The operator's
/// remedy is in `.env.example` and in `docs/org-scoping.md`, where the person
/// who can act on it is already looking.
pub const NEEDS_THE_CREDENTIAL: &str =
    "Creating an organisation needs this Firetower's provisioning credential.";

/// An organisation with no name.
pub const NEEDS_A_NAME: &str = "an organisation needs a name";

/// The same limit `Accounts::rename_organization` holds a rename to, so an
/// organisation cannot be created with a name it could not be renamed to.
pub const NAME_IS_TOO_LONG: &str = "that name is too long";

/// No username for the administrator.
pub const NEEDS_A_USERNAME: &str = "the first administrator needs a username";

/// The administrator was given no address.
///
/// **Required, and the second sentence is why.** Every other account-creating
/// path in the product already refuses an empty address;
/// `auth::policy::SignIn::would_not_prove` records that this leaves
/// `create_first_admin` as *the only path in the product that can produce an
/// addressless account*, at most one per installation. A new organisation's
/// administrator with no address would make that written claim false and
/// would be an account that cannot sign in at all on a deployment configured
/// for `password+code` — an organisation created and nobody able to open it.
pub const NEEDS_AN_ADDRESS: &str = "The first administrator needs an email address. \
     An account without one cannot sign in with an emailed code.";

/// An address that already has an account anywhere on this installation.
///
/// **The reason changed with step 2 and the words had to change with it.**
/// This used to say *somebody can only be in one organisation*, which was
/// true when it was written and is false now:
/// `20261215120000_a_principal_is_a_membership.sql` and the read move after
/// it make a person a member of as many organisations as invite them. A
/// refusal whose stated reason is a limitation the product has removed is the
/// same defect as a stale comment, and this one is read by customers.
///
/// **What still refuses, and why it is not the principal seam.** This
/// endpoint *creates* an administrator: it mints an account and returns a
/// temporary password said once. An address that already has an account has
/// no account to mint and no password to say, so the refusal is about what
/// this endpoint does rather than about what a person may be.
///
/// **The decision that was its own is now made**, and the copy changed with
/// it. The previous version of this sentence said lifting the refusal would
/// mean *teaching it to adopt an existing person and answer with no
/// password, which is a change to `NewOrganization` and a decision of its
/// own*. That decision was taken: a **second endpoint**, not an optional
/// field. `POST /api/v1/organizations/for-existing-account` adopts an
/// account that already exists, and its response type carries no `password`
/// field at all rather than a sometimes-null one — see
/// [`crate::accounts::AdoptedOrganization`]. So this refusal now names a
/// direct path rather than the two-step one through an invitation.
///
/// **It discloses nothing new.** `users_by_email` is unique across the
/// installation and `accounts::create_user` already answers "that address is
/// already somebody's" to the same question.
pub const ADDRESS_IS_TAKEN: &str =
    "That address already has an account on this Firetower, and this endpoint creates a new \
     administrator. To make an organisation for somebody who already has an account, use \
     POST /api/v1/organizations/for-existing-account. Nothing was changed.";

/// No account at the address `for-existing-account` was given.
///
/// **It names the other endpoint**, because the two must not overlap
/// ambiguously: one creates an administrator and one adopts one, and an
/// operator who has reached the wrong door should be able to read which door
/// they wanted without consulting the contract. `ADDRESS_IS_TAKEN` names
/// this one from the other side, so the pair is symmetric.
///
/// **It discloses that no account holds the address**, which the other
/// endpoint already discloses from the other direction — `ADDRESS_IS_TAKEN`
/// says an address *is* taken. Both are behind the provisioning credential,
/// which is checked before the body is looked at, so neither is reachable by
/// somebody probing for addresses.
pub const NO_ACCOUNT_AT_THAT_ADDRESS: &str =
    "No account on this Firetower uses that address. This endpoint makes an organisation for \
     somebody who already has one. To create the administrator as well, use \
     POST /api/v1/organizations. Nothing was changed.";

/// An account that exists and is switched off.
///
/// **Refused rather than adopted, because the alternative is an organisation
/// nobody can open.** `users.disabled` is per account rather than per
/// membership — it is the one thing about a person that is still global, and
/// deliberately so: a switched-off account cannot sign in anywhere. Adopting
/// one as the sole administrator of a new organisation would produce an
/// organisation with exactly one member who cannot reach it and no second
/// administrator to let anybody else in.
///
/// **And this endpoint must not switch it back on.** Doing so would be the
/// provisioning credential reaching into an existing account's state, which
/// is the thing the whole shape of this endpoint is arranged to prevent —
/// `AdoptedOrganization`'s documentation has the argument. So the remedy is
/// the operator's, in the organisation that switched the account off.
pub const ACCOUNT_IS_DISABLED: &str =
    "That account is switched off, so it cannot administer a new organisation. Switch it back \
     on first, in the organisation it belongs to. Nothing was changed.";

/// An organisation asked for before this Firetower has an administrator of
/// its own.
///
/// Unreachable through the server, because `ensure_admin` claims the
/// deployment before the listener binds. It is a loud refusal rather than an
/// `expect` for the reason `accounts::delete_user_in` gives: where the
/// correct behaviour is undesigned, close the door rather than leave a silent
/// wrong answer. What the silent answer would be is the sharp part — see
/// `Accounts::create_organization`.
pub const NOT_SET_UP_YET: &str =
    "This Firetower has no organisation of its own yet, so a second one cannot be created. \
     Start it once and sign in first.";

/// A credential too short to be one.
///
/// Said at start-up, to the person who set the variable, so it names the
/// variable and the remedy. Three facts in order: what is wrong, what stands
/// behind it, what to do.
pub fn token_is_too_short(given: usize) -> String {
    format!(
        "{TOKEN_ENV} is {given} characters. It is the whole of what stands in front of creating \
         an organisation on this deployment, and nothing else is asked of a request that carries \
         it. Set it to at least {MINIMUM_TOKEN} random characters, or unset it to create no \
         organisations here."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The refusal an unauthenticated caller reads must not name the
    /// variable, which is the instruction for opening this door.
    #[test]
    fn the_outward_refusal_gives_nothing_away() {
        assert!(
            !NEEDS_THE_CREDENTIAL.contains(TOKEN_ENV),
            "the response to a stranger names the variable that turns this on: \
             {NEEDS_THE_CREDENTIAL}"
        );
        assert!(
            !NEEDS_THE_CREDENTIAL.contains(super::super::HEADER),
            "and it names the header the credential goes in: {NEEDS_THE_CREDENTIAL}"
        );
        // The control: the *operator's* refusal does name it, so the
        // assertion above is about one of two strings rather than about
        // nothing being named anywhere.
        assert!(token_is_too_short(3).contains(TOKEN_ENV));
    }

    /// The start-up refusal says the length it got and the length it wants,
    /// so an operator does not have to go and count.
    #[test]
    fn the_start_up_refusal_names_both_lengths() {
        let said = token_is_too_short(7);
        assert!(said.contains(" 7 "), "the length it got: {said}");
        assert!(
            said.contains(&MINIMUM_TOKEN.to_string()),
            "the length it wants: {said}"
        );
    }
}
