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
    fixture_with(selling, Default::default()).await
}

/// The same, with a provisioning credential set.
///
/// Only the invalidation tests need one — every other route here is
/// session-authed — and `Default::default()` is the deployment that has set
/// none, which is what [`fixture`] keeps giving everything else.
async fn fixture_with(
    selling: Option<Arc<Selling>>,
    provisioning: crate::provisioning::Provisioning,
) -> Fixture {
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
        // No Google client: these tests are about selling, and
        // `Reachable::google` is false without one.
        google: None,
        // **The real one, built from the same `selling`**, so these tests
        // drive the gate the shipped application runs rather than a
        // default that refuses nobody. `fixture(None)` is a self-hoster and
        // gets a paywall that is off, which is the arrangement in
        // production and the thing several of these tests are about.
        paywall: crate::billing::paywall::Paywall::selling(
            selling.clone(),
            accounts.clone(),
            db.clone(),
        ),
        // And the seat ceiling from the same `selling`, for the same reason:
        // `fixture(None)` is a self-hoster and has to be the ungated one.
        seats: crate::billing::seats::Seats::selling(selling.clone(), db.clone()),
        names: crate::preview::Names::from_vault(&vault, &org),
        invitations: crate::invitations::Invitations::new(db.pool().clone()),
        access: crate::access::Access::new(db.pool().clone()),
        skills: crate::skills::Skills::new(db.pool().clone()),
        roles: crate::roles::Roles::new(db.pool().clone()),
        agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
        projects: crate::projects::Projects::new(db.pool().clone()),
        environments: crate::environments::Environments::new(db.pool().clone()),
        limits: crate::limits::Limits::new(db.pool().clone()),
        updates: crate::updates::Updates::new(db.pool().clone()),
        connections: crate::providers::Connections::opened(db.pool().clone())
            .await
            .expect("the git hosts"),
        policy: policy.clone(),
        sign_in,
        provisioning,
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

/// **A self-hoster has no way to delete an organisation**, and the absence is
/// a missing route rather than a refusal.
///
/// Its own test rather than a third filter on the one above, because the path
/// it has to look for is different in kind: `/api/v1/organizations/{orgId}`
/// is not a selling-shaped path and a substring filter for one would not find
/// it. It is also the assertion with the most behind it — this route cascades
/// thirty-eight tables — so what it is asserting should be legible on its
/// own.
///
/// **Asked of the method and not only of the path.** The path exists in both
/// builds: `POST /api/v1/organizations/{orgId}/...` and the rest of the
/// `organizations` surface are unconditional. A test that asked whether the
/// *path* appeared would be green on a build where the delete was mounted for
/// everybody.
#[test]
fn the_delete_route_is_absent_without_a_firetower_cloud() {
    let has_delete = |router: utoipa_axum::router::OpenApiRouter<crate::AppState>| {
        let (_, api) = router.split_for_parts();
        api.paths
            .paths
            .iter()
            .filter(|(path, _)| path.as_str() == "/api/v1/organizations/{orgId}")
            .any(|(_, item)| item.delete.is_some())
    };

    assert!(
        !has_delete(crate::api::router_for(None, None)),
        "a self-hosted installation is serving a route that deletes an \
         organisation and everything filed under it. Nothing asked for that \
         door, and the checks behind it — what this organisation rents, and \
         what Firetower Cloud says it is paying for — are questions a \
         deployment with no Firetower Cloud cannot even ask"
    );

    let selling = configured();
    assert!(
        has_delete(crate::api::router_for(None, Some(&selling))),
        "the control: a deployment that sells organisations serves the route \
         that deletes one. Without this the assertion above would hold \
         against a build where the route had been deleted outright"
    );
}

/// **And a self-hoster with a leased host reaches none of it**, which is the
/// behavioural half of the pin above.
///
/// The route test proves the door is not mounted. This proves what that is
/// worth: an installation with no Firetower Cloud, holding an organisation
/// whose host carries a lease, answers the request without reading the
/// lease, without calling anybody and without deleting anything.
///
/// **`fixture(None)` is the self-hoster**, which is what makes this a pin
/// rather than a restatement: `AppState::selling` is `None`, so
/// `delete_my_organisation` is not in the router and `still_running` — the
/// only thing in this change that reads `hosts.lease` or reaches the network
/// — has no caller at all.
///
/// `hosts.lease` is written here to make the point that it would not matter
/// if one somehow existed. In production it never does: `set_host_lease` is
/// the only writer of that column, the only caller is the renting surface,
/// and that surface is absent for the same reason this route is.
#[tokio::test]
async fn a_self_hosted_installation_never_reaches_the_delete_refusal() {
    let fixture = fixture(None).await;

    let mine = fixture.an_organisation("Acme", "owner@acme.example").await;
    let org = crate::org::Org::resolved(mine.as_str());
    let scoped = fixture.db.as_org(org.clone());
    let owner: String = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind("owner@acme.example")
        .fetch_one(&fixture.db.pool().unguarded())
        .await
        .expect("the owner");
    let host = scoped
        .ensure_test_host("fire-01", &owner)
        .await
        .expect("a machine");
    scoped
        .set_host_lease(
            &host.id,
            Some(&ft_core::lease::Lease {
                reference: ft_core::lease::LeaseRef::from_stored("l_1"),
                shape: ft_core::lease::ShapeCode::from_stored("standard-4x16"),
                region: ft_core::lease::RegionCode::from_stored("eu"),
                state: ft_core::lease::LeaseState::Ready,
                releases_at: None,
            }),
        )
        .await
        .expect("a lease");

    let before = fixture.rows_of(&mine).await;
    let token = fixture.session_for("owner@acme.example").await;
    let (status, body) = fixture
        .call(
            "DELETE",
            &format!("/api/v1/organizations/{mine}"),
            Some(&token),
            None,
        )
        .await;

    // **Not a refusal from this change.** A 404 or a 405 is the router
    // saying there is no such door.
    assert!(
        status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED,
        "a self-hoster was answered {status} by a route that should not \\
         exist on their deployment: {body}"
    );
    // **And none of this module's sentences**, which is the half that says
    // the handler did not run. Its third step now *cancels a subscription*;
    // on a self-hosted installation that would be a call to a Firetower
    // Cloud that does not exist.
    let said = body["message"].as_str().unwrap_or_default();
    for sentence in [
        copy::NOT_CANCELLED_SO_NOT_DELETED,
        copy::not_deleted(true),
        copy::not_deleted(false),
    ] {
        assert_ne!(
            said, sentence,
            "a self-hoster was answered with one of the selling module's \\
             sentences, so the handler ran on a deployment that sells \\
             nothing: {body}"
        );
    }
    assert_eq!(
        fixture.rows_of(&mine).await,
        before,
        "a self-hoster's organisation was deleted"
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

// ── deleting an organisation ───────────────────────────────────────────────
//
// `DELETE /api/v1/organizations/{orgId}`. Thirty-eight tables cascade from
// the row this removes and nothing is recoverable, so every test here reads
// the **database** afterwards rather than the status code: a refusal that
// refused after deleting would pass a status assertion and fail a customer.

/// A Firetower Cloud that answers the cancel, on a real socket.
///
/// `updates::channel::tests::host`'s arrangement, for its reason: what
/// separates a 200 from a 502 from a connection that is refused is the
/// network, and the three have to stay apart all the way out to the client.
/// The alternative — a mocked `Selling` — would be this repository asserting
/// its own beliefs about a type it owns, which proves nothing about the
/// wiring.
///
/// What it answers is `{"cancelled": true, "status": "canceled"}`, which is
/// `SubscriptionCancelled` with the two fields this side reads. It records
/// **what it was asked**, so a test can assert the method, the path and the
/// credential rather than only that something happened.
struct CloudStub {
    selling: Arc<Selling>,
    asked: Arc<std::sync::Mutex<Vec<String>>>,
    _serving: tokio::task::JoinHandle<()>,
}

impl CloudStub {
    async fn answering(status_line: &'static str, body: &'static str) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recording = asked.clone();
        let serving = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut scratch = [0u8; 4096];
                let read = socket.read(&mut scratch).await.unwrap_or(0);
                recording
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&scratch[..read]).to_string());
                let answer = format!(
                    "{status_line}\r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(answer.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        Self {
            selling: Arc::new(
                Selling::new(format!("http://127.0.0.1:{port}"), "a-credential").expect("a client"),
            ),
            asked,
            _serving: serving,
        }
    }

    /// One where the organisation has **never been subscribed**.
    ///
    /// The far side's `not_found`. No longer what a deletable organisation
    /// looks like — this route no longer reads the subscription before
    /// deleting — and kept because it is still a legitimate answer from
    /// Firetower Cloud to other calls here, and because a 404 arriving on
    /// the cancellation is one of the things a delete has to survive.
    async fn unsubscribed() -> Self {
        Self::answering(
            "HTTP/1.1 404 Not Found",
            r#"{"error":{"code":"not_found","message":"We could not find that."}}"#,
        )
        .await
    }

    /// One that **cancels**, which is what a delete now asks for.
    ///
    /// `SubscriptionCancelled` with the two fields this side reads.
    /// `cancelled: true` is *that call ended something that was running*,
    /// which is the ordinary case for an organisation being deleted while
    /// it is being billed.
    ///
    /// **No amount on it, and that is the contract rather than a short
    /// fixture.** Firetower Cloud refunds the unused remainder of the
    /// period and does not report what it was: see `billing::cloud::Cancelled`,
    /// where the split is argued. A stub that answered a figure would be
    /// this repository inventing a field the far side does not send, and
    /// the first thing written against it would be a screen showing
    /// somebody a number nothing produces.
    async fn cancelling() -> Self {
        Self::answering(
            "HTTP/1.1 200 OK",
            r#"{"orgId":"o_x","cancelled":true,"status":"canceled",
                "endedAt":"2026-12-21T12:00:00Z"}"#,
        )
        .await
    }

    /// One where there was **nothing to cancel**, which is the retry and the
    /// organisation that never paid.
    ///
    /// The same 200 with `cancelled: false`. Both must delete: an
    /// organisation that never subscribed has nothing in the way, and a
    /// second delete after one whose last step failed must finish rather
    /// than refuse for ever.
    async fn nothing_to_cancel() -> Self {
        Self::answering(
            "HTTP/1.1 200 OK",
            r#"{"orgId":"o_x","cancelled":false,"status":null,"endedAt":null}"#,
        )
        .await
    }

    /// One where the organisation holds a subscription in this status.
    ///
    /// **`stripeSubscriptionId` is set**, which is what says a subscription
    /// exists: `ft-cloud-api` keeps one row per organisation with no
    /// history, so an organisation that intended to buy and was declined
    /// has a row and a null id.
    async fn subscribed(status: &'static str) -> Self {
        Self::answering(
            "HTTP/1.1 200 OK",
            Box::leak(
                format!(
                    r#"{{"orgId":"o_x","stripeSubscriptionId":"sub_live","plan":"team",
                        "seats":3,"priceCentsPerSeat":1500,"monthlyCents":4500,
                        "currency":"USD","status":"{status}"}}"#
                )
                .into_boxed_str(),
            ),
        )
        .await
    }

    fn requests(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Fixture {
    /// An organisation with somebody administering it, made the way the
    /// product makes one.
    async fn an_organisation(&self, name: &str, admin: &str) -> String {
        self.signed_up_as(admin).await;
        self.accounts
            .adopt_organization(name, admin)
            .await
            .expect("an organisation")
            .organization
            .id
            .as_str()
            .to_string()
    }

    /// A session for the account at this address.
    async fn session_for(&self, email: &str) -> String {
        let id: String = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
            .bind(email)
            .fetch_one(self.db.pool())
            .await
            .expect("an account at that address");
        sqlx::query("UPDATE users SET must_change_password = false WHERE id = $1")
            .bind(&id)
            .execute(self.db.pool())
            .await
            .expect("clearing the flag");
        self.accounts
            .open_session_for_test(&ft_core::UserId::from_stored(id))
            .await
            .expect("a session")
    }

    /// How many rows the organisation has, across the tables this delete has
    /// to empty and the one it must not.
    ///
    /// **Read unguarded**, because row-level security would otherwise filter
    /// these to the installation's own organisation and every count would be
    /// zero before the delete as well as after — which is the shape of green
    /// this whole programme keeps finding.
    async fn rows_of(&self, org: &str) -> std::collections::BTreeMap<&'static str, i64> {
        let mut counts = std::collections::BTreeMap::new();
        for table in [
            "organizations",
            "memberships",
            "principals",
            "org_settings",
            "secrets",
            "secret_access",
        ] {
            let column = if table == "organizations" {
                "id"
            } else {
                "org_id"
            };
            let n: i64 =
                sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE {column} = $1"))
                    .bind(org)
                    .fetch_one(&self.db.pool().unguarded())
                    .await
                    .unwrap_or_else(|e| panic!("counting {table}: {e}"));
            counts.insert(table, n);
        }
        counts
    }

    /// Put a credential and a read of it in the organisation's vault.
    ///
    /// Straight into the tables, because what is being tested is that they
    /// are **emptied**: going through `Vault` would test the vault's own
    /// encryption on the way in and prove nothing more about the delete.
    /// The path is the organisation's own id, because `secrets_path_unique`
    /// is a **global** unique index on `path` rather than one scoped by
    /// organisation — so two organisations cannot both file a credential at
    /// the same path, and a fixture that used a constant would fail on the
    /// second one.
    async fn a_credential_in(&self, org: &str) {
        sqlx::query(
            "INSERT INTO secrets (org_id, scope, name, owner, version, wrapped_key, \
                                  ciphertext, path) \
             VALUES ($1, 'org', 'GITHUB_TOKEN', '-', 1, '\\x00', '\\x00', $1::ltree)",
        )
        .bind(org)
        .execute(&self.db.pool().unguarded())
        .await
        .expect("a secret");
        sqlx::query(
            "INSERT INTO secret_access (org_id, scope, name, owner, action, reason, at, digest) \
             VALUES ($1, 'org', 'GITHUB_TOKEN', '-', 'read', 'a test', now(), 'd')",
        )
        .bind(org)
        .execute(&self.db.pool().unguarded())
        .await
        .expect("an access record");
    }

    /// An organisation **the way the provisioning route makes one**, whose
    /// administrator's identity is therefore filed inside it.
    ///
    /// [`Fixture::an_organisation`] is `adopt_organization`: an account that
    /// already exists, which signed up and whose *first* principal is in the
    /// installation's own organisation, given a **second** one here through
    /// `Whose::PersonAlsoIn`. Nothing in that organisation is referenced by a
    /// `users` row, so deleting it was never able to find
    /// `users_are_principals` — which is why a full green suite shipped a
    /// delete that failed on its first real use.
    ///
    /// `create_organization` is the other half of the product and the one
    /// production used: it mints the organisation **and its administrator**
    /// together, through `Whose::Person`, so `principals.id` *is* `users.id`
    /// and the row is in the organisation being deleted. Every organisation
    /// created through `POST /v1/organizations` is this shape.
    ///
    /// Returns the organisation id and the administrator's.
    async fn a_provisioned_organisation(&self, name: &str, who: &str) -> (String, String) {
        let made = self
            .accounts
            .create_organization(name, who, &format!("{who}@acme.example"))
            .await
            .expect("an organisation and its administrator");
        let org = made.organization.id.as_str().to_string();
        let admin = made.administrator.id.as_str().to_string();

        // **The premise, asserted rather than assumed.** If
        // `create_organization` ever stopped filing the administrator's
        // identity inside the new organisation, every test built on this
        // helper would go on passing while testing the easy shape — which is
        // exactly the failure this helper exists to stop repeating.
        let anchored: Option<String> =
            sqlx::query_scalar("SELECT org_id FROM principals WHERE id = $1")
                .bind(&admin)
                .fetch_optional(&self.db.pool().unguarded())
                .await
                .expect("the administrator's identity");
        assert_eq!(
            anchored.as_deref(),
            Some(org.as_str()),
            "this fixture exists to build an organisation that holds its \
             administrator's own principal — the row a `users` row \
             references — and it does not, so everything built on it is \
             testing the shape that already worked"
        );
        (org, admin)
    }

    /// A profile, a team, and the team using the profile.
    ///
    /// Straight into the tables, for [`Fixture::a_credential_in`]'s reason:
    /// what is being tested is that the organisation can be **deleted** with
    /// these rows in it, and going through `Roles` and `AgentTeams` would
    /// test their own validation on the way in and prove nothing more.
    ///
    /// `team_positions.role_id references roles(id) on delete restrict` is
    /// the only `restrict` in the schema, and `roles` cascades from
    /// `organizations` — so these three rows are what stop an organisation
    /// being deleted at all.
    async fn a_team_using_a_profile_in(&self, org: &str) {
        let plain = self.db.pool().unguarded();
        let author: Option<String> =
            sqlx::query_scalar("SELECT id FROM principals WHERE org_id = $1 AND kind = 'user'")
                .bind(org)
                .fetch_optional(&plain)
                .await
                .expect("somebody in the organisation");
        sqlx::query(
            "INSERT INTO roles (id, org_id, path, created_by, name, slug, does) \
             VALUES ($1 || '_role', $1, ($1 || '_role')::ltree, $2, 'Engineer', \
                     'engineer', 'writes code')",
        )
        .bind(org)
        .bind(&author)
        .execute(&plain)
        .await
        .expect("a profile");
        sqlx::query(
            "INSERT INTO agent_teams (id, org_id, path, created_by, name, slug) \
             VALUES ($1 || '_team', $1, ($1 || '_team')::ltree, $2, 'Delivery', 'delivery')",
        )
        .bind(org)
        .bind(&author)
        .execute(&plain)
        .await
        .expect("a team");
        let placed = sqlx::query(
            "INSERT INTO team_positions (id, team_id, role_id) \
             VALUES ($1 || '_lead', $1 || '_team', $1 || '_role')",
        )
        .bind(org)
        .execute(&plain)
        .await
        .expect("the team's lead")
        .rows_affected();
        // **A fixture that wrote nothing is the thing this programme keeps
        // finding.** Without this, a delete test built on it would be green
        // against a build with the blocker still in place.
        assert_eq!(placed, 1, "the team position this test turns on is absent");
    }

    /// Everything the organisation's own tables hold, plus the two rows
    /// outside them that a `users` row and a team position reference.
    async fn everything_an_organisation_accumulates(&self, org: &str) {
        self.a_credential_in(org).await;
        self.a_team_using_a_profile_in(org).await;
    }
}

