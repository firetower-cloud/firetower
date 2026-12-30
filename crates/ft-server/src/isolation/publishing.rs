//! **Getting an artifact out of a session next door**, which is the step
//! before the door `door.rs` is about.
//!
//! `48fc36e8` fixed the door that *serves* an artifact. It did not fix this,
//! and the owner of `cloud.usefiretower.com` still saw nothing: an artifact
//! that is never listed and never published never reaches a door.
//!
//! **What the client does, because the worker-side tool is not built.**
//! `Workbench.tsx` polls `GET /api/v1/sessions/{id}/artifacts` every three
//! seconds, and for every folder whose fingerprint it has not seen it calls
//! `POST /api/v1/sessions/{id}/artifacts`. So the whole feature is two
//! handlers, and both of them reach a worker through
//! [`crate::fleet::Fleet::list_files`].
//!
//! Both are asked here, through the shipped router, with the shipped gate in
//! front of them, for a session in the organisation next door — and for one
//! in the installation's own, which is the arrangement that works and
//! therefore the control that says the fixture is capable of passing at all.
//!
//! ## The rule this fixture is written to
//!
//! > A fixture for a test about mechanism X must not reach for a path that
//! > switches X off. If the only convenient setup does, the test needs a
//! > *control* that proves the mechanism was live when the assertion ran.
//!
//! Mechanism X is **which organisation a request's components are keyed
//! to**. So:
//!
//! - the state is the one a process holds — installation-keyed components,
//!   never `acting_in`'d by the fixture. `crate::api::Acting` is what moves
//!   it, from a `Principal` the shipped gate resolved from a bearer token;
//! - one person is a member of both organisations and the *same token* is
//!   switched between them, so the only difference between the two halves of
//!   every test below is `user_sessions.current_org_id`;
//! - the worker is the same stand-in in both, serving the same bytes, so a
//!   difference in the answer cannot come from the machine;
//! - [`the_installations_own_session_publishes`] is the positive control.
//!   Every assertion about the organisation next door would also pass
//!   against a build where publishing worked for nobody.

use crate::accounts::Accounts;
use crate::auth::Policy;
use crate::db::Db;
use crate::org::Org;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use ft_core::{HostId, SessionId, WorkspaceSize};

const NEXT_DOOR_NAME: &str = "Next Door";
const ADMIN_NEXT_DOOR: &str = "admin.next-door";
const ADMIN_NEXT_DOOR_ADDRESS: &str = "admin@next-door.test";

/// The folder the agent wrote, which is what both handlers are about.
const SLUG: &str = "the-mock-up";

/// What each organisation's page says, so a leak names itself rather than
/// being inferred from a status code.
const PAGE_HERE: &str = "<!doctype html><title>Here</title><p>the installation's own page";
const PAGE_NEXT_DOOR: &str = "<!doctype html><title>Next door</title><p>a customer's page";

/// One organisation, with a machine, a session, and a folder sitting in its
/// workspace waiting to be noticed.
struct Tenant {
    org: Org,
    /// The installation's own handle, unkeyed, so `db_for_test` can derive
    /// this organisation's from it at the one call site that needs one.
    installation: Db,
    session: SessionId,
    host: HostId,
    /// The directory the worker serves as this session's workspace. Held so
    /// it is not swept while the test is running.
    workspace: tempfile::TempDir,
    /// The worker on `host`, so a test can stage what it answers.
    worker: std::sync::OnceLock<std::sync::Arc<crate::forward::testing::Worker>>,
}

/// One installation with two organisations on it, and one person in both.
struct Standing {
    /// The state the **process** holds: installation-keyed components. The
    /// whole subject of this file is what a request does with it.
    state: crate::AppState,
    gate: crate::auth::Gate,
    accounts: Accounts,
    db: Db,
    here: Tenant,
    next_door: Tenant,
    /// The installation's own administrator, who is a member of **one**
    /// organisation. The person with no identity next door, which is what
    /// [`a_publish_that_cannot_be_filed_leaves_nothing_behind`] needs.
    stranger: String,
    /// Their session token, the way a browser holds one. Switched between
    /// the two organisations rather than reissued, so nothing but
    /// `current_org_id` differs.
    token: String,
}

