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

/// Every migration at or after [`PROGRAMME_STARTS_AT`], by version.
///
/// It began as "the migrations the multi-tenancy programme added" and is now
/// simply every migration from that version up, because that is what
/// [`the_programme_is_the_migrations_it_claims`] asserts and the useful
/// property is the broader one: a file cannot join the set without joining
/// an audit and the frozen-checksum lists. The last entry is not a
/// multi-tenancy migration and says so.
///
/// Written out rather than derived, because this is the list the audit in the
/// pull request covers and a migration that joins the set without joining the
/// list is the thing [`the_programme_is_the_migrations_it_claims`] catches.
///
/// **The first three shipped in `firetower-v0.68.0` and can never be edited
/// again** — not even their comments, because sqlx checksums the bytes. See
/// [`a_published_migration_is_never_edited`].
///
/// **Most of them do one table's worth of work each**, which is the shape of
/// the fix rather than an accident of taste. Two hold a single statement
/// because a procedure may only commit part-way through when the `CALL` that
/// reached it is outside a transaction block — see
/// [`a_no_transaction_migration_holds_one_statement`]. The rest are split so
/// that no transaction ever holds `ACCESS EXCLUSIVE` on one table while
/// waiting for a lock on another.
const THE_PROGRAMME: [i64; 52] = [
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
    // ── the limit switcher's five ───────────────────────────────────────
    //
    // They sit here, before `row_level_security`, **so that its loop covers
    // them**. That migration enables RLS and writes `org_isolation` on every
    // table in the schema carrying an `org_id`, chosen by reading the
    // catalogue rather than from a list — so a table created before it is
    // inside the perimeter automatically, and one created after it is
    // silently outside. Ordering them here is the difference between
    // inheriting slice D's policy and hand-copying its predicate, and a
    // hand-copy is a thing that drifts.
    //
    // Audited together, because the answers are the same for all five.
    //
    // **Can they refuse?** No. There is no gate, no count, no constraint
    // validated against existing rows, and nothing that reads a column it
    // cannot be sure of. The one statement that could have refused was a
    // `DROP CONSTRAINT` without `IF EXISTS` on `roles`, naming the two check
    // constraints of the columns being dropped in the same statement — it is
    // gone, because dropping a column drops its constraints anyway and the
    // only thing the explicit form added was a way to fail.
    //
    // **What do they lock?** ACCESS EXCLUSIVE, briefly, on four small tables,
    // and nothing at all on the two large ones:
    //
    //   * `roles` — two `DROP COLUMN`. Catalogue-only: PostgreSQL marks a
    //     dropped column dead rather than rewriting. One row per profile.
    //   * `agent_fallbacks` — `DROP TABLE`. One row per session that ever had
    //     a hand-typed fallback list, which is almost none, and nothing reads
    //     it after this release.
    //   * `workspace_limit_policies` — `ADD COLUMN revision bigint NOT NULL
    //     DEFAULT 0`. A **constant** default, so no rewrite on 11+. One row
    //     per workspace.
    //   * `agent_account_switches` — `ADD COLUMN reason text`, nullable with
    //     no default. Catalogue-only. One row per switch ever made.
    //
    // `CREATE TABLE` takes SHARE ROW EXCLUSIVE on each foreign-key target for
    // the moment it writes the catalogue — no validation, because the new
    // table is empty. The two backfilling `INSERT … SELECT` read `sessions`,
    // `workspaces` and `agent_accounts` under ACCESS SHARE, which blocks no
    // writer. `events` and `agent_lines` are untouched.
    //
    // **May they share a transaction?** Yes, each with itself, and they want
    // to: the backfill in the first has to see the tables it created, and the
    // deletes in the third have to see rows the first wrote. They are five
    // files rather than one only because each is a separate decision somebody
    // may want to read on its own.
    20261205140000, // workspace_limit_policy   the setting, and the fold
    20261205150000, // user_limit_default       what a new workspace starts on
    20261205160000, // one_governing_policy     a tree is governed by its root
    20261205170000, // policy_revision          compare-and-swap on revocation
    20261205180000, // switch_reason            why a switch happened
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
    // ── M1: a person can belong to several organisations ────────────────
    //
    // Three files, audited for the same three questions. They are the expand
    // half of an expand/contract change: `users.org_id` and `users.role` are
    // untouched and still the truth, nothing reads the new table, and no
    // behaviour differs after they land.
    //
    // **Can they refuse?** Two of them, one way each, and it is the
    // `lock_timeout` giving up after about 90 seconds rather than waiting for
    // ever — `20261205130210`'s shape, for `20261205130210`'s reason. Nothing
    // else in them can raise: there is no gate and no count, because the
    // backfill is total by construction (`users.org_id` and `users.role` are
    // both `not null`, so every row has an answer and none can be stranded).
    //
    // **What do they lock?** `ShareRowExclusiveLock` on `users` — and on
    // `organizations` for `20261208120000`'s second foreign key — held to the
    // commit of each file. **No table is ever `ACCESS EXCLUSIVE` where
    // another session could see it**, which was measured rather than assumed:
    // `CREATE TRIGGER` has taken `ShareRowExclusive` since PostgreSQL 9.5, and
    // `pg_locks` on 17.11 says so. That lock does not conflict with
    // `AccessShare`, so reads never wait; it does conflict with
    // `RowExclusive`, so writes to `users` do. Measured end to end at a
    // million users with an ordinary reader and writer on `users` throughout:
    // 225 ms, 41 ms and 29.9 s for the three files, with reads peaking at
    // 6.5 ms and writes at 19.5 ms. At a realistic 1,000 users the three
    // total 124 ms.
    //
    // **May they share a transaction?** No, and that is why there are three.
    // The first two hold `ShareRowExclusive` on `users` until they commit, so
    // folding the backfill into either would hold writes to `users` shut for
    // the length of a pass over it — 30 s at a million rows instead of
    // 225 ms. The order is also load-bearing: the trigger is recorded *before*
    // the backfill drains, so the set of users with no membership is closed
    // before anything tries to empty it. That is `20261205130300`'s argument,
    // and `the_trigger_closes_the_window_and_the_backfill_drains_it` is it
    // executed.
    20261208120000, // memberships                 the table
    20261208120100, // memberships_mirrored        the trigger that keeps it true
    20261208120200, // memberships_backfill        everybody already here
    // ── the mail layer ──────────────────────────────────────────────────
    //
    // Two files, extracted from #565 and renumbered — they were
    // `20261129100000` and `20261129140000` there, which now sorts *before*
    // migrations that have already shipped. Audited for the same three
    // questions, measured on PostgreSQL 17 against a migrated schema.
    //
    // **Can they refuse?** No, and there is very little in them that could.
    // The first is one `create table` with no `references` anywhere, so it
    // reads no existing row, validates nothing against one, and depends on no
    // other table existing. The second is `add column proven_at timestamptz`
    // — nullable, no default, so a catalogue write with no scan. There is no
    // gate, no count, no `set not null` and no constraint validated against
    // data.
    //
    // **They land *after* `row_level_security` (20261206120000), and that is
    // correct rather than an oversight.** The note on the limit switcher's
    // five says ordering before it is what makes a table inherit
    // `org_isolation`, so the opposite choice has to be argued. It is argued
    // by the table carrying no `org_id`: that migration's loop is driven by
    // the catalogue's `org_id` column, so `mail_settings` would have been
    // outside the perimeter whichever side of it the file sat on. One relay
    // sends for every organisation on a deployment, so there is no
    // organisation to hold a row of this to — `isolation::inventory` records
    // it in `UNREACHED` with that reason, and
    // `inventory::every_table_is_assessed` fails if it is ever dropped.
    //
    // What the table *does* inherit is the **grant**, through that
    // migration's `alter default privileges`, and this is where that was
    // first measured: `has_table_privilege('firetower_tenant',
    // 'mail_settings', 'SELECT')` is true on a freshly migrated schema, with
    // `relrowsecurity = false` and zero policies. So the tenant role can read
    // and write this table unfiltered, and the only thing between a tenant
    // and it is that nothing reaches it on a guarded handle. Harmless here —
    // it is the deployment's and holds no tenant's data, and the password is
    // not in it — but it is the general shape of the gap, and
    // `isolation::inventory`'s module note and `docs/org-scoping.md` now say
    // so for all 28 of the tables with no `org_id`.
    //
    // **What do they lock?** `AccessExclusive` on `mail_settings` and its
    // primary-key index, plus a `Share` on the table while the index is
    // built — read out of `pg_locks` inside each transaction rather than
    // assumed. Nothing else, in either file: there is no foreign-key target
    // to take `ShareRowExclusive` on, and no existing table is named. The
    // first file's locks are on a relation no other session can see yet,
    // because the same transaction created it. 8.7 ms and 1.7 ms.
    // `events` and `agent_lines` are untouched, as is everything else.
    //
    // **May they share a transaction?** Each with itself. The second must
    // follow the first, since it alters the table the first creates, and
    // nothing in either wants to be split — neither can refuse, so there is
    // no failure to isolate and no lock to avoid holding. They are **two
    // files rather than one** for provenance: each was a separate decision in
    // #565 and carries its own argument, and the second's is the reasoning
    // behind `mail::available` being stricter than `mail::configured`, which
    // would be buried if it were folded into a column list. Merging them
    // would also have been defensible; neither has shipped.
    20261209120000, // mail_settings  how this deployment hands over a message
    20261209120100, // mail_proven    when a test send last got through
    // ── M2: you sign in as a person, and then pick an organisation ──────
    //
    // Six files. One adds a column and one fills it in, one is a read-only
    // gate, two build a unique index, and the last takes the
    // organisation-scoped claims away. Nothing a user can see behaves
    // differently after them: `users.org_id` is untouched, nothing resolves
    // a query from the new column, and both new indexes are satisfied by
    // every row on every installation that exists.
    //
    // **Can they refuse?** Four of them can, and each refusal is a decision
    // rather than a hazard.
    //
    //   * `20261210120100` refuses if two accounts share a username or an
    //     email address, naming them. On an installation that reached here
    //     through the product that is unreachable: `create_first_admin` is
    //     the only statement in the crate that writes `organizations` and
    //     it is gated on `users` being empty, so there is exactly one
    //     organisation, and `unique (org_id, username)` over one
    //     organisation already *is* `unique (username)`. The usual rule —
    //     an upgrade that stops with a hint nobody is there to read is a
    //     failed upgrade — does not apply, because there is no other
    //     branch: carrying on would leave a control plane whose
    //     `ON CONFLICT (username)` names no index, and two people sharing a
    //     sign-in. Nothing is applied when it raises;
    //   * `20261210120200`, `20261210120300` and `20261210120400` can give
    //     up after about 90 seconds, which is the `lock_timeout` rather
    //     than a wait with no end — `20261205130210`'s shape, for its
    //     reason. Each takes its attempt back with it, and the retry is the
    //     next start of the control plane;
    //   * `20261210120030` cannot refuse. Its pass is total by
    //     construction — `user_sessions.user_id` is
    //     `not null references users(id)` and `users.org_id` is `not null`
    //     — so there is no gate after it and the `DELETE` beside it is
    //     expected to match nothing;
    //   * `20261210120400` also refuses if `users` has no unique constraint
    //     on `(org_id, username)`, because a `DROP CONSTRAINT IF EXISTS` on
    //     a guessed name would leave it in place and report success.
    //
    // **What do they lock?**
    //
    //   * `20261210120000` — `ACCESS EXCLUSIVE` on `user_sessions`, `SHARE
    //     ROW EXCLUSIVE` on `organizations` for the foreign key. A nullable
    //     column with no default is a catalogue write, and the foreign key
    //     does not scan, because every existing row is null;
    //     `pg_constraint.convalidated` is true immediately afterwards.
    //     **It blocks reads**, which matters more than its few milliseconds
    //     suggest: `session_user` reads `user_sessions` on every
    //     authenticated request, so the exposure is the whole API;
    //   * `20261210120030` — `ROW EXCLUSIVE` on `user_sessions` and
    //     `ACCESS SHARE` on `users`. No table-level lock conflicts with a
    //     reader, so no `SELECT` anywhere waits — measured at 0.51 ms worst
    //     at every size. It is an `UPDATE` of every row, so it holds a
    //     *row* lock on each until it commits, and `session_user` writes
    //     those same rows on every authenticated request: **76 ms / 12.6 ms
    //     at a thousand sessions, 12.52 s / 12.33 s at a million**, the
    //     second figure being how long such a request waited. A million
    //     sessions is a million browsers open at once; the table holds one
    //     row per signed-in browser and `sweep_sessions` removes expired
    //     ones, so the realistic ceiling is people times devices. The file
    //     says what would change that judgement;
    //   * `20261210120100` — `ACCESS SHARE` on `users`. Two aggregates,
    //     blocking nothing;
    //   * `20261210120200` and `20261210120300` — `SHARE` on `users` for
    //     the length of each build. Readers are never blocked; writers wait,
    //     and the wait is the row count;
    //   * `20261210120400` — `ACCESS EXCLUSIVE` on `users`, three catalogue
    //     writes, no scan and no dependence on the row count.
    //
    // Measured on PostgreSQL 17.11 with an ordinary reader and an ordinary
    // writer on `users` and on `user_sessions` throughout, at a thousand
    // rows and at a million. Each file's own comment carries its numbers;
    // the five that touch `users` total **0.33 s** at a thousand users and
    // **3.35 s** at a million, and the backfill adds 76 ms / 12.52 s on the
    // size of `user_sessions`.
    //
    // **The longest any caller waited is 12.33 s** — a `session_user`
    // write, during the backfill, at a *million* live sessions, which is a
    // million browsers open at once. At a thousand it is 12.6 ms. The
    // longest wait that does not depend on an implausible row count is
    // 817 ms: writers to `users`, during the email index build at a million
    // users.
    //
    // **No read waited more than 10 ms anywhere** — and that one is on
    // `user_sessions`, during the `ALTER TABLE` in the first file. Reads of
    // `users` peaked at 3 ms. So nothing in this release makes the product
    // slow to look at; what it makes wait is writing.
    //
    // **Why no `CREATE INDEX CONCURRENTLY`, which is the obvious shape for
    // the two index files.** It was written that way and it deadlocks.
    // sqlx takes a session-level advisory lock before applying anything, so
    // a second process arriving mid-upgrade sits inside
    // `SELECT pg_advisory_lock($1)` — a running statement, so a live
    // virtual transaction. `CREATE INDEX CONCURRENTLY` waits for every live
    // virtual transaction in the database, including that one, which is
    // waiting for the advisory lock the builder holds. PostgreSQL resolves
    // the cycle by killing one of them. That turns the case the advisory
    // lock exists to make safe into a failed upgrade, which is worse than
    // the bounded write window it was avoiding, and no migration can work
    // around it. `20261210120200` carries the `pg_locks` output.
    //
    // **May they share a transaction?** No. Each index build holds `SHARE`
    // on `users` to its commit, so folding the two together would make one
    // window twice as long instead of two with a gap; `20261210120000`
    // holds `ACCESS EXCLUSIVE` on `user_sessions` and must not hold it
    // through `20261210120030`'s pass over the same table; and
    // `20261210120400` has to run last, because everything it drops must
    // stay enforced until its replacement is built.
    //
    // **`20261210120030` is the one that could have been left out and must
    // not be.** It fills in every session that already exists, from
    // `users.org_id`. Without it, M3 — which resolves the request's
    // organisation from that column, and refuses a query whose organisation
    // it cannot work out — signs out every browser that was open at the
    // moment of the upgrade. It has to be here rather than in M3 because M3
    // drops the column it reads from.
    // `an_upgrade_leaves_every_session_in_the_organisation_it_was_already_in`
    // seeds the sessions *before* the migrations, which is the only shape
    // of that test that can fail, and
    // `a_session_open_before_the_upgrade_still_works_after_it` is the same
    // seed taken one step further: it sends that browser's token through
    // `auth::admit` on the upgraded schema and reads back the work it had
    // open. M3 landed and both still hold.
    20261210120000, // user_sessions_current_org     the column a switch moves
    20261210120030, // sessions_remember_where_they_were  nobody is signed out
    20261210120100, // identity_is_already_a_persons the read-only gate
    20261210120200, // users_by_username             a name is a person's
    20261210120300, // users_by_email_global         an address is a person's
    20261210120400, // a_username_is_a_persons       the old claims go
    // ── the installation gets an identity of its own ────────────────────
    //
    // One file, and the smallest in the programme. `/bootstrap` has answered
    // `serverId: installation.org_id` since the first release, so the value a
    // client files its token, its cache and its registry row under is an
    // *organisation* id. That answered "which Firetower is this" for exactly
    // as long as an installation had one organisation to be confused with.
    // `installation_id` is the installation's own, and `/bootstrap` answers it
    // as `installationId` beside the deprecated `serverId`, which is unchanged
    // because the API is additive-only.
    //
    // **Can it refuse?** No. Three statements over a table with
    // `singleton boolean primary key`, so there is exactly one row and no
    // `UPDATE` that can leave anything behind. Nothing it adds can conflict:
    // the column is new and carries no constraint but `not null`, which the
    // backfill has already satisfied by the time it is applied.
    //
    // **What does it lock?** `ACCESS EXCLUSIVE` on `installation`, three
    // times, for a catalogue write and an `UPDATE` of one row. The table has
    // one row on every installation that has ever existed, so none of it
    // depends on a row count. What reads it is `org::of_installation` and
    // `db::pool::Pool::org` — asked when a host comes up and when a pool
    // resolves — and `accounts::organization`, which `/bootstrap` reads.
    // Those block for the length of the three statements and no longer.
    //
    // **May it share a transaction?** With itself, and it must: the backfill
    // has to see the column the first statement adds and the `SET NOT NULL`
    // has to see what the backfill wrote. Not with anything else, and there
    // is nothing else here.
    //
    // **Why three statements and not one.**
    // `ADD COLUMN ... NOT NULL DEFAULT <volatile>` would do it, and its
    // behaviour — a rewrite, the default evaluated per row — is correct but
    // is a property of the planner rather than of anything written down. The
    // long form says what every existing row gets.
    20261211120000, // the_installation_has_an_identity  not an organisation's
    // ── the sign-in policy's two ────────────────────────────────────────
    //
    // Not multi-tenancy work. They are in this list because the list is what
    // the audit covers and `the_programme_is_the_migrations_it_claims` holds
    // it to the directory — a migration that joins the set without joining
    // the list is a failing test, and that is worth more than the list being
    // thematically tidy.
    //
    // **Can they refuse?** No. Neither has a gate, a count, or a constraint
    // validated against existing rows. `20261212120000` creates a table and
    // inserts one row into it; `20261212120100` adds a nullable column with
    // no default. There is nothing in either that an installation's data can
    // make untrue.
    //
    // **What do they lock?** `20261212120000` locks nothing that exists — a
    // `CREATE TABLE` takes `ACCESS EXCLUSIVE` on a relation nobody else can
    // see yet, and the `references principals(id)` takes a brief `SHARE ROW
    // EXCLUSIVE` on `principals`, which is one row per person and per agent.
    // `20261212120100` takes `ACCESS EXCLUSIVE` on `users` for a catalogue
    // write: `timestamptz`, nullable, **no default**, so PostgreSQL 11 and
    // later record the column and rewrite nothing. Measured on 17.11 at
    // 1.9/2.3/3.7/4.3 ms over a million rows and 3.9 ms over a thousand —
    // the big table is not slower, which is the claim that matters — with
    // `relfilenode` and `pg_total_relation_size` unchanged across the
    // statement. The migration carries the figures and how they were taken.
    //
    // **May they share a transaction?** Yes, and they are separate anyway,
    // for the reason the rest of this list is: no transaction here holds
    // `ACCESS EXCLUSIVE` on one table while waiting for a lock on another.
    //
    // **And what does an installation that takes them see?** Nothing. The
    // seeded row is two empty arrays, which is *no opinion about anything*,
    // and with no `FIRETOWER_AUTH_METHODS` in the environment a way nobody
    // has an opinion about falls to `password` — exactly what every
    // installation did before they existed.
    // `an_installation_that_configures_nothing_signs_in_exactly_as_it_did`
    // is that claim driven through the real policy over an upgraded database
    // rather than a fresh one.
    20261212120000, // auth_policy                   the ways, and the row
    20261212120100, // email_proven                  the fact M4 will read
    // ── M3b: the single-organisation columns go ─────────────────────────
    //
    // The contract half of the expand/contract M1, M2 and M3a performed.
    // Three files, and the order between them is mandatory rather than
    // tidy — each one removes a dependency the next would otherwise refuse
    // on, and the refusal is the *good* outcome, so none of them is allowed
    // to reach for `cascade` to get past it.
    //
    // **Can they refuse?** Yes, one way each, and it is the same way: the
    // `lock_timeout` running out thirty times over. All three take `ACCESS
    // EXCLUSIVE` — on `users`, on the `directory_access` view, and on
    // `users` again — so each is wrapped in the two-second-and-retry shape
    // `20261208120000` established, and each raises with a message naming
    // what was not changed. There is no gate, no count, and no constraint
    // validated against existing rows in any of them: nothing an
    // installation's *data* can make untrue. What they wait for is other
    // people's transactions, which is the only thing a `DROP` on a live
    // table ever waits for.
    //
    // **What do they lock, and for how long?** Measured on 17.11 against a
    // populated schema with a reader and a writer running against `users`
    // throughout, at a million users and at a thousand:
    //
    //   * `20261213120000` — `ACCESS EXCLUSIVE` on `users`. 3.8 ms at a
    //     thousand users, 20.5 ms at a million. `DROP TRIGGER` takes the full
    //     lock where `CREATE TRIGGER` takes `ShareRowExclusive`, which is the
    //     asymmetry `20261208120100` measured and said would need this;
    //   * `20261213120100` — `ACCESS EXCLUSIVE` on the **view**, which holds
    //     no rows, and `AccessShare` on the five relations under it. 7.5 ms /
    //     25.8 ms, which is the longest single window in the release. The
    //     `lock_timeout` here is for the *queue*: a waiting `ACCESS
    //     EXCLUSIVE` makes every later reader of the view queue behind it;
    //   * `20261213120200` — `ACCESS EXCLUSIVE` on `users`, and briefly on
    //     `organizations` and `principals` while the two foreign keys
    //     involving `org_id` are dropped with it. 7.3 ms / 15.8 ms.
    //
    // **18.6 ms for the release at a thousand users and 62.1 ms at a
    // million**, under a concurrent reader and writer, with the longest
    // single window 25.8 ms. Nothing is rewritten — `relfilenode` and
    // `pg_total_relation_size` are unchanged across the whole release, 198 MB
    // before and after at a million rows — so no statement here reads a row.
    //
    // **The figures do grow with the row count, and the first draft of this
    // comment said they would not.** That was the natural guess for a
    // catalogue write and it is wrong: a thousand-fold more rows costs two to
    // six times the time, in catalogue work and the invalidation that follows
    // it rather than in a scan. The numbers above replaced invented ones
    // after the measurement, which is the only reason this paragraph exists.
    //
    // What a concurrent reader of `users` actually saw at worst was 7.5 ms,
    // against a 2.4 ms baseline with nothing migrating; a concurrent writer
    // saw 27.9 ms against a **45.3 ms** baseline, so the writes this release
    // delayed were inside the jitter the table already has.
    //
    // **`20261213120200` is the one that holds a table while it waits**,
    // because dropping a foreign key locks both sides of it and there is no
    // form of the statement that does not. That is `20261205130210`'s
    // 28.4-second failure in miniature, and it is answered the only way it
    // can be: not by splitting it — the dependency *is* the constraint — but
    // by bounding it, so the worst window is one two-second attempt rather
    // than one upgrade.
    //
    // **May they share a transaction?** Each with itself, and **not with
    // each other**, which here is a correctness claim and not a lock one:
    //
    //   * the trigger must go before the columns it reads, or `new.org_id`
    //     names a column that is not there and it refuses *every write to
    //     `users`* on an installation mid-upgrade;
    //   * the view must stop reading `users.org_id` before the column is
    //     dropped, or the drop refuses — and the only way past that refusal
    //     is `cascade`, which would silently drop the view and leave every
    //     directory read in the product selecting from nothing.
    //
    // One table per file holds as well: no transaction here takes `ACCESS
    // EXCLUSIVE` on one table while waiting for a lock on another, except
    // the foreign keys described above.
    //
    // **And what does an installation that takes them see?** Nothing, which
    // is the acceptance criterion in the owner's words. Nobody is signed out
    // — `user_sessions` is untouched and `current_org_id` is what M2
    // backfilled it with — and nobody's role changes, because every
    // membership was written from the `users` row it mirrors.
    // `an_upgrade_leaves_everybody_signed_in_with_the_role_they_had` is that
    // driven through `auth::admit` over an upgraded schema from rows seeded
    // before the migrations, and
    // `the_everyone_team_still_reaches_everybody` is the same shape for the
    // view.
    20261213120000, // the_mirror_comes_down         the trigger, and its function
    20261213120100, // everyone_is_the_memberships   the view stops reading the column
    20261213120200, // users_carry_no_organisation   org_id and role go
    // ── M4: somebody is invited to an organisation by address ───────────
    //
    // One file, and the first in the programme that an installation can see
    // the effect of. It adds a table and nothing else: no existing table is
    // altered, no column is added to one, no row anywhere is read or
    // written. An installation that takes it and never calls the three new
    // endpoints behaves exactly as it did before — there is no trigger, no
    // default, no view and no constraint through which an empty table could
    // reach anything.
    //
    // **Can it refuse?** One way: the `lock_timeout` running out thirty
    // times over, which is `20261205130210`'s shape for its reason. There is
    // no gate, no count, and no constraint validated against existing rows,
    // so there is nothing an installation's *data* can make untrue — the
    // table it creates is empty, so its three foreign keys validate nothing
    // and its two index builds scan nothing. When it gives up, nothing has
    // been applied and the next start of the control plane tries again.
    //
    // **What does it lock?** `ShareRowExclusive` on `organizations`, on
    // `principals` and on `users`, for the three foreign keys, held to the
    // commit. It conflicts with `RowExclusive`, so writes to those three
    // wait; it does not conflict with `AccessShare`, so **no read anywhere
    // waits**. Everything else it touches — the table, both indexes, the
    // policy — is on a relation created in the same transaction, which no
    // other session can see.
    //
    // Measured on PostgreSQL 17 against a fully migrated schema: **10 ms at
    // a thousand users and 38 ms at a million**, three runs each. It grows
    // with the row count even though it scans nothing, which is M3b's
    // finding repeated — catalogue work and the invalidation after it. And
    // against a writer holding `users` for six seconds it waited 5.02 s and
    // then applied, with a `SELECT` on `users` one second into that wait
    // returning in 3.1 ms.
    //
    // **May it share a transaction?** With itself, and it must: the indexes
    // and the policy name the table the first statement creates. Nothing
    // else in this release would want to.
    //
    // **It lands after `20261206120000_row_level_security.sql`, so it
    // writes its own policy** — that migration chose its tables from the
    // catalogue at the moment it ran. `20261208120000_memberships.sql` did
    // the same, and the predicate is character-for-character the same one.
    20261214120000, // invitations                  a standing offer of membership
    // a_principal_is_a_membership. The **expand** half of making a principal
    // a person *in an organisation*: `principals.user_id`, backfilled to
    // `principals.id` for every person, a foreign key behind it and one
    // partial unique index. **Nothing reads the column in this release.**
    //
    // **Can it refuse?** The `ADD COLUMN` and the `CREATE INDEX` cannot: the
    // column is nullable with no default, and the index is over
    // `(user_id, org_id)` where the backfill has just written one distinct
    // pair per person — a duplicate would need two `kind = 'user'`
    // principals sharing an id, which `principals_pkey` forbids.
    //
    // The foreign key **can**, on a `kind = 'user'` principal whose id is
    // not a `users` row. No release in this programme produces one —
    // `delete_user_in` retires the principal rather than deleting it, and
    // `users_are_principals` has always required the pair — but a database
    // that predates `retire_principal` could hold one, so the backfill
    // excludes exactly that case with an `exists` rather than leaving the
    // constraint to find it. A refusal here is an unattended upgrade that
    // stops with nobody at the keyboard.
    //
    // **What does it lock?** `AccessExclusive` on `principals` for the
    // `ADD COLUMN` and for the constraint — the latter validating every
    // existing row, with `ShareRowExclusive` on `users` beside it — then
    // `RowExclusive` for the backfill and `Share` for the index build.
    // **No read of `principals` is blocked by the last two**; writers wait
    // for the index.
    //
    // Measured on 17.11 with a concurrent reader and a concurrent writer on
    // `principals` throughout, as `psql` reports it: **19 ms in total at a
    // thousand principals, and 26.2 s at a million.** The backfill is 23.1 s
    // of that million-row figure and was the statement that looked cheapest
    // — setting a value in a newly-added column rewrites every row version.
    // The file carries the table and says why it is not batched: this table
    // holds one row per person and per team, so hundreds on a large
    // installation, where the whole file is under 20 ms.
    //
    // **May it share a transaction?** With itself, and it must — the
    // constraint and the index both name the column the first statement
    // adds, and the backfill has to run before the constraint validates.
    // Nothing else in this release would want to.
    //
    // **It does not touch `directory_access`**, and that is the one thing
    // worth knowing when reading it beside
    // `20261213120100_everyone_is_the_memberships.sql`. That file argued the
    // person arm should join `users` rather than `principals`, for
    // *existence rather than organisation*, and the argument still holds
    // while `grants.subject_id` is always a user id. The arm has to become a
    // `principals` join in the release that makes it not one, and what makes
    // that safe is this file's `ON DELETE SET NULL` — measured, because
    // without it a departed person's backfilled `user_id` outlives their
    // account and the rewritten arm hands their access back.
    20261215120000, // a_principal_is_a_membership   a principal per (person, organisation)
    // **Can it refuse?** Only on the lock, after thirty attempts over ninety
    // seconds — which is the good outcome: sqlx leaves the version
    // unrecorded and the next start tries again. Nothing in it depends on the
    // data. There is no gate, no count and no constraint validated against
    // existing rows; `create or replace view` either succeeds or does not
    // exist as a half-state.
    //
    // **What does it lock?** `ACCESS EXCLUSIVE` on `directory_access`, which
    // is a **view**: no rows, no scan, no rewrite, and the lock is held for a
    // catalogue write. `AccessShareLock` on the five relations the definition
    // names while the planner resolves them, which blocks nothing. What waits
    // is every reader of the view — the sixty-odd sites pasting
    // `access::filed_where`. `20261213120100` measured the same replacement
    // on the same view and this definition names the same number of
    // relations: **5.2 ms idle, 25.8 ms under a reader and a writer at a
    // million users.** No backfill, nothing to batch.
    //
    // **May it share a transaction?** It is one statement, so the question
    // only arises between files, and the answer is that it does not need to.
    // `create or replace view` reads `grants`, `principals`, `teams` and
    // `memberships` through the planner and writes nothing but the
    // catalogue, so it does not care whether `20261215120000`'s column is
    // committed or merely visible — sqlx applies in version order either
    // way. Nothing here needs another file's statements uncommitted, which
    // is what sharing one would buy.
    //
    // **What it must not be separated from is not a migration.** This file
    // and `access::filed_where`'s per-clause organisation pinning move
    // together or not at all. On the release before this one the directory
    // clause was partly protected *by the defect this file fixes*: the broken
    // `users` join resolved an other-organisation grant to nobody, so there
    // was no grant for an unpinned clause to match. Measured on 17.11 — view
    // fixed and clause unpinned, a person granted on another organisation's
    // `shared` reached two of this organisation's machines; clause pinned,
    // none. A cherry-pick that takes one and not the other opens a
    // cross-tenant read that is closed today, which is why the file says so
    // in its own first screen.
    20261216120000, // a_grant_names_a_principal     a grant resolves through principals
    // ── the code-first first sign-in ────────────────────────────────────
    //
    // One file, and the only one in the programme that touches `users` in
    // this release. It adds `has_had_a_password`, drops the `not null` on
    // `password_hash`, and puts a trigger and a check constraint around the
    // pair so the column can only ever move from *never had one* to *has
    // had one*.
    //
    // **The default is the security property, not a tidy-up.** The new way
    // in is open to an account whose `has_had_a_password` is false, so the
    // question this file has to answer is what every account that already
    // exists reads as. `boolean not null default true` answers it for all of
    // them at once, with no backfill to forget and no null state that could
    // be read as permission — and every later way of omitting the column
    // lands on the door being shut rather than open.
    // `an_upgrade_shuts_the_code_first_door_on_every_account_that_has_a_password`
    // is that driven from rows seeded before the programme.
    //
    // **Can it refuse?** Two ways, neither of them an installation's data:
    // the `lock_timeout` running out thirty times over, which is
    // `20261205130210`'s shape for its reason; and the check constraint, if
    // a row held a hash with the door open, which the `not null default
    // true` two statements earlier makes unreachable. Nothing is applied
    // either way and the next start of the control plane retries.
    //
    // **What does it lock?** `ACCESS EXCLUSIVE` on `users`, held to the
    // commit. Three statements want it and `CREATE TRIGGER`'s `SHARE ROW
    // EXCLUSIVE` is already covered by it. So **reads wait here**, which is
    // the one way this file is more expensive than `20261208120100`, and it
    // is bounded by the file's own length rather than by anybody else's
    // transaction.
    //
    // Measured on PostgreSQL 17.11 against a fully migrated schema, three
    // runs each: **4.1/3.6/14.5 ms at a thousand users and 63/97/67 ms at a
    // million**. Almost all of it is the check constraint's scan — 76.3 ms
    // of it at a million — because `ADD COLUMN` with a non-volatile default
    // is catalogue-only on 11+ and touches no row.
    //
    // **The draft before it cost two hundred times that**, and the figure is
    // in the file because it is the other half of the shape argument: a
    // nullable `password_set_at` needed `UPDATE users SET password_set_at =
    // created_at`, which rewrote every row and measured **15.9 s** at a
    // million.
    //
    // **May it share a transaction?** With itself, and it must: the
    // constraint needs the column, and the trigger and the constraint are
    // two halves of one claim.
    20261217120000, // a_password_once_set_is_never_unset   the one-way stamp
    // ── not the multi-tenancy programme, and on this list anyway ────────
    //
    // `host_lease` has nothing to do with organisations. It is here because
    // the list is not really "the programme" any more: it is **every
    // migration at or after `PROGRAMME_STARTS_AT`**, which is what
    // `the_programme_is_the_migrations_it_claims` actually asserts, and what
    // makes a new file join an audit rather than slip past one. A migration
    // that skipped it would skip the audit and the frozen-checksum list with
    // it.
    //
    // **Can it refuse?** No. One `ADD COLUMN lease jsonb` — nullable, no
    // default, no constraint, no backfill, no existing column read. There is
    // nothing for it to find and object to.
    //
    // **What does it lock?** `ACCESS EXCLUSIVE` on `hosts`, catalogue-only:
    // a nullable column with no default is a row in `pg_attribute` and no
    // table rewrite. `hosts` holds one row per machine in the fleet — tens,
    // on the largest installation anybody has — so the lock is held for the
    // length of a catalogue write. `events` and `agent_lines` are untouched.
    //
    // **May it share a transaction?** With itself, and it is one statement.
    // Nothing else is in the file.
    20261218120000, // host_lease                    a machine somebody rents
    //
    // `an_organisation_was_paid_for` is `host_lease`'s shape and is on this
    // list for `host_lease`'s reason: every migration at or after
    // `PROGRAMME_STARTS_AT` joins the audit, whether or not it is about
    // organisations.
    //
    // **Can it refuse?** No. One `ADD COLUMN subscription_seen_at
    // timestamptz` — nullable, no default, no constraint, no backfill, and
    // no existing column read. There is nothing for it to find and object
    // to. The `comment on column` beside it writes a catalogue row and
    // cannot fail on data.
    //
    // **What does it lock?** `ACCESS EXCLUSIVE` on `organizations`,
    // catalogue-only: a nullable column with no default is a row in
    // `pg_attribute` and no table rewrite. `organizations` holds one row per
    // organisation — one, on every self-hosted installation — so the lock is
    // held for the length of a catalogue write. Nothing else is touched.
    //
    // **May it share a transaction?** With itself, and it is two statements
    // against one table. Nothing else is in the file.
    20261219120000, // an_organisation_was_paid_for  the paywall's cache
    //
    // `environments` is on this list for `host_lease`'s reason — every
    // migration at or after `PROGRAMME_STARTS_AT` joins the audit, whether or
    // not it is about organisations — and it is the first since
    // `20261206120000_row_level_security.sql` to **create a table carrying
    // `org_id`**, which is the one thing on that list worth reading twice.
    //
    // **Can it refuse?** Three ways, all of them structural rather than
    // anybody's data.
    //
    //   * the two `create table`s, if `organizations`, `principals` or `repos`
    //     were not there. Every one of them predates this by months;
    //   * the `create policy org_isolation` statements, if a policy of that
    //     name already existed on either table. Neither table exists before
    //     this file, so neither can;
    //   * `alter table projects add column environment_id`, if `projects` were
    //     gone. `20261130120000_projects.sql` creates it and nothing drops it.
    //
    // There is no gate, no count, no backfill, and no constraint validated
    // against existing rows. The foreign keys it adds are on tables with no
    // rows in them, except `projects.environment_id`, which is nullable with
    // no default — PostgreSQL does not validate a foreign key against a column
    // that is entirely null, and there is nothing in `environments` for it to
    // find.
    //
    // **The policies are written out rather than inherited, and that is the
    // part a reader should check.** `20261206120000` enables RLS and writes
    // `org_isolation` on every table carrying an `org_id`, chosen by asking
    // the catalogue — but that loop ran at *that* version. A table created
    // after it is silently outside the perimeter unless its own migration says
    // so. Both tables here do, in `20261214120000_invitations.sql`'s shape.
    // `isolation::rls::every_org_bearing_table_has_a_policy` is what would
    // have caught the omission, and `isolation::inventory` is what requires
    // each of them to be planted in a surface or excused with a reason.
    //
    // **What does it lock?** `ACCESS EXCLUSIVE` on the two new tables, which
    // are empty and which nothing else can be holding, and on `projects` for
    // the `ADD COLUMN` — nullable with no default, so a row in `pg_attribute`
    // and no table rewrite. `SHARE ROW EXCLUSIVE` on `organizations`,
    // `principals`, `repos` and `environments` for the moment each foreign key
    // is written, with no validation because the referring tables are empty.
    // `projects` holds one row per project — tens on a large installation —
    // and `events` and `agent_lines` are untouched.
    //
    // **May it share a transaction?** With itself, and it must: every index,
    // policy and comment names a table two statements above it, and
    // `projects.environment_id` names a table created in the same file.
    20261220120000, // environments                  what a session starts with
    // **Can it refuse?** No. It creates a table nothing references yet, two
    // indexes on it, and a policy on it. A `CREATE TABLE` cannot collide with
    // data that does not exist, and the unique index is built on an empty
    // table, so there is no row that could already violate it.
    //
    // **What does it lock?** `ACCESS EXCLUSIVE` on `session_acts`, which it
    // has just created and which nothing else can be holding. It takes a
    // `ROW EXCLUSIVE`-grade reference on `sessions`, `organizations` and
    // `users` for the foreign keys — a catalogue write against each, not a
    // scan, because the referencing table is empty.
    //
    // **May it share a transaction?** With itself, and it is four statements
    // against one new table. Nothing else is in the file.
    20261220130000, // who_did_this  who approved what, for shared sessions
    // **Can it refuse?** The `grants` update could, on the primary key
    // `(directory_id, subject_kind, subject_id)`: repointing a stale row onto
    // a subject that already holds a grant on the same directory would
    // duplicate it. The `DELETE` in front of it removes exactly those
    // duplicates first, keeping the row the organisation can already see, so
    // there is nothing left for the update to collide with. Nothing else here
    // has a uniqueness constraint to violate, no column is being made `not
    // null`, and no constraint is validated against existing rows.
    //
    // **What does it lock?** `ROW EXCLUSIVE` on `grants`, `directories` and
    // `invitations`, taken only for the rows matched — which on a
    // single-organisation installation is **none**, because no principal is
    // ever outside the organisation of the thing naming it. `ACCESS SHARE` on
    // `principals` for the joins. There is no backfill, no scan of a large
    // table and nothing to batch: the affected set is the grants a hosted
    // organisation has written since signup shipped.
    //
    // **May it share a transaction?** With itself, and it must: the `DELETE`
    // exists to clear the way for the `UPDATE` two statements down, and a
    // crash between them would leave a directory whose stale grant had been
    // removed and whose live one had not been written.
    20261223120000, // a_grant_names_a_principal_here  the rows already written
    // **Can it refuse?** No, and the `set not null` is the statement that
    // could. It cannot, because the backfill above it cannot leave a row:
    // `connector_tools.skill_id` is `primary key references skills (id) on
    // delete cascade` and `skills.org_id` has been `not null` since that
    // table was created, so every row joins — and the `delete` between them
    // removes anything that somehow did not, which is the case that would
    // otherwise fail an unattended upgrade. The foreign key to
    // `organizations` is validated against existing rows and every value in
    // the column came from `skills.org_id`, which carries the same key, so
    // there is no value that could fail it. `create policy` is guarded by
    // the `if not exists` block every migration since `20261206120000` uses.
    //
    // **What does it lock?** `ACCESS EXCLUSIVE` on `connector_tools` for the
    // `add column` (nullable with no default, so a `pg_attribute` row and no
    // rewrite), the `set not null` and the `add constraint` (a verifying
    // scan each), and `enable row level security` and `create policy`.
    // `ROW EXCLUSIVE` on it for the backfill, `ACCESS SHARE` on `skills` for
    // the join, and `SHARE ROW EXCLUSIVE` on `organizations` for the moment
    // the foreign key is written. Those scans are of a table holding **one
    // row per connector somebody has fetched a tool list of** — tens on a
    // large installation, bounded by the plugins that have been imported
    // rather than by anything that grows with use — which is what lets this
    // follow `20261207120000`'s shape rather than a staged backfill.
    //
    // **May it share a transaction?** With itself, and it must: the
    // `set not null` rests on the backfill two statements above it, and the
    // policy names a column added in the same file. A crash between them
    // leaves a nullable `org_id` and no policy, which is the half-applied
    // state the `not null` exists to make impossible — a null there matches
    // no organisation under `org_id = nullif(current_setting(…), '')`, so
    // the row would be readable by nobody.
    20261229120000, // connector_tools_org  the cached tool list names a tenant
    // **Can it refuse?** No. It drops one unique index and builds a wider
    // one over the same column plus `org_id`, and anything unique on
    // `(path)` is unique on `(org_id, path)` by construction — so there is
    // no existing row it can reject. `artifacts.org_id` has been `not null`
    // since the table was created, so no row carries a null to index
    // around. There is no backfill and nothing is written.
    //
    // **What does it lock?** `ACCESS EXCLUSIVE` on `artifacts` for the
    // `drop index`, then `SHARE` on it while the replacement is built. Not
    // `CONCURRENTLY`: `artifacts` is one row per published page, the build
    // is sub-second, and a concurrent build cannot run inside a transaction
    // — which is the thing this must not give up, below.
    //
    // **May it share a transaction?** With itself, and it must. Between the
    // drop and the create there is no uniqueness claim on `artifacts.path`
    // at all, and a crash in that window would leave the table with none
    // and the version recorded as applied.
    20261230120000, // an_artifact_is_filed_per_organisation  u.kevin.notes, twice
];

