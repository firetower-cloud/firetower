//! The three endpoints, and the two refusals that are product decisions.
//!
//! What is asserted here and not in `crate::invitations::tests` is everything
//! that is the *handler's*: who may invite, whether this deployment is
//! offered invitations at all, and what reaches a mailbox. The component
//! tests own what an invitation does once it is written.

use super::*;
use crate::accounts::Accounts;
use crate::auth::policy::{Change, Way};
use crate::auth::{Principal, SignIn, Via};
use crate::db::Db;
use crate::mail::sink::Sink;
use crate::org::Org;
use std::sync::Arc;

struct Fixture {
    state: AppState,
    admin: Principal,
    member: Principal,
    org: Org,
}

/// An installation whose door asks for a password and then a code, with a
/// relay in its environment.
///
/// **That combination is the one invitations need**, and a fixture that
/// defaulted to anything else would make every test here assert the refusal.
/// `Reachable::mail` is satisfied by `FIRETOWER_SMTP_URL` being set, which is
/// `mail::proven`'s environment arm — an operator naming a relay is taken at
/// their word.
async fn fixture() -> Fixture {
    fixture_with(Some(&"127.0.0.1:1".to_string())).await
}

/// The same, with whatever relay the test wants — including none.
async fn fixture_with(relay: Option<&String>) -> Fixture {
    let (db, admin) = Db::open_for_test_owned().await.expect("a test database");
    let accounts = Accounts::new(db.pool().clone());
    let org = Org::resolved(db.org().await.expect("the installation's organisation"));
    let admin_user = accounts
        .set_email(
            &org,
            &ft_core::UserId::from_stored(admin),
            "dan@westlabs.com",
        )
        .await
        .expect("an address for the administrator");
    let (member_user, _) = accounts
        .create_user(&org, "ana", "ana@westlabs.com", "member")
        .await
        .expect("a member");

    let vault = Arc::new(crate::vault::Vault::new(
        db.pool().clone(),
        crate::vault::crypto::RootKey::generate(),
    ));
    let names = crate::preview::Names::from_vault(&vault, &org);
    let connections = crate::providers::Connections::opened(db.pool().clone())
        .await
        .expect("the git hosts");
    // `signing_in`, not `open`: `Policy::open` is `FIRETOWER_AUTH=none`,
    // where there is no door at all and therefore no way in that could prove
    // anything. Every assertion here is about a deployment that signs people
    // in.
    let policy = crate::auth::Policy::signing_in();
    let sign_in = SignIn::opened(policy.clone(), db.pool().clone())
        .await
        .expect("the policy row the migration seeds");
    // A door that asks for a code is what makes an address provable, and a
    // provable address is what an invitation is for.
    sign_in
        .apply(
            &Change {
                permit: vec![Way::PasswordCode],
                forbid: vec![Way::Password, Way::Google],
                ..Default::default()
            },
            None,
        )
        .await
        .expect("permitting password+code");

    let fleet = crate::fleet::Fleet::new(db.clone());
    let state = AppState {
        // Off, which is every deployment that has not set the variable.
        provisioning: Default::default(),
        invitations: crate::invitations::Invitations::new(db.pool().clone()),
        skills: crate::skills::Skills::new(db.pool().clone()),
        roles: crate::roles::Roles::new(db.pool().clone()),
        agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
        projects: crate::projects::Projects::new(db.pool().clone()),
        limits: crate::limits::Limits::new(db.pool().clone()),
        updates: crate::updates::Updates::new(db.pool().clone()),
        policy,
        sign_in,
        access: crate::access::Access::new(db.pool().clone()),
        connections,
        db,
        accounts,
        fleet,
        vault,
        names,
        key_source: "test".into(),
        home: std::env::temp_dir(),
        pending: Default::default(),
        renewals: Default::default(),
        forwards: Default::default(),
        previews: Default::default(),
        mail: crate::mail::Env {
            smtp_url: relay.map(|r| format!("smtp://{r}?tls=none")),
            from: relay.map(|_| "Westlabs Firetower <no-reply@westlabs.com>".to_string()),
            public_url: relay.map(|_| "https://ft.westlabs.com".to_string()),
        },
        public_url: "http://localhost:3000".into(),
        api_url: "http://localhost:4400".into(),
    };

    Fixture {
        admin: Principal {
            subject: "admin".into(),
            via: Via::Session,
            user: Some(admin_user),
            org: Some(org.clone()),
        },
        member: Principal {
            subject: "ana".into(),
            via: Via::Session,
            user: Some(member_user),
            org: Some(org.clone()),
        },
        state,
        org,
    }
}

