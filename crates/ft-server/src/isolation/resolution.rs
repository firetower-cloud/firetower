//! Which organisation a **request** acts in, proved with two of them against
//! one database.
//!
//! **Why this file exists and why it is here rather than beside `auth.rs`.**
//! M3 moves the organisation a request acts in off `users.org_id` — a column
//! saying which organisation an *account* was created in — and onto
//! `user_sessions.current_org_id`, checked against `memberships` on every
//! request. The failure that change can produce does not crash and does not
//! log: a call site that resolves the **wrong** organisation returns another
//! tenant's rows, and every one of them looks exactly like a call site that
//! resolved the right one.
//!
//! **And it cannot be caught by testing against a real installation**,
//! because every installation has exactly one organisation, so every answer
//! is the same answer. `users.org_id`, the `installation` row and the
//! session's column all agree, and a test built on one of them passes
//! whichever the code actually read. The only shape that tells them apart is
//! two organisations against one database, which is what this directory is
//! for.
//!
//! ## What each test here is for
//!
//! | | |
//! |---|---|
//! | [`a_switch_moves_which_organisation_a_request_acts_in`] | the thing M3 exists to do |
//! | [`a_revoked_membership_stops_working_on_the_next_request`] | and the thing that makes checking it per request rather than per sign-in load-bearing |
//! | [`a_session_with_no_organisation_is_admitted_and_can_read_nothing`] | the null branch `20261210120030` argued for |
//! | [`an_unfiltered_read_through_the_resolved_handle_sees_one_organisation`] | the leak direction, asked the only way that distinguishes the two layers |
//!
//! ## The fixture, and the rule it is written to
//!
//! > A fixture for a test about mechanism X must not reach for a path that
//! > switches X off. If the only convenient setup does, the test needs a
//! > *control* that proves the mechanism was live at the moment the assertion
//! > ran.
//!
//! Mechanism X here is **resolution from the session**. So:
//!
//! - **no `Principal` is built by hand.** Every assertion goes through
//!   [`crate::auth::admit`] with a bearer token, which is the shipped path and
//!   the only one that reads the column;
//! - **no `Db::as_org`.** [`World`]'s tenants are made with it — deliberately,
//!   it is the seam — but a handle somebody has already *keyed* never reaches
//!   the resolution this file is about. The organisation next door is a raw
//!   insert, the way `rls.rs` and `World::next_door` do it, and that is
//!   planting data rather than bypassing a lookup;
//! - **the controls are positive.** Every negative assertion below is preceded
//!   by the same read answering with the *other* organisation's rows, so a
//!   test cannot pass because the tables were empty or because the read was
//!   broken in some way that returns nothing. [`Standing::audit`] counts what
//!   was planted straight at the pool, outside both the filter and the guard,
//!   for `World::audit`'s reason.

use anyhow::Result;

use crate::access::Access;
use crate::accounts::Accounts;
use crate::auth::{Policy, Principal};
use crate::db::Db;
use crate::org::Org;
use ft_core::UserId;

/// What the organisation next door is **called**.
///
/// Its id is a minted ULID as of slice E, because [`Standing::built`] creates
/// it through `Accounts::create_organization` like everything else in this
/// directory. Every assertion that names it reads `it.next_door`.
const NEXT_DOOR_NAME: &str = "Next Door";

/// The administrator the supported path gives the organisation next door.
///
/// **Not the person these tests are about.** `kevin` is, and his second
/// membership is the one thing in this fixture that is still planted by hand
/// — see [`Standing::built`]. This account exists because an organisation
/// without an administrator is a shape the product does not produce, and the
/// path that creates one makes it.
const ADMIN_NEXT_DOOR: &str = "admin.next-door";
const ADMIN_NEXT_DOOR_ADDRESS: &str = "admin@next-door.test";

/// The team each organisation has, named so a failure says which one leaked.
const TEAM_HERE: &str = "Here";
const TEAM_NEXT_DOOR: &str = "Next door";

/// One installation, two organisations, and somebody who belongs to both.
struct Standing {
    db: Db,
    accounts: Accounts,
    access: Access,
    /// The state the process holds, built from **installation-keyed**
    /// components — which is what a running Firetower has and what
    /// `AppState::acting_in` is given.
    ///
    /// Deliberately not keyed here. A fixture that handed over a state
    /// somebody had already moved would never reach the door this file is
    /// about, which is the mistake `docs/org-scoping.md` records three times.
    state: crate::AppState,
    gate: crate::auth::Gate,
    /// The installation's own organisation.
    here: Org,
    /// The second one, written in beside it.
    next_door: Org,
    /// Whose session moves between them.
    kevin: UserId,
    /// Their session token, the way a browser holds one.
    token: String,
}

impl Standing {
    /// Everything planted, and the fixture checked against the database
    /// before a single assertion runs.
    async fn built() -> Self {
        let (db, admin) = Db::open_for_test_owned().await.expect("a test database");
        let accounts = Accounts::new(db.pool().clone());
        let here = Org::resolved(db.org().await.expect("the installation's organisation"));

        // Somebody in the installation's organisation, through the supported
        // path — so `20261208120100_memberships_mirrored.sql`'s trigger
        // writes their membership of it rather than this fixture asserting
        // one.
        let (kevin, _password) = accounts
            .create_user(
                &here,
                "kevin",
                "kevin@here.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .expect("somebody here");

        // **The organisation through the supported path, as of slice E.** It
        // used to be a raw `INSERT INTO organizations` beside a call to
        // `provision_organization`, because nothing created one;
        // `Accounts::create_organization` is the method
        // `POST /api/v1/organizations` calls, so what sits beside the
        // installation's own organisation here has the rows a real one has.
        //
        // Unguarded only in the sense that the method turns the guard off
        // itself — the organisation does not exist when its transaction
        // opens, and its own documentation argues that at length.
        let plain = db.pool().unguarded();
        let made = Accounts::new(plain.clone())
            .create_organization(NEXT_DOOR_NAME, ADMIN_NEXT_DOOR, ADMIN_NEXT_DOOR_ADDRESS)
            .await
            .expect("a second organisation, through the supported path");
        let next_door = Org::resolved(made.organization.id.as_str());

        // **Kevin's second membership, and now the identity that goes with
        // it.** What every test in this file needs is one person in two
        // organisations: a session that *moves*. That used to be a state no
        // supported path could produce — `api::organizations` makes a new
        // administrator and `invitations` refused an address filed elsewhere,
        // both deliberately — so this stood in for a path that did not exist.
        // It exists now: `invitations::seat` writes both of these, in this
        // order. Still planted rather than invited, because what this file is
        // about is the resolution path and an invitation would add a proven
        // address and an acceptance to every fixture;
        // `invitations::tests::an_organisation_you_can_use` is the one that
        // walks it end to end. Planting data is not bypassing the lookup
        // under test: every assertion below goes through `auth::admit`.
        //
        // **The identity is not optional and step 2 is where that became
        // true.** `user_row_by_id` joined `principals ON p.id = u.id` and
        // found the single principal a person had whichever organisation was
        // asked about; it now joins on `(user_id, org_id)`, so a membership
        // with no identity beside it resolves to no row and `auth::admit`
        // refuses the request. Which is the right answer — an organisation
        // you have no identity in is one you cannot act in — and it is why
        // the five tests in this file went red the moment the read moved.
        crate::access::Access::provision_principal_on(
            &mut plain.acquire().await.expect("a connection"),
            &ft_core::OrgId::from_stored(next_door.as_str().to_string()),
            crate::access::Whose::PersonAlsoIn(&kevin.id),
            "kevin",
        )
        .await
        .expect("kevin's identity next door");
        let done = sqlx::query(
            "INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, 'member')",
        )
        .bind(kevin.id.as_str())
        .bind(next_door.as_str())
        .execute(&plain)
        .await
        .expect("a membership next door");
        assert_eq!(
            done.rows_affected(),
            1,
            "the second membership is the premise of every test in this file"
        );

        // One row each, with different names, so that "which organisation did
        // this request act in" has a visible answer rather than an inferred
        // one. `Access` is shared by both because it is one installation's;
        // the write next door is unguarded for the reason above.
        let access = Access::new(db.pool().clone());
        access
            .create_team(&here, TEAM_HERE)
            .await
            .expect("a team here");
        Access::new(plain.clone())
            .create_team(&next_door, TEAM_NEXT_DOOR)
            .await
            .expect("a team next door");

        let token = accounts
            .open_session(&kevin.id, Some(&here))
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
            // Off, which is every deployment that has not set the variable.
            provisioning: Default::default(),
            billing: Default::default(),
            invitations: crate::invitations::Invitations::new(db.pool().clone()),
            names: crate::preview::Names::from_vault(&vault, &here),
            updates: crate::updates::Updates::new(db.pool().clone()),
            policy: Policy::signing_in(),
            sign_in: crate::auth::SignIn::new(Policy::signing_in(), db.pool().clone()),
            access: access.clone(),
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
            db,
            accounts,
            access,
            state,
            gate,
            here,
            next_door,
            kevin: kevin.id,
            token,
        };
        standing.audit(&admin).await;
        standing
    }

