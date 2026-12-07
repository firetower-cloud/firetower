#!/usr/bin/env python3
"""Mutation-test M4's assertions: an invitation follows a *proven* address.

One ticket, nineteen mutations. Each is a precise edit to the product code, a
migration or the contract's schema list that should make a named test fail,
and the harness applies one at a time, runs only the tests that claim to cover
it, and reports:

    caught        the tests failed. The assertion is real.
    MISSED        the tests passed against the broken build. The assertion
                  cannot fail and is worth nothing.
    inconclusive  the build did not compile, the named tests did not run, or
                  the run did not finish. Says nothing either way, and is
                  reported separately rather than quietly counted as caught.

    ./tools/mutation/invitations.py            every mutation
    ./tools/mutation/invitations.py 3          only that one
    ./tools/mutation/invitations.py --list     what they are
    ./tools/mutation/invitations.py --repair   put a killed run's edits back
    ./tools/mutation/invitations.py --audit    is the tree free of mutations?
    ./tools/mutation/invitations.py --selftest can --audit actually fail?

## The five traps, which are `signin_policy.py`'s

`users_without_an_organisation.py` copied them and said the traps are the part
worth copying and the rest is not. This copies the same five and nothing else
— no shared engine, no per-ticket abstraction, one consumer.

1. **Reading the wrong exit code.** A harness with `set -o pipefail` returned
   *cargo's* status rather than grep's and reported every arm MISSED. →
   Nothing here looks at `returncode`. It classifies on cargo's own
   `N passed; N failed` line, and the absence of that line is inconclusive.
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

## What this ticket adds to that, which is the reason it is worth reading

**The arms are aimed at a safety property rather than at a feature.** "An
invitation becomes a membership" is the easy half and almost any build does
it. What M4 actually claims is the set of cases where it must *not*: an
expired offer, a withdrawn one, one already used, one written for a different
address, and — the sharp one — a proof that did not take, because the address
moved while the code was in flight. Arms 1 to 5 are those five, one each.

**Every test they aim at carries its own control**, because a negative
assertion passes against a build that never completes anything at all. The
rule this programme arrived at is that the fixture has to be one where the two
candidate behaviours disagree, so each of those tests runs the *same call* on
the *same fixture* twice with one thing changed. An arm that deleted the
completion entirely would be caught by the control half, which is the point.

## Two arms edit a migration, and one edits the contract's schema list

`20261214120000_invitations.sql` is on `UNPUBLISHED` in
`upgrade::a_published_migration_is_never_edited`, which is exactly the list
that says a file has no checksum recorded anywhere yet, so editing it here is
safe and would not be on a published one. `--audit` covers both with
invariants of their own.

Arm 14 is the odd one and it is a control rather than a hole: it adds a second
registration of a type already in `components(schemas(...))`, which is the
defect this ticket shipped and corrected — `invitations::Outcome` collided
with `ft_core::schedule::Outcome`, utoipa kept one, and both generated clients
declared the field with the scheduler's values. `just gen-check` passed,
because the output was what the sources produced. An arm for a ratchet nobody
has tripped is the cheapest kind to get wrong, so it is here rather than
assumed.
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

INVITATIONS = "crates/ft-server/src/invitations.rs"
ACCOUNTS = "crates/ft-server/src/accounts.rs"
HANDLERS = "crates/ft-server/src/api/invitations.rs"
MIGRATION = "migrations/server/20261214120000_invitations.sql"
UPGRADE = "crates/ft-server/src/upgrade.rs"
CONTRACT = "crates/ft-server/src/api.rs"
ACCESS = "crates/ft-server/src/access.rs"
POLICY = "crates/ft-server/src/auth/policy.rs"

# **What has to be true of the tree, independent of the journal.**
#
# A count and not a presence check, which is `signin_policy.py`'s trap 3
# turned on the audit itself: asking whether a phrase appears *somewhere*
# passes while the statement is gone, because the doc comment above it says
# the same words.
#
# Every anchor below is a line of code or of SQL rather than a phrase from a
# comment, which matters more than usual here: this module's prose discusses
# `expires_at`, `accepted_at` and `revoked_at` at length, and the migration
# discusses the policy it creates. `--selftest` is what ties this list to the
# table below.
INVARIANTS: list[tuple[str, str, int, str]] = [
    (
        INVITATIONS,
        "            AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > now()\n"
        "          ORDER BY created_at, id",
        1,
        "complete_for skips invitations that are used, withdrawn or out of date",
    ),
    (
        INVITATIONS,
        "          WHERE lower(email) = lower($1)",
        1,
        "complete_for matches on the address that was proven",
    ),
    (
        INVITATIONS,
        "                AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > now()\",",
        1,
        "revoke withdraws only an invitation that is still outstanding",
    ),
    (
        INVITATIONS,
        "              WHERE i.org_id = $1",
        1,
        "outstanding is one organisation's",
    ),
    (
        INVITATIONS,
        "              WHERE id = $1 AND org_id = $2",
        1,
        "revoke is pinned to one organisation",
    ),
    (
        INVITATIONS,
        "        if outcome == InvitationOutcome::Joined {",
        1,
        "invite seats somebody only when the address is already proven",
    ),
    (
        INVITATIONS,
        '    sqlx::query("UPDATE invitations SET accepted_at = now(), accepted_by = $2 WHERE id = $1")',
        1,
        "seat marks the invitation used",
    ),
    (
        INVITATIONS,
        "    .bind(role)\n    .execute(&mut *conn)",
        1,
        "seat writes the role the invitation named",
    ),
    (
        INVITATIONS,
        "        .bind(Utc::now() + chrono::Duration::days(GOOD_FOR_DAYS))",
        1,
        "an invitation is written with an expiry",
    ),
    (
        ACCOUNTS,
        "    let joined = if done.rows_affected() == 1 {",
        1,
        "prove_email completes invitations only when the proof took",
    ),
    (
        HANDLERS,
        "            if !state.sign_in.can_prove_an_address(&there).await {",
        1,
        "a deployment that cannot prove an address is not offered invitations",
    ),
    (
        HANDLERS,
        "            if !state.sign_in.can_walk_a_first_signin(&there).await {",
        1,
        "an address with no account needs the way an account with no "
        "password can walk",
    ),
    (
        HANDLERS,
        "    let me = super::users::admin(&principal).map_err(only_an_administrator(\n"
        "        copy::ONLY_AN_ADMINISTRATOR_MAY_INVITE,\n"
        "    ))?;",
        1,
        "only an administrator of this organisation may invite",
    ),
    (
        HANDLERS,
        "        if !state.access.is_filed_in(org, &account.id).await? {",
        1,
        "an address filed in another organisation is refused",
    ),
    (
        ACCOUNTS,
        '                .fetch_one(&self.pool.unguarded())\n'
        '                .await\n'
        '                .context("counting which organisations somebody is in")?;',
        1,
        "delete_user_in counts memberships across organisations, outside the guard",
    ),
    (
        ACCOUNTS,
        "        if belongs_to > 1 {",
        1,
        "delete_user_in refuses an account that is in more than one organisation",
    ),
    (
        POLICY,
        "            .any(|w| w.proves_email() && w.completable(there) "
        "&& !w.only_without_a_password())",
        1,
        "a way that is offered and cannot be walked proves nothing",
    ),
    (
        MIGRATION,
        "            create policy org_isolation on invitations",
        1,
        "invitations is inside the row-level-security perimeter",
    ),
    (
        UPGRADE,
        "    20261214120000, // invitations",
        1,
        "the migration is in the programme's audit",
    ),
    (
        CONTRACT,
        "        access::NewTeam,",
        1,
        "no schema is registered twice — arm 16 adds a second `access::NewTeam`",
    ),
]

# Tests, by the name `--exact` needs.
EXPIRED = "invitations::tests::an_expired_invitation_does_nothing_and_a_live_one_does"
USED = "invitations::tests::an_invitation_that_has_been_used_cannot_be_used_again"
WITHDRAWN = "invitations::tests::a_withdrawn_invitation_never_completes"
WRONG_ADDRESS = (
    "invitations::tests::an_invitation_completes_only_for_the_address_it_was_written_for"
)
DID_NOT_TAKE = "invitations::tests::a_proof_that_did_not_take_completes_nothing"
WAITS = "invitations::tests::an_invitation_waits_for_the_address_to_be_proven"
AT_ONCE = "invitations::tests::an_invitation_to_a_proven_address_lands_as_a_membership"
ROLE = "invitations::tests::the_membership_carries_the_role_the_invitation_named"
FORTNIGHT = "invitations::tests::an_invitation_stands_for_a_fortnight"
WITHDRAW_ANY = (
    "invitations::tests::withdrawing_anything_that_is_not_outstanding_answers_the_same"
)
NEXT_DOOR = "isolation::surfaces::invitations::nothing_of_the_organisation_next_door"
UNDER_POLICY = "isolation::rls::every_org_bearing_table_is_under_a_policy"
GATE = (
    "api::invitations::tests::a_deployment_that_cannot_prove_an_address_is_told_to_add_the_account"
)
ADMIN = "api::invitations::tests::only_an_administrator_of_this_organisation_can_invite"
UPGRADED = "upgrade::an_upgraded_installation_is_unchanged_until_somebody_invites"
PROGRAMME = "upgrade::the_programme_is_the_migrations_it_claims"
NO_COLLISION = "api::tests::no_two_schemas_claim_one_name"
FILED_ELSEWHERE = (
    "api::invitations::tests::an_address_filed_in_another_organisation_is_refused"
)
# Named and deliberately on no arm's list — see arm 17. It is the
# measurement the refusal exists because of, held by its own controls.
_EMPTY_ORG = (
    "invitations::tests::a_membership_without_a_principal_is_an_organisation_you_cannot_use"
)
TWO_ORGS_DELETE = "invitations::tests::an_account_in_two_organisations_cannot_be_removed"
OFFERED_UNWALKABLE = (
    "api::invitations::tests::a_way_that_is_offered_and_cannot_be_walked_does_not_prove_an_address"
)

# (name, file, what it breaks, from, to, tests that should notice)
MUTATIONS = [
    (
        "complete_for ignores the expiry",
        INVITATIONS,
        "an invitation from any time in the past becomes a membership. "
        "Fourteen days is the whole of what bounds an offer, and an offer "
        "that never runs out is a standing key to an organisation held by "
        "whoever was once invited to it",
        "            AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > now()\n"
        "          ORDER BY created_at, id",
        "            AND accepted_at IS NULL AND revoked_at IS NULL\n"
        "          ORDER BY created_at, id",
        [EXPIRED],
    ),
    (
        "complete_for ignores whether it has already been used",
        INVITATIONS,
        "an invitation works every time the address is proven. Somebody "
        "removed from an organisation is put back into it by their next "
        "sign-in, for ever, with nothing to say why",
        "            AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > now()\n"
        "          ORDER BY created_at, id",
        "            AND revoked_at IS NULL AND expires_at > now()\n"
        "          ORDER BY created_at, id",
        [USED],
    ),
    (
        "complete_for ignores a withdrawal",
        INVITATIONS,
        "withdrawing an invitation does nothing. An administrator who "
        "cancelled a joiner — a mistyped address, somebody who left before "
        "starting — is told it worked and the membership lands anyway",
        "            AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > now()\n"
        "          ORDER BY created_at, id",
        "            AND accepted_at IS NULL AND expires_at > now()\n"
        "          ORDER BY created_at, id",
        [WITHDRAWN],
    ),
    (
        "complete_for does not match on the address",
        INVITATIONS,
        "**the whole feature inverted**: proving any address completes every "
        "outstanding invitation on the deployment. The first person to sign "
        "in with a code joins every organisation that is waiting for anybody",
        "          WHERE lower(email) = lower($1)",
        "          WHERE $1 IS NOT NULL",
        # `$1` stays bound, so this is a different answer and not a
        # bind-count error — trap 3's cousin.
        # `DID_NOT_TAKE` is deliberately **not** here, and the first draft
        # had it. Its stale proof never reaches `complete_for` at all —
        # `rows_affected` is zero, so the address this mutation widens is
        # never looked up. A test that structurally cannot notice a mutation
        # does not belong in its list, however related it reads.
        [WRONG_ADDRESS],
    ),
    (
        "prove_email completes invitations even when nothing was proven",
        ACCOUNTS,
        "**the forgery this design exists to refuse.** The code went to an "
        "address that is no longer on the account, so nothing was proven — "
        "and the invitation written for that address completes anyway. "
        "Membership on an address nobody has shown they hold",
        "        let joined = if done.rows_affected() == 1 {",
        "        let joined = if true {",
        [DID_NOT_TAKE],
    ),
    (
        "invite seats everybody, proven or not",
        INVITATIONS,
        "**never on an unproven address, broken at the source.** An "
        "administrator typing an address makes somebody a member of it, "
        "which is exactly the state `POST /api/v1/users` already reaches and "
        "that this feature exists to improve on",
        "        if outcome == InvitationOutcome::Joined {",
        "        if true {",
        [WAITS],
    ),
    (
        "seat does not mark the invitation used",
        INVITATIONS,
        "every completion is repeatable: the row stays outstanding, so the "
        "next proof of that address seats them again. Single use is the "
        "other half of an offer that expires",
        'sqlx::query("UPDATE invitations SET accepted_at = now(), accepted_by = $2 WHERE id = $1")\n'
        "        .bind(invitation)\n"
        "        .bind(who.as_str())\n"
        "        .execute(&mut *conn)\n"
        "        .await\n"
        '        .context("marking an invitation accepted")?;\n',
        "",
        # Two tests: one asserts the row is used up the moment it completes,
        # the other that a second proof does not seat them again. An arm
        # naming only the first would be asserting about a column.
        [AT_ONCE, USED],
    ),
    (
        "seat writes a constant role",
        INVITATIONS,
        "everybody invited arrives as an administrator, whatever the "
        "invitation said — which is the direction a default must never fail "
        "in, and `'admin'` is the literal one table over in "
        "`create_first_admin`",
        "    .bind(role)\n    .execute(&mut *conn)",
        '    .bind("admin")\n    .execute(&mut *conn)',
        [ROLE],
    ),
    (
        "an invitation is written already expired",
        INVITATIONS,
        "every invitation is dead on arrival. Nobody can ever join, and "
        "nothing says so — the offer is written, listed, and silently does "
        "nothing",
        "        .bind(Utc::now() + chrono::Duration::days(GOOD_FOR_DAYS))",
        "        .bind(Utc::now() - chrono::Duration::days(GOOD_FOR_DAYS))",
        [FORTNIGHT, WAITS],
    ),
    (
        "revoke is not pinned to one organisation",
        INVITATIONS,
        "an administrator of one organisation withdraws another's joiner by "
        "id. Not exploitable today — the id is a ULID — but an id that leaks "
        "in a log or a support ticket should not be enough on its own",
        "              WHERE id = $1 AND org_id = $2",
        "              WHERE id = $1 AND $2 IS NOT NULL",
        [NEXT_DOOR],
    ),
    (
        "outstanding is not one organisation's",
        INVITATIONS,
        "every organisation's pending joiners, with their email addresses, "
        "on every organisation's People screen",
        "              WHERE i.org_id = $1",
        "              WHERE $1 IS NOT NULL",
        [NEXT_DOOR],
    ),
    (
        "the gate on a deployment that cannot prove an address is removed",
        HANDLERS,
        "a self-hoster with no mail is offered invitations that can never "
        "complete. The row is written, the screen says it worked, and "
        "nothing ever happens — where the honest answer is to point at "
        "creating the account directly, which works there",
        "    if !state.sign_in.can_prove_an_address(&there).await {",
        "    if false {",
        [GATE],
    ),
    (
        "any signed-in person may invite",
        HANDLERS,
        "an ordinary member adds anybody to the organisation, at any role, "
        "including administrator",
        "    let me = super::users::admin(&principal).map_err(only_an_administrator(\n"
        "        copy::ONLY_AN_ADMINISTRATOR_MAY_INVITE,\n"
        "    ))?;",
        "    let me = principal.user.as_ref().ok_or_else(|| {\n"
        "        ApiError::new(ErrorCode::Forbidden, copy::ONLY_AN_ADMINISTRATOR_MAY_INVITE)\n"
        "    })?;",
        [ADMIN],
    ),
    (
        "the migration leaves invitations outside row-level security",
        MIGRATION,
        "**row-level security enabled with no policy denies every row to the "
        "tenant role**, which is every request — so the table is unreadable "
        "and unwritable by the product, after a migration that reported "
        "success. The mirror image of M3b's `users` mistake, in a new table",
        "            create policy org_isolation on invitations\n"
        "                using (org_id = nullif(current_setting('firetower.org_id', true), ''));\n",
        "",
        [UNDER_POLICY],
    ),
    (
        "the programme's audit names a version that is not on disk",
        UPGRADE,
        "the audit's list and the migrations in the directory disagree, so a "
        "file is in the set that nobody audited for whether it can refuse, "
        "what it locks and whether it may share a transaction — which is the "
        "thing that list exists to force",
        # **Altered rather than deleted, and the first draft deleted it.**
        # `THE_PROGRAMME` is `[i64; 42]`, so removing an entry is a type
        # error and the arm reported inconclusive — trap 3's cousin, where
        # the mutation is real and the build never gets far enough to say
        # so. One digit keeps the length and still breaks the claim.
        "    20261214120000, // invitations                  a standing offer of membership",
        "    20261214120001, // invitations                  a standing offer of membership",
        [PROGRAMME],
    ),
    (
        "a schema is registered under a name another type already has",
        CONTRACT,
        "**the defect this ticket shipped and corrected.** Two types with "
        "one final path segment are one entry in `components(schemas(...))`: "
        "utoipa keeps whichever it saw and says nothing, and every `$ref` to "
        "either points at the survivor. Both generated clients then declare "
        "a field with another type's values, and `just gen-check` passes, "
        "because the output is exactly what the sources produce",
        "        users::NewUser,\n",
        "        users::NewUser,\n        access::NewTeam,\n",
        # `access::NewTeam` is already in the list, so this registers a real
        # type twice rather than naming one that does not exist — a compile
        # error would be inconclusive and prove nothing.
        [NO_COLLISION],
    ),
    (
        "an address filed in another organisation is invited anyway",
        HANDLERS,
        "**the hole that looks like it worked.** A person has one "
        "`principals` row, so the membership lands and leads nowhere: the "
        "switcher offers an organisation with no personal root, nothing "
        "visible in it, and the administrator who invited them never sees "
        "them arrive",
        "        if !state.access.is_filed_in(org, &account.id).await? {",
        "        if false {",
        # `EMPTY_ORG` is deliberately **not** here, and the first draft had
        # it. That test is a *characterisation* of the component path, which
        # this handler-level refusal deliberately does not sit on — so
        # removing the refusal cannot change its answer. It is the
        # measurement the refusal exists because of, and it is held by its
        # own controls rather than by an arm: a mutation that would break it
        # is "give the invited person a principal here", which is the fix
        # and not a one-line edit.
        [FILED_ELSEWHERE],
    ),
    (
        "the delete guard asks inside the caller's transaction",
        ACCOUNTS,
        "**a check that cannot fail, guarding the one operation in this "
        "product that cannot be undone.** The caller's transaction is "
        "guarded, so the `org_isolation` policy on `memberships` holds the "
        "count to the acting organisation and the answer is 1 for everybody "
        "for ever — the guard reads as present in every review and refuses "
        "nothing",
        '                .fetch_one(&self.pool.unguarded())\n'
        '                .await\n'
        '                .context("counting which organisations somebody is in")?;',
        '                .fetch_one(&mut **tx)\n'
        '                .await\n'
        '                .context("counting which organisations somebody is in")?;',
        [TWO_ORGS_DELETE],
    ),
    (
        "the gate accepts a way the door offers and nobody can walk",
        POLICY,
        "`FIRETOWER_AUTH_METHODS=password+code` with no relay advertises "
        "`password+code` through `ways_offered`'s last-resort branch, on a "
        "deployment where nobody can sign in at all. Invitations are then "
        "written where not one of them could ever complete",
        "            .any(|w| w.proves_email() && w.completable(there))",
        "            .any(|w| w.proves_email())",
        [OFFERED_UNWALKABLE],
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
JOURNAL = ROOT / "target" / "invitations-journal.json"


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
