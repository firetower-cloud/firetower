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
 *
 * ## The field, which is the rest of this file
 *
 * `CodeBoxes` is hook-free for the same reason, and that is what lets a case
 * paste into it and read what came out. Two shapes of check, because the
 * field can go wrong in two unrelated ways:
 *
 * - **What it reports.** A paste produces a value, and the handler is called
 *   with it. Asserted by calling the handler.
 * - **What it draws.** Eight digits spread one to a box is a different
 *   screen from eight digits in the first box, and both report the same
 *   value. Asserted on the markup, box by box, which is the half that fails
 *   if the field is one input wearing a border.
 *
 * And the end-to-end one is the bug as it was reported: the line the server's
 * own message puts the code on, read out of `mail/copy.rs`, pasted, and a
 * session at the other end.
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { Who } from "./Connect";
import { CodeBoxes, SecondStep } from "./SignInCode";
import {
  again,
  answer,
  AT_THE_PASSWORD,
  DIGITS,
  knock,
  onward,
  type CodeDoor,
  type Door,
} from "~/signin";
import {
  ANOTHER_CODE,
  ANOTHER_CODE_SENT,
  BACK_TO_PASSWORD,
  CHALLENGE_UNKNOWN,
  CHECK_YOUR_EMAIL,
  CODE_EXPIRED,
  CODE_FIELD,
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

/**
 * Whether the code form is on screen.
 *
 * The group the eight boxes sit in, by the name QA checks it under. It used
 * to be the placeholder — *8-digit code* — and there is no placeholder any
 * more: the number of boxes is what says how long a code is.
 */
const CODE_FORM = 'data-testid="code"';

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
    expect(html).toContain(CODE_FORM);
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
    expect(html).not.toContain(CODE_FORM);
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
    expect(html).toContain(CODE_FORM);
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
    for (const word of [CODE_FORM, CHECK_YOUR_EMAIL, ANOTHER_CODE, BACK_TO_PASSWORD]) {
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
    expect(html).toContain(CODE_FORM);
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
      expect(html).not.toContain(CODE_FORM);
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
    expect(html).toContain(CODE_FORM);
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
    expect(html).toContain(CODE_FORM);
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
    expect(html).not.toContain(CODE_FORM);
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
    expect(html).not.toContain(CODE_FORM);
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
    // go, send, resend, anyway, and the first sign-in's three: ask for a
    // code, answer it, choose a password. A ninth that forgot to `apply`
    // would show up here as a count that no longer matches.
    //
    // **It was seven and the one page added two**, which is the whole of
    // the change: asking for a sign-in code and answering it. Google's two
    // are not in the count and that is not an omission — `goToGoogle`
    // leaves the page rather than moving the door, and the one that
    // finishes it is inside an effect and indented further, which is what
    // the leading newline and four spaces are matching.
    expect([...source.matchAll(/\n    apply\(next\);/g)]).toHaveLength(9);
  });

  it("moves the door nowhere else", () => {
    // `apply`, and the two moves that are not answers to anything: into
    // setting an account up, and back out of it to the password. Any fourth
    // writer is a second idea about what the card is showing.
    //
    // **It was three**, and the third was a second way into the same three
    // screens for somebody with no account. There is one line under the
    // password form now and one door behind it; which request the first
    // press makes is `setUpAnAccount`'s and is not a state of this card.
    //
    // **Both of the others are named**, so a count that still says three
    // cannot be three of something else. The rule they are an exception to
    // is that a door the *server* moved goes through `apply`; these two
    // move it without asking anybody.
    //
    // **It is five now, and the two that were added are the same kind of
    // exception as the two that were there.** The passwordless door has a
    // way back out of its code form, which is `AT_THE_DOOR`; and a Google
    // round trip that did not finish lands with a reason in the URL and
    // nothing to ask anybody, so the effect that reads it sets the door
    // directly. Both move it without a request having been answered, which
    // is what this count is about.
    expect([...source.matchAll(/setDoor\(/g)]).toHaveLength(5);
    expect(source).toContain("setDoor(AT_THE_PASSWORD);");
    expect(source).toContain("setDoor(AT_THE_ADDRESS);");
    expect(source).toContain("setDoor(AT_THE_DOOR);");
    /* **The door a Google round trip lands on is built in the sequencer**,
       not here, which is why this is `setDoor(landed.door)` and not a
       literal. `connect-stages.test.ts` scrapes this file for `{ at: "…" }`
       to find the card's own stages, so a `Door` written here would read as
       a stage with no case to draw it. */
    expect(source).toContain("setDoor(landed.door);");
    expect(source).not.toContain("AT_THE_SIGNUP");
  });

  it("asks each endpoint through the sequencer, with the door it is holding", () => {
    expect(source).toContain("await knock(url, boot, username.trim(), password)");
    expect(source).toContain("await answer(url, door, typed)");
    expect(source).toContain("await again(url, door, username.trim(), password)");
    expect(source).toContain("await onward(url, username.trim(), password)");
    // And nothing reaches past it to the endpoints by hand.
    expect(source).not.toContain("/api/v1/auth/");
  });

  /**
   * **The one link between a field that sends itself and the request.**
   *
   * The code answered is the one the field handed over, not the one in
   * state: `setCode` has been called and `code` is still the seven that were
   * there when the eighth digit lands. A card that read the state here would
   * answer seven digits, every time, and look exactly like a wrong code.
   */
  it("answers with the code the field handed it, not the one in state", () => {
    expect(source).toContain("const send = async (typed: string = code) => {");
    expect(source).not.toContain("await answer(url, door, code)");

    // And the field is handed that handler, which is the half this suite
    // cannot press: `onFull` firing is asserted above, on the real field.
    const step = readFileSync(new URL("./SignInCode.tsx", import.meta.url), "utf8").replace(
      /\r\n/g,
      "\n",
    );
    expect(step).toContain("onFull={onAnswer}");
    expect(source).toContain("onAnswer={send}");
  });
});

