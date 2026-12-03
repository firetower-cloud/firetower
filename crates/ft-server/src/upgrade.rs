//! **The upgrade, applied to a database that has history.**
//!
//! Firetower upgrades itself. An operator clicks upgrade, the fleet stops for
//! the length of a `PROTOCOL_VERSION` bump, and the control plane applies
//! every migration it has not applied yet before it answers anything. Nobody
//! is watching. **A migration that refuses to apply is a failed upgrade, not
//! an operator task** — there is no one there to read a hint, stay on an
//! older build, and come back in a fortnight.
//!
//! **Why this file exists, which is the same as why the defect got here.**
//! Every other test in this crate starts from [`Db::open_for_test`], which
//! creates an empty schema and runs the whole migration set into it. So every
//! migration in `migrations/server/` is verified correct *on an empty
//! database* — and on an empty database there are no rows, so there are no
//! nulls, so nothing that counts them can ever refuse. Eight migrations of a
//! multi-tenancy programme passed that way, and one of them could not have
//! applied to any installation that had ever run a session.
//!
//! So this one goes the other way round:
//!
//! 1. apply every migration **before** the programme, through sqlx;
//! 2. seed the result the way a long-running installation holds it — people,
//!    machines, workspaces, sessions, events, agent output, vault rows — with
//!    no `org_id` on any of the tables the programme is about to add one to,
//!    because the columns do not exist yet;
//! 3. apply the rest **through the migrator the control plane itself uses**,
//!    unattended, with nothing allowed to fail.
//!
//! Step 3 is deliberately `Migrator::run` and not `sqlx::raw_sql` over the
//! files. Raw SQL would prove the statements work; it would not prove the
//! upgrade works. The migrator is what checks version order and checksums,
//! wraps each file in its own transaction, and takes the advisory lock — and
//! "the upgrade applies" is a claim about that, not about the SQL in
//! isolation.
//!
//! **What a failure here means.** Not a flaky test and not a fixture to
//! loosen: an installation somewhere cannot take this release.

use std::borrow::Cow;

use sqlx::migrate::{Migration, Migrator};
use sqlx::Executor;

/// The first migration the multi-tenancy programme added.
///
/// Everything below this version is "the installation as it was"; everything
/// from it up is what an operator's upgrade applies. Asserted to match a real
/// file by [`before_the_programme`], so renaming one without changing this
/// leaves a test that seeds nothing and proves nothing.
const PROGRAMME_STARTS_AT: i64 = 20261201121000;

/// Every migration the programme added, by version.
///
/// Written out rather than derived, because this is the list the audit in the
/// pull request covers and a migration that joins the set without joining the
/// list is the thing [`the_programme_is_the_migrations_it_claims`]
/// catches.
const THE_PROGRAMME: [i64; 9] = [
    20261201121000, // skills_path_per_org
    20261201130000, // settings_per_org
    20261202090000, // high_volume_org_release_1
    20261202140000, // vault_per_org
    20261203120000, // agents_and_workspaces_org
    20261204120000, // sessions_org
    20261205120000, // connector_pending_org
    20261205130000, // high_volume_org_release_2
    // row_level_security. Audited for both questions this list exists to ask:
    //
    // **Can it refuse?** Yes, three ways, and all three are deliberate. It
    // refuses if a role called `firetower_tenant` already exists and is a
    // superuser or has BYPASSRLS, because the policies would then be inert
    // and inert security is worse than none. It refuses if the role running
    // the migration cannot be made a member of it, because the control plane
    // would start and then fail every tenant query one request at a time. And
    // it performs the `SET ROLE` itself at the end and refuses if the switch
    // did not take. An upgrade stopping with one of those messages is the
    // right outcome; an upgrade that applied and left the backstop doing
    // nothing is not.
    //
    // **What does it lock?** `ALTER TABLE … ENABLE ROW LEVEL SECURITY` takes
    // ACCESS EXCLUSIVE on each of the 37 org-bearing tables. It is a
    // catalogue write: no scan, no rewrite, no dependence on how many rows
    // the table holds — so `events` and `agent_lines` cost what `roles` does.
    // Measured at 0.2–0.6 s for the whole file against a migrated schema. The
    // control plane applies migrations before it answers anything, so nothing
    // of Firetower's is holding a conflicting lock while it runs.
    20261206120000,
];

