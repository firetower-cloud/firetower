-- **`directory_access`'s person arm joins `users`, and a grant's subject is a
-- principal.**
--
-- `grants.subject_id` references `principals(id)`. The view that answers *who
-- can reach this directory* resolves it like this:
--
--     select g.directory_id, g.subject_id as user_id, level_rank(g.level)
--       from grants g join users u on u.id = g.subject_id
--      where g.subject_kind = 'person'
--
-- Correct for as long as `principals.id` and `users.id` hold the same values,
-- which they did until `20261215120000_a_principal_is_a_membership.sql` made a
-- principal per `(person, organisation)` possible. A person's principal in
-- their *second* organisation has an id of its own and is no `users` row, so
-- that join finds nothing: the grant exists, resolves to nobody, and the
-- person it was written for has no access through it. No error — an empty
-- result.
--
-- Measured on 17.11 before this file: a grant to a second-organisation
-- principal resolved to **nobody**; with the arm below it resolves to that
-- person at the level granted.
--
-- ## Why the arm joined `users` in the first place, and why that reason holds
--
-- `20261213120100_everyone_is_the_memberships.sql` considered exactly this
-- rewrite and rejected it, in as many words:
--
-- > `join users u on u.id = g.subject_id` in the person arm is untouched, and
-- > it is worth saying why it is not also a membership lookup. What it is
-- > there for is **existence, not organisation**: a grant whose subject no
-- > longer has an account must not reach anybody, and `principals` outlives a
-- > deleted user on purpose, so joining `principals` instead would hand a
-- > departed colleague's access to nobody while still listing it.
--
-- That is right, and this file does not contradict it — it keeps the
-- existence check and moves where it is made. `AND p.user_id IS NOT NULL` is
-- the `users` join, one table along: `principals_person_is_a_user` is
-- `ON DELETE SET NULL`, so a principal whose account has gone carries a null
-- link and matches nothing here.
--
-- **Measured rather than argued, because the two forms disagree without it.**
-- Against a fixture holding a grant to a *deleted* person, the `principals`
-- join without that clause resolved the grant to the departed id — handing
-- back access the `users` join had correctly dropped. With it, the two forms
-- agree on every row. That is the whole reason `20261215120000` chose
-- `SET NULL` over `CASCADE`, and it is the clause that cashes it in.
--
-- ## This cannot be separated from the predicate change beside it
--
-- **If you are cherry-picking, reverting or splitting this release, this file
-- and `access::filed_where`'s clause pinning move together or not at all.**
--
-- On the release before this one, `filed_where`'s directory clause was partly
-- protected *by the defect above*. The clause asks whether the asker holds a
-- grant on a directory whose slug the row's path sits under, and it did not
-- pin the directory to the acting organisation — so a person granted on
-- *another* organisation's `shared` could reach this organisation's rows under
-- `d.shared`. What stopped them was that the broken `users` join resolved
-- their other-organisation grant to nobody, so they held no grant the clause
-- could see.
--
-- **Fixing the view removes that accidental protection.** Shipping this file
-- without `dd.org_id = $org` in the clause would open a cross-tenant read
-- that is closed today. Measured both ways on 17.11: with the view fixed and
-- the clause unpinned, a person granted on another organisation's `shared`
-- reached two of this organisation's machines; with the clause pinned, none.
--
-- The perimeter would still have held — `directories` carries a policy and a
-- connection set to one organisation cannot see another's directory — but
-- that is a single table standing between a defect and a live read, and
-- `20261213120200_users_carry_no_organisation.sql` is this programme's own
-- proof that a migration can legitimately take a policy away.
--
-- ## `create or replace`, and the rest
--
-- `20261213120100` argues all of this at length and it is unchanged here:
-- `create or replace` rather than `drop` and `create`, because the view is
-- never absent and **the grant to `firetower_tenant` survives** — a `drop`
-- takes it with the object, and an installation whose operator runs
-- migrations as a different role from the one that ran
-- `20261206120000_row_level_security.sql` would get `permission denied for
-- view directory_access` on every directory read, after a migration that
-- reported success.
--
-- `security_invoker` is restated for the same reason it was there: without
-- it the view runs as its owner and row-level security underneath is
-- bypassed. `CREATE OR REPLACE VIEW` keeps the options a view already has, so
-- writing it changes nothing — it is written so a reader does not have to know
-- that rule to know the answer.
--
-- And `create or replace view` refuses to change a column's name, type or
-- position, so the column list below is held to the one every reader selects.
-- A rewrite that got the shape wrong fails here rather than at run time.
--
-- ## What this locks
--
-- `ACCESS EXCLUSIVE` on `directory_access`, which is a **view**: no rows, no
-- scan, no rewrite, and the lock is held for a catalogue write.
-- `AccessShareLock` on the five relations the definition names while the
-- planner resolves them, which blocks nothing.
--
-- What waits is every reader of the view — the sixty-odd sites pasting
-- `access::filed_where`. `20261213120100` measured the same replacement on the
-- same view: **5.2 ms with nothing else running, 25.8 ms under a reader and a
-- writer at a million users.** This file's definition names the same number of
-- relations, so those are the figures. There is no backfill and nothing to
-- batch.
--
-- The `lock_timeout` and the retry are for the *queue* rather than the
-- statement, exactly as there: replacing a view is over in milliseconds once
-- the lock is granted, but waiting for it is unbounded, and a waiting
-- `ACCESS EXCLUSIVE` request makes every reader arriving behind it queue too.
-- Two seconds and thirty attempts bounds that.
--
-- ## Can it refuse?
--
-- Only on the lock, after thirty attempts over ninety seconds — which is the
-- good outcome, because sqlx leaves the version unrecorded and the next start
-- tries again. Nothing here depends on the data: no gate, no count, and no
-- constraint validated against existing rows.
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
    -- **A grant to a person names their principal**, which is a person *in an
    -- organisation* as of `20261215120000`. `p.user_id` is the account it
    -- belongs to, and `IS NOT NULL` is the existence check the `users` join
    -- used to make: `principals_person_is_a_user` is `ON DELETE SET NULL`, so
    -- a principal whose account has gone reaches nobody.
    select g.directory_id, p.user_id, level_rank(g.level) as rank
      from grants g
      join principals p on p.id = g.subject_id and p.kind = 'user'
     where g.subject_kind = 'person' and p.user_id is not null
    union all
    select g.directory_id, m.user_id, level_rank(g.level)
      from grants g join team_members m on m.team_id = g.subject_id
     where g.subject_kind = 'team'
    union all
    -- The team that is everybody. Whoever is in the organisation now is who
    -- this is, which `memberships` is what answers.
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
               || 'that answers who can reach a directory was not updated and nothing '
               || 'was changed.',
        hint = 'Something is holding a long transaction on directory_access or a table '
            || 'under it. End it, or restart the control plane to try again.';
end
$$;
