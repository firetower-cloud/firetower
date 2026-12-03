/**
 * Which plans this can use — the boundary, and the consent that sets it.
 *
 * The scenario: a freelancer with three subscriptions per client, where work
 * for one must never land on the other's plan. Two things make that safe, and
 * both are asserted here — a tick takes effect immediately, so what is on
 * screen is what is in force; and nothing outside the ticks is reached for,
 * which the sheet says once.
 */
import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { Limit } from "~/api/generated/model";
import type { SavedSelection } from "~/api/limit-policy";
import { SelectionSheet } from "./SelectionSheet";
import { toggled, type Plan } from "./rules";

const NOW = Date.now();
const limit = (over: Partial<Limit> & { scope: string }): Limit => ({
  status: "allowed",
  resetsAt: Math.round(NOW / 1000) + 3600,
  usedPercent: null,
  observedAt: new Date(NOW - 4 * 60_000).toISOString(),
  ...over,
});

const plan = (id: string, name: string, kind: string, used = 40): Plan =>
  ({
    id,
    name,
    kind,
    mode: "Subscription",
    enabled: true,
    state: "connected",
    credentialSet: true,
    isDefault: false,
    revision: 1,
    limits: [limit({ scope: "five_hour", usedPercent: used })],
  }) as unknown as Plan;

/** The freelancer's six: three for Acme, three for Northwind. */
const ACME = [
  plan("a1", "Acme — Claude", "ClaudeCode", 63),
  plan("a2", "Acme — Claude (build)", "ClaudeCode", 12),
  plan("a3", "Acme — Codex", "Codex", 81),
];
const NORTHWIND = [
  plan("b1", "Northwind — Claude", "ClaudeCode", 4),
  plan("b2", "Northwind — Kimi", "KimiCode", 47),
  plan("b3", "Northwind — Cursor", "CursorAgent"),
];
const ALL = [...ACME, ...NORTHWIND];
const SAVED: SavedSelection[] = [
  { id: "acme", name: "Acme", accountIds: ["a1", "a2", "a3"] },
  { id: "northwind", name: "Northwind", accountIds: ["b1", "b2", "b3"] },
];

const noop = () => {};

function draw({
  accounts = ALL,
  selection = ["a1", "a2", "a3"],
  selections = SAVED,
  onTick = noop,
  onSave = noop,
  onUseSaved = noop,
}: {
  accounts?: Plan[];
  selection?: string[];
  selections?: SavedSelection[];
  onTick?: (ids: string[]) => void;
  onSave?: (name: string) => void;
  onUseSaved?: (ids: string[]) => void;
} = {}) {
  return renderToStaticMarkup(
    <SelectionSheet
      accounts={accounts}
      selection={selection}
      selections={selections}
      onClose={noop}
      onTick={onTick}
      onSave={onSave}
      onUseSaved={onUseSaved}
    />,
  );
}

describe("the sheet", () => {
  it("is named for the relationship, because the concept has no noun", () => {
    const html = draw();
    expect(html).toContain('data-testid="selection-sheet"');
    expect(html).toContain("Which plans this can use");
    // Pool, group, set and scope were all tried and all rejected.
    expect(html).not.toMatch(/\bpool\b|\bscope\b/i);
  });

  /* Said once. It is the whole reason the ticks can be the consent: the
     decision was made here, in advance, so Smart may move without asking. */
  it("says what ticking means, once", () => {
    const html = draw();
    expect(html.match(/Only ticked plans are used, including when they all run out\./g)).toHaveLength(1);
  });

  it("offers every connected plan, not only the ticked ones", () => {
    const html = draw({ selection: ["a1"] });
    for (const a of ALL) expect(html).toContain(`data-testid="selection-plan-${a.id}"`);
  });

  it("groups them by provider, which is how somebody holds them", () => {
    const html = draw();
    expect(html).toContain("Claude Code");
    expect(html).toContain("Codex");
    expect(html).toContain("Kimi Code");
    expect(html).toContain("Cursor Agent");
  });

  it("counts what is ticked", () => {
    expect(draw({ selection: ["a1", "a2"] })).toContain("2 of 6 ticked");
  });
});

