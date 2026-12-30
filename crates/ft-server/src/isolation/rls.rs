//! The backstop, proved the only way it can be: by asking without a filter.
//!
//! **What makes a test here different from every other test in this suite.**
//! `surfaces.rs` asks the product's own methods for the organisation next
//! door's rows and is told nothing, and that is a test of the `WHERE org_id =
//! $1` slices B and C put there. Every assertion in it would pass on a build
//! with no policy anywhere, because the filter in the query already did the
//! work. It has to: that is what it is for. It now runs with the policies
//! switched off so that it stays that test — see
//! [`World::without_the_policies`].
//!
//! So an RLS test written the same way proves nothing about RLS. The only
//! statement that distinguishes the two layers is one with **no filter in it
//! at all** — `SELECT org_id FROM sessions`, nothing more.
//!
//! **And it has to be asked on the default path**, which is the whole point
//! of the slice rather than a detail of the test. A query that forgets its
//! organisation has usually also forgotten [`crate::org::Scoped`]: the two
//! are the same lapse. A backstop that only applied where somebody had
//! already reached for `Scoped` would apply to the queries that did not need
//! it. So [`an_unfiltered_read_on_the_default_path_sees_one_organisation`]
//! goes through `Db::pool` with nothing resolved, nothing scoped and nothing
//! anybody had to remember.
//!
//! **"The default path" is a claim that has already been wrong once here, so
//! it is worth being exact about.** The first version of that test was built
//! on [`World`] — and `World` makes both of its tenants with `Db::as_org`,
//! which *keys* the pool to an organisation somebody already resolved. So it
//! never reached `db::pool::Pool::org`'s installation arm: the arm that has
//! to go and look, and the arm that was failing open. A security review
//! proved by execution that a cold cache and a failed lookup both returned
//! every seeded organisation's rows, and that both of these tests passed
//! throughout.
//!
//! The lesson is narrower than "write better tests". It is that a fixture
//! which builds its subject the convenient way can route the test around the
//! only code that matters. `an_installation_with_a_neighbour` exists to avoid
//! `Db::as_org` entirely, and the two states that leaked —
//! [`an_unfiltered_read_with_the_organisation_unresolved_sees_nothing_of_theirs`]
//! and
//! [`an_unfiltered_read_is_refused_when_the_installation_row_cannot_be_read`]
//! — have an assertion each.
//!
//! **And the control on the control.** This programme has repeatedly produced
//! checks that cannot fail — nine or more — so a negative assertion is not
//! trusted here on its own. Three things guard it:
//!
//! 1. [`World::built`] already refuses to run unless the organisation next
//!    door holds rows in every table a surface claims to cover, counted with
//!    unscoped, unguarded SQL straight at the pool. An empty table cannot
//!    make these pass.
//! 2. [`the_same_unscoped_read_leaks_with_the_policies_off`] takes the
//!    policies off and runs the identical statement, table by table, and
//!    **requires** the leak to appear. A test that still passed with every
//!    policy dropped would fail that one.
//! 3. [`every_org_bearing_table_is_under_a_policy`] asks the catalogue rather
//!    than the fixture, so a table that gains an `org_id` and no policy is a
//!    failure here even though no surface covers it yet.
//!
//! The other half is that the deployment-wide reads must keep working:
//! [`the_deployment_wide_handle_still_sees_every_organisation`] is the one
//! assertion here that is not a negative, and it is about the sweeps rather
//! than about a tenant.

use super::*;
use crate::db::pool::{ORG_SETTING, TENANT_ROLE};
use sqlx::Row as _;

/// The statement that is the whole point: one column, one table, no `WHERE`.
///
/// Built here rather than at each call site so that nobody can quietly add a
/// filter to it. A filter is what the other half of this suite tests.
fn unfiltered(table: &str) -> String {
    assert!(
        table.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
        "{table:?} is not a table name"
    );
    format!("SELECT org_id FROM {table}")
}

/// Every table the fixture plants in and audits.
///
/// Flattened from `surfaces.rs`, which is the one place this programme lists
/// them, and deduplicated because two surfaces may both write `hosts`.
fn planted_tables() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = super::surfaces::EVERY_ROW
        .iter()
        .flat_map(|rows| rows.iter().map(|(table, _)| *table))
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// What a statement with no filter in it sees through one of `World`'s
/// tenant handles.
///
/// **Not the default path, and the name used to say it was.** `World` builds
/// both tenants with `Db::as_org`, which keys the pool to an organisation
/// somebody already resolved — so a test written on this helper never touches
/// installation resolution, which is exactly where the fail-open was. That
/// mistake is why `an_installation_with_a_neighbour` exists below, and why
/// the test that carries the claim is built on it instead.
async fn unfiltered_through_a_fixed_handle(w: &World, table: &str) -> Vec<String> {
    sqlx::query_scalar::<_, String>(&unfiltered(table))
        .fetch_all(w.a.db.pool())
        .await
        .unwrap_or_else(|e| panic!("reading {table} with no filter at all: {e}"))
}

/// The same, through a `Scoped` — the path the convention asks for.
///
/// Kept beside the one above because the two have to agree: a guard that
/// worked on the careful path and not on the careless one would be protecting
/// the queries that did not need protecting.
async fn unfiltered_as_a_tenant(w: &World, table: &str) -> Vec<String> {
    let scoped = w.a.db.scoped().await.expect("this organisation");
    sqlx::query_scalar::<_, String>(&unfiltered(table))
        .fetch_all(scoped.pool())
        .await
        .unwrap_or_else(|e| panic!("reading {table} with no filter as {TENANT_ROLE}: {e}"))
}

/// The same statement with the guard deliberately off, for the arm that has
/// to leak and for the deployment-wide reads.
async fn unfiltered_unguarded(w: &World, table: &str) -> Vec<String> {
    sqlx::query_scalar::<_, String>(&unfiltered(table))
        .fetch_all(&w.a.db.pool().unguarded())
        .await
        .unwrap_or_else(|e| panic!("reading {table} with no filter, unguarded: {e}"))
}

/// Turn the shipped policies off, or back on, for one table.
///
/// `DISABLE`/`ENABLE ROW LEVEL SECURITY` rather than dropping and recreating
/// the policy, so what is switched back on is the thing the migration wrote
/// and not a paraphrase of it. Straight at the pool: this is DDL, and the
/// constrained role does not own these tables.
async fn policies(w: &World, table: &str, on: bool) {
    let verb = if on { "ENABLE" } else { "DISABLE" };
    sqlx::query(&format!("ALTER TABLE {table} {verb} ROW LEVEL SECURITY"))
        .execute(&w.a.db.pool().unguarded())
        .await
        .unwrap_or_else(|e| panic!("{verb} ROW LEVEL SECURITY on {table}: {e}"));
}

// ── the proof ─────────────────────────────────────────────────────────

/// Every table the fixture plants in, read with no filter through a handle
/// keyed to one organisation.
///
/// Worth having, because it covers twenty-odd tables rather than the four the
/// resolving fixture below can plant cheaply — but it is **not** the test
/// that carries the claim. See
/// [`an_unfiltered_read_on_the_default_path_sees_one_organisation`].
#[tokio::test]
async fn an_unfiltered_read_through_a_resolved_handle_sees_nothing_of_theirs() {
    let w = World::built().await;
    for table in planted_tables() {
        let got = unfiltered_through_a_fixed_handle(&w, table).await;
        w.none_of_theirs(
            &format!("SELECT org_id FROM {table} — no filter, keyed handle"),
            Ok(got),
            &[w.b.org.as_str()],
        );
    }
    w.finish();
}

/// And the same through a `Scoped`, so the two paths cannot diverge.
#[tokio::test]
async fn an_unfiltered_read_as_the_tenant_role_sees_nothing_of_theirs() {
    let w = World::built().await;
    for table in planted_tables() {
        let got = unfiltered_as_a_tenant(&w, table).await;
        w.none_of_theirs(
            &format!("SELECT org_id FROM {table} — no filter, as {TENANT_ROLE}"),
            Ok(got),
            &[w.b.org.as_str()],
        );
    }
    w.finish();
}

/// The same statements, with the policies off, **must** leak.
///
/// Without this the test above is a sentence rather than a result: a negative
/// assertion passes for any reason at all, including the wrong ones — an
/// empty table, a typo in a table name, a fixture that stopped planting. So
/// this takes the policy off one table at a time, runs the identical
/// statement through the identical handle, and fails if the organisation next
/// door's rows do *not* come back.
///
/// It is the question "would this test still pass with every policy dropped?"
/// made executable, table by table.
#[tokio::test]
async fn the_same_unscoped_read_leaks_with_the_policies_off() {
    let w = World::built().await;
    let mut silent = Vec::new();
    for table in planted_tables() {
        policies(&w, table, false).await;
        let got = unfiltered_through_a_fixed_handle(&w, table).await;
        policies(&w, table, true).await;

        if !got.iter().any(|org| org == w.b.org.as_str()) {
            silent.push(format!(
                "{table}: with row-level security off, `{}` returned {} row(s) and \
                 none of them was the organisation next door's",
                unfiltered(table),
                got.len()
            ));
        }
    }
    assert!(
        silent.is_empty(),
        "these tables do not leak even with the policy taken off, so the test \
         that says they do not leak with it on is proving nothing:\n\n{}\n",
        silent.join("\n")
    );
}

/// And the deployment-wide handle still sees everything, which is what the
/// sweeps depend on.
///
/// The other half of the same fact. If this ever starts returning one
/// organisation's rows, the scheduler stops firing the other's schedules and
/// the start-up sweep stops clearing their stuck account switches — a
/// regression that no assertion in `surfaces.rs` could see, because every one
/// of those is about *not* seeing something.
#[tokio::test]
async fn the_deployment_wide_handle_still_sees_every_organisation() {
    let w = World::built().await;
    let mut hidden = Vec::new();
    for table in planted_tables() {
        let got = unfiltered_unguarded(&w, table).await;
        if !got.iter().any(|org| org == w.b.org.as_str()) {
            hidden.push(table);
        }
    }
    assert!(
        hidden.is_empty(),
        "the installation's own handle can no longer see the organisation next \
         door in {hidden:?}. The deployment-wide queries — the scheduler sweeps, \
         `deployment_claimed`, `backfill::rows_without_an_organisation`, the \
         start-up sweep over `agent_account_switches` — all read through it, and \
         every one of them is now returning one tenant's rows"
    );
}

// ── the role, which is the keystone ───────────────────────────────────