/// **An administrator of one organisation cannot delete another.**
///
/// The assertion this whole route rests on. `administered` is a question
/// about a *person*, filtered by the user id their session proved, so there
/// is nothing in the request that can widen it — and this is that asserted
/// rather than read.
///
/// Three callers and one answer. The stranger who administers A, the ordinary
/// **member** of B, and nobody at all. A handler that checked "is an
/// administrator somewhere" would pass for the first; one that checked
/// membership rather than role would pass for the second.
///
/// **And the database afterwards**, which is what stops this passing against
/// a build that refuses after deleting. The counts are taken before and
/// compared after, so a delete that happened and was then reported as a 404
/// turns this red.
#[tokio::test]
async fn an_administrator_of_one_organisation_cannot_delete_another() {
    let stub = CloudStub::unsubscribed().await;
    let fixture = fixture(Some(stub.selling.clone())).await;

    let theirs = fixture
        .an_organisation("Beech", "owner@beech.example")
        .await;
    fixture.a_credential_in(&theirs).await;

    // Somebody who administers an organisation — just not this one.
    fixture.an_organisation("Acme", "owner@acme.example").await;
    let stranger = fixture.session_for("owner@acme.example").await;

    // And an ordinary member of the one being asked about.
    fixture
        .accounts
        .as_org(&crate::org::Org::resolved(theirs.as_str()))
        .create_user(
            &crate::org::Org::resolved(theirs.as_str()),
            "colleague",
            "colleague@beech.example",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("a colleague");
    let colleague = fixture.session_for("colleague@beech.example").await;

    // **Taken after everything is in place**, so that what is compared
    // afterwards is the organisation as the refused callers found it.
    let before = fixture.rows_of(&theirs).await;
    assert!(
        before["organizations"] == 1 && before["memberships"] >= 2 && before["secrets"] == 1,
        "the fixture is empty, so nothing below could fail: {before:?}"
    );

    for (who, token) in [
        ("an administrator of another organisation", Some(stranger)),
        ("a member of this one", Some(colleague)),
        ("nobody", None),
    ] {
        let (status, body) = fixture
            .call(
                "DELETE",
                &format!("/api/v1/organizations/{theirs}"),
                token.as_deref(),
                None,
            )
            .await;
        let expected = if token.is_some() {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::UNAUTHORIZED
        };
        assert_eq!(status, expected, "{who} was answered {status}: {body}");
        if token.is_some() {
            assert_eq!(
                body["message"],
                copy::NO_SUCH_ORGANISATION,
                "the refusal says whether the organisation exists, which is \
                 an oracle for what is on this installation: {body}"
            );
        }
    }

    assert_eq!(
        fixture.rows_of(&theirs).await,
        before,
        "the organisation was deleted by somebody who was refused"
    );
    assert!(
        stub.requests().is_empty(),
        "a refused delete still called Firetower Cloud about somebody \
         else's organisation: {:?}",
        stub.requests()
    );
}

/// **The installation's own organisation cannot be deleted**, by the one
/// person who could ask.
///
/// `installation.org_id` references `organizations(id)` with `on delete
/// cascade`, so that delete takes the `installation` row with it and the
/// control plane comes back up unconfigured. It is reachable: the `admin`
/// account is an administrator of exactly that organisation, so the most
/// privileged user on the box is the one person this refusal is for.
///
/// The `installation` row is counted afterwards, not just the organisation —
/// that row is the thing whose loss costs the deployment, and asserting on it
/// is what makes the test about the consequence rather than about a branch.
#[tokio::test]
async fn the_installations_own_organisation_cannot_be_deleted() {
    let stub = CloudStub::unsubscribed().await;
    let fixture = fixture(Some(stub.selling.clone())).await;

    let here = fixture.db.org().await.expect("the installation's own");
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
            "DELETE",
            &format!("/api/v1/organizations/{here}"),
            Some(&token),
            None,
        )
        .await;

    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "the installation's own organisation was not refused: {body}"
    );
    assert_eq!(
        body["message"],
        copy::THE_INSTALLATIONS_OWN_ORGANISATION,
        "it was refused for some other reason, so this would stop refusing \
         the moment that other reason went away: {body}"
    );

    let installation: i64 = sqlx::query_scalar("SELECT count(*) FROM installation")
        .fetch_one(&fixture.db.pool().unguarded())
        .await
        .expect("counting the installation row");
    assert_eq!(
        installation, 1,
        "the installation row is gone, so this deployment no longer knows \
         which organisation it is"
    );
    assert_eq!(fixture.rows_of(&here).await["organizations"], 1);
    assert!(
        stub.requests().is_empty(),
        "the installation's own organisation reached Firetower Cloud on the \
         way to being refused: {:?}",
        stub.requests()
    );
}