/// A migrator holding some of the set, run exactly the way the control plane
/// runs the whole of it.
///
/// `Migrator`'s fields are `#[doc(hidden)]` and semver-exempt — they are
/// public so `migrate!()` can build one in a const context. Using them is the
/// price of running a *prefix* of the set through the real machinery rather
/// than replaying the files by hand, and it is worth paying: a hand-replay
/// cannot show that `Migrator::run` will apply the remainder on top, which is
/// the whole claim. If a future sqlx moves them, this stops compiling, which
/// is the loud kind of failure.
fn some_of_the_set(keep: impl Fn(i64) -> bool) -> Migrator {
    Migrator {
        migrations: Cow::Owned(
            sqlx::migrate!("../../migrations/server")
                .iter()
                .filter(|m| keep(m.version))
                .cloned()
                .collect::<Vec<Migration>>(),
        ),
        ..Migrator::DEFAULT
    }
}

/// A schema of its own, with every migration *before* the programme in it.
///
/// A plain `PgPool` rather than a [`Db`](crate::db::Db): a `Db` is the thing
/// that runs all of the migrations, which is precisely what must not happen
/// yet.
async fn before_the_programme() -> sqlx::PgPool {
    let schema = format!("test_{}", ulid::Ulid::new().to_string().to_lowercase());
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .after_connect(move |conn, _| {
            let schema = schema.clone();
            Box::pin(async move {
                conn.execute(format!("CREATE SCHEMA IF NOT EXISTS {schema}").as_str())
                    .await?;
                conn.execute(format!("SET search_path TO {schema}, public").as_str())
                    .await?;
                Ok(())
            })
        })
        .connect(&crate::db::pool::test_url())
        .await
        .expect("these tests need Postgres. Start it with `just db`, or set DATABASE_URL");

    let as_it_was = some_of_the_set(|v| v < PROGRAMME_STARTS_AT);
    assert!(
        as_it_was.iter().next().is_some(),
        "nothing is older than {PROGRAMME_STARTS_AT} — the version in this file matches no \
         migration, so there would be nothing to seed and nothing to prove"
    );
    as_it_was
        .run(&pool)
        .await
        .expect("the installation as it was before this programme");
    pool
}

/// **The upgrade.** Everything the installation has not applied yet, through
/// the migrator the control plane uses, with nothing allowed to refuse.
async fn and_then_the_upgrade(pool: &sqlx::PgPool) {
    sqlx::migrate!("../../migrations/server")
        .run(pool)
        .await
        .expect(
            "the upgrade has to apply unattended. A migration that refuses here is an \
             installation that cannot take this release — there is nobody at the keyboard \
             during an upgrade to read a hint and act on it",
        );
}