fn asking(email: &str, role: &str) -> NewInvitation {
    NewInvitation {
        email: email.to_string(),
        role: role.to_string(),
    }
}

/// **A deployment that cannot prove an address is not offered invitations.**
///
/// Both arms in one test, because the refusal alone would hold on a build
/// that refuses every invitation. What differs between them is one thing:
/// whether the door offers a way that proves an address.
#[tokio::test]
async fn a_deployment_that_cannot_prove_an_address_is_told_to_add_the_account() {
    // No relay, so `password+code` cannot be completed and the door falls
    // back to a bare password — which proves nothing.
    let f = fixture_with(None).await;
    let refused = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect_err("nothing here can prove an address");
    assert_eq!(refused.message, copy::NO_WAY_TO_PROVE_AN_ADDRESS);
    assert!(
        f.state
            .invitations
            .outstanding(&f.org)
            .await
            .unwrap()
            .is_empty(),
        "and nothing was written"
    );
    assert!(
        f.state
            .accounts
            .account_at("sam@westlabs.com")
            .await
            .unwrap()
            .is_none(),
        "nor was an account made for somebody who could never join"
    );

    // The control: the same call on a deployment that can.
    let f = fixture().await;
    let _ = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("a deployment that sends codes can invite");
}

/// **Only an administrator of *this* organisation.**
///
/// The sharp arm is the second one: somebody who administers a different
/// organisation and is an ordinary member here. A build that asked whether
/// they are an administrator *anywhere* lets that through, and the control
/// — promoting them here — is what makes the two behaviours disagree.
#[tokio::test]
async fn only_an_administrator_of_this_organisation_can_invite() {
    let f = fixture().await;

    let refused = invite(
        Acting(f.state.clone()),
        Extension(f.member.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect_err("a member cannot invite");
    assert_eq!(refused.message, copy::ONLY_AN_ADMINISTRATOR_MAY_INVITE);

    // She runs a *different* organisation. Written raw, because nothing
    // creates a second organisation through a supported path — see
    // `isolation::World::next_door`, which says the same thing — and this is
    // exactly the row an invitation will write once one can.
    let ana = f.member.user.as_ref().unwrap().id.clone();
    sqlx::query("INSERT INTO organizations (id, name) VALUES ('org_second', 'Second')")
        .execute(&f.state.db.pool().unguarded())
        .await
        .expect("a second organisation");
    sqlx::query(
        "INSERT INTO memberships (user_id, org_id, role) VALUES ($1, 'org_second', 'admin')",
    )
    .bind(ana.as_str())
    .execute(&f.state.db.pool().unguarded())
    .await
    .expect("she administers it");

    // Read the way a request reads it: in the organisation being acted in.
    let here = f
        .state
        .accounts
        .user_by_name(&f.org, "ana")
        .await
        .unwrap()
        .into_iter()
        .next()
        .expect("she is still here");
    assert_eq!(
        here.role, "member",
        "running another organisation is not a role in this one"
    );
    let still_refused = invite(
        Acting(f.state.clone()),
        Extension(Principal {
            user: Some(here),
            ..f.member.clone()
        }),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect_err("an administrator next door is a member here");
    assert_eq!(
        still_refused.message,
        copy::ONLY_AN_ADMINISTRATOR_MAY_INVITE
    );

    // The control: the same person, promoted here.
    f.state
        .accounts
        .set_role(&f.org, &ana, "admin")
        .await
        .expect("promoting her here");
    let promoted = f
        .state
        .accounts
        .user_by_name(&f.org, "ana")
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(promoted.role, "admin");
    let _ = invite(
        Acting(f.state.clone()),
        Extension(Principal {
            user: Some(promoted),
            ..f.member.clone()
        }),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("an administrator of this organisation can invite");
}

/// A member cannot read the list or withdraw one either.
#[tokio::test]
async fn only_an_administrator_sees_who_has_been_invited() {
    let f = fixture().await;
    let written = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("an invitation");

    let refused = list_invitations(Acting(f.state.clone()), Extension(f.member.clone()))
        .await
        .expect_err("a member cannot see the list");
    assert_eq!(refused.message, copy::ONLY_AN_ADMINISTRATOR_MAY_SEE);

    let refused = revoke_invitation(
        Acting(f.state.clone()),
        Extension(f.member.clone()),
        Path(written.invitation.id.as_str().to_string()),
    )
    .await
    .expect_err("nor withdraw one");
    assert_eq!(refused.message, copy::ONLY_AN_ADMINISTRATOR_MAY_WITHDRAW);

    // The control: the administrator can do both.
    let seen = list_invitations(Acting(f.state.clone()), Extension(f.admin.clone()))
        .await
        .expect("the administrator sees it");
    assert_eq!(seen.len(), 1);
    revoke_invitation(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Path(written.invitation.id.as_str().to_string()),
    )
    .await
    .expect("and withdraws it");
}

/// **Withdrawing something that is not outstanding says one thing.**
///
/// Four ways to fail, one sentence. The control is the one that works, so
/// this is not a handler that refuses everything.
#[tokio::test]
async fn a_withdrawal_that_cannot_happen_does_not_say_why() {
    let f = fixture().await;

    let never = revoke_invitation(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Path(ft_core::InvitationId::new().as_str().to_string()),
    )
    .await
    .expect_err("no such invitation");

    let used = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("an invitation");
    let sam = ft_core::UserId::from_stored(
        f.state
            .accounts
            .account_at("sam@westlabs.com")
            .await
            .unwrap()
            .unwrap()
            .id,
    );
    f.state
        .accounts
        .prove_email(&sam, "sam@westlabs.com")
        .await
        .expect("he proves it");
    let accepted = revoke_invitation(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Path(used.invitation.id.as_str().to_string()),
    )
    .await
    .expect_err("already accepted");

    let twice = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("kim@westlabs.com", "member")),
    )
    .await
    .expect("another invitation");
    revoke_invitation(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Path(twice.invitation.id.as_str().to_string()),
    )
    .await
    .expect("withdrawn once");
    let again = revoke_invitation(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Path(twice.invitation.id.as_str().to_string()),
    )
    .await
    .expect_err("and not twice");

    for (what, refused) in [
        ("never existed", &never),
        ("already accepted", &accepted),
        ("already withdrawn", &again),
    ] {
        assert_eq!(
            refused.message,
            copy::NOT_OUTSTANDING,
            "{what} has to be indistinguishable from the others"
        );
        assert_eq!(
            refused.code, never.code,
            "{what} has to answer with the same status as the others"
        );
    }
}

/// **An address whose account is in another organisation is invited, and the
/// refusal that used to stop it is gone.**
///
/// This test is the inverse of the one it replaces, deliberately rather than
/// deleted: its name recorded a limitation, and the converted version is the
/// proof the limitation has gone. It used to assert an empty list of offers
/// and the sentence *that address already has an account in another
/// organisation, and somebody can only be in one organisation on this
/// Firetower* — a constant that is deleted with the branch that said it.
///
/// What changed is three things together —
/// `20261215120000_a_principal_is_a_membership.sql` letting a person hold a
/// principal per organisation, `invitations::seat` minting one beside the
/// membership, and `access::filed_where` taking the organisation from the
/// request rather than from the asker's single principal. None of the three
/// alone would make this safe.
///
/// **The control is the same fixture inviting an address nobody has**, so
/// this is not a handler that accepts everything.
#[tokio::test]
async fn an_address_in_another_organisation_is_invited() {
    let f = fixture().await;

    // Somebody who belongs next door, through the supported path.
    let next_door = f
        .state
        .accounts
        .create_organization("Second", "sam", "sam@next-door.test")
        .await
        .expect("an organisation next door, and somebody filed in it");
    assert_ne!(
        next_door.organization.id.as_str(),
        f.org.as_str(),
        "the premise: he belongs somewhere that is not here"
    );

    let written = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@next-door.test", "member")),
    )
    .await
    .expect("an address with an account in another organisation is invitable now");

    // **No account was made**, which is the half most likely to regress: he
    // has one, and `create_invited_user` must not run for him. A second
    // account at that address could not exist — `users_by_email` is unique
    // across the installation — so the symptom would be a refusal, not a
    // duplicate.
    assert!(
        written.0.password.is_none(),
        "a temporary password was minted for somebody who already has an \
         account: {:?}",
        written.0.password
    );

    // And the offer is outstanding here, which is what the administrator sees.
    let waiting = f
        .state
        .invitations
        .outstanding(&f.org)
        .await
        .expect("what this organisation is waiting on");
    assert!(
        waiting.iter().any(|i| i.email == "sam@next-door.test"),
        "the invitation is not on this organisation's list: {waiting:?}"
    );

    // The control: an address with no account at all, in the same fixture.
    let fresh = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("kim@westlabs.com", "member")),
    )
    .await
    .expect("an address nobody has an account at");
    assert!(
        fresh.0.password.is_some(),
        "the control: a brand-new account still gets its password said once"
    );
}

