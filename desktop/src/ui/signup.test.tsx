/**
 * The one line under the password form, and the three deployments behind it.
 *
 * `first-signin.test.tsx`'s shape, deliberately, and for its reason: each
 * case drives the **real sequencer** against a scripted control plane, takes
 * the `Door` it returns, and mounts the **real card** at it. Nothing here
 * writes a door by hand — a door the test invented would let a sequencer
 * that forgot to make the account, or that made one where it must not, stay
 * green.
 *
 * ## The table this file is
 *
 * Two lines under the password form became one. What the second of them used
 * to ask is now asked of `/bootstrap` instead, and the person is never shown
 * the question:
 *
 * | `/bootstrap` says            | the sequence                     | the code screen |
 * | ---------------------------- | -------------------------------- | --------------- |
 * | `billingUrl` set             | `signup`, then `first-signin`    | `codeSentTo`    |
 * | null, `code+password`        | `first-signin` alone             | `codeMaybeSent` |
 * | no `code+password`           | no line is drawn                 | —               |
 *
 * **The middle row is the one this file exists for.** Almost every Firetower
 * is self-hosted and sells nothing, `POST /auth/signup` is refused there with
 * `NO_SIGNUP_HERE`, and a client that called it anyway would turn a working
 * invitation screen into an error on the busiest screen in the product. So
 * the requests are asserted as a list rather than a presence: *these two, in
 * this order* and *this one, alone* are different claims from *first-signin
 * was reached*, and only the first of each pair fails on the mistake worth
 * catching.
 *
 * The three screens after the address are `code+password`, which shipped and
 * is tested next door.
 */
import { readFileSync } from "node:fs";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Who } from "./Connect";
import {
  anotherFirstCode,
  canSetUpAnAccount,
  canSignUp,
  setUpAnAccount,
  signUp,
  type Door,
  type FirstCodeDoor,
} from "~/signin";
import { FIRST_TIME_HERE } from "./signin-copy";
import type { Bootstrap } from "~/probe";

const URL_ = "https://ft.westlabs.test";
const BILLING = "https://firetower.com/new-organisation";

/** Row 1. A cloud control plane: it sets accounts up with a code, and sells. */
const SELLING: Bootstrap = {
  version: "0.80.0",
  eventsPath: "/events",
  organization: "Firetower",
  authModes: ["password", "code+password"],
  billingUrl: BILLING,
};

/** Row 2. The same build, self-hosted, with a relay that has been proved. */
const SELF_HOSTED: Bootstrap = { ...SELLING, organization: "West Labs", billingUrl: null };

/** Row 3. Self-hosted with no mail, which is the ordinary installation. */
const NO_MAIL: Bootstrap = { ...SELF_HOSTED, authModes: ["password"] };

/* ── The control plane, scripted ──────────────────────────────────────── */

type Answer = { status: number; body: unknown };
let script: Answer[] = [];
let asked: { path: string; body: Record<string, unknown> }[] = [];

/** `POST /auth/signup`: 202, and nothing else. */
const accepted: Answer = { status: 202, body: null };
/** `POST /auth/first-signin`: the expiry, and nothing that depends on the address. */
const sameEitherWay: Answer = { status: 200, body: { expiresInSeconds: 600 } };
/** What a self-hosted Firetower answers `POST /auth/signup` with. */
const noSignupHere: Answer = {
  status: 400,
  body: { code: "InvalidRequest", message: "This Firetower doesn't sign anybody up." },
};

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

/** Every path that was asked for, in order. */
const paths = () => asked.map((a) => a.path);

const SIGNUP = "/api/v1/auth/signup";
const FIRST_SIGNIN = "/api/v1/auth/first-signin";

