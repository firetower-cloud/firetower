#!/usr/bin/env python3
"""Mutation run for the assertions this ticket adds.

Every new assertion is worth exactly what it would notice. This restores the
defect each one claims to catch, one at a time, and reports three outcomes
rather than two:

  CAUGHT        a named test failed — the assertion bites
  MISSED        everything passed against the broken build — the assertion is
                decoration, and this programme has shipped more than ten of
                those
  INCONCLUSIVE  the build failed, so nothing was measured. **Not a pass.**
                A mutation the compiler refuses says the type system holds
                that shape, which is worth knowing and is a different claim.

## This edits your working tree. Read this paragraph.

It deletes and rewrites lines in `crates/ft-server/src` and puts them back.
**If it is interrupted, the tree is left broken and nothing says so.** Run
`--repair`, or re-run it, before you commit anything — and `git diff` the tree
against your last commit either way. The journal below only knows about edits
*it* made; a second check that owes it nothing is what catches the rest.

Every mutation is written to `target/mutation-journal.json` **before** it is
applied and removed after it is put back, so a kill in the gap leaves a
journal claiming an edit that never happened and repairing it is a no-op. A
run refuses to start while a journal is outstanding.

**That order was not the first version's.** The first version had only a
`finally`; the process was killed between two mutations and left the tree with
one line deleted — the line that fixes the defect this very ticket is about.
The suite was green, because the test that would have caught it had been
mutated out of the way at the same moment. Nothing failed. Somebody noticed.

That is the third time in two days that a tool built to find problems has
quietly produced one: one harness could only ever report MISSED because
`set -o pipefail` handed back cargo's exit code rather than grep's; another
reported MISSED for arms whose `--exact` filter matched nothing; and this one
left a live mutation behind. All three were silent. **A harness that reports
on correctness is not exempt from being checked for it.**

Run from the repository root with DATABASE_URL pointing at a Postgres:

    python3 tools/mutate-acting.py           # the whole set
    python3 tools/mutate-acting.py --only 3  # one of them, by number
    python3 tools/mutate-acting.py --repair  # put a killed run's edits back
"""

from __future__ import annotations

import json
import pathlib
import signal
import subprocess
import sys
import textwrap

ROOT = pathlib.Path(__file__).resolve().parent.parent
SRC = ROOT / "crates/ft-server/src"
JOURNAL = ROOT / "target/mutation-journal.json"
RESULTS = ROOT / "target/mutation-results.txt"

# Which tests are run against each mutation. Narrow on purpose: what is being
# measured is whether *this ticket's* assertions notice, not whether some
# unrelated test happens to.
FILTERS = ["isolation::resolution", "api::connectors::tests"]


class Mutation:
    def __init__(self, name: str, expect: str, edits: list[tuple[str, str, str]]):
        self.name = name
        #: The test that should fail. "" means any failure counts.
        self.expect = expect
        #: (file, find, replace)
        self.edits = edits