/// One organisation's worth of an installation that has been used.
///
/// `$1` is the organisation's id and `$2` the one person's slug. Written as
/// statements against the schema rather than through `Db`, because `Db` is on
/// the far side of the migration and its inserts fill in the very column this
/// is meant not to have.
///
/// **Every table the programme puts `org_id` on is represented**, and that is
/// the point rather than thoroughness for its own sake: `SET NOT NULL` over
/// an empty table proves nothing, and there are twenty-six of them across the
/// eight files. The paths differ per organisation because the pre-programme
/// indexes this seeds under are `unique (path)` with no organisation in them
/// — which is the bug three of these migrations fix, and not one a seed may
/// walk into while setting up.
const AN_INSTALLATION_IN_USE: &[&str] = &[
    "INSERT INTO organizations (id, name) VALUES ($1, $1)",
    "INSERT INTO principals (id, org_id, kind, slug, name) \
     VALUES ($1 || '_p', $1, 'user', $2, $2)",
    "INSERT INTO users (id, org_id, username, password_hash) VALUES ($1 || '_p', $1, $2, 'x')",
    "INSERT INTO hosts (id, org_id, name, state, compute, path, created_by) \
     VALUES ($1 || '_h', $1, 'fire-01', 'Online', '{}'::jsonb, ('u.' || $2)::ltree, $1 || '_p')",
    "INSERT INTO workspaces (id, host_id, created_by, name, path) \
     VALUES ($1 || '_w', $1 || '_h', $1 || '_p', 'Ledger', ('u.' || $2 || '.ledger')::ltree)",
    "INSERT INTO workspace_repos (workspace_id, position, slug, base, branch) \
     VALUES ($1 || '_w', 0, 'acme/web', 'main', 'work')",
    "INSERT INTO sessions (id, user_id, workspace_id, title, prompt, agent, status) \
     VALUES ($1 || '_s', $1 || '_p', $1 || '_w', 'Weighing the log', 'do it', \
             'ClaudeCode', 'Ended')",
    "INSERT INTO session_controls (session_id, kind, value) \
     VALUES ($1 || '_s', 'permission', 'ask')",
    // A worker's event, which has a host and a place in that host's sequence.
    "INSERT INTO events (host_id, seq, session_id, payload) \
     VALUES ($1 || '_h', 1, $1 || '_s', '{\"k\":1}'::jsonb)",
    // And a control-plane event, which has neither. `events.host_id` has been
    // nullable since `20260918120000_local_events.sql`, so this is the row
    // that proves release 2 does not reach an organisation through the host:
    // a backfill that only joined `hosts` would leave this one null for ever.
    "INSERT INTO events (host_id, seq, session_id, payload) \
     VALUES (NULL, NULL, $1 || '_s', '{\"k\":2}'::jsonb)",
    "INSERT INTO agent_lines (session_id, line_no, line) \
     VALUES ($1 || '_s', 1, 'a line of output'), ($1 || '_s', 2, 'and another')",
    "INSERT INTO agents (user_id, kind, mode) VALUES ($1 || '_p', 'ClaudeCode', 'ask')",
    "INSERT INTO agent_presence (host_id, kind, installed) \
     VALUES ($1 || '_h', 'ClaudeCode', true)",
    "INSERT INTO agent_accounts (id, user_id, kind, name, mode, credential_key, path) \
     VALUES ($1 || '_a', $1 || '_p', 'ClaudeCode', 'work', 'ask', $1 || '_k', \
             ('u.' || $2 || '.work')::ltree)",
    "INSERT INTO agent_account_limits (account_id, scope, status) \
     VALUES ($1 || '_a', 'five_hour', 'ok')",
    "INSERT INTO agent_account_switches (session_id, to_account_id, after_line) \
     VALUES ($1 || '_s', $1 || '_a', 1)",
    "INSERT INTO agent_control_preferences (user_id, agent, kind, value) \
     VALUES ($1 || '_p', 'ClaudeCode', 'permission', 'ask')",
    "INSERT INTO agent_fallbacks (session_id) VALUES ($1 || '_s')",
    "INSERT INTO skills (id, org_id, path, name, slug, description) \
     VALUES ($1 || '_sk', $1, ('d.' || $2 || '.ledger')::ltree, 'Ledger', 'ledger', 'a skill')",
    "INSERT INTO skill_versions (id, skill_id, version, frontmatter, body) \
     VALUES ($1 || '_sv', $1 || '_sk', 1, '{}'::jsonb, 'body')",
    "INSERT INTO skill_pins (session_id, skill_id, version_id) \
     VALUES ($1 || '_s', $1 || '_sk', $1 || '_sv')",
    "INSERT INTO preview_annotations (id, session_id, user_id, port, snapshot, note) \
     VALUES ($1 || '_pa', $1 || '_s', $1 || '_p', 3000, '{}'::jsonb, 'look at this')",
    "INSERT INTO deliveries (id, to_session, body) VALUES ($1 || '_d', $1 || '_s', 'a message')",
    // A teardown owed by a machine that was away, for a session row that is
    // already gone. It deliberately outlives the session, which is why it
    // reaches an organisation through its host and not through `session_id`.
    "INSERT INTO owed_teardowns (host_id, session_id) VALUES ($1 || '_h', $1 || '_s_gone')",
    "INSERT INTO connector_pending (state, skill_id, owner, verifier) \
     VALUES ($1 || '_state', $1 || '_sk', $1 || '_p', 'v')",
    // This person's git token, sealed before organisations existed, and the
    // line the audit chain kept when it was written.
    //
    // **The install's own ssh identity is not here**, and that is the
    // pre-programme key refusing it rather than an omission: `secrets_pkey`
    // is `(scope, name, owner)` with no organisation, `owner` is the empty
    // string for anything the install owns, and two organisations therefore
    // cannot both hold one. That collision is the bug
    // `20261202140000_vault_per_org.sql` exists to fix. It is seeded once, by
    // [`an_installation_of`].
    "INSERT INTO secrets (scope, name, owner, version, wrapped_key, ciphertext) \
     VALUES ('git', 'github', $1 || '_p', 1, '\\x00'::bytea, '\\x01'::bytea)",
    "INSERT INTO secret_access (scope, name, owner, action, reason, at, digest) \
     VALUES ('git', 'github', $1 || '_p', 'Write', 'connected', now(), '\\x02'::bytea)",
];

