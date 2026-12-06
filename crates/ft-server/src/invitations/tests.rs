//! What an invitation does, and the three states it can be left in.
//!
//! **Every test here is built so the two candidate behaviours disagree**,
//! which is the rule this programme arrived at after more than ten checks
//! that could not fail. Asserting that a membership appeared is not enough on
//! its own — it appears on a build with the expiry check deleted too. So the
//! expiry test proves the *same call* on the *same fixture* completes once
//! the row is in date, the single-use test removes the membership and proves
//! the address again, and the address test proves a different address on the
//! same account.

use super::*;
use crate::accounts::Accounts;
use crate::db::Db;
use crate::org::Org;

/// An installation with an administrator, and the handles to act on it.
struct Here {
    accounts: Accounts,
    invitations: Invitations,
    org: Org,
    admin: UserId,
    pool: crate::db::Pool,
    db: Db,
}

async fn here() -> Here {
    let (db, admin) = Db::open_for_test_owned().await.expect("a test database");
    let accounts = Accounts::new(db.pool().clone());
    let org = Org::resolved(db.org().await.expect("the installation's organisation"));
    Here {
        invitations: Invitations::new(db.pool().clone()),
        accounts,
        org,
        admin: UserId::from_stored(admin),
        pool: db.pool().clone(),
        db,
    }
}

impl Here {
    /// Somebody invited, as the handler does it: an account with no
    /// membership, then the offer.
    async fn invite(&self, address: &str, role: &str) -> Written {
        let account = self
            .accounts
            .create_invited_user(&self.org, address, role)
            .await
            .unwrap_or_else(|e| panic!("an account for {address}: {e:#}"));
        self.invitations
            .invite(&self.org, address, role, &self.admin, "admin", &account)
            .await
            .unwrap_or_else(|e| panic!("inviting {address}: {e:#}"))
    }

    /// The account at an address, which the tests need to prove it with.
    async fn who(&self, address: &str) -> UserId {
        UserId::from_stored(
            self.accounts
                .account_at(address)
                .await
                .expect("looking for an account")
                .unwrap_or_else(|| panic!("no account at {address}"))
                .id,
        )
    }

    /// Whether this person is in this organisation, read outside everything
    /// under test.
    ///
    /// Straight at the pool and unguarded, for `World::audit`'s reason: what
    /// is under test is the statement that writes this row, so asking
    /// through a method here would be marking its own homework.
    async fn is_member(&self, who: &UserId) -> Option<String> {
        sqlx::query_scalar::<_, String>(
            "SELECT role FROM memberships WHERE user_id = $1 AND org_id = $2",
        )
        .bind(who.as_str())
        .bind(self.org.as_str())
        .fetch_optional(&self.pool.unguarded())
        .await
        .expect("reading a membership")
    }

    /// Move an invitation's expiry, which nothing in the product does.
    async fn expire(&self, id: &InvitationId) {
        let done = sqlx::query(
            "UPDATE invitations SET expires_at = now() - interval '1 day' WHERE id = $1",
        )
        .bind(id.as_str())
        .execute(&self.pool.unguarded())
        .await
        .expect("expiring an invitation");
        assert_eq!(
            done.rows_affected(),
            1,
            "expiring an invitation changed no row, so the test below is \
             asserting about an invitation that is still in date"
        );
    }

    async fn extend(&self, id: &InvitationId) {
        sqlx::query("UPDATE invitations SET expires_at = now() + interval '1 day' WHERE id = $1")
            .bind(id.as_str())
            .execute(&self.pool.unguarded())
            .await
            .expect("extending an invitation");
    }

    async fn accepted_at(&self, id: &InvitationId) -> Option<chrono::DateTime<chrono::Utc>> {
        sqlx::query_scalar("SELECT accepted_at FROM invitations WHERE id = $1")
            .bind(id.as_str())
            .fetch_one(&self.pool.unguarded())
            .await
            .expect("reading an invitation")
    }
}