/// **If the subscription cannot be ended, nothing is deleted.**
///
/// Firetower Cloud is unreachable here — the fixture points at an address
/// nothing answers on — so the cancellation has no answer, and what is
/// asserted is that the organisation survives it whole.
///
/// **Fail closed, and this is the direction that matters.** Reading *we
/// could not reach them* as *there was nothing to cancel* would delete the
/// only record of an organisation whose card is still being charged every
/// month, with nothing left in this database that names what the charge is
/// for. The cost of the other direction is that somebody waits a few minutes
/// and presses the button again — and the retry is safe, because the
/// cancellation takes no money, gives back only what is unused, and a second
/// call finds the subscription already over.
///
/// The test did not change when the route did, and the reason is worth a
/// line: the failing call used to be the *read* that asked what was still
/// running and is now the *write* that stops it. Both are "Firetower Cloud
/// did not answer, so nothing was deleted", which is why the assertion
/// survived a reversal of the behaviour either side of it.
#[tokio::test]
async fn a_delete_is_refused_when_firetower_cloud_cannot_be_asked() {
    let fixture = fixture(Some(configured())).await;

    let mine = fixture.an_organisation("Acme", "owner@acme.example").await;
    fixture.a_credential_in(&mine).await;
    let token = fixture.session_for("owner@acme.example").await;
    let before = fixture.rows_of(&mine).await;

    let (status, body) = fixture
        .call(
            "DELETE",
            &format!("/api/v1/organizations/{mine}"),
            Some(&token),
            None,
        )
        .await;

    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "Firetower Cloud was unreachable and this answered {status}: {body}"
    );
    assert_eq!(
        fixture.rows_of(&mine).await,
        before,
        "the organisation was deleted without it being established that \
         nothing is still billing for it, so somebody may now be paying \
         every month for something that does not exist"
    );
}

/// **Deleting an organisation destroys everything filed under it, and
/// nothing else.**
///
/// The criterion, in three parts:
///
/// 1. the organisation and every row that cascades from it are **gone**;
/// 2. the **vault** is empty, which no foreign key would have done —
///    `secrets` and `secret_access` carry an `org_id` and no reference to
///    `organizations`, so this is the half the schema does not do;
/// 3. the **account survives**, and so does the installation's own
///    organisation beside it.
///
/// The second organisation is the control. Without it this would pass against
/// a delete with no `WHERE` clause at all.
#[tokio::test]
async fn deleting_an_organisation_destroys_everything_filed_under_it() {
    let stub = CloudStub::cancelling().await;
    let fixture = fixture(Some(stub.selling.clone())).await;

    let mine = fixture.an_organisation("Acme", "owner@acme.example").await;
    let theirs = fixture
        .an_organisation("Beech", "owner@beech.example")
        .await;
    fixture.a_credential_in(&mine).await;
    fixture.a_credential_in(&theirs).await;
    fixture
        .accounts
        .set_org_setting(
            &crate::org::Org::resolved(mine.as_str()),
            "onboarded",
            "yes",
        )
        .await
        .expect("a setting");

    let before = fixture.rows_of(&mine).await;
    for (table, n) in &before {
        assert!(
            *n > 0,
            "nothing is filed under this organisation, so the delete below \
             would pass against a handler that deleted nothing: {table} is \
             {n}"
        );
    }
    let next_door = fixture.rows_of(&theirs).await;
    let token = fixture.session_for("owner@acme.example").await;

    let (status, body) = fixture
        .call(
            "DELETE",
            &format!("/api/v1/organizations/{mine}"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    // 1 and 2: everything, including the two tables no foreign key reaches.
    let after = fixture.rows_of(&mine).await;
    for (table, n) in &after {
        assert_eq!(
            *n, 0,
            "{table} still holds {n} rows for an organisation that has been \
             deleted. For `secrets` that is every git token and agent \
             credential it had, readable by nothing and removable by nothing"
        );
    }

    // 3: the account, and the organisation next door.
    let account: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE email = $1")
        .bind("owner@acme.example")
        .fetch_one(&fixture.db.pool().unguarded())
        .await
        .expect("counting the account");
    assert_eq!(
        account, 1,
        "the account was deleted with the organisation. Somebody in two \
         organisations would have lost their sign-in to both"
    );
    assert_eq!(
        fixture.rows_of(&theirs).await,
        next_door,
        "another organisation lost rows, so the delete is not filtered to \
         the one that was asked for"
    );
    let installation: i64 = sqlx::query_scalar("SELECT count(*) FROM installation")
        .fetch_one(&fixture.db.pool().unguarded())
        .await
        .expect("counting the installation row");
    assert_eq!(installation, 1);

    // **One call to Firetower Cloud, and it is the cancellation.**
    //
    // The whole of what this route asks of the far side. It used to be a
    // *read* — *what is this organisation still paying for* — and the answer
    // was used to refuse; the owner has reversed that, so what goes out is
    // the thing that ends the billing.
    //
    // **And exactly one**, which is the assertion that would catch the
    // obvious wrong shape: reading the subscription first and then
    // cancelling it is two round trips for a decision this route no longer
    // takes, and the read's own failure mode — a 502 on an organisation that
    // was never subscribed — is one the cancellation does not have.
    let asked = stub.requests();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].starts_with(&format!("DELETE /v1/organisations/{mine}/subscription ")),
        "the wrong call was made to Firetower Cloud: {}",
        asked[0].lines().next().unwrap_or_default()
    );
    assert!(
        asked[0].to_lowercase().contains("x-firetower-to-cloud:"),
        "the call went out without this deployment's credential: {}",
        asked[0]
    );
}

/// **An organisation with a subscription is deleted, and the subscription is
/// ended on the way through.**
///
/// The assertion this ticket turns on, and it is the exact inverse of the
/// one that used to be here — `an_organisation_with_a_subscription_is_not_deleted_and_nothing_cancels_it`,
/// which passed, which was correct for the previous ruling, and which is the
/// deadlock the owner reported:
///
/// > When you have a subscription running, you cannot delete your
/// > organisation. But when you don't have a sub, you cannot access the
/// > product. So in the end, you can never delete your organisation.
///
/// **Three things, and the third is the one a status assertion would miss.**
/// The organisation is gone; the cancellation went out; and the cancellation
/// went out **before** the rows did. The order is checked by the stub's
/// record rather than inferred: a build that deleted first and cancelled
/// after would answer `204` and pass both of the other two, while leaving a
/// window in which a crash strands a subscription charging a card with
/// nothing in this database naming what it is for.
#[tokio::test]
async fn an_organisation_with_a_subscription_is_deleted_and_the_subscription_is_ended() {
    let stub = CloudStub::cancelling().await;
    let fixture = fixture(Some(stub.selling.clone())).await;

    let mine = fixture.an_organisation("Acme", "owner@acme.example").await;
    fixture.a_credential_in(&mine).await;
    let token = fixture.session_for("owner@acme.example").await;

    let (status, body) = fixture
        .call(
            "DELETE",
            &format!("/api/v1/organizations/{mine}"),
            Some(&token),
            None,
        )
        .await;

    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "an organisation holding a subscription was refused. That refusal is \
         the deadlock: cancelling it first puts the paywall in front of the \
         screen this button is on: {body}"
    );
    assert_eq!(
        fixture.rows_of(&mine).await["organizations"],
        0,
        "the organisation is still here"
    );
    assert_eq!(
        fixture.rows_of(&mine).await["secrets"],
        0,
        "the vault was left behind, which no foreign key would have emptied"
    );

    let asked = stub.requests();
    assert_eq!(
        asked.len(),
        1,
        "the far side was asked {} things and the delete asks it one: {asked:?}",
        asked.len()
    );
    assert!(
        asked[0].starts_with(&format!("DELETE /v1/organisations/{mine}/subscription ")),
        "the subscription was not cancelled. The organisation is gone and \
         somebody's card is still being charged every month for it: {}",
        asked[0].lines().next().unwrap_or_default()
    );
}

/// **Every status a live subscription can be in is cancelled and deleted.**
///
/// The inverse of `only_a_subscription_that_has_ended_stops_blocking_the_delete`,
/// which asserted that five of these seven refused. None of them refuse now,
/// and the list is kept whole rather than reduced to one case: `past_due` and
/// `unpaid` are the two that matter, because they are subscriptions the
/// provider still holds and may still collect on, and they are exactly the
/// states somebody deleting an organisation is most likely to be in.
///
/// **The stub answers the same cancellation for all seven**, which is
/// correct rather than lazy: this route no longer reads the status and no
/// longer branches on it. That is the point of the test — a build that
/// reintroduced a status check would have to read the subscription first,
/// and the request count below is what catches that.
#[tokio::test]
async fn a_subscription_in_any_state_is_cancelled_and_the_organisation_deleted() {
    for status_word in [
        "active",
        "trialing",
        "past_due",
        "unpaid",
        "incomplete",
        "canceled",
        "incomplete_expired",
    ] {
        let stub = CloudStub::cancelling().await;
        let fixture = fixture(Some(stub.selling.clone())).await;
        let mine = fixture.an_organisation("Acme", "owner@acme.example").await;
        let token = fixture.session_for("owner@acme.example").await;

        let (status, body) = fixture
            .call(
                "DELETE",
                &format!("/api/v1/organizations/{mine}"),
                Some(&token),
                None,
            )
            .await;

        assert_eq!(
            status,
            StatusCode::NO_CONTENT,
            "a subscription in {status_word:?} answered {status} and should \
             have deleted: {body}"
        );
        assert_eq!(
            fixture.rows_of(&mine).await["organizations"],
            0,
            "a subscription in {status_word:?} left the organisation here"
        );
        let asked = stub.requests();
        assert_eq!(
            asked.len(),
            1,
            "a subscription in {status_word:?} cost {} calls to the far \
             side. One of them is a status read, and this route does not \
             read the status: {asked:?}",
            asked.len()
        );
    }
}

