/**
 * *Connect your computer* — the step where the drawing and the product are
 * furthest apart.
 *
 * The prototype is one field and a button. The product is a public key that
 * has to be installed on the machine first, an ssh probe that can take forty
 * seconds on a cold host, a worker install and a readiness report. The
 * decision taken here is to **hand off**: do the part that needs the person,
 * then go on, and let `agent` do the waiting on a screen that has something
 * else on it.
 *
 * So the cases below are about the two things that decision makes load
 * bearing — that the key is on the screen, and that a refusal keeps somebody
 * here with the server's own words rather than taking them forward into a
 * flow with no machine in it.
 */
import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Computer } from "~/ui/onboarding/steps/Computer";
import { getSshKeyQueryKey } from "~/api/generated/hosts/hosts";
import type { Diagnosis } from "~/api/generated/model";
import * as copy from "~/ui/onboarding/onboarding-copy";

const KEY = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIKfakefakefake firetower";

vi.stubGlobal("navigator", { clipboard: { writeText: () => {} } });

/**
 * Seeded, so the key is on the screen rather than pending.
 *
 * `seeded` is a flag rather than an optional value: passing `undefined` for
 * a parameter with a default **takes the default**, so a "no key" case
 * written that way seeds one and asserts about the opposite screen. That is
 * the shape of a test that cannot fail, written and caught here.
 */
function draw(on: Partial<Parameters<typeof Computer>[0]> = {}, seeded = true) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  if (seeded) client.setQueryData(getSshKeyQueryKey(), { publicKey: KEY });
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Computer
        address=""
        onAddress={() => {}}
        onConnect={() => {}}
        stage="idle"
        told={null}
        {...on}
      />
    </QueryClientProvider>,
  ).replace(/&#x27;/g, "'");
}

describe("the step", () => {
  it("asks the prototype's question, in the prototype's words", () => {
    const html = draw();
    expect(html).toContain(copy.COMPUTER_HEADING);
    expect(html).toContain(copy.COMPUTER_SUB);
    expect(html).toContain(`placeholder="${copy.COMPUTER_PLACEHOLDER}"`);
    expect(html).toContain(`aria-label="${copy.COMPUTER_FIELD}"`);
    expect(html).toContain(`>${copy.CONNECT}<`);
  });

  /**
   * **The key is on the screen.**
   *
   * The prototype leaves it out, and without it this step is a button that
   * refuses every time: the probe cannot get in until the key is on the
   * machine. This is the assertion that stops it being quietly dropped as
   * "not in the drawing".
   */
  it("shows the key that has to be installed, in full and copyable", () => {
    const html = draw();
    expect(html).toContain(copy.GETS_IN_WITH_THIS_KEY);
    expect(html).toContain(KEY);
    expect(html).toContain('data-testid="ob-copy-key"');
    expect(html).toContain(`>${copy.COPY}<`);
  });

  /** While it is being read, it says so rather than showing an empty box. */
  it("says the key is being read before it has one", () => {
    const html = draw({}, false);
    expect(html).toContain(copy.READING_THE_KEY);
    expect(html).not.toContain(KEY);
    /* The control: with a key, the line is gone and the key is there. */
    expect(draw()).not.toContain(copy.READING_THE_KEY);
  });
});

describe("the one button", () => {
  /**
   * **Nothing is pressable until there is an address**, and the pair is the
   * test: a disabled button is also what a broken render produces.
   */
  it("is held until an address is typed", () => {
    expect(draw()).toMatch(/<button disabled[^>]*data-testid="ob-connect"/);
    expect(draw({ address: "kevin@studio.local" })).not.toMatch(
      /<button disabled[^>]*data-testid="ob-connect"/,
    );
  });

  /**
   * What somebody actually sees while the sequence runs, which is the
   * question the hand-off decision raises.
   *
   * Three states on one control, asserted together so that a build stuck in
   * any one of them fails.
   */
  it("says what it is doing, through the probe and the save", () => {
    const at = (stage: "idle" | "probing" | "saving") =>
      draw({ address: "kevin@studio.local", stage });
    expect(at("idle")).toContain(`>${copy.CONNECT}<`);
    expect(at("probing")).toContain(copy.REACHING_IT);
    expect(at("saving")).toContain(copy.ADDING_IT);
    /* And it is held while either is in flight, so a second press cannot
       make a second host. */
    expect(at("probing")).toMatch(/<button disabled[^>]*data-testid="ob-connect"/);
    expect(at("saving")).toMatch(/<button disabled[^>]*data-testid="ob-connect"/);
  });
});

describe("a computer it could not get into", () => {
  const REFUSED: Diagnosis = {
    summary: "Could not sign in to studio.local as kevin.",
    detail: "Permission denied (publickey).",
    remedy: "Add the key above to ~/.ssh/authorized_keys for that account.",
  } as Diagnosis;

  /**
   * **The server's sentence, its detail and its remedy — all three.**
   *
   * `probe_host` writes them. A client with its own wording for *could not
   * reach it* would be a second answer to a question the server has already
   * answered, and the remedy is the half somebody actually needs.
   */
  it("shows what the server said, and keeps them here", () => {
    const html = draw({ address: "kevin@studio.local", told: REFUSED });
    expect(html).toContain(REFUSED.summary);
    expect(html).toContain(REFUSED.detail);
    expect(html).toContain(REFUSED.remedy);
    expect(html).toContain('data-testid="ob-told"');
    /* Still on this step, with the key still there to fix it with. */
    expect(html).toContain(copy.GETS_IN_WITH_THIS_KEY);
    expect(html).toContain('data-testid="ob-connect"');
  });

  /** And nothing is said where nothing went wrong. */
  it("says nothing at all when there is nothing to say", () => {
    expect(draw({ address: "kevin@studio.local" })).not.toContain('data-testid="ob-told"');
  });

  /** A diagnosis with only a summary draws only a summary. */
  it("draws only the parts the server sent", () => {
    const bare = draw({ told: { summary: "Timed out." } as Diagnosis });
    expect(bare).toContain("Timed out.");
    expect(bare).toContain('data-testid="ob-told"');
  });
});
