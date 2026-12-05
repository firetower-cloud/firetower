/**
 * The sign-in code step, asserted on what the screen draws.
 *
 * **The shape of the defect this is written against.** A test that fills the
 * form, watches `POST /auth/challenge` go out and passes — while the card is
 * still showing a password field — is the most common broken check in this
 * programme. So every case here ends at the markup, and every case names the
 * *other* thing the card could plausibly have drawn and requires it to be
 * absent. A fixture where both candidate behaviours produce the same screen
 * proves nothing, however many assertions it carries.
 *
 * **Two real halves meeting in the middle.** Each case drives the real
 * sequencer (`~/signin`) against a scripted control plane, takes the [`Door`]
 * it returns, and mounts the real card (`Connect`'s `Who`) at it. Nothing
 * here writes a door by hand: a door the test invented would let a sequencer
 * that answers the wrong state stay green.
 *
 * **What it cannot reach, said out loud.** This suite renders to a string —
 * no jsdom and no testing library, which is `ui/`'s standing arrangement —
 * so nothing here presses a button. The two things that leaves unproven are
 * covered the only other way available: `SecondStep` is hook-free, so its
 * controls are called directly through [`press`]; and the card's four
 * handlers are held to the sequencer by reading the source, at the bottom of
 * this file, the way `connect-stages.test.ts` holds the stages.
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { Who } from "./Connect";
import { SecondStep } from "./SignInCode";
import { again, answer, AT_THE_PASSWORD, knock, onward, type CodeDoor, type Door } from "~/signin";
import {
  ANOTHER_CODE,
  ANOTHER_CODE_SENT,
  BACK_TO_PASSWORD,
  CHALLENGE_UNKNOWN,
  CHECK_YOUR_EMAIL,
  CODE_PLACEHOLDER,
  CODE_EXPIRED,
  COULD_NOT_SEND,
  NEEDS_A_CODE,
  NO_ADDRESS_HERE,
  NO_ADDRESS_TO_SEND_TO,
  NOTHING_SENT,
  OUT_OF_GUESSES,
  TOO_MANY_CODES,
  WRONG_CODE,
} from "./signin-copy";
import type { Bootstrap } from "~/probe";

const URL_ = "https://ft.westlabs.test";
const SENT_TO = "d•••@westlabs.com";

/** What `/bootstrap` answers on the two deployments that matter here. */
const WITH_CODE: Bootstrap = {
  version: "0.60.0",
  eventsPath: "/events",
  organization: "West Labs",
  authModes: ["password+code"],
};
const PASSWORD_ONLY: Bootstrap = { ...WITH_CODE, authModes: ["password"] };

/* ── The control plane, scripted ──────────────────────────────────────── */

type Answer = { status: number; body: unknown };
let script: Answer[] = [];
let asked: { path: string; body: Record<string, unknown> }[] = [];

/** The bodies the real server sends, so the sequencer reads real shapes. */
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
    return {
      ok: next.status < 400,
      status: next.status,
      json: async () => next.body,
    } as Response;
  });
});

/**
 * The card, as the browser renders it, at a door the sequencer produced.
 *
 * The entities React writes for `\'` and `&` are put back, so a case can be
 * asserted against the sentence the server actually sent rather than against
 * an escaped copy of it — which is a second string to keep in step, and the
 * one a reword would leave behind.
 */
const draw = (door: Door) => readable(
  renderToStaticMarkup(
    <Who url={URL_} boot={WITH_CODE} from={door} onIn={() => {}} onLocked={() => {}} />,
  ),
);

