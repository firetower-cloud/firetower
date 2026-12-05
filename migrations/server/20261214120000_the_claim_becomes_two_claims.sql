-- The claim becomes two claims, and exactly one of them applies per row.
--
-- `20261111120000_schedules.sql` opens by saying the trigger "is a cron today
-- and must not be the only kind this can express". This is the other half of
-- that sentence. A GitHub trigger is a schedule whose cause is a merge rather
-- than a clock — the same owner, the same approval, the same `NewSession` in
-- `spec`, the same run history — so it is a second `schedule_triggers.kind`
-- and not a second feature. What it is not is a second *occurrence*, and that
-- is what this file has to deal with.
--
-- ── the claim ──────────────────────────────────────────────────────────
--
-- **A delivery has no fire time.** That is the whole of why this file exists.
-- A cron occurrence is a moment, and `(schedule_id, fire_at)` claims it. A
-- delivery is something a person caused, and the only thing that identifies
-- it is derived from inside the signed body: `pull_request.number` with
-- `merge_commit_sha`, for a merged pull request. GitHub's HMAC covers the
-- request body and nothing else, so the key cannot be taken from
-- `X-GitHub-Delivery` — a genuine delivery replayed under a mutated delivery
-- id made a receiver keyed on that header launch twice, measured against a
-- running stack rather than reasoned about. `text` rather than anything
-- narrower, because the derivation differs per event kind and the column must
-- not have an opinion about which one it is holding.
--
-- **So `fire_at` becomes nullable, and that is the dangerous half.** The index
-- it carried is the one line the file below says has to be right — "the only
-- thing standing between one fire time and two agents". A unique index does
-- not claim the rows where its column is null: PostgreSQL holds every null
-- distinct from every other, so two rows with no `fire_at` never conflict
-- with each other, and the index that was a claim over every row becomes a
-- claim over some of them without a word being written. Two statements make
-- the rest of them claimed:
--
--   * `schedule_runs_occurrence` becomes partial, `where fire_at is not null`,
--     so it claims exactly the rows that have an occurrence to claim, and
--     `schedule_runs_delivery` is the trigger's own claim beside it;
--   * `schedule_runs_one_claim` — `num_nonnulls(fire_at, dedupe_key) = 1` —
--     makes every row land in exactly one of the two indexes.
--
-- **The check constraint is the half that is easy to leave out**, because
-- everything works without it until the first row that sets neither. Such a
-- row is in neither partial index, which means it is unclaimed, which means
-- it can be inserted twice — one merge, two agents, and nothing above the
-- database with any reason to notice. It is the only thing here that makes
-- "exactly one" a property of the schema rather than a habit of the callers.
--
-- **Two partial indexes, not one over `coalesce(fire_at, dedupe_key)`.** The
-- single index is less to read and it is wrong. A fire time and a merge
-- commit sha share no namespace, so one index over both would let a value of
-- one kind collide with a value of the other on a string nobody chose — and
-- the collision presents as a merge that silently started nothing, which is
-- the hardest failure in this feature to see. Two indexes say what is true:
-- there are two kinds of claim, and a row makes one of them.
--
-- **A partial unique index is not inferred by an `on conflict` that does not
-- repeat its predicate.** `ON CONFLICT (schedule_id, fire_at) DO NOTHING` was
-- correct against the total index and raises `there is no unique or exclusion
-- constraint matching the ON CONFLICT specification` against this one — at
-- run time, on the claim, which is the worst place to find out. `db::claim_run`
-- carries `WHERE fire_at IS NOT NULL` in its conflict target for that reason,
-- and the delivery arm carries `WHERE dedupe_key IS NOT NULL`.
--
-- ── what the two-claim shape costs ─────────────────────────────────────
--
-- Every write to `schedule_runs` maintains two indexes rather than one, which
-- is the smaller cost. The real one is that `fire_at` is now a question:
-- every reader has to decide what it means when it is absent, and the two
-- that already existed are both ordered by it — `schedule_runs_history` is
-- `(schedule_id, fire_at desc)` and the run page's cursor is a `fire_at`.
-- Neither has an answer for a delivery, and neither is changed here, because
-- nothing in this release writes a row without a fire time: the receiver is a
-- later ticket. **A row with a null `fire_at` sorts first under `desc` and is
-- invisible to that cursor**, so the ticket that starts writing them owns the
-- history's ordering as part of its own work. Written down here rather than
-- discovered there.
--
-- ── the kind is `github`, not `webhook` ────────────────────────────────
--
-- Three git hosts are in the design and GitHub is the one implemented; GitLab
-- and Gitea slot in as further kinds beside it. The reason this is a kind
-- rather than one `webhook` kind with a host inside its config is concrete:
-- **GitLab verifies a webhook with a shared-secret header rather than an HMAC
-- over the body.** Verification is therefore a per-kind arm — the shape
-- `oauth/mod.rs` already uses — and a single `webhook` kind would have to
-- carry both verification models in one config column, where nothing could
-- say which one a given row meant.
--
-- The config is host-neutral in shape and is validated on write by that
-- kind's own validator, never read as a bag, exactly as the cron config is.
-- It carries the repository identity, the event, and the base branch — and
-- the repository is identified by **the host's numeric id**, with
-- `owner/name` beside it as the display name. A repository can be renamed;
-- GitHub addresses a hook by repository id, so delivery survives the rename
-- and the row updates its name. A config keyed on `owner/name` would make a
-- rename indistinguishable from the repository having been deleted.
--
-- ── three tables rather than four nullable columns ─────────────────────
--
-- The file below says it in its own words: "four nullable columns for a kind
-- this row does not have is how a table stops being readable". That sentence
-- was written about exactly this, so the registration on github.com and the
-- record of what arrived are each a table of their own — and so is the
-- tombstone, for a reason that is not readability at all but survival: it
-- exists precisely to outlive the cascade that takes the other two.
--
-- **`schedule_trigger_hooks` is the registration; the trigger is the row
-- here.** One of each, and either can outlive the other wrongly — which is
-- why the receiver refuses a hook it does not recognise and why the
-- reconciliation sweep exists. **A trigger with no row here is a correct
-- resting state**, not a missing row: the hook is registered when a trigger
-- is first turned *on*, not when it is created, because registering at create
-- would let an agent-proposed trigger write to github.com on the owner's
-- token before any person had approved it.
--
-- **`trigger_deliveries` is not the run history, and that is the point.** A
-- delivery is GitHub's unit of transmission; a run is what Firetower did
-- about one. The two counts are nothing like each other — the screen that
-- draws them shows a couple of hundred deliveries against ten runs — and the
-- reason they cannot be one table is sharper than the arithmetic: **a
-- redelivery has to be recordable.** It carries the same derived key as the
-- delivery that already ran, so writing it as a `schedule_runs` row would
-- collide with the very index above, and a duplicate that cannot be recorded
-- is a duplicate the screen cannot explain. So `schedule_runs.dedupe_key` is
-- *the claim* and `trigger_deliveries` is *the record of what arrived*, and
-- this table deliberately carries no unique claim of its own.
--
-- ── two things that are deliberately not here ──────────────────────────
--
-- **`schedule_runs.source` gains `github`, and gains no constraint.** It is
-- `text not null` and has never had a check on it — deliberately, because it
-- records which kind fired a run and the history has to be able to say so
-- about a kind the build reading it does not have. So the new value is a
-- Rust-side change (`ft_core::schedule::RunSource`) and this comment, and
-- adding the constraint now would be a new rule arriving under cover of a
-- migration that was about something else.
--
-- **There is no `rate_limit` column, and the header of
-- `20261111120000_schedules.sql` predicted one.** It says a webhook "needs a
-- hashed bearer credential, a delivery id to deduplicate on and a rate
-- limit". That prediction predates the decision that cut it: there is no
-- spend cap and no rate limit in this feature, because four things already
-- bound a trigger — the plan selection, provider refusal, the failure streak,
-- and serialisation, where `schedule_runs_live` already answers "is a run of
-- this schedule still going". A reader who finds the old prediction should
-- conclude it was decided against, not that it was forgotten. The delivery id
-- *is* recorded, below — as evidence that a redelivery is a redelivery, which
-- is the one thing it is good for, and not as the key.
--
-- ── the locks, and why this is one file ────────────────────────────────
--
-- `migrations/README.md` asks for one table's worth of work per file so that
-- no transaction holds `ACCESS EXCLUSIVE` on one table while waiting for a
-- lock on another. This file does hold both `schedule_runs` and
-- `schedule_triggers`, and the honest version is that the rule is relaxed
-- here rather than satisfied:
--
--   * the statements are one decision. Splitting them would leave an
--     installation able to stop between `dedupe_key` and the index that makes
--     it mean anything;
--   * both tables are small, and what writes them is bounded. The sweep
--     holds one advisory lock across the deployment, so there is never a
--     second pass behind this one; the rest is a person pressing Create,
--     Run now or Pause, which is one statement at human speed.
--     `schedule_runs` grows by one row per occurrence;
--   * the locks are taken in the order written — `schedule_runs` first, then
--     `schedule_triggers`, then the new tables, which reference them and so
--     must come last.
--
-- Two statements read a row: the index rebuild, and the check constraint's
-- validation, which scans `schedule_runs` to prove every existing row already
-- satisfies it. Every row written before this release has a `fire_at` and no
-- `dedupe_key`, so it does. Both are measured below — 93 ms between them at
-- 200,000 rows, which is why neither is split out or deferred. sqlx wraps
-- each migration in one transaction and nothing here opts out, so there is no
-- instant at which the table is unclaimed.
--
-- ── and the RLS gap is not widened ─────────────────────────────────────
--
-- `20261206120000_row_level_security.sql` enables row-level security on every
-- table carrying an `org_id`, and names the deployment-wide scheduler sweep
-- as why `schedules` is the documented gap. Nothing here adds a path around
-- the perimeter, and nothing here moves a table out of one.
--
-- **`schedule_trigger_hooks` and `trigger_deliveries` carry no `org_id`**,
-- deliberately: they hang off `schedule_triggers`, which hangs off
-- `schedules`, which is where the organisation is, and giving a child its own
-- copy would be a second answer to a question that already has one. They are
-- the same gap, in the same place, at the same width.
--
-- **`orphaned_hooks` carries one, and is therefore inside the perimeter
-- rather than beside it** — it has to, because its whole purpose is to be
-- readable after the schedule it came from is gone, so there is no parent
-- left to inherit from. The catalogue loop in the row-level-security
-- migration has already run, so this file plants the policy itself, which is
-- the rule `20261207120000_connectors_org.sql` set for every migration that
-- adds an `org_id` after it.
--
-- `isolation::inventory` is where all three are written down.