    /// Count what was planted, outside both mechanisms, and refuse to run if
    /// any of it is missing.
    ///
    /// `World::audit`'s shape and its reason: the assertions below are
    /// negatives, and a negative passes against an empty table. Straight at
    /// the pool — no `Scoped`, no guard — because the thing under test is the
    /// scoping, and a scoped count would be marking its own homework.
    async fn audit(&self, admin: &str) {
        let plain = self.db.pool().unguarded();
        for (org, team) in [(&self.here, TEAM_HERE), (&self.next_door, TEAM_NEXT_DOOR)] {
            let held: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM teams WHERE org_id = $1 AND name = $2 AND NOT everyone",
            )
            .bind(org.as_str())
            .bind(team)
            .fetch_one(&plain)
            .await
            .unwrap_or_else(|e| panic!("counting {team} in {org}: {e}"));
            assert_eq!(
                held, 1,
                "{org} does not hold a team called {team}, so an assertion \
                 that the other organisation cannot see it proves nothing"
            );
        }

        // The installation's organisation holds somebody the organisation
        // next door does not, so "the member list did not leak" is a claim
        // with something behind it.
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM memberships WHERE org_id = $1")
            .bind(self.here.as_str())
            .fetch_one(&plain)
            .await
            .expect("counting who is here");
        assert!(
            count >= 2,
            "the installation's organisation holds {count} member(s). It needs \
             the administrator and kevin, or 'the list next door does not \
             contain the administrator' is a claim about an empty set"
        );
        assert!(!admin.is_empty(), "the fixture planted no administrator");
    }

    /// The principal a request carries, from a bearer token, through the
    /// shipped gate.
    ///
    /// **Not built by hand**, which is the whole point of this file: a
    /// `Principal` assembled here would carry whatever organisation the test
    /// felt like, and the three statements that decide it would never run.
    async fn as_a_request(&self) -> Option<Principal> {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::AUTHORIZATION,
            format!("Bearer {}", self.token)
                .parse()
                .expect("a header value"),
        );
        crate::auth::admit(
            &self.gate,
            &headers,
            None,
            std::net::IpAddr::from([203, 0, 113, 9]),
        )
        .await
        .expect("the gate answered")
    }

    /// Which organisation this request resolved, as a string for a message.
    async fn acting_in(&self) -> Option<String> {
        self.as_a_request()
            .await
            .and_then(|p| p.org)
            .map(|o| o.as_str().to_string())
    }

    /// The teams a request can see, through the call site a handler uses.
    ///
    /// `api::access::list_teams` is `state.access.teams(acting_in(&principal))`
    /// and this is that, one layer down, without an `AppState` to stand up.
    async fn teams_this_request_can_see(&self) -> Result<Vec<String>> {
        let principal = self.as_a_request().await.expect("admitted");
        let org = principal
            .org
            .expect("this request resolved an organisation");
        Ok(self
            .access
            .teams(&org)
            .await?
            .into_iter()
            .map(|t| t.name)
            .collect())
    }

    /// The state a handler is handed, through the extractor the router
    /// uses.
    ///
    /// **Not `state.acting_in(org)`**, which would be the test deciding the
    /// organisation and then checking its own answer. Everything here is the
    /// shipped path: a bearer token, `auth::admit`, the `Principal` in the
    /// request extensions where `auth::require` puts it, and
    /// `Acting::<AppState>::from_request_parts` reading it back out.
    async fn as_a_handler_is_handed(&self) -> Result<crate::AppState, crate::api::ApiError> {
        use axum::extract::FromRequestParts as _;

        let principal = self.as_a_request().await.expect("admitted");
        let (mut parts, ()) = axum::http::Request::builder()
            .uri("/api/v1/sessions")
            .body(())
            .expect("a request")
            .into_parts();
        parts.extensions.insert(principal);
        crate::api::Acting::<crate::AppState>::from_request_parts(&mut parts, &self.state)
            .await
            .map(|crate::api::Acting(state)| state)
    }

    /// Move the session, the way `POST /auth/org/switch` does.
    async fn switch_to(&self, org: &Org) {
        assert!(
            self.accounts
                .switch_session_org(&self.token, org)
                .await
                .expect("moving the session"),
            "the session did not move, so nothing below is testing a switch"
        );
    }
}

/// **The thing M3 exists to do.**
///
/// Before the switch a request acts in the installation's organisation and
/// sees its team; after it, the organisation next door and its team. Neither
/// read mentions an organisation: both go through `acting_in`, which reads
/// the one `auth::admit` resolved from the session row.
///
/// **The first half is the control**, and it is not decoration. Without it
/// the second half would pass against a build where `teams` returned nothing
/// at all, or where the two organisations held the same rows — which is
/// exactly the state every single-organisation installation is in, and why
/// this test has to be here rather than in `execution_tests`.
#[tokio::test]
async fn a_switch_moves_which_organisation_a_request_acts_in() {
    let it = Standing::built().await;

    assert_eq!(
        it.acting_in().await.as_deref(),
        Some(it.here.as_str()),
        "a session opened in the installation's organisation acts in it"
    );
    let before = it.teams_this_request_can_see().await.expect("the teams");
    assert!(
        before.iter().any(|t| t == TEAM_HERE),
        "the control: this request can see its own organisation's team. {before:?}"
    );
    assert!(
        !before.iter().any(|t| t == TEAM_NEXT_DOOR),
        "the organisation next door's team came back here: {before:?}"
    );

    it.switch_to(&it.next_door).await;

    assert_eq!(
        it.acting_in().await.as_deref(),
        Some(it.next_door.as_str()),
        "after a switch the request acts in the organisation it switched to. \
         An answer of the installation's organisation here is M3 not having \
         landed: the switcher reports a move that no query honours"
    );
    let after = it.teams_this_request_can_see().await.expect("the teams");
    assert!(
        after.iter().any(|t| t == TEAM_NEXT_DOOR),
        "the control on the other side: this request can now see the \
         organisation it switched to. {after:?}"
    );
    assert!(
        !after.iter().any(|t| t == TEAM_HERE),
        "the organisation this session left is still answering its reads: \
         {after:?}"
    );
}

/// **A membership revoked while somebody is signed in stops working on their
/// next request.**
///
/// This is why the check is in `auth::admit` rather than on the row that
/// opened the session. `current_org_id` is a claim about the past until
/// `memberships` has confirmed it, and confirming it once at sign-in would
/// leave somebody acting in an organisation they were removed from for up to
/// the thirty days a session lives.
///
/// The control is the assertion before the revocation: the same request, the
/// same token, resolving the organisation. Without it this passes against a
/// build where the switch never happened.
#[tokio::test]
async fn a_revoked_membership_stops_working_on_the_next_request() {
    let it = Standing::built().await;
    it.switch_to(&it.next_door).await;

    assert_eq!(
        it.acting_in().await.as_deref(),
        Some(it.next_door.as_str()),
        "the control: this session is acting next door before anything is revoked"
    );

    let gone = sqlx::query("DELETE FROM memberships WHERE user_id = $1 AND org_id = $2")
        .bind(it.kevin.as_str())
        .bind(it.next_door.as_str())
        .execute(&it.db.pool().unguarded())
        .await
        .expect("revoking a membership");
    assert_eq!(
        gone.rows_affected(),
        1,
        "nothing was revoked, so the assertion below is about a membership \
         that is still there"
    );

    let principal = it.as_a_request().await.expect(
        "they are still signed in. Refusing the request outright would be a \
         sign-out, and `/auth/me` is how somebody in this state finds out",
    );
    assert!(
        principal.org.is_none(),
        "a session naming an organisation this person is no longer a member \
         of resolved one anyway: {:?}",
        principal.org
    );
    assert!(
        principal.user.is_some(),
        "they are still that person. Losing the user here would make the \
         refusal an `Unauthorized`, which signs them out of everything"
    );
}

