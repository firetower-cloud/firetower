/**
 * Signing up: the line under the password form, and the four screens behind
 * it.
 *
 * `first-signin.test.tsx`'s shape, deliberately, and for its reason: each
 * case drives the **real sequencer** against a scripted control plane, takes
 * the `Door` it returns, and mounts the **real card** at it. Nothing here
 * writes a door by hand — a door the test invented would let a sequencer that
 * forgot to make the account, or that lost which path it was on, stay green.
 *
 * ## What is worth asserting here and what is not
 *
 * The three screens after the address are `code+password`, which shipped and
 * is tested next door. What is new is:
 *
 * * **one request in front of them**, and the order of the two it makes;
 * * **one sentence inside them**, which stops hedging because a signup has
 *   just made the account;
 * * **two `data-testid`s**, because the address screen is a different screen
 *   from the invitation one and QA tells them apart by name;
 * * **where the line is drawn at all**, which is the self-hosted regression:
 *   an installation that sells nothing must look exactly as it did.
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Who } from "./Connect";
import {
  anotherFirstCode,
  askForAFirstCode,
  canSignUp,
  signUp,
  type Door,
  type FirstCodeDoor,
} from "~/signin";
import { FIRST_TIME_HERE, SIGNUP_LINK, WHERE_TO_SEND, WHERE_TO_SEND_NEW } from "./signin-copy";
import type { Bootstrap } from "~/probe";

const URL_ = "https://ft.westlabs.test";
const BILLING = "https://firetower.com/new-organisation";

/** A cloud control plane: it sets accounts up with a code, and it sells. */
const SELLING: Bootstrap = {
  version: "0.78.0",
  eventsPath: "/events",
  organization: "Firetower",
  authModes: ["password", "code+password"],
  billingUrl: BILLING,
};

/** The same build, self-hosted. One field is the whole difference. */
const SELF_HOSTED: Bootstrap = { ...SELLING, organization: "West Labs", billingUrl: null };

/* ── The control plane, scripted ──────────────────────────────────────── */

type Answer = { status: number; body: unknown };
let script: Answer[] = [];
let asked: { path: string; body: Record<string, unknown> }[] = [];

/** `POST /auth/signup`: 202, and nothing else. */
const accepted: Answer = { status: 202, body: null };
/** `POST /auth/first-signin`: the expiry, and nothing that depends on the address. */
const sameEitherWay: Answer = { status: 200, body: { expiresInSeconds: 600 } };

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

/** The card, as the browser renders it, at a door the sequencer produced. */
const draw = (door: Door, boot: Bootstrap = SELLING) =>
  renderToStaticMarkup(
    <Who url={URL_} boot={boot} from={door} onIn={() => {}} onLocked={() => {}} />,
  )
    .replace(/&#x27;/g, "'")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&");

/** Sign up the way the card does, and take what came back. */
async function afterSigningUp(email: string): Promise<Door> {
  script = [accepted, sameEitherWay];
  return signUp(URL_, email);
}

/* ── 1 · Where the way in is drawn at all ─────────────────────────────── */

describe("the line under the password form", () => {
  /**
   * **The self-hosted regression.** A Firetower that sells nothing draws no
   * signup line, and the line beside it — the invitation path, which has
   * shipped — is untouched. Both halves, because a change that removed the
   * wrong one would satisfy either on its own.
   */
  it("is not drawn where the deployment sells nothing", () => {
    const html = draw({ at: "password" }, SELF_HOSTED);
    expect(html).not.toContain(SIGNUP_LINK);
    expect(html).not.toContain('data-testid="signup"');
    expect(html).toContain(FIRST_TIME_HERE);
    expect(html).toContain('data-testid="first-signin"');
  });

  it("is drawn where it does", () => {
    const html = draw({ at: "password" }, SELLING);
    expect(html).toContain(SIGNUP_LINK);
    expect(html).toContain('data-testid="signup"');
    /* And beneath the invitation line rather than above it: most people who
       read this part of the screen have a password, the next most have an
       invitation, and a stranger has come furthest to be here. */
    expect(html.indexOf(FIRST_TIME_HERE)).toBeLessThan(html.indexOf(SIGNUP_LINK));
  });

  /**
   * **Both conditions, and each on its own.**
   *
   * `api::auth::signup_is_offered` refuses unless the deployment sells
   * organisations *and* can finish a `code+password`. Drawing the control
   * only where both hold is the same rule one layer up — a door that draws a
   * control nobody can use is worse than one that draws fewer.
   */
  it("needs a billing address and a way for the account to get in", () => {
    expect(canSignUp(SELLING)).toBe(true);
    expect(canSignUp({ ...SELLING, billingUrl: null })).toBe(false);
    expect(canSignUp({ ...SELLING, authModes: ["password"] })).toBe(false);
    /* A deployment with neither, which is the ordinary self-hosted one. */
    expect(canSignUp({ ...SELLING, authModes: ["password"], billingUrl: null })).toBe(false);
  });
});

/* ── 2 · The two requests, and their order ────────────────────────────── */

describe("signing up", () => {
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
    const door = await afterSigningUp("ana@acme.com");
    expect(asked.map((a) => a.path)).toEqual([
      "/api/v1/auth/signup",
      "/api/v1/auth/first-signin",
    ]);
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
    await afterSigningUp("  ana@acme.com\n");
    expect(asked.map((a) => a.body)).toEqual([
      { email: "ana@acme.com" },
      { email: "ana@acme.com" },
    ]);
  });

  /**
   * **A refusal keeps the signup screen** — it does not drop onto the
   * invitation one.
   *
   * The two screens ask for the same thing and say different things about
   * it. Somebody who pressed *New here?* and was refused must not find the
   * question under the field quietly changed to *the address you were
   * invited at*, which is about an invitation they do not have.
   */
  it("stays on the signup screen when the account cannot be made", async () => {
    script = [{ status: 400, body: { message: "This Firetower doesn't sign anybody up." } }];
    const door = await signUp(URL_, "ana@acme.com");
    expect(door).toEqual({
      at: "signup-address",
      said: "This Firetower doesn't sign anybody up.",
    });
    expect(asked.map((a) => a.path)).toEqual(["/api/v1/auth/signup"]);
    /* And the screen it draws is the signup one, by its own ids. */
    const html = draw(door);
    expect(html).toContain('data-testid="signup-email"');
    expect(html).toContain("This Firetower doesn't sign anybody up.");
  });

  /** The same when the account was made and the code could not be asked for. */
  it("stays there when the account was made and the code was refused", async () => {
    script = [accepted, { status: 400, body: { message: "Not an address." } }];
    const door = await signUp(URL_, "ana@acme.com");
    expect(door).toEqual({ at: "signup-address", said: "Not an address." });
    expect(asked.map((a) => a.path)).toEqual([
      "/api/v1/auth/signup",
      "/api/v1/auth/first-signin",
    ]);
  });
});