impl Standing {
    async fn built() -> Self {
        let (db, admin) = Db::open_for_test_owned().await.expect("a test database");
        let accounts = Accounts::new(db.pool().clone());
        let here_org = Org::resolved(db.org().await.expect("the installation's organisation"));

        // Somebody in the installation's organisation, through the supported
        // path, so the membership trigger writes their membership of it.
        let (kevin, _password) = accounts
            .create_user(
                &here_org,
                "kevin",
                "kevin@here.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .expect("somebody here");

        // **And a password they chose**, through the method the first
        // sign-in calls. Without it `must_change_password` is true and the
        // gate refuses every request below with
        // `PasswordChangeRequired` — which is the right answer for somebody
        // whose password was chosen for them, and would make every
        // assertion in this file pass or fail for a reason that has nothing
        // to do with organisations.
        accounts
            .set_password(&here_org, &kevin.id, "a-password-they-chose")
            .await
            .expect("kevin's own password");

        // **Through the supported path**, like `resolution.rs` and
        // `door.rs`: `Accounts::create_organization` is the method
        // `POST /api/v1/organizations` calls, so what sits beside the
        // installation's own organisation has the rows a real one has.
        let plain = db.pool().unguarded();
        let made = Accounts::new(plain.clone())
            .create_organization(NEXT_DOOR_NAME, ADMIN_NEXT_DOOR, ADMIN_NEXT_DOOR_ADDRESS)
            .await
            .expect("a second organisation, through the supported path");
        let next_door_org = Org::resolved(made.organization.id.as_str());

        // Kevin's second membership and the identity beside it — the two
        // rows `invitations::seat` writes, planted for `resolution.rs`'
        // reason: what this file is about is publishing, and an invitation
        // would add a proven address and an acceptance to the fixture.
        crate::access::Access::provision_principal_on(
            &mut plain.acquire().await.expect("a connection"),
            &ft_core::OrgId::from_stored(next_door_org.as_str().to_string()),
            crate::access::Whose::PersonAlsoIn(&kevin.id),
            "kevin",
        )
        .await
        .expect("kevin's identity next door");
        let done = sqlx::query(
            "INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, 'member')",
        )
        .bind(kevin.id.as_str())
        .bind(next_door_org.as_str())
        .execute(&plain)
        .await
        .expect("a membership next door");
        assert_eq!(
            done.rows_affected(),
            1,
            "the second membership is the premise of every test in this file"
        );

        let here = Tenant::planted(&db, here_org.clone(), kevin.id.as_str(), PAGE_HERE).await;
        let next_door =
            Tenant::planted(&db, next_door_org, kevin.id.as_str(), PAGE_NEXT_DOOR).await;

        let token = accounts
            .open_session(&kevin.id, Some(&here_org))
            .await
            .expect("a session");

        let gate = crate::auth::Gate {
            paywall: Default::default(),
            policy: Policy::signing_in(),
            accounts: accounts.clone(),
        };

        let vault = std::sync::Arc::new(crate::vault::Vault::new(
            db.pool().clone(),
            crate::vault::crypto::RootKey::generate(),
        ));
        let state = crate::AppState {
            paywall: Default::default(),
            seats: Default::default(),
            provisioning: Default::default(),
            billing: Default::default(),
            invitations: crate::invitations::Invitations::new(db.pool().clone()),
            names: crate::preview::Names::from_vault(&vault, &here_org),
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
            public_url: "http://localhost".into(),
            api_url: "http://localhost".into(),
            machines: None,
            selling: None,
            google: None,
        };

        let standing = Self {
            state,
            gate,
            accounts,
            db,
            here,
            next_door,
            stranger: admin,
            token,
        };
        // Both machines, before the audit, because the audit asserts both
        // are reachable. On the **installation's** fleet, which is what the
        // state holds and what a real deployment has.
        standing.here.connect(&standing.state.fleet).await;
        standing.next_door.connect(&standing.state.fleet).await;
        standing.audit().await;
        standing
    }

    /// Count what was planted, outside both the filter and the guard, and
    /// refuse to run if any of it is missing.
    ///
    /// `World::audit`'s reason: several assertions below are about an empty
    /// list being wrong, and that claim is worth nothing if the folder was
    /// never written or the session never landed.
    async fn audit(&self) {
        let plain = self.db.pool().unguarded();
        for tenant in [&self.here, &self.next_door] {
            let org: String = sqlx::query_scalar("SELECT org_id FROM sessions WHERE id = $1")
                .bind(tenant.session.as_str())
                .fetch_one(&plain)
                .await
                .unwrap_or_else(|e| panic!("{} has no session: {e}", tenant.org));
            assert_eq!(
                org,
                tenant.org.as_str(),
                "the session planted for {} is filed in {org}, so an assertion \
                 about which organisation a request reaches proves nothing",
                tenant.org
            );

            let page = tenant
                .workspace
                .path()
                .join(crate::api::artifacts::DIR)
                .join(SLUG)
                .join("index.html");
            assert!(
                page.is_file(),
                "{} has no page in its workspace, so 'nothing was listed' \
                 would be the right answer",
                tenant.org
            );

            assert!(
                self.state.fleet.is_connected(&tenant.host).await,
                "{}'s machine is not connected, so every read below fails for \
                 a reason that has nothing to do with organisations",
                tenant.org
            );
        }

        // And the premise of the whole file: the state a request is handed
        // is keyed to the installation and to nothing else.
        assert_eq!(
            self.state
                .db
                .scoped()
                .await
                .expect("the installation's organisation")
                .org_id(),
            self.here.org.as_str(),
            "the fixture handed over a state somebody had already moved, \
             which is the one thing it must not do"
        );
    }

    /// Move the session, the way `POST /auth/org/switch` does.
    async fn acting_in(&self, org: &Org) {
        assert!(
            self.accounts
                .switch_session_org(&self.token, org)
                .await
                .expect("moving the session"),
            "the session did not move, so nothing below is about {org}"
        );
    }

    /// The API, built the way `crate::build_router` builds it: the shipped
    /// routes, the shipped gate, and `reached::record` outside it.
    ///
    /// Not a handler called as a function. What this file is about is which
    /// organisation a request resolves and what its components are keyed to,
    /// and a hand-built `AppState` would decide both of those itself.
    async fn ask(&self, request: Request<Body>) -> (StatusCode, String) {
        use tower::ServiceExt as _;

        let (router, _) = crate::api::router_for(None, None)
            .with_state(self.state.clone())
            .split_for_parts();
        let response = router
            .layer(axum::middleware::from_fn_with_state(
                self.gate.clone(),
                crate::auth::require,
            ))
            .layer(axum::middleware::from_fn(crate::reached::record))
            .oneshot(request)
            .await
            .expect("a router is infallible");

        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("a body");
        (status, String::from_utf8_lossy(&body).to_string())
    }

    fn signed_in(&self, builder: axum::http::request::Builder) -> axum::http::request::Builder {
        builder.header(header::AUTHORIZATION, format!("Bearer {}", self.token))
    }

    /// What the client polls: the folders this session has written.
    async fn folders(&self, tenant: &Tenant) -> (StatusCode, String) {
        let request = self
            .signed_in(Request::builder().uri(format!(
                "/api/v1/sessions/{}/artifacts",
                tenant.session.as_str()
            )))
            .body(Body::empty())
            .expect("a request");
        self.ask(request).await
    }

    /// What the client calls for each folder it has not seen.
    async fn publish(&self, tenant: &Tenant) -> (StatusCode, String) {
        self.publish_folder(tenant, SLUG).await
    }

    /// The same, for a folder that is not the usual one.
    async fn publish_folder(&self, tenant: &Tenant, slug: &str) -> (StatusCode, String) {
        let request = self
            .signed_in(
                Request::builder()
                    .method("POST")
                    .uri(format!(
                        "/api/v1/sessions/{}/artifacts",
                        tenant.session.as_str()
                    ))
                    .header(header::CONTENT_TYPE, "application/json"),
            )
            .body(Body::from(format!(r#"{{"slug":"{slug}"}}"#)))
            .expect("a request");
        self.ask(request).await
    }

    /// The artifacts page.
    async fn artifacts(&self) -> (StatusCode, String) {
        let request = self
            .signed_in(Request::builder().uri("/api/v1/artifacts"))
            .body(Body::empty())
            .expect("a request");
        self.ask(request).await
    }
}

impl Tenant {
    /// One organisation with a machine, a session on it, and a folder in
    /// that session's workspace.
    ///
    /// Planted through a handle keyed to `org` — the fixture's own, and
    /// never the one an assertion goes through. It is local to this
    /// function: everything below reads back either through the product's
    /// own path or straight at the pool, and a keyed handle left lying
    /// around on the fixture is the convenient constructor this directory
    /// keeps warning about.
    async fn planted(installation: &Db, org: Org, person: &str, page: &str) -> Self {
        let db = installation.as_org(org.clone());

        let workspace = tempfile::tempdir().expect("a workspace");
        let folder = workspace.path().join(crate::api::artifacts::DIR).join(SLUG);
        std::fs::create_dir_all(&folder).expect("the folder the agent writes");
        std::fs::write(folder.join("index.html"), page).expect("the page the agent wrote");

        let host = db
            .ensure_test_host("box", person)
            .await
            .unwrap_or_else(|e| panic!("a machine in {org}: {e}"));
        let host = HostId::from_stored(host.id.as_str().to_string());

        let session = SessionId::new();
        db.insert_session(
            &session,
            &host,
            person,
            None,
            "A run",
            "do it",
            None,
            None,
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            Some("a run"),
        )
        .await
        .unwrap_or_else(|e| panic!("a session in {org}: {e}"));

        Self {
            org,
            installation: installation.clone(),
            session,
            host,
            workspace,
            worker: std::sync::OnceLock::new(),
        }
    }

    /// Write another folder into this session's workspace.
    fn also_wrote(&self, slug: &str, page: &str) {
        let folder = self
            .workspace
            .path()
            .join(crate::api::artifacts::DIR)
            .join(slug);
        std::fs::create_dir_all(&folder).expect("a second folder");
        std::fs::write(folder.join("index.html"), page).expect("a second page");
    }

    /// Take the whole of `.firetower/` away, which is the state of a session
    /// whose agent has published nothing.
    ///
    /// Nothing creates that directory until something writes into it, so
    /// this is what most workspaces look like, and the worker answers the
    /// listing with `ENOENT`.
    fn publishes_nothing(&self) {
        std::fs::remove_dir_all(self.workspace.path().join(".firetower"))
            .expect("taking the folder away");
    }

    /// Leave something at `.firetower/artifacts` that is not a directory.
    ///
    /// A worker's `read_dir` then fails with `ENOTDIR` rather than `ENOENT`
    /// — which stands in for every way a workspace can be unreadable that
    /// is not "it is not there": a permission, a bad mount, a disk that
    /// will not answer. Chosen over `chmod 000` because a test running as
    /// root would read the directory anyway and the assertion would be
    /// about nothing.
    fn cannot_be_read(&self) {
        let at = self.workspace.path().join(crate::api::artifacts::DIR);
        std::fs::remove_dir_all(&at).expect("taking the folder away");
        std::fs::write(&at, b"not a directory").expect("leaving a file in its place");
    }

    /// Put a worker on this machine, serving the folder planted above.
    ///
    /// On the **installation's** fleet, which is what the state holds and
    /// what a real deployment has: `Fleet::as_org` shares the connections,
    /// because they are one process's open sockets and not an organisation's
    /// rows. If a re-keyed fleet could not reach them, that is the defect
    /// and not the fixture.
    async fn connect(&self, fleet: &crate::fleet::Fleet) {
        let worker = crate::forward::testing::worker_in(self.workspace.path().to_path_buf());
        self.worker
            .set(worker.clone())
            .ok()
            .expect("a tenant's machine is connected once");
        fleet.supervise(self.host.clone(), worker).await;
    }

    /// This organisation's own database handle, rebuilt where a test needs
    /// to reach `Db::publish_artifact` directly rather than through the
    /// router.
    ///
    /// Rebuilt rather than held, for the reason `Tenant::planted` gives: a
    /// keyed handle sitting on the fixture is the convenient constructor
    /// every assertion would then accidentally go through.
    fn db_for_test(&self) -> Db {
        self.installation.as_org(self.org.clone())
    }

    /// Stage a listing refusal on this tenant's worker.
    fn refuses_to_list(&self, path: &str, why: &str) {
        self.worker
            .get()
            .expect("this tenant's machine is connected")
            .refuses_to_list(path, why);
    }
}

// ── the owner's bug ───────────────────────────────────────────────────

/// **The assertion this ticket exists for, first half.**
///
/// A session next door has written `.firetower/artifacts/the-mock-up/`. The
/// client polls, and the control plane has to say so. An empty list here is
/// the client deciding there is nothing to publish — which is exactly what
/// the owner saw, and it is indistinguishable from an agent that published
/// nothing.
#[tokio::test]
async fn a_folder_written_next_door_is_listed() {
    let it = Standing::built().await;
    it.acting_in(&it.next_door.org).await;

    let (status, body) = it.folders(&it.next_door).await;

    assert_eq!(
        status,
        StatusCode::OK,
        "listing a customer's artifact folders answered {status}:\n{body}"
    );
    assert!(
        body.contains(SLUG),
        "a customer's session has written {SLUG} and the control plane \
         listed {body}. The folder is on disk — the fixture checks it before \
         this runs — so this is the read reaching the wrong organisation."
    );
}

/// **The assertion this ticket exists for, second half.**
///
/// The folder is listed, so the client asks for it to be published. The row
/// has to land, and the artifact has to come back.
#[tokio::test]
async fn a_folder_written_next_door_is_published() {
    let it = Standing::built().await;
    it.acting_in(&it.next_door.org).await;

    let (status, body) = it.publish(&it.next_door).await;

    assert_eq!(
        status,
        StatusCode::CREATED,
        "publishing a customer's artifact answered {status}:\n{body}"
    );

    let (status, listed) = it.artifacts().await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert!(
        listed.contains(SLUG),
        "the customer published {SLUG} and their own artifacts page lists \
         {listed}"
    );
}

/// The control, and it is not decoration.
///
/// Every assertion above would also pass against a build where publishing
/// worked for nobody — and would be read as "the feature is broken" rather
/// than "the feature is broken for tenants", which is a different ticket
/// with a different fix. The installation's own organisation is the case the
/// owner reports as working, so it has to keep working.
#[tokio::test]
async fn the_installations_own_session_publishes() {
    let it = Standing::built().await;
    it.acting_in(&it.here.org).await;

    let (status, body) = it.folders(&it.here).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body.contains(SLUG),
        "the installation's own session wrote {SLUG} and the control plane \
         listed {body}"
    );

    let (status, body) = it.publish(&it.here).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let (status, listed) = it.artifacts().await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert!(listed.contains(SLUG), "{listed}");
}

/// **The same person, the same folder name, in both organisations.**
///
/// The shape the owner is in: an operator whose account is in the
/// installation's organisation and who also works in a customer's. Both
/// sessions write `.firetower/artifacts/the-mock-up/`, and an artifact is
/// filed at `u.<their slug>.<folder>` — a path `principals_by_slug` makes
/// unique *per organisation*, so both are legitimately `u.kevin.the-mock-up`.
///
/// `artifacts_by_path` was `unique (path)` across the installation, so
/// whichever organisation published first took the name and the second got a
/// constraint violation on an ordinary act. `docs/global-uniques.md` §2 has
/// had this row since the list was written; it is widened here for
/// `hosts_path_unique`'s reason, which is that the ticket that owns the fix
/// is the one that cannot test it otherwise.
///
/// Published **here first**, so the organisation that fails is the customer's
/// — which is the way round the report came in.
#[tokio::test]
async fn one_person_publishes_the_same_folder_in_both_organisations() {
    let it = Standing::built().await;

    it.acting_in(&it.here.org).await;
    let (status, body) = it.publish(&it.here).await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "the installation's own publish failed, so the assertion below would \
         pass against a build where nobody can publish at all:\n{body}"
    );

    it.acting_in(&it.next_door.org).await;
    let (status, body) = it.publish(&it.next_door).await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "a customer published {SLUG} and answered {status}. Their own \
         organisation holds no artifact by that name — the installation's \
         does.\n{body}"
    );

    // And they are two artifacts, each filed in its own organisation, rather
    // than one row the second publish overwrote. Straight at the pool: a
    // scoped count would be asking the mechanism under test.
    let plain = it.db.pool().unguarded();
    for tenant in [&it.here, &it.next_door] {
        let held: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM artifacts WHERE org_id = $1 AND slug = $2 AND deleted_at IS NULL",
        )
        .bind(tenant.org.as_str())
        .bind(SLUG)
        .fetch_one(&plain)
        .await
        .unwrap_or_else(|e| panic!("counting {SLUG} in {}: {e}", tenant.org));
        assert_eq!(
            held, 1,
            "{} holds {held} artifacts called {SLUG}",
            tenant.org
        );
    }
}