/// **An organisation still renting machines is deleted, and nothing here
/// releases them.**
///
/// The inverse of `an_organisation_still_renting_machines_is_not_deleted`.
/// Machines used to refuse the delete, on the reasoning that deleting would
/// destroy the only record of the lease while Firetower Cloud went on
/// charging for a server nobody could release.
///
/// **That reasoning was wrong about where the lease lives.** `hosts.lease`
/// in this database is a *mirror*. The authority is `leases` in
/// `ft-cloud-db`, and the thing that releases a machine is Firetower Cloud's
/// own teardown sweep — which the cancellation starts, by suspending the
/// organisation with `subscription_ended` and queueing every live lease.
/// Deleting the control plane's rows takes away the screen that shows a
/// machine, not the record that bills for it.
///
/// So what is asserted here is a negative as much as a positive: the
/// organisation goes, and **this side sends exactly one call and it is not a
/// release**. A delete that released the machines itself would be a second
/// way to destroy one, over a lease this database only mirrors, with
/// `ReleaseOutcome::AtEndOfTerm` among the answers — a machine kept, and
/// charged for, to the end of a term belonging to an organisation that no
/// longer exists.
///
/// Three machines, in the three states that used to be told apart: a live
/// lease, a `releasing` one — which was *live* for the old refusal — and a
/// host with no lease at all. None of them changes the outcome now, which is
/// why they are all in one test rather than three.
#[tokio::test]
async fn an_organisation_renting_machines_is_deleted_and_nothing_here_releases_them() {
    let stub = CloudStub::cancelling().await;
    let fixture = fixture(Some(stub.selling.clone())).await;

    let mine = fixture.an_organisation("Acme", "owner@acme.example").await;
    let org = crate::org::Org::resolved(mine.as_str());
    let scoped = fixture.db.as_org(org.clone());
    let owner: String = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind("owner@acme.example")
        .fetch_one(&fixture.db.pool().unguarded())
        .await
        .expect("the owner");

    let rented = scoped
        .ensure_test_host("fire-01", &owner)
        .await
        .expect("a machine");
    let releasing = scoped
        .ensure_test_host("fire-02", &owner)
        .await
        .expect("a second rented machine");
    scoped
        .ensure_test_host("their-own-01", &owner)
        .await
        .expect("a machine they added themselves");
    for (host, state) in [
        (&rented.id, ft_core::lease::LeaseState::Ready),
        (&releasing.id, ft_core::lease::LeaseState::Releasing),
    ] {
        scoped
            .set_host_lease(
                host,
                Some(&ft_core::lease::Lease {
                    reference: ft_core::lease::LeaseRef::from_stored("l_1"),
                    shape: ft_core::lease::ShapeCode::from_stored("standard-4x16"),
                    region: ft_core::lease::RegionCode::from_stored("eu"),
                    state,
                    releases_at: None,
                }),
            )
            .await
            .expect("a lease");
    }

    let token = fixture.session_for("owner@acme.example").await;
    let (status, body) = fixture
        .call(
            "DELETE",
            &format!("/api/v1/organizations/{mine}"),
            Some(&token),
            None,
        )
        .await;

    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "an organisation with a live lease was refused: {body}"
    );
    assert_eq!(
        fixture.rows_of(&mine).await["organizations"],
        0,
        "the organisation is still here"
    );

    let asked = stub.requests();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].starts_with(&format!("DELETE /v1/organisations/{mine}/subscription ")),
        "{}",
        asked[0].lines().next().unwrap_or_default()
    );
    assert!(
        !asked.iter().any(|r| r.contains("/machines")
            || r.contains("/leases")
            || r.starts_with("POST /v1/organisations")),
        "this route released a machine itself. The teardown is Firetower \
         Cloud's, started by the cancellation, and a release from here can \
         answer *at the end of the term* — which keeps the machine and the \
         charge for an organisation that no longer exists: {asked:?}"
    );
}

/// **An organisation that never subscribed is deleted**, and so is one whose
/// last delete failed after the cancellation had already gone through.
///
/// `cancelled: false` is the far side saying *there was nothing to end*, and
/// it is the answer in both of those cases. Neither may refuse:
///
/// - an organisation that reached step 1 and never paid has no subscription,
///   and is exactly the organisation the paywall is standing in front of;
/// - a retry after a delete that failed at its last step finds the
///   subscription already over. If `cancelled: false` refused, that
///   organisation could never be deleted at all — every attempt would get
///   the same answer. That is the same shape as the 404-on-second-DELETE
///   trap `cancel_now` reads before writing to avoid, one repository along.
#[tokio::test]
async fn nothing_left_to_cancel_still_deletes() {
    let stub = CloudStub::nothing_to_cancel().await;
    let fixture = fixture(Some(stub.selling.clone())).await;

    let mine = fixture.an_organisation("Acme", "owner@acme.example").await;
    fixture.a_credential_in(&mine).await;
    let token = fixture.session_for("owner@acme.example").await;

    let (status, body) = fixture
        .call(
            "DELETE",
            &format!("/api/v1/organizations/{mine}"),
            Some(&token),
            None,
        )
        .await;

    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "an organisation with nothing to cancel was refused, so it can never \
         be deleted by any number of attempts: {body}"
    );
    assert_eq!(fixture.rows_of(&mine).await["organizations"], 0);
}

/// **A cancellation that is refused outright stops the delete.**
///
/// Not an outage — `a_delete_is_refused_when_firetower_cloud_cannot_be_asked`
/// is that — but Firetower Cloud answering, with a refusal. The 502 branch
/// covers both, and this is the half that would otherwise be missed: a
/// `CloudError::Refused` is still *the subscription may be live*, and
/// `translate` would have turned it into a 400 carrying the far side's own
/// sentence. This route does not use `translate`, and this is why.
#[tokio::test]
async fn a_refused_cancellation_deletes_nothing() {
    let stub = CloudStub::answering(
        "HTTP/1.1 409 Conflict",
        r#"{"error":{"code":"wrong_state","message":"Not in a state to cancel."}}"#,
    )
    .await;
    let fixture = fixture(Some(stub.selling.clone())).await;

    let mine = fixture.an_organisation("Acme", "owner@acme.example").await;
    fixture.a_credential_in(&mine).await;
    let before = fixture.rows_of(&mine).await;
    let token = fixture.session_for("owner@acme.example").await;

    let (status, body) = fixture
        .call(
            "DELETE",
            &format!("/api/v1/organizations/{mine}"),
            Some(&token),
            None,
        )
        .await;

    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "a refused cancellation answered {status}. Whatever the far side's \
         reason, the subscription may still be live and the organisation \
         must survive: {body}"
    );
    assert_eq!(
        body["message"],
        copy::NOT_CANCELLED_SO_NOT_DELETED,
        "the far side's own sentence reached somebody who asked to delete an \
         organisation. It is about a subscription; what they need to know is \
         that nothing was deleted: {body}"
    );
    assert_eq!(
        fixture.rows_of(&mine).await,
        before,
        "the organisation was deleted although its subscription was not ended"
    );
}

// ── the organisation that could not be deleted ─────────────────────────────
//
// Everything above was written against an organisation made by
// `adopt_organization`, whose administrator's own principal is in the
// *installation's* organisation. Production makes organisations the other
// way — `create_organization`, which mints the administrator with the
// organisation and files their identity inside it — and the first
// organisation anybody deleted stopped on exactly that:
//
//   deleting an organisation: deleting the organisation: error returned from
//   database: update or delete on table "principals" violates foreign key
//   constraint "users_are_principals" on table "users"
//
// by which time the subscription had been ended and the money refunded. The
// tests below are that shape.

/// **An organisation holding its own administrator's identity is deleted,
/// and the account survives it.**
///
/// The production failure, reproduced through the shipped application. Four
/// assertions and the last two are the ones that say the fix is the right
/// one rather than merely a passing one: the account is still here, and it
/// still reads back — because `user_row_by_id` joins `principals` on the
/// organisation `org::at_home` resolves, which for somebody with no
/// membership is the installation's own. An identity filed anywhere else, or
/// nowhere, is an account that keeps its sign-in row and is refused on every
/// request it makes with it.
#[tokio::test]
async fn an_organisation_holding_its_administrators_identity_is_deleted() {
    let stub = CloudStub::cancelling().await;
    let fixture = fixture(Some(stub.selling.clone())).await;

    let (mine, owner) = fixture.a_provisioned_organisation("Acme", "owner").await;
    fixture.everything_an_organisation_accumulates(&mine).await;
    let token = fixture.session_for("owner@acme.example").await;

    let (status, body) = fixture
        .call(
            "DELETE",
            &format!("/api/v1/organizations/{mine}"),
            Some(&token),
            None,
        )
        .await;

    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "the organisation was not deleted, and by this line its subscription \
         has already been ended and refunded — which is the state the owner \
         was left in: {body}"
    );
    assert_eq!(
        fixture.rows_of(&mine).await["organizations"],
        0,
        "the organisation is still here"
    );

    let account: Option<String> = sqlx::query_scalar("SELECT id FROM users WHERE id = $1")
        .bind(&owner)
        .fetch_optional(&fixture.db.pool().unguarded())
        .await
        .expect("looking for the account");
    assert_eq!(
        account.as_deref(),
        Some(owner.as_str()),
        "deleting an organisation deleted a person. An account outliving one \
         of its organisations is the owner's own ruling and the reason \
         `users` references no organisation at all"
    );

    let reads_back = fixture
        .accounts
        .user_by_id(&ft_core::UserId::from_stored(owner.clone()))
        .await
        .expect("reading the account");
    assert!(
        reads_back.is_some(),
        "the account survived the delete and cannot be read. \
         `user_by_id` resolves somebody with no membership through the \
         installation's own organisation and joins `principals` on it, so an \
         identity left anywhere else is a sign-in that 401s every request — \
         a worse outcome than the refusal this replaced"
    );
}

