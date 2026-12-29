//! The door with no caller: a signed hostname, and whose organisation it is.
//!
//! **What this file is about, and why it is not `surfaces.rs`.** Every other
//! surface in this directory is reached by somebody — a bearer token, a
//! session, a membership — and the question is whether the query filters on
//! the organisation that person was entitled to. This one has **no
//! authenticated caller by design**. An artifact is served at
//! `<artifact>-<signature>.<domain>` and a preview at
//! `<session>-<port>-<signature>.<domain>`; the name is the credential,
//! because an `<img>` cannot carry an `Authorization` header and a dev
//! server's hot-reload socket cannot be taught to. So none of the five
//! resolution sources in `crate::org` could answer it, and `preview_first`
//! did the only thing left: it used the **process's** state, whose `Db` is
//! keyed to the installation's organisation.
//!
//! On a self-hosted Firetower that is right by coincidence — there is one
//! organisation, so every organisation-shaped answer is the same answer. On
//! `cloud.usefiretower.com` it was right for the installation's own
//! organisation and wrong for every customer: `artifact_current` was filtered
//! by `org_isolation` to an organisation the row is not in, returned
//! `Ok(None)`, and `artifact::serve` reported that as **"That artifact is not
//! here any more."** The customer's agent published successfully — the API
//! runs under `Acting` and was never broken — and then the door could not see
//! what it had just written.
//!
//! ## The three doors, which must not diverge
//!
//! | | |
//! |---|---|
//! | the artifact hostname | [`artifact::serve`] |
//! | the preview hostname | [`preview::proxy::serve`] |
//! | the poster path | [`artifact::serve_poster`] |
//!
//! They are one credential scheme and three handlers, which is precisely the
//! shape that produced `ab69f98d` (a paywall on the HTTP door and not the
//! delegate door) and PR #833 (a filter on the websocket and not on the SSE
//! endpoint). So all three are asserted here, next door and at home, rather
//! than the one the ticket came in about.
//!
//! ## The rule this fixture is written to
//!
//! > A fixture for a test about mechanism X must not reach for a path that
//! > switches X off. If the only convenient setup does, the test needs a
//! > *control* that proves the mechanism was live when the assertion ran.
//!
//! Mechanism X here is **resolution from the signed name**. So:
//!
//! - **the state is never keyed by the fixture.** [`Standing::state`] is
//!   built exactly as `crate::serve` builds it — installation-keyed
//!   components, `Names::from_vault` with the installation's organisation —
//!   and every assertion goes in through the real handler. A fixture that
//!   handed over a state somebody had already moved would be testing itself;
//! - **every hostname is minted by `Names`**, never assembled by hand, so
//!   what is asked is the address the product hands a browser;
//! - **the controls are positive and they are the point.** A fix that threw
//!   the guard away entirely — read everything unguarded — passes every
//!   "next door is served" assertion here. [`the_installations_own_artifact_is_still_served`]
//!   and [`a_hostname_nobody_signed_is_refused`] are what it fails;
//! - **the artifacts are published through `Db::publish_artifact`**, the
//!   method `POST /api/v1/sessions/{id}/artifacts` calls, so the rows are the
//!   rows production writes.
//!
//! ## And the self-hoster
//!
//! [`a_single_organisation_installation_is_unchanged`] stands up an
//! installation with exactly one organisation — no neighbour, nothing planted
//! beside it — and walks all three doors. It is the hardest standing
//! constraint on this programme and the cheapest one to break with a change
//! that only ever gets exercised against two.

use crate::accounts::Accounts;
use crate::artifact;
use crate::auth::Policy;
use crate::db::Db;
use crate::org::Org;
use crate::preview::{self, Names};
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use ft_core::{ArtifactId, HostId, SessionId, WorkspaceSize};

/// What the organisation next door is called, and who administers it.
const NEXT_DOOR_NAME: &str = "Next Door";
const ADMIN_NEXT_DOOR: &str = "admin.next-door";
const ADMIN_NEXT_DOOR_ADDRESS: &str = "admin@next-door.test";

/// What each organisation's page says, so a leak names itself rather than
/// being inferred from a status code.
const PAGE_HERE: &str = "<!doctype html><title>Here</title><p>the installation's own page";
const PAGE_NEXT_DOOR: &str = "<!doctype html><title>Next door</title><p>a customer's page";