/// **`SET LOCAL ROLE` constrains a superuser connection**, which is the one
/// fact the whole design rests on.
///
/// This test replaces a deliberate tripwire. `the_shipped_role_bypasses_every
/// _policy` in `db::tx_overhead` asserted the *wrong* behaviour on purpose —
/// that the role Firetower connects as bypasses every policy — so that it
/// would fail the moment somebody fixed it. It has been retired, and this is
/// what took its place.
///
/// What it pins, in order: the session is still the privileged role every
/// installation connects as, so this is not passing because somebody quietly
/// changed `DATABASE_URL`; the tenant path has switched away from it; and the
/// role it switched to has neither attribute that would make a policy inert.
#[tokio::test]
async fn the_tenant_path_runs_as_a_role_the_policies_apply_to() {
    let w = World::built().await;

    // The default handle, deliberately: the question is what an ordinary
    // statement runs as, not what a careful one does.
    let row = sqlx::query(
        "SELECT current_user::text AS now_acting,
                session_user::text AS connected_as,
                (SELECT rolsuper FROM pg_roles WHERE rolname = current_user) AS acting_super,
                (SELECT rolbypassrls FROM pg_roles WHERE rolname = current_user) AS acting_bypass,
                (SELECT rolsuper OR rolbypassrls FROM pg_roles WHERE rolname = session_user)
                    AS connected_privileged,
                current_setting($1, true) AS org",
    )
    .bind(ORG_SETTING)
    .fetch_one(w.a.db.pool())
    .await
    .unwrap();

    assert!(
        row.get::<bool, _>("connected_privileged"),
        "the role these tests connect as is no longer privileged. That is not a \
         failure of this change — it is the assumption underneath it going away. \
         Slice D's whole claim is that RLS applies *even though* every shipped \
         installation connects as the cluster's bootstrap superuser, and this is \
         what keeps that claim being tested rather than assumed"
    );
    assert_eq!(
        row.get::<String, _>("now_acting"),
        TENANT_ROLE,
        "a statement on the tenant path is still running as the role the server \
         connected with, so every policy in the schema is bypassed and slice D is \
         doing nothing at all"
    );
    assert!(
        !row.get::<bool, _>("acting_super") && !row.get::<bool, _>("acting_bypass"),
        "{TENANT_ROLE} has SUPERUSER or BYPASSRLS, so the policies do not apply to \
         it either. The role switch is happening and buying nothing"
    );
    assert_eq!(
        row.get::<Option<String>, _>("org").as_deref(),
        Some(w.a.org.as_str()),
        "the organisation the policies read is not this one's"
    );
    assert_ne!(
        row.get::<String, _>("connected_as"),
        TENANT_ROLE,
        "the session itself is {TENANT_ROLE}, so this test is not showing that a \
         privileged connection was constrained — it is showing an unprivileged one \
         staying unprivileged"
    );
}

/// Both settings are undone by the commit, so nothing rides a pooled
/// connection into the next caller's request.
///
/// The failure this guards is specific and would be invisible: a session-level
/// `SET` instead of a `SET LOCAL` leaves the connection holding one tenant's
/// organisation, and the next request to be handed that connection reads
/// through it. Every assertion would still pass; the leak is between
/// requests, not inside one.
#[tokio::test]
async fn the_role_and_the_organisation_do_not_outlive_the_transaction() {
    let w = World::built().await;
    let scoped = w.a.db.scoped().await.unwrap();

    // Enough statements that a two-connection test pool has handed the same
    // connection back and out again several times.
    for _ in 0..8 {
        let _: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
            .fetch_one(scoped.pool())
            .await
            .unwrap();
    }

    // Asked through the deployment handle, which never sets either, so
    // whatever it sees was left behind by the statements above.
    let row = sqlx::query("SELECT current_user::text AS acting, current_setting($1, true) AS org")
        .bind(ORG_SETTING)
        .fetch_one(&w.a.db.pool().unguarded())
        .await
        .unwrap();

    assert_ne!(
        row.get::<String, _>("acting"),
        TENANT_ROLE,
        "the role outlived its transaction and is still set on a pooled \
         connection"
    );
    // **Empty, not absent, and the difference is load-bearing.** A `SET
    // LOCAL` of a custom setting does not remove it at the commit — the
    // setting now exists on the session and reverts to the empty string. So
    // "it did not outlive the transaction" is `''` rather than `NULL`, and
    // the policy says `nullif(…, '')` so that the empty string matches
    // nothing however anybody names an organisation. Asserted as the exact
    // value rather than "not ours", because the day this starts coming back
    // `NULL` or carrying a value is the day one of those two facts changed.
    let left_behind = row.get::<Option<String>, _>("org");
    assert!(
        matches!(left_behind.as_deref(), None | Some("")),
        "the organisation outlived its transaction and is still set on a pooled \
         connection — the next request handed this connection would read through \
         somebody else's organisation. Left behind: {left_behind:?}"
    );
}

/// And the empty string the commit leaves behind matches no row.
///
/// The other half of the fact above. `nullif(…, '')` in the policy is what
/// makes it true; without it a connection that had carried an organisation
/// and then skipped the preamble would be asking `org_id = ''`, which is only
/// safe for as long as nobody names an organisation that — and
/// `organizations.id` is free text.
#[tokio::test]
async fn the_empty_organisation_a_commit_leaves_behind_matches_nothing() {
    let w = World::built().await;
    let plain = w.a.db.pool().unguarded();
    let mut tx = plain.begin().await.unwrap();
    sqlx::query("SELECT set_config('role', $1, true), set_config($2, '', true)")
        .bind(TENANT_ROLE)
        .bind(ORG_SETTING)
        .execute(&mut *tx)
        .await
        .unwrap();

    let mut visible = Vec::new();
    for table in planted_tables() {
        let seen: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        if seen != 0 {
            visible.push(format!("{table}: {seen}"));
        }
    }
    tx.commit().await.unwrap();

    assert!(
        visible.is_empty(),
        "an organisation set to the empty string — which is what a committed \
         transaction leaves on the connection — can still read rows: {visible:?}"
    );
}

/// A connection holding the role and **no** organisation sees nothing.
///
/// The direction to fail in, and the reason the role and the organisation are
/// written by one statement rather than two. A policy that defaulted to
/// visible would turn a dropped preamble into a silent full-table read;
/// `current_setting(…, true)` returns NULL instead, and `org_id = NULL` is
/// NULL rather than true.
///
/// Reached by hand rather than through the pool, deliberately: the shipped
/// path cannot produce this state, which is the point — this is what the
/// policy does if it ever does.
#[tokio::test]
async fn a_connection_that_never_named_an_organisation_sees_nothing() {
    let w = World::built().await;
    let plain = w.a.db.pool().unguarded();
    let mut tx = plain.begin().await.unwrap();
    sqlx::query("SELECT set_config('role', $1, true)")
        .bind(TENANT_ROLE)
        .execute(&mut *tx)
        .await
        .unwrap();

    let mut visible = Vec::new();
    for table in planted_tables() {
        let seen: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        if seen != 0 {
            visible.push(format!("{table}: {seen}"));
        }
    }
    tx.commit().await.unwrap();

    assert!(
        visible.is_empty(),
        "a connection that switched to {TENANT_ROLE} and never named an \
         organisation can still read rows, so a dropped preamble is a full-table \
         read rather than an empty one: {visible:?}"
    );
}

/// The write half: this role cannot put a row into the organisation next
/// door, or move one there.
///
/// Free, in the sense that it falls out of having no `WITH CHECK` clause — the
/// `USING` expression is what an insert is tested against as well. Worth an
/// assertion anyway, because "cannot read" and "cannot write" are different
/// claims and a reader of the migration should not have to work out which one
/// it bought.
#[tokio::test]
async fn the_tenant_role_cannot_write_into_the_organisation_next_door() {
    let w = World::built().await;
    let scoped = w.a.db.scoped().await.unwrap();

    let planted = w.rows_next_door("hosts", "id").await;
    let theirs = planted.first().expect("a machine next door").clone();

    let stolen = sqlx::query("UPDATE hosts SET name = 'stolen' WHERE id = $1")
        .bind(&theirs)
        .execute(scoped.pool())
        .await
        .expect("an update that matches nothing is not an error");
    assert_eq!(
        stolen.rows_affected(),
        0,
        "an UPDATE with no organisation in it changed the organisation next \
         door's machine {theirs}"
    );

    let smuggled =
        sqlx::query("INSERT INTO org_settings (org_id, key, value) VALUES ($1, 'smuggled', 'yes')")
            .bind(w.b.org.as_str())
            .execute(scoped.pool())
            .await;
    assert!(
        smuggled.is_err(),
        "a row was written into the organisation next door from a handle scoped \
         to this one"
    );

    // And nothing of theirs moved, which `refused` alone would not show.
    let after = w.rows_next_door("hosts", "id").await;
    w.none_of_theirs_destroyed("the unscoped UPDATE above", &planted, &after);
    w.finish();
}

// ── the schema, asked of the catalogue rather than of the fixture ─────

/// Every table that carries an organisation is under a policy.
///
/// The fixture covers what somebody wrote a surface for. This covers what is
/// actually in the schema, so a table that gains an `org_id` in a later
/// migration and no policy fails here on the day it lands rather than on the
/// day somebody notices.
///
/// `installation` is the one exclusion and the migration says why: it is the
/// row that *answers* "which organisation is this", so a policy requiring the
/// organisation to already be set would make it unreadable and nothing could
/// resolve one.
#[tokio::test]
async fn every_org_bearing_table_is_under_a_policy() {
    let (db, _) = Db::open_for_test_owned().await.unwrap();

    let rows = sqlx::query(
        "SELECT c.relname::text AS table_name,
                c.relrowsecurity AS enabled,
                EXISTS (SELECT 1 FROM pg_policy p
                         WHERE p.polrelid = c.oid AND p.polname = 'org_isolation')
                    AS has_policy
           FROM pg_class c
           JOIN pg_namespace n ON n.oid = c.relnamespace
           JOIN pg_attribute a ON a.attrelid = c.oid
          WHERE n.nspname = current_schema()
            AND c.relkind = 'r'
            AND a.attname = 'org_id'
            AND a.attnum > 0
            AND NOT a.attisdropped
          ORDER BY 1",
    )
    .fetch_all(&db.pool().unguarded())
    .await
    .unwrap();

    let mut bare = Vec::new();
    let mut covered = Vec::new();
    for row in &rows {
        let name: String = row.get("table_name");
        if name == "installation" {
            assert!(
                !row.get::<bool, _>("enabled"),
                "installation is under row-level security. It is the row that says \
                 which organisation this is, so a policy on it means nothing can \
                 ever resolve one and the control plane cannot start"
            );
            continue;
        }
        if !row.get::<bool, _>("enabled") || !row.get::<bool, _>("has_policy") {
            bare.push(name);
        } else {
            covered.push(name);
        }
    }

    assert!(
        bare.is_empty(),
        "these tables carry an organisation and nothing enforces it: {bare:?}. \
         The migration finds them in the catalogue, so a table here means one was \
         added after it ran — add a migration that covers it"
    );
    assert!(
        covered.len() >= 38,
        "thirty-eight org-bearing tables are under a policy — thirty-seven when \
         slice D landed, and `connectors` since it gained an organisation — and \
         {} are now. Fewer is coverage that went away: if that is deliberate, \
         say which in the pull request body and move this number. The floor read \
         36 against 37 tables, which let one lose its policy in silence",
        covered.len()
    );

    // And every table the fixture plants in is one of them, so the two
    // inventories cannot drift apart silently.
    let missing: Vec<&str> = planted_tables()
        .into_iter()
        .filter(|table| !covered.iter().any(|one| one == table))
        .collect();
    assert!(
        missing.is_empty(),
        "surfaces.rs plants rows in {missing:?}, which the schema says are not \
         under a policy. One of the two lists is wrong"
    );
}

/// The migration and the server agree about the two names that have to match.
///
/// They are written in two files in two languages, and a typo in either is a
/// control plane whose every tenant query fails — or worse, one whose policies
/// read a setting nobody writes and which therefore hide everything. Cheap to
/// check, and it is the kind of drift this programme has already had.
#[test]
fn the_migration_and_the_pool_name_the_same_role_and_setting() {
    const MIGRATION: &str =
        include_str!("../../../../migrations/server/20261206120000_row_level_security.sql");
    assert!(
        MIGRATION.contains(&format!("create role {TENANT_ROLE}")),
        "the migration does not create the role db::pool switches to ({TENANT_ROLE})"
    );
    assert!(
        MIGRATION.contains(&format!("current_setting(''{ORG_SETTING}'', true)")),
        "the policies do not read the setting db::pool writes ({ORG_SETTING})"
    );
}