/* ── The field ────────────────────────────────────────────────────────── */

/**
 * The boxes, as elements, so a case can call one's handlers.
 *
 * `CodeBoxes` is hook-free on purpose — see the note at the top of
 * `SignInCode.tsx` — so it can be called and what it returns walked. This is
 * the only way to paste into it with no DOM in the room.
 */
type Box = ReactElement<{
  value: string;
  autoFocus: boolean;
  tabIndex: number;
  disabled: boolean;
  "aria-label": string;
  onChange: (e: React.ChangeEvent<HTMLInputElement>) => void;
  onPaste: (e: React.ClipboardEvent<HTMLInputElement>) => void;
  onKeyDown: (e: React.KeyboardEvent<HTMLInputElement>) => void;
}>;

function boxesIn(tree: ReactNode): Box[] {
  const found: Box[] = [];
  const walk = (node: ReactNode): void => {
    if (Array.isArray(node)) return node.forEach(walk);
    if (!isValidElement(node)) return;
    const el = node as ReactElement<{ children?: ReactNode }>;
    if (el.type === "input") found.push(node as Box);
    else walk(el.props.children);
  };
  walk(tree);
  return found;
}

/**
 * The three events the field's handlers read, and nothing else in them.
 *
 * `currentTarget` is where [`step`] looks for the boxes to move the cursor
 * to. There is no document here, so it finds none and moves nothing — which
 * is what this suite cannot assert and says so rather than pretending.
 */
const bare = { currentTarget: {}, preventDefault: () => {} };
const typedIn = (value: string) =>
  ({ ...bare, target: { value } }) as unknown as React.ChangeEvent<HTMLInputElement>;
const pastedIn = (text: string) =>
  ({
    ...bare,
    clipboardData: { getData: () => text },
  }) as unknown as React.ClipboardEvent<HTMLInputElement>;
const pressedIn = (key: string) =>
  ({ ...bare, key }) as unknown as React.KeyboardEvent<HTMLInputElement>;

/** The field at a value, as the browser draws it. */
const field = (code: string, busy = false) =>
  renderToStaticMarkup(
    <CodeBoxes code={code} onCode={() => {}} onFull={() => {}} busy={busy} />,
  );

/** What each box is holding, in order, read off the markup. */
const held = (html: string) => [...html.matchAll(/<input[^>]*?value="([^"]*)"/g)].map((m) => m[1]);

/** The field, with somewhere to put what it reports. */
function aField(code: string) {
  const wrote: string[] = [];
  const sent: string[] = [];
  const tree = CodeBoxes({
    code,
    onCode: (v) => wrote.push(v),
    onFull: (v) => sent.push(v),
    busy: false,
  });
  return { boxes: boxesIn(tree), wrote, sent };
}