-- ── schedule_runs ──────────────────────────────────────────────────────

alter table schedule_runs alter column fire_at drop not null;

-- The trigger's half of the claim: an idempotency key derived from inside the
-- signed body of the delivery that caused this run, never from a header.
alter table schedule_runs add column dedupe_key text;

-- Exactly one. See the head of this file: without it, a row setting neither
-- is in neither index below, and an unclaimed row can be inserted twice.
alter table schedule_runs
    add constraint schedule_runs_one_claim
    check (num_nonnulls(fire_at, dedupe_key) = 1);

-- **Still not for reading, and still the line that has to be right.** Dropped
-- and rebuilt rather than altered, because a predicate cannot be added to an
-- index in place.
--
-- No `lock_timeout` retry loop of the shape `migrations/README.md` documents,
-- and that is a consequence rather than an omission: the `drop` immediately
-- above takes `ACCESS EXCLUSIVE` on `schedule_runs` and holds it to the end
-- of the migration, so the build below cannot be the statement that waits.
-- What waits is every other reader and writer, for the length of the rebuild.
--
-- **Measured rather than guessed**, as that file asks. Against a migrated
-- schema seeded with 200,000 `schedule_runs` — one row per occurrence, so
-- roughly six years of a schedule firing every fifteen minutes — the rebuild
-- below is **72 ms**, the check constraint's scan is **21 ms**, and the whole
-- file is **173 ms**. Every other statement is single-digit milliseconds and
-- independent of the row count.
drop index schedule_runs_occurrence;