/// **A null `current_org_id` is the same branch, deliberately.**
///
/// `20261210120030_sessions_remember_where_they_were.sql` argues this at
/// length and leaves the column nullable on the strength of it: null is one
/// more way to reach a state M3 has to handle anyway — a session whose
/// organisation is not one of theirs — rather than a new state.
///
/// The control is that the same session resolved an organisation a moment
/// earlier, so this is not passing because the token was never any good.
#[tokio::test]
async fn a_session_with_no_organisation_is_admitted_and_can_read_nothing() {
    let it = Standing::built().await;
    assert_eq!(
        it.acting_in().await.as_deref(),
        Some(it.here.as_str()),
        "the control: this session resolves an organisation before the column \
         is emptied"
    );

    let emptied = sqlx::query("UPDATE user_sessions SET current_org_id = NULL")
        .execute(&it.db.pool().unguarded())
        .await
        .expect("emptying the column");
    assert_eq!(
        emptied.rows_affected(),
        1,
        "no row was emptied, so this is asserting about a session that still \
         names an organisation"
    );

    let principal = it.as_a_request().await.expect("still signed in");
    assert!(
        principal.org.is_none(),
        "a session with no recorded organisation resolved one: {:?}",
        principal.org
    );

    // And what a handler does with that, which is the half a client sees.
    let refusal =
        crate::api::access::acting_in(&principal).expect_err("every org-bearing read is refused");
    assert_eq!(
        refusal.code,
        crate::api::ErrorCode::Forbidden,
        "`Unauthorized` here would sign somebody out of every organisation \
         because one of theirs went away"
    );
}

/// **The leak direction, asked the only way that distinguishes the two
/// layers.**
///
/// Slice D's note: *a handle resolving from the `installation` row while a
/// request acts for a different organisation gets the policy set to the
/// installation's organisation, and an unfiltered read hands back its rows.*
///
/// Every other assertion in this file is about a `WHERE org_id = $1` and
/// would pass with every policy dropped. This one has no filter in it —
/// `SELECT org_id FROM teams`, nothing more — so what answers it is the
/// policy, and the policy is set from whichever organisation the handle was
/// built with. A request acting next door whose handle resolved the
/// installation's organisation fails here and passes everything else.
///
/// Two controls, because a negative assertion about an unfiltered read is
/// exactly the shape that passes for the wrong reason:
///
/// 1. the same statement through a handle built from the *installation's*
///    organisation returns the installation's rows and not the other's, so
///    the statement is capable of distinguishing them;
/// 2. both reads are non-empty, so neither is passing against nothing.
#[tokio::test]
async fn an_unfiltered_read_through_the_resolved_handle_sees_one_organisation() {
    let it = Standing::built().await;
    it.switch_to(&it.next_door).await;

    let principal = it.as_a_request().await.expect("admitted");
    let org = principal
        .org
        .expect("this request resolved an organisation");
    assert_eq!(
        org.as_str(),
        it.next_door.as_str(),
        "the premise: this request is acting next door"
    );

    let through = |org: Org| {
        let pool = it.db.pool().clone();
        async move {
            let scoped = crate::org::Scoped::new(&pool, org);
            sqlx::query_scalar::<_, String>("SELECT org_id FROM teams")
                .fetch_all(scoped.pool())
                .await
                .expect("an unfiltered read")
        }
    };

    let theirs = through(org.clone()).await;
    assert!(
        !theirs.is_empty(),
        "the unfiltered read came back empty, so this is passing because \
         there is nothing there rather than because the policy held"
    );
    assert!(
        theirs.iter().all(|o| o == it.next_door.as_str()),
        "a statement with no filter in it, through the handle this request \
         resolved, returned another organisation's rows: {theirs:?}"
    );

    // The control: the same statement through the installation's organisation
    // answers with the installation's rows. Without it, "they are all next
    // door's" could be true of a build that returns one organisation's rows
    // whatever handle it is asked through.
    let ours = through(it.here.clone()).await;
    assert!(
        !ours.is_empty() && ours.iter().all(|o| o == it.here.as_str()),
        "the control: an unfiltered read through the installation's own \
         organisation sees its rows and only its rows. {ours:?}"
    );
}

/// **The same question asked of a handler's whole state, which is the gap
/// this ticket closes.**
///
/// [`an_unfiltered_read_through_the_resolved_handle_sees_one_organisation`]
/// above proves that a handle somebody *keyed* holds. It says nothing about
/// where a handler gets one, and until this ticket the answer was: it did
/// not. A handler took `State<AppState>`, and `state.db`, `state.access`,
/// `state.skills`, `state.projects` and `state.limits` all resolved through
/// `org::Home::of_installation` — about a hundred and fifty call sites in
/// `api/` acting as the installation whatever the request had resolved.
///
/// **The statement has no filter in it on purpose, and that is the whole
/// design of this test.** Every other assertion in this file is about a
/// `WHERE org_id = $1` and would pass with the gap wide open, because the
/// filter is what answers it. `SELECT org_id FROM teams` is answered by the
/// row-level-security policy, the policy is set from `db::pool::Key`, and
/// the key is what `AppState::acting_in` moves. It is the careless line a
/// handler writes next year, run through the state a handler is actually
/// handed.
///
/// Three controls, because a negative assertion about an unfiltered read is
/// exactly the shape that passes for the wrong reason:
///
/// 1. the state the *process* holds answers with the installation's
///    organisation, so the two states are distinguishable at all — and so a
///    build where `acting_in` did nothing fails here rather than passing
///    twice;
/// 2. every read is non-empty, so none of them is passing against nothing;
/// 3. [`Standing::audit`] has already counted both organisations' teams
///    straight at the pool, outside the filter and outside the guard.
#[tokio::test]
async fn an_unfiltered_read_through_a_handlers_state_sees_one_organisation() {
    let it = Standing::built().await;
    it.switch_to(&it.next_door).await;

    /// The line a handler writes when it forgets, and the only shape that
    /// tells the two layers apart.
    async fn unfiltered(pool: &crate::db::Pool) -> Vec<String> {
        sqlx::query_scalar::<_, String>("SELECT org_id FROM teams")
            .fetch_all(pool)
            .await
            .expect("an unfiltered read")
    }

    // Control 1. The state this process holds is the installation's, which is
    // right for the sweeps and the fleet and is the thing a request must not
    // be left with.
    for (field, pool) in it.state.handles() {
        let seen = unfiltered(pool).await;
        assert!(
            !seen.is_empty() && seen.iter().all(|o| o == it.here.as_str()),
            "state.{field} does not answer with the installation's \
             organisation, so this test cannot tell the two states apart: \
             {seen:?}"
        );
    }

    let handed = it
        .as_a_handler_is_handed()
        .await
        .expect("a request acting next door is handed a state");

    for (field, pool) in handed.handles() {
        let seen = unfiltered(pool).await;
        assert!(
            !seen.is_empty(),
            "state.{field} answered an unfiltered read with nothing, so the \
             assertion below is passing because there is nothing there"
        );
        assert!(
            seen.iter().all(|o| o == it.next_door.as_str()),
            "a statement with no filter in it, through the `state.{field}` a \
             handler acting next door was handed, returned the \
             installation's rows: {seen:?}. That is the leak direction — it \
             does not crash, it does not log, and it looks exactly like \
             working software"
        );
    }
}

/// **The door refuses, and it refuses the way `acting_in` always has.**
///
/// The other half of the extractor, and the one that keeps `/auth/me` and
/// `/auth/logout` reachable: a session whose organisation has gone is still
/// *admitted*, so the refusal has to happen one layer in and has to be
/// `Forbidden`. An `Unauthorized` here is read by the interface as a session
/// that has ended, and would sign somebody out of every organisation because
/// one of theirs went away.
///
/// The control is the assertion before the revocation — the same token, the
/// same door, handing over a state.
#[tokio::test]
async fn a_request_acting_in_no_organisation_is_refused_at_the_door() {
    let it = Standing::built().await;
    it.switch_to(&it.next_door).await;
    assert!(
        it.as_a_handler_is_handed().await.is_ok(),
        "the control: this request is handed a state before anything is revoked"
    );

    let gone = sqlx::query("DELETE FROM memberships WHERE user_id = $1 AND org_id = $2")
        .bind(it.kevin.as_str())
        .bind(it.next_door.as_str())
        .execute(&it.db.pool().unguarded())
        .await
        .expect("revoking a membership");
    assert_eq!(gone.rows_affected(), 1, "nothing was revoked");

    // `expect_err` is not available: `AppState` has no `Debug`, deliberately
    // — it holds the vault.
    let Err(refusal) = it.as_a_handler_is_handed().await else {
        panic!("a request acting in no organisation was handed a state anyway");
    };
    assert_eq!(
        refusal.code,
        crate::api::ErrorCode::Forbidden,
        "the extractor must refuse the way `api::access::acting_in` does. \
         `Unauthorized` is what the interface reads as a session that has \
         ended"
    );
    assert!(
        it.as_a_request().await.is_some(),
        "they are still signed in. The refusal belongs at the door of the \
         handlers that need an organisation, not at the gate — `/auth/me` \
         and `/auth/logout` keep `State<AppState>` so that somebody in this \
         state can find out and get out of it"
    );
}

