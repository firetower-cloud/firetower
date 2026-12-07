/**
 * The first-sign-in code screen, and the one thing it can honestly say.
 *
 * ## Why this file exists at all
 *
 * `codeMaybeSent` had no assertion anywhere in either client. The port test
 * next door holds the desk's copy and the phone's **to each other**, which is
 * exactly the gap `org-copy.ts`'s header names: *a word changed in both stays
 * green while both have moved*. So the sentence this screen is built around
 * could be rewritten by anybody, in both clients, and nothing would go red.
 *
 * ## What is asserted, and why it is this
 *
 * `POST /auth/first-signin` answers the same body whatever it finds —
 * `api::auth::first_signin` builds `same_either_way` **before any lookup**
 * and returns it for five outcomes: no account at that address, over the
 * allowance, mail not configured, the message could not be built, and the
 * send failed. Four of those five are invisible to everybody but an operator
 * reading logs.
 *
 * The fifth is a typo, and it is the only one the person in front of the
 * screen can do anything about. **The address they typed is the only
 * feedback this path can give**, and it costs nothing: the oracle guards what
 * the *server* knows about which addresses exist, and this is the caller's
 * own input handed back.
 *
 * `sign-in-code.test.tsx`'s shape, deliberately: two real halves meeting in
 * the middle. Each case drives the real sequencer against a scripted control
 * plane, takes the `Door` it returns, and mounts the real card at it. Nothing
 * here writes a door by hand — a door the test invented would let a sequencer
 * that carries the wrong address stay green, which is the whole subject.
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Who } from "./Connect";
import { askForAFirstCode, minutes, type Door } from "~/signin";
import { CHECK_YOUR_EMAIL, codeMaybeSent } from "./signin-copy";
import type { Bootstrap } from "~/probe";

const URL_ = "https://ft.westlabs.test";

/** A deployment that sets accounts up with a code. */
const CODE_FIRST: Bootstrap = {
  version: "0.60.0",
  eventsPath: "/events",
  organization: "West Labs",
  authModes: ["password", "code+password"],
};

/* ── The control plane, scripted ──────────────────────────────────────── */

type Answer = { status: number; body: unknown };
let script: Answer[] = [];
let asked: { path: string; body: Record<string, unknown> }[] = [];

