-- One governing limit policy per delegation tree, and it belongs to the root.
--
-- A child spawned with `placement: "new"` gets a workspace of its own. The
-- release that introduced the policy seeded *that* workspace too, from its
-- owner's remembered default — so a lead restricted to one client's plans
-- could spawn a child into a workspace whose boundary was wider than its own,
-- and when the lead's plan refused, the child moved itself onto a plan the
-- lead was never allowed to touch. No race and no crafted request: a
-- `placement: "new"` spawn was enough.
--
-- `Limits::governing_workspace` now walks `sessions.parent_id` to the root and
-- reads the policy there, so a subordinate workspace's own row decides nothing
-- and is only a thing that can be read back and believed. This removes them.
--
-- **Removed rather than copied down.** Copying the root's answer onto every
-- subordinate workspace would leave two rows that are equal today and can
-- disagree tomorrow, which is the inheritance `docs/delegation.md` rules out
-- and the exact shape of the bug being fixed. One row, one owner, resolved on
-- read.
--
-- ## What counts as subordinate
--
-- A workspace is subordinate when **every** session in it was delegated — each
-- has a `parent_id`. A workspace holding any session with no lead is somebody's
-- own and keeps its policy, including the ordinary case of a lead and its
-- `placement: "here"` children sharing one.
--
-- `NOT EXISTS (... parent_id IS NULL)` rather than `EXISTS (... parent_id IS
-- NOT NULL)`, and the difference is the whole of the correctness here: a
-- workspace with a root session *and* a delegated one is not subordinate, and
-- deleting its policy would take a real boundary away from somebody.
--
-- A workspace with no sessions at all is left alone. It is not subordinate —
-- there is nothing to be subordinate to — and it is where the next session
-- started in it will read its boundary from.

delete from workspace_limit_policies p
 where exists (select 1 from sessions s where s.workspace_id = p.workspace_id)
   and not exists (
       select 1 from sessions s
        where s.workspace_id = p.workspace_id
          and s.parent_id is null
   );

-- Saved selections belong to the workspace they were saved in, and a
-- subordinate workspace has no setting surface to have saved one from. Any row
-- here is seeded scenery for a boundary that no longer decides anything.
delete from workspace_limit_selections s
 where exists (select 1 from sessions x where x.workspace_id = s.workspace_id)
   and not exists (
       select 1 from sessions x
        where x.workspace_id = s.workspace_id
          and x.parent_id is null
   );

-- ── and the insert trigger stops choosing a plan nobody ticked ──────────
--
-- `pin_agent_account` fills `agent_account_id` from the owner's default for
-- the engine whenever the insert names none. It knows nothing about any
-- policy, so a workspace that selects only one client's plan would start on
-- whichever plan that person usually uses — reproduced in review: a session
-- inserted with no account pinned the default regardless of the selection.
--
-- The launch path now resolves the plan *inside* the selection and pins it
-- explicitly (`Db::pin_account`), so the trigger's branch should never decide
-- anything on that path. This makes the trigger itself honest for every other
-- caller: it still fills in a default, and now only one the governing policy
-- authorises.
--
-- **The governing workspace is resolved the same way Rust resolves it** —
-- walking `parent_id` to the root — so a child inserted into a workspace of
-- its own is held to its lead's boundary here too. The depth cap is a cycle
-- guard: `parent_id` is a self-reference and a loop would spin the insert.
--
-- **A workspace with no policy row yet keeps the old behaviour**, and that is
-- not a gap. The first session in a brand-new workspace is inserted before
-- that workspace can have a policy — the row is written moments later by the
-- same launch — so demanding one here would mean no workspace could ever
-- start its first run. Once a boundary exists it binds, which after the T1
-- migration is every workspace anybody has used.
--
-- What makes that safe is that this is **defence in depth and not the
-- enforcement**: `agent_credential` refuses to issue a credential for a plan
-- outside the governing selection, whatever ends up in this column, so a plan
-- that is pinned but not ticked is a plan that cannot be spent.
create or replace function pin_agent_account() returns trigger language plpgsql as $$
declare
    governing text;
begin
    if new.agent_account_id is null then
        with recursive up(id, parent_id, workspace_id, depth) as (
            select new.id, new.parent_id, new.workspace_id, 0
            union all
            select p.id, p.parent_id, p.workspace_id, up.depth + 1
              from sessions p join up on p.id = up.parent_id
             where up.depth < 64
        )
        select workspace_id into governing
          from up order by depth desc limit 1;

        select a.id into new.agent_account_id
          from agent_accounts a
         where a.user_id = new.user_id
           and a.kind = new.agent
           and a.is_default
           and a.enabled
           and a.state = 'connected'
           -- **Respect a boundary where one exists, and only there.** The
           -- first session in a brand-new workspace is inserted before that
           -- workspace can have a policy — the row is written moments later,
           -- by the same launch — so requiring one here would mean no
           -- workspace could ever start its first run. Once a boundary
           -- exists it binds, which after the T1 migration is every
           -- workspace that has ever been used.
           --
           -- This is defence in depth rather than the enforcement itself:
           -- the launch path resolves the plan inside the selection and pins
           -- it explicitly, so this branch does not decide anything there,
           -- and `agent_credential` refuses to hand out a credential for an
           -- unticked plan whatever ends up in this column.
           and (
                not exists (select 1 from workspace_limit_policies w
                             where w.workspace_id = governing)
             or exists (select 1 from workspace_limit_policies w
                         where w.workspace_id = governing
                           and w.selection ? a.id)
           );
    end if;
    return new;
end $$;
