//! Inviting somebody to an organisation by their email address.
//!
//! **Membership follows a proven address.** An invitation is a standing
//! offer, not a credential: this organisation will take whoever demonstrates
//! they can read mail sent to this address, as this role, until it expires.
//! Nothing here is emailed that would get anybody in, there is no link to
//! click and there is no acceptance step. [`complete_for`] is the only
//! statement in the crate that turns one into a membership, and it runs
//! inside the transaction that stamps `users.email_proven_at`.
//!
//! ## Why there is no link
//!
//! The usual shape is a secret URL: the row holds a token, the message
//! carries it, and clicking is consent. Then the link *is* the membership.
//! It is forwarded, logged by a mail gateway and left in shared inboxes, and
//! the organisation has no way to tell who used it.
//!
//! The objection to doing it without one is forgery — anybody could set their
//! address to somebody else's and inherit their invitations — and the answer
//! to that is not a link but `users.email_proven_at` (#644), which is a fact
//! only the holder of the mailbox can create. A code went to the address and
//! came back. That is the consent, and it is stronger evidence than a URL
//! somebody was sent.
//!
//! **So: never on an unproven address.** That is the whole safety property of
//! this module. `accounts::set_email` clears the column whenever an address
//! changes, which is what stops a proof being carried from one address to
//! another, and [`complete_for`] matches on the address that was *proven*
//! rather than on whatever the row holds now.
//!
//! ## The three states an invitation can be in when it is written
//!
//! | | |
//! |---|---|
//! | the address is on an account that has proven it | the membership is written at once, and the invitation is accepted in the same transaction. Nothing to click and nothing to wait for |
//! | the address is on an account that has not | the invitation waits. It completes the next time that account signs in with a code |
//! | there is no account | one is made, with no membership, and the invitation waits as above |
//!
//! [`InvitationOutcome`] is which of the three happened, and it is what
//! decides what the notification says.
//!
//! **There is no fourth, and this paragraph used to say there was.** It read:
//! *an address whose account is filed in another organisation is not invited
//! at all — `api::invitations::invite` stops before anything is written*, and
//! a section under it argued the seam that made the refusal necessary. Both
//! described a build where `principals.id` was a primary key tied to
//! `users.id`, so a person had one principal in one organisation and a
//! membership of a second was a switcher entry leading nowhere.
//!
//! All of it is gone. `20261215120000_a_principal_is_a_membership.sql` made a
//! principal per `(person, organisation)` possible, [`seat`] mints one
//! alongside the membership through `access::Whose::PersonAlsoIn`, and
//! `access::filed_where` takes the organisation from the request rather than
//! from the asker's single principal. An address whose account is in another
//! organisation is **an ordinary invitation** and takes the same three states
//! above as any other. `tests::an_organisation_you_can_use` and
//! `api::invitations::tests::an_address_in_another_organisation_is_invited`
//! are that measured from both sides.
//!
//! **It is rewritten rather than deleted because the stale version cost a
//! day.** A document that records a limitation outlives the limitation, and
//! then its presence is what stops anybody looking again — which is
//! `AGENTS.md`'s opening rule, and this is an instance of it. Work was
//! scoped against these two paragraphs after the thing they describe had
//! shipped, and the real defect was a client reading `authModes` for a way
//! that no longer stands on the deployment in question.
//!
//! ## The third case, and the paradox that used to sit in it
//!
//! A brand-new person has no password, so they cannot sign in, so they cannot
//! be sent a code, so they cannot prove the address. Something has to
//! bootstrap them and proving the address cannot be it.
//!
//! **What used to do it was a password this module minted and an
//! administrator read out.** The account was made here exactly as
//! `POST /api/v1/users` makes one, and its temporary password came back on
//! the response, said once, to be passed on by hand. Nothing was put in a
//! mailbox — and a credential went through a chat window instead, and an
//! administrator knew a password its owner had not yet changed.
//!
//! **What does it now is [`crate::auth::policy::Way::CodeThenPassword`].**
//! The account is created with no password at all. The person types their
//! address, reads a code out of their own mailbox, and chooses their own
//! password; the same request stamps `users.email_proven_at` and
//! [`complete_for`] gives them the membership. **No credential passes through
//! another person at any point**, which is the whole of what this closes.
//!
//! The safety of that rests on one fact, and it is a database fact rather
//! than a rule here: `users.has_had_a_password` is true for every account
//! that has ever held one, set by a trigger and refused back to false, so the
//! way is unreachable for anybody except the account an invitation just made.
//! `auth::policy::Step::Code` carries the argument in full.
//!
//! **What this still buys over `POST /api/v1/users`:** the same act, minus
//! the premature membership. An administrator who mistypes an address gets an
//! account that never becomes a member, rather than a member at an address
//! nobody holds.
//!
//! **And `POST /api/v1/users` is deliberately left as it was.** It mints a
//! password and hands it over, so an account made that way has had one and
//! can never walk the code-first way. That is correct rather than an
//! oversight: adding somebody directly is the answer on a deployment that
//! cannot send email at all, and relaying the credential is the whole of what
//! it is for. The two acts now differ in a way an administrator can see —
//! invite, and nobody but them ever knows their password.
//!
//! ## A deployment that cannot prove an address is not offered this
//!
//! With no relay and no Google, nothing can ever reach `email_proven_at`, so
//! every invitation on such a deployment would wait for ever with nothing to
//! say so. [`crate::auth::policy::SignIn::can_prove_an_address`] is the
//! question and `api::invitations::invite` is where it is asked, before
//! anything is written. It points at creating the account directly, which
//! works there.
//!
//! The *notification* is a different matter and is deliberately not required.
//! `mail::available` is consulted — not depended on — so a broken relay costs
//! a message and not the feature.
//!
//! ## A seat is held from the moment an invitation is sent
//!
//! **`held = members + outstanding invitations`**, and
//! [`crate::billing::seats`] is where that rule and its consequences are
//! written down. What this module owns is the half that has to be *atomic*:
//! the count and the insert are one transaction under one lock, because two
//! administrators inviting into the last seat at once is a real race the
//! moment sending an invitation is the thing that spends a seat.
//!
//! **[`complete_for`] asks nothing and refuses nothing.** Somebody accepting
//! an invitation is never turned away for want of a seat — theirs was spent
//! when it was sent, and that is the whole purpose of the rule.
//!
//! ## Scoping
//!
//! Three of the four statements here take an organisation and run through a
//! [`crate::org::Scoped`], which is the convention `docs/org-scoping.md`
//! asks for. The fourth, [`complete_for`], is the fourth shape in that
//! document — a question about a *person*, filtered by an address their
//! sign-in code has just proven — and it is argued at its own definition.