// ── the reason FORCE is not used, checked rather than asserted ────────

/// A role that owns a table and is not a superuser.
///
/// Left behind between runs, deliberately: `CREATE ROLE` is cluster-wide
/// while the grants are not. The password is in the clear for the same reason
/// the development Postgres credentials are two identical words in
/// `compose.yaml` — it is a disposable database on loopback, rebuilt by the
/// next `just db`.
const PROBE_OWNER: &str = "ft_rls_probe";
const PROBE_PASSWORD: &str = "probe";

/// The test URL with a different role on it.
fn with_credentials(url: &str, user: &str, password: &str) -> String {
    let (scheme, rest) = url.split_once("://").expect("a postgres url");
    let host = rest.rsplit_once('@').map(|(_, h)| h).unwrap_or(rest);
    format!("{scheme}://{user}:{password}@{host}")
}

/// **`FORCE ROW LEVEL SECURITY` would break every deployment-wide read**, and
/// that is why the migration does not use it.
///
/// The obvious reading of that migration is that `FORCE` was forgotten: it is
/// the word that makes a policy apply to the table's owner, and leaving it out
/// looks like the mistake. It is not, and this programme has been burned often
/// enough by written reasons that turned out to be false — `vault::names()`
/// claiming it was "never reachable from a request" while two handlers called
/// it — that the reason is executed here rather than left in prose.
///
/// The shape is the one an operator who did not want to run as the bootstrap
/// superuser would end up with: a role that owns the tables and has no special
/// attributes. Against that role, `FORCE` turns the deployment-wide reads —
/// the scheduler sweeps, `deployment_claimed`, the start-up sweep over
/// `agent_account_switches` — from "every organisation's rows" into "none",
/// silently. Against the superuser every installation actually connects as it
/// would change nothing at all, because a superuser bypasses a forced policy
/// exactly as it bypasses an unforced one.
///
/// So: inert where it is harmless, harmful where it is not, and worth nothing
/// on the path under test — the tenant path runs as [`TENANT_ROLE`], which
/// does not own these tables and is subject to the policy either way. That
/// last clause is the one the final assertion holds.
#[tokio::test]
async fn forcing_row_level_security_would_break_the_deployment_wide_reads() {
    let (db, _) = Db::open_for_test_owned().await.unwrap();
    let schema: String = sqlx::query_scalar("SELECT current_schema()")
        .fetch_one(&db.pool().unguarded())
        .await
        .unwrap();

    // Raced for by every test in the suite, so a loser is not a failure.
    sqlx::query(&format!(
        "DO $$ BEGIN \
           CREATE ROLE {PROBE_OWNER} LOGIN PASSWORD '{PROBE_PASSWORD}' \
             NOSUPERUSER NOBYPASSRLS; \
         EXCEPTION WHEN duplicate_object THEN NULL; END $$;"
    ))
    .execute(&db.pool().unguarded())
    .await
    .unwrap();

    for statement in [
        format!("GRANT USAGE, CREATE ON SCHEMA {schema} TO {PROBE_OWNER}"),
        // The membership that lets an owner of this shape reach the tenant
        // role at all — the same grant the migration makes for whoever runs
        // it, here because this role did not exist when that ran.
        format!("GRANT {TENANT_ROLE} TO {PROBE_OWNER}"),
        "CREATE TABLE force_probe (org_id text NOT NULL, note text NOT NULL)".into(),
        format!("INSERT INTO force_probe VALUES ('org_here', 'ours'), ('{NEXT_DOOR}', 'theirs')"),
        format!("ALTER TABLE force_probe OWNER TO {PROBE_OWNER}"),
        format!("GRANT SELECT ON force_probe TO {TENANT_ROLE}"),
        "ALTER TABLE force_probe ENABLE ROW LEVEL SECURITY".into(),
        format!(
            "CREATE POLICY org_isolation ON force_probe \
             USING (org_id = current_setting('{ORG_SETTING}', true))"
        ),
    ] {
        sqlx::query(&statement)
            .execute(&db.pool().unguarded())
            .await
            .unwrap_or_else(|e| panic!("{statement}: {e}"));
    }

    let theirs = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .after_connect({
            let schema = schema.clone();
            move |conn, _| {
                let schema = schema.clone();
                Box::pin(async move {
                    sqlx::query(&format!("SET search_path TO {schema}, public"))
                        .execute(&mut *conn)
                        .await?;
                    Ok(())
                })
            }
        })
        .connect(&with_credentials(
            &crate::db::pool::test_url(),
            PROBE_OWNER,
            PROBE_PASSWORD,
        ))
        .await
        .expect("connecting as an unprivileged owner");

    let unforced: i64 = sqlx::query_scalar("SELECT count(*) FROM force_probe")
        .fetch_one(&theirs)
        .await
        .unwrap();
    assert_eq!(
        unforced, 2,
        "an unprivileged owner cannot read its own table through an unforced \
         policy, so the premise of this test is wrong rather than its conclusion"
    );

    sqlx::query("ALTER TABLE force_probe FORCE ROW LEVEL SECURITY")
        .execute(&db.pool().unguarded())
        .await
        .unwrap();

    let forced: i64 = sqlx::query_scalar("SELECT count(*) FROM force_probe")
        .fetch_one(&theirs)
        .await
        .unwrap();
    assert_eq!(
        forced, 0,
        "FORCE ROW LEVEL SECURITY no longer hides an unprivileged owner's own \
         rows from it. That is the whole reason the migration leaves FORCE off — \
         if PostgreSQL has changed here, the reason written in \
         `20261206120000_row_level_security.sql` needs rewriting, and FORCE may \
         now be worth adding"
    );

    // And the thing FORCE was supposed to buy was already there without it:
    // the tenant role does not own this table, so the policy applied to it in
    // both states.
    let mut tx = theirs.begin().await.unwrap();
    sqlx::query("SELECT set_config('role', $1, true), set_config($2, $3, true)")
        .bind(TENANT_ROLE)
        .bind(ORG_SETTING)
        .bind("org_here")
        .execute(&mut *tx)
        .await
        .unwrap();
    let constrained: i64 = sqlx::query_scalar("SELECT count(*) FROM force_probe")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        constrained, 1,
        "with FORCE on, the tenant role sees {constrained} row(s) rather than its \
         own one — so FORCE is changing what the tenant path sees after all, and \
         the claim that it buys nothing there is wrong"
    );

    sqlx::query("ALTER TABLE force_probe NO FORCE ROW LEVEL SECURITY")
        .execute(&db.pool().unguarded())
        .await
        .unwrap();
    let back: i64 = sqlx::query_scalar("SELECT count(*) FROM force_probe")
        .fetch_one(&theirs)
        .await
        .unwrap();
    assert_eq!(back, 2, "taking FORCE off gave the owner its rows back");
}

// ── the ratchet on the opt-out ────────────────────────────────────────

