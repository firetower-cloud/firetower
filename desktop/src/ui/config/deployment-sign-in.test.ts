/**
 * Every way in the server can report has words on this pane.
 *
 * `Deployment` draws `SIGN_IN[m]?.label ?? m`, so a mode with no entry
 * renders as the **raw wire token** — `password+code` — with an em dash
 * where its meaning should be. That is not a crash and no other test
 * notices it; it is just a pane that has quietly stopped explaining the
 * thing it exists to explain.
 *
 * It had already happened. `password+code` shipped with codes and was never
 * given an entry, and `code+password` would have landed beside it: two
 * near-identical tokens, side by side, neither explained.
 *
 * ## Why the list is read out of the Rust
 *
 * Writing the modes down here would be a second list to keep in step with
 * `Way::EVERY`, which is the shape this would be guarding against. The wire
 * names are `#[serde(rename = "…")]` on `Way`, so they are read from there —
 * the same thing `signin-copy-port.test.ts` does with `WRONG` and `DIGITS`,
 * and for the same reason.
 *
 * `proxy` and `open` are added here because they are not `Way`s: they are
 * `SignIn::modes`'s two extra answers, appended by that function, and the
 * module documentation in `auth/policy.rs` is explicit that neither is a way
 * in. They are modes this pane can be shown all the same.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { SIGN_IN } from "~/ui/config/Deployment";

const POLICY = new URL("../../../../crates/ft-server/src/auth/policy.rs", import.meta.url);

describe("the ways this pane can be shown", () => {
  const ways = [...readFileSync(POLICY, "utf8").matchAll(/#\[serde\(rename = "([^"]+)"\)\]/g)].map(
    (m) => m[1],
  );

  /* The control: a regex that matched nothing would make the loop below run
     zero times and pass, which is the shape of a check that cannot fail. */
  it("reads the wire names off the Rust", () => {
    expect(ways).toContain("password");
    expect(ways).toContain("password+code");
    expect(ways).toContain("code+password");
    expect(ways.length).toBeGreaterThanOrEqual(4);
  });

  it.each([...new Set([...ways, "proxy", "open"])])("%s has a label and a sentence", (mode) => {
    const said = SIGN_IN[mode];
    expect(said, `${mode} would be drawn as a raw token with no meaning beside it`).toBeTruthy();
    expect(said.label).toBeTruthy();
    expect(said.says).toBeTruthy();
    // And the label is not the token itself, which would be the fallback
    // wearing an entry.
    expect(said.label).not.toBe(mode);
  });

  /**
   * The two code ways are the pair somebody meets cold, so they are held to
   * being told apart: different labels, and the one that only an invited
   * account can walk says so.
   */
  it("tells the two code ways apart", () => {
    expect(SIGN_IN["password+code"].label).not.toBe(SIGN_IN["code+password"].label);
    expect(SIGN_IN["code+password"].says).toContain("cannot use it");
  });
});