/// **An address that is already proven is a membership, not a wait.**
///
/// The fixture proves the address *before* the invitation exists, so nothing
/// about the invitation path could have proven it — which is what makes the
/// membership below attributable to `invite` and not to the proof.
#[tokio::test]
async fn an_invitation_to_a_proven_address_lands_as_a_membership() {
    let h = here().await;

    // An account with no membership, whose address is then proven by the
    // path that proves addresses. There is no invitation yet, so nothing is
    // completed by it.
    h.accounts
        .create_invited_user(&h.org, "ana@westlabs.com", "member")
        .await
        .expect("an account");
    let ana = h.who("ana@westlabs.com").await;
    let proof = h
        .accounts
        .prove_email(&ana, "ana@westlabs.com")
        .await
        .expect("proving an address");
    assert!(proof.proven);
    assert!(
        proof.joined.is_empty(),
        "nothing had invited her yet, so proving her address must have \
         completed nothing"
    );
    assert_eq!(
        h.is_member(&ana).await,
        None,
        "a proven address is not a membership by itself — if it were, every \
         assertion below would pass with the invitation deleted"
    );

    let account = h
        .accounts
        .account_at("ana@westlabs.com")
        .await
        .unwrap()
        .expect("the account");
    let written = h
        .invitations
        .invite(
            &h.org,
            "ana@westlabs.com",
            "admin",
            &h.admin,
            "admin",
            &account,
        )
        .await
        .expect("inviting her");

    assert_eq!(written.outcome, InvitationOutcome::Joined);
    assert_eq!(
        h.is_member(&ana).await,
        Some("admin".to_string()),
        "the membership exists as soon as the invitation is written, at the \
         role the invitation named"
    );
    assert!(
        h.accepted_at(&written.invitation.id).await.is_some(),
        "an invitation that produced a membership is used up"
    );
    assert!(
        h.invitations.outstanding(&h.org).await.unwrap().is_empty(),
        "and it is not outstanding"
    );
}

/// **Never on an unproven address, and the whole of the safety property.**
///
/// Two halves in one test on purpose: the membership is absent before the
/// proof and present after it, from the same fixture, so a build that wrote
/// the membership at invitation time fails the first half and a build that
/// never completes fails the second.
#[tokio::test]
async fn an_invitation_waits_for_the_address_to_be_proven() {
    let h = here().await;
    let written = h.invite("ana@westlabs.com", "member").await;
    assert_eq!(written.outcome, InvitationOutcome::AccountCreated);
    assert!(
        written.password.is_some(),
        "the account this made has a temporary password, said once"
    );

    let ana = h.who("ana@westlabs.com").await;
    assert_eq!(
        h.is_member(&ana).await,
        None,
        "an invitation is not a membership. Nobody at that address has shown \
         they can read it yet"
    );
    assert_eq!(
        h.invitations.outstanding(&h.org).await.unwrap().len(),
        1,
        "and it is outstanding"
    );

    let proof = h
        .accounts
        .prove_email(&ana, "ana@westlabs.com")
        .await
        .expect("proving her address");
    assert!(proof.proven);
    assert_eq!(proof.joined.len(), 1);
    assert_eq!(proof.joined[0].org.as_str(), h.org.as_str());

    assert_eq!(
        h.is_member(&ana).await,
        Some("member".to_string()),
        "proving the address is what makes the membership"
    );
    assert!(h.invitations.outstanding(&h.org).await.unwrap().is_empty());
}

/// The role on the membership is the role on the invitation.
///
/// **Two people, two roles, one call each**, because a single-role fixture
/// passes against a build that writes a constant — and `'admin'` is the
/// constant `create_first_admin` already writes one table over.
#[tokio::test]
async fn the_membership_carries_the_role_the_invitation_named() {
    let h = here().await;
    h.invite("ana@westlabs.com", "member").await;
    h.invite("dan@westlabs.com", "admin").await;

    let ana = h.who("ana@westlabs.com").await;
    let dan = h.who("dan@westlabs.com").await;
    h.accounts
        .prove_email(&ana, "ana@westlabs.com")
        .await
        .unwrap();
    h.accounts
        .prove_email(&dan, "dan@westlabs.com")
        .await
        .unwrap();

    assert_eq!(h.is_member(&ana).await, Some("member".to_string()));
    assert_eq!(h.is_member(&dan).await, Some("admin".to_string()));
}

/// **An expired invitation does nothing, and the control is the same call.**
///
/// Proving the address once with the row out of date must leave no
/// membership; putting the row back in date and proving the *same* address
/// again must produce one. Nothing else about the fixture moves, so the only
/// thing the two runs can disagree about is the expiry.
#[tokio::test]
async fn an_expired_invitation_does_nothing_and_a_live_one_does() {
    let h = here().await;
    let written = h.invite("ana@westlabs.com", "member").await;
    let ana = h.who("ana@westlabs.com").await;
    h.expire(&written.invitation.id).await;

    let proof = h
        .accounts
        .prove_email(&ana, "ana@westlabs.com")
        .await
        .expect("proving her address");
    assert!(
        proof.proven,
        "the address is still proven; the offer is not"
    );
    assert!(proof.joined.is_empty());
    assert_eq!(
        h.is_member(&ana).await,
        None,
        "an invitation that has run out must not become a membership"
    );
    assert!(
        h.accepted_at(&written.invitation.id).await.is_none(),
        "and it must not be marked accepted either"
    );
    assert!(
        h.invitations.outstanding(&h.org).await.unwrap().is_empty(),
        "an expired invitation is not outstanding, so it is not on the list \
         an administrator can act on"
    );

    // The control. Everything above would also hold on a build where no
    // invitation ever completes.
    h.extend(&written.invitation.id).await;
    let again = h
        .accounts
        .prove_email(&ana, "ana@westlabs.com")
        .await
        .expect("proving her address again");
    assert_eq!(
        again.joined.len(),
        1,
        "the same call on the same fixture, with the row back in date, has to \
         complete — otherwise the assertions above are about a build that \
         never completes anything"
    );
    assert_eq!(h.is_member(&ana).await, Some("member".to_string()));
}