/// The domain the fixture signs for.
///
/// Named rather than read from `FIRETOWER_PREVIEW_DOMAIN`, for
/// `Names::for_org`'s reason: the suite runs beside itself and an environment
/// variable is the half a test cannot hold still.
const DOMAIN: &str = "localhost";

/// One organisation's artifact, session and machine, as the product makes
/// them.
struct Tenant {
    org: Org,
    /// Keyed to `org`. The fixture's own handle for planting and for reading
    /// back — never the one an assertion goes through.
    db: Db,
    admin: String,
    artifact: ArtifactId,
    session: SessionId,
}

/// One installation, and whatever is standing beside it.
struct Standing {
    /// The state the **process** holds: installation-keyed components and a
    /// `Names` derived for the installation's organisation, which is what
    /// `crate::serve` builds and what the door is handed.
    ///
    /// Deliberately not keyed. The whole subject of this file is what the
    /// door does with it.
    state: crate::AppState,
    /// What signs and checks a hostname — the same key the state holds, so a
    /// name minted here is a name the door will verify.
    names: Names,
    /// The installation's own organisation.
    here: Tenant,
    /// The customer, when there is one.
    next_door: Option<Tenant>,
}

impl Standing {
    /// An installation with a second organisation beside it: the deployment
    /// every cloud customer is on.
    async fn with_a_customer() -> Self {
        Self::built(true).await
    }

    /// An installation with one organisation and nothing else: every
    /// self-hoster there is.
    async fn self_hosted() -> Self {
        Self::built(false).await
    }

    async fn built(with_a_neighbour: bool) -> Self {
        let (db, admin) = Db::open_for_test_owned()
            .await
            .expect("a test database with an installation in it");
        let here_org = Org::resolved(db.org().await.expect("the installation's organisation"));

        let vault = std::sync::Arc::new(crate::vault::Vault::new(
            db.pool().clone(),
            crate::vault::crypto::RootKey::generate(),
        ));

        // What start-up does, verbatim: one key, derived for the
        // installation's organisation, because at start-up there is no other
        // answer. See `preview::Names::from_vault`.
        let names = Names::for_org(&vault, &here_org, DOMAIN);

        let here = Tenant::planted(&db, here_org.clone(), admin, "here", PAGE_HERE).await;

        // **Through the supported path**, like `resolution.rs` and
        // `surfaces.rs`: `Accounts::create_organization` is what
        // `POST /api/v1/organizations` calls, so the organisation beside the
        // installation's own has the rows a real one has. It turns the guard
        // off itself — the organisation does not exist when its transaction
        // opens — which is argued on the method.
        let next_door = match with_a_neighbour {
            false => None,
            true => {
                let made = Accounts::new(db.pool().unguarded())
                    .create_organization(NEXT_DOOR_NAME, ADMIN_NEXT_DOOR, ADMIN_NEXT_DOOR_ADDRESS)
                    .await
                    .expect("a second organisation, through the supported path");
                let org = Org::resolved(made.organization.id.as_str());
                let admin = made.administrator.id.as_str().to_string();
                Some(Tenant::planted(&db, org, admin, "next-door", PAGE_NEXT_DOOR).await)
            }
        };

        let state = crate::AppState {
            paywall: Default::default(),
            seats: Default::default(),
            provisioning: Default::default(),
            billing: Default::default(),
            invitations: crate::invitations::Invitations::new(db.pool().clone()),
            names: names.clone(),
            updates: crate::updates::Updates::new(db.pool().clone()),
            policy: Policy::signing_in(),
            sign_in: crate::auth::SignIn::new(Policy::signing_in(), db.pool().clone()),
            access: crate::access::Access::new(db.pool().clone()),
            skills: crate::skills::Skills::new(db.pool().clone()),
            roles: crate::roles::Roles::new(db.pool().clone()),
            agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
            projects: crate::projects::Projects::new(db.pool().clone()),
            environments: crate::environments::Environments::new(db.pool().clone()),
            limits: crate::limits::Limits::new(db.pool().clone()),
            connections: crate::providers::Connections::opened(db.pool().clone())
                .await
                .expect("the git hosts"),
            accounts: Accounts::new(db.pool().clone()),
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
            public_url: "http://localhost".into(),
            api_url: "http://localhost".into(),
            machines: None,
            selling: None,
            google: None,
        };

        let standing = Standing {
            state,
            names,
            here,
            next_door,
        };
        standing.audit().await;
        standing
    }