/**
 * The one body this endpoint ever sends.
 *
 * `FirstCodeSent` carries the expiry and nothing else — no challenge, no
 * masked address, nothing that depends on what was looked up. That is the
 * oracle being shut, and it is why the screen has so little to work with.
 */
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
const draw = (door: Door) =>
  renderToStaticMarkup(
    <Who url={URL_} boot={CODE_FIRST} from={door} onIn={() => {}} onLocked={() => {}} />,
  )
    .replace(/&#x27;/g, "'")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&");

/** Ask for a code the way the card asks for one, and take what came back. */
async function afterAsking(email: string): Promise<Door> {
  script = [sameEitherWay];
  const door = await askForAFirstCode(URL_, email);
  if (door.at !== "first-code") throw new Error(`expected the code form, got ${door.at}`);
  return door;
}

describe("the sentence under the code field", () => {
  /**
   * **The assertion this file was written for.**
   *
   * Driven rather than constructed: the address on the screen came out of the
   * sequencer, which got it from the request it made. A screen drawn from a
   * door somebody typed into the test would pass with the sequencer dropping
   * the address entirely.
   */
  it("names the address that was typed", async () => {
    const html = draw(await afterAsking("ana@acme.com"));
    expect(html).toContain(CHECK_YOUR_EMAIL);
    expect(html).toContain(
      "If ana@acme.com has an account waiting, a code is on its way. It expires in 10 minutes.",
    );
  });

  /**
   * **And the demonstrative is gone.** *That address* pointed at a field one
   * screen back, which is off screen by the time this is read — so it had no
   * referent at the only moment somebody is looking for one.
   */
  it("says it rather than pointing at a screen that is no longer there", async () => {
    const html = draw(await afterAsking("ana@acme.com"));
    expect(html).not.toContain("If that address has an account waiting");
    expect(html).not.toContain("that address");
  });

  /**
   * **The typo is the point.** This is the state the change exists for:
   * somebody types `.con`, nothing arrives, and until now no screen in the
   * flow could tell them why. The address is shown exactly as they gave it,
   * so the mistake is visible at the moment they are looking for a reason.
   */
  it("shows a mistyped address back, exactly as it was mistyped", async () => {
    const html = draw(await afterAsking("ana@acme.con"));
    expect(html).toContain("If ana@acme.con has an account waiting");
    /* Not corrected, not guessed at, and not a near miss suggested. The
       client has no way to know which of the two was meant. */
    expect(html).not.toContain("ana@acme.com");
  });

  /** Not masked. There is nothing to mask: they typed it on the screen
   *  before this one, which is why `password+code`'s `k•••@gmail.com` has no
   *  business here. */
  it("does not mask an address the person just typed", async () => {
    const html = draw(await afterAsking("ana@acme.com"));
    expect(html).not.toContain("•");
    expect(html).not.toContain("a•••@acme.com");
  });

  /**
   * **The address shown is the one that was sent.** The sequencer trims
   * before it posts, so a screen echoing the raw field would show whitespace
   * the server never saw — and would be showing a different address from the
   * one the answer is about.
   */
  it("shows the address the request carried, not the raw field", async () => {
    const html = draw(await afterAsking("  ana@acme.com  "));
    expect(asked.at(-1)).toEqual({
      path: "/api/v1/auth/first-signin",
      body: { email: "ana@acme.com" },
    });
    expect(html).toContain("If ana@acme.com has an account waiting");
  });

  /**
   * **The expiry is the server's**, read off the response rather than written
   * down, so a Firetower that changes how long a code lives changes this
   * sentence with it.
   */
  it("takes the minutes from the answer", async () => {
    script = [{ status: 200, body: { expiresInSeconds: 1800 } }];
    const door = await askForAFirstCode(URL_, "ana@acme.com");
    expect(draw(door)).toContain("It expires in 30 minutes.");
    expect(minutes(1800)).toBe(30);
  });

  /**
   * **And the oracle is still shut.**
   *
   * The server answers identically for an address with an account waiting and
   * for one it has never heard of, so two people typing two addresses must
   * meet two screens that differ in nothing but what they themselves typed.
   * This is the assertion that fails if somebody later tries to be helpful —
   * *no account at that address*, a different heading, anything at all.
   */
  it("says the same thing about an address it knows and one it does not", async () => {
    const known = draw(await afterAsking("ana@acme.com"));
    const unknown = draw(await afterAsking("nobody@nowhere.example"));
    expect(known.replace(/ana@acme\.com/g, "×")).toBe(
      unknown.replace(/nobody@nowhere\.example/g, "×"),
    );
    /* The conditional survives in both: it is load-bearing, not hedging. */
    for (const html of [known, unknown]) expect(html).toContain("has an account waiting");
  });
});

/**
 * The two halves of this path refuse differently, and one of them does not
 * refuse at all.
 *
 * **Recorded as a test because it was got wrong in review**, and the
 * transposition is an easy one: both halves email an eight-digit code, both
 * call `challenge::open`, and only one of them is allowed to say so.
 */
describe("asking again, which is not refused", () => {
  /**
   * Over the allowance, `api::auth::first_signin` returns `Ok` like every
   * other outcome — so a client that expected `TOO_MANY_CODES` here would be
   * waiting for a refusal that is never sent. That constant belongs to
   * `password+code`, where `api::auth::challenge` raises it as an
   * `ErrorCode::Unauthorized`.
   */
  it("keeps the code form when a second code is asked for", async () => {
    const first = await afterAsking("ana@acme.com");
    script = [sameEitherWay];
    const again = await askForAFirstCode(URL_, "ana@acme.com");
    expect(again).toEqual(first);
    expect(draw(again)).toContain("If ana@acme.com has an account waiting");
  });

  /**
   * The refusal branch that does exist is not a throttle. It is reached by
   * the three things that happen **before** `same_either_way` is built:
   * `NO_FIRST_SIGNIN_HERE`, an address `check_address` would not take, and
   * the transport.
   */
  it("goes back to the address form for the refusals that come before the answer", async () => {
    script = [
      {
        status: 400,
        body: {
          code: "InvalidRequest",
          message:
            "This Firetower doesn't set up accounts with a code. Ask an administrator for a password.",
        },
      },
    ];
    const door = await askForAFirstCode(URL_, "ana@acme.com");
    expect(door).toEqual({
      at: "first-address",
      said: "This Firetower doesn't set up accounts with a code. Ask an administrator for a password.",
    });
  });
});

/**
 * The copy module is where the sentence lives, and the signature is the
 * change the port test carries to the phone.
 */
describe("codeMaybeSent", () => {
  it("takes the address and the minutes, in that order", () => {
    expect(codeMaybeSent("ana@acme.com", 10)).toBe(
      "If ana@acme.com has an account waiting, a code is on its way. It expires in 10 minutes.",
    );
  });
});