/// **Single use.**
///
/// The membership is taken away after the invitation completes and the
/// address is proven again. A build whose `complete_for` ignored
/// `accepted_at` would put it straight back; one that respects it leaves the
/// person out. The control is the first completion, in the same test.
#[tokio::test]
async fn an_invitation_that_has_been_used_cannot_be_used_again() {
    let h = here().await;
    let written = h.invite("ana@westlabs.com", "member").await;
    let ana = h.who("ana@westlabs.com").await;

    assert_eq!(
        h.accounts
            .prove_email(&ana, "ana@westlabs.com")
            .await
            .unwrap()
            .joined
            .len(),
        1,
        "the first proof completes it — the control for everything below"
    );
    assert_eq!(h.is_member(&ana).await, Some("member".to_string()));

    // She is removed from the organisation. Nothing in the product does this
    // yet — see the hand-back — so it is a raw delete standing in for the
    // act it will become.
    sqlx::query("DELETE FROM memberships WHERE user_id = $1 AND org_id = $2")
        .bind(ana.as_str())
        .bind(h.org.as_str())
        .execute(&h.pool.unguarded())
        .await
        .expect("taking the membership away");

    let again = h
        .accounts
        .prove_email(&ana, "ana@westlabs.com")
        .await
        .expect("proving her address again");
    assert!(
        again.joined.is_empty(),
        "an invitation works once. Proving the address again must not let \
         somebody back into an organisation they were removed from"
    );
    assert_eq!(h.is_member(&ana).await, None);
    assert!(h.accepted_at(&written.invitation.id).await.is_some());
}

/// **The address has to match.**
///
/// An invitation is written for one address and somebody at a *different*
/// address proves theirs. Nothing completes. The control is the person the
/// invitation was actually for, proving theirs in the same fixture — so a
/// build where no invitation ever completes fails the second half.
#[tokio::test]
async fn an_invitation_completes_only_for_the_address_it_was_written_for() {
    let h = here().await;

    // The person who was invited.
    h.invite("sam@westlabs.com", "admin").await;

    // And somebody else, with an account and no invitation of their own.
    h.accounts
        .create_invited_user(&h.org, "ana@westlabs.com", "member")
        .await
        .expect("an account");
    let ana = h.who("ana@westlabs.com").await;

    let proof = h
        .accounts
        .prove_email(&ana, "ana@westlabs.com")
        .await
        .expect("proving her own address");
    assert!(proof.proven);
    assert!(
        proof.joined.is_empty(),
        "an invitation to one address must not be completed by somebody \
         proving another"
    );
    assert_eq!(h.is_member(&ana).await, None);

    // The control.
    let sam = h.who("sam@westlabs.com").await;
    let his = h
        .accounts
        .prove_email(&sam, "sam@westlabs.com")
        .await
        .expect("proving the invited address");
    assert_eq!(
        his.joined.len(),
        1,
        "the invited address, proven by the person holding it, is what \
         completes it"
    );
    assert_eq!(h.is_member(&sam).await, Some("admin".to_string()));
    assert_eq!(
        h.is_member(&ana).await,
        None,
        "and the person who was not invited is still not a member"
    );
}

/// Case does not make a second person.
///
/// `users_by_email` is `lower(email)` and so is every statement here, so an
/// invitation written in one case is completed by a proof in another.
#[tokio::test]
async fn an_address_is_one_address_however_it_is_capitalised() {
    let h = here().await;
    h.invite("Ana@Westlabs.com", "member").await;
    let ana = h.who("ana@westlabs.com").await;
    let proof = h
        .accounts
        .prove_email(&ana, "ana@westlabs.com")
        .await
        .unwrap();
    assert_eq!(proof.joined.len(), 1);
}

/// **Withdrawing one.**
///
/// And the control, which is the half that could not fail on its own: the
/// address is proven afterwards and nothing happens.
#[tokio::test]
async fn a_withdrawn_invitation_never_completes() {
    let h = here().await;
    let written = h.invite("ana@westlabs.com", "member").await;

    assert!(
        h.invitations
            .revoke(&h.org, &written.invitation.id)
            .await
            .unwrap(),
        "withdrawing an outstanding invitation reports that it did something"
    );
    assert!(h.invitations.outstanding(&h.org).await.unwrap().is_empty());

    let ana = h.who("ana@westlabs.com").await;
    let proof = h
        .accounts
        .prove_email(&ana, "ana@westlabs.com")
        .await
        .unwrap();
    assert!(
        proof.joined.is_empty(),
        "a withdrawn invitation is withdrawn. Proving the address must not \
         resurrect it"
    );
    assert_eq!(h.is_member(&ana).await, None);

    assert!(
        !h.invitations
            .revoke(&h.org, &written.invitation.id)
            .await
            .unwrap(),
        "and withdrawing it twice is not a second withdrawal"
    );
}