/// **Deleting one organisation leaves a member's other organisation
/// working.**
///
/// The owner's reading of why `users` does not cascade: *"we don't want a
/// user that belongs to many orgs to be deleted"*. Nothing pinned it.
///
/// **The person is in both organisations the two ways the product makes
/// them**, which is what makes this the hard case rather than a restatement:
/// their identity in Acme is the one a `users` row references, and their
/// identity in Beech is a `PersonAlsoIn` with an id of its own. So the
/// delete has to tell the two apart — move the first and let the second go —
/// and getting that backwards leaves somebody a member of an organisation
/// they have no identity in, which
/// `invitations::tests::a_membership_without_a_principal_is_an_organisation_you_cannot_use`
/// measures as an organisation you cannot use.
///
/// `user_by_id` is the assertion and not `memberships_of`: a membership row
/// is cheap to keep and says nothing about whether the organisation works.
/// That read resolves the organisation through `org::at_home` and joins
/// `principals` on it, which is the join that fails.
#[tokio::test]
async fn deleting_one_organisation_leaves_a_members_other_organisation_working() {
    let stub = CloudStub::cancelling().await;
    let fixture = fixture(Some(stub.selling.clone())).await;

    let (mine, owner) = fixture.a_provisioned_organisation("Acme", "owner").await;
    let theirs = fixture
        .accounts
        .adopt_organization("Beech", "owner@acme.example")
        .await
        .expect("a second organisation")
        .organization
        .id
        .as_str()
        .to_string();
    fixture.everything_an_organisation_accumulates(&mine).await;
    let token = fixture.session_for("owner@acme.example").await;

    let (status, body) = fixture
        .call(
            "DELETE",
            &format!("/api/v1/organizations/{mine}"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let held = fixture
        .accounts
        .memberships_of(&ft_core::UserId::from_stored(owner.clone()))
        .await
        .expect("their memberships");
    assert_eq!(
        held.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        vec![theirs.as_str()],
        "deleting one organisation changed which others this person belongs to"
    );

    let there = fixture
        .accounts
        .user_of(
            &crate::org::Org::resolved(theirs.clone()),
            &ft_core::UserId::from_stored(owner),
        )
        .await
        .expect("reading them in the organisation they are still in");
    assert!(
        there.is_some(),
        "the person is a member of an organisation they can no longer be \
         read in, so every screen in it refuses them. Their identity there \
         was taken by a delete that was about a different organisation"
    );
    assert_eq!(
        there.expect("them").role,
        "admin",
        "they administer the organisation they are left with and no longer do"
    );
}

/// **An account whose only organisation was deleted signs in and creates
/// another.**
///
/// The owner's stated outcome, end to end: *"the user should survive and
/// then could create a new organization later maybe?"*. Three real
/// surfaces — the session the delete left open, the state `Gate` reads to
/// draw its no-organisation door, and `POST /api/v1/organizations/for-me`,
/// whose whole rule is *an account with no organisation may create exactly
/// one*.
///
/// **It is the same session token throughout.** `user_sessions.current_org_id`
/// is `on delete set null`, so the delete leaves it looking at nothing rather
/// than closing it — and a test that opened a fresh session afterwards would
/// pass against a build where the surviving one had been left pointing at an
/// organisation that no longer exists.
#[tokio::test]
async fn an_account_whose_only_organisation_was_deleted_can_create_another() {
    let stub = CloudStub::cancelling().await;
    let fixture = fixture(Some(stub.selling.clone())).await;

    let (mine, owner) = fixture.a_provisioned_organisation("Acme", "owner").await;
    fixture.everything_an_organisation_accumulates(&mine).await;
    let token = fixture.session_for("owner@acme.example").await;

    let (status, body) = fixture
        .call(
            "DELETE",
            &format!("/api/v1/organizations/{mine}"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    // What `Gate` asks: in no organisation, rather than unplaced.
    let (status, me) = fixture
        .call("GET", "/api/v1/auth/me", Some(&token), None)
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the session the delete left open no longer identifies anybody, so \
         there is nobody to draw the no-organisation door for: {me}"
    );

    let (status, made) = fixture
        .call(
            "POST",
            "/api/v1/organizations/for-me",
            Some(&token),
            Some(json!({ "name": "Acme again", "billingEmail": "billing@acme.example" })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "somebody whose organisation was deleted cannot create another, so \
         the delete is a one-way door out of the product: {made}"
    );

    let held = fixture
        .accounts
        .memberships_of(&ft_core::UserId::from_stored(owner))
        .await
        .expect("their memberships");
    assert_eq!(
        held.len(),
        1,
        "they created an organisation and are not in it: {held:?}"
    );
    assert_ne!(
        held[0].id.as_str(),
        mine.as_str(),
        "the organisation they were given back is the one that was deleted"
    );
}

/// **A profile a team uses does not stop the organisation being deleted.**
///
/// `team_positions.role_id references roles(id) on delete restrict` — the
/// only `on delete restrict` in the whole schema, measured from the
/// catalogue — and `roles` cascades from `organizations`. `restrict` is
/// checked at once rather than at the end of the statement, so the cascade
/// reaches `roles` while the positions naming them are still there and the
/// whole delete is refused.
///
/// **Its own test rather than a line in another**, because it is a second
/// and independent blocker: it is what the owner's *retry* would have
/// stopped on after the identity half was fixed, and a build that fixed only
/// one of the two would answer `204` for every organisation without a team
/// and strand every organisation with one.
///
/// Deliberately on an `adopt_organization` organisation, so that nothing
/// about the administrator's identity is in play and this test fails for one
/// reason only.
#[tokio::test]
async fn a_profile_a_team_uses_does_not_block_deleting_the_organisation() {
    let stub = CloudStub::cancelling().await;
    let fixture = fixture(Some(stub.selling.clone())).await;

    let mine = fixture.an_organisation("Acme", "owner@acme.example").await;
    fixture.a_team_using_a_profile_in(&mine).await;
    let token = fixture.session_for("owner@acme.example").await;

    let (status, body) = fixture
        .call(
            "DELETE",
            &format!("/api/v1/organizations/{mine}"),
            Some(&token),
            None,
        )
        .await;

    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "an organisation that had put a profile in a team was refused, with \
         its subscription already ended: {body}"
    );
    assert_eq!(fixture.rows_of(&mine).await["organizations"], 0);
}

/// **The owner's retry: the subscription is already gone and the
/// organisation is still here.**
///
/// `nothing_left_to_cancel_still_deletes` asserts the same answer against a
/// bare organisation and was green while production was broken — the
/// organisation it builds holds nothing that the delete stops on, so it
/// measures the far side's `cancelled: false` and nothing else.
///
/// This is the state the owner is actually in: cancelled, refunded, machines
/// gone, organisation present, him behind the paywall. The only way out is
/// the same request succeeding, so this is the assertion that says he can
/// leave it.
#[tokio::test]
async fn the_retry_after_a_delete_that_failed_at_its_last_step_finishes() {
    let stub = CloudStub::nothing_to_cancel().await;
    let fixture = fixture(Some(stub.selling.clone())).await;

    let (mine, owner) = fixture.a_provisioned_organisation("Acme", "owner").await;
    fixture.everything_an_organisation_accumulates(&mine).await;
    let token = fixture.session_for("owner@acme.example").await;

    let (status, body) = fixture
        .call(
            "DELETE",
            &format!("/api/v1/organizations/{mine}"),
            Some(&token),
            None,
        )
        .await;

    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "the retry was refused. The subscription has already ended, so there \
         is no state left for this person to reach the product from — every \
         further attempt gets this same answer: {body}"
    );
    assert_eq!(fixture.rows_of(&mine).await["organizations"], 0);
    assert!(
        fixture
            .accounts
            .user_by_id(&ft_core::UserId::from_stored(owner))
            .await
            .expect("reading the account")
            .is_some(),
        "the retry deleted the organisation and left the account unreadable"
    );
}

// ── the paywall ────────────────────────────────────────────────────────────
//
// `crate::billing::paywall` is the gate; its own tests drive the type. These
// drive **the shipped application** — the real router, the real
// `auth::require`, the real middleware order — because what is being asserted
// here is which requests reach a handler at all, and a test that called a
// handler would pass identically on a build where the gate was never layered
// on.

impl Fixture {
    /// A session **looking at this organisation**, which is what the gate
    /// reads.
    ///
    /// `session_for` opens one pointed at the installation's own
    /// organisation, which is never gated — so a paywall test built on it
    /// would be green against a build with no paywall in it.
    async fn session_in(&self, email: &str, org: &str) -> String {
        let id: String = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
            .bind(email)
            .fetch_one(self.db.pool())
            .await
            .expect("an account at that address");
        sqlx::query("UPDATE users SET must_change_password = false WHERE id = $1")
            .bind(&id)
            .execute(self.db.pool())
            .await
            .expect("clearing the flag");
        self.accounts
            .open_session(
                &ft_core::UserId::from_stored(id),
                Some(&crate::org::Org::resolved(org)),
            )
            .await
            .expect("a session")
    }

    /// Write down that Firetower Cloud confirmed a subscription, the way
    /// `record_subscription` does when somebody comes back from paying.
    async fn paid_for(&self, org: &str) {
        self.accounts
            .set_subscription_seen(&crate::org::Org::resolved(org), true)
            .await
            .expect("a confirmation");
    }
}

/// One route that is plainly *using Firetower Cloud*.
///
/// The machines an organisation has. Nothing to do with billing, reached on
/// the first screen of the product, and org-scoped — which is the whole
/// category this gate exists to close.
const THE_PRODUCT: &str = "/api/v1/hosts";

/// **Press through step 1, close the tab, and the product is closed to
/// you.** This is the ticket.
///
/// Everything here is the real path: an account made the way `POST
/// /auth/signup` makes one, an organisation made the way step 1 makes one —
/// `adopt_organization`, which writes the membership that every later
/// request authorises on — and a session looking at it. Nothing is subscribed
/// anywhere, because nothing ever got as far as a payment page.
///
/// **402 and its own code.** The client reads `SubscriptionRequired` and
/// draws the step that was not finished; a 403 would read as *you are not
/// allowed*, which is wrong and has no remedy on it.
#[tokio::test]
async fn an_organisation_that_was_never_paid_for_cannot_use_the_product() {
    let stub = CloudStub::answering(
        "HTTP/1.1 200 OK",
        r#"{"orgId":"o_x","stripeSubscriptionId":null,"plan":"team","seats":1,
            "priceCentsPerSeat":2500,"monthlyCents":2500,"currency":"USD","status":"incomplete"}"#,
    )
    .await;
    let fixture = fixture(Some(stub.selling.clone())).await;
    let mine = fixture.an_organisation("Acme", "dana@example.com").await;
    let token = fixture.session_in("dana@example.com", &mine).await;

    let (status, body) = fixture.call("GET", THE_PRODUCT, Some(&token), None).await;
    assert_eq!(
        status,
        StatusCode::PAYMENT_REQUIRED,
        "somebody who pressed through step 1 and closed the tab is using \
         Firetower Cloud for nothing: {body}"
    );
    assert_eq!(
        body["code"], "SubscriptionRequired",
        "the refusal does not carry the code the interface routes on, so the \
         client cannot tell this from a card being declined: {body}"
    );

    // **The control.** The same request, the same session, the same
    // organisation — with the one thing that changes: Firetower Cloud has
    // confirmed a subscription. Without this the assertion above holds on a
    // build that refuses everybody.
    fixture.paid_for(&mine).await;
    let (status, body) = fixture.call("GET", THE_PRODUCT, Some(&token), None).await;
    assert_ne!(
        status,
        StatusCode::PAYMENT_REQUIRED,
        "the control: an organisation somebody has paid for is still being \
         refused: {body}"
    );
}

/// **A self-hosted installation is never gated.** The hardest standing
/// constraint on this seam, asserted through the shipped application.
///
/// The same organisation, the same account, the same request as the test
/// above — and this deployment has no Firetower Cloud, so none of it is any
/// of the paywall's business. A refusal here would be a paywall appearing on
/// the deployments that cannot buy anything and did not ask for one, which
/// is a worse day than a few free accounts.
///
/// **This is the second of the two tests a mutation has to redden.**
#[tokio::test]
async fn a_self_hosted_installation_is_never_gated_through_the_router() {
    let fixture = fixture(None).await;
    let mine = fixture.an_organisation("Acme", "dana@example.com").await;
    let token = fixture.session_in("dana@example.com", &mine).await;

    let (status, body) = fixture.call("GET", THE_PRODUCT, Some(&token), None).await;
    assert_ne!(
        status,
        StatusCode::PAYMENT_REQUIRED,
        "a self-hosted Firetower is asking somebody to pay. There is nothing \
         on that deployment that could take the money and no screen that \
         could ask for it: {body}"
    );

    // Not a 402 is not enough on its own — a route that 404'd would pass it.
    // This is the request actually working.
    assert_eq!(
        status,
        StatusCode::OK,
        "a self-hoster's own organisation could not read its machines: {body}"
    );
}

/// **The installation's own organisation is never gated**, on a deployment
/// that does sell.
///
/// `installation.org_id` belongs to the box. The `admin` account
/// administers it, nobody bought it, and on a cloud control plane the first
/// administrator administers exactly this and nothing else — so gating it is
/// the operator locked out of their own deployment. The delete feature had to
/// refuse the same row for the same reason.
#[tokio::test]
async fn the_installations_own_organisation_is_never_gated_through_the_router() {
    let fixture = fixture(Some(configured())).await;
    let here = fixture.db.org().await.expect("the installation's own");
    // An account **in the installation's own organisation**, which is what
    // an operator has. `create_first_admin` leaves one with no address, and
    // these helpers find people by address.
    fixture
        .accounts
        .create_user(
            &crate::org::Org::resolved(here.as_str()),
            "operator",
            "operator@example.com",
            "admin",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("an operator");
    let token = fixture.session_in("operator@example.com", &here).await;

    let (status, body) = fixture.call("GET", THE_PRODUCT, Some(&token), None).await;
    assert_ne!(
        status,
        StatusCode::PAYMENT_REQUIRED,
        "the operator was asked to pay for the organisation their own \
         control plane runs as. Nobody ever bought it and nobody can: {body}"
    );
    assert_eq!(status, StatusCode::OK, "and the request works: {body}");
}

/// **The buy flow stays reachable from behind the paywall**, or the gate has
/// locked somebody out of the only screen that takes their money.
///
/// Every route the client touches between *step 1 is done* and *the
/// subscription is recorded*, plus the two ways out: signing out, and
/// switching to another organisation.
///
/// **Asserted as "not 402" rather than as a success**, deliberately. What
/// these routes answer depends on Firetower Cloud, which is unreachable in
/// this fixture, so a 502 is the right answer for several of them and a
/// paywall refusal is the wrong answer for all of them. The question here is
/// only whether the gate let the request through to a handler.
#[tokio::test]
async fn the_buy_flow_is_reachable_while_the_organisation_is_unpaid() {
    let fixture = fixture(Some(configured())).await;
    let mine = fixture.an_organisation("Acme", "dana@example.com").await;
    let token = fixture.session_in("dana@example.com", &mine).await;

    // The control first: this account really is behind the paywall. Without
    // it every assertion below would hold on a build with no gate at all.
    let (status, _) = fixture.call("GET", THE_PRODUCT, Some(&token), None).await;
    assert_eq!(
        status,
        StatusCode::PAYMENT_REQUIRED,
        "the control: this organisation is supposed to be unpaid and gated"
    );

    let must_reach: Vec<(&str, String, Option<Value>)> = vec![
        // Step 1 again, which is what heals a registration interrupted
        // halfway.
        (
            "POST",
            "/api/v1/organizations/for-me".into(),
            Some(json!({ "name": "Acme", "billingEmail": "dana@example.com" })),
        ),
        // Step 4: the payment page.
        (
            "POST",
            format!("/api/v1/organizations/{mine}/checkout-session"),
            Some(json!({ "plan": "team", "seats": 3 })),
        ),
        // The return: the one call that lifts this gate.
        (
            "POST",
            format!("/api/v1/organizations/{mine}/subscription"),
            Some(json!({ "plan": "team", "seats": 3 })),
        ),
        // What the billing screen reads.
        (
            "GET",
            format!("/api/v1/organizations/{mine}/subscription"),
            None,
        ),
        // The way out that is not paying.
        ("DELETE", format!("/api/v1/organizations/{mine}"), None),
        // What `Gate` on the client reads to decide which screen to draw.
        ("GET", "/api/v1/auth/me".into(), None),
        ("GET", "/api/v1/setup".into(), None),
        // Step 3 reads the catalogue to decide whether the flow has three
        // steps or four, and it runs before anything is subscribed.
        ("GET", "/api/v1/machines/shapes".into(), None),
        // Both ways out.
        ("POST", "/api/v1/auth/logout".into(), None),
    ];

    for (method, path, body) in must_reach {
        let (status, answer) = fixture.call(method, &path, Some(&token), body).await;
        assert_ne!(
            status,
            StatusCode::PAYMENT_REQUIRED,
            "the paywall refused {method} {path}, which is part of the only \
             flow that can lift it. Somebody is locked out of the screen \
             that takes their money: {answer}"
        );
    }
}

/// **An unpaid organisation can look at its schedules and remove them, and
/// can do nothing else with them.**
///
/// The second half of the decision the clock's gate implements: *an unpaid
/// organisation's schedules must not fire, and that organisation must still
/// be able to see and delete them*. Firing is `schedules::due`, which this
/// file cannot reach; this is the door.
///
/// **Why it needed a decision at all.** Until this, every schedule route was
/// behind the paywall and the clock was in front of nobody — so a lapsed
/// customer's schedules went on spending compute on their machines while
/// they could neither see what was standing nor turn any of it off. Both
/// halves were wrong in the same direction and only one of them was visible.
///
/// **The delete is asserted by its effect and not by its status**, because a
/// 200 from a handler that removed nothing is the exact shape this
/// programme keeps finding: the row is read back afterwards, unguarded, so
/// the check cannot be satisfied by the same filter the delete ran under.
#[tokio::test]
async fn an_unpaid_organisation_can_see_and_delete_a_schedule_and_nothing_else() {
    let fixture = fixture(Some(configured())).await;
    let mine = fixture.an_organisation("Acme", "dana@example.com").await;
    let token = fixture.session_in("dana@example.com", &mine).await;

    // The control first. Without it every "not 402" below holds just as well
    // on a build with no paywall in it at all.
    let (status, _) = fixture.call("GET", THE_PRODUCT, Some(&token), None).await;
    assert_eq!(
        status,
        StatusCode::PAYMENT_REQUIRED,
        "the control: this organisation is supposed to be unpaid and gated"
    );

    // A schedule standing in that organisation, from before the subscription
    // lapsed. Planted rather than created through the API, because creating
    // one is the act this gate is supposed to refuse — a fixture that could
    // make one through the door would be proving the door was open.
    let owner: String = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind("dana@example.com")
        .fetch_one(fixture.db.pool())
        .await
        .expect("the administrator");
    let id = ft_core::ScheduleId::new();
    fixture
        .db
        .as_org(crate::org::Org::resolved(mine.as_str()))
        .insert_schedule(
            &id,
            &owner,
            &owner,
            None,
            "Dependency audit",
            &serde_json::json!({ "prompt": "check every dependency" }),
            &serde_json::json!({}),
            false,
        )
        .await
        .expect("a schedule left standing when the subscription lapsed");

    // **Seeing them.** The list reaches the handler and holds the schedule,
    // which is more than "not 402": a gate that let the request through to a
    // handler answering an empty list would be the same silence by a longer
    // route.
    let (status, body) = fixture
        .call("GET", "/api/v1/schedules", Some(&token), None)
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "an unpaid organisation cannot see the automation that is standing \
         in it: {body}"
    );
    assert_eq!(
        body.as_array().map(|rows| rows.len()),
        Some(1),
        "the list reached a handler and came back empty, so the customer \
         still cannot see what is there: {body}"
    );

    // And one of them on its own, which is the screen the delete is pressed
    // from.
    let one = format!("/api/v1/schedules/{id}");
    let (status, body) = fixture.call("GET", &one, Some(&token), None).await;
    assert_eq!(status, StatusCode::OK, "reading one schedule: {body}");

    // **Everything that would change what the clock does stays shut**, and
    // each of these is a separate line because they are separate decisions —
    // see `auth::a_schedule_route_while_unpaid`, which holds the reasons.
    let must_not_reach: Vec<(&str, String, Option<Value>)> = vec![
        // Writing a new one into an organisation that cannot run it.
        (
            "POST",
            "/api/v1/schedules".into(),
            Some(json!({
                "name": "Another", "prompt": "do a thing",
                "cadence": { "kind": "weekdays", "at": "08:30" },
                "timezone": "Europe/Paris",
            })),
        ),
        // Editing one. Same path as the read above, which is why the method
        // has to decide and not only the path.
        (
            "PATCH",
            one.clone(),
            Some(json!({
                "name": "Edited", "prompt": "do a different thing",
                "cadence": { "kind": "weekdays", "at": "09:30" },
                "timezone": "Europe/Paris",
            })),
        ),
        ("POST", format!("{one}/approve"), None),
        ("POST", format!("{one}/pause"), None),
        ("POST", format!("{one}/resume"), None),
        // The one route here that would spend compute.
        ("POST", format!("{one}/run"), None),
        // A schedule's history, and every schedule's.
        ("GET", format!("{one}/runs"), None),
        ("GET", "/api/v1/schedule-runs".into(), None),
    ];
    for (method, path, body) in must_not_reach {
        let (status, answer) = fixture.call(method, &path, Some(&token), body).await;
        assert_eq!(
            status,
            StatusCode::PAYMENT_REQUIRED,
            "{method} {path} reached a handler in an organisation nobody is \
             paying for. Only reading a schedule and deleting one are open: \
             {answer}"
        );
    }

    // **Removing it**, which is the way out of standing automation somebody
    // has decided not to pay for.
    let (status, body) = fixture.call("DELETE", &one, Some(&token), None).await;
    assert_ne!(
        status,
        StatusCode::PAYMENT_REQUIRED,
        "an unpaid organisation cannot remove its own schedules, so the \
         automation is permanent: {body}"
    );

    // And it is gone — read back **unguarded**, outside the policy the
    // delete ran under, for `rows_of`'s reason. A delete that affected no
    // rows and reported success is the shape this programme keeps finding.
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM schedules WHERE id = $1")
        .bind(id.as_str())
        .fetch_one(&fixture.db.pool().unguarded())
        .await
        .expect("counting what is left");
    assert_eq!(
        left, 0,
        "the delete answered {status} and the schedule is still there"
    );
}

/// **An unpaid organisation does not lock somebody out of a paid one.**
///
/// Somebody in two organisations — one bought, one abandoned halfway — whose
/// session happens to be looking at the abandoned one. Without the switch
/// route open, the gate on one organisation would be a gate on every
/// organisation that person belongs to: a paywall that leaks sideways.
#[tokio::test]
async fn an_unpaid_organisation_does_not_trap_somebody_who_has_another() {
    let fixture = fixture(Some(configured())).await;
    let paid = fixture
        .an_organisation("Northwind", "dana@example.com")
        .await;
    fixture.paid_for(&paid).await;

    // A second organisation for the same person, abandoned after step 1.
    //
    // `adopt_organization` directly, which is exactly what step 1 calls and
    // writes the whole of what a membership needs — the `principals` row a
    // session is resolved through as well as the `memberships` row the gate
    // reads. A hand-written `memberships` insert leaves the first out and
    // the session resolves to nobody, which is a 401 rather than the state
    // under test.
    let unpaid = fixture
        .accounts
        .adopt_organization("Acme", "dana@example.com")
        .await
        .expect("a second organisation")
        .organization
        .id
        .as_str()
        .to_string();

    let token = fixture.session_in("dana@example.com", &unpaid).await;
    let (status, body) = fixture.call("GET", THE_PRODUCT, Some(&token), None).await;
    assert_eq!(
        status,
        StatusCode::PAYMENT_REQUIRED,
        "the control: the session is looking at the unpaid organisation: {body}"
    );

    let (status, body) = fixture
        .call(
            "POST",
            "/api/v1/auth/org/switch",
            Some(&token),
            Some(json!({ "orgId": paid })),
        )
        .await;
    assert_ne!(
        status,
        StatusCode::PAYMENT_REQUIRED,
        "somebody could not switch out of an organisation nobody paid for, \
         so one abandoned signup has locked them out of the organisation \
         they do pay for: {body}"
    );

    let (status, body) = fixture.call("GET", THE_PRODUCT, Some(&token), None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "and once switched, the organisation they pay for works: {body}"
    );
}

/// **Recording the payment is what lifts the gate**, in the same request.
///
/// The one call in the flow that has to leave somebody better off than it
/// found them. Driven end to end: the gate refuses, the subscription is
/// recorded against a Firetower Cloud that says it worked, and the next
/// request goes through — with **no second call to Firetower Cloud**, which
/// is what the confirmation being written locally is for.
#[tokio::test]
async fn recording_a_subscription_opens_the_gate_without_asking_again() {
    let stub = CloudStub::answering(
        "HTTP/1.1 200 OK",
        r#"{"subscription":{"orgId":"o_x","stripeSubscriptionId":"sub_live","plan":"team",
            "seats":3,"priceCentsPerSeat":2500,"monthlyCents":7500,"currency":"USD",
            "status":"active"},"invoice":null}"#,
    )
    .await;
    let fixture = fixture(Some(stub.selling.clone())).await;
    let mine = fixture.an_organisation("Acme", "dana@example.com").await;
    let token = fixture.session_in("dana@example.com", &mine).await;

    let (status, _) = fixture.call("GET", THE_PRODUCT, Some(&token), None).await;
    assert_eq!(
        status,
        StatusCode::PAYMENT_REQUIRED,
        "the control: nothing is paid for yet"
    );
    let asked_before = stub.requests().len();

    let (status, body) = fixture
        .call(
            "POST",
            &format!("/api/v1/organizations/{mine}/subscription"),
            Some(&token),
            Some(json!({ "plan": "team", "seats": 3 })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "recording the subscription: {body}");

    let (status, body) = fixture.call("GET", THE_PRODUCT, Some(&token), None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "somebody who has just paid is still looking at a paywall: {body}"
    );
    assert_eq!(
        stub.requests().len(),
        asked_before + 1,
        "the request after the purchase asked Firetower Cloud about a \
         subscription this process had just recorded itself"
    );
}

