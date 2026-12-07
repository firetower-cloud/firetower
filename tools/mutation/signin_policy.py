#!/usr/bin/env python3
"""Mutation-test the sign-in policy's assertions.

Every new check in this ticket is paired below with a precise, single-purpose
edit to the product code that should make it fail. The harness applies one at
a time, runs only the tests that claim to cover it, and reports:

    caught        the tests failed. The assertion is real.
    MISSED        the tests passed against the broken build. The assertion
                  cannot fail and is worth nothing.
    inconclusive  the build did not compile, the named tests did not run, or
                  the run did not finish. Says nothing either way, and is
                  reported separately rather than quietly counted as caught.

    ./tools/mutation/signin_policy.py            every mutation
    ./tools/mutation/signin_policy.py 3 7        only those
    ./tools/mutation/signin_policy.py --list     what they are
    ./tools/mutation/signin_policy.py --repair   put a killed run's edits back
    ./tools/mutation/signin_policy.py --audit    is the tree free of mutations?
    ./tools/mutation/signin_policy.py --selftest can --audit actually fail?

## Read this first

**The first version of `--audit` in this very file could not fail.** Its
invariant for `set_email` was the phrase `email_proven_at = NULL`, and that
phrase also appears in the doc comment two lines above the statement it was
checking — so deleting the statement left the check green, against the exact
defect it was written for. **Trap 3 inside the tool written to catch trap 3.**

It was found by planting a mutation by hand rather than by trusting it, and
that is the whole lesson: **a check you have not watched fail is not a
check.** `--selftest` exists because of it — it plants all of the mutations
below and reports which ones `--audit` can actually see, so the coverage is a
measured number and not an assumption.

## Five traps, every one of which has been walked into in this programme

**This harness is the fifth of its kind here and the four before it all
failed silently** — every one found by somebody noticing rather than by
anything going red, which is the same defect the product code keeps being
audited for, reproduced in the tool built to find it. They are written down
here because the next person will otherwise build a sixth:

1. **Reading the wrong exit code.** A harness with `set -o pipefail`
   returned *cargo's* status rather than grep's and reported **every** arm
   MISSED, including the ones it caught. → This one never looks at
   `returncode`. It classifies on cargo's own `N passed; N failed` line, and
   treats the absence of that line as inconclusive.
2. **A filter that matches no test.** `--exact` against a name that does not
   exist runs nothing, reports zero failures, and reads as MISSED — testing
   that a test which does not exist does not fail. → `run()` requires
   `passed + failed` to equal the number of tests named, and calls a
   mismatch inconclusive with "a name is wrong".
3. **An anchor that matches nothing, or twice.** A mutation whose `from`
   string has drifted (a `cargo fmt` reflow is enough) silently edits
   nothing, the tests pass, and it reads as MISSED. → Checked before
   applying; a count other than 1 is inconclusive and says what it found.
4. **Being killed with a mutation applied.** A `try/finally` does not run on
   a signal, and one harness left its edit in the working tree — *the exact
   defect that ticket existed to fix*, reading as somebody's uncommitted
   work. → Three layers: signal handlers, `atexit`, and a **journal written
   to disk before each edit**, which is the only one that survives
   `SIGKILL`. `--repair` replays it; `--audit` answers the question without
   consulting it at all, because a tool that has surprised you once should
   not be what certifies itself.
5. **A filter mistaken for a result.** Piping a run through `grep` and
   reading silence as success — which hid a real suite failure from the
   author of this file within an hour of them writing it. → Nothing here
   needs an external filter: every mutation prints its own line, and the
   summary is the last thing on stdout.

## `--audit` is the second net, and it is meant to see less

It sees **15 of the 32** mutations below. That is not a gap to close. The
journal and `--repair` are what restore a killed run; the audit exists to
catch what the journal cannot know about, which is why it must not consult
it — and a second check that shares *none* of the first one's assumptions is
worth more than one that sees everything by reusing its bookkeeping. The
failure being defended against is the journal being wrong, and a check that
trusts the journal cannot see that.

What makes the 15 trustworthy is that the other 17 are **named** by
`--selftest` rather than assumed. Whoever needs them can decide to pay for
them.

**What this file deliberately does not do** is generalise. There is one
consumer, so a shared engine with per-ticket mutation tables would be an
abstraction guessed at rather than derived. The traps above are the part
worth copying; take them and leave the rest.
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
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parents[2]
TIMEOUT = 1500

# **What has to be true of the tree, independent of the journal.**
#
# A count and not a presence check. The first version of this list asked only
# whether `email_proven_at = NULL` appeared *somewhere* in `accounts.rs`, and
# the doc comment two lines above the statement said it too — so deleting the
# statement left the check green. Trap 3 from the header, inside the thing
# written to catch it.
#
# Deliberately **not** derived from `MUTATIONS`: a list computed from the
# thing it checks agrees with it by construction. `--selftest` is what ties
# the two together, by planting each mutation and requiring this to notice.
INVARIANTS: list[tuple[str, str, int, str]] = [
    (
        "crates/ft-server/src/accounts.rs",
        "SET email = $2, email_proven_at = NULL",
        1,
        "set_email clears the proof",
    ),
    (
        "crates/ft-server/src/accounts.rs",
        "SET email_proven_at = now()",
        1,
        "finishing a code writes the proof",
    ),
    (
        "crates/ft-server/src/auth/policy.rs",
        "matches!(s, Step::Code | Step::Google)",
        2,
        "only a code or Google proves an address (the rule, and the test that "
        "re-derives it)",
    ),
    (
        "crates/ft-server/src/auth/policy.rs",
        # `on_by_default` is what the `unwrap_or` reads now — see its own
        # documentation for why `code+password` joined `password` there.
        # The anchor is the function rather than the call site, because the
        # call site is a `filter` closure a formatter reflows.
        "    matches!(way, Way::Password | Way::CodeThenPassword)",
        1,
        "silence means a password, and the way no account with one can walk",
    ),
    (
        "crates/ft-server/src/auth/policy.rs",
        "ways.contains(w) && w.completable(there)",
        1,
        "password_way only offers a way that can be walked",
    ),
    (
        "crates/ft-server/src/auth/policy.rs",
        "mail: mail_is_available(state).await",
        1,
        "the mail arm is read rather than hardcoded",
    ),
    (
        "crates/ft-server/src/auth/challenge.rs",
        "held.remove(&user_id);",
        1,
        "a correct code is consumed",
    ),
    (
        "crates/ft-server/src/auth/challenge.rs",
        "if entry.issued >= ISSUED {",
        1,
        "codes are rationed",
    ),
    (
        "crates/ft-server/src/auth/challenge.rs",
        "if Instant::now() >= live.expires {",
        1,
        "a code expires",
    ),
    (
        "crates/ft-server/src/auth/challenge.rs",
        "fold(0u8, |acc, (x, y)| acc | (x ^ y))",
        1,
        "a code is compared in constant time, by value",
    ),
    (
        "crates/ft-server/src/api/auth.rs",
        "copy::NO_WAY_IN",
        3,
        "a locked door is refused (the check, and two tests)",
    ),
    (
        "crates/ft-server/src/api/auth.rs",
        '.filter(|u| !u.disabled)',
        1,
        "a switched-off account is not let in by a code in flight",
    ),
    (
        "crates/ft-server/src/auth/challenge.rs",
        "g.live.as_ref().is_some_and(|l| l.id == id)",
        1,
        "a challenge is reachable only with its handle",
    ),
    (
        "crates/ft-server/src/api/auth.rs",
        'if user.role != "admin" {',
        1,
        "only an administrator changes the policy",
    ),
    (
        "crates/ft-server/src/auth/copy.rs",
        'format!("{first}\u2022\u2022\u2022@{domain}")',
        1,
        "an address is masked",
    ),
    (
        "migrations/server/20261212120000_auth_policy.sql",
        "insert into auth_policy (singleton) values (true);",
        1,
        "the seeded row has no opinion about anything",
    ),
    (
        "migrations/server/20261212120100_email_proven.sql",
        "add column email_proven_at timestamptz",
        1,
        "the proof column exists",
    ),
]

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
        "    pub fn proves_email(self) -> bool {\n        self.steps()\n            .iter()\n            .any(|s| matches!(s, Step::Code | Step::Google))",
        "    pub fn proves_email(self) -> bool {\n        self.steps()\n            .iter()\n            .any(|s| matches!(s, Step::Password | Step::Code | Step::Google))",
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
        "    let may_ask_for_a_code = state.sign_in.ways().await.contains(&Way::PasswordCode);",
        "    let may_ask_for_a_code = false;",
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
        '        if user\n            .email\n            .as_deref()\n            .map(str::trim)\n            .unwrap_or("")\n            .is_empty()\n        {',
        '        if true {',
        ["api::auth::tests::an_account_with_no_address_still_gets_in_and_is_told_why"],
    ),
    (
        "/bootstrap reports what policy permits rather than what works",
        "crates/ft-server/src/api.rs",
        "a client draws a code form on a deployment that cannot send one",
        "        auth_modes: state.sign_in.modes(&there).await,",
        "        auth_modes: state.sign_in.ways().await.into_iter().map(crate::auth::Way::name).collect(),",
        # **The two fixtures where `modes` and `ways` give different answers.**
        # This mutation was MISSED on its first run, against a list that named
        # the default-installation test — where the two coincide, so nothing
        # could tell them apart. Behind a proxy they differ by `proxy`; with a
        # permitted-but-unsendable code they differ by completability.
        [
            "api::auth::tests::a_trusted_proxy_is_reported_beside_the_ways_and_is_not_one_of_them",
            "api::auth::tests::a_way_that_needs_mail_may_be_permitted_before_mail_exists",
        ],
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

# **Unbuffered, because a run takes an hour and a half.** Python buffers
# stdout when it is not a tty, so piping this to a file showed nothing at all
# until the process exited — no progress, and no way to tell a slow run from
# a wedged one. That is trap 5's family: not being able to see the thing you
# started the run to look at.
print = functools.partial(print, flush=True)  # noqa: A001

RESET, BOLD = "\033[0m", "\033[1m"
GREEN, RED, YELLOW, DIM = "\033[32m", "\033[31m", "\033[33m", "\033[2m"

# **What is currently edited, and how to put it back.**
#
# This harness writes mutations into the product's own source, so being
# interrupted while one is applied leaves a broken build in the working tree —
# and worse, one that reads as somebody's uncommitted work. A `try/finally` is
# not enough: it does not run when the process is signalled, which is how
# `Ctrl-C`, a harness timeout and a `kill` all arrive. So the restore is
# registered three ways and is idempotent.
_APPLIED: dict[pathlib.Path, str] = {}

# **Written to disk before the edit, which is the only layer that survives a
# `SIGKILL`.** Handlers and `atexit` cover every interruption that lets the
# process run one more instruction; nothing covers `kill -9`, an OOM kill, or
# the machine going away. So the undo is on the filesystem before the damage
# is, and `--repair` replays it.
#
# **A fixed path under `target/`, not `gettempdir()`.** The first version used
# the temporary directory and that quietly broke the one case `--repair`
# exists for: a run dies, and somebody comes along *in a different shell* to
# put the tree back. On macOS each session gets its own `TMPDIR`, so the
# journal a background run wrote was invisible to a foreground `--repair` —
# the mechanism worked and the recovery could not find it. Found by probing
# it rather than by reading it.
#
# `target/` is gitignored, is per-worktree (which is the right scope: the
# journal is about *these* files), and always exists by the time anything has
# been built.
JOURNAL = pathlib.Path(__file__).resolve().parents[2] / "target" / "mutation-journal.json"


def _journal(entries: dict[pathlib.Path, str]) -> None:
    if entries:
        JOURNAL.write_text(
            json.dumps({str(k): v for k, v in entries.items()}, indent=1)
        )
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
    held = json.loads(JOURNAL.read_text())
    for name, original in held.items():
        pathlib.Path(name).write_text(original)
        print(f"{GREEN}put back{RESET} {name}")
    JOURNAL.unlink()
    return 0


def audit() -> int:
    """**Is the tree free of mutations?** Asked without the journal.

    The journal is this tool's own record, and a tool that has already
    surprised you once should not be the thing that certifies itself. So this
    asks git what has changed since the last commit and classifies every
    file, and then checks a handful of invariants that would catch a leftover
    mutation even if the journal were missing, wrong, or deleted.

    Run it before pushing. It is cheap and it is the check that would have
    caught the one this programme shipped.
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
        (rel, why) for rel, needle, held, why in INVARIANTS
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

    For each one: apply it, run the invariant check, and require it to go
    red. A mutation the audit cannot see is reported rather than hidden —
    the audit does not have to cover all of them, but which ones it covers
    has to be a fact rather than an assumption.

    This exists because the first version of `audit` could not fail. Its
    invariant for `set_email` was the phrase `email_proven_at = NULL`, which
    also appears in the doc comment two lines above the statement — so
    deleting the statement left the phrase, and the check passed against the
    exact defect it was written for. That is the third trap in this file's
    header, reproduced inside the thing meant to catch it, and found by
    planting a mutation by hand rather than by anything going red.

    No compiling and no database: it is string edits and a catalogue read, so
    there is no reason not to run it.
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
    print(
        f"\n{BOLD}{covered} of {len(MUTATIONS)} mutations are visible to "
        f"--audit{RESET}"
    )
    stale = [u for u in unseen if u[2] == "anchor is stale"]
    if stale:
        print(f"{RED}{len(stale)} anchor(s) are stale and would report "
              f"inconclusive:{RESET}")
        for n, name, _ in stale:
            print(f"  {n:3}. {name}")
    uncovered = [u for u in unseen if u[2] != "anchor is stale"]
    if uncovered:
        print(
            f"{DIM}{len(uncovered)} are not covered, which is allowed: "
            f"--audit is a cheap net for the edits most worth catching, not a "
            f"second copy of the mutation table. Named so it is a fact:{RESET}"
        )
        for n, name, _ in uncovered:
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

        _APPLIED[path] = original
        _journal(_APPLIED)
        path.write_text(original.replace(old, new))
        started = time.time()
        try:
            outcome, detail = run(tests, env)
        finally:
            _restore_everything()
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
    record = pathlib.Path(tempfile.gettempdir(), "signin-policy-mutations.json")
    record.write_text(
        json.dumps([{"n": n, "name": nm, "outcome": o, "detail": d} for n, nm, o, d in results], indent=2) + "\n"
    )
    print(f"{DIM}the run is in {record}{RESET}")
    # A miss is a failure. So is an inconclusive: it is a mutation nobody has
    # an answer for, and counting it as caught is how a harness comes to
    # report a score it has not earned.
    return 1 if counts["MISSED"] or counts["inconclusive"] else 0


if __name__ == "__main__":
    sys.exit(main())
