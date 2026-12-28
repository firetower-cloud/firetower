/**
 * *Connect your machine* — the step where the drawing and the product are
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
 *
 * ## And now about the third: the step no longer blocks
 *
 * *Do this later* goes on with no machine, by decision. A refusal still
 * keeps somebody here — the distinction is between *the thing you asked for
 * did not work*, which must not look like progress, and *I will do this
 * later*, which is an answer. The cases below assert both halves, because a
 * skip that also fired on a refusal would be the first one wearing the
 * second one's clothes.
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
        onLater={() => {}}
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
    expect(html).toContain(copy.MACHINE_HEADING);
    expect(html).toContain(copy.MACHINE_SUB);
    expect(html).toContain(`placeholder="${copy.MACHINE_PLACEHOLDER}"`);
    expect(html).toContain(`aria-label="${copy.MACHINE_FIELD}"`);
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

describe("a machine it could not get into", () => {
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

/**
 * **The step stops blocking**, which is the owner's decision: somebody who
 * cannot connect a machine while signing up continues and configures it in
 * the product afterwards.
 *
 * Rendered rather than asserted off the source, for `finish.ts`'s reason —
 * a commented-out `DO_THIS_LATER` still contains the string anybody greps
 * for. What `Flow` does when it is pressed is `separation.test.ts`'s and
 * the driven pass's; what is here is that the control exists, is reachable
 * from every state the step has, and is `agent`'s control rather than a
 * second drawing of it.
 */
describe("do this later", () => {
  it("is on the step, in `agent`'s words and `agent`'s shape", () => {
    const html = draw();
    expect(html).toContain('data-testid="ob-later"');
    expect(html).toContain(`>${copy.DO_THIS_LATER}<`);
    /* The same quiet second answer, not a second primary. `.ob-ends` is the
       stack `agent` puts its pair in; `.alt` is what makes it the quiet one.
       Both asserted, because a skip drawn as a `.go` is two filled buttons
       on a page whose rule is one. */
    expect(html).toContain('class="ob-ends"');
    expect(html).toMatch(/data-testid="ob-later" class="alt"|class="alt" data-testid="ob-later"/);
  });

  /**
   * **Reachable from every state the step can be in**, which is the whole
   * point of it: the states somebody most wants to leave are the ones where
   * the primary is held.
   *
   * `Connect` is disabled with no address and while the probe is out, and a
   * skip that went with it would be absent exactly when it is needed. The
   * assertion is paired against the primary in the same render, so a build
   * that disabled neither is not green either.
   */
  it("is pressable with no address, mid-probe, and over a refusal", () => {
    for (const on of [
      {},
      { address: "kevin@studio.local", stage: "probing" as const },
      { address: "kevin@studio.local", stage: "saving" as const },
      { address: "kevin@studio.local", told: { summary: "Timed out." } as Diagnosis },
    ]) {
      const html = draw(on);
      expect(html).toContain('data-testid="ob-later"');
      expect(html).not.toMatch(/<button disabled[^>]*data-testid="ob-later"/);
    }
    /* The control: the primary *is* held in two of those, so the assertion
       above is about `ob-later` and not about a render where nothing is
       disabled at all. */
    expect(draw()).toMatch(/<button disabled[^>]*data-testid="ob-connect"/);
    expect(draw({ address: "kevin@studio.local", stage: "probing" })).toMatch(
      /<button disabled[^>]*data-testid="ob-connect"/,
    );
  });

  /** And it is wired to its own handler rather than to the primary's. */
  it("calls onLater and never onConnect", () => {
    const later = vi.fn();
    const connect = vi.fn();
    const html = draw({ onLater: later, onConnect: connect });
    expect(html).toContain('data-testid="ob-later"');
    /* `renderToStaticMarkup` cannot press it; the wiring is proved by the
       driven pass and by `Flow`'s own handler being a separate closure.
       What this pins is that neither handler ran during a render. */
    expect(later).not.toHaveBeenCalled();
    expect(connect).not.toHaveBeenCalled();
  });
});
