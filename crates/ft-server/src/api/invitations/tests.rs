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
        .create_user(
            &org,
            "ana",
            "ana@westlabs.com",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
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
        paywall: Default::default(),
        seats: Default::default(),
        // Off, which is every deployment that has not set the variable.
        provisioning: Default::default(),
        billing: Default::default(),
        invitations: crate::invitations::Invitations::new(db.pool().clone()),
        skills: crate::skills::Skills::new(db.pool().clone()),
        roles: crate::roles::Roles::new(db.pool().clone()),
        agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
        projects: crate::projects::Projects::new(db.pool().clone()),
        environments: crate::environments::Environments::new(db.pool().clone()),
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
        // Renting is off, as it is on almost every installation.
        machines: None,
        selling: None,
        google: None,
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
///
/// **Which refusal depends on who is at the address**, and both are checked
/// here rather than only the one the fixture happens to reach. An address
/// with no account needs the way an account with no password can walk; an
/// address that already has one needs a way *that* account can walk. On a
/// deployment with no relay neither is offered, so both are refused — and a
/// build that answered one sentence for both states would pass half of this.
#[tokio::test]
async fn a_deployment_that_cannot_prove_an_address_is_told_to_add_the_account() {
    // No relay, so neither code way can be completed and the door falls
    // back to a bare password — which proves nothing.
    let f = fixture_with(None).await;
    let refused = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect_err("nothing here can let a brand-new account in");
    assert_eq!(refused.message, copy::NO_WAY_IN_FOR_A_NEW_ACCOUNT);

    // And the other half: an address that *does* have an account, which
    // needs the other way and gets the other sentence.
    //
    // Made with `create_user` and then taken off the membership roll
    // directly, because the state this needs — a password, an unproven
    // address, and not a member here — has no supported path that reaches
    // it in one call. It is the state an invitation that was withdrawn
    // leaves behind, and `somebody_who_already_has_an_account_is_told_to_
    // sign_in` reaches it the long way round.
    let (sam, _) = f
        .state
        .accounts
        .create_user(
            &f.org,
            "sam",
            "sam-with-an-account@westlabs.com",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("somebody with a password and an unproven address");
    sqlx::query("DELETE FROM memberships WHERE user_id = $1")
        .bind(sam.id.as_str())
        .execute(&f.state.db.pool().unguarded())
        .await
        .expect("so that inviting him is not `already here`");
    let also_refused = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam-with-an-account@westlabs.com", "member")),
    )
    .await
    .expect_err("nothing here can prove an address");
    assert_eq!(also_refused.message, copy::NO_WAY_TO_PROVE_AN_ADDRESS);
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
    //
    // **Read off the outcome, and it used to be read off `password`.** That
    // worked while an invitation that made an account handed one back; the
    // code-first first sign-in removes the hand-over, so `password` is now
    // `None` for every outcome and asserting it says nothing about whether
    // an account was made. `outcome` is the field that still distinguishes
    // them, and it is the one this was always about.
    assert_eq!(
        written.0.outcome,
        InvitationOutcome::Waiting,
        "an account was made for somebody who already has one"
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

    // **The control**, in the same fixture: an address with no account at
    // all, which must come out the other way. Without it the assertion above
    // would pass on a build where inviting never makes an account.
    let fresh = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("kim@westlabs.com", "member")),
    )
    .await
    .expect("an address nobody has an account at");
    assert_eq!(
        fresh.0.outcome,
        InvitationOutcome::AccountCreated,
        "the control: a brand-new address still gets an account made for it"
    );
    // And the account is really there, with no password — which is what the
    // first sign-in needs and what `password` can no longer say.
    let made = f
        .state
        .accounts
        .account_without_a_password_at("kim@westlabs.com")
        .await
        .expect("asking")
        .expect("an account was made, and it has never had a password");
    assert_eq!(made.1, "kim@westlabs.com");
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
    // The address has no account, so it is the first-sign-in way that is
    // missing. `code+password` is not in this operator's ceiling at all, and
    // it would need the same absent relay if it were.
    assert_eq!(refused.message, copy::NO_WAY_IN_FOR_A_NEW_ACCOUNT);

    // The control: the same ceiling, with a relay.
    //
    // **`code+password` is in it too**, and that is not padding. The address
    // below has no account, so what has to be walkable is the way the
    // account this is about to make can walk — and an operator who narrows
    // to `password+code` alone has not permitted it.
    // `an_operator_who_permits_only_password_code_cannot_invite_a_stranger`
    // is that state on its own.
    let mut f = fixture().await;
    f.state.policy = crate::auth::Policy::permitting(&[Way::PasswordCode, Way::CodeThenPassword]);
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
/// **And what does not, which is now two things rather than one.** The
/// message has never carried a credential — a secret link under another name
/// is the shape the owner rejected — and as of this release it does not tell
/// anybody to go and ask for one either. The sentence *Ask {inviter} for its
/// password* was the credential relay this ticket closes, and it is asserted
/// absent by name: a build that stopped returning the password on the
/// response but left the mail saying to ask for it would be worse than
/// either half alone.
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
    assert_eq!(written.outcome, InvitationOutcome::AccountCreated);
    assert!(
        written.password.is_none(),
        "an invited account has no password to hand over any more. This is \
         the field the clients open their hand-over panel on, so this is \
         what makes that panel stop appearing"
    );

    let one = sink.only();
    assert_eq!(one.rcpt_to, vec!["sam@westlabs.com".to_string()]);
    assert_eq!(
        one.header("Subject").as_deref(),
        Some("admin invited you to Firetower"),
        "the organisation has not been named yet, so the message says \
         Firetower rather than inventing one"
    );
    // Soft line breaks taken out: the transport encodes the body as
    // quoted-printable, so a sentence that runs past the limit arrives split
    // with a `=` at the join. Asserting on the raw bytes would make these
    // cases depend on where a word happens to fall.
    let body = one.body().replace("=\r\n", "").replace("=\n", "");
    assert!(body.contains("as an administrator"), "{body}");
    assert!(
        !body.contains("password."),
        "the message must not tell him to ask anybody for a password. That \
         sentence was the credential relay this ticket closes: {body}"
    );
    assert!(
        !body.to_lowercase().contains("ask admin"),
        "nor name the person to ask: {body}"
    );
    assert!(
        body.contains("Set up your account at https://ft.westlabs.com"),
        "it sends him to the product, at the public address: {body}"
    );
    assert!(
        body.contains("choose your\nown password") || body.contains("choose your own password"),
        "and says the password will be his own: {body}"
    );
    assert!(
        body.contains("code to confirm this address"),
        "what adds him is confirming the address: {body}"
    );
}

