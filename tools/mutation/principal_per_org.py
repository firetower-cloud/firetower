#!/usr/bin/env python3
"""Mutation-test the expand half of a principal per (person, organisation).

One ticket, eleven mutations. Each is a precise edit to the product code or to
the migration that should make a named test fail, and the harness applies one
at a time, runs only the tests that claim to cover it, and reports:

    caught        the tests failed. The assertion is real.
    MISSED        the tests passed against the broken build. The assertion
                  cannot fail and is worth nothing.
    inconclusive  the build did not compile, the named tests did not run, or
                  the run did not finish. Says nothing either way, and is
                  reported separately rather than quietly counted as caught.

    ./tools/mutation/principal_per_org.py            every mutation
    ./tools/mutation/principal_per_org.py 2          only that one
    ./tools/mutation/principal_per_org.py --list     what they are
    ./tools/mutation/principal_per_org.py --repair   put a killed run's edits back
    ./tools/mutation/principal_per_org.py --audit    is the tree free of mutations?
    ./tools/mutation/principal_per_org.py --selftest can --audit actually fail?

`DATABASE_URL` defaults to the port in `db::pool::test_url`. Set it to the
container you actually started — the default is shared with every other
checkout on the machine.

## The five traps, which are `signin_policy.py`'s

This is the sixth harness of its kind here and the machinery below is
`invitations.py`'s, unchanged except for the journal's name. The traps are
the part worth copying:

1. **Reading the wrong exit code.** → Nothing here looks at `returncode`. It
   classifies on cargo's own `N passed; N failed` line, and the absence of
   that line is inconclusive.
2. **A filter that matches no test.** → `run()` requires `passed + failed` to
   equal the number of tests named.
3. **An anchor that matches nothing, or twice.** → Counted before applying;
   anything but 1 is inconclusive and says what it found.
4. **Being killed with a mutation applied.** → Signal handlers, `atexit`, and
   a journal written to disk before each edit. `--repair` replays it;
   `--audit` answers the question without consulting it.
5. **A filter mistaken for a result.** → Each mutation prints its own line and
   the summary is the last thing on stdout.

## Why eleven, and why six of them are in a migration

**This release reads nothing it writes.** `principals.user_id` is added,
backfilled and constrained; no statement in the crate selects it. So the
usual shape — break the read, watch the behaviour change — has nothing to
point at, and the assertions that exist are about the *shape* and about the
write paths.

That makes the migration the product code here, and six arms edit SQL. Arm 1 is the one to read: removing the backfill leaves a column that is
null for everybody, which is a release that does nothing and would have
passed every test in the crate before this ticket added one that fails.

**The last arm is the control on the controls.** It makes
`and_the_sharing_they_set_up` plant nothing, which should make the upgrade
test's own non-empty check go red. Every other assertion in that test is a
comparison of two sets, and two empty sets are equal — so without arm 9 the
whole test could be passing against an installation with no sharing in it,
which is the shape this programme has shipped more than ten of.
"""
import atexit
import functools
import json
import os
import pathlib
import re
import signal
import subprocess
import sys
import time

ROOT = pathlib.Path(__file__).resolve().parents[2]
TIMEOUT = 2400

MIGRATION = "migrations/server/20261215120000_a_principal_is_a_membership.sql"
ACCESS = "crates/ft-server/src/access.rs"
UPGRADE = "crates/ft-server/src/upgrade.rs"