/// **An artifact belongs to the workspace it came out of, not to the
/// organisation its owner signed up in.**
///
/// `capture_session_artifacts` runs with no request in front of it — a
/// worker has just finished and the control plane is sweeping up what it
/// left — so it cannot read the organisation off a principal. It used to
/// read `users.org_id`, the organisation the *owner's account* was created
/// in, through `Db::org_of_user`. With one organisation those are the same
/// value; with two they are not, and the artifact lands in the wrong
/// tenant's rows by a path no filter sits on.
///
/// **This exists because a mutation run said it should.** Restoring the old
/// `users` join was MISSED by every test in the suite, which is the honest
/// answer for a change that is invisible until an installation holds two
/// organisations. The control is the assertion that the two answers really
/// do differ here: the owner's home organisation is the installation's and
/// the session is next door's, so a build reading either one is
/// distinguishable from a build reading the other.
#[tokio::test]
async fn an_artifacts_organisation_is_its_sessions_and_not_its_owners() {
    let it = Standing::built().await;
    let plain = it.db.pool().unguarded();

    // A machine, a workspace and a session **next door**, owned by somebody
    // whose account was created here. Raw, for the fixture's reason: nothing
    // a request can do creates a second organisation's rows.
    for (sql, binds) in [
        (
            "INSERT INTO hosts (id, org_id, name, state, compute, path, created_by) \
             VALUES ('h_next', $1, 'fire-02', 'Online', '{}'::jsonb, 'u.kevin'::ltree, $2)",
            vec![
                it.next_door.as_str().to_string(),
                it.kevin.as_str().to_string(),
            ],
        ),
        (
            "INSERT INTO workspaces (id, org_id, host_id, created_by, name, path) \
             VALUES ('w_next', $1, 'h_next', $2, 'Ledger', 'u.kevin.ledger'::ltree)",
            vec![
                it.next_door.as_str().to_string(),
                it.kevin.as_str().to_string(),
            ],
        ),
        (
            "INSERT INTO sessions \
                 (id, org_id, number, user_id, workspace_id, title, prompt, agent, status) \
             VALUES ('s_next', $1, 1, $2, 'w_next', 'Weighing the log', 'do it', \
                     'ClaudeCode', 'Running')",
            vec![
                it.next_door.as_str().to_string(),
                it.kevin.as_str().to_string(),
            ],
        ),
    ] {
        let mut q = sqlx::query(sql);
        for bind in &binds {
            q = q.bind(bind);
        }
        q.execute(&plain)
            .await
            .unwrap_or_else(|e| panic!("planting next door: {sql}: {e}"));
    }

    // The control. The two answers are different values, so the assertion
    // below distinguishes two builds rather than restating one.
    let home: String = sqlx::query_scalar(
        "SELECT org_id FROM memberships WHERE user_id = $1
          ORDER BY created_at, org_id LIMIT 1",
    )
    .bind(it.kevin.as_str())
    .fetch_one(&plain)
    .await
    .expect("the organisation this account is at home in");
    assert_eq!(
        home,
        it.here.as_str(),
        "the owner's account was not created here, so reading the session \
         and reading the owner would give the same answer and this proves \
         nothing"
    );

    // **Asked through a handle keyed to the organisation next door**, and
    // that is not the convenient-constructor mistake this directory keeps
    // warning about: what is under test here is the *statement*, not the
    // resolution, and the four tests above are the ones about resolution.
    // The handle has to be able to see the row either way, or both the old
    // shape and the new one answer `None` and the assertion cannot fail.
    //
    // It is also the shape of the remaining gap: `capture_session_artifacts`
    // is handed the installation's `Db`, so on a second organisation's
    // session this read finds nothing and the artifact is skipped rather
    // than misfiled. Fail-closed, and unreachable until slice E — see
    // `docs/org-scoping.md`, "What a request's organisation does not reach
    // yet".
    let got = it
        .db
        .as_org(it.next_door.clone())
        .org_of_session(&ft_core::SessionId::from_stored("s_next".to_string()))
        .await
        .expect("asking which organisation a session is in");
    assert_eq!(
        got.as_deref(),
        Some(it.next_door.as_str()),
        "an artifact captured off this session would be stamped with the \
         organisation its owner signed up in rather than the one the \
         workspace is in"
    );
}

// ── the organisation slice E creates ─────────────────────────────────

/// **The administrator of a created organisation signs in, is admitted, and
/// is an administrator of it.**
///
/// The one assertion in this directory about a *person* whose identity is
/// filed next door, which is the state an organisation created through the
/// supported path produces and which nothing could produce before slice E.
/// Four things have to be true at once and each of them was broken:
///
/// | | before |
/// |---|---|
/// | the password opens | refused, in the words a stranger gets |
/// | the session is admitted | refused on every request |
/// | the request acts in their organisation | — |
/// | `me.role` is `admin` | `member`, silently — `accounts::NO_ROLE` is what a row with no membership in the organisation reads as |
///
/// All four came from one statement, `accounts::user_row_by_id`, reading a
/// person's identity row through a handle keyed to the *installation's*
/// organisation while `principals` carries a policy. That function's own
/// documentation carries the argument; this is it executed.
///
/// **It is built on nothing** — no `Standing`, no `World`, no `Db::as_org`.
/// A fixture that handed over an already-keyed handle would never reach the
/// statement under test, which is this directory's standing rule.
#[tokio::test]
async fn an_administrator_of_a_created_organisation_can_sign_in_and_administer_it() {
    let (db, _admin) = Db::open_for_test_owned().await.expect("a test database");
    let here = Org::resolved(db.org().await.expect("the installation's organisation"));
    let accounts = Accounts::new(db.pool().clone());

    // Through the supported path, which is the whole point: this is the
    // organisation `POST /api/v1/organizations` creates.
    let made = accounts
        .create_organization("Next Door", "admin.next-door", "admin@next-door.test")
        .await
        .expect("an organisation through the supported path");
    let theirs = made.administrator.id.clone();
    let password = made.password.clone();

    // **The control.** Their identity is filed next door and not here, which
    // is what makes every assertion below about the case that could not
    // happen before. Counted straight at the pool, outside both layers.
    let filed: Option<String> = sqlx::query_scalar("SELECT org_id FROM principals WHERE id = $1")
        .bind(theirs.as_str())
        .fetch_optional(&db.pool().unguarded())
        .await
        .expect("asking where they are filed");
    assert_eq!(
        filed.as_deref(),
        Some(made.organization.id.as_str()),
        "the premise: this person's identity row is in the organisation that \
         was just created and not in the installation's"
    );
    assert_ne!(made.organization.id.as_str(), here.as_str());

    // 1. The password opens. Through `authenticate_person`, which is what
    //    `POST /auth/login` calls, naming no organisation.
    let (signed_in, home) = accounts
        .authenticate_person("admin.next-door", &password)
        .await
        .expect("the door answered")
        .expect("the password this path minted has to open the account it minted it for");
    assert_eq!(
        home.as_ref().map(|o| o.as_str()),
        Some(made.organization.id.as_str()),
        "signing in puts them at home in their own organisation"
    );
    assert_eq!(
        signed_in.role, "admin",
        "the only account in a new organisation administers it, and \
         `me.role == \"admin\"` is what a dozen handlers ask"
    );

    // 2. The session is admitted, through the shipped gate with a bearer
    //    token — not a `Principal` built by hand.
    let token = accounts
        .open_session(&theirs, home.as_ref())
        .await
        .expect("a session");
    let gate = crate::auth::Gate {
        paywall: Default::default(),
        policy: Policy::signing_in(),
        accounts: accounts.clone(),
    };
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        axum::http::header::AUTHORIZATION,
        format!("Bearer {token}").parse().expect("a header value"),
    );
    let principal = crate::auth::admit(
        &gate,
        &headers,
        None,
        std::net::IpAddr::from([203, 0, 113, 9]),
    )
    .await
    .expect("the gate answered")
    .expect("a session opened a moment ago by the account that was just created");

    // 3. And it acts in their organisation rather than in the
    //    installation's, which is the direction a leak would go.
    assert_eq!(
        principal.org.as_ref().map(|o| o.as_str()),
        Some(made.organization.id.as_str()),
        "a request on this session acts in the organisation its person belongs to"
    );

    // 4. With the role the membership says, read in the organisation the
    //    request resolved. `role_in`'s subquery is against `memberships`,
    //    which carries a policy of its own — so this is a second statement
    //    that has to come out right rather than a restatement of the first.
    assert_eq!(
        principal
            .user
            .as_ref()
            .map(|u| u.role.as_str())
            .expect("a request with an account"),
        "admin",
        "their role on the request is the one their membership gives them here"
    );
}