// ── the grants that named a principal next door ────────────────────────

/// The version of the repair in this release.
///
/// Read by [`before_the_repair`] to stop the migration set one file short, so
/// that the rows it mends can be planted. Asserted to match a real file there
/// — renaming it without changing this leaves a test that seeds nothing.
const THE_REPAIR: i64 = 20261223120000;

/// Every migration *before* the repair, in a schema of its own.
async fn before_the_repair() -> sqlx::PgPool {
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

    let up_to_here = some_of_the_set(|v| v < THE_REPAIR);
    assert!(
        up_to_here.iter().any(|m| m.version == THE_REPAIR - 1)
            || up_to_here.iter().next().is_some(),
        "nothing is older than {THE_REPAIR}"
    );
    assert!(
        sqlx::migrate!("../../migrations/server")
            .iter()
            .any(|m| m.version == THE_REPAIR),
        "there is no migration {THE_REPAIR} — it was renamed and this test was \
         not, so the schema below is already repaired and nothing here is \
         about anything"
    );
    up_to_here
        .run(&pool)
        .await
        .expect("the installation as it was before the repair");
    pool
}

/// **The rows Firetower Cloud already holds are mended, and nothing else is
/// touched.**
///
/// The code half of this defect stops new rows being written wrong; it cannot
/// reach the ones already written. The owner's directory was created before
/// the fix and would keep listing its own administrator as `(gone)` on a
/// deployment that had taken the fix — which is a release that does not fix
/// what was reported.
///
/// **Three cases in one fixture, because the interesting part is which rows
/// move.** A repair that repointed everything would pass a test that only
/// checked the broken row:
///
/// 1. **the defect** — a grant, a `created_by` and an `invited_by` naming the
///    maker's anchor, which is in another organisation. These move.
/// 2. **a grant that was already right** — the ordinary self-hosted shape,
///    where the subject's principal is in the directory's own organisation.
///    This must not move, and it is what would catch a repair whose join was
///    the wrong way round.
/// 3. **a subject with no principal in the destination** — somebody named on
///    a directory who is not in that organisation at all. There is nothing to
///    repoint it to, and deleting an access rule to tidy a backfill is a
///    worse answer than leaving one that reaches nobody. This must survive
///    unchanged.
///
/// Read straight at the pool, which is what `upgrade` is for: the subject is
/// a database part-way through an upgrade, there is no request and no
/// organisation to be held to, and an assertion about what a migration wrote
/// that was itself filtered by one organisation would be marking its own
/// homework.
#[tokio::test]
async fn the_grants_that_named_a_principal_next_door_are_mended() {
    let pool = before_the_repair().await;

    // Two organisations, and a person whose anchor is in the first while
    // they work in the second — `create_signup_user` then
    // `adopt_organization`, written out because the product is on the other
    // side of the migration.
    // **One transaction for the lot.** `principals_person_is_a_user` is
    // `DEFERRABLE INITIALLY DEFERRED` and the cycle with `users_are_principals`
    // is settled at commit, so a principal and the `users` row it names cannot
    // be written as two statements each in their own.
    let mut planting = pool
        .begin()
        .await
        .expect("a transaction to plant the installation in");
    for sql in [
        "INSERT INTO organizations (id, name) VALUES ('o_home', 'The installation')",
        "INSERT INTO organizations (id, name) VALUES ('o_theirs', 'Ana Ltd')",
        // Her anchor, next door to the organisation she runs.
        "INSERT INTO principals (id, org_id, kind, slug, name, user_id) \
         VALUES ('p_anchor', 'o_home', 'user', 'ana', 'ana', 'p_anchor')",
        "INSERT INTO users (id, username, email) VALUES ('p_anchor', 'ana', 'ana@example.test')",
        // And the identity that carries everything she can do.
        "INSERT INTO principals (id, org_id, kind, slug, name, user_id) \
         VALUES ('p_here', 'o_theirs', 'user', 'ana', 'ana', 'p_anchor')",
        "INSERT INTO memberships (user_id, org_id, role) VALUES ('p_anchor', 'o_theirs', 'admin')",
        // Somebody who belongs only to the first organisation, for case 3.
        "INSERT INTO principals (id, org_id, kind, slug, name, user_id) \
         VALUES ('p_stranger', 'o_home', 'user', 'cal', 'cal', 'p_stranger')",
        "INSERT INTO users (id, username, email) VALUES ('p_stranger', 'cal', 'cal@example.test')",
        // A colleague of hers, filed correctly, for case 2.
        "INSERT INTO principals (id, org_id, kind, slug, name, user_id) \
         VALUES ('p_bo', 'o_theirs', 'user', 'bo', 'bo', 'p_bo')",
        "INSERT INTO users (id, username, email) VALUES ('p_bo', 'bo', 'bo@example.test')",
        "INSERT INTO memberships (user_id, org_id, role) VALUES ('p_bo', 'o_theirs', 'member')",
        // The directory she made, naming her anchor three times over.
        "INSERT INTO directories (id, org_id, name, slug, created_by) \
         VALUES ('d_westlabs', 'o_theirs', 'Westlabs', 'westlabs', 'p_anchor')",
        "INSERT INTO grants (directory_id, subject_kind, subject_id, level, granted_by) \
         VALUES ('d_westlabs', 'person', 'p_anchor', 'admin', 'p_anchor')",
        // Case 2: already right, and granted by the anchor so that the
        // subject and the granter are mended independently.
        "INSERT INTO grants (directory_id, subject_kind, subject_id, level, granted_by) \
         VALUES ('d_westlabs', 'person', 'p_bo', 'writer', 'p_anchor')",
        // Case 3: nothing to repoint it to.
        "INSERT INTO grants (directory_id, subject_kind, subject_id, level) \
         VALUES ('d_westlabs', 'person', 'p_stranger', 'viewer')",
        "INSERT INTO invitations (id, org_id, email, role, invited_by, expires_at) \
         VALUES ('i_dee', 'o_theirs', 'dee@westlabs.test', 'member', 'p_anchor', \
                 now() + interval '7 days')",
    ] {
        sqlx::query(sql)
            .execute(&mut *planting)
            .await
            .unwrap_or_else(|e| panic!("planting the installation: {sql}: {e}"));
    }
    planting
        .commit()
        .await
        .expect("committing the installation this test plants");

    // **The control for the premise.** The three columns really do name the
    // anchor at the moment the repair runs — without this the assertions
    // below would pass against a schema where the rows had never been wrong,
    // or against a fixture a later migration had already mended.
    //
    // **Asked of the rows and not of `directory_access`.** What makes the
    // anchor unreachable is the `org_isolation` policy on `principals`, and
    // this connection is the table owner, which policies do not apply to —
    // `20261206120000_row_level_security.sql` deliberately does not set
    // `force row level security`. So the view answers `admin` here either
    // way, and a control built on it would be measuring the absence of a
    // guard rather than the presence of the defect. The consequence through
    // the guarded path is
    // `access::tests::a_new_directory_names_its_maker_and_hands_them_the_administration`;
    // what this file can see, and what the migration changes, is which id
    // is in the column.
    assert_eq!(
        sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT subject_id, granted_by FROM grants \
              WHERE directory_id = 'd_westlabs' AND level = 'admin'"
        )
        .fetch_one(&pool)
        .await
        .expect("the admin grant before the repair"),
        ("p_anchor".to_string(), Some("p_anchor".to_string())),
        "the admin grant does not name the anchor before the repair runs, so \
         this test is not about the defect"
    );

    and_then_the_upgrade(&pool).await;

    // 1. The defect, in all three columns.
    let after: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT subject_kind, subject_id, granted_by FROM grants \
          WHERE directory_id = 'd_westlabs' AND level = 'admin'",
    )
    .fetch_all(&pool)
    .await
    .expect("reading the admin grant back");
    assert_eq!(
        after,
        vec![(
            "person".to_string(),
            "p_here".to_string(),
            Some("p_here".to_string())
        )],
        "the admin grant still names the anchor"
    );
    assert_eq!(
        sqlx::query_scalar::<_, Option<String>>(
            "SELECT created_by FROM directories WHERE id = 'd_westlabs'"
        )
        .fetch_one(&pool)
        .await
        .expect("reading who made it"),
        Some("p_here".to_string()),
        "`created_by` still names the anchor"
    );
    assert_eq!(
        sqlx::query_scalar::<_, Option<String>>(
            "SELECT invited_by FROM invitations WHERE id = 'i_dee'"
        )
        .fetch_one(&pool)
        .await
        .expect("reading who invited"),
        Some("p_here".to_string()),
        "`invited_by` still names the anchor"
    );

    // And every repointed id is in the organisation of the thing that names
    // it, which is the invariant
    // `access::tests::no_grant_names_a_principal_outside_its_directorys_organisation`
    // holds of the writers. Here it is asked of the repair.
    let strays: Vec<(String, String)> = sqlx::query_as(
        "SELECT g.directory_id, g.subject_id \
           FROM grants g \
           JOIN directories d ON d.id = g.directory_id \
           JOIN principals p ON p.id = g.subject_id \
          WHERE p.org_id <> d.org_id AND p.user_id IS NOT NULL \
            AND EXISTS (SELECT 1 FROM principals here \
                         WHERE here.user_id = p.user_id AND here.org_id = d.org_id)",
    )
    .fetch_all(&pool)
    .await
    .expect("asking every grant where its subject lives");
    assert!(
        strays.is_empty(),
        "grants still name a principal next door where one is available \
         here: {strays:?}"
    );

    // 2. The grant that was already right, untouched — subject and level
    //    both, so a repair that rewrote every row would fail here. Its
    //    `granted_by` did move, because that half was wrong.
    assert_eq!(
        sqlx::query_as::<_, (String, String, Option<String>)>(
            "SELECT subject_id, level, granted_by FROM grants \
              WHERE directory_id = 'd_westlabs' AND subject_id = 'p_bo'"
        )
        .fetch_one(&pool)
        .await
        .expect("the grant that was already right"),
        (
            "p_bo".to_string(),
            "writer".to_string(),
            Some("p_here".to_string())
        ),
        "a grant that was already correct was moved"
    );

    // 3. Nowhere to repoint it to, so it stays exactly as it was.
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            "SELECT level FROM grants \
              WHERE directory_id = 'd_westlabs' AND subject_id = 'p_stranger'"
        )
        .fetch_optional(&pool)
        .await
        .expect("the grant with nothing to resolve to"),
        Some("viewer".to_string()),
        "a grant whose subject is in no other organisation was removed. It \
         reached nobody before and reaches nobody now; deleting somebody's \
         access rule to tidy a backfill is not this migration's decision"
    );
}