/// **A door that offers a way it cannot walk is not a door that can prove an
/// address.**
///
/// `SignIn::ways_offered` has a last-resort branch: when nothing the
/// *operator* permits can be finished either, it returns the permitted ways
/// anyway rather than an empty list, because an empty list makes a client
/// guess. So `FIRETOWER_AUTH_METHODS=password+code` with no relay advertises
/// `password+code` on a deployment nobody can sign in to at all — and
/// invitations must not be written there.
///
/// The control is the same ceiling with a relay, where they are.
#[tokio::test]
async fn a_way_that_is_offered_and_cannot_be_walked_does_not_prove_an_address() {
    // No relay, and an operator who permits only the way that needs one.
    let mut f = fixture_with(None).await;
    f.state.policy = crate::auth::Policy::permitting(&[Way::PasswordCode]);
    f.state.sign_in = SignIn::opened(f.state.policy.clone(), f.state.db.pool().clone())
        .await
        .expect("the policy row");

    let there = Reachable::of(&f.state).await;
    assert!(
        f.state
            .sign_in
            .modes(&there)
            .await
            .contains(&"password+code"),
        "the premise: the door still advertises it, because an empty list \
         would make a client guess"
    );
    let refused = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect_err("nobody can sign in here at all, so nobody can prove anything");
    assert_eq!(refused.message, copy::NO_WAY_TO_PROVE_AN_ADDRESS);

    // The control: the same ceiling, with a relay.
    let mut f = fixture().await;
    f.state.policy = crate::auth::Policy::permitting(&[Way::PasswordCode]);
    f.state.sign_in = SignIn::opened(f.state.policy.clone(), f.state.db.pool().clone())
        .await
        .expect("the policy row");
    let _ = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("the same ceiling, with a relay, can invite");
}

