-- **The grants, directories and invitations that name a principal next door.**
--
-- `grants.subject_id`, `grants.granted_by`, `directories.created_by` and
-- `invitations.invited_by` all reference `principals(id)`, and every one of
-- them was written with a `users.id`. That named the right row while a person
-- had exactly one principal: the backfill in
-- `20261215120000_a_principal_is_a_membership.sql` set `user_id = id`, so the
-- account id and the principal id were the same value.
--
-- `Whose::PersonAlsoIn` ended that, and Firetower Cloud's signup made it the
-- ordinary case rather than a corner. `create_signup_user` files an account's
-- **anchor** in the installation's own organisation, because
-- `users.id references principals(id)` and `principals.org_id is not null`
-- leave nowhere else to put it; `adopt_organization` and `invitations::seat`
-- then mint a *second* principal for the organisation the person actually
-- works in. So on a hosted deployment every account id names a principal in
-- an organisation the request is not acting in — and `principals` carries the
-- `org_isolation` policy.
--
-- What that produced, both reported from production on 23 December:
--
--   * sharing one thing with a colleague answered *"there is nobody here to
--     let in"*, because `Access::exception_key` resolved the account id
--     through a guarded handle and found nothing;
--   * a directory created a second earlier listed its own administrator as
--     `(gone)` — `grants_on` renders `COALESCE(p.name, '(gone)')` — and
--     `directory_access`, which resolves a person grant through `principals`,
--     gave its maker no level on it at all.
--
-- The code that writes these columns is fixed in the same change:
-- `access::principal_in` resolves either id to the principal that subject
-- holds **in the organisation being acted in**, and every writer goes through
-- it. This file is the rows already written.
--
-- ## Which rows, and why the condition is this narrow
--
-- Only a row whose referenced principal is in a *different* organisation from
-- the thing the row belongs to, and only where that principal is a person
-- (`user_id is not null`) who has a live principal in the right organisation.
-- That is exactly the set the defect produced, and it is a set nothing else in
-- the product creates: `delete_organization` says so in as many words —
-- *"a grant on another organisation's directory naming a principal here would
-- be a cross-organisation access rule, nothing in this product creates one"* —
-- and that sentence is what stopped being true.
--
-- **Nothing is widened and nothing is granted.** Each row is repointed at the
-- same person, named by the id the organisation can read. A row whose subject
-- has no principal in the destination organisation is left exactly as it is:
-- it resolves to nobody today, it will resolve to nobody after this, and
-- deleting somebody's access rule to tidy a backfill is a worse answer than
-- leaving a row that reaches no one.
--
-- ## It runs as the owner, and has to
--
-- Every statement here reads and writes across organisations, which is what
-- the `org_isolation` policies refuse. Migrations run as the role in
-- `DATABASE_URL`, which owns these tables, and a policy does not apply to a
-- table's owner unless `force row level security` is set —
-- `20261206120000_row_level_security.sql` deliberately does not set it, and
-- `20261208120200_memberships_backfill.sql` leans on the same fact.
--
-- ## Locks and cost
--
-- `RowExclusive` on the four tables, taken only for the rows matched. The
-- predicate is driven by the join to `principals`, which is keyed by `id`, and
-- the affected set is every grant a hosted organisation has written since
-- signup shipped — tens of rows on Firetower Cloud and **none at all on a
-- single-organisation installation**, where no principal is ever outside the
-- organisation of the thing naming it. A self-hosted upgrade does four
-- statements that match nothing.
--
-- ## Can it refuse?
--
-- The `grants` statement can collide: its primary key is
-- `(directory_id, subject_kind, subject_id)`, so repointing a stale row onto a
-- subject that already holds a grant on the same directory would duplicate the
-- key. The duplicates are removed first, and the row kept is the one the
-- organisation can already see — the stale one reaches nobody, so there is no
-- access in it to lose. Nothing else here has a uniqueness constraint to
-- violate, and every column being written is already nullable or already
-- populated.

-- ── grants: the stale row, where the right one is already there ─────────
--
-- Before the update, so the update below cannot collide. `using` names the
-- same three tables the update does and the `exists` is what makes this a
-- *duplicate* removal rather than a deletion of access.
delete from grants g
 using directories d, principals stale, principals here
 where d.id = g.directory_id
   and stale.id = g.subject_id
   and stale.org_id <> d.org_id
   and stale.user_id is not null
   and here.user_id = stale.user_id
   and here.org_id = d.org_id
   and exists (
         select 1 from grants kept
          where kept.directory_id = g.directory_id
            and kept.subject_kind = g.subject_kind
            and kept.subject_id = here.id
       );

-- ── grants: the subject, which is the access ────────────────────────────
update grants g
   set subject_id = here.id
  from directories d, principals stale, principals here
 where d.id = g.directory_id
   and stale.id = g.subject_id
   and stale.org_id <> d.org_id
   and stale.user_id is not null
   and here.user_id = stale.user_id
   and here.org_id = d.org_id
   and here.retired_at is null;

-- ── grants: who handed it out, which is the record ──────────────────────
--
-- Provenance rather than access, and it is the half that renders. No
-- uniqueness on this column, so no delete pass in front of it.
update grants g
   set granted_by = here.id
  from directories d, principals stale, principals here
 where d.id = g.directory_id
   and stale.id = g.granted_by
   and stale.org_id <> d.org_id
   and stale.user_id is not null
   and here.user_id = stale.user_id
   and here.org_id = d.org_id
   and here.retired_at is null;

-- ── directories: who made it ────────────────────────────────────────────
update directories d
   set created_by = here.id
  from principals stale, principals here
 where stale.id = d.created_by
   and stale.org_id <> d.org_id
   and stale.user_id is not null
   and here.user_id = stale.user_id
   and here.org_id = d.org_id
   and here.retired_at is null;

-- ── invitations: who invited ────────────────────────────────────────────
--
-- `Invitations::outstanding` already resolves this through `principals` and
-- its comment already predicted the failure: *"the moment an administrator of
-- a second organisation can invite somebody, their principal id is no `users`
-- row: the join yields null and the list shows an outstanding invitation from
-- nobody"*. Only outstanding rows are read, but every row is repointed —
-- an accepted invitation is the record of how somebody got in, and leaving
-- half the table naming a principal nothing can resolve is a worse state to
-- hand the next reader than one statement.
update invitations i
   set invited_by = here.id
  from principals stale, principals here
 where stale.id = i.invited_by
   and stale.org_id <> i.org_id
   and stale.user_id is not null
   and here.user_id = stale.user_id
   and here.org_id = i.org_id
   and here.retired_at is null;
