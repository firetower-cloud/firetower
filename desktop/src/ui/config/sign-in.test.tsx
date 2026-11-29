/**
 * The Sign-in pane: its rules, and the three drawings they produce.
 *
 * **Two halves, and the second is the one that catches a revert.** The rules
 * are pure functions over the policy and are asserted directly; the pane is
 * then rendered against each of the three states the approved prototype names,
 * because a rule nothing is asserted to consult is a rule that governs
 * nothing. `deployment-telemetry.test.tsx` is the neighbour that learned this
 * the expensive way — `telemetryState` had a test and the pane had none, and
 * reverting the call site left the whole suite green.
 *
 * **The copy is asserted character by character**, from the approved
 * prototype's copy table. These strings are a contract rather than a sketch,
 * so a reword is a test failure and a conversation rather than a silent
 * change to what customers read.
 *
 * `renderToStaticMarkup` with a seeded cache — no jsdom, no network.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getSignInPolicyQueryKey } from "~/api/generated/auth/auth";
import { getBootstrapQueryKey } from "~/api/generated/meta/meta";
import { Way, type SignInPolicy } from "~/api/generated/model";
import {
  drawnAs,
  noteFor,
  passwordChoices,
  passwordState,
  waysForPassword,
  SignIn,
} from "./SignIn";

const PASSWORD = Way.password;
const THEN_CODE = Way["password+code"];
const GOOGLE = Way.google;

/* ── The rules ────────────────────────────────────────────────────────────

   The one thing every assertion here is protecting: `password+code` is a
   single way in with two steps, and no function below can be made to treat it
   as "password" plus "code". */

describe("what the password row says", () => {
  it("names the sequence rather than the credential", () => {
    expect(passwordState([PASSWORD])).toBe("alone");
    expect(passwordState([THEN_CODE])).toBe("then-a-code");
    expect(passwordState([GOOGLE])).toBe("not-permitted");
    expect(passwordState([])).toBe("not-permitted");
  });

  /**
   * A state the API can hold and this menu cannot set — the specification
   * expects the server to hold combinations the pane cannot produce, and the
   * honest label is the permissive one: if a password on its own is accepted,
   * then a password on its own gets you in.
   */
  it("says alone when both password sequences are permitted", () => {
    expect(passwordState([PASSWORD, THEN_CODE])).toBe("alone");
  });
});

describe("what picking one of the three does", () => {
  /** The three are mutually exclusive, which is what makes it one row. */
  it("replaces the password sequence rather than adding to it", () => {
    expect(waysForPassword([PASSWORD], "then-a-code")).toEqual([THEN_CODE]);
    expect(waysForPassword([THEN_CODE], "alone")).toEqual([PASSWORD]);
    expect(waysForPassword([PASSWORD, THEN_CODE], "alone")).toEqual([PASSWORD]);
  });

  /** And leaves the other ways in alone, because they are other ways in. */
  it("does not touch Google", () => {
    expect(waysForPassword([PASSWORD, GOOGLE], "then-a-code")).toEqual([THEN_CODE, GOOGLE]);
    expect(waysForPassword([PASSWORD, GOOGLE], "not-permitted")).toEqual([GOOGLE]);
  });

  /** Emptying it is representable here and refused by the handler, which is
   *  the only place that refusal counts. */
  it("can produce nothing at all, for the server to refuse", () => {
    expect(waysForPassword([PASSWORD], "not-permitted")).toEqual([]);
  });
});

describe("which password choices the menu offers", () => {
  /** No allowlist: the administrator has the full range. */
  it("offers all three where the operator named nothing", () => {
    expect(passwordChoices(null)).toEqual(["alone", "then-a-code", "not-permitted"]);
    expect(passwordChoices(undefined)).toEqual(["alone", "then-a-code", "not-permitted"]);
  });

  /**
   * **D2, in the menu.** With the hosted allowlist, *Alone* is **absent** —
   * not greyed, not disabled. A disabled control invites a support question;
   * an absent one does not.
   */
  it("leaves out a sequence the operator forbids", () => {
    expect(passwordChoices([THEN_CODE, GOOGLE])).toEqual(["then-a-code", "not-permitted"]);
    expect(passwordChoices([THEN_CODE, GOOGLE])).not.toContain("alone");
  });

  /** An allowlist is a ceiling rather than a requirement, so dropping the
   *  password is always offered. What stops somebody dropping everything is
   *  the handler. */
  it("always offers not-permitted", () => {
    for (const permitted of [null, [PASSWORD], [THEN_CODE, GOOGLE], [GOOGLE]]) {
      expect(passwordChoices(permitted)).toContain("not-permitted");
    }
  });
});

describe("which of the three drawings this is", () => {
  it("is named by the deployment and the allowlist", () => {
    expect(drawnAs("self-hosted", null)).toBe("pane-signin-self");
    expect(drawnAs("self-hosted", [THEN_CODE, GOOGLE])).toBe("pane-signin-floor");
    expect(drawnAs("hosted", [THEN_CODE, GOOGLE])).toBe("pane-signin-hosted");
    expect(drawnAs("hosted", null)).toBe("pane-signin-hosted");
  });
});