/// Somebody already here is told so.
#[tokio::test]
async fn inviting_somebody_who_is_already_here_says_so() {
    let f = fixture().await;
    let refused = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("ana@westlabs.com", "admin")),
    )
    .await
    .expect_err("Ana is already a member");
    assert_eq!(refused.message, copy::ALREADY_HERE);
    assert!(
        f.state
            .invitations
            .outstanding(&f.org)
            .await
            .unwrap()
            .is_empty(),
        "and no offer she can never take up was written"
    );
}

/// **The notification is not required, and the invitation does not wait for
/// it.**
///
/// The relay in this fixture is a port nothing is listening on, so
/// `mail::configured` is satisfied — which is what the gate asks — and the
/// send fails. The invitation has to stand anyway.
#[tokio::test]
async fn an_invitation_stands_when_the_message_cannot_be_sent() {
    let f = fixture().await;
    let written = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("the invitation is written even though nothing can be delivered");
    assert_eq!(
        written.outcome,
        crate::invitations::InvitationOutcome::AccountCreated
    );
    assert_eq!(
        f.state.invitations.outstanding(&f.org).await.unwrap().len(),
        1
    );

    // And it still completes.
    let sam = ft_core::UserId::from_stored(
        f.state
            .accounts
            .account_at("sam@westlabs.com")
            .await
            .unwrap()
            .unwrap()
            .id,
    );
    let proof = f
        .state
        .accounts
        .prove_email(&sam, "sam@westlabs.com")
        .await
        .unwrap();
    assert_eq!(proof.joined.len(), 1);
}