/// Plant one organisation's history.
async fn an_installation_in_use(pool: &sqlx::PgPool, org: &str, slug: &str) {
    for sql in AN_INSTALLATION_IN_USE {
        sqlx::query(sql)
            .bind(org)
            .bind(slug)
            .execute(pool)
            .await
            .unwrap_or_else(|e| panic!("seeding {org}: {sql}\n{e}"));
    }
}

/// The rest of what a single-tenant installation holds: which organisation it
/// is, and the settings it has accumulated.
async fn an_installation_of(pool: &sqlx::PgPool, org: &str) {
    sqlx::query("INSERT INTO installation (org_id, named_at) VALUES ($1, now())")
        .bind(org)
        .execute(pool)
        .await
        .expect("the installation row");
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES \
           ('setup.completed', 'true'), ('telemetry.enabled', 'true'), \
           ('telemetry.salt', 'a-salt')",
    )
    .execute(pool)
    .await
    .expect("the settings an installation has by now");
    // The key Firetower dials out with. One per installation before this
    // programme — `owner` is the empty string, which is how the vault spells
    // "the install's own" — and one per organisation after it.
    for sql in [
        "INSERT INTO secrets (scope, name, owner, version, wrapped_key, ciphertext) \
         VALUES ('firetower', 'ssh-identity', '', 1, '\\x00'::bytea, '\\x01'::bytea)",
        "INSERT INTO secret_access (scope, name, owner, action, reason, at, digest) \
         VALUES ('firetower', 'ssh-identity', '', 'Write', 'first boot', now(), \
                 '\\x03'::bytea)",
    ] {
        sqlx::query(sql)
            .execute(pool)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }
}

async fn count(pool: &sqlx::PgPool, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(pool)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

/// **The acceptance criterion.** A database seeded as a pre-programme
/// installation takes the whole programme, unattended, with nothing refused.
///
/// This is the test that was missing. Against `main` before this ticket it
/// fails on `20261205130000_high_volume_org_release_2.sql`, which counts the
/// `events` and `agent_lines` rows with no organisation and raises — because
/// the background backfill that was supposed to have emptied them only starts
/// when the control plane comes up, which is *after* migrations run.
#[tokio::test]
async fn an_installation_with_history_upgrades_unattended() {
    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    an_installation_of(&pool, "org_one").await;

    // The state the acceptance criterion names: rows in the high-volume
    // tables, and no organisation on any of them, because the column is not
    // there yet.
    assert_eq!(count(&pool, "SELECT count(*) FROM events").await, 2);
    assert_eq!(count(&pool, "SELECT count(*) FROM agent_lines").await, 2);
    assert_eq!(count(&pool, "SELECT count(*) FROM sessions").await, 1);
    assert_eq!(count(&pool, "SELECT count(*) FROM secrets").await, 2);
    assert_eq!(count(&pool, "SELECT count(*) FROM workspaces").await, 1);
    let unscoped: i64 = count(
        &pool,
        "SELECT count(*) FROM information_schema.columns
          WHERE table_schema = current_schema() AND column_name = 'org_id'
            AND table_name IN ('events', 'agent_lines', 'sessions', 'secrets', 'workspaces')",
    )
    .await;
    assert_eq!(
        unscoped, 0,
        "none of these carries an organisation yet — that is what makes this \
         an installation from before the programme"
    );

    and_then_the_upgrade(&pool).await;

    // Every row still there, and every one of them attributed.
    for table in [
        "events",
        "agent_lines",
        "sessions",
        "secrets",
        "secret_access",
        "workspaces",
        "workspace_repos",
        "agents",
        "agent_presence",
        "agent_accounts",
        "agent_account_limits",
        "agent_account_switches",
        "agent_control_preferences",
        "agent_fallbacks",
        "session_controls",
        "skill_pins",
        "preview_annotations",
        "deliveries",
        "owed_teardowns",
        "connector_pending",
    ] {
        let rows = count(&pool, &format!("SELECT count(*) FROM {table}")).await;
        assert!(
            rows > 0,
            "{table} is empty after the upgrade — a seed that plants nothing \
             there asserts nothing about it"
        );
        let filed = count(
            &pool,
            &format!("SELECT count(*) FROM {table} WHERE org_id = 'org_one'"),
        )
        .await;
        assert_eq!(filed, rows, "every row of {table} is the organisation's");
    }
}

/// **Release 2's inline backfill resolves every row**, including the ones no
/// host can answer for.
///
/// Two separate claims, and the second is the one an empty database cannot
/// make: a `SET NOT NULL` that applies proves there is no null *left*, and
/// says nothing about whether the value put there is the right one.
#[tokio::test]
async fn release_2_files_every_event_and_line_under_its_own_session() {
    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    an_installation_of(&pool, "org_one").await;
    and_then_the_upgrade(&pool).await;

    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM events e JOIN sessions s ON s.id = e.session_id
              WHERE e.org_id <> s.org_id",
        )
        .await,
        0,
        "no event is filed under an organisation that is not its session's"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM agent_lines a JOIN sessions s ON s.id = a.session_id
              WHERE a.org_id <> s.org_id",
        )
        .await,
        0,
        "and no line of agent output is"
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM events WHERE host_id IS NULL").await,
        1,
        "the control-plane event is still there — it is the one a backfill \
         that only joined `hosts` would have left behind"
    );
}

