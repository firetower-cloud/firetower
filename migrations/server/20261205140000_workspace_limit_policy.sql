-- One place a limit policy is set, and both of the old ones folded into it.
--
-- Two systems decided what happened when an agent ran out of allowance, and
-- neither could reach the case it existed for:
--
--   * `agent_fallbacks` — an ordered account list **per session**, off by
--     default, written only by the interface, and therefore never present on a
--     spawned child. It works; it requires somebody to have typed it before the
--     limit was hit.
--   * `roles.on_usage_limit` / `roles.on_child_limit` — a per-profile
--     permission model, defaulting to `wait` + `ask` on every profile in
--     existence. The pair asks one question from both ends of the same event
--     and nothing resolves a contradiction between them.
--
-- From here there is one record, it belongs to the **workspace**, and
-- everything under it — a session, a child, a team's profile — reads that one
-- rather than holding a copy. `docs/delegation.md` is why it is not an
-- inheritance chain: *"A field is a commitment or a question, never a default
-- that something else may quietly outrank."*
--
-- ## Attached, not Placed
--
-- §2 of `docs/paths-and-ownership.md` requires a new table to be classified
-- before it is written. Both tables here are **Attached**: they have no `path`
-- and they move with their workspace. "May I read this policy" is already
-- answered — it is "may I read that workspace", through `filed_where` on
-- `workspaces`, which is the one blessed predicate. A path of their own would
-- be a second answer that could disagree with the first.
--
-- `org_id` is carried anyway, per `docs/org-scoping.md`: every read is scoped
-- by it, so a row cannot be reached from another organisation even if a join
-- is written without the workspace.

create table workspace_limit_policies (
    workspace_id text primary key references workspaces(id) on delete cascade,
    org_id       text not null references organizations(id) on delete cascade,
    -- Who sorts the authorised plans. `smart` and `manual` run the same list
    -- and differ only in who put it in that order; `ask` stops and asks.
    mode         text not null default 'smart'
        constraint workspace_limit_policies_mode
        check (mode in ('smart', 'manual', 'ask')),
    -- **The boundary, not a preference.** Ticking a plan authorises spending
    -- it, so work never runs on a plan outside this — including when every
    -- plan inside it is spent. An empty selection is a valid state and means
    -- work cannot start.
    selection    jsonb not null default '[]'::jsonb,
    -- Meaningful only under `manual`, and a subset of `selection`. Kept rather
    -- than recomputed, because somebody typed it.
    "order"      jsonb not null default '[]'::jsonb,
    -- False only after a **genuine** switch failure. A transient one — an
    -- unreachable host, a worker between reconnects — leaves this alone, which
    -- is the whole of the correction this ticket makes to the old behaviour.
    switching_enabled boolean not null default true,
    -- Which plan the failed switch was aiming at, and when. Null where it
    -- failed before any plan was tried.
    stopped_account_id text references agent_accounts(id) on delete set null,
    stopped_at   timestamptz,
    updated_at   timestamptz not null default now(),
    -- A record that says switching is off and names no moment is a record
    -- nobody can act on, and one that names a moment while switching is on is
    -- a notice with nothing behind it.
    constraint workspace_limit_policies_stopped
        check ((switching_enabled and stopped_at is null)
            or (not switching_enabled and stopped_at is not null))
);

create index workspace_limit_policies_by_org on workspace_limit_policies (org_id);

-- A named set of plans, saved so somebody with three clients can switch
-- between them rather than re-ticking twelve boxes.
--
-- Per workspace, matching where the setting lives. The name is optional:
-- somebody with one selection never meets the concept and is not made to name
-- anything.
create table workspace_limit_selections (
    id           text primary key,
    workspace_id text not null references workspaces(id) on delete cascade,
    org_id       text not null references organizations(id) on delete cascade,
    name         text check (name is null or length(trim(name)) between 1 and 80),
    account_ids  jsonb not null default '[]'::jsonb,
    created_at   timestamptz not null default now()
);

create index workspace_limit_selections_by_workspace
    on workspace_limit_selections (workspace_id);

-- ── folding `agent_fallbacks` in ────────────────────────────────────────
--
-- One row per workspace, from the most recently updated fallback any of its
-- sessions holds. Where several sessions in one workspace disagree, the most
-- recent wins and the rest are discarded — a union would quietly widen the
-- boundary, and surfacing the conflict would be a screen nobody asked for on a
-- setting that is off by default today.
--
-- `enabled = true`  → `manual` over that order, kept exactly. Somebody typed
--                     it deliberately and it has to survive.
-- `enabled = false` → the same accounts as the selection, mode `ask`. The list
--                     was drawn up; the consent to move without being asked
--                     was not given.
--
-- `updated_at desc, session_id desc` so the choice is total: two rows written
-- in the same transaction share a timestamp, and a tie decided by nothing is a
-- migration whose result depends on the plan.
insert into workspace_limit_policies (workspace_id, org_id, mode, selection, "order")
select
    latest.workspace_id,
    latest.org_id,
    case when latest.enabled then 'manual' else 'ask' end,
    latest.account_ids,
    case when latest.enabled then latest.account_ids else '[]'::jsonb end