/// **The duplicate a repoint would otherwise collide with is removed, and
/// the surviving grant is the one that works.**
///
/// `grants` is keyed by `(directory_id, subject_kind, subject_id)`. A
/// directory holding both spellings of the same person — one written before
/// the fix and one after — cannot have the stale row repointed onto the live
/// one. Without the `DELETE` in front, the migration raises a unique
/// violation and **the whole upgrade stops**, which on an unattended upgrade
/// is a control plane that does not come back.
#[tokio::test]
async fn a_directory_holding_both_spellings_of_one_person_upgrades() {
    let pool = before_the_repair().await;

    // **One transaction for the lot.** `principals_person_is_a_user` is
    // `DEFERRABLE INITIALLY DEFERRED` and the cycle with `users_are_principals`
    // is settled at commit, so a principal and the `users` row it names cannot
    // be written as two statements each in their own.
    let mut planting = pool
        .begin()
        .await
        .expect("a transaction to plant the installation in");
    for sql in [
        "INSERT INTO organizations (id, name) VALUES ('o_home', 'The installation')",
        "INSERT INTO organizations (id, name) VALUES ('o_theirs', 'Ana Ltd')",
        "INSERT INTO principals (id, org_id, kind, slug, name, user_id) \
         VALUES ('p_anchor', 'o_home', 'user', 'ana', 'ana', 'p_anchor')",
        "INSERT INTO users (id, username, email) VALUES ('p_anchor', 'ana', 'ana@example.test')",
        "INSERT INTO principals (id, org_id, kind, slug, name, user_id) \
         VALUES ('p_here', 'o_theirs', 'user', 'ana', 'ana', 'p_anchor')",
        "INSERT INTO memberships (user_id, org_id, role) VALUES ('p_anchor', 'o_theirs', 'admin')",
        "INSERT INTO directories (id, org_id, name, slug, created_by) \
         VALUES ('d_westlabs', 'o_theirs', 'Westlabs', 'westlabs', 'p_here')",
        // Both spellings, on the same directory, at different levels.
        "INSERT INTO grants (directory_id, subject_kind, subject_id, level) \
         VALUES ('d_westlabs', 'person', 'p_anchor', 'viewer')",
        "INSERT INTO grants (directory_id, subject_kind, subject_id, level) \
         VALUES ('d_westlabs', 'person', 'p_here', 'admin')",
    ] {
        sqlx::query(sql)
            .execute(&mut *planting)
            .await
            .unwrap_or_else(|e| panic!("planting the installation: {sql}: {e}"));
    }
    planting
        .commit()
        .await
        .expect("committing the installation this test plants");

    // The upgrade has to apply unattended, which is the first assertion.
    and_then_the_upgrade(&pool).await;

    assert_eq!(
        sqlx::query_as::<_, (String, String)>(
            "SELECT subject_id, level FROM grants WHERE directory_id = 'd_westlabs'"
        )
        .fetch_all(&pool)
        .await
        .expect("reading the grants back"),
        vec![("p_here".to_string(), "admin".to_string())],
        "the surviving grant is not the one the organisation could already \
         see, so the repair chose the row that reaches nobody"
    );
}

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

/// The last of M1's three files.
///
/// Everything at or below this version is the installation with `memberships`
/// mirroring `users.org_id` and `users.role`, and both columns still the
/// truth. [`and_then_m1`] is how a test asks for exactly that.
const M1_ENDS_AT: i64 = 20261208120200;

/// **M1's half of the upgrade, and no further.**
///
/// Not a convenience. M1's claims are about a state this schema *passed
/// through*: a membership kept in step with two columns on `users` by a
/// trigger, while those columns were still what the product read. M3b removes
/// the columns and the trigger, so a test that made those claims after
/// [`and_then_the_upgrade`] would be comparing against columns that are not
/// there — and there are only two ways out of that, deleting the assertion or
/// pointing it at something weaker. Both lose the claim.
///
/// Running the prefix keeps every assertion exactly as it was written,
/// against the schema it was written about, where it can still fail. The
/// tests that use it say in their own words why they stop here, and the ones
/// that are about the whole upgrade still run the whole upgrade.
async fn and_then_m1(pool: &sqlx::PgPool) {
    some_of_the_set(|v| v <= M1_ENDS_AT)
        .run(pool)
        .await
        .expect("everything up to and including M1's backfill");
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
    // **A browser this person left signed in**, which every used
    // installation has and which no seed here had until M2 needed one.
    // `user_sessions` gains `current_org_id` in
    // `20261210120000_user_sessions_current_org.sql`, and the row is what
    // makes `20261210120030`'s backfill a thing that can be tested rather
    // than read: a pass that fills in nothing passes against an empty table.
    "INSERT INTO user_sessions (token_hash, user_id, expires_at) \
     VALUES ($1 || '_t', $1 || '_p', now() + interval '30 days')",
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

/// The sharing an organisation has set up: a team, the team that is
/// everybody, a directory, and a grant of each kind.
///
/// **Its own helper rather than more rows on [`AN_INSTALLATION_IN_USE`]**,
/// because several tests assert exact counts over that seed and a row added
/// there changes what they are about. This is additive: a test asks for it
/// when it needs the access graph to exist, and nothing that does not ask
/// for it sees a different fixture than it saw before.
///
/// Everything here is a table that predates the programme —
/// `20260929120000_people_teams_and_paths.sql` creates all four — so it can
/// be planted before any of the migrations run, which is the whole point of
/// it. `$1` is the organisation and `$2` the one person's slug, matching
/// [`an_installation_in_use`], which has to have run first: the grants below
/// name its principal.
const AND_THE_SHARING_THEY_SET_UP: &[&str] = &[
    // The team that is everybody, which every organisation has from its first
    // boot. `teams.id` references `principals`, so the identity comes first.
    "INSERT INTO principals (id, org_id, kind, slug, name) \
     VALUES ($1 || '_everyone', $1, 'team', 'everyone', 'Everyone')",
    "INSERT INTO teams (id, org_id, name, everyone) \
     VALUES ($1 || '_everyone', $1, 'Everyone', TRUE)",
    // And a team somebody made, with the one person in it — so the
    // `team_members` arm of `directory_access` has a row and is not an empty
    // join that would agree with anything.
    "INSERT INTO principals (id, org_id, kind, slug, name) \
     VALUES ($1 || '_eng', $1, 'team', 'engineering', 'Engineering')",
    "INSERT INTO teams (id, org_id, name, everyone) \
     VALUES ($1 || '_eng', $1, 'Engineering', FALSE)",
    "INSERT INTO team_members (team_id, user_id) VALUES ($1 || '_eng', $1 || '_p')",
    "INSERT INTO directories (id, org_id, name, slug, created_by) \
     VALUES ($1 || '_dir', $1, 'Shared', 'shared', $1 || '_p')",
    // One grant of each kind, so all three arms of `directory_access` are
    // reached. The person grant is the one that matters here: its
    // `subject_id` is a principal id that is also a user id, which is the
    // equality `20261215120000_a_principal_is_a_membership.sql` leaves
    // standing.
    "INSERT INTO grants (directory_id, subject_kind, subject_id, level, granted_by) \
     VALUES ($1 || '_dir', 'person', $1 || '_p', 'admin', $1 || '_p')",
    "INSERT INTO grants (directory_id, subject_kind, subject_id, level) \
     VALUES ($1 || '_dir', 'team', $1 || '_eng', 'writer')",
    "INSERT INTO grants (directory_id, subject_kind, subject_id, level) \
     VALUES ($1 || '_dir', 'team', $1 || '_everyone', 'viewer')",
];

/// Plant one organisation's sharing. [`an_installation_in_use`] first.
async fn and_the_sharing_they_set_up(pool: &sqlx::PgPool, org: &str, slug: &str) {
    for sql in AND_THE_SHARING_THEY_SET_UP {
        sqlx::query(sql)
            .bind(org)
            .bind(slug)
            .execute(pool)
            .await
            .unwrap_or_else(|e| panic!("seeding the sharing in {org}: {sql}\n{e}"));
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
        /* `agent_fallbacks` stood here until the limit switcher folded it
        away. The seeded row is still accounted for — it is a
        `workspace_limit_policies` row now, which is a stronger thing to
        assert than the one it replaces: the table being gone is easy, the
        fold having actually happened on an installation with history is the
        part that could silently not. */
        "workspace_limit_policies",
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

/// **An installation that configures nothing signs in exactly as it did.**
///
/// The acceptance criterion for the sign-in policy, and it has to be asked of
/// a database with *history* rather than a fresh one. Every other test in the
/// crate starts from `Db::open_for_test`, which runs the whole migration set
/// into an empty schema — and on an empty schema the seeded `auth_policy` row
/// and a row an upgrade produced are indistinguishable, because they are the
/// same statement. What this adds is that the installation existed first: it
/// has people, a browser somebody left open, and a database that predates the
/// table.
///
/// Four controls, because without them this could pass against a build that
/// did nothing:
///
/// 1. `auth_policy` genuinely does not exist on the schema before the
///    upgrade, asked of the catalogue rather than assumed;
/// 2. `Reachable::all()` rather than nothing, so the claim is *the default is
///    a password* and not *this deployment happens to be able to do only
///    that*. A build that offered every completable way would pass against an
///    empty `Reachable` and fail here;
/// 3. the person who was there before the upgrade is the person who signs in
///    after it, by username;
/// 4. the session that opens is a real one — it is sent through
///    `auth::admit`, which is what every later request does with it.
#[tokio::test]
async fn an_installation_that_configures_nothing_signs_in_exactly_as_it_did() {
    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    an_installation_of(&pool, "org_one").await;

    // Control 1. The table the policy is read from does not exist yet, so
    // what is asserted below is genuinely the result of an upgrade.
    let table: Option<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables
          WHERE table_schema = current_schema() AND table_name = 'auth_policy'",
    )
    .fetch_optional(&pool)
    .await
    .expect("asking the catalogue");
    assert!(
        table.is_none(),
        "`auth_policy` already exists, so this installation is not older than \
         the migration that adds it and this test cannot fail"
    );

    // A password this test knows, on the person the seed planted. The seed
    // writes `'x'` as the hash, which is not a hash of anything.
    const PASSWORD: &str = "the password they have always used";
    sqlx::query("UPDATE users SET password_hash = $1 WHERE id = 'org_one_p'")
        .bind(crate::accounts::hash_password(PASSWORD).expect("hashing"))
        .execute(&pool)
        .await
        .expect("a password they chose before any of this existed");

    and_then_the_upgrade(&pool).await;

    let db = crate::db::Db::adopt(pool.clone());
    let accounts = crate::accounts::Accounts::new(db.pool().clone());

    // The row the migration seeded: an opinion about nothing.
    let sign_in = crate::auth::SignIn::opened(crate::auth::Policy::signing_in(), db.pool().clone())
        .await
        .expect("the policy an upgraded installation holds");
    let stored = sign_in.stored().await;
    assert_eq!(
        (&*stored.permitted, &*stored.forbidden),
        (&[][..], &[][..]),
        "an upgrade must not write an opinion on anybody's behalf"
    );
    assert!(
        !stored.require_proven_email,
        "and must not require something no account on this installation has"
    );

    // Control 2, and the claim. **An installation that has configured
    // nothing has no relay**, so what it offers after the upgrade is exactly
    // what it offered before: a password.
    let bare = crate::auth::policy::Reachable::default();
    assert_eq!(
        sign_in.modes(&bare).await,
        vec!["password"],
        "a client asking how to sign in after an upgrade has to be told \
         exactly what it was told before it"
    );

    // **And the one difference a relay makes, measured rather than
    // promised.** `code+password` is on by default and needs mail, so a
    // deployment that has proved its relay is offered one more way than it
    // was. This used to assert `["password"]` under `Reachable::all()`, and
    // it is changed deliberately: the way is the feature, and what has to
    // stay true is not that it is absent but that **no account on this
    // installation can walk it**.
    //
    // Which is the next three lines, over the real upgraded row: the person
    // the seed planted, with the password they have always used, asked
    // through the exact read the endpoint uses.
    let everything = crate::auth::policy::Reachable::all();
    assert_eq!(
        sign_in.modes(&everything).await,
        vec!["password", "code+password"],
    );
    // An address, because the way is asked for by one. The seed does not
    // write one — `create_first_admin` never asks for an address either —
    // so it is set here, which is the state an administrator who filled it
    // in would leave the row in.
    sqlx::query("UPDATE users SET email = 'kevin@westlabs.com' WHERE id = 'org_one_p'")
        .execute(&pool)
        .await
        .expect("an address on the account");
    let theirs = "kevin@westlabs.com";
    assert!(
        accounts
            .account_without_a_password_at(theirs)
            .await
            .expect("asking the way in")
            .is_none(),
        "somebody who has been signing in with a password since before any \
         of this existed came out of the upgrade able to replace it with an \
         emailed code"
    );
    assert_eq!(
        sign_in.password_way(&everything).await,
        Some(crate::auth::Way::Password),
        "and the branch `api::auth::login` takes is the one that opens a \
         session rather than the one that asks for a code"
    );

    // **Signing in, as the handler does it.** `api::auth::login` is these
    // three calls and the branch above, in this order; what it adds is an
    // HTTP envelope and a failure counter.
    let (user, home) = accounts
        .authenticate_person("kevin", PASSWORD)
        .await
        .expect("the lookup ran")
        .expect("the password that worked before the upgrade still works");
    // Control 3.
    assert_eq!(user.username, "kevin");
    assert!(
        !user.email_proven,
        "nothing has proven anything here and the new field says so rather \
         than defaulting to yes"
    );
    let token = accounts
        .open_session(&user.id, home.as_ref())
        .await
        .expect("a session opens");

    // Control 4. A token is only worth what the gate makes of it.
    let gate = crate::auth::Gate {
        paywall: Default::default(),
        policy: crate::auth::Policy::signing_in(),
        accounts,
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
    .expect("the session that was just opened admits its holder");
    assert_eq!(
        principal.org.as_ref().map(|o| o.as_str()),
        Some("org_one"),
        "and acts in the organisation this installation has always been"
    );
}

/// **The column the next ticket reads, on an installation that has one.**
///
/// `email_proven_at` is added to a `users` table that already has rows in it,
/// so the thing worth asserting is what those rows say afterwards: null, for
/// everybody, which reads as *not proven* and refuses nothing.
#[tokio::test]
async fn an_upgrade_leaves_every_existing_address_unproven_and_nothing_refused() {
    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    an_installation_of(&pool, "org_one").await;

    // An address they set years ago, before anybody could have proved one.
    sqlx::query("UPDATE users SET email = 'kevin@westlabs.com' WHERE id = 'org_one_p'")
        .execute(&pool)
        .await
        .expect("an address from before the column existed");

    let column: Option<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns
          WHERE table_schema = current_schema()
            AND table_name = 'users' AND column_name = 'email_proven_at'",
    )
    .fetch_optional(&pool)
    .await
    .expect("asking the catalogue");
    assert!(
        column.is_none(),
        "`users.email_proven_at` already exists, so the row below is not \
         being planted before the migration that adds it"
    );

    and_then_the_upgrade(&pool).await;

    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM users WHERE email_proven_at IS NOT NULL"
        )
        .await,
        0,
        "an upgrade cannot prove an address, and must not pretend to"
    );
    // And the control that there was something to be unproven: an empty
    // table would satisfy the line above.
    assert_eq!(
        count(&pool, "SELECT count(*) FROM users WHERE email IS NOT NULL").await,
        1,
        "there has to be an address here or the assertion above is vacuous"
    );
}