/// Every place in the **product** that turns the guard off, and what for.
///
/// Not a style list. `Pool::unguarded` is the one way past the backstop, and
/// the way a default dies is that it becomes the cheapest way to make a
/// failing test pass — one call site at a time, each of them individually
/// reasonable. That is how sixty pasted copies of `access::filed_where`
/// happened in this codebase, and every one of those was a collision nobody
/// meant to ship.
///
/// So the number is pinned. Adding a call site is a failing test, which makes
/// it a decision somebody takes rather than a line that slips through review.
/// Raising a number here is allowed; doing it without saying which query and
/// why, in the pull request, is not.
const DELIBERATELY_UNGUARDED: &[(&str, usize, &str)] = &[
    (
        "api/connectors.rs",
        1,
        "claim_pending, which takes an authorization back off the row a \
         browser returns carrying. It is the same circularity of_installation \
         is unguarded for: `connector_pending` carries org_id and therefore a \
         policy, the policy is set from the pool key, and the row is what \
         *answers* which organisation the authorization is for — so a read \
         that had to know already could only ever find rows belonging to the \
         installation's. The key is 192 random bits and the delete consumes \
         the row, so reaching one at all is proof of possession and there is \
         nothing to enumerate. The write beside it needs no opt-out: \
         remember_pending runs on the request's own keyed handle",
    ),
    (
        "accounts.rs",
        14,
        "deployment_claimed, which has to agree with create_first_admin about \
         whether anybody exists anywhere; create_first_admin itself, which \
         writes the organisation a policy would hold it to; \
         create_organization, which is slice E's supported path and is the \
         sharpest of the three — every row it writes belongs to an \
         organisation that does not exist when its transaction opens, and \
         unlike create_first_admin it runs on an installation that *has* one, \
         so the default path would set the policies to the installation's and \
         the WITH CHECK on principals, memberships, teams, directories and \
         grants would refuse every insert. Not a narrower answer: a \
         transaction that cannot commit. \
         `creating_an_organisation_needs_the_guard_off` runs it through a \
         guarded handle and holds it to failing, so this entry is pinned by \
         something that breaks rather than only by this list; \
         adopt_organization, which is the same act for somebody who already \
         has an account — `POST /api/v1/organizations/for-existing-account` — \
         and needs the guard off for exactly create_organization's reason and \
         no other: the organisation it writes `principals`, `memberships`, \
         `teams`, `directories` and `grants` into is minted inside its own \
         transaction, so the default path would set the policies to the \
         installation's and refuse every insert. It is the *narrower* of the \
         two in what it touches — it reads one `users` row by address and \
         writes none, which is the security property its response type \
         documents — so the guard buys even less here than there. The one \
         row it writes that already existed is \
         `user_sessions.current_org_id`, on a session of the adopted \
         person's that is looking at nothing, and that table carries no \
         `org_id` for a policy to hold it to. Pinned by \
         the same test, which now holds both controls; organization(), the \
         \"has setting up finished\" question; deployment_setting with its \
         setter, which are the operator's and are read before an installation \
         has claimed itself; memberships_of, which is M2's fourth shape — \
         a question about a *person*, filtered by the user id their session \
         proved, whose whole content is the organisations that are not the one \
         the connection is set to; and installation_id, which answers *which \
         Firetower is this* and is the clearest deployment-wide row there is. \
         It reads `installation`, the one table this programme's policies \
         exclude by name, so there is no policy for it to be outside of — what \
         it would be outside of is the resolution the guard needs first, which \
         is `org::of_installation`'s argument one row over. Its only caller is \
         `/bootstrap`, which is unauthenticated: no principal, no session, and \
         on a first boot no administrator either. And there is no organisation \
         that *could* scope it, which is the part specific to this one — the \
         whole reason the column exists is that a deployment's identity is not \
         an organisation's, so holding the read to an organisation would be \
         the confusion it was added to undo. It is a read and only a read: \
         nothing in this crate writes the column, which is minted by its own \
         default when the row is inserted and backfilled once by \
         `20261211120000_the_installation_has_an_identity.sql`, so there is no \
         endpoint by which one organisation could move what the deployment is \
         called out from under another; and prove_email, which M4 added. \
         That statement never needed the guard itself — `users` left the \
         perimeter in M3b and it is a write keyed by a ULID — and what needs \
         it off is `invitations::complete_for`, in the same transaction: an \
         invitation waiting *next door* is in an organisation this \
         connection is not set to, so the `org_isolation` policy on \
         `invitations` would hide the row and the one on `memberships` would \
         refuse the row that answers it. The question is the fourth shape — \
         which organisations are waiting for this address — filtered by an \
         address a sign-in code has just reached rather than by anything a \
         caller typed, which is `memberships_of`'s argument with the proof \
         in a different column. The two halves share one transaction because \
         an address proven with the invitations left outstanding is somebody \
         who has done everything asked of them and joined nothing, with \
         nothing left to retry it; and set_first_password, which is that \
         same statement with a password in front of it. It is the last step \
         of `code+password`, and it reaches `prove_email_in` and therefore \
         `complete_for` in its own transaction, so it needs the guard off \
         for exactly prove_email's reason and no other. What is added is a \
         write to `users`, which left the perimeter in M3b and is keyed by a \
         ULID the request did not supply — it came off a challenge this \
         process minted for a code it sent — so there is nothing an \
         organisation could have scoped. **It has to be in the same \
         transaction as the proof**: a password written without the proof is \
         somebody who can sign in and belongs to nothing, and a proof \
         without the password is a membership for an account that still \
         cannot get in; and the count inside delete_user_in that \
         refuses to remove an account belonging to more than one \
         organisation. That one is the fourth shape at its sharpest: on the \
         guarded path the `org_isolation` policy on `memberships` would hold \
         it to the acting organisation and answer 1 for everybody for ever, \
         which is a check that cannot fail guarding the one operation in \
         this product that cannot be undone; and user_row_by_id, which slice \
         E found. It reads one person's row by a ULID and joins `principals` \
         for their slug — and `principals` carries a policy, so the handle's \
         organisation decided whether somebody's own identity row was \
         visible to the statement that reads it. Three callers had a symptom \
         each: the right password refused at the door, every request on a \
         fresh session refused, and the account reading as not existing. \
         None of it was reachable while an installation held one \
         organisation. It is the fourth shape and fits it exactly — a \
         question about a *person*, filtered by the id their session or \
         their password proved — and the one organisation-shaped thing on \
         the row, the role, has the caller's `Org` bound into `role_in`'s \
         subquery, which is a filter in the query on a value with no public \
         constructor. Keying the handle to that `Org` instead was tried and \
         is wrong in the other direction: it refuses the person acting in an \
         organisation their identity is not filed in, who is precisely the \
         person `/auth/me` and `/auth/logout` exist for; \
         and delete_organization, which is the newest and the one with the \
         most behind it. **The guard would make the destructive statement \
         silently do nothing.** `secrets` carries the `org_isolation` policy \
         and has no foreign key to `organizations`, so it is the one table a \
         cascade cannot empty and this function has to delete by hand — and \
         on a guarded handle whose key did not match, `DELETE FROM secrets \
         WHERE org_id = $1` removes **no rows, reports success, and leaves \
         every git token and agent credential the organisation held behind**, \
         readable by nothing and removable by nothing. There is no read that \
         could catch it either: the verifying `SELECT` is filtered by the \
         same policy and would agree. A destructive statement that can \
         silently affect nothing is the shape this programme keeps finding, \
         and it is worse here than anywhere else it has been found. \
         What replaces the guard is the caller: `api::selling`'s \
         `administered` resolves the organisation from the caller's own \
         membership row before this is reached, every statement in the \
         transaction names that organisation explicitly, and the \
         `rows_affected` check on the `organizations` delete turns an id \
         that names nothing into an error rather than a quiet success. The \
         installation's own organisation is refused here as well as at the \
         route, because `installation.org_id` cascades and a second route \
         onto this function is one registration away",
    ),
    (
        "auth/policy.rs",
        2,
        "read and apply — the two statements against `auth_policy`, a \
         singleton row holding what this *deployment* asks of somebody \
         signing in. One door lets everybody into one installation, so the \
         table carries no `org_id` and there is no policy for these to be \
         outside of. What the guard would do is refuse them: `read` is \
         called at start-up, before an installation has necessarily claimed \
         itself, and again from the door, which has no principal at all — so \
         a guard that declines what it cannot resolve would mean a \
         brand-new deployment could not be told how to sign in to itself. \
         `apply` is the administrator's save, which has no organisation to \
         be checked against for the same reason the row has no column for \
         one. Same shape and same argument as `mail.rs`'s three",
    ),
    (
        "backfill.rs",
        3,
        "run, one_batch and rows_without_an_organisation — every statement in \
         this module is WHERE org_id IS NULL, which is exactly the set no \
         policy will show you, and the gate release 2 rests on",
    ),
    (
        "db.rs",
        9,
        "machine_held_elsewhere, whose filter is org_id <> $1; the six \
         scheduler sweeps, which are the deployment's clock; ping(), which \
         answers /readyz before an administrator exists and would otherwise be \
         refused on a brand-new installation; and \
         hosts_in_every_organisation, which slice A found. It is the start-up \
         enumeration: the machines this control plane has to reconnect to when \
         the process comes back, in every organisation on it. **The guarded \
         read was not a narrower answer, it was a wrong one.** `hosts` carries \
         org_id and therefore an org_isolation policy, the policy is set from \
         the pool key, and at start-up that key is the installation's because \
         a process with no request in front of it can resolve no other \
         organisation — so `Db::hosts` returned the installation's machines \
         and nobody else's, measured at one row against a two-organisation \
         fixture, and every tenant's fleet went dark at the restart. It is \
         org::of_host's circularity in the plural, one query over: these rows \
         are what *say* which organisations the read should have covered, and \
         its doc comment said \"unfiltered on purpose\" throughout, which is \
         what let it hide. **And nothing re-attaches a machine by itself**, \
         which is what makes a missed row cost what it costs rather than \
         merely delay something. The control plane dials out and the worker \
         does not dial in — the worker is a child process started over ssh, so \
         between connections it is not running and has nothing to re-register \
         with; `POST /api/v1/hosts/{id}/connect` answers *nothing is keeping \
         that host connected* for a host no supervisor holds; `install-worker` \
         installs and then nudges nobody; and `POST /api/v1/hosts` refuses a \
         machine that is already added. The only other route to \
         `Fleet::supervise` for an existing machine is removing it and adding \
         it again, and removing it takes its sessions with it. **There is \
         nothing to enumerate.** Its one caller is \
         `crate::supervise_every_machine`, which no request reaches, and it \
         returns no organisation's data — the organisation each machine is \
         then dialled as is resolved from that machine's own row through \
         org::of_host, the same function a tool call off its socket goes \
         through, rather than from the fact that this read could see it. \
         `start_up_supervises_a_machine_next_door_as_well_as_one_here` is what \
         pins it rather than only this list: put `Db::hosts` back and it \
         reddens on the machine next door while its here-control stays green. \
         \
         **Three were added by the schedules ticket and they are the clock's \
         other half**: live_runs_everywhere, runs_awaiting_a_summary and \
         runs_awaiting_teardown. They are `hosts_in_every_organisation`'s \
         shape one table over, and the sweep that already had an opt-out — \
         schedules_due — is what makes them necessary rather than merely \
         consistent. `schedule_runs` carries no `org_id`, but the `RUN_WORK` \
         projection joins `schedules`, which does, so on the installation's \
         handle `org_isolation` dropped every tenant's run and the \
         reconciler, the settle pass, the summary pass and the teardown pass \
         each saw a strict subset they had no way to know was one. The cost \
         is not a delay: a run nobody settles stays `running`, the overlap \
         check in schedules_due reads it as busy for ever, and that tenant's \
         schedule fires exactly once in its life — and a clean run nobody \
         tears down holds a worktree on the customer's machine against a \
         `delete_clean_runs` they asked for. **What replaces the guard is \
         that each row carries its own organisation.** `LiveRun::org` comes \
         off the joined `schedules` row through org::of_schedule_row, and \
         every one of the four loops opens by moving its whole state onto it \
         with `AppState::acting_in` — so the deployment-wide read returns the \
         run's own bookkeeping and the schedule's owner id, and every \
         statement after it is held to one organisation again. \
         **live_runs is deliberately not on this list and must not join \
         them.** It is the same projection on the guarded path, kept for \
         `schedules::launch::live_run_of` — the question *does the schedule \
         in front of somebody have a run in flight*, which is a request's \
         and not the clock's. Two methods rather than one with a flag, so \
         neither caller can be given the other's answer by a default. \
         To be exact, because a justification that overstates is the thing \
         this list is for: **`live_run_of` has no caller today**, so the \
         guarded twin's whole live chain is one `pub` function nothing \
         reaches. It is kept for `vault::names`' reason — removing a `pub` \
         method is a separate decision from keying it — and because the \
         shape it is kept in decides what the day a page asks that question \
         gets. A deployment-wide `live_runs` wired to a handler would answer \
         with every organisation's runs, filtered by nothing but a schedule \
         id. \
         `a_schedule_next_door_fires_and_its_session_is_filed_next_door` and \
         `a_run_next_door_is_settled_by_the_sweep` are what pin these rather \
         than only this list",
    ),
    (
        "lib.rs",
        1,
        "the start-up sweep that fails every switch left saying `switching` — \
         in every organisation, because the process they were running in has \
         just died",
    ),
    (
        "mail.rs",
        3,
        "read, write and mark_proven — the three statements against \
         `mail_settings`, which is a singleton row holding how this \
         *deployment* hands a message to a mail server. One relay sends for \
         every organisation on it, so the table carries no `org_id` and there \
         is no policy for these to be outside of. Each is deployment-wide for \
         its own reason rather than for a shared one: `read` answers \"can \
         this Firetower send email\" and is asked with no principal at all \
         and before an installation has claimed itself, so a guard that \
         refuses what it cannot resolve would turn the ordinary state of \
         almost every self-hoster into an error; `write` is the save, which \
         has no organisation to be checked against and must work on an \
         installation still being set up; `mark_proven` runs after a message \
         has demonstrably been delivered, and a refusal there would record a \
         relay that works as unproven and keep the methods that need mail out \
         of the door. The relay's *password* is not in this table and is not \
         on this list — it is in `secrets`, which does carry an organisation, \
         is under a policy, and is read on the ordinary guarded path",
    ),
    (
        "org.rs",
        7,
        "of_installation, which reads the row that says which organisation this \
         is — it cannot go through a guard that refuses what it cannot resolve, \
         and `installation` carries no policy for the same reason; \
         of_membership, the second resolution source, which asks whether a \
         person is in an organisation *other* than the one the connection is \
         set to and would otherwise only ever be able to confirm the one they \
         are already in; and at_home, the third, added by M3 — the oldest of a \
         person's memberships, which is where a sign-in opens a session and \
         which is asked *before* anybody has an organisation to be held to, so \
         on the default path it could only answer with the connection's own. \
         All three are the fourth shape, a question about a person filtered by \
         the id their session or their password proved, and \
         accounts::memberships_of is where it is argued in full; and \
         registered_here, the fourth, added for the subscription-stale \
         door Firetower Cloud knocks on — `organizations` is keyed by \
         `id` and carries no `org_id`, so the sweep in \
         20261206120000_row_level_security.sql puts no org_isolation \
         policy on it and there is nothing here for a guard to hide. It \
         reads one column back out of the row, behind the deployment's \
         provisioning credential, which creates organisations outright \
         and so is already believed about which exist; and of_host, the \
         fifth, which answers which organisation a **machine** belongs to. \
         It is of_installation's circularity exactly, one table over: \
         `hosts` carries `org_id` and therefore a policy, the policy is set \
         from the pool key, and this row is what *answers* which \
         organisation that key should be — so a guarded read could only ever \
         find machines in the organisation the connection is already set to, \
         which is the installation's, which is the defect. Its one caller is \
         `delegate::acting_for`: a session's agent calling a Firetower tool \
         arrives over a worker's socket with no principal and no \
         `user_sessions` row, and the machine the frame came in on is the \
         only thing about that call the control plane established rather \
         than was told. It reads one column of one row and returns an \
         organisation, never any of that organisation's data. \
         **It is not of_membership's kind of answer and must not be read as \
         one.** This one does tell a host that does not exist from a host \
         next door: nothing reads `None`, a machine in another organisation \
         reads `Some` carrying that organisation's id. The wording here used \
         to claim the two were the same `None`, and a two-organisation \
         fixture disproves that in one call — the behaviour is right and \
         wanted, because a start-up that could not tell those apart could \
         not dial a tenant's machine as its own organisation; it was the \
         justification that was wrong. **What makes it safe is that no \
         caller can choose the id.** of_membership's `wanted` arrives in a \
         request body, so the sameness of its `None` is load-bearing and \
         structural; of_host's `host` is the control plane's own name for a \
         connection it opened — delegate::acting_for takes it from the \
         socket the frame arrived on, never from anything in the frame — so \
         there is no position from which to ask this with an id of your \
         choosing, and therefore no enumeration to prevent. What the answer \
         is used for is the other half of it: the session is looked up \
         *inside* the organisation this names, so a worker reaches only \
         sessions in its own machine's organisation and a claimed session id \
         next door finds nothing; \
         and of_artifact and of_session, the sixth and seventh, which are one \
         source said twice: the **signed hostname**. They are of_host's \
         circularity two tables over — `artifacts` and `sessions` both carry \
         `org_id` and therefore a policy, the policy is set from the pool key, \
         and these rows are what *answer* which organisation that key should \
         be. The guarded read was not a narrower answer, it was a wrong one, \
         and it was the whole of the defect: an artifact or a preview is \
         reached at `<id>-<signature>.<domain>`, a door with no authenticated \
         caller **by design** — the hostname is the credential — so \
         `preview_first` ran on the process's own state, whose `Db` is keyed \
         to the installation's organisation because a process with no request \
         in front of it can resolve no other. `artifact_current` was then \
         filtered by `org_isolation` to an organisation the row is not in and \
         came back `Ok(None)`, which `artifact::serve` reports as **\"That \
         artifact is not here any more.\"** — the Ok-with-zero-rows shape, \
         read as absence, said to the customer. Every artifact and every \
         preview on a multi-tenant deployment but the installation's own: \
         measured against a two-organisation fixture, and the control for the \
         installation's own stayed green throughout, which is why nothing \
         self-hosted ever noticed. Each reads **one column of one row** and \
         returns an organisation, never any of that organisation's data. \
         **What makes them safe is the order, and it is the only thing that \
         does.** The id is inside what was signed — `Names::sign_artifact` is \
         an HMAC over `(ARTIFACT_TAG, artifact_id)` and `sign_preview` over \
         `(PREVIEW_TAG, session_id, port)` — and `Names::resolve` recomputes \
         it from the parsed label and compares in constant time, so these are \
         reached only by a caller who already held a valid 80-bit signature \
         **for this id**. `preview_first` and the poster route are the only \
         ways in and both verify before they call. So there is no position \
         from which to ask with an id of your choosing, which is of_host's \
         property reached by a signature rather than by a socket, and there is \
         no enumeration to prevent. **What would make them unsafe**, said \
         plainly because it is one line's worth of mistake: moving either call \
         above the signature check, or reaching it from a door that does not \
         verify one. Either turns it into *which organisation owns id X*, \
         asked by anybody. It is also why the verifying key cannot become \
         per-organisation without this being reopened — choosing a \
         per-organisation key requires knowing the organisation first, which \
         inverts exactly this order; that is written up on \
         `preview::Names::from_vault` and is a ticket of its own. \
         `isolation::door` is what pins both rather than only this list: put \
         either `unguarded()` back to the guarded pool and the organisation \
         next door's artifact and preview go dark while the installation's \
         own controls stay green",
    ),
    (
        "vault.rs",
        2,
        "names and verify — the two statements in the credential store that \
         have no organisation in them, and the only two. Slice E keyed the \
         other eleven from the organisation already in hand: six off the \
         `Key<'_>` a caller built with an `Org` (put, hand_over, open, holds, \
         forget, record) and five off an `&Org` parameter (forget_all, \
         names_for, owner_for, names_in, access). Those eleven were the \
         defect rather than the exemption — they ran on the *installation's* \
         handle, so an insert naming a second organisation was refused by the \
         `org_isolation` WITH CHECK and a read of one intersected to nothing, \
         and no second organisation could hold a git token at all. \
         `mail::secret_key` is no special case: it names the installation's \
         organisation *on the key*, so keying from the key is right for it \
         too. What is left is: `names`, every row in every organisation — a \
         per-organisation version would have to be called once per \
         organisation and would miss any row whose organisation had been \
         removed, which is the shape of question a whole-store maintenance \
         pass asks. Its doc comment claimed a root-key rotation and a \
         start-up sweep as its callers and **it has neither; it has none at \
         all**, which is written up on the method and in the pull request: an \
         opt-out with no caller behind it guards nothing, and this one is \
         kept only because removing a `pub` method from the credential store \
         is a separate decision from keying it. And `verify`, which walks the \
         audit log's digest chain. \
         `verify` is the sharper of the two, because being held to an \
         organisation would not narrow it but make it *lie*: it would report \
         the log intact while the half it could not see had been rewritten, \
         which is a check that cannot fail over the only record this product \
         keeps of a credential being touched. Both read names, never values, \
         and `verify` returns a boolean and an entry id. \
         `the_audit_chain_still_verifies_with_two_organisations_in_it` is \
         what pins the second one: delete its `unguarded()` and the chain \
         reads as broken on any installation holding two organisations",
    ),
];

