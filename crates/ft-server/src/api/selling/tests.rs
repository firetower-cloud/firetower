//! Buying an organisation, through the real router and the real gate.
//!
//! Every test here drives the shipped application rather than calling a
//! handler, for `api::organizations::tests`' reason: these routes are
//! **mounted conditionally**, and a test that called the handler function
//! would pass identically on a build where the route was never registered —
//! which is the one property a self-hoster depends on.
//!
//! ## What is asserted here, and what is not
//!
//! Here: who may reach these routes and what is absent without
//! configuration. **Not here:** anything about Stripe, or about what
//! Firetower Cloud does with a registration — that is the other repository's,
//! it is tested there against a real key, and a fake of it in this crate
//! would be this repository asserting its own beliefs about somebody else's
//! API.

use super::*;
use crate::accounts::Accounts;
use crate::billing::cloud::Selling;
use crate::db::Db;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use std::net::SocketAddr;
use tower::ServiceExt as _;

/// A deployment that has been told where its Firetower Cloud is.
fn configured() -> Arc<Selling> {
    Arc::new(
        Selling::new("http://127.0.0.1:1/unreachable-on-purpose", "a-credential")
            .expect("a client"),
    )
}

struct Fixture {
    app: axum::Router,
    accounts: Accounts,
    db: Db,
}

/// An installation, with or without a Firetower Cloud to sell through.
async fn fixture(selling: Option<Arc<Selling>>) -> Fixture {
    let (db, _admin) = Db::open_for_test_owned().await.expect("a test database");
    let accounts = Accounts::new(db.pool().clone());
    let here = db.org().await.expect("the installation's organisation");
    let org = crate::org::Org::resolved(here);

    let vault = Arc::new(crate::vault::Vault::new(
        db.pool().clone(),
        crate::vault::crypto::RootKey::generate(),
    ));
    let policy = crate::auth::Policy::signing_in();
    let sign_in = crate::auth::SignIn::opened(policy.clone(), db.pool().clone())
        .await
        .expect("the policy row the migration seeds");
    let state = crate::AppState {
        names: crate::preview::Names::from_vault(&vault, &org),
        invitations: crate::invitations::Invitations::new(db.pool().clone()),
        access: crate::access::Access::new(db.pool().clone()),
        skills: crate::skills::Skills::new(db.pool().clone()),
        roles: crate::roles::Roles::new(db.pool().clone()),
        agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
        projects: crate::projects::Projects::new(db.pool().clone()),
        limits: crate::limits::Limits::new(db.pool().clone()),
        updates: crate::updates::Updates::new(db.pool().clone()),
        connections: crate::providers::Connections::opened(db.pool().clone())
            .await
            .expect("the git hosts"),
        policy: policy.clone(),
        sign_in,
        provisioning: Default::default(),
        billing: Default::default(),
        accounts: accounts.clone(),
        fleet: crate::fleet::Fleet::new(db.clone()),
        db: db.clone(),
        vault,
        key_source: "test".into(),
        home: std::env::temp_dir(),
        pending: Default::default(),
        renewals: Default::default(),
        forwards: Default::default(),
        previews: Default::default(),
        mail: Default::default(),
        public_url: "http://localhost:3000".into(),
        api_url: "http://localhost:4400".into(),
        machines: None,
        selling,
    };

    let app = crate::build_router(state, true, policy, accounts.clone());
    Fixture { app, accounts, db }
}

impl Fixture {
    /// A request through the real router, as a signed-in session or as
    /// nobody.
    async fn call(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json");
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let mut request = request
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .expect("a request");
        request
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(SocketAddr::from((
                [203, 0, 113, 9],
                44000,
            ))));
        let response = self
            .app
            .clone()
            .oneshot(request)
            .await
            .expect("the application answered");
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("a body");
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, body)
    }

    /// Somebody who signed up and is **in no organisation**, which is the
    /// state this whole flow exists for.
    ///
    /// `create_signup_user` is the real path: an account with no password and
    /// no membership, exactly as `POST /auth/signup` leaves one.
    async fn signed_up_as(&self, email: &str) -> String {
        let made = self
            .accounts
            .create_signup_user(email)
            .await
            .expect("an account");
        let crate::accounts::SignedUp::Created(account) = made else {
            panic!("that address already had an account");
        };
        self.accounts
            .open_session_for_test(&ft_core::UserId::from_stored(account.id))
            .await
            .expect("a session")
    }
}

