/**
 * **A surface must not write back less than it showed.**
 *
 * Three instances of one pattern, two of them shipped as defects and found
 * by QA on the running stack. The Manual list wrote the rows it rendered and
 * dropped the plan in use. The new-workspace bar wrote the one field that
 * moved and dropped the entire selection, so the next workspace started with
 * nothing ticked and could not run work. The selection sheet got it right,
 * and got it right structurally — `toggled()` derives from the stored array
 * rather than from the rows.
 *
 * None of it was visible to a static render. Each is a defect of the **round
 * trip**: read, change, write, read back. So this tests round trips, with a
 * stand-in for the server's own merge.
 */
import { describe, expect, it } from "vitest";
import { consistent, NO_POLICY, type LimitPolicy } from "~/api/limit-policy";
import type { PolicyEdit } from "~/api/generated/model";

/**
 * The server's merge, mirrored from `Limits::remember_default`.
 *
 * `base` is what it merges *into*, which is the point: for the new-workspace
 * bar that is the **remembered** default, while the bar is showing the
 * **resolved** one. With nothing remembered the two differ by everything.
 */
function serverMerge(base: LimitPolicy, edit: PolicyEdit): LimitPolicy {
  const selection = edit.selection ?? base.selection;
  const order = edit.order ?? base.order;
  /* `check(&selection, &order)` — the order sorts the boundary and is never a
     way past it, so this write would be refused outright. */
  for (const id of order) {
    if (!selection.includes(id)) throw new Error("OrderOutsideSelection");
  }
  return { ...base, mode: edit.mode ?? base.mode, selection, order };
}

/** Four plans this person can spend, none of them remembered yet. */
const SPENDABLE = ["a", "b", "c", "d"];
/** What `/limit-policy/new-workspace` answers: Smart over all four. */
const RESOLVED: LimitPolicy = { ...NO_POLICY, selection: SPENDABLE };
/** What the server merges into: nothing has been remembered. */
const REMEMBERED: LimitPolicy = NO_POLICY;

describe("changing the mode on the new-workspace bar", () => {
  /* The report. One click and the next workspace cannot run work at all. */
  it("does not wipe the selection it is showing", () => {
    const after = serverMerge(REMEMBERED, consistent(RESOLVED, { mode: "manual" }));
    expect(after.selection).toEqual(SPENDABLE);
    expect(after.mode).toBe("manual");
  });

  it("would have wiped it as a bare fragment, which is why this exists", () => {
    // The control. Without it the test above could pass against a merge that
    // happened to preserve everything, and prove nothing.
    expect(serverMerge(REMEMBERED, { mode: "manual" }).selection).toEqual([]);
  });

  /* The round trip QA named: read resolved, change mode, write, read back. */
  it("round-trips the same plans", () => {
    let stored = REMEMBERED;
    let showing = RESOLVED;
    for (const mode of ["manual", "ask", "smart"] as const) {
      stored = serverMerge(stored, consistent(showing, { mode }));
      /* After a write there *is* a remembered row, so `seed_for` returns it
         verbatim — what is shown next is what was just stored. */
      showing = stored;
      expect(showing.selection).toEqual(SPENDABLE);
    }
    expect(showing.mode).toBe("smart");
  });

  it("keeps the order it is showing too", () => {
    const showing = { ...RESOLVED, mode: "manual" as const, order: ["b", "a"] };
    expect(serverMerge(REMEMBERED, consistent(showing, { mode: "ask" })).order).toEqual(["b", "a"]);
  });
});

describe("unticking a plan that is in the order", () => {
  const showing: LimitPolicy = {
    ...NO_POLICY,
    mode: "manual",
    selection: ["a", "b", "c"],
    order: ["a", "b", "c"],
  };

  /* The second instance, in the workspace's own sheet: the server checks the
     *merged* pair, so a selection write that leaves the order behind names a
     plan outside the boundary and is refused — the untick simply fails. */
  it("narrows the order with it, rather than being refused", () => {
    const after = serverMerge(showing, consistent(showing, { selection: ["a", "c"] }));
    expect(after.selection).toEqual(["a", "c"]);
    expect(after.order).toEqual(["a", "c"]);
  });

  it("would have been refused as a bare fragment", () => {
    expect(() => serverMerge(showing, { selection: ["a", "c"] })).toThrow("OrderOutsideSelection");
  });

  it("survives emptying the selection completely", () => {
    const after = serverMerge(showing, consistent(showing, { selection: [] }));
    expect(after.selection).toEqual([]);
    expect(after.order).toEqual([]);
  });
});

describe("what a consistent edit states", () => {
  const showing: LimitPolicy = {
    ...NO_POLICY,
    mode: "manual",
    selection: ["a", "b"],
    order: ["a", "b"],
  };

  it("always carries the selection and the order together", () => {
    const edit = consistent(showing, { mode: "smart" });
    expect(edit).toEqual({ mode: "smart", selection: ["a", "b"], order: ["a", "b"] });
  });

  /* `mode` is genuinely independent, so a surface changing a selection does
     not also assert a mode and revert somebody else's change to it. */
  it("leaves the mode out when the mode is not what moved", () => {
    expect(consistent(showing, { selection: ["a"] })).not.toHaveProperty("mode");
  });

  it("carries anything else the change named, untouched", () => {
    const edit = consistent(showing, { selections: [{ name: "Acme", accountIds: ["a"] }] });
    expect(edit.selections).toEqual([{ name: "Acme", accountIds: ["a"] }]);
    expect(edit.selection).toEqual(["a", "b"]);
  });
});
