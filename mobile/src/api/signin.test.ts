/**
 * The sign-in sequence on the phone, and what the connect screen does with
 * it.
 *
 * **What this suite can and cannot see, stated rather than discovered.**
 * `vitest.config.ts` runs the phone's logic with no renderer — `react-native`
 * is a stub, there is no `.tsx` in `include`, and nothing here has ever drawn
 * a component. So the desk's `sign-in-code.test.tsx` is where the rendered
 * screen is asserted, and the two clients draw from one sequencer held
 * byte-for-byte to it by `ui/signin-copy-port.test.ts`.
 *
 * What is left over is the screen's own wiring, and it is held here the only
 * way this suite can: by reading `app/connect.tsx`. Each door state has to
 * have a branch that draws it, each control has to reach the sequencer, and
 * the password-only path has to be untouched. That is weaker than pressing a
 * button and it is named as weaker; it is not nothing, and it is the
 * invariant that would have caught the screen that was never built.
 *
 * **The code field is the one part of this that is not weaker here.** What a
 * paste turns into is `digits` in the sequencer, which both clients share and
 * this suite can call directly — so the rule the phone's field runs on is
 * asserted on the phone, against the real function, and not inferred from the
 * desk's rendering of it.
 */
import { readdirSync, readFileSync } from "node:fs";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  again,
  answer,
  AT_THE_PASSWORD,
  atTheDoor,
  DIGITS,
  digits,
  knock,
  onward,
  signsInWithACode,
  type CodeDoor,
  type Door,
} from "./signin";
import {
  ANOTHER_CODE_SENT,
  CHALLENGE_UNKNOWN,
  CODE_EXPIRED,
  COULD_NOT_SEND,
  NEEDS_A_CODE,
  NO_ADDRESS_TO_SEND_TO,
  NO_CODE_NEEDED,
  OUT_OF_GUESSES,
  TOO_MANY_CODES,
  WRONG_CODE,
} from "~/ui/signin-copy";
import type { Bootstrap } from "./probe";

const URL_ = "https://ft.westlabs.test";
const SENT_TO = "d•••@westlabs.com";

const WITH_CODE: Bootstrap = {
  version: "0.60.0",
  eventsPath: "/events",
  organization: "West Labs",
  authModes: ["password+code"],
};
const PASSWORD_ONLY: Bootstrap = { ...WITH_CODE, authModes: ["password"] };

type Answer = { status: number; body: unknown };
let script: Answer[] = [];
let asked: { path: string; body: Record<string, unknown> }[] = [];

const codeSent = (challenge: string): Answer => ({
  status: 200,
  body: { challenge, sentTo: SENT_TO, expiresInSeconds: 600 },
});
const signedIn: Answer = {
  status: 200,
  body: { token: "tok_live", user: { username: "dan", mustChangePassword: false } },
};
const refused = (status: number, message: string): Answer => ({
  status,
  body: { code: status === 400 ? "InvalidRequest" : "Unauthorized", message },
});

beforeEach(() => {
  script = [];
  asked = [];
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    const next = script.shift();
    if (!next) throw new Error(`nothing scripted for ${url}`);
    asked.push({
      path: String(url).replace(URL_, ""),
      body: JSON.parse(String(init?.body ?? "{}")),
    });
    return { ok: next.status < 400, status: next.status, json: async () => next.body } as Response;
  });
});

async function atTheCodeForm(challenge = "ch_first"): Promise<CodeDoor> {
  script = [codeSent(challenge)];
  const door = await knock(URL_, WITH_CODE, "dan", "first-password");
  if (door.at !== "code") throw new Error(`expected the code form, got ${door.at}`);
  return door;
}

describe("a deployment that signs in with a password only", () => {
  it("makes one request, to the endpoint it always made it to", async () => {
    script = [signedIn];
    const door = await knock(URL_, PASSWORD_ONLY, "dan", "first-password");
    // The list, not a contains: a second step added for everybody would show
    // up here and nowhere else.
    expect(asked.map((a) => a.path)).toEqual(["/api/v1/auth/login"]);
    expect(door).toEqual({
      at: "in",
      token: "tok_live",
      user: "dan",
      mustChangePassword: false,
    });
  });

  it("keeps a temporary password a temporary password", async () => {
    script = [
      { status: 200, body: { token: "t", user: { username: "dan", mustChangePassword: true } } },
    ];
    expect(await knock(URL_, PASSWORD_ONLY, "dan", "temp")).toMatchObject({
      at: "in",
      mustChangePassword: true,
    });
  });
});