create unique index schedule_runs_occurrence on schedule_runs (schedule_id, fire_at)
    where fire_at is not null;

-- The trigger's claim, and the whole of what stands between one merge and two
-- agents. An `on conflict` that infers it must repeat this predicate.
create unique index schedule_runs_delivery on schedule_runs (schedule_id, dedupe_key)
    where dedupe_key is not null;

-- ── schedule_triggers ──────────────────────────────────────────────────

-- `cron` and `github`. GitLab and Gitea join this list rather than hiding
-- inside a `webhook` kind's config — see the head of this file for why
-- verification makes that a kind rather than a parameter.
alter table schedule_triggers drop constraint schedule_triggers_kind;

alter table schedule_triggers
    add constraint schedule_triggers_kind
    check (kind in ('cron', 'github'));

-- ── the registration on the host ───────────────────────────────────────

-- The **hook**: what Firetower owns on github.com, as distinct from the
-- **trigger**, which is the row in `schedule_triggers`.
create table schedule_trigger_hooks (
    -- Firetower's own id, and the thing a payload URL carries. Not `hook_id`
    -- below: an address GitHub posts to has to be unguessable, and a host's
    -- own small integer is neither unguessable nor ours. Which route reads it
    -- is the receiver's to decide; that it must be this column and not the
    -- host's is not.
    id            text primary key,
    -- One hook per trigger. A re-registration replaces the row rather than
    -- adding a second: two live hooks on one trigger is two deliveries for
    -- one merge, which is the shape this `unique` exists to refuse.
    trigger_id    text not null unique references schedule_triggers(id) on delete cascade,
    -- The host's own id for the registration. What
    -- `GET /repos/{owner}/{repo}/hooks/{id}` is asked with, and what a delete
    -- addresses.
    --
    -- **Not unique, deliberately.** The host allocates it, and two hosts'
    -- numbering is not one namespace — a `unique` here would be a claim about
    -- github.com rather than about Firetower, and would be wrong the day
    -- GitLab becomes a second kind.
    hook_id       bigint not null,
    -- **There is no secret column, and that is the house shape rather than an
    -- omission.** The secret is generated per hook and lives in the vault; a
    -- secret is addressed there by `(org, scope, name, owner)` with the
    -- referring row's own id as the `name` — `git_connections` is the
    -- precedent, reached as `Key::of(org, vault::GIT, &conn.id, owner)`. So
    -- the handle is `id` above, and a column repeating it would be a second
    -- copy free to disagree with the first. Sealing and reading it is the
    -- registration ticket's work; what this table owes that ticket is a row
    -- id that is stable for the life of the hook, which is what it has.
    --
    -- **Listening is proven, not asserted.** Null means registered and never
    -- heard from, which is a different state from listening and waiting:
    -- GitHub sends a `ping` the moment a hook is created, so this is the one
    -- thing that ever says a trigger is alive, and collapsing the two into
    -- one grey row is the failure this column exists to prevent.
    listening_at  timestamptz,
    created_at    timestamptz not null default now(),
    updated_at    timestamptz not null default now()
);

