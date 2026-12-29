//! Creating an organisation, through the real router and the real gate.
//!
//! **Every test here drives the shipped application** — `crate::build_router`
//! with `auth::require` layered on it — rather than calling the handler
//! function. That is not thoroughness for its own sake: the route is a hole
//! in the gate, and a test that called the handler directly would pass
//! identically on a build where `auth::require` had never heard of the path
//! and answered 401 to every operator on earth. The two candidate behaviours
//! have to disagree in the fixture, and only a request through the layer
//! makes them.
//!
//! What is asserted here is the handler's: who is permitted, what the refusal
//! discloses, and what a new organisation arrives furnished with. What
//! `Accounts::create_organization` does to the database is asserted beside
//! it, in `accounts.rs`; that an organisation made this way is *isolated* is
//! `isolation/`, which now plants its neighbour through this path.

use super::*;
use crate::accounts::Accounts;
use crate::db::Db;
use crate::provisioning::Provisioning;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use std::net::SocketAddr;
use tower::ServiceExt as _;

/// The credential this deployment's operator set.
const CREDENTIAL: &str = "a-provisioning-credential-long-enough";

struct Fixture {
    app: axum::Router,
    db: Db,
    accounts: Accounts,
    /// The installation's own organisation, which nothing here may move.
    here: String,
    /// The state the router was built from.
    ///
    /// For the two things a `oneshot` cannot reach: the mail relay the
    /// shipped `code+password` needs before it will open, and the [`Gate`] a
    /// bearer token is admitted through. Both are the process's, not the
    /// request's.
    ///
    /// [`Gate`]: crate::auth::Gate
    state: crate::AppState,
}

/// An installation that has been claimed, with the provisioning credential
/// set — or not, which is the other half of every test below.
async fn fixture(provisioning: Provisioning) -> Fixture {
    let (db, _admin) = Db::open_for_test_owned().await.expect("a test database");
    let accounts = Accounts::new(db.pool().clone());
    let here = db.org().await.expect("the installation's organisation");
    let org = crate::org::Org::resolved(here.clone());

    let vault = std::sync::Arc::new(crate::vault::Vault::new(
        db.pool().clone(),
        crate::vault::crypto::RootKey::generate(),
    ));
    let policy = crate::auth::Policy::signing_in();
    let sign_in = crate::auth::SignIn::opened(policy.clone(), db.pool().clone())
        .await
        .expect("the policy row the migration seeds");
    let state = crate::AppState {
        paywall: Default::default(),
        seats: Default::default(),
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
        // Renting is off, as it is on almost every installation.
        machines: None,
        selling: None,
        google: None,
    };

    // `dev: true`, so the router does not try to serve an interface bundle
    // this test has not built. Nothing below reaches a static file.
    let app = crate::build_router(state.clone(), true, policy, accounts.clone());

    Fixture {
        app,
        db,
        accounts,
        here,
        state,
    }
}

/// An installation whose operator set the credential.
async fn provisioning_on() -> Fixture {
    fixture(Provisioning::with_token(CREDENTIAL)).await
}

/// And one that set nothing, which is every installation that upgrades into
/// this release.
async fn provisioning_off() -> Fixture {
    fixture(Provisioning::default()).await
}

impl Fixture {
    /// `POST /api/v1/organizations`, with whatever credential the test wants
    /// to present.
    async fn ask(&self, credential: Option<&str>, body: Value) -> (StatusCode, Value) {
        self.ask_at("/api/v1/organizations", credential, body).await
    }

    /// `POST /api/v1/organizations/for-existing-account`, the same way.
    ///
    /// Its own method rather than a parameter at every call site, so a test
    /// about adoption reads as one. Both go through [`Self::ask_at`], which
    /// is what makes "the second endpoint is behind the same gate" a thing
    /// the fixture cannot accidentally stop asking.
    async fn adopt(&self, credential: Option<&str>, body: Value) -> (StatusCode, Value) {
        self.ask_at(
            "/api/v1/organizations/for-existing-account",
            credential,
            body,
        )
        .await
    }

    /// `POST /api/v1/organizations/for-me`, the **other** door onto
    /// `Accounts::adopt_organization`, as a signed-in person.
    ///
    /// A bearer token rather than the provisioning credential, because a
    /// session is the only credential this door takes —
    /// `api::selling::create_my_organisation` is session-authed and reads no
    /// header of `crate::provisioning`'s. Presenting the right credential is
    /// what makes the answer a fact about whether the route is mounted.
    ///
    /// **Bytes rather than JSON**, which is the whole reason this is not
    /// [`Self::ask_at`]: on an installation that sells nothing the path is
    /// not in the application, so what answers is the router's own 404 with
    /// an empty body — and `ask_at` would panic parsing it rather than
    /// report the status the test is about.
    async fn buy(&self, token: &str, body: Value) -> (StatusCode, Vec<u8>) {
        let mut request = Request::builder()
            .method("POST")
            .uri("/api/v1/organizations/for-me")
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::from(body.to_string()))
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
        (status, bytes.to_vec())
    }

    /// A `POST` to either organisation path, through the real router with
    /// `auth::require` layered on it.
    async fn ask_at(
        &self,
        path: &str,
        credential: Option<&str>,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method("POST")
            .uri(path)
            .header("content-type", "application/json");
        if let Some(credential) = credential {
            request = request.header(crate::provisioning::HEADER, credential);
        }
        let mut request = request
            .body(Body::from(body.to_string()))
            .expect("a request");
        // What the gate reads the peer off. `oneshot` is not a listener, so
        // nothing else puts one there, and the gate treats an absent one as
        // an address no trusted block matches.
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
        let body = serde_json::from_slice(&bytes)
            .unwrap_or_else(|e| panic!("{status} with a body that is not JSON ({e}): {bytes:?}"));
        (status, body)
    }

    /// The skills component, as the process holds it.
    ///
    /// Installation-keyed, which is what a boot has: `offer_builtins_everywhere`
    /// and `seed_builtins_for` each key themselves from the `Org` they
    /// resolve or are handed, and handing over an already-keyed handle here
    /// would be the fixture answering the question under test.
    fn state_skills(&self) -> crate::skills::Skills {
        crate::skills::Skills::new(self.db.pool().clone())
    }

    /// Sign in the way a client does, through `POST /api/v1/auth/login`.
    ///
    /// **Not `open_session_for_test`**, which opens the session looking at
    /// the *installation's* organisation — right for every fixture that
    /// predates slice E and wrong here, because the whole question is what
    /// somebody who belongs to a different organisation sees. The real door
    /// resolves `org::at_home`, and only driving the real door proves it.
    async fn sign_in(&self, username: &str, password: &str) -> Value {
        let mut request = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/login")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "username": username, "password": password }).to_string(),
            ))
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
        assert_eq!(
            status,
            StatusCode::OK,
            "signing in as {username}: {bytes:?}"
        );
        serde_json::from_slice(&bytes).expect("a JSON body")
    }

    /// A `GET` on the shipped router, as a signed-in person.
    async fn get(&self, path: &str, token: &str) -> Value {
        let (status, body) = self.read(path, token).await;
        assert_eq!(status, StatusCode::OK, "GET {path}: {body}");
        body
    }

    /// [`Self::get`] **with the answer handed back rather than asserted**.
    ///
    /// For the reads whose whole point is that they are refused before
    /// something and answered after it. `get` is right everywhere else and
    /// wrong there: a panic is not a value two halves of a test can compare.
    async fn read(&self, path: &str, token: &str) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method("GET")
            .uri(path)
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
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
        let body = serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            panic!("GET {path} answered {status} and not JSON ({e}): {bytes:?}")
        });
        (status, body)
    }

    /// The principal a request carries, from a bearer token, through the
    /// shipped gate.
    ///
    /// **Not built by hand**, which is `isolation::resolution`'s rule and
    /// the only thing that makes *which organisation does this session act
    /// in* a question about the product: a `Principal` assembled here would
    /// carry whatever organisation the test felt like, and
    /// `org::of_membership` — the statement that decides it — would never
    /// run.
    async fn as_a_request(&self, token: &str) -> Option<crate::auth::Principal> {
        let gate = crate::auth::Gate {
            paywall: Default::default(),
            policy: self.state.policy.clone(),
            accounts: self.state.accounts.clone(),
        };
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::AUTHORIZATION,
            format!("Bearer {token}").parse().expect("a header value"),
        );
        crate::auth::admit(
            &gate,
            &headers,
            None,
            std::net::IpAddr::from([203, 0, 113, 9]),
        )
        .await
        .expect("the gate answered")
    }

    /// Which organisation a token's request acts in, as a string.
    async fn acting_in(&self, token: &str) -> Option<String> {
        self.as_a_request(token)
            .await
            .and_then(|p| p.org)
            .map(|o| o.as_str().to_string())
    }

    /// What `user_sessions` says every session of this person is looking at.
    ///
    /// Straight at the pool and unscoped, for `Self::organisations`' reason:
    /// the column is the subject, and reading it through the product would
    /// be reading it through the thing under test.
    async fn where_their_sessions_look(&self, who: &str) -> Vec<Option<String>> {
        sqlx::query_scalar(
            "SELECT current_org_id FROM user_sessions
              WHERE user_id = $1 ORDER BY created_at, token_hash",
        )
        .bind(who)
        .fetch_all(&self.db.pool().unguarded())
        .await
        .expect("their sessions")
    }

    /// A relay this deployment can send through, and has proved it can.
    ///
    /// Both halves: `code+password` is offered only where a code can
    /// actually arrive, so a relay that is configured and not proved leaves
    /// the way shut and every walk below asserting about a refusal.
    /// `api::auth::tests::selling` is the same two calls.
    async fn sends_through(&self, sink: &crate::mail::sink::Sink) {
        crate::mail::write(
            self.state.db.pool(),
            &self.state.vault,
            &crate::mail::Written {
                host: Some("127.0.0.1".into()),
                port: Some(sink.port),
                security: Some(crate::mail::Security::None),
                username: None,
                from: Some("Westlabs Firetower <no-reply@westlabs.com>".into()),
                public_url: Some("https://ft-e1.tail9c2b.ts.net".into()),
            },
            None,
            "admin",
        )
        .await
        .expect("the relay the pane would have saved");
        crate::mail::mark_proven(self.state.db.pool(), &self.state.mail)
            .await
            .expect("a test send that got through");

        // **The control, and the fixture is useless without it.** A relay
        // that is configured and not proved looks identical from outside and
        // leaves `code+password` unoffered, which would turn every walk
        // below into a test of the refusal.
        assert!(
            crate::auth::policy::Reachable::of(&self.state).await.mail,
            "the fixture did not make mail available, so nothing below walks \
             the code way"
        );
    }

    /// Walk the shipped `code+password`, end to end, and come back with the
    /// token it hands over.
    ///
    /// All three steps through the real router on the real paths, and the
    /// code read off the bytes that reached a mail server — not out of the
    /// `challenge` map, which would skip the step that proves the address.
    /// This is how an account with no password of its own gets a session,
    /// and what it leaves behind on an account with no invitation waiting is
    /// the state this file's newest test is about.
    async fn walk_code_and_password(
        &self,
        sink: &crate::mail::sink::Sink,
        email: &str,
        password: &str,
    ) -> String {
        let (status, sent) = self
            .ask_at("/api/v1/auth/first-signin", None, json!({ "email": email }))
            .await;
        assert_eq!(status, StatusCode::OK, "asking for a code: {sent}");

        let delivered = sink.only_settled().await;
        assert_eq!(delivered.rcpt_to, vec![email.to_string()]);
        let code = delivered
            .body()
            .lines()
            .map(|l| l.chars().filter(char::is_ascii_digit).collect::<String>())
            .find(|digits| digits.len() == 8)
            .expect("the message puts the code on a line of its own");

        let (status, accepted) = self
            .ask_at(
                "/api/v1/auth/first-signin/answer",
                None,
                json!({ "email": email, "code": code }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "answering the code: {accepted}");
        let setup = accepted["setup"].as_str().expect("a setup handle");

        let (status, inside) = self
            .ask_at(
                "/api/v1/auth/first-signin/password",
                None,
                json!({ "setup": setup, "password": password }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "choosing a password: {inside}");
        inside["token"]
            .as_str()
            .expect("a session token")
            .to_string()
    }

    /// A well-formed request, so that a test about the credential is not also
    /// a test about validation.
    fn acme() -> Value {
        json!({ "name": "Acme", "username": "acme-admin", "email": "admin@acme.test" })
    }

    /// How many organisations exist, straight at the pool.
    ///
    /// Unguarded and unscoped, for `World::audit`'s reason: the question is
    /// how many there are on the deployment, which is what both layers exist
    /// to stop a query asking.
    async fn organisations(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM organizations")
            .fetch_one(&self.db.pool().unguarded())
            .await
            .expect("counting organisations")
    }

    async fn principals(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM principals")
            .fetch_one(&self.db.pool().unguarded())
            .await
            .expect("counting principals")
    }
}

// ── who may ───────────────────────────────────────────────────────────

/// **The standing standard: an installation that upgrades sees no change.**
///
/// No variable, no credential, and nothing a caller sends creates anything.
/// The control is the same request against a deployment whose operator *did*
/// set one — without it this would hold just as well for a build where the
/// endpoint was never routed, or where the gate refused it, or where every
/// request was a 403.
#[tokio::test]
async fn an_installation_that_set_no_credential_creates_nothing() {
    let off = provisioning_off().await;
    let before = off.organisations().await;

    for credential in [None, Some(CREDENTIAL), Some("a-guess")] {
        let (status, body) = off.ask(credential, Fixture::acme()).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "a deployment that set nothing refused {credential:?} with {body}"
        );
        assert_eq!(
            body["message"],
            copy::NEEDS_THE_CREDENTIAL,
            "and said so in the one sentence this path has"
        );
    }
    assert_eq!(
        off.organisations().await,
        before,
        "three refused requests wrote an organisation"
    );

    // The control. The same body, the same route, the same gate — and a
    // credential this deployment has.
    let on = provisioning_on().await;
    let (status, body) = on.ask(Some(CREDENTIAL), Fixture::acme()).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the credential is the only difference and it has to be enough: {body}"
    );
}