describe("which sentence goes under the list", () => {
  /** Permitted on its own: one quiet line toward the stronger sequence. */
  it("guides rather than warns where password alone is permitted", () => {
    expect(noteFor("self-hosted", null)).toBe("guidance");
    expect(noteFor("self-hosted", [PASSWORD, THEN_CODE])).toBe("guidance");
  });

  /** Forbidden by somebody the reader can go and talk to: say where. */
  it("names the environment where a colleague's operator set the floor", () => {
    expect(noteFor("self-hosted", [THEN_CODE, GOOGLE])).toBe("floor");
  });

  /** Forbidden by us: state it as how the product works. */
  it("states it as a fact about the product where we are the operator", () => {
    expect(noteFor("hosted", [THEN_CODE, GOOGLE])).toBe("hosted");
  });

  /**
   * **The hosted sentence is only right while it is true.** It says a code
   * always follows a password; a hosted deployment whose operator permitted a
   * bare password would be told something false, so that case falls through
   * to the guidance like any other.
   */
  it("does not claim a code always follows where a bare password is permitted", () => {
    expect(noteFor("hosted", null)).toBe("guidance");
    expect(noteFor("hosted", [PASSWORD])).toBe("guidance");
  });
});

/* ── The pane ─────────────────────────────────────────────────────────────

   Each of the three states the prototype names, by its `data-testid`, with
   the copy that belongs to it. */

const policy = (over: Partial<SignInPolicy>): SignInPolicy => ({
  ways: [PASSWORD],
  chosen: null,
  permitted: null,
  requireProvenEmail: false,
  googleDomains: [],
  ...over,
});

function draw(data: SignInPolicy | undefined, deployment = "self-hosted"): string {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  if (data) cache.setQueryData(getSignInPolicyQueryKey(), data);
  cache.setQueryData(getBootstrapQueryKey(), {
    version: "0.63.0",
    eventsPath: "/api/v1/events",
    authModes: data?.ways ?? [],
    deployment,
  });
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <SignIn />
    </QueryClientProvider>,
  );
}

describe("the Sign-in pane", () => {
  it("draws a self-hoster's, with password permitted and demoted", () => {
    const html = draw(policy({ ways: [PASSWORD] }));

    expect(html).toContain('data-testid="pane-signin-self"');
    expect(html).toContain("How people prove who they are on this Firetower.");
    expect(html).toContain("Alone");
    expect(html).toContain("A username and a password, kept here.");
    expect(html).toContain(
      "Password alone was safe when a VPN was the real boundary. On a Firetower anyone can reach it is the weakest sequence here — adding a code proves the address as well as the person.",
    );

    // Demoted, not warned about: no glyph, nothing amber, nothing brick.
    expect(html).not.toContain("Not on its own");
    expect(html).not.toContain("text-amber");
    expect(html).not.toContain("text-brick");
  });

  it("draws the operator floor, with the sequence tagged and the variable named", () => {
    const html = draw(policy({ ways: [THEN_CODE, GOOGLE], permitted: [THEN_CODE, GOOGLE] }));

    expect(html).toContain('data-testid="pane-signin-floor"');
    expect(html).toContain("Not on its own");
    expect(html).toContain("Then a code");
    expect(html).toContain("Then an eight-digit code, emailed to the address on the account.");
    expect(html).toContain("This deployment will not accept a password on its own.");
    expect(html).toContain(
      "It has to be followed by a code, or replaced by Google. Set in the environment, and changed where it is set.",
    );
    expect(html).not.toContain("Password alone was safe when");
  });

  it("draws a hosted tenant's, saying a code always follows", () => {
    const html = draw(
      policy({ ways: [THEN_CODE, GOOGLE], permitted: [THEN_CODE, GOOGLE] }),
      "hosted",
    );

    expect(html).toContain('data-testid="pane-signin-hosted"');
    expect(html).toContain(
      "Firetower Cloud always asks for a code after a password. A password reset changes the password only — the next sign-in still takes a code.",
    );
    // The operator is us, so there is nobody to send them to.
    expect(html).not.toContain("Set in the environment");
    expect(html).not.toContain("Not on its own");
  });

  /**
   * **One row for the password and whatever follows it, and no code row.**
   *
   * Two rows would read as two doors, and an *Emailed code* row would say a
   * code is an independent way in — which on neither deployment shape is
   * true. This is the assertion that fails if somebody re-adds one.
   */
  it("never draws a code as a way in of its own", () => {
    for (const deployment of ["self-hosted", "hosted"]) {
      for (const ways of [[PASSWORD], [THEN_CODE], [THEN_CODE, GOOGLE]]) {
        const html = draw(policy({ ways }), deployment);
        expect(html).toContain("Each row is a sequence, not a method.");
        expect(html).not.toContain(">Emailed code<");
        expect(html).not.toContain("Eight digits, sent to the address on the account.");
      }
    }
  });

  /** Drawn, and said to be coming rather than hidden. */
  it("lists the providers and says which one ships", () => {
    const html = draw(policy({ ways: [PASSWORD] }));
    expect(html).toContain("Google");
    expect(html).toContain("One step. No code after it.");
    expect(html).toContain("Second slice");
    expect(html).toContain("Microsoft");
    expect(html).toContain("Drawn, and not in v1. Google is the provider that ships.");
    expect(html).toContain("Not in v1");
  });

  /** A read that has not landed is not an answer. The pane says so rather
   *  than drawing a policy it has not read. */
  it("draws no policy it has not read", () => {
    const html = draw(undefined);
    expect(html).not.toContain('data-testid="pane-signin-self"');
    expect(html).not.toContain("Alone");
  });
});