/// Withdrawing something that is not outstanding answers the same way
/// however it is not outstanding.
///
/// Three states and one answer, which is the property
/// `copy::NOT_OUTSTANDING` exists for. The handler turns `false` into the
/// sentence; what is asserted here is that there is only one `false` to
/// turn.
#[tokio::test]
async fn withdrawing_anything_that_is_not_outstanding_answers_the_same() {
    let h = here().await;

    // Never existed.
    assert!(!h
        .invitations
        .revoke(&h.org, &InvitationId::new())
        .await
        .unwrap());

    // Expired.
    let expired = h.invite("ana@westlabs.com", "member").await;
    h.expire(&expired.invitation.id).await;
    assert!(!h
        .invitations
        .revoke(&h.org, &expired.invitation.id)
        .await
        .unwrap());

    // Already accepted.
    let used = h.invite("dan@westlabs.com", "member").await;
    let dan = h.who("dan@westlabs.com").await;
    h.accounts
        .prove_email(&dan, "dan@westlabs.com")
        .await
        .unwrap();
    assert!(!h
        .invitations
        .revoke(&h.org, &used.invitation.id)
        .await
        .unwrap());

    // The control: one that *is* outstanding answers the other way, so the
    // three above are not simply a method that always says no.
    let live = h.invite("sam@westlabs.com", "member").await;
    assert!(h
        .invitations
        .revoke(&h.org, &live.invitation.id)
        .await
        .unwrap());
}

/// Inviting the same address twice refreshes one offer.
#[tokio::test]
async fn a_second_invitation_to_one_address_is_the_same_offer() {
    let h = here().await;
    let first = h.invite("ana@westlabs.com", "member").await;

    // The account exists now, so the second call is the `Waiting` arm.
    let account = h
        .accounts
        .account_at("ana@westlabs.com")
        .await
        .unwrap()
        .unwrap();
    let second = h
        .invitations
        .invite(
            &h.org,
            "ana@westlabs.com",
            "admin",
            &h.admin,
            "admin",
            &account,
        )
        .await
        .expect("inviting her again");
    assert_eq!(second.outcome, InvitationOutcome::Waiting);
    assert!(
        second.password.is_none(),
        "no account was made this time, so there is no password to say"
    );

    let outstanding = h.invitations.outstanding(&h.org).await.unwrap();
    assert_eq!(
        outstanding.len(),
        1,
        "one address, one offer: {outstanding:?}"
    );
    assert_eq!(outstanding[0].id, first.invitation.id, "the same row");
    assert_eq!(
        outstanding[0].role, "admin",
        "and the second call's role is the one that stands"
    );
}

/// An expired offer can be made again.
///
/// The partial unique index keeps an expired row in it — a predicate cannot
/// use `now()` — so this is the case the upsert exists for, and a build
/// without it raises a unique violation here.
#[tokio::test]
async fn an_address_whose_offer_ran_out_can_be_invited_again() {
    let h = here().await;
    let first = h.invite("ana@westlabs.com", "member").await;
    h.expire(&first.invitation.id).await;

    let account = h
        .accounts
        .account_at("ana@westlabs.com")
        .await
        .unwrap()
        .unwrap();
    h.invitations
        .invite(
            &h.org,
            "ana@westlabs.com",
            "member",
            &h.admin,
            "admin",
            &account,
        )
        .await
        .expect("inviting her again after the first offer ran out");

    let outstanding = h.invitations.outstanding(&h.org).await.unwrap();
    assert_eq!(outstanding.len(), 1);

    let ana = h.who("ana@westlabs.com").await;
    assert_eq!(
        h.accounts
            .prove_email(&ana, "ana@westlabs.com")
            .await
            .unwrap()
            .joined
            .len(),
        1,
        "and the new offer completes"
    );
}

/// An invitation is fourteen days.
#[tokio::test]
async fn an_invitation_stands_for_a_fortnight() {
    let h = here().await;
    let written = h.invite("ana@westlabs.com", "member").await;
    let stands = written.invitation.expires_at - written.invitation.created_at;
    assert!(
        (stands - chrono::Duration::days(GOOD_FOR_DAYS))
            .num_seconds()
            .abs()
            < 5,
        "an invitation stands for {GOOD_FOR_DAYS} days and this one stands \
         for {stands}"
    );
}

