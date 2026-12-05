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
 */
import { readFileSync } from "node:fs";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { again, answer, AT_THE_PASSWORD, knock, onward, type CodeDoor, type Door } from "./signin";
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
    expect(source).toContain("{past ? (\n        <SecondStep\n          door={door}");
    expect(source).toContain("const past = pastThePassword(door);");
  });

  it("reaches every endpoint through the sequencer and none by hand", () => {
    expect(source).toContain("await knock(url, boot, username.trim(), password)");
    expect(source).toContain("await answer(url, door, code)");
    expect(source).toContain("await again(url, door, username.trim(), password)");
    expect(source).toContain("await onward(url, username.trim(), password)");
    expect(source).not.toContain("/api/v1/auth/");
  });

  it("moves the door in one place, and back to the password in one other", () => {
    expect(source).toContain("const apply = (next: Door) => {");
    expect([...source.matchAll(/\n    apply\(next\);/g)]).toHaveLength(4);
    expect([...source.matchAll(/setDoor\(/g)]).toHaveLength(2);
    expect(source).toContain("setDoor(AT_THE_PASSWORD);");
  });

  it("opens at the password, on every deployment", () => {
    expect(source).toContain("useState<Door>(AT_THE_PASSWORD)");
    expect(AT_THE_PASSWORD).toEqual({ at: "password" });
    // And the code field is inside `SecondStep`, so it cannot be drawn
    // before a code has been sent.
    const second = source.slice(source.indexOf("function SecondStep({"));
    expect(second).toContain('testID="code"');
    expect(source.slice(0, source.indexOf("function SecondStep({"))).not.toContain(
      'testID="code"',
    );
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
    expect(asRead).toContain("{past ? (\n        <SecondStep\n          door={door}");
    // The control: it is the normalising doing the work, not the assertion
    // being insensitive. Read as Windows hands it over, this does not match.
    expect(crlf).not.toContain("{past ? (\n        <SecondStep\n          door={door}");
  });

  it("counts the same handlers and the same door writes", () => {
    expect([...asRead.matchAll(/\n    apply\(next\);/g)]).toHaveLength(4);
    expect([...asRead.matchAll(/setDoor\(/g)]).toHaveLength(2);
  });
});

/* The door states the screen must handle are the ones the type declares, so
   a sixth added later without a branch is caught rather than drawn blank. */
describe("the door's states", () => {
  it("are the five this screen knows about", () => {
    const flow = readFileSync(new URL("./signin.ts", import.meta.url), "utf8");
    const declared = [...flow.matchAll(/^\s+\|?\s*\{\s*\n?\s*at: "([a-z-]+)"/gm)].map((m) => m[1]);
    expect(new Set(declared)).toEqual(
      new Set(["password", "code", "no-address", "cannot-send", "in"]),
    );
  });
});