// ── and the silence that hid it ───────────────────────────────────────
//
// Both defects above were invisible for the same reason: the two layers
// between an agent writing a page and a person seeing it each reported a
// failure as "there is nothing here". The control plane turned every
// outcome of `list_files` into an empty list, and the client's watcher
// caught the publish's 500 and discarded it. A real failure and an empty
// directory were the same event, so nobody could be told which had
// happened — including the owner, who could only report that the artifact
// was nowhere.
//
// These are about the answer being distinguishable. They are here rather
// than beside the handler because the ordinary case and the fault case are
// one worker's behaviour apart, and the fixture that can stage both is this
// one.

/// **A session that has published nothing is still an empty list.**
///
/// The control, and the one that costs the most to get wrong: nothing
/// creates `.firetower/` until an agent writes into it, so this is what the
/// overwhelming majority of workspaces look like. Reporting their ordinary
/// state as a fault would put a failure on every open workspace in the
/// product every three seconds, which is a worse bug than the one being
/// fixed.
#[tokio::test]
async fn a_session_that_has_published_nothing_is_an_empty_list() {
    let it = Standing::built().await;
    it.next_door.publishes_nothing();
    it.acting_in(&it.next_door.org).await;

    let (status, body) = it.folders(&it.next_door).await;

    assert_eq!(
        status,
        StatusCode::OK,
        "a workspace with nothing in it answered {status}:\n{body}"
    );
    assert_eq!(body, "[]", "a workspace with nothing in it answered {body}");
}

