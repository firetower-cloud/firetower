#!/usr/bin/env python3
"""Mutation-test the sign-in policy's assertions.

Every new check in this ticket is paired below with a precise, single-purpose
edit to the product code that should make it fail. The harness applies one at
a time, runs only the tests that claim to cover it, and reports:

    caught        the tests failed. The assertion is real.
    MISSED        the tests passed against the broken build. The assertion
                  cannot fail and is worth nothing.
    inconclusive  the build did not compile, or the run did not finish. Says
                  nothing either way, and is reported separately rather than
                  being quietly counted as caught — which is the failure mode
                  of every mutation harness that reports two outcomes.

    ./tools/mutation/signin_policy.py            every mutation
    ./tools/mutation/signin_policy.py 3 7        only those
    ./tools/mutation/signin_policy.py --list     what they are
"""
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parents[2]
TIMEOUT = 1500

# (name, file, what it breaks, from, to, tests that should notice)
MUTATIONS = [
    (
        "set_email keeps the old proof",
        "crates/ft-server/src/accounts.rs",
        "proving one address and then changing it carries the proof across",
        "UPDATE users u SET email = $2, email_proven_at = NULL FROM principals p",
        "UPDATE users u SET email = $2 FROM principals p",
        ["api::auth::tests::changing_the_address_takes_the_proof_with_it"],
    ),
    (
        "prove_email ignores which address",
        "crates/ft-server/src/accounts.rs",
        "a code for an address that has since moved proves the new one",
        "WHERE id = $1 AND lower(email) = lower($2)",
        "WHERE id = $1 AND ($2 = $2)",
        ["api::auth::tests::a_code_for_an_address_that_has_since_moved_proves_nothing"],
    ),
    (
        "a password claims to prove an address",
        "crates/ft-server/src/auth/policy.rs",
        "require_proven_email can be switched on over a bare password",
        ".any(|s| matches!(s, Step::Code | Step::Google))",
        ".any(|s| matches!(s, Step::Password | Step::Code | Step::Google))",
        [
            "auth::policy::tests::a_way_proves_an_address_when_one_of_its_steps_does",
            "api::auth::tests::requiring_a_proven_address_is_refused_while_a_password_stands",
        ],
    ),
    (
        "would_not_prove never objects",
        "crates/ft-server/src/auth/policy.rs",
        "the proven-address requirement is stored with nothing holding it",
        "        if !next.require_proven_email {\n            return Vec::new();\n        }",
        "        if true {\n            return Vec::new();\n        }",
        ["api::auth::tests::requiring_a_proven_address_is_refused_while_a_password_stands"],
    ),
    (
        "silence means every way rather than a password",
        "crates/ft-server/src/auth/policy.rs",
        "an installation that configures nothing gains ways it never asked for",
        ".unwrap_or(if narrowed { true } else { *w == Way::Password })",
        ".unwrap_or(true)",
        [
            "auth::policy::tests::an_installation_that_has_configured_nothing_signs_in_with_a_password",
            "upgrade::an_installation_that_configures_nothing_signs_in_exactly_as_it_did",
            "api::auth::tests::a_deployment_that_configures_nothing_signs_in_with_a_password",
        ],
    ),
    (
        "the operator's allowlist is not a ceiling",
        "crates/ft-server/src/auth/policy.rs",
        "a way outside FIRETOWER_AUTH_METHODS is accepted",
        "    let ceiling: &[Way] = allowed.unwrap_or(Way::EVERY);\n    let narrowed = allowed.is_some();",
        "    let ceiling: &[Way] = Way::EVERY;\n    let narrowed = allowed.is_some();",
        ["auth::policy::tests::an_allowlist_narrows_without_being_stored"],
    ),
    (
        "password_way ignores whether the way can be walked",
        "crates/ft-server/src/auth/policy.rs",
        "a relay that stops working locks every account out at once",
        ".find(|w| ways.contains(w) && w.completable(there))",
        ".find(|w| ways.contains(w))",
        [
            "api::auth::tests::a_relay_that_stops_working_falls_back_rather_than_locking_everybody_out"
        ],
    ),
    (
        "login signs a bare password in where a code is required",
        "crates/ft-server/src/api/auth.rs",
        "a deployment that asks for two steps admits people on one",
        "if state.sign_in.password_way(&there).await == Some(Way::PasswordCode) {\n        return Err(ApiError::new(ErrorCode::Unauthorized, copy::NEEDS_A_CODE));\n    }",
        "if false {\n        return Err(ApiError::new(ErrorCode::Unauthorized, copy::NEEDS_A_CODE));\n    }",
        ["api::auth::tests::a_password_alone_is_not_a_session_where_a_code_is_asked_for"],
    ),
    (
        "a correct code is not consumed",
        "crates/ft-server/src/auth/challenge.rs",
        "one code opens any number of sessions",
        "        let address = live.address.clone();\n        held.remove(&user_id);\n        return Ok(Answered { user_id, address });",
        "        let address = live.address.clone();\n        return Ok(Answered { user_id, address });",
        [
            "auth::challenge::tests::the_right_code_opens_it_once_and_then_it_is_gone",
            "api::auth::tests::a_wrong_code_is_refused_and_so_is_a_used_one",
        ],
    ),
    (
        "a new code hands back a fresh allowance of guesses",
        "crates/ft-server/src/auth/challenge.rs",
        "five guesses becomes five per request, for ever",
        "            // Wrong guesses are deliberately carried over. See the module\n            // documentation: without this, asking for another code is a way\n            // to buy another five.\n            ..entry",
        "            wrong: 0,\n            since: entry.since,\n            // mutated: the carry-over is gone\n            ..Guessing::fresh()",
        ["auth::challenge::tests::asking_for_another_code_does_not_buy_more_guesses"],
    ),
    (
        "codes are issued without limit",
        "crates/ft-server/src/auth/challenge.rs",
        "whoever has the password can make this Firetower send mail all day",
        "    if entry.issued >= ISSUED {",
        "    if false {",
        ["auth::challenge::tests::only_so_many_codes_go_out_in_one_window"],
    ),
    (
        "a code never expires",
        "crates/ft-server/src/auth/challenge.rs",
        "a code left on a screen is a credential for ever",
        "    if Instant::now() >= live.expires {",
        "    if false {",
        ["auth::challenge::tests::a_code_that_has_run_out_is_no_longer_an_answer"],
    ),
    (
        "a code is compared by length alone",
        "crates/ft-server/src/auth/challenge.rs",
        "any eight digits answer any challenge",
        "    a.bytes()\n        .zip(b.bytes())\n        .fold(0u8, |acc, (x, y)| acc | (x ^ y))\n        == 0",
        "    true",
        [
            "auth::challenge::tests::comparing_codes_is_about_the_value_and_not_the_timing",
            "auth::challenge::tests::five_wrong_guesses_end_the_attempt",
        ],
    ),
    (
        "a challenge is answerable without its handle",
        "crates/ft-server/src/auth/challenge.rs",
        "the second step is reachable by anybody, for anybody",
        ".find(|(_, g)| g.live.as_ref().is_some_and(|l| l.id == id))",
        ".find(|(_, g)| g.live.is_some())",
        ["auth::challenge::tests::a_challenge_cannot_be_answered_without_its_handle"],
    ),
    (
        "a switched-off account is let in by a code in flight",
        "crates/ft-server/src/api/auth.rs",
        "offboarding is undone by a code sent before it",
        "        .user_by_id(&who)\n        .await?\n        .filter(|u| !u.disabled)",
        "        .user_by_id(&who)\n        .await?",
        [
            "api::auth::tests::an_account_switched_off_while_a_code_was_in_flight_is_not_let_in"
        ],
    ),
    (
        "the migration seeds an opinion about every way",
        "migrations/server/20261212120000_auth_policy.sql",
        "an upgrade writes a policy on the administrator's behalf",
        "insert into auth_policy (singleton) values (true);",
        "insert into auth_policy (singleton, ways) values (true, array['password', 'password+code', 'google']);",
        [
            "upgrade::an_installation_that_configures_nothing_signs_in_exactly_as_it_did",
            "api::auth::tests::the_seeded_policy_has_no_opinion_about_anything",
        ],
    ),
    (
        "every address reads as proven",
        "crates/ft-server/src/accounts.rs",
        "an upgrade claims to have proven addresses nobody has checked",
        "        email_proven: r\n            .try_get::<Option<chrono::DateTime<chrono::Utc>>, _>(\"email_proven_at\")\n            .ok()\n            .flatten()\n            .is_some(),",
        "        email_proven: true,",
        [
            "upgrade::an_installation_that_configures_nothing_signs_in_exactly_as_it_did",
            "api::auth::tests::a_deployment_that_configures_nothing_signs_in_with_a_password",
            "api::auth::tests::changing_the_address_takes_the_proof_with_it",
        ],
    ),
    (
        "the trusted proxy stops being advertised",
        "crates/ft-server/src/auth/policy.rs",
        "a shipped way in disappears in a rebase and nothing says so",
        "        if self.policy.names_a_proxy() {\n            said.push(\"proxy\");\n        }",
        "        if false {\n            said.push(\"proxy\");\n        }",
        [
            "api::auth::tests::a_trusted_proxy_is_reported_beside_the_ways_and_is_not_one_of_them"
        ],
    ),
    (
        "a policy with no way in is stored",
        "crates/ft-server/src/api/auth.rs",
        "an administrator locks themselves and everybody else out in one request",
        "    if would_be.is_empty() {\n        return Err(ApiError::new(ErrorCode::InvalidRequest, copy::NO_WAY_IN));\n    }",
        "    if false {\n        return Err(ApiError::new(ErrorCode::InvalidRequest, copy::NO_WAY_IN));\n    }",
        [
            "api::auth::tests::a_policy_with_no_way_in_is_refused",
            "api::auth::tests::a_trusted_proxy_is_reported_beside_the_ways_and_is_not_one_of_them",
        ],
    ),
    (
        "the locked-door check runs against the fallback",
        "crates/ft-server/src/api/auth.rs",
        "forbidding every way is accepted because effective() un-forbids them",
        "    let would_be = standing(\n        state.sign_in.floor().allowed(),\n        state.sign_in.floor().is_disabled(),\n        &next,\n    );",
        "    let would_be = crate::auth::policy::effective(\n        state.sign_in.floor().allowed(),\n        state.sign_in.floor().is_disabled(),\n        &next,\n    );",
        ["api::auth::tests::a_policy_with_no_way_in_is_refused"],
    ),
    (
        "the operator's ceiling is not enforced at the endpoint",
        "crates/ft-server/src/api/auth.rs",
        "a crafted request permits a way the operator forbids",
        "    if let Some(allowed) = state.sign_in.floor().allowed() {\n        if let Some(refused) = body.permit.iter().find(|w| !allowed.contains(w)) {",
        "    if let Some(allowed) = state.sign_in.floor().allowed() {\n        if let Some(refused) = body.permit.iter().find(|w| allowed.contains(w) && false) {",
        ["api::auth::tests::permitting_a_way_the_operator_forbids_is_refused"],
    ),
    (
        "anybody may change how people sign in",
        "crates/ft-server/src/api/auth.rs",
        "a member rewrites the deployment's sign-in policy",
        '    if user.role != "admin" {',
        '    if false {',
        ["api::auth::tests::only_an_administrator_may_read_or_change_it"],
    ),
    (
        "a change does not remove what it forbids",
        "crates/ft-server/src/auth/policy.rs",
        "permitted and forbidden drift into holding the same way",
        ".filter(|w| !removed.contains(w)),",
        ".filter(|w| !removed.is_empty() || !removed.contains(w)),",
        ["auth::policy::tests::a_change_touches_only_the_ways_it_names"],
    ),
    (
        "an administrator with no address may lock themselves out",
        "crates/ft-server/src/api/auth.rs",
        "the one person who could undo it is the one shut out",
        "        if who.email.as_deref().map(str::trim).unwrap_or(\"\").is_empty() {",
        "        if false {",
        [
            "api::auth::tests::an_administrator_with_no_address_cannot_make_a_code_the_only_way_in"
        ],
    ),
    (
        "every code is the same code",
        "crates/ft-server/src/auth/challenge.rs",
        "the second step is a constant",
        "        let drawn = OsRng.next_u32();",
        "        let drawn = 12345678u32;",
        ["auth::challenge::tests::a_code_is_eight_digits_and_not_the_same_one_twice"],
    ),
    (
        "the whole address is shown to whoever got the password right",
        "crates/ft-server/src/auth/copy.rs",
        "a mailbox is disclosed to somebody who may not own it",
        '            format!("{first}•••@{domain}")',
        '            format!("{first}{}@{domain}", &local[1..])',
        [
            "auth::copy::tests::an_address_is_masked_to_its_first_letter_and_its_domain",
            "api::auth::tests::the_code_that_arrives_opens_a_session_and_proves_the_address",
        ],
    ),
    (
        "an allowlist that names nothing reads as no allowlist",
        "crates/ft-server/src/auth/policy.rs",
        "a deployment that thinks it restricted sign-in did not",
        "    if ways.is_empty() {\n        bail!(\"{METHODS_ENV} is set and names no way in. Unset it to permit all of them.\");\n    }",
        "    if ways.is_empty() {\n        return Ok(None);\n    }",
        ["auth::policy::tests::the_operators_allowlist_is_read_or_refused"],
    ),
    (
        "mail is assumed to work",
        "crates/ft-server/src/auth/policy.rs",
        "the exact defect #565 shipped: the arm is never read",
        "            mail: mail_is_available(state).await,",
        "            mail: true,",
        [
            "api::auth::tests::a_way_that_needs_mail_may_be_permitted_before_mail_exists",
            "api::auth::tests::a_code_asked_for_where_there_is_none_is_refused",
        ],
    ),
    (
        "a Google client is assumed to exist",
        "crates/ft-server/src/auth/policy.rs",
        "a way nothing in this build can finish is advertised",
        "async fn google_client_registered(_state: &crate::AppState) -> bool {\n    false\n}",
        "async fn google_client_registered(_state: &crate::AppState) -> bool {\n    true\n}",
        ["api::auth::tests::a_policy_nothing_here_can_finish_is_refused"],
    ),
    (
        "an account with no address is refused rather than admitted",
        "crates/ft-server/src/api/auth.rs",
        "a hosted container shuts out the one account that could add an address",
        'if user.email.as_deref().map(str::trim).unwrap_or("").is_empty() {\n            tracing::error!(',
        'if false {\n            tracing::error!(',
        ["api::auth::tests::an_account_with_no_address_still_gets_in_and_is_told_why"],
    ),
    (
        "the email_proven_at column is never added",
        "migrations/server/20261212120100_email_proven.sql",
        "the fact the next ticket reads does not exist",
        "alter table users add column email_proven_at timestamptz;",
        "alter table users add column email_proven_at_unused timestamptz;",
        [
            "upgrade::an_upgrade_leaves_every_existing_address_unproven_and_nothing_refused",
            "api::auth::tests::the_code_that_arrives_opens_a_session_and_proves_the_address",
        ],
    ),
]

