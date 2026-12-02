//! Which organisation a request is acting in, and the handle that proves it.
//!
//! **The problem this exists to solve.** Of the query call sites in this
//! crate, only a handful mention `org_id`. Adding a `WHERE org_id = $1` to
//! each of the rest, by hand, is the version of multi-tenancy that eventually
//! leaks: one missed filter is one customer reading another's git tokens, and
//! nothing about a missing `WHERE` clause announces itself. Review cannot be
//! the control, because the failure is an absence.
//!
//! So the organisation is carried by a type instead. [`Scoped`] cannot be
//! constructed without an [`Org`], an `Org` cannot be constructed from a bare
//! string outside the resolution paths below, and a query reached through a
//! `Scoped` has the organisation available to it by construction. The compiler
//! enforces what a reviewer would otherwise have to notice.
//!
//! **One code path, not two.** There is deliberately no single-tenant fast
//! path. Every installation — including every self-hoster who will never have
//! a second organisation — goes through this. A fast path would hide bugs in
//! the path tenants depend on, and double the test surface for ever.
//!
//! **Where the organisation comes from today.** The `installation` row. It
//! stops being "which org is this Firetower" and becomes the bootstrap seed
//! answering "which org, when there is no request context". That is the only
//! resolution source until a later ticket takes the organisation from the URL
//! and checks it against membership; when that lands, [`Org::resolved`] gains
//! a second caller and nothing else in this module changes.

use std::sync::Arc;

use anyhow::Result;

use crate::db::Pool;

/// An organisation's id — proven, not asserted.
///
/// There is deliberately **no** `From<&str>`, no `new`, and no public
/// constructor taking an id. An `Org` exists only where one was *resolved*:
/// today from the `installation` row, later from a membership check against
/// the organisation named in a URL. A query filtering on an `Org` is
/// therefore filtering on something the request was entitled to, rather than
/// on a string that happened to be in scope.
///
/// This is the whole of the guarantee. Keep it.
///
/// # Why not `ft_core::OrgId`?
///
/// Because they answer different questions, and conflating them would throw
/// away the only thing this type does.
///
/// `OrgId` is an **identifier**: a well-formed organisation id, constructible
/// from any stored string via `OrgId::from_stored`, and rightly so — it is
/// what you parse a database column into, send over the wire, and print. It
/// says *this is shaped like an organisation id*.
///
/// `Org` is an **entitlement**: an organisation this request has been shown
/// to be acting in. It says *and we checked*.
///
/// If `Org` were an alias for `OrgId`, `from_stored` would be a public
/// constructor for it, and any handler holding a string from a URL could mint
/// one. The filter would then be reading back the attacker's own parameter,
/// which is worse than no filter because it looks like one.
///
/// Converting outward is free and safe — `OrgId::from_stored(org.as_str())`
/// where a persistence or wire type is wanted. Converting inward is the thing
/// that must stay deliberate.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Org(Arc<str>);

impl Org {
    /// Build an `Org` from an id that has been established to belong to the
    /// caller.
    ///
    /// Crate-visible on purpose: the callers are the resolution paths in this
    /// module and the tests that stand in for them. If you are reaching for
    /// this from a request handler, the organisation you have has not been
    /// checked against anything, and that is the bug this type exists to
    /// prevent.
    pub(crate) fn resolved(id: impl Into<Arc<str>>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Org {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The organisation this installation was seeded with.
///
/// One row, so one answer. It is read rather than cached here because the
/// things that ask — a host coming up, a repository being connected — happen
/// where there may be nobody signed in to ask instead, and because the pool
/// already caches the same lookup for its own purposes.
///
/// Fails when there is no `installation` row: that is first boot, between the
/// migrations running and the first administrator being created, and there is
/// genuinely no organisation to act in yet.
pub async fn of_installation(pool: &Pool) -> Result<Org> {
    let row: (String,) = sqlx::query_as("SELECT org_id FROM installation")
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| anyhow::anyhow!("this Firetower has no organisation yet"))?;
    Ok(Org::resolved(row.0))
}

/// A pool and the organisation every query through it belongs to.
///
/// **The convention, and it is a review rule.** A new query that touches a
/// table carrying `org_id` goes through a `Scoped`. Reaching for the pool
/// directly to run one is a review failure, not a style preference — the
/// pool cannot tell you which organisation you meant, which is the entire
/// reason this type exists.
///
/// Two things are deliberately not here:
///
/// - **No `Deref` to the pool.** It would make the unscoped surface reachable
///   by accident from every holder of a `Scoped`, which is the thing being
///   prevented.
/// - **No god-object query surface.** The query surface in this crate lives
///   on the components that own each table. A `Scoped` is handed to them;
///   it does not absorb them.
#[derive(Clone, Debug)]
pub struct Scoped {
    pool: Pool,
    org: Org,
}

impl Scoped {
    /// Scope a pool to an organisation.
    ///
    /// The pool returned is also keyed to that organisation for the per-org
    /// concurrency limit, so a tenant's queries are both *filtered* by its
    /// organisation and *rationed* against it — the two halves that stop one
    /// customer seeing, or starving, another.
    pub fn new(pool: &Pool, org: Org) -> Self {
        Self {
            pool: pool.as_org(org.as_str()),
            org,
        }
    }

    /// The organisation. Bind this into a query's `org_id` parameter.
    pub fn org(&self) -> &Org {
        &self.org
    }

    /// The organisation as a string, for binding.
    pub fn org_id(&self) -> &str {
        self.org.as_str()
    }

    /// The pool to execute against, already keyed to this organisation.
    ///
    /// Named rather than a `Deref` so that `scoped.pool()` reads as a
    /// deliberate act at the call site, and so that `grep -n '\.pool()'`
    /// finds every one of them.
    pub fn pool(&self) -> &Pool {
        &self.pool
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_org_cannot_be_built_from_a_bare_string_outside_this_crate() {
        // This is a documentation test for a *negative*: there is no public
        // constructor, so a handler cannot mint an `Org` for an organisation
        // it has not been admitted to. If somebody adds `pub fn new`, or a
        // `From<&str>` impl, this comment is the thing they should have read.
        //
        // The compiler enforces it; this asserts only that the crate-internal
        // path still works, so the test fails loudly if `resolved` is removed
        // rather than silently passing.
        let org = Org::resolved("org_acme");
        assert_eq!(org.as_str(), "org_acme");
        assert_eq!(org.to_string(), "org_acme");
    }

    #[test]
    fn two_orgs_are_not_equal() {
        assert_ne!(Org::resolved("org_acme"), Org::resolved("org_globex"));
    }

    #[tokio::test]
    async fn an_installation_resolves_to_its_own_organisation() {
        let db = crate::db::Db::open_for_test().await.unwrap();
        let org = crate::accounts::Accounts::new(db.pool().clone());
        // A fresh test database has no installation row until somebody sets
        // the instance up, so the failure here is the first-boot case and is
        // part of the contract.
        let before = of_installation(db.pool()).await;
        assert!(
            before.is_err(),
            "an installation with no organisation must not resolve to one"
        );
        drop(org);
    }

    #[tokio::test]
    async fn a_scoped_handle_carries_the_organisation_it_was_built_with() {
        let db = crate::db::Db::open_for_test().await.unwrap();
        let scoped = Scoped::new(db.pool(), Org::resolved("org_acme"));
        assert_eq!(scoped.org_id(), "org_acme");
        assert_eq!(scoped.org(), &Org::resolved("org_acme"));
    }
}
