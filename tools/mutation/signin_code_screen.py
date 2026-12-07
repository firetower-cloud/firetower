#!/usr/bin/env python3
"""Mutation-test the sign-in code step's assertions, in both clients.

Every new check in this ticket is paired below with a precise, single-purpose
edit to the product code that should make it fail. The harness applies one at
a time, runs only the tests that claim to cover it, and reports:

    caught        the tests failed. The assertion is real.
    MISSED        the tests passed against the broken build. The assertion
                  cannot fail and is worth nothing.
    inconclusive  the build did not compile, the named tests did not run, or
                  the run did not finish. Says nothing either way, and is
                  reported separately rather than quietly counted as caught.

    ./tools/mutation/signin_code_screen.py            every mutation
    ./tools/mutation/signin_code_screen.py 3 7        only those
    ./tools/mutation/signin_code_screen.py --list     what they are
    ./tools/mutation/signin_code_screen.py --repair   put a killed run's edits back
    ./tools/mutation/signin_code_screen.py --audit    is the tree free of mutations?
    ./tools/mutation/signin_code_screen.py --selftest can --audit actually fail?

## The five traps, which are `signin_policy.py`'s

That file is the fifth harness of its kind in this repository and the four
before it all failed silently. Its header lists what they were and says the
traps are the part worth copying and the rest is not. So this copies the
traps, and the one thing it adds is a second runner: most of this ticket is
TypeScript, so most of the arms are driven by vitest rather than by cargo.

1. **Reading the wrong exit code.** A harness that returned the test
   runner's status rather than its own filter's reported every arm MISSED,
   including the ones it caught. → Nothing here looks at `returncode`. The
   vitest arms classify on vitest's own JSON report, test by test; the cargo
   arms on cargo's `N passed; N failed` line. The absence of either is
   inconclusive.
2. **A filter that matches no test.** A name that does not exist runs
   nothing, reports zero failures, and reads as MISSED — testing that a test
   which does not exist does not fail. → Every named test has to appear in
   the report by title. One that does not is inconclusive, with the name.
   This one bites often: the vitest arms name tests by their `it(...)`
   string, which is prose and gets edited.
3. **An anchor that matches nothing, or twice.** A `from` string that has
   drifted — a `prettier` reflow or a `cargo fmt` is enough — edits nothing,
   the tests pass, and it reads as MISSED. → Counted before applying;
   anything but 1 is inconclusive and says what it found.
4. **Being killed with a mutation applied.** A `try/finally` does not run on
   a signal, and one harness left its edit in the working tree, reading as
   somebody's uncommitted work. → Signal handlers, `atexit`, and a journal
   written to disk before each edit, which is the only layer that survives
   `SIGKILL`. `--repair` replays it; `--audit` answers the question without
   consulting it. The journal has a name of its own so that a run of this and
   a run of `signin_policy.py` cannot repair each other's edits.
5. **A filter mistaken for a result.** Piping a run through `grep` and
   reading silence as success. → Nothing here needs a filter: each mutation
   prints its own line and the summary is the last thing on stdout.

## What is being measured, and why the list is shaped like this

The defect this ticket was opened for is a screen that was never built. The
defect the *tests* are most likely to have is subtler and this programme has
shipped it more than ten times: a check that drives the form, watches the
request go, and passes while the page still shows the password field.

So the arms come in pairs wherever a state could plausibly go two ways, and
the second of each pair is the one worth having:

* **4** strands somebody on a dead code form; **3** strands them the other
  way, back at the password with a live code in their inbox. A test that
  only asserted "the refusal is shown" would catch neither.
* **51** is the control on **29**. Refusing an allowlist with `google` in it
  is easy; refusing only when *nothing* in the list works is the rule, and
  **51** is the mutation that passes the first and fails the second. (It was
  **30** before this ticket inserted twenty-one arms above it. A number in
  prose is a reference that nothing checks, and it had gone wrong within one
  edit — which is the subject of this whole file, one layer up.)
* **7** and **8** are the two halves of asking for another code: a fresh
  allowance of guesses, and a thrown-away challenge. Both leave a code form
  on screen, so only a fixture that looks at what gets *sent next* can tell
  them apart.

## The field, which is the second half of this table

Arms **30-50** are the input and the code in the message. The pairing rule
above applies there too, and four groups are worth naming:

* **33** and **34** are the two ways a field that sends itself goes wrong, and
  a test that only watched for a request would catch neither: 33 never sends,
  34 sends at seven digits. Both leave eight boxes on screen.
* **49** is the defect as it was reported — `trim` takes the ends off a code
  and not the middle — and **50** is its control. Stripping whitespace must
  not become a way to get a seven-digit code accepted by padding it out.
* **47** and **48** are the message, which the client half cannot see all of.
  48 edits the template and is caught in both languages; 47 shadows the code
  with a grouped copy, leaves the template alone, and is caught only in Rust.
  That is written down rather than papered over: `sign-in-code.test.tsx`
  reads the template, so what it holds is that nothing shares the code's line.
* **41**, **42** and **43** are what eight real inputs owe for being eight:
  one tab stop rather than eight, the autofill hint on every box rather than
  on one, and a chord that empties the lot. Each is a thing a single field
  would have had for nothing, so each is a thing that can silently not be
  there.

**30 is the one that needed thinking about.** *The characters land in one box*
is the failure the ticket names, and it cannot be produced by breaking the
spreading — the boxes are drawn from one string, so a field that reported
`12345678` wrong would still draw eight boxes. The mutation that does produce
it is a box that renders the whole value, and the assertion that catches it is
on the markup, box by box, rather than on what the handler was called with.

## Three things this run has already found

All were checks that could not fail, which is what the harness is for.

* **An invariant that could never match, hiding behind the selftest.** One
  anchor added for the code field was typed with four spaces of indentation
  where the source has two. `--selftest` reports an arm as *seen* when any
  invariant's count differs from its expected one, so a permanently broken
  invariant made all fifty-one arms look covered — a coverage number that
  could not go down. `--audit` said so on the first run after the commit.
  The anchors for this ticket are now pulled out of the files rather than
  retyped.

* **An arm that named both clients and edited one file.** The two clients
  have no shared package, so mutating `desktop/src/signin.ts` did nothing to
  the phone's suite — which dutifully reported *all 1 passed against the
  broken build* while the arm read `caught` on the desk's verdict. See the
  note above `MUTATIONS`.
* **`mobile/src/api/signin.test.ts` asking for `{past ? (`.** That string is
  also how the screen picks between two icons twelve lines up, so switching
  the second step off left the assertion green — against the exact defect it
  was written for. It now asks for the branch, not the condition.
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
TIMEOUT = 900

# **What has to be true of the tree, independent of the journal.**
#
# A count and not a presence check, which is `signin_policy.py`'s trap 3
# turned on the audit itself. Every anchor is a line of code rather than a
# phrase from a comment, because the comments in these files quote the code
# they describe and an audit that matched one of those could not fail.
INVARIANTS: list[tuple[str, str, int, str]] = [
    (
        "desktop/src/signin.ts",
        'if (asksForACode(boot)) return (await askForACode(url, username, password)).door;',
        1,
        "the password goes to the endpoint that can finish the sequence",
    ),
    (
        "desktop/src/signin.ts",
        'return { ...door, said: WRONG_CODE, left: Math.max(0, (door.left ?? GUESSES) - 1) };',
        1,
        "a wrong code keeps the form and spends one guess",
    ),
    (
        "desktop/src/signin.ts",
        'if (out.why === OUT_OF_GUESSES || out.why === CODE_EXPIRED || out.why === CHALLENGE_UNKNOWN) {\n    return { at: "password", said: out.why };',
        1,
        "the three refusals that end an attempt go back to the password",
    ),
    (
        "desktop/src/signin.ts",
        'if (fresh.at === "code") return { ...fresh, said: ANOTHER_CODE_SENT, left: door.left };',
        1,
        "another code keeps the guesses already spent",
    ),
    (
        "desktop/src/signin.ts",
        'if (why === NO_ADDRESS_TO_SEND_TO) return { door: { at: "no-address", said: why }, status };',
        1,
        "an account with no address is its own state",
    ),
    (
        "desktop/src/signin.ts",
        'if (why === COULD_NOT_SEND) return { door: { at: "cannot-send", said: why }, status };',
        1,
        "a broken relay is its own state",
    ),
    (
        "desktop/src/signin.ts",
        "export const GUESSES = 5;",
        1,
        "the client counts down from the server's limit",
    ),
    (
        "desktop/src/ui/SignInCode.tsx",
        "<p>{sentTo(door.sentTo, minutes(door.expiresInSeconds))}</p>",
        1,
        "the code form says which inbox and for how long",
    ),
    (
        "desktop/src/ui/Connect.tsx",
        "{!pastThePassword(door) && <h1 className=\"mt-6\">Who are you here?</h1>}",
        1,
        "the heading belongs to the step",
    ),
    (
        "desktop/src/ui/Connect.tsx",
        "      setDoor(next);\n      return;",
        1,
        "the card draws the door the sequencer returned",
    ),
    (
        "mobile/app/connect.tsx",
        "      ) : past ? (\n        <SecondStep",
        1,
        "the phone draws the second step",
    ),
    (
        "mobile/app/connect.tsx",
        'testID="code"',
        1,
        "the phone has a code field",
    ),
    (
        "desktop/src/signin.ts",
        '    door.at === "code" ||\n'
        '    door.at === "no-address" ||\n'
        '    door.at === "cannot-send" ||\n'
        "    settingUp(door)",
        1,
        "the states that replace the password form",
    ),
    (
        "desktop/src/signin.ts",
        'export function asksForACode(boot: Pick<Bootstrap, "authModes">): boolean {\n  return boot.authModes.includes("password+code");',
        1,
        "only a deployment that asks for a code gets a second step",
    ),
    (
        "desktop/src/signin.ts",
        "if (out.why === NEEDS_A_CODE)",
        1,
        "the advice to upgrade is walked rather than repeated",
    ),
    (
        "desktop/src/signin.ts",
        'if (fresh.at === "password" && (fresh.said === TOO_MANY_CODES || status === undefined)) {',
        1,
        "a refused resend keeps the live challenge",
    ),
    (
        "desktop/src/ui/signin-copy.ts",
        'export const triesLeft = (n: number) => (n === 1 ? "1 try left" : `${n} tries left`);',
        1,
        "the guesses left are said, in both numbers",
    ),
    (
        "desktop/src/ui/SignInCode.tsx",
        'if (door.at !== "code") return null;',
        1,
        "the code form is drawn for the code state",
    ),
    (
        "desktop/src/ui/SignInCode.tsx",
        "{(door.said || door.left !== undefined) && (",
        1,
        "the server's refusal is drawn on the code form",
    ),
    (
        "desktop/src/ui/SignInCode.tsx",
        "onClick={onAgain}",
        2,
        "both controls that ask for a code are wired (the form's, and the retry)",
    ),
    (
        "desktop/src/ui/SignInCode.tsx",
        '<button disabled={busy} onClick={onOnward} className="btn primary go">',
        1,
        "the password-only way in is wired",
    ),
    (
        "desktop/src/ui/Connect.tsx",
        ") : pastThePassword(door) ? (",
        1,
        "the second step replaces the form only past the password",
    ),
    (
        "mobile/app/connect.tsx",
        'if (next.at !== "in") return setDoor(next);',
        1,
        "the phone draws the door the sequencer returned",
    ),
    (
        "mobile/app/connect.tsx",
        "useState<Door>(AT_THE_PASSWORD)",
        1,
        "the phone opens at the password",
    ),
    (
        "mobile/app/connect.tsx",
        "await knock(url, boot, username.trim(), password)",
        2,
        "the phone asks the password step through the sequencer (sign in, and retry)",
    ),
    (
        "crates/ft-server/src/auth/policy.rs",
        "Way::Google => false,",
        1,
        "the one way this build cannot finish says so",
    ),
    (
        "crates/ft-server/src/auth/policy.rs",
        "self.implemented() && self.steps().iter().all(|s| s.reached(there))",
        1,
        "a way with no code behind it is never completable",
    ),
    (
        "crates/ft-server/src/auth/policy.rs",
        "if !ceiling.iter().any(|w| w.implemented()) {",
        1,
        "an allowlist with no working way is refused at start-up",
    ),
    (
        "crates/ft-server/src/auth/challenge.rs",
        "const WRONG: usize = 5;",
        1,
        "five guesses, which the clients count down from",
    ),
    (
        "crates/ft-server/src/auth/copy.rs",
        'pub const OUT_OF_GUESSES: &str = "Too many wrong codes. Enter your password again for a new one.";',
        1,
        "the refusal the clients quote",
    ),
    (
        "crates/ft-server/src/auth/challenge.rs",
        "    if same(&live.code, &as_typed(code)) {",
        1,
        "a code is compared with every space taken out of it, not trimmed",
    ),
    (
        "crates/ft-server/src/mail/copy.rs",
        '        subject: format!("Sign-in code for {whose}: {code}"),',
        1,
        "the message writes the code whole",
    ),
    (
        "desktop/src/signin.ts",
        "export const DIGITS = 8;",
        1,
        "the field draws one box per digit of the server's code",
    ),
    (
        "desktop/src/signin.ts",
        'export const digits = (text: string): string => text.replace(/\\D+/g, "").slice(0, DIGITS);',
        1,
        "a paste is the digits in it and no more than a code's worth",
    ),
    (
        "desktop/src/ui/SignInCode.tsx",
        "          value={held.trim()}",
        1,
        "a box holds one digit",
    ),
    (
        "desktop/src/ui/SignInCode.tsx",
        "    if (digits(next).length === DIGITS) onFull(digits(next));",
        1,
        "a complete code sends itself",
    ),
    (
        "desktop/src/ui/SignInCode.tsx",
        "          aria-label={codeBox(at + 1, DIGITS)}",
        1,
        "each box says which digit it is",
    ),
    (
        "desktop/src/ui/Connect.tsx",
        "    const next = await answer(url, door, typed);",
        1,
        "the code answered is the one the field handed over",
    ),
    (
        "mobile/app/connect.tsx",
        "    const next = await answer(url, door, typed);",
        1,
        "the phone answers with the code the field handed over",
    ),
    (
        "mobile/app/connect.tsx",
        '        textContentType="oneTimeCode"',
        1,
        "the phone takes the code out of the message",
    ),
    (
        "desktop/src/ui/SignInCode.tsx",
        '            const typed = digits(e.clipboardData.getData("text"));',
        1,
        "a paste is read for its digits",
    ),
    (
        "desktop/src/ui/SignInCode.tsx",
        '    <div className="code" role="group" aria-label={CODE_FIELD} data-testid="code">',
        1,
        "the eight boxes are one group with a name",
    ),
    (
        "desktop/src/ui/SignInCode.tsx",
        '  const cursor = Math.max(0, slots.findIndex((c) => c === " "));',
        1,
        "the cursor opens in the first empty box",
    ),
    (
        "desktop/src/ui/SignInCode.tsx",
        "              const from = held.trim() ? at : at - 1;",
        1,
        "backspace at an empty box steps back",
    ),
    (
        "desktop/src/ui/SignInCode.tsx",
        "        onFull={onAnswer}",
        1,
        "the field is handed the handler that answers",
    ),
    (
        "mobile/app/connect.tsx",
        # Unindented, because the two sites sit at different depths: the
        # first sign-in's three states are each inside an `if`, and the
        # second step's last one is not. The string appears nowhere else in
        # this file.
        "onFull={onAnswer}",
        # **Two, and the count is the check.** The phone draws `CodeBoxes`
        # from both of its code steps — the second step of `password+code`
        # and the code step of `code+password` — and each has to be handed
        # the handler that answers. One would mean the other draws a field
        # whose eighth digit goes nowhere.
        2,
        "the phone's field is handed the handler that answers",
    ),
    (
        "desktop/src/styles.css",
        "  .first .code .box {\n    flex: 1;",
        1,
        "the boxes share the card's width",
    ),
    (
        "crates/ft-server/src/auth/challenge.rs",
        "fn same(a: &str, b: &str) -> bool {\n    if a.len() != b.len() {",
        1,
        "a code of the wrong length is never the right one",
    ),
    (
        'desktop/src/ui/SignInCode.tsx',
        '          autoFocus={at === cursor}',
        1,
        'the cursor opens in the box the field hands focus to',
    ),
    (
        'desktop/src/ui/SignInCode.tsx',
        '          tabIndex={at === cursor ? 0 : -1}',
        1,
        'the field is one tab stop and not eight',
    ),
    (
        'desktop/src/ui/SignInCode.tsx',
        '          autoComplete="one-time-code"',
        1,
        'every box asks for the code out of the message',
    ),
    (
        'desktop/src/ui/SignInCode.tsx',
        '            if (e.key === "Backspace" && (e.metaKey || e.ctrlKey)) {',
        1,
        'the whole field can be cleared at once',
    ),
    (
        'crates/ft-server/src/mail/copy.rs',
        '             {code}\\n\\n\\\n',
        # Two messages carry a code now: the second step of `password+code`,
        # and the first sign-in. Both have to put it on a line of its own,
        # because the bug this guards is a pointer selecting the line.
        2,
        'the code has its own line in the message, with nothing beside it',
    ),
    # **Counted at zero**, which is the one shape of invariant that says a
    # thing is *gone*. The grouping is what made a copied code fail, and an
    # audit that only listed what must be present could not see it come back.
    (
        "crates/ft-server/src/mail/copy.rs",
        'format!("{} {}", &code[..4], &code[4..])',
        0,
        "the message never groups the code again",
    ),
]

# Which suite runs an arm, and where its tests live.
DESK = ("desktop", "src/ui/sign-in-code.test.tsx")
DESK_PORT = ("desktop", "src/ui/signin-copy-port.test.ts")
DESK_SHEET = ("desktop", "src/ui/styles-contract.test.ts")
PHONE = ("mobile", "src/api/signin.test.ts")
PHONE_PORT = ("mobile", "src/ui/signin-copy-port.test.ts")
RUST = ("cargo", "")

# (name, [files], what it breaks, from, to, [(suite, test title), ...])
#
# A vitest test is named by its `it(...)` string, which is what the JSON
# report calls `title`. A cargo test is named by its path, `--exact`.
#
# **Files, plural, and that is not cosmetic.** The two clients have no shared
# package: `mobile/src/api/signin.ts` is a verbatim port of
# `desktop/src/signin.ts`, held to it by `signin-copy-port.test.ts`. The first
# version of this table named one file and both clients' tests, and the phone
# arms reported *all 1 passed against the broken build* every time — correctly,
# because the phone's suite imports the phone's file and nothing had been done
# to it. The arm still read `caught`, on the desk's verdict alone.
#
# That is this programme's own defect wearing a harness: a check that cannot
# fail, reported as a check that passed. So an arm that claims both clients
# edits both copies, and both suites have to answer for it.
MUTATIONS = [
    (
        "the code form is never drawn",
        ["desktop/src/signin.ts", "mobile/src/api/signin.ts"],
        "the request goes out and the card keeps showing the password field",
        'export function pastThePassword(door: Door): boolean {\n  return door.at === "code" || door.at === "no-address" || door.at === "cannot-send";\n}',
        "export function pastThePassword(door: Door): boolean {\n  return false;\n}",
        [
            (DESK, "draws the code form, for the address the server named"),
            (DESK, "says so, and the password alone is what signs them in"),
        ],
    ),
    (
        "a code deployment is asked for a password alone",
        ["desktop/src/signin.ts", "mobile/src/api/signin.ts"],
        "the client walks into the refusal this ticket was opened for",
        "  if (asksForACode(boot)) return (await askForACode(url, username, password)).door;",
        "  if (false) return (await askForACode(url, username, password)).door;",
        [
            (DESK, "draws the code form, for the address the server named"),
            (PHONE, "opens a challenge and carries the address the server named"),
        ],
    ),
    (
        "a wrong code throws the attempt away",
        ["desktop/src/signin.ts", "mobile/src/api/signin.ts"],
        "one mistyped digit costs a whole new code",
        "    return { ...door, said: WRONG_CODE, left: Math.max(0, (door.left ?? GUESSES) - 1) };",
        '    return { at: "password", said: WRONG_CODE };',
        [
            (DESK, "keeps the form and says how many tries are left"),
            (PHONE, "keeps the form and spends a guess on a wrong code"),
        ],
    ),
    (
        "the three refusals that end an attempt strand you on the code form",
        ["desktop/src/signin.ts", "mobile/src/api/signin.ts"],
        "every further guess is refused the same way and nothing says why",
        'if (out.why === OUT_OF_GUESSES || out.why === CODE_EXPIRED || out.why === CHALLENGE_UNKNOWN) {\n    return { at: "password", said: out.why };\n  }',
        "if (out.why === OUT_OF_GUESSES || out.why === CODE_EXPIRED || out.why === CHALLENGE_UNKNOWN) {\n    return { ...door, said: out.why };\n  }",
        [
            (DESK, "sends the door back to the password after out of guesses"),
            (DESK, "sends the door back to the password after an expired code"),
            (PHONE, "goes back to the password after a forgotten challenge"),
        ],
    ),
    (
        "the guesses left are never shown",
        ["desktop/src/ui/signin-copy.ts", "mobile/src/ui/signin-copy.ts"],
        "somebody finds out they have run out by running out",
        'export const triesLeft = (n: number) => (n === 1 ? "1 try left" : `${n} tries left`);',
        "export const triesLeft = (n: number) => \"\";",
        [
            (DESK, "keeps the form and says how many tries are left"),
            (DESK, "counts down rather than reporting the same number twice"),
        ],
    ),
    (
        "the counter never moves",
        ["desktop/src/signin.ts", "mobile/src/api/signin.ts"],
        "the screen says five tries left for ever, including on the last one",
        "    return { ...door, said: WRONG_CODE, left: Math.max(0, (door.left ?? GUESSES) - 1) };",
        "    return { ...door, said: WRONG_CODE, left: GUESSES };",
        [
            (DESK, "keeps the form and says how many tries are left"),
            (DESK, "counts down rather than reporting the same number twice"),
            (PHONE, "keeps the form and spends a guess on a wrong code"),
        ],
    ),
    (
        "another code buys a fresh allowance of guesses",
        ["desktop/src/signin.ts", "mobile/src/api/signin.ts"],
        "the screen offers five guesses the server will not honour",
        'if (fresh.at === "code") return { ...fresh, said: ANOTHER_CODE_SENT, left: door.left };',
        'if (fresh.at === "code") return { ...fresh, said: ANOTHER_CODE_SENT };',
        [
            (DESK, "replaces the challenge, says the last one is dead, and keeps the guesses spent"),
            (PHONE, "replaces the challenge and keeps the guesses already spent"),
        ],
    ),
    (
        "a refused resend throws away the live challenge",
        ["desktop/src/signin.ts", "mobile/src/api/signin.ts"],
        "the code in somebody's inbox stops being answerable while it still works",
        'if (fresh.at === "password" && (fresh.said === TOO_MANY_CODES || status === undefined)) {\n    return { ...door, said: fresh.said };\n  }',
        "if (false) {\n    return { ...door, said: fresh.said };\n  }",
        [
            (DESK, "keeps the code already sent when the server refuses to send another"),
            (PHONE, "keeps the code already sent when the server refuses to send another"),
        ],
    ),
    (
        "an account with no address reads as a wrong password",
        ["desktop/src/signin.ts", "mobile/src/api/signin.ts"],
        "somebody who got their password right is told they did not",
        'if (why === NO_ADDRESS_TO_SEND_TO) return { door: { at: "no-address", said: why }, status };',
        'if (false) return { door: { at: "no-address", said: why }, status };',
        [
            (DESK, "says so, and the password alone is what signs them in"),
            (PHONE, "names an account with no address, and the password alone gets in"),
        ],
    ),
    (
        "a broken relay draws a code form anyway",
        ["desktop/src/signin.ts", "mobile/src/api/signin.ts"],
        "a field for a code that was never sent, and an empty address above it",
        'if (why === COULD_NOT_SEND) return { door: { at: "cannot-send", said: why }, status };',
        'if (false) return { door: { at: "cannot-send", said: why }, status };',
        [
            (DESK, "says so and offers the send again, with no way round it"),
            (PHONE, "names a broken relay and offers no way round it"),
        ],
    ),
    (
        "the client repeats the server's advice to upgrade",
        ["desktop/src/signin.ts", "mobile/src/api/signin.ts"],
        "the exact screen the owner was shown, from a client that is current",
        "  if (out.why === NEEDS_A_CODE) return (await askForACode(url, username, password)).door;",
        "  if (false) return (await askForACode(url, username, password)).door;",
        [
            (DESK, "walks the second step rather than repeating the server's advice to upgrade"),
            (PHONE, "walks the second step rather than repeating the advice to upgrade"),
        ],
    ),
    (
        "every deployment gains a second step",
        ["desktop/src/signin.ts", "mobile/src/api/signin.ts"],
        "the thing this release must not do to the installations that exist",
        'export function asksForACode(boot: Pick<Bootstrap, "authModes">): boolean {\n  return boot.authModes.includes("password+code");\n}',
        'export function asksForACode(boot: Pick<Bootstrap, "authModes">): boolean {\n  return true;\n}',
        [
            (DESK, "makes one request, to the endpoint it always made it to"),
            (PHONE, "makes one request, to the endpoint it always made it to"),
        ],
    ),
    (
        "the code form does not say which inbox",
        ["desktop/src/ui/SignInCode.tsx"],
        "somebody with a work address and a personal one cannot act on it",
        "<p>{sentTo(door.sentTo, minutes(door.expiresInSeconds))}</p>",
        '<p>{sentTo("", minutes(door.expiresInSeconds))}</p>',
        [(DESK, "draws the code form, for the address the server named")],
    ),
    (
        "the second step draws nothing at all",
        ["desktop/src/ui/SignInCode.tsx"],
        "an empty card where a code form should be",
        '  if (door.at !== "code") return null;',
        "  if (true) return null;",
        [
            (DESK, "draws the code form, for the address the server named"),
            (DESK, "are each wired to the thing they say they do"),
        ],
    ),
    (
        "the server's refusal is not drawn on the code form",
        ["desktop/src/ui/SignInCode.tsx"],
        "a wrong code looks like nothing happening",
        "{(door.said || door.left !== undefined) && (",
        "{false && (",
        [
            (DESK, "keeps the form and says how many tries are left"),
            (DESK, "keeps the code already sent when the server refuses to send another"),
        ],
    ),
    (
        "asking for another code is not wired to anything",
        ["desktop/src/ui/SignInCode.tsx"],
        "a control that looks like a control and does nothing",
        "        disabled={sending || busy}\n        onClick={onAgain}",
        "        disabled={sending || busy}",
        [(DESK, "are each wired to the thing they say they do")],
    ),
    (
        "the password-only way in is not wired to anything",
        ["desktop/src/ui/SignInCode.tsx"],
        "the one account that could add an address is stranded at the door",
        '<button disabled={busy} onClick={onOnward} className="btn primary go">',
        '<button disabled={busy} className="btn primary go">',
        [(DESK, "offer the password-only way in only where the account has no address")],
    ),
    (
        "the card keeps the password step's heading over the code form",
        ["desktop/src/ui/Connect.tsx"],
        "the screen describes the step before the one somebody is on",
        '{!pastThePassword(door) && <h1 className="mt-6">Who are you here?</h1>}',
        '{<h1 className="mt-6">Who are you here?</h1>}',
        [(DESK, "draws the code form, for the address the server named")],
    ),
    (
        "the card never draws the door the sequencer returned",
        ["desktop/src/ui/Connect.tsx"],
        "every request fires, every answer is read, and the screen never moves",
        "      setDoor(next);\n      return;",
        "      return;",
        [
            (DESK, "all end at the one function that moves the door"),
            (DESK, "moves the door nowhere else"),
        ],
    ),
    (
        "the phone never draws the second step",
        ["mobile/app/connect.tsx"],
        "the screen that was never built, still not built on one of the two clients",
        "      {past ? (\n        <SecondStep",
        "      {false ? (\n        <SecondStep",
        [(PHONE, "hands the second step the door, and nothing it made up")],
    ),
    (
        "the phone reaches an endpoint by hand",
        ["mobile/app/connect.tsx"],
        "two clients with two ideas about what a refusal means",
        "    const next = await knock(url, boot, username.trim(), password);",
        '    const next = await fetch(`${url}/api/v1/auth/login`).then(() => AT_THE_PASSWORD);',
        [(PHONE, "reaches every endpoint through the sequencer and none by hand")],
    ),
    (
        "the second step is drawn on every deployment",
        ["desktop/src/ui/Connect.tsx"],
        "a password-only installation gets a card with no password field on it",
        "{pastThePassword(door) ? (",
        "{true ? (",
        [
            (DESK, "draws no part of the code step"),
            (DESK, "asks for the password first, not the code"),
        ],
    ),
    (
        "the phone never draws the door the sequencer returned",
        ["mobile/app/connect.tsx"],
        "every request fires, every answer is read, and the screen never moves",
        "    if (next.at !== \"in\") return setDoor(next);",
        "    if (next.at !== \"in\") return;",
        [(PHONE, "moves the door in one place, and back to the password in one other")],
    ),
    (
        "the phone opens at the code form",
        ["mobile/app/connect.tsx"],
        "a field for a code nobody has been sent, before the password is asked for",
        "useState<Door>(AT_THE_PASSWORD)",
        'useState<Door>({ at: "code", challenge: "", sentTo: "", expiresInSeconds: 0 })',
        [(PHONE, "opens at the password, on every deployment")],
    ),
    (
        "a server refusal is reworded and the clients keep the old words",
        ["crates/ft-server/src/auth/copy.rs"],
        "the code form stops recognising *out of guesses* and strands somebody",
        'pub const OUT_OF_GUESSES: &str = "Too many wrong codes. Enter your password again for a new one.";',
        'pub const OUT_OF_GUESSES: &str = "Too many wrong codes. Start again for a new one.";',
        [
            (DESK_PORT, "OUT_OF_GUESSES is byte-for-byte what the server sends"),
            (PHONE_PORT, "OUT_OF_GUESSES is byte-for-byte what the server sends"),
        ],
    ),
    (
        "the server's guess limit moves and the clients keep counting from five",
        ["crates/ft-server/src/auth/challenge.rs"],
        "the screen promises tries the server will not give",
        "const WRONG: usize = 5;",
        "const WRONG: usize = 3;",
        [
            (DESK_PORT, "are the ones the server allows"),
            (PHONE_PORT, "are the ones the server allows"),
        ],
    ),
    (
        "a way with no code behind it is completable",
        ["crates/ft-server/src/auth/policy.rs"],
        "the day the Google client table lands, `/bootstrap` advertises a door onto nothing",
        "        self.implemented() && self.steps().iter().all(|s| s.reached(there))",
        "        self.steps().iter().all(|s| s.reached(there))",
        [
            (RUST, "auth::policy::tests::a_way_with_no_code_behind_it_is_never_completable"),
            (RUST, "auth::policy::tests::a_way_is_completable_only_if_every_step_is"),
        ],
    ),
    (
        "Google claims to be implemented",
        ["crates/ft-server/src/auth/policy.rs"],
        "the arm is a constant nobody reads, which is how #565 shipped",
        "            Way::Google => false,\n        }\n    }\n\n    /// Every way this build can actually finish.",
        "            Way::Google => true,\n        }\n    }\n\n    /// Every way this build can actually finish.",
        [
            (RUST, "auth::policy::tests::a_way_with_no_code_behind_it_is_never_completable"),
            (
                RUST,
                "auth::policy::tests::an_allowlist_of_ways_this_build_cannot_finish_is_refused",
            ),
        ],
    ),
    (
        "an allowlist nobody can walk through is accepted",
        ["crates/ft-server/src/auth/policy.rs"],
        "`FIRETOWER_AUTH_METHODS=google` comes up as a locked door, which is this ticket",
        "    if !ceiling.iter().any(|w| w.implemented()) {",
        "    if false {",
        [
            (
                RUST,
                "auth::policy::tests::an_allowlist_of_ways_this_build_cannot_finish_is_refused",
            )
        ],
    ),
    # ── The field, and the paste the ticket was opened for ───────────────
    (
        "the eight digits land in one box",
        ["desktop/src/ui/SignInCode.tsx"],
        "the field this ticket replaced, wearing eight borders",
        "          value={held.trim()}",
        "          value={code}",
        [
            (DESK, "draws one box per digit, each holding one of them"),
            (DESK, "spreads a pasted code one digit to a box"),
        ],
    ),
    (
        "a paste keeps whatever came with the code",
        ["desktop/src/ui/SignInCode.tsx"],
        "pasting `1234 5678` out of an older message fails, which is the bug",
        '            const typed = digits(e.clipboardData.getData("text"));',
        '            const typed = e.clipboardData.getData("text");',
        [
            (DESK, "takes the digits out of a paste grouped, as older messages wrote it"),
            (DESK, "takes the digits out of a paste with the line ending it sat on"),
            (DESK, "signs you in"),
        ],
    ),
    (
        "a paste keeps the first eight characters rather than the first eight digits",
        ["desktop/src/signin.ts", "mobile/src/api/signin.ts"],
        "a code copied with the sentence in front of it fills the boxes with the sentence",
        'export const digits = (text: string): string => text.replace(/\\D+/g, "").slice(0, DIGITS);',
        "export const digits = (text: string): string => text.slice(0, DIGITS);",
        [
            (DESK, "takes the digits out of a paste with the words in front of it"),
            (PHONE, "takes the digits and not the first eight characters"),
        ],
    ),
    (
        "the code never sends itself",
        ["desktop/src/ui/SignInCode.tsx"],
        "the button hunt the owner asked to be rid of, with no button pressed for them",
        "    if (digits(next).length === DIGITS) onFull(digits(next));",
        "    if (false) onFull(digits(next));",
        [
            (DESK, "sends itself on the eighth digit and on no other"),
            (DESK, "signs you in"),
        ],
    ),
    (
        "the code sends itself a digit early",
        ["desktop/src/ui/SignInCode.tsx"],
        "seven digits answered, refused as wrong, and a guess spent on nothing",
        "    if (digits(next).length === DIGITS) onFull(digits(next));",
        "    if (digits(next).length >= DIGITS - 1) onFull(digits(next));",
        [(DESK, "sends itself on the eighth digit and on no other")],
    ),
    (
        "the code answered is the one in state",
        ["desktop/src/ui/Connect.tsx", "mobile/app/connect.tsx"],
        "a field that fills itself answers seven digits, every time",
        "    const next = await answer(url, door, typed);",
        "    const next = await answer(url, door, code);",
        [
            (DESK, "answers with the code the field handed it, not the one in state"),
            (PHONE, "answers with the code the field handed it, not the one in state"),
        ],
    ),
    (
        "the field is handed nothing to send to",
        ["desktop/src/ui/SignInCode.tsx", "mobile/app/connect.tsx"],
        "a complete code calls a handler that does nothing, on both clients",
        "        onFull={onAnswer}",
        "        onFull={() => {}}",
        [
            (DESK, "answers with the code the field handed it, not the one in state"),
            (PHONE, "answers with the code the field handed it, not the one in state"),
        ],
    ),
    (
        "the boxes are eight unlabelled controls",
        ["desktop/src/ui/SignInCode.tsx"],
        "a screen reader meets eight fields called *edit* and no way to hear where it is",
        "          aria-label={codeBox(at + 1, DIGITS)}",
        '          aria-label=""',
        [(DESK, "is one labelled group rather than eight unlabelled boxes")],
    ),
    (
        "the field is not a group with a name",
        ["desktop/src/ui/SignInCode.tsx"],
        "eight controls that are one value, and nothing saying so",
        '    <div className="code" role="group" aria-label={CODE_FIELD} data-testid="code">',
        '    <div className="code" data-testid="code">',
        [(DESK, "is one labelled group rather than eight unlabelled boxes")],
    ),
    (
        "the cursor opens in the last box",
        ["desktop/src/ui/SignInCode.tsx"],
        "the screen opens with the caret in the eighth box of an empty field",
        "          autoFocus={at === cursor}",
        "          autoFocus={at === DIGITS - 1}",
        [(DESK, "opens with the cursor in the first empty box, and in one box only")],
    ),
    (
        "backspace at an empty box goes nowhere",
        ["desktop/src/ui/SignInCode.tsx"],
        "no way back out of a field filled by typing forwards",
        "              const from = held.trim() ? at : at - 1;",
        "              const from = at;",
        [(DESK, "steps back out of an empty box and clears the one before it")],
    ),
    (
        "the field is eight tab stops rather than one",
        ["desktop/src/ui/SignInCode.tsx"],
        "tabbing eight times through one value, on the surface that is primary",
        "          tabIndex={at === cursor ? 0 : -1}",
        "          tabIndex={0}",
        [(DESK, "is one tab stop, at the box the cursor is in")],
    ),
    (
        "the code out of the message is offered on one box",
        ["desktop/src/ui/SignInCode.tsx"],
        "WebKit fills a *run* of these a character each, and a run of one is not one",
        '          autoComplete="one-time-code"',
        '          autoComplete={at === 0 ? "one-time-code" : "off"}',
        [(DESK, "asks the system for digits, and for the code out of the message")],
    ),
    (
        "the whole field cannot be cleared at once",
        ["desktop/src/ui/SignInCode.tsx"],
        "eight boxes and no way to empty them, because ⌘A only ever selects one",
        '            if (e.key === "Backspace" && (e.metaKey || e.ctrlKey)) {',
        "            if (false) {",
        [(DESK, "clears the whole field on the chord that clears a line")],
    ),
    (
        "the field draws fewer boxes than the code has digits",
        ["desktop/src/signin.ts", "mobile/src/api/signin.ts"],
        "two boxes nobody can fill and a code that never completes itself",
        "export const DIGITS = 8;",
        "export const DIGITS = 6;",
        [
            (DESK_PORT, "are as many as the server's code has digits"),
            (PHONE_PORT, "are as many as the server's code has digits"),
        ],
    ),
    (
        "the boxes do not share the card's width",
        ["desktop/src/styles.css"],
        "eight full-width boxes down a sign-in screen, and nothing else goes red",
        "  .first .code .box {\n    flex: 1;",
        "  .first .code .box {",
        [(DESK_SHEET, "spreads the code field's boxes across the card and rings the one in use")],
    ),
    (
        "the phone's field takes no autofill",
        ["mobile/app/connect.tsx"],
        "somebody leaves the app to read a code the system could have offered",
        '        textContentType="oneTimeCode"',
        '        textContentType="none"',
        [(PHONE, "asks the phone for a number pad and for the code out of the message")],
    ),
    # ── The code in the message, and the code coming back ────────────────
    (
        "the message writes the code grouped again",
        ["crates/ft-server/src/mail/copy.rs"],
        "the bug exactly as it was reported: copy the code, paste it, be told it is wrong",
        "pub fn sign_in_code(organization: Option<&str>, code: &str, minutes: u64) -> SignInCode {\n    let whose",
        'pub fn sign_in_code(organization: Option<&str>, code: &str, minutes: u64) -> SignInCode {\n    let code = &format!("{} {}", &code[..4], &code[4..]);\n    let whose',
        [
            (RUST, "auth::challenge::tests::the_code_out_of_the_email_is_the_code_that_works"),
            (
                RUST,
                "api::auth::tests::the_code_that_arrives_opens_a_session_and_proves_the_address",
            ),
        ],
    ),
    (
        "the message puts something beside the code on its line",
        ["crates/ft-server/src/mail/copy.rs"],
        "a selection that takes the line takes a word with it",
        '             {code}\\n\\n\\\n',
        '             Code: {code}\\n\\n\\\n',
        [
            (DESK, "puts the code on a line of its own, with nothing beside it"),
            (RUST, "auth::challenge::tests::the_code_out_of_the_email_is_the_code_that_works"),
            (
                RUST,
                "api::auth::tests::the_code_that_arrives_opens_a_session_and_proves_the_address",
            ),
        ],
    ),
    (
        "a code with a space in it is refused",
        ["crates/ft-server/src/auth/challenge.rs"],
        "`trim` strips the ends and not the middle, which is the whole of the defect",
        "    if same(&live.code, &as_typed(code)) {",
        "    if same(&live.code, code.trim()) {",
        [
            (
                RUST,
                "auth::challenge::tests::a_code_with_a_space_in_the_middle_is_still_the_code",
            ),
            (
                RUST,
                "auth::challenge::tests::whitespace_anywhere_in_a_pasted_code_is_not_part_of_it",
            ),
        ],
    ),
    (
        "taking the spaces out lets a short code in",
        ["crates/ft-server/src/auth/challenge.rs"],
        "**the control on the one above**: `1234 567` is seven digits and must not open anything",
        "fn same(a: &str, b: &str) -> bool {\n    if a.len() != b.len() {",
        "fn same(a: &str, b: &str) -> bool {\n    if false {",
        [
            (
                RUST,
                "auth::challenge::tests::taking_the_spaces_out_does_not_make_a_wrong_code_right",
            ),
            (
                RUST,
                "auth::challenge::tests::comparing_codes_is_about_the_value_and_not_the_timing",
            ),
        ],
    ),
    (
        "the refusal shuts a deployment that has a working way in",
        ["crates/ft-server/src/auth/policy.rs"],
        "`password,google` stops booting over an entry that changes nothing",
        "    if !ceiling.iter().any(|w| w.implemented()) {",
        "    if ceiling.iter().any(|w| !w.implemented()) {",
        [
            (
                RUST,
                "auth::policy::tests::an_allowlist_of_ways_this_build_cannot_finish_is_refused",
            )
        ],
    ),
]

# **Unbuffered**, because a full run is long enough to want to watch. Python
# buffers stdout when it is not a tty, so piping this to a file showed
# nothing at all until the process exited.
print = functools.partial(print, flush=True)  # noqa: A001

RESET, BOLD = "\033[0m", "\033[1m"
GREEN, RED, YELLOW, DIM = "\033[32m", "\033[31m", "\033[33m", "\033[2m"

_APPLIED: dict[pathlib.Path, str] = {}

# **Written to disk before the edit, which is the only layer that survives a
# `SIGKILL`.** A name of its own, so a run of this and a run of
# `signin_policy.py` cannot repair each other's edits — a shared journal
# would make `--repair` put back a file the other harness is still using.
JOURNAL = ROOT / "target" / "mutation-journal-signin-code.json"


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
    held = json.loads(JOURNAL.read_text())
    for name, original in held.items():
        pathlib.Path(name).write_text(original)
        print(f"{GREEN}put back{RESET} {name}")
    JOURNAL.unlink()
    return 0


def audit() -> int:
    """**Is the tree free of mutations?** Asked without the journal.

    The journal is this tool's own record, and a tool that can surprise you
    should not be the thing that certifies itself. So this asks git what has
    changed and then checks invariants that would catch a leftover mutation
    even if the journal were missing, wrong, or deleted.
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

    For each one: apply it, run the invariant check, and require it to go
    red. A mutation the audit cannot see is reported rather than hidden — the
    audit does not have to cover all of them, but which ones it covers has to
    be a fact rather than an assumption.

    No compiling and no test run: it is string edits and a catalogue read, so
    there is no reason not to run it.
    """
    print(f"{BOLD}can the audit see each mutation?{RESET}\n")
    unseen = []
    for n, (name, rels, _breaks, old_s, new_s, _tests) in enumerate(MUTATIONS, 1):
        if any((ROOT / rel).read_text().count(old_s) != 1 for rel in rels):
            print(f"{YELLOW}  ?{RESET} {n:3}. {name} {DIM}— anchor is stale{RESET}")
            unseen.append((n, name, "anchor is stale"))
            continue
        for rel in rels:
            path = ROOT / rel
            original = path.read_text()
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
    uncovered = [u for u in unseen if u[2] != "anchor is stale"]
    if uncovered:
        print(
            f"{DIM}{len(uncovered)} are not covered, which is allowed: --audit is a "
            f"cheap net for the edits most worth catching, not a second copy of the "
            f"mutation table. Named so it is a fact:{RESET}"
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


def run_vitest(package: str, groups: dict[str, list[str]], env) -> tuple[str, str]:
    """Run exactly these files in one package. Returns (outcome, detail).

    `groups` is `file → [test titles]`. Classified on vitest's own JSON
    report, test by test: a named title that is not in the report at all is
    inconclusive, which is trap 2 and the one that bites hardest here —
    these names are prose, and prose gets edited.
    """
    report = pathlib.Path(tempfile.mkdtemp()) / "vitest.json"
    args = ["pnpm", "vitest", "run", *groups.keys(), "--reporter=json", f"--outputFile={report}"]
    try:
        subprocess.run(
            args,
            cwd=ROOT / package,
            env=env,
            capture_output=True,
            text=True,
            timeout=TIMEOUT,
        )
    except subprocess.TimeoutExpired:
        return "inconclusive", f"{package} did not finish inside {TIMEOUT}s"

    if not report.exists():
        return "inconclusive", f"{package} wrote no report — it did not transform"
    try:
        read = json.loads(report.read_text())
    except json.JSONDecodeError:
        return "inconclusive", f"{package}'s report is not readable"

    seen: dict[str, str] = {}
    for file_result in read.get("testResults", []):
        for case in file_result.get("assertionResults", []):
            seen[case["title"]] = case["status"]

    wanted = [t for titles in groups.values() for t in titles]
    missing = [t for t in wanted if t not in seen]
    if missing:
        return "inconclusive", f"{package}: no test called {missing[0]!r} — a name is wrong"
    failed = [t for t in wanted if seen[t] == "failed"]
    if failed:
        return "caught", f"{len(failed)} of {len(wanted)} failed"
    return "MISSED", f"all {len(wanted)} passed against the broken build"


def run_cargo(tests: list[str], env) -> tuple[str, str]:
    """Run exactly these tests. Returns (outcome, detail).

    Classified on cargo's own `N passed; N failed` line and never on
    `returncode`, and the count has to equal the number of tests named —
    `--exact` against a name that does not exist runs nothing and reports no
    failures, which reads as MISSED.
    """
    args = ["cargo", "test", "-p", "ft-server", "--lib", "--", *tests, "--exact", "--test-threads=4"]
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


def run(named, env) -> tuple[str, str]:
    """Every suite an arm names, with one verdict over all of them.

    Caught if any suite caught it; inconclusive if any suite could not say.
    An arm that names two clients is making one claim about both.
    """
    by_suite: dict[tuple[str, str], dict[str, list[str]]] = {}
    for (package, file), title in named:
        by_suite.setdefault((package, file), {}).setdefault(file, []).append(title)

    outcomes = []
    for (package, _file), groups in by_suite.items():
        if package == "cargo":
            outcomes.append(run_cargo([t for ts in groups.values() for t in ts], env))
        else:
            outcomes.append(run_vitest(package, groups, env))

    detail = "; ".join(d for _o, d in outcomes)
    if any(o == "inconclusive" for o, _d in outcomes):
        return "inconclusive", detail
    if any(o == "caught" for o, _d in outcomes):
        return "caught", detail
    return "MISSED", detail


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
    env.setdefault("DATABASE_URL", "postgres://firetower:firetower@127.0.0.1:5462/firetower")
    # vitest's own colour codes would end up in the report path and in the
    # summary this prints.
    env["NO_COLOR"] = "1"

    results = []
    for n in wanted:
        name, rels, breaks, old, new, named = MUTATIONS[n - 1]
        counts = {rel: (ROOT / rel).read_text().count(old) for rel in rels}
        stale = {rel: c for rel, c in counts.items() if c != 1}
        if stale:
            rel, c = next(iter(stale.items()))
            results.append(
                (n, name, "inconclusive", f"{rel}: the anchor matches {c} times, not 1")
            )
            print(
                f"{YELLOW}  ?{RESET} {n:3}. {name} "
                f"{DIM}— {rel}: anchor matches {c} times{RESET}"
            )
            continue

        for rel in rels:
            path = ROOT / rel
            original = path.read_text()
            _APPLIED[path] = original
            _journal(_APPLIED)
            path.write_text(original.replace(old, new))
        started = time.time()
        try:
            outcome, detail = run(named, env)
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
            print(f"      tests:  {', '.join(t for _s, t in named)}")
        results.append((n, name, outcome, detail))

    print()
    counts = {k: sum(1 for r in results if r[2] == k) for k in ("caught", "MISSED", "inconclusive")}
    print(
        f"{BOLD}{counts['caught']} caught, {counts['MISSED']} missed, "
        f"{counts['inconclusive']} inconclusive{RESET}"
    )
    # Outside the repository: it is the record of one run, not a thing to commit.
    record = pathlib.Path(tempfile.gettempdir(), "signin-code-screen-mutations.json")
    record.write_text(
        json.dumps(
            [{"n": n, "name": nm, "outcome": o, "detail": d} for n, nm, o, d in results], indent=2
        )
        + "\n"
    )
    print(f"{DIM}the run is in {record}{RESET}")
    # A miss is a failure. So is an inconclusive: it is a mutation nobody has
    # an answer for, and counting it as caught is how a harness comes to
    # report a score it has not earned.
    return 1 if counts["MISSED"] or counts["inconclusive"] else 0


if __name__ == "__main__":
    sys.exit(main())
