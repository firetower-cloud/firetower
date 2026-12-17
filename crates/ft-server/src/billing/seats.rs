//! How many people this organisation is paying to have, and whether one more
//! may be taken on.
//!
//! # A seat is held from the moment an invitation is sent
//!
//! **`held = members + outstanding invitations`, on both sides, everywhere.**
//! That is the rule the whole design rests on and it is a product decision
//! rather than an implementation detail. If invitations were free, an
//! organisation could invite past its seat count and the refusal would land
//! on **the person accepting** — somebody with no authority to spend their
//! employer's money, no sight of the bill and nothing to press. Holding the
//! seat at send moves the refusal to the administrator, at the moment they
//! are making the decision, where the screen turns it into an offer.
//!
//! Two things follow and both are load-bearing:
//!
//! * **Accepting an invitation is never refused for want of a seat.** The
//!   seat was spent when the invitation was sent. Nothing in
//!   [`crate::invitations::complete_for`] asks this module anything, and
//!   `accepting_an_invitation_is_never_refused_for_want_of_a_seat` is that
//!   held rather than assumed.
//! * **Withdrawing an invitation frees the seat**, with no money moving,
//!   which is what makes holding one at send safe. `revoke` takes the row out
//!   of `outstanding` and the next count is one lower.
//!
//! # No regression for self-hosters
//!
//! The hardest standing constraint on this seam, and it is held by
//! construction rather than by a check anybody has to remember:
//! [`Seats::default`] is a deployment that sells nothing and it answers
//! [`Allowance::Unlimited`] before it has looked at anything — no query, no
//! network, no column read. Every `Seats` assembled without a
//! [`Selling`] is that one, so adding this cannot gate a path by being
//! forgotten at a construction site.
//!
//! `a_self_hosted_installation_has_no_seat_ceiling` is that asserted, and it
//! is one of the tests a mutation run has to redden.
//!
//! # Which organisation is exempt, and why that is not an optimisation
//!
//! The installation's own. Nobody bought it, `create_my_organisation`
//! refuses to register it for billing, and Firetower Cloud has never heard of
//! it — so asking about its seat count is a question with no answer, and
//! inventing a ceiling for it would lock an operator out of adding people to
//! their own deployment. [`crate::billing::paywall`] exempts the same
//! organisation for the same reason and its note is the longer version.
//!
//! # What an outage does here, and why it is the opposite of the paywall's
//!
//! **It refuses.** A seat count that cannot be read is a seat count that
//! cannot be checked, and admitting on that basis is how somebody ends up
//! being served without having been paid for — which is the one failure this
//! module exists to prevent.
//!
//! The paywall admits a *stale* confirmation because there is something on
//! record about that organisation and a blip must not lock out a customer who
//! has paid. Here there is nothing on record about **this seat**: it has not
//! been bought yet, and the thing being refused is a write that has not
//! happened. The administrator is standing in front of the screen, the remedy
//! is the same button, and nothing they already have is taken away.

use std::sync::Arc;

use anyhow::{Context, Result};
use sqlx::Row;

use super::cloud::{CloudError, Selling};
use crate::org::Org;

pub mod copy;

/// How many holders an organisation may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allowance {
    /// Nothing is sold here, so nothing is counted.
    ///
    /// Every self-hosted installation, and the installation's own
    /// organisation on a deployment that does sell. See the module header:
    /// this is the answer before anything is looked at, not a fallback after
    /// something failed.
    Unlimited,
    /// This many seats are being billed for.
    Of(i32),
}

impl Allowance {
    /// Whether one more holder may be taken on, given how many are held.
    ///
    /// **`held` is members plus outstanding invitations**, which is the whole
    /// of the rule — see the module header. A caller that counted only
    /// members would let an organisation invite past what it pays for and
    /// move the refusal onto whoever accepts.
    pub fn admits(self, held: i64) -> bool {
        match self {
            Self::Unlimited => true,
            Self::Of(seats) => held < i64::from(seats),
        }
    }
}

/// What an organisation is paying to have, asked of Firetower Cloud.
///
/// Cheap to clone — a handle and a handle — because [`crate::AppState`] holds
/// one and the state is cloned per request.
#[derive(Clone, Default)]
pub struct Seats {
    /// `None` on every self-hosted installation, which is almost all of
    /// them.
    selling: Option<Arc<Selling>>,
    /// Which organisation this Firetower **is**.
    ///
    /// **Deliberately the installation's handle and never the caller's**, for
    /// [`crate::billing::paywall::Checks::db`]'s reason, which is the same
    /// hazard one module along: this is one side of a comparison whose other
    /// side is the request's organisation, so a handle keyed to the caller
    /// would make every comparison hold and exempt every organisation. The
    /// field is cloned rather than re-keyed by `AppState::acting_in`, and the
    /// note there is the other end of this sentence.
    db: Option<crate::db::Db>,
}