/// **The gate hole, asserted the only way it can fail.**
///
/// Without the path in `auth::require`'s list this route is behind the gate
/// and answers 401 to a caller with no session, whatever credential they
/// hold. The control beside it is a route that *is* behind the gate getting
/// exactly that 401 from the same fixture, so this is a claim about one path
/// rather than about a gate that lets everything through.
#[tokio::test]
async fn the_route_is_reachable_without_a_session() {
    let on = provisioning_on().await;

    let (status, _) = on.ask(Some(CREDENTIAL), Fixture::acme()).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a request with no session and the right credential has to get past the gate"
    );

    let mut guarded = Request::builder()
        .method("GET")
        .uri("/api/v1/sessions")
        .body(Body::empty())
        .expect("a request");
    guarded
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(SocketAddr::from((
            [203, 0, 113, 9],
            44000,
        ))));
    let refused = on
        .app
        .clone()
        .oneshot(guarded)
        .await
        .expect("the application answered");
    assert_eq!(
        refused.status(),
        StatusCode::UNAUTHORIZED,
        "the gate is live in this fixture, so the hole above is one path and not the door"
    );
}

/// The credential is checked **before** the body, so the refusal cannot be
/// used to find out what is taken.
///
/// Byte-identical responses for a body naming an address that is free and one
/// naming an address that is already somebody's. If the order were reversed
/// the second would be an `InvalidRequest` naming the collision, which is an
/// oracle for every address on the deployment answerable without a
/// credential.
#[tokio::test]
async fn a_caller_without_the_credential_learns_nothing_about_what_is_taken() {
    let on = provisioning_on().await;
    let org = crate::org::Org::resolved(on.here.clone());
    on.accounts
        .create_user(
            &org,
            "ana",
            "ana@westlabs.com",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("somebody with an address");

    // A free username and a taken address, so that what the credentialled
    // request below reports is the *address*. `provision_principal` runs
    // before the `users` insert, so a taken username is refused first and
    // would be the sentence instead.
    let taken = on
        .ask(
            Some("a-guess"),
            json!({ "name": "Acme", "username": "acme-admin", "email": "ana@westlabs.com" }),
        )
        .await;
    let free = on
        .ask(
            Some("a-guess"),
            json!({ "name": "Acme", "username": "acme-admin", "email": "free@acme.test" }),
        )
        .await;
    assert_eq!(
        taken, free,
        "the refusal differs between an address that is taken and one that is not"
    );

    // The control: with the credential, the two bodies *do* get different
    // answers — so the equality above is the credential check happening
    // first, rather than this endpoint being unable to tell them apart.
    let (taken_status, taken_body) = on
        .ask(
            Some(CREDENTIAL),
            json!({ "name": "Acme", "username": "acme-admin", "email": "ana@westlabs.com" }),
        )
        .await;
    assert_eq!(taken_status, StatusCode::BAD_REQUEST);
    assert!(
        taken_body["message"]
            .as_str()
            .expect("a message")
            .contains("already has an account"),
        "with the credential it says what is wrong: {taken_body}"
    );
}

/// Two credentials is no credential.
///
/// Through the router, because the header is appended by whatever is in
/// front: `HeaderMap::get` answers the first value, so the correct one is
/// sent *second* here — the position a check that took the last value would
/// accept.
#[tokio::test]
async fn the_credential_arriving_twice_creates_nothing() {
    let on = provisioning_on().await;
    let before = on.organisations().await;

    let mut request = Request::builder()
        .method("POST")
        .uri("/api/v1/organizations")
        .header("content-type", "application/json")
        .header(crate::provisioning::HEADER, "a-guess")
        .header(crate::provisioning::HEADER, CREDENTIAL)
        .body(Body::from(Fixture::acme().to_string()))
        .expect("a request");
    request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(SocketAddr::from((
            [203, 0, 113, 9],
            44000,
        ))));
    let response = on
        .app
        .clone()
        .oneshot(request)
        .await
        .expect("the application answered");
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        on.organisations().await,
        before,
        "two credentials created an organisation"
    );
}

// ── what gets created ─────────────────────────────────────────────────

/// The whole of what the endpoint answers, and what it means.
#[tokio::test]
async fn it_answers_the_organisation_its_administrator_and_a_password_said_once() {
    let on = provisioning_on().await;
    let (status, body) = on.ask(Some(CREDENTIAL), Fixture::acme()).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    assert_eq!(body["organization"]["name"], "Acme");
    assert_ne!(
        body["organization"]["id"], on.here,
        "a new organisation is not the installation's own"
    );
    assert_eq!(body["administrator"]["username"], "acme-admin");
    assert_eq!(body["administrator"]["email"], "admin@acme.test");
    assert_eq!(
        body["administrator"]["role"], "admin",
        "the only account in a new organisation has to be able to administer it"
    );
    assert_eq!(
        body["administrator"]["mustChangePassword"], true,
        "or whoever created the organisation is left holding a working credential for it"
    );
    assert_eq!(
        body["administrator"]["emailProven"], false,
        "somebody typed the address; nobody at it has shown they can read it"
    );
    let password = body["password"].as_str().expect("a password, said once");
    assert!(password.len() >= 16, "a temporary password: {password:?}");

    // **Said once.** The password opens the account and is in no later
    // answer: signing in with it works, and nothing reads it back.
    let signed_in = on
        .accounts
        .authenticate_person("acme-admin", password)
        .await
        .expect("the sign-in path answered");
    assert!(
        signed_in.is_some(),
        "the password in the response has to be the account's"
    );
}

/// **Nothing about the installation moves.**
///
/// `installation.org_id` is what `/bootstrap` answers as `serverId` and what
/// every component's `org::Home` resolves; `installation_id` is which
/// Firetower this is. A second organisation that repointed either would
/// repoint the whole deployment at a tenant that had just been created.
#[tokio::test]
async fn creating_an_organisation_does_not_move_the_installation() {
    let on = provisioning_on().await;

    // **The installation names itself first, and that is not decoration.**
    // `accounts::organization()` reads `installation JOIN organizations WHERE
    // named_at IS NOT NULL`, which on an unnamed installation is `None` —
    // so without this the before-and-after comparison below would be `None`
    // against `None`, which is an assertion placed exactly where the two
    // candidate behaviours coincide.
    let here = crate::org::Org::resolved(on.here.clone());
    on.accounts
        .finish_setup(&here, "Westlabs")
        .await
        .expect("the installation names itself, as the first boot's wizard does");

    // **Read straight at the pool, not through `Db::org`.**
    //
    // The first version of this test asked `on.db.org()` either side, and a
    // mutation run said MISSED: `org::Home` *caches* the `installation` row
    // on first use — deliberately, because a control plane belongs to one
    // organisation for the life of its database — so the "before" read
    // populated the cache and the "after" read returned it whatever the
    // database then said. A statement that moved `installation.org_id`
    // passed.
    //
    // Unguarded as well as direct, for `World::audit`'s reason: the thing
    // being measured is a row the policies exclude by name.
    let installation = || async {
        sqlx::query_as::<_, (String, String)>("SELECT org_id, installation_id FROM installation")
            .fetch_one(&on.db.pool().unguarded())
            .await
            .expect("the installation row")
    };
    let before = installation().await;
    assert_eq!(
        before.0, on.here,
        "the premise: the row names the organisation this fixture was built with"
    );

    let (status, body) = on.ask(Some(CREDENTIAL), Fixture::acme()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let made = body["organization"]["id"].as_str().expect("an id");
    assert_ne!(
        made, on.here,
        "a new organisation is not the installation's"
    );

    let after = installation().await;
    assert_eq!(
        after.0, before.0,
        "`installation.org_id` moved. That is `/bootstrap`'s `serverId` and \
         what every component's `org::Home` resolves, so moving it repoints \
         the whole deployment at a tenant that was created a moment ago"
    );
    assert_eq!(after.1, before.1, "`installation_id` moved");

    // And what the product answers, which is the half a column comparison
    // would miss: `/setup` and `/auth/me` both report the installation's
    // organisation from this row.
    let named = on
        .accounts
        .organization()
        .await
        .expect("the setup answer")
        .expect("the installation has been named, so there is one");
    assert_eq!(named.id.as_str(), on.here);
    assert_eq!(named.name, "Westlabs");

    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM installation")
            .fetch_one(&on.db.pool().unguarded())
            .await
            .expect("counting installation rows"),
        1,
        "there is one installation row and a second organisation does not add one"
    );
}

/// The new administrator is in their own organisation and **not** in the
/// installation's.
///
/// The negative is the half that matters: a membership written against the
/// wrong organisation would give somebody an account on a tenant they have
/// nothing to do with, and every positive assertion above would still pass.
#[tokio::test]
async fn the_new_administrator_is_in_one_organisation_and_it_is_the_new_one() {
    let on = provisioning_on().await;
    let (_, body) = on.ask(Some(CREDENTIAL), Fixture::acme()).await;
    let who = ft_core::UserId::from_stored(
        body["administrator"]["id"]
            .as_str()
            .expect("an id")
            .to_string(),
    );
    let theirs = body["organization"]["id"].as_str().expect("an id");

    let mine: Vec<String> = on
        .accounts
        .memberships_of(&who)
        .await
        .expect("which organisations they are in")
        .into_iter()
        .map(|m| m.id.as_str().to_string())
        .collect();
    assert_eq!(
        mine,
        vec![theirs.to_string()],
        "the first administrator of a new organisation belongs to it and to nothing else"
    );

    assert!(
        !on.accounts
            .is_member(&crate::org::Org::resolved(on.here.clone()), &who)
            .await
            .expect("asking the installation's organisation"),
        "they are not in the installation's organisation"
    );
}

/// A new organisation arrives with the shelf a first boot leaves behind:
/// the everyone team, the shared directory, Firetower's own skills turned on
/// for the one person in it, and the default marketplace.
///
/// **Two halves with two kinds of claim, and the split is worth reading.**
/// What `create_first_admin` writes in its own transaction — the team, the
/// directory, the grant — is *compared against the installation's own*, so
/// the claim is "the same as what production has" rather than a figure that
/// goes stale. What a **boot sweep** writes — the built-in skills, their
/// defaults, the marketplace — has nothing to compare to, because a test
/// fixture never boots and the installation's own organisation therefore has
/// none of it. Those are asserted directly, with an internal consistency
/// check instead of a number: every built-in in the new organisation is
/// turned on for the one person in it.
#[tokio::test]
async fn a_new_organisation_is_furnished_the_way_a_first_boot_leaves_one() {
    let on = provisioning_on().await;
    let (_, body) = on.ask(Some(CREDENTIAL), Fixture::acme()).await;
    let theirs = body["organization"]["id"].as_str().expect("an id");
    let plain = on.db.pool().unguarded();

    for (what, statement) in [
        (
            "the everyone team",
            "SELECT count(*) FROM teams WHERE org_id = $1 AND everyone",
        ),
        (
            "the shared directory",
            "SELECT count(*) FROM directories WHERE org_id = $1 AND slug = 'shared'",
        ),
        (
            "a grant opening it to everybody",
            "SELECT count(*) FROM grants g JOIN directories d ON d.id = g.directory_id \
               WHERE d.org_id = $1 AND d.slug = 'shared' AND g.level = 'writer'",
        ),
    ] {
        let here: i64 = sqlx::query_scalar(statement)
            .bind(&on.here)
            .fetch_one(&plain)
            .await
            .unwrap_or_else(|e| panic!("counting {what} here: {e}"));
        let there: i64 = sqlx::query_scalar(statement)
            .bind(theirs)
            .fetch_one(&plain)
            .await
            .unwrap_or_else(|e| panic!("counting {what} next door: {e}"));
        assert!(
            here > 0,
            "a first boot leaves no {what}, so comparing against it proves nothing"
        );
        assert_eq!(
            there, here,
            "a new organisation has {there} of {what} and a first boot's has {here}"
        );
    }

    // **The marketplace is asserted directly rather than compared**, because
    // nothing compares to: `marketplace::ensure_default` is a start-up sweep
    // and a test fixture never boots, so the installation's own organisation
    // has no marketplace row to measure against. What is claimed is the thing
    // itself — a new organisation has Firetower's own catalogue on its shelf,
    // added at the moment it was made rather than at the next restart.
    let ours: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM marketplaces WHERE org_id = $1 AND builtin AND url = $2",
    )
    .bind(theirs)
    .bind(crate::marketplace::OURS)
    .fetch_one(&plain)
    .await
    .expect("counting the Firetower marketplace next door");
    assert_eq!(
        ours, 1,
        "a new organisation starts with Firetower's catalogue"
    );

    // The built-in skills, and the one person's defaults pointing at them.
    //
    // **Asserted equal to each other rather than to a number.** There is one
    // person in a new organisation, and `offer_builtins_once` writes a row
    // per member per built-in, so every built-in being turned on is exactly
    // "as many defaults as there are built-ins". A figure here would go
    // stale the first time a built-in is added or removed.
    let bundles: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM skills WHERE org_id = $1 AND path <@ 'd.firetower'::ltree",
    )
    .bind(theirs)
    .fetch_one(&plain)
    .await
    .expect("counting the built-in skills next door");
    assert!(
        bundles > 0,
        "a new organisation has no built-in skills, so the next assertion is about an empty set"
    );
    let offered: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM skill_defaults sd JOIN skills k ON k.id = sd.skill_id \
           WHERE k.org_id = $1 AND k.path <@ 'd.firetower'::ltree",
    )
    .bind(theirs)
    .fetch_one(&plain)
    .await
    .expect("counting what is turned on next door");
    assert_eq!(
        offered, bundles,
        "{offered} of the {bundles} built-ins are turned on for the one person in a new \
         organisation"
    );

    // And the control on all three: they are furnished for the organisation
    // that was created and **not** for the installation's own, which this
    // handler has no business touching. A `furnish` that swept every
    // organisation would pass everything above.
    for (what, statement) in [
        (
            "built-in skills",
            "SELECT count(*) FROM skills WHERE org_id = $1 AND path <@ 'd.firetower'::ltree",
        ),
        (
            "a marketplace",
            "SELECT count(*) FROM marketplaces WHERE org_id = $1",
        ),
    ] {
        let here: i64 = sqlx::query_scalar(statement)
            .bind(&on.here)
            .fetch_one(&plain)
            .await
            .unwrap_or_else(|e| panic!("counting {what} here: {e}"));
        assert_eq!(
            here, 0,
            "creating an organisation furnished the installation's own with {what}. \
             That is the boot sweep's work and this fixture never booted"
        );
    }
}

// ── the refusals ──────────────────────────────────────────────────────