MUTATIONS = [
    Mutation(
        "the door hands back the state it was given",
        "an_unfiltered_read_through_a_handlers_state_sees_one_organisation",
        [(
            "api/acting.rs",
            "Ok(Acting(AppState::from_ref(state).acting_in(org)))",
            "let _ = org;\n        Ok(Acting(AppState::from_ref(state)))",
        )],
    ),
    Mutation(
        "acting_in leaves Db on the installation's handle",
        "an_unfiltered_read_through_a_handlers_state_sees_one_organisation",
        [("lib.rs", "db: self.db.as_org(org.clone()),", "db: self.db.clone(),")],
    ),
    Mutation(
        "acting_in leaves Access on the installation's handle",
        "",  # two should fail: the unfiltered read, and the as_org ratchet
        [("lib.rs", "access: self.access.as_org(org),", "access: self.access.clone(),")],
    ),
    Mutation(
        "acting_in leaves Roles on the installation's handle",
        "an_unfiltered_read_through_a_handlers_state_sees_one_organisation",
        [("lib.rs", "roles: self.roles.as_org(org),", "roles: self.roles.clone(),")],
    ),
    Mutation(
        "acting_in leaves Fleet on the installation's handle",
        "an_unfiltered_read_through_a_handlers_state_sees_one_organisation",
        [("lib.rs", "fleet: self.fleet.as_org(org),", "fleet: self.fleet.clone(),")],
    ),
    Mutation(
        "as_org moves the Home but not the pool key",
        "an_unfiltered_read_through_a_handlers_state_sees_one_organisation",
        [(
            "skills.rs",
            "pool: self.pool.as_org(org.as_str()),\n            home: crate::org::Home::fixed(org.clone()),",
            "pool: self.pool.clone(),\n            home: crate::org::Home::fixed(org.clone()),",
        )],
    ),
    Mutation(
        "the door falls back instead of refusing",
        "a_request_acting_in_no_organisation_is_refused_at_the_door",
        [(
            "api/acting.rs",
            "let org = super::access::acting_in(principal)?;\n        Ok(Acting(AppState::from_ref(state).acting_in(org)))",
            "let app = AppState::from_ref(state);\n        Ok(Acting(match principal.org.clone() {\n            Some(org) => app.acting_in(&org),\n            None => app,\n        }))",
        )],
    ),
    Mutation(
        "the door refuses with its own code instead of acting_in's",
        "a_request_acting_in_no_organisation_is_refused_at_the_door",
        [(
            "api/acting.rs",
            "let org = super::access::acting_in(principal)?;",
            "let org = principal.org.as_ref().ok_or_else(|| {\n            ApiError::new(ErrorCode::Unauthorized, \"sign in to use this Firetower\")\n        })?;",
        )],
    ),
    Mutation(
        "the connector callback works through the installation's state",
        "a_callback_does_its_work_through_the_organisation_it_claimed",
        [(
            "api/connectors.rs",
            "    let state = &state.acting_in(&org);\n",
            "",
        )],
    ),
    Mutation(
        "a sixth component resolves the installation",
        "every_component_that_can_be_installation_keyed_is_named",
        [(
            "roles.rs",
            "pub fn new(pool: crate::db::Pool) -> Self {\n        Self { pool }\n    }",
            "pub fn new(pool: crate::db::Pool) -> Self {\n        let _ = crate::org::Home::default();\n        Self { pool }\n    }",
        )],
    ),
    Mutation(
        "an eighth handler takes State<AppState>",
        "the_handlers_that_take_no_organisation_are_named",
        [(
            "api/tasks.rs",
            "pub(super) async fn list_tasks(\n    Acting(state): Acting<AppState>,",
            "pub(super) async fn list_tasks(\n    State(state): State<AppState>,",
        ), (
            "api/tasks.rs",
            "use crate::api::{Acting, ApiError, ApiResult, ErrorCode};",
            "use crate::api::{Acting, ApiError, ApiResult, ErrorCode};\nuse axum::extract::State;",
        )],
    ),
    Mutation(
        "handles() stops reaching a component",
        "every_installation_keyed_component_is_moved_by_acting_in",
        [("lib.rs", '            ("limits", self.limits.pool()),\n', "")],
    ),
    # Expected INCONCLUSIVE, and that is the finding rather than a failure of
    # the run: `AppState::acting_in` calls every `as_org`, so deleting one is
    # a compile error and the ratchet's first assertion is belt to the
    # compiler's braces. Worth measuring rather than assuming — the whole
    # point of the third outcome is that "the build refused it" and "a test
    # caught it" are different claims.
    Mutation(
        "the callback claims its pending row on the guarded path",
        "a_callback_does_its_work_through_the_organisation_it_claimed",
        [(
            "api/connectors.rs",
            ".fetch_optional(&pool.unguarded())",
            ".fetch_optional(pool)",
        )],
    ),
    Mutation(
        "a component loses its as_org entirely",
        "every_installation_keyed_component_is_moved_by_acting_in",
        [(
            "projects.rs",
            "pub fn as_org(&self, org: &crate::org::Org) -> Self {",
            "pub fn as_org_removed_by_a_mutation(&self, org: &crate::org::Org) -> Self {",
        )],
    ),
]


def journal(saved: dict[pathlib.Path, str]) -> None:
    JOURNAL.parent.mkdir(parents=True, exist_ok=True)
    JOURNAL.write_text(json.dumps({str(p): t for p, t in saved.items()}))