    /// Count what was planted, outside both the filter and the guard, and
    /// refuse to run if any of it is missing.
    ///
    /// `World::audit`'s reason: several assertions below are negatives, and a
    /// negative passes against an empty table. Straight at the pool, because
    /// a scoped count would be asking the mechanism under test whether it
    /// worked.
    async fn audit(&self) {
        let plain = self.state.db.pool().unguarded();
        for tenant in self.tenants() {
            let (org, body): (String, Vec<u8>) = sqlx::query_as(
                "SELECT a.org_id, f.body
                   FROM artifacts a
                   JOIN artifact_versions v ON v.id = a.current_version_id
                   JOIN artifact_files f ON f.version_id = v.id AND f.path = v.entry
                  WHERE a.id = $1",
            )
            .bind(tenant.artifact.as_str())
            .fetch_one(&plain)
            .await
            .unwrap_or_else(|e| {
                panic!(
                    "{} has no published artifact to be refused: {e}",
                    tenant.org
                )
            });
            assert_eq!(
                org,
                tenant.org.as_str(),
                "the artifact planted for {} is filed in {org}, so an assertion \
                 about which organisation the door resolves proves nothing",
                tenant.org
            );
            assert!(
                !body.is_empty(),
                "{}'s page has no bytes, so 'it was served' could pass on an \
                 empty response",
                tenant.org
            );

            let session_org: String =
                sqlx::query_scalar("SELECT org_id FROM sessions WHERE id = $1")
                    .bind(tenant.session.as_str())
                    .fetch_one(&plain)
                    .await
                    .unwrap_or_else(|e| panic!("{} has no session: {e}", tenant.org));
            assert_eq!(
                session_org,
                tenant.org.as_str(),
                "the session planted for {} is filed in {session_org}",
                tenant.org
            );
        }

        // And the premise of the whole file: the state the door is handed is
        // keyed to the installation's organisation and to nothing else.
        assert_eq!(
            self.state
                .db
                .scoped()
                .await
                .expect("the installation's organisation")
                .org_id(),
            self.here.org.as_str(),
            "the fixture handed the door a state somebody had already moved, \
             which is the one thing it must not do"
        );
    }

    fn tenants(&self) -> Vec<&Tenant> {
        let mut all = vec![&self.here];
        all.extend(self.next_door.as_ref());
        all
    }

    fn customer(&self) -> &Tenant {
        self.next_door
            .as_ref()
            .expect("this fixture was built with a customer")
    }

    /// Knock on the door exactly as a browser does: a `Host` header and
    /// nothing else. No token, no cookie, no principal — there is none to
    /// have.
    async fn knock(&self, host: &str, path: &str) -> (StatusCode, String) {
        let request = Request::builder()
            .uri(path)
            .header(header::HOST, host)
            .body(Body::empty())
            .expect("a request");

        let response = crate::door_for_test(self.state.clone(), request).await;
        read(response).await
    }

    /// The same, for the poster path, which is on the interface's own origin
    /// rather than on a hostname of its own.
    async fn poster(&self, path: &str) -> (StatusCode, String) {
        let Some(artifact) = self.names.poster_of(path) else {
            return (StatusCode::NOT_FOUND, String::new());
        };
        let request = Request::builder()
            .uri(path)
            .body(Body::empty())
            .expect("a request");
        read(artifact::serve_poster(self.state.clone(), artifact, request).await).await
    }
}

/// A response, as something assertions can be written about.
async fn read(response: axum::response::Response) -> (StatusCode, String) {
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("a body");
    (status, String::from_utf8_lossy(&body).to_string())
}