/// Every way a well-credentialled request can still be wrong, and in each
/// case **nothing is left behind**.
///
/// The second half is what makes this more than a validation test. A
/// transaction that wrote the organisation and then failed on the account
/// would leave an organisation nobody administers — an unclaimed tenant,
/// which is the thing `create_first_admin` refuses to create and the reason
/// this endpoint's writes are one transaction.
#[tokio::test]
async fn a_request_that_is_refused_leaves_nothing_behind() {
    let on = provisioning_on().await;
    let org = crate::org::Org::resolved(on.here.clone());
    on.accounts
        .create_user(
            &org,
            "ana",
            "ana@westlabs.com",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("somebody to collide with");

    let organisations = on.organisations().await;
    let principals = on.principals().await;

    for (why, body, says) in [
        (
            "no name",
            json!({ "name": "  ", "username": "acme-admin", "email": "admin@acme.test" }),
            copy::NEEDS_A_NAME,
        ),
        (
            "a name too long to be renamed to",
            json!({ "name": "x".repeat(81), "username": "acme-admin", "email": "admin@acme.test" }),
            copy::NAME_IS_TOO_LONG,
        ),
        (
            "no username",
            json!({ "name": "Acme", "username": " ", "email": "admin@acme.test" }),
            copy::NEEDS_A_USERNAME,
        ),
        (
            "no address",
            json!({ "name": "Acme", "username": "acme-admin", "email": "" }),
            copy::NEEDS_AN_ADDRESS,
        ),
        (
            "an address somebody already has",
            json!({ "name": "Acme", "username": "acme-admin", "email": "ana@westlabs.com" }),
            copy::ADDRESS_IS_TAKEN,
        ),
    ] {
        let (status, answered) = on.ask(Some(CREDENTIAL), body).await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "{why} was not refused: {answered}"
        );
        assert!(
            answered["message"]
                .as_str()
                .expect("a message")
                .contains(says),
            "{why} was refused in words that are not the ones in `copy`: {answered}"
        );
    }

    // A username somebody already has, which has its own sentence because
    // `create_user`'s does.
    let (status, answered) = on
        .ask(
            Some(CREDENTIAL),
            json!({ "name": "Acme", "username": "ana", "email": "admin@acme.test" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answered}");
    assert!(
        answered["message"]
            .as_str()
            .expect("a message")
            .contains("already a user called ana"),
        "{answered}"
    );

    assert_eq!(
        (on.organisations().await, on.principals().await),
        (organisations, principals),
        "six refused requests left an organisation or an identity behind"
    );

    // The control: the same fixture creates one when the request is right, so
    // the counts above are a claim about refusals rather than about an
    // endpoint that writes nothing.
    let (status, answered) = on.ask(Some(CREDENTIAL), Fixture::acme()).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(on.organisations().await, organisations + 1);
}

/// **This endpoint mints an administrator, so it has nothing to mint for an
/// address that already has an account.**
///
/// **The refusal is kept and its reason has changed**, which is the whole
/// of what step 2 did here. It used to be the mirror of
/// `api::invitations::invite`'s: a person held exactly one `principals` row,
/// so a membership elsewhere was an organisation you could be in, could not
/// use, and nobody could see you in. That refusal is gone and
/// `an_address_in_another_organisation_is_invited` is the proof.
///
/// What is left is narrower and is about this endpoint rather than about
/// what a person may be: `POST /api/v1/organizations` creates an account and
/// returns a temporary password **said once**. There is no account to create
/// for an address that has one, and no password to say. Lifting it would
/// mean teaching it to adopt an existing person and answer with no password,
/// which is a change to `NewOrganization` and a decision of its own —
/// `provisioning::copy::ADDRESS_IS_TAKEN` names the supported path instead.
#[tokio::test]
async fn an_existing_person_cannot_be_the_first_administrator_of_a_new_organisation() {
    let on = provisioning_on().await;
    let org = crate::org::Org::resolved(on.here.clone());
    let (ana, _) = on
        .accounts
        .create_user(
            &org,
            "ana",
            "ana@westlabs.com",
            "admin",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("an administrator here");

    let (status, body) = on
        .ask(
            Some(CREDENTIAL),
            json!({ "name": "Acme", "username": "ana-again", "email": "ana@westlabs.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // And she is still in exactly one organisation, which is the property
    // the refusal exists to keep.
    let mine: Vec<String> = on
        .accounts
        .memberships_of(&ana.id)
        .await
        .expect("which organisations she is in")
        .into_iter()
        .map(|m| m.id.as_str().to_string())
        .collect();
    assert_eq!(mine, vec![on.here.clone()]);
}

// ── adopting somebody who already has an account ──────────────────────

/// **The security requirement, asserted: adopting somebody changes nothing
/// about any organisation they were already in.**
///
/// The product owner's line is that *it should be absolutely impossible for
/// someone not in an org or not creator of an org to make someone admin of
/// another org*. The shape of the endpoint is what makes that so — its
/// request body carries no organisation identifier, so there is nothing to
/// put anywhere — and this is the assertion that would catch the *other* way
/// it could break: a build where a role stopped being per-membership and the
/// `admin` written for the new organisation became an `admin` everywhere.
///
/// **The fixture is one where the two candidate behaviours disagree.** Dana
/// administers one organisation and is an ordinary member of another, and
/// those two facts have to survive the call unchanged. A build with a global
/// role answers `admin` in both afterwards and fails the second assertion; a
/// build that moved her membership instead of adding one fails the first.
///
/// `20261213120200_users_carry_no_organisation.sql` dropped `users.role` and
/// `users.org_id`, so there is no column left that *could* be global — which
/// is why this reads as a regression test rather than as a live risk. It is
/// here because a future change restoring one would be caught by nothing
/// else.
#[tokio::test]
async fn adopting_somebody_changes_no_other_organisation() {
    let on = provisioning_on().await;
    let here = crate::org::Org::resolved(on.here.clone());

    // Dana, an administrator of the installation's own organisation.
    let (dana, _) = on
        .accounts
        .create_user(
            &here,
            "dana",
            "dana@westlabs.com",
            "admin",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("an administrator here");

    // And an ordinary member of a second organisation, reached the way the
    // product reaches it: `create_organization` makes the neighbour through
    // the supported path, and an invitation puts her in it.
    let (status, made) = on
        .ask(
            Some(CREDENTIAL),
            json!({ "name": "Next Door", "username": "nd-admin", "email": "admin@next-door.test" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{made}");
    let next_door = made["organization"]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let next_door_org = crate::org::Org::resolved(next_door.clone());
    let account = on
        .accounts
        .account_at("dana@westlabs.com")
        .await
        .expect("looking her up")
        .expect("her account");
    crate::invitations::Invitations::new(on.db.pool().clone())
        .invite(
            &next_door_org,
            "dana@westlabs.com",
            "member",
            crate::invitations::Inviter {
                id: &ft_core::UserId::from_stored(
                    made["administrator"]["id"]
                        .as_str()
                        .expect("an id")
                        .to_string(),
                ),
                username: "admin",
            },
            &account,
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("next door invites her");
    on.accounts
        .prove_email(&dana.id, "dana@westlabs.com")
        .await
        .expect("she proves her address and the membership lands");

    // **The control.** The two roles differ before the call, or "the roles
    // are unchanged" holds against a build that answers one thing
    // everywhere.
    let role_in = |org: String| {
        let accounts = on.accounts.clone();
        let who = dana.id.clone();
        async move {
            accounts
                .user_of(&crate::org::Org::resolved(org), &who)
                .await
                .expect("reading her")
                .map(|u| u.role)
        }
    };
    assert_eq!(role_in(on.here.clone()).await.as_deref(), Some("admin"));
    assert_eq!(role_in(next_door.clone()).await.as_deref(), Some("member"));

    // She is adopted into a third organisation.
    let (status, adopted) = on
        .adopt(
            Some(CREDENTIAL),
            json!({ "name": "Dana's Own", "email": "dana@westlabs.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{adopted}");
    let third = adopted["organization"]["id"]
        .as_str()
        .expect("an id")
        .to_string();

    // ── the assertion the requirement is about ────────────────────────
    assert_eq!(
        role_in(on.here.clone()).await.as_deref(),
        Some("admin"),
        "adopting her into a new organisation changed what she is in the \
         one she already administered. A role is per membership — \
         `memberships (user_id, org_id, role)` — and a build where this \
         answers anything else has made it global again"
    );
    assert_eq!(
        role_in(next_door.clone()).await.as_deref(),
        Some("member"),
        "adopting her made her an administrator of an organisation she was \
         an ordinary member of. This is the escalation the product owner \
         named: the provisioning credential must never be a way to gain or \
         grant administration of an organisation that already exists"
    );
    assert_eq!(
        role_in(third.clone()).await.as_deref(),
        Some("admin"),
        "and she administers the one that was just created, or the call did \
         nothing and the two assertions above are about a no-op"
    );

    // **The organisation is new**, which is the other half of the structural
    // claim: no input to the call could name one that existed.
    assert!(
        third != on.here && third != next_door,
        "the adopted organisation is {third}, which is one that already \
         existed. Nothing in the request body names an organisation, so \
         this would mean `adopt_organization` resolved one from somewhere \
         else"
    );

    // Three memberships, not two moved into three places.
    let mine: Vec<(String, String)> =
        sqlx::query_as("SELECT org_id, role FROM memberships WHERE user_id = $1 ORDER BY org_id")
            .bind(dana.id.as_str())
            .fetch_all(&on.db.pool().unguarded())
            .await
            .expect("her memberships");
    assert_eq!(
        mine.len(),
        3,
        "she holds {} membership(s) and should hold three — the two she had \
         and the one this created: {mine:?}",
        mine.len()
    );
}

/// **Adoption writes no row of `users`, so it cannot touch an account that
/// already exists.**
///
/// Stronger than "role is per-membership", and the claim
/// [`crate::accounts::AdoptedOrganization`]'s documentation rests on: the
/// provisioning credential may create an organisation and name its
/// administrator, and may not reach into the account. Not their password,
/// not `must_change_password`, not `email`, not `disabled`,
/// not `email_proven_at`.
///
/// Asserted by comparing the **whole row** before and after rather than the
/// fields somebody thought to list, because a column added next year is one
/// this endpoint must also not write and nobody will remember to add it
/// here. `row_to_json` is what makes that possible in one value.
///
/// What mutation makes it red: adding `UPDATE users SET must_change_password
/// = TRUE` to `adopt_organization` — the obvious "make them set a password
/// for their new organisation" change, which would be this endpoint altering
/// an account it does not own.
#[tokio::test]
async fn adopting_writes_no_row_of_users() {
    let on = provisioning_on().await;
    let here = crate::org::Org::resolved(on.here.clone());
    let (dana, _) = on
        .accounts
        .create_user(
            &here,
            "dana",
            "dana@westlabs.com",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("somebody here");

    // **An established account, and this is the half the first version of
    // this test left out.** `create_user` leaves `must_change_password` and
    // `email_proven_at` at their initial values — true and null — so an
    // endpoint that wrote `must_change_password = TRUE` would change
    // nothing, and the whole-row comparison below would be satisfied by a
    // build doing exactly the thing it exists to refuse. Measured: with the
    // fixture as it was, adding that `UPDATE` to `adopt_organization` left
    // this test **green**.
    //
    // So she is somebody who has used this Firetower: her own password,
    // chosen through the product, and an address she has proven. Both are
    // facts an adopted administrator would already have, and both are
    // columns the tempting change would move.
    //
    // `docs/org-scoping.md`, "A negative assertion needs bait", one layer
    // along: a *no-change* assertion needs state that a change would alter.
    on.accounts
        .set_password(&here, &dana.id, "a long enough password of her own")
        .await
        .expect("she chooses her own password");
    on.accounts
        .prove_email(&dana.id, "dana@westlabs.com")
        .await
        .expect("and proves her address");

    let row_of = || {
        let pool = on.db.pool().unguarded();
        let who = dana.id.as_str().to_string();
        async move {
            sqlx::query_scalar::<_, Value>("SELECT row_to_json(u) FROM users u WHERE u.id = $1")
                .bind(who)
                .fetch_one(&pool)
                .await
                .expect("her account row")
        }
    };

    // **Every row of every table, as a set.** The `users` comparison below is
    // the named guarantee; this is the one an independent review asked for
    // and it is strictly stronger in the direction that matters. The claim is
    // not "one row did not move" but **"nothing that already existed moved"**
    // — so a statement promoting somebody in another organisation, which is
    // an `UPDATE` to an existing `memberships` row rather than a write to
    // `users`, is caught here and was caught by nothing before.
    //
    // Additions are expected and not asserted against: creating an
    // organisation is what this call is for, and `furnish` seeds a shelf
    // afterwards. What a creation must never do is **change or remove**
    // something that was already there, which is exactly `before ⊆ after`.
    let everything = || {
        let pool = on.db.pool().unguarded();
        async move {
            let tables: Vec<String> = sqlx::query_scalar(
                "SELECT c.relname::text FROM pg_class c
                   JOIN pg_namespace n ON n.oid = c.relnamespace
                  WHERE n.nspname = current_schema() AND c.relkind = 'r'
                  ORDER BY c.relname",
            )
            .fetch_all(&pool)
            .await
            .expect("the tables in this schema");
            assert!(
                tables.len() > 30,
                "{} tables were found, which is not this schema — the diff \
                 below would then be over nothing",
                tables.len()
            );
            let mut rows: std::collections::BTreeSet<(String, String)> = Default::default();
            for table in tables {
                let found: Vec<Value> =
                    sqlx::query_scalar(&format!("SELECT row_to_json(t) FROM {table} t"))
                        .fetch_all(&pool)
                        .await
                        .unwrap_or_else(|e| panic!("reading {table}: {e}"));
                for row in found {
                    rows.insert((table.clone(), row.to_string()));
                }
            }
            rows
        }
    };

    let before_everything = everything().await;
    let before = row_of().await;
    // **The bait, asserted.** These are the two columns the plausible
    // changes move, and if the fixture ever stops planting them this test
    // goes back to being satisfied by the build it exists to refuse.
    assert_eq!(
        before["must_change_password"], false,
        "she has chosen her own password, or an endpoint setting \
         `must_change_password = TRUE` changes nothing here: {before}"
    );
    assert!(
        !before["email_proven_at"].is_null(),
        "and proven her address, for the same reason: {before}"
    );

    let (status, adopted) = on
        .adopt(
            Some(CREDENTIAL),
            json!({ "name": "Dana's Own", "email": "dana@westlabs.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{adopted}");
    let after = row_of().await;

    assert_eq!(
        before, after,
        "adopting her changed her account row. This endpoint is behind the \
         provisioning credential and is reached with no session and no \
         principal, so anything it writes to `users` is the operator's \
         credential reaching into a person's account — see \
         `accounts::AdoptedOrganization`"
    );

    // **And nothing else that already existed moved either.**
    //
    // These two assertions are not one written twice, and the mutations that
    // distinguish them are worth naming: an `INSERT INTO users` reddens the
    // comparison above and **not** this one, because `before ⊆ after` is
    // satisfied by an addition; an `UPDATE memberships SET role` reddens this
    // one and **not** the comparison above, because it touches no `users`
    // row. Each earns its place by reddening alone —
    // `docs/org-scoping.md` has that as the rule.
    let after_everything = everything().await;
    let moved: Vec<&(String, String)> = before_everything
        .iter()
        .filter(|row| !after_everything.contains(row))
        .collect();
    assert!(
        moved.is_empty(),
        "{} row(s) that existed before the call are not there afterwards, so \
         adoption changed or removed them. Creating an organisation may add \
         rows and may never alter one that was already there — the \
         provisioning credential reaches this endpoint with no session and \
         no principal.\n\nWhat moved:\n  {}",
        moved.len(),
        moved
            .iter()
            .map(|(table, row)| format!("{table}: {row}"))
            .collect::<Vec<_>>()
            .join("\n  ")
    );
    // The control on the control: the call really did add rows, so the
    // subset assertion is not about a transaction that wrote nothing.
    assert!(
        after_everything.len() > before_everything.len(),
        "the call added no rows at all, so `before ⊆ after` holds trivially"
    );

    // The control: the call did something. Without it this passes against a
    // build where `adopt_organization` returns early and writes nothing at
    // all, which would also leave the row untouched.
    assert_eq!(
        adopted["administrator"]["role"], "admin",
        "the call has to have created the organisation and made her its \
         administrator, or the assertion above is about a no-op: {adopted}"
    );
}

/// **The request body names no organisation, held against the contract.**
///
/// The structural guarantee, in the one place a reviewer and both generated
/// clients read: `AdoptedOrganizationRequest` has exactly `name` and
/// `email`. An endpoint that accepted an organisation id would be a
/// privilege-escalation primitive one careless commit away — whoever holds
/// the provisioning credential could name any organisation on the deployment
/// and be made its administrator — so adding a field here is a failing test
/// rather than a review somebody has to catch.
///
/// Asked of the **serialised** document for
/// `every_path_outside_the_gate_carries_only_the_operations_it_declares`'s
/// reason: that is what the clients are generated from, and utoipa's own
/// types are not.
///
/// It fires on *any* new field rather than on a list of forbidden names,
/// which is the difference between a check and a denylist: `orgId`,
/// `organizationId`, `organization`, `slug` and whatever the next one is
/// called are all caught by the same assertion.
#[test]
fn the_adoption_request_names_no_organisation() {
    let (_, api) = crate::api::router().split_for_parts();
    let doc = serde_json::to_value(api).expect("the contract");
    let schema = &doc["components"]["schemas"]["AdoptedOrganizationRequest"];
    let properties = schema["properties"]
        .as_object()
        .expect("the request type is in the contract, or nothing here is about anything");

    let mut fields: Vec<&str> = properties.keys().map(String::as_str).collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        vec!["email", "name"],
        "`AdoptedOrganizationRequest` carries {fields:?}. This endpoint is \
         reached with no session and no principal, behind a credential an \
         operator put in the environment, and it makes whoever it names an \
         administrator. The only thing that stops it being a way to take \
         over an existing organisation is that it cannot name one. A field \
         here that identifies an organisation — an id, a slug, anything \
         resolvable — removes that, and no amount of checking inside the \
         handler puts it back"
    );

    // And the two it does carry are both required, so neither can be left
    // out and defaulted to something.
    let mut required: Vec<&str> = schema["required"]
        .as_array()
        .expect("both fields are required")
        .iter()
        .map(|v| v.as_str().expect("a field name"))
        .collect();
    required.sort_unstable();
    assert_eq!(required, vec!["email", "name"]);
}

/// **No password in the response, and no field for one.**
///
/// The absence is in the type rather than expressed as a null, which is what
/// `.github/scripts/additive-only.mjs` forces and what
/// [`crate::accounts::AdoptedOrganization`] argues. A nullable `password` on
/// the shared type would have meant dropping it from `NewOrganization`'s
/// `required` list, which narrows a guarantee a client is already reading.
///
/// Both halves, because either alone is weak: the response this endpoint
/// actually sends, and the schema both clients are generated from.
#[tokio::test]
async fn an_adopted_organisation_answers_with_no_password() {
    let on = provisioning_on().await;
    let here = crate::org::Org::resolved(on.here.clone());
    on.accounts
        .create_user(
            &here,
            "dana",
            "dana@westlabs.com",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("somebody here");

    let (status, adopted) = on
        .adopt(
            Some(CREDENTIAL),
            json!({ "name": "Dana's Own", "email": "dana@westlabs.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{adopted}");
    assert!(
        adopted.get("password").is_none(),
        "the response carries a password for an account that already had \
         one. There is nothing to say here — the credential is the \
         person's and this deployment cannot read it: {adopted}"
    );

    // The control, from the other endpoint: a password *is* said when one is
    // minted, so the assertion above is about this path rather than about a
    // build that stopped answering passwords anywhere.
    let (status, made) = on
        .ask(
            Some(CREDENTIAL),
            json!({ "name": "Minted", "username": "minted-admin", "email": "minted@acme.test" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{made}");
    assert!(
        made["password"].as_str().is_some_and(|p| !p.is_empty()),
        "the endpoint that mints an administrator still says their password \
         once: {made}"
    );

    // And in the contract, which is what the clients are generated from.
    let (_, api) = crate::api::router().split_for_parts();
    let doc = serde_json::to_value(api).expect("the contract");
    let adopted = &doc["components"]["schemas"]["AdoptedOrganization"];
    assert!(
        adopted["properties"].get("password").is_none(),
        "`AdoptedOrganization` declares a password field, so a generated \
         client offers one to read: {adopted}"
    );
    assert!(
        doc["components"]["schemas"]["NewOrganization"]["required"]
            .as_array()
            .expect("the other type still requires its fields")
            .iter()
            .any(|v| v == "password"),
        "`NewOrganization.password` left its `required` list, which is the \
         breach `additive-only.mjs` exists to refuse — a client reading it \
         today would start seeing it absent"
    );
}

/// **The second door is behind the same credential as the first.**
///
/// A second endpoint on a path outside `auth::require`'s gate is an
/// unauthenticated way to create organisations unless it checks the
/// credential itself, and a copied `match` is how that gets forgotten.
/// `api::organizations::permitted` is one implementation for both handlers;
/// this is what holds it.
///
/// All three ways the credential can fail, and the control that the same
/// request succeeds when it is right — without which this would pass on a
/// build where the route was never registered and every call was a 404.
#[tokio::test]
async fn adopting_needs_the_provisioning_credential() {
    let on = provisioning_on().await;
    let here = crate::org::Org::resolved(on.here.clone());
    on.accounts
        .create_user(
            &here,
            "dana",
            "dana@westlabs.com",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("somebody here");
    let body = || json!({ "name": "Dana's Own", "email": "dana@westlabs.com" });

    let before = on.organisations().await;
    for credential in [None, Some("not-the-credential")] {
        let (status, refusal) = on.adopt(credential, body()).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "{credential:?} was admitted: {refusal}"
        );
        assert_eq!(
            refusal["message"],
            crate::provisioning::copy::NEEDS_THE_CREDENTIAL,
            "the refusal has to be the one sentence that distinguishes \
             nothing, or it tells a stranger whether there is a secret here \
             worth guessing at: {refusal}"
        );
    }

    // A deployment that set none refuses even the right-looking credential.
    let off = provisioning_off().await;
    let there = crate::org::Org::resolved(off.here.clone());
    off.accounts
        .create_user(
            &there,
            "dana",
            "dana@westlabs.com",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("somebody there");
    let (status, refusal) = off.adopt(Some(CREDENTIAL), body()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refusal}");

    assert_eq!(
        on.organisations().await,
        before,
        "a refused call created an organisation"
    );

    // The control.
    let (status, adopted) = on.adopt(Some(CREDENTIAL), body()).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the right credential has to work, or every assertion above holds \
         for a build that refuses everybody: {adopted}"
    );
}

/// **An address with no account is refused, and the refusal names the other
/// endpoint.**
///
/// The two must not overlap ambiguously: one creates an administrator and
/// one adopts one, so each refusal points at the other door. An operator who
/// has reached the wrong one should be able to read which one they wanted.
#[tokio::test]
async fn an_address_with_no_account_is_refused_and_names_the_other_endpoint() {
    let on = provisioning_on().await;
    let before = (on.organisations().await, on.principals().await);

    let (status, refusal) = on
        .adopt(
            Some(CREDENTIAL),
            json!({ "name": "Nobody's Own", "email": "nobody@westlabs.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refusal}");
    let message = refusal["message"].as_str().expect("a message");
    assert!(
        message.contains("/api/v1/organizations"),
        "the refusal has to name the endpoint that would have worked: {message}"
    );
    assert!(
        !message.contains("for-existing-account"),
        "it names *this* endpoint, which is the one the caller already \
         reached: {message}"
    );

    assert_eq!(
        (on.organisations().await, on.principals().await),
        before,
        "a refused call left rows behind. The organisation insert is in the \
         same transaction as the lookup, so a refusal has to roll the whole \
         of it back"
    );

    // The symmetric half: the *other* endpoint names this one when the
    // address does have an account. Asserted here so the pair cannot drift
    // apart into two refusals that each say the other is impossible.
    let here = crate::org::Org::resolved(on.here.clone());
    on.accounts
        .create_user(
            &here,
            "dana",
            "dana@westlabs.com",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("somebody here");
    let (status, refusal) = on
        .ask(
            Some(CREDENTIAL),
            json!({ "name": "Dana's Own", "username": "dana-again", "email": "dana@westlabs.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refusal}");
    assert!(
        refusal["message"]
            .as_str()
            .expect("a message")
            .contains("/api/v1/organizations/for-existing-account"),
        "the endpoint that mints an administrator has to name the one that \
         adopts one: {refusal}"
    );
}

/// **A switched-off account is not adopted.**
///
/// `users.disabled` is per account rather than per membership — the one
/// thing about a person that is still global — so adopting one as the sole
/// administrator of a new organisation would produce an organisation with
/// one member who cannot sign in and nobody who can let anybody else in.
///
/// **And the endpoint must not switch it back on**, which is the sharper
/// half: doing so would be the provisioning credential altering an account
/// that already exists. So the refusal is checked *and* the account is
/// checked to be as it was.
#[tokio::test]
async fn a_switched_off_account_is_not_adopted() {
    let on = provisioning_on().await;
    let here = crate::org::Org::resolved(on.here.clone());
    let (dana, _) = on
        .accounts
        .create_user(
            &here,
            "dana",
            "dana@westlabs.com",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("somebody here");
    on.accounts
        .set_disabled(&here, &dana.id, true)
        .await
        .expect("switching her off");

    let before = on.organisations().await;
    let (status, refusal) = on
        .adopt(
            Some(CREDENTIAL),
            json!({ "name": "Dana's Own", "email": "dana@westlabs.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refusal}");
    assert_eq!(
        refusal["message"],
        crate::provisioning::copy::ACCOUNT_IS_DISABLED,
        "{refusal}"
    );
    assert_eq!(on.organisations().await, before, "it created one anyway");

    let still_off: bool = sqlx::query_scalar("SELECT disabled FROM users WHERE id = $1")
        .bind(dana.id.as_str())
        .fetch_one(&on.db.pool().unguarded())
        .await
        .expect("her account");
    assert!(
        still_off,
        "the endpoint switched her account back on. It is reached with no \
         session and no principal, so that would be the provisioning \
         credential undoing an administrator's decision in an organisation \
         it has nothing to do with"
    );
}

/// **An adopted administrator can use the organisation**, which is the whole
/// point of the endpoint and the thing a refusal-shaped test cannot see.
///
/// The five properties step 2's acceptance test asks of an invited person,
/// asked of an adopted one: she is offered it, has an identity in it, has a
/// personal root in it, is on its list of people, and a session moves to it
/// and acts there as its administrator.
///
/// Through the shipped router with her own session for the last of those,
/// because *can she act in it* is a question about `auth::admit` rather than
/// about the rows.
#[tokio::test]
async fn an_adopted_administrator_can_use_the_organisation() {
    let on = provisioning_on().await;
    let here = crate::org::Org::resolved(on.here.clone());
    let (dana, password) = on
        .accounts
        .create_user(
            &here,
            "dana",
            "dana@westlabs.com",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("somebody here");

    let (status, adopted) = on
        .adopt(
            Some(CREDENTIAL),
            json!({ "name": "Dana's Own", "email": "dana@westlabs.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{adopted}");
    let mine = adopted["organization"]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let org = crate::org::Org::resolved(mine.clone());

    // 1. the switcher offers it, beside the one she was already in
    let belongs: Vec<String> = on
        .accounts
        .memberships_of(&dana.id)
        .await
        .expect("which organisations she is in")
        .into_iter()
        .map(|m| m.id.as_str().to_string())
        .collect();
    assert!(
        belongs.contains(&mine) && belongs.contains(&on.here),
        "both organisations: {belongs:?}"
    );

    // 2. an identity of its own in it, with an id that is not her account's
    let identities: Vec<(String, String)> =
        sqlx::query_as("SELECT org_id, id FROM principals WHERE user_id = $1 ORDER BY org_id")
            .bind(dana.id.as_str())
            .fetch_all(&on.db.pool().unguarded())
            .await
            .expect("her identities");
    assert_eq!(identities.len(), 2, "one per membership: {identities:?}");
    let theirs = identities
        .iter()
        .find(|(o, _)| *o == mine)
        .expect("one in the new organisation");
    assert_ne!(
        theirs.1,
        dana.id.as_str(),
        "her second principal has an id of its own — the first one took her \
         account id and `principals.id` is a primary key"
    );

    // 3. a personal root in it, through the component
    let root = crate::access::Access::new(on.db.pool().clone())
        .as_org(&org)
        .personal_root(dana.id.as_str())
        .await
        .expect("a root in the organisation she was adopted into");
    assert_eq!(root, "dana");

    // 4. on its list of people
    let people: Vec<String> = on
        .accounts
        .as_org(&org)
        .users_of(&org)
        .await
        .expect("the people there")
        .into_iter()
        .map(|u| u.username)
        .collect();
    assert_eq!(
        people,
        vec!["dana".to_string()],
        "she is the only person in it, and she is in it"
    );

    // 5. a session moves to it and acts there as its administrator
    let signed_in = on.sign_in("dana", &password).await;
    let token = signed_in["token"].as_str().expect("a token").to_string();
    assert!(
        on.accounts
            .switch_session_org(&token, &org)
            .await
            .expect("switching"),
        "the switch did not take"
    );
    let me = on.get("/api/v1/auth/me", &token).await;
    // `current` is the organisation the session is looking at. `organization`
    // is the *installation's*, which `/bootstrap` answers as `serverId` and
    // which a switch must never move — it is null here because this fixture
    // never named the installation, and asserting on it was this test's own
    // first mistake.
    assert_eq!(
        me["current"]["id"], mine,
        "the request acts in the organisation she switched to: {me}"
    );
    assert_eq!(
        me["user"]["role"], "admin",
        "and as its administrator: {me}"
    );

    // **The switcher reports a different role in each**, which is the
    // per-membership role answering rather than one global answer. Without
    // this the assertion above holds on a build where she is `admin`
    // everywhere, which is the escalation this endpoint must not cause.
    let roles: Vec<(String, String)> = me["organizations"]
        .as_array()
        .expect("the organisations she is in")
        .iter()
        .map(|o| {
            (
                o["id"].as_str().expect("an id").to_string(),
                o["role"].as_str().expect("a role").to_string(),
            )
        })
        .collect();
    assert!(
        roles.contains(&(mine.clone(), "admin".to_string()))
            && roles.contains(&(on.here.clone(), "member".to_string())),
        "she administers the organisation she was adopted into and is an \
         ordinary member of the one she came from, and `/auth/me` is where a \
         client reads that: {roles:?}"
    );
}

// ── the session they already hold ─────────────────────────────────────

/// **Somebody comes back from billing and the application works.**
///
/// The one person this endpoint exists for: an account with no organisation
/// at all, which is what a signup leaves and what `create_invited_user`
/// makes. They walk the shipped `code+password`, and because no invitation
/// is waiting on their address `set_first_password` writes no membership —
/// so `choose_first_password` resolves no home and opens the session with
/// `current_org_id` null. Then they pay, and this endpoint gives them an
/// organisation.
///
/// **What they had before this ticket was the worst shape the failure could
/// take.** Not an error screen: `organizations: [theirs]` and `current:
/// null`, which the client draws because the list is not empty, and in
/// which every read is refused. The two reads below are that stated as a
/// before and an after — `/api/v1/sessions` is 403 on the way in and 200 on
/// the way out, on the same token, with nothing but the adoption between
/// them.
///
/// **Through `auth::admit` for the claim itself**, because *which
/// organisation does this session act in* is decided by three statements in
/// the gate and by nothing a handler can be asked instead.
///
/// What mutation makes it red: deleting the `UPDATE user_sessions` from
/// `Accounts::adopt_organization`, which is `main` as it stands.
#[tokio::test]
async fn adopting_places_a_session_that_is_looking_at_nothing() {
    let sink = crate::mail::sink::Sink::open().await;
    let on = provisioning_on().await;
    on.sends_through(&sink).await;
    let here = crate::org::Org::resolved(on.here.clone());

    // An account with a mailbox and nothing else. `create_invited_user` is
    // how one is made with no password of its own, and no invitation is
    // written against it — which is the difference between this person and
    // an invited one, and the reason their session ends up looking at
    // nothing.
    let made = on
        .accounts
        .create_invited_user(&here, "ana@acme.test", "member")
        .await
        .expect("an account with no password of its own");
    let who = ft_core::UserId::from_stored(made.id.clone());
    assert!(
        on.accounts
            .memberships_of(&who)
            .await
            .expect("reading")
            .is_empty(),
        "the fixture put her in an organisation, so there is no session \
         looking at nothing below and nothing here is about anything"
    );

    let token = on
        .walk_code_and_password(&sink, "ana@acme.test", "a-password-of-her-own")
        .await;

    // **And a second one, because the statement is keyed by the person and
    // not by a token.** Somebody who signs in on their phone before going to
    // pay has two sessions and both are stuck, so placing one of them would
    // leave the other looking at nothing for thirty days. `login` is the
    // shipped way to get the second: `org::at_home` finds her no membership
    // and opens it with no organisation, exactly as the first was.
    let phone = on.sign_in(&made.username, "a-password-of-her-own").await;
    let phone = phone["token"].as_str().expect("a token").to_string();

    // ── the state the ticket is about, asserted before it is fixed ────
    //
    // The bait. Without these three the assertions after the adoption hold
    // against a build where the session was already looking at the right
    // thing for some other reason, and the test would be about nothing.
    assert_eq!(
        on.where_their_sessions_look(made.id.as_str()).await,
        vec![None, None],
        "her sessions already record an organisation, so `adopt_organization` \
         has nothing to place and the guard below is untested"
    );
    assert_eq!(
        on.acting_in(&token).await,
        None,
        "a request on her token already resolves an organisation"
    );
    let (refused, body) = on.read("/api/v1/sessions", &token).await;
    assert_eq!(
        refused,
        StatusCode::FORBIDDEN,
        "an organisation-scoped read answered somebody who is in no \
         organisation: {body}"
    );

    // ── and then they pay ─────────────────────────────────────────────
    let (status, adopted) = on
        .adopt(
            Some(CREDENTIAL),
            json!({ "name": "Ana's Own", "email": "ana@acme.test" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{adopted}");
    let mine = adopted["organization"]["id"]
        .as_str()
        .expect("an id")
        .to_string();

    // **The assertion the ticket asks for.**
    assert_eq!(
        on.acting_in(&token).await.as_deref(),
        Some(mine.as_str()),
        "the session she was already holding is still looking at nothing \
         after she was given an organisation. She is in {mine}, the client \
         draws it because her list is not empty, and every read inside it is \
         refused — which is a working-looking application that refuses \
         everything. `adopt_organization` is where the session is placed"
    );
    // And it is her, not somebody the gate resolved by accident.
    let principal = on.as_a_request(&token).await.expect("admitted");
    assert_eq!(
        principal.user.as_ref().expect("an account").id.as_str(),
        made.id,
    );

    // **The symptom, gone.** The same read, the same token.
    let (answered, body) = on.read("/api/v1/sessions", &token).await;
    assert_eq!(
        answered,
        StatusCode::OK,
        "the read that was refused before the adoption is still refused \
         after it: {body}"
    );

    // **Both of them**, which is what keying the statement by `user_id`
    // rather than by a token buys. A build that placed only the session
    // this call happened to know about would pass every assertion above.
    assert_eq!(
        on.acting_in(&phone).await.as_deref(),
        Some(mine.as_str()),
        "the other session she left signed in is still looking at nothing. \
         `adopt_organization` holds no token and cannot prefer one of them"
    );

    // And the client agrees with the gate about where she is, which is the
    // one place it reads `current` from.
    let me = on.get("/api/v1/auth/me", &token).await;
    assert_eq!(
        me["current"]["id"], mine,
        "`/auth/me` says she is looking at nothing: {me}"
    );
}

/// **And a session that is looking at something is not moved.**
///
/// `WHERE current_org_id IS NULL` is the whole of what keeps the statement
/// above from being a general-purpose session writer — the first thing in
/// this product that writes `current_org_id` on somebody else's behalf
/// rather than because they signed in or moved. Somebody already using one
/// organisation who is adopted into a second must stay where they were
/// looking: being silently moved mid-session is the same failure as not
/// being placed at all, wearing the other face.
///
/// **Dana is the fixture that can tell the two builds apart**: she is in an
/// organisation, and `set_password` left her holding a session that is
/// looking at it. On a build with the guard deleted, the adoption below
/// drags that session into an organisation she has never opened.
///
/// What mutation makes it red: deleting `AND current_org_id IS NULL`.
#[tokio::test]
async fn adopting_does_not_move_a_session_that_is_looking_at_something() {
    let on = provisioning_on().await;
    let here = crate::org::Org::resolved(on.here.clone());
    let (dana, _) = on
        .accounts
        .create_user(
            &here,
            "dana",
            "dana@westlabs.com",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("somebody here");

    // The session she is working in. `set_password` re-mints it looking at
    // the organisation the same transaction just proved she is in, which is
    // the shipped way to hold a session that is looking at something.
    let token = on
        .accounts
        .set_password(&here, &dana.id, "a long enough password of her own")
        .await
        .expect("she chooses her own password");
    assert_eq!(
        on.acting_in(&token).await.as_deref(),
        Some(on.here.as_str()),
        "the control: she is working in the organisation she belongs to"
    );

    let (status, adopted) = on
        .adopt(
            Some(CREDENTIAL),
            json!({ "name": "Dana's Own", "email": "dana@westlabs.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{adopted}");
    let mine = adopted["organization"]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    assert_ne!(
        mine, on.here,
        "the adopted organisation is the one she was in"
    );

    assert_eq!(
        on.where_their_sessions_look(dana.id.as_str()).await,
        vec![Some(on.here.clone())],
        "being adopted moved the session she was working in. She did not \
         ask to go anywhere: `adopt_organization` places a session that is \
         looking at *nothing*, and `WHERE current_org_id IS NULL` is what \
         holds it to that"
    );
    assert_eq!(
        on.acting_in(&token).await.as_deref(),
        Some(on.here.as_str()),
        "and the gate agrees, which is where it would be felt: her next \
         request would read {mine} instead of the organisation she is \
         looking at"
    );

    // The control on the control: the adoption really happened, so the two
    // assertions above are not about a call that wrote nothing.
    assert_eq!(adopted["administrator"]["role"], "admin", "{adopted}");
}

// ── the first screen their administrator sees ─────────────────────────

/// **What the client draws for a new organisation's administrator, end to
/// end.**
///
/// An API nobody can reach is half a feature, and so is one whose first
/// screen is wrong. `GET /api/v1/setup` is the first authenticated request
/// either client makes and `desktop/src/ui/Setup.tsx` renders three things
/// off it: whether to ask for a password, whether to ask for a name, and
/// *"<name> is set up"*. All three have an answer for somebody whose
/// organisation was created a moment ago, and one of them was another
/// tenant's name.
///
/// Through the shipped router with their own session, so what is asserted is
/// the answer a client gets.
#[tokio::test]
async fn the_setup_screen_a_new_organisations_administrator_sees_is_their_own() {
    let on = provisioning_on().await;

    // The installation names itself, which is the state every installation
    // that exists is in — and it is what makes the assertion below about
    // *which* name rather than about a `None`.
    let here = crate::org::Org::resolved(on.here.clone());
    on.accounts
        .finish_setup(&here, "Westlabs")
        .await
        .expect("the installation names itself, as the first boot's wizard does");

    let (_, made) = on.ask(Some(CREDENTIAL), Fixture::acme()).await;

    // **Signed in with the password the endpoint said once**, through the
    // door a client goes through. That is also the assertion that the
    // password is worth something: `POST /auth/login` resolves
    // `org::at_home` and opens a session looking at their own organisation.
    let signed_in = on
        .sign_in("acme-admin", made["password"].as_str().expect("a password"))
        .await;
    let token = signed_in["token"].as_str().expect("a token").to_string();

    let setup = on.get("/api/v1/setup", &token).await;

    assert_eq!(
        setup["organization"]["name"], "Acme",
        "their first screen says what their organisation is called. \
         `Westlabs` here is the *installation's* name, which is the first \
         organisation's and none of their business: {setup}"
    );
    assert_eq!(
        setup["needsOrganization"], false,
        "an organisation created through the supported path is named when it \
         is made, so there is no naming step to draw"
    );
    assert_eq!(
        setup["completed"], false,
        "and it has its own onboarding, rather than inheriting the first \
         organisation's `done`"
    );
    assert_eq!(
        setup["needsPassword"], true,
        "the password they were handed has to be replaced before anything else"
    );

    // **The control, and it is what makes this a claim about the request's
    // organisation.** The installation's own administrator, on the same
    // deployment, still sees the installation's name — so the field follows
    // the request rather than having simply been repointed at the newest
    // organisation.
    // `Db::open_for_test_owned` creates them with this password.
    let theirs = on.sign_in("admin", "first-password").await;
    let ours = on
        .get("/api/v1/setup", theirs["token"].as_str().expect("a token"))
        .await;
    assert_eq!(
        ours["organization"]["name"], "Westlabs",
        "the installation's own administrator sees the installation's name: {ours}"
    );

    // ── and `/auth/me`, which is the other first request ──────────────
    //
    // Three organisation-shaped fields on one body, and this is the first
    // release in which they can disagree. `Me`'s own field documentation
    // says which is which; this is that asserted for somebody who is not in
    // the installation's organisation.
    let me = on.get("/api/v1/auth/me", &token).await;
    assert_eq!(
        me["current"]["name"], "Acme",
        "`current` is the organisation this session is looking at: {me}"
    );
    assert_eq!(
        me["organizations"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|o| o["name"].as_str().expect("a name"))
            .collect::<Vec<_>>(),
        vec!["Acme"],
        "`organizations` is every one this person belongs to, and they belong \
         to one. The installation's appearing here would be a switcher \
         offering a tenant they have no account in: {me}"
    );
    assert_eq!(
        me["organization"]["name"], "Westlabs",
        "`organization` is the **installation's** and must not move. It is \
         the same value `/bootstrap` answers as `serverId`, which both \
         clients file local state under: {me}"
    );
    assert_eq!(
        me["user"]["role"], "admin",
        "and their role, read in the organisation the session is looking at"
    );

    // `/bootstrap` too, which is unauthenticated and whose `serverId` both
    // clients key their token and their cache on. A new organisation must
    // not move it, and must not be visible in it.
    let boot = on.get("/api/v1/bootstrap", &token).await;
    assert_eq!(
        boot["serverId"], ours["organization"]["id"],
        "`serverId` is the installation's organisation: {boot}"
    );
    assert_ne!(
        boot["serverId"], setup["organization"]["id"],
        "`serverId` became the organisation that was created last"
    );
}

/// **Every path outside the gate carries only the operations it declares,
/// and the set of paths comes from the gate rather than from this list.**
///
/// `auth::require`'s holes are exact *paths* and say nothing about methods,
/// so **every** operation on one of them is outside the gate — each one
/// deliberately, and any future one by accident. A `GET` added to
/// `/api/v1/organizations` to list organisations would be an unauthenticated
/// read of every tenant on the deployment, and nothing on the line would say
/// so.
///
/// **It was one path until this ticket, and that was the weakness.** The
/// previous version asserted about `/api/v1/organizations` alone, so
/// `organizations/for-existing-account` — a second door on the same feature,
/// behind the same credential — would have been outside the gate with
/// nothing holding its operations at all. The second endpoint is what made
/// "one path, hand-named" visibly insufficient, so the paths are now **read
/// out of `auth.rs`** and only the methods are written down here. A hole
/// added to that matcher with no entry below is a failing test.
///
/// **And it asks the router, not the contract**, which is the second thing an
/// independent review corrected. The version before this read the serialised
/// OpenAPI document — reasonable, because that is what both clients are
/// generated from — and it was **one un-annotated `.route(...)` away from
/// measuring nothing.** A route added without `#[utoipa::path]` never appears
/// in the document, so the check would have looked straight past the very
/// thing it exists to find, and reported zero stray operations with
/// confidence.
///
/// That is the tautological guard twice in one file, two layers apart: the
/// first version read a **hand-written** list of paths, the second read a
/// **generated** list of operations that can omit what you are looking for.
/// The fix each time is the same move — read the artefact that *decides*.
/// For paths that is `auth.rs`'s matcher; for methods it is the `axum::Router`
/// the process serves.
///
/// **How you read a `Router`, which exposes no route list: you ask it.** A
/// registered path answers `405 Method Not Allowed` for a method it does not
/// serve, and `404` for a path it does not know, so the discriminator is the
/// status rather than any introspection. Nothing in the document is consulted
/// and an un-annotated route is as visible as an annotated one.
///
/// **Two methods are not counted as operations, and both are the framework
/// rather than this crate.**
///
/// `HEAD`, because axum derives it from `GET`: a path serving `GET`
/// necessarily serves `HEAD`, so listing it would describe the framework.
///
/// `OPTIONS`, because `lib::cors` layers `CorsLayer::new().allow_methods(Any)`
/// over the whole router and answers every preflight **before routing
/// happens**. The first version of this probe did not exclude it and failed
/// on `/api/v1/auth/login` reporting `["options", "post"]` — which was the
/// probe reading a *middleware* response as a route. That is the same class
/// of error as the two it replaced: measuring something adjacent to the
/// thing you meant.
///
/// **And the limit that leaves, said rather than glossed:** if a path ever
/// registered its own `OPTIONS` handler, this probe could not tell it from
/// the CORS layer's answer, so it would not be caught. That is a narrow gap —
/// `axum::routing::options` appears nowhere in this crate, and an `OPTIONS`
/// handler is a strange thing to add — but it is a gap, and the honest place
/// for it is here rather than in a reviewer's head.
#[tokio::test]
async fn every_path_outside_the_gate_carries_only_the_operations_it_declares() {
    /// What each hole in the gate is allowed to answer.
    ///
    /// The judgement; the *set* of paths is not — it comes from `auth.rs`
    /// below. Every one of these is a single operation today and that is
    /// not a coincidence: a path outside the gate wants to do one thing, so
    /// that the argument for it being outside is about one thing.
    const DECLARED: &[(&str, &[&str])] = &[
        ("/api/v1/auth/login", &["post"]),
        ("/api/v1/auth/challenge", &["post"]),
        ("/api/v1/auth/challenge/answer", &["post"]),
        // Making an account from an address, with no password and no
        // organisation. One operation, and there is deliberately no `GET` on
        // it: a read on this path would be a way to ask which addresses have
        // accounts here, which is the whole thing the handler's uniform
        // answer exists to prevent.
        ("/api/v1/auth/signup", &["post"]),
        ("/api/v1/auth/first-signin", &["post"]),
        ("/api/v1/auth/first-signin/answer", &["post"]),
        ("/api/v1/auth/first-signin/password", &["post"]),
        // Signing in with a code and nothing else. Both are `POST` for
        // `signup`'s reason one line up and it bites harder here: a `GET`
        // on either would put an address in a URL, where it reaches
        // history, referrers and access logs — and on the first of them a
        // `GET` would also be an account creation somebody could cause
        // with a link.
        ("/api/v1/auth/code", &["post"]),
        ("/api/v1/auth/code/answer", &["post"]),
        // Google. `start` answers where to go and `claim` trades a
        // one-time handle for a session, so both are `POST` — a `GET` on
        // `claim` would spend the handle on a prefetch.
        ("/api/v1/auth/google/start", &["post"]),
        ("/api/v1/auth/google/claim", &["post"]),
        // A browser arriving back from a provider follows a link, so this
        // one is a `GET` and cannot be anything else.
        ("/api/v1/auth/google/callback", &["get"]),
        ("/api/v1/bootstrap", &["get"]),
        ("/api/v1/connectors/callback", &["get"]),
        ("/api/v1/organizations", &["post"]),
        ("/api/v1/organizations/for-existing-account", &["post"]),
    ];

    // **The paths, read out of the gate.** `auth::require`'s matcher is a
    // list of string literals, which is greppable precisely because it is
    // not computed — and taking them from the source is what stops this
    // test and the thing it checks from being two hand-written lists that
    // agree with each other and not with the code.
    let gate = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/auth.rs"),
    )
    .expect("the gate's own source");
    let matcher = gate
        .split_once("matches!(\n        request.uri().path(),")
        .expect("`auth::require`'s path matcher, which this test reads its list from")
        .1
        .split_once("\n    ) {")
        .expect("the end of the matcher")
        .0;
    let mut holes: Vec<&str> = matcher
        .split('"')
        .filter(|piece| piece.starts_with("/api/"))
        .collect();
    holes.sort_unstable();
    holes.dedup();
    assert!(
        holes.len() >= 9,
        "{} path(s) were read out of `auth::require`'s matcher, which is not \
         its list. The parser below would then be checking nothing, and a \
         hole with a stray operation on it would pass: {holes:?}",
        holes.len()
    );

    let mut declared: Vec<&str> = DECLARED.iter().map(|(p, _)| *p).collect();
    declared.sort_unstable();
    assert_eq!(
        holes, declared,
        "\nthe holes in `auth::require` are not the paths this test holds to \
         their operations.\n\nIn the gate: {holes:?}\nDeclared here:  \
         {declared:?}\n\nA path let past the gate with no entry here is a \
         path whose *methods* nothing checks — and the gate matches paths, \
         not methods, so every operation on it answers with no session and \
         no principal. Add it with the operations it is meant to carry."
    );

    // **The router the process serves**, built the way `lib::serve` builds it.
    let on = provisioning_on().await;

    // `HEAD` and `OPTIONS` are absent deliberately and the doc comment says
    // why: one is derived by axum from `GET`, the other is answered by the
    // CORS layer before routing. `CONNECT` and `TRACE` are absent because
    // `axum::routing` has no constructor for them, so this crate cannot
    // register one.
    const EVERY_METHOD: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE"];

    // **The exclusion is checked, not asserted.** If `axum::routing::options`
    // ever appears in this crate the reasoning above stops holding, because
    // an `OPTIONS` route would be invisible to this probe rather than merely
    // uninteresting.
    let src = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/api.rs"),
    )
    .expect("the router's own source");
    assert!(
        !src.contains("routing::options") && !src.contains("options("),
        "`api.rs` registers an `OPTIONS` handler. This probe excludes \
         `OPTIONS` because `lib::cors` answers every preflight before \
         routing, so it cannot tell a real handler from the layer — which \
         means that handler's path would go unchecked. Either take the \
         exclusion out and teach the probe to tell them apart, or say here \
         why the new handler is safe"
    );

    for (path, allowed) in DECLARED {
        let mut served = Vec::new();
        for method in EVERY_METHOD {
            let mut request = Request::builder()
                .method(*method)
                .uri(*path)
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .expect("a request");
            request
                .extensions_mut()
                .insert(axum::extract::ConnectInfo(SocketAddr::from((
                    [203, 0, 113, 9],
                    44000,
                ))));
            let status = on
                .app
                .clone()
                .oneshot(request)
                .await
                .expect("the application answered")
                .status();
            // 405 is the router saying *this path, not this method*. 404 is
            // *not this path*, which for a hole in the gate is a different
            // failure and is caught below. Anything else — including a 400
            // from a rejected body or a 403 from the credential — means the
            // method reached a handler.
            match status {
                StatusCode::METHOD_NOT_ALLOWED => {}
                StatusCode::NOT_FOUND => {
                    panic!(
                        "`{path}` is let past `auth::require` and the router \
                         does not serve it at all ({method} answered 404). \
                         Either the hole is stale or a route was removed and \
                         the matcher was not"
                    )
                }
                _ => served.push(method.to_ascii_lowercase()),
            }
        }
        served.sort();
        let mut allowed: Vec<String> = allowed.iter().map(|m| m.to_string()).collect();
        allowed.sort();
        assert_eq!(
            served, allowed,
            "`{path}` serves {served:?} and declares {allowed:?}. \
             `auth::require` lets *every* method on this path past the gate, \
             because its holes are paths — so a second operation here \
             answers with no session and no principal. A `GET` listing \
             organisations would be an unauthenticated read of every tenant \
             on the deployment. If one belongs, it needs its own path or the \
             gate needs to learn about methods; either way it is a decision \
             rather than a line in a router.\n\nThis asks the **router** \
             rather than the contract, so a route with no `#[utoipa::path]` \
             on it is as visible here as an annotated one — which is the \
             whole reason this test was rewritten."
        );
    }
}

/// Where in the **product** a method is called, and how often.
///
/// Fixtures are excluded by the crate's own convention: everything from
/// `mod tests {` down is test code, and a file that is a test module
/// *entire* is skipped — see [`test_only_paths`], which works that out from
/// the crate's own `#[cfg(test)] mod …;` declarations rather than from a
/// list somebody maintains.
///
/// Takes the method written as it is called — `.create_organization(` — so
/// that the definition in `accounts.rs` is not counted as one of its own
/// callers.
/// Every file this crate gates behind `#[cfg(test)]`, **computed from the
/// module declarations** rather than listed.
///
/// A path is here when the source says so: some file declares
/// `#[cfg(test)] mod X;`, which makes `X.rs` and everything under `X/` test
/// code. `lib.rs` gates `isolation` and `upgrade` that way; `api.rs` gates
/// `execution_tests`; and each `tests.rs` is gated by the module beside it.
/// Nesting needs no extra rule — a child of a gated module is under its
/// directory.
///
/// **This used to be a hand-written list, and the list is what kept being
/// wrong.** The comment on it stated the criterion correctly — "files that
/// are `#[cfg(test)]` in their entirety… `isolation/` is gated in `lib.rs`"
/// — and then enumerated some of the files meeting it. So the criterion was
/// never the thing being applied, and a file could meet it and be counted as
/// a product door anyway. That had already happened once: the comment
/// records `api/selling/tests.rs` as "missing rather than excluded", found
/// only when a fixture there first called one of the pinned methods. It
/// happened a second time when `isolation/door.rs` was added — two of the
/// seven files in `isolation/` were listed and five were not.
///
/// **Counted rather than estimated, at the moment this replaced it: 20 files
/// meet the criterion and the list named 7.** The 13 it had drifted past
/// were `api/mail/tests.rs`, `billing/paywall/tests.rs`,
/// `db/tx_overhead.rs`, `invitations/tests.rs`, `isolation/binds.rs`,
/// `isolation/door.rs`, `isolation/inventory.rs`, `isolation/joins.rs`,
/// `isolation/surfaces.rs`, `machines/no_provider.rs`, `mail/sink.rs`,
/// `mail/tests.rs` and `upgrade.rs`. Nothing on the list was *wrong* — every
/// entry was genuinely gated — so it failed in only one direction, which is
/// the direction that hands somebody a false failure about a tenant-facing
/// door for a fixture. Each of those 13 was one waiting for whoever next
/// wrote a test that made an organisation.
///
/// **It is not a widening, and that is structural rather than a promise.**
/// A file is excluded only where the crate's own source gates it, so the
/// way to make something invisible here is to put `#[cfg(test)]` on it — at
/// which point it is not in the shipped binary and is not a door. Take the
/// attribute off `mod isolation;` and every file under it becomes countable
/// again on the next run.
/// [`the_test_only_rule_excludes_tests_and_nothing_else`] holds both
/// directions, including that the pinned doors can never land in here.
fn test_only_paths() -> std::collections::BTreeSet<String> {
    gated_under(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
}

/// The same, over any tree — which is what lets the rule be *measured*
/// rather than argued. See [`the_attribute_is_what_gates_a_module`].
fn gated_under(src: &std::path::Path) -> std::collections::BTreeSet<String> {
    let mut gated: std::collections::BTreeSet<String> = Default::default();
    for (name, body) in sources(src) {
        gated.extend(gated_by(&name, &body));
    }
    gated
}

/// What one file gates: for each `#[cfg(test)] mod X;` in it, the file `X.rs`
/// and the directory `X/`, both relative to `src`.
///
/// Pure, and separated from the walk so that the load-bearing claim — **the
/// attribute is the only thing doing the work** — can be asked of a tree
/// rather than reasoned about. [`the_attribute_is_what_gates_a_module`]
/// builds one both ways and runs the whole rule over it.
///
/// An inline `mod tests { … }` is deliberately not matched: it has no
/// semicolon, and its body is in a file [`product_call_sites`] already cuts
/// at `TESTS_START_AT`.
fn gated_by(name: &str, body: &str) -> Vec<String> {
    // Where this file's child modules live: `lib.rs` owns the root, `a/b.rs`
    // owns `a/b/`.
    let under = match name {
        "lib.rs" => String::new(),
        other => format!("{}/", other.trim_end_matches(".rs")),
    };

    let mut gated = Vec::new();
    for (at, _) in body.match_indices("#[cfg(test)]") {
        let after = &body[at + "#[cfg(test)]".len()..];
        let Some(line) = after.lines().map(str::trim).find(|l| !l.is_empty()) else {
            continue;
        };
        let Some(declared) = line
            .trim_start_matches("pub ")
            .trim_start_matches("pub(crate) ")
            .trim_start_matches("pub(super) ")
            .strip_prefix("mod ")
            .and_then(|rest| rest.strip_suffix(';'))
        else {
            continue;
        };
        gated.push(format!("{under}{declared}.rs"));
        gated.push(format!("{under}{declared}/"));
    }
    gated
}

/// Whether this path is inside something the crate gates behind
/// `#[cfg(test)]`.
fn is_test_only(name: &str, gated: &std::collections::BTreeSet<String>) -> bool {
    gated
        .iter()
        .any(|entry| name == entry || entry.ends_with('/') && name.starts_with(entry))
}

/// Every `.rs` file under `src`, as (path relative to `src`, contents).
fn sources(src: &std::path::Path) -> Vec<(String, String)> {
    let mut all = Vec::new();
    let mut stack = vec![src.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("the crate's own source") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let name = path
                .strip_prefix(src)
                .expect("under src")
                .to_string_lossy()
                .replace('\\', "/");
            all.push((name, std::fs::read_to_string(&path).expect("a source file")));
        }
    }
    all.sort();
    all
}

/// **The rule above finds the tests and leaves the doors alone**, asked of
/// the crate's own tree.
///
/// Both directions, because either on its own is weak. A rule that excluded
/// nothing would put this file's own fixtures back among the doors; a rule
/// that excluded too much would quietly let a real caller of
/// `create_organization` stop being counted, which is the guard failing
/// open and is the worse of the two by a long way.
#[test]
fn the_test_only_rule_excludes_tests_and_nothing_else() {
    let gated = test_only_paths();
    assert!(
        !gated.is_empty(),
        "the rule found nothing the crate gates behind `#[cfg(test)]`, so \
         every assertion below is vacuous"
    );

    // What the hand-written list used to name, which this has to keep.
    for named in [
        "api/execution_tests.rs",
        "api/invitations/tests.rs",
        "api/organizations/tests.rs",
        "api/selling/tests.rs",
        "isolation.rs",
        "isolation/resolution.rs",
        "isolation/rls.rs",
    ] {
        assert!(
            is_test_only(named, &gated),
            "{named} was excluded by the list this replaced and is not \
             excluded now, so the change lost something"
        );
    }

    // And what it had drifted past. Each of these is a file the old list
    // would have counted as a product call site the moment a fixture in it
    // made an organisation.
    for missed in [
        "isolation/door.rs",
        "isolation/surfaces.rs",
        "isolation/inventory.rs",
        "api/mail/tests.rs",
        "mail/tests.rs",
        "upgrade.rs",
    ] {
        assert!(
            is_test_only(missed, &gated),
            "{missed} is gated behind `#[cfg(test)]` and this rule does not \
             say so"
        );
    }

    // **The direction that matters.** These are the doors the two tests
    // below pin, plus the module the method is defined in. If any of them
    // could be excluded, the guard would pass on a build that had moved
    // tenant creation somewhere nobody authorised.
    for door in [
        "api/organizations.rs",
        "api/selling.rs",
        "accounts.rs",
        "lib.rs",
        "provisioning.rs",
    ] {
        assert!(
            !is_test_only(door, &gated),
            "{door} is being treated as test code. It is product, it is \
             where this guard's whole subject lives, and excluding it would \
             make the guard pass on a build with a tenant-facing way to \
             create organisations in it"
        );
    }
}

/// **The attribute is the only thing that excludes a file**, measured by
/// running the whole rule over a tree built both ways.
///
/// This is what makes the rule above not a widening: there is no way to make
/// a file invisible to the guard except to gate it out of the shipped
/// binary.
///
/// **An earlier version of this asserted the parser alone and said the tree
/// could not be asked, because removing `#[cfg(test)]` from `mod isolation;`
/// "does not compile".** That was wrong and nobody had measured it — under
/// `cargo test` the crate builds fine without the attribute and the rule
/// reddens correctly; it is `cargo build` that fails. Writing an unmeasured
/// reason into the commit whose whole subject is an unmeasured reason is the
/// thing this programme keeps doing, so the test was made stronger rather
/// than the sentence patched.
///
/// It is still a built tree rather than the crate's own, and that reason is
/// true: observing the other arm means *varying* the source, and a test must
/// not rewrite the crate it is running from.
#[test]
fn the_attribute_is_what_gates_a_module() {
    let tree = tempfile::tempdir().expect("a directory");
    let src = tree.path();

    let write = |at: &str, body: &str| {
        let path = src.join(at);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
        std::fs::write(path, body).expect("a file");
    };

    // A crate shaped like this one: a gated module with files under it, a
    // product module with an inline test block, and a sibling `tests.rs`.
    write(
        "lib.rs",
        "#[cfg(test)]\nmod isolation;\nmod accounts;\nmod api;\n",
    );
    write("isolation.rs", "mod door;\nmod rls;\n");
    write("isolation/door.rs", "// a fixture\n");
    write("isolation/rls.rs", "// a fixture\n");
    write("accounts.rs", "fn create() {}\n#[cfg(test)]\nmod tests {\n");
    write(
        "api.rs",
        "#[cfg(test)]\nmod execution_tests;\npub mod organizations;\n",
    );
    write("api/execution_tests.rs", "// a fixture\n");
    write("api/organizations.rs", "#[cfg(test)]\nmod tests;\n");
    write("api/organizations/tests.rs", "// a fixture\n");

    let gated = gated_under(src);
    for test_code in [
        "isolation.rs",
        "isolation/door.rs",
        "isolation/rls.rs",
        "api/execution_tests.rs",
        "api/organizations/tests.rs",
    ] {
        assert!(
            is_test_only(test_code, &gated),
            "{test_code} is gated behind `#[cfg(test)]` and the rule does not \
             say so"
        );
    }
    for product in ["lib.rs", "accounts.rs", "api.rs", "api/organizations.rs"] {
        assert!(
            !is_test_only(product, &gated),
            "{product} is product code and the rule excluded it"
        );
    }

    // **The whole claim, in one edit.** Take the attribute off that one
    // declaration and every file under `isolation/` is countable again —
    // which is why a fixture cannot hide from this guard without leaving the
    // shipped binary.
    write("lib.rs", "mod isolation;\nmod accounts;\nmod api;\n");
    let ungated = gated_under(src);
    for back in ["isolation.rs", "isolation/door.rs", "isolation/rls.rs"] {
        assert!(
            !is_test_only(back, &ungated),
            "{back} is still excluded with `#[cfg(test)]` taken off \
             `mod isolation;`, so something other than the attribute is \
             doing the work"
        );
    }
    // And the declarations that still carry it are untouched, so the edit
    // above moved one module rather than switching the rule off.
    assert!(is_test_only("api/execution_tests.rs", &ungated));
    assert!(is_test_only("api/organizations/tests.rs", &ungated));
}

/// The parser itself, on the shapes a declaration can take.
///
/// Kept beside the tree test rather than folded into it: that one is about
/// the rule end to end, this is about the four spellings `gated_by` has to
/// tell apart, and a failure should say which.
#[test]
fn a_declaration_is_matched_and_a_block_is_not() {
    assert_eq!(
        gated_by("lib.rs", "#[cfg(test)]\nmod isolation;\n"),
        vec!["isolation.rs".to_string(), "isolation/".to_string()],
    );

    // A visibility in front changes nothing — `mail.rs` writes
    // `pub(crate) mod sink;`.
    assert_eq!(
        gated_by("mail.rs", "#[cfg(test)]\npub(crate) mod sink;\n"),
        vec!["mail/sink.rs".to_string(), "mail/sink/".to_string()],
    );

    // An inline block is not a declaration and must not gate a whole file:
    // a product file ending in `mod tests { … }` is cut at that line
    // instead, which is the behaviour this guard already had.
    assert!(gated_by("accounts.rs", "#[cfg(test)]\nmod tests {\n").is_empty());

    // And an unrelated `#[cfg(test)]` — on a helper, say — gates nothing.
    assert!(gated_by("accounts.rs", "#[cfg(test)]\nfn helper() {}\n").is_empty());
}

fn product_call_sites(method: &str) -> std::collections::BTreeMap<String, usize> {
    const TESTS_START_AT: &str = "\nmod tests {";

    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let gated = test_only_paths();
    let mut found: std::collections::BTreeMap<String, usize> = Default::default();

    for (name, body) in sources(&src) {
        if is_test_only(&name, &gated) {
            continue;
        }
        let product = match body.find(TESTS_START_AT) {
            Some(at) => &body[..at],
            None => body.as_str(),
        };
        let calls = product.matches(method).count();
        if calls > 0 {
            found.insert(name, calls);
        }
    }
    found
}

/// **One product call site, and a second one is a failing test.**
///
/// `Accounts::create_organization` checks nothing about its caller, the way
/// `create_first_admin` checks nothing about its own — who may is
/// `crate::provisioning`'s question and this handler is where it is asked.
/// That split is correct and it is also the one way this feature can quietly
/// lose its boundary: a second caller, reached from a handler that forgot the
/// credential, would be a tenant-facing way to mint tenants with nothing on
/// the line to say so.
///
/// So the set of **product** call sites is pinned, in `Pool::unguarded`'s
/// shape and for its reason — *the way a default dies is that its opt-out
/// becomes the cheapest way to make a test pass, one reasonable call site at
/// a time*.
///
/// The one call site is **`api/organizations.rs`** and the provisioning
/// credential is what stands in front of it.
///
/// **`api/selling.rs` is not a second one here**, which a reader of
/// `adopting_an_organisation_has_two_product_call_sites` immediately below
/// will want to know, because it *is* a second one there. The selling flow
/// adopts an account that already exists and never mints one:
/// `create_my_organisation` calls `adopt_organization` and nothing else. So
/// that list grew and this one did not, and the difference is a fact about
/// the product rather than an oversight in this test.
///
/// What counts as a product call site is [`product_call_sites`]'.
#[test]
fn creating_an_organisation_has_one_product_call_site() {
    let found = product_call_sites(".create_organization(");

    assert_eq!(
        found,
        [("api/organizations.rs".to_string(), 1)]
            .into_iter()
            .collect::<std::collections::BTreeMap<String, usize>>(),
        "the product calls `create_organization` from {found:?}. There is one \
         place it may be called from, because `crate::provisioning` is where \
         who-may is decided and `api::organizations::create_organization` is \
         the only handler that asks. A second caller either has to ask the \
         same question or it is a way to create a tenant that nobody \
         authorised — and if the set is genuinely meant to grow, say in the \
         pull request which caller and what stands in front of it, then move \
         this list"
    );
}

/// **The same rule for adoption, which is the one that writes a session.**
///
/// `Accounts::adopt_organization` is the only statement in the product that
/// writes `user_sessions.current_org_id` on somebody else's behalf — the
/// other three are *this person signed in* and *this person moved*. What
/// keeps that from being a general-purpose session writer is two things: the
/// `WHERE user_id = $1 AND current_org_id IS NULL` the function carries, and
/// the set of handlers that can reach it. The first is asserted in
/// `adopting_does_not_move_a_session_that_is_looking_at_something`; this is
/// the second.
///
/// ## Two doors, and they are not the same door
///
/// There are two product call sites and **they are held shut by two
/// different mechanisms**. Reading them as one — "the provisioning
/// credential guards adoption" — is the mistake this comment exists to
/// prevent, because it is true of one of them and false of the other.
///
/// **`api/organizations.rs` is served everywhere and refused without the
/// credential.** `adopt_organization` opens with `permitted`, which answers
/// 403 to any request that does not present `FIRETOWER_PROVISIONING_TOKEN`'s
/// value — and an installation that set no token refuses every request
/// there is. `adopting_needs_the_provisioning_credential` is that.
///
/// **`api/selling.rs` is never mounted, and the credential has nothing to do
/// with it.** `create_my_organisation` is session-authed: it asks for no
/// provisioning credential and would not read one. What keeps it off a
/// self-hosted installation is the router — `api::router_for` merges
/// `selling::router()` only `if selling.is_some()`, and
/// `billing::cloud::Selling::from_env` answers `None` unless **both**
/// `FIRETOWER_CLOUD_URL` and `FIRETOWER_TO_CLOUD_TOKEN` are set. A
/// self-hoster sets neither, so the path is not in the application at all
/// and the router answers it before any handler exists to have an opinion.
///
/// So **a self-hosted installation still runs none of this**, and that is
/// two claims rather than one: the first door is there and shut, the second
/// is not there. `a_self_hosted_installation_places_no_session` holds both,
/// on one person in exactly the state the `UPDATE` exists for.
///
/// ## Why the second caller earns its place
///
/// It is session-authed, so the question is what a signed-in stranger can
/// make it do, and the answer is: adopt themselves.
///
/// * **The address cannot be chosen by the caller.** `MyOrganisation` has
///   exactly two fields, `name` and `billingEmail`. What reaches
///   `adopt_organization` is `whoever(&principal)`'s `user.email` — the
///   authenticated session's own. `billingEmail` travels to Firetower Cloud
///   and never into this call.
/// * **So the `UPDATE` can only reach the caller's own sessions**, and the
///   statement says so itself: `WHERE user_id = $1`, where `$1` is resolved
///   from that same address. The `ALREADY_IN_AN_ORGANISATION` refusal above
///   it is *not* what provides this — it answers how many organisations this
///   person is in, which is a different question, and citing it here would
///   be resting the session bound on a membership check.
/// * **An address names one account.** `users_by_email` has been
///   `unique (lower(email))` since
///   `20261210120400_a_username_is_a_persons.sql`, and the lookup matches on
///   `lower(email)`, so `$1` is one person's id.
/// * **A retry adopts nothing twice.** The `existing` branch hands back an
///   organisation the person already administers rather than calling this at
///   all, and `adopt_organization` takes `FOR SHARE` on the `users` row in
///   the lock order its own comment states.
///
/// ## A third caller
///
/// Not forbidden, and not a line in this list either. Say in the pull
/// request which handler it is, **what stands in front of it**, and why a
/// self-hoster executes none of it — then widen this. The two reasons here
/// are already two different reasons; a third that is only *it is like one
/// of those* is the argument going soft one reasonable call site at a time,
/// which is `creating_an_organisation_has_one_product_call_site`'s reason
/// one endpoint along.
#[test]
fn adopting_an_organisation_has_two_product_call_sites() {
    let found = product_call_sites(".adopt_organization(");

    assert_eq!(
        found,
        [
            ("api/organizations.rs".to_string(), 1),
            ("api/selling.rs".to_string(), 1),
        ]
        .into_iter()
        .collect::<std::collections::BTreeMap<String, usize>>(),
        "the product calls `adopt_organization` from {found:?}. Two places \
         may call it, and **they are not behind the same thing** — which is \
         why this list is not bookkeeping. `api/organizations.rs` is served \
         on every installation and refused without \
         `FIRETOWER_PROVISIONING_TOKEN`; `api/selling.rs` is session-authed \
         and asks for no credential at all, and what keeps it off a \
         self-hosted box is that `api::router_for` never mounts it without \
         `FIRETOWER_CLOUD_URL` and `FIRETOWER_TO_CLOUD_TOKEN`. A self-hosted \
         installation runs neither, and that claim is the whole of why this \
         endpoint may write a row that already existed — a session of the \
         adopted person's. A third caller is a third door: say in the pull \
         request which handler it is, what stands in front of it, and why a \
         self-hoster executes none of it, then widen this list. Do not widen \
         it by borrowing one of the two reasons above"
    );
}

/// **A call site is pinned when something argues for it, not when it is
/// listed.**
///
/// This is the test that was missing. The adoption list above went stale
/// the day a second caller landed, and the cheapest way to make a list like
/// that green again is to add a line to it — which is the exact failure
/// those tests exist to catch, *one reasonable call site at a time*. A list
/// that grew and a comment that did not is **worse than a stale list**,
/// because the comment is what the next reader believes:
/// `api/organizations.rs` is held shut by the provisioning credential and
/// `api/selling.rs` by the selling configuration, and a reader handed the
/// first for both would believe a self-hoster was protected by a token they
/// have never set.
///
/// So a path that is pinned has to be named in its own test's doc comment,
/// and a widening that does not touch the argument fails here.
///
/// **The lists are read back from [`product_call_sites`]** rather than
/// written out a second time, so this cannot agree with a copy of the list
/// while the list disagrees with the product. And the source it reads is
/// this file's own, which is `product_call_sites`' trick turned on the test
/// instead of on the thing under test.
///
/// **Naming is all it checks**, deliberately. Whether the sentence around
/// the name is any good is a reviewer's judgement and not a string match;
/// what a test can hold is that somebody opened the comment and had to
/// write the path into a sentence, which is where the thinking happens.
#[test]
fn every_pinned_call_site_is_argued_for() {
    /// The doc comment immediately above a test in this file.
    fn argument_for(src: &str, test: &str) -> String {
        let at = src
            .find(&format!("\nfn {test}("))
            .unwrap_or_else(|| panic!("`{test}` is not a test in this file"));
        src[..at]
            .lines()
            .rev()
            .skip_while(|line| !line.starts_with("///"))
            .take_while(|line| line.starts_with("///"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    let mine = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/api/organizations/tests.rs"),
    )
    .expect("this file's own source");

    for (test, method) in [
        (
            "creating_an_organisation_has_one_product_call_site",
            ".create_organization(",
        ),
        (
            "adopting_an_organisation_has_two_product_call_sites",
            ".adopt_organization(",
        ),
    ] {
        let argument = argument_for(&mine, test);
        // The control: a comment this could not find would make every
        // assertion below vacuously true.
        assert!(
            argument.contains("///"),
            "`{test}` has no doc comment above it, so this test is reading \
             nothing and proving nothing"
        );
        for site in product_call_sites(method).keys() {
            assert!(
                argument.contains(site.as_str()),
                "`{test}` pins `{site}` as a place the product calls \
                 `{method}` from, and its own doc comment never names it. \
                 The list is bookkeeping; the comment is the test. Say there \
                 what stands in front of `{site}` and why a self-hosted \
                 installation runs none of it — and if the reason is already \
                 written for another call site, check that it is actually \
                 that one's reason rather than a near-enough neighbour's"
            );
        }
    }
}

/// **An installation that set no credential and sells nothing runs none of
/// this**, proven on the state the statement is for rather than argued from
/// the gate.
///
/// Self-hosted installations set neither `FIRETOWER_PROVISIONING_TOKEN` nor
/// the `FIRETOWER_CLOUD_URL` + `FIRETOWER_TO_CLOUD_TOKEN` pair — adoption is
/// how somebody is handed an organisation after they have paid, and there is
/// nothing on a self-hosted box to pay. So the claim this rests on is that
/// those installations execute nothing of it at all.
///
/// **The fixture is the one where the builds disagree**, which is what makes
/// this more than a second test of the 403. Somebody here is in precisely
/// the state the `UPDATE` exists to fix: an account with no membership whose
/// session is looking at nothing. If the statement could run on this
/// installation, this is the person it would run for.
///
/// **Both doors, because there are two and they are shut differently.**
/// `adopting_an_organisation_has_two_product_call_sites` is where that is
/// written out; this is it held against a running application, and the two
/// halves do not look alike:
///
///   * `/organizations/for-existing-account` is **served and refused** — the
///     endpoint is in the router on every installation, is called here with
///     the credential a hosted deployment would present, and answers 403;
///   * `/organizations/for-me` is **not served at all** — `selling` is
///     `None` on this fixture, as it is on a self-hosted box, so
///     `api::router_for` never merged `selling::router()` and the
///     application has no such path. It is called with a real session, which
///     is the only credential that door would ever want, and the router
///     answers before any handler does.
///
/// The control for the second is
/// `the_selling_door_exists_when_it_is_configured`: without it this would
/// pass just as well against a build where the path had been renamed, which
/// is the same green for the opposite reason.
///
/// After both, the column has not moved.
#[tokio::test]
async fn a_self_hosted_installation_places_no_session() {
    let sink = crate::mail::sink::Sink::open().await;
    let off = provisioning_off().await;
    off.sends_through(&sink).await;
    let there = crate::org::Org::resolved(off.here.clone());

    let made = off
        .accounts
        .create_invited_user(&there, "ana@acme.test", "member")
        .await
        .expect("an account with no password of its own");
    let token = off
        .walk_code_and_password(&sink, "ana@acme.test", "a-password-of-her-own")
        .await;
    assert_eq!(
        off.where_their_sessions_look(made.id.as_str()).await,
        vec![None],
        "the fixture is not somebody whose session is looking at nothing, so \
         this installation has nothing for the new statement to do and the \
         assertion below is about nothing"
    );

    // ── the first door: served, and refused ───────────────────────────
    let (status, refusal) = off
        .adopt(
            Some(CREDENTIAL),
            json!({ "name": "Ana's Own", "email": "ana@acme.test" }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "an installation that set no credential adopted an account: {refusal}"
    );

    // ── the second door: not there at all ─────────────────────────────
    //
    // **With Ana's own session**, not with the provisioning credential: a
    // session is the only credential this door takes, and the point is that
    // presenting the right one still reaches nothing. A 401 here would mean
    // the request was turned back at the gate and the mounting was never
    // asked about.
    assert!(
        off.state.selling.is_none(),
        "the fixture sells organisations, so it is not the self-hosted \
         installation this test is about"
    );
    let (status, bytes) = off
        .buy(
            &token,
            json!({ "name": "Ana's Own", "billingEmail": "ana@acme.test" }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "an installation that sells nothing served the selling door: \
         {}. `api::router_for` merges `selling::router()` only with a \
         `Selling`, and that is the only thing standing in front of this \
         call site — it asks for no provisioning credential and would not \
         read one",
        String::from_utf8_lossy(&bytes)
    );

    assert_eq!(
        off.where_their_sessions_look(made.id.as_str()).await,
        vec![None],
        "a session moved on an installation that has set no provisioning \
         credential and sells no organisations. Nothing on a self-hosted \
         installation may execute `adopt_organization`'s \
         `UPDATE user_sessions`, and the two things standing in front of it \
         are the refusal and the absent route above"
    );
    assert_eq!(
        off.acting_in(&token).await,
        None,
        "and the gate agrees: nothing about this request changed"
    );
    assert_eq!(
        off.organisations().await,
        1,
        "one of the two calls created an organisation anyway, so the \
         installation did reach `adopt_organization`"
    );
}

/// **The control for the door that is missing**, because absent and
/// misspelled look identical.
///
/// `a_self_hosted_installation_places_no_session` asserts that
/// `/organizations/for-me` answers 404 on an installation that sells
/// nothing. That assertion is worth exactly as much as the certainty that
/// the path is right, so here is the same path on a deployment that *does*
/// sell: it is served, and the 404 next door is about the mounting rather
/// than about a typo.
///
/// Asked of [`crate::api::router_for`] with no database behind it, which is
/// `api::tests::the_machines_routes_are_absent_without_a_supplier`'s reason:
/// an acceptance criterion that needs a Postgres is one that gets skipped.
#[test]
fn the_selling_door_exists_when_it_is_configured() {
    const DOOR: &str = "/api/v1/organizations/for-me";

    let (_, self_hosted) = crate::api::router_for(None, None).split_for_parts();
    assert!(
        !self_hosted.paths.paths.contains_key(DOOR),
        "a deployment that sells nothing declares `{DOOR}`"
    );

    let selling = std::sync::Arc::new(
        crate::billing::cloud::Selling::new("https://api.usefiretower.com", "a-credential")
            .expect("a client"),
    );
    let (_, sold) = crate::api::router_for(None, Some(&selling)).split_for_parts();
    assert!(
        sold.paths.paths.contains_key(DOOR),
        "`{DOOR}` is not the selling door's path, so the 404 \
         `a_self_hosted_installation_places_no_session` asserts is a test of \
         a misspelling. It serves {:?}",
        sold.paths.paths.keys().collect::<Vec<_>>()
    );
}

/// **A built-in shipping in a later release reaches every organisation, not
/// only the installation's own.**
///
/// `lib::seed_builtin_skills` turns a new built-in on by calling
/// `offer_builtins_once`, and until slice E it called it for
/// `accounts.org()` — the installation's. With one organisation that was
/// every organisation there is. With two, the second organisation's people
/// would find the new default missing while the skill itself sat in their
/// library, because `seed_builtins` *does* sweep — and nothing in a log
/// would say so.
///
/// `offer_builtins_once`'s own documentation records having fixed this
/// defect one layer in: its marker moved from the deployment's `settings` to
/// the organisation's. The marker was fixed and the caller was not.
///
/// **The fixture is the state a new release is in**: the skills exist in
/// every organisation and nobody's markers are set, which is exactly what
/// `seed_builtins` leaves behind the first time a built-in ships. Both
/// organisations are then asserted, and the installation's own is the
/// control — a sweep that reached neither would fail on it.
#[tokio::test]
async fn a_built_in_that_ships_later_is_offered_in_every_organisation() {
    let on = provisioning_on().await;
    let here = crate::org::Org::resolved(on.here.clone());

    let (_, made) = on.ask(Some(CREDENTIAL), Fixture::acme()).await;
    let theirs = made["organization"]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let plain = on.db.pool().unguarded();

    // The skills in both organisations, which is `seed_builtins`' half and
    // is not what is under test here.
    on.state_skills()
        .seed_builtins_for(&here)
        .await
        .expect("the built-ins here");

    // **Nobody has been offered anything yet**, which is what a release
    // carrying a new built-in looks like. Cleared for both organisations, so
    // the assertion below is about the sweep rather than about what
    // `furnish` already did for the one it created.
    for table in [
        "DELETE FROM skill_defaults",
        "DELETE FROM org_settings WHERE key LIKE 'offered_builtin:%'",
    ] {
        sqlx::query(table)
            .execute(&plain)
            .await
            .unwrap_or_else(|e| panic!("{table}: {e}"));
    }
    let offered = |org: String| {
        let plain = plain.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM skill_defaults sd JOIN skills k ON k.id = sd.skill_id \
                   WHERE k.org_id = $1 AND k.path <@ 'd.firetower'::ltree",
            )
            .bind(org)
            .fetch_one(&plain)
            .await
            .expect("counting what is turned on")
        }
    };
    assert_eq!(
        offered(on.here.clone()).await,
        0,
        "the premise: nothing is offered here"
    );
    assert_eq!(offered(theirs.clone()).await, 0, "nor next door");

    // The sweep a boot runs.
    let touched = on
        .state_skills()
        .offer_builtins_everywhere(&on.accounts)
        .await
        .expect("the sweep");
    assert_eq!(
        touched, 2,
        "the sweep reached {touched} organisation(s) and this deployment holds two"
    );

    let ours = offered(on.here.clone()).await;
    assert!(
        ours > 0,
        "the sweep offered nothing in the installation's own organisation, so \
         the assertion below is not about the second one"
    );
    assert_eq!(
        offered(theirs).await,
        ours,
        "the organisation created through the supported path was offered \
         fewer built-ins than the installation's own. Its people would find \
         the defaults missing with the skills sitting in their library"
    );
}

// ── the limitation this made reachable, now closed ───────────────────

/// **A second organisation stores a credential and reads it back, through the
/// supported path.** This is the test the vault-keying ticket exists for.
///
/// It replaces `a_second_organisation_cannot_hold_a_credential_yet`, which
/// asserted the opposite and said on the line that whoever fixed it should
/// delete it. What it held was this: `Vault::put` opened its transaction from
/// `self.pool` — the *installation's* handle — while `secrets` carries
/// `org_id` and the `org_isolation` policy, so an insert naming a second
/// organisation was refused by the `WITH CHECK`. No git token, no agent
/// credential, nothing. Somebody could create an organisation, invite its
/// administrator, sign them in and watch the switcher draw it, and the first
/// useful thing they tried would fail.
///
/// `AppState::acting_in` still does not key `vault`, and that is still right —
/// the organisation belongs on the `Key`, not on the component. What changed
/// is that the statements use it: `Vault::keyed` opens each one from the
/// organisation already in hand.
///
/// **Three things, and the order matters.** The write has to land; the value
/// has to come back out, because a write that stored an unopenable row would
/// satisfy the first half; and the installation's own organisation has to keep
/// working beside it, which is what makes this a claim about the second
/// organisation rather than about a vault that now accepts anything.
#[tokio::test]
async fn a_second_organisation_can_hold_a_credential() {
    let on = provisioning_on().await;
    let (_, made) = on.ask(Some(CREDENTIAL), Fixture::acme()).await;
    let theirs = crate::org::Org::resolved(made["organization"]["id"].as_str().expect("an id"));
    let who = made["administrator"]["id"]
        .as_str()
        .expect("an id")
        .to_string();

    // The vault the process holds, which is what `acting_in` hands a handler
    // — unmoved, by design, and guarded like every handle in the product.
    let vault = std::sync::Arc::new(crate::vault::Vault::new(
        on.db.pool().clone(),
        crate::vault::crypto::RootKey::generate(),
    ));

    vault
        .put(
            crate::vault::Key::of(&theirs, "git", "github", &who),
            "gho_next_doors_token",
            "a test",
        )
        .await
        .expect(
            "a second organisation has to be able to store a credential. A \
             `Configuration` error here is the guard refusing a statement \
             whose organisation it could not work out, which is `Vault` back \
             on `self.pool`",
        );

    // **And it reads back.** The half a refused-write assertion could never
    // reach: the organisation is in the AEAD associated data of a row written
    // under `SealedWith::WithOrg`, so a value that comes back out is proof the
    // write and the read agreed about whose organisation it is.
    assert_eq!(
        vault
            .get(
                crate::vault::Key::of(&theirs, "git", "github", &who),
                "a test",
            )
            .await
            .expect("reading the second organisation's credential")
            .as_deref()
            .map(String::as_str),
        Some("gho_next_doors_token"),
        "the second organisation's credential stored and then would not open"
    );

    // **The control, and it is what makes this a claim about the second
    // organisation rather than about the vault accepting anything.** The same
    // call for the installation's own organisation, through the same handle.
    let here = crate::org::Org::resolved(on.here.clone());
    let admin: String = sqlx::query_scalar("SELECT id FROM users WHERE username = 'admin'")
        .fetch_one(&on.db.pool().unguarded())
        .await
        .expect("the installation's own administrator");
    vault
        .put(
            crate::vault::Key::of(&here, "git", "github", &admin),
            "gho_our_own_token",
            "a test",
        )
        .await
        .expect("the installation's own organisation can hold a credential");

    // And the two are two rows holding two values, not one that changed its
    // mind. Counted across organisations, which is what neither of them may
    // do and so is asked from outside both layers.
    let rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM secrets WHERE scope = 'git' AND name = 'github'")
            .fetch_one(&on.db.pool().unguarded())
            .await
            .expect("counting what the vault holds");
    assert_eq!(
        rows, 2,
        "one credential per organisation. If this is 1, the second write \
         landed on the first organisation's row"
    );
    assert_eq!(
        vault
            .get(
                crate::vault::Key::of(&here, "git", "github", &admin),
                "a test",
            )
            .await
            .expect("reading our own")
            .as_deref()
            .map(String::as_str),
        Some("gho_our_own_token"),
        "the installation's own credential has to be its own value"
    );
}