/// **Two organisations, and release 2 gives each its own.**
///
/// A pre-programme installation has one organisation, so the test above
/// cannot fail on this: an inline backfill that reached for
/// `(SELECT org_id FROM installation)`, or for the first organisation it
/// found, or for a constant, would pass it perfectly happily. This is the
/// assertion that distinguishes them.
///
/// The second organisation goes in with raw SQL because there is no supported
/// way to create one — the same reason `isolation::World::next_door` gives.
#[tokio::test]
async fn release_2_gives_each_organisation_its_own_rows() {
    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    an_installation_in_use(&pool, "org_two", "ana").await;
    an_installation_of(&pool, "org_one").await;

    and_then_the_upgrade(&pool).await;

    // Both halves of the pair, counted straight at the pool with no
    // organisation in the query, so neither can pass against an empty table.
    for (org, expected) in [("org_one", 2), ("org_two", 2)] {
        assert_eq!(
            count(
                &pool,
                &format!("SELECT count(*) FROM events WHERE org_id = '{org}'")
            )
            .await,
            expected,
            "{org} keeps its own events rather than having them filed next door"
        );
        assert_eq!(
            count(
                &pool,
                &format!("SELECT count(*) FROM agent_lines WHERE org_id = '{org}'")
            )
            .await,
            expected,
        );
    }
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM events e JOIN sessions s ON s.id = e.session_id
              WHERE e.org_id <> s.org_id",
        )
        .await,
        0,
        "and nothing is misfiled in either direction"
    );
}

/// **The vault upgrade applies when there is no `installation` row to
/// attribute a secret to.**
///
/// `20261202140000_vault_per_org.sql` used to raise here, on the grounds that
/// the state "should be impossible". Nothing in the schema says so: neither
/// `secrets` nor `secret_access` has a foreign key to `organizations` or to
/// `installation`, while `installation` is itself `ON DELETE CASCADE` from
/// `organizations`. "Should be impossible" is an argument about one build's
/// call ordering, and the cost of being wrong is a failed upgrade on
/// somebody's installation.
#[tokio::test]
async fn the_vault_upgrades_with_no_installation_row() {
    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    // No `an_installation_of`: the organisation is there, the row that names
    // it as home is not.
    assert_eq!(count(&pool, "SELECT count(*) FROM installation").await, 0);

    and_then_the_upgrade(&pool).await;

    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM secrets WHERE org_id = 'org_one'"
        )
        .await,
        1,
        "the secret is attributed to the organisation that is there — the \
         bootstrap one, which is what the installation row would have named"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM secret_access WHERE org_id = 'org_one'"
        )
        .await,
        1,
        "and so is the audit chain"
    );
}