# **What has to be true of the tree, independent of the journal.**
#
# A count and not a presence check — trap 3 turned on the audit itself.
# Every anchor is a line of code or of SQL rather than a phrase from a
# comment, which matters here because both the migration and `Whose`'s
# documentation discuss `user_id`, the backfill and the index at length.
INVARIANTS: list[tuple[str, str, int, str]] = [
    (
        MIGRATION,
        "            update principals p\n               set user_id = p.id\n"
        "             where p.kind = 'user'\n"
        "               and exists (select 1 from users u where u.id = p.id);",
        1,
        "the backfill links every existing person to their own account, and only "
        "where that account still exists",
    ),
    (
        MIGRATION,
        "              on delete set null\n              deferrable initially deferred;",
        1,
        "an account going away unlinks the identity rather than deleting it",
    ),
    (
        MIGRATION,
        "            create unique index principals_person_per_org\n"
        "                on principals (user_id, org_id)\n"
        "             where user_id is not null;",
        1,
        "one principal per person per organisation",
    ),
    (
        ACCESS,
        'Whose::Person(who) => (who.as_str(), "user", Some(who.as_str())),',
        1,
        "provision_principal links a person to their account",
    ),
    (
        ACCESS,
        'Whose::Team(team) => (team.as_str(), "team", None),',
        1,
        "a team has no account on it",
    ),
    (
        ACCESS,
        "VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        1,
        "provision_principal writes the link in the same statement as the row",
    ),
    (
        UPGRADE,
        "    20261215120000, // a_principal_is_a_membership",
        1,
        "the migration is in the programme's audit",
    ),
    (
        UPGRADE,
        '    "INSERT INTO grants (directory_id, subject_kind, subject_id, level, granted_by) \\\n'
        "     VALUES ($1 || '_dir', 'person', $1 || '_p', 'admin', $1 || '_p')\",",
        1,
        "the upgrade fixture grants something to a person",
    ),
    (
        UPGRADE,
        "    for sql in AND_THE_SHARING_THEY_SET_UP {",
        1,
        "the upgrade fixture actually plants the sharing it names",
    ),
    # **An absence rather than a presence**, and the only one on this list.
    # Arm 10 adds a statement that should not be in a migration at all, and a
    # list that can only check for things being *present* cannot see that. The
    # count is 0 and the audit fires when it is not.
    (
        MIGRATION,
        "delete from grants",
        0,
        "the migration deletes no grant",
    ),
]

# Tests, by the name `--exact` needs.
UPGRADED = "upgrade::a_principal_becomes_a_membership_and_nothing_moves"
WHOSE = "access::tests::every_path_that_writes_a_principal_names_whose_it_is"
UNLINKED = "access::tests::an_account_going_away_leaves_the_identity_and_unlinks_it"
PROGRAMME = "upgrade::the_programme_is_the_migrations_it_claims"
UNEDITED = "upgrade::a_published_migration_is_never_edited"
APPLIES = "upgrade::the_whole_programme_applies_to_an_installation_in_use"