/* ── 3 · The address screen ───────────────────────────────────────────── */

describe("the address screen", () => {
  /**
   * The same three controls as the invitation screen, with the two ids the
   * approved drawing names and the sub-head that is true for a stranger.
   */
  it("is the invitation screen's controls under its own ids", () => {
    const html = draw({ at: "signup-address" });
    expect(html).toContain("Set up your account");
    expect(html).toContain(WHERE_TO_SEND_NEW);
    expect(html).toContain('data-testid="signup-email"');
    expect(html).toContain('data-testid="signup-send"');
    expect(html).toContain("Send a code");
  });

  /**
   * **And the invitation screen is unchanged**, which is the control: the
   * sub-head that is false for a stranger is still what somebody who *was*
   * invited reads, and its ids have not moved.
   */
  it("leaves the invitation screen exactly as it was", () => {
    const html = draw({ at: "first-address" });
    expect(html).toContain(WHERE_TO_SEND);
    expect(html).not.toContain(WHERE_TO_SEND_NEW);
    expect(html).toContain('data-testid="first-email"');
    expect(html).toContain('data-testid="first-send"');
    expect(html).not.toContain('data-testid="signup-email"');
  });
});

/* ── 4 · The one sentence that changes ────────────────────────────────── */

describe("the sentence under the code field", () => {
  /**
   * **A signup says what is true of a code, and does not claim one was
   * sent.**
   *
   * The sentence that shipped promised a send to everybody. That is false
   * for the person whose address already has a password: `signup` answers
   * them identically by design, `first_signin` then finds no account
   * *without* a password, and nothing is sent. They were told mail was
   * coming and it never was.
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
    const html = draw(await afterSigningUp("ana@acme.com"));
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
   * **And still hedges on the invitation path**, which is the control and is
   * the whole reason the two are different sentences rather than one
   * rewritten. Driven through the same sequencer, so a flag that stopped
   * being read fails here rather than silently taking the hedge off both.
   */
  it("still hedges for somebody who was invited", async () => {
    script = [sameEitherWay];
    const html = draw(await askForAFirstCode(URL_, "sam@westlabs.com"));
    expect(html).toContain(
      "If sam@westlabs.com has an account waiting, a code is on its way. It expires in 10 minutes.",
    );
    expect(html).not.toContain("A code is on its way to sam@westlabs.com");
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
    const door = (await afterSigningUp("ana@acme.com")) as FirstCodeDoor;
    script = [sameEitherWay];
    const again = await anotherFirstCode(URL_, door);
    expect(asked.map((a) => a.path)).toEqual([
      "/api/v1/auth/signup",
      "/api/v1/auth/first-signin",
      "/api/v1/auth/first-signin",
    ]);
    expect(again).toEqual({
      at: "first-code",
      email: "ana@acme.com",
      expiresInSeconds: 600,
      viaSignup: true,
    });
    expect(draw(again)).toContain("A code sent to ana@acme.com expires in 10 minutes.");
  });

  /** And on the invitation path it stays the invitation path. */
  it("keeps hedging when an invited person asks again", async () => {
    script = [sameEitherWay];
    const door = (await askForAFirstCode(URL_, "sam@westlabs.com")) as FirstCodeDoor;
    script = [sameEitherWay];
    const again = await anotherFirstCode(URL_, door);
    expect(again).toEqual({
      at: "first-code",
      email: "sam@westlabs.com",
      expiresInSeconds: 600,
    });
    expect(draw(again)).toContain("has an account waiting");
  });
});
