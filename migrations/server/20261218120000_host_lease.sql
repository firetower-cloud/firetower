-- A machine can now be one somebody is renting.
--
-- Firetower Cloud stands a machine up, injects Firetower's public key and
-- hands back an address; from there the machine goes through the ordinary
-- add-a-machine flow — ssh in, run the installer, register a worker. So a
-- rented machine is an ordinary `server` host, and the lease is one extra
-- fact beside it: what it is, where it is, and what releasing it would do.
--
-- **Nullable, no default beyond NULL, and no backfill.** Every row that
-- exists stays `lease is null`, which is what a machine somebody added
-- themselves means and what every machine in every self-hosted installation
-- means. Nothing reads this column to decide how to reach a host — see
-- `ft_core::lease` for why a lease is beside `compute` rather than a variant
-- of it — so a null here cannot change how anything connects.
--
-- `jsonb`, like `compute`, `diagnosis` and `docker` beside it. The shape is
-- `ft_core::lease::Lease` and it is read with `serde_json`: a column per
-- field would be five columns that are null on every row in almost every
-- installation, and the lease is read and written whole or not at all.
--
-- Unlike `diagnosis` and `docker`, a lease that will not parse is **not**
-- discarded. Those two are measurements that the next handshake replaces, so
-- dropping one costs a round trip. A lease is a thing somebody is paying for,
-- and the only copy of its reference is in here — a build that quietly
-- forgot one would leave a machine running with nothing in the interface
-- able to release it. `host_from_row` therefore fails the row, which is the
-- existing behaviour for `compute`, and `skip_unreadable_host` leaves that
-- one host out of the fleet with a line in the log saying so. Nothing is
-- deleted.
alter table hosts add column lease jsonb;

comment on column hosts.lease is
    'Set only on a machine rented through Firetower Cloud. Null on every '
    'machine somebody added themselves, which is every machine in a '
    'self-hosted installation. Shape: ft_core::lease::Lease.';