/// What reaches the mailbox, read off the bytes that went down the wire.
///
/// **And what does not.** The temporary password this call minted is
/// compared against the message, because the whole design turns on nothing
/// in a mailbox being a credential — a secret link under another name is the
/// shape the owner rejected, and an email carrying the password would be
/// one.
#[tokio::test]
async fn the_message_says_who_invited_them_and_carries_no_password() {
    let sink = Sink::open().await;
    let f = fixture_with(Some(&format!("127.0.0.1:{}", sink.port))).await;

    let written = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "admin")),
    )
    .await
    .expect("an invitation");
    let password = written
        .password
        .clone()
        .expect("an account was made, so there is a password");

    let one = sink.only();
    assert_eq!(one.rcpt_to, vec!["sam@westlabs.com".to_string()]);
    assert_eq!(
        one.header("Subject").as_deref(),
        Some("admin invited you to Firetower"),
        "the organisation has not been named yet, so the message says \
         Firetower rather than inventing one"
    );
    let body = one.body();
    assert!(body.contains("as an administrator"), "{body}");
    assert!(
        body.contains("Ask admin for its password"),
        "an account was made for him and he cannot get in without it: {body}"
    );
    assert!(
        body.contains("https://ft.westlabs.com"),
        "the link is built from the public address: {body}"
    );
    assert!(
        body.contains("sign-in code"),
        "what adds him is confirming the address: {body}"
    );
    assert!(
        !one.carries(&password),
        "the temporary password must not be anywhere in the message"
    );
}

/// Somebody who already has an account is told to sign in, and no password
/// is mentioned.
#[tokio::test]
async fn somebody_who_already_has_an_account_is_told_to_sign_in() {
    let sink = Sink::open().await;
    let f = fixture_with(Some(&format!("127.0.0.1:{}", sink.port))).await;

    // An account with no membership here, made by an earlier invitation that
    // was withdrawn.
    let first = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("an invitation");
    revoke_invitation(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Path(first.invitation.id.as_str().to_string()),
    )
    .await
    .expect("withdrawn");

    let second = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("and invited again");
    assert_eq!(
        second.outcome,
        crate::invitations::InvitationOutcome::Waiting
    );
    assert!(
        second.password.is_none(),
        "no account was made this time, so there is nothing to say"
    );

    let delivered = sink.delivered();
    assert_eq!(delivered.len(), 2, "one message per invitation");
    let body = delivered[1].body();
    assert!(
        !body.contains("for its password"),
        "he already has an account: {body}"
    );
    assert!(body.contains("sign-in code"), "{body}");
}

/// Somebody whose address is already proven is told they are in, with
/// nothing to do.
#[tokio::test]
async fn somebody_already_proven_is_told_they_are_in() {
    let sink = Sink::open().await;
    let f = fixture_with(Some(&format!("127.0.0.1:{}", sink.port))).await;

    // An account that exists and has proven its address, and is in no
    // organisation — the state an invitation elsewhere leaves somebody in.
    f.state
        .accounts
        .create_invited_user(&f.org, "sam@westlabs.com", "member")
        .await
        .expect("an account");
    let sam = ft_core::UserId::from_stored(
        f.state
            .accounts
            .account_at("sam@westlabs.com")
            .await
            .unwrap()
            .unwrap()
            .id,
    );
    f.state
        .accounts
        .prove_email(&sam, "sam@westlabs.com")
        .await
        .expect("he proves it");

    let written = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("an invitation to a proven address");
    assert_eq!(
        written.outcome,
        crate::invitations::InvitationOutcome::Joined
    );

    let one = sink.only();
    assert_eq!(
        one.header("Subject").as_deref(),
        Some("admin added you to Firetower")
    );
    let body = one.body();
    assert!(body.contains("added you to"), "{body}");
    assert!(
        !body.contains("expires on"),
        "there is nothing left to expire: {body}"
    );
}