pub mod copy;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use ft_core::{InvitationId, OrgId, UserId};
use serde::Serialize;
use sqlx::Row;
use utoipa::ToSchema;

use crate::billing::seats::Allowance;
use crate::db::Pool;
use crate::org::{Org, Scoped};

/// How long an offer stands.
///
/// Fourteen days, and it is a *column* rather than a state: `expires_at` is
/// written once and nothing updates it, so there is no sweep to fall behind
/// and no row that can disagree with the clock. Re-inviting the same address
/// refreshes it.
pub const GOOD_FOR_DAYS: i64 = 14;

/// One outstanding offer of membership.
///
/// **Accepted and withdrawn invitations are not this type.** Every read here
/// filters them out, so a value of this is something an administrator can
/// still act on. The history stays in the table for the audit and has no
/// reader in this release.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    pub id: InvitationId,
    /// The organisation the membership will land in. The same field `User`
    /// carries as `orgId`, and for the same reason: a record read in an
    /// organisation says which.
    pub org_id: OrgId,
    /// The address, as it was typed. Matched case-insensitively everywhere.
    pub email: String,
    /// `admin` or `member`, copied onto the membership when this completes.
    pub role: String,
    /// The username of whoever invited them, or null if that account has
    /// since been removed.
    pub invited_by: Option<String>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// What writing an invitation actually did.
///
/// Three, because an invitation to an address somebody has already proven is
/// a membership rather than a wait, and because an address with no account
/// behind it needs one made. It decides what the notification says and
/// whether there is a password to hand back.
///
/// **Named `InvitationOutcome` and not `Outcome`, and the reason is a bug
/// this caused.** `components(schemas(...))` in `crate::api` is a *flat*
/// namespace keyed by the type's last path segment, and
/// `ft_core::schedule::Outcome` was already in it — how a scheduled run
/// ended. Registering a second `Outcome` did not fail, or warn: utoipa kept
/// one of them, and both generated clients typed this field as
/// `clean | kept | needs_you | overran | unknown`. The server would have
/// answered `accountCreated` into a field whose declared type could not hold
/// it. `api::tests::no_two_schemas_claim_one_name` is the check that now
/// refuses the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum InvitationOutcome {
    /// The address was already proven, so the membership exists now.
    Joined,
    /// There is an account and the address is not proven. The invitation
    /// stands until it is.
    Waiting,
    /// There was no account, so one was made. The invitation stands.
    AccountCreated,
}