/// **The ticket, in one test: invitation to signed-in, with no credential
/// passing through another human.**
///
/// Everything else in this file and in `crate::invitations::tests` checks a
/// part. This is the whole act, through the handlers a client calls, in the
/// order a client calls them — and the thing it is really asserting is a
/// negative: at no point does a password exist anywhere except in the head
/// of the person it belongs to.
///
/// So it checks the three places one used to be, and would be again if any
/// part of this were half-done:
///
/// 1. the **response** to the administrator who invited them. This is the
///    field both clients open their hand-over panel on, so an absent
///    password here is what makes that panel stop appearing;
/// 2. the **message** that reaches the mailbox, which must neither carry a
///    password nor tell anybody to go and ask for one;
/// 3. the **row**, which must hold no hash at all — a password that is
///    minted and merely not returned shuts the very door this feature
///    needs, and would leave it inert in a way that looks like it works.
///
/// And then it walks the way in and comes out the other side with a session,
/// a membership, and a proven address.
#[tokio::test]
async fn an_invited_person_gets_in_with_no_credential_through_anybody_else() {
    let sink = Sink::open().await;
    let f = fixture_with(Some(&format!("127.0.0.1:{}", sink.port))).await;
    // The relay has to be *proved* for `code+password` to be completable,
    // which is `mail::available`'s stricter question. The environment arm
    // takes an operator at their word, so this fixture already satisfies it.
    let there = Reachable::of(&f.state).await;
    assert!(
        f.state.sign_in.can_walk_a_first_signin(&there).await,
        "the premise: this deployment can let a brand-new account in"
    );

    // ── 1. the administrator invites, and is handed nothing ──────────
    let written = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("an invitation");
    assert_eq!(written.outcome, InvitationOutcome::AccountCreated);
    assert!(
        written.password.is_none(),
        "the administrator is given no password to pass on. That is the ticket"
    );

    // ── 2. the message says to set it up, and names no credential ────
    let delivered = sink.only();
    let body = delivered.body().replace("=\r\n", "").replace("=\n", "");
    assert!(!body.to_lowercase().contains("ask admin"), "{body}");
    assert!(body.contains("Set up your account at"), "{body}");

    // ── 3. and the row holds no password at all ──────────────────────
    let sam = f
        .state
        .accounts
        .account_at("sam@westlabs.com")
        .await
        .unwrap()
        .expect("an account was made");
    let who = ft_core::UserId::from_stored(sam.id.clone());
    let hash: Option<String> = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
        .bind(&sam.id)
        .fetch_one(&f.state.db.pool().unguarded())
        .await
        .expect("the row");
    assert_eq!(
        hash, None,
        "no password was minted. One that exists and is never said still \
         shuts the only door this account has"
    );
    assert!(
        !f.state.accounts.is_member(&f.org, &who).await.unwrap(),
        "and no membership yet: it follows a proven address"
    );

    // ── the way in, as a client walks it ─────────────────────────────
    let _ = crate::api::auth::first_signin(
        axum::extract::State(f.state.clone()),
        // Any address. This fixture sets no billing URL, so
        // `auth::first_signins` is not consulted at all — which is the
        // guarantee `api::auth` holds for self-hosters and this walk is one
        // more deployment where it is true.
        crate::auth::Caller(crate::auth::Caller::UNKNOWN),
        Json(crate::api::auth::FirstSignIn {
            email: "sam@westlabs.com".into(),
        }),
    )
    .await
    .expect("asking for a code");

    let code: String = sink.delivered()[1]
        .body()
        .lines()
        .map(|l| l.chars().filter(char::is_ascii_digit).collect::<String>())
        .find(|digits| digits.len() == 8)
        .expect("the code, on a line of its own");

    let accepted = crate::api::auth::answer_first_code(
        axum::extract::State(f.state.clone()),
        Json(crate::api::auth::FirstCodeAnswer {
            email: "sam@westlabs.com".into(),
            code: code.clone(),
        }),
    )
    .await
    .expect("the code out of his own mailbox")
    .0;

    let inside = crate::api::auth::choose_first_password(
        axum::extract::State(f.state.clone()),
        Default::default(),
        Json(crate::api::auth::FirstPasswordChoice {
            setup: accepted.setup,
            password: "a-password-nobody-else-knows".into(),
        }),
    )
    .await
    .expect("his own password")
    .0;

    // ── and he is in, with the membership the invitation was for ─────
    assert!(!inside.token.is_empty(), "a session");
    assert!(
        inside.user.email_proven,
        "the address is proven, which is what completes the invitation"
    );
    assert!(
        f.state.accounts.is_member(&f.org, &who).await.unwrap(),
        "and the membership exists, written in the same transaction"
    );
    assert!(
        f.state
            .invitations
            .outstanding(&f.org)
            .await
            .unwrap()
            .is_empty(),
        "the invitation is accepted rather than left standing"
    );

    // **The negative, stated once more against the bytes.** Neither message
    // that reached the mailbox carries the password he chose, and neither
    // carries a password at all.
    for message in sink.delivered() {
        assert!(
            !message.carries("a-password-nobody-else-knows"),
            "nothing he chose went into a mailbox"
        );
    }
}

