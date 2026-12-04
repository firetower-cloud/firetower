/**
 * **The client computes no ordering of its own, and this is what keeps it
 * that way.**
 *
 * Three client-side mirrors of server rules have been removed from this
 * feature: the hard-coded engine list behind `switchable`, the seeded
 * default for a new workspace, and `rankOrder` — a second implementation of
 * `ft_core::switching::key()`. Only the first stayed gone, and only because
 * something asserted it must.
 *
 * `rankOrder` is the one that mattered most. QA put a fresh plan at 41%
 * beside one with no reading at all: the menu drew the fresh one
 * `data-next="true"` and the sweep took the other. A menu is where somebody
 * looks to find out what will happen, so a ranking it worked out for itself
 * is a promise the server never agreed to.
 *
 * The chain comes from `accounts::ranked_chain` — the same call the sweep
 * picks its target from, with `the_chain_the_menu_reads_is_the_one_the_sweep
 * _takes` asserting the two agree. What is left to check on this side is
 * that nothing here second-guesses it.
 */
import { readFileSync, readdirSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { chainExcluded, chainTargets, rowFor } from "./rules";
import type { RankedPlan } from "~/api/generated/model";

/** Every file that draws or decides anything about plans. */
const SURFACES = [
  "rules.ts",
  "PlanMenu.tsx",
  "PlanControl.tsx",
  "NewPlanControl.tsx",
  "PlanRow.tsx",
  "SelectionSheet.tsx",
  "../RunPicker.tsx",
  "../ControlOptions.tsx",
  "../AgentPicker.tsx",
];

const source = (where: string) => readFileSync(new URL(where, import.meta.url), "utf8");

describe("no surface ranks plans for itself", () => {
  /* The names the mirror went by. A reader reaching for one of these is
     reaching for the thing that was deleted. */
  it.each(["rankOrder", "smartOrder", "manualOrder"])("does not bring back %s", (gone) => {
    for (const where of SURFACES) {
      expect(source(where), `${where} mentions ${gone}`).not.toContain(gone);
    }
  });

  /**
   * The shape, not just the names.
   *
   * A ranking is a comparator, and a new one would arrive as a `.sort(`.
   * There are three legitimate sorts in these files and none of them chooses
   * between plans: two order a single plan's own windows, and one picks the
   * earliest reset to say when something comes back. Each carries
   * `NOT A RANKING:` saying which, so a fourth has to be argued for in a
   * comment before it can be written.
   */
  it("sorts nothing without saying why it is not a ranking", () => {
    for (const where of SURFACES) {
      const lines = source(where).split("\n");
      lines.forEach((line, i) => {
        if (!line.includes(".sort(")) return;
        const around = lines.slice(Math.max(0, i - 6), i + 1).join("\n");
        expect(around, `${where}:${i + 1} sorts without a NOT A RANKING note`).toContain(
          "NOT A RANKING:",
        );
      });
    }
  });

  /* `position` counts from nought and the menu adds one for the eye. A
     client that renumbered from its own index would silently disagree with
     the server the moment a row was filtered. */
  it("never renumbers the chain from its own index", () => {
    expect(source("PlanMenu.tsx")).toContain("row.position ?? 0) + 1");
    expect(source("PlanMenu.tsx")).not.toContain("position={i + 1}");
  });
});

/* ── what the three readers do, which is read ─────────────────────────── */

const CHAIN: RankedPlan[] = [
  { accountId: "a", position: 0, next: false },
  /* **`next` is not always position nought.** A plan already tried this
     episode keeps its place in the list and is skipped as the target. */
  { accountId: "b", position: 1, next: true },
  { accountId: "spent", next: false, excluded: "blocked" },
  { accountId: "kimi", next: false, excluded: "no-signal" },
];

describe("reading the chain", () => {
  it("keeps the server's order, untouched", () => {
    expect(chainTargets(CHAIN).map((r) => r.accountId)).toEqual(["a", "b"]);
    expect(chainExcluded(CHAIN).map((r) => r.accountId)).toEqual(["spent", "kimi"]);
  });

  it("takes next from the chain, not from the first row", () => {
    expect(chainTargets(CHAIN).find((r) => r.next)?.accountId).toBe("b");
    expect(chainTargets(CHAIN)[0]!.accountId).toBe("a");
  });

  /* Excluded plans sit below the rule, which is why they have no number —
     last in a ranked list still reads as a candidate and below a rule does
     not. Synthesising one would put them back in the running. */
  it("leaves an excluded row without a position", () => {
    for (const row of chainExcluded(CHAIN)) expect(row.position ?? null).toBe(null);
  });

  it("carries the server's two words for why straight onto the row", () => {
    expect(rowFor(CHAIN, "spent")?.excluded).toBe("blocked");
    expect(rowFor(CHAIN, "kimi")?.excluded).toBe("no-signal");
  });

  it("says nothing about a plan the chain does not mention", () => {
    expect(rowFor(CHAIN, "unknown")).toBeUndefined();
  });
});
