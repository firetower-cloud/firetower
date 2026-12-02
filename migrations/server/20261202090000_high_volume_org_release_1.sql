-- `events` and `agent_lines` learn which organisation they belong to.
--
-- **Release 1 of two.** This one adds the column and nothing else that takes
-- a lock: the backfill runs afterwards, in the background, in bounded
-- batches, and may take as long as it likes. Release 2 verifies there are no
-- nulls left and only then applies `SET NOT NULL`.
--
-- The split was chosen deliberately rather than measured into. C0 was meant
-- to size these tables on a long-running installation and could not be
-- answered — the database reachable from here holds no production rows — so
-- the safe branch was taken. If the tables turn out to be small, a batched
-- backfill simply finishes quickly; if they are multi-gigabyte, nothing
-- blocks. The expensive mistake is only available in the other direction.
--
-- **The one mistake that turns two seconds into a ten-minute outage** is
-- adding the column with a non-constant default, which rewrites the whole
-- table under an ACCESS EXCLUSIVE lock on every Postgres version. These are
-- nullable with no default, which is a catalogue-only change: instant,
-- whatever the table weighs.

alter table events      add column org_id text;
alter table agent_lines add column org_id text;

-- Where each row's organisation comes from, and why these joins:
--
--   events       → hosts.org_id            one hop; `hosts` already carries it
--   events       → sessions → users        for local events, which have no host
--   agent_lines  → sessions → users        two hops, because `sessions` does
--                                          not carry `org_id` yet
--
-- That second hop is a consequence of sequencing. Ticket C1 denormalises
-- `org_id` onto `sessions`, and this ticket nominally depends on it; it is
-- being done first because its query surface is a twentieth the size. When
-- C1 lands, these joins can lose a level — they will still be correct as
-- written, just doing more work than they need to.

-- How far the backfill has got, so it can be stopped and resumed.
--
-- A row per table rather than a single cursor: the two are independent, one
-- may be finished while the other is halfway, and a crash between them must
-- not re-do the finished one.
create table org_backfill_progress (
    -- `events` or `agent_lines`. Not a foreign key to anything — it names a
    -- table, and a table is not a row.
    table_name   text primary key,
    -- The last key written, exclusive. Null means "not started".
    --
    -- Text rather than the key's own type because the two tables are keyed
    -- differently — `events` by a bigserial `id`, `agent_lines` by
    -- `(session_id, line_no)` — and one progress table for both is worth more
    -- than a column that fits one of them exactly.
    cursor       text,
    -- Set when a pass finds nothing left to do. Release 2 refuses to apply
    -- `SET NOT NULL` unless both rows say so *and* a count confirms it: a
    -- flag is a claim, and the count is the check.
    completed_at timestamptz,
    rows_done    bigint      not null default 0,
    updated_at   timestamptz not null default now()
);

insert into org_backfill_progress (table_name) values ('events'), ('agent_lines');

-- The indexes the org-filtered reads will want.
--
-- `concurrently` is deliberately *not* used: these are being created on a
-- column that is entirely null right now, so there is nothing to scan and
-- nothing to lock for any length of time. Creating them before the backfill
-- also means the backfill's own `where org_id is null` lookups are served by
-- an index rather than by a sequential scan that gets slower every pass.
--
-- Partial, on `org_id is null`, for exactly that reason — they are small
-- while the backfill runs and disappear to nothing when it finishes.
create index events_unscoped      on events      (id)                   where org_id is null;
create index agent_lines_unscoped on agent_lines (session_id, line_no)  where org_id is null;

-- And the reads the product will actually do once the column is populated.
create index events_by_org      on events      (org_id, id);
create index agent_lines_by_org on agent_lines (org_id, session_id, line_no);

-- `events` keeps `unique (host_id, seq)` untouched. That constraint is what
-- makes worker ingestion idempotent — `ON CONFLICT (host_id, seq) DO NOTHING`
-- is how a reconnecting worker replays a stretch of its log without writing
-- anything twice — and widening it to include the organisation would mean a
-- replayed event whose host moved organisations is written a second time.
