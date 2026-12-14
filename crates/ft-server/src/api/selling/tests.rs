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
         door and nothing on that deployment can cancel the subscription it \
         is supposed to end first"
    );

    let selling = configured();
    assert!(
        has_delete(crate::api::router_for(None, Some(&selling))),
        "the control: a deployment that sells organisations serves the route \
         that deletes one. Without this the assertion above would hold \
         against a build where the route had been deleted outright"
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

    /// One that ends the subscription.
    async fn cancelling() -> Self {
        Self::answering(
            "HTTP/1.1 200 OK",
            r#"{"orgId":"o_x","cancelled":true,"status":"canceled","endedAt":null}"#,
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
    let stub = CloudStub::cancelling().await;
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
        "a refused delete still told Firetower Cloud to cancel somebody's \
         subscription: {:?}",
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
    let stub = CloudStub::cancelling().await;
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
        "the installation's own subscription was cancelled on the way to \
         refusing: {:?}",
        stub.requests()
    );
}

/// **A subscription that cannot be cancelled deletes nothing.**
///
/// The ordering criterion. Firetower Cloud is unreachable here — the fixture
/// points at an address nothing answers on — so the cancel fails, and what is
/// asserted is that the organisation survives it whole.
///
/// The failure this prevents is the one the whole change is about: an
/// organisation deleted while its card goes on being charged every month,
/// with nothing left in this database that names what the charge is for.
#[tokio::test]
async fn a_subscription_that_cannot_be_cancelled_deletes_nothing() {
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
        "the organisation was deleted even though its subscription could \
         not be cancelled, so somebody is now paying every month for \
         something that does not exist"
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

    // And the money was stopped, on the way, over the right call.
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

/// **An organisation still renting machines is not deleted.**
///
/// A rented machine is held by a lease on the `hosts` row, and `hosts`
/// cascades from `organizations`. Deleting would destroy the only record of
/// the lease while Firetower Cloud goes on charging for the machine, with
/// nothing left that could ever release it — and cancelling the subscription
/// does not stop a machine, because a machine is a separate charge.
///
/// The host is given a lease rather than merely existing, which is the whole
/// narrowing: an organisation with machines its operator added themselves has
/// nothing rented and deletes normally. The second half of the test is that
/// control.
#[tokio::test]
async fn an_organisation_still_renting_machines_is_not_deleted() {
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
    // A machine of the organisation's own beside it, which stays for the
    // whole test: the refusal has to be about the **lease** and not about
    // having machines, and the control at the foot deletes with this one
    // still here.
    scoped
        .ensure_test_host("their-own-01", &owner)
        .await
        .expect("a second machine");
    scoped
        .set_host_lease(
            &rented.id,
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

    let token = fixture.session_for("owner@acme.example").await;
    let (status, body) = fixture
        .call(
            "DELETE",
            &format!("/api/v1/organizations/{mine}"),
            Some(&token),
            None,
        )
        .await;

    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["message"], copy::STILL_RENTING_MACHINES, "{body}");
    assert_eq!(fixture.rows_of(&mine).await["organizations"], 1);
    assert!(
        stub.requests().is_empty(),
        "the subscription was cancelled on the way to refusing the delete, \
         so the organisation is still here and is no longer being billed: \
         {:?}",
        stub.requests()
    );

    // **The control.** Release the rented one and it deletes — so the
    // refusal is about the lease and not about having machines at all.
    scoped
        .set_host_lease(&rented.id, None)
        .await
        .expect("releasing");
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
        "an organisation whose machines are its own was still refused, so \
         the refusal above is about having machines rather than about \
         renting them: {body}"
    );
}