/// The outstanding list says who invited them.
#[tokio::test]
async fn the_list_says_who_did_the_inviting() {
    let h = here().await;
    h.invite("ana@westlabs.com", "member").await;
    let outstanding = h.invitations.outstanding(&h.org).await.unwrap();
    assert_eq!(outstanding[0].invited_by.as_deref(), Some("admin"));
    assert_eq!(outstanding[0].email, "ana@westlabs.com");
}

/// A role that is neither of the two is refused before anything is written.
#[tokio::test]
async fn a_role_is_admin_or_member() {
    let h = here().await;
    let account = h
        .accounts
        .create_invited_user(&h.org, "ana@westlabs.com", "member")
        .await
        .unwrap();
    let refused = h
        .invitations
        .invite(
            &h.org,
            "ana@westlabs.com",
            "owner",
            &h.admin,
            "admin",
            &account,
        )
        .await
        .expect_err("owner is not a role");
    assert!(refused.to_string().contains("admin or member"), "{refused}");
    assert!(h.invitations.outstanding(&h.org).await.unwrap().is_empty());
}

/// The account an invitation makes belongs to nothing until the address is
/// proven, and can still sign in.
///
/// **The state this design deliberately creates**, and it is worth asserting
/// rather than leaving as a consequence: somebody with an outstanding
/// invitation has an account, is not in the organisation, and is not on its
/// list of people.
#[tokio::test]
async fn an_invited_account_is_nobody_s_until_the_address_is_proven() {
    let h = here().await;
    h.invite("ana@westlabs.com", "member").await;

    let here_now = h.accounts.users_of(&h.org).await.unwrap();
    assert!(
        here_now.iter().all(|u| u.username != "ana@westlabs.com"),
        "an invited account is not yet one of this organisation's people: \
         {here_now:?}"
    );

    let ana = h.who("ana@westlabs.com").await;
    assert!(
        crate::org::at_home(&h.pool, ana.as_str())
            .await
            .unwrap()
            .is_none(),
        "and they are at home nowhere, which is what makes every request they \
         could make refuse"
    );
}

/// **A proof that did not take completes nothing**, and this is the forgery
/// property stated as a test.
///
/// The code went to one address and came back after the account moved to
/// another. `prove_email` writes nothing in that case — the proof is about an
/// address, and that is not this person's address any more — and the
/// invitation written for the old address must not complete on the strength
/// of it. A build that ran the completion regardless would hand somebody a
/// membership at an address they have just stopped holding.
///
/// The control is the same call once the address is hers again. Nothing else
/// about the fixture moves.
#[tokio::test]
async fn a_proof_that_did_not_take_completes_nothing() {
    let h = here().await;

    // Ana is a member here, with an address, so she can change it the way
    // the product lets her.
    let (ana, _) = h
        .accounts
        .create_user(&h.org, "ana", "ana@westlabs.com", "member")
        .await
        .expect("a member");

    // And the organisation next door invites her. Written raw, because
    // nothing creates a second organisation through a supported path —
    // `isolation::World::next_door` says the same — and the invitation
    // itself goes through the real component.
    sqlx::query("INSERT INTO organizations (id, name) VALUES ('org_second', 'Second')")
        .execute(&h.pool.unguarded())
        .await
        .expect("a second organisation");
    let next_door = Org::resolved("org_second");
    let account = h
        .accounts
        .account_at("ana@westlabs.com")
        .await
        .unwrap()
        .expect("her account");
    h.invitations
        .invite(
            &next_door,
            "ana@westlabs.com",
            "admin",
            &h.admin,
            "admin",
            &account,
        )
        .await
        .expect("next door invites her");

    // Her address changes while the code is in flight.
    h.accounts
        .set_email(&h.org, &ana.id, "ana.new@westlabs.com")
        .await
        .expect("she changes her address");

    let stale = h
        .accounts
        .prove_email(&ana.id, "ana@westlabs.com")
        .await
        .expect("the code for the old address comes back");
    assert!(
        !stale.proven,
        "the address the code went to is not hers any more, so nothing was \
         proven"
    );
    assert!(
        stale.joined.is_empty(),
        "and an invitation written for that address must not complete on a \
         proof that did not take"
    );
    assert_eq!(
        membership_in(&h, &ana.id, "org_second").await,
        None,
        "she must not be next door"
    );

    // The control: the address is hers again, and the same call completes.
    h.accounts
        .set_email(&h.org, &ana.id, "ana@westlabs.com")
        .await
        .expect("she changes it back");
    let took = h
        .accounts
        .prove_email(&ana.id, "ana@westlabs.com")
        .await
        .expect("and proves it");
    assert!(took.proven);
    assert_eq!(
        took.joined.len(),
        1,
        "the same call on the same fixture has to complete once the proof \
         takes, or the assertions above are about a build that never \
         completes anything"
    );
    assert_eq!(
        took.joined[0].org.as_str(),
        "org_second",
        "and the membership lands in the organisation the invitation named, \
         not in the one this installation is"
    );
    assert_eq!(
        membership_in(&h, &ana.id, "org_second").await,
        Some("admin".to_string())
    );
    assert_eq!(
        membership_in(&h, &ana.id, h.org.as_str()).await,
        Some("member".to_string()),
        "and she is still a member here, at the role she already had"
    );
}