from (
    select distinct on (s.workspace_id)
        s.workspace_id,
        w.org_id,
        f.enabled,
        f.account_ids
    from agent_fallbacks f
    join sessions s   on s.id = f.session_id
    join workspaces w on w.id = s.workspace_id
    order by s.workspace_id, f.updated_at desc, f.session_id desc
) latest;

-- ── and turning Smart on everywhere else ────────────────────────────────
--
-- **A real behaviour change, taken knowingly** (D4 in `SCOPE.md`). A workspace
-- that never had a fallback gets `smart` over every account already usable in
-- it, so work that used to stop will now move between plans with nobody having
-- opted in. The ticked selection is what bounds it, which is why the selection
-- is *what they could already have picked* and not *everything in the
-- organisation*.
--
-- "Already usable" is `accounts::spendable`'s question minus the vault check,
-- which is the one part of it no migration can ask: enabled, connected, in the
-- same organisation, and filed where the workspace's own person may **work**,
-- not merely look. A host-local credential that `validate` would refuse
-- therefore survives into a selection here; it is refused at the moment of a
-- switch, exactly as it is today for a hand-typed fallback list.
--
-- The person is the workspace's creator, falling back to whoever started the
-- first session in it — `workspaces.created_by` is nullable for rows that
-- predate the column, and a workspace with no answer at all gets an empty
-- selection rather than a guess.
--
-- The four routes in are `access::filed_where`'s, inlined because a migration
-- cannot call Rust. They are OR-ed, which is the same as taking the most
-- generous, and `w.org_id` in front of all four is what stops a slug resolved
-- in one organisation matching a row in another.
insert into workspace_limit_policies (workspace_id, org_id, mode, selection)
select
    w.id,
    w.org_id,
    'smart',
    coalesce(
        (select jsonb_agg(a.id order by (a.user_id = person.id) desc,
                                        a.kind, a.is_default desc, a.created_at)
           from agent_accounts a
          where a.org_id = w.org_id
            and a.enabled
            and a.state = 'connected'
            and (exists (select 1 from principals me
                          where me.id = person.id
                            and a.path <@ ('u.' || me.slug)::ltree)
              or exists (select 1 from directories dd
                           join directory_access da on da.directory_id = dd.id
                          where da.user_id = person.id and da.rank >= 2
                            and a.path <@ ('d.' || dd.slug)::ltree)
              or (a.extra_perms ? (select 'u/' || me.slug from principals me
                                    where me.id = person.id and me.retired_at is null)
                  and level_rank(a.extra_perms ->>
                        (select 'u/' || me.slug from principals me where me.id = person.id)) >= 2)
              or (a.extra_perms ?| (select array_agg('t/' || p.slug)
                                      from team_members m
                                      join principals p on p.id = m.team_id
                                     where m.user_id = person.id)
                  and exists (select 1 from jsonb_each_text(a.extra_perms) e
                               where level_rank(e.value) >= 2
                                 and e.key = any (select 't/' || p.slug
                                                    from team_members m
                                                    join principals p on p.id = m.team_id
                                                   where m.user_id = person.id))))),
        '[]'::jsonb)
from workspaces w
cross join lateral (
    select coalesce(
        w.created_by,
        (select s.user_id from sessions s
          where s.workspace_id = w.id order by s.id limit 1)
    ) as id
) person
where not exists (select 1 from workspace_limit_policies p where p.workspace_id = w.id);

-- ── the two profile columns, gone ───────────────────────────────────────
--
-- Neither has a seeded value anywhere: every profile in existence carries the
-- column defaults, so there is nothing here to preserve and nowhere for a
-- person's answer to be lost. `on_child_limit` had no code behind it beyond
-- composing a sentence into a Manager's persona, and that sentence goes with
-- it.
--
-- A profile's fingerprint changes, because `on_usage_limit` was one of the
-- parts hashed into it (`api/schedules.rs::profile_fingerprint`). That is a
-- re-fingerprinting on upgrade and nothing more: the fingerprint exists so a
-- scheduled run can notice the profile it was written against has changed, and
-- noticing this one is correct.
-- **Only the columns, and the constraints go with them.** Naming the two
-- check constraints explicitly was redundant — dropping a column drops the
-- constraints that depend on it — and it was the one statement in this
-- programme that could have refused: `DROP CONSTRAINT` without `IF EXISTS`
-- raises on an installation where either had been dropped by hand, and a
-- migration that refuses is a failed upgrade with nobody there to read it.
--
-- Catalogue-only. PostgreSQL marks a dropped column dead rather than
-- rewriting the table, so this costs what it costs on an empty database
-- whatever `roles` holds — and `roles` holds one row per profile, which is
-- tens. ACCESS EXCLUSIVE on `roles` for that moment.
alter table roles
    drop column on_usage_limit,
    drop column on_child_limit;

-- ── and the per-session table, gone ─────────────────────────────────────
--
-- Every row has been folded above, and nothing reads it from here: the
-- switcher takes its list from the workspace policy, and the two endpoints
-- that wrote it are removed. Left in place it would be a table holding
-- live-looking rows that no longer decide anything, which is the state the
-- `on_usage_limit` pair was already in and the reason this ticket exists.
--
-- What tracked *which plans have been tried since the list was last edited*
-- moves with it: that was `agent_fallbacks.updated_at`, and it is now
-- `workspace_limit_policies.updated_at`.
drop table agent_fallbacks;