describe("eight boxes, one value", () => {
  it("draws one box per digit, each holding one of them", () => {
    const html = field("12345678");
    expect(held(html)).toEqual(["1", "2", "3", "4", "5", "6", "7", "8"]);

    // **The screen a single field would have drawn**, which reports the same
    // value and is not the thing that was asked for.
    expect(html).not.toContain('value="12345678"');
  });

  it("leaves the boxes nobody has reached empty", () => {
    expect(held(field("123"))).toEqual(["1", "2", "3", "", "", "", "", ""]);
    expect(held(field(""))).toEqual(Array(DIGITS).fill(""));
  });

  /**
   * One group with a name, and eight parts that say which part they are.
   *
   * The shape `RailPanel`'s `.seg2` already uses. Eight controls all called
   * *edit* is what this is instead of.
   */
  it("is one labelled group rather than eight unlabelled boxes", () => {
    const html = field("");
    expect(html).toContain('role="group"');
    expect(html).toContain(`aria-label="${CODE_FIELD}"`);
    expect([...html.matchAll(/aria-label="Digit \d of 8"/g)]).toHaveLength(DIGITS);
    expect(html).toContain('aria-label="Digit 1 of 8"');
    expect(html).toContain('aria-label="Digit 8 of 8"');
  });

  /**
   * A number pad, and the code out of the message — on **every** box.
   *
   * Two browser behaviours exist and both have to work, because the browser
   * rendering of this bundle is the primary surface and a code somebody has
   * to retype is what the alternative costs: WebKit recognises a *run* of
   * `one-time-code` fields and fills them a character each, and a browser
   * that fills one field with the whole code hands it to `onChange`, which
   * spreads it. The hint on a single box switches the first of those off.
   */
  it("asks the system for digits, and for the code out of the message", () => {
    const html = field("");
    expect([...html.matchAll(/inputMode="numeric"/g)]).toHaveLength(DIGITS);
    expect([...html.matchAll(/autoComplete="one-time-code"/g)]).toHaveLength(DIGITS);
    expect(html).not.toContain('autoComplete="off"');
  });

  /**
   * **One tab stop, not eight.**
   *
   * Eight inputs is eight tab stops by default, and tabbing eight times
   * through one value is the cost of drawing it as eight boxes. The other
   * seven come out of the tab order and are reached by typing, by the arrows
   * and by the pointer. The one that is in it is the box the cursor opens
   * in, so tabbing in and typing lands in the right place.
   */
  it("is one tab stop, at the box the cursor is in", () => {
    expect(aField("").boxes.map((b) => b.props.tabIndex)).toEqual([
      0, -1, -1, -1, -1, -1, -1, -1,
    ]);
    expect(aField("123").boxes.map((b) => b.props.tabIndex)).toEqual([
      -1, -1, -1, 0, -1, -1, -1, -1,
    ]);
    // And the tab stop is the box that takes focus, not a second idea of
    // where the cursor is.
    const part = aField("123").boxes;
    expect(part.findIndex((b) => b.props.tabIndex === 0)).toBe(
      part.findIndex((b) => b.props.autoFocus),
    );
  });

  it("opens with the cursor in the first empty box, and in one box only", () => {
    expect(aField("").boxes.map((b) => b.props.autoFocus)).toEqual([
      true, false, false, false, false, false, false, false,
    ]);
    // And where some of it is already there, after the part that is.
    expect(aField("123").boxes.findIndex((b) => b.props.autoFocus)).toBe(3);

    // On the markup too, because `autofocus` on eight boxes is the browser
    // picking one and the caret landing somewhere nobody chose.
    expect([...field("").matchAll(/autofocus=""/g)]).toHaveLength(1);
    expect(field("").indexOf("autofocus")).toBeLessThan(field("").indexOf('data-at="1"'));
  });

  it("stops taking digits while the last answer is still in flight", () => {
    expect(aField("1234").boxes.every((b) => b.props.disabled)).toBe(false);
    expect(field("1234", true).match(/disabled=""/g)).toHaveLength(DIGITS);
  });
});

