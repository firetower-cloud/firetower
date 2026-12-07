-- **An account remembers that it once had a password, and cannot forget.**
--
-- This is the whole safety property of the code-first first sign-in, and it
-- is here rather than in a handler because a handler is a thing somebody can
-- forget to call.
--
-- ## What the new way in needs, and what it would cost to get it wrong
--
-- `Way::CodeThenPassword` lets somebody who has **never had a password**
-- type their address, receive a code, and choose one. It is how an invited
-- account gets in without an administrator reading a generated password down
-- a chat window, and the first step of it is a code — which every other way
-- in this product refuses to allow, for the reason
-- `auth::policy::Step::Code` states at length.
--
-- The exception is sound for exactly one reason: **there is no weaker
-- credential to protect**, because the account has none. The moment an
-- account has a password, mailbox access would be account takeover, and that
-- is strictly worse than the hand-over this replaces. So the gate is not
-- "has no password right now" but "**has never had one**", and those two
-- differ precisely where it matters: an administrator clearing or resetting
-- a password must not reopen the door.
--
-- ## Why a column and a trigger rather than a rule
--
-- A convention in a doc comment has failed in this repository often enough
-- that the house answer is to make the wrong thing refuse rather than to
-- make it discouraged — `Org` and `AppState::acting_in` are both that shape.
-- So:
--
-- * **`has_had_a_password` is false only on a row that has never had one.**
--   Any statement anywhere that writes a `password_hash` sets it, because
--   the trigger below does it rather than the caller;
-- * **it never goes back to false.** The trigger raises, so
--   `UPDATE users SET has_had_a_password = false` is a database error
--   whoever runs it — the product, a migration, an administrator in `psql`;
-- * **a row with a password always has it set**, which is the check
--   constraint. Drop the trigger and writes start failing rather than
--   silently arriving with the door open.
--
-- The two together mean the column cannot disagree with the hash beside it
-- in either direction, and that the one transition it allows — *never had
-- one* to *has had one* — is the only one that exists.
--
-- `accounts::set_first_password` still writes `WHERE NOT has_had_a_password`
-- in its own statement, and that is not belt and braces: it is how the race
-- between two people walking the way at once, or an administrator resetting
-- a password while somebody is reading their code, resolves without either
-- of them being told something untrue.
--
-- ## A boolean that defaults to shut, and not a nullable `*_at`
--
-- Everything else in this schema that records whether something has happened
-- is a nullable timestamp — `email_proven_at`, `accepted_at`, `revoked_at`,
-- `retired_at` — and `20261214120000_invitations.sql` argues for that shape
-- at length: it records *when* as well as *whether*, it cannot hold a value
-- the product does not understand, and a partial index can be written over
-- it. This column goes the other way deliberately, so the disagreement is
-- written down rather than read as carelessness.
--
-- **The first draft was `password_set_at timestamptz`, and its default was
-- the unsafe direction.** Null means *never had a password*, which means
-- *this door is open*. So a row that reaches the table without the column
-- being thought about — a backfill somebody forgets, an `INSERT` written
-- against an older mental model, a restore from a dump taken mid-upgrade —
-- is a row the code-first sign-in will let somebody walk into. The whole
-- risk of this ticket sits on a value nobody set.
--
-- `boolean not null default true` inverts that. There is no null state to
-- forget, the default is *has had a password*, and **every way of omitting
-- the column lands on the door being shut**. Being wrong that way round
-- costs somebody a sign-in and a support request; being wrong the other way
-- round is account takeover for everybody who can read a mailbox.
--
-- It also deletes the backfill, and with it the most expensive statement in
-- the programme — see the measurements below.
--
-- What it gives up is *when*. Nothing reads that: the question asked at the
-- door is whether, and the audit of password changes is the `users` row's
-- history rather than this column. If a later ticket wants the date it can
-- add one beside this, which is additive and cheap; it cannot add safety to
-- a null that has already been read as permission.
--
-- ## `password_hash` becomes nullable, which is the expand half
--
-- It has been `not null` since the first migration, because until now every
-- account was created with a password — the invited ones with a temporary
-- one that an administrator had to pass on by hand. That hand-over is what
-- this release removes, so an invited account is now created with **no
-- password at all** and chooses its own.
--
-- The column therefore changes meaning: *always a hash* becomes *a hash, or
-- null for an account that has not chosen one*. Nothing contracts here — no
-- row loses a value and no statement stops working — and the one reader in
-- the crate (`accounts::password_opens`) reads it as `Option<String>` and
-- refuses a sign-in on a null, in the same equal-time arm a username that
-- does not exist already lands in.
--
-- An installation that takes this release and never invites anybody has no
-- row with a null hash, and never will.
--
-- ## What an installation that upgrades sees
--
-- **Nothing**, which is the standing acceptance criterion. Every account on
-- every installation that exists today has a password; every one of their
-- rows takes `true` from the default, and the new door is shut for every one
-- of them from the moment this file commits. There is no window: the column
-- and the trigger that enforces it are written in the same transaction, and
-- the code that can walk the new way ships in the same release.
--
-- Nobody is signed out, no session is touched, no role changes, and no
-- existing statement behaves differently.
--
-- `upgrade::an_upgrade_shuts_the_code_first_door_on_every_account_that_has_a_password`
-- is that claim driven against a database seeded before the programme.
--
-- ## The constraint is validated here, and `NOT VALID` would be the disaster
--
-- `20261205130210` and `20261205130220` add `CHECK … NOT VALID` and validate
-- it two files later, and that is right **there**: `events` and
-- `agent_lines` are the two tables in this schema with hundreds of millions
-- of rows, and the point of splitting it is to keep `ACCESS EXCLUSIVE` off
-- them while the scan runs.
--
-- Copying that shape here would be a constraint that is **not checked
-- against the rows that are already there**, in the one file whose whole job
-- is to be true of the rows that are already there. It is validated, in this
-- transaction, over a table small enough to afford it — 76 ms at a million
-- accounts, which is most of what this file costs.
--
-- ## The lock, and the measurements
--
-- `ACCESS EXCLUSIVE` on `users`, held to the commit of this file. Three of
-- the four statements want it — the `ADD COLUMN`, the `DROP NOT NULL` and
-- the `ADD CONSTRAINT` — and `CREATE TRIGGER` takes `SHARE ROW EXCLUSIVE`,
-- which this transaction already holds something stronger than. So **reads
-- do wait here**, unlike `20261208120100`, and that is the one way this file
-- is more expensive than its neighbours. The wait to get *in* is bounded by
-- the `lock_timeout` below; the wait once it is in is the figure here.
--
-- Measured on PostgreSQL 17.11 against a fully migrated schema, three runs
-- each, whole file:
--
--     1,000 rows       4.1 ms, 3.6 ms, 14.5 ms
--     1,000,000 rows   63 ms, 97 ms, 67 ms
--
-- It grows with the row count, and almost all of it is one statement. Per
-- statement at a million rows:
--
--     alter table … add column has_had_a_password    3.8 ms
--     alter column password_hash drop not null       0.5 ms
--     alter table … add constraint … check (…)      76.3 ms
--
-- `ADD COLUMN` does not depend on the row count, because a `not null` column
-- with a **non-volatile** default is catalogue-only on PostgreSQL 11 and
-- later — the value is recorded once in `pg_attribute.attmissingval` and no
-- row is touched. The constraint is the only statement here that reads
-- anything, and a sequential scan of a narrow table is what it costs.
--
-- **The first draft of this file was `password_set_at timestamptz` with
-- `UPDATE users SET password_set_at = created_at` behind it, and that
-- statement alone measured 15.9 s at a million rows** — a full table
-- rewrite, two hundred times the cost of everything in this file put
-- together, and it left the table at twice its size until a vacuum caught
-- up, which is why the constraint scan after it measured 435 ms rather than
-- the 76 ms it costs here. The figure is kept because it is the other half
-- of the argument above: the shape that defaulted to the door being open was
-- also the shape that cost sixteen seconds of `ACCESS EXCLUSIVE` on the
-- table every authenticated request reads.
--
-- **Can it refuse?** Two ways, and neither can be caused by an
-- installation's data:
--
-- * the `lock_timeout` running out thirty times over, which is
--   `20261205130210`'s shape for its reason. Nothing is applied, sqlx leaves
--   the version unrecorded, and the next start of the control plane retries;
-- * the check constraint, if a row held a `password_hash` and a false
--   `has_had_a_password`. The default three statements earlier is what makes
--   that unreachable: the column is `not null` and every existing row takes
--   `true`.
--
-- **May it share a transaction?** With itself, and it must: the constraint
-- needs the column, and the trigger and the constraint are two halves of one
-- claim. Nothing else in this release touches `users`.