-- "Which trigger is this hook?", asked by a reconciliation sweep holding a
-- list from the host rather than a list from here — which is the only way an
-- orphan is ever found, because GitHub never auto-disables a hook for failing
-- and an orphan posts forever.
create index schedule_trigger_hooks_by_hook on schedule_trigger_hooks (hook_id);

-- ── what arrived ───────────────────────────────────────────────────────

-- One row per delivery, and **not** one row per run. See the head of this
-- file: a redelivery has to be recordable, and it carries a key that is
-- already claimed.
--
-- **There is no payload column, and there must not be one — not even "for
-- debugging".** That is the obvious thing to reach for and nothing else here
-- forbids it, which is why it is forbidden here. A webhook payload carries
-- branch names, pull request titles, author logins and repository metadata,
-- and the decisions record already settled what keeping it would make us when
-- it rejected a Firetower-operated relay: "discarding plaintext after
-- receiving it is retention, not confidentiality". That was written about
-- somebody else's design. It applies to this one the moment there is a column
-- the payload would fit in.
create table trigger_deliveries (
    id            text primary key,
    trigger_id    text not null references schedule_triggers(id) on delete cascade,
    -- Which registration it arrived on, while that registration still exists.
    -- `on delete set null` for `schedule_runs.trigger_id`'s reason: a hook
    -- that was replaced does not unhappen the deliveries it took.
    hook_id       text references schedule_trigger_hooks(id) on delete set null,
    -- GitHub's own `X-GitHub-Delivery`. **Evidence, never the key.** A
    -- redelivery reuses it, which is exactly how a catch-up tells itself
    -- apart from a duplicate — and it is attacker-mutable, which is why a
    -- receiver that deduplicated on it launched twice.
    delivery_id   text not null,
    -- The event, read from inside the signed body. Never from
    -- `X-GitHub-Event`: a header is attacker-mutable, so it cannot authorise
    -- a dispatch, and mutating it on an otherwise genuine delivery made a
    -- receiver that trusted it dispatch the wrong trigger.
    event         text not null,
    -- The derived idempotency key, when the event has one. Null for a `ping`,
    -- which is a delivery that proves a hook is listening and claims nothing.
    dedupe_key    text,
    -- The run this delivery started, when it started one. Null is the
    -- ordinary case for most rows on the screen, and the reason is in
    -- `detail`.
    run_id        text references schedule_runs(id) on delete set null,
    -- What became of it, in one word, and the sentence a person reads.
    --
    -- **No check constraint on `outcome`**, for `schedule_runs.source`'s
    -- reason: the vocabulary belongs to the receiver that writes it and the
    -- screen that reads it, and freezing a list here would be this file
    -- deciding something it cannot see. `detail` is prose written once, as
    -- `schedule_runs.detail` is.
    --
    -- **And `detail` is the back door the no-payload rule has to cover too.**
    -- It is a sentence Firetower composed, not a field of the delivery, and
    -- interpolating attacker-authored text into it — a pull request title, a
    -- branch name — would retain the payload one column over from the column
    -- that refuses to. The same identifiers-not-prose rule the launch path
    -- follows applies here.
    outcome       text not null,
    detail        text,
    -- When Firetower had it. **Not when GitHub says it sent it**: the
    -- delivery timestamp is unsigned, so a withheld delivery can be released
    -- much later and still verify, and freshness is read from the signed body
    -- instead.
    received_at   timestamptz not null default now()
);

