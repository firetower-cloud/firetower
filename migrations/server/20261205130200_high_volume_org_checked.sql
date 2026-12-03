-- Nothing is left that *cannot* be attributed.
--
-- One read-only statement. It takes ACCESS SHARE on both tables and nothing
-- stronger, so it blocks nothing at all — which is the reason it is a file of
-- its own rather than sharing one with the `ALTER TABLE`s that follow. See
-- `20261205130210` for what sharing a transaction with them costs.
--
-- **It counts rows that can reach no organisation, not rows that are empty
-- right now, and the difference is an upgrade that fails on every busy
-- installation.**
--
-- The version this replaces counted `org_id is null`. That is the wrong
-- question while anything else is writing. The connection is READ COMMITTED,
-- so every statement takes a fresh snapshot: the backfill fills in every row
-- visible at its snapshot, and this count then runs at a later one. A row
-- inserted and committed in between is invisible to the first and plainly
-- null to the second. One such row aborted the entire upgrade — on an
-- installation in use that is not a corner case, it is the expected result,
-- because the premise of this whole programme is that nothing stops.
--
-- And it conflated two states that need opposite answers. "This row is
-- structurally broken and no route reaches an organisation for it" is the
-- failure this gate exists to refuse. "This row arrived a moment ago and has
-- not been filled in yet" is work, and `20261205130300` does it. Counting
-- both as the first is what made a healthy installation unupgradeable.
--
-- So the predicate is the backfill's own expression, asked in the negative:
-- a row counts only when the `coalesce` that would fill it in yields null.
-- It is evaluated only for rows that are still unattributed, which
-- `events_unscoped` and `agent_lines_unscoped` index and which by this point
-- number approximately none, so this is two index lookups rather than two
-- scans of the largest tables in the schema.
--
-- `upgrade::release_2_still_refuses_a_row_that_can_reach_no_organisation`
-- takes the foreign key away and proves the refusal still happens;
-- `upgrade::release_2_takes_a_row_that_arrives_while_it_is_running` plants
-- the other kind and proves it does not.
do $$
declare
    stranded_events bigint;
    stranded_lines  bigint;
begin
    select count(*) into stranded_events
      from events e
     where e.org_id is null
       and coalesce(
               (select h.org_id from hosts h where h.id = e.host_id),
               (select u.org_id from sessions s
                  join users u on u.id = s.user_id
                 where s.id = e.session_id)
           ) is null;

    select count(*) into stranded_lines
      from agent_lines a
     where a.org_id is null
       and (select s.org_id from sessions s where s.id = a.session_id) is null;

    if stranded_events > 0 or stranded_lines > 0 then
        raise exception using
            errcode = 'check_violation',
            message = format(
                '%s rows in events and %s in agent_lines cannot reach an organisation. '
                || 'org_id is still nullable and no rows were removed.',
                stranded_events, stranded_lines),
            hint = 'A row reaches its organisation through its session: '
                || 'events.session_id or agent_lines.session_id, then sessions.user_id, '
                || 'then users.org_id. All of those are NOT NULL, so one of them has '
                || 'been dropped. Restore it and upgrade again.';
    end if;
end
$$;
