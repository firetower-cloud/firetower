# Working in this repository

[CONTRIBUTING.md](CONTRIBUTING.md) is the full version — the toolchain, the
dev loop, the database, the deployment. This is the short list of things that
are easy to get wrong.

## Your commit message is the release note

`main` is read by release-please: it decides the next version from the commits
and writes `CHANGELOG.md` from their subjects. Pull requests here are merged
with a **merge commit**, so every commit you write lands on `main` and every
one of them is read. The pull request's **title** is read too: a squash
merge takes it as the single commit's subject, and `commits.yml` checks it
for that reason — a prose title ships no release at all (#618).

So write [Conventional Commits], every commit, no exceptions:

```
feat(desktop): the profile editor's Skills section, three additive sources
fix(server): a child's hand-back that never arrived is held again
docs(mobile): say the ratio's real name, and retire "matched"
```

`feat` is a minor bump and `fix` a patch; `docs`, `test`, `refactor`, `chore`,
`ci`, `style` and `build` bump nothing and are the right answer when the change
is not one a user would read about. A branch whose subjects are prose — however
well written — ships no release at all, and the work is invisible until
somebody restates it by hand. `.github/workflows/commits.yml` fails a pull
request that carries one, so this is checked rather than hoped for.

Three packages version separately — `.`, `desktop` and `mobile` — and a commit
is attributed to one by **the files it touches**, not by its scope. See
`release-please-config.json`, and the Commit messages section of
CONTRIBUTING.md for the rest.

## A guard must not share a premise with the thing it guards

Before you write a check, a ratchet or a test whose job is to stop a class of
defect, ask **what would make this red?** If the answer is "nothing the
implementation could get wrong", it is not a guard.

The standing example is in this repository:
`isolation::rls::every_org_bearing_table_is_under_a_policy` selects its tables
with `a.attname = 'org_id'`, and the migration that creates those policies
selects its tables with `a.attname = 'org_id'`. The test cannot fail unless
the migration fails to do what it just did, and it was green over a live
cross-tenant write on a table that has no such column.
`docs/org-scoping.md` has the whole of it.

## Ask a guard for one good thing, not for the absence of the bad ones

The same question — *what would make this red?* — applied to how the
condition is **phrased** rather than to where it runs. A guard written as
*none of the bad things are here* is true by accident the moment a new kind
of thing appears, and the sets it is about are usually enums anybody can add
to. A guard written as *at least one good thing is here* cannot be widened
that way.

The standing example is `api::auth::change_sign_in_policy`. It has to refuse
a policy that would lock everybody out, and the first version asked *are all
the standing ways ones only a brand-new account can walk*. A review defeated
it by **permitting `google` as well**: Google is not one of those, so the
answer was false, the write was accepted, and the lockout landed anyway —
because `google` is modelled and unwired, so it stands without being
finishable and opens nobody's door. One extra word in the request.

It now asks for a good thing, and needs two properties of it rather than one:
at least one standing way that is **both** finishable on this deployment
**and** walkable by an account that has a password. Each half is held by its
own test, because a single test could not tell them apart —
`docs/first-signin.md` has the table.

## Before you push

```sh
just gen-check   # the contract and both clients match their sources
just test
```

`just gen-check` is the one that catches a change nobody ran `just gen` for,
which is most of the red builds on this repository. If you changed a Rust
handler, the committed `api/openapi.json` and each client's
`src/api/generated/` have to be what the generator now produces.

## What not to do

* **Don't edit `CHANGELOG.md`, `version.txt`, `.release-please-manifest.json`
  or the version in any `Cargo.toml`/`package.json`.** release-please owns all
  of them and its pull request will conflict with you.
* **Don't edit anything under `src/api/generated/`** in `desktop/` or `mobile/`
  by hand. Change the Rust handler and run `just gen`.
* **Don't push to `main`.** It is unprotected, which is not an invitation.

[Conventional Commits]: https://www.conventionalcommits.org
