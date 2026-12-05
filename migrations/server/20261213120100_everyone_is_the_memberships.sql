-- **`directory_access` reads `users.org_id`, and it is the last thing in the
-- product that does.**
--
-- This one was not on the list. M3a's audit was `grep` over `crates/`, and it
-- was right about Rust: after M3a the only `users.org_id` left in a `.rs`
-- file outside the tests was the string inside a comment. The read that
-- survived is in the **schema** — the third arm of the view that answers "who
-- can reach this directory":
--
--     select g.directory_id, u.id, level_rank(g.level)
--       from grants g
--       join teams t on t.id = g.subject_id and t.everyone
--       join users u on u.org_id = t.org_id      -- ← here
--      where g.subject_kind = 'team'
--
-- It is the team that is everybody, from
-- `20260929120000_people_teams_and_paths.sql`, and the comment above it there
-- says what it is for: *no membership rows to go stale — whoever is in the
-- organisation now is who this is*. That was exactly right, and the column it
-- reached for to say "is in the organisation" is the one this release takes
-- away.
--
-- **So the arm is rewritten rather than removed**, and the replacement is the
-- table that now answers the question it was asking. `memberships` **is** the
-- membership rows that argument was avoiding — but they are not a second copy
-- of anything any more, they are the only copy, so there is nothing left for
-- them to go stale against. The sentence survives its own column.
--
-- **It selects exactly the same people on every installation that exists.**
-- `20261208120200_memberships_backfill.sql` wrote one membership per existing
-- user naming their own `users.org_id`, and `20261208120100`'s trigger kept
-- that true for everybody created since — which is the claim
-- `upgrade::every_existing_user_gets_the_membership_they_already_had` holds
-- rather than assumes. `upgrade::the_everyone_team_still_reaches_everybody`
-- is the same claim asked of this view, across the upgrade, from rows seeded
-- before it.
--
-- **And it is the right answer rather than the equivalent one**, which is why
-- this is not a mechanical substitution. Somebody who belongs to two
-- organisations has one `users` row and two memberships. Under the old arm
-- the everyone-team of whichever organisation their `users.org_id` happened
-- to name reached them and the other did not — so being invited into a second
-- organisation would have left them invisible to the one thing that is
-- supposed to mean *everybody here*. Under this one, both reach them. Nothing
-- can be in that state today, and invitations are the next ticket.
--
-- ── can the new arm return a row twice? No, and it was asked ────────────
--
-- The obvious worry about swapping a one-per-person column for a
-- one-per-person-per-organisation table is that the join fans out: somebody
-- with two memberships had one `users.org_id`, so the arm could produce two
-- rows where it produced one, and a view that silently gains duplicates
-- surfaces months later as a permissions oddity nobody can place.
--
-- **It cannot, and the reason is the key rather than the `group by`.**
-- `memberships` is `primary key (user_id, org_id)`, and the join pins
-- `mm.org_id = t.org_id` — one organisation, fixed by the team the grant
-- names. So for a given grant there is **at most one membership row per
-- person**, whatever else that person belongs to. The second membership is
-- not reached by this join at all; it is reached by the *other*
-- organisation's everyone-team, against that organisation's own directories,
-- which is the behaviour change described above and not a duplicate.
--
-- That is argued from the key rather than observed, because the `group by
-- reached.directory_id, reached.user_id` and the `max(rank)` outside would
-- collapse a duplicate and hide the question. It was also measured: with one
-- person holding memberships of both organisations and an everyone-team
-- grant in each, the inner union produces no `(directory_id, user_id)` pair
-- more than once, checked before the aggregation rather than after it.
--
-- ── the join to `users` in the first arm stays, deliberately ─────────────
--
-- `join users u on u.id = g.subject_id` in the person arm is untouched, and
-- it is worth saying why it is not also a membership lookup. What it is
-- there for is **existence, not organisation**: a grant whose subject no
-- longer has an account must not reach anybody, and `principals` outlives a
-- deleted user on purpose, so joining `principals` instead would hand a
-- departed colleague's access to nobody while still listing it.
-- `accounts::delete_user` deletes their grants for the same reason and says
-- so on the line.
--
-- What that join *also* did, until this release, was filter by organisation,
-- because `users` carried an `org_id` and a policy. It no longer does.
-- **Nothing moves as a result**, and that was checked rather than assumed:
-- every read of this view goes through `access::filed_where`, whose first
-- conjunct is `{alias}.org_id = $n` on a table that carries one, and it
-- reaches this view only through `directories dd`, which carries `org_id` and
-- the `org_isolation` policy of its own. The organisation is pinned by the
-- row the question is asked *about*, which is where
-- `20261206120000_row_level_security.sql` already says it is pinned:
-- "nothing leaks today, because the outer row always comes from a table that
-- does carry a policy".
--
-- ── `create or replace`, not `drop view` then `create view` ─────────────
--
-- The three requirements are the same either way: **never `cascade`**, the
-- order explicit, and the replacement carrying the same *semantics* rather
-- than the same text. Both forms meet them. `create or replace` is the one
-- used, for two reasons that only it has:
--
--   * **the view is never absent.** `drop` and `create` in one transaction
--     is atomic for anybody reading the view, but a `drop` leaves a window
--     inside the transaction where a *later statement in the same file*
--     would find nothing — and a file that grew a statement between them
--     would fail in a way nobody tested. There is nothing to get wrong here;
--   * **the grant survives, and this is the one that could have broken an
--     installation.** `20261206120000_row_level_security.sql` granted
--     `select` on this view to `firetower_tenant`. A grant belongs to the
--     object, not to the name: `drop view` takes it with it, and the
--     recreated view would depend on `alter default privileges` having been
--     set by the same role that runs this upgrade to get it back. On an
--     installation whose operator runs migrations as a different role from
--     the one that ran `20261206120000`, it would not be, and every
--     directory read in the product would start answering `permission denied
--     for view directory_access` — after a migration that reported success.
--     `create or replace` cannot reach that state, because the object and
--     its grants are the ones that were already there.
--
-- What the two forms do *not* differ on is the thing to check: `create or
-- replace view` refuses to change a column's name, type or position, so the
-- column list below is held to the one every reader already selects. A
-- rewrite that got the shape wrong fails here rather than at run time.
--
-- ── `security_invoker` is restated rather than inherited ─────────────────
--
-- `20261206120000_row_level_security.sql` set it, and its reasoning applies
-- to this definition unchanged: a view runs with the privileges of its owner
-- unless it says otherwise, and the owner here is whoever ran the migrations
-- — so without it a tenant query joining this view would have row-level
-- security evaluated as the owner and bypassed on everything underneath.
-- Measured there on 17.11 at two organisations' rows through the view against
-- one asked of the table directly.
--
-- `CREATE OR REPLACE VIEW` keeps the options a view already has, so writing
-- it here changes nothing. It is written anyway because a reader of this file
-- should not have to know that rule to know the answer, and because the
-- `memberships` join below is only held to one organisation if it is true.
-- `isolation::rls::the_everyone_team_is_asked_as_the_caller` is where it is
-- pinned rather than stated.
--
-- ── what this locks ─────────────────────────────────────────────────────
--
-- `ACCESS EXCLUSIVE` on `directory_access`, which is a **view**: there are no
-- rows, no scan and no rewrite, and the lock is held for a catalogue write.
-- `AccessShareLock` on the five relations the new definition names while the
-- planner resolves them — `grants`, `users`, `team_members`, `teams` and
-- `memberships` — which blocks nothing at all.
--
-- What waits is every reader of the view, which is the sixty-odd call sites
-- pasting `access::filed_where`. Measured on 17.11, server-side, against a
-- populated schema:
--
--   |                  | a thousand users | a million users |
--   |------------------|------------------|-----------------|
--   | nothing else running | 5.2 ms       | 11.6 ms         |
--   | under reader + writer | 7.5 ms      | 25.8 ms         |
--
-- **Under load at a million users this is the longest single window in the
-- release, at 25.8 ms**, which is not what you would expect of the file that
-- touches no rows. Why it is the slowest of the three is not established —
-- it is the only one that has to plan a statement against five relations
-- before writing the catalogue entry, which would explain it, but that was
-- not measured and is offered as a guess rather than a finding. What is
-- measured is the window, and 25.8 ms is the number that matters.
--
-- **The `lock_timeout` and the retry are here for the queue, not for the
-- statement.** Replacing the view is over in milliseconds once the lock is
-- granted; *waiting* for it is unbounded, because its length is however long
-- somebody else's transaction holds `AccessShare` on the view. And a waiting
-- `ACCESS EXCLUSIVE` request is not passive — every reader arriving behind it
-- queues too, so one long directory query plus one patient `alter` is every
-- directory read on the installation stopped. Two seconds and thirty
-- attempts bounds that to one attempt's worth.
--
-- It costs the view's definition being a string rather than a statement,
-- which is a real cost — plpgsql has no bare `create or replace view` and
-- `execute` is the only way to put one inside the retry. The dollar tag is
-- `$view$` so that `grep -n 'create or replace view'` still finds it on its
-- own line.
--
-- **Its own file, in front of the column drop, and it has to be.**
-- `ALTER TABLE users DROP COLUMN org_id` refuses while this view references
-- the column — "cannot drop column org_id of table users because other
-- objects depend on it" — and the alternative, `DROP ... CASCADE`, would drop
-- the view and leave every directory read in the product selecting from
-- nothing. The dependency is the thing that makes the order mandatory rather
-- than preferred.
do $$
declare
    attempts int := 0;