/// Where the guard is off in a whole-file test module.
///
/// `db/pool.rs` defines the opt-out; the other five are fixtures that stand
/// up a second organisation from one installation's handle, or write into
/// it, which is a thing no request can do. Named rather than
/// pattern-matched, so a new file that reaches for `unguarded()` trips the
/// ratchet instead of joining a category.
///
/// `isolation/surfaces.rs` joined the list with M2 and holds exactly one:
/// `refile`, which files somebody next door under a slug colliding with
/// this organisation's. A username is unique across the installation now,
/// so the slug collision these surfaces are built on is no longer reachable
/// through `create_user` — the fixture writes it directly, into the
/// organisation next door, which is the thing a policy exists to refuse.
///
/// `api/execution_tests.rs` joined with it, for the same kind of reason:
/// M2's endpoint tests plant a second organisation and a membership of it,
/// neither of which a request can do, and read `users.org_id` back from
/// outside the policy to prove a switch did not move it. The organisation
/// switcher added one more of the same kind — setting the role on the
/// membership *next door*, so that `/auth/me` can be shown answering
/// `member` here and `admin` there. A request cannot reach another
/// organisation's membership row to write it, which is exactly why the
/// fixture has to.
///
/// `isolation/resolution.rs` joined with M3 and is the same shape again: a
/// second organisation, a membership of it and a team inside it, all written
/// from an installation that belongs to the first. What that file is *about*
/// is the resolution path, and no assertion in it goes anywhere near an
/// unguarded handle — `auth::admit` and a bearer token are how every one of
/// them asks.
///
/// `upgrade.rs` joined with M3b, and is the plainest case on the list: it
/// reads `memberships` and `pg_catalog` **from outside the product** to check
/// what a migration did to an installation's rows. There is no request, no
/// principal and no organisation to be held to — the whole subject is a
/// database part-way through an upgrade — and an assertion about what a
/// migration wrote that was itself held to one organisation would be marking
/// its own homework.
///
/// **`invitations/tests.rs` and `api/invitations/tests.rs` joined with M4**,
/// and they are the shape the list already holds twice over. Both are whole
/// files of `#[cfg(test)]` — declared `mod tests;` beside the module they
/// belong to — so there is no line where product code stops and the scan
/// would otherwise count every fixture as a query.
///
/// What they turn the guard off for is the same three things the entries
/// above do, and each is a thing no request can do: planting a second
/// organisation to be invited into; reading `memberships` back **unscoped**,
/// so that "the membership landed" is answered outside the statement under
/// test rather than by it; and moving an invitation's `expires_at` into the
/// past, which nothing in the product does and which is the only way to ask
/// what an offer that has run out is worth. `World::audit`'s reason applies
/// to all three — a test about a filter that checks itself through the
/// filter is marking its own homework.
///
/// **`isolation/door.rs` joined with the signed-hostname door**, and it is
/// the same shape once more: a whole file of tests, declared `mod door;`
/// beside the directory it belongs to, so there is no line where product
/// code stops.
///
/// What it turns the guard off for is three things, each of which no request
/// can do. Planting the second organisation, through
/// `Accounts::create_organization`, which turns the guard off itself for the
/// reason argued on it. Counting what was planted — `artifacts`, their bytes
/// and `sessions`, read back **unscoped** before any assertion runs — which
/// is `World::audit`'s reason exactly: every refusal in that file is a
/// negative, and a negative passes against an empty table. And reading
/// `artifacts.current_version_id` for an artifact in *each* organisation in
/// one statement, to hang a poster on it, which is one installation
/// addressing two tenants and is not a thing any door does.
///
/// **`isolation/surfaces.rs`'s preview block does not cover this file's
/// subject**, which is worth saying because the two look adjacent. That
/// block asks whether one organisation's *key* verifies another's hostname,
/// which is `Names` on its own and reads no table. This one asks what the
/// door does with a hostname that verifies, which is where the defect was.
///
/// **`isolation/publishing.rs` joined with the artifact that was never
/// published**, and it is `isolation/door.rs`'s shape for the same reason:
/// a whole file of `#[cfg(test)]`, with no line where product code stops.
///
/// What it turns the guard off for is two things, neither of which a request
/// can do. Planting the organisation next door and the second membership
/// that puts one person in both, which is `resolution.rs`' arrangement
/// exactly. And counting what landed — `sessions` before the assertions run,
/// `artifacts` in *each* organisation after one of them — straight at the
/// pool, which is `World::audit`'s reason: the claim is that two
/// organisations each hold one artifact of the same name, and a scoped count
/// would be asking the mechanism under test whether it worked.
///
/// **`api/selling/tests.rs` joined when an organisation became something a
/// test could delete**, and it is the same shape a third time: a whole file
/// of `#[cfg(test)]`, declared `mod tests;` beside the module it belongs to.
///
/// What it turns the guard off for is one thing, and it is `World::audit`'s
/// reason exactly. The question those tests ask is *did the delete empty
/// these six tables for this organisation, and leave the one next door
/// alone* — and a guarded read would be filtered by the very policy the
/// delete runs under, so every count would be zero before the delete as well
/// as after and every assertion would hold against a build that deleted
/// nothing. The only read that can answer it is one no request can make.
const FIXTURES: &[&str] = &[
    "api/execution_tests.rs",
    "api/invitations/tests.rs",
    "api/organizations/tests.rs",
    "api/selling/tests.rs",
    "db/pool.rs",
    "db/tx_overhead.rs",
    "invitations/tests.rs",
    "isolation.rs",
    "isolation/door.rs",
    "isolation/publishing.rs",
    "isolation/resolution.rs",
    "isolation/rls.rs",
    "isolation/surfaces.rs",
    "upgrade.rs",
];

