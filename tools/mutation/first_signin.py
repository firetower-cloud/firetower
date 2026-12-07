#!/usr/bin/env python3
"""Mutation-test the code-first first sign-in: a code may come first only for
an account that has **never** had a password.

One ticket, twenty-two mutations. Each is a precise edit to the product code, a
migration or a client, and the harness applies one at a time, runs only the
tests that claim to cover it, and reports:

    caught        the tests failed. The assertion is real.
    MISSED        the tests passed against the broken build. The assertion
                  cannot fail and is worth nothing.
    inconclusive  the build did not compile, the named tests did not run, or
                  the run did not finish. Says nothing either way, and is
                  reported separately rather than quietly counted as caught.

    ./tools/mutation/first_signin.py            every mutation
    ./tools/mutation/first_signin.py 3          only that one
    ./tools/mutation/first_signin.py --list     what they are
    ./tools/mutation/first_signin.py --repair   put a killed run's edits back
    ./tools/mutation/first_signin.py --audit    is the tree free of mutations?
    ./tools/mutation/first_signin.py --selftest can --audit actually fail?

The engine, the five traps and the journal are `invitations.py`'s, copied
rather than shared for the reason that file gives: no per-ticket abstraction,
one consumer each. What follows is what is different about this ticket.

## The arms are aimed at a door, and most of them are aimed at keeping it shut

Making the way in *work* is the easy half, and one test covers it end to end.
What this ticket actually claims is a set of cases where the way must be
**unwalkable**, and each of those is a separate thing to get wrong:

* an account that has a password (arms 1, 4);
* an account whose password was **cleared** after being set, which is the
  difference between *has none now* and *has never had one* (arm 2);
* every account on an installation that upgrades into this release, which is
  the one that would be delivered silently and to everybody (arm 1);
* an account switched off while a code was in flight (arm 5);
* an account whose address moved under it (arm 6);
* and the account the feature *is* for, once they have finished (arm 7).

## Three arms are aimed at the thing that is easiest to ship broken

Arm 8 puts the minted password back into `create_invited_user`. It is the
mutation worth understanding before any other, because the build it produces
**looks like it works**: the invitation is written, the message goes, the
screens draw. The trigger stamps `has_had_a_password` on the hash nobody is
ever told, so the only door that account has is shut, and the feature is
inert. Arms 12 and 13 are its two halves one layer up — the password back on
the response, and the *ask your administrator* sentence back in the mail.

## Two arms are aimed at an oracle rather than at a lock

Arms 9 and 10 make the first two steps answer an address they know
differently from one they do not. Neither lets anybody in. Both turn an
unauthenticated endpoint into a way to read off which addresses have been
invited to this Firetower, and they are here because that is a failure no
test of the happy path can see.

## One arm edits a migration

`20261217120000_a_password_once_set_is_never_unset.sql` is on `UNPUBLISHED`
in `upgrade::a_published_migration_is_never_edited`, which is the list that
says a file has no checksum recorded anywhere yet — so editing it here is
safe and would not be on a published one. `--audit` covers it with an
invariant of its own.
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

ACCOUNTS = "crates/ft-server/src/accounts.rs"
POLICY = "crates/ft-server/src/auth/policy.rs"
CHALLENGE = "crates/ft-server/src/auth/challenge.rs"
AUTH_API = "crates/ft-server/src/api/auth.rs"
INVITE_API = "crates/ft-server/src/api/invitations.rs"
INVITE_COPY = "crates/ft-server/src/invitations/copy.rs"
MAIL_COPY = "crates/ft-server/src/mail/copy.rs"
MIGRATION = "migrations/server/20261217120000_a_password_once_set_is_never_unset.sql"

# **What has to be true of the tree, independent of the journal.**
#
# A count and not a presence check, which is `signin_policy.py`'s trap 3
# turned on the audit itself: asking whether a phrase appears *somewhere*
# passes while the statement is gone, because the doc comment above it says
# the same words. That trap is sharper here than anywhere it has been before
# — every one of these files discusses `has_had_a_password` at length in
# prose — so every anchor below is a line of code or of SQL.
INVARIANTS: list[tuple[str, str, int, str]] = [
    (
        MIGRATION,
        "                add column has_had_a_password boolean not null default true;",
        1,
        "every account that already exists comes out of the upgrade with the door shut",
    ),
    (
        MIGRATION,
        "    if tg_op = 'UPDATE' and old.has_had_a_password and not new.has_had_a_password then",
        1,
        "the column can never be unset",
    ),
    (
        MIGRATION,
        "        new.has_had_a_password := true;",
        1,
        "any write of a password shuts the door",
    ),
    (
        MIGRATION,
        "                check (password_hash is null or has_had_a_password);",
        1,
        "a row cannot hold a password with the door open",
    ),
    (
        ACCOUNTS,
        "              WHERE lower(email) = lower($1)\n"
        "                AND NOT has_had_a_password\n"
        "                AND disabled IS NOT TRUE",
        1,
        "the way in is offered only to an account that has never had a "
        "password, and is not switched off",
    ),
    (
        ACCOUNTS,
        "              WHERE id = $2\n"
        "                AND NOT has_had_a_password\n"
        "                AND disabled IS NOT TRUE\n"
        "                AND lower(email) = lower($3)",
        1,
        "a first password is written only for the account, and the address, "
        "the code reached",
    ),
    (
        ACCOUNTS,
        "        let proven = prove_email_in(&mut tx, id, address).await?;",
        # **Two, and the count is the check.** `prove_email` reaches it when
        # a `password+code` challenge comes back and `set_first_password`
        # when a first sign-in finishes, and both have to: one copy means a
        # proof that does not complete the invitation waiting on it.
        2,
        "both paths prove the address in the transaction that acts on it",
    ),
    (
        ACCOUNTS,
        "                 VALUES ($1, $2, $3, FALSE, FALSE)",
        1,
        "an invited account is created with no password at all",
    ),
    (
        POLICY,
        "    matches!(way, Way::Password | Way::CodeThenPassword)",
        1,
        "the first sign-in is on by default, so inviting somebody works out of the box",
    ),
    (
        POLICY,
        "        self.steps().first() == Some(&Step::Code)",
        1,
        "a way that opens with a code may only be walked without a password",
    ),
    (
        AUTH_API,
        "        .any(|w| w.completable(&there) && !w.only_without_a_password())",
        1,
        "a stored policy has to leave one way standing that an account with a "
        "password can finish",
    ),
    (
        MAIL_COPY,
        '        subject: format!("Set-up code for {whose}"),',
        1,
        "a first-sign-in code is not in the subject line",
    ),
    (
        POLICY,
        "            Way::CodeThenPassword => &[Step::Code, Step::SetPassword],",
        1,
        "the way is a code and then a password, in that order",
    ),
    (
        CHALLENGE,
        "    answer_held(&mut held, user_id.to_string(), code)",
        1,
        "answering by account goes through the one set of limits",
    ),
    (
        CHALLENGE,
        "    let Some(entry) = proved.remove(handle) else {",
        1,
        "a proved mailbox is spent on first use",
    ),
    (
        AUTH_API,
        '        tracing::info!("a first sign-in was asked for by an address '
        'with no account waiting");\n        return Ok(same_either_way);',
        1,
        "an address with no account waiting gets the same answer as one that has",
    ),
    (
        AUTH_API,
        "    let answered = challenge::answer_as(who.as_str(), &answer.code)"
        ".map_err(|_| not_the_code())?;",
        1,
        "every refusal of a first code is one sentence",
    ),
    (
        INVITE_API,
        "        password: None,",
        1,
        "inviting somebody hands back no password",
    ),
    (
        INVITE_COPY,
        "                 Set up your account at {origin}\\n\\n\\",
        1,
        "the invitation sends them to the product rather than to a person",
    ),
]

# The tests each mutation should be caught by.
DOOR_SHUT = "accounts::tests::a_password_once_had_can_never_be_unhad"
DOOR_OPEN = "accounts::tests::an_invited_account_has_no_password_and_the_door_is_open_for_it"
PROVES = "accounts::tests::a_first_password_proves_the_address_it_was_sent_to"
RACE = "accounts::tests::a_first_password_is_refused_once_the_account_has_one"
MOVED = "accounts::tests::a_first_password_is_refused_if_the_address_moved_under_it"
SWITCHED_OFF = "accounts::tests::a_first_password_is_refused_for_an_account_switched_off"
ADDED_DIRECTLY = "accounts::tests::adding_somebody_directly_hands_over_a_password_and_shuts_the_door"
CONSTRAINT = "accounts::tests::a_row_cannot_hold_a_password_with_the_door_open"
UPGRADE_SHUTS = (
    "upgrade::an_upgrade_shuts_the_code_first_door_on_every_account_that_has_a_password"
)
END_TO_END = (
    "api::invitations::tests::an_invited_person_gets_in_with_no_credential_through_anybody_else"
)
THE_WALK = "api::auth::tests::an_invited_account_sets_its_own_password_with_a_code"
NO_ORACLE = "api::auth::tests::the_first_step_says_the_same_thing_about_every_address"
FIVE_GUESSES = "api::auth::tests::a_first_sign_in_code_gets_five_guesses_and_no_more"
NO_MORE_GUESSES = "api::auth::tests::asking_for_another_first_code_does_not_buy_more_guesses"
ONE_PASSWORD = "api::auth::tests::a_setup_handle_is_worth_one_password"
LOCKOUT = "api::auth::tests::a_policy_only_an_invited_account_could_walk_is_refused"
GOOGLE_BYPASS = (
    "api::auth::tests::permitting_google_does_not_buy_a_way_past_the_lockout_guard"
)
THE_MAIL = "api::invitations::tests::the_message_says_who_invited_them_and_carries_no_password"
DEFAULT_ON = "auth::policy::tests::an_installation_that_has_configured_nothing_signs_in_with_a_password"
CODE_IS_ONE_USE = "auth::challenge::tests::a_proved_mailbox_is_claimed_once"
COUNTERS = "auth::challenge::tests::a_code_answered_by_account_is_the_same_code_with_the_same_limits"

# (name, file, what it breaks, from, to, tests that should notice)
MUTATIONS = [
    (
        "the column defaults to the door being open",
        MIGRATION,
        "**the whole disaster, delivered by the upgrade.** Every account on "
        "every installation that takes this release comes out able to set a "
        "new password with nothing but an emailed code. Mailbox access is "
        "account takeover for everybody at once, the schema looks right, and "
        "the migration reports success",
        "                add column has_had_a_password boolean not null default true;",
        "                add column has_had_a_password boolean not null default false;",
        [UPGRADE_SHUTS, DOOR_SHUT],
    ),
    (
        "the column can be unset again",
        MIGRATION,
        "**the one-way transition stops being one-way.** An administrator "
        "clearing or resetting a password reopens the code-first door for "
        "that account, which is the difference between *has no password now* "
        "and *has never had one* — and the difference this ticket exists for",
        "    if tg_op = 'UPDATE' and old.has_had_a_password and not new.has_had_a_password then",
        "    if false then",
        [DOOR_SHUT],
    ),
    (
        "writing a password does not shut the door",
        MIGRATION,
        "a password can be set on an account and leave it still eligible for "
        "a first sign-in — so the same account can be taken over by whoever "
        "reads the mailbox, after its owner has chosen a password",
        "        new.has_had_a_password := true;",
        "        new.has_had_a_password := new.has_had_a_password;",
        [DOOR_SHUT, CONSTRAINT, PROVES],
    ),
    (
        "the way in ignores whether the account has had a password",
        ACCOUNTS,
        "**the door is open to everybody.** The one read that decides who "
        "may walk this way stops asking the question it exists for, so any "
        "address on the installation can be sent a code and given a new "
        "password",
        "              WHERE lower(email) = lower($1)\n"
        "                AND NOT has_had_a_password\n"
        "                AND disabled IS NOT TRUE",
        "              WHERE lower(email) = lower($1)\n"
        "                AND disabled IS NOT TRUE",
        [DOOR_SHUT, ADDED_DIRECTLY, UPGRADE_SHUTS],
    ),
    (
        "a switched-off account is still offered a first sign-in",
        ACCOUNTS,
        "offboarding does not close this door. Somebody switched off keeps a "
        "way in that needs nothing but their old mailbox",
        "              WHERE lower(email) = lower($1)\n"
        "                AND NOT has_had_a_password\n"
        "                AND disabled IS NOT TRUE",
        "              WHERE lower(email) = lower($1)\n"
        "                AND NOT has_had_a_password",
        [SWITCHED_OFF],
    ),
    (
        "a first password is written whatever the address says now",
        ACCOUNTS,
        "the proof is of one mailbox and the password lands on an account "
        "that has since moved to another. `prove_email`'s rule, broken one "
        "step earlier",
        "              WHERE id = $2\n"
        "                AND NOT has_had_a_password\n"
        "                AND disabled IS NOT TRUE\n"
        "                AND lower(email) = lower($3)",
        "              WHERE id = $2\n"
        "                AND NOT has_had_a_password\n"
        "                AND disabled IS NOT TRUE",
        [MOVED],
    ),
    (
        "a second first password is accepted",
        ACCOUNTS,
        "**the race, lost.** An administrator resetting a password while "
        "somebody is reading their code, or one code answered twice, "
        "overwrites a password its owner has already chosen",
        "              WHERE id = $2\n                AND NOT has_had_a_password",
        "              WHERE id = $2\n                AND $2 IS NOT NULL",
        [RACE, DOOR_SHUT],
    ),
    (
        "an invited account is given a password nobody is told",
        ACCOUNTS,
        "**the build that looks like it works.** A hash is minted and never "
        "said, the trigger shuts the door on it, and the only way in the "
        "account has is gone. The invitation is written, the message goes, "
        "the screens draw, and nobody can ever get in",
        "                 VALUES ($1, $2, $3, FALSE, FALSE)",
        "                 VALUES ($1, $2, $3, FALSE, TRUE)",
        [DOOR_OPEN, END_TO_END],
    ),
    (
        "asking for a first code says whether the address is known",
        AUTH_API,
        "**an oracle on an unauthenticated endpoint.** Anybody who can reach "
        "the port can read off which addresses have an account here and "
        "which have been invited, one request at a time",
        "        tracing::info!(\"a first sign-in was asked for by an address with no account waiting\");\n"
        "        return Ok(same_either_way);",
        "        return Err(ApiError::new(\n"
        "            ErrorCode::InvalidRequest,\n"
        "            \"no account is waiting at that address\",\n"
        "        ));",
        [NO_ORACLE],
    ),
    (
        "the four refusals of a first code are told apart",
        AUTH_API,
        "the same oracle, one step along: a wrong code against an address "
        "that has a live challenge reads differently from one against an "
        "address this Firetower has never heard of",
        "    let answered = challenge::answer_as(who.as_str(), &answer.code).map_err(|_| not_the_code())?;",
        "    let answered = challenge::answer_as(who.as_str(), &answer.code)\n"
        "        .map_err(|why| ApiError::new(ErrorCode::Unauthorized, format!(\"{why:?}\")))?;",
        [NO_ORACLE],
    ),
    (
        "choosing a first password does not prove the address",
        ACCOUNTS,
        "the point of the way is lost. `users.email_proven_at` stays null, "
        "`require_proven_email` reads it as unproven, and the invitation "
        "that was waiting on the address never completes — so somebody who "
        "has done everything asked of them joins nothing",
        "        let proven = prove_email_in(&mut tx, id, address).await?;\n        tx.commit().await?;\n\n"
        "        // `prove_email_in` matched the same address",
        "        let proven = Proven {\n            proven: true,\n            joined: Vec::new(),\n        };\n"
        "        tx.commit().await?;\n\n"
        "        // `prove_email_in` matched the same address",
        [PROVES, END_TO_END],
    ),
    (
        "inviting somebody hands back a password again",
        INVITE_API,
        "the credential relay this ticket closes, reopened on the response "
        "the clients read. Both of them open the hand-over panel on a "
        "password being present, so this is the field that makes it appear",
        "        // **Never a password, for any outcome.** See the field.\n        password: None,",
        "        password: Some(\"a-password-somebody-has-to-pass-on\".to_string()),",
        [END_TO_END, THE_MAIL],
    ),
    (
        "the invitation tells them to ask for a password",
        INVITE_COPY,
        "the credential relay reopened in the mailbox instead: a message "
        "telling somebody to go and get a password out of an administrator, "
        "for an account that does not have one",
        "                 Set up your account at {origin}\\n\\n\\",
        "                 An account has been set up for you. Ask {inviter} for its password.\\n\\n\\",
        [THE_MAIL, END_TO_END],
    ),
    (
        "the first sign-in is off unless somebody turns it on",
        POLICY,
        "inviting a brand-new person is refused on every deployment that has "
        "not changed a setting — and there is no pane in either client to "
        "change it with. The feature ships unreachable",
        "    matches!(way, Way::Password | Way::CodeThenPassword)",
        "    matches!(way, Way::Password)",
        [DEFAULT_ON, END_TO_END],
    ),
    (
        "a way that opens with a code is not marked as such",
        POLICY,
        "the rule under `Step::Code` stops being enforced anywhere: a way "
        "whose first step is a code is treated as one an account with a "
        "password may walk, and `can_prove_an_address` starts counting it",
        "        self.steps().first() == Some(&Step::Code)",
        "        false",
        [END_TO_END],
    ),
    (
        "answering a first code buys a fresh set of guesses",
        CHALLENGE,
        "**the fourth of this module's four limits, lost.** Five guesses "
        "becomes five per request: eight digits falls in an afternoon to "
        "anybody who knows an invited address",
        "    answer_held(&mut held, user_id.to_string(), code)",
        "    held.insert(user_id.to_string(), Guessing::fresh());\n"
        "    Err(Refused::Unknown)",
        [COUNTERS, FIVE_GUESSES, NO_MORE_GUESSES],
    ),
    (
        "a proved mailbox can be spent twice",
        CHALLENGE,
        "one code becomes any number of first passwords. The handle stops "
        "being single-use, so a handle read off a log or a crash report "
        "stays live for its whole ten minutes",
        "    let Some(entry) = proved.remove(handle) else {",
        "    let Some(entry) = proved.get(handle).map(|p| Proved {\n"
        "        user_id: p.user_id.clone(),\n"
        "        address: p.address.clone(),\n"
        "        expires: p.expires,\n"
        "    }) else {",
        [CODE_IS_ONE_USE, ONE_PASSWORD],
    ),
    (
        "a policy may leave only the first sign-in standing",
        AUTH_API,
        "**a lockout an administrator can reach in one request.** Forbidding "
        "`password` and `password+code` leaves `code+password` standing, "
        "which no account that has a password can walk — so everybody on the "
        "installation is shut out at once, including whoever just did it, "
        "and the only way back is an operator restarting the server with "
        "`FIRETOWER_AUTH_METHODS` set",
        "    if !would_be\n        .iter()\n"
        "        .any(|w| w.completable(&there) && !w.only_without_a_password())\n    {",
        "    if false {",
        [LOCKOUT, GOOGLE_BYPASS],
    ),
    (
        "the lockout guard forgets to ask whether a way can be finished",
        AUTH_API,
        "the same lockout, reached by **permitting `google` as well**. It is "
        "not first-sign-in-only, so it satisfies a guard that only asks about "
        "walkability — and it is unwired, so it stands without being "
        "finishable and keeps nobody's door open. This is the half an "
        "independent review defeated the first version of the guard with",
        "        .any(|w| w.completable(&there) && !w.only_without_a_password())",
        "        .any(|w| !w.only_without_a_password())",
        # Only the google test: the plain lockout stays red-free here, which
        # is the point of having two.
        [GOOGLE_BYPASS],
    ),
    (
        "the lockout guard forgets who can walk a way",
        AUTH_API,
        "the lockout itself: `code+password` standing alone satisfies a guard "
        "that only asks whether something is finishable",
        "        .any(|w| w.completable(&there) && !w.only_without_a_password())",
        "        .any(|w| w.completable(&there))",
        [LOCKOUT, GOOGLE_BYPASS],
    ),
    (
        "a first-sign-in code goes out in the subject line",
        MAIL_COPY,
        "the whole credential in a lock-screen preview and in every relay log "
        "that records a subject. Unlike the second-step code, this one is not "
        "half of anything: whoever reads it can choose a password",
        '        subject: format!("Set-up code for {whose}"),',
        '        subject: format!("Set-up code for {whose}: {code}"),',
        [THE_WALK],
    ),
    (
        "the steps are a password and then a code",
        POLICY,
        "the new way becomes a second spelling of `password+code` — which "
        "an account with no password cannot walk, so the invited account it "
        "exists for is locked out while the policy says the way is standing",
        "            Way::CodeThenPassword => &[Step::Code, Step::SetPassword],",
        "            Way::CodeThenPassword => &[Step::Password, Step::Code],",
        [END_TO_END, THE_WALK],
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
# `--repair` exists for. Its own name, so two harnesses running at once
# cannot read each other's.
JOURNAL = ROOT / "target" / "first-signin-journal.json"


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