// ── the class, rather than the instances ──────────────────────────────
//
// Everything above is about *a* request. This is about the set of places a
// request's organisation can fail to reach, and it is here because the tests
// above were each found by hitting one.

/// Every component that may hold an organisation resolved from the
/// `installation` row, with what it is for and the [`crate::AppState`] field
/// it sits on.
///
/// **The default is the deployment's, and that is the whole reason this
/// needs a list.** `org::Home::default()` is `Home::of_installation()`: a
/// component built that way answers "which organisation is this Firetower",
/// which is the right answer for the fleet, the sweeps and session start-up,
/// and the *wrong* answer for a request acting in a second organisation. The
/// wrong answer is not an error — a filtered read intersects to nothing, and
/// an unfiltered one through such a handle is held to the installation's
/// organisation and returns its rows. That second shape is the leak direction
/// `db::pool::Key::Installation` writes down.
///
/// **What the count is, and what it stopped being.** It counts the two
/// constructors that resolve the *installation* — `Home::default()` and
/// `Home::of_installation()` — and nothing else. It used to count
/// `Home::fixed(` beside them, which was right while `db.rs` held the only
/// one: the seam was a curiosity worth pinning. It is now the ordinary
/// thing. Every component below has a `Home::fixed` in its `as_org`, because
/// that is what this ticket added, so counting it would have raised each of
/// these numbers by one as a reward for closing the gap. A ratchet whose
/// number goes **up** when the code gets better is a ratchet nobody can
/// read, and the thing it would be pinning is already held by the type:
/// `Home::fixed` takes an [`crate::org::Org`], which has no public
/// constructor.
const INSTALLATION_KEYED: &[(&str, usize, &str, &str)] = &[
    (
        "access.rs",
        1,
        "access",
        "Access, whose reads are decided by path and whose paths are built \
         from slugs unique within an organisation. The org-taking methods go \
         through Access::acting_in instead",
    ),
    (
        "agent_teams.rs",
        1,
        "agent_teams",
        "AgentTeams, which joined this list with step 2. Its `shareable` is \
         `filed_where`'s shape and its paths are built from the same slugs, \
         so it needs an organisation for the same reason Access does; what \
         it had instead was a comment saying the installation's was `as_org` \
         enough, which stopped being true when a person could hold a slug in \
         two organisations",
    ),
    (
        "db.rs",
        2,
        "db",
        "Db, twice: `Home::default()` in `migrated` for the handle the \
         process starts with, and the same in `adopt`, which is `migrated` \
         for a schema somebody else has already brought up to date",
    ),
    (
        "environments.rs",
        1,
        "environments",
        "Environments, Projects' shape: its reads are decided by path and \
         its paths are built from slugs unique within an organisation, and \
         it reaches across into `projects` and `environment_repos`, which \
         have to be the same organisation's",
    ),
    (
        "limits.rs",
        1,
        "limits",
        "Limits, which resolves a workspace's plan policy and is reached by \
         the scheduler as well as by a request",
    ),
    (
        "projects.rs",
        1,
        "projects",
        "Projects, same shape as Access",
    ),
    (
        "roles.rs",
        1,
        "roles",
        "Roles, which joined with step 2 beside AgentTeams and for the same \
         reason: a role's path is `u.<slug>.<something>`, and a slug is \
         unique within an organisation rather than across the installation",
    ),
    (
        "skills.rs",
        1,
        "skills",
        "Skills, which the built-in seed walks at start-up with nobody \
         signed in",
    ),
];

/// **The set of components that can act as the installation has not grown.**
///
/// The `Pool::unguarded` ratchet's shape, one layer up, and for the same
/// reason: a default that is right for background work and wrong for a
/// request is exactly the kind of thing that spreads one reasonable call site
/// at a time. A sixth component holding an installation-keyed `org::Home` is
/// a failing test on the day it lands, and its author has to say in the pull
/// request how a request's organisation reaches it.
///
/// **What this did not close, and what now does.** It pins which
/// *components* can be installation-keyed. It never pinned which *handlers*
/// reach one — `state.db.…` in a request handler resolved the installation's
/// organisation, at around a hundred and fifty call sites, and nothing in the
/// source tells a component method reached from a request apart from the same
/// method reached from a sweep. That is no longer a ticket:
/// [`every_installation_keyed_component_is_moved_by_acting_in`] is the other
/// half, and between them they say that a component **may** resolve the
/// installation *and* must be moved off it at the door.
#[test]
fn every_component_that_can_be_installation_keyed_is_named() {
    let mut found = installation_keyed();

    for (file, expected, _, why) in INSTALLATION_KEYED {
        let got = found.remove(*file).unwrap_or(0);
        assert_eq!(
            got, *expected,
            "{file} holds {got} organisation(s) resolved outside a request \
             and this test expects {expected}.\n\nWhat the {expected} are \
             for: {why}.\n\nIf you have added one, say in the pull request \
             how a request's organisation reaches that component, then move \
             the number."
        );
    }

    assert!(
        found.is_empty(),
        "{:?} hold an organisation resolved outside a request and are not on \
         the list. A component built with `org::Home::default()` answers with \
         the *installation's* organisation, which is the right answer for the \
         fleet and the sweeps and the wrong one for a request acting in a \
         second organisation — so joining that set has to be written down",
        found.keys().collect::<Vec<_>>()
    );
}

/// **And every one of them is moved off the installation at the door.**
///
/// The invariant this ticket creates, and the half that makes the list above
/// safe rather than merely written down. A component may resolve the
/// installation — the fleet, the sweeps and session start-up need it to — so
/// long as `AppState::acting_in` hands a request a copy that does not.
///
/// Three things have to line up for that, and a component that has two of
/// them and not the third fails silently:
///
/// 1. the component defines `as_org`, which moves **both** the `org::Home`
///    and the pool key;
/// 2. `AppState::acting_in` names its field and calls it;
/// 3. `AppState::handles` reaches its pool, so
///    [`an_unfiltered_read_through_a_handlers_state_sees_one_organisation`]
///    actually asks about it.
///
/// Source inspection, like the ratchet above and like
/// `rls::the_guard_is_only_turned_off_where_it_is_meant_to_be`. It is a
/// coarse instrument and it is the right one here: what it is checking is
/// that a *line exists*, and the behaviour behind the line is checked by
/// execution one screen up.
#[test]
fn every_installation_keyed_component_is_moved_by_acting_in() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let lib = std::fs::read_to_string(src.join("lib.rs")).expect("the crate root");

    for (file, _, field, why) in INSTALLATION_KEYED {
        let body = std::fs::read_to_string(src.join(file)).expect("a source file");
        assert!(
            // Not the whole signature: `Db::as_org` predates this and takes
            // its `Org` by value, which is the one place the shape differs
            // and is not worth a churn of call sites to make uniform.
            body.contains("pub fn as_org(&self, org:"),
            "{file} can resolve the installation's organisation and has no \
             `as_org`, so a request acting elsewhere has no way to be handed \
             one that cannot. What it is for: {why}"
        );
        assert!(
            lib.contains(&format!("{field}: self.{field}.as_org(")),
            "`AppState::acting_in` does not move `state.{field}`, so every \
             handler acting in a second organisation is handed the \
             installation's {file}. A filtered read through it answers \
             nothing and an unfiltered one answers with the installation's \
             rows"
        );
        assert!(
            lib.contains(&format!("(\"{field}\", self.{field}")),
            "`AppState::handles` does not reach `state.{field}`, so \
             `an_unfiltered_read_through_a_handlers_state_sees_one_organisation` \
             never asks about it and the line above is unmeasured"
        );
    }
}