/// An invitation, and what writing it did.
///
/// **There is no password on this any more, and its absence is the ticket.**
/// It used to carry the temporary one `create_invited_user` minted, for the
/// administrator to read out. An invited account now has no password at all
/// and chooses its own through `Way::CodeThenPassword`, so there is nothing
/// to carry — see this module's note on the third case.
#[derive(Debug)]
pub struct Written {
    pub invitation: Invitation,
    pub outcome: InvitationOutcome,
}

/// An organisation somebody joined by proving an address.
///
/// Returned by [`complete_for`] so the caller can say what happened. Nothing
/// in the product reads it yet beyond the log line.
#[derive(Debug, Clone)]
pub struct Joined {
    pub org: OrgId,
    pub role: String,
}

/// Invitations, over the control plane's pool.
#[derive(Clone)]
pub struct Invitations {
    pool: Pool,
}

impl Invitations {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// The same reads and writes, keyed to an organisation somebody has
    /// resolved.
    ///
    /// No [`crate::org::Home`] here, for `accounts::Accounts::as_org`'s
    /// reason: every statement below takes an organisation. What moves is the
    /// **pool key**, which is what the row-level-security policies are set
    /// from — without it a statement filtered on B, run through a handle that
    /// resolved the installation's A, intersects to nothing and answers empty.
    pub fn as_org(&self, org: &Org) -> Self {
        Self {
            pool: self.pool.as_org(org.as_str()),
        }
    }

    /// The pool these statements run through, for the one test that has to
    /// ask what a careless statement would see.
    ///
    /// `isolation::resolution::an_unfiltered_read_through_a_handlers_state_sees_one_organisation`
    /// is the caller.
    #[cfg(test)]
    pub(crate) fn pool(&self) -> &Pool {
        &self.pool
    }

    fn acting_in(&self, org: &Org) -> Scoped {
        Scoped::new(&self.pool, org.clone())
    }

    /// Everything this organisation is still waiting on, oldest first.
    ///
    /// **Outstanding means outstanding.** Accepted, withdrawn and expired are
    /// all filtered out here rather than left to whoever draws the list, so
    /// there is one definition of the word and `revoke` cannot disagree with
    /// what was on screen.
    pub async fn outstanding(&self, org: &Org) -> Result<Vec<Invitation>> {
        let rows = sqlx::query(
            // **`invited_by` is a principal id, so it is resolved through
            // `principals`.** It used to be `JOIN users u ON u.id =
            // i.invited_by`, which was right only because `principals.id` and
            // `users.id` hold equal values — a coincidence nothing declares.
            // `invitations_invited_by_fkey` references `principals(id)`, and
            // the moment an administrator of a second organisation can invite
            // somebody, their principal id is no `users` row: the join yields
            // null and the list shows an outstanding invitation from nobody.
            // No error, just a blank name.
            //
            // Two joins rather than reading `p.name`, which also happens to
            // hold the username today. `username` on the wire is
            // `users.username`, and going through `principals.user_id` keeps
            // it that rather than a value that is equal to it.
            //
            // Still a `LEFT JOIN` at both hops, and the nulls mean different
            // things worth keeping apart: no principal is an invitation whose
            // inviter was deleted (`ON DELETE SET NULL`), and no account is an
            // inviter who has left — `principals` outlives the account and
            // `principals_person_is_a_user` nulls the link.
            "SELECT i.id, i.org_id, i.email, i.role, i.created_at, i.expires_at, u.username
               FROM invitations i
               LEFT JOIN principals p ON p.id = i.invited_by
               LEFT JOIN users u ON u.id = p.user_id
              WHERE i.org_id = $1
                AND i.accepted_at IS NULL AND i.revoked_at IS NULL AND i.expires_at > now()
              ORDER BY i.created_at, i.id",
        )
        .bind(org.as_str())
        .fetch_all(self.acting_in(org).pool())
        .await
        .context("reading who has been invited")?;
        Ok(rows.into_iter().map(invitation_from_row).collect())
    }