/// **A workspace that cannot be read is not an empty one.**
///
/// The assertion the silence half exists for. Before the fix this is
/// `200 []` — the same answer as the test above, for a workspace whose
/// artifacts directory the worker cannot read at all. The client then has
/// nothing to publish, publishes nothing, and reports nothing, which is
/// exactly how an artifact comes to be nowhere with no trace anywhere.
#[tokio::test]
async fn a_workspace_that_cannot_be_read_is_not_an_empty_one() {
    let it = Standing::built().await;
    it.next_door.cannot_be_read();
    it.acting_in(&it.next_door.org).await;

    let (status, body) = it.folders(&it.next_door).await;

    assert_ne!(
        status,
        StatusCode::OK,
        "the control plane could not read this workspace and answered \
         {status} {body}, which a client cannot tell apart from a session \
         that has published nothing"
    );
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a machine that tried and could not is `ActionFailed`, the way \
         `api::sessions::act` reports one:\n{body}"
    );
    assert!(
        body.contains("ActionFailed"),
        "the answer carries no code a client can act on: {body}"
    );
    // And a sentence somebody wrote, not the worker's `errno`. The client
    // switches on the code — `ApiError`'s own documentation says so — and
    // what it switches to is in `ui/artifacts/publishing.ts`.
    assert!(
        body.contains(crate::api::artifacts::words::UNREADABLE),
        "the refusal is not the sentence this module wrote: {body}"
    );
}

