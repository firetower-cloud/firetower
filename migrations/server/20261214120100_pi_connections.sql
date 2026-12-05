-- A pi account is a key, a gateway or a custom endpoint — not a subscription.
--
-- Every other harness authenticates as one account against one provider, so an
-- account row never had to say which provider it was for. pi's models span
-- providers, so it does: `provider` is pi's own provider id, and `base_url` is
-- where to reach it when that is not where pi would look.
--
-- The pair is also the whole of what kind of connection it is, which is why
-- there is no third column saying so. A provider pi ships, with no URL, is a
-- key; the same provider somewhere else is a gateway; a provider pi has never
-- heard of is a custom endpoint and cannot work without a URL.
alter table agent_accounts
    add column if not exists provider text,
    add column if not exists base_url text;

-- What a custom endpoint said it serves, read from its own `/models` when the
-- connection was made or last tested.
--
-- **Stored rather than asked per session.** A session start that depends on a
-- third party's endpoint answering is a session that fails for a reason nobody
-- can see; this way a connection that was working yesterday still starts today
-- and the staleness is visible on its row instead.
--
-- Only for a custom endpoint. A provider pi ships brings its own catalogue and
-- its own prices, and copying either here would be a second list to go stale.
-- Null means never asked; `[]` means asked and told nothing, which is a
-- finding rather than an error.
alter table agent_accounts
    add column if not exists models jsonb;

-- A connection is a key *at a place*, so the place is part of what makes two
-- of them the same.
--
-- `unique(user_id, kind, fingerprint)` is how a duplicate connection is
-- refused, and the fingerprint used to be a digest of the credential alone.
-- For every other harness that is right: one token is one account. For pi it
-- is not — the same key against OpenRouter and against a regional OpenRouter
-- endpoint are two connections somebody has a reason to hold at once, and they
-- would have collided here. Nothing in the schema changes; what changes is
-- what `connect` digests, which is `provider`, `base_url` and the secret
-- together for pi and the secret alone for everyone else.
--
-- Existing rows keep their fingerprints. Nothing re-digests, because a row
-- whose digest changed would read as a different connection and stop matching
-- the one that is already there.
comment on column agent_accounts.fingerprint is
    'Digest of what makes this connection distinct: the credential for most '
    'agents, and the provider, base URL and credential together for pi.';