# (name, file, what it breaks, from, to, tests that should notice)
MUTATIONS = [
    (
        "the backfill does nothing",
        MIGRATION,
        "**the release does nothing at all.** `principals.user_id` is null "
        "for everybody, so the read move that follows finds no principal for "
        "anybody and every person in the product becomes invisible in their "
        "own organisation. This is the mutation to read: before this ticket "
        "added a test, it would have passed the whole suite",
        "            update principals p\n               set user_id = p.id\n"
        "             where p.kind = 'user'\n"
        "               and exists (select 1 from users u where u.id = p.id);",
        "            update principals p\n               set user_id = p.id\n             where false;",
        [UPGRADED, WHOSE],
    ),
    (
        "the backfill links somebody whose account is gone",
        MIGRATION,
        "**the upgrade refuses, on an installation old enough to hold a "
        "principal whose account predates `retire_principal`.** The foreign "
        "key validates `user_id` against `users`, finds an id that is not "
        "there, and the whole release fails to apply — with nobody at the "
        "keyboard to read the hint",
        "               and exists (select 1 from users u where u.id = p.id);",
        ";",
        [UPGRADED],
    ),
    (
        "an account going away takes its identity with it",
        MIGRATION,
        "**the slug is freed, and whatever is still filed under it goes to "
        "the next person who slugs the same way.** `cascade` here also makes "
        "the delete fail a long way from this file, because `grants` and "
        "sixteen *who did this* columns reference `principals` with no "
        "action — so the first symptom is a Remove button that errors",
        "              on delete set null\n              deferrable initially deferred;",
        "  on delete cascade\n  deferrable initially deferred;",
        [UNLINKED],
    ),
    (
        "two principals for one person in one organisation are allowed",
        MIGRATION,
        "**somebody gets two roots in one organisation.** "
        "`access::personal_root` has two answers and no reason to prefer "
        "either, so their work splits between `u.ana` and `u.ana_2` "
        "depending on which row the planner returned",
        "            create unique index principals_person_per_org\n"
        "                on principals (user_id, org_id)\n"
        "             where user_id is not null;",
        "            create index principals_person_per_org\n"
        "                on principals (user_id, org_id)\n"
        "             where user_id is not null;",
        [UPGRADED],
    ),
    (
        "provision_principal leaves a person unlinked",
        ACCESS,
        "**every account created from this release on is invisible to the "
        "read move.** The backfill covered everybody who already existed, so "
        "this is a defect that only shows up for new people — an "
        "installation where the oldest colleagues work and the newest cannot "
        "see anything",
        'Whose::Person(who) => (who.as_str(), "user", Some(who.as_str())),',
        'Whose::Person(who) => (who.as_str(), "user", None::<&str>),',
        [WHOSE],
    ),
    (
        "provision_principal gives a team an account",
        ACCESS,
        "`kind = 'user' AND user_id IS NULL` stops meaning *a person whose "
        "account has been deleted*, because a team reads the same way. The "
        "foreign key also refuses the insert, so creating a team fails",
        'Whose::Team(team) => (team.as_str(), "team", None),',
        'Whose::Team(team) => (team.as_str(), "team", Some(team.as_str())),',
        [WHOSE],
    ),
    (
        "the migration is not in the programme's audit",
        UPGRADE,
        "a migration joins the set without anybody saying what it locks, "
        "whether it can refuse, or whether it may share a transaction — "
        "which is the audit `upgrade.rs` exists to be. The version is "
        "changed rather than removed because the list is a fixed-length "
        "array: deleting an entry is a compile error, which reports "
        "inconclusive and proves nothing",
        "    20261215120000, // a_principal_is_a_membership",
        "    20261215129999, // a_principal_is_a_membership",
        [PROGRAMME, UNEDITED],
    ),
    (
        "the upgrade fixture grants nothing to a person",
        UPGRADE,
        "the person arm of `directory_access` has no row, so the comparison "
        "of who can reach what either side of the upgrade is between two "
        "sets that are equal because the one that matters is empty",
        '    "INSERT INTO grants (directory_id, subject_kind, subject_id, level, granted_by) \\\n'
        "     VALUES ($1 || '_dir', 'person', $1 || '_p', 'admin', $1 || '_p')\",",
        "",
        [UPGRADED],
    ),
    (
        "the backfill also rewrites a slug",
        MIGRATION,
        "**every path in the product moves.** A personal root is "
        "`u.<slug>`, so a slug that changes is every workspace, machine, "
        "secret and skill of that person's filed where nobody can reach it. "
        "Nothing in this migration would do this — the arm is here because "
        "`identities_before == identities_after` is the release's headline "
        "claim and an assertion no mutation can break is an assertion nobody "
        "has checked",
        "               set user_id = p.id\n"
        "             where p.kind = 'user'",
        "               set user_id = p.id, slug = p.slug || '_moved'\n"
        "             where p.kind = 'user'",
        [UPGRADED],
    ),
    (
        "the backfill also drops a grant",
        MIGRATION,
        "**somebody loses access to a directory across an upgrade**, "
        "silently. Like the arm above, nothing here would do this: it exists "
        "because `reach_before == reach_after` over `directory_access` is the "
        "other half of *nothing moves*, and the view is the reader a grep of "
        "`crates/` cannot find",
        "            alter table principals\n"
        "              add constraint principals_person_is_a_user",
        "            delete from grants where subject_kind = 'person';\n\n"
        "            alter table principals\n"
        "              add constraint principals_person_is_a_user",
        [UPGRADED],
    ),
    (
        "the upgrade fixture sets up no sharing at all",
        UPGRADE,
        "**the control on the controls.** Every comparison in the upgrade "
        "test is between two sets, and two empty sets are equal — so with no "
        "teams, no directory and no grants the test would pass without "
        "having asked anything. Its own non-empty check is what should go "
        "red here, and this is how that check is known to work",
        "async fn and_the_sharing_they_set_up(pool: &sqlx::PgPool, org: &str, slug: &str) {\n"
        "    for sql in AND_THE_SHARING_THEY_SET_UP {",
        "async fn and_the_sharing_they_set_up(pool: &sqlx::PgPool, org: &str, slug: &str) {\n"
        "    for sql in &[] as &[&str] {",
        [UPGRADED],
    ),
]
# Unbuffered: a run is minutes, and Python buffers stdout when it is not a
# tty, so piping this to a file otherwise shows nothing until it exits.
print = functools.partial(print, flush=True)  # noqa: A001

RESET, BOLD = "\033[0m", "\033[1m"
GREEN, RED, YELLOW, DIM = "\033[32m", "\033[31m", "\033[33m", "\033[2m"

# What is currently edited, and how to put it back. Registered three ways
# because a `try/finally` does not run on a signal — trap 4.
_APPLIED: dict[pathlib.Path, str] = {}

