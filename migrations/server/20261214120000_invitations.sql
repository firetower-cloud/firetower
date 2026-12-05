-- Somebody is invited to an organisation by their email address.
--
-- **What one row is, and what it deliberately is not.** It is a *standing
-- offer*: this organisation will take whoever proves they hold this address,
-- as this role, until it expires. It is **not a credential**. Nothing about
-- the row gets anybody in, nothing is emailed that would, and there is no
-- acceptance step — `accounts::prove_email` is the only statement that turns
-- one into a membership, and it runs in the same transaction that stamps
-- `users.email_proven_at`.
--
-- That is the design decision this table exists to express, so it is worth
-- stating the alternative it replaces. The usual shape is a secret link: the
-- row holds a token, the message carries it, and clicking is consent. Then
-- the link *is* the membership — forwarded, logged by a mail gateway, sitting
-- in a shared inbox — and the organisation has no way to tell who used it.
-- Here the demonstration of control over the mailbox is the consent, and it
-- is an act only the person holding the mailbox can perform.
--
-- ── the columns, and the two that are a pair ────────────────────────────
--
-- `accepted_at` and `revoked_at` are both nullable timestamps rather than one
-- `state text`. Three reasons, and the third is the one that decided it:
-- each records *when* as well as *whether*, which a state column would need a
-- second column for; neither can be set to a value the product does not
-- understand, where a state column can; and **the partial unique index below
-- can be written over them**, which is what makes "one outstanding invitation
-- per address per organisation" a thing the database holds rather than a
-- thing every writer has to remember.
--
-- Expiry is a *column* and not a state: `expires_at` is written once at
-- invitation and nothing ever updates it. An invitation that has run out has
-- the same three columns it had the moment before, and whether it is still
-- good is `now()`. There is no sweep to write, nothing to fall behind, and a
-- clock that moves cannot leave a row disagreeing with itself.
--
-- ── what is not here ────────────────────────────────────────────────────
--
-- **No token, and no column one could be put in.** See above. A later ticket
-- that wants a link has to add a column and argue for it in its own file,
-- which is the point.
--
-- **No `accepted_in`.** The membership lands in `org_id`, which is this row's.
-- A second copy of that fact could disagree with the first.
--
-- **No unique constraint on `email` alone.** Two organisations may both be
-- waiting for the same person, and that is the state this whole programme is
-- for.
--
-- ── the indexes ─────────────────────────────────────────────────────────
--
-- `invitations_outstanding` is `(org_id, lower(email))` over the rows that
-- are still live, and it is unique. Inviting the same address twice refreshes
-- the offer rather than making a second one — `Invitations::invite` is an
-- upsert that names this index — so an organisation's outstanding list is one
-- row per address by construction rather than by a `DISTINCT` somebody has to
-- remember. `lower(email)` because an address is matched case-insensitively
-- everywhere else here: `users_by_email` is `lower(email)` and
-- `accounts::prove_email` compares `lower(email) = lower($2)`.
--
-- An invitation that has expired is still in the index, because a partial
-- index predicate has to be immutable and `now()` is not. That is fine and it
-- is the reason the upsert exists: re-inviting an address whose last offer ran
-- out updates that row rather than being refused by it.
--
-- `invitations_by_address` is the other direction — *which organisations are
-- waiting for this address* — and it is the one `complete_for` reads, once,
-- in the transaction that proves an address. It carries no organisation
-- deliberately: the question is about a person, which is the fourth shape in
-- `docs/org-scoping.md`, and the statement that asks it is on
-- `isolation::rls::DELIBERATELY_UNGUARDED` with that reason.
--
-- ── row-level security ──────────────────────────────────────────────────
--
-- Written here rather than left to `20261206120000_row_level_security.sql`,
-- which chose its tables from the catalogue at the moment it ran and cannot
-- know about this one. The policy text is character-for-character that file's,
-- `nullif` included: a connection that skipped the preamble must see nothing,
-- and `SET LOCAL` of a custom setting reverts to the empty string rather than
-- unsetting it. `20261208120000_memberships.sql` does the same, for the same
-- reason, and `isolation::rls::every_org_bearing_table_is_under_a_policy` is
-- the test that would otherwise have caught the omission.
--
-- ── what this locks ─────────────────────────────────────────────────────
--
-- `ShareRowExclusiveLock` on `organizations`, on `principals` and on `users`,
-- for the three foreign keys, held to the commit of this file. It conflicts
-- with `RowExclusiveLock`, so ordinary *writes* to those three wait; it does
-- not conflict with `AccessShareLock`, so **reads are never blocked**.
-- Everything else here is on a relation created by this same transaction,
-- which no other session can see or lock — the two indexes and the policy
-- included.
--
-- Nothing here reads a row. The table is empty by construction, so both index
-- builds scan nothing and the three foreign keys validate nothing. Measured on
-- PostgreSQL 17 against a fully migrated schema: **10 ms at a thousand users
-- and 38 ms at a million** (9.6/10.0/11.7 ms and 33.7/41.5/45.4 ms over three
-- runs each).
--
-- **The figure does grow with the row count, and the first draft of this
-- comment said it would not.** That was the natural guess for a file that
-- scans nothing, and it is wrong for the reason M3b's audit records: a
-- thousand-fold more rows costs about four times the time, in catalogue work
-- and the invalidation that follows it rather than in any scan. The numbers
-- above replaced invented ones after the measurement, which is the only
-- reason this paragraph exists.
--
-- **What it waits for is other people's transactions, and reads do not
-- wait.** Measured against a writer holding an open transaction on `users`
-- for six seconds: this file waited 5.02 s and then applied, and a `SELECT`
-- on `users` taken one second into that wait returned in 3.1 ms.
--
-- **Can it refuse?** One way: the `lock_timeout` running out thirty times
-- over, which is `20261205130210`'s shape for `20261205130210`'s reason — a
-- waiting lock request is not passive, and anything conflicting with it queues
-- behind it too. There is no gate, no count, and no constraint validated
-- against existing rows, so there is nothing an installation's *data* can make
-- untrue. When it does give up, nothing has been applied: sqlx leaves the
-- version unrecorded and the next start of the control plane tries again.
--
-- **May it share a transaction?** With itself, and it must — the indexes and
-- the policy all name the table the first statement creates. There is nothing
-- else in this release for it to share one with.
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
            create table invitations (
                id          text primary key,
                org_id      text not null references organizations(id) on delete cascade,

                -- As it was typed. Matched case-insensitively through
                -- `lower(email)` in both indexes and in every statement, and
                -- kept verbatim so that what an administrator sees in the
                -- outstanding list is what they entered.
                email       text not null,

                -- `admin` or `member`, the same two values `memberships.role`
                -- holds, and copied onto the membership when this completes.
                -- No `check` here, matching `memberships.role`, which has
                -- none: a narrower constraint than the column it feeds would
                -- refuse a value the product can already store.
                role        text not null,

                -- Who invited them. `set null` rather than cascade, for
                -- `auth_policy.updated_by`'s reason: an administrator leaving
                -- must not take the record of what they did with them.
                invited_by  text references principals(id) on delete set null,
                created_at  timestamptz not null default now(),

                -- Written once, by the invitation. Nothing updates it.
                expires_at  timestamptz not null,

                -- When it became a membership, and on which account. Both
                -- written by `complete_for`, in the transaction that proves
                -- the address.
                accepted_at timestamptz,
                accepted_by text references users(id) on delete set null,

                -- When an administrator withdrew it.
                revoked_at  timestamptz
            );

            -- One live offer per address per organisation. See above for why
            -- an expired row is still in here.
            create unique index invitations_outstanding
                on invitations (org_id, lower(email))
             where accepted_at is null and revoked_at is null;

            -- Which organisations are waiting for this address.
            create index invitations_by_address
                on invitations (lower(email))
             where accepted_at is null and revoked_at is null;

            alter table invitations enable row level security;
            create policy org_isolation on invitations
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
        message = 'Could not get a lock on organizations, principals and users within '
               || '90 seconds. The invitations table was not created and nothing was changed.',
        hint = 'Something is holding a long transaction on one of those three tables. '
            || 'End it, or restart the control plane to try again.';
end
$$;