describe("pasting the code", () => {
  /**
   * **The case this ticket was opened for.**
   *
   * Two halves, and the second is the one that fails if the eight characters
   * land in one box: the value the field reports is the same either way, and
   * only the markup tells them apart.
   */
  it("spreads a pasted code one digit to a box", () => {
    const { boxes, wrote } = aField("");
    boxes[0].props.onPaste(pastedIn("12345678"));

    expect(wrote).toEqual(["12345678"]);
    expect(held(field(wrote[0]))).toEqual(["1", "2", "3", "4", "5", "6", "7", "8"]);
    expect(field(wrote[0])).not.toContain('value="12345678"');
  });

  /** What a pointer actually picks up out of a message. */
  it.each([
    ["grouped, as older messages wrote it", "1234 5678"],
    ["with the line ending it sat on", "12345678\n"],
    ["with the words in front of it", "Your sign-in code for West Labs: 12345678"],
    ["with everything around it", "  12345678  \r\n"],
  ])("takes the digits out of a paste %s", (_what, text) => {
    const { boxes, wrote } = aField("");
    boxes[0].props.onPaste(pastedIn(text));
    expect(wrote).toEqual(["12345678"]);
  });

  /** A paste is the code, so it fills from the first box wherever it lands. */
  it("fills from the first box, not from the one it was dropped into", () => {
    const { boxes, wrote } = aField("");
    boxes[5].props.onPaste(pastedIn("12345678"));
    expect(wrote).toEqual(["12345678"]);
  });

  it("takes what fits and no more", () => {
    const { boxes, wrote } = aField("");
    boxes[0].props.onPaste(pastedIn("1234567890"));
    expect(wrote).toEqual(["12345678"]);
  });

  /** Nothing in the clipboard worth having leaves the field as it was. */
  it("ignores a paste with no digits in it", () => {
    const { boxes, wrote } = aField("12");
    boxes[0].props.onPaste(pastedIn("https://ft.westlabs.test"));
    expect(wrote).toEqual([]);
  });

  /** A key that is not a digit writes nothing and takes nothing away. */
  it("leaves a box alone when something that is not a digit is typed over it", () => {
    const { boxes, wrote } = aField("12345678");
    boxes[3].props.onChange(typedIn("x"));
    expect(wrote).toEqual([]);
  });

  /** And a box genuinely emptied — cut, say — is emptied. */
  it("empties a box whose contents were taken out of it", () => {
    const { boxes, wrote } = aField("12345678");
    boxes[3].props.onChange(typedIn(""));
    expect(wrote).toEqual(["123 5678"]);
  });

  /**
   * Autofill, and a browser that routes a paste through `change`.
   *
   * Safari's `one-time-code` fill puts the whole code into the box it was
   * offered on. A field that kept the first digit and dropped seven would
   * look exactly like a field nobody had autofilled.
   */
  it("spreads a whole code typed into one box", () => {
    const { boxes, wrote } = aField("");
    boxes[0].props.onChange(typedIn("12345678"));
    expect(wrote).toEqual(["12345678"]);
  });
});

describe("a code that is complete", () => {
  /**
   * **Fails if the request fires early, and fails if it never fires.**
   *
   * Seven digits is not an answer and must send nothing; the eighth is the
   * whole of it and must send once.
   */
  it("sends itself on the eighth digit and on no other", () => {
    let code = "";
    const sent: string[] = [];
    const type = (digit: string, at: number) => {
      const tree = CodeBoxes({
        code,
        onCode: (v) => (code = v),
        onFull: (v) => sent.push(v),
        busy: false,
      });
      boxesIn(tree)[at].props.onChange(typedIn(digit));
    };

    for (let at = 0; at < DIGITS - 1; at++) type(String(at + 1), at);
    expect(code).toBe("1234567");
    expect(sent, "seven digits is not a code and must not have been sent").toEqual([]);

    type("8", DIGITS - 1);
    expect(sent).toEqual(["12345678"]);
  });

  it("sends itself on a paste that completes it", () => {
    const { boxes, sent } = aField("");
    boxes[0].props.onPaste(pastedIn("1234 5678"));
    expect(sent).toEqual(["12345678"]);
  });

  /** A paste that fills seven of the eight is still seven. */
  it("sends nothing on a paste that does not complete it", () => {
    const { boxes, sent, wrote } = aField("");
    boxes[0].props.onPaste(pastedIn("1234567"));
    expect(wrote).toEqual(["1234567"]);
    expect(sent).toEqual([]);
  });

  /**
   * A hole is not a complete code, however many boxes have something in
   * them. Clear the fourth of eight and seven digits are on screen.
   */
  it("is not complete with a box emptied in the middle of it", () => {
    const { boxes, wrote, sent } = aField("12345678");
    boxes[3].props.onKeyDown(pressedIn("Backspace"));
    expect(wrote).toEqual(["123 5678"]);
    expect(sent).toEqual([]);
    expect(held(field(wrote[0]))).toEqual(["1", "2", "3", "", "5", "6", "7", "8"]);
  });
});

