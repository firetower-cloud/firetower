-- An opinion per way in, rather than one exclusive set.
--
-- `20261129120000_auth_policy` stored `ways` as *the* permitted set, with null
-- meaning "no narrowing". **QA found that shape is unsafe to write from a
-- client**, and the reason generalises past the screen that hit it.
--
-- The `Sign-in` pane is shown the **effective** policy — the administrator's
-- choice already narrowed by `FIRETOWER_AUTH_METHODS`. With a whole-set write,
-- changing one row sent that narrowed list back as the new stored set, so
-- toggling Google on a deployment whose operator forbids a bare password
-- deleted `password` from storage. Invisible until the variable left the
-- container, at which point the administrator's choice had silently become the
-- operator's floor — which is the exact failure the never-fold-the-floor
-- ordering exists to prevent, arriving through the client instead of the
-- handler.
--
-- Correcting the pane would have fixed that screen. **This makes the class
-- unrepresentable instead**: an opinion is recorded per way, a write names only
-- the ways it means, and a client that cannot see a way cannot touch it. There
-- is no longer a whole value for a partially-informed caller to send.
--
-- ## Three states per way, and the third is the useful one
--
-- | | |
-- |---|---|
-- | in `ways` | the administrator permits it |
-- | in `ways_forbidden` | the administrator forbids it |
-- | in neither | **no opinion**, so the default decides |
--
-- The default is what makes both deployment shapes work from a cold start,
-- and it depends on whether the operator named an allowlist at all:
--
-- * **No allowlist** — `password`, and nothing else. Exactly what every
--   installation did before any of this existed.
-- * **An allowlist** — whatever it permits. A freshly provisioned hosted
--   container is signed into before its administrator has opened a screen,
--   without that default ever being written down here.
--
-- See `crate::auth::policy::effective`, which is the only thing that reads it.
--
-- ## The conversion keeps what the old rows meant
--
-- A non-null `ways` meant *exactly these and no others*, so it becomes those
-- permitted and the rest forbidden. A null meant *no opinion about anything*,
-- which is now two empty arrays — so the column stops being nullable and the
-- "no row written yet" branch stops needing a third spelling.

alter table auth_policy add column ways_forbidden text[] not null default '{}';

-- Before `ways` loses its nulls below, while the old meaning is still legible.
update auth_policy
   set ways_forbidden = array(
           select w
             from unnest(array['password', 'password+code', 'google']) as w
            where not (w = any(ways))
       )
 where ways is not null;

update auth_policy set ways = '{}' where ways is null;
alter table auth_policy alter column ways set default '{}';
alter table auth_policy alter column ways set not null;

comment on column auth_policy.ways is
    'Ways in the administrator has permitted, by name. A way in neither this '
    'nor ways_forbidden has no opinion recorded and falls to the default.';
comment on column auth_policy.ways_forbidden is
    'Ways in the administrator has forbidden, by name. Kept apart from ways so '
    'that a write naming one way cannot disturb another.';
