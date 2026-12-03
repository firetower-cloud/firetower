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
/// list is the thing [`the_programme_is_the_migrations_it_claims`] catches.
///
/// **The first three shipped in `firetower-v0.68.0` and can never be edited
/// again** — not even their comments, because sqlx checksums the bytes. See
/// [`a_published_migration_is_never_edited`].
///
/// **Eleven of the nineteen do one table's worth of work each**, which is the
/// shape of the fix rather than an accident of taste. Two of them hold a
/// single statement because a procedure may only commit part-way through
/// when the `CALL` that reached it is outside a transaction block — see
/// [`a_no_transaction_migration_holds_one_statement`]. The rest are split so
/// that no transaction ever holds `ACCESS EXCLUSIVE` on one of the two large
/// tables while waiting for a lock on the other.
const THE_PROGRAMME: [i64; 19] = [
    20261201121000, // skills_path_per_org          published in v0.68.0
    20261201130000, // settings_per_org             published in v0.68.0
    20261202090000, // high_volume_org_release_1    published in v0.68.0
    20261202140000, // vault_per_org
    20261203120000, // agents_and_workspaces_org
    20261204120000, // sessions_org
    20261205120000, // connector_pending_org
    20261205130000, // high_volume_org_release_2          the batched procedure
    20261205130100, // high_volume_org_backfill_run       the bulk pass
    20261205130200, // high_volume_org_checked            the gate, read-only
    20261205130210, // events_org_promised                closes the race
    20261205130220, // agent_lines_org_promised           closes the race
    20261205130300, // high_volume_org_backfill_catch_up
    20261205130400, // events_org_validated               the scan that blocks nothing
    20261205130410, // agent_lines_org_validated          the scan that blocks nothing
    20261205130500, // events_org_required                set not null
    20261205130510, // agent_lines_org_required           set not null
    // row_level_security. Audited for the three questions this list exists to
    // ask:
    //
    // **Can it refuse?** Yes, four ways, and all four are deliberate. It
    // refuses if a role called `firetower_tenant` already exists and is a
    // superuser or has BYPASSRLS, because the policies would then be inert
    // and inert security is worse than none; if the role could not be created
    // at all; if the role running the migration cannot be made a member of
    // it, because the control plane would start and then fail every tenant
    // query one request at a time; and it performs the `SET ROLE` itself at
    // the end and refuses if the switch did not take. An upgrade stopping
    // with one of those messages is the right outcome; an upgrade that
    // applied and left the backstop doing nothing is not.
    //
    // **What does it lock?** `ALTER TABLE … ENABLE ROW LEVEL SECURITY` takes
    // ACCESS EXCLUSIVE on each of the 37 org-bearing tables. It is a
    // catalogue write: no scan, no rewrite, no dependence on how many rows
    // the table holds — so `events` and `agent_lines` cost what `roles` does.
    // Measured at 0.2–0.6 s for the whole file against a migrated schema. It
    // takes those locks one table at a time and holds them to the end of its
    // own transaction, which is why it is last: it waits for nothing.
    //
    // **May it share a transaction?** Yes, and it wants to — every statement
    // in it is a catalogue write and the gate at the end has to see the
    // grants the rest of it made.
    20261206120000,
    // connectors_org. The same three questions:
    //
    // **Can it refuse?** No, and that is a property it was given rather than
    // one it happened to have. The backfill joins `skills` on
    // `connectors.skill_id`, which is `primary key references skills(id) on
    // delete cascade`, and `skills.org_id` has been `not null` since that
    // table was created — so no row can be left null for `set not null` to
    // trip over. The `delete from connectors where org_id is null` in front
    // of it holds even if that chain is ever relaxed, which is the shape
    // `20261205120000_connector_pending_org.sql` took for the same reason.
    // The foreign key it adds validates values that all came out of
    // `skills.org_id`, which already carries the identical foreign key, so it
    // cannot find one `organizations` does not have. The policy is created
    // under an `if not exists` on `pg_policy`.
    //
    // **What does it lock?** ACCESS EXCLUSIVE on `connectors` alone, plus
    // SHARE ROW EXCLUSIVE on `organizations` while the foreign key is added.
    // `add column` with no default is a catalogue write; the `update`, the
    // `set not null` and the foreign key each read the table once. That is
    // one row per imported plugin that declares a server — tens on a large
    // installation, bounded by what somebody has imported rather than by
    // anything that grows with use — which is why this is one transaction
    // and not the staged shape `events` and `agent_lines` needed. Measured
    // on PostgreSQL 17 against a migrated schema holding 200 connectors —
    // far more than any installation has — at 15 ms for the whole file.
    //
    // **May it share a transaction?** Yes, and it must: `set not null` has to
    // see the backfill, and the policy has to see the column.
    20261207120000,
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

/// The whole set, run the way the control plane runs it.
fn the_whole_set() -> Migrator {
    some_of_the_set(|_| true)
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
    the_whole_set().run(pool).await.expect(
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
/// an empty table proves nothing, and there are twenty-seven of them across
/// the nine files. The paths differ per organisation because the pre-programme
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
    // The server that bundle declares. The address is the same in both
    // organisations on purpose: it is what makes
    // `connectors::credential_key` resolve across them before
    // `20261207120000_connectors_org.sql` scopes the `min()`, so a seed with
    // two distinct addresses would leave that migration applying over rows
    // that never collided.
    "INSERT INTO connectors (skill_id, server, url, auth) \
     VALUES ($1 || '_sk', 'ledger', 'https://mcp.ledger.test/mcp', 'oauth')",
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
        "connectors",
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

/// **The connector backfill files each row under its own bundle's
/// organisation**, and the policy lands on the table it just gave one to.
///
/// Two claims an installation with one organisation cannot make. `update
/// connectors c set org_id = k.org_id from skills k where k.id = c.skill_id`
/// is one join away from reading the organisation off `installation`, and
/// against a single tenant the two are indistinguishable. The second claim is
/// the one that is easy to forget rather than easy to get wrong:
/// `20261206120000_row_level_security.sql` finds its tables in the catalogue
/// *at the moment it runs*, so a table that gains an `org_id` afterwards is
/// covered only because the migration that gave it one says so.
#[tokio::test]
async fn connectors_are_filed_under_the_bundle_they_hang_off() {
    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    an_installation_in_use(&pool, "org_two", "ana").await;
    an_installation_of(&pool, "org_one").await;

    // Both organisations' bundles name the identical address, which is what
    // made the shared credential key cross them in the first place.
    assert_eq!(
        count(&pool, "SELECT count(DISTINCT url) FROM connectors").await,
        1,
        "the two organisations have to be at one address or this proves \
         nothing about the key that is shared between them"
    );

    and_then_the_upgrade(&pool).await;

    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM connectors c JOIN skills k ON k.id = c.skill_id
              WHERE c.org_id <> k.org_id",
        )
        .await,
        0,
        "a connector is filed under an organisation that is not its bundle's"
    );
    for org in ["org_one", "org_two"] {
        assert_eq!(
            count(
                &pool,
                &format!("SELECT count(*) FROM connectors WHERE org_id = '{org}'")
            )
            .await,
            1,
            "{org} keeps its own connector rather than having it filed next door"
        );
    }

    // And the backstop is on it, which the catalogue loop in the
    // row-level-security migration could not have done — it ran first.
    let guarded: i64 = count(
        &pool,
        "SELECT count(*) FROM pg_class c
           JOIN pg_policy p ON p.polrelid = c.oid
          WHERE c.relname = 'connectors'
            AND c.relnamespace = current_schema()::regnamespace
            AND p.polname = 'org_isolation' AND c.relrowsecurity",
    )
    .await;
    assert_eq!(
        guarded, 1,
        "`connectors` gained an organisation and no policy came with it. \
         Every migration that adds an `org_id` from here on has to enable row \
         level security and create the policy itself"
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

    let refused = the_whole_set()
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

    // And it refused before changing the shape of the table.
    //
    // **This is no longer one transaction, and the claim is narrower than it
    // used to be.** The backfill is `20261205130100`, which commits a batch
    // at a time on purpose, and the count is the start of `20261205130200`;
    // what remains true, and is what matters, is that the count comes before
    // the first statement that narrows the column and shares its transaction
    // with it. So a refusal leaves rows that had an organisation to find
    // carrying it — which is work the next attempt does not repeat — and
    // leaves `org_id` still nullable, which is the thing that would otherwise
    // have broken the installation.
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
/// nobody audited for whether it refuses, what it locks, and whether it may
/// share a transaction with anything.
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

/// **A `-- no-transaction` migration holds exactly one statement**, and
/// anything that must run outside a transaction is in one.
///
/// This is the invariant the non-blocking half of the programme rests on, and
/// it is invisible in the files themselves, so it is asserted here.
///
/// sqlx hands a migration to Postgres as a single simple-Query message
/// (`conn.execute(&*migration.sql)`, which takes the unprepared path because
/// a migration carries no bind arguments). Postgres wraps a simple query
/// holding **more than one** statement in an implicit transaction block. So
/// `-- no-transaction` removes sqlx's own `BEGIN` and nothing else: the
/// second statement added to one of these files puts the block straight back,
/// and `CREATE INDEX CONCURRENTLY` fails with "cannot run inside a
/// transaction block" while a procedure's `COMMIT` fails with "invalid
/// transaction termination".
///
/// Those failures are loud, which is the only reason this is a convenience
/// rather than the last line of defence. It exists so that the person who
/// adds the statement finds out from a test that explains why, instead of
/// from a Postgres error that reads like a bug in their SQL.
#[tokio::test]
async fn a_no_transaction_migration_holds_one_statement() {
    /// The file with its `--` comments removed. Crude on purpose: none of
    /// these files contains a string literal, let alone one with `--` in it,
    /// and the check is worth more as something a reader can confirm at a
    /// glance than as a SQL lexer.
    fn code(sql: &str) -> String {
        sql.lines()
            .map(|l| l.split("--").next().unwrap_or("").trim_end())
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string()
    }

    let mut single = 0;
    for m in sqlx::migrate!("../../migrations/server").iter() {
        let code = code(&m.sql);
        if m.no_tx {
            single += 1;
            assert_eq!(
                code.matches(';').count(),
                1,
                "{} is marked `-- no-transaction` but holds more than one statement. \
                 Postgres wraps a multi-statement simple query in an implicit \
                 transaction block, so the opt-out stops working and whatever needed \
                 to be outside a transaction fails on the first installation that has \
                 rows in it. Give the extra statement a file of its own.\n{code}",
                m.version
            );
            assert!(
                code.ends_with(';'),
                "{}'s only statement has to be the whole of it",
                m.version
            );
        } else {
            let lowered = code.to_lowercase();
            assert!(
                !lowered.contains("concurrently") && !lowered.starts_with("call "),
                "{} runs something that cannot be inside a transaction block, but it \
                 is not marked `-- no-transaction`. The header has to be the literal \
                 first bytes of the file — sqlx tests it with \
                 `sql.starts_with(\"-- no-transaction\")`, so a blank line or a comment \
                 above it silently turns it off.",
                m.version
            );
        }
    }
    assert!(
        single >= 2,
        "only {single} migrations opt out of a transaction, which is fewer than the \
         programme ships. Either a file lost its header or this test is looking at \
         the wrong directory."
    );
}

/// **A row that arrives while the upgrade is running is work, not a
/// failure.**
///
/// This is the defect that made the previous release 2 abort on any
/// installation that was being used. The file was one transaction, but the
/// connection is READ COMMITTED, so every statement in it took a fresh
/// snapshot: the backfill filled in what it could see, and the count that
/// followed saw a later table. A row inserted and committed in between was
/// invisible to the first and plainly null to the second, so the gate raised
/// `check_violation` and the whole upgrade came down. One row was enough.
///
/// **No existing test could catch it**, and that is the interesting part.
/// Every other test in this file seeds an installation and then applies
/// migrations with nothing else writing, so the window never opens. A test
/// that proves unattended upgrade only because the database is quiet is not
/// proving unattended upgrade.
///
/// The interleaving is done by stepping the migrator rather than by racing a
/// thread, so it is deterministic: the row goes in at exactly the point the
/// bulk backfill has finished and the gate has not yet run.
#[tokio::test]
async fn release_2_takes_a_row_that_arrives_while_it_is_running() {
    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    an_installation_of(&pool, "org_one").await;

    // Up to and including the bulk backfill, which has now filled in every
    // row it could see.
    some_of_the_set(|v| v <= 20261205130100)
        .run(&pool)
        .await
        .expect("everything through the bulk backfill");
    assert_eq!(
        count(&pool, "SELECT count(*) FROM events WHERE org_id IS NULL").await,
        0,
        "the bulk pass filled in what was there when it ran"
    );

    // And now the product writes, the way it does throughout an unattended
    // upgrade. Neither row carries an organisation: this is a build that
    // predates the column being required.
    for sql in [
        "INSERT INTO events (host_id, seq, session_id, payload)
         VALUES ('org_one_h', 9001, 'org_one_s', '{\"k\":3}'::jsonb)",
        "INSERT INTO agent_lines (session_id, line_no, line)
         VALUES ('org_one_s', 3, 'a line written mid-upgrade')",
    ] {
        sqlx::query(sql)
            .execute(&pool)
            .await
            .unwrap_or_else(|e| panic!("a write that lands mid-upgrade: {sql}\n{e}"));
    }
    assert_eq!(
        count(&pool, "SELECT count(*) FROM events WHERE org_id IS NULL").await,
        1,
        "which leaves a row the backfill has already walked past"
    );

    // The gate must read that as work rather than as corruption. Against the
    // predicate this replaces — `count(*) where org_id is null` — this is the
    // line that failed, and with it the operator's whole upgrade.
    some_of_the_set(|v| v <= 20261205130200)
        .run(&pool)
        .await
        .expect(
            "a row that simply has not been filled in yet is not a row that can reach \
             no organisation, and must not refuse the upgrade",
        );

    // **And from here the set of unattributed rows is closed.** The two `NOT
    // VALID` constraints are not checked against the rows already in the
    // table, but they are enforced on every write from the moment they are
    // recorded — which is what makes the remaining steps finite while the
    // product carries on writing. They are a file per table so that neither
    // is held shut while the other waits for a lock; see
    // `20261205130210_events_org_promised.sql`.
    some_of_the_set(|v| v <= 20261205130220)
        .run(&pool)
        .await
        .expect("the two promises");

    let refused = sqlx::query(
        "INSERT INTO events (host_id, seq, session_id, payload)
         VALUES ('org_one_h', 9002, 'org_one_s', '{\"k\":4}'::jsonb)",
    )
    .execute(&pool)
    .await
    .expect_err("an insert with no organisation has to be refused once the gate has run");
    assert!(
        refused.to_string().contains("events_org_id_not_null"),
        "refused by the wrong thing: {refused}"
    );

    and_then_the_upgrade(&pool).await;

    // The row that arrived mid-upgrade was filled in by the catch-up pass,
    // and filed under its own session's organisation rather than a guess.
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM events e JOIN sessions s ON s.id = e.session_id
              WHERE e.org_id IS DISTINCT FROM s.org_id",
        )
        .await,
        0,
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM events").await, 3);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM events WHERE org_id = 'org_one'"
        )
        .await,
        3,
        "including the one written after the pass that was meant to cover it"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM agent_lines WHERE org_id = 'org_one'"
        )
        .await,
        3,
    );
}