/** The card, as the browser renders it, at a door the sequencer produced. */
const draw = (door: Door, boot: Bootstrap = SELLING) =>
  renderToStaticMarkup(
    <Who url={URL_} boot={boot} from={door} onIn={() => {}} onLocked={() => {}} />,
  )
    .replace(/&#x27;/g, "'")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&");

/** Press the line, on whichever deployment, and take what came back. */
const press = (boot: Bootstrap, email: string) => setUpAnAccount(URL_, boot, email);

/* ── 1 · The line, and that there is one of it ────────────────────────── */

describe("the line under the password form", () => {
  /**
   * **The sentence is the one that already shipped, and it is asserted as a
   * literal.** The approved design keeps it character for character; a test
   * that compared it to the constant would pass on a reword of the constant,
   * which is exactly the change that is not allowed.
   */
  it("is the invitation line, unchanged", () => {
    expect(FIRST_TIME_HERE).toBe("First time here? Set up your account");
    expect(draw({ at: "password" }, SELLING)).toContain(
      "First time here? Set up your account",
    );
  });

  /**
   * **One control, not two.** `SIGNUP_LINK` — *New here? Set up an account*
   * — was drawn under this one on a deployment that sells, eleven characters
   * apart and for a reader with no way to tell which line was theirs. It is
   * deleted, and nothing replaced it.
   */
  it("is the only one, on the deployment that used to draw two", () => {
    const html = draw({ at: "password" }, SELLING);
    expect([...html.matchAll(/data-testid="set-up-account"/g)]).toHaveLength(1);
    expect(html).not.toContain('data-testid="signup"');
    expect(html).not.toContain("New here?");
    expect(html).not.toContain("Set up an account");
  });

  /**
   * **The self-hosted row, which is the regression this ticket is held to.**
   * A Firetower that sells nothing draws the same single line as one that
   * sells, because the line is the invitation path and that is how an
   * invited colleague sets a password without an administrator reading one
   * out over chat.
   */
  it("is drawn the same where the deployment sells nothing", () => {
    const html = draw({ at: "password" }, SELF_HOSTED);
    expect(html).toContain(FIRST_TIME_HERE);
    expect(html).toContain('data-testid="set-up-account"');
    expect(html).not.toContain('data-testid="signup"');
  });

  /**
   * **And nothing at all where there is no mail**, which is the third row.
   * `code+password` needs a relay that has been proved, so there is one way
   * in — a username and a password — and no line that leads nowhere.
   */
  it("is not drawn where the deployment cannot send mail", () => {
    const html = draw({ at: "password" }, NO_MAIL);
    expect(html).not.toContain(FIRST_TIME_HERE);
    expect(html).not.toContain('data-testid="set-up-account"');
    /* The control: the rest of the password form is still there, so this is
       a line that is absent rather than a card that failed to draw. */
    expect(html).toContain("Forgotten it?");
    expect(html).toContain("Password");
  });

  /** The two flags the three rows are told apart by, read on their own. */
  it("asks `/bootstrap` and never the person", () => {
    expect(canSetUpAnAccount(SELLING)).toBe(true);
    expect(canSetUpAnAccount(SELF_HOSTED)).toBe(true);
    expect(canSetUpAnAccount(NO_MAIL)).toBe(false);

    /* `canSignUp` no longer draws anything. It chooses a request, and it is
       the union's other half: it implies `canSetUpAnAccount`, which is why
       one line covers both. */
    expect(canSignUp(SELLING)).toBe(true);
    expect(canSignUp(SELF_HOSTED)).toBe(false);
    expect(canSignUp(NO_MAIL)).toBe(false);
    expect(canSignUp({ ...SELLING, authModes: ["password"] })).toBe(false);
  });
});

/* ── 2 · Row 1 · the deployment that sells ────────────────────────────── */

describe("the first press, where the deployment sells", () => {
  /**
   * **The account first, then the code.**
   *
   * `POST /organizations/for-existing-account` — which is what billing calls
   * on the way back — refuses an address with no account, deliberately: it
   * adopts an administrator rather than minting one, which is what keeps a
   * password from travelling through a third party. So the account has to
   * exist before anything else happens, and the code is the shipped
   * first-sign-in asked for afterwards.
   */
  it("makes the account and then asks the shipped endpoint for a code", async () => {
    script = [accepted, sameEitherWay];
    const door = await press(SELLING, "ana@acme.com");
    expect(paths()).toEqual([SIGNUP, FIRST_SIGNIN]);
    expect(asked[0].body).toEqual({ email: "ana@acme.com" });
    expect(asked[1].body).toEqual({ email: "ana@acme.com" });
    expect(door).toEqual({
      at: "first-code",
      email: "ana@acme.com",
      expiresInSeconds: 600,
      viaSignup: true,
    });
  });

  /** Whitespace around what was typed is not part of the address. */
  it("trims what was typed, once, for both requests", async () => {
    script = [accepted, sameEitherWay];
    await press(SELLING, "  ana@acme.com\n");
    expect(asked.map((a) => a.body)).toEqual([
      { email: "ana@acme.com" },
      { email: "ana@acme.com" },
    ]);
  });

  /**
   * **A refusal keeps the address screen**, which is the only one there is.
   * It used to drop onto a second address screen with a different sub-head;
   * there is one screen now and one state, so there is nothing to drop to.
   */
  it("stays on the address screen when the account cannot be made", async () => {
    script = [noSignupHere];
    const door = await press(SELLING, "ana@acme.com");
    expect(door).toEqual({
      at: "first-address",
      said: "This Firetower doesn't sign anybody up.",
    });
    expect(paths()).toEqual([SIGNUP]);
    const html = draw(door);
    expect(html).toContain('data-testid="setup-email"');
    expect(html).toContain("This Firetower doesn't sign anybody up.");
  });

  /** The same when the account was made and the code could not be asked for. */
  it("stays there when the account was made and the code was refused", async () => {
    script = [accepted, { status: 400, body: { message: "Not an address." } }];
    const door = await press(SELLING, "ana@acme.com");
    expect(door).toEqual({ at: "first-address", said: "Not an address." });
    expect(paths()).toEqual([SIGNUP, FIRST_SIGNIN]);
  });
});

/* ── 3 · Row 2 · the self-hoster, with mail ───────────────────────────── */

describe("the first press, where the deployment sells nothing", () => {
  /**
   * **`POST /auth/signup` is not called**, and the assertion is the whole
   * list rather than the absence of one path: a sequencer that called signup
   * *and* first-signin would satisfy `toContain(FIRST_SIGNIN)` and would be
   * the exact defect — `api::auth::signup_is_offered` refuses here with
   * `NO_SIGNUP_HERE`, so the first request would be an error under the field
   * of somebody who was invited and did nothing wrong.
   *
   * **Two answers are scripted and one is spent.** The scripted plane throws
   * on a request it has nothing left for, so a list that came out right
   * because the plane ran dry is not a way to pass this.
   */
  it("asks first-signin alone, and never signs anybody up", async () => {
    script = [sameEitherWay, noSignupHere];
    const door = await press(SELF_HOSTED, "sam@westlabs.com");
    expect(paths()).toEqual([FIRST_SIGNIN]);
    expect(paths()).not.toContain(SIGNUP);
    expect(script).toHaveLength(1);
    expect(door).toEqual({
      at: "first-code",
      email: "sam@westlabs.com",
      expiresInSeconds: 600,
    });
    /* And no `viaSignup`, which is what the code screen reads. */
    expect(door).not.toHaveProperty("viaSignup");
  });

  /**
   * **The hedged sentence is the correct one here**, and it is a fact about
   * the deployment rather than about the person: no account was created, so
   * *a code is on its way* would be false for an address that has none.
   */
  it("draws the sentence that claims no account exists", async () => {
    script = [sameEitherWay];
    const html = draw(await press(SELF_HOSTED, "sam@westlabs.com"));
    expect(html).toContain(
      "If sam@westlabs.com has an account waiting, a code is on its way. It expires in 10 minutes.",
    );
    expect(html).not.toContain("A code sent to sam@westlabs.com");
  });

  /** A refusal keeps the address screen here too, and still asks once. */
  it("keeps the address screen on a refusal, with one request spent", async () => {
    script = [{ status: 400, body: { message: "Not an address." } }];
    const door = await press(SELF_HOSTED, "sam@westlabs.com");
    expect(door).toEqual({ at: "first-address", said: "Not an address." });
    expect(paths()).toEqual([FIRST_SIGNIN]);
  });

  /**
   * **Asking again does not reach signup either**, on either deployment.
   * `anotherFirstCode` is the first-sign-in endpoint and nothing else; the
   * account exists by the time anybody can press it.
   */
  it("asks again without signing anybody up", async () => {
    script = [sameEitherWay];
    const door = (await press(SELF_HOSTED, "sam@westlabs.com")) as FirstCodeDoor;
    script = [sameEitherWay];
    const again = await anotherFirstCode(URL_, door);
    expect(paths()).toEqual([FIRST_SIGNIN, FIRST_SIGNIN]);
    expect(again).toEqual({
      at: "first-code",
      email: "sam@westlabs.com",
      expiresInSeconds: 600,
    });
    expect(draw(again)).toContain("has an account waiting");
  });
});

/* ── 4 · Row 3 · the self-hoster with no mail ─────────────────────────── */

describe("the deployment that cannot send mail", () => {
  /**
   * **Nothing leaves the client.** The line is not drawn, so there is no
   * press to make — and the sequencer, asked anyway, is still the
   * invitation path rather than a signup. Both halves, because the screen
   * and the sequencer are two places the rule could be lost.
   */
  it("draws no way in, and would not sign anybody up if it did", async () => {
    expect(draw({ at: "password" }, NO_MAIL)).not.toContain('data-testid="set-up-account"');
    script = [sameEitherWay];
    await press(NO_MAIL, "sam@westlabs.com");
    expect(paths()).toEqual([FIRST_SIGNIN]);
  });
});

/* ── 5 · The one address screen ───────────────────────────────────────── */

describe("the address screen", () => {
  /**
   * **One screen, one pair of ids, and no sentence under the heading.** It
   * used to be two states with a sub-head each: one said *the address you
   * were invited at*, which the merged screen cannot claim, and the other
   * sat between a field labelled *Email address* and a button that says
   * *Send a code*, saying both again.
   */
  it("is one screen for both ways in", () => {
    const html = draw({ at: "first-address" });
    expect(html).toContain("Set up your account");
    expect(html).toContain('data-testid="setup-email"');
    expect(html).toContain('data-testid="setup-send"');
    expect(html).toContain("Email address");
    expect(html).toContain("Send a code");

    expect(html).not.toContain("Firetower sends a code");
    expect(html).not.toContain("the address you were invited at");
    expect(html).not.toContain('data-testid="signup-email"');
    expect(html).not.toContain('data-testid="first-email"');
  });

  /**
   * **And it is the same screen on either deployment**, which is what says
   * the merge went to the sequencer rather than to a second branch here.
   *
   * The two renders are compared **after the card's header**, because that
   * header names the server — *Firetower* against *West Labs* — and nothing
   * below it may differ. A comparison of the whole card would fail on the
   * name and prove nothing about the step.
   */
  it("is the same screen on either deployment", () => {
    const step = (boot: Bootstrap) => {
      const html = draw({ at: "first-address" }, boot);
      const at = html.indexOf("Set up your account");
      expect(at, "the address step is not in the card").toBeGreaterThan(-1);
      return html.slice(at);
    };
    expect(step(SELF_HOSTED)).toBe(step(SELLING));
  });
});

/* ── 6 · The sentence under the code field ────────────────────────────── */

describe("the sentence under the code field", () => {
  /**
   * **A signup says what is true of a code, and does not claim one was
   * sent.**
   *
   * The sentence that shipped first promised a send to everybody. That is
   * false for the person whose address already has a password: `signup`
   * answers them identically by design, `first_signin` then finds no account
   * *without* a password, and nothing is sent. They were told mail was coming
   * and it never was.
   *
   * Naming the condition out loud was the next attempt and is also wrong
   * here — it explains our state machine to somebody who can do nothing with
   * it, and it tells every reader that *this address has a password* is a
   * state worth probing for. What ships instead is a characterising
   * statement: it says what holds **of** a code sent to that address without
   * asserting that one was, which is true in all three cases with one
   * constant string and no branch.
   */
  it("characterises the code rather than claiming one was sent", async () => {
    script = [accepted, sameEitherWay];
    const html = draw(await press(SELLING, "ana@acme.com"));
    expect(html).toContain("Check your email");
    expect(html).toContain("A code sent to ana@acme.com expires in 10 minutes.");
    /* The property rather than the sentence, and it is the one the three
       rewrites were all reaching for: **nothing on this screen may assert
       that mail went**, because for one of the three people looking at it
       none did. A rewrite that puts the claim back is a rewrite that lies
       again. */
    expect(html).not.toMatch(/is on its way|has been sent|we(?:'ve| have) sent|we sent/i);
    /* And it is still not the invitation path's hedge, which is about a
       different fact and is the one this screen must not borrow. */
    expect(html).not.toContain("has an account waiting");
  });

  /**
   * **Asking again does not sign anybody up again, and does not change the
   * sentence.**
   *
   * The account exists by now, so *Send another code* is the first-sign-in
   * endpoint and nothing else — and the screen somebody is looking at must
   * not swap its sentence for the hedged one because they pressed a button
   * that asks for the same thing.
   */
  it("keeps saying it when another code is asked for", async () => {
    script = [accepted, sameEitherWay];
    const door = (await press(SELLING, "ana@acme.com")) as FirstCodeDoor;
    script = [sameEitherWay];
    const again = await anotherFirstCode(URL_, door);
    expect(paths()).toEqual([SIGNUP, FIRST_SIGNIN, FIRST_SIGNIN]);
    expect(again).toEqual({
      at: "first-code",
      email: "ana@acme.com",
      expiresInSeconds: 600,
      viaSignup: true,
    });
    expect(draw(again)).toContain("A code sent to ana@acme.com expires in 10 minutes.");
  });
});

/* ── 7 · The sequencer's own entry point ──────────────────────────────── */

describe("setUpAnAccount", () => {
  /**
   * **The fork is the deployment and nothing else.** `signUp` is still an
   * export and is still what row 1 runs; what changed is that no screen
   * reaches it directly, so there is one place the self-hosted rule has to
   * hold.
   */
  it("is the only thing that decides which sequence runs", async () => {
    script = [accepted, sameEitherWay];
    await signUp(URL_, "ana@acme.com");
    expect(paths()).toEqual([SIGNUP, FIRST_SIGNIN]);
  });

  /**
   * And the card reaches the endpoints through it, never by hand.
   *
   * `signUp(` by name, because the defect this file is held to is a client
   * that calls `POST /auth/signup` on a self-hosted installation, and
   * reaching past the sequencer to the function that does it is the one way
   * left to write that. Line endings normalised for
   * `signin-copy-port.test.ts`'s reason.
   */
  it("is what the card calls", () => {
    const source = readFileSync(new URL("./Connect.tsx", import.meta.url), "utf8").replace(
      /\r\n/g,
      "\n",
    );
    expect(source).toContain("await setUpAnAccount(url, boot, email)");
    expect(source).not.toContain("signUp(");
    expect(source).not.toContain("/api/v1/auth/");
  });
});