begin
    -- Outside the loop: a `set local` inside the block would be rolled back
    -- with the subtransaction on every failed attempt, and every attempt
    -- after the first would wait for ever.
    set local lock_timeout = '2s';
    loop
        begin
            execute $view$
create or replace view directory_access
with (security_invoker = true)
as
select
    reached.directory_id,
    reached.user_id,
    max(reached.rank) as rank,
    case max(reached.rank) when 3 then 'admin' when 2 then 'writer' else 'viewer' end as level
from (
    select g.directory_id, g.subject_id as user_id, level_rank(g.level) as rank
      from grants g join users u on u.id = g.subject_id
     where g.subject_kind = 'person'
    union all
    select g.directory_id, m.user_id, level_rank(g.level)
      from grants g join team_members m on m.team_id = g.subject_id
     where g.subject_kind = 'team'
    union all
    -- The team that is everybody. Whoever is in the organisation now is who
    -- this is — asked of `memberships`, which is where that fact lives from
    -- this release on.
    select g.directory_id, mm.user_id, level_rank(g.level)
      from grants g
      join teams t on t.id = g.subject_id and t.everyone
      join memberships mm on mm.org_id = t.org_id
     where g.subject_kind = 'team'
) reached
group by reached.directory_id, reached.user_id
            $view$;
            return;
        exception when lock_not_available then
            attempts := attempts + 1;
            exit when attempts >= 30;
            perform pg_sleep(1);
        end;
    end loop;

    raise exception using
        errcode = 'lock_not_available',
        message = 'Could not get a lock on directory_access within 90 seconds. The view '
               || 'was not updated and nothing was changed.',
        hint = 'Something is holding a long transaction on directory_access or a table '
            || 'under it. End it, or restart the control plane to try again.';
end
$$;