/// How the count tells the product apart from its tests.
///
/// Everything from this line down in a file is `#[cfg(test)]` by the crate's
/// own convention, and a fixture turning the guard off is a different thing
/// from a query doing it — the fixtures are listed in the pull request, the
/// queries are listed above. Asserted to be present in every file this test
/// counts, so a file that stops following the convention fails here rather
/// than quietly having its whole contents counted as product code.
const TESTS_START_AT: &str = "\nmod tests {";

/// The same convention, for a file whose test block is a **sibling file**.
///
/// `mail.rs` declares `mod tests;` and the block lives in `mail/tests.rs`.
/// There is then no line in the file where product code stops, so the whole
/// of it is counted — which is the *stricter* reading rather than a loophole:
/// a `.unguarded()` anywhere in such a file counts against its number, and
/// the sibling is scanned on its own and has to be either listed or clean.
///
/// Accepted only by the gate below, which is checking that a listed file
/// still follows *a* convention this test understands. The scan itself needs
/// no arm for it: `find(TESTS_START_AT)` answers `None`, and `None` already
/// means "count all of it".
const TESTS_LIVE_BESIDE: &str = "\nmod tests;";

/// The opt-out has not grown, and it has not spread.
///
/// Two halves, because either alone is weak: a count that is not tied to
/// files would let one query move its exemption to another; a file list with
/// no count would let a file collect them.
#[test]
fn the_guard_is_only_turned_off_where_it_is_meant_to_be() {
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
            // A whole-file test module is counted entire; everything else is
            // counted down to where its tests begin.
            let product = match FIXTURES.contains(&name.as_str()) {
                true => body.as_str(),
                false => match body.find(TESTS_START_AT) {
                    Some(at) => &body[..at],
                    None => body.as_str(),
                },
            };
            let calls = product.matches(".unguarded()").count();
            if calls > 0 {
                found.insert(name, calls);
            }
        }
    }

    for (file, expected, why) in DELIBERATELY_UNGUARDED {
        let body = std::fs::read_to_string(src.join(file)).expect("a listed file");
        assert!(
            body.contains(TESTS_START_AT) || body.contains(TESTS_LIVE_BESIDE),
            "{file} has neither a `mod tests` block nor a `mod tests;` beside \
             it, so this test cannot tell its product code from its fixtures \
             and would count both. Either put the convention back or teach this \
             test the new one"
        );
        let got = found.remove(*file).unwrap_or(0);
        assert_eq!(
            got, *expected,
            "{file} turns the row-level-security guard off {got} time(s) in its \
             product code and this test expects {expected}.\n\nWhat the \
             {expected} are for: {why}.\n\nIf you have added one, say in the \
             pull request which query it is and why it is the deployment's \
             rather than a tenant's, then move the number. If you have removed \
             one, move the number down — every one of these is a hole in the \
             default."
        );
    }

    let stray: Vec<&String> = found
        .keys()
        .filter(|file| !FIXTURES.contains(&file.as_str()))
        .collect();
    assert!(
        stray.is_empty(),
        "{stray:?} turn the row-level-security guard off in their product code \
         and are not on the list of deliberate exemptions. `Pool::unguarded` is \
         the one way past the backstop: a query that needs it is a query that \
         reads across organisations on purpose, and that has to be written down"
    );
}

// ── the one write the guard has to be off for ─────────────────────────

/// **Creating an organisation needs the guard off, and this is that measured
/// rather than asserted.**
///
/// `Accounts::create_organization` is on `DELIBERATELY_UNGUARDED` and its own
/// documentation says the guard would not narrow it but *refuse* it: every
/// row it writes belongs to an organisation that does not exist when the
/// transaction opens, and on the default path the policies are set to the
/// installation's, so the `WITH CHECK` on `principals`, `memberships`,
/// `teams`, `directories` and `grants` has nothing to admit them under.
///
/// A list entry with no test behind it is a sentence. This runs the real
/// statements through a **guarded** handle and requires the transaction to
/// fail — so if somebody deletes the `unguarded()`, the list entry is not
/// what notices.
///
/// The control beside it is the same call through the shipped handle
/// succeeding. Without that, this would pass for a build where
/// `create_organization` refused everything.
///
/// **Both creation paths, one refusal.** `Accounts::adopt_organization`
/// joined `DELIBERATELY_UNGUARDED` with the endpoint that makes an
/// organisation for somebody who already has an account, and it needs the
/// guard off for the identical reason — the organisation it writes into does
/// not exist when its transaction opens. The refused half is asserted once
/// rather than twice, because it is the same `WITH CHECK` on the same table
/// and a second copy would be redundancy no mutation could tell apart. What
/// is asserted per method is the **control**: each of them, through the
/// shipped handle, really writes the rows the guarded handle refused. So
/// deleting either `unguarded()` fails here and not only on a count.
#[tokio::test]
async fn creating_an_organisation_needs_the_guard_off() {
    let (db, _admin) = Db::open_for_test_owned().await.expect("a test database");

    // The guarded handle — `Accounts::new` over the pool as the product
    // holds it, with no `unguarded()` anywhere. The method turns the guard
    // off itself, so this is reached by rebuilding what the method does on
    // top of a handle that cannot.
    let guarded = crate::accounts::Accounts::new(db.pool().clone());
    let org = ft_core::OrgId::new();
    let mut tx = db
        .pool()
        .begin()
        .await
        .expect("a transaction on the guarded handle");
    sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, 'Refused')")
        .bind(org.as_str())
        .execute(&mut *tx)
        .await
        .expect("`organizations` carries no org_id and therefore no policy");
    // `principals` does, and it is the first row `create_organization`
    // writes for the new organisation.
    let newcomer = ft_core::UserId::new();
    let refused = crate::access::Access::provision_principal(
        tx.tx(),
        &org,
        crate::access::Whose::Person(&newcomer),
        "refused",
    )
    .await;
    assert!(
        refused.is_err(),
        "a guarded handle wrote a `principals` row into an organisation the \
         connection is not set to. If that is now allowed, \
         `create_organization`'s `unguarded()` is no longer load-bearing and \
         its entry on DELIBERATELY_UNGUARDED should go — but check the policy \
         first, because the other way this assertion stops failing is \
         row-level security being off"
    );
    drop(tx);

    // The control: the shipped method, which turns the guard off, does it.
    let made = guarded
        .create_organization("Next Door", "admin.next-door", "admin@next-door.test")
        .await
        .expect("the supported path creates an organisation");

    // And every table the `WITH CHECK` above would have refused really did
    // get a row, so the claim is about the guard rather than about a
    // transaction that wrote nothing either way.
    let plain = db.pool().unguarded();
    for table in ["principals", "memberships", "teams", "directories"] {
        let held: i64 =
            sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE org_id = $1"))
                .bind(made.organization.id.as_str())
                .fetch_one(&plain)
                .await
                .unwrap_or_else(|e| panic!("counting {table} in the new organisation: {e}"));
        assert!(
            held > 0,
            "the supported path wrote no {table} row for the organisation it \
             created, so the refusal above is not about a write that happens"
        );
    }

    // **The second control: adoption, which needs the guard off for the same
    // reason.** `made.administrator` already has an account, so this is the
    // path that takes an existing person rather than minting one — and the
    // organisation it writes into is still one that does not exist when the
    // transaction opens, which is what the guard would refuse.
    let adopted = guarded
        .adopt_organization("Theirs Too", "admin@next-door.test")
        .await
        .expect("the supported path creates an organisation for an existing account");
    for table in ["principals", "memberships", "teams", "directories"] {
        let held: i64 =
            sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE org_id = $1"))
                .bind(adopted.organization.id.as_str())
                .fetch_one(&plain)
                .await
                .unwrap_or_else(|e| panic!("counting {table} in the adopted organisation: {e}"));
        assert!(
            held > 0,
            "adoption wrote no {table} row for the organisation it created. \
             Its `unguarded()` is load-bearing for `create_organization`'s \
             reason and this is what notices if it goes"
        );
    }
    // And it is a different organisation, so the counts above are not the
    // first call's rows read twice.
    assert_ne!(adopted.organization.id, made.organization.id);
}

// ── the seam slice E has to move ──────────────────────────────────────

/// **The default handle is set to the installation's organisation, and that
/// stops being safe the day a request can act in another.**
///
/// Not a complaint about today. An installation has one organisation and
/// nothing can give it a second through a supported path, so the
/// `installation` row is the right answer and both layers take it from the
/// same place — `org::Home` for the `WHERE org_id = $1`, `Pool::org` for the
/// policy — which is what stops them disagreeing.
///
/// What this pins is the **direction the mistake would go**. A request acting
/// in B that reached the database through a handle nobody re-keyed would have
/// the policy set to A, and an unfiltered read would then hand A's rows to
/// somebody acting in B. That is a cross-tenant read, not a harmless
/// over-restriction, and it is why slice E cannot treat this as a detail.
///
/// The seam is one call and this is the half that proves it works:
/// `Db::as_org(org)` moves the pool key and the `org::Home` together, so the
/// filter and the policy follow the organisation somebody resolved. Whatever
/// resolves an organisation from a URL has to hand it in there before a
/// handler touches the database.
#[tokio::test]
async fn the_default_handle_is_the_installations_organisation() {
    let w = World::built().await;

    let here: Option<String> = sqlx::query_scalar("SELECT current_setting($1, true)")
        .bind(ORG_SETTING)
        .fetch_one(w.a.db.pool())
        .await
        .unwrap();
    assert_eq!(
        here.as_deref(),
        Some(w.a.org.as_str()),
        "the installation's own handle no longer holds its own organisation"
    );

    // And the seam moves it. If this stops being true, slice E has nothing
    // to hand a resolved organisation to.
    let theirs: Option<String> = sqlx::query_scalar("SELECT current_setting($1, true)")
        .bind(ORG_SETTING)
        .fetch_one(w.b.db.pool())
        .await
        .unwrap();
    assert_eq!(
        theirs.as_deref(),
        Some(w.b.org.as_str()),
        "`Db::as_org` no longer moves the organisation the policies are set to, \
         so a request acting in another organisation would be held to the \
         installation's — which is a cross-tenant read rather than a refusal"
    );

    // The two halves agree, which is the property that matters more than
    // either of them: a filter set to one organisation and a policy set to
    // another would be a query that silently returns nothing.
    assert_eq!(
        w.b.db.scoped().await.unwrap().org_id(),
        theirs.as_deref().unwrap(),
        "the organisation the query filters by and the one the policy is set \
         to have come apart"
    );
}

// ── the default path, reached through installation resolution ─────────
//
// **Why there is a second fixture here at all.** `World` builds both of its
// tenants with `Db::as_org`, which keys the pool to an organisation somebody
// already resolved. A test written on it therefore never reaches
// `db::pool::Pool::org`'s `Key::Installation` arm — which is the arm that
// decides what a query gets when the organisation has to be *looked up*, and
// the arm that was failing open. The test that was supposed to prove the
// backstop was real went through `as_org` in its fixture and could not have
// seen it. Everything below avoids `Db::as_org` entirely.

/// An installation with an organisation of its own and a neighbour beside it,
/// reached only through handles that resolve for themselves.
struct Installed {
    db: Db,
    /// The installation's own organisation.
    here: String,
}