/// **An upgrade does not sign anybody out.**
///
/// The acceptance criterion for this whole programme, in the owner's words,
/// is that somebody who upgrades "does not have any issue or see any major
/// difference — it should just work". This is the largest available
/// violation of it, and it is created in M2 and would detonate in M3.
///
/// `20261210120000` adds `user_sessions.current_org_id`, so every browser
/// signed in at the moment of the upgrade gets a null. That costs nothing
/// in M2, because nothing resolves a query from the column yet. **In M3 it
/// is everybody signed out at once**: M3 resolves the request's
/// organisation from that column, and slice D made an organisation the
/// guard cannot work out *refuse* the query rather than run it unguarded —
/// so a null session is one that can read nothing at all.
///
/// `20261210120030` is the backfill that prevents it, and it has to be in
/// this release rather than the next one because **M3 drops `users.org_id`,
/// which is the only thing there is to backfill from.**
///
/// **The shape of this test is the point.** It seeds sessions *before* the
/// migrations and asserts about them afterwards. A test that opened a
/// session after the migration would be testing `open_session`, which
/// records an organisation on purpose, and could not fail however the
/// backfill was written — which is the failure this programme keeps
/// producing. The control below is that the sessions really were null when
/// the backfill arrived.
#[tokio::test]
async fn an_upgrade_leaves_every_session_in_the_organisation_it_was_already_in() {
    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    an_installation_in_use(&pool, "org_two", "ana").await;
    an_installation_of(&pool, "org_one").await;

    // Two browsers, one per organisation, from the seed.
    assert_eq!(
        count(&pool, "SELECT count(*) FROM user_sessions").await,
        2,
        "two people were signed in before the upgrade"
    );

    // The control: up to and including the column, every one of them has no
    // organisation. Without this the assertion below would pass against a
    // backfill that ran before anything needed it.
    some_of_the_set(|v| v <= 20261210120000)
        .run(&pool)
        .await
        .expect("everything up to and including the column");
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM user_sessions WHERE current_org_id IS NULL"
        )
        .await,
        2,
        "the column arrives empty, which is what the backfill is for"
    );

    and_then_the_upgrade(&pool).await;

    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM user_sessions WHERE current_org_id IS NULL"
        )
        .await,
        0,
        "every session that existed before the upgrade has an organisation \
         after it. A null here is a browser that reads nothing from M3 on"
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM user_sessions").await,
        2,
        "and none of them was deleted to achieve it"
    );

    // Each one in its *own* organisation, not whichever the pass reached
    // first. A backfill that set every row to one organisation would pass
    // both assertions above.
    //
    // Asked of `memberships` rather than `users.org_id`, which M3b drops:
    // this test runs the *whole* upgrade on purpose — the claim is that a
    // session survives all of it — so the comparison has to be against
    // something that is still there afterwards. It is the same rows.
    // `20261210120030`'s backfill read `users.org_id` and
    // `20261208120200`'s wrote `memberships` from the same column, so a
    // session filed anywhere but its own person's organisation fails here
    // exactly as it did before.
    let crossed = count(
        &pool,
        "SELECT count(*) FROM user_sessions s
          WHERE NOT EXISTS (SELECT 1 FROM memberships m
                             WHERE m.user_id = s.user_id
                               AND m.org_id = s.current_org_id)",
    )
    .await;
    assert_eq!(
        crossed, 0,
        "a session was filed in an organisation that is not its own user's"
    );
}

/// **The acceptance test for M3, in the owner's words: "a user who upgrades
/// does not have any issue or see any major difference. It should just
/// work."**
///
/// M3 moves the organisation every request acts in off `users.org_id` and
/// onto `user_sessions.current_org_id`, checked against `memberships`. The
/// thing that could go wrong on an upgrade is not subtle: every browser open
/// at the moment it happens holds a session row written before that column
/// existed, and a session that resolves no organisation can read nothing.
/// That is everybody signed out at once, which is the largest available
/// violation of the sentence above.
///
/// **The shape is the whole point, and it is the one
/// [`an_upgrade_leaves_every_session_in_the_organisation_it_was_already_in`]
/// already uses.** The session is planted *before the migrations run*, on a
/// schema where `current_org_id` does not exist. A test that opened a session
/// afterwards would be testing `open_session`, which records an organisation
/// on purpose, and could not fail however the backfill or the resolution were
/// written.
///
/// That one asserts about the *column*. This one asserts about the
/// *request*: it brings the installation up to date, puts a `Db` and a
/// `Gate` over the upgraded schema, and sends the token that browser has been
/// holding through `auth::admit` — the shipped path, the one that reads the
/// column. Then it reads what the seed planted, through the organisation the
/// request resolved, because "signed in" is not the claim; "still sees their
/// work" is.
///
/// **Four controls**, because this is a test whose every assertion is a
/// positive one and those are the ones that pass for the wrong reason:
///
/// 1. `current_org_id` genuinely does not exist on the schema the session is
///    planted into, asked of the catalogue rather than assumed. Without it,
///    "planted before the migrations" is a claim about the order of two
///    function calls;
/// 2. the session is the one that was planted, not one the product opened:
///    the row count is held at one across the upgrade;
/// 3. what the request reads is non-empty, so "it saw its own rows" is not
///    passing against an empty database;
/// 4. the organisation it resolved is the seeded one by name, so a build
///    that resolved *any* organisation would not pass.
#[tokio::test]
async fn a_session_open_before_the_upgrade_still_works_after_it() {
    /// The token the browser has been holding since before the upgrade.
    ///
    /// Planted as its fingerprint, which is what the row stores, through the
    /// product's own `fingerprint` — so this is the token `auth::admit` will
    /// accept rather than a value this test hopes it will.
    const TOKEN: &str = "a-token-from-before-the-upgrade";

    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    an_installation_of(&pool, "org_one").await;

    // Control 1. The column M3 reads does not exist yet, so this session is
    // unambiguously older than the migration that adds it.
    let column: Option<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns
          WHERE table_schema = current_schema()
            AND table_name = 'user_sessions' AND column_name = 'current_org_id'",
    )
    .fetch_optional(&pool)
    .await
    .expect("asking the catalogue");
    assert!(
        column.is_none(),
        "`user_sessions.current_org_id` already exists, so the session below \
         is not being planted before the migration that adds it and this test \
         cannot fail"
    );

    // Their browser, left signed in. `an_installation_in_use` plants one of
    // its own with a token nobody knows; this is the same row with a token
    // this test can present.
    sqlx::query("DELETE FROM user_sessions")
        .execute(&pool)
        .await
        .expect("clearing the seed's own session");
    sqlx::query(
        "INSERT INTO user_sessions (token_hash, user_id, expires_at)
         VALUES ($1, 'org_one_p', now() + interval '30 days')",
    )
    .bind(crate::accounts::fingerprint(TOKEN))
    .execute(&pool)
    .await
    .expect("a browser somebody left open");

    and_then_the_upgrade(&pool).await;

    // Control 2. One row, and it is the one that was planted: nothing opened
    // a session during the upgrade and nothing deleted this one.
    assert_eq!(
        count(&pool, "SELECT count(*) FROM user_sessions").await,
        1,
        "the session that was open before the upgrade is not the session \
         being asked about afterwards"
    );

    // The product, over the schema that was just upgraded.
    let db = crate::db::Db::adopt(pool.clone());
    let accounts = crate::accounts::Accounts::new(db.pool().clone());
    let gate = crate::auth::Gate {
        paywall: Default::default(),
        policy: crate::auth::Policy::signing_in(),
        accounts: accounts.clone(),
    };

    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        axum::http::header::AUTHORIZATION,
        format!("Bearer {TOKEN}").parse().expect("a header value"),
    );
    let principal = crate::auth::admit(
        &gate,
        &headers,
        None,
        std::net::IpAddr::from([203, 0, 113, 9]),
    )
    .await
    .expect("the gate answered")
    .expect(
        "the session that was open before the upgrade still admits its \
         holder. Nothing here signs anybody out: `20261210120030` filled \
         this row's organisation in from `users.org_id` precisely so that M3 \
         would not",
    );

    // Control 4, and the claim. Not "it resolved something": the organisation
    // it resolved is the one this installation has always been.
    assert_eq!(
        principal.org.as_ref().map(|o| o.as_str()),
        Some("org_one"),
        "the request resolved no organisation, or resolved the wrong one. A \
         `None` here is a person who is signed in and can read nothing, which \
         is the failure this release exists to avoid"
    );
    assert_eq!(
        principal.user.as_ref().map(|u| u.username.as_str()),
        Some("kevin"),
        "and it is still them"
    );

    // **And they still see their work.** Signed in is not the claim; the
    // workspace that was open and the agent that was running are. Read
    // through the organisation the *request* resolved, which is the path
    // every handler takes after M3.
    let acting = crate::api::access::acting_in(&principal)
        .expect("a request with an organisation to act in");
    let as_them = db.as_org(acting.clone());

    let theirs = as_them
        .sessions("org_one_p")
        .await
        .expect("the agents they had running");
    // Control 3.
    assert!(
        !theirs.is_empty(),
        "the upgraded installation holds no sessions for this person, so \
         'they still see their work' is a claim about an empty set. \
         `AN_INSTALLATION_IN_USE` plants one"
    );
    assert!(
        theirs.iter().any(|s| s.title == "Weighing the log"),
        "the agent this person had running before the upgrade is not in what \
         they can see afterwards: {:?}",
        theirs.iter().map(|s| &s.title).collect::<Vec<_>>()
    );

    let people = accounts
        .users_of(acting)
        .await
        .expect("who is in this organisation");
    assert!(
        people.iter().any(|u| u.username == "kevin"),
        "the member list the request resolved does not hold the one account \
         this installation has: {:?}",
        people.iter().map(|u| &u.username).collect::<Vec<_>>()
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
/// The digests are what `git show <release>:<path> | shasum -a 384`
/// produces. **If this test fails, do not update the digest.** Put the file
/// back and make the change somewhere that has not shipped.
///
/// **This used to hold three of the programme's eighteen files**, which were
/// all that had shipped when it was written. Fifteen more have since: the tag
/// `firetower-v0.69.0` carries everything up to `20261205130510`, and
/// `0.70.0` — released the same day, which is what `version.txt` and
/// `CHANGELOG.md` say — carries `20261206120000_row_level_security.sql`. So
/// every migration this programme has added is now frozen, and every one of
/// them is listed. A file that has shipped and is not here is a file somebody
/// can reflow a comment in without finding out.
///
/// `git cat-file -e firetower-v0.69.0:migrations/server/<file>` is how to ask
/// the question for a single file before touching it.
///
/// ── and twenty of them were on the wrong list ──────────────────────────
///
/// **M3b found this test protecting 24 files and letting 20 through.**
/// Everything from `20261205140000` to `20261212120100` sat in
/// [`UNPUBLISHED`] — "not shipped, still editable" — and every one of them is
/// in a tag: v0.71.0 through v0.75.0, five releases' worth. Anybody could
/// have reflowed a comment in `20261208120100_memberships_mirrored.sql` and
/// this test would have stayed green while every installation on v0.71.0
/// refused to start on its next upgrade.
///
/// **Nothing was wrong when each was written.** A migration goes on
/// `UNPUBLISHED` the day it is merged, because that is true then, and it is
/// moved across when a release carries it — by somebody who remembers. Five
/// releases went out and nobody did, which is what a list maintained by hand
/// beside a thing that happens automatically eventually does. The paragraph
/// above saying "every one of them is listed" was written when it was true
/// and was not re-checked after.
///
/// All twenty were verified byte-identical to the tag that first carried
/// them before being pinned here, so this is a dead check turned back on and
/// not a new claim. **What would make it permanent is deriving the list from
/// the tags instead of writing it down** — `git tag --contains` per file, in
/// this test — which is a ticket rather than a line, because it needs the
/// tags to be fetched in CI and they are not today. Until then the two lists
/// still have to add up, which is what catches a *new* migration; what it
/// cannot catch is a release going out.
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
        (
            20261202140000,
            "firetower-v0.69.0",
            "74eb61afa44d7cbdf2659600004fab85703e90fc822b01aaa5e21ae013cde616\
             58f53ac9f2208f4760efce18eefec8a4",
        ),
        (
            20261203120000,
            "firetower-v0.69.0",
            "f323a772ced182fab8c2573b671e322d4ddfb6463f046ca540cd81c33e00df21\
             2136cade30d937b0d7e6035ef678677f",
        ),
        (
            20261204120000,
            "firetower-v0.69.0",
            "629c2916bba869871cc289eb62c7493d2a6c8da8543d66ce2e972c36d4e0a080\
             22240ca3c63c822e52d7b4598aa257e8",
        ),
        (
            20261205120000,
            "firetower-v0.69.0",
            "09a1ac7642221b42e9b841ac5ebc76db1488e73a84fd686704bbbe7f088d384c\
             47052aab026ec3b01cc7c68318e4244c",
        ),
        (
            20261205130000,
            "firetower-v0.69.0",
            "080a450913653fa4d14ee306c32be3d8b290ed9feb61364df7aba97fb2849562\
             d6c5659103a65c42f123238a7b9c3597",
        ),
        (
            20261205130100,
            "firetower-v0.69.0",
            "40632d35a403a75f1ceeb4ffb57ed8cc872c48986f3886a8ac3534df7fb3a963\
             bd5520e90fbf15b0deadfe0e013313e3",
        ),
        (
            20261205130200,
            "firetower-v0.69.0",
            "5ee270d48da17030e78f343782a91c3c49461a109730c3b852335576d36c0385\
             203cd39f49824636729bb075df0eeb2b",
        ),
        (
            20261205130210,
            "firetower-v0.69.0",
            "779e19ddf4ce6257ec11dfa26b264f4ca65c653fd63ea654f6d102126268e88b\
             7251908549c9fcf708dc7f83cc72401f",
        ),
        (
            20261205130220,
            "firetower-v0.69.0",
            "648252591cdacbfcc236a55b83c63edcd40a26959d78c38f3df8dc1ca792823a\
             32e847171c271870897ebe68d10c02ef",
        ),
        (
            20261205130300,
            "firetower-v0.69.0",
            "ab201bf1b003e4624c9241445c58990fd492ef6eae9233a40e2ff05e53bc6345\
             74157a90b3ec2f22808144d27d791c01",
        ),
        (
            20261205130400,
            "firetower-v0.69.0",
            "479db0a8b29ee0fbe4e26cbbd2a52c3551fc20e773d867496d93672d03c3bcec\
             d16d620177efc8bcb5988c7957625930",
        ),
        (
            20261205130410,
            "firetower-v0.69.0",
            "d894acd3094f7cd6140f1e42155e56c6fa5c71607898ee2125b7b5604c1022c2\
             3e8d5dba7109e1eda36e7f77613985b5",
        ),
        (
            20261205130500,
            "firetower-v0.69.0",
            "a42e42a5af5cf5fba7f179a2cfde9d17b659b497c247b0de6642c22a1675729d\
             2ddfea5f31f6b909f715c2302ef8603d",
        ),
        (
            20261205130510,
            "firetower-v0.69.0",
            "e90cc22e5e4b0d0628904d58236398750c7aa2c2a281c43f7ed67cba9f2fa0ff\
             e81c1a6a19b7312ae748041409e8433e",
        ),
        (
            20261206120000,
            "firetower-v0.70.0",
            "9095dacaed750232bb63bfeaf23946d28b201a03ea7042b5915d62cb15b1e477\
             22da366603615e6b8ccd490b6e606d7c",
        ),
        (
            20261205140000,
            "firetower-v0.72.0",
            "6030edc4d0ba27534bba03f701d64cb1267f8e7ac8bc3dffebe4b9a1af87fef9\
             608f287ef754c62682b22f073203c537",
        ),
        (
            20261205150000,
            "firetower-v0.72.0",
            "b1c91e9b7c371c03c41d802623f0f1c96fa863b687fd9f691b57093f25a27766\
             fbe95448a9d4dee1a72b73d147d175f5",
        ),
        (
            20261205160000,
            "firetower-v0.72.0",
            "e89aeaa3278d91611839b926ef753608a4c9fdbe8436c160220dfbb16538ae00\
             50ea5a85de717ab7147a062f525fd0d8",
        ),
        (
            20261205170000,
            "firetower-v0.72.0",
            "a52bdebe633bb7db9c7b1b0160510c8be48e7f2f66990882b96432ff398700f8\
             4a13d8c041b5668c2b99d45a69e56bcc",
        ),
        (
            20261205180000,
            "firetower-v0.72.0",
            "a5878e1c4c7da25b21c82385d25d74a849de42f3fa4770a8ddabfecc8bbbe74e\
             352ec7a6719a61bba70afcc77bd5311b",
        ),
        (
            20261207120000,
            "firetower-v0.71.0",
            "fb5bb895eb387ee7ab5008abdbf3717d20e148ac2aed6979f6ed526dab945bc5\
             d3f49fd6823ef4e90367c3ef7c88a57a",
        ),
        (
            20261208120000,
            "firetower-v0.71.0",
            "1f3a6fee024c7d5c00c5e5125af8c2769e8581a9a2261d220394413043c70b12\
             648ba4dde904e09abc6a7738f46e73cb",
        ),
        (
            20261208120100,
            "firetower-v0.71.0",
            "32192bd463ee8f7fb5d6287a76e5155b9a99cf32e60bf8ea7cb0ee7431a64131\
             470f23f4cf59c46aafe6581fef5d6067",
        ),
        (
            20261208120200,
            "firetower-v0.71.0",
            "1e132e627a95f69959d6542f5152351022be2742228a901aa4bd9c995df14e76\
             8b61c998ecfbd1fef45dbe762a69815f",
        ),
        (
            20261209120000,
            "firetower-v0.73.0",
            "4c131cb9f7e27502ac26a0ef1e35f03748745c8bd99086e65626922a7bd796d7\
             720bff1431322b1a9c2e8c7d581a27cf",
        ),
        (
            20261209120100,
            "firetower-v0.73.0",
            "6d66fa9c347a85a5a8297e9c22240381c94073959c12b4e27d6d37103ffc7391\
             def6c4e500da010367f0052125623116",
        ),
        (
            20261210120000,
            "firetower-v0.74.0",
            "ca652b0833b264752fbe12dbfd0272ba2e79f2a4b07809820f06e47b0ae56c74\
             6b475f5f402b5a28a0490ad57f1185a8",
        ),
        (
            20261210120030,
            "firetower-v0.74.0",
            "6b3fe1512056b252771022fef5e7f2548515f28dd915620dbc52818df7271c16\
             bde0b02a49d90f3a1a963c95b25557ac",
        ),
        (
            20261210120100,
            "firetower-v0.74.0",
            "22a0b9f059a245bdab78e9d65a7c4e2cacefdb7440e73b811676b0e243aa2ecd\
             34a1ecad820af5cae284ba25e52ce948",
        ),
        (
            20261210120200,
            "firetower-v0.74.0",
            "70612ae6e2452eea7f7c4b2fe300e958ee0d2f1697bfb5a5f5816bb88a1c5fad\
             8af2838010448977f9522c70ec22b651",
        ),
        (
            20261210120300,
            "firetower-v0.74.0",
            "567a5d6bf5e33a4c4778d00651af1a275ec7d1a238ae1c140aea5263b0aebbaf\
             2012eab016a32d1a99c5d39e1478339c",
        ),
        (
            20261210120400,
            "firetower-v0.74.0",
            "3887c195d4e871a46fd8b6a2705fb558d602480608cba5b4cc7c865aebfbfaec\
             a265091d1bf18309f68910110e5001a0",
        ),
        (
            20261211120000,
            "firetower-v0.75.0",
            "936d5ef28fa23409dd73da944d68f1855a40546a767b960e113e092ccfddb047\
             5e94d45bebb618d9b0972de7db02c998",
        ),
        (
            20261212120000,
            "firetower-v0.75.0",
            "2c1686bd88e842ec03641df034efaab1373e346e7699b9df7d7000bf5e5bbdf0\
             612062dbce10b5384e4c9ebc683ec73d",
        ),
        (
            20261212120100,
            "firetower-v0.75.0",
            "db02f19d8967539a77ddb047b213e05b6a533bfdaacbfd2ba6478a3b718f756f\
             564aa3fc224963753781d5c9785fab2f",
        ),
        (
            20261213120000,
            "firetower-v0.78.0",
            "1d652e675a9cd240c4850969bc1ac47835f263f2f1e5c8b65c59cfdc6bf9ded9\
             0b9625b73d2bc7bfc444dfb30852eadc",
        ),
        (
            20261213120100,
            "firetower-v0.78.0",
            "0833a0918cfea553380d6ecb29b617f81681f2e06e5bb72a9ca81c32eb070944\
             b2dde2fab22c26fce93c4473efd99884",
        ),
        (
            20261213120200,
            "firetower-v0.78.0",
            "1226fd314fa860ecd6e4b155a804c30f89ae797efa4960b6cb354193c436f985\
             22b310955e8b5488972b41148030731f",
        ),
        (
            20261214120000,
            "firetower-v0.78.0",
            "bedf09e4581f127d15d18e03b8e9c0eebdded4f4db6e8d5e6f85ae12b454328a\
             3392f6b422166e32549a60fc2cc4024d",
        ),
        (
            20261215120000,
            "firetower-v0.78.0",
            "e2fc20007e37eb8b741ab43396b9478126fa42db795ae1a7ad1ca9b21a090dae\
             216ff493e2dc4c2d4c34c43b3cfe3797",
        ),
        (
            20261216120000,
            "firetower-v0.78.0",
            "5ed74a137a1dbff15f45c018e47fb3baff7e32164af91ed4f20b64691c7fc36f\
             32f39ca2ef658f2437fdc22960ab7517",
        ),
        (
            20261217120000,
            "firetower-v0.78.0",
            "5f28f990a201b3cf73f297a2c09a048343efda47c3adfa279426182394ec5164\
             a23d77c8065b9139d5f5297fd74ea1c2",
        ),
        (
            20261218120000,
            "firetower-v0.79.0",
            "2c368f664d013b11eb6e2f7c756ed9fc226f35c66f9b2ced5d907a415e0b2738\
             693b93cf73a51463ffda658b413f47fc",
        ),
        // **0.83.0, the release that refuses an unpaid organisation.** Frozen
        // the moment that tag went out: an installation has applied it and
        // recorded this checksum, so editing the file now would make its
        // upgrade refuse.
        (
            20261219120000,
            "firetower-v0.83.0",
            "fd1a3db3b3cae7e14738c7c522d34370f9f05eca03c600231dcfecdd795f169e\
             79fdf46bbf8f00ab7f9468e7fb39369e",
        ),
        // **0.89.0, the release that carries shared environments.** Written
        // while `version.txt` said 0.87.0 and listed against 0.88.0 — the
        // case `UNPUBLISHED`'s note invites, a file landing after a release
        // commit rather than before it. 0.89.0 is the first tag that carries
        // it, and the checksum is of the file as that tag holds it.
        (
            20261220120000,
            "firetower-v0.89.0",
            "77e79bdbbdd339be9a70189716a2d44e0034513cf4a2b9ac239c52032ee48b3b\
             c24d7a0829d5abc8525575e77b673225",
        ),
        // **0.93.0, the release that made a grant name a principal here.**
        // It repoints `grants.subject_id`, `granted_by`, `directories.created_by`
        // and `invitations.invited_by` from a `users.id` to the `principals.id`
        // in the organisation the row belongs to — the rows written before
        // `access::principal_in` existed. Frozen the moment that tag went out.
        (
            20261223120000,
            "firetower-v0.93.0",
            "7d1361dbc41b57e85f8e284dcd764ee48cbd91e0841ccc145a0ae1af970f2ab2\
             70ee956a19020e3f65a30b3ec64913f9",
        ),
        // **0.90.0, which carries `who_did_this`.** Renumbered from
        // 20261220120000 on its merge, because `environments` took that
        // version while the branch was open. Absent from firetower-v0.89.0
        // and present in firetower-v0.90.0, so 0.90.0 is the tag that ships
        // it rather than the one that happened to be current.
        (
            20261220130000,
            "firetower-v0.90.0",
            "c1fdba3097c27667deafb4ed67e9719c7c65521c58566dbd89ab817e2ccd87bb\
             c0ea66aa774bac365b749b4a34d5a41c",
        ),
        // **0.97.6, which gave `connector_tools` an organisation.** The
        // cached tool list a connector advertises gained `org_id`, a
        // foreign key and the `org_isolation` policy, so that the read
        // behind `GET /api/v1/connectors/{id}/tools` answers only for a
        // bundle the caller may see. Written against 0.97.5 and carried
        // out by the next release, which is the ordinary case this list's
        // note describes rather than anything unusual about the file.
        (
            20261229120000,
            "firetower-v0.97.6",
            "0f61cef1af89b97c0f0ce4903bd4fa6580a3a79f92f3c4ccb93b18df71ec47a7\
             5b63a465ef2f339af3879bacbef84933",
        ),
        // The artifact path, filed per organisation rather than once across
        // all of them. Written against 0.98.0 and carried out by 0.98.1 — the
        // ordinary case this list's note describes.
        (
            20261230120000,
            "firetower-v0.98.1",
            "419aa29158b0a6ba6b0d39c3747998cd32e01010d55c56473968fbd144c9b157\
             b0a538f86aba06d1b0ce71e11e4c1cc8",
        ),
    ];

    /// The programme's migrations that have **not** shipped, and so are still
    /// editable — **each with the version that was current when it was
    /// written.**
    ///
    /// Explicit, rather than "whatever is not in `PUBLISHED`". Two lists that
    /// have to add up to [`THE_PROGRAMME`] means a new migration cannot join
    /// the set without somebody deciding which of the two it is on.
    ///
    /// **This replaces `PUBLISHED.len() == THE_PROGRAMME.len() - 3`, which was
    /// wrong within a day of being written.** The three it meant were the M1
    /// files; `20261207120000_connectors_org.sql` then landed from another
    /// ticket, also unshipped, and the arithmetic read that as the programme
    /// having lost a pin. A count cannot say *which* files it expects to be
    /// unpinned, so it cannot tell "nobody pinned the new release" from
    /// "somebody added a migration".
    ///
    /// ── and the version beside each one is what makes this self-correcting
    ///
    /// **A hand-maintained list of what has shipped drifts, and it drifted.**
    /// M3b found twenty files here that were in five tags. Nobody was
    /// careless: a migration goes on this list the day it is merged, because
    /// that is true then, and it is moved across when a release carries it —
    /// by somebody who remembers. Five releases went out and nobody did.
    ///
    /// So the entry records the version it was written against, and the
    /// assertion below is that **`version.txt` has not moved past it**.
    /// `release-please` bumps `version.txt` in the release pull request, and
    /// the tag is cut from that commit — so the moment this list goes stale
    /// is the moment that pull request's CI turns red, naming the files and
    /// what to do with them. The person merging a release is the person who
    /// pins it, which is the only arrangement where the two cannot drift
    /// apart.
    ///
    /// **Why not derive it from the tags, which is the honest source.**
    /// Because the test cannot see them. `actions/checkout` defaults to a
    /// depth-one clone with no tags, and `backend-ci.yml` — the job that runs
    /// this — takes that default. A test shelling out to `git tag` there
    /// finds nothing, and has two options: fail every pull request, or treat
    /// "no tags" as "nothing published" and pass. The second is this exact
    /// defect rebuilt with more machinery, and it is the shape this programme
    /// keeps producing. A CI step with `fetch-depth: 0` *could* check the
    /// list against the real tags and would be strictly better than this;
    /// `contract.yml` already checks out that way, so there is somewhere to
    /// put it. It is written up in M3b's pull request as the follow-up rather
    /// than done here, because a check that runs in one job on one platform
    /// is its own trap and deserves its own ticket.
    // The paywall's cache column, written against 0.82.0 and not yet
    // carried by a release. It moves to `PUBLISHED` with its checksum and
    // the tag that ships it — by whoever merges that release, which is the
    // arrangement the note above argues for.
    //
    // **Empty is the ordinary state between releases, not a list that was
    // lost.** Everything in the programme has shipped and is pinned above.
    // A migration merged from here on goes in here with the `version.txt`
    // it was written against, and moves across when a release carries it.
    //
    // The two comments that used to sit here described
    // `20261223120000` and `20261229120000`, both of which are now in
    // `PUBLISHED` — a note for an entry that has moved reads as an entry,
    // which is the way this list rots.
    const UNPUBLISHED: &[(i64, &str)] = &[
        // Empty is the ordinary state between releases.
    ];

    // **The ratchet.** `version.txt` is what `release-please` bumps, and it
    // is the released version — `0.76.0` beside the tag `firetower-v0.76.0`.
    // An entry above claiming an older one is a file that has since shipped
    // and is no longer editable, whatever this list says.
    let released = include_str!("../../../version.txt").trim();
    let stale: Vec<String> = UNPUBLISHED
        .iter()
        .filter(|(_, written_against)| *written_against != released)
        .map(|(v, written_against)| format!("{v} (written against {written_against})"))
        .collect();
    assert!(
        stale.is_empty(),
        "version.txt says {released} and these migrations are still listed as \
         unpublished against an older version:\n{stale:#?}\n\n\
         A release has gone out since they were written, so they are frozen \
         now — an installation has applied them and records their checksum. \
         Move each to PUBLISHED with `shasum -a 384 \
         migrations/server/<file>` and the tag that carries it, before \
         anything edits them. If one genuinely has not shipped, it is because \
         it landed after the release commit: update the version beside it and \
         say so."
    );

    let mut accounted: Vec<i64> = PUBLISHED
        .iter()
        .map(|(v, _, _)| *v)
        .chain(UNPUBLISHED.iter().map(|(v, _)| *v))
        .collect();
    accounted.sort_unstable();
    let before = accounted.len();
    accounted.dedup();
    assert_eq!(
        before,
        accounted.len(),
        "a version is on both lists — a migration is either frozen or it is not"
    );
    assert_eq!(
        accounted,
        THE_PROGRAMME.to_vec(),
        "every migration in the programme is either pinned to the release that \
         published it or listed as not yet shipped, and these do not add up. A \
         new migration goes on one of the two lists; a new release moves its \
         versions from UNPUBLISHED to PUBLISHED with \
         `shasum -a 384 migrations/server/<file>` beside each one, before \
         anything is allowed to edit them."
    );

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