-- The screen, newest first, with the ordering in the index so it never sorts.
-- Mirrors `schedule_runs_history`.
create index trigger_deliveries_history on trigger_deliveries (trigger_id, received_at desc);

-- ── the hook nobody can remove ─────────────────────────────────────────

-- **The tombstone, and it is the only thing that survives an offboarding.**
--
-- Deleting a person deletes their secrets and, by `schedules.owner_id`'s
-- cascade, their schedules and their triggers — in one transaction, which is
-- what `offboarding.md` insists on. After it commits, removing their hook
-- from github.com needs a credential *and* a registration record, and both
-- went with the commit. Reading the token into memory first only narrows the
-- window: a crash after the commit, a request GitHub refuses, or a token
-- revoked during the offboarding all land in the same place.
--
-- **A reconciliation sweep cannot repair this by existing.** That is the
-- sentence worth keeping. If the registration cascaded away with everything
-- else there is no inventory left to sweep and no token left to sweep with,
-- so the hook is removable only by another repository administrator, by hand,
-- on github.com. The sweep is a later ticket; this row is what that ticket,
-- or that person, will have to work from.
--
-- So the hook is deleted *ahead* of the transaction while the token is still
-- alive, and when that fails this row is written outside the owner's cascade.
create table orphaned_hooks (
    id          text primary key,
    -- **Whose organisation is owed this**, so an administrator can be shown
    -- what is outstanding. Cascading on the *organisation* is right and is
    -- the one cascade this table accepts: if the organisation is gone there
    -- is nobody left to tell, and the hook is somebody else's problem on
    -- somebody else's github.com.
    org_id      text not null references organizations(id) on delete cascade,
    -- **No foreign key to `users` and none to `schedules`.** Both are being
    -- deleted, and a key to either would take this row with them — which is
    -- the exact failure it exists to prevent. Copied text instead, the
    -- discipline `schedule_runs.session_id` and `host_name` already follow:
    -- "copied text, and deliberately not a foreign key, which is a correction
    -- to the design rather than an omission".
    --
    -- The person's username rather than their id, because an id is a key into
    -- a row that no longer exists and the reader here is a person deciding
    -- whose hook this was.
    owned_by    text not null,
    -- What to delete, and where. Enough for somebody to find it on github.com
    -- and remove it by hand, which after an offboarding is the only way it
    -- can be removed at all.
    hook_id     bigint not null,
    repo_id     bigint not null,
    repo_name   text not null,
    -- **And no secret, which is the sharpest line in this table.** Keeping a
    -- webhook secret alive past the deletion of the person who owned it is
    -- precisely what offboarding exists to prevent. It is not needed either:
    -- the reader here is a human removing a hook by hand, not Firetower
    -- verifying a delivery — and the receiver refuses hook ids it does not
    -- recognise, which is what keeps an orphan harmless in the meantime. It
    -- posts forever and is answered with a generic refusal forever.
    --
    -- Why this row exists rather than what it holds: `delete_failed` for a
    -- best-effort delete GitHub would not take, `owner_offboarded` for the
    -- cascade above. No check constraint, for `schedule_runs.source`'s
    -- reason — the reconciliation sweep is a later ticket and may find a
    -- third way a hook is orphaned.
    reason      text not null,
    orphaned_at timestamptz not null default now()
);

