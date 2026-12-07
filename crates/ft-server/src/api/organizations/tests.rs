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
        provisioning,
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
    };

    // `dev: true`, so the router does not try to serve an interface bundle
    // this test has not built. Nothing below reaches a static file.
    let app = crate::build_router(state, true, policy, accounts.clone());

    Fixture {
        app,
        db,
        accounts,
        here,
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
        let mut request = Request::builder()
            .method("POST")
            .uri("/api/v1/organizations")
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
        assert_eq!(status, StatusCode::OK, "GET {path}: {bytes:?}");
        serde_json::from_slice(&bytes).expect("a JSON body")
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
        .create_user(&org, "ana", "ana@westlabs.com", "member")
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
        .create_user(&org, "ana", "ana@westlabs.com", "member")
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
        .create_user(&org, "ana", "ana@westlabs.com", "admin")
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

/// **Creating one is the only thing on this path, and it has to stay that
/// way.**
///
/// `auth::require`'s holes are exact *paths* and say nothing about methods,
/// so every operation on `/api/v1/organizations` is outside the gate — this
/// one deliberately, and any future one by accident. A `GET` added here to
/// list organisations would be an unauthenticated read of every tenant on the
/// deployment, and nothing on the line would say so.
///
/// Asked of the **serialised** document rather than of utoipa's own types,
/// because that is what both clients are generated from and what a reviewer
/// reads. The control is that the path is there at all — without it this
/// would pass for a build where the route was never registered, which is
/// exactly how the first version of this test failed: it asked
/// `ApiDoc::openapi()`, whose `paths` are **empty**. The paths come from the
/// router — `bin/gen-openapi.rs` merges `router().split_for_parts().1` into
/// the derived document, and this takes the same half from the same place.
#[test]
fn creating_one_is_the_only_operation_on_a_path_that_is_outside_the_gate() {
    let (_, api) = crate::api::router().split_for_parts();
    let doc = serde_json::to_value(api).expect("the contract");
    let path = doc["paths"]["/api/v1/organizations"]
        .as_object()
        .expect("the path is in the contract, or nothing here is about anything");

    // Everything on a path item that is not an operation. From the
    // specification rather than from what happens to be there, so a key
    // utoipa starts emitting does not read as a method.
    const NOT_A_METHOD: &[&str] = &["summary", "description", "servers", "parameters", "$ref"];
    let mut methods: Vec<&str> = path
        .keys()
        .map(String::as_str)
        .filter(|k| !NOT_A_METHOD.contains(k))
        .collect();
    methods.sort_unstable();
    assert_eq!(
        methods,
        vec!["post"],
        "`/api/v1/organizations` carries {methods:?}. `auth::require` lets \
         *every* method on this path past the gate, because its holes are \
         paths — so a second operation here answers with no session and no \
         principal. A `GET` listing organisations would be an \
         unauthenticated read of every tenant on the deployment. If one \
         belongs, it needs its own path or the gate needs to learn about \
         methods; either way it is a decision rather than a line in a router"
    );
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
/// Fixtures are excluded by the crate's own convention: everything from
/// `mod tests {` down is test code, and the files that are test modules
/// *entire* are listed, so a product call site added to one of them still
/// counts.
#[test]
fn creating_an_organisation_has_one_product_call_site() {
    /// Files that are `#[cfg(test)]` in their entirety, so there is no line
    /// where their product code stops. `isolation/` is gated in `lib.rs`;
    /// the two `tests.rs` files are test modules by their name.
    const FIXTURES: &[&str] = &[
        "api/execution_tests.rs",
        "api/invitations/tests.rs",
        "api/organizations/tests.rs",
        "isolation.rs",
        "isolation/resolution.rs",
        "isolation/rls.rs",
    ];
    const TESTS_START_AT: &str = "\nmod tests {";

    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found: std::collections::BTreeMap<String, usize> = Default::default();
    let mut stack = vec![src.clone()];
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
                .strip_prefix(&src)
                .expect("under src")
                .to_string_lossy()
                .replace('\\', "/");
            let body = std::fs::read_to_string(&path).expect("a source file");
            if FIXTURES.contains(&name.as_str()) {
                continue;
            }
            let product = match body.find(TESTS_START_AT) {
                Some(at) => &body[..at],
                None => body.as_str(),
            };
            // `.create_organization(` rather than the bare name, so the
            // definition in `accounts.rs` is not one of its own callers.
            let calls = product.matches(".create_organization(").count();
            if calls > 0 {
                found.insert(name, calls);
            }
        }
    }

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