RESET, BOLD = "\033[0m", "\033[1m"
GREEN, RED, YELLOW, DIM = "\033[32m", "\033[31m", "\033[33m", "\033[2m"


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
        first = next(
            (l for l in out.splitlines() if l.startswith("error")), "a compile error"
        )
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
    if "--list" in argv:
        for i, m in enumerate(MUTATIONS, 1):
            print(f"{i:3}. {m[0]}\n     → {m[2]}")
        return 0

    wanted = [int(a) for a in argv if a.isdigit()] or list(
        range(1, len(MUTATIONS) + 1)
    )

    env = dict(os.environ)
    env.setdefault(
        "DATABASE_URL", "postgres://firetower:firetower@127.0.0.1:5462/firetower"
    )

    results = []
    for n in wanted:
        name, rel, breaks, old, new, tests = MUTATIONS[n - 1]
        path = ROOT / rel
        original = path.read_text()
        if original.count(old) != 1:
            results.append((n, name, "inconclusive", f"the anchor matches {original.count(old)} times, not 1"))
            print(f"{YELLOW}  ?{RESET} {n:3}. {name} {DIM}— anchor matches {original.count(old)} times{RESET}")
            continue

        backup = tempfile.NamedTemporaryFile(delete=False, suffix=path.suffix)
        backup.write(original.encode())
        backup.close()
        path.write_text(original.replace(old, new))
        started = time.time()
        try:
            outcome, detail = run(tests, env)
        finally:
            shutil.copyfile(backup.name, path)
            os.unlink(backup.name)
        took = int(time.time() - started)

        mark = {"caught": f"{GREEN} ok{RESET}", "MISSED": f"{RED}!!{RESET} ", "inconclusive": f"{YELLOW}  ?{RESET}"}[outcome]
        print(f"{mark} {n:3}. {name} {DIM}— {detail}, {took}s{RESET}")
        if outcome != "caught":
            print(f"      breaks: {breaks}")
            print(f"      tests:  {', '.join(tests)}")
        results.append((n, name, outcome, detail))

    print()
    counts = {k: sum(1 for r in results if r[2] == k) for k in ("caught", "MISSED", "inconclusive")}
    print(f"{BOLD}{counts['caught']} caught, {counts['MISSED']} missed, {counts['inconclusive']} inconclusive{RESET}")
    # Written outside the repository: it is the record of one run, not a
    # thing to commit.
    pathlib.Path(tempfile.gettempdir(), "signin-policy-mutations.json").write_text(
        json.dumps([{"n": n, "name": nm, "outcome": o, "detail": d} for n, nm, o, d in results], indent=2) + "\n"
    )
    print(f"{DIM}the run is in {tempfile.gettempdir()}/signin-policy-mutations.json{RESET}")
    # A miss is a failure. So is an inconclusive: it is a mutation nobody has
    # an answer for, and counting it as caught is how a harness comes to
    # report a score it has not earned.
    return 1 if counts["MISSED"] or counts["inconclusive"] else 0


if __name__ == "__main__":
    sys.exit(main())
