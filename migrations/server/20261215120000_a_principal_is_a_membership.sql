-- **A principal becomes a person *in an organisation*, in the schema only.**
--
-- `principals.id` **is** `users.id` — `users_are_principals` is `foreign key
-- (id) references principals(id)` — so a person has exactly one principal, in
-- one organisation, and everything that decides what they may see is built
-- from that row. That is why a membership of a second organisation is a row
-- that says somebody belongs and nothing that lets them act, which
-- `invitations::tests::a_membership_without_a_principal_is_an_organisation_you_cannot_use`
-- measures rather than argues, and why `api::invitations::invite` and
-- `accounts::create_organization` both refuse an address that is already
-- filed somewhere.
--
-- This file is the **expand** half of removing that limitation. It adds the
-- shape a second principal needs and nothing reads it. The two refusals stay
-- exactly as they are and their tests stay green; what makes them removable
-- is the read move, which is a release of its own and is sized in the pull
-- request that carries this.
--
-- ## The shape, and why the id does not move
--
-- `principals_by_slug` is already `(org_id, slug)`, so the table could always
-- hold one row per person per organisation. What stopped it is that the *id*
-- carried the person's identity, and twenty-one foreign keys point at it —
-- `grants.subject_id`, `grants.granted_by`, and `created_by` on seventeen
-- tables, read off `pg_constraint` rather than counted by eye.
--
-- So the link moves to a column of its own and **the id stays where it is**:
--
--   * for every principal that exists today, `user_id = id`. The backfill is
--     the identity function, so no row moves, no foreign key is repointed and
--     no `created_by` changes meaning. That is not a convenience — it is the
--     whole of how this release satisfies *a user who upgrades does not see
--     any major difference*, and it is structural rather than argued:
--     `upgrade::a_principal_becomes_a_membership_and_nothing_moves` reads
--     every principal either side of the upgrade and holds the pair equal;
--   * a principal minted for somebody's **second** organisation gets a fresh
--     id and a `user_id` naming the person. Nothing does that yet.
--
-- `principals.id = users.id` therefore comes to mean *the organisation this
-- account was created in* rather than *this person*. **Nothing may depend on
-- that**, and nothing does: it is an artefact of the backfill being the
-- identity, not a fact to read. Dropping `users_are_principals` so that every
-- principal id is minted fresh is the contract half and buys only uniformity;
-- it is deliberately not in this release.
--
-- ## Why the foreign key is `DEFERRABLE`, which is not a style choice
--
-- `users.id references principals(id)` already exists, so `principals.user_id
-- references users(id)` closes a **cycle**: the principal is written first,
-- because the `users` row references it, and a plain foreign key would
-- therefore refuse every `INSERT` into `principals` that named a user who
-- does not exist yet.
--
-- `DEFERRABLE INITIALLY DEFERRED` moves the check to commit, which is where
-- both halves are true. Every path that writes a person — `create_user`,
-- `create_first_admin`, `create_organization` and `create_invited_user` —
-- already writes the principal and the `users` row in **one transaction**, so
-- this costs none of them a line.
--
-- **What it does cost is raw SQL that writes the two as separate
-- statements**, which is every test fixture in the crate that reaches past
-- `Accounts`. Under autocommit each statement is its own transaction and the
-- deferred check fires at the end of it, so a principal naming a user who
-- arrives in the next statement is refused — measured on 17.11 while this
-- file was written, which is how the sentence comes to be here. The seed in
-- `crates/ft-server/src/upgrade.rs` is unaffected: it predates the column and
-- never sets it, and the backfill below runs when both rows already exist.
--
-- ## `ON DELETE SET NULL`, and the one thing `CASCADE` would have destroyed
--
-- **Not `CASCADE`.** A principal deliberately outlives the account it belongs
-- to: `access::retire_principal` stamps `retired_at` and keeps the row so the
-- slug is never reissued, which is what stops an exception written on
-- somebody's resource landing on the next colleague of the same name.
-- `CASCADE` would delete the principal with the user, free the slug, and —
-- because `grants.subject_id` and seventeen `created_by` columns reference it
-- with `NO ACTION` — the delete would fail anyway, somewhere a long way from
-- here.
--
-- `SET NULL` keeps the row, the slug and the retirement, and nulls only the
-- link. So `kind = 'user' AND user_id IS NULL` is a person who has left,
-- which is a state worth being able to name.
--
-- **And it is load-bearing for the view this release does not touch.**
-- `directory_access`'s person arm is `join users u on u.id = g.subject_id`,
-- and `20261213120100_everyone_is_the_memberships.sql` says in as many words
-- why it is a `users` join rather than a `principals` one: *existence, not
-- organisation* — a grant whose subject no longer has an account must not
-- reach anybody. That arm has to become a `principals` join when
-- `subject_id` can be a principal id that is not a user id, and the thing
-- that makes it safe to do so is this referential action: with it, a departed
-- person's `user_id` is null and the grant resolves to nobody; without it,
-- the backfilled value survives the account and the rewritten arm hands a
-- departed colleague's access back. Measured on 17.11 against a fixture
-- holding a grant to a deleted person — the two definitions disagreed by
-- exactly that row — and written down here because the next release is where
-- somebody needs it.
--
-- ## What this locks, which is the question that changed when it was measured
--
-- **`AccessExclusive` on `principals`, held for the whole file.** Not per
-- statement — a migration is sent as one simple Query and PostgreSQL wraps it
-- in an implicit transaction, so the lock the `ADD COLUMN` takes on the first
-- line is held until the last. Read off `pg_locks` mid-file rather than
-- reasoned about:
--
--     relation    | mode                  | granted
--     principals  | AccessExclusiveLock   | t
--     users       | ShareRowExclusiveLock | t
--
-- `AccessExclusive` conflicts with `AccessShare`, so **every read of
-- `principals` waits for the whole file.** That matters more here than it
-- would on most tables: `access::org_of` reads `principals` on every query
-- that enforces access, which is every list in the product. Driven rather
-- than argued — a `SELECT org_id FROM principals WHERE id = $1` issued while
-- this file was open returned `canceling statement due to lock timeout`, and
-- the same statement after it returned the row.
--
-- **So the figure that matters is the whole file, not the slowest
-- statement.** Measured on 17.11 with a concurrent point-reader on
-- `principals` throughout, timed server-side in one session so no client
-- round trip is in the number, against a vacuumed table:
--
--   | principals | the whole file |
--   |------------|----------------|
--   | 10         | 35 ms          |
--   | 100        | 381 ms         |
--   | 1 000      | 1.1 s          |
--   | 10 000     | 1.4 s          |
--   | 1 000 000  | 16.0 s         |
--
-- **Below ten thousand rows most of that is waiting to acquire the lock, not
-- holding it.** The reader takes `AccessShare` for each point read and the
-- `ALTER` has to find a gap, which is why 100 rows and 10 000 rows are within
-- a factor of four of each other and neither is proportional to the row
-- count. That wait is what the retry loop below bounds.
--
-- **At a million rows it is real work.** `EXPLAIN (ANALYZE, BUFFERS)` on the
-- backfill alone: an 18.3 s `Update` node over a 1.1 s hash join, with
-- `shared hit=15769017 dirtied=296273` — fifteen buffer touches per row,
-- because setting a value in a newly-added column writes a new version of
-- every row and the table has no free space to put them in. The join is not
-- the cost; the rewrite is.
--
-- **The realistic figure is the top of that table and the stress figure is
-- the bottom**, and both are here on purpose. `principals` holds one row per
-- person and per team, so an installation with fifty people has fifty-odd
-- rows and this file is over in tens of milliseconds — less than one request.
-- A million principals is a million people in one organisation; it is here so
-- that nobody dismisses the shape, not because anybody is near it.
--
-- **If an installation ever gets near it, batching is the answer and it
-- cannot be done in this file.** `ft_fill_org_in_batches`, from
-- `20261205130000_high_volume_org_release_2.sql`, is this programme's shape
-- for a backfill too large to hold in one transaction: a progress table, a
-- pass per batch, and a catch-up migration behind it. It is deliberately not
-- used here. At 35 ms it would add two migrations and a progress table to
-- save nothing, and the three options when a backfill really is too big —
-- batching, `-- no-transaction` with its one-statement-per-file rule, or
-- accepting the window with the number written down — are a decision somebody
-- should make against a measurement rather than inherit from this file. The
-- threshold is the point at which `principals` stops being one row per person
-- and per team. The table above is what that decision should be made against.
--
-- ## Nothing is serving while this runs, and that is why 16 s is tolerable
--
-- **The 16 s is inside downtime a restart already has.** Without this
-- paragraph the figure above reads as a sixteen-second outage, and the next
-- person to find it would reasonably reach for a batched backfill. It is not
-- one, and the reason is the deployment rather than anything in this file:
--
--   * **a process migrates before it serves.** `Db::open` runs the migrator
--     in `lib.rs`, and `TcpListener::bind` is 250 lines further down. There
--     is no window in which the process holding this lock is answering
--     requests;
--   * **there is only ever one process.** `deploy/firetower.yml` has no
--     `replicas` and no `deploy:` block, and the `firetower` service
--     publishes a fixed host port — so a second instance could not bind even
--     if something asked for one;
--   * **the upgrade is stop-start, not rolling.** The updater runs
--     `docker compose up -d --no-deps firetower`, which recreates the
--     container: the old one is stopped, then the new one starts and
--     migrates. No old process is left taking traffic against a table it
--     cannot read;
--   * **and there is no orchestrator to reintroduce one.** No Kubernetes or
--     Helm manifest exists in this repository, and `install/install.sh`
--     supports Docker Compose only.
--
-- So at a million principals an installation's upgrade takes sixteen seconds
-- longer than it otherwise would, with nobody connected. That is a slower
-- restart, not an outage.
--
-- **If any of those four stops being true, this file's arithmetic changes
-- and so does every other migration's.** A second replica, a rolling deploy,
-- or an old process left bound to the port would mean the surviving instance
-- takes full traffic against a `principals` it cannot read — and because
-- `access::org_of` reads that table on every access-enforcing query, every
-- authenticated request would fail for the length of the hold while the
-- health check reported fine. That is a deployment-wide concern rather than
-- this migration's, and it is the thing to re-check before introducing any
-- of the three.
--
-- ## Why the whole file is one retry loop
--
-- **The hold is bounded by the row count; the *wait* is not.** A waiting
-- `AccessExclusive` request is not passive —
-- `20261213120100_everyone_is_the_memberships.sql` puts it exactly right:
-- every reader arriving behind it queues too, so one long transaction on
-- `principals` plus one patient `alter` is every access-enforcing read on the
-- installation stopped, for as long as the first one runs.
--
-- That was visible in the measurement: against a writer committing in a tight
-- loop rather than the point-reader the table above used, the same file took
-- between 1.3 s and 7.8 s at a thousand rows, and the variance was waiting to
-- acquire rather than doing anything. Without the loop that wait is unbounded
-- — its length is however long somebody else's transaction holds the table.
--
-- So this follows `20261208120000_memberships.sql` rather than inventing a
-- second approach: **one `do` block, every statement inside it, a
-- `lock_timeout` and a retry.** Each attempt waits at most two seconds, and a
-- failed attempt rolls the subtransaction back so the next one starts from a
-- clean slate rather than a half-applied one — which is why none of the
-- statements below needs an `IF NOT EXISTS`.
--
-- `set local` is outside the loop deliberately: inside, it would be rolled
-- back with the subtransaction on every failed attempt and every attempt
-- after the first would wait for ever.
--
-- **The backfill is inside the loop and inside the timeout, which is
-- deliberate rather than incidental.** `lock_timeout` applies to any lock
-- wait, row locks included, so a backfill that cannot get its rows within two
-- seconds gives up and retries instead of holding `AccessExclusive` on
-- `principals` while it waits. Giving up early and starting again is the
-- cheaper failure.
--
-- ## Can it refuse?
--
-- Yes, in one way, and only after thirty attempts over ninety seconds: it
-- cannot get the lock. That is the good outcome — sqlx leaves the version
-- unrecorded and the next start of the control plane tries again.
--
-- What it will not refuse on is **data**. The foreign key is the only
-- statement here that can, on a `kind = 'user'` principal whose id is not a
-- `users` row — a person deleted before `retire_principal` was how that
-- happened. No release in this programme can produce one, but a database old
-- enough might, so the backfill excludes exactly that case with an `exists`
-- rather than leaving the constraint to find it. A refusal there is an
-- unattended upgrade that stops with nobody at the keyboard to read the hint,
-- and `upgrade::a_principal_becomes_a_membership_and_nothing_moves` plants
-- such a row before the migrations run.
do $$
declare
    attempts int := 0;