/// **A migration that has been published is never edited again** — not its
/// statements, and not its comments either.
///
/// sqlx records a SHA-384 of each migration's bytes in `_sqlx_migrations`,
/// and on every start it checks what is on disk against what it recorded. A
/// file that no longer hashes to what it did stops the control plane with
/// `migration <version> was previously applied but has been modified`, before
/// any migration runs. **No retry recovers it**: the bytes are wrong on every
/// subsequent start too, so the installation stays down until somebody with
/// a shell puts the old file back. That is the worst failure this programme
/// can produce, and it lands on exactly the installations an upgrade is
/// supposed to rescue.
///
/// **A comment is bytes.** This branch edited only a comment in
/// `20261202090000` — correcting a genuinely wrong explanation of why
/// `CREATE INDEX CONCURRENTLY` was not used — and a real `firetower-v0.68.0`
/// installation would not start. The correction now lives in
/// `20261205130000_high_volume_org_release_2.sql`, which has never shipped,
/// and the wrong paragraph stays where it is.
///
/// The digests are what `git show firetower-v0.68.0:<path> | shasum -a 384`
/// produces. **If this test fails, do not update the digest.** Put the file
/// back and make the change somewhere that has not shipped.
#[test]
fn a_published_migration_is_never_edited() {
    /// Version, the release that published it, and the SHA-384 it had there.
    const PUBLISHED: &[(i64, &str, &str)] = &[
        (
            20261201121000,
            "firetower-v0.68.0",
            "62b56bcd669491598dccc03c450c50ab399bce2afde2b0267e7be15fa1992832\
             7f2b15f09fba62eaebb88b898f200b63",
        ),
        (
            20261201130000,
            "firetower-v0.68.0",
            "5d7ff86338657c5ee50eca08fd837c4da60a586fa54e25f7350becad531c71a7\
             b5a11b0742a46614f77f16099b32bc25",
        ),
        (
            20261202090000,
            "firetower-v0.68.0",
            "f9287e4e85c0e5e950b4685f8f6a4b3db95ce1007ff33dada0566415c6385c86\
             5f94fa36caad973b81076855683a88e3",
        ),
    ];

    for (version, release, published) in PUBLISHED {
        let found = sqlx::migrate!("../../migrations/server")
            .iter()
            .find(|m| m.version == *version)
            .unwrap_or_else(|| {
                panic!(
                    "migration {version} is gone, and it shipped in {release}. Renaming or \
                     removing a published migration is the same failure as editing one: \
                     sqlx has its version recorded and will not find it."
                )
            })
            .checksum
            .iter()
            .fold(String::new(), |mut hex, b| {
                use std::fmt::Write;
                let _ = write!(hex, "{b:02x}");
                hex
            });

        assert_eq!(
            found, *published,
            "{version} no longer hashes to what {release} published. Every installation \
             that has taken {release} records the old digest, so this file is now the \
             thing that stops their control plane starting — including if all that \
             changed was a comment or how a line was wrapped. Put the file back and make \
             the change in a migration that has not shipped."
        );
    }
}