/// One person's role in one organisation, read outside everything under
/// test.
async fn membership_in(h: &Here, who: &UserId, org: &str) -> Option<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT role FROM memberships WHERE user_id = $1 AND org_id = $2",
    )
    .bind(who.as_str())
    .bind(org)
    .fetch_optional(&h.pool.unguarded())
    .await
    .expect("reading a membership")
}

/// **What a membership without a principal is actually worth, measured.**
///
/// This is the seam `20261208120000_memberships.sql` named for M4 and the one
/// piece of it M4 could not close. `principals.id` is a primary key and
/// `users_id_is_a_principal` ties it to `users.id`, so a person has exactly
/// **one** principal, in one organisation. A membership anywhere else is a
/// row that says they belong and nothing that lets them act.
///
/// So this drives it rather than arguing it, and the three answers below are
/// the reason `api::invitations::invite` refuses an address whose account is
/// filed in another organisation: **the switcher would offer an organisation
/// that is empty, and the administrator who invited them would not see them
/// arrive.** That looks like it worked, which is worse than a refusal.
///
/// **It is also the test that finds the refusal when the seam closes.** The
/// day a person can hold a principal per organisation, these assertions stop
/// being true, this fails, and whoever made it true is one screen away from
/// the refusal that should come out with it.
#[tokio::test]
async fn a_membership_without_a_principal_is_an_organisation_you_cannot_use() {
    let h = here().await;

    // Ana is a member here, with a principal here.
    let (ana, _) = h
        .accounts
        .create_user(&h.org, "ana", "ana@westlabs.com", "member")
        .await
        .expect("a member");

    // A second organisation, provisioned the way a first boot provisions one
    // — the everyone team and the shared directory — so what is measured
    // below is a real organisation and not an empty row.
    let next_door = Org::resolved("org_second");
    let plain = h.pool.unguarded();
    let mut tx = plain.begin().await.expect("a transaction");
    sqlx::query("INSERT INTO organizations (id, name) VALUES ('org_second', 'Second')")
        .execute(tx.tx().as_mut())
        .await
        .expect("a second organisation");
    crate::access::Access::provision_organization(
        tx.tx(),
        &OrgId::from_stored("org_second".to_string()),
    )
    .await
    .expect("the everyone team and the shared directory");
    tx.commit().await.expect("committing");

    // Somebody who belongs there properly, and a machine of theirs — the
    // control for every negative below. Without them this test would be
    // about an organisation with nothing in it, which is the shape of
    // check this programme has shipped more than ten of.
    let (sam, _) = h
        .accounts
        .create_user(&next_door, "sam", "sam@next-door.test", "admin")
        .await
        .expect("an administrator next door");
    let db_there = h.db.as_org(next_door.clone());
    db_there
        .ensure_test_host("fire-02", sam.id.as_str())
        .await
        .expect("a machine next door");

    // It invites her, through the component the endpoint calls, and she
    // proves her address.
    let account = h
        .accounts
        .account_at("ana@westlabs.com")
        .await
        .unwrap()
        .expect("her account");
    h.invitations
        .invite(
            &next_door,
            "ana@westlabs.com",
            "member",
            &h.admin,
            "admin",
            &account,
        )
        .await
        .expect("next door invites her");
    let joined = h
        .accounts
        .prove_email(&ana.id, "ana@westlabs.com")
        .await
        .expect("she proves it");
    assert_eq!(joined.joined.len(), 1, "the membership lands");
    assert_eq!(
        membership_in(&h, &ana.id, "org_second").await,
        Some("member".to_string())
    );

    // **And the switcher would draw it**, which is what makes the rest of
    // this a product problem rather than a curiosity. `memberships_of` is
    // what `/auth/me` answers `organizations` with.
    let belongs: Vec<String> = h
        .accounts
        .memberships_of(&ana.id)
        .await
        .expect("which organisations she is in")
        .into_iter()
        .map(|m| m.id.as_str().to_string())
        .collect();
    assert!(
        belongs.contains(&"org_second".to_string()),
        "she is offered the organisation next door: {belongs:?}"
    );

    // ── and now what she can actually do there ────────────────────────
    //
    // Every read below goes through handles keyed to the organisation next
    // door, which is what `AppState::acting_in` hands a request of hers.
    let accounts_there = h.accounts.as_org(&next_door);
    let access_there = crate::access::Access::new(h.pool.clone()).as_org(&next_door);

    // **The administrator who invited her cannot see that she arrived.**
    // `users_of` joins `principals`, and hers is in the other organisation.
    let people: Vec<String> = accounts_there
        .users_of(&next_door)
        .await
        .expect("the people next door")
        .into_iter()
        .map(|u| u.username)
        .collect();
    assert!(
        people.contains(&"sam".to_string()),
        "the control: somebody whose principal is here is on the list — \
         without this the assertion below is about an empty organisation: \
         {people:?}"
    );
    assert!(
        !people.contains(&"ana".to_string()),
        "she is a member next door and is not on its list of people: {people:?}"
    );

    // **She has no personal root there**, so there is nowhere for anything
    // of hers to be filed.
    assert!(
        access_there.personal_root(sam.id.as_str()).await.is_ok(),
        "the control: he has one"
    );
    assert!(
        access_there.personal_root(ana.id.as_str()).await.is_err(),
        "a personal root is a slug in an organisation, and she has none here"
    );

    // **And she can see nothing**, because `filed_where`'s first clause pins
    // every row to the organisation her *principal* is in, which is the
    // other one.
    let his = db_there
        .hosts_for(sam.id.as_str(), crate::access::Level::Viewer)
        .await
        .expect("the machines he may see");
    assert_eq!(
        his.len(),
        1,
        "the control: there is a machine next door and he can see it"
    );
    let hers = db_there
        .hosts_for(ana.id.as_str(), crate::access::Level::Viewer)
        .await
        .expect("the machines she may see next door");
    assert!(
        hers.is_empty(),
        "she is a member of this organisation and can see nothing in it, \
         which is the whole finding: {hers:?}"
    );
}