/// The tables this fixture plants in.
///
/// Four rather than the twenty `World` manages, because each one here is a
/// raw insert and the point is the *resolution path* rather than the breadth.
/// `principals` and `memberships` are the sign-in surface, `hosts` is the
/// fleet, `org_settings` is a tenant's configuration — all four under policy.
///
/// **`memberships` replaced `users` here in M3b, and it is not a swap of one
/// table for an equivalent one.** `users` carried `org_id` and the
/// `org_isolation` policy until
/// `20261213120200_users_carry_no_organisation.sql` dropped both: an account
/// is the installation's now, and *which organisation a person is in* is a
/// row in `memberships`. So the table this file plants in has to be the one
/// that still holds the fact — a `users` entry here would be a statement
/// about a table with no `org_id` to select, which is a compile-time nonsense
/// rather than a weaker test, and that is the only reason this cannot be left
/// as it was.
///
/// `users` leaving the perimeter is a real reduction and it is recorded in
/// that migration and in `docs/org-scoping.md` rather than only here.
/// [`users_left_the_perimeter_and_memberships_holds_it`] is what stops it
/// being an accident.
const PLANTED_HERE: &[&str] = &["principals", "memberships", "hosts", "org_settings"];

/// Everything an organisation needs to own rows in [`PLANTED_HERE`].
///
/// Raw inserts through an unguarded handle: this writes a second
/// organisation's rows from an installation that belongs to the first, which
/// is the one thing the policies are there to refuse. `World::next_door` does
/// the same for the same reason.
async fn plant(pool: &crate::db::Pool, org: &str, tag: &str) {
    let statements: [(&str, Vec<String>); 6] = [
        (
            "INSERT INTO organizations (id, name) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            vec![org.into(), format!("Organisation {tag}")],
        ),
        (
            "INSERT INTO principals (id, org_id, kind, slug, name) VALUES ($1, $2, 'user', $3, $4)",
            vec![
                format!("u_{tag}"),
                org.into(),
                "admin".into(),
                format!("Admin {tag}"),
            ],
        ),
        (
            // **The name is the tag's and the slug above is not**, which M2
            // made two separate facts. `users_by_username` is unique across
            // the installation, so two organisations cannot both hold an
            // `admin`; `principals_by_slug` is still `(org_id, slug)`, so
            // both of these people are still filed at `u.admin` and the
            // paths below still collide. Nothing in this file reads the
            // username — it reads `org_id` with no filter at all, which is
            // the whole point — so the name only has to be distinct.
            "INSERT INTO users (id, username, password_hash) VALUES ($1, $2, 'x')",
            vec![format!("u_{tag}"), format!("admin_{tag}")],
        ),
        (
            // **The organisation this person is in**, which after M3b is a
            // row here rather than a column on `users`. It is what
            // [`PLANTED_HERE`] names, and the two statements have to stay
            // together: an account with no membership is in no organisation,
            // and the audit in `an_installation_with_a_neighbour` would
            // refuse to run.
            "INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, 'admin')",
            vec![format!("u_{tag}"), org.into()],
        ),
        (
            "INSERT INTO hosts (id, org_id, name, state, compute, path) \
             VALUES ($1, $2, 'fire-01', 'Online', \
                     '{\"type\":\"Ssh\",\"address\":\"10.0.0.1\",\"user\":\"ft\"}'::jsonb, \
                     $3::ltree)",
            vec![format!("h_{tag}"), org.into(), format!("u.admin.{tag}")],
        ),
        (
            "INSERT INTO org_settings (org_id, key, value) VALUES ($1, 'default-agent', $2)",
            vec![org.into(), format!("agent-{tag}")],
        ),
    ];
    for (sql, binds) in statements {
        let mut q = sqlx::query(sql);
        for bind in &binds {
            q = q.bind(bind);
        }
        q.execute(pool)
            .await
            .unwrap_or_else(|e| panic!("planting {tag}: {sql}: {e}"));
    }
}

/// The organisation [`an_installation_with_a_neighbour`] plants beside the
/// installation's own.
///
/// **A literal, and this fixture is the one place that is still right.**
/// `World::next_door` goes through `Accounts::create_organization` as of
/// slice E, so its neighbour's id is a minted ULID and the assertions about
/// it read `w.b.org`. This fixture cannot use the supported path: it exists
/// to write the `installation` row itself, so that it can name the
/// installation's organisation something awkward — see
/// [`an_organisation_called_unknown_is_an_organisation`] — and the supported
/// path requires that row to already be there.
const NEXT_DOOR: &str = "org_next_door";

/// A database with two organisations in it, and **no `Db::as_org` anywhere**.
///
/// The installation's own organisation is written here rather than through
/// `create_first_admin`, for one reason: this fixture has to be able to name
/// it, including naming it something awkward — see
/// [`an_organisation_called_unknown_is_an_organisation`].
async fn an_installation_with_a_neighbour(here: &str) -> Installed {
    let db = Db::open_for_test().await.expect("a test database");
    let plain = db.pool().unguarded();

    plant(&plain, here, "here").await;
    sqlx::query("INSERT INTO installation (org_id) VALUES ($1)")
        .bind(here)
        .execute(&plain)
        .await
        .expect("the installation row");
    plant(&plain, NEXT_DOOR, "next_door").await;

    // The fixture's own audit, for the reason `World::audit` has one: every
    // assertion below is a negative, and a negative passes against an empty
    // table. Counted unguarded, because the thing under test is the guard.
    for table in PLANTED_HERE {
        let held: i64 =
            sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE org_id = $1"))
                .bind(NEXT_DOOR)
                .fetch_one(&plain)
                .await
                .unwrap_or_else(|e| panic!("counting {table} next door: {e}"));
        assert!(
            held > 0,
            "nothing was planted in {table} for the organisation next door, so \
             an assertion that this organisation cannot see it proves nothing"
        );
    }

    Installed {
        db,
        here: here.to_string(),
    }
}

/// A handle that has never resolved an organisation, against the same
/// database.
///
/// [`Pool::over`] starts a fresh `Key::Installation`, so the first statement
/// through this has to go and look — which is the state a process is in at
/// start-up, and the state that was failing open.
fn cold(db: &Db) -> crate::db::Pool {
    crate::db::Pool::over(db.pool().raw().clone(), db.pool().settings())
}

/// **The test that settles whether this slice is worth anything.**
///
/// A query with no `org_id` predicate at all, on the default path — nothing
/// scoped, nothing resolved by the caller, nothing anybody had to remember to
/// do — returning only the installation's own rows.
///
/// That is the whole claim, and the reason it has to be a handle that
/// *resolves* rather than one somebody keyed. A backstop that only applied
/// where a caller had already gone through `Scoped`, or already called
/// `Db::as_org`, would apply to the queries that were written carefully and
/// miss the ones that were not: the typed scoping and the policy would fail
/// together, against exactly the failure the second one is for.
#[tokio::test]
async fn an_unfiltered_read_on_the_default_path_sees_one_organisation() {
    let it = an_installation_with_a_neighbour("org_here").await;

    for table in PLANTED_HERE {
        let got: Vec<String> = sqlx::query_scalar(&unfiltered(table))
            .fetch_all(it.db.pool())
            .await
            .unwrap_or_else(|e| panic!("reading {table} with no filter at all: {e}"));
        assert!(
            !got.is_empty(),
            "{table} came back empty, so this is passing because there is \
             nothing there rather than because the policy held"
        );
        assert!(
            got.iter().all(|org| org == &it.here),
            "`{}` on the default path returned {got:?}, which is not only \
             {}'s",
            unfiltered(table),
            it.here
        );

        // The control, and it is the same instinct as
        // `the_same_unscoped_read_leaks_with_the_policies_off`: the identical
        // statement with the guard deliberately off *does* see the neighbour.
        // Without this, "only ours" could mean the row was never there.
        let unguarded: Vec<String> = sqlx::query_scalar(&unfiltered(table))
            .fetch_all(&it.db.pool().unguarded())
            .await
            .unwrap();
        assert!(
            unguarded.iter().any(|org| org == NEXT_DOOR),
            "{table} does not show the neighbour even with the guard off, so \
             the assertion above is not discriminating anything"
        );
    }
}

/// **With the organisation not yet resolved, a burst sees nothing of
/// theirs.**
///
/// The first of the two states that were proved to leak. A handle at process
/// start has resolved nothing; before the fix, every caller that arrived
/// while one lookup was in flight was told "unresolved", and "unresolved" ran
/// the statement **unguarded, as the owner** — which bypasses every policy.
/// Executed against a seeded database, that returned every organisation's
/// rows.
///
/// Concurrent on purpose: one caller alone resolves and is safe either way.
/// It is the losers of that race that were exposed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unfiltered_read_with_the_organisation_unresolved_sees_nothing_of_theirs() {
    let it = an_installation_with_a_neighbour("org_here").await;
    let cold = cold(&it.db);

    const ARRIVING: usize = 16;
    let mut asking = Vec::new();
    for _ in 0..ARRIVING {
        let cold = cold.clone();
        asking.push(tokio::spawn(async move {
            sqlx::query_scalar::<_, String>("SELECT org_id FROM hosts")
                .fetch_all(&cold)
                .await
        }));
    }

    let mut leaked = Vec::new();
    for task in asking {
        match task.await.expect("a task") {
            // Refusing is a correct answer here, and so is resolving. What
            // must not happen is running unconstrained.
            Err(_) => {}
            Ok(rows) => {
                if rows.iter().any(|org| org == NEXT_DOOR) {
                    leaked.push(rows);
                }
            }
        }
    }
    assert!(
        leaked.is_empty(),
        "{} of {ARRIVING} callers arriving with the organisation unresolved \
         read the organisation next door's rows: {leaked:?}. That is the \
         cold-cache fail-open — an unresolved organisation must refuse the \
         query, not run it as the owner",
        leaked.len()
    );
}

/// **With the lookup failing, a guarded read is refused rather than run.**
///
/// The second state that was proved to leak, and the one that is not confined
/// to start-up: any transient failure reading the `installation` row put the
/// pool back into "unresolved", and unresolved ran unguarded. The row is made
/// unreadable by renaming it away, which is a deterministic stand-in for a
/// database that did not answer.
#[tokio::test]
async fn an_unfiltered_read_is_refused_when_the_installation_row_cannot_be_read() {
    let it = an_installation_with_a_neighbour("org_here").await;
    let plain = it.db.pool().unguarded();

    // The control first: with the row readable, the same cold handle resolves
    // and sees one organisation — so what changes below is the lookup and
    // nothing else.
    let before: Vec<String> = sqlx::query_scalar("SELECT org_id FROM hosts")
        .fetch_all(&cold(&it.db))
        .await
        .expect("a readable installation row resolves");
    assert!(
        before.iter().all(|org| org == &it.here) && !before.is_empty(),
        "the control did not hold: {before:?}"
    );

    sqlx::query("ALTER TABLE installation RENAME TO installation_hidden")
        .execute(&plain)
        .await
        .expect("hiding the installation row");

    let refused = sqlx::query_scalar::<_, String>("SELECT org_id FROM hosts")
        .fetch_all(&cold(&it.db))
        .await;

    sqlx::query("ALTER TABLE installation_hidden RENAME TO installation")
        .execute(&plain)
        .await
        .expect("putting it back");

    let rows = match refused {
        Err(_) => return,
        Ok(rows) => rows,
    };
    panic!(
        "with the installation row unreadable, a guarded statement ran anyway \
         and returned {rows:?}. An organisation that cannot be resolved has to \
         refuse the query: running it falls back to the owner, who bypasses \
         every policy in the schema"
    );
}

// ── the credential store, on the default path ─────────────────────────