// ── Firetower Cloud saying "ask again" ─────────────────────────────────────

/// What `FIRETOWER_PROVISIONING_TOKEN` is set to in these tests.
///
/// `provisioning::MINIMUM_TOKEN` characters, because `Provisioning::from_env`
/// refuses to start on fewer — so a shorter one here would be testing a
/// deployment that cannot exist.
const CREDENTIAL: &str = "a-provisioning-credential-long-enough";

impl Fixture {
    /// Tell this installation its confirmation for an organisation is out of
    /// date, the way Firetower Cloud does.
    ///
    /// Its own helper rather than a fourth argument on [`Fixture::call`]
    /// because the credential goes in a header of its own — a session token
    /// on `Authorization` is the one thing this endpoint does **not** take.
    async fn stale(&self, org_id: &str, credential: Option<&str>) -> StatusCode {
        let mut request = Request::builder()
            .method("POST")
            .uri(crate::api::selling::STALE_CONFIRMATION_PATH)
            .header("content-type", "application/json");
        if let Some(credential) = credential {
            request = request.header(crate::provisioning::HEADER, credential);
        }
        let mut request = request
            .body(Body::from(json!({ "orgId": org_id }).to_string()))
            .expect("a request");
        request
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(SocketAddr::from((
                [203, 0, 113, 9],
                44000,
            ))));
        self.app
            .clone()
            .oneshot(request)
            .await
            .expect("the application answered")
            .status()
    }

    /// When this installation last had a subscription confirmed for an
    /// organisation, or `None`.
    async fn confirmation(&self, org: &str) -> Option<chrono::DateTime<chrono::Utc>> {
        self.accounts
            .subscription_seen(&crate::org::Org::resolved(org))
            .await
            .expect("reading the confirmation")
    }
}