/// **Removing an account that is in two organisations is refused.**
///
/// The delete cascades to sixteen tables and a foreign key cannot be
/// narrowed, so an administrator of one organisation removing somebody who
/// is also in another destroys that person's work in the other. M4 is what
/// makes that reachable, so M4 closes it — see `accounts::delete_user_in`
/// and `docs/offboarding.md`.
///
/// **The control is somebody in one organisation**, who is still removable.
/// Without it this would pass against a build where `delete_user` refuses
/// everybody, which is a much worse way to be safe.
#[tokio::test]
async fn an_account_in_two_organisations_cannot_be_removed() {
    let h = here().await;

    let (ana, _) = h
        .accounts
        .create_user(&h.org, "ana", "ana@westlabs.com", "member")
        .await
        .expect("a member");
    let (sam, _) = h
        .accounts
        .create_user(&h.org, "sam", "sam@westlabs.com", "member")
        .await
        .expect("another member, in one organisation only");

    // The control first, so a build that refuses everybody fails here and
    // not on a sentence about two organisations.
    h.accounts
        .delete_user(&h.org, &sam.id)
        .await
        .expect("somebody in one organisation can still be removed");

    // And now Ana joins a second one, through the real path.
    sqlx::query("INSERT INTO organizations (id, name) VALUES ('org_second', 'Second')")
        .execute(&h.pool.unguarded())
        .await
        .expect("a second organisation");
    let next_door = Org::resolved("org_second");
    let account = h
        .accounts
        .account_at("ana@westlabs.com")
        .await
        .unwrap()
        .expect("her account");
    h.invitations
        .invite(
            &next_door,
            "ana@westlabs.com",
            "member",
            &h.admin,
            "admin",
            &account,
        )
        .await
        .expect("next door invites her");
    h.accounts
        .prove_email(&ana.id, "ana@westlabs.com")
        .await
        .expect("she proves it");
    assert_eq!(
        membership_in(&h, &ana.id, "org_second").await,
        Some("member".to_string()),
        "she is in two now"
    );

    let refused = h
        .accounts
        .delete_user(&h.org, &ana.id)
        .await
        .expect_err("she is in two organisations");
    assert!(
        refused.to_string().contains("more than one organisation"),
        "{refused}"
    );

    // Refused is not the same as ineffective. Both memberships, and the
    // account, are still there.
    assert_eq!(
        membership_in(&h, &ana.id, "org_second").await,
        Some("member".to_string()),
        "the organisation that did not ask for this still has her"
    );
    assert_eq!(
        membership_in(&h, &ana.id, h.org.as_str()).await,
        Some("member".to_string())
    );
    assert!(
        h.accounts
            .account_at("ana@westlabs.com")
            .await
            .unwrap()
            .is_some(),
        "and the account was not removed"
    );
}