impl std::fmt::Debug for Seats {
    /// Whether it is on, and never the client — which holds a credential.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Seats")
            .field("sells_organisations", &self.selling.is_some())
            .finish()
    }
}

impl Seats {
    /// The one for a deployment with no Firetower Cloud to ask.
    ///
    /// **It admits everybody and does so without looking at anything**, which
    /// is [`Self::default`] and therefore what every fixture and every
    /// construction site that forgets this field gets.
    pub fn nothing_is_sold() -> Self {
        Self::default()
    }

    /// The one for a deployment that sells organisations.
    ///
    /// Takes the same `Option` `AppState::selling` holds, so a caller cannot
    /// turn the ceiling on for a deployment that has nothing to ask: `None`
    /// here is [`Self::nothing_is_sold`] and nothing else.
    pub fn selling(selling: Option<Arc<Selling>>, db: crate::db::Db) -> Self {
        let db = selling.as_ref().map(|_| db);
        Self { selling, db }
    }

    /// Whether anything here is counted at all.
    pub fn sells_organisations(&self) -> bool {
        self.selling.is_some()
    }

    /// How many seats this organisation is paying for.
    ///
    /// **An error means the question could not be answered**, and the caller
    /// must refuse rather than carry on — see the module header on why that
    /// is the opposite call from the paywall's.
    pub async fn allowance(&self, org: &Org) -> Result<Allowance, CloudError> {
        // **Nothing is sold here.** Before any lookup, so a self-hosted
        // installation does no work and cannot be refused by a later line
        // that is wrong.
        let (Some(selling), Some(db)) = (&self.selling, &self.db) else {
            return Ok(Allowance::Unlimited);
        };

        // **The installation's own organisation, which nobody bought.**
        // Cached inside `Db`, so this is one column read per process.
        let here = db.org().await.map_err(CloudError::Unavailable)?;
        if org.as_str() == here {
            return Ok(Allowance::Unlimited);
        }

        let subscription = selling.subscription(org.as_str()).await?;
        Ok(Allowance::Of(subscription.seats))
    }
}

/// Namespaces this lock against every other advisory lock in this
/// database.
///
/// The two-argument `pg_advisory_xact_lock(classid, objid)` rather than the
/// one-argument form, so an organisation id that happens to hash to the same
/// number as something else's key — sqlx's own migrator takes an advisory
/// lock — is not the same lock. `ft-cloud-api`'s `lock_seats` namespaces its
/// own the same way, one repository along, for the same reason.
const SEAT_LOCK_CLASS: i32 = 0x5EA7;