// ── M1: a person can belong to several organisations ────────────────────
//
// `20261208120000_memberships.sql` and the two files after it. The expand
// half of an expand/contract change, so there is nothing new to observe from
// outside — which is exactly why these tests have to be sharper than usual.
// The whole claim is about a table nothing reads yet, and the way a claim
// like that goes wrong is a test that counts rows it planted itself.
//
// So every assertion below is checked against `users`, which was written
// *before* the migration existed, rather than against anything this file put
// into `memberships`.

/// Somebody in an organisation who is **not** an administrator.
///
/// `role` is given explicitly and is deliberately not `users.role`'s default
/// of `'admin'`: a backfill that wrote the column default, or a literal, or
/// the first value it found, would pass a test where everybody is an
/// administrator and fail here.
async fn also_here(pool: &sqlx::PgPool, org: &str, slug: &str, role: &str) {
    let id = format!("{org}_{slug}");
    sqlx::query(
        "INSERT INTO principals (id, org_id, kind, slug, name) \
         VALUES ($1, $2, 'user', $3, $3)",
    )
    .bind(&id)
    .bind(org)
    .bind(slug)
    .execute(pool)
    .await
    .unwrap_or_else(|e| panic!("a principal for {slug} in {org}: {e}"));
    sqlx::query(
        "INSERT INTO users (id, org_id, username, password_hash, role) \
         VALUES ($1, $2, $3, 'x', $4)",
    )
    .bind(&id)
    .bind(org)
    .bind(slug)
    .bind(role)
    .execute(pool)
    .await
    .unwrap_or_else(|e| panic!("a user for {slug} in {org}: {e}"));
}

/// Two organisations' worth of people, with two roles between them.
///
/// Two organisations because a backfill that reached for
/// `(SELECT org_id FROM installation)`, or for the first organisation it
/// found, or for a constant, would be indistinguishable from a correct one
/// against a single-organisation seed — the lesson
/// [`release_2_gives_each_organisation_its_own_rows`] records.
async fn two_organisations_of_people(pool: &sqlx::PgPool) {
    an_installation_in_use(pool, "org_one", "kevin").await;
    an_installation_in_use(pool, "org_two", "ana").await;
    an_installation_of(pool, "org_one").await;
    also_here(pool, "org_one", "deputy", "member").await;
    also_here(pool, "org_two", "sidekick", "member").await;
}

/// **Every person already here ends up with exactly one membership, naming
/// the organisation and the role their own row carries.**
///
/// The four facts this has to separate, because a wrong backfill satisfies
/// some of them:
///
/// 1. *one* row each — not none, and not two;
/// 2. the **organisation** is theirs, not the installation's;
/// 3. the **role** is theirs, not the column's default;
/// 4. and the `users` row is **unchanged**, which is what makes this expand
///    rather than a migration.
///
/// **Stops at M1, and M3b is why.** Every assertion below compares
/// `memberships` against `users.org_id` and `users.role`, which is the only
/// way to show the backfill read the right thing rather than a constant —
/// and `20261213120200_users_carry_no_organisation.sql` drops both columns.
/// So this runs M1's prefix, where the comparison is possible and the claim
/// is the one M1 made. [`the_memberships_m1_wrote_survive_the_columns_they_
/// came_from`] is the other half: the same rows, after the whole upgrade,
/// which is what M3b has to leave behind.
#[tokio::test]
async fn every_existing_user_gets_the_membership_they_already_had() {
    let pool = before_the_programme().await;
    two_organisations_of_people(&pool).await;

    // What the installation held before the table existed, read from the
    // table that is the truth. Everything below is compared against this.
    let people: Vec<(String, String, String)> =
        sqlx::query_as("SELECT id, org_id, role FROM users ORDER BY id")
            .fetch_all(&pool)
            .await
            .expect("the people this installation has");
    assert_eq!(people.len(), 4, "the seed plants four people");
    assert!(
        people.iter().any(|(_, _, role)| role == "member"),
        "and not all of them are administrators, or claim 3 would be vacuous"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM information_schema.tables
                       WHERE table_schema = current_schema() AND table_name = 'memberships'"
        )
        .await,
        0,
        "there is no memberships table yet — that is what makes this an \
         installation from before M1"
    );

    and_then_m1(&pool).await;

    // 1. One row each, counted both ways round. The first catches a backfill
    //    that missed somebody; the second catches one that wrote twice.
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM users u
              WHERE NOT EXISTS (SELECT 1 FROM memberships m WHERE m.user_id = u.id)",
        )
        .await,
        0,
        "somebody who was already here has no membership"
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM memberships").await,
        people.len() as i64,
        "one membership per person, and no more"
    );

    // 2 and 3. Theirs, not a default and not the installation's. Asked as one
    //    query against `users` so that a column written from the wrong source
    //    cannot hide behind a column written from the right one.
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM users u
               JOIN memberships m ON m.user_id = u.id
              WHERE m.org_id IS DISTINCT FROM u.org_id
                 OR m.role   IS DISTINCT FROM u.role",
        )
        .await,
        0,
        "a membership disagrees with the user row it was built from"
    );

    // And again against the literals, because the query above would also be
    // satisfied if both tables were wrong in the same direction.
    for (id, org, role) in &people {
        let found: Vec<(String, String)> = sqlx::query_as(
            "SELECT org_id, role FROM memberships WHERE user_id = $1 ORDER BY org_id",
        )
        .bind(id)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            found,
            vec![(org.clone(), role.clone())],
            "{id} was {role} of {org} before the upgrade"
        );
    }
    assert_eq!(
        count(&pool, "SELECT count(DISTINCT org_id) FROM memberships").await,
        2,
        "both organisations are represented — a backfill that filed everybody \
         under the installation's own organisation would give one"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM memberships WHERE role = 'member'"
        )
        .await,
        2,
        "and the two ordinary members are recorded as members, not as \
         administrators by default"
    );

    // 4. `users` is untouched. This is the ticket's actual acceptance
    //    criterion expressed as data: `org_id` and `role` still say what they
    //    said, so the 55 call sites that derive an organisation from
    //    `users.org_id` are reading exactly what they read before.
    let after: Vec<(String, String, String)> =
        sqlx::query_as("SELECT id, org_id, role FROM users ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        after, people,
        "users.org_id and users.role have to be exactly what they were — M3 \
         removes them, not M1"
    );
}

/// **A second organisation for the same person is a second row, not a
/// conflict** — and a second *membership of the same organisation* still is
/// one.
///
/// Both halves matter. The first is the product decision: if two
/// organisations invite the same person, that person has two organisations.
/// The second is what stops the key being so wide it claims nothing — a
/// primary key of `(user_id, org_id)` has to refuse the duplicate pair, or
/// "one membership per person per organisation" is not being enforced by
/// anything.
#[tokio::test]
async fn a_second_organisation_is_a_second_row_and_not_a_conflict() {
    let pool = before_the_programme().await;
    two_organisations_of_people(&pool).await;
    and_then_the_upgrade(&pool).await;

    // Kevin belongs to org_one, which is where his account was made.
    let kevin = "org_one_p";
    assert_eq!(
        count(
            &pool,
            &format!("SELECT count(*) FROM memberships WHERE user_id = '{kevin}'")
        )
        .await,
        1,
    );

    // Now the other organisation invites him. One person, two organisations,
    // one password — which is the thing today's schema cannot express.
    sqlx::query("INSERT INTO memberships (user_id, org_id, role) VALUES ($1, 'org_two', 'member')")
        .bind(kevin)
        .execute(&pool)
        .await
        .expect(
            "a person belonging to a second organisation is the whole point of this \
             table. If this is a conflict, the key is wrong",
        );

    let his: Vec<(String, String)> =
        sqlx::query_as("SELECT org_id, role FROM memberships WHERE user_id = $1 ORDER BY org_id")
            .bind(kevin)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        his,
        vec![
            ("org_one".to_string(), "admin".to_string()),
            ("org_two".to_string(), "member".to_string()),
        ],
        "two rows, and the first one is untouched — including its role, which \
         is the reason role is on the membership: he runs one organisation and \
         is an ordinary member of the other"
    );

    // And his **home** organisation did not move. `users.org_id` was where
    // this was asked until M3b dropped it; the question it was asking —
    // which organisation is this person's, where nothing names one — is
    // `org::at_home`, the oldest of their memberships. Being invited into a
    // second organisation must not change it, or somebody signing in would
    // land somewhere they did not expect on the day a colleague added them
    // to something.
    //
    // Ordered exactly as `org::at_home` orders, so this is that function's
    // answer and not a second opinion about it.
    let home: String = sqlx::query_scalar(
        "SELECT org_id FROM memberships WHERE user_id = $1
          ORDER BY created_at, org_id LIMIT 1",
    )
    .bind(kevin)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(home, "org_one");

    // The same pair twice is still refused.
    let refused = sqlx::query(
        "INSERT INTO memberships (user_id, org_id, role) VALUES ($1, 'org_two', 'admin')",
    )
    .bind(kevin)
    .execute(&pool)
    .await
    .expect_err("one membership per person per organisation, or the key claims nothing");
    assert!(
        refused.to_string().contains("memberships_pkey"),
        "refused by the wrong thing: {refused}"
    );
}