def restore() -> None:
    if not JOURNAL.exists():
        return
    for path, text in json.loads(JOURNAL.read_text()).items():
        pathlib.Path(path).write_text(text)
    JOURNAL.unlink()


def apply(mutation: Mutation) -> dict[pathlib.Path, str]:
    """Edit the tree, returning what to put back. Journalled before writing."""
    saved: dict[pathlib.Path, str] = {}
    for name, find, _ in mutation.edits:
        path = SRC / name
        body = path.read_text()
        saved.setdefault(path, body)
        if body.count(find) != 1:
            raise LookupError(f"{name}: {body.count(find)} matches for {find!r}")
    journal(saved)
    for name, find, replace in mutation.edits:
        path = SRC / name
        path.write_text(path.read_text().replace(find, replace, 1))
    return saved


def failures(text: str) -> list[str]:
    """Test names from a `cargo test` summary block."""
    out, collecting = [], False
    for line in text.splitlines():
        if line.strip() == "failures:":
            collecting = True
            continue
        if collecting:
            stripped = line.strip()
            if not stripped:
                collecting = False
            elif "::" in stripped and " " not in stripped:
                out.append(stripped)
    return out


def run(mutation: Mutation) -> tuple[str, str]:
    build = subprocess.run(
        ["cargo", "build", "-q", "-p", "ft-server", "--lib", "--tests"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    if build.returncode != 0:
        first = next(
            (l for l in build.stderr.splitlines() if l.startswith("error")),
            "the build failed",
        )
        return "INCONCLUSIVE", first.strip()

    failed: list[str] = []
    for f in FILTERS:
        out = subprocess.run(
            ["cargo", "test", "-q", "-p", "ft-server", "--lib", f],
            cwd=ROOT,
            capture_output=True,
            text=True,
        )
        failed += failures(out.stdout + out.stderr)

    if not failed:
        return "MISSED", "every test passed against the broken build"
    detail = ", ".join(sorted(set(failed)))
    if mutation.expect and not any(mutation.expect in f for f in failed):
        return "CAUGHT (elsewhere)", detail
    return "CAUGHT", detail


def main(argv: list[str]) -> int:
    if "--repair" in argv:
        restore()
        print("restored" if not JOURNAL.exists() else "nothing to restore")
        return 0
    if JOURNAL.exists():
        print(
            f"{JOURNAL} is outstanding — a previous run was killed with the tree "
            "edited. Run with --repair first.",
            file=sys.stderr,
        )
        return 2

    only = None
    if "--only" in argv:
        only = int(argv[argv.index("--only") + 1])

    for sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(sig, lambda *_: (restore(), sys.exit(130)))

    RESULTS.parent.mkdir(parents=True, exist_ok=True)
    log = RESULTS.open("w", buffering=1)
    results = []
    for n, mutation in enumerate(MUTATIONS, start=1):
        if only is not None and n != only:
            continue
        print(f"→ {n}. {mutation.name}", flush=True)
        try:
            apply(mutation)
        except LookupError as e:
            results.append(("UNAPPLIED", mutation.name, str(e)))
            log.write(f"UNAPPLIED  {mutation.name}\n           {e}\n")
            print(f"  UNAPPLIED: {e}", flush=True)
            continue
        try:
            verdict, detail = run(mutation)
        finally:
            restore()
        results.append((verdict, mutation.name, detail))
        log.write(f"{verdict}  {mutation.name}\n           {detail}\n")
        print(f"  {verdict}: {detail}", flush=True)

    print()
    print("=" * 72)
    width = max(len(v) for v, _, _ in results)
    for verdict, name, detail in results:
        print(f"{verdict:<{width}}  {name}")
        if verdict != "CAUGHT":
            print(textwrap.indent(textwrap.fill(detail, 90), " " * (width + 2)))
    print("=" * 72)
    log.close()

    # Rebuild so the tree is left warm and verifiably unmutated.
    subprocess.run(["cargo", "build", "-q", "-p", "ft-server", "--lib"], cwd=ROOT)
    return 1 if any(v != "CAUGHT" for v, _, _ in results) else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