/// Take a seat for this address inside the caller's transaction, or
/// refuse because there is none.
///
/// **The one definition of `held` on this side**, and it is
/// `members + outstanding invitations` — see the module header for
/// why an invitation holds one. A version of this that counted only members
/// would let an organisation invite past what it pays for and move the
/// refusal onto whoever accepts, which is the failure the rule exists to
/// prevent; `an_outstanding_invitation_holds_a_seat` is that held rather than
/// asserted in a comment.
///
/// ## Why the lock, and why it is inside the caller's transaction
///
/// The check and the insert have to be one unit. At `READ COMMITTED` two
/// transactions both reading *four held of five* both see a seat free, and
/// both write — so the count is a snapshot that is already stale by the time
/// anything is inserted. A compare-and-set on the insert cannot close it
/// either: the thing being counted is rows in two tables, not a column to
/// compare against.
///
/// `pg_advisory_xact_lock` serialises them on the **organisation**, held for
/// the rest of the caller's transaction and released when it ends — including
/// when it fails, which is what keeps a refused invitation from leaving a
/// lock behind. Two administrators inviting into the last seat now queue, the
/// second reads five of five and is refused.
/// `two_administrators_inviting_into_the_last_seat_fill_it_once` is that
/// driven rather than argued.
///
/// ## What takes no seat
///
/// **An address this organisation already holds.** Re-inviting somebody whose
/// invitation is still outstanding refreshes that offer rather than making a
/// second one — the partial unique index above is what makes that true — so
/// it consumes nothing, and a full organisation must still be able to do it.
/// Same for an address that is already a member: their seat is already spent.
/// Without this, an administrator extending an expiring invitation at exactly
/// their seat count would be told to buy a seat for somebody who already has
/// one.
pub(crate) async fn take(
    tx: &mut sqlx::PgConnection,
    org: &Org,
    email: &str,
    allowance: Allowance,
) -> Result<()> {
    // **Before the lock, so a deployment that sells nothing never takes
    // one.** Almost every Firetower is that deployment, and the serialisation
    // point this would otherwise put on every invitation is work nobody asked
    // for. `billing::seats` carries the rule.
    let Allowance::Of(_) = allowance else {
        return Ok(());
    };

    sqlx::query("SELECT pg_advisory_xact_lock($1, hashtext($2))")
        .bind(SEAT_LOCK_CLASS)
        .bind(org.as_str())
        .execute(&mut *tx)
        .await
        .context("waiting for this organisation's seat count to hold still")?;

    // One statement, two answers, one instant. Split into two reads they
    // would be two instants, and the second could disagree with the first
    // about an address that arrived between them.
    //
    // `users` carries no organisation and no policy — see
    // `20261213120200_users_carry_no_organisation.sql` — and the address is
    // unique across the installation, so the membership half finds at most
    // one row and finds it wherever the account lives. `memberships` and
    // `invitations` are both under `org_isolation` and this connection is
    // keyed to `org`, so the `org_id` predicates are the statement saying
    // what it means rather than the thing that narrows it.
    let row = sqlx::query(
        "SELECT (SELECT count(*) FROM memberships WHERE org_id = $1)
              + (SELECT count(*) FROM invitations
                  WHERE org_id = $1
                    AND accepted_at IS NULL AND revoked_at IS NULL
                    AND expires_at > now())                             AS held,
                EXISTS (SELECT 1 FROM invitations
                         WHERE org_id = $1 AND lower(email) = lower($2)
                           AND accepted_at IS NULL AND revoked_at IS NULL
                           AND expires_at > now())
             OR EXISTS (SELECT 1 FROM memberships m
                          JOIN users u ON u.id = m.user_id
                         WHERE m.org_id = $1 AND lower(u.email) = lower($2)) AS already",
    )
    .bind(org.as_str())
    .bind(email)
    .fetch_one(&mut *tx)
    .await
    .context("counting who holds a seat in this organisation")?;

    let held: i64 = row.get("held");
    let already: bool = row.get("already");
    if already || allowance.admits(held) {
        return Ok(());
    }

    tracing::info!(
        organization = %org,
        held,
        "an invitation was refused because no seat is free"
    );
    // The sentence, and nothing about the count. What it is replaces is a
    // screen that drew the cost of a seat before anybody typed; this is the
    // backstop for the race that gets past it, and the remedy is the same
    // button.
    anyhow::bail!("{}", copy::NO_SEAT_FREE)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A deployment that sells nothing has no ceiling**, and it reaches
    /// that answer without a `Selling` to ask or a `Db` to read.
    ///
    /// One of the tests a mutation run has to redden: make `allowance`
    /// consult anything before the `let … else` and this hangs or panics
    /// rather than answering.
    #[tokio::test]
    async fn a_self_hosted_installation_has_no_seat_ceiling() {
        let seats = Seats::nothing_is_sold();
        assert!(!seats.sells_organisations());
        assert_eq!(
            seats.allowance(&Org::resolved("o_whatever")).await.unwrap(),
            Allowance::Unlimited,
            "a self-hosted installation was given a seat ceiling"
        );
        assert_eq!(
            Seats::default()
                .allowance(&Org::resolved("o_whatever"))
                .await
                .unwrap(),
            Allowance::Unlimited,
            "the default is what every fixture and every forgotten \
             construction site gets, so it has to be the ungated one"
        );
    }

    /// **The rule, stated as arithmetic.**
    ///
    /// `held` is members *plus outstanding invitations*, so the boundary is
    /// `held < seats` and not `held <= seats`: five seats with five held is
    /// full, whatever the five are made of.
    ///
    /// A mutation that counts only members cannot be caught here — it is
    /// caught where `held` is computed, in
    /// `invitations::tests::an_outstanding_invitation_holds_a_seat`. What
    /// this one holds is the comparison.
    #[test]
    fn a_full_organisation_admits_nobody() {
        assert!(Allowance::Of(5).admits(4), "four of five is a seat free");
        assert!(
            !Allowance::Of(5).admits(5),
            "five of five admitted a sixth holder"
        );
        assert!(
            !Allowance::Of(5).admits(6),
            "an organisation already over its count admitted another"
        );
        assert!(
            !Allowance::Of(0).admits(0),
            "nought seats admitted somebody"
        );
        assert!(
            Allowance::Unlimited.admits(10_000),
            "a deployment that sells nothing refused somebody"
        );
    }
}