/// **The trigger closes the window; the backfill drains what is inside it.**
///
/// This is the test that tells the two mechanisms apart, and without it the
/// rest of this section could pass with either one of them missing. The
/// ordering claim is the one `20261205130300_high_volume_org_backfill_catch_up.sql`
/// makes about the high-volume tables: under READ COMMITTED there is no pass
/// that catches up with a table something else is still writing to, so what
/// makes the work finite is a thing that stops new gaps appearing — and it
/// has to be recorded *before* the pass that empties the old ones.
///
/// Stepped through the migrator rather than raced against a thread, so the
/// write lands at exactly the point the trigger exists and the backfill has
/// not run.
#[tokio::test]
async fn the_trigger_closes_the_window_and_the_backfill_drains_it() {
    let pool = before_the_programme().await;
    two_organisations_of_people(&pool).await;

    // Just the table. Nobody is covered, and that is the state the next two
    // files are each responsible for a different half of.
    some_of_the_set(|v| v <= 20261208120000)
        .run(&pool)
        .await
        .expect("everything up to the memberships table");
    assert_eq!(
        count(&pool, "SELECT count(*) FROM memberships").await,
        0,
        "the table is there and empty"
    );

    // And the trigger. **Still empty**, which is the point: a trigger fires
    // on writes and the people already here are not writes. So anything found
    // in this table after the next step can only have come from the backfill,
    // and the backfill cannot be passing because the trigger covered for it.
    some_of_the_set(|v| v <= 20261208120100)
        .run(&pool)
        .await
        .expect("and the trigger");
    assert_eq!(
        count(&pool, "SELECT count(*) FROM memberships").await,
        0,
        "the trigger does not and cannot cover the people already here — if \
         this is not zero, the backfill test below proves nothing"
    );

    // Now somebody is created, the way the product creates people throughout
    // an unattended upgrade. This is the window the ordering exists to close:
    // the backfill has not run, so nothing else will ever come back for them.
    also_here(&pool, "org_one", "arrived_midway", "member").await;
    let covered: Vec<(String, String, String)> =
        sqlx::query_as("SELECT user_id, org_id, role FROM memberships ORDER BY user_id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        covered,
        vec![(
            "org_one_arrived_midway".to_string(),
            "org_one".to_string(),
            "member".to_string()
        )],
        "the person who arrived mid-upgrade has their membership already, and \
         nobody else does"
    );

    // And the backfill drains the set that is now closed. M1's prefix, not
    // the whole upgrade: the comparison below is against `users.org_id` and
    // `users.role`, which M3b drops, and the claim this test makes is about
    // the two mechanisms M1 shipped.
    and_then_m1(&pool).await;
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM users u
              WHERE NOT EXISTS (SELECT 1 FROM memberships m
                                 WHERE m.user_id = u.id AND m.org_id = u.org_id
                                   AND m.role = u.role)",
        )
        .await,
        0,
        "everybody, however they got here"
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM memberships").await,
        count(&pool, "SELECT count(*) FROM users").await,
        "and the overlap wrote nobody twice — `on conflict do nothing` is what \
         makes the two mechanisms safe to overlap"
    );
}

/// **The table stays true after the upgrade, which is what makes it a shape
/// rather than a snapshot.**
///
/// Between this release and M3, `users.org_id` and `users.role` are still the
/// truth and still being written — `UPDATE users SET role = $1` is a shipped
/// endpoint. A membership table that went stale the first time somebody was
/// promoted would hand M3 a wrong answer about who may administer what, and
/// it would not look like a defect in M3's diff.
///
/// Each of these is a write the product actually does, through SQL rather
/// than through `Accounts`, because the point is that no call site has to
/// remember.
///
/// **This whole test is about a mechanism M3b removes, so it runs M1's
/// prefix.** The trigger exists to keep two copies of one fact in step for
/// the length of the expand phase; `20261213120000_the_mirror_comes_down.sql`
/// takes it away because there is only one copy left. Asserting it against
/// the finished upgrade would be asserting that a deleted trigger still
/// fires, which is not a weaker version of this claim but the opposite of
/// it — and the claim is still worth holding, because an installation taking
/// this release applies M1 before it applies M3b and everything here has to
/// have been true on the way through.
///
/// [`the_product_writes_the_membership_the_trigger_used_to`] is what replaces
/// it on the far side: the same fact kept true, by `Accounts` rather than by
/// the database.
#[tokio::test]
async fn a_membership_keeps_up_with_the_user_row_it_mirrors() {
    let pool = before_the_programme().await;
    two_organisations_of_people(&pool).await;
    and_then_m1(&pool).await;

    // Somebody created after the upgrade.
    also_here(&pool, "org_two", "newcomer", "member").await;
    let theirs: Vec<(String, String)> =
        sqlx::query_as("SELECT org_id, role FROM memberships WHERE user_id = 'org_two_newcomer'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        theirs,
        vec![("org_two".to_string(), "member".to_string())],
        "a person created after the upgrade has a membership. Without one, M3's \
         membership check refuses everybody who joined after this release"
    );

    // Promoted. `accounts::set_role` is this statement.
    sqlx::query("UPDATE users SET role = 'admin' WHERE id = 'org_two_newcomer'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM memberships
              WHERE user_id = 'org_two_newcomer' AND role = 'admin'",
        )
        .await,
        1,
        "a promotion reaches the membership. This is the assertion that makes \
         the difference between a mirror and a one-off backfill"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM memberships WHERE user_id = 'org_two_newcomer'"
        )
        .await,
        1,
        "and it updated the row rather than adding a second one"
    );

    // A write to a column the mirror does not care about changes nothing.
    // `update of org_id, role` is deliberately narrow, so this is what
    // "narrow" has to mean.
    sqlx::query("UPDATE users SET email = 'newcomer@example.com' WHERE id = 'org_two_newcomer'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM users u JOIN memberships m ON m.user_id = u.id
              WHERE m.org_id <> u.org_id OR m.role <> u.role",
        )
        .await,
        0,
    );

    // And somebody removed takes their memberships with them, by the cascade
    // rather than by anything that has to remember. `principals` survives, as
    // it is designed to.
    sqlx::query("DELETE FROM users WHERE id = 'org_two_newcomer'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM memberships WHERE user_id = 'org_two_newcomer'"
        )
        .await,
        0,
        "a membership of somebody who is gone is not a fact about anything"
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM principals WHERE id = 'org_two_newcomer'"
        )
        .await,
        1,
        "their principal stays, which is what `20260929120000` is for"
    );
}

/// The table and its indexes are the shape that was reviewed.
///
/// Asked of the catalogue rather than read off the migration, for the reason
/// `backfill::tests::an_organisation_is_always_reachable_from_a_row` exists:
/// the text of a migration and the live schema have already disagreed once in
/// this programme.
///
/// The row-level-security policy is deliberately *not* asserted here —
/// `isolation::rls::every_org_bearing_table_is_under_a_policy` asks the
/// catalogue for every org-bearing table at once, which is a stronger claim
/// than this file could make about one of them, and it is where a table that
/// gains an `org_id` later gets caught.
#[tokio::test]
async fn memberships_has_the_keys_it_was_designed_with() {
    let pool = before_the_programme().await;
    two_organisations_of_people(&pool).await;
    and_then_the_upgrade(&pool).await;

    let indexes: Vec<String> = sqlx::query_scalar(
        "SELECT indexdef FROM pg_indexes
          WHERE schemaname = current_schema() AND tablename = 'memberships'
          ORDER BY indexname",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let found = indexes.join("\n");
    assert!(
        found.contains("UNIQUE") && found.contains("(user_id, org_id)"),
        "one membership per person per organisation, and the key that leads \
         with the person is what M2 asks `which organisations am I in` of:\n{found}"
    );
    assert!(
        found.contains("(org_id, user_id)"),
        "and the other direction, `who is in this organisation`, which is also \
         what the isolation policy filters on:\n{found}"
    );

    // Both columns are required, and `role` has no default — a membership
    // that does not say what it grants is a row nobody can act on.
    let columns: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT column_name, is_nullable, column_default
           FROM information_schema.columns
          WHERE table_schema = current_schema() AND table_name = 'memberships'
            AND column_name IN ('user_id', 'org_id', 'role')
          ORDER BY column_name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    for (name, nullable, default) in &columns {
        assert_eq!(nullable, "NO", "memberships.{name} has to be required");
        assert!(
            default.is_none(),
            "memberships.{name} has a default ({default:?}). `users.role` defaulted \
             to 'admin' because the first administrator predates there being any \
             other kind of person — and M3b dropped that column rather than \
             carrying the default here; defaulting a permission would be quiet in \
             the wrong direction"
        );
    }
    assert_eq!(columns.len(), 3);

    // Deliberately **no** composite foreign key to `principals`. `users` had
    // one — `users_org_matches_principal`, `(id, org_id) references
    // principals(id, org_id)` — and it was exactly what made identity
    // per-organisation. It went with `users.org_id` in
    // `20261213120200_users_carry_no_organisation.sql`, which is the same
    // argument arriving at the table it was holding back: a membership has to
    // be able to name an organisation the person has no principal in, because
    // that is what being invited to a second organisation is.
    let constraints: Vec<String> = sqlx::query_scalar(
        "SELECT conname::text FROM pg_constraint
          WHERE conrelid = 'memberships'::regclass AND contype = 'f'
          ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        constraints.len(),
        2,
        "one to users, one to organizations: {constraints:?}"
    );
    let references_principals: i64 = count(
        &pool,
        "SELECT count(*) FROM pg_constraint
          WHERE conrelid = 'memberships'::regclass AND contype = 'f'
            AND confrelid = 'principals'::regclass",
    )
    .await;
    assert_eq!(
        references_principals, 0,
        "a foreign key to principals would pin a membership to the one \
         organisation the person's identity lives in, which is the constraint \
         this table exists to get out from under"
    );
}

// ── M3b: the single-organisation columns go ─────────────────────────────
//
// The contract half. `users.org_id` and `users.role` are dropped, the trigger
// that mirrored them into `memberships` comes down, and `directory_access`
// stops reaching an organisation through the column.
//
// **Every test below seeds its rows before the migrations run.** That is not
// a style: a test that created people and sessions on the upgraded schema
// would be testing `create_user` and `open_session`, both of which write a
// membership and an organisation on purpose, and could not fail however this
// release was written. It is the same shape
// `an_upgrade_leaves_every_session_in_the_organisation_it_was_already_in`
// uses and for the same reason.

/// **The acceptance test, in the owner's words: "a user who upgrades does not
/// have any issue or see any major difference. It should just work."**
///
/// Two things could go wrong on an installation taking this release and both
/// are silent:
///
/// 1. **everybody is signed out.** The organisation a request acts in is
///    resolved from `user_sessions.current_org_id` and checked against
///    `memberships`; if this release disturbed either, every browser open at
///    the moment of the upgrade resolves nothing and can read nothing;
/// 2. **everybody's role changes.** `users.role` is gone and `memberships.role`
///    answers instead. A build that lost the lookup, or defaulted it, would
///    hand an administrator a member's interface or — far worse — the other
///    way round.
///
/// **The fixture is one where the two candidate behaviours disagree**, which
/// is the rule this programme wrote after a `/bootstrap` assertion was placed
/// in the one fixture where they coincide. Both sessions belong to people in
/// the *same* organisation and the two have **different roles**: an
/// administrator and an ordinary member. A build that hard-coded `admin`
/// passes for one and fails on the other; a build that hard-coded `member`,
/// or lost the projection and fell back to [`NO_ROLE`](crate::accounts), does
/// the same in the other direction. There is no constant that passes this.
///
/// **Four controls**, because every assertion here is a positive one:
///
/// 1. `users.role` genuinely exists and holds *two different values* before
///    the migrations run, asked of the data rather than assumed. Without it,
///    "they kept their role" is a claim about a column that might have said
///    the same thing for everybody;
/// 2. `user_sessions.current_org_id` does not exist on the schema the
///    sessions are planted into, asked of the catalogue. That is what makes
///    "planted before the upgrade" a fact rather than a claim about the order
///    of two function calls;
/// 3. the sessions are the ones that were planted — the row count is held
///    across the upgrade, so nothing opened one during it;
/// 4. `users.role` and `users.org_id` are **gone** afterwards, asked of the
///    catalogue. Without this the roles read below could be coming off the
///    column this release was supposed to remove, and the test would pass
///    against a build that changed nothing at all.
#[tokio::test]
async fn an_upgrade_leaves_everybody_signed_in_with_the_role_they_had() {
    /// The administrator's browser, left open.
    const ADMIN_TOKEN: &str = "a-token-an-administrator-was-holding";
    /// And an ordinary member's, in the same organisation.
    const MEMBER_TOKEN: &str = "a-token-an-ordinary-member-was-holding";

    let pool = before_the_programme().await;
    two_organisations_of_people(&pool).await;

    // Control 1. Two people here, with two different roles, read off the
    // column that is about to be dropped.
    let before: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, role FROM users WHERE id IN ('org_one_p', 'org_one_deputy') ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .expect("the roles this installation holds");
    assert_eq!(
        before,
        vec![
            ("org_one_deputy".to_string(), "member".to_string()),
            ("org_one_p".to_string(), "admin".to_string()),
        ],
        "the two people this test is about have to hold *different* roles \
         before the upgrade, or a build that answers one constant for \
         everybody passes"
    );

    // Control 2. The column M3a resolves from does not exist yet, so these
    // sessions are unambiguously older than the migration that adds it — and
    // older still than the release that drops `users.org_id`.
    let column: Option<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns
          WHERE table_schema = current_schema()
            AND table_name = 'user_sessions' AND column_name = 'current_org_id'",
    )
    .fetch_optional(&pool)
    .await
    .expect("asking the catalogue");
    assert!(
        column.is_none(),
        "`user_sessions.current_org_id` already exists, so the sessions below \
         are not being planted before the migrations and this test cannot fail"
    );

    // Their two browsers. `an_installation_in_use` plants one per organisation
    // with a token nobody knows; these are rows this test can present.
    sqlx::query("DELETE FROM user_sessions")
        .execute(&pool)
        .await
        .expect("clearing the seed's own sessions");
    for (token, who) in [(ADMIN_TOKEN, "org_one_p"), (MEMBER_TOKEN, "org_one_deputy")] {
        sqlx::query(
            "INSERT INTO user_sessions (token_hash, user_id, expires_at)
             VALUES ($1, $2, now() + interval '30 days')",
        )
        .bind(crate::accounts::fingerprint(token))
        .bind(who)
        .execute(&pool)
        .await
        .unwrap_or_else(|e| panic!("a browser {who} left open: {e}"));
    }

    and_then_the_upgrade(&pool).await;

    // Control 3.
    assert_eq!(
        count(&pool, "SELECT count(*) FROM user_sessions").await,
        2,
        "the sessions open before the upgrade are not the sessions being \
         asked about afterwards"
    );

    // Control 4. The columns are gone, so every role read below came from
    // `memberships` and this test is not passing against a build that did
    // nothing.
    let left: Vec<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns
          WHERE table_schema = current_schema() AND table_name = 'users'
            AND column_name IN ('org_id', 'role')
          ORDER BY column_name",
    )
    .fetch_all(&pool)
    .await
    .expect("asking the catalogue");
    assert!(
        left.is_empty(),
        "users still carries {left:?}, so this release did not do its job and \
         every assertion below could be reading the old column"
    );

    // The product, over the schema that was just upgraded.
    let db = crate::db::Db::adopt(pool.clone());
    let accounts = crate::accounts::Accounts::new(db.pool().clone());
    let gate = crate::auth::Gate {
        paywall: Default::default(),
        policy: crate::auth::Policy::signing_in(),
        accounts: accounts.clone(),
    };

    for (token, who, role) in [
        (ADMIN_TOKEN, "kevin", "admin"),
        (MEMBER_TOKEN, "deputy", "member"),
    ] {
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
        .unwrap_or_else(|| {
            panic!(
                "{who}'s session was open before the upgrade and does not admit \
                 them after it. That is somebody signed out by an upgrade, which \
                 is the largest available violation of \"it should just work\""
            )
        });

        assert_eq!(
            principal.org.as_ref().map(|o| o.as_str()),
            Some("org_one"),
            "{who}'s request resolved no organisation, or the wrong one. A \
             `None` here is somebody signed in who can read nothing"
        );
        let user = principal.user.as_ref().expect("a person behind the token");
        assert_eq!(user.username, who, "and it is still them");
        assert_eq!(
            user.role, role,
            "{who} was {role} before the upgrade and is {} after it. The role \
             moved from users.role to memberships.role in this release and the \
             value has to move with it",
            user.role
        );
    }

    // **Signed in is not the claim; still seeing their work is.** Read
    // through the organisation the *request* resolved, which is the path
    // every handler takes.
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        axum::http::header::AUTHORIZATION,
        format!("Bearer {ADMIN_TOKEN}")
            .parse()
            .expect("a header value"),
    );
    let principal = crate::auth::admit(
        &gate,
        &headers,
        None,
        std::net::IpAddr::from([203, 0, 113, 9]),
    )
    .await
    .expect("the gate answered")
    .expect("the administrator is admitted");
    let acting = crate::api::access::acting_in(&principal)
        .expect("a request with an organisation to act in");
    let theirs = db
        .as_org(acting.clone())
        .sessions("org_one_p")
        .await
        .expect("the agents they had running");
    assert!(
        theirs.iter().any(|s| s.title == "Weighing the log"),
        "the agent this person had running before the upgrade is not in what \
         they can see afterwards: {:?}",
        theirs.iter().map(|s| &s.title).collect::<Vec<_>>()
    );

    // And the member list the request resolves is this organisation's, with
    // both roles on it — the same fact the loop above read one row at a time,
    // asked through the endpoint an administrator actually uses.
    let people = accounts
        .users_of(acting)
        .await
        .expect("who is in this organisation");
    let mut seen: Vec<(String, String)> = people
        .iter()
        .map(|u| (u.username.clone(), u.role.clone()))
        .collect();
    seen.sort();
    assert_eq!(
        seen,
        vec![
            ("deputy".to_string(), "member".to_string()),
            ("kevin".to_string(), "admin".to_string()),
        ],
        "the people screen does not show the roles this installation had \
         before the upgrade"
    );
}

/// **The team that is everybody still reaches everybody, across the upgrade.**
///
/// `directory_access` is how sixty-odd call sites answer "may this person
/// reach this directory", and its third arm — the everyone-team — found its
/// people with `join users u on u.org_id = t.org_id`.
/// `20261213120100_everyone_is_the_memberships.sql` rewrites that arm to join
/// `memberships`, because the column it read is dropped one file later.
///
/// **This is not "the migration applied".** A `create or replace view` that
/// got the join wrong still succeeds, and what it breaks is who can see what
/// — which surfaces months later as a permissions oddity nobody can place.
/// So the assertion is about what the view *answers*, compared against what
/// it answered before, over rows seeded on the pre-programme schema.
///
/// **Three controls:**
///
/// 1. the "before" is non-empty. Two sets that are both empty are equal, and
///    a view returning nothing would pass a bare comparison;
/// 2. the before is read while `users.org_id` still exists, so it is genuinely
///    the old arm's answer and not the new one asked twice;
/// 3. a person who reaches the directory **only** through the everyone-team
///    is in it. Without them the comparison would hold with the third arm
///    deleted entirely, because the other two arms would answer identically.
#[tokio::test]
async fn the_everyone_team_still_reaches_everybody() {
    let pool = before_the_programme().await;
    two_organisations_of_people(&pool).await;

    // A shared directory in each organisation, and the team that is
    // everybody granted on it. Written as statements because `Access` is on
    // the far side of the migrations.
    for sql in [
        "INSERT INTO principals (id, org_id, kind, slug, name) \
         VALUES ($1 || '_everyone', $1, 'team', 'everyone', 'Everyone')",
        "INSERT INTO teams (id, org_id, name, everyone) \
         VALUES ($1 || '_everyone', $1, 'Everyone', true)",
        "INSERT INTO directories (id, org_id, name, slug) \
         VALUES ($1 || '_d', $1, 'Shared', $1 || '_shared')",
        "INSERT INTO grants (directory_id, subject_kind, subject_id, level) \
         VALUES ($1 || '_d', 'team', $1 || '_everyone', 'writer')",
    ] {
        for org in ["org_one", "org_two"] {
            sqlx::query(sql)
                .bind(org)
                .execute(&pool)
                .await
                .unwrap_or_else(|e| panic!("seeding {org}: {sql}\n{e}"));
        }
    }

    /// Everything the view says, as comparable rows.
    async fn reached(pool: &sqlx::PgPool) -> Vec<(String, String, String)> {
        sqlx::query_as(
            "SELECT directory_id, user_id, level FROM directory_access
              ORDER BY directory_id, user_id",
        )
        .fetch_all(pool)
        .await
        .expect("reading directory_access")
    }

    // Control 2: the old arm is what answers this, because the column it
    // reads is still here.
    let has_column: Option<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns
          WHERE table_schema = current_schema()
            AND table_name = 'users' AND column_name = 'org_id'",
    )
    .fetch_optional(&pool)
    .await
    .expect("asking the catalogue");
    assert!(
        has_column.is_some(),
        "`users.org_id` is already gone, so the 'before' below is the new \
         arm's answer and this test is comparing a thing with itself"
    );

    let before = reached(&pool).await;

    // Control 1 and 3. Four people, two organisations, and every one of them
    // reaches their own organisation's directory **only** through the
    // everyone-team — there is no person grant and no team membership in this
    // fixture, so deleting the third arm would empty this entirely.
    assert_eq!(
        before.len(),
        4,
        "each of the four seeded people should reach their own \
         organisation's shared directory through the team that is \
         everybody: {before:#?}"
    );
    assert!(
        before
            .iter()
            .any(|(d, u, _)| d == "org_one_d" && u == "org_one_deputy"),
        "the ordinary member who reaches it only through the everyone-team is \
         not in the 'before', so this test would pass with that arm deleted: \
         {before:#?}"
    );

    and_then_the_upgrade(&pool).await;

    assert_eq!(
        reached(&pool).await,
        before,
        "`directory_access` answers differently after the upgrade. The \
         everyone-team arm now joins `memberships` instead of reading \
         `users.org_id`, and on an installation where every person has \
         exactly one membership naming what that column said, the two are \
         the same set of people"
    );
}

