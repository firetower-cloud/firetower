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

Two packages version separately — `.` and `mobile` — and a commit is
attributed to one by **the files it touches**, not by its scope. `desktop/src`
belongs to the root package, because the control plane compiles it into its
binary; `desktop/src-tauri` belongs to neither and cuts no release, because
nothing ships it. See `release-please-config.json`, and the Commit messages
section of CONTRIBUTING.md for the rest.

## Knowing is not enforcing

A thing can be known in a place where it does not act, and then its presence
is what stops anybody looking again. It happens in code (a comment that
records a hazard and prevents nothing), in instruments (a check that asks the
same question as the thing it checks), and in people (knowing a fact and then
building the tool that needed it without it). **Put the knowledge where it
acts, not where it reads** — a test instead of a comment, a probe instead of
a document. `docs/org-scoping.md` opens its principles with this, because
every one of them is an instance of it.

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

More corollaries of the same question, each paid for:

- **a negative assertion needs bait.** "They reach nothing" passes against a
  fixture holding nothing for them to reach. Plant the row the broken build
  would have returned;
- **ask a guard for one good thing, not for the absence of the bad ones.** A
  condition written as *none of the bad things are here* becomes true by
  accident the moment a new kind of thing appears, and the sets it is about
  are usually enums anybody can add to. `api::auth::change_sign_in_policy`
  asked *are all the standing ways ones only a brand-new account can walk*,
  and a review defeated it by **permitting `google` as well** — not one of
  those, so the answer was false; unwired, so it stood without opening
  anybody's door. It now asks for at least one standing way that is **both**
  finishable here **and** walkable by an account that has a password, and
  each half has its own test because one could not tell them apart;
- **a rule with a direction must be checked against a known answer, both
  ways.** `users.id` references `principals(id)` and not the reverse; a join
  audit that treated the relationship as symmetric reported **zero findings**
  on a tree holding the defect it was written for. Confident, reassuring, and
  worthless;
- **a retry needs a hypothesis, not hope.** Legitimate when you can say what
  changed and why it would change the outcome — "the disk was full and now it
  is not" is hope; "`DROP SCHEMA` frees pages without shrinking the file, so
  the sweep now vacuums" is a hypothesis with a test attached. If a named,
  measured change does not produce the predicted outcome, the mechanism is
  not what you think it is: get a fresh theory rather than a third run;
- **discard a superseded run's greens, keep its reds.** A pass on a tree you
  rebased past is worthless — it inherits every assumption in that run. A
  failure usually still holds: it is a claim about a specific thing that
  happened, and the commits you rebased past rarely unmake it. Read the
  failures of a run you have written off;
- **an assertion earns its place only if some mutation reddens it and not its
  neighbour.** Two assertions no single mutation can distinguish are one,
  written twice, with twice the maintenance and none of the coverage — and
  they make a reviewer more confident rather than less. "Add another assert to
  be safe" is the instinct this corrects;
- **cite the thing, not its position.** A line number inherits your assumption
  about a file somebody else may be changing, and the failure is silent when
  the drift is small. Name the heading, the constant or the signature, and
  give the coordinate as a hint beside it. If the thing at a cited coordinate
  is not what the citation described, the coordinate is stale — say so;
- **a detector needs a standing known-positive, not a one-off validation.** A
  healthy tree and a broken detector both report nothing. Build the case the
  rule must still flag and run it on every build —
  `isolation::joins::the_rule_still_finds_the_defect_it_was_written_for` and
  `isolation::binds::the_rule_still_finds_a_short_bind` are the two here;
- **a test checks what runs; a rule checks what exists.** The fourth defect
  `isolation::binds` found was in a benchmark marked `#[ignore]`, so no suite
  runs it and no amount of coverage could have reached the statement. That is
  the region a static rule covers and a test cannot enter by construction —
  the answer to "do these not duplicate the suite".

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
