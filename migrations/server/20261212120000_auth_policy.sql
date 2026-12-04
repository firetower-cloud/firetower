-- What this Firetower asks of somebody signing in, as the administrator set it.
--
-- Configuration splits in two and this is the second half. **Plumbing** is the
-- operator's — SMTP credentials, an OAuth client, the public base URL — and
-- changes when the deployment changes. **Policy** is the administrator's:
-- which ways in are permitted, which email domains may join by Google, whether
-- an address has to have been proven. It changes when the company's security
-- posture changes, and the person who changes it has no shell and should not
-- need one.
--
-- Until now there was nowhere to put it. Everything about authentication was
-- read from three environment variables once, at start-up, into an immutable
-- value — so any way in that is not `password` or `open` was invisible to the
-- door. `crate::auth::policy` is the module that ends that.
--
-- ## A singleton, like `installation`
--
-- One policy per Firetower rather than one per organisation. `installation` is
-- itself a singleton holding the `org_id`, and a hosted deployment is one
-- isolated container per customer, so there is no second tenant here to hold a
-- second policy for. Keyed the same way `installation` is, with the same
-- `check` that stops a second row existing at all rather than leaving it to
-- whoever writes the next `insert`.
--
-- It carries no `org_id` and gets no `org_isolation` policy for that reason —
-- the column is what the row-level-security loop selects on. See
-- `isolation::inventory::UNREACHED`, where it sits beside `mail_settings` with
-- the same argument: one door lets everybody into one installation, so an
-- organisation here would be a column that is always the same value.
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
-- **And it is an allowlist rather than a count.** There is deliberately no
-- `min_factors` column: two mechanisms for one constraint is two places for
-- them to disagree, and a count cannot express *a password, but not on its
-- own* — which is the only thing an operator actually wants to forbid.
--
-- ## A trusted proxy is not in here
--
-- `FIRETOWER_TRUSTED_PROXY_HEADER` is a second answer to "how do I get in",
-- not one of these. A request it identifies opens no session and walks no
-- sequence, so nothing in this row can permit or forbid it and nothing in it
-- is consulted on that path. `/bootstrap` reports `proxy` beside the ways,
-- which is what it has always done.
--
-- ## What an installation that upgrades sees
--
-- **Nothing.** The row is seeded with two empty arrays, which is *no opinion
-- about anything*, and with no `FIRETOWER_AUTH_METHODS` in the environment the
-- default for a way nobody has an opinion about is `password` and nothing
-- else. That is exactly what every installation before this migration did.
-- `upgrade::an_installation_that_configures_nothing_signs_in_as_it_did` is
-- that claim applied to a database with history rather than to a fresh one.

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
    -- A name this build does not know is skipped and said out loud rather
    -- than refused, following `providers::Connections::reload` — refusing to
    -- start would make a downgrade unrecoverable for somebody who had turned
    -- on a way a later version offered.
    ways                 text[] not null default '{}',

    -- Which ways in the administrator forbids, by name.
    --
    -- **Kept apart from `ways` rather than inferred from its absence, and the
    -- third state is the useful one:**
    --
    -- | | |
    -- |---|---|
    -- | in `ways` | the administrator permits it |
    -- | in `ways_forbidden` | the administrator forbids it |
    -- | in neither | **no opinion**, so the default decides |
    --
    -- One exclusive set was the first shape and it is unsafe to write from a
    -- client. The Sign-in pane is shown the **effective** policy — the
    -- administrator's choice already narrowed by `FIRETOWER_AUTH_METHODS` — so
    -- a whole-set write sends that narrowed list back as the new stored set:
    -- toggling Google on a deployment whose operator forbids a bare password
    -- would delete `password` from storage, invisibly, until the variable left
    -- the container. That is the exact failure the never-fold-the-floor
    -- ordering exists to prevent, arriving through the client instead of the
    -- handler.
    --
    -- Two columns make the class unrepresentable instead of correcting one
    -- screen: a write names only the ways it means, and a client that cannot
    -- see a way cannot touch it.
    --
    -- The default a way with no opinion falls to turns on whether the operator
    -- named an allowlist at all, which is what makes both deployment shapes
    -- work from a cold start:
    --
    --   * **No allowlist** — `password`, and nothing else. Exactly what every
    --     installation did before any of this existed.
    --   * **An allowlist** — whatever it permits. A freshly provisioned hosted
    --     container is signed into before its administrator has opened a
    --     screen, without that default ever being written down here.
    ways_forbidden       text[] not null default '{}',

    -- Whether every way in has to prove the address on the account.
    --
    -- **A constraint on the policy, not a gate on a person**, and the
    -- difference is the whole of why it is safe to switch on. Nothing in
    -- Firetower has ever proven an address, so a check at the door would fail
    -- for every account at the moment this is first set — including the
    -- administrator who set it, with the remedy on the far side of the door.
    -- Instead `api::auth::change_sign_in_policy` refuses to store `true` while
    -- a way that cannot prove an address is standing. What is left is
    -- self-discharging: the standing ways prove as they work, so everybody
    -- becomes proven on their next sign-in and nobody is ever refused for not
    -- being proven yet.
    --
    -- The fact itself is `users.email_proven_at`, added by the migration after
    -- this one, and that column is what a later ticket reads to decide whether
    -- an invitation may follow an address.
    require_proven_email boolean not null default false,

    -- Which email domains may get an account by signing in with Google, with
    -- no invitation. Empty means none, which is the safe answer for an
    -- installation that has not thought about it.
    --
    -- **Stored and not yet read**, like `session_hours` below, because Google
    -- is modelled here and wired by the ticket after this one. There is no
    -- OIDC exchange in this build, so nothing can reach the question.
    google_domains       text[] not null default '{}',

    -- How long a session lasts, in hours. Null means the built-in lifetime —
    -- what every installation has today.
    --
    -- **Stored and not yet read.** Honouring it needs the sliding expiry in
    -- `accounts::session_holder` decided as well as the lifetime at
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
-- seeded row already means. `SignIn::read` keeps that branch anyway, answering
-- the same default, because a database somebody has edited is not a thing to
-- fail on.
insert into auth_policy (singleton) values (true);