/// **A self-hoster gains no route**, which is the hardest standing constraint
/// on this seam.
///
/// Absent from the contract without a `Selling`, present with one, and the
/// second half is what stops this passing on a build where the handler was
/// never registered at all.
#[test]
fn the_invalidation_route_is_absent_without_a_firetower_cloud() {
    let path = crate::api::selling::STALE_CONFIRMATION_PATH;

    let (_, without) = crate::api::router_for(None, None).split_for_parts();
    assert!(
        !without.paths.paths.contains_key(path),
        "a self-hosted installation is serving {path}. It has no Firetower \
         Cloud to be told by, no paywall for the telling to be prompt about, \
         and now a credentialed door it never asked for"
    );

    let selling = configured();
    let (_, with) = crate::api::router_for(None, Some(&selling)).split_for_parts();
    assert!(
        with.paths.paths.contains_key(path),
        "the control: a deployment that sells organisations serves {path}. \
         Without this the assertion above would hold against a build where \
         the route had been deleted outright"
    );
}

/// **And a self-hoster answers this path exactly as it answers a path it has
/// never heard of.**
///
/// The route test one screen up proves the door is not mounted. This is what
/// that is worth from outside: an unauthenticated caller gets the same thing
/// for this path as for a made-up one, so nothing about the deployment is
/// disclosed by asking.
///
/// **The made-up path is the point.** Without it this would be a test that
/// 404 is 404, which is true of every build including one where the endpoint
/// was mounted for everybody and simply spelled differently. With it, the two
/// are held equal — and the third row is the control that makes the equality
/// mean something: on a deployment that *does* sell, the same request reaches
/// the handler and is refused by the credential instead.
///
/// It also records something that was got wrong first time. `auth::require`
/// is a `layer` on the API router, so it runs only for paths that router
/// matched — an unmounted path never reaches the gate at all, and the
/// difference between a conditional exemption and an unconditional one is
/// invisible from here. The condition is kept for what it does to the *next*
/// change rather than to this one; the comment at that line says so.
#[tokio::test]
async fn the_invalidation_hole_is_only_on_a_deployment_that_sells() {
    const NEVER_A_ROUTE: &str = "/api/v1/not-a-route-on-any-firetower";

    let self_hosted = fixture_with(
        None,
        crate::provisioning::Provisioning::from_env(Some(CREDENTIAL.into())).expect("a credential"),
    )
    .await;
    let (made_up, _) = self_hosted.call("POST", NEVER_A_ROUTE, None, None).await;
    assert_eq!(
        self_hosted.stale("o_whatever", None).await,
        made_up,
        "a self-hosted installation answers this path differently from one it \
         has never heard of, so an unauthenticated stranger can tell that it \
         has been told about this endpoint"
    );

    let cloud = fixture_with(
        Some(configured()),
        crate::provisioning::Provisioning::from_env(Some(CREDENTIAL.into())).expect("a credential"),
    )
    .await;
    assert_eq!(
        cloud.stale("o_whatever", None).await,
        StatusCode::FORBIDDEN,
        "the control: on a deployment that sells, the same request gets past \
         the session gate and is refused by the credential. Without this the \
         assertion above would hold on a build where the endpoint was \
         unreachable everywhere, which is the same green for the opposite \
         reason"
    );
    assert_ne!(
        made_up,
        StatusCode::FORBIDDEN,
        "the two rows above are the same status, so the test cannot tell a \
         deployment that serves this endpoint from one that does not"
    );
}

/// **An unauthenticated caller cannot drop a confirmation.**
///
/// Anything that can drop one can be pointed at Firetower Cloud as a load
/// generator, and anything that can drop one at will can also be used to walk
/// a paying customer into a blocking call on every request. So the refusal is
/// asserted on the *effect* and not only on the status: the confirmation is
/// in place before, in place after, and the far side was never called.
///
/// Four callers, which are the four ways `Provisioning::permits` can say no.
#[tokio::test]
async fn an_uncredentialed_caller_cannot_drop_a_confirmation() {
    let stub = CloudStub::subscribed("canceled").await;
    let fixture = fixture_with(
        Some(stub.selling.clone()),
        crate::provisioning::Provisioning::from_env(Some(CREDENTIAL.into())).expect("a credential"),
    )
    .await;
    let mine = fixture.an_organisation("Acme", "ash@example.com").await;
    fixture.paid_for(&mine).await;
    let before = fixture.confirmation(&mine).await.expect("a confirmation");
    let asked_before = stub.requests().len();

    for (what, credential) in [
        ("no credential at all", None),
        ("an empty one", Some("")),
        ("the wrong one", Some("not-the-credential-but-long-enough")),
        // A prefix of the real one, which a comparison that stopped at the
        // first difference would be likeliest to admit.
        ("a prefix of the right one", Some(&CREDENTIAL[..20])),
    ] {
        assert_eq!(
            fixture.stale(&mine, credential).await,
            StatusCode::FORBIDDEN,
            "{what} was accepted at the door that drops a subscription \
             confirmation"
        );
    }

    assert_eq!(
        fixture.confirmation(&mine).await,
        Some(before),
        "an uncredentialed call moved a paying customer's confirmation. The \
         next request from them is a blocking call to Firetower Cloud, and \
         anyone on the internet can cause one"
    );
    assert_eq!(
        stub.requests().len(),
        asked_before,
        "an uncredentialed call reached Firetower Cloud. The endpoint that \
         drops a confirmation is also an amplifier pointed at the service \
         that takes the money"
    );
}

/// **The whole way through: Firetower Cloud says *ask again*, and the next
/// request from a cancelled organisation is refused.**
///
/// The ticket, through the shipped router and the shipped gate rather than
/// through the `Paywall` type — `billing::paywall::tests` has that half.
/// What this adds is everything between: the route being mounted, the gate
/// stepping aside for it, the credential being accepted, the organisation
/// being resolved out of the body, and the answer reaching the column the
/// next request reads.
///
/// **Six hours is what is being removed.** The confirmation here is minutes
/// old, so without the invalidation every assertion below would go on being
/// `OK` until `CONFIRMED_FOR` ran out. The first two assertions prove that is
/// the state we are in before anything is invalidated, which is what stops
/// this being green against a build where the confirmation was never written.
#[tokio::test]
async fn a_cancellation_takes_effect_on_the_next_request() {
    let stub = CloudStub::subscribed("canceled").await;
    let fixture = fixture_with(
        Some(stub.selling.clone()),
        crate::provisioning::Provisioning::from_env(Some(CREDENTIAL.into())).expect("a credential"),
    )
    .await;
    let mine = fixture.an_organisation("Acme", "blair@example.com").await;
    let token = fixture.session_in("blair@example.com", &mine).await;
    fixture.paid_for(&mine).await;

    // **In, and in on the confirmation** — admitted with nothing asked of
    // Firetower Cloud, which is what the next six hours would look like.
    let (status, body) = fixture.call("GET", THE_PRODUCT, Some(&token), None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the customer is not in the product before the cancellation, so \
         nothing below measures the cancellation: {body}"
    );
    assert_eq!(
        stub.requests().len(),
        0,
        "the confirmation was not doing the work — Firetower Cloud was asked \
         anyway — so this test is about the ordinary re-ask and not about \
         the invalidation"
    );

    assert_eq!(
        fixture.stale(&mine, Some(CREDENTIAL)).await,
        StatusCode::ACCEPTED,
        "Firetower Cloud was refused at the door it is supposed to use"
    );

    // The question is asked behind the answer, so wait for what it writes
    // rather than for a duration.
    let cleared = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if fixture.confirmation(&mine).await.is_none() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(
        cleared.is_ok(),
        "the invalidation was accepted and the confirmation is still there. \
         The organisation goes on working for the rest of the six hours, \
         which is the bug this endpoint exists for"
    );

    let (status, body) = fixture.call("GET", THE_PRODUCT, Some(&token), None).await;
    assert_eq!(
        status,
        StatusCode::PAYMENT_REQUIRED,
        "the subscription was cancelled, the confirmation was dropped, and \
         the product let them in anyway: {body}"
    );
}