impl Tenant {
    /// One organisation with a page published and a session running in it.
    async fn planted(db: &Db, org: Org, admin: String, slug: &str, page: &str) -> Self {
        let db = db.as_org(org.clone());

        let host = db
            .ensure_test_host("box", &admin)
            .await
            .unwrap_or_else(|e| panic!("a machine in {org}: {e}"));

        let session = SessionId::new();
        db.insert_session(
            &session,
            &HostId::from_stored(host.id.as_str().to_string()),
            &admin,
            Some("acme/web"),
            "A run",
            "do it",
            Some("main"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            Some("a run"),
        )
        .await
        .unwrap_or_else(|e| panic!("a session in {org}: {e}"));

        // **The product's own publish**, which is what the owner's agent
        // reached and what worked: the API is under `Acting` and was never
        // the broken half.
        let (artifact, version) = db
            .publish_artifact(
                &admin,
                org.as_str(),
                slug,
                "A page",
                "index.html",
                &[(
                    "index.html".to_string(),
                    "text/html; charset=utf-8".to_string(),
                    page.as_bytes().to_vec(),
                )],
                Some(session.as_str()),
                Some("a run"),
            )
            .await
            .unwrap_or_else(|e| panic!("publishing into {org}: {e}"));
        assert_eq!(version, 1, "the fixture's publish in {org} minted nothing");

        Self {
            org,
            db,
            admin,
            artifact,
            session,
        }
    }
}

// ── the customer's bug ────────────────────────────────────────────────

/// **The assertion this ticket exists for.**
///
/// An artifact belonging to the organisation next door, asked for at the
/// hostname the product hands out for it, and served. Before the fix this is
/// a 404 reading "That artifact is not here any more." about a row that is
/// sitting in `artifacts` with its bytes beside it.
#[tokio::test]
async fn an_artifact_next_door_is_served_at_its_signed_hostname() {
    let it = Standing::with_a_customer().await;
    let theirs = it.customer();

    let (status, body) = it
        .knock(&it.names.artifact_host(&theirs.artifact), "/")
        .await;

    assert_eq!(
        status,
        StatusCode::OK,
        "a customer's artifact answered {status} at its own signed hostname. \
         The row is there — the fixture counts it unguarded before this runs — \
         so this is the door resolving the wrong organisation.\n\n{body}"
    );
    assert!(
        body.contains("a customer's page"),
        "the customer's hostname served something that is not their page:\n{body}"
    );
}

/// The control, and the reason it is not optional: a "fix" that dropped the
/// guard and read every organisation's artifacts unguarded passes the test
/// above and this one. It is [`a_hostname_nobody_signed_is_refused`] and
/// [`asking_by_id_without_a_signature_reaches_nothing`] that such a build
/// fails — but this one is what catches a fix that re-keys to the *wrong*
/// organisation and happens to be right next door.
#[tokio::test]
async fn the_installations_own_artifact_is_still_served() {
    let it = Standing::with_a_customer().await;

    let (status, body) = it
        .knock(&it.names.artifact_host(&it.here.artifact), "/")
        .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body.contains("the installation's own page"),
        "the installation's own hostname served something else:\n{body}"
    );
    assert!(
        !body.contains("a customer's page"),
        "the installation's hostname served the customer's page:\n{body}"
    );
}

/// The other half of the same door. A preview is a live port rather than
/// stored bytes, so there is no worker here to answer — what is asserted is
/// the step that was broken: whether `Db::session` found the session at all.
///
/// Before the fix the customer's running session reads as torn down, which is
/// the `Ok`-with-zero-rows shape again: `sessions` carries `org_id`, the
/// scoped read is held to the installation's organisation, and an empty
/// result is reported as "it has ended".
#[tokio::test]
async fn a_preview_next_door_resolves_its_session() {
    let it = Standing::with_a_customer().await;
    let theirs = it.customer();

    let preview = preview::Preview {
        session: theirs.session.clone(),
        port: 3000,
    };
    let (_, body) = it.knock(&it.names.host(&preview), "/").await;

    assert!(
        !body.contains("has been torn down"),
        "a customer's running session reads as torn down at its own preview \
         hostname, which is the scoped lookup being held to the wrong \
         organisation:\n{body}"
    );

    // The control, said the same way: the installation's own session gets no
    // further than the customer's does. Neither can reach a port — there is
    // no worker in this fixture — so what both must agree on is having got
    // past the lookup.
    let ours = preview::Preview {
        session: it.here.session.clone(),
        port: 3000,
    };
    let (_, here) = it.knock(&it.names.host(&ours), "/").await;
    assert!(
        !here.contains("has been torn down"),
        "the installation's own preview regressed:\n{here}"
    );
}