/// **One folder that cannot be read does not take out the others.**
///
/// The regression QA caught, and it was worse than the bug: the per-folder
/// arm answered the whole request with a 409, so a workspace with two
/// artifacts and one unreadable directory published **neither** — where
/// before the change it published one. A fix for artifacts not appearing
/// that stops an artifact appearing is not a fix.
///
/// The healthy folder is what this asserts. The unreadable one is a line in
/// the log with the session and the folder on it, which is what an operator
/// needs and is not something a person can act on.
#[tokio::test]
async fn one_unreadable_folder_does_not_suppress_the_others() {
    let it = Standing::built().await;
    it.next_door.also_wrote("second-page", PAGE_NEXT_DOOR);
    it.next_door.refuses_to_list(
        &format!("{}/second-page", crate::api::artifacts::DIR),
        "reading .firetower/artifacts/second-page: Permission denied (os error 13)",
    );
    it.acting_in(&it.next_door.org).await;

    let (status, body) = it.folders(&it.next_door).await;

    assert_eq!(
        status,
        StatusCode::OK,
        "one unreadable folder answered {status} for the whole workspace, so \
         the healthy artifact beside it does not publish either:\n{body}"
    );
    assert!(
        body.contains(SLUG),
        "the healthy folder is not listed, so it will never be published: \
         {body}"
    );
    assert!(
        !body.contains("second-page"),
        "a folder that could not be read was listed anyway, which would \
         publish it with no files: {body}"
    );
}

/// And a folder that went away between the two listings is **not** a fault.
///
/// The race the rule above has to survive: an agent writes these
/// directories while this polls every three seconds, so a folder listed by
/// the outer read and gone by the inner one is ordinary. The next poll
/// finds whatever replaced it.
#[tokio::test]
async fn a_folder_that_went_away_mid_poll_is_not_a_fault() {
    let it = Standing::built().await;
    it.next_door.refuses_to_list(
        &format!("{}/{SLUG}", crate::api::artifacts::DIR),
        "reading .firetower/artifacts/the-mock-up: No such file or directory (os error 2)",
    );
    it.acting_in(&it.next_door.org).await;

    let (status, body) = it.folders(&it.next_door).await;

    assert_eq!(
        status,
        StatusCode::OK,
        "a folder that vanished mid-poll answered {status}, so every agent \
         writing a page while somebody watches it would produce a \
         failure:\n{body}"
    );
    assert_eq!(body, "[]", "{body}");
}