// ── the self-hoster's half ─────────────────────────────────────────────────

/// **An installation that sells nothing serves none of these routes.**
///
/// The hardest rule in the brief, and it is asserted against the contract the
/// router produces rather than by reasoning about a flag. A 404 and not a
/// refusal: there is no feature here to be told you do not have.
///
/// The control is the second half. Without it this assertion holds just as
/// well for a build where `selling::router()` was empty or the merge had been
/// deleted — which is the same green for the opposite reason, and is the
/// mistake `the_machines_routes_are_absent_without_a_supplier` records
/// catching once already.
#[test]
fn the_selling_routes_are_absent_without_a_firetower_cloud() {
    let (_, without) = crate::api::router_for(None, None).split_for_parts();
    let leaked: Vec<&String> = without
        .paths
        .paths
        .keys()
        .filter(|path| path.contains("for-me") || path.contains("checkout-session"))
        .collect();
    assert!(
        leaked.is_empty(),
        "an installation that sells nothing is serving the routes that sell: \
         {leaked:?}"
    );

    let selling = configured();
    let (_, with) = crate::api::router_for(None, Some(&selling)).split_for_parts();
    let served: Vec<&String> = with
        .paths
        .paths
        .keys()
        .filter(|path| path.contains("for-me") || path.contains("checkout-session"))
        .collect();
    assert_eq!(
        served.len(),
        2,
        "the control: a deployment that sells organisations serves the two \
         routes that do it, and it serves {served:?}"
    );
}

/// Renting and selling are two switches, and neither turns the other on.
///
/// A deployment can legitimately have either: an installation that rents
/// machines from Firetower Cloud is not necessarily one that sells
/// organisations through it, and the brief's self-hoster has neither.
#[test]
fn renting_and_selling_are_decided_separately() {
    let selling = configured();
    let (_, selling_only) = crate::api::router_for(None, Some(&selling)).split_for_parts();
    assert!(
        !selling_only
            .paths
            .paths
            .keys()
            .any(|path| path.contains("machines")),
        "configuring a Firetower Cloud to sell through mounted the renting \
         routes as well"
    );
}

// ── who may reach them ─────────────────────────────────────────────────────