/// **The handlers that are handed `State<AppState>` rather than
/// `Acting<AppState>`, and why each one is.**
///
/// `Acting<AppState>` is the default and `State<AppState>` is now the
/// deliberate act, so the deliberate acts are written down — the shape
/// `Pool::unguarded` and the list above already have. Without this an eighth
/// arrives in six months because somebody copied the nearest handler, and
/// "every handler is keyed" quietly becomes "most of them are". That is the
/// difference between a default and a convention.
///
/// **Two different reasons live here and they are not interchangeable**,
/// which is the whole point of writing a sentence per handler rather than a
/// number:
///
/// - six of them do no organisation-scoped work, or must answer when there
///   is no organisation to do it in;
/// - the connector callback **does** organisation-scoped work. It is on this
///   list because it has no *principal*, not because it has no organisation,
///   and it is the one entry a reviewer should not skim.
const WITHOUT_AN_ORGANISATION: &[(&str, &str, &str)] = &[
    (
        "api/machines.rs",
        "list_shapes",
        "**A price list, and the installation's own.** `supplier` reads \
         `state.machines`, which is deployment configuration captured at \
         start-up, and `CloudSupplier::catalogue` sends exactly one query \
         parameter — `tenantId`, from `FIRETOWER_CLOUD_TENANT`. Nothing \
         caller-derived reaches the upstream request, so two callers of one \
         installation produce a byte-identical one; the response is \
         re-serialised through `Shape`, a closed allowlist in this \
         repository, so a field the backend adds never reaches a client. \
         It is on this list because the onboarding asks *where should it \
         run* **before** it asks anybody to pay, so there is no \
         organisation and no membership to act in — and `Acting` refuses \
         that caller before `may_read_the_catalogue` ever runs. The three \
         handlers that spend money keep `Acting` and keep `may_rent`, and \
         `the_handlers_that_spend_money_still_ask_may_rent` is what holds \
         them there",
    ),
    (
        "api.rs",
        "bootstrap",
        "Outside the gate entirely — a client has to be able to tell one \
         Firetower from another before it holds a credential for either. \
         `serverId` is the *installation's* organisation and a switch must \
         never move it",
    ),
    (
        "api/auth.rs",
        "login",
        "Outside the gate: signing in cannot require being signed in. It \
         names a person and no organisation, which is M2",
    ),
    (
        "api/auth.rs",
        "logout",
        "Ends the session the request carried. Reachable by a session that \
         resolves nothing, because this is how somebody in that state gets \
         out of it",
    ),
    (
        "api/auth.rs",
        "me",
        "The other half of that: how somebody finds out. `organizations` is \
         the list they can move to and it is a question about a *person*, \
         filtered by the user id their session proved",
    ),
    (
        "api/auth.rs",
        "switch_org",
        "The move itself. Refusing this for want of an organisation would \
         leave somebody whose membership was revoked unable to reach any of \
         the others",
    ),
    (
        "api/auth.rs",
        "open_challenge",
        "Outside the gate, like `login` and for the same reason: it is the \
         first half of signing in, it carries no principal, and it names a \
         person rather than an organisation. `auth::require` lists the path \
         beside `login`'s",
    ),
    (
        "api/auth.rs",
        "answer_challenge",
        "The second half of the same door. It opens the session, which is \
         what *records* an organisation — so there is none to act in until \
         after it has run",
    ),
    (
        "api/auth.rs",
        "signup",
        "**It is the request a person makes before they are anybody here**, \
         so there is no principal, no session and no organisation to resolve \
         one in — and no membership is written either: a signup has no \
         invitation, and the membership arrives later from billing. It \
         writes two rows and only one of them is outside the perimeter. The \
         `users` row carries no `org_id`, which it stopped doing in \
         `20261213120200_users_carry_no_organisation.sql`. The `principals` \
         row does carry one and `rls.rs` holds it to a policy — this PR's \
         own correction is that a signup account's identity is a principal \
         in **the installation's own organisation, with no membership**, \
         because `users.id` references `principals(id)` and \
         `principals.org_id` is `not null`. What makes that safe is not \
         being outside the perimeter but being inside it in an organisation \
         the request cannot choose: `accounts::create_signup_user` reads it \
         from `org::of_installation` and writes through `acting_in`, so the \
         handler's lack of a resolved organisation never becomes a free \
         choice of one. An address that already has an account collides on \
         `users_by_email` and both rows roll back. `auth::require` lists the \
         path beside `login`'s",
    ),
    (
        "api/auth.rs",
        "first_signin",
        "The first step of `code+password`, which is the one way in that \
         carries no credential at all at its first step. There is no \
         principal, no session and no organisation — the account it is for \
         has no membership yet, because membership follows the proven \
         address this way is on its way to proving. `auth::require` lists \
         the path beside `login`'s",
    ),
    (
        "api/auth.rs",
        "answer_first_code",
        "The same door, one step along. It answers a code and hands back a \
         handle rather than a session, so there is still nothing that could \
         have recorded an organisation",
    ),
    (
        "api/auth.rs",
        "choose_first_password",
        "The step that finishes it. **This is the request that *creates* the \
         membership** — `accounts::set_first_password` proves the address \
         and `invitations::complete_for` seats them, in one transaction — so \
         there is no organisation to act in until after it has run, and the \
         ones it writes are whichever were waiting on the address. \
         `answer_challenge` is the same shape for the same reason",
    ),
    (
        "api/auth.rs",
        "code_signin",
        "The first step of `code`, and `first_signin`'s reasoning with one \
         thing added. There is no principal, no session and no organisation \
         — and on a deployment that sells organisations this is also the \
         request that *makes the account*, through the same \
         `accounts::create_signup_user` `signup` uses. So the correction on \
         that entry holds here word for word: the identity it writes is a \
         principal in **the installation's own organisation, with no \
         membership**, read from `org::of_installation` and written through \
         `acting_in`, so this handler's lack of a resolved organisation \
         never becomes a free choice of one. `auth::require` lists the path \
         beside `login`'s",
    ),
    (
        "api/auth.rs",
        "answer_code_signin",
        "The step that finishes it, and `choose_first_password`'s shape \
         without the password: it proves the address and seats whatever \
         invitations were waiting on it, in `accounts::prove_email`'s one \
         transaction. So there is no organisation to act in until after it \
         has run, and the ones it writes are whichever the address was \
         invited to. It opens the session, which is what records one",
    ),
    (
        "api/auth.rs",
        "start_google",
        "It mints two handles and answers a URL that is Google's. No \
         principal, no session, no database read at all — the only state it \
         touches is `oauth::google`'s own in-memory map of sign-ins waiting \
         on a browser, which is keyed by a random handle and belongs to no \
         organisation",
    ),
    (
        "api/auth.rs",
        "google_callback",
        "A browser coming back from Google, carrying nothing of ours but a \
         handle. **It is not unauthenticated** — the `state` is 24 random \
         bytes minted when the flow started and deleted on first use, which \
         is `connectors/callback`'s shape exactly — and it is outside the \
         gate for that one's reason: the request was started outside the \
         app, so there is no header and no session to present. What it may \
         write is `create_signup_user`'s account, on `code_signin`'s terms",
    ),
    (
        "api/auth.rs",
        "claim_google",
        "The page trading a one-time handle for a session, which is where \
         that round trip records an organisation. `answer_code_signin` is \
         the same shape one door along and for the same reason",
    ),
    (
        "api/setup.rs",
        "setup_state",
        "Answers before there is an organisation — first boot, between the \
         migrations running and the first administrator existing. It already \
         branches on `principal.org` being absent, and an extractor that \
         refused would turn first boot into a locked door",
    ),
    (
        "api/organizations.rs",
        "create_organization",
        "**It creates the organisation**, so there is none to act in and no \
         principal to resolve one from. `Acting<AppState>` refuses a request \
         with no organisation, which is every call here. Outside the gate for \
         the same reason — `auth::require` lists the path beside \
         `connectors/callback`'s — and authorized the way that one is, by a \
         credential rather than by a session: this deployment's provisioning \
         token, which `provisioning::Provisioning::permits` compares and \
         which is absent on every installation that has not set it. \
         It reaches no existing organisation's rows: the only statements it \
         runs are the inserts that make a new one, and the three best-effort \
         furnishings afterwards are each keyed to the organisation it just \
         wrote",
    ),
    (
        "api/organizations.rs",
        "adopt_organization",
        "**It creates the organisation too**, so the entry above applies \
         whole: there is none to act in and no principal to resolve one \
         from. The difference is only who administers it — an account that \
         already exists rather than one this call mints — and that makes no \
         difference to the extractor. \
         **What is worth stating is what it still cannot reach.** Its request \
         body carries no organisation identifier of any kind, so the only \
         organisation any of its statements name is the one `OrgId::new()` \
         produced inside `Accounts::adopt_organization`. It reads one `users` \
         row by address and writes none, so an account that already exists \
         cannot be altered through it — which is the requirement this \
         endpoint was built to, and it is arranged rather than checked. \
         **The one row it writes that already existed is a session of the \
         adopted person's**, `user_sessions.current_org_id`, and only one \
         that is looking at nothing: somebody who signed up and belongs to \
         nowhere is placed in the organisation this call has just given \
         them, rather than left holding a list of one organisation in which \
         every read is refused. `WHERE current_org_id IS NULL` is what keeps \
         that from being a way to move a session anybody is using, and it \
         names no organisation but the one minted here",
    ),
    (
        "api/selling.rs",
        "subscription_is_stale",
        "**Firetower Cloud is the caller and there is nobody behind it**, so \
         there is no principal to resolve an organisation from — the same \
         shape as `api/organizations.rs`'s two, and authorized by the same \
         provisioning credential rather than by a session. \
         The organisation it names comes out of the request body, which is \
         exactly what `Acting<AppState>` exists to stop a handler trusting, \
         so it is not trusted: `org::registered_here` reads the id back out \
         of a row before anything else sees it, and that is the only `Org` \
         below this line. \
         **What it can reach with it is one column.** \
         `organizations.subscription_seen_at` is a cache of what Firetower \
         Cloud last said, and `Paywall::ask_again` refills it from Firetower \
         Cloud rather than from anything the caller sent. No other table is \
         read or written, and nothing in the request decides the value — \
         which is why an invalidation cannot be made to admit an \
         organisation nobody is paying for",
    ),
    (
        "api/selling.rs",
        "create_my_organisation",
        "**It creates the organisation**, so there is none to act in, which \
         is `api/organizations.rs`'s two entries whole. The difference is \
         who is authorized: not the operator's provisioning credential but \
         **the caller's own session**, and the rule that replaces it is that \
         an account with no membership may create exactly one organisation \
         and becomes its administrator. \
         It reaches no existing organisation's rows — the only statements it \
         runs are `Accounts::adopt_organization`'s, which names an `OrgId` \
         minted inside it, and the three best-effort furnishings afterwards, \
         each keyed to that organisation. The one exception re-registers an \
         organisation the caller already administers and writes nothing at \
         all, and it excludes the installation's own",
    ),
    (
        "api/selling.rs",
        "open_payment_page",
        "**Resolves its organisation from the path and checks it against the \
         caller's memberships**, which is what `administered` does before \
         anything leaves the process. `Acting<AppState>` would resolve the \
         one the *session* is looking at, and that is the wrong one: \
         somebody buying an organisation has no session looking at it — they \
         were in none a moment ago. It writes nothing here and reads one \
         `memberships` row by the user id the session proved",
    ),
    (
        "api/selling.rs",
        "record_subscription",
        "The same, one step along, and for the same reason: the organisation \
         is the one that was just paid for, not the one a session is looking \
         at. It writes nothing here either — what it records is written at \
         Firetower Cloud",
    ),
    (
        "api/selling.rs",
        "read_subscription",
        "A read of what Firetower Cloud holds, keyed the same way and gated \
         by the same `administered`. Nothing in this process is touched",
    ),
    (
        "api/selling.rs",
        "open_billing_portal",
        "The same again, and the organisation is the one in the path rather \
         than the one a session is looking at — `administered` resolves it \
         from the caller's memberships before anything leaves the process, \
         which is the whole of what stands between a session and somebody \
         else's card. It reads one `memberships` row by the user id the \
         session proved and touches nothing else here: what comes back is a \
         URL on the provider's own domain",
    ),
    (
        "api/selling.rs",
        "change_seats",
        "**It spends money and it writes nothing in this process.** The seat \
         count lives at Firetower Cloud; what runs here is `administered`'s \
         one `memberships` read, keyed to the user id the session proved. \
         The organisation is the path's, checked against the caller's \
         memberships — `Acting<AppState>` would resolve whichever one the \
         session happens to be looking at and then charge a different \
         customer's card, which is this list's worst failure wearing a \
         second name",
    ),
    (
        "api/selling.rs",
        "delete_my_organisation",
        "**The organisation it destroys is the one in the path, and it is \
         resolved from the caller's memberships** — `administered` hands \
         back the `Org`, built from the id on the membership row rather than \
         from the URL, which is the one way this handler can name an \
         organisation at all. `Acting<AppState>` would resolve whichever one \
         the *session* is looking at and then delete something else, which \
         is the worst possible version of this defect: a destroy keyed to a \
         path and authorized against a different organisation. \
         Everything below that point is keyed to the resolved `Org` — \
         `Selling::cancel_subscription(org.as_str())` for the billing and \
         `Accounts::delete_organization(&org)` for the delete itself — so \
         nothing in this handler reads or writes through the installation's \
         own organisation. The organisation id that leaves this process to \
         end somebody's subscription is that one, which is the sharpest \
         version of why: a path-keyed cancellation authorized against a \
         different organisation would stop the wrong customer's billing. \
         It also refuses the installation's own organisation outright, \
         twice: here with the sentence a person reads, and again in \
         `delete_organization`",
    ),
    (
        "api/connectors.rs",
        "connector_callback",
        "**Not for the others' reason.** This one does organisation-scoped \
         work — it seals a credential into the vault — and it has no \
         principal to key a state from, because the browser arrives as a \
         redirect from somebody else's authorization server. Its \
         organisation comes off `connector_pending.org_id`, written by the \
         authenticated request that started the authorization and matched by \
         a 192-bit random primary key that is deleted as it is read. \
         `finish` keys its own state from that row — `state.acting_in(&org)` \
         — which is the same seam the extractor uses, reached the one way \
         available here. \
         `api::connectors::tests::a_callback_does_its_work_through_the_organisation_it_claimed` \
         is that asserted",
    ),
];