describe("the keys people expect", () => {
  it("empties the box the cursor is in", () => {
    const { boxes, wrote } = aField("12345678");
    boxes[7].props.onKeyDown(pressedIn("Backspace"));
    expect(wrote).toEqual(["1234567"]);
  });

  /** The only way back out of a field filled by typing forwards. */
  it("steps back out of an empty box and clears the one before it", () => {
    const { boxes, wrote } = aField("1234");
    boxes[4].props.onKeyDown(pressedIn("Backspace"));
    expect(wrote).toEqual(["123"]);
  });

  /**
   * Eight boxes that are one value have no other way to be emptied at once:
   * ⌘A selects the box it is pressed in and nothing more.
   */
  it("clears the whole field on the chord that clears a line", () => {
    for (const chord of [{ metaKey: true }, { ctrlKey: true }]) {
      const { boxes, wrote } = aField("12345678");
      boxes[4].props.onKeyDown({ ...pressedIn("Backspace"), ...chord });
      expect(wrote).toEqual([""]);
    }

    // The control: without the chord it is one box, not eight.
    const { boxes, wrote } = aField("12345678");
    boxes[4].props.onKeyDown(pressedIn("Backspace"));
    expect(wrote).toEqual(["1234 678"]);
  });

  it("does nothing at the first box with nothing in it", () => {
    const { boxes, wrote } = aField("");
    boxes[0].props.onKeyDown(pressedIn("Backspace"));
    expect(wrote).toEqual([]);
  });

  it("clears the box the cursor is in with Delete, and stays there", () => {
    const { boxes, wrote } = aField("12345678");
    boxes[0].props.onKeyDown(pressedIn("Delete"));
    expect(wrote).toEqual([" 2345678"]);
  });

  /**
   * The arrows move the cursor and change nothing.
   *
   * Where it moves *to* needs a document to look at and this suite has none
   * — `step` is handed an element with no parent and finds no boxes. What is
   * asserted is the half that is assertable: an arrow key is not a digit and
   * must not write one.
   */
  it.each(["ArrowLeft", "ArrowRight"])("writes nothing on %s", (key) => {
    const { boxes, wrote, sent } = aField("1234");
    boxes[2].props.onKeyDown(pressedIn(key));
    expect(wrote).toEqual([]);
    expect(sent).toEqual([]);
  });

  /** The way to send a complete code from the keyboard, without the button. */
  it("sends a complete code on Enter, and an incomplete one never", () => {
    const whole = aField("12345678");
    whole.boxes[7].props.onKeyDown(pressedIn("Enter"));
    expect(whole.sent).toEqual(["12345678"]);

    const part = aField("1234567");
    part.boxes[6].props.onKeyDown(pressedIn("Enter"));
    expect(part.sent).toEqual([]);
  });
});

/* ── The code out of the email ────────────────────────────────────────── */

/**
 * Read a file the same way on every platform, for the reason
 * `signin-copy-port.test.ts` gives at length: **Git on Windows checks out
 * with CRLF**, and [`theEmailWrites`] below joins Rust's line continuations
 * by matching a backslash followed by a newline. `\` + `\r\n` is not `\` +
 * `\n`, so on the Windows leg of `desktop.yml` the body would come back with
 * stray carriage returns and unjoined backslashes still in it — and only
 * there. *the same line from a Windows checkout* drives this over a real CRLF
 * file, so the Windows answer is checked everywhere rather than nowhere.
 */
const lf = (text: string) => text.replace(/\r\n/g, "\n");
const MAIL_COPY = new URL("../../../crates/ft-server/src/mail/copy.rs", import.meta.url);

/**
 * The message a sign-in code arrives in, as the control plane writes it.
 *
 * Taken out of `mail::copy::sign_in_code` rather than written down here,
 * which is the whole point of it: the string this suite pastes is the string
 * the server puts in front of somebody, not a second copy of it that would
 * go on passing after the server changed.
 *
 * Rust's line continuation is applied first — a `\` at the end of a line eats
 * the newline and the next line's indent — so the literal in the source is
 * not the message that is sent.
 */
function theEmailWrites(at: URL | string, code: string): string {
  return written(lf(readFileSync(at, "utf8")), code);
}