/// And the third door, which is a path rather than a hostname and is read by
/// an `<img>` that cannot carry a token.
///
/// `artifact_poster` joins `artifacts`, so it carries the policy and had the
/// defect: a customer's library drew a placeholder for every tile that had a
/// picture.
#[tokio::test]
async fn a_poster_next_door_is_served() {
    let it = Standing::with_a_customer().await;
    let theirs = it.customer();

    // A picture for each, written through the product's own setter on a
    // handle keyed to its own organisation.
    for tenant in it.tenants() {
        let version: String =
            sqlx::query_scalar("SELECT current_version_id FROM artifacts WHERE id = $1")
                .bind(tenant.artifact.as_str())
                .fetch_one(&it.state.db.pool().unguarded())
                .await
                .expect("the current version");
        assert!(
            tenant
                .db
                .set_artifact_poster(&version, b"not really a png")
                .await
                .expect("keeping a picture"),
            "{}'s poster did not land, so the assertion below proves nothing",
            tenant.org
        );
    }

    let (status, _) = it.poster(&it.names.poster_path(&theirs.artifact)).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a customer's poster answered {status} at its own signed path"
    );

    let (status, _) = it.poster(&it.names.poster_path(&it.here.artifact)).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the installation's own poster regressed"
    );
}

// ── and what must still be refused ────────────────────────────────────

/// **The signature is the credential, and resolving an organisation must not
/// have become a second way in.**
///
/// Three shapes, each of which would be a way to read somebody's artifact
/// without having been given its address: a signature nobody minted, a real
/// signature moved onto another artifact's id, and the installation's own
/// name pointed at the customer's artifact.
#[tokio::test]
async fn a_hostname_nobody_signed_is_refused() {
    let it = Standing::with_a_customer().await;
    let theirs = it.customer();
    let label = theirs
        .artifact
        .as_str()
        .strip_prefix("ar_")
        .expect("an artifact id");

    // **The control, first.** Every assertion below is a negative, and a
    // negative passes on a build where this artifact is unreachable by any
    // route at all — which is what the door did before this ticket. So the
    // signed name is asked first and has to work; only then does a refusal
    // below mean the signature was what refused it.
    let (status, body) = it
        .knock(&it.names.artifact_host(&theirs.artifact), "/")
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("a customer's page"), "{body}");

    // Invented outright.
    let (status, body) = it
        .knock(&format!("{label}-aaaaaaaaaaaaaaaa.{DOMAIN}"), "/")
        .await;
    assert_ne!(
        status,
        StatusCode::OK,
        "a hostname with an invented signature served a customer's artifact:\n{body}"
    );
    assert!(
        !body.contains("a customer's page"),
        "an invented signature reached the page:\n{body}"
    );

    // A signature that is real — minted for the installation's own artifact —
    // pasted onto the customer's id. The id is inside what was signed, so
    // this must not verify.
    let ours = it.names.artifact_host(&it.here.artifact);
    let lifted = ours
        .split('.')
        .next()
        .expect("a label")
        .rsplit_once('-')
        .expect("a signature")
        .1
        .to_string();
    let (status, body) = it.knock(&format!("{label}-{lifted}.{DOMAIN}"), "/").await;
    assert_ne!(
        status,
        StatusCode::OK,
        "a signature minted for one artifact opened another:\n{body}"
    );
    assert!(!body.contains("a customer's page"), "{body}");

    // And the poster path, which is a different parser on the same key.
    let forged = format!("{}{label}-aaaaaaaaaaaaaaaa.png", preview::POSTER_PREFIX);
    let (status, _) = it.poster(&forged).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a forged poster path reached a customer's picture"
    );
}