/// **An operator who narrows to `password+code` cannot invite a stranger**,
/// and is told which way is missing.
///
/// `FIRETOWER_AUTH_METHODS` is a ceiling the administrator cannot step
/// outside, so a deployment that permits only `password+code` has no way in
/// that an account with no password can walk — and the account an invitation
/// would make has none. Refused rather than written and stranded.
///
/// The control is the same ceiling with `code+password` in it.
#[tokio::test]
async fn an_operator_who_permits_only_password_code_cannot_invite_a_stranger() {
    let mut f = fixture().await;
    f.state.policy = crate::auth::Policy::permitting(&[Way::PasswordCode]);
    f.state.sign_in = SignIn::opened(f.state.policy.clone(), f.state.db.pool().clone())
        .await
        .expect("the policy row");

    let refused = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect_err("the account this would make could never get in");
    assert_eq!(refused.message, copy::NO_WAY_IN_FOR_A_NEW_ACCOUNT);
    assert!(
        f.state
            .accounts
            .account_at("sam@westlabs.com")
            .await
            .unwrap()
            .is_none(),
        "and no account was made for somebody who could never use it"
    );

    // The control: the ceiling an operator who wants invitations sets.
    let mut f = fixture().await;
    f.state.policy = crate::auth::Policy::permitting(&[Way::PasswordCode, Way::CodeThenPassword]);
    f.state.sign_in = SignIn::opened(f.state.policy.clone(), f.state.db.pool().clone())
        .await
        .expect("the policy row");
    let _ = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("with both ways permitted, a stranger can be invited");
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

/// **A door that is a code and nothing else can invite somebody who has no
/// account**, and could not.
///
/// This is the dead end the release that wired `code` and `google` left
/// behind, and it is the half of it that lived on the server. The handler
/// asked `SignIn::can_walk_a_first_signin`, which is `code+password` by
/// another name, when what it needed to know was whether the account it was
/// about to make — with no password — could get in and prove its address.
/// On `FIRETOWER_AUTH_METHODS=code,google` those are different answers, so
/// every invitation to a new colleague was refused with
/// `NO_WAY_IN_FOR_A_NEW_ACCOUNT` — a sentence that points at *Add a person*,
/// which the People pane does not draw where an address can be proven.
///
/// **The two premises are asserted before the act**, and they are the
/// discriminating pair: the old question answers false here and the new one
/// answers true. A fixture where both agreed could not tell the fix from the
/// defect.
///
/// **Google is the other half of that door and is not exercised here.**
/// `Reachable::google` is `state.google.is_some()` and this fixture
/// registers no client, so `google` stands and is not completable — which
/// the `modes` assertion below states rather than leaves implied.
/// `auth::policy::tests::an_account_with_no_password_gets_in_by_a_code_or_by_google`
/// is where that way's half is covered.
#[tokio::test]
async fn a_door_that_is_only_a_code_can_invite_somebody_who_has_no_account() {
    let sink = Sink::open().await;
    let mut f = fixture_with(Some(&format!("127.0.0.1:{}", sink.port))).await;
    // `FIRETOWER_AUTH_METHODS=code,google`, which is what the hosted product
    // stands since 0.92.0.
    f.state.policy = crate::auth::Policy::permitting(&[Way::Code, Way::Google]);
    f.state.sign_in = SignIn::opened(f.state.policy.clone(), f.state.db.pool().clone())
        .await
        .expect("the policy row");

    let there = Reachable::of(&f.state).await;
    assert_eq!(
        f.state.sign_in.modes(&there).await,
        vec!["code"],
        "the door: a code, and no password step anywhere in it. Google is \
         permitted and has no registered client here, so it is not offered"
    );
    assert!(
        !f.state.sign_in.can_walk_a_first_signin(&there).await,
        "the premise, and the defect: the question the handler used to ask \
         is about `code+password`, which this deployment does not stand"
    );
    assert!(
        f.state
            .sign_in
            .can_prove_an_address_with_no_password(&there)
            .await,
        "and the question it asks now, which is about the account rather \
         than about a named way"
    );

    let written = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("a colleague with no account can be invited on a passwordless door");
    assert_eq!(written.outcome, InvitationOutcome::AccountCreated);

    // **And it is not a dead end**, which is the thing the refusal was
    // wrong about. The account that was just made has no password, and the
    // one read behind both `POST /auth/code` and the Google callback —
    // `account_a_code_may_sign_in` — finds it anyway, because it carries no
    // password term. That read is why `code` belongs in the set at all.
    let waiting = f
        .state
        .accounts
        .account_without_a_password_at("sam@westlabs.com")
        .await
        .expect("asking")
        .expect("the account was made and has never had a password");
    assert_eq!(waiting.1, "sam@westlabs.com");
    assert!(
        f.state
            .accounts
            .account_a_code_may_sign_in("sam@westlabs.com")
            .await
            .expect("asking")
            .is_some(),
        "a code can sign this account in, so the invitation it is waiting on \
         can complete. Without this the invitation above is a row nobody can \
         ever take up"
    );

    // And the whole way round: the code's own endpoint proves the address
    // and the membership lands.
    let who = ft_core::UserId::from_stored(waiting.0.as_str().to_string());
    let proof = f
        .state
        .accounts
        .prove_email(&who, "sam@westlabs.com")
        .await
        .expect("the address is proven, as answering a code does it");
    assert_eq!(
        proof.joined.len(),
        1,
        "and the invitation becomes a membership"
    );
}

/// **The message to a brand-new colleague says what this door will actually
/// ask them for.**
///
/// It ended *You choose your own password*, which was true of every
/// deployment that could reach it while `code+password` was the only way in
/// for an account with no password. On a door that is a code or Google it is
/// false, and it is the first thing somebody reads about a product they have
/// never used.
///
/// **Both deployments are driven here**, because the claim is a difference
/// and one of them alone cannot show one. The self-hosted body is asserted
/// **whole**, not by a substring: that message must not move at all, and a
/// `contains` would stay green over a reworded sentence beside the one it
/// quotes.
#[tokio::test]
async fn the_message_says_what_this_door_asks_for_and_no_more() {
    // ── The self-hosted door: a password is chosen, and the message has
    //    not changed by one character ──────────────────────────────────
    let sink = Sink::open().await;
    let f = fixture_with(Some(&format!("127.0.0.1:{}", sink.port))).await;
    let there = Reachable::of(&f.state).await;
    assert!(
        f.state
            .sign_in
            .a_first_signin_ends_in_a_password(&there)
            .await,
        "the premise: here the only way in for an account with no password \
         ends by setting one"
    );

    let written = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("an invitation");
    let on = written
        .invitation
        .expires_at
        .format("%-d %B %Y")
        .to_string();
    let body = sink.only().body().replace("=\r\n", "").replace("=\n", "");
    assert_eq!(
        body.trim_end(),
        format!(
            "admin invited you to Firetower as a member.\n\n\
             Set up your account at https://ft.westlabs.com\n\n\
             Firetower emails you a code to confirm this address. You choose your own \
             password, and you join Firetower when you do.\n\n\
             The invitation expires on {on}."
        ),
        "a self-hosted invitation is the message it has always been"
    );

    // ── The passwordless door: the same act, and no password in it ─────
    let sink = Sink::open().await;
    let mut f = fixture_with(Some(&format!("127.0.0.1:{}", sink.port))).await;
    f.state.policy = crate::auth::Policy::permitting(&[Way::Code, Way::Google]);
    f.state.sign_in = SignIn::opened(f.state.policy.clone(), f.state.db.pool().clone())
        .await
        .expect("the policy row");
    let there = Reachable::of(&f.state).await;
    assert!(
        !f.state
            .sign_in
            .a_first_signin_ends_in_a_password(&there)
            .await,
        "the premise: nothing here will ever ask them for a password"
    );

    let written = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("an invitation");
    let on = written
        .invitation
        .expires_at
        .format("%-d %B %Y")
        .to_string();
    let body = sink.only().body().replace("=\r\n", "").replace("=\n", "");
    assert_eq!(
        body.trim_end(),
        format!(
            "admin invited you to Firetower as a member.\n\n\
             Sign in at https://ft.westlabs.com\n\n\
             You join Firetower when you confirm this address.\n\n\
             The invitation expires on {on}."
        ),
        "and it names no mechanism: this door can be a code, or Google, or \
         both, and the page handles whichever it is"
    );
    assert!(
        !body.to_lowercase().contains("password"),
        "the word must not survive anywhere in it: {body}"
    );

    // ── And a door standing both, which is the case `all` is for ───────
    //
    // **`code+password` and `code` together.** The client draws the
    // passwordless door wherever `code` is offered — `signin.ts`'s
    // `atTheDoor` — so the person walks the bare code and is never asked to
    // choose anything. An `any` over the ways would promise a password here
    // and be wrong; this is the fixture that tells the two apart, and
    // neither deployment above can.
    let sink = Sink::open().await;
    let mut f = fixture_with(Some(&format!("127.0.0.1:{}", sink.port))).await;
    f.state.policy = crate::auth::Policy::permitting(&[Way::CodeThenPassword, Way::Code]);
    f.state.sign_in = SignIn::opened(f.state.policy.clone(), f.state.db.pool().clone())
        .await
        .expect("the policy row");
    let there = Reachable::of(&f.state).await;
    assert_eq!(
        f.state.sign_in.modes(&there).await,
        vec!["code+password", "code"],
        "the premise: both are offered, and only one of them sets a password"
    );
    assert!(
        !f.state
            .sign_in
            .a_first_signin_ends_in_a_password(&there)
            .await,
        "a door that offers a bare code is a door somebody gets through          without choosing a password, whatever else is standing beside it"
    );
    let _ = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("an invitation");
    let body = sink.only().body().replace("=\r\n", "").replace("=\n", "");
    assert!(
        !body.to_lowercase().contains("password"),
        "so the message promises none: {body}"
    );
}

/// **A deployment standing `password` and `password+code` is untouched by
/// all of this.**
///
/// The owner's hardest standing constraint, as a test rather than as a line
/// in a pull request. Three things have to be identical on the self-hosted
/// door, and they fail differently:
///
/// 1. the **refusal** — a `password+code` door still cannot invite an
///    address with no account, because the account it would make has no
///    password to open that way with, and it is still told the same
///    sentence;
/// 2. what the **default** door does — `password` with `code+password`
///    behind it still invites, still makes the account, and still ends in a
///    password the person chooses;
/// 3. the **message**, which
///    `the_message_says_what_this_door_asks_for_and_no_more` asserts whole.
///
/// The widened predicate adds `code` and `google` and takes nothing away,
/// which is the claim this drives rather than asserts.
#[tokio::test]
async fn a_self_hosted_door_answers_exactly_as_it_did() {
    // 1. `password+code` alone: refused, and by the same sentence.
    let mut f = fixture().await;
    f.state.policy = crate::auth::Policy::permitting(&[Way::Password, Way::PasswordCode]);
    f.state.sign_in = SignIn::opened(f.state.policy.clone(), f.state.db.pool().clone())
        .await
        .expect("the policy row");
    let there = Reachable::of(&f.state).await;
    assert!(
        !f.state
            .sign_in
            .can_prove_an_address_with_no_password(&there)
            .await,
        "every way standing here asks for a password the new account has not \
         got"
    );
    let refused = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect_err("the account this would make could never get in");
    assert_eq!(refused.message, copy::NO_WAY_IN_FOR_A_NEW_ACCOUNT);
    assert!(
        f.state
            .accounts
            .account_at("sam@westlabs.com")
            .await
            .unwrap()
            .is_none(),
        "and nothing was written for somebody who could never use it"
    );

    // 2. The default self-hosted door: `password`, with `code+password`
    //    behind it. It invites, as it always has.
    let mut f = fixture().await;
    f.state.policy =
        crate::auth::Policy::permitting(&[Way::Password, Way::PasswordCode, Way::CodeThenPassword]);
    f.state.sign_in = SignIn::opened(f.state.policy.clone(), f.state.db.pool().clone())
        .await
        .expect("the policy row");
    let there = Reachable::of(&f.state).await;
    assert!(
        f.state
            .sign_in
            .can_prove_an_address_with_no_password(&there)
            .await
    );
    assert!(
        f.state
            .sign_in
            .a_first_signin_ends_in_a_password(&there)
            .await,
        "and the message it sends is still the one about choosing a password"
    );
    let written = invite(
        Acting(f.state.clone()),
        Extension(f.admin.clone()),
        Json(asking("sam@westlabs.com", "member")),
    )
    .await
    .expect("the default self-hosted door still invites");
    assert_eq!(written.outcome, InvitationOutcome::AccountCreated);
}
