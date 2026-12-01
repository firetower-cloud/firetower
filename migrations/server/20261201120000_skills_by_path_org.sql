-- `skills_by_path` was unique on `path` alone. Its neighbour was not.
--
-- Three lines apart in `20261004120000_skills.sql`:
--
--     create unique index skills_by_path on skills (path);
--     create unique index skills_slug    on skills (org_id, slug);
--
-- The second carries the organisation and the first does not, which is how
-- this reads as an omission rather than a decision — nothing distinguishes a
-- skill's path from its slug in a way that would make one global and the
-- other not. `skills_one_name_per_owner` is `(org_id, subpath(path, 0, 2),
-- name)`, so even the index built *on this column* already scopes it.
--
-- Today it is correct, because there is one organisation and `path` is
-- therefore unique anyway. With two, both creating a skill at the same path
-- collide — and a path is `u/<slug>/<skill>`, where `<slug>` is unique per
-- organisation (`principals_by_slug`), so two organisations each with a
-- `kevin` who writes a `deploy` skill is the collision. Not an exotic case:
-- the first two customers with a common first name.
--
-- **Widening a unique index cannot introduce a conflict.** Anything unique on
-- `path` is still unique on `(org_id, path)`, so no existing row can fail
-- this and nothing is rewritten. The skills themselves are untouched.
--
-- Not concurrent, deliberately. `create index concurrently` cannot run inside
-- a transaction, and sqlx runs each migration in one — so making this
-- concurrent would mean giving up the rollback. `skills` is a small table
-- (one row per skill per install, not per use), so the lock is milliseconds.
-- The busy tables that would need the concurrent treatment are the ones C0 is
-- being asked about, and none of them is this.
drop index skills_by_path;
create unique index skills_by_path on skills (org_id, path);

comment on index skills_by_path is
  'One skill per path per organisation. Widened from `path` alone — see the GiST index beside it, which is a tree-query index and deliberately not touched.';
