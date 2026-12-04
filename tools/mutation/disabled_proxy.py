#!/usr/bin/env python3
"""Mutation-test the switched-off-account assertions, on all three paths.

One ticket, six mutations. Each is a precise edit to the product code that
should make a named test fail, and the harness applies one at a time, runs
only the tests that claim to cover it, and reports:

    caught        the tests failed. The assertion is real.
    MISSED        the tests passed against the broken build. The assertion
                  cannot fail and is worth nothing.
    inconclusive  the build did not compile, the named tests did not run, or
                  the run did not finish. Says nothing either way, and is
                  reported separately rather than quietly counted as caught.

    ./tools/mutation/disabled_proxy.py            every mutation
    ./tools/mutation/disabled_proxy.py 2          only that one
    ./tools/mutation/disabled_proxy.py --list     what they are
    ./tools/mutation/disabled_proxy.py --repair   put a killed run's edits back
    ./tools/mutation/disabled_proxy.py --audit    is the tree free of mutations?
    ./tools/mutation/disabled_proxy.py --selftest can --audit actually fail?

## The five traps, which are `signin_policy.py`'s and are why this is short

That file is the fifth harness of its kind in this repository and the four
before it all failed silently — every one found by somebody noticing rather
than by anything going red. Its header lists what they were, and says the
traps are the part worth copying and the rest is not. So this copies the
traps and nothing else: no shared engine, no per-ticket mutation tables, one
consumer.

1. **Reading the wrong exit code.** A harness with `set -o pipefail`
   returned *cargo's* status rather than grep's and reported every arm
   MISSED, including the ones it caught. → Nothing here looks at
   `returncode`. It classifies on cargo's own `N passed; N failed` line, and
   the absence of that line is inconclusive.
2. **A filter that matches no test.** `--exact` against a name that does not
   exist runs nothing, reports zero failures, and reads as MISSED. → `run()`
   requires `passed + failed` to equal the number of tests named.
3. **An anchor that matches nothing, or twice.** A `from` string that has
   drifted — a `cargo fmt` reflow is enough — edits nothing, the tests pass,
   and it reads as MISSED. → Counted before applying; anything but 1 is
   inconclusive and says what it found.
4. **Being killed with a mutation applied.** A `try/finally` does not run on
   a signal, and one harness left its edit in the working tree, reading as
   somebody's uncommitted work. → Signal handlers, `atexit`, and a journal
   written to disk before each edit, which is the only layer that survives
   `SIGKILL`. `--repair` replays it; `--audit` answers the question without
   consulting it.
5. **A filter mistaken for a result.** Piping a run through `grep` and
   reading silence as success. → Nothing here needs a filter: each mutation
   prints its own line and the summary is the last thing on stdout.

## Why six and not four, which is the thing worth reading

Three paths reach a `Principal` and all three refuse a switched-off account.
The **proxy** path did not, which is the hole this ticket was opened for. The
other two — `password_opens` for a password, `session_holder` for a token —
were already correct.

**They were also unpinned, and that was measured rather than assumed.** Both
checks were deleted together and the whole `--lib` suite run — every test in
the crate, before arms 5 and 6 had anything to point at. It stayed green:
1437 passed, 0 failed, the same count as the unmutated tree. So the product
was right in two places and nothing held it there; either check was
deletable by anybody, in a rebase or a tidy-up, with nothing going red. That
is this ticket's own defect one step earlier, so arms 5 and 6 and the two
tests they name were added with the fix rather than left for a follow-up.

**A test written to pin behaviour that already works is the easiest kind to
get wrong**, because it is green the moment you write it and you never see it
fail. That is how the `/bootstrap` assertion added hours before this file
ended up decorative. So neither of those two tests was trusted until its
check had been removed and the test watched failing — which is what arms 5
and 6 are, and they are the reason the arms exist rather than a note saying
the tests are there.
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
TIMEOUT = 900

# **What has to be true of the tree, independent of the journal.**
#
# A count and not a presence check, which is `signin_policy.py`'s trap 3
# turned on the audit itself: the first version of that file asked whether a
# phrase appeared *somewhere*, and the doc comment two lines above the
# statement said it too, so deleting the statement left the check green.
#
# Every anchor below is deliberately a line of code and not a phrase from a
# comment — and because this ticket's whole subject is a filter that reads
# almost exactly like the two already in the crate, the counts matter more
# than usual. `--selftest` is what ties this list to the table.
INVARIANTS: list[tuple[str, str, int, str]] = [
    (
        "crates/ft-server/src/auth.rs",
        ".filter(|user| !user.disabled)",
        1,
        "the proxy branch refuses a switched-off account",
    ),
    (
        "crates/ft-server/src/auth.rs",
        '"sign in to use this Firetower",',
        1,
        "the gate's one refusal says nothing about the account",
    ),
    (
        "crates/ft-server/src/accounts.rs",
        "UPDATE users u SET disabled = $1",
        1,
        "set_disabled writes the column",
    ),
    (
        "crates/ft-server/src/accounts.rs",
        "    if user.disabled {\n        return Ok(None);\n    }",
        1,
        "password_opens refuses a switched-off account",
    ),
    (
        "crates/ft-server/src/accounts.rs",
        ".filter(|u| !u.disabled)",
        1,
        "session_holder refuses a switched-off account",
    ),
]

PROXY = "auth::tests::a_proxy_header_naming_a_switched_off_account_admits_nobody"
SHAPE = "auth::tests::a_switched_off_account_is_refused_in_the_words_a_stranger_gets"
PASSWORD = "accounts::tests::a_switched_off_account_is_refused_by_both_password_paths"
TOKEN = "accounts::tests::a_token_minted_for_a_switched_off_account_opens_nothing"

# (name, file, what it breaks, from, to, tests that should notice)
MUTATIONS = [
    (
        "the proxy path does not look at `disabled`",
        "crates/ft-server/src/auth.rs",
        "the hole itself: an account an administrator switched off goes on "
        "signing in behind forward_auth",
        "                        .filter(|user| !user.disabled)\n",
        "",
        # **Both, and that is a claim rather than a convenience.** The first
        # is about who is admitted and the second about what the refusal
        # says, and a refusal that never happens has no shape — so the
        # second test has to notice this too or it is asserting about a
        # branch it never reaches.
        [PROXY, SHAPE],
    ),
    (
        "the filter is the wrong way round",
        "crates/ft-server/src/auth.rs",
        "only switched-off accounts get in, which is the same line with one "
        "character missing",
        "                        .filter(|user| !user.disabled)\n",
        "                        .filter(|user| user.disabled)\n",
        # The arm the positive control exists for. A test that only asserted
        # the refusal would pass against this, happily, while nobody could
        # sign in at all — which is the failure a one-sided assertion ships.
        [PROXY, SHAPE],
    ),
    (
        "the refusal says the account is switched off",
        "crates/ft-server/src/auth.rs",
        "a 401 confirms the account exists and has been switched off, which "
        "is what login's one message exists to avoid",
        '            return refusal(\n'
        '                crate::api::ErrorCode::Unauthorized,\n'
        '                "sign in to use this Firetower",\n'
        '            );',
        '            return refusal(\n'
        '                crate::api::ErrorCode::Unauthorized,\n'
        '                "that account is switched off",\n'
        '            );',
        # Only the shape test, and deliberately: `admit` still answers
        # `None`, so the proxy test above is unaffected. An arm that named
        # both would be claiming coverage it does not have.
        [SHAPE],
    ),
    (
        "set_disabled does not write the column",
        "crates/ft-server/src/accounts.rs",
        "the fixture is never actually switched off, so the assertions above "
        "would pass over a tree where nothing works",
        '            "UPDATE users u SET disabled = $1 WHERE u.id = $2 AND {}",',
        '            "UPDATE users u SET disabled = ($1 AND FALSE) WHERE u.id = $2 AND {}",',
        # **Not a mutation of the fix — a mutation of the fixture.** The
        # `User` `set_disabled` hands back is built from its own argument
        # rather than from the row, so `off.disabled` is true whether or not
        # the `UPDATE` did anything. Without the read-back through
        # `user_by_name` this arm is MISSED and the two tests above are
        # asserting against a database that never changed. `$1` stays bound
        # so this is a different answer and not a bind-count error.
        [PROXY, SHAPE],
    ),
    (
        "the password paths do not look at `disabled`",
        "crates/ft-server/src/accounts.rs",
        "the right password opens a session for an account an administrator "
        "switched off",
        "    if user.disabled {\n        return Ok(None);\n    }\n",
        "",
        # **`password_opens` is shared, so one arm covers both callers** —
        # `authenticate` and `authenticate_person` — and the test names both.
        #
        # This was MISSED by the whole suite before that test was written:
        # deleted together with arm 6, `cargo test -p ft-server --lib` stayed
        # green at 1437 passed. The product was right and nothing held it
        # there, which is this ticket's own defect one step earlier.
        [PASSWORD],
    ),
    (
        "a token does not look at `disabled`",
        "crates/ft-server/src/accounts.rs",
        "`ft set-password` on a switched-off account hands back a token that "
        "signs in",
        "            .filter(|u| !u.disabled)\n",
        "",
        # The other half of that measurement, and the harder fixture.
        # `set_disabled` deletes `user_sessions`, so a live token for a
        # switched-off account cannot be reached the obvious way — it needs
        # `set_password`, which deletes the sessions and then mints one and
        # does not look at the column. The test asserts the row is really
        # there before asserting the token does not work, because a swept
        # session and a switched-off account are the same `None` from outside
        # and only one of them is what it is measuring.
        [TOKEN],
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
JOURNAL = ROOT / "target" / "disabled-proxy-journal.json"


def _journal(entries: dict[pathlib.Path, str]) -> None:
    if entries:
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
    So this asks git what changed and checks the invariants above, which
    would catch a leftover edit even if the journal were missing or wrong.

    Run it before pushing.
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