    /// Write an offer, and complete it at once if the address is already
    /// proven.
    ///
    /// `account` is what the caller found for this address — see
    /// [`crate::accounts::Accounts::account_at`] — and whether it is proven
    /// is what decides between the three [`InvitationOutcome`]s. Passing it in rather
    /// than looking it up here is what lets the handler create the missing
    /// account first, in its own transaction, with the password it has to
    /// hand back.
    ///
    /// **One statement writes the row and the membership is a second in the
    /// same transaction**, so an invitation can never be recorded as accepted
    /// without the membership existing, and the reverse cannot happen either.
    ///
    /// Re-inviting an address this organisation is already waiting for
    /// refreshes that offer rather than making a second one. The partial
    /// unique index is what makes that true of every writer rather than of
    /// this one.
    pub async fn invite(
        &self,
        org: &Org,
        email: &str,
        role: &str,
        by: Inviter<'_>,
        account: &Account,
        allowance: Allowance,
    ) -> Result<Written> {
        anyhow::ensure!(matches!(role, "admin" | "member"), "{}", copy::NOT_A_ROLE);
        let email = crate::accounts::check_address(email)?;

        // **Proven beats made-now.** An address that is already proven is a
        // membership rather than a wait, whichever call found the account.
        let outcome = if account.email_proven {
            InvitationOutcome::Joined
        } else if account.made_now {
            InvitationOutcome::AccountCreated
        } else {
            InvitationOutcome::Waiting
        };

        let scoped = self.acting_in(org);
        let mut tx = scoped.pool().begin().await?;

        // ── The seat, taken before the row that holds it ──────────────────
        //
        // **One transaction, and the lock is what makes it one.** Read the
        // count, decide, then insert, all inside this `tx`: a count taken
        // before `begin` and acted on after it is the read-then-write that
        // lets two administrators both see the last seat free and both take
        // it. The loser leaves a member on the wrong side of the gate, and
        // the only screen that can tell them so is the no-seat door.
        //
        // Costs a self-hosted installation one `SELECT 1` and nothing else —
        // `Allowance::Unlimited` short-circuits before the lock is taken, so
        // there is no serialisation point on a deployment that sells nothing.
        crate::billing::seats::take(&mut tx, org, email, allowance).await?;

        // **Whoever is inviting, as a principal of this organisation.**
        // `invitations.invited_by` references `principals(id)` and this bound
        // `users.id`, which names the inviter's *anchor* — the principal in
        // whichever organisation their account was minted in. [`outstanding`]
        // already anticipated the read side of this in as many words: *"the
        // moment an administrator of a second organisation can invite
        // somebody, their principal id is no `users` row: the join yields
        // null and the list shows an outstanding invitation from nobody"*.
        // That moment arrived with Firetower Cloud's signup, where every
        // administrator's anchor is the installation's. This is the write
        // side of the same sentence, through the one resolver
        // `crate::access::principal_in`.
        // **`None` rather than a refusal when the inviter has no identity
        // here.** `invitations.invited_by` is nullable and `on delete set
        // null`, so the column already spells *we do not know who*, and
        // `outstanding` reads it through two `LEFT JOIN`s for exactly that
        // reason. Turning it into an error would make an invitation fail
        // over a name on a screen, which is a worse outcome than the blank
        // one being fixed. Every caller through
        // `api::invitations::invite` is an administrator acting in this
        // organisation and so has a principal in it;
        // `invitations::tests::an_organisation_you_can_use` invites from
        // outside one, and it is what said so.
        let by_id = crate::access::principal_in(&mut *tx, org.as_str(), by.id.as_str())
            .await?
            .map(|found| found.id);

        // `ON CONFLICT` names the index's own predicate, which is what
        // PostgreSQL needs to infer a *partial* unique index. Without the
        // `WHERE` it raises "there is no unique or exclusion constraint
        // matching the ON CONFLICT specification" on every invitation ever
        // written, which is the `create_user` arbiter mistake one table over.
        let row = sqlx::query(
            "INSERT INTO invitations (id, org_id, email, role, invited_by, expires_at)
                  VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (org_id, lower(email))
                      WHERE accepted_at IS NULL AND revoked_at IS NULL
              DO UPDATE SET email = excluded.email,
                            role = excluded.role,
                            invited_by = excluded.invited_by,
                            created_at = now(),
                            expires_at = excluded.expires_at
               RETURNING id, org_id, email, role, created_at, expires_at",
        )
        .bind(InvitationId::new().as_str())
        .bind(org.as_str())
        .bind(email)
        .bind(role)
        .bind(&by_id)
        .bind(Utc::now() + chrono::Duration::days(GOOD_FOR_DAYS))
        .fetch_one(&mut *tx)
        .await
        .context("writing an invitation")?;

        let id: String = row.get("id");

        if outcome == InvitationOutcome::Joined {
            let who = UserId::from_stored(account.id.clone());
            // The same two statements `complete_for` runs, and deliberately
            // so: an invitation that completes at once must leave the row in
            // the state one that completed later would. Keyed by this id
            // rather than by the address, because there is exactly one row in
            // question and it is the one just written.
            seat(&mut tx, &who, &id, org.as_str(), role).await?;
        }

        tx.commit().await?;

        Ok(Written {
            invitation: Invitation {
                id: InvitationId::from_stored(id),
                org_id: OrgId::from_stored(row.get::<String, _>("org_id")),
                email: row.get("email"),
                role: row.get("role"),
                invited_by: Some(by.username.to_string()),
                created_at: row.get("created_at"),
                expires_at: row.get("expires_at"),
            },
            outcome,
        })
    }