describe("a password on a deployment that sends a code", () => {
  it("opens a challenge and carries the address the server named", async () => {
    const door = await atTheCodeForm();
    expect(asked.map((a) => a.path)).toEqual(["/api/v1/auth/challenge"]);
    expect(door).toEqual({
      at: "code",
      challenge: "ch_first",
      sentTo: SENT_TO,
      expiresInSeconds: 600,
    });
  });

  it("walks the second step rather than repeating the advice to upgrade", async () => {
    script = [refused(401, NEEDS_A_CODE), codeSent("ch_late")];
    const door = await knock(URL_, PASSWORD_ONLY, "dan", "first-password");
    expect(asked.map((a) => a.path)).toEqual(["/api/v1/auth/login", "/api/v1/auth/challenge"]);
    expect(door.at).toBe("code");
    expect(JSON.stringify(door)).not.toContain("Update Firetower");
  });

  it("signs in on the password where the deployment has stopped sending codes", async () => {
    script = [refused(400, NO_CODE_NEEDED), signedIn];
    const door = await knock(URL_, WITH_CODE, "dan", "first-password");
    expect(asked.map((a) => a.path)).toEqual(["/api/v1/auth/challenge", "/api/v1/auth/login"]);
    expect(door).toMatchObject({ at: "in", token: "tok_live" });
  });
});

describe("answering the code", () => {
  it("sends the challenge the form is holding, and the digits trimmed", async () => {
    const door = await atTheCodeForm();
    script = [signedIn];
    const inNow = await answer(URL_, door, "  12345678 ");
    expect(asked.at(-1)?.body).toEqual({ challenge: "ch_first", code: "12345678" });
    expect(inNow).toMatchObject({ at: "in", token: "tok_live" });
  });

  it("keeps the form and spends a guess on a wrong code", async () => {
    const first = await atTheCodeForm();
    script = [refused(401, WRONG_CODE)];
    const door = await answer(URL_, first, "11111111");
    expect(door).toEqual({ ...first, said: WRONG_CODE, left: 4 });
  });

  for (const [what, said] of [
    ["out of guesses", OUT_OF_GUESSES],
    ["an expired code", CODE_EXPIRED],
    ["a forgotten challenge", CHALLENGE_UNKNOWN],
  ] as const) {
    it(`goes back to the password after ${what}`, async () => {
      const first = await atTheCodeForm();
      script = [refused(401, said)];
      expect(await answer(URL_, first, "11111111")).toEqual({ at: "password", said });
    });
  }

  it("keeps the challenge when nothing answered at all", async () => {
    const first = await atTheCodeForm();
    vi.stubGlobal("fetch", async () => {
      throw new Error("Load failed");
    });
    const door = await answer(URL_, first, "12345678");
    // The challenge is untouched on the server, so the form is still the
    // right one: going back to the password would throw away a live code.
    expect(door).toEqual({ ...first, said: "Load failed" });
  });
});

describe("asking for another code", () => {
  it("replaces the challenge and keeps the guesses already spent", async () => {
    const first = await atTheCodeForm("ch_first");
    script = [refused(401, WRONG_CODE)];
    const wrong = (await answer(URL_, first, "11111111")) as CodeDoor;

    script = [codeSent("ch_second")];
    const door = await again(URL_, wrong, "dan", "first-password");
    expect(door).toEqual({
      at: "code",
      challenge: "ch_second",
      sentTo: SENT_TO,
      expiresInSeconds: 600,
      said: ANOTHER_CODE_SENT,
      // `challenge::open` carries wrong guesses across codes on purpose.
      left: 4,
    });
  });

  it("keeps the code already sent when the server refuses to send another", async () => {
    const first = await atTheCodeForm("ch_first");
    script = [refused(401, TOO_MANY_CODES)];
    const door = await again(URL_, first, "dan", "first-password");
    // `open_for` puts the account's entry back untouched, so the live code is
    // still `ch_first` and the form must still be answering it.
    expect(door).toEqual({ ...first, said: TOO_MANY_CODES });

    script = [signedIn];
    await answer(URL_, door as CodeDoor, "12345678");
    expect(asked.at(-1)?.body.challenge).toBe("ch_first");
  });
});