/// The username an address becomes.
#[test]
fn a_username_is_built_from_the_address() {
    use crate::accounts::username_for;
    assert_eq!(username_for("ana@westlabs.com", 0), "ana@westlabs.com");
    assert_eq!(username_for("Ana@Westlabs.com", 0), "ana@westlabs.com");
    assert_eq!(username_for("ana@westlabs.com", 1), "ana@westlabs.com_2");
    // Longer than a username may be, numbered, and still inside the limit.
    let long = format!("{}@westlabs.com", "a".repeat(80));
    assert_eq!(username_for(&long, 0).chars().count(), 64);
    assert_eq!(username_for(&long, 1).chars().count(), 64);
    // Every character a username may hold survives; the rest do not.
    assert_eq!(username_for("a+b.c_d-e@x.test", 0), "ab.c_d-e@x.test");
}

/// **An inviter whose principal id is not their account id still has a name.**
///
/// `invitations.invited_by` references `principals(id)`, and
/// `outstanding` used to resolve it with `JOIN users u ON u.id =
/// i.invited_by`. That is right only because `principals.id` and `users.id`
/// hold equal values — a coincidence nothing declares and that
/// `20261215120000_a_principal_is_a_membership.sql` is the beginning of
/// undoing.
///
/// **The fixture is the whole point, so it is worth saying what it does.**
/// No supported path can yet produce an administrator whose principal id is
/// not their account id, so this writes one: a principal with an id of its
/// own, `user_id` naming the account, beside the vestigial row that keeps
/// `users_are_principals` true. That is exactly the shape the read move
/// produces, and a test that invited somebody the ordinary way could not tell
/// the old join from the new one — the two ids would be equal and both joins
/// would find the same row.
///
/// It fails against the `users` join with `invited_by: None`: the list shows
/// an outstanding invitation from nobody, with no error to notice.
#[tokio::test]
async fn an_inviter_whose_principal_is_not_their_account_still_has_a_name() {
    let h = here().await;
    let plain = h.pool.unguarded();

    // An administrator, the ordinary way, so there is an account to point at.
    let (sam, _) = h
        .accounts
        .create_user(&h.org, "sam", "sam@westlabs.com", "admin")
        .await
        .expect("an administrator");

    // Now give them a principal whose id is **not** their account id. The
    // account's own principal is unlinked first: `principals_person_per_org`
    // allows one live principal per person per organisation, which is what
    // makes the pair below the only shape this can take.
    let minted = format!("prn_{}", ulid::Ulid::new().to_string().to_lowercase());
    sqlx::query("UPDATE principals SET user_id = NULL WHERE id = $1")
        .bind(sam.id.as_str())
        .execute(&plain)
        .await
        .expect("unlinking the account's own principal");
    sqlx::query(
        "INSERT INTO principals (id, org_id, kind, slug, name, user_id)
         VALUES ($1, $2, 'user', 'sam_again', 'sam', $3)",
    )
    .bind(&minted)
    .bind(h.org.as_str())
    .bind(sam.id.as_str())
    .execute(&plain)
    .await
    .expect("a principal with an id of its own");

    // **This looks redundant and is the line the test rests on.** Both joins
    // — the old `users` one and the new `principals` one — find the same row
    // whenever a principal id equals its account id, which is every person on
    // every installation that exists. A fixture that reproduces that symmetry
    // cannot tell the two apart, so it would pass against the defect and read
    // as coverage.
    //
    // Three fixtures in this programme bypassed the mechanism they were
    // testing in exactly that way, so the separation is asserted rather than
    // assumed: if `provision_principal` ever goes back to minting the account
    // id, this fails here instead of quietly going decorative.
    assert_ne!(
        minted,
        sam.id.as_str(),
        "the fixture has to separate the two ids or both joins agree, and \
         this test would pass against the join it exists to replace"
    );

    // An invitation written by that principal, as `invite` writes one.
    //
    // **`invite` takes `by: &UserId` and stores it in a column that
    // references `principals(id)`**, so a principal id has to be dressed as a
    // `UserId` to get through. That is the same conflation one layer up —
    // `docs/a-principal-per-membership.md` has it as the class a newtype
    // *would* catch — and it is left as it is here on purpose: this change
    // fixes the join, and renaming a parameter across its callers is that
    // ticket's.
    h.invitations
        .invite(
            &h.org,
            "ana@westlabs.com",
            "member",
            &UserId::from_stored(minted.clone()),
            "sam",
            &h.accounts
                .create_invited_user(&h.org, "ana@westlabs.com", "member")
                .await
                .expect("an account for her"),
        )
        .await
        .expect("an invitation from a principal with its own id");

    let outstanding = h
        .invitations
        .outstanding(&h.org)
        .await
        .expect("what this organisation is waiting on");
    let theirs = outstanding
        .iter()
        .find(|i| i.email == "ana@westlabs.com")
        .expect("the invitation that was just written");
    assert_eq!(
        theirs.invited_by.as_deref(),
        Some("sam"),
        "the inviter's principal id is not their account id, and the list \
         could not name them — which is an outstanding invitation from \
         nobody, with nothing to say why"
    );
}