/// **A person in two organisations is reached by both everyone-teams, and
/// only once by each.**
///
/// The behaviour change the rewritten arm introduces, and the duplicate it
/// could have introduced with it, in one test. Under the old arm the
/// everyone-team of whichever organisation their `users.org_id` named reached
/// them and the other did not — so being invited into a second organisation
/// would have left somebody invisible to the one thing that means *everybody
/// here*. Nothing can be in that state today; invitations are the next
/// ticket, and this is the assertion that says the view is ready for them.
///
/// **The duplicate half is the one worth the test.** Swapping a one-row-per-
/// person column for a one-row-per-person-per-organisation table is exactly
/// how a join starts fanning out, and `directory_access` groups by
/// `(directory_id, user_id)` — which would *hide* a duplicate rather than
/// show it. So this counts the arm's own output, before the aggregation,
/// where a fan-out is visible.
#[tokio::test]
async fn a_person_in_two_organisations_is_reached_by_both_and_counted_once() {
    let pool = before_the_programme().await;
    two_organisations_of_people(&pool).await;
    for sql in [
        "INSERT INTO principals (id, org_id, kind, slug, name) \
         VALUES ($1 || '_everyone', $1, 'team', 'everyone', 'Everyone')",
        "INSERT INTO teams (id, org_id, name, everyone) \
         VALUES ($1 || '_everyone', $1, 'Everyone', true)",
        "INSERT INTO directories (id, org_id, name, slug) \
         VALUES ($1 || '_d', $1, 'Shared', $1 || '_shared')",
        "INSERT INTO grants (directory_id, subject_kind, subject_id, level) \
         VALUES ($1 || '_d', 'team', $1 || '_everyone', 'writer')",
    ] {
        for org in ["org_one", "org_two"] {
            sqlx::query(sql).bind(org).execute(&pool).await.unwrap();
        }
    }
    and_then_the_upgrade(&pool).await;

    // Kevin is org_one's. Now org_two has him too — one person, two
    // memberships, which is what this whole programme is for.
    sqlx::query(
        "INSERT INTO memberships (user_id, org_id, role) VALUES ('org_one_p', 'org_two', 'member')",
    )
    .execute(&pool)
    .await
    .expect("a second membership");

    let his: Vec<String> = sqlx::query_scalar(
        "SELECT directory_id FROM directory_access WHERE user_id = 'org_one_p' ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        his,
        vec!["org_one_d".to_string(), "org_two_d".to_string()],
        "somebody in two organisations is reached by the everyone-team of \
         each. Under `users.org_id` only one of them could ever reach him, \
         because the column had room for one answer"
    );

    // And the arm produces one row per pair, not one per membership. Asked
    // **before** the view's `group by`, which would collapse a duplicate and
    // make this pass against a join that fans out.
    let fanned: i64 = count(
        &pool,
        "SELECT count(*) FROM (
             SELECT g.directory_id, mm.user_id
               FROM grants g
               JOIN teams t ON t.id = g.subject_id AND t.everyone
               JOIN memberships mm ON mm.org_id = t.org_id
              WHERE g.subject_kind = 'team'
              GROUP BY 1, 2 HAVING count(*) > 1
         ) duplicated",
    )
    .await;
    assert_eq!(
        fanned, 0,
        "the everyone-team arm returned a (directory, person) pair more than \
         once. `memberships` is `primary key (user_id, org_id)` and the join \
         pins the organisation, so it cannot — unless the join lost that pin"
    );
}

/// **The memberships M1 wrote survive the columns they were built from.**
///
/// The other half of
/// [`every_existing_user_gets_the_membership_they_already_had`], which stops
/// at M1 because its assertions compare against two columns this release
/// drops. This one runs the whole upgrade and asks the question that is left:
/// are the rows still there, saying what they said.
///
/// **The values are captured before the migrations run**, off `users`, and
/// compared to `memberships` afterwards. A test that read `memberships` both
/// times would be comparing the table with itself and could not fail.
#[tokio::test]
async fn the_memberships_m1_wrote_survive_the_columns_they_came_from() {
    let pool = before_the_programme().await;
    two_organisations_of_people(&pool).await;

    // What the installation held, off the columns that are about to go.
    let before: Vec<(String, String, String)> =
        sqlx::query_as("SELECT id, org_id, role FROM users ORDER BY id")
            .fetch_all(&pool)
            .await
            .expect("the people this installation has");
    assert_eq!(before.len(), 4, "the seed plants four people");
    assert!(
        before.iter().any(|(_, _, role)| role == "member")
            && before.iter().any(|(_, _, role)| role == "admin"),
        "both roles have to be represented, or a build that answers one \
         constant passes"
    );
    assert!(
        before
            .iter()
            .map(|(_, org, _)| org)
            .collect::<Vec<_>>()
            .len()
            > 1,
        "and both organisations"
    );

    and_then_the_upgrade(&pool).await;

    let after: Vec<(String, String, String)> =
        sqlx::query_as("SELECT user_id, org_id, role FROM memberships ORDER BY user_id")
            .fetch_all(&pool)
            .await
            .expect("the memberships that are left");
    assert_eq!(
        after, before,
        "every person's organisation and role has to be exactly what their \
         `users` row said before the upgrade. This is the whole of what M3b \
         promises an installation: the column moved, the value did not"
    );
}

/// **The upgrade shuts the code-first door on every account that already
/// exists, and this is the single most important test on this branch.**
///
/// `Way::CodeThenPassword` lets whoever can read a mailbox set a password on
/// an account that has never had one. If an installation upgrades into this
/// release and any existing account reads as *never had a password*, then
/// mailbox access is account takeover for that account — for everybody, in
/// the general case — delivered by the upgrade itself, with nothing on
/// screen to say so.
///
/// So this plants a populated installation **before** the programme, applies
/// the whole set the way an operator's unattended upgrade applies it, and
/// asserts the negative three ways over:
///
/// 1. **no row** is left with the door open, counted rather than sampled;
/// 2. the **product's own question** — `account_without_a_password_at`, which
///    is what the endpoint reads — answers `None` for each of them by
///    address;
/// 3. and the thing that makes it stay true: an administrator **cannot** put
///    one of them back into that state, because the database refuses.
///
/// ## The controls, and why there are three of them
///
/// A test of a negative passes on a build where nothing works, so each claim
/// has something beside it that would have to be true for it to mean
/// anything:
///
/// * the column exists after the upgrade and did not before it, so the rows
///   below are genuinely being read through this release's schema;
/// * there are accounts to be wrong about, with addresses, counted;
/// * and the same question answers `Some` for an account created **after**
///   the upgrade with no password — so `None` above is a fact about those
///   rows rather than a function that answers `None` to everything.
#[tokio::test]
async fn an_upgrade_shuts_the_code_first_door_on_every_account_that_has_a_password() {
    let pool = before_the_programme().await;
    two_organisations_of_people(&pool).await;

    // Control 1. The column is not there yet, so nothing below is reading a
    // value this test planted.
    let column: Option<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns
          WHERE table_schema = current_schema()
            AND table_name = 'users' AND column_name = 'has_had_a_password'",
    )
    .fetch_optional(&pool)
    .await
    .expect("asking the catalogue");
    assert!(
        column.is_none(),
        "`users.has_had_a_password` already exists, so these accounts are not \
         being planted before the migration and this test cannot fail"
    );

    // Give them addresses, which is what makes them reachable by the new way
    // at all. An account with no address could not be sent a code whatever
    // the column said, so a fixture without this would pass for the wrong
    // reason.
    sqlx::query("UPDATE users SET email = id || '@westlabs.com'")
        .execute(&pool)
        .await
        .expect("addresses on every account");

    // Control 2. There are accounts here, and they all have passwords —
    // which every account on every installation that exists does, because
    // `password_hash` has been `not null` since the first migration.
    let before = count(&pool, "SELECT count(*) FROM users").await;
    assert!(
        before >= 4,
        "two organisations of people is {before} accounts, which is not \
         enough to be wrong about"
    );

    and_then_the_upgrade(&pool).await;

    // ── 1. not one row is left with the door open ────────────────────
    let open = count(
        &pool,
        "SELECT count(*) FROM users WHERE NOT has_had_a_password",
    )
    .await;
    assert_eq!(
        open, 0,
        "{open} of {before} accounts came out of the upgrade able to set a \
         password with nothing but an emailed code. Every one of them is \
         mailbox access becoming account takeover"
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM users").await,
        before,
        "and the accounts this is about are the ones that were planted"
    );

    // ── 2. the product's own question, by address, for each of them ──
    let db = crate::db::Db::adopt(pool.clone());
    let accounts = crate::accounts::Accounts::new(db.pool().clone());
    let addresses: Vec<String> = sqlx::query_scalar("SELECT email FROM users ORDER BY id")
        .fetch_all(&pool)
        .await
        .expect("their addresses");
    for address in &addresses {
        assert!(
            accounts
                .account_without_a_password_at(address)
                .await
                .expect("asking the way in")
                .is_none(),
            "{address} can walk the first sign-in after upgrading, and they \
             have had a password all along"
        );
    }

    // ── 3. and an administrator cannot put one back ──────────────────
    let refused = sqlx::query("UPDATE users SET has_had_a_password = FALSE")
        .execute(&pool)
        .await
        .expect_err("the database refuses to reopen the door");
    assert!(
        format!("{refused}").contains("cannot be unset"),
        "the refusal should say what it is protecting: {refused}"
    );

    // Control 3. The question is not one that answers `None` to everything:
    // an account made after the upgrade with no password reads as open, which
    // is the one state the way in is for.
    let org = crate::org::Org::resolved(
        crate::org::of_installation(db.pool())
            .await
            .expect("the installation's organisation")
            .as_str()
            .to_string(),
    );
    accounts
        .create_invited_user(&org, "newcomer@westlabs.com", "member")
        .await
        .expect("somebody invited after the upgrade");
    assert!(
        accounts
            .account_without_a_password_at("newcomer@westlabs.com")
            .await
            .expect("asking")
            .is_some(),
        "the door has to open for somebody, or the three claims above are \
         about a function that always says no"
    );
}

/// **With the trigger gone, the product writes the membership itself.**
///
/// `20261208120100`'s trigger existed so that a membership appeared for every
/// write to `users`, including the raw ones the test suite is full of.
/// `20261213120000_the_mirror_comes_down.sql` removes it, which moves the job
/// to the two statements in `accounts.rs` that make a person. If either
/// forgot, the account would exist and resolve to no organisation — somebody
/// who signs in successfully and can see nothing, which is the failure the
/// trigger's own file says is worse than a refusal.
///
/// **The control is that the trigger is really gone**, asked of the
/// catalogue. Without it this would pass on a build where the trigger was
/// still doing the work and neither statement had been written.
///
/// **It asks what the triggers on `users` *do* rather than how many there
/// are**, and it did not have to until `20261217120000` put one back.
/// `count(*) = 0` was the right control while `users` carried no trigger at
/// all; the one-way stamp on `password_set_at` is a trigger on the same
/// table that cannot write a membership, so a count would now fail for a
/// reason that has nothing to do with this claim. Reading the function
/// bodies keeps the control saying the thing it is for — *no trigger here
/// writes `memberships`* — and keeps it true of the next trigger somebody
/// adds as well.
#[tokio::test]
async fn the_product_writes_the_membership_the_trigger_used_to() {
    // `open_for_test`, not `open_for_test_owned`: the second one calls
    // `create_first_admin` for you, and this test is about what that call
    // writes.
    let db = crate::db::Db::open_for_test()
        .await
        .expect("a test database");
    let accounts = crate::accounts::Accounts::new(db.pool().clone());

    // The control.
    let writing_memberships: Vec<String> = sqlx::query_scalar(
        "SELECT t.tgname FROM pg_trigger t
           JOIN pg_class c ON c.oid = t.tgrelid
           JOIN pg_proc p ON p.oid = t.tgfoid
          WHERE c.relname = 'users' AND c.relnamespace = current_schema()::regnamespace
            AND NOT t.tgisinternal AND p.prosrc ~* 'memberships'",
    )
    .fetch_all(&db.pool().unguarded())
    .await
    .expect("asking the catalogue");
    assert!(
        writing_memberships.is_empty(),
        "`users` still carries a trigger that writes memberships ({writing_memberships:?}), \
         so the memberships below may be the database's work rather than the \
         product's and this proves nothing"
    );

    // First boot. `create_first_admin` writes the organisation, the account
    // and — from this release — the membership.
    let admin = accounts
        .create_first_admin("kevin", "a-password")
        .await
        .expect("the first administrator");
    let org = crate::org::of_installation(db.pool())
        .await
        .expect("the installation's organisation");

    let his: Vec<(String, String)> =
        sqlx::query_as("SELECT org_id, role FROM memberships WHERE user_id = $1")
            .bind(admin.id.as_str())
            .fetch_all(&db.pool().unguarded())
            .await
            .unwrap();
    assert_eq!(
        his,
        vec![(org.as_str().to_string(), "admin".to_string())],
        "the first administrator has no membership, or the wrong one. \
         Without it they sign in and can see nothing"
    );

    // And somebody they add. The role is the one they chose, not a default.
    let (ana, _password) = accounts
        .create_user(
            &org,
            "ana",
            "ana@example.test",
            "member",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("somebody invited");
    let hers: Vec<(String, String)> =
        sqlx::query_as("SELECT org_id, role FROM memberships WHERE user_id = $1")
            .bind(ana.id.as_str())
            .fetch_all(&db.pool().unguarded())
            .await
            .unwrap();
    assert_eq!(
        hers,
        vec![(org.as_str().to_string(), "member".to_string())],
        "a person created after this release has no membership, or was \
         written in as an administrator"
    );

    // And the role that comes back on the row is the membership's, read in
    // the organisation it was asked in.
    assert_eq!(ana.role, "member");
    assert_eq!(admin.role, "admin");
}

/// **`users` left the row-level-security perimeter, and `memberships` holds
/// it.**
///
/// `20261213120200_users_carry_no_organisation.sql` drops `users.org_id`,
/// which takes its `org_isolation` policy with it, and **disables row-level
/// security on the table** — the step that must not be left out, because RLS
/// enabled with no policy denies every row to `firetower_tenant` and nobody
/// could sign in.
///
/// Asked of the catalogue rather than of the migration's text, for the reason
/// `memberships_has_the_keys_it_was_designed_with` is: the two have already
/// disagreed once in this programme.
#[tokio::test]
async fn users_left_the_perimeter_and_memberships_holds_it() {
    let pool = before_the_programme().await;
    two_organisations_of_people(&pool).await;
    and_then_the_upgrade(&pool).await;

    let (rls, policies): (bool, i64) = sqlx::query_as(
        "SELECT c.relrowsecurity,
                (SELECT count(*) FROM pg_policy p WHERE p.polrelid = c.oid)
           FROM pg_class c
          WHERE c.relname = 'users' AND c.relnamespace = current_schema()::regnamespace",
    )
    .fetch_one(&pool)
    .await
    .expect("asking the catalogue about users");
    assert_eq!(
        policies, 0,
        "`users` still carries a policy on a column that is gone"
    );
    assert!(
        !rls,
        "row-level security is still enabled on `users` and there is no \
         policy left on it. That denies every row to `firetower_tenant`, \
         which is every signed-in request — an upgrade that reports success \
         and locks everybody out"
    );

    // And the table that took the question over is inside the perimeter.
    let (rls, policies): (bool, i64) = sqlx::query_as(
        "SELECT c.relrowsecurity,
                (SELECT count(*) FROM pg_policy p WHERE p.polrelid = c.oid)
           FROM pg_class c
          WHERE c.relname = 'memberships' AND c.relnamespace = current_schema()::regnamespace",
    )
    .fetch_one(&pool)
    .await
    .expect("asking the catalogue about memberships");
    assert!(
        rls && policies == 1,
        "`memberships` is what answers 'which organisation is this person \
         in' now that `users` does not, so it has to be the table under \
         policy: row-level security is {rls} with {policies} policy(ies)"
    );

    // The trigger and its function are both gone, in that order, which is
    // what `20261208120100` asked for.
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
              WHERE n.nspname = current_schema() AND p.proname = 'ft_mirror_membership'"
        )
        .await,
        0,
        "`ft_mirror_membership` outlived the trigger that called it"
    );
}

// ── M4: an invitation follows a proven address ──────────────────────────

/// **An upgraded installation behaves identically until somebody invites.**
///
/// The owner's standing acceptance criterion, asked of the one release where
/// it is a live question rather than a formality: M4 puts a statement on the
/// **sign-in path** — `invitations::complete_for`, inside
/// `accounts::prove_email` — and that path runs for everybody on every
/// deployment that asks for a code. A defect there is not a feature that does
/// not work, it is an upgrade that changes what signing in does.
///
/// So the shape is: an installation with history, upgraded, and then the
/// whole of the sign-in path walked over it. Nothing moves. Then one
/// invitation is written through the real component and the *same call* on
/// the *same person* produces a membership.
///
/// **That second half is what makes the first half mean anything.** Every
/// assertion before it would hold on a build where `complete_for` does
/// nothing at all, or is never reached, or where the migration did not apply.
/// The two halves differ by one row in `invitations` and nothing else.
#[tokio::test]
async fn an_upgraded_installation_is_unchanged_until_somebody_invites() {
    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    an_installation_in_use(&pool, "org_two", "ana").await;
    an_installation_of(&pool, "org_one").await;

    // **Control 1.** The table does not exist yet, asked of the catalogue
    // rather than assumed — so what is asserted below is the result of an
    // upgrade and not of a fresh schema that always had it.
    let table: Option<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables
          WHERE table_schema = current_schema() AND table_name = 'invitations'",
    )
    .fetch_optional(&pool)
    .await
    .expect("asking the catalogue");
    assert!(
        table.is_none(),
        "`invitations` already exists, so this installation is not older than \
         the migration that adds it and this test cannot fail"
    );

    // An address and a password from before any of this, on the person the
    // seed planted. The seed writes `'x'` as the hash, which hashes nothing.
    const PASSWORD: &str = "the password they have always used";
    sqlx::query(
        "UPDATE users SET email = 'kevin@westlabs.com', password_hash = $1 WHERE id = 'org_one_p'",
    )
    .bind(crate::accounts::hash_password(PASSWORD).expect("hashing"))
    .execute(&pool)
    .await
    .expect("an address and a password from before the upgrade");

    let sessions_before: Vec<(String, String)> =
        sqlx::query_as("SELECT token_hash, user_id FROM user_sessions ORDER BY 1")
            .fetch_all(&pool)
            .await
            .expect("the browsers that were open");
    assert_eq!(sessions_before.len(), 2, "two browsers, from the seed");

    and_then_the_upgrade(&pool).await;

    // Nothing was invented. An upgrade cannot know who anybody meant to
    // invite, and a row here would be a membership waiting to happen.
    assert_eq!(
        count(&pool, "SELECT count(*) FROM invitations").await,
        0,
        "an upgrade must not write an invitation"
    );

    // Who is in what, read before the sign-in path is walked. This is the
    // list every assertion below is about not changing.
    let memberships = |pool: sqlx::PgPool| async move {
        sqlx::query_as::<_, (String, String, String)>(
            "SELECT user_id, org_id, role FROM memberships ORDER BY 1, 2",
        )
        .fetch_all(&pool)
        .await
        .expect("who is in what")
    };
    let before = memberships(pool.clone()).await;
    assert_eq!(
        before.len(),
        2,
        "the two people the seed planted are each in their own organisation, \
         which is what M1's backfill wrote: {before:?}"
    );

    // Nobody was signed out.
    let sessions_after: Vec<(String, String)> =
        sqlx::query_as("SELECT token_hash, user_id FROM user_sessions ORDER BY 1")
            .fetch_all(&pool)
            .await
            .expect("the browsers that are still open");
    assert_eq!(sessions_before, sessions_after);

    let db = crate::db::Db::adopt(pool.clone());
    let accounts = crate::accounts::Accounts::new(db.pool().clone());

    // **The sign-in path, as the handlers walk it.** `api::auth::login` and
    // `api::auth::answer_challenge` are these calls; what they add is an
    // HTTP envelope and a failure counter.
    let (user, home) = accounts
        .authenticate_person("kevin", PASSWORD)
        .await
        .expect("the lookup ran")
        .expect("the password that worked before the upgrade still works");
    assert_eq!(user.username, "kevin");
    assert_eq!(
        home.as_ref().map(|o| o.as_str()),
        Some("org_one"),
        "and they are at home where they always were"
    );

    // **And the code coming back, which is the statement M4 adds.** On an
    // installation nobody has invited anybody on, it has to change nothing.
    let proof = accounts
        .prove_email(&user.id, "kevin@westlabs.com")
        .await
        .expect("proving an address an upgrade left unproven");
    assert!(
        proof.proven,
        "the address on the row is the one that proved"
    );
    assert!(
        proof.joined.is_empty(),
        "nobody has invited anybody on this installation, so proving an \
         address must join nothing"
    );
    assert_eq!(
        memberships(pool.clone()).await,
        before,
        "and who is in what is byte-for-byte what the upgrade left"
    );

    // ── until somebody invites ─────────────────────────────────────────
    //
    // The control, and the only difference between it and everything above.
    // Ana is invited into the organisation she is not in, by its
    // administrator, through the component the endpoint calls.
    let invitations = crate::invitations::Invitations::new(db.pool().clone());
    let org_one = crate::org::Org::resolved("org_one");
    let ana = ft_core::UserId::from_stored("org_two_p".to_string());
    let account = accounts
        .account_at("ana@westlabs.com")
        .await
        .expect("looking for her account");
    assert!(
        account.is_none(),
        "the seed gives her no address, so the one set below is the only one"
    );
    sqlx::query("UPDATE users SET email = 'ana@westlabs.com' WHERE id = 'org_two_p'")
        .execute(&pool)
        .await
        .expect("an address for her");
    let account = accounts
        .account_at("ana@westlabs.com")
        .await
        .expect("looking for her account")
        .expect("she has one");
    assert!(!account.email_proven);

    invitations
        .invite(
            &org_one,
            "ana@westlabs.com",
            "member",
            crate::invitations::Inviter {
                id: &user.id,
                username: &user.username,
            },
            &account,
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .expect("kevin invites her");

    assert_eq!(
        memberships(pool.clone()).await,
        before,
        "an invitation is not a membership — nothing has changed yet"
    );

    let hers = accounts
        .prove_email(&ana, "ana@westlabs.com")
        .await
        .expect("she answers a code");
    assert_eq!(
        hers.joined.len(),
        1,
        "the same call that changed nothing above has to do something now, \
         or every assertion in the first half is about a build where it \
         never does"
    );
    assert_eq!(hers.joined[0].org.as_str(), "org_one");

    let after = memberships(pool.clone()).await;
    assert_eq!(
        after.len(),
        3,
        "and she is in two organisations now: {after:?}"
    );
    assert!(
        after.contains(&(
            "org_two_p".to_string(),
            "org_one".to_string(),
            "member".to_string()
        )),
        "{after:?}"
    );
    assert!(
        before.iter().all(|row| after.contains(row)),
        "and nobody who was already somewhere lost it: {before:?} -> {after:?}"
    );
}

