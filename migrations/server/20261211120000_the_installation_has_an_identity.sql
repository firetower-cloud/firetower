-- The installation gets an identity of its own, independent of any
-- organisation.
--
-- `/bootstrap` has answered `serverId: installation.org_id` since the first
-- release — the id of the organisation this Firetower was seeded with. It is
-- unique, it is stable, and it answered *which Firetower is this* correctly
-- for exactly as long as an installation had exactly one organisation. The
-- moment one has two, "which Firetower am I connected to" and "which
-- organisation am I looking at" are different questions with one value
-- between them, and a client that files its token, its cache or its registry
-- row under that value is filing it under an answer to the wrong one.
--
-- So the installation is given an id that belongs to it and to nothing else.
-- It is deliberately **not derived** from the organisation: derivation is how
-- the two got confused in the first place, and a value computed from
-- `org_id` would move the day somebody decides the seed organisation can be
-- renamed, merged or removed.
--
-- `serverId` is untouched and keeps returning `org_id`. The API is
-- additive-only and a client out there is keying local state on it; what it
-- gains is a deprecation in its documentation and a field to move to.
--
-- ── the value ───────────────────────────────────────────────────────────
--
-- `ft_` and 32 hex characters. Not a ULID, which is what `ft_core::ids`
-- mints everywhere else, and the reason is that this id has to be made in
-- two places — here, for every installation that already exists, and by the
-- column default, for every one that does not yet. A migration cannot call
-- Rust, so a ULID here would mean two generators for one identifier, which
-- is how formats drift. One generator, in SQL, and `gen_random_uuid()` is
-- built in from Postgres 13.
--
-- The prefix is the only part anybody reads: it is what tells somebody
-- looking at a log line, a support ticket or a keychain entry that this is a
-- Firetower and not an organisation, which is the whole confusion being
-- undone.
--
-- ── no unique index ─────────────────────────────────────────────────────
--
-- `installation` is a singleton: `singleton boolean primary key default true
-- check (singleton)` allows exactly one row. A unique index here would
-- constrain a column that can never hold a second value. The uniqueness that
-- matters is **across installations**, which no index in one database can
-- enforce and 128 bits of randomness does.
--
-- ── three statements rather than one ────────────────────────────────────
--
-- `ADD COLUMN ... NOT NULL DEFAULT <volatile>` would do this in one, and its
-- behaviour — a rewrite, with the default evaluated per row — is correct but
-- is a property of the planner rather than of anything written down here.
-- Backfilling explicitly says what every existing row gets, which is one
-- row, with its own value.

alter table installation add column installation_id text;

update installation
   set installation_id = 'ft_' || replace(gen_random_uuid()::text, '-', '')
 where installation_id is null;

alter table installation
    alter column installation_id set default ('ft_' || replace(gen_random_uuid()::text, '-', '')),
    alter column installation_id set not null;