begin
    -- Outside the loop: see above.
    set local lock_timeout = '2s';
    loop
        begin
            alter table principals add column user_id text;

            comment on column principals.user_id is
              'The account this principal is, when it is a person — null for a team, '
              'and null for a person whose account has been deleted. Equal to `id` for '
              'every principal that existed before 20261215120000, and that equality is '
              'an artefact of the backfill rather than a fact to read: a principal '
              'minted for somebody''s second organisation has an id of its own. One row '
              'per (user_id, org_id), held by `principals_person_per_org`.';

            -- **Only where the account still exists.** `kind = 'user'` keeps a
            -- team's link null; the `exists` keeps the foreign key below from
            -- refusing on a principal whose account went away before
            -- `retire_principal` was the way that happened. On every
            -- installation this programme can produce the `exists` is true for
            -- every row it sees, so this is the identity function — which is
            -- what `upgrade::a_principal_becomes_a_membership_and_nothing_moves`
            -- holds.
            update principals p
               set user_id = p.id
             where p.kind = 'user'
               and exists (select 1 from users u where u.id = p.id);

            -- `DEFERRABLE INITIALLY DEFERRED` because this closes a cycle with
            -- `users_are_principals`, and `ON DELETE SET NULL` because a
            -- principal outlives its account on purpose. The prose above has
            -- both arguments in full.
            alter table principals
              add constraint principals_person_is_a_user
              foreign key (user_id) references users(id)
              on delete set null
              deferrable initially deferred;

            -- **One principal per person per organisation.** This is what
            -- makes a second principal safe rather than merely possible:
            -- without it, minting one twice would give somebody two roots in
            -- one organisation and `access::personal_root` would have two
            -- answers and no reason to prefer either.
            --
            -- Partial, because a team's `user_id` is null. Nulls are distinct
            -- in a unique index so several teams would not collide anyway; the
            -- `where` says the claim rather than relying on that.
            --
            -- `CREATE INDEX CONCURRENTLY` is not available in this repository
            -- — it deadlocks against sqlx's migration advisory lock, and
            -- `migrations/README.md` has the whole of that. It is also not
            -- wanted: the ordinary form rolls back with the subtransaction
            -- above, where a failed concurrent build would leave an invalid
            -- index behind for a guard file to find.
            create unique index principals_person_per_org
                on principals (user_id, org_id)
             where user_id is not null;

            return;
        exception when lock_not_available then
            attempts := attempts + 1;
            exit when attempts >= 30;
            -- Stand back far enough for the queue that built up behind the
            -- last attempt to clear before joining it again.
            perform pg_sleep(1);
        end;
    end loop;

    raise exception using
        errcode = 'lock_not_available',
        message = 'Could not get a lock on principals within 90 seconds. The column '
               || 'that links an identity to its account was not added and nothing '
               || 'was changed.',
        hint = 'Something is holding a long transaction on principals. End it, or '
            || 'restart the control plane to try again.';
end
$$;