/// **One more handler taking `State<AppState>` than the list below is a
/// failing test.**
///
/// The count used to be written here and is not any more: it said *an
/// eighth* and slice E made it ten, which is a figure that goes stale every
/// time the list it describes is right. `WITHOUT_AN_ORGANISATION` is the
/// list, and this is what holds it.
///
/// Scans for the extractor rather than for a route, because the extractor is
/// what decides: a handler written `State(state): State<AppState>` resolves
/// the installation's organisation for every component it touches, and one
/// written `Acting(state): Acting<AppState>` cannot.
///
/// **What it deliberately does not count.** Three handlers take
/// `State(_state)` — they are handed a state and use none of it — and three
/// routes in `lib.rs` are outside the generated contract altogether
/// (`/readyz`, the poster route and the preview middleware, all of which
/// answer on a signed hostname or on no identity at all). Neither is what
/// this test is about: it scans `api/` for the extractor, and none of these
/// is in `api/` or has one.
///
/// **This paragraph used to say the second group "cannot reach an
/// organisation's rows", and that was never true.** The poster route and the
/// preview middleware read `artifacts` and `sessions`, which both carry
/// `org_id` — and because they were handed the unmoved state, the
/// organisation they read as was the installation's, which is the defect
/// `isolation::door` exists for. They are still not countable here, because
/// there is no extractor on them to count and no principal for one to
/// resolve from: what decides their organisation is the signed name, through
/// `org::of_artifact` and `org::of_session`. `isolation::door` is where that
/// is held, and it is the list this pair belongs to.
#[test]
fn the_handlers_that_take_no_organisation_are_named() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");

    let mut found: Vec<(String, String)> = Vec::new();
    let mut files = vec![src.join("api.rs")];
    let mut stack = vec![src.join("api")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("the api module") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();

    for path in files {
        let name = path
            .strip_prefix(&src)
            .expect("under src")
            .to_string_lossy()
            .replace('\\', "/");
        // `acting.rs` is the extractor's own module and its documentation
        // shows the before and the after side by side.
        if name == "api/acting.rs" {
            continue;
        }
        let body = std::fs::read_to_string(&path).expect("a source file");
        let mut last = String::new();
        for line in body.lines() {
            if let Some(rest) = line.trim_start().split_once("fn ") {
                if let Some(ident) = rest.1.split(['(', '<']).next() {
                    last = ident.to_string();
                }
            }
            if line.contains("State(state): State<AppState>") {
                found.push((name.clone(), last.clone()));
            }
        }
    }

    for (file, handler, why) in WITHOUT_AN_ORGANISATION {
        let at = found
            .iter()
            .position(|(f, h)| f == file && h == handler)
            .unwrap_or_else(|| {
                panic!(
                    "{file}::{handler} no longer takes `State<AppState>`. If it \
                     takes `Acting<AppState>` now, take it off this list — the \
                     list is the set of handlers that deliberately do not, and \
                     one too many entries invites the next reader to add \
                     another.\n\nWhy it was on it: {why}"
                )
            });
        found.remove(at);
    }

    assert!(
        found.is_empty(),
        "{found:?} take `State<AppState>` and are not on the list. A handler \
         with that extractor resolves the *installation's* organisation for \
         every component it touches, whatever the request is acting in — so \
         it either wants `Acting<AppState>`, which is one word, or it has a \
         reason that belongs in `WITHOUT_AN_ORGANISATION` beside the rest."
    );
}

