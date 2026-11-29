-- What this organisation requires of its people, as the administrator set it.
--
-- `docs/cloud-auth/architecture.md` splits configuration in two and this is
-- the second half. **Plumbing** is the operator's — SMTP credentials, an OAuth
-- client, the public base URL — and changes when the deployment changes.
-- **Policy** is the administrator's: which ways in are permitted, which email
-- domains may join by Google, how long a session lasts. It changes when the
-- company's security posture changes, and the person who changes it has no
-- shell and should not need one.
--
-- Until now there was nowhere to put it. `auth::load()` read three environment
-- variables once, at start-up, into an immutable value — so every way in that
-- is not `password` or `open` was invisible to the door, and
-- `desktop/src/ui/config/Deployment.tsx` could only *read back* the policy and
-- say where an operator goes to change it. This is the table that ends that.
--
-- ## A singleton, like `installation`
--
-- One policy per Firetower rather than one per organisation. An installation
-- *is* one organisation — `installation` is itself a singleton holding the
-- `org_id` — and a hosted deployment is one isolated container per customer,
-- so there is no second tenant here to hold a second policy for. Keyed the
-- same way `installation` is, with the same `check` that stops a second row
-- existing at all rather than leaving it to whoever writes the next `insert`.
--
-- ## Nothing here is the operator's floor
--
-- **The floor is not stored.** `FIRETOWER_AUTH_METHODS` names what the
-- operator permits, the administrator chooses within it, and the effective
-- policy is the intersection — computed server-side on every evaluation and
-- never folded into this row. A floor written into storage would survive a
-- restart that removed it from the environment, which is the failure that
-- ordering exists to prevent. See `crate::auth::policy::effective`.
--
-- **And it is an allowlist rather than a count.** An earlier draft of the
-- architecture had `FIRETOWER_AUTH_MIN_FACTORS`, so there is deliberately no
-- `min_factors` column: two mechanisms for one constraint is two places for
-- them to disagree, and a count cannot express *a password, but not on its
-- own* — which is the only thing an operator actually wants to forbid.

create table auth_policy (
    singleton            boolean primary key default true check (singleton),

    -- Which ways in the administrator permits, by name.
    --
    -- **A way is a whole sequence, not a method.** `'password+code'` is one
    -- entry meaning *a password, then a code emailed to the address on the
    -- account*; it is not `'password'` or `'code'`, and storing it as two
    -- entries is exactly the misreading this spelling exists to make
    -- impossible. `crate::auth::policy::Way` is the only thing that writes or
    -- parses these, and it round-trips the whole sequence as one token.
    --
    -- **Null is not "nothing permitted" — it is "no narrowing".** A row that
    -- nobody has written yet accepts whatever the operator permits, which is
    -- what makes a freshly provisioned hosted container usable before its
    -- administrator has opened a single screen. Where the operator permits
    -- nothing in particular either, the answer is today's behaviour:
    -- password, exactly as every installation before this migration.
    --
    -- A name this build does not know is skipped and said out loud rather
    -- than refused, following `providers::Connections::reload` — refusing to
    -- start would make a downgrade unrecoverable for somebody who had turned
    -- on a way in a later version offered.
    ways                 text[],

    -- Whether an address has to have been proven before it is signed in with.
    --
    -- Read by the sign-in sequence rather than here. Stored now because it is
    -- policy and this is where policy lives; a column added later would be a
    -- second migration for one boolean.
    require_proven_email boolean not null default false,

    -- Which email domains may get an account by signing in with Google, with
    -- no invitation. Empty means none, which is the safe answer for an
    -- installation that has not thought about it.
    google_domains       text[] not null default '{}',

    -- How long a session lasts, in hours. Null means `SESSION_LIFETIME` —
    -- what every installation has today.
    --
    -- **Stored and not yet read.** Honouring it needs the sliding expiry in
    -- `accounts::session_user` decided as well as the lifetime at
    -- `open_session`, and a setting honoured in one of those two and not the
    -- other is worse than one that is not offered: shortening it would give a
    -- short session that slid back out to thirty days on its first request.
    -- The column is here because the row is being created once; the control
    -- is not drawn until the behaviour is whole.
    session_hours        integer check (session_hours is null or session_hours > 0),

    -- Who last wrote it, and when. `set null` rather than cascade: an
    -- administrator leaving must not take the record of what they changed with
    -- them.
    updated_by           text references principals(id) on delete set null,
    updated_at           timestamptz
);

-- The row exists from the first boot rather than from the first write, for the
-- same reason `installation`'s does: everything that reads policy would
-- otherwise have to carry a "no row yet" branch that means exactly what the
-- seeded row already means.
insert into auth_policy (singleton) values (true);