/// **And when there is no organisation at all.**
///
/// A vault row that names no organisation cannot be opened by anything from
/// this release on: every read of `secrets` is `WHERE org_id = $1`, and the
/// `$1` comes from the organisation resolver, which has nothing to resolve.
/// Keeping it would mean inventing an owner, and inventing an owner for a
/// credential is the failure this whole programme is about. So it goes, and
/// the upgrade carries on — which is the same answer
/// `20261205120000_connector_pending_org.sql` already gives for a
/// half-finished browser redirect.
#[tokio::test]
async fn the_vault_upgrades_with_no_organisation_at_all() {
    let pool = before_the_programme().await;
    sqlx::query(
        "INSERT INTO secrets (scope, name, owner, version, wrapped_key, ciphertext)
         VALUES ('firetower', 'ssh-identity', '', 1, '\\x00'::bytea, '\\x01'::bytea)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO secret_access (scope, name, owner, action, reason, at, digest)
         VALUES ('firetower', 'ssh-identity', '', 'Write', 'first boot', now(), '\\x02'::bytea)",
    )
    .execute(&pool)
    .await
    .unwrap();

    and_then_the_upgrade(&pool).await;

    assert_eq!(count(&pool, "SELECT count(*) FROM secrets").await, 0);
    assert_eq!(count(&pool, "SELECT count(*) FROM secret_access").await, 0);
}

/// **The gate release 2 keeps is one that cannot fire — and it still has to
/// fire if the chain it rests on is ever relaxed.**
///
/// The inline backfill is complete because every row can reach an
/// organisation: `events.session_id` and `agent_lines.session_id` are
/// `NOT NULL` with foreign keys to `sessions`, `sessions.user_id` is
/// `NOT NULL` with one to `users`, and `users.org_id` is `NOT NULL` — see
/// `backfill::tests::an_organisation_is_always_reachable_from_a_row`, which
/// asserts that against the live catalogue.
///
/// This takes the foreign key away, which is the only way to plant a row the
/// backfill cannot resolve, and requires the migration to refuse rather than
/// apply a constraint that would break the install.
#[tokio::test]
async fn release_2_still_refuses_a_row_that_can_reach_no_organisation() {
    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    an_installation_of(&pool, "org_one").await;

    // Everything up to release 2, so the column exists to leave null.
    some_of_the_set(|v| v < 20261205130000)
        .run(&pool)
        .await
        .expect("everything before release 2");

    sqlx::query("ALTER TABLE events DROP CONSTRAINT events_session_id_fkey")
        .execute(&pool)
        .await
        .expect("relaxing the chain the backfill rests on");
    sqlx::query(
        "INSERT INTO events (host_id, seq, session_id, payload)
         VALUES (NULL, NULL, 'a_session_that_is_not_there', '{}'::jsonb)",
    )
    .execute(&pool)
    .await
    .expect("an event with nothing to resolve");

    let refused = sqlx::migrate!("../../migrations/server")
        .run(&pool)
        .await
        .expect_err("release 2 must refuse rather than apply a constraint that breaks the install");
    let said = refused.to_string();
    for naming in ["events", "agent_lines", "organisation"] {
        assert!(
            said.contains(naming),
            "the refusal has to name what is owed — {naming:?} is not in {said:?}"
        );
    }

    // And it refused as a whole. The backfill, the count and the `ALTER` are
    // one transaction, so there is no half-applied state to reason about
    // afterwards.
    let required: String = sqlx::query_scalar(
        "SELECT is_nullable FROM information_schema.columns
          WHERE table_schema = current_schema()
            AND table_name = 'events' AND column_name = 'org_id'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(required, "YES", "nothing was applied");
}

/// The files the audit covers are the ones the set actually has.
///
/// A migration added to the programme without being listed is a migration
/// nobody audited for whether it refuses and what it locks.
#[tokio::test]
async fn the_programme_is_the_migrations_it_claims() {
    let found: Vec<i64> = sqlx::migrate!("../../migrations/server")
        .iter()
        .map(|m| m.version)
        .filter(|v| *v >= PROGRAMME_STARTS_AT)
        .collect();
    assert_eq!(
        found,
        THE_PROGRAMME.to_vec(),
        "the migrations at or after {PROGRAMME_STARTS_AT} are not the ones this \
         file lists. Anything added to the set has to be audited for whether it \
         can refuse and what it locks — see the pull request that added this test."
    );
}