    /// Withdraw an offer that has not completed.
    ///
    /// **One statement, and every refusal is the same refusal.** Never
    /// existed, already accepted, already withdrawn, expired, and belonging
    /// to another organisation are all `rows_affected() == 0` from the same
    /// query against the same index, so they cost the same work and answer
    /// with [`copy::NOT_OUTSTANDING`]. There is no branch here that could
    /// tell them apart, which is how `org::of_membership` arranges the same
    /// property one table over: not by being careful afterwards, but by never
    /// asking the question.
    ///
    /// An accepted invitation is deliberately not withdrawable. The
    /// membership is the thing by then, and taking it away is a different act
    /// with different consequences — see this module's note in the hand-back.
    pub async fn revoke(&self, org: &Org, id: &InvitationId) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE invitations SET revoked_at = now()
              WHERE id = $1 AND org_id = $2
                AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > now()",
        )
        .bind(id.as_str())
        .bind(org.as_str())
        .execute(self.acting_in(org).pool())
        .await
        .context("withdrawing an invitation")?;
        Ok(done.rows_affected() == 1)
    }
}

/// Who is doing the inviting.
///
/// **Two fields that always travel together and always describe one
/// person.** They were two parameters until the seat count became a third
/// thing this call takes; what tipped it over was clippy's argument count,
/// and what makes it the right answer rather than a workaround is that
/// nothing ever has one of these without the other. The id goes on the row
/// and the username goes on the answer, which is why both are needed and
/// neither can be looked up from the other without a query this call has no
/// reason to make.
#[derive(Debug, Clone, Copy)]
pub struct Inviter<'a> {
    /// Whose principal the row records. `invitations.invited_by` references
    /// `principals(id)`.
    pub id: &'a UserId,
    /// What to put on the answer and in the notification, which is
    /// `users.username` rather than the principal's name.
    pub username: &'a str,
}

/// What the caller found, or made, for the address being invited.
#[derive(Debug, Clone)]
pub struct Account {
    pub id: String,
    pub username: String,
    /// Whether this account has demonstrated it can read mail sent to the
    /// address. The whole of what decides whether a membership is written
    /// now or waited for.
    pub email_proven: bool,
    /// Whether this call made the account, which decides what the
    /// notification says.
    pub made_now: bool,
}