/// **No migration in this programme drops a dependent object by `cascade`.**
///
/// PostgreSQL refuses to drop a column something depends on, and names what:
/// a policy, a trigger, a view. **That refusal is the good outcome** — it is
/// loud, and an unattended upgrade that stops on it is an installation that
/// has not silently lost anything. `cascade` turns it into a success that
/// takes the dependent object with it, and this release had one of exactly
/// that shape available: `drop column org_id cascade` on `users` would have
/// dropped `directory_access`, the view every directory read in the product
/// selects from, and reported success.
///
/// So each dependency gets a statement of its own, in a file of its own
/// where the lock demands it, and the `drop column` is left able to refuse.
///
/// A ratchet rather than a claim about one file: it is cheap, it reads the
/// migrations on disk, and it is the thing that would have gone wrong.
#[test]
fn nothing_in_this_release_drops_a_dependent_object_by_cascade() {
    let mut offenders = Vec::new();
    for m in sqlx::migrate!("../../migrations/server").iter() {
        // Comments are stripped first: this file and the migrations it
        // checks both *discuss* `cascade`, at length, and a check that
        // matched prose would fire on the paragraph explaining why it must
        // not be used.
        let code: String = m
            .sql
            .lines()
            .map(|l| l.split("--").next().unwrap_or("").to_lowercase())
            .collect::<Vec<_>>()
            .join("\n");
        for statement in code.split(';') {
            let words: Vec<&str> = statement.split_whitespace().collect();
            let drops = words.windows(2).any(|w| w == ["drop", "column"])
                || words.windows(2).any(|w| w == ["drop", "view"])
                || words.windows(2).any(|w| w == ["drop", "table"]);
            if drops && words.contains(&"cascade") {
                offenders.push(format!("{}: {}", m.version, statement.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "a migration drops something with `cascade`, which turns PostgreSQL's \
         refusal — the loud, safe outcome — into a success that silently takes \
         the dependent object with it:\n{offenders:#?}"
    );
}

// ── slice E: an installation that upgrades creates no organisations ───

/// **The standing standard, proven as an upgrade.** An installation that
/// takes this release still holds exactly one organisation, and nothing a
/// caller can send gives it a second.
///
/// **This release adds no migration**, which is itself worth asserting
/// rather than stating: creating an organisation needs no column that is not
/// already there, so the schema after this upgrade is the schema before it.
/// What makes the feature *off* is not the schema but
/// `FIRETOWER_PROVISIONING_TOKEN` being unset, and an upgrade cannot set an
/// environment variable.
///
/// Rows are planted **before the migrations run**, so this is an upgrade and
/// not a fresh install — the two can differ, and the owner's standard is
/// about the one that has data in it.
///
/// **The fixture is one where the two candidate behaviours disagree.** The
/// same request against the same upgraded database, with the credential set,
/// creates an organisation. So "nothing happened" is a claim about the
/// variable rather than about an endpoint that never worked, a route that was
/// never mounted, or a gate that refused everybody.
#[tokio::test]
async fn an_upgraded_installation_creates_no_organisations_until_its_operator_says_so() {
    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    an_installation_of(&pool, "org_one").await;
    assert_eq!(
        count(&pool, "SELECT count(*) FROM organizations").await,
        1,
        "the premise: one organisation, planted before any of this ran"
    );

    and_then_the_upgrade(&pool).await;

    // Still one, and still the one that was planted. The upgrade neither
    // added an organisation nor repointed the installation at a different
    // one.
    assert_eq!(
        count(&pool, "SELECT count(*) FROM organizations").await,
        1,
        "the upgrade added an organisation"
    );
    let named: String = sqlx::query_scalar("SELECT org_id FROM installation")
        .fetch_one(&pool)
        .await
        .expect("the installation row");
    assert_eq!(
        named, "org_one",
        "the upgrade moved which organisation this is"
    );

    // And now ask the product, through the shipped router and the shipped
    // gate, on the schema the upgrade left.
    let db = crate::db::Db::adopt(pool.clone());
    let asked = |provisioning: crate::provisioning::Provisioning, credential: Option<&str>| {
        let db = db.clone();
        let credential = credential.map(str::to_string);
        async move {
            use tower::ServiceExt as _;
            let app = app_over(db, provisioning).await;
            let mut request = axum::http::Request::builder()
                .method("POST")
                .uri("/api/v1/organizations")
                .header("content-type", "application/json");
            if let Some(credential) = &credential {
                request = request.header(crate::provisioning::HEADER, credential.as_str());
            }
            let mut request = request
                .body(axum::body::Body::from(
                    r#"{"name":"Acme","username":"acme-admin","email":"admin@acme.test"}"#,
                ))
                .expect("a request");
            request.extensions_mut().insert(axum::extract::ConnectInfo(
                std::net::SocketAddr::from(([203, 0, 113, 9], 44000)),
            ));
            app.oneshot(request)
                .await
                .expect("the application answered")
                .status()
        }
    };

    // An upgraded installation whose operator has set nothing.
    //
    // **`from_env(None)` rather than `Default::default()`**, and a mutation
    // run is why: `Default` is a fixture convenience and `from_env(None)` is
    // the thing that actually means *the variable is unset*. A mutation that
    // gave `Default` a credential left this passing, because the request sent
    // none either — so it was asserting that a caller with no credential is
    // refused, which is a different and weaker claim.
    //
    // The credential is sent as well, for the same reason: with nothing set,
    // **no** value gets past, including the one another deployment uses.
    // `provisioning::tests::the_default_is_a_deployment_that_set_nothing` is
    // where the default itself is pinned, which is where that mutation now
    // fails.
    const CREDENTIAL: &str = "a-provisioning-credential-long-enough";
    let off =
        || crate::provisioning::Provisioning::from_env(None).expect("no variable is not an error");
    for offered in [None, Some(CREDENTIAL)] {
        assert_eq!(
            asked(off(), offered).await,
            axum::http::StatusCode::FORBIDDEN,
            "an upgraded installation offered to create an organisation for {offered:?}"
        );
    }
    assert_eq!(
        count(&pool, "SELECT count(*) FROM organizations").await,
        1,
        "a refused request wrote an organisation into an upgraded installation"
    );

    // The control: the same database, the same request, with the credential
    // its operator chose.
    assert_eq!(
        asked(
            crate::provisioning::Provisioning::with_token(CREDENTIAL),
            Some(CREDENTIAL)
        )
        .await,
        axum::http::StatusCode::OK,
        "the credential is the only difference between the two, and it has to \
         be enough — otherwise the refusal above says nothing about the \
         variable"
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM organizations").await,
        2,
        "an organisation created on an installation with history"
    );

    // And the installation is *still* the one it was. The second organisation
    // is a tenant on this Firetower, not a new identity for it.
    let after: String = sqlx::query_scalar("SELECT org_id FROM installation")
        .fetch_one(&pool)
        .await
        .expect("the installation row");
    assert_eq!(
        after, "org_one",
        "creating an organisation repointed the installation at it"
    );

    // **And the person who was here before the upgrade is untouched**, which
    // is the half an assertion about counts would miss: a new tenant must not
    // move anybody's membership, their identity or their role.
    //
    // Read through the product rather than off the row, so this is the answer
    // a request would get. `user_by_id` resolves the organisation from
    // `memberships` and reads the identity row beside it — the two statements
    // slice E had to correct — so it is also the assertion that those
    // corrections did not change the single-organisation answer.
    let accounts = crate::accounts::Accounts::new(db.pool().clone());
    let who: String = sqlx::query_scalar("SELECT id FROM users WHERE username = 'kevin'")
        .fetch_one(&pool)
        .await
        .expect("the account planted before the upgrade");
    let who = ft_core::UserId::from_stored(who);
    let theirs = accounts
        .user_by_id(&who)
        .await
        .expect("asking for the account")
        .expect("the account that existed before the upgrade is still readable");
    assert_eq!(theirs.viewed_in.as_str(), "org_one");
    assert_eq!(
        theirs.role, "admin",
        "the role of somebody who was here before the upgrade changed"
    );
    assert_eq!(
        accounts
            .memberships_of(&who)
            .await
            .expect("which organisations they are in")
            .into_iter()
            .map(|m| m.id.as_str().to_string())
            .collect::<Vec<_>>(),
        vec!["org_one".to_string()],
        "creating an organisation put somebody who was already here into it"
    );
}

// ── M5: a principal becomes a membership, in the schema only ────────────

/// **The expand half, proven as an upgrade: the shape arrives and nothing
/// moves.**
///
/// `20261215120000_a_principal_is_a_membership.sql` adds
/// `principals.user_id`, backfills it to `principals.id` for every person,
/// and puts a foreign key and a partial unique index behind it. The owner's
/// standing standard — *a user who upgrades does not have any issue or see
/// any major difference* — is the whole of what this asks, and it is a live
/// question rather than a formality because the backfill touches the row
/// every path of every person's is built from.
///
/// So: an installation with history, including the **sharing** — teams, a
/// directory and a grant of each kind — planted before any migration runs,
/// then the whole programme, then every one of the four things that decide
/// what somebody may see, read back.
///
/// **What makes the negatives mean anything** is the pair at the bottom. The
/// schema now permits a principal in a second organisation and refuses a
/// second one in the same organisation, and both are driven — because every
/// assertion above would hold on a build where the migration did nothing at
/// all, and those two would not.
#[tokio::test]
async fn a_principal_becomes_a_membership_and_nothing_moves() {
    let pool = before_the_programme().await;
    an_installation_in_use(&pool, "org_one", "kevin").await;
    and_the_sharing_they_set_up(&pool, "org_one", "kevin").await;
    an_installation_in_use(&pool, "org_two", "ana").await;
    and_the_sharing_they_set_up(&pool, "org_two", "ana").await;
    an_installation_of(&pool, "org_one").await;

    // **A person who left before `retire_principal` was how that happened:**
    // a `kind = 'user'` principal with no `users` row behind it. No release in
    // this programme can produce one, which is exactly why it is planted here
    // rather than assumed away — it is the only thing the migration's foreign
    // key can refuse on, and an upgrade that stops has nobody at the keyboard
    // to read the hint.
    //
    // It is what makes the `exists` in the backfill load-bearing: without it
    // this row is given `user_id = 'org_one_departed'`, the constraint
    // validates against a `users` table that has no such id, and the whole
    // upgrade refuses.
    sqlx::query(
        "INSERT INTO principals (id, org_id, kind, slug, name)
         VALUES ('org_one_departed', 'org_one', 'user', 'jo', 'Jo')",
    )
    .execute(&pool)
    .await
    .expect("somebody who left a long time ago");

    // **Control 1.** The column does not exist yet, asked of the catalogue
    // rather than assumed, so what is asserted below is the result of an
    // upgrade and not of a fresh schema that always had it.
    let column: Option<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns
          WHERE table_schema = current_schema()
            AND table_name = 'principals' AND column_name = 'user_id'",
    )
    .fetch_optional(&pool)
    .await
    .expect("asking the catalogue");
    assert!(
        column.is_none(),
        "`principals.user_id` already exists, so this installation is not \
         older than the migration that adds it and this test cannot fail"
    );

    // Everything that decides what somebody may see, read before the
    // upgrade. These are the four properties
    // `invitations::tests::a_membership_without_a_principal_is_an_organisation_you_cannot_use`
    // measures, asked of the installation that already works.
    let principals = |pool: sqlx::PgPool| async move {
        sqlx::query_as::<_, (String, String, String, String)>(
            "SELECT id, org_id, kind, slug FROM principals ORDER BY 1",
        )
        .fetch_all(&pool)
        .await
        .expect("every identity")
    };
    let reach = |pool: sqlx::PgPool| async move {
        sqlx::query_as::<_, (String, String, String)>(
            "SELECT directory_id, user_id, level FROM directory_access ORDER BY 1, 2",
        )
        .fetch_all(&pool)
        .await
        .expect("who can reach which directory")
    };
    let identities_before = principals(pool.clone()).await;
    let reach_before = reach(pool.clone()).await;
    let sessions_before: Vec<(String, String)> =
        sqlx::query_as("SELECT token_hash, user_id FROM user_sessions ORDER BY 1")
            .fetch_all(&pool)
            .await
            .expect("the browsers that were open");

    // **Control 2.** Each of the three is non-empty, so the comparisons
    // below are between two populated sets rather than two empty ones. This
    // is the shape of check this programme has shipped more than ten of, and
    // `directory_access` is the one that would be empty if
    // `and_the_sharing_they_set_up` had not run.
    assert_eq!(
        identities_before.len(),
        7,
        "two people and two teams each from the two seeds, plus the one who \
         left: {identities_before:?}"
    );
    assert!(
        reach_before.len() >= 2,
        "the seed has to grant something, or every assertion about \
         `directory_access` below passes against nothing: {reach_before:?}"
    );
    // **And specifically that the *person* arm has a row**, which is the one
    // whose meaning step 2 changes: it is `join users u on u.id =
    // g.subject_id` today and has to become a `principals` join when
    // `subject_id` can be a principal id that is not a user id.
    //
    // A count is not enough and a mutation run is how that was found rather
    // than by anybody noticing. Deleting the person grant from the fixture
    // left this view with the same number of rows, because the two *team*
    // grants reach the same person — so the check passed against a fixture
    // with nothing in the arm it exists to cover.
    //
    // **The level is what distinguishes them.** The person grant is `admin`
    // and the best team grant is `writer`, so `max(rank)` is 3 with the
    // person arm and 2 without it. Nothing but that arm can produce `admin`
    // here.
    assert!(
        reach_before.iter().any(|(_, _, level)| level == "admin"),
        "no row in `directory_access` is at `admin`, and only the person arm \
         can put one there — the team grants are `writer` and `viewer`. So \
         the arm whose meaning this programme changes is empty and the \
         comparison below would hold without covering it: {reach_before:?}"
    );
    assert_eq!(sessions_before.len(), 2, "two browsers, from the seed");

    and_then_the_upgrade(&pool).await;

    // ── nothing moved ──────────────────────────────────────────────────

    // **Every identity is the one it was**, byte for byte. This is the
    // assertion that the backfill is the identity function rather than
    // something that happens to produce a working installation: a migration
    // that reissued ids, or moved a slug, or retired a row would fail here.
    assert_eq!(
        principals(pool.clone()).await,
        identities_before,
        "the upgrade moved somebody's identity. Every path in the product is \
         `u.<slug>` on one of these rows, so a slug that changed is work \
         filed where nobody can reach it"
    );

    // **And `user_id` is their own id, for every person and no team.**
    let links: Vec<(String, String, Option<String>)> =
        sqlx::query_as("SELECT id, kind, user_id FROM principals ORDER BY 1")
            .fetch_all(&pool)
            .await
            .expect("the new column");
    for (id, kind, user_id) in &links {
        // The person who left has no account to be named, and the backfill
        // had to leave them alone rather than refuse. Checked before the
        // loop's `user` arm, which would otherwise demand a link they
        // cannot have.
        if id == "org_one_departed" {
            assert_eq!(
                user_id.as_deref(),
                None,
                "the backfill gave an account to somebody whose account is \
                 gone. The foreign key validates against `users`, so the \
                 whole upgrade would have refused — and the only reason it \
                 did not is the `exists` in the backfill's `where`"
            );
            continue;
        }
        match kind.as_str() {
            "user" => assert_eq!(
                user_id.as_deref(),
                Some(id.as_str()),
                "{id} is a person and the backfill did not name their account. \
                 Every existing principal has to come out of this release with \
                 `user_id = id`, because that equality is what makes the \
                 release invisible"
            ),
            "team" => assert_eq!(
                user_id.as_deref(),
                None,
                "{id} is a team and has an account on it. `kind = 'user' AND \
                 user_id IS NULL` is how a departed person is spelled, and a \
                 team with a link would make that reading wrong"
            ),
            other => panic!("{id} is a {other}, which is not a kind this schema has"),
        }
    }
    assert_eq!(
        links.iter().filter(|(_, k, _)| k == "user").count(),
        3,
        "the two people the seed planted, and the one who left before it"
    );

    // **Who can reach what is unchanged.** `directory_access` is the view
    // sixty-odd query sites reach through `access::filed_where`, and it is
    // the one reader a `grep` of the crate cannot find.
    assert_eq!(
        reach(pool.clone()).await,
        reach_before,
        "the upgrade changed who can reach which directory"
    );

    // Nobody was signed out.
    let sessions_after: Vec<(String, String)> =
        sqlx::query_as("SELECT token_hash, user_id FROM user_sessions ORDER BY 1")
            .fetch_all(&pool)
            .await
            .expect("the browsers that are still open");
    assert_eq!(sessions_before, sessions_after);

    // **And the product answers the same.** Read through the components a
    // request reaches rather than off the rows, because the rows agreeing is
    // half of it: `users_of` joins `principals` on `p.id = u.id`, which is
    // the join the read move will change, and `personal_root` reads the slug
    // the backfill touched.
    let db = crate::db::Db::adopt(pool.clone());
    let accounts = crate::accounts::Accounts::new(db.pool().clone());
    let access = crate::access::Access::new(db.pool().clone());
    let org_one = crate::org::Org::resolved("org_one");
    let people: Vec<String> = accounts
        .users_of(&org_one)
        .await
        .expect("the people here")
        .into_iter()
        .map(|u| u.username)
        .collect();
    assert_eq!(
        people,
        vec!["kevin".to_string()],
        "the one person this organisation has, still on its list of people"
    );
    assert_eq!(
        access
            .as_org(&org_one)
            .personal_root("org_one_p")
            .await
            .expect("their own root"),
        "kevin",
        "and their personal root is the slug it has always been"
    );

    // ── and what the shape now permits, which is the control ───────────
    //
    // Everything above would hold on a build where the migration did
    // nothing. These two would not, and they are the whole of what this
    // release adds: the schema can hold a person's principal in a second
    // organisation, and it refuses a second one in the same organisation.
    //
    // Straight at the schema, deliberately. No supported path mints either
    // row — that is the read move, a release of its own — so driving this
    // through a component would be asserting against a branch that does not
    // exist yet.
    sqlx::query(
        "INSERT INTO principals (id, org_id, kind, slug, name, user_id)
         VALUES ('org_two_p_in_one', 'org_one', 'user', 'ana', 'Ana', 'org_two_p')",
    )
    .execute(&pool)
    .await
    .expect(
        "the schema has to permit a second principal for one person in a \
         second organisation — that is the whole of what this migration is \
         for, and without it the read move has nothing to read",
    );

    let refused = sqlx::query(
        "INSERT INTO principals (id, org_id, kind, slug, name, user_id)
         VALUES ('org_one_p_again', 'org_one', 'user', 'kevin_2', 'Kevin', 'org_one_p')",
    )
    .execute(&pool)
    .await;
    let Err(e) = refused else {
        panic!(
            "two principals for one person in one organisation were allowed. \
             `access::personal_root` would then have two answers and no \
             reason to prefer either, which is a person with two roots and \
             their work split between them"
        );
    };
    assert!(
        e.to_string().contains("principals_person_per_org"),
        "the second principal was refused by something other than the index \
         that exists to refuse it, so this test is passing for the wrong \
         reason: {e}"
    );
}

/// The shipped application over a database somebody else migrated.
///
/// `crate::build_router` with `auth::require` layered on it, which is what
/// makes the assertions above about the product rather than about a handler
/// called directly — the route is a hole in the gate, and a handler reached
/// without the layer would answer the same on a build where the gate had
/// never heard of it.
async fn app_over(
    db: crate::db::Db,
    provisioning: crate::provisioning::Provisioning,
) -> axum::Router {
    let accounts = crate::accounts::Accounts::new(db.pool().clone());
    let org = crate::org::of_installation(db.pool())
        .await
        .expect("the installation's organisation");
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
        db,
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
    crate::build_router(state, true, policy, accounts)
}