#[cfg(test)]
mod what_counts_as_nothing {
    use crate::api::artifacts::nothing_there;

    /// What a worker actually sends when the directory is not there.
    ///
    /// `anyhow`'s `{:#}` of `ft_worker::Worker::list_files`' context over
    /// `std::fs::read_dir`. Written out rather than described, because the
    /// predicate is a string match and the string is the contract.
    #[test]
    fn nothing_there_is_not_a_fault() {
        assert!(nothing_there(
            "reading .firetower/artifacts: No such file or directory (os error 2)"
        ));
        // Case, because `std::io::Error`'s text is not ours to depend on the
        // shape of.
        assert!(nothing_there("no such file or directory"));
        // And the platform a worker does not run on today, so that a port
        // is not a silent change of behaviour here. **Both** of its
        // spellings: a mutation run deleted the `cannot find the file` arm
        // and reddened nothing, because only the path one was asserted —
        // an arm nothing holds is an arm that is not there.
        assert!(nothing_there(
            "reading .firetower\\artifacts: The system cannot find the path specified. (os error 3)"
        ));
        assert!(nothing_there(
            "reading .firetower\\artifacts\\notes: The system cannot find the file specified. (os error 2)"
        ));
    }

    /// And everything else is.
    ///
    /// Each of these is a workspace the control plane genuinely could not
    /// read, and each used to be answered as "this session has published
    /// nothing".
    #[test]
    fn a_worker_that_cannot_read_is_a_fault() {
        for why in [
            "reading .firetower/artifacts: Not a directory (os error 20)",
            "reading .firetower/artifacts: Permission denied (os error 13)",
            "reading .firetower/artifacts: Input/output error (os error 5)",
            "no workspace for this session",
            "",
        ] {
            assert!(
                !nothing_there(why),
                "{why:?} is a workspace that could not be read, and treating \
                 it as an empty one is the defect this predicate exists to \
                 keep out"
            );
        }
    }
}

// ── and what is recoverable ───────────────────────────────────────────

/// **A publish that cannot be filed leaves nothing behind.**
///
/// This is the evidence behind the answer to "is anything already published
/// recoverable". Both defects above failed at the `INSERT INTO artifacts` —
/// one on the not-null constraint over `path`, the other on
/// `artifacts_by_path` — and both of those are the *first* statement
/// `Db::publish_artifact` writes, inside one transaction. So there is
/// nothing half-written on `cloud.usefiretower.com` to repair: no artifact
/// with no version, no version with no bytes, no row with a wrong path. The
/// recovery is the next poll, for as long as the workspace is still there,
/// and nothing at all once `reclaim` has taken it.
///
/// Forced the way production forced it rather than by mutating the fix: a
/// person with no identity in the organisation the artifact is being written
/// into is exactly the state `Whose::PersonAlsoIn` used to produce for
/// everybody, so the subselect that builds `path` matches nothing and the
/// insert fails. That is still the right answer for this caller — somebody
/// who is not in an organisation has no root in it to file under — and it is
/// still the failure that has to roll back whole.
#[tokio::test]
async fn a_publish_that_cannot_be_filed_leaves_nothing_behind() {
    let it = Standing::built().await;
    let plain = it.db.pool().unguarded();

    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM artifacts")
        .fetch_one(&plain)
        .await
        .expect("counting artifacts");

    // The installation's own administrator, into the organisation next door.
    // They are a member of neither it nor anything in it.
    let refused = it
        .next_door
        .db_for_test()
        .publish_artifact(
            &it.stranger,
            it.next_door.org.as_str(),
            SLUG,
            "A page",
            "index.html",
            &[(
                "index.html".to_string(),
                "text/html; charset=utf-8".to_string(),
                PAGE_NEXT_DOOR.as_bytes().to_vec(),
            )],
            Some(it.next_door.session.as_str()),
            Some("a run"),
        )
        .await;
    assert!(
        refused.is_err(),
        "a person with no identity next door filed an artifact there, which \
         means this test is no longer about a publish that failed"
    );

    // Nothing landed, and nothing landed half way.
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM artifacts")
        .fetch_one(&plain)
        .await
        .expect("counting artifacts");
    assert_eq!(
        after,
        before,
        "a failed publish left {} artifact row(s) behind",
        after - before
    );
    for (what, sql) in [
        (
            "an artifact with no current version",
            "SELECT count(*) FROM artifacts WHERE current_version_id IS NULL",
        ),
        (
            "a version with no files",
            "SELECT count(*) FROM artifact_versions v WHERE NOT EXISTS \
             (SELECT 1 FROM artifact_files f WHERE f.version_id = v.id)",
        ),
        (
            "a version belonging to no artifact",
            "SELECT count(*) FROM artifact_versions v WHERE NOT EXISTS \
             (SELECT 1 FROM artifacts a WHERE a.id = v.artifact_id)",
        ),
    ] {
        let stray: i64 = sqlx::query_scalar(sql)
            .fetch_one(&plain)
            .await
            .unwrap_or_else(|e| panic!("counting {what}: {e}"));
        assert_eq!(stray, 0, "a failed publish left {stray} of: {what}");
    }
}