-- Outside the retry loop below: creating a function locks nothing on
-- `users`, and `20261208120100_memberships_mirrored.sql` puts its function
-- here for the same reason. It is still rolled back with the file if the
-- loop gives up, because sqlx runs the whole of it in one transaction.
create or replace function ft_a_password_is_remembered() returns trigger
language plpgsql
as $ft$
begin
    -- **The refusal comes first, and the order is load-bearing.** The line
    -- below would otherwise set the column back out of `new.password_hash`
    -- and this branch would never fire on the one statement it is for —
    -- a one-way column that quietly repaired itself instead of refusing,
    -- which is a convention again.
    if tg_op = 'UPDATE' and old.has_had_a_password and not new.has_had_a_password then
        raise exception using
            errcode = 'integrity_constraint_violation',
            message = 'users.has_had_a_password records that this account has had a '
                   || 'password and cannot be unset. Nothing was changed.',
            hint = 'The first sign-in that starts with an emailed code is only for an '
                || 'account that has never had a password. Unsetting this would reopen '
                || 'it for an account that has, which is mailbox access becoming '
                || 'account takeover. Use POST /api/v1/users/{id}/password instead.';
    end if;

    -- Every path that writes a hash shuts the door, including ones written
    -- after this file. There is no `is null` guard on this: setting it when
    -- it is already set is free, and a guard would be a second condition
    -- that has to stay correct.
    if new.password_hash is not null then
        new.has_had_a_password := true;
    end if;

    return new;