/// Turn every outstanding invitation for this address into a membership.
///
/// **Called in the transaction that proves an address and nowhere else.**
/// `accounts::prove_email` is the one caller, and the two have to be atomic:
/// an address proven without the invitations completing is a person who has
/// done everything asked of them and joined nothing, with nothing left to
/// retry it — the proof is recorded, so the moment that would have triggered
/// it has gone.
///
/// `address` is the address the code was *sent to*, not whatever the row
/// holds now. `prove_email` makes the same distinction and argues it: between
/// the sending and the answering somebody can change their address, and a
/// proof of the old one must not complete an invitation written for the new.
///
/// ## Unguarded, and it is the fourth shape
///
/// `invitations` carries `org_id`, so slice D's catalogue loop gave it the
/// `org_isolation` policy along with every other org-bearing table — and the
/// policy is set from the pool key rather than from anything on the line. The
/// question here is *which organisations are waiting for this address*, whose
/// whole content is the organisations that are **not** the one the connection
/// is set to. On the guarded path it could only ever find an invitation from
/// the organisation the signer-in is already in, which is not a narrower
/// answer but a wrong one — and on the sign-in path there is frequently no
/// organisation resolved at all, which the guard refuses outright.
///
/// It is `accounts::memberships_of`'s shape exactly: filtered by something
/// the request *proved* — here an address a code reached — rather than by
/// anything a caller typed. `docs/org-scoping.md` records it as the fourth
/// shape, and `isolation::rls::DELIBERATELY_UNGUARDED` carries the entry.
///
/// The `INSERT … ON CONFLICT DO NOTHING` on `memberships` is for the person
/// who is already a member of an organisation that invited them anyway —
/// reachable by inviting an address, the person leaving the invitation
/// outstanding, and an administrator adding them through People in the
/// meantime.
pub(crate) async fn complete_for(
    conn: &mut sqlx::PgConnection,
    who: &UserId,
    address: &str,
) -> Result<Vec<Joined>> {
    let waiting: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, org_id, role FROM invitations
          WHERE lower(email) = lower($1)
            AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > now()
          ORDER BY created_at, id",
    )
    .bind(address.trim())
    .fetch_all(&mut *conn)
    .await
    .context("looking for invitations waiting on this address")?;

    let mut joined = Vec::with_capacity(waiting.len());
    for (id, org, role) in waiting {
        seat(&mut *conn, who, &id, &org, &role).await?;
        joined.push(Joined {
            org: OrgId::from_stored(org),
            role,
        });
    }
    Ok(joined)
}

/// Write the membership and mark the invitation accepted.
///
/// **The two halves of completing one, in one place.** `invite` reaches it
/// when the address is already proven and `complete_for` reaches it when the
/// address is proven later, and they must leave the row in the same state —
/// two copies of this would be two chances for `accepted_by` to go unwritten
/// on one of the paths.
///
/// Both statements run on the caller's connection, so they are inside
/// whichever transaction the caller opened. Neither is useful without the
/// other: a membership with the invitation left outstanding would complete
/// again on the next proof, and an accepted invitation with no membership is
/// an offer taken away from somebody who never got it.
async fn seat(
    conn: &mut sqlx::PgConnection,
    who: &UserId,
    invitation: &str,
    org: &str,
    role: &str,
) -> Result<()> {
    // **The identity first, because a membership without one is the state
    // this whole programme existed to remove.** Until step 2 a person had
    // exactly one `principals` row, so a membership of a second organisation
    // was a switcher entry leading nowhere — they saw nothing in it, had no
    // personal root, and did not appear on its list of people.
    // `invitations::tests::an_organisation_you_can_use` is that measured from
    // the other side now.
    //
    // The name is their username, which is what every other path writes into
    // `principals.name`, and it is looked up here rather than threaded down
    // because `complete_for` has an address and an id and no reason to carry
    // one more thing.
    //
    // **Idempotent**, like the membership insert below: an invitation can
    // complete against a membership that already exists, and
    // `provision_principal_on` answers with the slug they already have rather
    // than minting a second row that `principals_person_per_org` would refuse.
    let username: String = sqlx::query_scalar("SELECT username FROM users WHERE id = $1")
        .bind(who.as_str())
        .fetch_one(&mut *conn)
        .await
        .context("looking up who the invitation is for")?;
    crate::access::Access::provision_principal_on(
        &mut *conn,
        &OrgId::from_stored(org.to_string()),
        crate::access::Whose::PersonAlsoIn(who),
        &username,
    )
    .await
    .context("writing the identity an invitation's membership needs")?;

    sqlx::query(
        "INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, org_id) DO NOTHING",
    )
    .bind(who.as_str())
    .bind(org)
    .bind(role)
    .execute(&mut *conn)
    .await
    .context("writing the membership an invitation was for")?;

    sqlx::query("UPDATE invitations SET accepted_at = now(), accepted_by = $2 WHERE id = $1")
        .bind(invitation)
        .bind(who.as_str())
        .execute(&mut *conn)
        .await
        .context("marking an invitation accepted")?;
    Ok(())
}

fn invitation_from_row(row: sqlx::postgres::PgRow) -> Invitation {
    Invitation {
        id: InvitationId::from_stored(row.get::<String, _>("id")),
        org_id: OrgId::from_stored(row.get::<String, _>("org_id")),
        email: row.get("email"),
        role: row.get("role"),
        invited_by: row.get("username"),
        created_at: row.get("created_at"),
        expires_at: row.get("expires_at"),
    }
}

#[cfg(test)]
mod tests;