// ── and what a refusal is allowed to say ──────────────────────────────
//
// The silence fix made every refusal on this route visible, and two of
// them were carrying things that had never been read by anybody: the
// worker's `errno` and, through `ApiError::from`, the database's own
// words. `duplicate key value violates unique constraint
// "artifacts_by_path"` reached a browser — a schema detail, on a screen,
// in a product whose surrounding work is about one tenant learning nothing
// about the deployment.
//
// These are the server half. `ui/artifacts/publishing.test.tsx` is the
// client half, which draws its own copy and would keep the leak off the
// screen even if one of these regressed.

/// **A machine that could not read says so, and says nothing else.**
///
/// The worker's words name a path, an `errno` and sometimes a host id.
/// None of that is for a customer, and all of it is in the log.
#[tokio::test]
async fn a_listing_refusal_carries_no_errno() {
    let it = Standing::built().await;
    it.next_door.refuses_to_list(
        crate::api::artifacts::DIR,
        "reading .firetower/artifacts: Not a directory (os error 20)",
    );
    it.acting_in(&it.next_door.org).await;

    let (status, body) = it.folders(&it.next_door).await;

    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body.contains(crate::api::artifacts::words::UNREADABLE),
        "the refusal is not the sentence this module wrote: {body}"
    );
    for leaked in ["os error", "Not a directory", ".firetower"] {
        assert!(
            !body.contains(leaked),
            "a refusal carried {leaked:?} to the caller: {body}"
        );
    }
}

/// The same, on the publish rather than the listing.
///
/// `publish_artifact` lists the folder it is about to copy, and that read
/// had the same two arms — with `InvalidRequest` on the inner one, which
/// was the wrong code as well as the wrong words: nothing the caller sent
/// was wrong.
#[tokio::test]
async fn a_publish_refusal_carries_no_errno() {
    let it = Standing::built().await;
    it.next_door.refuses_to_list(
        &format!("{}/{SLUG}", crate::api::artifacts::DIR),
        "reading .firetower/artifacts/the-mock-up: Permission denied (os error 13)",
    );
    it.acting_in(&it.next_door.org).await;

    let (status, body) = it.publish(&it.next_door).await;

    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a machine that tried and could not is `ActionFailed`, not a bad \
         request:\n{body}"
    );
    assert!(
        body.contains(crate::api::artifacts::words::UNREADABLE),
        "the refusal is not the sentence this module wrote: {body}"
    );
    for leaked in ["os error", "Permission denied", ".firetower"] {
        assert!(
            !body.contains(leaked),
            "a refusal carried {leaked:?} to the caller: {body}"
        );
    }
}

