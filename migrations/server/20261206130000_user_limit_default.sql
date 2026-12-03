-- What somebody last chose about limit policy, so the next workspace starts
-- there.
--
-- **Per person, and the precedent is `agent_control_preferences`.** That table
-- opens with the same sentence — *"What somebody last chose about an agent, so
-- the next session starts there"* — and is keyed on the person for the reason
-- that applies here too: this is a working habit, not a property of the
-- organisation. A freelancer with three clients scopes their own work; the
-- colleague beside them scopes theirs differently, and neither is wrong.
--
-- ## Seed-once, never inherit
--
-- This is read at **one moment**: when a workspace is created and has no
-- policy of its own. After that the workspace's own row governs and this is
-- never consulted again — `workspace_limit_policies` is the single source of
-- truth for a workspace that exists, and a second one that could disagree with
-- it is exactly the inherited-and-overridable value `docs/delegation.md`
-- forbids.
--
-- The write side keeps the same separation: the new-workspace bar sets this,
-- and setting a policy on a workspace that already exists does **not** touch
-- it. That distinction is the whole of what the surface is for, which is why
-- the prototype's menu says `Kept for new workspaces` in one place and says
-- nothing in the other.
--
-- ## What it does not hold
--
-- No `switching_enabled` and no `stopped`. Those record a switch that failed
-- on one workspace, which is not a preference and is not something to carry
-- into the next piece of work. No saved selections either: those are per
-- workspace, matching where the setting lives.
--
-- Attached (`docs/paths-and-ownership.md` §2) — no path, and it goes when the
-- person does.

create table user_limit_defaults (
    user_id    text primary key references users(id) on delete cascade,
    org_id     text not null references organizations(id) on delete cascade,
    mode       text not null default 'smart'
        constraint user_limit_defaults_mode
        check (mode in ('smart', 'manual', 'ask')),
    selection  jsonb not null default '[]'::jsonb,
    "order"    jsonb not null default '[]'::jsonb,
    updated_at timestamptz not null default now()
);

create index user_limit_defaults_by_org on user_limit_defaults (org_id);

-- Nothing is backfilled, and that is deliberate rather than an omission.
--
-- An absent row means *no remembered answer*, and a new workspace then gets
-- what every existing workspace got from the migration before this one: Smart
-- over every plan that person can already spend. Writing a row for everybody
-- now would freeze today's account list as tomorrow's default, so somebody who
-- connects a fourth subscription next week would find new workspaces quietly
-- excluding it with nobody having decided that.