/// **An organisation this installation does not have is accepted and does
/// nothing**, so the endpoint is not a way to find out which exist.
///
/// It would be a weak oracle — the caller already holds the credential that
/// *creates* organisations — but an endpoint that answered differently is one
/// somebody would later reach for to ask the question, and this one has no
/// answer in it to give.
#[tokio::test]
async fn an_organisation_that_is_not_here_is_answered_the_same_way() {
    let stub = CloudStub::subscribed("canceled").await;
    let fixture = fixture_with(
        Some(stub.selling.clone()),
        crate::provisioning::Provisioning::from_env(Some(CREDENTIAL.into())).expect("a credential"),
    )
    .await;
    let mine = fixture.an_organisation("Acme", "cam@example.com").await;

    assert_eq!(
        fixture
            .stale("o_01never_heard_of_it", Some(CREDENTIAL))
            .await,
        StatusCode::ACCEPTED,
        "an organisation this installation does not have was answered \
         differently from one it does, which is an existence oracle"
    );
    // **Nothing was started**, so this is a fact and not a race: an unknown
    // id returns before it has spawned anything, and there is no task in
    // flight for this to be early for. Asserted before the control below,
    // which *does* start one.
    assert_eq!(
        stub.requests().len(),
        0,
        "an organisation that does not exist here caused a call to Firetower \
         Cloud. Every unknown id is then one outbound request, which is an \
         amplifier with no bound on it"
    );

    // The control: the same credential, the same shape, an organisation that
    // *is* here. Without it the assertion above holds on a build that
    // answered 202 to everything including the real thing — and the far side
    // being asked about it is what says the two were told apart.
    assert_eq!(
        fixture.stale(&mine, Some(CREDENTIAL)).await,
        StatusCode::ACCEPTED,
        "the control: an organisation that is here is accepted"
    );
    let asked = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if !stub.requests().is_empty() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(
        asked.is_ok(),
        "the control: an organisation that is here was not asked about \
         either, so the assertion above is about an endpoint that does \
         nothing for anybody"
    );
}

// ── a refusal from Firetower Cloud is not an outage ────────────────────────

/// **The sentence a refused seat change reaches the screen with.**
///
/// The owner added a seat on a cancelled organisation and read *"We could not
/// reach our payment provider. The seat count has not changed. Try again."*
/// The first suspicion was this side: that
/// [`crate::billing::cloud::Selling::send`] was failing to read Firetower
/// Cloud's error envelope and falling through to
/// [`CloudError::Unavailable`], whose sentence is
/// [`copy::PROVIDER_SILENT`] — its own comment anticipates that, *"what it
/// most often means is something in front of Firetower Cloud answering
/// instead of it"*.
///
/// **It was not this side.** The envelope was read correctly and the far
/// side's sentence was passed through verbatim; what was wrong was which
/// sentence Firetower Cloud sent, and that is fixed in `ft-cloud-api`'s
/// `organisation_subscriptions::subscribed`. This test is the guard that
/// keeps the reading correct, because the whole chain is only as good as it:
/// a reader that collapsed a refusal into an outage would put
/// `PROVIDER_SILENT` in front of somebody again no matter what the far side
/// said.
///
/// **Through a socket, with the bytes `ft-cloud-api` actually answers** —
/// `{"error":{"code":…,"message":…,"field":null}}`, including the `field`
/// this side does not read, because a reader written against a two-field
/// envelope and fed a three-field one is exactly the failure being ruled
/// out. `CloudStub`'s own note has the argument for why a mocked `Selling`
/// would prove nothing.
#[tokio::test]
async fn a_refusal_from_firetower_cloud_keeps_its_own_sentence() {
    const REFUSED: &str = "That organisation has no subscription to change. Subscribe it first.";

    let stub = CloudStub::answering(
        "HTTP/1.1 409 Conflict",
        r#"{"error":{"code":"not_subscribed","message":"That organisation has no subscription to change. Subscribe it first.","field":null}}"#,
    )
    .await;
    let fixture = fixture(Some(stub.selling.clone())).await;

    let org = fixture.an_organisation("Acme", "owner@acme.example").await;
    // The gate is not what this is about: the owner's session had already
    // been confirmed, which is how he reached the sheet at all.
    fixture.paid_for(&org).await;
    let token = fixture.session_in("owner@acme.example", &org).await;

    let (status, body) = fixture
        .call(
            "POST",
            &format!("/api/v1/organizations/{org}/subscription/seats"),
            Some(&token),
            Some(json!({ "seats": 5, "confirm": false })),
        )
        .await;

    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a refusal was not answered as one: {body}"
    );
    assert_eq!(
        body["message"], REFUSED,
        "Firetower Cloud's own sentence did not reach the screen: {body}"
    );
    assert_ne!(
        body["message"],
        copy::PROVIDER_SILENT,
        "a refusal was read as a provider that did not answer, so somebody \
         whose subscription had ended was told to try again: {body}"
    );
    assert!(
        stub.requests()
            .iter()
            .any(|r| r.starts_with("POST /v1/organisations")),
        "nothing reached Firetower Cloud, so this test is about a refusal \
         that was never read: {:?}",
        stub.requests()
    );
}

/// **And the control: a Firetower Cloud that genuinely does not answer still
/// says so.**
///
/// The other half of the same branch, and the reason the test above is not
/// enough on its own: a reader rewritten to call *everything* a refusal would
/// pass it and would leave a real outage carrying a sentence with no remedy
/// on it. [`configured`] points at a port nothing is listening on, which is
/// an outage all the way down at the socket.
#[tokio::test]
async fn a_firetower_cloud_that_does_not_answer_is_still_an_outage() {
    let fixture = fixture(Some(configured())).await;

    let org = fixture.an_organisation("Acme", "owner@acme.example").await;
    fixture.paid_for(&org).await;
    let token = fixture.session_in("owner@acme.example", &org).await;

    let (status, body) = fixture
        .call(
            "POST",
            &format!("/api/v1/organizations/{org}/subscription/seats"),
            Some(&token),
            Some(json!({ "seats": 5, "confirm": false })),
        )
        .await;

    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "an unreachable Firetower Cloud was not reported as one: {body}"
    );
    assert_eq!(
        body["message"],
        copy::PROVIDER_SILENT,
        "an outage lost the one sentence that has a remedy on it: {body}"
    );
}

// ── what a refusal from Firetower Cloud looks like on the way out ──────────

/// **A refusal keeps its own words, and is not reported as silence.**
///
/// This is the measurement the resubscribe investigation turned on, so it is
/// pinned here rather than written down somewhere. The owner's organisation
/// had a cancelled subscription, he pressed the button on the resubscribe
/// screen, and the screen said *The payment provider didn't answer. Try
/// again.* Firetower Cloud answered. Byte for byte, from a local
/// `ft-cloud-api` on 2026-12-20:
///
/// ```text
///   409 {"error":{"code":"already_subscribed","field":null,
///                 "message":"This organisation already has a subscription.
///                            Nothing was charged."}}
/// ```
///
/// An earlier report reasoned from the sentence on the screen that this side
/// must have got something it could not read as a refusal — a transport
/// failure, a timeout, a non-JSON body. It had not. `send` read the refusal
/// correctly, `translate` passed the sentence through, and the **client**
/// drew `PROVIDER_SILENT` over it. So the inference was sound about this
/// function and wrong about the screen, and a day went to looking for a
/// timeout that was never there.
///
/// What is asserted is the 400 **and** the sentence. A test that checked only
/// the status would pass on a `translate` that answered
/// `SupplierUnavailable`, which is the mistake, and a test that checked only
/// the sentence would pass on one that answered 502 with it.
#[tokio::test]
async fn a_refusal_from_firetower_cloud_reaches_the_client_in_its_own_words() {
    let stub = CloudStub::answering(
        "HTTP/1.1 409 Conflict",
        r#"{"error":{"code":"already_subscribed","field":null,"message":"This organisation already has a subscription. Nothing was charged."}}"#,
    )
    .await;
    let here = fixture(Some(stub.selling.clone())).await;
    let mine = here.an_organisation("Acme", "ana@acme.test").await;
    let session = here.session_for("ana@acme.test").await;

    let (status, body) = here
        .call(
            "POST",
            &format!("/api/v1/organizations/{mine}/checkout-session"),
            Some(&session),
            Some(json!({ "plan": "team", "seats": 1 })),
        )
        .await;

    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a refusal Firetower Cloud wrote a sentence for was reported as \
         something else: {body}"
    );
    assert_eq!(
        body["message"], "This organisation already has a subscription. Nothing was charged.",
        "Firetower Cloud's own sentence did not survive `translate`: {body}"
    );
    assert_eq!(
        body["code"], "InvalidRequest",
        "the code a client switches on is not the refusal's: {body}"
    );
    assert_ne!(
        body["message"],
        copy::PROVIDER_SILENT,
        "a refusal that arrived is being reported as a provider that did not"
    );
    let asked = stub.requests();
    assert!(
        asked
            .iter()
            .any(|r| r.contains(&format!("POST /v1/organisations/{mine}/checkout-session"))),
        "the refusal above did not come from the call this test is about: {asked:?}"
    );

    // The control, and it is the half that makes the assertions above mean
    // something: a `translate` that answered `SupplierUnavailable` for
    // *everything* would be caught by the first assertion, and one that
    // answered `InvalidRequest` for everything would not be caught at all
    // without this.
    let silent = CloudStub::answering("HTTP/1.1 502 Bad Gateway", "<html>no</html>").await;
    let elsewhere = fixture(Some(silent.selling.clone())).await;
    let theirs = elsewhere.an_organisation("Beech", "bo@beech.test").await;
    let hers = elsewhere.session_for("bo@beech.test").await;
    let (status, body) = elsewhere
        .call(
            "POST",
            &format!("/api/v1/organizations/{theirs}/checkout-session"),
            Some(&hers),
            Some(json!({ "plan": "team", "seats": 1 })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "a body this build cannot read was reported as a refusal: {body}"
    );
    assert_eq!(
        body["message"],
        copy::PROVIDER_SILENT,
        "the sentence PROVIDER_SILENT is written for is no longer said: {body}"
    );
    // **And it was the body that could not be read, not a clock.** A 502 with
    // `PROVIDER_SILENT` is also what a timed-out call produces, so without
    // this the control would agree with itself for the wrong reason — which
    // is the exact shape of the report this test exists to correct.
    assert!(
        !silent.requests().is_empty(),
        "the second half never reached the stub, so its 502 is a timeout          rather than an unreadable answer"
    );
}