end
$ft$;

do $$
declare
    attempts int := 0;
begin
    -- Set outside the loop deliberately: a `set local` inside the block
    -- below would be rolled back along with the subtransaction on every
    -- failed attempt, and every attempt after the first would wait for ever.
    set local lock_timeout = '2s';
    loop
        begin
            -- **`default true` is the whole upgrade story.** Every account
            -- that exists has a password, so every existing row takes it and
            -- the new door is shut for all of them. A non-volatile default
            -- on 11+ is recorded once and rewrites nothing.
            alter table users
                add column has_had_a_password boolean not null default true;

            -- An invited account now has no password until it chooses one.
            alter table users alter column password_hash drop not null;

            -- `create or replace trigger` rather than `create trigger`:
            -- available from PostgreSQL 14, idempotent across a retry
            -- without an `if exists` lookup that would be a second place the
            -- name is written.
            create or replace trigger users_a_password_is_remembered
                before insert or update on users
                for each row execute function ft_a_password_is_remembered();

            -- The other half of the claim. The trigger says a password shuts
            -- the door; this says a row cannot hold one with the door open,
            -- so removing the trigger makes writes fail rather than making
            -- them silently wrong. Validated here — see above.
            alter table users add constraint users_with_a_password_have_had_one
                check (password_hash is null or has_had_a_password);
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
        message = 'Could not get a lock on users within 90 seconds. The column that '
               || 'records whether an account has ever had a password was not added '
               || 'and nothing was changed.',
        hint = 'Something is holding a long transaction on users. End it, or restart '
            || 'the control plane to try again.';
end
$$;

comment on column users.has_had_a_password is
    'Whether this account has ever had a password. False only on an account that '
    'never has, which is the only kind that may sign in for the first time with an '
    'emailed code. Set by a trigger on any write of password_hash, and refused back '
    'to false. Defaults to true, so an account nobody thought about is shut out '
    'rather than let in.';
