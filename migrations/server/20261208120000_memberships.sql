-- A person can belong to several organisations.
--
-- **The product decision this exists to express.** Today identity *is* an
-- organisation's: `users` carries `org_id text not null` and
-- `unique (org_id, username)`, so two organisations inviting the same person
-- produce two accounts with two passwords. That is not one person in two
-- organisations, it is two people who happen to share a name. Signing in and
-- choosing an organisation are also two different acts — you sign in, and
-- then you are *in* an organisation and can switch — so the organisation
-- cannot be a property of the account you sign in to.
--
-- This is the **expand** half of an expand/contract change and it changes no
-- behaviour. Nothing reads this table yet. `users.org_id` and `users.role`
-- stay exactly where they are and keep working exactly as they do: 55 call
-- sites and 6 migrations derive an organisation from `users.org_id`, and
-- removing it before the session carries one would break organisation
-- resolution everywhere at once. M3 moves resolution onto the session, checks
-- it against this table, and drops the column then.
--
-- So for the length of M1 and M2 there are two copies of one fact. Which one
-- is the truth is written down rather than left to be inferred:
--
--   * **`users.org_id` and `users.role` are the truth** until M3 moves the
--     reads. `users.org_id` is the user's *original* organisation — the one
--     they were created in — and nothing else;
--   * **this table is kept true** by the trigger in
--     `20261208120100_memberships_mirrored.sql`, so it is not a snapshot that
--     goes stale the first time somebody is promoted. A second copy that can
--     silently disagree is worse than no copy at all, because M3 would then
--     move the reads onto a stale answer about who may administer what.
--
-- ── why `role` is on the membership and not left on `users` ──────────────
--
-- Because it is a fact about a person *in an organisation*, not about a
-- person. Somebody can run one organisation and be an ordinary member of
-- another, and with `role` on `users` there is nowhere to put the second
-- answer — the column would have to mean "their role in whichever
-- organisation they were created in", which is not a sentence anybody wants
-- to maintain.
--
-- `users.role` keeps its value and keeps being read, for the same reason
-- `users.org_id` does. It is the same column it was; it is simply no longer
-- the only place the answer lives.
--
-- ── the keys, and the one that is deliberately not here ──────────────────
--
-- `primary key (user_id, org_id)` is the claim "one membership per person
-- per organisation", which is what makes a second organisation a second row
-- rather than a conflict. It also serves the question M2 asks — *which
-- organisations is this person in* — because `user_id` leads it.
--
-- `memberships_by_org` answers the other direction, *who is in this
-- organisation*, and is also what the row-level-security policy below
-- filters on.
--
-- **There is deliberately no composite foreign key to `principals`**, and
-- that is the whole point of the table rather than an omission. `users` has
-- one — `users_org_matches_principal`, `(id, org_id) references
-- principals (id, org_id)`, added in
-- `20260929120000_people_teams_and_paths.sql` — and that constraint is
-- exactly what makes identity per-organisation today: a person's row is
-- pinned to the organisation their principal is in. A membership has to be
-- able to name an organisation the person has no principal in, because that
-- is what being invited to a second organisation *is*.
--
-- It leaves a seam M4 has to close rather than one it can ignore: paths and
-- every access-control key are built from `principals.slug`, which is unique
-- per organisation (`principals_by_slug`), so a person acting in a second
-- organisation will need a principal there. This table does not pretend to
-- have solved that; it refuses to encode the assumption that blocks it.
--
-- `role` has no default, unlike `users.role` which defaults to `'admin'`.
-- That default is there because the first administrator of an installation
-- predates the idea of there being any other kind of person. A membership
-- that does not say what it grants is a row nobody can act on, and defaulting
-- a permission to the highest one is the wrong direction to be quiet in. No
-- `check` on the values either, matching `users.role`, which has none — a
-- narrower constraint here than on the column it mirrors would refuse a value
-- the product can already store.
--
-- **Not to be confused with `team_members`**, which is membership of a team
-- *within* an organisation and has been there since
-- `20260929120000_people_teams_and_paths.sql`. The comments in that file that
-- talk about "sessions and memberships" cascading mean that table, not this
-- one.
--
-- ── what this locks ─────────────────────────────────────────────────────
--
-- `ShareRowExclusiveLock` on `users` and on `organizations`, for the two
-- foreign keys, held to the commit of this file. **Measured rather than read
-- about**: it conflicts with `RowExclusiveLock`, so ordinary *writes* to
-- those two tables wait; it does not conflict with `AccessShareLock`, so
-- **reads are never blocked** — `SELECT`s on `users` taken 1 s and 3 s into
-- this file's retry loop, while it was waiting out a six-second writer,
-- measured 54 ms and 33 ms.
--
-- The file itself is **35 ms at a thousand users and 225 ms at a million**
-- with an ordinary reader and an ordinary writer on `users` throughout. Every
-- statement in it is a catalogue write and the one index is on a table that
-- is empty by construction, so neither figure is really about the row count —
-- the difference between them is contention, not work.
--
-- **The two locks are taken by one statement, and the order matters less than
-- it looks.** `CREATE TABLE` with two foreign keys acquires them in column
-- order, so `users` first: `pg_locks` while this was waiting behind a writer
-- showed `users | ShareRowExclusiveLock | not granted` and **no lock on
-- `organizations` at all**. So the `20261205130210` failure — one table held
-- shut for the length of a wait on another — does not arise in that
-- direction. It would in the mirror image, if something were holding
-- `organizations`: `users` would then be held while waiting. Nothing writes
-- `organizations` after `create_first_admin` has run once, which is why that
-- is a sentence rather than a redesign, and the `lock_timeout` below bounds
-- it either way.
--
-- Nothing here takes `ACCESS EXCLUSIVE` on a table anything else can see.
-- `ALTER TABLE memberships ENABLE ROW LEVEL SECURITY` does take it, on a
-- table created in this same transaction — so no other session can have it
-- open, or even see that it exists.
--
-- **The `lock_timeout` and the retry are the lesson from
-- `20261205130210_events_org_promised.sql`**, which is worth restating
-- because the numbers here are smaller and the shape is identical. A waiting
-- lock request is not passive: anything that conflicts with it queues behind
-- it too. Measured on this file's successor, with one six-second writer on
-- `users`: the DDL waited 6.03 s, and an ordinary `UPDATE` arriving 1.2 s
-- into that wait took **4.78 s**. The duration has nothing to do with the
-- size of the table and no upper bound at all — it is however long somebody
-- else's transaction runs. Keeping each attempt short and standing back
-- between them is what lets that queue drain.
--
-- **The other thing it can wait behind is a vacuum, and that was found by
-- measuring rather than by reading the matrix.** `ShareRowExclusive`
-- conflicts with `ShareUpdateExclusive`, which is the lock a routine
-- autovacuum takes — so this file and `20261208120100` can queue behind one
-- on `users`. It turned up in the lock samples for the million-row arm: a
-- single backend holding `users | ShareUpdateExclusiveLock` for 4.8 s, which
-- `pg_stat_user_tables` then attributed to the two autovacuums the seed's own
-- inserts had triggered.
--
-- It is mostly harmless and the exception is worth naming. PostgreSQL cancels
-- a *routine* autovacuum when a conflicting lock request turns up, so the
-- ordinary case costs the `deadlock_timeout` and no more. An
-- **anti-wraparound** autovacuum is not cancellable and can run for a long
-- time on a large table — the case `20261205130400` sets out — so on an
-- installation whose `users` is both huge and overdue, these two files can
-- exhaust their 30 attempts, raise, and leave the upgrade to be retried by
-- the next start of the control plane. That is the right failure: nothing is
-- applied, the retry is free, and the alternative is holding writes to
-- `users` for however long an anti-wraparound vacuum takes.
--
-- **When it does raise, nothing has been applied, and the next attempt
-- finishes the job — which was executed rather than reasoned about**, because
-- a migration that bounds its wait and cannot be retried is worse than one
-- that waits: Firetower upgrades unattended and nobody is there to run it
-- again by hand. Against a writer holding `users` for two minutes, this file
-- gave up after **89.29 s** with `to_regclass('memberships')` still null —
-- no table, no index, no policy. The blocker then went and the same file
-- applied in **0.07 s**. sqlx leaves a version unrecorded when a migration
-- fails, so that second attempt is what the next start of the control plane
-- does by itself.
--
-- Both statements are inside the retry deliberately. They take the same lock
-- on the same two tables, so only the first can wait; and if a later one
-- fails, the subtransaction takes the earlier ones back with it and the next
-- attempt starts from a clean slate rather than a half-applied one.
--
-- **This is also why the backfill is not in this file.** A `ShareRowExclusive`
-- lock on `users` is held until this transaction commits, so sharing a
-- transaction with a pass over `users` would hold writes to `users` shut for
-- the length of that pass — 19.7 s at a million rows. One concern per file
-- means one lock per transaction, and the lock here is over in milliseconds.
do $$
declare
    attempts int := 0;
