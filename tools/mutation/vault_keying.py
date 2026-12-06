#!/usr/bin/env python3
"""Mutation-test the vault-keying ticket: the credential store's statements
are keyed to the organisation on the key, and the two that are not say so.

One ticket, eleven mutations. Each is a precise edit to `vault.rs` that should
make a named test fail, and the harness applies one at a time, runs only the
tests that claim to cover it, and reports:

    caught        the tests failed. The assertion is real.
    MISSED        the tests passed against the broken build. The assertion
                  cannot fail and is worth nothing.
    inconclusive  the build did not compile, the named tests did not run, or
                  the run did not finish. Says nothing either way, and is
                  reported separately rather than quietly counted as caught.

    ./tools/mutation/vault_keying.py            every mutation
    ./tools/mutation/vault_keying.py 3          only that one
    ./tools/mutation/vault_keying.py --list     what they are
    ./tools/mutation/vault_keying.py --repair   put a killed run's edits back
    ./tools/mutation/vault_keying.py --audit    is the tree free of mutations?
    ./tools/mutation/vault_keying.py --selftest can --audit actually fail?

## The five traps, which are `signin_policy.py`'s

Copied, not abstracted — the same call `disabled_proxy.py` and
`users_without_an_organisation.py` made, and for the same reason: the traps are
the part worth copying and a shared engine with one consumer is not.

1. **Reading the wrong exit code.** → Nothing here looks at `returncode`. It
   classifies on cargo's own `N passed; N failed` line, and the absence of that
   line is inconclusive.
2. **A filter that matches no test.** → `run()` requires `passed + failed` to
   equal the number of tests named.
3. **An anchor that matches nothing, or twice.** A `cargo fmt` reflow is enough
   to drift one. → Counted before applying; anything but 1 is inconclusive and
   says what it found. This ticket needs that more than most: four of the
   statements it changed read `let here = self.keyed(key.org);` *identically*,
   so every anchor below carries the enclosing signature with it.
4. **Being killed with a mutation applied.** → Signal handlers, `atexit`, and a
   journal written to disk before each edit, which is the only layer that
   survives `SIGKILL`. `--repair` replays it; `--audit` answers the question
   without consulting it.
5. **A filter mistaken for a result.** → Nothing here needs a filter: each
   mutation prints its own line and the summary is the last thing on stdout.

## Why nothing here edits a migration

Unlike M3b, this ticket ships none. The upgrade claim it has to make —
*an installation that upgrades sees no change* — is about Rust reading rows a
*published* migration already wrote, and `20261202140000_vault_per_org.sql` is
on `upgrade::a_published_migration_is_never_edited`'s checksum list. Editing it
would trip that test rather than the one being aimed at, and would be a far
worse thing to leave behind than a Rust edit. So arms 7 and 8 aim at the walk
that reads those rows instead, which is what this ticket actually changed.

## The arm that is deliberately absent, and why

**`append`'s `WHERE org_id = $1` has no arm**, because removing it is a
mutation nothing can catch and the harness would be lying to say otherwise. It
was measured: the `org_isolation` policy on `secret_access` is set from the
pool key, so once `put` opens its transaction keyed to `key.org` the statement
answers per organisation whether or not a filter says so. `docs/org-scoping.md`
is explicit about what to do with a redundant guard — remove one unless they
are genuinely different layers — and these are: the `WHERE` is the query
discipline a reviewer can check on the line, the policy is the backstop for
when somebody forgets. The clause stays, it says on the line that it is the
visible half, and no arm here claims a test holds it.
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

VAULT = "crates/ft-server/src/vault.rs"
RLS = "crates/ft-server/src/isolation/rls.rs"

# **What has to be true of the tree, independent of the journal.**
#
# A count and not a presence check — `signin_policy.py`'s trap 3 turned on the
# audit itself. Every anchor is a line of code and not a phrase from a comment,
# which matters unusually much here: `vault.rs` now *discusses* `self.pool`,
# `unguarded()` and the per-organisation chain at length in its own prose, and
# an invariant that matched the prose would stay green with the code reverted.
INVARIANTS: list[tuple[str, str, int, str]] = [
    (
        VAULT,
        "        self.pool.as_org(org)",
        1,
        "keyed() keys the handle to the organisation it is given",
    ),
    (
        VAULT,
        "        let here = self.keyed(key.org);",
        # put, hand_over, open, forget, record — the five that open their own
        # handle from the key. A count, so reverting any one of them shows up.
        5,
        "the five statements that open a handle do it from the key's organisation",
    ),
    (
        VAULT,
        "        .fetch_all(&self.keyed(org.as_str()))",
        # forget_all, names_for, names_in, access. `owner_for` is
        # `fetch_optional` and is counted below.
        4,
        "the four listing statements run on their &Org parameter's handle",
    ),
    (
        VAULT,
        "        .fetch_optional(&self.keyed(org.as_str()))",
        1,
        "owner_for runs on its &Org parameter's handle",
    ),
    (
        VAULT,
        "        .fetch_optional(&self.keyed(key.org))",
        1,
        "holds runs on the key's organisation",
    ),
    (
        VAULT,
        "        .fetch_all(&self.pool.unguarded())",
        # names and verify, and only those two.
        2,
        "names and verify are the two written opt-outs",
    ),
    (
        VAULT,
        "            let expected = entry.digest(&*key, previous.get(&org).map(Vec::as_slice));",
        1,
        "verify walks one running digest per organisation",
    ),
    (
        VAULT,
        '            "SELECT digest FROM secret_access WHERE org_id = $1 ORDER BY id DESC LIMIT 1",',
        1,
        "append takes the previous digest from its own organisation",
    ),
    (
        VAULT,
        '                return Ok(Verification::Broken { at: row.get("id") });',
        1,
        "verify reports the break at the entry that does not follow",
    ),
    (
        VAULT,
        "            if stored != expected {",
        1,
        "verify compares the stored digest against the computed one",
    ),
    (
        RLS,
        '        "vault.rs",\n        2,',
        1,
        "the ratchet pins vault.rs at two opt-outs",
    ),
]

# Tests, by the name `--exact` needs.
SECOND_ORG = "api::organizations::tests::a_second_organisation_can_hold_a_credential"
NEXT_DOOR = "isolation::rls::a_credential_next_door_is_not_reachable_on_the_default_path"
TWO_ORG_CHAIN = "vault::tests::the_audit_chain_still_verifies_with_two_organisations_in_it"
CHAIN_UPGRADE = "vault::tests::the_chain_an_installation_already_has_verifies_unchanged"
WHOLE_STORE = "vault::tests::the_deployment_wide_listing_sees_every_organisation"
NOT_ANOTHERS = "vault::tests::one_organisation_cannot_read_anothers"
NO_COLLISION = "vault::tests::two_organisations_hold_the_same_name_without_collision"
UNTOUCHED = "vault::tests::an_untouched_log_verifies"
DELETED_ENTRY = "vault::tests::a_deleted_entry_is_found"
EDITED_ENTRY = "vault::tests::an_edited_entry_is_found"
RATCHET = "isolation::rls::the_guard_is_only_turned_off_where_it_is_meant_to_be"
OLD_SECRET = "vault::tests::a_secret_sealed_before_this_release_still_opens_after_the_migration"
MAIL_FILED = "mail::tests::the_relays_password_is_filed_under_the_installation_not_the_caller"

# (name, file, what it breaks, from, to, tests that should notice)
MUTATIONS = [
    (
        "put opens its transaction from the installation's handle",
        VAULT,
        "the defect this ticket fixes, restored exactly: a second "
        "organisation cannot store a credential at all — no git token, no "
        "agent credential, nothing — because `secrets` carries the "
        "`org_isolation` policy and the WITH CHECK refuses an insert naming "
        "an organisation the connection is not set to",
        "    pub async fn put(&self, key: Key<'_>, value: &str, reason: &str) -> Result<()> {\n"
        "        let here = self.keyed(key.org);",
        "    pub async fn put(&self, key: Key<'_>, value: &str, reason: &str) -> Result<()> {\n"
        "        let here = self.pool.clone();",
        # Two tests, and they fail for different reasons: the endpoint test on
        # the refused write, the isolation property on its own premise count —
        # nothing can be planted next door, so the negative it asserts would
        # have been vacuous.
        [SECOND_ORG, NEXT_DOOR],
    ),
    (
        "open reads through the installation's handle",
        VAULT,
        "a second organisation can store a credential and never read one "
        "back. The write lands, the row is there, and every `get` and "
        "`reveal` answers `None` — a workspace starting with no token and "
        "nothing in the log to say why",
        "    ) -> Result<Option<Zeroizing<String>>> {\n"
        "        let here = self.keyed(key.org);",
        "    ) -> Result<Option<Zeroizing<String>>> {\n"
        "        let here = self.pool.clone();",
        # The read-back half of the endpoint test, which a refused-write
        # assertion could never have reached.
        [SECOND_ORG],
    ),
    (
        "holds answers on the installation's handle",
        VAULT,
        "every screen that asks whether a credential is set answers `false` "
        "for a second organisation — the Secrets pane, the agent pane and "
        "the connector list all offer to connect something already connected",
        "        .fetch_optional(&self.keyed(key.org))",
        "        .fetch_optional(&self.pool)",
        [NOT_ANOTHERS, NO_COLLISION],
    ),
    (
        "names_in loses its organisation",
        VAULT,
        "the listing a Secrets screen draws runs on the installation's "
        "handle, so a second organisation's screen is empty and its "
        "repository variables never reach a session",
        # **Anchored on the SQL and not on `.fetch_all(&self.keyed(…))`**,
        # which reads identically in `forget_all`, `names_for` and `access`
        # — trap 3, and the selftest caught it as a stale anchor rather than
        # letting it edit four statements at once and report a score it had
        # not earned. The invariant count above is what notices if one of the
        # other three is reverted on its own.
        "               FROM secrets s WHERE s.org_id = $1\n"
        '              ORDER BY s.scope, s.name, s.owner",\n'
        "        )\n"
        "        .bind(org.as_str())\n"
        "        .fetch_all(&self.keyed(org.as_str()))",
        "               FROM secrets s WHERE s.org_id = $1\n"
        '              ORDER BY s.scope, s.name, s.owner",\n'
        "        )\n"
        "        .bind(org.as_str())\n"
        "        .fetch_all(&self.pool)",
        [NOT_ANOTHERS, WHOLE_STORE],
    ),
    (
        "access reads the audit log on the installation's handle",
        VAULT,
        "a second organisation's Secrets screen shows an empty history, so "
        "the one record of who touched a credential is unreachable by the "
        "people it belongs to",
        "        .bind(limit.clamp(1, 500))\n"
        "        .bind(org.as_str())\n"
        "        .fetch_all(&self.keyed(org.as_str()))",
        "        .bind(limit.clamp(1, 500))\n"
        "        .bind(org.as_str())\n"
        "        .fetch_all(&self.pool)",
        [NOT_ANOTHERS],
    ),
    (
        "keyed() does not key anything",
        VAULT,
        "every one of the eleven statements back on the installation's "
        "handle in one edit — the whole ticket reverted, with `keyed` left in "
        "place reading as though it still did something",
        "        self.pool.as_org(org)",
        "        self.pool.clone()",
        # **`mail` is named here on purpose.** The ticket's central claim is
        # that mail needs no special case because it names the installation's
        # organisation *on the key* — so the assertion that a vault keyed
        # anywhere still reaches the relay's password is a claim about
        # `keyed`, and this is the arm that holds it. With `keyed` not keying,
        # `elsewhere`'s pool decides again and the row goes out of reach,
        # which is a request acting in a second organisation unable to send
        # email.
        [SECOND_ORG, NEXT_DOOR, TWO_ORG_CHAIN, MAIL_FILED],
    ),
    (
        "verify loses its unguarded()",
        VAULT,
        "the audit of the credential store is held to one organisation, so it "
        "reports the log intact while the half it cannot see has been "
        "rewritten — a check that cannot fail over the only record this "
        "product keeps of a credential being touched",
        '             FROM secret_access ORDER BY id ASC",\n'
        "        )\n"
        "        .fetch_all(&self.pool.unguarded())",
        '             FROM secret_access ORDER BY id ASC",\n'
        "        )\n"
        "        .fetch_all(&self.pool)",
        # Caught on the *count* rather than on a refusal, which is why that
        # test's fixture is `open_for_test_owned`: there is an installation
        # row, so `verify` does not fail — it answers `Intact { entries: 2 }`
        # about half the log. The ratchet notices the opt-out going as well.
        [TWO_ORG_CHAIN, RATCHET],
    ),
    (
        "names loses its unguarded()",
        VAULT,
        "the whole-store listing is held to one organisation, so a "
        "maintenance pass over every secret silently skips every "
        "organisation but one",
        '               FROM secrets s ORDER BY s.scope, s.name, s.owner",\n'
        "        )\n"
        "        .fetch_all(&self.pool.unguarded())",
        '               FROM secrets s ORDER BY s.scope, s.name, s.owner",\n'
        "        )\n"
        "        .fetch_all(&self.pool)",
        [WHOLE_STORE, RATCHET],
    ),
    (
        "verify walks one chain across the installation again",
        VAULT,
        "the defect keying the transactions introduced, restored: `append` "
        "chains within an organisation and `verify` walks every row as one "
        "chain, so `GET /api/v1/secrets` tells every administrator on every "
        "two-organisation installation that their credential audit log has "
        "been tampered with. Measured as `Broken { at: 2 }` before it was "
        "fixed",
        "            let expected = entry.digest(&*key, previous.get(&org).map(Vec::as_slice));",
        '            let expected = entry.digest(&*key, previous.get("").map(Vec::as_slice));',
        # `previous` is still written per organisation below, so this is the
        # mismatch itself rather than a map that holds nothing — and on one
        # organisation it is still wrong, which is why the upgrade test is
        # named too.
        [TWO_ORG_CHAIN, CHAIN_UPGRADE, UNTOUCHED],
    ),
    (
        "verify reports the break at the wrong entry",
        VAULT,
        "the audit says the log is broken and points at the first entry in "
        "it rather than at the link that does not hold, so the one question "
        "this record exists to answer — where did it start — is answered "
        "wrongly on every installation",
        '                return Ok(Verification::Broken { at: row.get("id") });',
        "                return Ok(Verification::Broken { at: 1 });",
        # The arm that pins the *id* and not only the verdict, which is the
        # whole of "an installation that upgrades sees no change": the
        # pre-migration chain has to break at the same entry it always did.
        [CHAIN_UPGRADE, DELETED_ENTRY, EDITED_ENTRY, TWO_ORG_CHAIN],
    ),
    (
        "verify never reports a break",
        VAULT,
        "the audit always answers intact. Nothing fails, nothing is logged, "
        "and the tamper-evidence the digest chain exists for is gone with no "
        "symptom at all",
        "            if stored != expected {",
        "            if false {",
        # A control rather than a hole: `Intact` is what every passing
        # assertion about this function looks like, so a build that had
        # stopped comparing would satisfy all of them. Four tests, because
        # each holds a different half — fresh data, two organisations, and a
        # chain written before the migration.
        [UNTOUCHED, DELETED_ENTRY, EDITED_ENTRY, TWO_ORG_CHAIN, CHAIN_UPGRADE],
    ),
]

# Unbuffered: a run is minutes, and Python buffers stdout when it is not a tty.
print = functools.partial(print, flush=True)  # noqa: A001

RESET, BOLD = "\033[0m", "\033[1m"
GREEN, RED, YELLOW, DIM = "\033[32m", "\033[31m", "\033[33m", "\033[2m"

_APPLIED: dict[pathlib.Path, str] = {}

# A fixed path under `target/` rather than `gettempdir()`: on macOS each
# session gets its own `TMPDIR`, so a journal written by a background run is
# invisible to a `--repair` in another shell, which is the case it exists for.
JOURNAL = ROOT / "target" / "vault-keying-journal.json"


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
    credential store's source should not be the only thing certifying it put it
    back. So this asks git what changed and checks the invariants above, which
    would catch a leftover edit even if the journal were missing or wrong.

    Run it before pushing. A left-over `self.pool` in `vault.rs` is the one to
    fear: it compiles, it passes on a single-organisation installation, and it
    is the exact defect this ticket exists to remove.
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
    the audit cannot see is named rather than hidden. No compiling and no
    database: string edits and a read.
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
    # an answer for, and counting it as caught is how a harness comes to report
    # a score it has not earned.
    return 1 if counts["MISSED"] or counts["inconclusive"] else 0


if __name__ == "__main__":
    sys.exit(main())
