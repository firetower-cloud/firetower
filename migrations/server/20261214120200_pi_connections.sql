-- A pi connection is a key, a gateway or a custom endpoint — not a plan.
--
-- Every other harness authenticates as one account against one provider, so an
-- account row never had to say which provider it was for. pi's models span
-- providers, so it does: `provider` is pi's own provider id, and `base_url` is
-- where to reach it when that is not where pi would look.
--
-- The pair is also the whole of what kind of connection it is, which is why
-- there is no third column saying so. A provider pi ships with and no URL is a
-- key; the same provider somewhere else is a gateway; a provider pi has never
-- heard of is a custom endpoint and is nothing without a URL.
--
-- `models` is what the connection's endpoint said it serves, read from its own
-- `/models` when the connection was made or last tested. **Stored rather than
-- asked per session**: a session start that waits on a third party's endpoint
-- fails for a reason nobody can see. Null means never asked; `[]` means asked
-- and told nothing, which is a finding rather than an error.
--
-- **Every connection with an address is asked, including a provider pi ships
-- with.** An earlier draft of this comment said nothing was stored for those,
-- on the reasoning that pi brings their catalogue and prices itself. pi does
-- bring the prices, and the catalogue is still needed here: a pi session has
-- to be given a model before it starts, and pi only lists its own once it is
-- running. So the model picker is drawn from this column for every kind of
-- connection, and `models_json` still writes the list into the file for a
-- custom endpoint alone, which is the part pi cannot supply.
--
-- What is *not* stored is a catalogue Firetower maintains. This is the
-- endpoint's own answer, read with that person's key, at the moment they
-- connected — see `ft_core::connections::PROVIDERS` for why the table beside
-- it is addresses and not models.
--
-- ── what this locks, and why the answer is not the usual one ────────────
--
-- Three `ADD COLUMN`, all nullable and none with a default, so every one is
-- **catalogue-only**: PostgreSQL writes the new attribute and does not rewrite
-- a single row. The lock is `ACCESS EXCLUSIVE` on `agent_accounts`, held for
-- microseconds.
--
-- **It is the wait that matters here, not the hold.** `agent_accounts` is on
-- the session-start path — `accounts::selected` and `agent_credential` read it
-- every time anything launches — so unlike a reporting table, a queued
-- `ACCESS EXCLUSIVE` does not merely delay this statement: every session start
-- queues behind it, because a lock request blocks the requests behind it even
-- while it waits. One long-running transaction holding `ACCESS SHARE` on this
-- table would stall every launch on the installation for as long as it ran.
--
-- So it takes the `lock_timeout` and retry shape `migrations/README.md`
-- records, rather than waiting indefinitely: two seconds a try, thirty tries,
-- and then a refusal that says what to do. An upgrade that cannot get the lock
-- is one an operator can retry in a quieter minute; an upgrade that silently
-- holds the queue open is an outage.
--
-- **Can it refuse?** Only by failing to get the lock, which is the message
-- below. No constraint is validated against existing rows, no column is set
-- `NOT NULL`, and nothing reads a column it cannot be sure of.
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
            alter table agent_accounts
                add column if not exists provider text,
                add column if not exists base_url text,
                add column if not exists models   jsonb;
            return;
        exception when lock_not_available then
            attempts := attempts + 1;
            exit when attempts >= 30;
            perform pg_sleep(1);
        end;
    end loop;

    raise exception using
        errcode = 'lock_not_available',
        message = 'agent_accounts could not be altered: something has held a '
                  'lock on it for a minute, and nothing was changed.',
        hint    = 'Find the transaction in pg_stat_activity. End it, or '
                  'restart the control plane to try again.';
end
$$;

-- A connection is a key *at a place*, so the place is part of what makes two
-- of them the same.
--
-- `unique(user_id, kind, fingerprint)` is how a duplicate connection is
-- refused, and the fingerprint used to be a digest of the credential alone.
-- For every other harness that is right: one token is one account. For pi it
-- is not — the same key against the public endpoint and against a regional one
-- are two connections somebody has a reason to hold at once, and they would
-- have collided here. Nothing in the schema changes; what changes is what
-- `connect` digests, which is `provider`, `base_url` and the secret together
-- for pi and the secret alone for everyone else.
--
-- Existing rows keep their fingerprints. Nothing re-digests, because a row
-- whose digest changed would read as a different connection and stop matching
-- the one that is already there.
comment on column agent_accounts.fingerprint is
    'Digest of what makes this connection distinct: the credential for most '
    'agents, and the provider, base URL and credential together for pi.';