/**
 * The same, from the source already in hand.
 *
 * Split out so the Windows control below can read a file the raw way and
 * still parse it with this, which is the only way to show that the
 * normalising is what makes the two agree.
 *
 * `[\s\S]` rather than `.` in the escape: the continuation this has to
 * survive **is** a backslash followed by a newline, and `.` does not match
 * one. The first draft used `.`, stopped at the first continuation, and
 * reported that `sign_in_code` had no body at all.
 */
function written(rust: string, code: string): string {
  // From `sign_in_code` on, because `test_message` above it also has a body.
  const from = rust.indexOf("pub fn sign_in_code(");
  const body = rust.slice(from).match(/body: format!\(\s*"((?:[^"\\]|\\[\s\S])*)"/);
  if (from < 0 || !body) throw new Error("mail::copy::sign_in_code has no body format! any more");
  return body[1]
    .replace(/\\\n\s*/g, "")
    .replace(/\\n/g, "\n")
    .replace(/\{whose\}/g, "West Labs on Firetower")
    .replace(/\{code\}/g, code)
    .replace(/\{minutes\}/g, "10");
}

describe("the code out of the email, pasted", () => {
  const CODE = "12345678";

  /* The control on everything below: a reader that found nothing, or that
     left Rust's escapes in, would make the cases after it meaningless. */
  it("reads the message the server sends", () => {
    const body = theEmailWrites(MAIL_COPY, CODE);
    expect(body.startsWith("Your sign-in code for West Labs on Firetower:\n")).toBe(true);
    expect(body).toContain("It expires in 10 minutes and works once.");
    expect(body).not.toContain("\\n");
    expect(body).not.toContain("{");
  });

  /**
   * **What the email now sends**, asserted from the client that has to read
   * it. The message used to put the code on the page as `1234 5678`, and the
   * space is what the field was comparing against the server's digits.
   *
   * This reads the *template*, so what it holds is that nothing shares the
   * code's line. That the value on it is eight unbroken digits is
   * `challenge.rs`'s own
   * `the_code_out_of_the_email_is_the_code_that_works`, which has the real
   * code in hand and this does not.
   */
  it("puts the code on a line of its own, with nothing beside it", () => {
    expect(theEmailWrites(MAIL_COPY, CODE).split("\n")[2]).toBe(CODE);
  });

  /**
   * **The bug as it was reported, end to end.**
   *
   * Copy the line the message puts the code on, paste it into the field,
   * and be signed in. Nothing here is written by hand: the string comes out
   * of the server's own copy module, the eight digits come out of the real
   * field, and the session comes out of the real sequencer against a
   * scripted control plane.
   */
  it("signs you in", async () => {
    const door = await atTheCodeForm();
    const line = theEmailWrites(MAIL_COPY, CODE).split("\n")[2];

    const { boxes, wrote, sent } = aField("");
    boxes[0].props.onPaste(pastedIn(line));

    // Eight boxes with a digit each, and the field sent it without being
    // asked to.
    expect(held(field(wrote[0]))).toEqual([...CODE]);
    expect(sent).toEqual([CODE]);

    script = [signedIn];
    const inNow = await answer(URL_, door, sent[0]);

    expect(asked.at(-1)?.body).toEqual({ challenge: "ch_first", code: CODE });
    expect(inNow).toMatchObject({ at: "in", token: "tok_live", user: "dan" });
  });

  /**
   * The same line from a Windows checkout.
   *
   * Everything above reads a file out of *this* checkout, so what it proves
   * is a fact about these line endings. The CRLF checkout is made rather
   * than waited for, and the control beside it is what says the normalising
   * is doing the work: read the way Windows hands it over, the continuation
   * is not joined and the body is not the message.
   */
  it("is the same line from a Windows checkout", () => {
    const where = join(mkdtempSync(join(tmpdir(), "signin-mail-")), "copy.rs");
    writeFileSync(where, readFileSync(MAIL_COPY, "utf8").replace(/\r?\n/g, "\r\n"));

    expect(theEmailWrites(where, CODE)).toBe(theEmailWrites(MAIL_COPY, CODE));

    // The control. Read as Windows hands it over, `\` + `\r\n` is not the
    // continuation the join matches, so the carriage returns and the
    // backslashes are still in there and the body is not the message.
    const unnormalised = written(readFileSync(where, "utf8"), CODE);
    expect(unnormalised).not.toBe(theEmailWrites(MAIL_COPY, CODE));
    expect(unnormalised, "nothing was left unjoined, so the read did nothing").toContain("\\");
  });
});