/// **Resolving the organisation from the id did not become a way to ask for
/// an artifact by id.**
///
/// The naive shape of this fix is an unguarded read reached from anywhere,
/// and the thing that would make it a cross-tenant hole is a door that calls
/// it without a signature. There is no such door: the artifact id put in
/// front of the control plane on its own origin, as a path, is not an
/// artifact request at all — it falls through to the rest of the router,
/// which is behind the authentication gate.
#[tokio::test]
async fn asking_by_id_without_a_signature_reaches_nothing() {
    let it = Standing::with_a_customer().await;
    let theirs = it.customer();

    // The control, for the reason given one test up: this artifact is
    // reachable, so "these paths did not reach it" is about the paths.
    let (status, body) = it
        .knock(&it.names.artifact_host(&theirs.artifact), "/")
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("a customer's page"), "{body}");

    for path in [
        format!("/{}", theirs.artifact.as_str()),
        format!("/api/v1/artifacts/{}", theirs.artifact.as_str()),
        format!("/{}/index.html", theirs.artifact.as_str()),
    ] {
        let (_, body) = it.knock(DOMAIN, &path).await;
        assert!(
            !body.contains("a customer's page"),
            "{path} on the interface's own origin reached a customer's \
             artifact:\n{body}"
        );
    }

    // And the hostname shape with the signature simply removed, which is the
    // closest thing to "ask by id" the door has.
    let label = theirs
        .artifact
        .as_str()
        .strip_prefix("ar_")
        .expect("an artifact id");
    let (_, body) = it.knock(&format!("{label}.{DOMAIN}"), "/").await;
    assert!(
        !body.contains("a customer's page"),
        "an unsigned hostname reached a customer's artifact:\n{body}"
    );
}

/// An address signed by another installation is still nothing here.
///
/// The key is derived from this installation's root key, so this is the
/// property `another_installation_cannot_sign_ours` asserts on `Names` —
/// repeated through the door, because what the door does with a name it
/// cannot resolve is where that property is spent.
#[tokio::test]
async fn a_name_from_another_installation_is_refused() {
    let it = Standing::with_a_customer().await;
    let theirs = it.customer();

    // The control: this installation's own name for the same artifact works,
    // so what is refused below is the key and not the artifact.
    let (status, body) = it
        .knock(&it.names.artifact_host(&theirs.artifact), "/")
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let elsewhere = Names::new([9u8; 32], DOMAIN);
    let (status, body) = it
        .knock(&elsewhere.artifact_host(&theirs.artifact), "/")
        .await;

    assert_ne!(status, StatusCode::OK, "{body}");
    assert!(!body.contains("a customer's page"), "{body}");
}

// ── the self-hoster ───────────────────────────────────────────────────

/// **No regression for self-hosters**, which is the hardest standing
/// constraint on this programme and the one a two-organisation fixture is
/// least able to see.
///
/// One installation, one organisation, nothing planted beside it — so the
/// organisation the door resolves and the organisation the process was keyed
/// to are the same value, and a change that quietly depended on them
/// differing would show up here and nowhere else. All three doors, because
/// the way to break a self-hoster is to fix two of them.
#[tokio::test]
async fn a_single_organisation_installation_is_unchanged() {
    let it = Standing::self_hosted().await;
    assert!(
        it.next_door.is_none(),
        "this test is about an installation with no neighbour"
    );

    let (status, body) = it
        .knock(&it.names.artifact_host(&it.here.artifact), "/")
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("the installation's own page"), "{body}");

    let version: String =
        sqlx::query_scalar("SELECT current_version_id FROM artifacts WHERE id = $1")
            .bind(it.here.artifact.as_str())
            .fetch_one(&it.state.db.pool().unguarded())
            .await
            .expect("the current version");
    assert!(it
        .here
        .db
        .set_artifact_poster(&version, b"not really a png")
        .await
        .expect("keeping a picture"));
    let (status, _) = it.poster(&it.names.poster_path(&it.here.artifact)).await;
    assert_eq!(status, StatusCode::OK, "a self-hoster's poster");

    let preview = preview::Preview {
        session: it.here.session.clone(),
        port: 3000,
    };
    let (_, body) = it.knock(&it.names.host(&preview), "/").await;
    assert!(
        !body.contains("has been torn down"),
        "a self-hoster's running session reads as torn down:\n{body}"
    );

    // And the refusals, which a self-hoster depends on just as much: one
    // organisation is not no organisation.
    let label = it
        .here
        .artifact
        .as_str()
        .strip_prefix("ar_")
        .expect("an artifact id");
    let (status, body) = it
        .knock(&format!("{label}-aaaaaaaaaaaaaaaa.{DOMAIN}"), "/")
        .await;
    assert_ne!(status, StatusCode::OK, "{body}");
    assert!(!body.contains("the installation's own page"), "{body}");
}

