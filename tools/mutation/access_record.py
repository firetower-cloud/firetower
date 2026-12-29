#!/usr/bin/env python3
"""Mutation-test the access record: every assertion it rests on, one at a time.

One ticket, nineteen mutations. Each is a precise edit to the product code
that should make a named test fail, and the harness applies one at a time,
runs only the tests that claim to cover it, and reports:

    caught        the tests failed. The assertion is real.
    MISSED        the tests passed against the broken build. The assertion
                  cannot fail and is worth nothing.
    inconclusive  the build did not compile, the named tests did not run, or
                  the run did not finish. Says nothing either way, and is
                  reported separately rather than quietly counted as caught.

    ./tools/mutation/access_record.py            every mutation
    ./tools/mutation/access_record.py 7          only that one
    ./tools/mutation/access_record.py --list     what they are
    ./tools/mutation/access_record.py --repair   put a killed run's edits back
    ./tools/mutation/access_record.py --audit    is the tree free of mutations?
    ./tools/mutation/access_record.py --selftest can --audit actually fail?

`crates/ft-server/src/reached.rs` is what these are about. Its header argues
why the access record is a log line and not a table; this is what holds the
argument up.

## The traps, which are `signin_policy.py`'s — plus one it does not have

That file's header lists five ways a harness of this kind fails silently and
says the traps are the part worth copying. This copies them, and **two of
the five were hit again writing this one**, which is the best evidence they
are worth restating rather than assumed learned.

1. **Reading the wrong exit code.** → Nothing here looks at `returncode`. It
   classifies on cargo's own `N passed; N failed` line, and the absence of
   that line is inconclusive.
2. **A filter that matches no test.** → `run()` requires `passed + failed` to
   equal the number of tests named. **Hit again:** the first harness for this
   ticket passed two `-p` flags and two filters in one `cargo test`
   invocation. Cargo rejected the command outright with `error: unexpected
   argument`, the detector was only looking for `error[`, and every one of
   fifteen mutations scored *no failures* having executed no tests. A green
   matrix over a command that never ran.
3. **An anchor that matches nothing, or twice.** → Counted before applying;
   anything but 1 is inconclusive and says what it found. A `cargo fmt`
   reflow is enough to do it, and did: an anchor written before `fmt` ran
   stopped matching a block that had been rewrapped.
4. **Being killed with a mutation applied.** → Signal handlers, `atexit`, and
   a journal written to disk before each edit. **Hit again,** by trap 6.
5. **A filter mistaken for a result.** → Each mutation prints its own line
   and the summary is the last thing on stdout.

6. **A green from a window you did not own.** This is the new one, and it is
   the reason this file is in the repository rather than in `/tmp`. The first
   harness for this ticket lived at `/tmp/mutate.py` — a world-writable path
   under a generic name, holding a hard-coded `ROOT` pointing at one
   worktree. A second session on the same machine ran
   `sed -i 's|5497|5498|' /tmp/mutate.py && python3 /tmp/mutate.py`,
   believing it was adjusting a port in its own script. It was this one. For
   thirteen minutes it rewrote a worktree that was not its own, and two test
   suites that passed inside that window were passing against a tree
   carrying somebody else's mutation.

   Nobody's fault more than the shared path's — which is why the fix is
   structural rather than a warning. A harness that rewrites a specific
   checkout belongs **in** that checkout, named for what it tests, where
   `git status` can see it and `--audit` can certify it. And a run should be
   able to say what state the tree was in: `--audit` before and after is the
   habit, because a pass means nothing if you cannot say the tree was yours
   for the whole of it.

## What this does not cover, said so it is not assumed

Arm 8 mutates the **test collector** rather than the product: it removes the
`EnvFilter` from `reached::testing::Logged`. That is deliberate and it is the
only arm of its kind. Every other arm asserts something about the product;
this one asserts that the thirty-four assertions which collect *under the
shipped filter* are actually filtered, because a collector with no filter
makes all of them pass with the record emitted at `debug` — which is the
state the whole module exists to end.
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

SERVER = "crates/ft-server/src"
CORE = "crates/ft-core/src"

# **What has to be true of the tree, independent of the journal.**
#
# Each is a line of code rather than a phrase from a comment, and a count
# rather than a presence check — this module's prose quotes its own code
# often enough that a presence check would be green over a deleted statement.
INVARIANTS: list[tuple[str, str, int, str]] = [
    (
        f"{SERVER}/lib.rs",
        ".layer(axum::middleware::from_fn(reached::record));",
        1,
        "the record layer is on the API router",
    ),
    (
        f"{SERVER}/auth.rs",
        "crate::reached::Noted::came_from(&request, client.0);",
        1,
        "the gate notes where a request came from, above its early returns",
    ),
    (
        f"{SERVER}/auth.rs",
        "crate::reached::Noted::admitted(&request, &principal);",
        1,
        "the gate notes who it admitted, above the 402 and 403 doors",
    ),
    (
        f"{SERVER}/reached.rs",
        "let from = crate::auth::Caller::resolved(&policy, &request);",
        1,
        "a probe names the caller rather than the proxy in front of them",
    ),
    (
        f"{SERVER}/reached.rs",
        'if !request.uri().path().starts_with("/api/") {',
        1,
        "probe records the API namespace and leaves the interface alone",
    ),
    (
        f"{SERVER}/reached.rs",
        "        if self.spent < SUBSCRIPTIONS {",
        1,
        "a connection's subscription records are bounded per window",
    ),
    (
        f"{SERVER}/reached.rs",
        "            None => f.write_str(NONE),",
        1,
        "a door with no session says so, rather than `(unrecognised)`",
    ),
    (
        f"{CORE}/ids.rs",
        "rest.len() == MINTED_LEN",
        1,
        "an id is checked against the length its own format allows",
    ),
    (
        f"{SERVER}/api/stream.rs",
        "Topic::Sessions => (crate::reached::door::SOCKET_SESSIONS, None),",
        1,
        "a sessions subscription records no session id",
    ),
    (
        f"{SERVER}/api/auth.rs",
        "noted.signed_in(&user, home.as_ref());",
        5,
        "all five handlers that mint a session record who signed in",
    ),
    (
        f"{SERVER}/api/events.rs",
        "crate::reached::door::EVENTS,",
        1,
        "the event stream records a subscription",
    ),
    (
        f"{SERVER}/api/conversation.rs",
        "crate::reached::door::CONVERSATION,",
        1,
        "the conversation stream records a subscription",
    ),
    (
        f"{SERVER}/reached.rs",
        "    let note = noted.read();\n    tracing::info!(",
        1,
        "the request record is emitted at the level that ships",
    ),
    (
        f"{SERVER}/reached.rs",
        "pub fn subscribed(who: &Principal, door: &'static str, session: "
        "Option<&str>, cursor: Cursor) {\n    tracing::info!(",
        1,
        "the subscription record is emitted at the level that ships",
    ),
    (
        f"{SERVER}/reached.rs",
        "                .with(tracing_subscriber::EnvFilter::new(filter))",
        1,
        "the test collector runs under a filter at all",
    ),
    (
        f"{SERVER}/lib.rs",
        "app = app.fallback_service(axum::routing::any(web::serve).layer(",
        1,
        "the probe layer is on the fallback",
    ),
    # **Two absences, which the count form expresses as zero.** A mutation
    # that *adds* a line cannot be seen by checking that something is still
    # there, and both of these are edits a tidy-up could plausibly make.
    (
        f"{SERVER}/reached.rs",
        "    let whole = request.uri().to_string();",
        0,
        "nothing builds `route` from the whole URI",
    ),
    (
        f"{SERVER}/reached.rs",
        "        if self.unrecorded == 1 {",
        0,
        "`unrecorded` is written by one record, not two",
    ),
]

# Tests, as (package, exact name). A pair rather than a bare string because
# one arm's coverage spans two crates — `SessionId::well_formed` lives in
# `ft-core` and everything that leans on it is in `ft-server` — and an arm
# that could only name one of them would be claiming half its coverage.
SRV = "ft-server"
CORE_P = "ft-core"


def srv(*names):
    return [(SRV, f"reached::tests::{n}") for n in names]


MUTATIONS = [
    (
        "the request record drops to `debug`",
        f"{SERVER}/reached.rs",
        "no per-request line at the level this product ships at, which is "
        "the state the whole module exists to end",
        "    let note = noted.read();\n    tracing::info!(",
        "    let note = noted.read();\n    tracing::debug!(",
        srv(
            "a_request_produces_one_record_naming_the_principal_and_the_organisation",
            "the_record_is_info_and_not_louder",
        ),
    ),
    (
        "the subscription record drops to `debug`",
        f"{SERVER}/reached.rs",
        "the six long-lived doors stop saying who subscribed to what",
        "pub fn subscribed(who: &Principal, door: &'static str, session: "
        "Option<&str>, cursor: Cursor) {\n    tracing::info!(",
        "pub fn subscribed(who: &Principal, door: &'static str, session: "
        "Option<&str>, cursor: Cursor) {\n    tracing::debug!(",
        srv(
            "the_event_stream_records_who_subscribed_and_from_where",
            "a_topic_subscribed_on_the_socket_records_its_own_cursor",
        ),
    ),
    (
        "`route` is the whole URI rather than the matched template",
        f"{SERVER}/reached.rs",
        "the query string reaches the record, and with it the session token "
        "`EventSource` and `WebSocket` send as `?t=`",
        # **One anchor spanning the capture and the field**, because the
        # two are twenty lines apart with `next.run` between them and the
        # request is moved by the second. The first version of this arm
        # edited only the first half — it added an unused `let whole` and
        # changed nothing — so the product was untouched, both tests
        # rightly passed, and it reported MISSED. A broken mutation and a
        # worthless assertion report identically, which is why a MISSED is
        # a thing to go and read rather than a thing to believe.
        "    let method = method_of(request.method());\n"
        "    let matched = request\n"
        "        .extensions()\n"
        "        .get::<axum::extract::MatchedPath>()\n"
        "        .cloned();\n"
        "\n"
        "    let noted = Noted::default();\n"
        "    request.extensions_mut().insert(noted.clone());\n"
        "\n"
        "    let response = next.run(request).await;\n"
        "\n"
        "    let note = noted.read();\n"
        "    tracing::info!(\n"
        "        target: TARGET,\n"
        "        method,\n"
        "        route = matched\n"
        "            .as_ref()\n"
        "            .map(axum::extract::MatchedPath::as_str)\n"
        "            .unwrap_or(NO_ROUTE),",
        "    let method = method_of(request.method());\n"
        "    let whole = request.uri().to_string();\n"
        "\n"
        "    let noted = Noted::default();\n"
        "    request.extensions_mut().insert(noted.clone());\n"
        "\n"
        "    let response = next.run(request).await;\n"
        "\n"
        "    let note = noted.read();\n"
        "    tracing::info!(\n"
        "        target: TARGET,\n"
        "        method,\n"
        "        route = whole.as_str(),",
        srv(
            "the_route_is_the_template_and_not_the_path_the_caller_sent",
            "nothing_secret_reaches_the_record",
        ),
    ),
    (
        "the gate stops noting who it admitted",
        f"{SERVER}/auth.rs",
        "every record reads `principal=-`, including the refusals an "
        "incident is about",
        "    crate::reached::Noted::admitted(&request, &principal);\n",
        "",
        srv(
            "a_request_produces_one_record_naming_the_principal_and_the_organisation",
            "a_request_the_gate_refuses_still_names_who_was_refused",
        ),
    ),
    (
        "the gate stops noting where a request came from",
        f"{SERVER}/auth.rs",
        "an unauthenticated request has no identifier at all — the address "
        "is the only thing it was ever going to have",
        "    crate::reached::Noted::came_from(&request, client.0);\n",
        "",
        srv(
            "an_unauthenticated_request_is_recorded_as_unidentified",
            "from_is_the_caller_and_not_the_proxy",
        ),
    ),
    (
        "`Noted::admitted` moves below the 402 and 403 doors",
        f"{SERVER}/auth.rs",
        "a refusal cannot say who was refused, which is most of the way to "
        "no record at all",
        "    crate::reached::Noted::admitted(&request, &principal);\n\n"
        "    // Signed in, and allowed to do exactly one thing.",
        "    // Signed in, and allowed to do exactly one thing.",
        srv("a_request_the_gate_refuses_still_names_who_was_refused"),
    ),
    (
        "the record layer comes off the API router",
        f"{SERVER}/lib.rs",
        "no request record anywhere, which is where this started",
        "        .layer(axum::middleware::from_fn(reached::record));",
        "        ;",
        srv(
            "a_request_produces_one_record_naming_the_principal_and_the_organisation",
            "an_unauthenticated_request_is_recorded_as_unidentified",
        ),
    ),
    (
        "the test collector loses its filter",
        f"{SERVER}/reached.rs",
        "every assertion that a record arrives *under the shipped filter* "
        "becomes an assertion that it arrives at any level at all",
        "                .with(tracing_subscriber::EnvFilter::new(filter))\n",
        "",
        srv("the_filter_is_doing_something"),
    ),
    (
        "`SessionId::well_formed` accepts anything",
        f"{CORE}/ids.rs",
        "a session token sent as a path parameter is written to the record "
        "verbatim, and a 200 KB `id` writes 200 KB",
        '                let Some(rest) = s.strip_prefix(concat!($prefix, "_")) else {\n'
        "                    return false;\n"
        "                };\n"
        "                rest.len() == MINTED_LEN\n"
        "                    && rest\n"
        "                        .bytes()\n"
        "                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())",
        "                let _ = s;\n                true",
        [(CORE_P, "ids::tests::only_something_this_minted_is_well_formed")]
        + srv(
            "a_token_in_a_path_parameter_is_not_written",
            "a_flood_of_subscriptions_cannot_roll_the_log_away",
        ),
    ),
    (
        "the per-connection budget is removed",
        f"{SERVER}/reached.rs",
        "a `sub` in a loop is an unbounded number of records from one "
        "authenticated act — evidence destruction at the attacker's pace",
        "        if self.spent < SUBSCRIPTIONS {",
        "        if true {",
        srv("a_connection_past_its_budget_stops_recording_and_says_so"),
    ),
    (
        "the over-budget record comes back on the crossing frame",
        f"{SERVER}/reached.rs",
        "`unrecorded` appears on two records meaning two different things — "
        "a running count and a total — so a reader summing them is wrong",
        "        self.unrecorded += 1;\n    }",
        "        self.unrecorded += 1;\n"
        "        if self.unrecorded == 1 {\n"
        "            self.over(who, 1);\n"
        "        }\n    }",
        srv("a_connection_past_its_budget_stops_recording_and_says_so"),
    ),
    (
        "a door with no session reads `(unrecognised)`",
        f"{SERVER}/reached.rs",
        "*this door has no session* and *this is not a session id* become "
        "one answer, and a reader cannot tell a caller who sent nothing "
        "from one who sent something unusable",
        "            None => f.write_str(NONE),",
        "            None => f.write_str(UNRECOGNISED),",
        srv(
            "a_sessions_subscription_records_no_session",
            "the_event_stream_records_who_subscribed_and_from_where",
        ),
    ),
    (
        "the event stream stops recording a subscription",
        f"{SERVER}/api/events.rs",
        "the door that leaked goes back to saying nothing about who "
        "subscribed or from what cursor",
        "    crate::reached::subscribed(\n"
        "        &principal,\n"
        "        crate::reached::door::EVENTS,\n"
        "        None,\n"
        "        if resume_from == i64::MAX {\n"
        "            crate::reached::Cursor::Live\n"
        "        } else {\n"
        "            crate::reached::Cursor::After(resume_from)\n"
        "        },\n"
        "    );\n",
        "",
        srv(
            "the_event_stream_records_who_subscribed_and_from_where",
            "a_resuming_subscription_records_its_cursor",
        ),
    ),
    (
        "the conversation stream stops recording a subscription",
        f"{SERVER}/api/conversation.rs",
        "the sixth door goes quiet — which it was, with nothing holding it: "
        "deleting this call once left the whole suite green",
        "    crate::reached::subscribed(\n"
        "        &principal,\n"
        "        crate::reached::door::CONVERSATION,\n"
        "        Some(id.as_str()),\n"
        "        crate::reached::Cursor::from_client(Some(resume_from_header(&headers))),\n"
        "    );\n",
        "",
        srv(
            "the_conversation_stream_records_who_subscribed_and_to_what",
            "a_token_in_the_conversation_path_is_not_written",
        ),
    ),
    (
        "a `sessions` subscription records the id the server ignores",
        f"{SERVER}/api/stream.rs",
        "a field answering a question nobody asked, filled in by whoever is "
        "asking — `Sub.id` is documented as ignored on this topic",
        "        Topic::Sessions => (crate::reached::door::SOCKET_SESSIONS, None),",
        "        Topic::Sessions => (crate::reached::door::SOCKET_SESSIONS, id),",
        srv("a_sessions_subscription_records_no_session"),
    ),
    (
        "one of the five sign-ins stops naming anybody",
        f"{SERVER}/api/auth.rs",
        "a successful sign-in reads `principal=-`. On a `code+password` or "
        "Google installation that is every way in",
        # **Anchored on `login`'s, uniquely.** The bare call is identical
        # in all five handlers, which is the whole point of them — and
        # which made the first version of this arm match five times and
        # report inconclusive. Trap 3, caught by `--selftest` before a run
        # of nineteen arms spent an hour on it.
        '    noted.signed_in(&user, home.as_ref());\n'
        "\n"
        '    tracing::info!(user = %user.username, "signed in");',
        '    let _ = (&noted, &user);\n'
        "\n"
        '    tracing::info!(user = %user.username, "signed in");',
        srv("a_successful_sign_in_names_who_signed_in", "every_sign_in_says_who_signed_in"),
    ),
    (
        "the probe layer comes off the fallback",
        f"{SERVER}/lib.rs",
        "probing for routes a deployment does not have leaves no record, "
        "which is the request an incident most wants to count",
        "        app = app.fallback_service(axum::routing::any(web::serve).layer(\n"
        "            axum::middleware::from_fn_with_state(policy.clone(), reached::probe),\n"
        "        ));",
        "        app = app.fallback(web::serve);",
        srv(
            "probing_for_a_route_that_does_not_exist_is_recorded",
            "a_token_on_an_unmatched_path_is_not_written",
        ),
    ),
    (
        "probe loses its `/api/` guard",
        f"{SERVER}/reached.rs",
        "every asset request behind every page load is recorded — volume "
        "for none of the value, and the one mutation that distinguishes "
        "`the_web_application_is_not_recorded` from its neighbour",
        '    if !request.uri().path().starts_with("/api/") {\n'
        "        return next.run(request).await;\n"
        "    }\n\n",
        "",
        srv("the_web_application_is_not_recorded"),
    ),
    (
        "a probe reads the peer rather than the caller",
        f"{SERVER}/reached.rs",
        "behind a load balancer every scanner on the internet collapses to "
        "one address, in the records that exist to count them",
        "    let from = crate::auth::Caller::resolved(&policy, &request);",
        "    let _ = &policy;\n    let from = crate::auth::Caller::of(request.extensions());",
        srv("from_is_the_caller_and_not_the_proxy"),
    ),
]

print = functools.partial(print, flush=True)  # noqa: A001

RESET, BOLD = "\033[0m", "\033[1m"
GREEN, RED, YELLOW, DIM = "\033[32m", "\033[31m", "\033[33m", "\033[2m"

_APPLIED: dict[pathlib.Path, str] = {}
JOURNAL = ROOT / "target" / "access-record-journal.json"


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
    So this asks git what changed and checks the invariants above.

    Run it before pushing — and, because of trap 6, before trusting any test
    run you started while this could have been going.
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
    database, so there is no reason not to run it.

    It is also the only thing that catches a stale anchor before a run of
    nineteen arms spends an hour reporting inconclusive — trap 3.
    """
    print(f"{BOLD}can the audit see each mutation?{RESET}\n")
    unseen = []
    for n, (name, rel, _breaks, old_s, new_s, _tests) in enumerate(MUTATIONS, 1):
        path = ROOT / rel
        original = path.read_text()
        found = original.count(old_s)
        if found != 1:
            print(f"{YELLOW}  ?{RESET} {n:3}. {name} {DIM}— anchor matches {found} times{RESET}")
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
    """Run exactly these tests, in whatever packages they live in.

    Grouped by package and run once each, because one `cargo test` cannot
    take two `-p` flags and a filter — the mistake that made this harness's
    first run report fifteen false greens. Trap 2.
    """
    wanted: dict[str, list[str]] = {}
    for pkg, name in tests:
        wanted.setdefault(pkg, []).append(name)

    caught = 0
    for pkg, names in wanted.items():
        args = ["cargo", "test", "-p", pkg, "--lib", "--"]
        args += names
        args += ["--exact", "--test-threads=4"]
        try:
            done = subprocess.run(
                args, cwd=ROOT, env=env, capture_output=True, text=True, timeout=TIMEOUT
            )
        except subprocess.TimeoutExpired:
            return "inconclusive", f"{pkg} did not finish inside {TIMEOUT}s"
        out = done.stdout + done.stderr
        if "error[E" in out or "error: could not compile" in out or "error: unexpected" in out:
            first = next((l for l in out.splitlines() if l.startswith("error")), "a compile error")
            return "inconclusive", f"{pkg} did not build: {first[:110]}"
        ran = re.search(r"(\d+) passed; (\d+) failed", out)
        if not ran:
            return "inconclusive", f"{pkg}: no test result line in the output"
        passed, failed = int(ran.group(1)), int(ran.group(2))
        if passed + failed != len(names):
            return (
                "inconclusive",
                f"{pkg}: {passed + failed} of {len(names)} named tests ran — a name is wrong",
            )
        caught += failed

    if caught:
        return "caught", f"{caught} of {len(tests)} failed"
    return "MISSED", f"all {len(tests)} passed against the broken build"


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
    # point this at the container you actually started — and point it at a
    # throwaway one: `public` is on the test search path, so a database that
    # has run `just dev` can make a test pass that would fail on a clean one.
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
            print(f"      tests:  {', '.join(t for _p, t in tests)}")
        results.append((n, name, outcome, detail))

    print()
    counts = {k: sum(1 for r in results if r[2] == k) for k in ("caught", "MISSED", "inconclusive")}
    print(
        f"{BOLD}{counts['caught']} caught, {counts['MISSED']} missed, "
        f"{counts['inconclusive']} inconclusive{RESET}"
    )
    return 1 if counts["MISSED"] or counts["inconclusive"] else 0


if __name__ == "__main__":
    sys.exit(main())