describe("the two states where the second step cannot start", () => {
  it("names an account with no address, and the password alone gets in", async () => {
    script = [refused(400, NO_ADDRESS_TO_SEND_TO)];
    const door = await knock(URL_, WITH_CODE, "admin", "first-password");
    expect(door).toEqual({ at: "no-address", said: NO_ADDRESS_TO_SEND_TO });

    script = [signedIn];
    expect(await onward(URL_, "admin", "first-password")).toMatchObject({ at: "in" });
    expect(asked.at(-1)?.path).toBe("/api/v1/auth/login");
  });

  it("names a broken relay and offers no way round it", async () => {
    script = [{ status: 500, body: { code: "Internal", message: COULD_NOT_SEND } }];
    const door = await knock(URL_, WITH_CODE, "dan", "first-password");
    expect(door).toEqual({ at: "cannot-send", said: COULD_NOT_SEND });
    // One request. A client that fell back to `POST /auth/login` here would
    // be asking an endpoint that refuses a bare password on this deployment.
    expect(asked.map((a) => a.path)).toEqual(["/api/v1/auth/challenge"]);
  });
});

/* ── The screen, read ─────────────────────────────────────────────────── */

describe("the connect screen", () => {
  /**
   * Line endings normalised, and here it is load-bearing rather than
   * precautionary.
   *
   * Git on Windows checks out with CRLF, and the assertion below that spans
   * three lines would stop matching there. **`mobile.yml` runs on Ubuntu
   * only**, so nothing in this repository would ever have said so — the
   * desk's suite has a Windows leg and found the same bug in the port test;
   * this file has no leg that could. *the same assertions on a Windows
   * checkout* is what stands in for one.
   */
  const source = readFileSync(new URL("../../app/connect.tsx", import.meta.url), "utf8").replace(
    /\r\n/g,
    "\n",
  );

  /** Every state the sequencer can hand the screen. */
  const states = ["code", "no-address", "cannot-send"];

  it("draws every state the second step can be in", () => {
    // The measure that this test is measuring something: the component has
    // to be here at all.
    expect(source).toContain("function SecondStep({");
    for (const at of states) {
      expect(source, `the "${at}" state draws nothing`).toContain(`door.at === "${at}"`);
    }
  });

  it("hands the second step the door, and nothing it made up", () => {
    /* **One string, not three.** The first version of this asked for
       `{past ? (` on its own, which is also how the screen picks the lock
       icon over the sent-message one twelve lines up — so switching the
       second step off left it green. A mutation run is what said so. The
       question is whether *this* branch is the one `past` opens. */
    expect(source).toContain("      ) : past ? (\n        <SecondStep\n          door={door}");
    expect(source).toContain("const past = pastThePassword(door);");
  });

  /**
   * The same question of the first sign-in's branch, and it is asked the
   * same way for the same reason.
   *
   * `settingUp(door)` is read twice on this screen — once to choose this
   * branch, and once inside the sequencer — so a bare `{settingUp(door) ? (`
   * would not say that *this* branch is the one it opens.
   */
  it("hands the first sign-in the door too", () => {
    expect(source).toContain("function FirstStep({");
    expect(source).toContain(") : settingUp(door) ? (\n        <FirstStep\n          door={door}");
    // The first two open a branch; the last is what is left, so it is
    // spelt as the guard that gets there — the same shape `SecondStep` uses
    // for `code`. Asked of both forms so that a state removed from the
    // component is caught whichever way it was written.
    for (const at of ["first-address", "first-code"]) {
      expect(source, `the "${at}" state draws nothing`).toContain(`door.at === "${at}"`);
    }
    expect(source).toContain(`door.at !== "first-password"`);
  });

  it("reaches every endpoint through the sequencer and none by hand", () => {
    expect(source).toContain("await knock(url, boot, username.trim(), password)");
    expect(source).toContain("await answer(url, door, typed)");
    expect(source).toContain("await again(url, door, username.trim(), password)");
    expect(source).toContain("await onward(url, username.trim(), password)");
    expect(source).toContain("await askForAFirstCode(url, typed)");
    expect(source).toContain("await answerFirstCode(url, door, typed)");
    expect(source).toContain("await chooseFirstPassword(url, door, chosen, chosenAgain)");
    expect(source).not.toContain("/api/v1/auth/");
  });

  /**
   * **The one link between a field that sends itself and the request.**
   *
   * The code answered is the one the field handed over, not the one in
   * state: `setCode` has been called and `code` is still the seven that were
   * there when the eighth digit lands. A screen that read the state here
   * would answer seven digits, every time, and look exactly like a wrong
   * code. The desk's suite asserts the same pair.
   */
  it("answers with the code the field handed it, not the one in state", () => {
    expect(source).toContain("const send = async (typed: string = code) => {");
    expect(source).not.toContain("await answer(url, door, code)");
    expect(source).toContain("onFull={onAnswer}");
    expect(source).toContain("onAnswer={send}");
  });

  /**
   * **What the phone's field asks the platform for.**
   *
   * The three things a one-time code field on a phone has to say, and the
   * reason there is one input under eight boxes rather than eight inputs:
   * `oneTimeCode` is a content type that fills **one** field, there is no
   * split-field support to reach for the way a browser has one, and eight
   * `TextInput`s juggling focus across two platforms is the part that would
   * break. The desk's suite renders its own field and asserts the markup;
   * there is no renderer here, so this is the source.
   */
  it("asks the phone for a number pad and for the code out of the message", () => {
    const field = source.slice(source.indexOf("function CodeBoxes({"));
    expect(field, "CodeBoxes is not in this file any more").toBeTruthy();
    expect(field).toContain('keyboardType="number-pad"');
    expect(field).toContain('textContentType="oneTimeCode"');
    expect(field).toContain('autoComplete="one-time-code"');
    expect(field).toContain("accessibilityLabel={CODE_FIELD}");
    expect([...field.matchAll(/<TextInput\n/g)]).toHaveLength(1);
    // One box per digit, and the number is the sequencer's rather than
    // this screen's — `signin-copy-port.test.ts` holds that to the server's.
    expect(field).toContain("Array.from({ length: DIGITS }");
  });

  it("moves the door in one place, and without asking in four others", () => {
    expect(source).toContain("const apply = (next: Door) => {");
    /* go, send, resend, anyway, the first sign-in's three, and the cloud
       door's three — a code asked for, a code answered, and a Google round
       trip claimed. `goToGoogle`'s two early exits are `return apply(…)` on
       a door the sequencer built, which this deliberately does not count:
       what it counts is the sites that act on a fresh answer. */
    expect([...source.matchAll(/\n    apply\(next\);/g)]).toHaveLength(10);
    /* `apply`, and the moves that answer nothing: into the first sign-in,
       back out of it, back to the cloud door from its code form, and the
       one a Google round trip makes with what it came back holding. Each
       named below, so a count that still says five cannot be five of
       something else. */
    expect([...source.matchAll(/setDoor\(/g)]).toHaveLength(5);
    expect(source).toContain("setDoor(AT_THE_PASSWORD);");
    expect(source).toContain("setDoor(AT_THE_ADDRESS);");
    expect(source).toContain("setDoor(AT_THE_DOOR);");
  });

  /**
   * Where the door opens is the deployment's, and this is the line the
   * whole ticket turns on.
   *
   * It was `useState<Door>(AT_THE_PASSWORD)`, flat, which is why
   * `FIRETOWER_AUTH_METHODS=code,google` left the phone drawing a username
   * field over a server that holds no passwords. *opens at the password, on
   * every deployment* is what this test used to be called, and the name was
   * the defect written down.
   *
   * The behaviour of `atTheDoor` over real `authModes` is held in *the door
   * a deployment opens at* below; this is the narrower claim that the
   * screen asks it at all.
   */
  it("opens where the deployment says, not where the screen assumes", () => {
    expect(source).toContain(
      "useState<Door>(atTheDoor(boot) ? AT_THE_DOOR : AT_THE_PASSWORD)",
    );
    expect(AT_THE_PASSWORD).toEqual({ at: "password" });
    // And the code field is drawn by `SecondStep` and by nothing else, so it
    // cannot be on screen before a code has been sent. The field itself is
    // `CodeBoxes`, below `SecondStep` in the file and used in one place.
    // Drawn by the two steps that ask for a code and by nothing else, so it
    // cannot be on screen before one has been sent. It is one component:
    // `CodeBoxes` is below both of them in the file and the phone has no
    // second copy of it.
    const steps = Math.min(
      source.indexOf("function FirstStep({"),
      source.indexOf("function SecondStep({"),
    );
    expect([...source.matchAll(/<CodeBoxes\n/g)]).toHaveLength(3);
    expect(source.slice(steps)).toContain("<CodeBoxes\n");
    expect(source.slice(0, steps)).not.toContain("<CodeBoxes");
    expect([...source.matchAll(/function CodeBoxes\(/g)]).toHaveLength(1);
    expect(source.slice(steps)).toContain('testID="code"');
  });
});

/**
 * The platform this suite has no leg on.
 *
 * `mobile.yml` runs on Ubuntu and nothing else, so every assertion above that
 * reads `app/connect.tsx` is checked against one set of line endings. The
 * desk's port test was enforceable on two platforms out of three and failed
 * on the third; this one is enforceable on one out of three and could not
 * fail on the other two at all.
 *
 * So the Windows checkout is made rather than waited for, and the assertion
 * that would break on it — the three-line one, which a mutation run already
 * showed is the only wording here that bites — is run against it.
 */
describe("the same assertions on a Windows checkout", () => {
  const crlf = readFileSync(new URL("../../app/connect.tsx", import.meta.url), "utf8").replace(
    /\r?\n/g,
    "\r\n",
  );
  const asRead = crlf.replace(/\r\n/g, "\n");

  it("still finds the branch that draws the second step", () => {
    expect(asRead).toContain("      ) : past ? (\n        <SecondStep\n          door={door}");
    // The control: it is the normalising doing the work, not the assertion
    // being insensitive. Read as Windows hands it over, this does not match.
    expect(crlf).not.toContain("      ) : past ? (\n        <SecondStep\n          door={door}");
  });

  it("still finds the branch that draws the cloud door", () => {
    expect(asRead).toContain(
      'door.at === "door" || door.at === "sent" ? (\n        <CloudDoor\n          door={door}',
    );
    expect(crlf).not.toContain(
      'door.at === "door" || door.at === "sent" ? (\n        <CloudDoor\n          door={door}',
    );
  });

  it("counts the same handlers and the same door writes", () => {
    expect([...asRead.matchAll(/\n    apply\(next\);/g)]).toHaveLength(10);
    expect([...asRead.matchAll(/setDoor\(/g)]).toHaveLength(5);
  });
});

/* The door states the screen must handle are the ones the type declares, so
   a tenth added later without a branch is caught rather than drawn blank. */
describe("the door's states", () => {
  /**
   * **It was nine, then eight, and is ten.** `signup-address` stood beside
   * `first-address` and was declared here without ever being reachable on
   * this client; the two merged into one state on both. The two added are
   * the passwordless door and its code form.
   *
   * This file is a verbatim port of `desktop/src/signin.ts` —
   * `signin-copy-port.test.ts` compares the two whole — so every state the
   * desk's door can be in is declared here whether or not the phone can
   * reach it. `first-password` has always been one of those.
   *
   * ## `door` and `sent` are declared here and **`connect.tsx` does not
   * draw them yet**
   *
   * Said plainly rather than left for somebody to discover, because the
   * consequence is real and is not this file's to fix: on a Firetower whose
   * only ways in are `code` and `google`, this screen falls through to the
   * password form and there is no password to type. **A phone cannot sign
   * in to such a deployment at all.**
   *
   * Nothing is broken by *this* release — every installation that exists
   * still stands `password` or `password+code`, and the phone draws those
   * exactly as it did. What would break it is an operator setting
   * `FIRETOWER_AUTH_METHODS=code,google`, which is a deliberate act on one
   * deployment. The screen is the follow-up; the sequencer is here because
   * the two clients are one file and a fork of it would be worse than a
   * screen that is late.
   *
   * **Google is a third thing and is not coming to this client soon.** It
   * is a browser redirect and the phone has nowhere to receive one, which
   * is also true of the packaged desk app — `installed-only.test.tsx`
   * holds that half, and the work that changes it is a loopback redirect
   * through the system browser.
   */
  it("are the ten this screen knows about", () => {
    const flow = readFileSync(new URL("./signin.ts", import.meta.url), "utf8");
    const declared = [...flow.matchAll(/^\s+\|?\s*\{\s*\n?\s*at: "([a-z-]+)"/gm)].map((m) => m[1]);
    expect(new Set(declared)).toEqual(
      new Set([
        "password",
        "code",
        "no-address",
        "cannot-send",
        "first-address",
        "first-code",
        "first-password",
        "door",
        "sent",
        "in",
      ]),
    );
  });

  /**
   * **The phone asks for a code and never makes an account.**
   *
   * `docs/which-surface.md`: *"Mobile reads and starts work. It writes no
   * access of any kind."* So the line under the password form goes straight
   * to `askForAFirstCode`, which is the invitation path, rather than to
   * `setUpAnAccount`, which is the one that signs somebody up where the
   * deployment sells. That is what ships and this work does not change it.
   *
   * Both names, because the way to lose this now is to reach for the
   * sequencer's new entry point on the grounds that the desk uses it.
   */
  it("asks for a code without signing anybody up", () => {
    const door = readFileSync(new URL("../../app/connect.tsx", import.meta.url), "utf8");
    expect(door).not.toContain("signUp(");
    expect(door).not.toContain("setUpAnAccount");
    expect(door).not.toContain("AT_THE_SIGNUP");
    // The control: the way into the first sign-in is drawn, so this is a
    // fact about signing up rather than about the file being unread.
    expect(door).toContain("AT_THE_ADDRESS");
    expect(door).toContain("await askForAFirstCode(url, typed)");
  });
});

/**
 * What a paste turns into, which is the whole of this field's behaviour.
 *
 * The phone draws its boxes over a single `TextInput` and hands whatever
 * lands in it to this, so these are the cases of the bug as it was reported:
 * a code copied out of the message, with whatever came with it.
 */
describe("the digits in a paste", () => {
  it.each([
    ["the code itself", "12345678", "12345678"],
    ["grouped, as older messages wrote it", "1234 5678", "12345678"],
    ["with the line ending it sat on", "12345678\n", "12345678"],
    ["with the words in front of it", "Your sign-in code: 12345678", "12345678"],
    ["with everything around it", "  12345678  \r\n", "12345678"],
    ["longer than a code", "1234567890", "12345678"],
    ["shorter than a code", "1234", "1234"],
    ["nothing worth having", "https://ft.westlabs.test", ""],
  ])("takes %s", (_what, pasted, want) => {
    expect(digits(pasted)).toBe(want);
  });

  /* The control: a field that took the first eight *characters* rather than
     the first eight digits passes every case above where the digits come
     first, and fails here. */
  it("takes the digits and not the first eight characters", () => {
    expect(digits("code: 12345678")).toBe("12345678");
    expect(digits("12345678").length).toBe(DIGITS);
  });
});

/**
 * **Which door a deployment opens at, over the real `authModes`.**
 *
 * The hardest standing constraint on this release is *no regression for
 * self-hosters*, and this is where it is held. Everything else in this file
 * reads `app/connect.tsx` as text; this calls the function that screen asks
 * and drives it with the `authModes` `/bootstrap` actually answers.
 *
 * **It is asked for one good thing and not for the absence of bad ones.**
 * `AGENTS.md` has the rule and the scar it came from: *none of the bad ways
 * are standing* becomes true the moment somebody adds a seventh way. So
 * every case below names the door it expects, and the two groups are
 * exhaustive over the ways the server declares — `PROVES_AN_ADDRESS` in the
 * sequencer and `policy.rs` are the list.
 *
 * The lockout this release fixes is the second group's first row: on
 * `code,google` the phone opened at the password, drew a username field over
 * a Firetower that issues no passwords, and had no way past it.
 */
describe("the door a deployment opens at", () => {
  const boot = (...authModes: string[]): Bootstrap => ({ ...WITH_CODE, authModes });

  /**
   * Every way a self-hosted Firetower is configured today, and all of them
   * still open on the password form.
   *
   * `password` is the default and `password+code` is the one with a second
   * step; `code+password` is an *invitation* way rather than a door, so a
   * deployment standing it still asks everybody else for a password — which
   * is the row most likely to be got wrong, because the token contains the
   * word `code`.
   */
  it.each([
    ["the default, and most installations", ["password"]],
    ["a password and then a code", ["password+code"]],
    ["with invitations by email beside it", ["password", "code+password"]],
    ["the pair a self-hoster with mail stands", ["password+code", "code+password"]],
    ["behind an auth proxy", ["password", "proxy"]],
    ["nothing configured at all", []],
  ])("is the password form: %s", (_what, modes) => {
    expect(atTheDoor(boot(...modes))).toBe(false);
  });

  /**
   * And the two that hold no password, which is the hosted product and the
   * self-hoster who has chosen the same.
   *
   * **`||` and not `&&`.** A deployment standing `google` alone has no email
   * door and still must not draw a password form; one standing `code` alone
   * has no Google button and the same is true.
   */
  it.each([
    ["the hosted product, which is the lockout", ["code", "google"]],
    ["a code and nothing else", ["code"]],
    ["Google and nothing else", ["google"]],
    ["a code, with invitations beside it", ["code", "code+password"]],
  ])("is the one page: %s", (_what, modes) => {
    expect(atTheDoor(boot(...modes))).toBe(true);
  });

  /**
   * **`code` is not `code+password`, matched whole.**
   *
   * The bait for a client that read `includes("code")` as *this deployment
   * sends codes*: it would answer true here and draw a passwordless door on
   * every self-hosted installation that has a mail relay — which is the
   * regression this whole release is shaped around avoiding, arriving by
   * one substring.
   */
  it("does not read code+password as a passwordless door", () => {
    expect(atTheDoor(boot("password", "code+password"))).toBe(false);
    expect(signsInWithACode(boot("password", "code+password"))).toBe(false);
    // The control: the same function does say yes to the whole token.
    expect(signsInWithACode(boot("code"))).toBe(true);
  });

  /**
   * And the password door still works, end to end, on a deployment that has
   * one.
   *
   * The cheapest thing to break with a change that adds a branch in front
   * of it, and the one nobody would notice until a self-hoster did. Driven
   * through the real `knock` against a scripted server, like every other
   * sequencer case in this file.
   */
  it("still signs a self-hoster in with a username and a password", async () => {
    script = [{ status: 200, body: { token: "tok", user: { username: "dana" } } }];
    const door = await knock(URL_, PASSWORD_ONLY, "dana", "hunter2");
    expect(door).toEqual({ at: "in", token: "tok", user: "dana", mustChangePassword: false });
    // One request, to the endpoint that has always been enough.
    expect(asked.map((a) => a.path)).toEqual(["/api/v1/auth/login"]);
  });
});

/**
 * The cloud door's own wiring, asked the way the rest of this screen is.
 *
 * Two states and no third: the address and the code. `code+password`'s
 * *Choose your password* is the whole of what this way does not have.
 */
describe("the cloud door", () => {
  const source = readFileSync(new URL("../../app/connect.tsx", import.meta.url), "utf8").replace(
    /\r\n/g,
    "\n",
  );

  it("draws both of its states and no others", () => {
    expect(source).toContain("function CloudDoor({");
    expect(source).toContain('if (door.at === "sent") {');
    // The second state is what is left, so it is spelt as the branch that
    // reaches it — the same shape `FirstStep` uses for `first-password`.
    expect(source).toContain('door.at === "door" || door.at === "sent" ? (');
    // And it is `CloudDoor` that branch opens, not something else `past`
    // or `settingUp` would also have matched.
    expect(source).toContain(
      'door.at === "door" || door.at === "sent" ? (\n        <CloudDoor\n          door={door}',
    );
  });

  it("reaches every endpoint through the sequencer and none by hand", () => {
    expect(source).toContain("await askForACode(url, email)");
    expect(source).toContain("await anotherCode(url, door)");
    expect(source).toContain("await answerACode(url, door, typed)");
    expect(source).toContain("await startGoogle(url, APP_LANDING)");
    expect(source).toContain("await claimGoogle(url, landed.handle)");
    expect(source).not.toContain("/api/v1/auth/");
  });

  /**
   * The code it answers with is the one the field handed over.
   *
   * `SecondStep`'s rule, and it has to hold here separately: the eighth
   * digit sends the request itself and `code` is still the seven that were
   * there at the moment it does. A door that read the state would answer
   * seven digits every time and look exactly like a wrong code.
   */
  it("answers with the code the field handed it, not the one in state", () => {
    expect(source).toContain("const answerTheCode = async (typed: string = code) => {");
    expect(source).not.toContain("await answerACode(url, door, code)");
  });

  /**
   * **Google is drawn where the server offers it and this build can finish
   * it**, which is two conditions and only one of them is the server's.
   *
   * The second is about the shell: the native app registers `firetower://`
   * and receives the redirect; the same bundle under `expo start --web`
   * does not, and a button that opens a browser nothing comes back from is
   * worse than no button.
   */
  it("draws Google on both the server's answer and this build's", () => {
    expect(source).toContain(
      'const withGoogle = signsInWithGoogle(boot) && Platform.OS !== "web";',
    );
    expect(source).toContain("withGoogle={withGoogle}");
    // And the address field on the server's answer alone, because every
    // build can show a text field.
    expect(source).toContain("withACode={signsInWithACode(boot)}");
  });

  /**
   * The way to the address screen is on every cloud screen.
   *
   * **The self-hoster's floor.** Four places can be the first thing this
   * app draws — the cloud being asked, the cloud not answering, the door
   * and its code form — and none of them may be a dead end for somebody
   * whose Firetower is on a mesh with no route to the internet. Counted
   * rather than spot-checked, because a screen added later with no way out
   * is exactly how this regresses.
   */
  it("is never more than one press from the address field", () => {
    expect(source).toContain("function SelfHosted({");
    /* Three: the cloud being asked, the cloud refusing, and `Who` — which
       is both the door and its code form, since the link is drawn under
       whichever of the two `CloudDoor` has returned. */
    expect([...source.matchAll(/<SelfHosted\n?\s+onPress=/g)]).toHaveLength(3);
    expect(source).toContain("{onSelfHosted ? <SelfHosted onPress={onSelfHosted} /> : null}");
    expect(source).toContain('onSelfHosted={stage.cloud ? () => setStage({ at: "where" }) : undefined}');
    // And the screen it reaches is the one that was already there.
    expect(source).toContain("function Where({");
    expect(source).toContain('placeholder="ft-e1.tail9c2b.ts.net"');
  });
});

/**
 * Every flow that types an address reaches the field through the link.
 *
 * **Written because this was missed.** `connect.yaml` and `launch.yaml` were
 * updated when the app moved to opening on the cloud; `cursor-agent.yaml`
 * and `team.yaml` were not, and both start with their own `launchApp` and
 * their own `assertVisible: "Connect to a Firetower"` rather than leaning on
 * `connect.yaml`. Only `launch.yaml` runs in CI, so the two broken flows
 * would have stayed broken until somebody ran one by hand and read a
 * timeout.
 *
 * So it is a rule rather than three edits: a flow that reaches
 * `id: "address"` has to press `id: "self-hosted"` first, whichever flow it
 * is and whenever it is added. That is the thing that is actually true —
 * the address screen is one press in — and it is checked where it acts.
 *
 * Read as text, like everything else about the screen in this file. These
 * are YAML run by Maestro on a device; there is nothing here to import.
 */
describe("the end-to-end flows", () => {
  const E2E = new URL("../../e2e/", import.meta.url);
  const flows = readdirSync(E2E).filter((f) => f.endsWith(".yaml"));

  /* The control on everything below: a directory that stopped being read, or
     a rename, would make every case below vacuous. */
  it("reads them", () => {
    expect(flows).toContain("connect.yaml");
    expect(flows.length).toBeGreaterThan(5);
  });

  it.each(flows)("%s takes the link before it types an address", (flow) => {
    const source = readFileSync(new URL(flow, E2E), "utf8").replace(/\r\n/g, "\n");
    const address = source.indexOf('id: "address"');
    if (address === -1) return;

    const link = source.indexOf('id: "self-hosted"');
    expect(link, `${flow} types an address without reaching the screen it is on`).toBeGreaterThan(
      -1,
    );
    expect(link, `${flow} presses the link after typing the address`).toBeLessThan(address);
  });
});