-- What an administrator is shown, newest first.
create index orphaned_hooks_by_org on orphaned_hooks (org_id, orphaned_at desc);

-- ── and the policy, because the catalogue loop has already run ─────────
--
-- `20261206120000_row_level_security.sql` puts `enable row level security`
-- and the `org_isolation` policy on every table carrying `org_id`, found in
-- the catalogue rather than from a list — which makes the set total *at the
-- moment it runs*. A table that gains an organisation afterwards is not
-- covered by it and never will be, so every migration that adds an `org_id`
-- from here on carries this block, exactly as
-- `20261207120000_connectors_org.sql` does.
-- `isolation::rls::every_org_bearing_table_is_under_a_policy` is the test
-- that says so on the day it is forgotten.
--
-- Written out character for character the way that migration writes it,
-- including `nullif(…, '')`: a `set local` of a custom setting reverts to the
-- empty string at the commit rather than unsetting, so without it a
-- connection that had carried an organisation and then skipped the preamble
-- would be asking `org_id = ''`.
--
-- No `force row level security`, for the reason that migration gives at
-- length: the owner is the role in `DATABASE_URL`, which every
-- deployment-wide read in the product runs as.
alter table orphaned_hooks enable row level security;

do $$
begin
    if not exists (
        select 1
          from pg_policy p
          join pg_class c on c.oid = p.polrelid
         where c.relname = 'orphaned_hooks'
           and c.relnamespace = current_schema()::regnamespace
           and p.polname = 'org_isolation'
    ) then
        create policy org_isolation on orphaned_hooks
            using (org_id = nullif(current_setting('firetower.org_id', true), ''));
    end if;
end
$$;
