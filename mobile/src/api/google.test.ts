/**
 * What the browser hands back, and what the sequencer makes of it.
 *
 * **The one part of the Google round trip a test can hold.** Opening a
 * system browser and waiting for a navigation is the act this suite cannot
 * perform — there is no renderer here and no browser anywhere — so
 * `google.ts` is split exactly at that line: [`throughTheBrowser`] does the
 * thing that cannot be tested and nothing else, and [`cameBackWith`] is a
 * pure function over the string it came back with.
 *
 * These cases are driven all the way through `landedFromGoogle`, which is
 * the sequencer both clients share. What is asserted is the **door**, not
 * the intermediate string: a helper that produced a plausible search string
 * the sequencer then read as nothing would pass a test of the string and
 * leave a button that silently does nothing.
 */
import { describe, expect, it } from "vitest";
import { cameBackWith, APP_LANDING } from "./google";
import { GOOGLE_HANDLE, GOOGLE_PROBLEM, landedFromGoogle } from "./signin";
import {
  GOOGLE_DID_NOT_SIGN_YOU_IN,
  GOOGLE_DOMAIN_NOT_ACCEPTED,
  GOOGLE_SIGNIN_OVER,
} from "~/ui/signin-copy";

/** What the server's callback redirects to, as the browser hands it over. */
const landedOn = (query: string) => `${APP_LANDING}?${query}`;

describe("what the browser came back with", () => {
  it("carries a handle through to the claim", () => {
    const landed = landedFromGoogle(cameBackWith(landedOn(`${GOOGLE_HANDLE}=a1b2c3`)));
    expect(landed).toEqual({ what: "claim", handle: "a1b2c3" });
  });

  /**
   * The server's three tokens, each becoming its own sentence.
   *
   * A token rather than prose because the value travels in a URL; the
   * mapping is the sequencer's and this is what says the phone reaches it.
   */
  it.each([
    ["refused", GOOGLE_DID_NOT_SIGN_YOU_IN],
    ["expired", GOOGLE_SIGNIN_OVER],
    ["domain", GOOGLE_DOMAIN_NOT_ACCEPTED],
  ])("turns %s into the door that says so", (token, said) => {
    const landed = landedFromGoogle(cameBackWith(landedOn(`${GOOGLE_PROBLEM}=${token}`)));
    expect(landed).toEqual({ what: "problem", door: { at: "door", said } });
  });

  /**
   * **A navigation that matched our scheme and carried nothing is a
   * refusal, not silence.**
   *
   * This is the case the helper exists for. Without it `landedFromGoogle`
   * answers `nothing`, the screen has no door to move to, and the button
   * goes quiet after a full trip out to Google and back — which is
   * indistinguishable from a broken build to the person holding the phone.
   *
   * Each of these is a real shape: a bare landing, a trailing `?`, and a
   * parameter that arrived empty.
   */
  it.each([
    ["a bare landing", APP_LANDING],
    ["an empty query", `${APP_LANDING}?`],
    ["a parameter with no value", landedOn(`${GOOGLE_PROBLEM}=`)],
    ["a parameter this build has never heard of", landedOn("somethingElse=1")],
  ])("says the thing that offers the other way in: %s", (_what, url) => {
    expect(landedFromGoogle(cameBackWith(url))).toEqual({
      what: "problem",
      door: { at: "door", said: GOOGLE_DID_NOT_SIGN_YOU_IN },
    });
  });

  /**
   * The control on every case above.
   *
   * A `cameBackWith` that answered `?ftGoogleProblem=refused` to everything
   * satisfies the four cases directly above it and would throw away every
   * successful sign-in. The handle case at the top is what separates them,
   * and this says so in one assertion rather than leaving it implied.
   */
  it("does not answer refused to a round trip that worked", () => {
    expect(cameBackWith(landedOn(`${GOOGLE_HANDLE}=a1b2c3`))).toBe(`?${GOOGLE_HANDLE}=a1b2c3`);
    expect(cameBackWith(landedOn(`${GOOGLE_HANDLE}=a1b2c3`))).not.toContain(GOOGLE_PROBLEM);
  });

  /**
   * A handle is read off the query and not off the path.
   *
   * `firetower://auth/google/callback` has a host and a path that no `URL`
   * implementation on this platform is obliged to understand, which is why
   * this splits on the first `?` rather than parsing. The bait is a path
   * that contains the parameter's name.
   */
  it("reads the query and not the rest of the URL", () => {
    expect(
      landedFromGoogle(cameBackWith(`firetower://auth/${GOOGLE_HANDLE}/callback?${GOOGLE_HANDLE}=real`)),
    ).toEqual({ what: "claim", handle: "real" });
  });
});
