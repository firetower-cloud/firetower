#!/usr/bin/env python3
"""Mutation-test M3b's assertions: `users.org_id` and `users.role` are gone.

One ticket, ten mutations. Each is a precise edit to the product code or to a
migration that should make a named test fail, and the harness applies one at a
time, runs only the tests that claim to cover it, and reports:

    caught        the tests failed. The assertion is real.
    MISSED        the tests passed against the broken build. The assertion
                  cannot fail and is worth nothing.
    inconclusive  the build did not compile, the named tests did not run, or
                  the run did not finish. Says nothing either way, and is
                  reported separately rather than quietly counted as caught.

    ./tools/mutation/users_without_an_organisation.py            every mutation
    ./tools/mutation/users_without_an_organisation.py 3          only that one
    ./tools/mutation/users_without_an_organisation.py --list     what they are
    ./tools/mutation/users_without_an_organisation.py --repair   put a killed run's edits back
    ./tools/mutation/users_without_an_organisation.py --audit    is the tree free of mutations?
    ./tools/mutation/users_without_an_organisation.py --selftest can --audit actually fail?

## The five traps, which are `signin_policy.py`'s and are why this is short

`disabled_proxy.py` copied them and said the traps are the part worth copying
and the rest is not. This copies the same five and nothing else — no shared
engine, no per-ticket abstraction, one consumer.

1. **Reading the wrong exit code.** A harness with `set -o pipefail` returned
   *cargo's* status rather than grep's and reported every arm MISSED,
   including the ones it caught. → Nothing here looks at `returncode`. It
   classifies on cargo's own `N passed; N failed` line, and the absence of
   that line is inconclusive.
2. **A filter that matches no test.** `--exact` against a name that does not
   exist runs nothing, reports zero failures, and reads as MISSED. → `run()`
   requires `passed + failed` to equal the number of tests named.
3. **An anchor that matches nothing, or twice.** A `from` string that has
   drifted — a `cargo fmt` reflow is enough — edits nothing, the tests pass,
   and it reads as MISSED. → Counted before applying; anything but 1 is
   inconclusive and says what it found.
4. **Being killed with a mutation applied.** A `try/finally` does not run on a
   signal, and one harness left its edit in the working tree, reading as
   somebody's uncommitted work. → Signal handlers, `atexit`, and a journal
   written to disk before each edit, which is the only layer that survives
   `SIGKILL`. `--repair` replays it; `--audit` answers the question without
   consulting it.
5. **A filter mistaken for a result.** Piping a run through `grep` and reading
   silence as success. → Nothing here needs a filter: each mutation prints its
   own line and the summary is the last thing on stdout.

## Why four of the ten edit a migration, which is this ticket's own wrinkle

Half of M3b is SQL. The trigger that has to come down, the view that has to
stop reading the column, the policy that has to be dropped **and the row-level
security that has to be switched off with it** — none of that is reachable by
mutating Rust, and all of it is a way to ship a broken upgrade that reports
success.

So arms 6 to 9 edit `migrations/server/*.sql`. That is safe here and would not
be on a published file: all three M3b migrations are on `UNPUBLISHED` in
`upgrade::a_published_migration_is_never_edited`, which is exactly the list
that says a file has no checksum recorded anywhere yet. **`--audit` covers
them with invariants of their own** for the same reason it covers the Rust: a
killed run that left `cascade` in a migration would be a far worse thing to
push than a left-over Rust edit.

## The arm that is a control rather than a hole

Arm 10 adds `cascade` to the `drop column`, which makes the migration *work* —
and silently drop `directory_access`, the view every directory read in the
product selects from. It is the failure this release was one word away from,
and `nothing_in_this_release_drops_a_dependent_object_by_cascade` is a ratchet
written before anybody needed it. An arm for a ratchet nobody has tripped is
the cheapest kind to get wrong, so it is here rather than assumed.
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
TIMEOUT = 1800

ACCOUNTS = "crates/ft-server/src/accounts.rs"
MIRROR = "migrations/server/20261213120000_the_mirror_comes_down.sql"
VIEW = "migrations/server/20261213120100_everyone_is_the_memberships.sql"
COLUMNS = "migrations/server/20261213120200_users_carry_no_organisation.sql"

# **What has to be true of the tree, independent of the journal.**
#
# A count and not a presence check, which is `signin_policy.py`'s trap 3
# turned on the audit itself: the first version of that file asked whether a
# phrase appeared *somewhere*, and the doc comment two lines above the
# statement said it too, so deleting the statement left the check green.
#
# Every anchor below is deliberately a line of code or of SQL and not a phrase
# from a comment — which matters more than usual here, because these
# migrations *discuss* `cascade` and `disable row level security` at length in
# their own prose. `--selftest` is what ties this list to the table.
INVARIANTS: list[tuple[str, str, int, str]] = [
    (
        ACCOUNTS,
        "format!(\"(SELECT m.role FROM memberships m WHERE m.user_id = u.id AND m.org_id = ${n})\")",
        1,
        "role_in pins the organisation it reads the role for",
    ),
    (
        ACCOUNTS,
        '"SELECT count(*) AS n FROM users u WHERE {role} = \'admin\' AND NOT u.disabled",',
        1,
        "active_admins counts administrators of one organisation",
    ),
    (
        ACCOUNTS,
        'sqlx::query("UPDATE memberships SET role = $1 WHERE user_id = $2 AND org_id = $3")',
        1,
        "set_role writes the membership, pinned to one organisation",
    ),
    (
        ACCOUNTS,
        "sqlx::query(\"INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, 'admin')\")",
        1,
        "create_first_admin writes the membership the trigger used to",
    ),
    (
        ACCOUNTS,
        'sqlx::query("INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, $3)")',
        1,
        "create_user writes the membership the trigger used to",
    ),
    (
        ACCOUNTS,
        ".user_row_by_id(&who, &stamp)",
        # **Two, and the count is the check.** `authenticate_person` and
        # `session_holder` both resolve an organisation and then read the row
        # in it, and both have to keep doing it: one decides what a sign-in
        # answers, the other what every later request does.
        #
        # This said `1` in the first draft, which made `--audit` report a
        # mutation on a clean tree — trap 3 turned on the audit itself, and
        # the thing `--selftest` is for. It was found by `--selftest` saying
        # arm 2 was invisible, which it was: the invariant was broken before
        # and after, so the mutation changed nothing about it.
        2,
        "both paths read the role in the organisation they resolved",
    ),
    (
        MIRROR,
        "            drop trigger if exists users_mirror_membership on users;",
        1,
        "the mirror trigger is dropped",
    ),
    (
        VIEW,
        "      join memberships mm on mm.org_id = t.org_id",
        1,
        "the everyone-team arm pins the organisation",
    ),
    (
        COLUMNS,
        "            alter table users disable row level security;",
        1,
        "row-level security is switched off with the policy that needed it",
    ),
    (
        COLUMNS,
        "                drop column if exists org_id,\n                drop column if exists role;",
        1,
        "both columns are dropped, and not by cascade",
    ),
]

# Tests, by the name `--exact` needs.
PER_ORG = "accounts::tests::a_role_is_per_organisation_and_follows_the_session"
PROMOTION = "accounts::tests::a_promotion_is_in_one_organisation_and_not_the_other"
LAST_ADMIN = "accounts::tests::the_last_administrator_is_the_last_one_here"
PRODUCT_WRITES = "upgrade::the_product_writes_the_membership_the_trigger_used_to"
UPGRADE = "upgrade::an_upgrade_leaves_everybody_signed_in_with_the_role_they_had"
EVERYONE = "upgrade::the_everyone_team_still_reaches_everybody"
TWO_ORGS = "upgrade::a_person_in_two_organisations_is_reached_by_both_and_counted_once"
PERIMETER = "upgrade::users_left_the_perimeter_and_memberships_holds_it"
NO_CASCADE = "upgrade::nothing_in_this_release_drops_a_dependent_object_by_cascade"

# (name, file, what it breaks, from, to, tests that should notice)
MUTATIONS = [
    (
        "role_in does not pin the organisation",
        ACCOUNTS,
        "a person in two organisations gets whichever role the planner "
        "returns first — which is an ordinary member of one company holding "
        "the administrative interface of another",
        "format!(\"(SELECT m.role FROM memberships m WHERE m.user_id = u.id AND m.org_id = ${n})\")",
        'format!("(SELECT m.role FROM memberships m WHERE m.user_id = u.id AND ${n} IS NOT NULL LIMIT 1)")',
        # `${n}` stays bound so this is a different answer and not a
        # bind-count error — trap 3's cousin, and the mistake arm 4 of
        # `disabled_proxy.py` was written to avoid.
        [PER_ORG],
    ),
    (
        "session_holder reads the role in no organisation at all",
        ACCOUNTS,
        "every signed-in request comes back as an ordinary member, including "
        "the administrator's — the people screen, the upgrade button and "
        "every `me.role == \"admin\"` in `api/` go quiet",
        "            .user_row_by_id(&who, &stamp)",
        '            .user_row_by_id(&who, &OrgId::from_stored(String::new()))',
        # Not `role_in` this time but the *organisation handed to it*, which
        # is a different defect in the same answer: the lookup is right and
        # the thing it is looked up for is wrong.
        [PER_ORG, UPGRADE],
    ),
    (
        "active_admins counts administrators of any organisation",
        ACCOUNTS,
        "the last administrator of one organisation can be demoted because "
        "they administer another, leaving a company nobody can administer",
        '"SELECT count(*) AS n FROM users u WHERE {role} = \'admin\' AND NOT u.disabled",',
        '"SELECT count(*) AS n FROM users u WHERE {role} IS NOT NULL AND NOT u.disabled",',
        # **This arm was re-aimed after a MISSED, and the first version is
        # the lesson.** It widened the count to *any* organisation's
        # administrators, on the theory that the test would see two. It
        # cannot: `active_admins` runs through a handle keyed by `acting_in`,
        # so the `org_isolation` policy on `memberships` holds the subquery
        # to one organisation whatever the statement says. Counting across
        # organisations is not a build that exists, and a mutation for it is
        # a mutation nothing can catch.
        #
        # What *is* reachable is counting ordinary members as
        # administrators, which is one character of difference and the whole
        # of what "the last administrator" means.
        [LAST_ADMIN],
    ),
    (
        "set_role does not write the membership at all",
        ACCOUNTS,
        "a promotion is accepted and never written, so somebody told they are "
        "an administrator is not one on their next request",
        'sqlx::query("UPDATE memberships SET role = $1 WHERE user_id = $2 AND org_id = $3")\n'
        "            .bind(role)\n"
        "            .bind(id.as_str())\n"
        "            .bind(org.as_str())\n"
        "            .execute(&mut *tx)\n"
        "            .await?;\n",
        "",
        # **Re-aimed after a MISSED, and the first version is worth
        # recording.** It removed `AND org_id = $3`, so the statement would
        # write every organisation's membership — and *nothing changed*,
        # because this runs through a handle keyed by `acting_in` and the
        # `org_isolation` policy on `memberships` had already confined the
        # write. That is the backstop doing its job, not a hole: it means the
        # explicit clause is defence in depth, and `set_role` now says so on
        # the line.
        #
        # So this deletes the write instead, which is a claim a test can
        # hold: the promotion has to actually happen, in the organisation it
        # was asked in.
        [PROMOTION],
    ),
    (
        "create_user does not write the membership",
        ACCOUNTS,
        "everybody invited after this release signs in successfully and can "
        "see nothing — the failure `20261208120100` says is worse than a "
        "refusal, because it looks like a bug in the product",
        'sqlx::query("INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, $3)")\n'
        "            .bind(id.as_str())\n"
        "            .bind(org.as_str())\n"
        "            .bind(role)\n"
        "            .execute(&mut *tx)\n"
        "            .await?;\n",
        "",
        [PRODUCT_WRITES],
    ),
    (
        "create_first_admin does not write the membership",
        ACCOUNTS,
        "first boot produces an administrator who belongs to no organisation, "
        "on a brand new installation, with nobody to notice",
        "sqlx::query(\"INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, 'admin')\")\n"
        "            .bind(id.as_str())\n"
        "            .bind(org_id.as_str())\n"
        "            .execute(&mut *tx)\n"
        "            .await?;\n",
        "",
        [PRODUCT_WRITES],
    ),
    (
        "the mirror trigger is left in place",
        MIRROR,
        "the trigger outlives the columns it reads, so `new.org_id` names a "
        "column that is not there and **every write to `users` is refused** — "
        "no password change, nobody switched off, on an installation that "
        "upgraded unattended",
        "            drop trigger if exists users_mirror_membership on users;\n",
        "",
        # The upgrade refuses outright here, because `drop column` finds the
        # trigger still depending on it. That refusal is the good outcome and
        # the acceptance test is what reports it.
        [UPGRADE, PERIMETER],
    ),
    (
        "the everyone-team arm loses its organisation",
        VIEW,
        "every person on the installation reaches every organisation's shared "
        "directory, and the join fans out one row per membership — a "
        "cross-tenant read through the view sixty call sites trust",
        "      join memberships mm on mm.org_id = t.org_id",
        "      join memberships mm on mm.org_id is not null",
        [EVERYONE, TWO_ORGS],
    ),
    (
        "row-level security is left on with no policy",
        COLUMNS,
        "`users` is readable by nobody on the tenant path: the policy is gone "
        "and the switch is still on, so every row is denied and **nobody can "
        "sign in** — after a migration that reported success",
        "            alter table users disable row level security;\n",
        "",
        [PERIMETER, UPGRADE],
    ),
    (
        "the columns are dropped with `cascade`",
        COLUMNS,
        "the migration succeeds and takes `directory_access` with it. Every "
        "directory read in the product selects from that view, so the upgrade "
        "reports success and the product starts failing queries at run time "
        "with nothing to say when it broke",
        "            alter table users\n"
        "                drop column if exists org_id,\n"
        "                drop column if exists role;",
        "            alter table users\n"
        "                drop column if exists org_id cascade,\n"
        "                drop column if exists role cascade;",
        # **Two tests, and both are the point.** The ratchet is the cheap
        # check that should catch it in CI without a database; the view test
        # is the expensive one that shows what it actually costs. An arm
        # naming only the ratchet would be asserting that a `grep` works.
        [NO_CASCADE, EVERYONE],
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
JOURNAL = ROOT / "target" / "users-without-an-organisation-journal.json"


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
    So this asks git what changed and checks the invariants above, which would
    catch a leftover edit even if the journal were missing or wrong.

    Run it before pushing. A leftover migration edit is the one to fear: a
    `cascade` left in `20261213120200` would read as somebody's deliberate
    work.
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