# Written to disk before the edit, which is the only layer that survives a
# `SIGKILL`. A fixed path under `target/` rather than `gettempdir()`: on macOS
# each session gets its own `TMPDIR`, so a journal written by a background run
# is invisible to a `--repair` in another shell, which is the one case
# `--repair` exists for.
JOURNAL = ROOT / "target" / "principal-per-org-journal.json"


def _journal(entries: dict[pathlib.Path, str]) -> None:
    if entries:
        JOURNAL.parent.mkdir(parents=True, exist_ok=True)
        JOURNAL.write_text(json.dumps({str(k): v for k, v in entries.items()}, indent=1))
    else:
        JOURNAL.unlink(missing_ok=True)


def _restore_everything():
    for path, original in list(_APPLIED.items()):
        try:
            path.write_text(original)
        except OSError as e:
            print(f"{RED}could not restore {path}: {e}{RESET}", file=sys.stderr)
            continue
        _APPLIED.pop(path, None)
    _journal(_APPLIED)


def repair() -> int:
    """Put a killed run's edits back, from the journal on disk."""
    if not JOURNAL.exists():
        print("nothing to repair — no journal. Check `--audit`.")
        return 0
    for name, original in json.loads(JOURNAL.read_text()).items():
        pathlib.Path(name).write_text(original)
        print(f"{GREEN}put back{RESET} {name}")
    JOURNAL.unlink()
    return 0