/// Every file under `src` that builds an installation-keyed `org::Home`, by
/// how many it builds.
///
/// Its own function so that what counts as "installation-keyed" is written
/// once. The two constructors below are the whole rule, and the obvious place
/// to get it wrong is to add a third and only change one caller.
fn installation_keyed() -> std::collections::BTreeMap<String, usize> {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");

    /// Everything above a file's `mod tests` block, which is the crate's
    /// convention for where product code stops.
    fn product(body: &str) -> &str {
        match body.find("\nmod tests {") {
            Some(at) => &body[..at],
            None => body,
        }
    }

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
            // `org.rs` declares both arms; it is the module that defines
            // them, not a component holding one. `isolation/` is this suite,
            // which is `#[cfg(test)]` entire (`lib.rs` gates the module) and
            // whose files have no `mod tests` line for `product` to stop at
            // — including this one, whose own prose names the constructors
            // it counts.
            if name == "org.rs" || name.starts_with("isolation") {
                continue;
            }
            let code = product(&body);
            let held = code.matches("Home::default()").count()
                + code.matches("Home::of_installation()").count();
            if held > 0 {
                found.insert(name, held);
            }
        }
    }
    found
}

// ── a principal id is not an account id ────────────────────────────────

/// Every column that references `principals(id)`, and what writes it.
///
/// **The ratchet for the assumption this directory keeps finding.** Four
/// defects in two days shared one root — a call site written when a person
/// belonged to exactly one organisation — and the fifth was this: a `users.id`
/// bound into a column that references `principals(id)`. That was correct
/// while the backfill in `20261215120000_a_principal_is_a_membership.sql` left
/// `user_id = id` for everybody, and `Whose::PersonAlsoIn` ended it. On
/// Firetower Cloud an account's **anchor** is in the installation's
/// organisation, so an account id names a principal a tenant's request cannot
/// see: the write lands, the read resolves to nobody, and nothing raises.
///
/// So the set of columns is pinned, each with prose saying which it takes and
/// why that is right. The three states an entry can be in:
///
/// * **resolved** — the writer goes through [`crate::access::principal_in`],
///   so the column holds the principal that subject has *in the organisation
///   the row belongs to*. Every column that decides or renders access is this.
/// * **the account's own** — the column is `users.id` by construction, so
///   there is nothing to resolve.
/// * **still an account id** — provenance that renders nowhere today. Named
///   rather than fixed, because each one needs its own read checked and this
///   list is what makes that a ticket instead of a rediscovery.
///
/// A new column referencing `principals(id)` is a failing test, and its
/// author has to say in the pull request which of the three it is.
const NAMES_A_PRINCIPAL: &[(&str, &str, &str)] = &[
    (
        "agent_teams",
        "created_by",
        "still an account id. `AgentTeams::create` binds the person off the \
         request. Provenance: nothing reads it back as a name today, so the \
         cost is a column that will not resolve on the day something does",
    ),
    (
        "artifacts",
        "created_by",
        "still an account id, written by `Db::create_artifact` from the \
         session's owner. Provenance",
    ),
    (
        "auth_policy",
        "updated_by",
        "still an account id — the administrator who last saved the sign-in \
         policy. `auth_policy` is a singleton with no `org_id` at all, so \
         this is the one entry on the list where there is no organisation to \
         resolve *into*: the anchor is as good an answer as any and a \
         per-organisation principal would be the wrong shape. It is read by \
         nothing",
    ),
    (
        "connector_pending",
        "owner",
        "a principal id by construction and not a person's: it is the skill \
         the authorization is for, whose `owner` half of a vault key is \
         resolved from a path through `access::holder_at` — by slug, within \
         the organisation",
    ),
    (
        "consumption_events",
        "ran_as",
        "still an account id — whose subscription a run spent. Read back as \
         an id rather than joined for a name",
    ),
    (
        "directories",
        "created_by",
        "**resolved** through `access::principal_in`. It is one of the three \
         columns the December 23 defect was reported through: a directory \
         created by a signed-up account named its maker's anchor, which its \
         own organisation cannot read",
    ),
    (
        "environments",
        "created_by",
        "still an account id, bound off the request by `Environments::create`. \
         Provenance",
    ),
    (
        "grants",
        "granted_by",
        "**resolved** through `access::principal_in`, in `set_grant` and both \
         of `create_directory`'s inserts. The record of who handed access \
         out, and the half of the defect that rendered",
    ),
    (
        "grants",
        "subject_id",
        "**resolved** through `access::principal_in`, and it is the one that \
         decides access rather than describing it: `directory_access` \
         resolves a person grant through `principals`, so a grant naming an \
         anchor reaches nobody. `access::tests::no_grant_names_a_principal_\
         outside_its_directorys_organisation` is the invariant",
    ),
    (
        "hosts",
        "created_by",
        "still an account id. Rendered — `Access::filed_under` joins \
         `principals` on it for `owner_name`, which an offboarding \
         confirmation draws, so on Firetower Cloud that name is blank. The \
         row is still listed and still offered, so this is a name missing \
         rather than access misjudged",
    ),
    (
        "invitations",
        "invited_by",
        "**resolved** through `access::principal_in`. `Invitations::\
         outstanding` already predicted this in its own comment — *\"the \
         moment an administrator of a second organisation can invite \
         somebody, their principal id is no `users` row: the join yields null \
         and the list shows an outstanding invitation from nobody\"* — and \
         Firetower Cloud's signup is that moment",
    ),
    (
        "projects",
        "created_by",
        "still an account id, bound off the request by `Projects::create`. \
         Provenance",
    ),
    ("roles", "created_by", "still an account id. Provenance"),
    (
        "secrets",
        "created_by",
        "still an account id, and rendered by `Access::filed_under` for \
         `hosts`'s reason. **Not** `secrets.owner`, which is the vault key's \
         other half and is resolved by slug within the organisation",
    ),
    (
        "skill_pins",
        "added_by",
        "still an account id — who attached a skill to a conversation. \
         Provenance",
    ),
    (
        "skill_versions",
        "created_by",
        "still an account id — who wrote a version of a skill. Provenance",
    ),
    (
        "skills",
        "created_by",
        "still an account id, and rendered by `Access::filed_under` for \
         `hosts`'s reason",
    ),
    (
        "teams",
        "created_by",
        "never written. `Access::create_team` names id, org and name and \
         nothing else, so the column is null on every row this product has \
         made",
    ),
    (
        "teams",
        "id",
        "a team's own principal, minted with the team by \
         `provision_principal` under `Whose::Team`. There is no account \
         behind it — `user_id` is null, which is what makes `kind = 'user' \
         AND user_id IS NULL` mean *a person who has left*",
    ),
    (
        "users",
        "id",
        "the account's own anchor, and the reason this whole list exists. \
         `users_are_principals` is what makes an account with no membership \
         have to hold a principal *somewhere*, and `create_signup_user` puts \
         it in the installation's organisation because that is the only one \
         there is at the time. Nothing may resolve this column: it is the \
         definition of the equality everything else stopped being able to \
         assume",
    ),
    (
        "workspaces",
        "created_by",
        "still an account id, and rendered by `Access::filed_under` for \
         `hosts`'s reason",
    ),
];

/// **The set of columns that name a principal has not grown unexamined.**
#[tokio::test]
async fn every_column_that_names_a_principal_says_which_id_it_takes() {
    let db = Db::open_for_test().await.expect("a test database");
    let found: Vec<(String, String)> = sqlx::query_as(
        "SELECT r.relname::text, a.attname::text
           FROM pg_constraint con
           JOIN pg_class r ON r.oid = con.conrelid
           JOIN pg_class f ON f.oid = con.confrelid
           JOIN pg_namespace n ON n.oid = r.relnamespace
           JOIN unnest(con.conkey) k(att) ON TRUE
           JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.att
          WHERE con.contype = 'f' AND array_length(con.conkey, 1) = 1
            AND f.relname = 'principals' AND n.nspname = current_schema()
          ORDER BY 1, 2",
    )
    .fetch_all(&db.pool().unguarded())
    .await
    .expect("asking the catalogue which columns reference `principals`");

    // **The catalogue has to have answered**, for `isolation::joins`'s
    // reason: an empty read makes every assertion below vacuous and the
    // check silently clean.
    assert!(
        found.len() >= 10,
        "{} column(s) reference `principals`, which is not this schema. The \
         list below would then be checking nothing: {found:?}",
        found.len()
    );

    let mut declared: Vec<(String, String)> = NAMES_A_PRINCIPAL
        .iter()
        .map(|(t, c, _)| ((*t).to_string(), (*c).to_string()))
        .collect();
    declared.sort();
    let mut got = found.clone();
    got.sort();
    assert_eq!(
        got, declared,
        "\nthe columns referencing `principals(id)` are not the ones this \
         test holds.\n\nIn the schema: {got:?}\nDeclared here: {declared:?}\n\n\
         A column that references `principals` takes a **principal** id, and \
         the id a client holds for a person is their `users.id`. Those were \
         the same value until `20261215120000_a_principal_is_a_membership.sql`\
         , and on any deployment where somebody belongs to more than one \
         organisation they are not. Say which this one takes: resolved \
         through `access::principal_in`, the account's own by construction, \
         or an account id that still needs a ticket."
    );
}