/// **One organisation's credential is not reachable from another, asked with
/// a statement that has no `org_id` in it, as the constrained role.**
///
/// The vault is the subsystem where being wrong matters most, and it is the
/// one place in this suite where the two layers can be told apart over real
/// data. `isolation::surfaces`'s `secrets` block asks `Vault::get`,
/// `Vault::holds` and six more for the organisation next door's credential and
/// is told nothing — and every one of those assertions would pass with every
/// policy in the schema dropped, because the `WHERE org_id = $1` in the query
/// is what answers them. It has to: that file runs with the policies switched
/// off on purpose.
///
/// This one has no filter to answer it. `SELECT org_id FROM secrets` is the
/// whole statement, on the **default handle** — nothing scoped, nothing
/// `Db::as_org` keyed, an installation this process has to go and look up —
/// which is the path a careless query actually takes.
///
/// **Built on `an_installation_with_a_neighbour` rather than on `World`**, for
/// the reason that fixture exists: `World`'s tenants come from `Db::as_org`, a
/// pool somebody has already keyed, so a test written on it never reaches
/// installation resolution — which is where a security review found a
/// fail-open returning every organisation's rows. `docs/org-scoping.md` has
/// this as a rule because this programme has produced it three times.
///
/// **And the secrets are planted through the product**, which this ticket is
/// what made possible. Before it, `Vault::put` could not write into a second
/// organisation at all, so the only way to get a row next door was an
/// `INSERT INTO secrets` with a hand-rolled ciphertext — a fixture that would
/// have been testing the policy against SQL nobody ships. Both rows here are
/// written by `Vault::put` on a guarded handle, so the planting is the same
/// act a request performs.
#[tokio::test]
async fn a_credential_next_door_is_not_reachable_on_the_default_path() {
    let it = an_installation_with_a_neighbour("org_here").await;
    // The vault as the product holds it: the process's own handle, guarded,
    // with no organisation keyed into it by anybody. The organisation arrives
    // on each `Key`.
    let vault = crate::vault::Vault::new(
        it.db.pool().clone(),
        crate::vault::crypto::RootKey::generate(),
    );
    let here = crate::org::Org::resolved(it.here.clone());
    let next_door = crate::org::Org::resolved(NEXT_DOOR);

    for (whose, value) in [(&here, "our-own-token"), (&next_door, "next-doors-token")] {
        vault
            .put(
                crate::vault::Key::of(whose, crate::vault::GIT, "github", "u_ana"),
                value,
                "planting",
            )
            .await
            .unwrap_or_else(|e| panic!("planting a credential for {whose}: {e}"));
    }

    // The premise, counted from outside both layers, for `World::audit`'s
    // reason: every assertion below is a negative, and a negative passes
    // against an empty table.
    let plain = it.db.pool().unguarded();
    for table in ["secrets", "secret_access"] {
        let held: i64 =
            sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE org_id = $1"))
                .bind(NEXT_DOOR)
                .fetch_one(&plain)
                .await
                .unwrap_or_else(|e| panic!("counting {table} next door: {e}"));
        assert!(
            held > 0,
            "nothing was planted in {table} for the organisation next door, so \
             an assertion that this organisation cannot see it proves nothing"
        );
    }

    // ── the claim ──────────────────────────────────────────────────────
    for table in ["secrets", "secret_access"] {
        let got: Vec<String> = sqlx::query_scalar(&unfiltered(table))
            .fetch_all(it.db.pool())
            .await
            .unwrap_or_else(|e| panic!("reading {table} with no filter at all: {e}"));
        assert!(
            !got.is_empty(),
            "{table} came back empty, so this is passing because there is \
             nothing there rather than because the policy held"
        );
        assert!(
            got.iter().all(|org| org == &it.here),
            "`{}` on the default path returned {got:?}, which is not only \
             {}'s. A statement with no organisation in it reached another \
             tenant's credentials",
            unfiltered(table),
            it.here
        );
    }

    // ── and the same statement leaks with the policy off ───────────────
    //
    // Without this the two assertions above are sentences rather than
    // results. A negative passes for any reason at all — a typo in a table
    // name, a fixture that stopped planting, a handle that reads nothing —
    // so the policy comes off one table at a time and the identical statement
    // through the identical handle has to hand back the neighbour's rows.
    for table in ["secrets", "secret_access"] {
        sqlx::query(&format!("ALTER TABLE {table} DISABLE ROW LEVEL SECURITY"))
            .execute(&plain)
            .await
            .unwrap_or_else(|e| panic!("taking the policy off {table}: {e}"));

        let leaked: Vec<String> = sqlx::query_scalar(&unfiltered(table))
            .fetch_all(it.db.pool())
            .await
            .unwrap_or_else(|e| panic!("reading {table} with the policy off: {e}"));

        sqlx::query(&format!("ALTER TABLE {table} ENABLE ROW LEVEL SECURITY"))
            .execute(&plain)
            .await
            .unwrap_or_else(|e| panic!("putting the policy back on {table}: {e}"));

        assert!(
            leaked.iter().any(|org| org == NEXT_DOOR),
            "with the policy off, `{}` returned {leaked:?} and none of it is \
             the organisation next door's. So the assertion above was not \
             being answered by the policy, and this test proves nothing about \
             row-level security",
            unfiltered(table)
        );
    }

    // And the policies really did go back on, so a later assertion in this
    // process is not reading a database this test disarmed.
    let got: Vec<String> = sqlx::query_scalar(&unfiltered("secrets"))
        .fetch_all(it.db.pool())
        .await
        .expect("reading secrets again");
    assert!(
        got.iter().all(|org| org == &it.here),
        "the policy did not go back on: {got:?}"
    );
}

/// **An organisation genuinely called `unknown` is an organisation.**
///
/// `db::pool` used to compare the resolved organisation against
/// `const UNKNOWN: &str = "unknown"` to decide whether it had one — a
/// sentinel sharing a namespace with real organisation ids. An installation
/// whose organisation was called that was treated as unresolved for ever, and
/// every one of its queries ran unguarded. Proved by execution, which is why
/// the sentinel is gone and the answer is an `Option`.
///
/// `organizations.id` is free text, so this is a name somebody can choose.
#[tokio::test]
async fn an_organisation_called_unknown_is_an_organisation() {
    let it = an_installation_with_a_neighbour("unknown").await;

    for table in PLANTED_HERE {
        let got: Vec<String> = sqlx::query_scalar(&unfiltered(table))
            .fetch_all(it.db.pool())
            .await
            .unwrap_or_else(|e| panic!("reading {table}: {e}"));
        assert!(
            !got.is_empty() && got.iter().all(|org| org == "unknown"),
            "an installation whose organisation is called `unknown` read \
             {got:?} from {table}. Something is still treating that name as \
             `there is no organisation`"
        );
    }
}

/// **The limit switcher's three tables are inside the perimeter**, and a
/// cross-organisation write into one of them is refused by the database and
/// not only by the code above it.
///
/// This is the layer finding 3 of the security review should have met. That
/// finding was a saved selection being rewritten across an organisation
/// boundary through an `ON CONFLICT (id) DO UPDATE` that matched a globally
/// unique id and checked nothing else; it is fixed in `limits.rs`, which now
/// scopes the update to `(id, workspace_id, org_id)`. But the application
/// being right is the half that can regress in a refactor — this is the half
/// that cannot.
///
/// [`every_org_bearing_table_is_under_a_policy`] already covers these three
/// by reading the catalogue, and that is the test that will catch the *next*
/// table. This one names them, because a generic test also passes if a table
/// quietly loses the `org_id` column that put it in scope, and because the
/// specific claim — *this* write, across *this* boundary, refused — is the
/// one somebody reading the review wants to see asserted.
#[tokio::test]
async fn a_limit_policy_cannot_be_written_across_an_organisation() {
    let (db, _) = Db::open_for_test_owned().await.unwrap();
    let unguarded = db.pool().unguarded();
    let scoped = db.scoped().await.unwrap();

    // A workspace and a saved selection next door, planted underneath the
    // policies so that there is genuinely something there to reach for.
    sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $1) ON CONFLICT DO NOTHING")
        .bind(NEXT_DOOR)
        .execute(&unguarded)
        .await
        .unwrap();
    // The workspace the policy hangs off, and the machine it hangs off, both
    // of which the foreign keys insist on.
    for sql in [
        "INSERT INTO principals (id, org_id, kind, slug, name) \
         VALUES ('p_nd', $1, 'user', 'nd', 'nd') ON CONFLICT DO NOTHING",
        "INSERT INTO hosts (id, org_id, name, state, compute, path, created_by) \
         VALUES ('h_nd', $1, 'nd', 'Online', '{}'::jsonb, 'u.nd'::ltree, 'p_nd') \
         ON CONFLICT DO NOTHING",
        "INSERT INTO workspaces (id, org_id, host_id, created_by, name, path) \
         VALUES ('w_next_door', $1, 'h_nd', 'p_nd', 'nd', 'u.nd.w'::ltree) \
         ON CONFLICT DO NOTHING",
    ] {
        sqlx::query(sql)
            .bind(NEXT_DOOR)
            .execute(&unguarded)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }
    sqlx::query(
        "INSERT INTO workspace_limit_policies (workspace_id, org_id, mode, selection) \
         VALUES ('w_next_door', $1, 'manual', '[\"acme_only\"]'::jsonb)",
    )
    .bind(NEXT_DOOR)
    .execute(&unguarded)
    .await
    .expect("a policy next door");
    sqlx::query(
        "INSERT INTO workspace_limit_selections (id, workspace_id, org_id, name, account_ids) \
         VALUES ('sel_next_door', 'w_next_door', $1, 'Acme', '[\"acme_only\"]'::jsonb)",
    )
    .bind(NEXT_DOOR)
    .execute(&unguarded)
    .await
    .expect("a saved selection next door");

    // Nothing of theirs is visible from a handle scoped to this organisation.
    for table in [
        "workspace_limit_policies",
        "workspace_limit_selections",
        "user_limit_defaults",
    ] {
        let seen: i64 = sqlx::query_scalar(&format!(
            "SELECT count(*) FROM {table} WHERE org_id = '{NEXT_DOOR}'"
        ))
        .fetch_one(scoped.pool())
        .await
        .unwrap();
        assert_eq!(seen, 0, "{table} shows the organisation next door's rows");
    }

    // The exact write the review reproduced: the victim's saved-selection id,
    // supplied from somewhere that is not theirs.
    let rewritten = sqlx::query(
        "UPDATE workspace_limit_selections SET account_ids = '[\"northwind\"]'::jsonb \
          WHERE id = 'sel_next_door'",
    )
    .execute(scoped.pool())
    .await
    .expect("an update that matches nothing is not an error");
    assert_eq!(
        rewritten.rows_affected(),
        0,
        "a saved selection was rewritten across an organisation boundary"
    );

    // And a row cannot be smuggled into their organisation either.
    assert!(
        sqlx::query(
            "INSERT INTO workspace_limit_policies (workspace_id, org_id, mode, selection) \
             VALUES ('w_smuggled', $1, 'smart', '[]'::jsonb)",
        )
        .bind(NEXT_DOOR)
        .execute(scoped.pool())
        .await
        .is_err(),
        "a policy was written into the organisation next door from a handle \
         scoped to this one"
    );

    // Theirs is exactly as it was.
    let theirs: String = sqlx::query_scalar(
        "SELECT account_ids::text FROM workspace_limit_selections WHERE id = 'sel_next_door'",
    )
    .fetch_one(&unguarded)
    .await
    .unwrap();
    assert!(
        theirs.contains("acme_only"),
        "the organisation next door's saved selection changed: {theirs}"
    );
}