const readable = (html: string) =>
  html.replace(/&#x27;/g, "'").replace(/&quot;/g, '"').replace(/&amp;/g, "&");

/** Whether the password form is on screen, which is the thing to be sure of. */
const PASSWORD_FIELD = 'type="password"';

/** A door at the code form, reached the way the card reaches it. */
async function atTheCodeForm(challenge = "ch_first"): Promise<CodeDoor> {
  script = [codeSent(challenge)];
  const door = await knock(URL_, WITH_CODE, "dan", "first-password");
  if (door.at !== "code") throw new Error(`expected the code form, got ${door.at}`);
  return door;
}

describe("a password on a deployment that sends a code", () => {
  it("draws the code form, for the address the server named", async () => {
    const door = await atTheCodeForm();

    // The password went to the endpoint that can finish the sequence, not to
    // the one that would answer "update Firetower on this device".
    expect(asked.map((a) => a.path)).toEqual(["/api/v1/auth/challenge"]);

    const html = draw(door);
    expect(html).toContain(CHECK_YOUR_EMAIL);
    // Which inbox, and for how long. Somebody with two addresses cannot act
    // on "a code was sent".
    expect(html).toContain(SENT_TO);
    expect(html).toContain("It expires in 10 minutes.");
    expect(html).toContain(CODE_PLACEHOLDER);
    // Where it came from, which is the panel this card already drew.
    expect(html).toContain("West Labs");

    // **The half that fails if the screen did not move.** A card that fired
    // the request and kept drawing the password is the defect this file
    // exists for, and it would pass every assertion above.
    expect(html).not.toContain(PASSWORD_FIELD);
    expect(html).not.toContain("Who are you here?");
  });

  it("asks for the password first, not the code", () => {
    // The same deployment, before anybody has typed. A card that drew a code
    // field here would be asking for a code nobody has been sent.
    const html = draw(AT_THE_PASSWORD);
    expect(html).toContain(PASSWORD_FIELD);
    expect(html).toContain("Who are you here?");
    expect(html).not.toContain(CODE_PLACEHOLDER);
    expect(html).not.toContain(CHECK_YOUR_EMAIL);
  });

  it("walks the second step rather than repeating the server's advice to upgrade", async () => {
    // A deployment that started asking for a code while this door was open.
    // `/bootstrap` said password, `POST /auth/login` says otherwise.
    script = [refused(401, NEEDS_A_CODE), codeSent("ch_late")];
    const door = await knock(URL_, PASSWORD_ONLY, "dan", "first-password");

    expect(asked.map((a) => a.path)).toEqual([
      "/api/v1/auth/login",
      "/api/v1/auth/challenge",
    ]);
    const html = draw(door);
    expect(html).toContain(CODE_PLACEHOLDER);
    // The sentence the owner was shown, which is the whole reason for this
    // ticket. It must not reach anybody from this client.
    expect(html).not.toContain(NEEDS_A_CODE);
    expect(html).not.toContain("Update Firetower");
  });
});

describe("a deployment that signs in with a password only", () => {
  it("makes one request, to the endpoint it always made it to", async () => {
    script = [signedIn];
    const door = await knock(URL_, PASSWORD_ONLY, "dan", "first-password");

    // The assertion that fails if a second step were added for everybody:
    // the list, not a contains.
    expect(asked.map((a) => a.path)).toEqual(["/api/v1/auth/login"]);
    expect(door).toEqual({
      at: "in",
      token: "tok_live",
      user: "dan",
      mustChangePassword: false,
    });
  });

  it("draws no part of the code step", () => {
    const html = readable(
      renderToStaticMarkup(
        <Who url={URL_} boot={PASSWORD_ONLY} onIn={() => {}} onLocked={() => {}} />,
      ),
    );
    expect(html).toContain(PASSWORD_FIELD);
    expect(html).toContain("Forgotten it? Ask an administrator to reset it.");
    for (const word of [CODE_PLACEHOLDER, CHECK_YOUR_EMAIL, ANOTHER_CODE, BACK_TO_PASSWORD]) {
      expect(html, `${word} reached a password-only deployment`).not.toContain(word);
    }
  });

  it("says what the server said when the password is wrong", async () => {
    script = [refused(401, "that username and password don't match")];
    const door = await knock(URL_, PASSWORD_ONLY, "dan", "nope");
    const html = readable(
      renderToStaticMarkup(
        <Who url={URL_} boot={PASSWORD_ONLY} from={door} onIn={() => {}} onLocked={() => {}} />,
      ),
    );
    expect(html).toContain("that username and password don't match");
    expect(html).toContain(PASSWORD_FIELD);
  });
});

describe("a wrong code", () => {
  it("keeps the form and says how many tries are left", async () => {
    const first = await atTheCodeForm();
    script = [refused(401, WRONG_CODE)];
    const door = await answer(URL_, first, "11111111");

    const html = draw(door);
    expect(html).toContain(WRONG_CODE);
    // **Before they run out, not after.** Four is what is left of five.
    expect(html).toContain("4 tries left");
    // And a space between the two, which a margin does not give a screen
    // reader: `…that was sent.4 tries left` is one word read aloud.
    expect(html).toContain("sent. <span");
    expect(html).not.toContain("sent.<span");
    // Still the code form: the challenge is alive and the remedy is to type
    // the right eight digits, not to start again.
    expect(html).toContain(CODE_PLACEHOLDER);
    expect(html).toContain(SENT_TO);

    // The two things a card that gave up would have drawn.
    expect(html).not.toContain(PASSWORD_FIELD);
    expect(html).not.toContain(OUT_OF_GUESSES);
  });

  it("counts down rather than reporting the same number twice", async () => {
    let door: Door = await atTheCodeForm();
    const seen: string[] = [];
    for (const left of ["4 tries left", "3 tries left", "2 tries left", "1 try left"]) {
      script = [refused(401, WRONG_CODE)];
      door = await answer(URL_, door as CodeDoor, "11111111");
      const html = draw(door);
      expect(html, `after a wrong code the screen should say ${left}`).toContain(left);
      seen.push(left);
    }
    // The singular is a real case, not a `1 try(s)`.
    expect(seen.at(-1)).toBe("1 try left");
    expect(draw(door)).not.toContain("1 tries left");
  });
});

describe("the three refusals that end the attempt", () => {
  const ending = [
    ["out of guesses", OUT_OF_GUESSES],
    ["an expired code", CODE_EXPIRED],
    ["a challenge this server has forgotten", CHALLENGE_UNKNOWN],
  ] as const;

  for (const [what, said] of ending) {
    it(`sends the door back to the password after ${what}`, async () => {
      const first = await atTheCodeForm();
      script = [refused(401, said)];
      const door = await answer(URL_, first, "11111111");

      const html = draw(door);
      // Back at a form that works, carrying the reason it moved.
      expect(html).toContain(PASSWORD_FIELD);
      expect(html).toContain("Who are you here?");
      expect(html).toContain(said);

      // **Stranded is the other outcome**: a card left on a code form whose
      // challenge the server has thrown away, where every further guess is
      // refused the same way.
      expect(html).not.toContain(CODE_PLACEHOLDER);
      expect(html).not.toContain(CHECK_YOUR_EMAIL);
    });
  }
});

describe("asking for another code", () => {
  it("replaces the challenge, says the last one is dead, and keeps the guesses spent", async () => {
    const first = await atTheCodeForm("ch_first");
    script = [refused(401, WRONG_CODE)];
    const wrong = (await answer(URL_, first, "11111111")) as CodeDoor;

    script = [codeSent("ch_second")];
    const door = await again(URL_, wrong, "dan", "first-password");

    expect(door.at).toBe("code");
    expect((door as CodeDoor).challenge).toBe("ch_second");

    const html = draw(door);
    expect(html).toContain(ANOTHER_CODE_SENT);
    expect(html).toContain(CODE_PLACEHOLDER);
    // **The carry-over.** `challenge::open` keeps wrong guesses across codes
    // on purpose, so a card that started the count again here would offer
    // five guesses the server will not honour.
    expect(html).toContain("4 tries left");
    expect(html).not.toContain("5 tries left");
    expect(html).not.toContain(PASSWORD_FIELD);
  });

  it("keeps the code already sent when the server refuses to send another", async () => {
    const first = await atTheCodeForm("ch_first");
    script = [refused(401, TOO_MANY_CODES)];
    const door = await again(URL_, first, "dan", "first-password");

    const html = draw(door);
    expect(html).toContain(TOO_MANY_CODES);
    // The form stays, because the code in their inbox still works:
    // `open_for` puts the account's entry back untouched when it refuses.
    expect(html).toContain(CODE_PLACEHOLDER);
    expect(html).toContain(SENT_TO);
    expect(html).not.toContain(PASSWORD_FIELD);
    expect(html).not.toContain(ANOTHER_CODE_SENT);

    // **The fixture where the two candidates disagree.** A card that dropped
    // the challenge would still draw a code form; the difference only shows
    // in what it sends next.
    script = [signedIn];
    await answer(URL_, door as CodeDoor, "12345678");
    expect(asked.at(-1)?.body.challenge).toBe("ch_first");
  });
});

describe("an account with no address", () => {
  it("says so, and the password alone is what signs them in", async () => {
    script = [refused(400, NO_ADDRESS_TO_SEND_TO)];
    const door = await knock(URL_, WITH_CODE, "admin", "first-password");
    expect(door.at).toBe("no-address");

    const html = draw(door);
    expect(html).toContain(NO_ADDRESS_HERE);
    expect(html).toContain(NO_ADDRESS_TO_SEND_TO);
    // There is a way on, because the sentence promises one.
    expect(html).toContain("Sign in");
    // Neither of the two screens that would strand them: a code form for a
    // code that cannot be sent, or the password form they just filled in.
    expect(html).not.toContain(CODE_PLACEHOLDER);
    expect(html).not.toContain(PASSWORD_FIELD);

    // And the promise is kept rather than only printed.
    script = [signedIn];
    const inNow = await onward(URL_, "admin", "first-password");
    expect(asked.at(-1)?.path).toBe("/api/v1/auth/login");
    expect(inNow).toMatchObject({ at: "in", token: "tok_live" });
  });
});

describe("a relay that is not working", () => {
  it("says so and offers the send again, with no way round it", async () => {
    script = [{ status: 500, body: { code: "Internal", message: COULD_NOT_SEND } }];
    const door = await knock(URL_, WITH_CODE, "dan", "first-password");
    expect(door.at).toBe("cannot-send");

    const html = draw(door);
    expect(html).toContain(NOTHING_SENT);
    expect(html).toContain(COULD_NOT_SEND);
    expect(html).toContain("Try again");
    expect(html).toContain(BACK_TO_PASSWORD);

    // **No code form**, which is what a card that treated every answer from
    // `/auth/challenge` as a challenge would draw — with an empty address and
    // a field for a code nobody has.
    expect(html).not.toContain(CODE_PLACEHOLDER);
    // And no password-only way through: `POST /auth/login` refuses a bare
    // password on this deployment, so offering one would be a dead end
    // wearing a button.
    expect(html).not.toContain(PASSWORD_FIELD);
  });
});

/* ── The controls, called ─────────────────────────────────────────────── */

/**
 * Press a button by what it says.
 *
 * `SecondStep` takes no hooks, so it can be called and its tree walked. This
 * is as close to a thumb as this suite gets, and it answers the one question
 * the markup cannot: whether each control is attached to the handler it was
 * handed, or to nothing.
 */
function press(tree: ReactNode, label: string): boolean {
  let pressed = false;
  const walk = (node: ReactNode): void => {
    if (Array.isArray(node)) return node.forEach(walk);
    if (!isValidElement(node)) return;
    const el = node as ReactElement<{ children?: ReactNode; onClick?: () => void }>;
    if (el.type === "button" && text(el.props.children).includes(label) && el.props.onClick) {
      el.props.onClick();
      pressed = true;
      return;
    }
    walk(el.props.children);
  };
  walk(tree);
  return pressed;
}

const text = (node: ReactNode): string => {
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(text).join("");
  if (isValidElement(node)) {
    return text((node as ReactElement<{ children?: ReactNode }>).props.children);
  }
  return "";
};

describe("the controls on the code form", () => {
  const spies = () => ({
    onAnswer: vi.fn(),
    onAgain: vi.fn(),
    onOnward: vi.fn(),
    onPassword: vi.fn(),
    onCode: vi.fn(),
  });

  it("are each wired to the thing they say they do", async () => {
    const door = await atTheCodeForm();
    const on = spies();
    const tree = SecondStep({ door, code: "12345678", busy: false, sending: false, ...on });

    expect(press(tree, "Sign in")).toBe(true);
    expect(on.onAnswer).toHaveBeenCalledTimes(1);
    expect(press(tree, ANOTHER_CODE)).toBe(true);
    expect(on.onAgain).toHaveBeenCalledTimes(1);
    expect(press(tree, BACK_TO_PASSWORD)).toBe(true);
    expect(on.onPassword).toHaveBeenCalledTimes(1);
    // Nothing on this form signs anybody in on the password alone.
    expect(on.onOnward).not.toHaveBeenCalled();
  });

  it("offer the password-only way in only where the account has no address", () => {
    const on = spies();
    const tree = SecondStep({
      door: { at: "no-address", said: NO_ADDRESS_TO_SEND_TO },
      code: "",
      busy: false,
      sending: false,
      ...on,
    });
    expect(press(tree, "Sign in")).toBe(true);
    expect(on.onOnward).toHaveBeenCalledTimes(1);
    expect(on.onAnswer).not.toHaveBeenCalled();
  });

  /* The control on `press` itself: a walker that found nothing would make
     every assertion above vacuous. */
  it("is a walker that can fail to find one", async () => {
    const door = await atTheCodeForm();
    const on = spies();
    const tree = SecondStep({ door, code: "", busy: false, sending: false, ...on });
    expect(press(tree, "Use a different address")).toBe(false);
  });
});

/* ── The card's own wiring, read ──────────────────────────────────────── */

/**
 * The one link this suite cannot press.
 *
 * Every case above puts a door the sequencer returned into the card and
 * reads what comes out. What it cannot do, with no DOM to click in, is prove
 * that the card hands the sequencer's answer *back* to itself. So that is
 * held as an invariant on the source, the way `connect-stages.test.ts` holds
 * the stages: one function moves the door after a request, every handler
 * ends in it, and nothing else writes the state.
 */
describe("the card's handlers", () => {
  /* Line endings normalised, for `signin-copy-port.test.ts`'s reason: Git on
     Windows checks out with CRLF, and an assertion that spans a line stops
     matching there while staying green everywhere else. None of the ones
     below span a line today. The normalising is so that the next one can. */
  const source = readFileSync(new URL("./Connect.tsx", import.meta.url), "utf8").replace(
    /\r\n/g,
    "\n",
  );

  it("all end at the one function that moves the door", () => {
    expect(source).toContain("const apply = (next: Door) => {");
    expect(source).toContain("setDoor(next);");
    // go, send, resend, anyway. A fifth that forgot to `apply` would show up
    // here as a count that no longer matches.
    expect([...source.matchAll(/\n    apply\(next\);/g)]).toHaveLength(4);
  });

  it("moves the door nowhere else", () => {
    // `apply`, and the way back to the password. Any third writer is a second
    // idea about what the card is showing.
    expect([...source.matchAll(/setDoor\(/g)]).toHaveLength(2);
    expect(source).toContain("setDoor(AT_THE_PASSWORD);");
  });

  it("asks each endpoint through the sequencer, with the door it is holding", () => {
    expect(source).toContain("await knock(url, boot, username.trim(), password)");
    expect(source).toContain("await answer(url, door, code)");
    expect(source).toContain("await again(url, door, username.trim(), password)");
    expect(source).toContain("await onward(url, username.trim(), password)");
    // And nothing reaches past it to the endpoints by hand.
    expect(source).not.toContain("/api/v1/auth/");
  });
});