begin
    -- Set outside the loop deliberately: a `set local` inside the block below
    -- would be rolled back along with the subtransaction on every failed
    -- attempt, and every attempt after the first would wait for ever.
    set local lock_timeout = '2s';
    loop
        begin
            create table memberships (
                -- The person. `on delete cascade` because a membership of a
                -- person who is gone is not a fact about anything —
                -- `principals` is what survives a removal, and it deliberately
                -- does not cascade.
                user_id    text not null references users(id) on delete cascade,
                org_id     text not null references organizations(id) on delete cascade,
                role       text not null,
                created_at timestamptz not null default now(),
                primary key (user_id, org_id)
            );

            create index memberships_by_org on memberships (org_id, user_id);

            -- The backstop slice D put under every org-bearing table. Written
            -- here rather than left to `20261206120000_row_level_security.sql`,
            -- which found its tables in the catalogue at the moment it ran and
            -- therefore cannot know about this one.
            --
            -- `isolation::rls::every_org_bearing_table_is_under_a_policy` is
            -- the test that would otherwise have caught the omission, and it
            -- is the reason this is three lines rather than a ticket of its
            -- own. The policy text is character-for-character the one that
            -- migration writes, including the `nullif`: a connection that
            -- skipped the preamble must see nothing, and `SET LOCAL` of a
            -- custom setting reverts to the empty string rather than unsetting
            -- it.
            alter table memberships enable row level security;
            create policy org_isolation on memberships
                using (org_id = nullif(current_setting('firetower.org_id', true), ''));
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
        message = 'Could not get a lock on users and organizations within 90 seconds. '
               || 'The memberships table was not created and nothing was changed.',
        hint = 'Something is holding a long transaction on users or organizations. '
            || 'End it, or restart the control plane to try again.';
end
$$;