/// Nobody signed in reaches any of them.
#[tokio::test]
async fn an_unauthenticated_request_is_refused() {
    let fixture = fixture(Some(configured())).await;
    let (status, _) = fixture
        .call(
            "POST",
            "/api/v1/organizations/for-me",
            None,
            Some(json!({ "name": "Acme", "billingEmail": "billing@acme.example" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// **Somebody who does not administer an organisation cannot reach its
/// billing**, and the refusal does not say whether it exists.
///
/// This is the only thing standing between a session and somebody else's
/// money: Firetower Cloud believes this deployment about which organisations
/// exist, so a route that forwarded an id without checking would let anybody
/// with a session open a payment page for any organisation here.
///
/// Both ids are asserted together on purpose. One that exists and one that
/// does not must give the **same** answer, or the refusal is an oracle for
/// which organisations are on this installation.
#[tokio::test]
async fn somebody_who_does_not_administer_an_organisation_cannot_reach_its_billing() {
    let fixture = fixture(Some(configured())).await;
    let token = fixture.signed_up_as("stranger@example.com").await;
    let real = fixture.db.org().await.expect("the installation's own");

    let mut answers = Vec::new();
    for org in [real.as_str(), "o_01jf8s7k3n9q2wz4y6b0t5mxdc"] {
        for (method, suffix) in [
            ("POST", "/checkout-session"),
            ("POST", "/subscription"),
            ("GET", "/subscription"),
        ] {
            let body = (method == "POST").then(|| json!({ "plan": "team", "seats": 3 }));
            let (status, answer) = fixture
                .call(
                    method,
                    &format!("/api/v1/organizations/{org}{suffix}"),
                    Some(&token),
                    body,
                )
                .await;
            assert_eq!(
                status,
                StatusCode::NOT_FOUND,
                "{method} {org}{suffix} answered {status}"
            );
            answers.push(answer["message"].as_str().unwrap_or_default().to_string());
        }
    }

    // **The same sentence for both**, which is what stops it being an
    // oracle. A handler that said "you do not administer that" for the real
    // one and "no such organisation" for the invented one would pass every
    // status assertion above.
    assert_eq!(
        answers
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        1,
        "an organisation that exists and one that does not were answered \
         differently, which says which organisations are on this \
         installation: {answers:?}"
    );
}

/// **An account that is already in an organisation may not create a second
/// one**, which is the gate that replaces the provisioning credential.
///
/// The installation's first administrator is in one, so they are the case.
/// Asserted through the real router, and the refusal names the condition
/// rather than a Firetower Cloud outage — the client here is pointed at an
/// address nothing answers on, so a handler that checked nothing would fail
/// with a 502 and this would catch it either way.
#[tokio::test]
async fn somebody_already_in_an_organisation_cannot_create_a_second() {
    let fixture = fixture(Some(configured())).await;
    // The installation's own first administrator, with the
    // replace-your-password flag cleared: that flag is checked before every
    // other refusal and would answer this request before the gate did.
    let id: String = sqlx::query_scalar("SELECT id FROM users WHERE username = $1")
        .bind("admin")
        .fetch_one(fixture.db.pool())
        .await
        .expect("the installation's first administrator");
    sqlx::query("UPDATE users SET must_change_password = false WHERE id = $1")
        .bind(&id)
        .execute(fixture.db.pool())
        .await
        .expect("clearing the flag");
    let token = fixture
        .accounts
        .open_session_for_test(&ft_core::UserId::from_stored(id))
        .await
        .expect("a session");

    let (status, body) = fixture
        .call(
            "POST",
            "/api/v1/organizations/for-me",
            Some(&token),
            Some(json!({ "name": "Acme", "billingEmail": "billing@acme.example" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(
        body["message"],
        copy::ALREADY_IN_AN_ORGANISATION,
        "the refusal is not the one about already having an organisation, so \
         the gate was not what refused: {body}"
    );
}

/// **A registration interrupted halfway heals into one organisation, not
/// two.**
///
/// This call writes an organisation here and then registers it with
/// Firetower Cloud, in that order. A crash or an outage between the two
/// leaves somebody with an organisation that has no billing identity — and
/// if the retry were refused for *already being in an organisation*, that is
/// a person who can never pay and can never try again.
///
/// So the retry re-registers what is already there. Firetower Cloud's own
/// registration is idempotent — 200 and the same customer — which is what
/// makes that safe.
///
/// The client here points at an address nothing answers on, so **both** calls
/// fail at the second step. That is the fixture: it holds the window open for
/// the whole test rather than for a few milliseconds. What is asserted is
/// that the second call created nothing.
#[tokio::test]
async fn a_registration_interrupted_halfway_heals_into_one_organisation() {
    let fixture = fixture(Some(configured())).await;
    let token = fixture.signed_up_as("buyer@example.com").await;
    let ask = || {
        fixture.call(
            "POST",
            "/api/v1/organizations/for-me",
            Some(&token),
            Some(json!({ "name": "Acme", "billingEmail": "billing@acme.example" })),
        )
    };

    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM organizations")
        .fetch_one(fixture.db.pool())
        .await
        .expect("counting organisations");

    let (first, body) = ask().await;
    assert_eq!(
        first,
        StatusCode::BAD_GATEWAY,
        "the fixture is wrong: Firetower Cloud was supposed to be \
         unreachable, and it answered: {body}"
    );
    let after_one: i64 = sqlx::query_scalar("SELECT count(*) FROM organizations")
        .fetch_one(fixture.db.pool())
        .await
        .expect("counting organisations");
    assert_eq!(
        after_one,
        before + 1,
        "the organisation was not written before the registration, so there \
         is nothing for the retry to heal"
    );

    let (second, body) = ask().await;
    assert_eq!(second, StatusCode::BAD_GATEWAY, "{body}");
    let after_two: i64 = sqlx::query_scalar("SELECT count(*) FROM organizations")
        .fetch_one(fixture.db.pool())
        .await
        .expect("counting organisations");
    assert_eq!(
        after_two, after_one,
        "the retry created a second organisation, so somebody who was \
         interrupted once now administers two and is billed for neither"
    );
}
