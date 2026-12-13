/**
 * The transcript consults the relay parser, and does it for the right turn.
 *
 * `relays` being correct is `api/relay.test.ts`'s question. This is the other
 * half, and it is the half the defect was: the parser can be perfect and
 * imported and still govern nothing, which is how a hand-back came to draw as
 * a card from you with `⟦ft:handback:…⟧` as its first line. The phone had no
 * parser at all; the shape this guards against is the next version of that —
 * a `UserMessage` branch that goes straight to `Said`.
 *
 * **A rule rather than a test, because no test can enter this region.**
 * `vitest.config.ts` includes `src/**` + `*.test.ts` only and stubs
 * `react-native` out, so there is no renderer here to ask and a `.test.tsx`
 * would not be collected. `AGENTS.md` names this case: *a test checks what
 * runs; a rule checks what exists*. The desk asks its own version of the
 * question by rendering — `agent-marks.test.tsx` — which is the right answer
 * there and an unavailable one here.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const TRANSCRIPT = new URL("./Transcript.tsx", import.meta.url);
const source = readFileSync(TRANSCRIPT, "utf8");

/** The body of `Line`'s `case "UserMessage"`, up to the next `case`. */
const branch = source.match(/case "UserMessage": \{([\s\S]*?)\n    case /)?.[1];

describe("the transcript draws a relayed turn as a card from the other agent", () => {
  /* The control. Every assertion below is about the contents of one branch,
     and a regex that stopped matching it would make all of them vacuous —
     `undefined` contains nothing, and `expect(…).not.toContain` passes on it. */
  it("finds the branch it is about", () => {
    expect(branch, "`Line` has no `case \"UserMessage\": {` block").toBeTruthy();
    expect(branch).toContain("return");
  });

  it("asks the parser before it draws anything", () => {
    expect(branch).toContain("relays(item.text)");
  });

  it("draws the relay card, and does not fall through to your own bubble first", () => {
    const toCard = branch!.indexOf("<Relayed");
    const toSaid = branch!.indexOf("<Said");
    expect(toCard, "nothing in the branch draws `Relayed`").toBeGreaterThan(-1);
    expect(toSaid, "the branch no longer draws `Said` at all").toBeGreaterThan(-1);
    // Order is the property: `Said` stays, as the answer for a turn somebody
    // actually typed, but it must come after the relayed one has been ruled out.
    expect(toCard).toBeLessThan(toSaid);
  });

  it("gives the card a way into the other workspace", () => {
    // The name on the card is the only route to the child's own conversation
    // from here, and a card drawn without the callback is a dead label.
    expect(branch).toContain("onOpenSession={onOpenSession}");
    expect(source).toContain("onOpenSession(relay.id)");
  });

  it("draws one card per relay, because a turn can carry several", () => {
    // A lead mid-turn when several children reported gets them joined into one
    // user turn. Drawing only `relayed[0]` would silently lose the rest.
    expect(branch).toMatch(/relayed\.map\(/);
  });
});
