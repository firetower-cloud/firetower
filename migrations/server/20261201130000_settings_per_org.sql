-- Settings that belong to an organisation, separately from settings that
-- belong to the deployment.
--
-- `settings` is keyed on `key` alone. Its own comment notes that it holds the
-- OAuth client id, which registers the *application* — so with two
-- organisations, one would overwrite the other's git provider configuration.
--
-- **But not every setting is per-org, and the inventory came out mostly the
-- other way.** Blindly widening `settings` to `(org_id, key)` would have
-- created N copies of values that must agree, and made a tenant able to
-- change a property of somebody else's deployment. The four keys in use
-- today:
--
--   setup.completed     per organisation  — each one finishes its own setup
--   telemetry.enabled   the deployment    — the operator's choice, not a tenant's
--   telemetry.salt      the deployment    — one install, one anonymising salt;
--                                           per-org would report N installs
--   telemetry.courier   the deployment    — which desktop version last delivered
--
-- Three of four are properties of the installation. So rather than widen
-- `settings` and carve out exceptions — where the exception is invisible at
-- the call site and the next key added lands in whichever table the author
-- assumed — the two kinds get two tables, and which one you are writing to is
-- a different function name.
--
-- `settings` is therefore deliberately unchanged by this migration. It is now
-- *the deployment's* settings, and that is what its name means from here.

create table org_settings (
    org_id      text        not null references organizations(id) on delete cascade,
    key         text        not null,
    value       text        not null,
    updated_at  timestamptz not null default now(),
    primary key (org_id, key)
);

-- Move the one per-org key across, attributing it to the organisation this
-- installation was seeded with.
--
-- `cross join installation` rather than a subquery because there is exactly
-- one row: on an install that has not finished setting up there is none, the
-- join yields nothing, and there is correspondingly nothing to move.
insert into org_settings (org_id, key, value, updated_at)
select i.org_id, s.key, s.value, s.updated_at
from settings s
cross join installation i
where s.key = 'setup.completed';

delete from settings where key = 'setup.completed';
