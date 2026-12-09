//! Who may spend the organisation's money on a machine.
//!
//! **Administrators, and that is the whole rule.** Renting is the first
//! thing in this product that charges somebody by being pressed, and a
//! €549-a-month commitment is not a thing every member of an organisation
//! should be able to make on its behalf.
//!
//! ## Why the check is here and not in `backend`
//!
//! Because `backend` has no role model at all. Its `Caller` is
//! `{ account_id }` and its only rule is `tenant.account_id ==
//! caller.account_id`, so it can answer *is this the right tenant* and
//! cannot answer *is this the right person*. The role model is in this
//! repository — `docs/which-surface.md` puts invite, roles and disable in
//! the Organisation panes, which are served from here.
//!
//! So the two authorise different things and both have to: **`backend`
//! authorises the tenant, this authorises the person.** Neither is
//! redundant. Dropping this one would let any member of an organisation rent
//! a machine on its account; dropping `backend`'s would let one tenant act
//! on another's lease.
//!
//! ## It is a server-side check, and that is not a formality
//!
//! `docs/which-surface.md` is explicit that what the app draws **is not a
//! security boundary**: a desktop that does not draw a verb does not stop
//! anybody calling the route behind it. The capability gate in the interface
//! is there so the verb is *absent* where it cannot be used — the AGPL build
//! does not advertise — and this is the thing that actually refuses.
//!
//! ## A machine is still "yours"
//!
//! This does not move machines into the Organisation panes, and the rule in
//! `which-surface.md` is why: *the subject decides, not the audience*. That
//! an administrator is the one who may rent a machine no more makes machines
//! administrative than an administrator being able to see every machine
//! does. A machine is a thing you work with; renting one is a purchase, and
//! only the purchase is gated.

use crate::accounts::User;
use crate::auth::Principal;

/// What asking for a rented machine can be refused for.
///
/// One variant today. It is an enum rather than a `bool` so that the handler
/// matches on a reason and the sentence lives in [`copy`](super::copy) — a
/// second rule (a seat that may rent up to a ceiling, say) adds a variant
/// and a line of copy rather than an `if` somewhere in a handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denied {
    /// Signed in, and not an administrator of this organisation.
    NotAnAdministrator,
    /// Nobody is signed in. Reachable on `FIRETOWER_AUTH=none`, where there
    /// is no person to hold a role — and renting is a purchase, so the
    /// answer there is no rather than everyone.
    NobodyIsSignedIn,
}

/// May this person rent, resize or release a machine?
///
/// **One function, every route.** All four of the rented-machine routes go
/// through here, including the catalogue: what it costs is a price list for
/// a purchase only an administrator can make, and a member who can read it
/// gets a screen full of prices and a verb that refuses.
pub struct MachinePermission;

impl MachinePermission {
    pub fn check(principal: &Principal) -> Result<&User, Denied> {
        let user = principal.user.as_ref().ok_or(Denied::NobodyIsSignedIn)?;
        // The same string `api::access::org_admin` tests, read off the same
        // field. Not a call to it, because this returns a reason rather than
        // an `ApiError` — the sentence a person reads is in `copy`, and a
        // permission module that formatted HTTP responses would be two jobs.
        if user.role != "admin" {
            return Err(Denied::NotAnAdministrator);
        }
        Ok(user)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_in_as(role: &str) -> Principal {
        Principal {
            subject: "somebody".into(),
            via: crate::auth::Via::Session,
            user: Some(User {
                id: ft_core::UserId::from_stored("u_1"),
                viewed_in: ft_core::OrgId::from_stored("o_1"),
                username: "somebody".into(),
                slug: "somebody".into(),
                email: None,
                role: role.to_string(),
                must_change_password: false,
                disabled: false,
                email_proven: false,
            }),
            org: None,
        }
    }

    fn nobody() -> Principal {
        Principal {
            subject: "nobody".into(),
            via: crate::auth::Via::Open,
            user: None,
            org: None,
        }
    }

    #[test]
    fn only_an_administrator_may_rent() {
        assert!(MachinePermission::check(&signed_in_as("admin")).is_ok());
        assert_eq!(
            MachinePermission::check(&signed_in_as("member")).err(),
            Some(Denied::NotAnAdministrator)
        );
    }

    /// **Nobody is not everybody.**
    ///
    /// `FIRETOWER_AUTH=none` leaves no person on the request, and the
    /// generous reading of that — anyone may do anything, because there is
    /// no one to refuse — is right for reading a session and wrong for a
    /// purchase. A deployment with authentication off is one where every
    /// caller can spend, so this says no.
    #[test]
    fn with_nobody_signed_in_nothing_is_rented() {
        assert_eq!(
            MachinePermission::check(&nobody()).err(),
            Some(Denied::NobodyIsSignedIn)
        );
    }
}