def audit() -> int:
    """**Is the tree free of mutations?** Asked without the journal.

    The journal is this tool's own record, and a tool that writes into the
    product's source should not be the only thing certifying it put it back.
    So this checks the invariants above, which would catch a leftover edit
    even if the journal were missing or wrong, and prints what git says
    changed beside them.

    Run it before pushing. The migration edit is the one to fear: a missing
    `create policy` left in `20261214120000` would read as somebody's
    deliberate work and would ship a table outside the perimeter.
    """
    changed = subprocess.run(
        ["git", "status", "--porcelain"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    ).stdout.splitlines()
    touched = [l[3:] for l in changed if l[3:].strip()]

    broken = [
        (rel, why)
        for rel, needle, held, why in INVARIANTS
        if (ROOT / rel).read_text().count(needle) != held
    ]
    if broken:
        print(f"{RED}{BOLD}a mutation is still applied{RESET}")
        for rel, why in broken:
            print(f"  {rel}: {why}")
        print("\n  Run --repair, or `git checkout --` the files above.")
        return 1

    if touched:
        print(f"{YELLOW}{len(touched)} file(s) differ from the last commit:{RESET}")
        for name in touched:
            print(f"  {name}")
        print(
            "\n  No mutation invariant is broken, so these are your own "
            "changes — but read the list before pushing."
        )
        return 0

    print(f"{GREEN}clean{RESET} — no mutation applied, nothing uncommitted.")
    return 0


def selftest() -> int:
    """**Can the audit fail?** Asked of every mutation, in seconds.

    Apply each one, run the invariant check, require it to go red. A mutation
    the audit cannot see is named rather than hidden — the audit does not have
    to cover all of them, but which ones it covers has to be a fact.

    No compiling and no database: string edits and a read, so there is no
    reason not to run it.
    """
    print(f"{BOLD}can the audit see each mutation?{RESET}\n")
    unseen = []
    for n, (name, rel, _breaks, old_s, new_s, _tests) in enumerate(MUTATIONS, 1):
        path = ROOT / rel
        original = path.read_text()
        if original.count(old_s) != 1:
            print(f"{YELLOW}  ?{RESET} {n:3}. {name} {DIM}— anchor is stale{RESET}")
            unseen.append((n, name, "anchor is stale"))
            continue
        _APPLIED[path] = original
        _journal(_APPLIED)
        path.write_text(original.replace(old_s, new_s))
        try:
            seen = any(
                (ROOT / r).read_text().count(needle) != held
                for r, needle, held, _w in INVARIANTS
            )
        finally:
            _restore_everything()
        if seen:
            print(f"{GREEN} ok{RESET} {n:3}. {name}")
        else:
            print(f"{DIM}  -  {n:3}. {name} — not covered by an invariant{RESET}")
            unseen.append((n, name, "no invariant covers it"))

    covered = len(MUTATIONS) - len(unseen)
    print(f"\n{BOLD}{covered} of {len(MUTATIONS)} mutations are visible to --audit{RESET}")
    stale = [u for u in unseen if u[2] == "anchor is stale"]
    if stale:
        print(f"{RED}{len(stale)} anchor(s) are stale and would report inconclusive:{RESET}")
        for n, name, _ in stale:
            print(f"  {n:3}. {name}")
    # A stale anchor is a failure. An uncovered mutation is not.
    return 1 if stale else 0


atexit.register(_restore_everything)
for _sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
    signal.signal(
        _sig,
        lambda n, _f: (
            print(f"\n{YELLOW}interrupted — putting the source back{RESET}"),
            _restore_everything(),
            sys.exit(130),
        ),
    )


def run(tests, env):
    """Run exactly these tests. Returns (outcome, detail)."""
    args = ["cargo", "test", "-p", "ft-server", "--lib", "--"]
    args += tests
    args += ["--exact", "--test-threads=4"]
    try:
        done = subprocess.run(
            args, cwd=ROOT, env=env, capture_output=True, text=True, timeout=TIMEOUT
        )
    except subprocess.TimeoutExpired:
        return "inconclusive", f"did not finish inside {TIMEOUT}s"

    out = done.stdout + done.stderr
    if "error[E" in out or "error: could not compile" in out:
        first = next((l for l in out.splitlines() if l.startswith("error")), "a compile error")
        return "inconclusive", f"did not compile: {first[:120]}"
    ran = re.search(r"(\d+) passed; (\d+) failed", out)
    if not ran:
        return "inconclusive", "no test result line in the output"
    passed, failed = int(ran.group(1)), int(ran.group(2))
    if passed + failed != len(tests):
        return (
            "inconclusive",
            f"{passed + failed} of {len(tests)} named tests ran — a name is wrong",
        )
    if failed:
        return "caught", f"{failed} of {len(tests)} failed"
    return "MISSED", f"all {passed} passed against the broken build"


def main():
    argv = sys.argv[1:]
    if "--repair" in argv:
        return repair()
    if "--audit" in argv:
        return audit()
    if "--selftest" in argv:
        return selftest()
    if "--list" in argv:
        for i, m in enumerate(MUTATIONS, 1):
            print(f"{i:3}. {m[0]}\n     → {m[2]}")
        return 0

    wanted = [int(a) for a in argv if a.isdigit()] or list(range(1, len(MUTATIONS) + 1))

    env = dict(os.environ)
    # The suite's own default, from `db::pool::test_url`. Set DATABASE_URL to
    # point this at the container you actually started.
    env.setdefault("DATABASE_URL", "postgres://firetower:firetower@localhost:5433/firetower")

    results = []
    for n in wanted:
        name, rel, breaks, old, new, tests = MUTATIONS[n - 1]
        path = ROOT / rel
        original = path.read_text()
        found = original.count(old)
        if found != 1:
            print(f"{YELLOW}  ?{RESET} {n:3}. {name} {DIM}— anchor matches {found} times{RESET}")
            results.append((n, name, "inconclusive", f"the anchor matches {found} times, not 1"))
            continue

        _APPLIED[path] = original
        _journal(_APPLIED)
        path.write_text(original.replace(old, new))
        started = time.time()
        try:
            outcome, detail = run(tests, env)
        finally:
            _restore_everything()
        took = int(time.time() - started)

        mark = {
            "caught": f"{GREEN} ok{RESET}",
            "MISSED": f"{RED}!!{RESET} ",
            "inconclusive": f"{YELLOW}  ?{RESET}",
        }[outcome]
        print(f"{mark} {n:3}. {name} {DIM}— {detail}, {took}s{RESET}")
        if outcome != "caught":
            print(f"      breaks: {breaks}")
            print(f"      tests:  {', '.join(tests)}")
        results.append((n, name, outcome, detail))

    print()
    counts = {k: sum(1 for r in results if r[2] == k) for k in ("caught", "MISSED", "inconclusive")}
    print(
        f"{BOLD}{counts['caught']} caught, {counts['MISSED']} missed, "
        f"{counts['inconclusive']} inconclusive{RESET}"
    )
    # A miss is a failure. So is an inconclusive: it is a mutation nobody has
    # an answer for, and counting it as caught is how a harness comes to
    # report a score it has not earned.
    return 1 if counts["MISSED"] or counts["inconclusive"] else 0


if __name__ == "__main__":
    sys.exit(main())