describe("ticking", () => {
  /**
   * No save step for the ticks themselves.
   *
   * `toggled` is the whole of what a tick does — there is no draft in the
   * sheet to diverge from what the server holds, so its answer is what goes
   * over the wire and is in force a moment later. A staged edit would be a
   * second state to be wrong about, on the one setting that decides whose
   * money gets spent.
   */
  it("adds and removes a plan, and that is the whole of it", () => {
    expect(toggled(["a1"], "a2")).toEqual(["a1", "a2"]);
    expect(toggled(["a1", "a2"], "a1")).toEqual(["a2"]);
    expect(toggled([], "a1")).toEqual(["a1"]);
    // Emptying it completely is a state somebody may be in, not one to refuse.
    expect(toggled(["a1"], "a1")).toEqual([]);
  });

  it("holds no draft of its own: what is ticked is what was passed in", () => {
    const onTick = vi.fn();
    const html = draw({ selection: ["a1"], onTick });
    expect(html).toMatch(/data-testid="selection-plan-a1"[\s\S]*?lucide-check/);
    // One button saves anything at all, and it is not the ticks.
    expect(html.match(/data-testid="selection-save"/g)).toHaveLength(1);
    expect(onTick).not.toHaveBeenCalled();
  });

  it("ticks what is in force and nothing else", () => {
    const html = draw({ selection: ["a1", "a3"] });
    // The tick column is drawn on every row; only the ticked ones carry a mark.
    const ticked = html.match(/<span class="tick">/g) ?? [];
    expect(ticked).toHaveLength(6);
    expect(html.match(/lucide-check/g) ?? []).toHaveLength(2);
  });
});

describe("naming a selection", () => {
  it("is optional — the field may be left empty", () => {
    const html = draw();
    expect(html).toContain('data-testid="selection-name-field"');
    expect(html).toContain('placeholder="the client or the project"');
    expect(html).toContain('aria-label="Name"');
    // Nothing marks it required, and the button is not disabled for want of it.
    expect(html).not.toContain("required");
    expect(html).not.toMatch(/data-testid="selection-save"[^>]*disabled/);
  });

  it("offers the sets that have been named, and the one that never is", () => {
    const html = draw();
    expect(html).toContain('data-testid="selection-name-acme"');
    expect(html).toContain('data-testid="selection-name-northwind"');
    expect(html).toContain('data-testid="selection-name-all"');
    expect(html).toContain("All plans");
  });

  it("marks the saved set that is in force", () => {
    const html = draw({ selection: ["a1", "a2", "a3"] });
    expect(html).toMatch(/aria-pressed="true"[^>]*data-testid="selection-name-acme"/);
    expect(html).toMatch(/aria-pressed="false"[^>]*data-testid="selection-name-northwind"/);
  });

  it("marks All plans when everything is ticked", () => {
    const html = draw({ selection: ALL.map((a) => a.id) });
    expect(html).toMatch(/aria-pressed="true"[^>]*data-testid="selection-name-all"/);
  });

  /**
   * Somebody with one selection never meets the concept.
   *
   * Nothing about saved selections reaches the composer bar, and with none
   * saved the sheet is a list of plans and a tick each.
   */
  it("says nothing about saved sets to somebody who has none", () => {
    const html = draw({ selections: [] });
    expect(html).not.toContain('data-testid="selection-name-acme"');
    expect(html).toContain('data-testid="selection-plan-a1"');
  });
});

describe("with nothing ticked", () => {
  it("says work cannot start, where it can be undone", () => {
    const html = draw({ selection: [] });
    expect(html).toContain("No plan ticked · Work cannot start until one is.");
  });

  /* An empty selection is a valid state to be *in* — it is how the boundary
     is emptied — and a pointless one to remember under a name. */
  it("has nothing worth saving", () => {
    expect(draw({ selection: [] })).toMatch(/disabled=""[^>]*data-testid="selection-save"/);
  });

  it("still offers every plan, so it can be undone in one press", () => {
    const html = draw({ selection: [] });
    for (const a of ALL) expect(html).toContain(`data-testid="selection-plan-${a.id}"`);
  });
});

/**
 * The case the feature is weakest on, drawn rather than explained.
 *
 * Northwind's three plans are one Claude, one Kimi and one Cursor. Two of the
 * three can never be a switch target, so a selection the count calls three
 * plans has a chain of one — and the rows say why on themselves rather than
 * leaving somebody to do the arithmetic.
 */
describe("a client whose plans mostly cannot be switched to", () => {
  it("says so on the rows", () => {
    const html = draw({ accounts: NORTHWIND, selection: ["b1", "b2", "b3"] });
    expect(html).toMatch(/data-testid="selection-plan-b2"[^>]*data-excluded="no-signal"/);
    expect(html).toMatch(/data-testid="selection-plan-b3"[^>]*data-excluded="no-signal"/);
    expect(html).toContain("Kimi Code never reports running out");
    expect(html).toContain("Cursor Agent never reports running out");
  });

  it("keeps them tickable, because work still runs on them", () => {
    const html = draw({ accounts: NORTHWIND, selection: ["b1"] });
    expect(html).toMatch(/role="button"[^>]*data-testid="selection-plan-b2"/);
    expect(html).toMatch(/role="button"[^>]*data-testid="selection-plan-b3"/);
  });
});