/// **And neither handler on this route hands `anyhow` to a caller.**
///
/// A source ratchet, because the arm that leaked the constraint name is
/// the one hardest to drive: `state.db.publish_artifact(…)?` reached
/// `ApiError::from(anyhow::Error)`, which is `format!("{e:#}")`, and
/// producing a database failure through the router needs a database broken
/// in a particular way. What can be checked cheaply is that the shape is
/// gone and stays gone, which is `isolation::rls`'s arrangement for the
/// same reason. It covers every arm rather than the three a test can
/// reach, including the one somebody adds next year.
///
/// **It reads the code and not the comments**, which is the trap this
/// directory has already been caught by once: `isolation.rs`'s header
/// records a night lost to an audit script that counted `org_id` inside
/// comments. The first version of this failed on the paragraph above
/// `publish_artifact`'s database call, which quotes the shape it is
/// explaining the removal of. A check that cannot tell prose from code
/// makes writing down why something was removed the thing that breaks the
/// build.
///
/// **Two functions, not the file, and that is deliberate.**
/// `api::artifacts` holds two other handlers that render an `anyhow` the
/// same way — `mention_artifact`'s `run_action`, and `download_artifact`
/// building its response. Neither is on the route this ticket is about:
/// nothing polls them, the publishing panel never draws them, and they
/// were not reviewed here. Widening this check to the file would either
/// force a change to two handlers with no test behind it or need two
/// exemptions implying a judgement nobody made. They are worth their own
/// pass; this says so rather than quietly covering them.
/// A function's Rust with its comments taken out.
///
/// Line comments only, because that is all this file has in the two
/// functions scanned and a block comment would need a nesting counter for
/// a case that does not arise. Quotes are tracked so that a `//` inside a
/// string literal is left alone — there is none in either function today,
/// and the day somebody writes a URL into one is not the day this check
/// should start lying.
fn code_of(rust: &str) -> String {
    rust.lines()
        .map(|line| {
            let bytes = line.as_bytes();
            let mut quoted = false;
            let mut escaped = false;
            for i in 0..bytes.len() {
                match bytes[i] {
                    b'\\' if quoted => escaped = !escaped,
                    b'"' if !escaped => quoted = !quoted,
                    b'/' if !quoted && bytes.get(i + 1) == Some(&b'/') => return &line[..i],
                    _ => escaped = false,
                }
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn neither_handler_on_this_route_renders_an_error_it_did_not_write() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/api/artifacts.rs");
    let body = std::fs::read_to_string(&file).expect("the artifacts module");

    for name in ["fn publish_artifact", "fn session_artifact_folders"] {
        let at = body
            .find(name)
            .unwrap_or_else(|| panic!("{name} is gone from api/artifacts.rs"));
        // Rustfmt puts a top-level item's closing brace at column 0, so the
        // next one of those is the end of this function.
        let end = body[at..]
            .find("\n}\n")
            .unwrap_or_else(|| panic!("{name} does not end"));
        let function = code_of(&body[at..at + end]);
        let function = function.as_str();

        for shape in [
            // `anyhow`'s rendering, which is what carried the schema out.
            "format!(\"{e:#}\")",
            // The worker's own words, passed straight through.
            "ErrorCode::ActionFailed, why",
            "ErrorCode::InvalidRequest, why",
            "ErrorCode::HostUnreachable, why",
        ] {
            assert!(
                !function.contains(shape),
                "`{shape}` is back in `{name}`. A refusal on this route \
                 reaches a workspace panel, so its message is a sentence \
                 from `mod words` and the cause goes to `tracing::warn!`. \
                 See that module's header for what this cost."
            );
        }

        // And the ratchet is live: the sentences it protects are in there.
        assert!(
            function.contains("words::"),
            "`{name}` no longer refuses through `mod words`, so the check \
             above is passing against a function that does not use it"
        );
    }
}

/// **A database failure does not reach the caller in Postgres's words.**
///
/// QA's finding, and the one the source ratchet below cannot see: the write
/// was `state.db.publish_artifact(…).await?`, and `?` is
/// `ApiError::from(anyhow::Error)`, which is `format!("{e:#}")`. So a
/// constraint violation went to the browser naming the index it broke, and
/// `duplicate key value violates unique constraint "artifacts_by_path"` is
/// how the collision in the previous commit was actually first read — as
/// Postgres, by whoever opened the console. A customer should never read a
/// constraint name, and schema details should not leave the server.
///
/// **The constraint is planted, and that is the fixture rather than the
/// claim.** What is under test is what the handler does with a failed
/// write, not which write fails — and the one that used to fail here
/// cannot any more, because the index it broke was widened two commits
/// ago. So a unique index no product code knows about is added, the second
/// publish into that organisation breaks it, and the question asked is
/// whether its name comes back. `without_the_policy_on` in this directory
/// stages a condition the same way and for the same reason.
#[tokio::test]
async fn a_database_failure_does_not_reach_the_caller_in_postgres_words() {
    let it = Standing::built().await;
    it.next_door.also_wrote("second-page", PAGE_NEXT_DOOR);
    it.acting_in(&it.next_door.org).await;

    // The first one lands, so the fixture is known to work before anything
    // is broken.
    let (status, body) = it.publish(&it.next_door).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let plain = it.db.pool().unguarded();
    sqlx::query("CREATE UNIQUE INDEX one_artifact_per_org ON artifacts (org_id)")
        .execute(&plain)
        .await
        .expect("a constraint the next publish will break");

    let (status, body) = it.publish_folder(&it.next_door, "second-page").await;

    assert_eq!(
        status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "a write that failed answered {status}:\n{body}"
    );
    assert!(
        body.contains(crate::api::artifacts::words::NOT_SAVED),
        "the refusal is not the sentence this module wrote: {body}"
    );
    for leaked in [
        "one_artifact_per_org",
        "duplicate key",
        "unique constraint",
        "artifacts",
        "org_id",
    ] {
        assert!(
            !body.contains(leaked),
            "a refusal carried {leaked:?} out of the database to the caller: \
             {body}"
        );
    }
}

/// **The hand-back capture, for a session next door.**
///
/// `capture_session_artifacts` is the other half of this feature and the
/// half nobody is watching: the client's watcher only publishes the
/// workspace a person has open, so a session that finishes unattended — a
/// schedule, a child agent, a workspace somebody closed — is caught here or
/// not at all. If it is broken cross-organisation then the owner's problem
/// is only half solved, and artifacts publish while somebody is looking and
/// are lost otherwise.
///
/// **Reproduced as `Fleet::supervise` builds it**, which is the only caller:
/// `org::of_host` for the machine's organisation, then `Fleet::as_org`, and
/// the connection loop's `let db = self.db.clone()` is that fleet's handle.
/// Two lines, copied, because the loop itself cannot be reached from a test
/// without a real ssh transport — and the thing under test is which
/// organisation those two lines resolve, not the loop around them.
#[tokio::test]
async fn a_session_next_door_is_captured_when_it_hands_back() {
    let it = Standing::built().await;
    let plain = it.db.pool().unguarded();

    // What `supervise` does, verbatim.
    let org = crate::org::of_host(it.state.db.pool(), it.next_door.host.as_str())
        .await
        .expect("asking which organisation this machine is in")
        .expect("the machine has a row");
    assert_eq!(
        org.as_str(),
        it.next_door.org.as_str(),
        "the machine resolved to {org}, so this test is not about a \
         customer's session"
    );
    let fleet = it.state.fleet.as_org(&org);

    crate::api::artifacts::capture_session_artifacts(
        &fleet,
        fleet.db(),
        &it.next_door.host,
        &it.next_door.session,
    )
    .await;

    let held: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM artifacts WHERE org_id = $1 AND slug = $2 AND deleted_at IS NULL",
    )
    .bind(it.next_door.org.as_str())
    .bind(SLUG)
    .fetch_one(&plain)
    .await
    .expect("counting what the capture wrote");
    assert_eq!(
        held, 1,
        "a session next door handed back and its artifact was not captured. \
         The client's watcher is then the only thing that publishes, so an \
         unattended session loses its page when `reclaim` takes the \
         workspace."
    );
}