// ── the control on the control ────────────────────────────────────────

/// The fixture's own premise, asserted rather than assumed: the two
/// organisations are different, and the door was handed the installation's.
///
/// `rls.rs`'s third guard, in miniature. Every assertion above would pass on
/// a build where both tenants turned out to be the same organisation, and
/// that is exactly the shape a fixture produces by accident.
#[tokio::test]
async fn the_two_organisations_are_two() {
    let it = Standing::with_a_customer().await;
    let theirs = it.customer();

    assert_ne!(
        it.here.org.as_str(),
        theirs.org.as_str(),
        "the fixture planted both artifacts in one organisation"
    );
    assert_ne!(
        it.here.artifact.as_str(),
        theirs.artifact.as_str(),
        "both tenants were given the same artifact"
    );
    assert_ne!(it.here.admin, theirs.admin);

    // And the thing that makes this the *installation's* bug rather than a
    // general one: a `Db` keyed to the installation cannot see the row, which
    // is precisely what the door was doing.
    assert!(
        it.state
            .db
            .artifact_current(&theirs.artifact)
            .await
            .expect("a readable database")
            .is_none(),
        "the installation-keyed handle can see the customer's artifact, so \
         `org_isolation` is not applying and every assertion in this file is \
         about something else"
    );
    // The same handle, moved to the customer's organisation, does see it —
    // so the `None` above is the policy and not a missing row.
    assert!(
        it.state
            .db
            .as_org(theirs.org.clone())
            .artifact_current(&theirs.artifact)
            .await
            .expect("a readable database")
            .is_some(),
        "the customer's own handle cannot see their artifact either, so the \
         fixture never published one"
    );
}

// ── the key, which is still the process's ─────────────────────────────

/// **Minting and verifying use the same key, and that is the seam a
/// per-organisation key has to move.**
///
/// `preview::Names::from_vault` derives for an organisation, and
/// `surfaces.rs`'s `signing_keys` block proves two organisations get two
/// signers. What neither says is which organisation the *running product*
/// derives for, and the answer is: one, the installation's.
/// `AppState::acting_in` clones `names` rather than re-deriving it, so a
/// handler acting for a customer mints with the installation's key — and
/// `preview_first`, which has only a hostname and no caller to resolve an
/// organisation from, verifies with the same one. They agree, which is why
/// signing has never been the broken half.
///
/// This test is here so that the agreement is pinned rather than incidental.
/// A per-organisation key means changing both sides in one commit: move
/// minting alone and every address 404s; move verification alone and it 404s
/// the other way. Either half on its own reddens this.
///
/// **It deliberately asserts the present behaviour rather than the wanted
/// one.** Making the key genuinely per-organisation is not this ticket — see
/// `preview::Names::from_vault`, which carries the reasoning — and a test
/// written for behaviour that does not exist would be `#[ignore]`d and
/// forgotten.
#[tokio::test]
async fn the_address_a_handler_mints_is_the_address_this_door_verifies() {
    let it = Standing::with_a_customer().await;
    let theirs = it.customer();

    // The state a handler is given: `Acting` resolves the caller's
    // organisation and hands over `acting_in`'s copy. This is what
    // `api::artifacts::present` builds an address from.
    let handling = it.state.acting_in(&theirs.org);
    let minted = handling.names.artifact_url("http", None, &theirs.artifact);
    let authority = minted
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();

    let (status, body) = it.knock(&authority, "/").await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the address a handler acting for this customer minted does not \
         verify at the door that serves it. Minting and verification have to \
         move together — see `preview::Names::from_vault`.\n\n{body}"
    );
    assert!(body.contains("a customer's page"), "{body}");

    // And the fact underneath it, said plainly: the key did not move when the
    // state did.
    assert_eq!(
        handling.names.artifact_host(&theirs.artifact),
        it.state.names.artifact_host(&theirs.artifact),
        "`acting_in` has started re-deriving `names`. That is the change this \
         test exists to catch: the door verifies with the installation's key \
         and cannot pick another without resolving the organisation before \
         the signature, which is the order `org::of_artifact` depends on"
    );
}
