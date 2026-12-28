/**
 * What the chrome says about what has been answered, as two tables.
 *
 * Both derivations are pure, so both can be asserted over the whole flow at
 * once — which is the only shape that catches a row appearing a step late or
 * a fact that stopped appearing at all. A single `expect(rows).toHaveLength(2)`
 * at one step is true of a great many wrong implementations.
 */
import { describe, expect, it, vi } from "vitest";
import { carried, factsFor, saidSoFar, NOTHING, type Answers } from "~/ui/onboarding/answers";
import { HELD, heldFrom, leaveForTheProvider } from "~/ui/purchase";
import { ORDER_CLOUD, ORDER_OWN, orderFor, type Step } from "~/ui/onboarding/steps";
import * as copy from "~/ui/onboarding/onboarding-copy";

/**
 * Somebody who answered every step.
 *
 * **Two repositories, not one.** The step takes a selection now, and a
 * fixture holding one slug cannot tell *the first of the list* from *all of
 * it* — the row and the facts line both join what they are given, and a
 * one-element join is the element.
 */
const EVERYTHING: Answers = {
  own: false,
  size: "Small",
  shape: "small-2x4",
  org: "Kevin's Firetower",
  agent: copy.CLAUDE_CODE,
  agentKind: "claude-code",
  accountId: "acc_1",
  repos: ["firetower-cloud/firetower", "firetower-cloud/website"],
  repoIds: ["r_1", "r_2"],
  noCode: false,
  address: "",
  hostId: "",
  seats: 1,
  orgId: "",
  up: false,
};

const rowsAt = (step: Step, a: Answers = EVERYTHING) =>
  saidSoFar(step, a, orderFor(a.own)).map((r) => `${r.step}: ${r.text}`);

describe("the collapsed rows", () => {
  /**
   * The whole walk, in one assertion.
   *
   * Each step shows every answer behind it and none of the ones in front.
   * A row that arrives a step late or early moves two rows of this table,
   * which is what makes it worth writing as a table.
   */
  it("shows every answer behind the live step and none in front of it", () => {
    expect(Object.fromEntries(ORDER_CLOUD.map((s) => [s, rowsAt(s)]))).toEqual({
      sign: [],
      where: [],
      pay: ["where: Small machine"],
      agent: ["where: Small machine", "pay: Kevin's Firetower"],
      code: ["where: Small machine", "pay: Kevin's Firetower", "agent: Claude Code"],
      ready: [
        "where: Small machine",
        "pay: Kevin's Firetower",
        "agent: Claude Code",
        /* **Both of them, named.** The row is the answer echoed back, so a
           selection of two is two slugs rather than a count of them. */
        "code: firetower-cloud/firetower, firetower-cloud/website",
      ],
    });
  });

  /** And `task` is not a step any of them can be behind. */
  it("has no row for the step that asked for a job", () => {
    for (const step of ORDER_OWN) {
      expect(rowsAt(step).join()).not.toContain("task:");
    }
  });

  /** The seven-step order shows the same rows, with the machine step in it. */
  it("walks the own-machine order too", () => {
    const own: Answers = { ...EVERYTHING, own: true, size: "", shape: "" };
    /* `pay` is behind `computer` in this order — the machine step is
       inserted *after* paying — so its row is there too. */
    expect(rowsAt("computer", own)).toEqual([
      `where: ${copy.MY_OWN_MACHINE}`,
      "pay: Kevin's Firetower",
    ]);
    expect(rowsAt("ready", own)).toContain(`where: ${copy.MY_OWN_MACHINE}`);
    /**
     * And never the rented machine's row, which is the other branch.
     *
     * **Asked of `machineChosen` rather than of the word *machine*.** It
     * read `not.toContain("machine")`, which agreed with the question only
     * while the own path said *computer*: both options are machines now, so
     * the word is in the row that is supposed to be there and the proxy
     * started failing on the state it was written to pass.
     *
     * What it means is *the rented branch did not run*, and the rented
     * branch's row is `machineChosen(size)`. Asserted against the row this
     * person would have had on the other path, with a size to name so the
     * string is not empty.
     */
    const rented = copy.machineChosen("Small");
    expect(rowsAt("ready", { ...own, size: "Small" }).join()).not.toContain(rented);
    /* The control: the rented path does draw it, so the assertion above is
       about the branch and not about a string nothing ever produces. */
    expect(rowsAt("ready").join()).toContain(rented);
  });

  /**
   * **A step that was skipped leaves no row.**
   *
   * *Do this later* at `agent` is a real answer and the thing it answers is
   * *nothing yet*. A row saying so would be the interface narrating itself,
   * and there would be nothing to change back to.
   *
   * Paired with the positive in the same test, because *no rows* is also
   * what a deleted function returns.
   */
  it("leaves nothing behind for a step that was skipped", () => {
    const skipped: Answers = { ...EVERYTHING, agent: "" };
    const rows = rowsAt("ready", skipped);
    expect(rows.some((r) => r.startsWith("agent:"))).toBe(false);
    /* The control: the ones that *were* answered are still there. */
    expect(rows).toContain("where: Small machine");
    expect(rows).toContain("pay: Kevin's Firetower");
    /* And with everything answered, the missing one appears. */
    expect(rowsAt("ready").some((r) => r.startsWith("agent:"))).toBe(true);
  });

  /**
   * `code` is the one step whose *no* is still an answer.
   *
   * *Not now* is a decision rather than a step left undone, and `ready`
   * names it on the facts card, so the row says so.
   */
  it("records choosing no code at all", () => {
    expect(rowsAt("ready", { ...EVERYTHING, repos: [], noCode: true })).toContain(
      `code: ${copy.NO_CODE_NEEDED}`,
    );
    /* **And not merely from having no repository.** Somebody who has not
       answered `code` has no repository either, and reading that as a
       decision puts a row on the screen for a step they never saw. */
    expect(rowsAt("ready", { ...EVERYTHING, repos: [] }).join()).not.toContain("code:");
  });

  /**
   * Nothing answered is no rows, at every step of both orders.
   *
   * `NOTHING` rather than `{ ...NOTHING, own: true }`: choosing a computer
   * of your own **is** an answer and does produce a row, which is what the
   * case above is for. This one is about somebody who has said nothing at
   * all, which is the state every flow starts in.
   */
  it("says nothing at all before anything has been answered", () => {
    for (const step of ORDER_CLOUD) expect(rowsAt(step, NOTHING)).toEqual([]);
    for (const step of ORDER_OWN) {
      expect(saidSoFar(step, NOTHING, ORDER_OWN)).toEqual([]);
    }
  });
});

describe("the facts card", () => {
  const factsAt = (step: Step, a: Answers = EVERYTHING) =>
    factsFor(step, a, orderFor(a.own)).map((f) => `${f.text}${f.wait ? " …" : f.ok ? " ✓" : ""}`);

  /**
   * The whole card, step by step.
   *
   * The machine appears at `pay` as a choice and becomes something being
   * waited for after it. The agent and the repository arrive at the two
   * steps that have them.
   */
  it("builds up over the flow", () => {
    expect(Object.fromEntries(ORDER_CLOUD.map((s) => [s, factsAt(s)]))).toEqual({
      sign: [],
      where: [],
      pay: ["Small machine ✓"],
      agent: ["Small machine, starting …"],
      code: ["Small machine, starting …", "Claude Code ✓"],
      ready: [
        "Small machine, starting …",
        "Claude Code ✓",
        /* One line for the selection, however many were imported: the card
           is a narrow column over a picture, not a list. */
        "firetower-cloud/firetower, firetower-cloud/website ✓",
      ],
    });
  });

  /**
   * **A machine that has answered says so, and the pair is the test.**
   *
   * *starting* with dots and *ready* with a tick are the same row in two
   * states; asserting either alone passes against a card stuck in it.
   */
  it("settles the machine once it is up", () => {
    expect(factsAt("agent")).toEqual(["Small machine, starting …"]);
    expect(factsAt("agent", { ...EVERYTHING, up: true })).toEqual(["Small machine, ready ✓"]);
  });

  /** A machine of your own is never *starting*: it is theirs and it is on. */
  it("never says a machine of your own is starting", () => {
    const own: Answers = { ...EVERYTHING, own: true, size: "", shape: "", hostId: "h_1" };
    for (const step of ORDER_OWN) {
      expect(factsAt(step, own).join()).not.toContain("starting");
    }
    expect(factsAt("agent", own)).toEqual([`${copy.YOUR_OWN_MACHINE} ✓`]);
  });

  /**
   * **The card ticks a machine that exists, not a path that was chosen.**
   *
   * `own` and *there is a machine* agreed for as long as `computer` was
   * compulsory, and `computer` can be skipped now. Reading the choice as
   * the connection drew *Your own machine ✓* — a tick, on a receipt — for
   * somebody who had connected nothing.
   *
   * `hostId` is the fact: `connect-computer.ts` writes it when the host is
   * created, and `Flow` clears it on the skip. The pair is the test, both
   * at `agent` where the hand-off lands and at `ready` where the card is
   * read as a receipt.
   *
   * Mutation: restore `if (a.own)` in `factsFor` and the first half of each
   * pair reddens.
   */
  it("draws no own-machine line for a machine nobody connected", () => {
    const skipped: Answers = { ...EVERYTHING, own: true, size: "", shape: "", hostId: "" };
    const connected: Answers = { ...skipped, hostId: "h_1" };
    for (const step of ["agent", "code", "ready"] as const) {
      expect([step, factsAt(step, skipped)]).toEqual([step, expect.not.arrayContaining([
        `${copy.YOUR_OWN_MACHINE} ✓`,
      ])]);
      expect([step, factsAt(step, connected)]).toEqual([step, expect.arrayContaining([
        `${copy.YOUR_OWN_MACHINE} ✓`,
      ])]);
    }
    /* **And it is the absence of a line, not a line about an absence.** The
       card has no sentence for a machine that is not there; `ready` is where
       that is said. */
    expect(factsAt("agent", skipped).join()).not.toMatch(/machine/i);
  });

  /**
   * **The `where` row stays when the step is skipped**, which is the other
   * half of the rule above and runs the opposite way.
   *
   * The row is what they *said* at `where`, and they did say it — skipping
   * `computer` does not unsay it, and the row is the way back to change the
   * answer. Only the card's line is a claim about what was set up.
   */
  it("keeps the where row for a skipped machine, and drops only the card's line", () => {
    const skipped: Answers = { ...EVERYTHING, own: true, size: "", shape: "", hostId: "" };
    expect(rowsAt("agent", skipped)).toContain(`where: ${copy.MY_OWN_MACHINE}`);
    expect(factsAt("agent", skipped)).toEqual([]);
  });

  /** Finishing with no repository still says what was decided. */
  it("names the decision not to connect any code", () => {
    expect(factsAt("ready", { ...EVERYTHING, repos: [], noCode: true })).toContain(
      `${copy.NO_CODE_NEEDED} ✓`,
    );
    /* The control: no answer at all is no row, not a decision inferred. */
    expect(factsAt("ready", { ...EVERYTHING, repos: [] }).join()).not.toContain(
      copy.NO_CODE_NEEDED,
    );
  });

  /**
   * **A machine with no name gets no line.**
   *
   * Every sentence on this card is the name with a word after it, so an
   * empty one reads *" machine, starting"* — a leading space where the
   * machine somebody paid for should be. Two real states produce it: a
   * catalogue that has not answered, and a flow resumed after a reload,
   * which names the machine off the fleet a render later.
   *
   * The same rule `saidSoFar` has for the `where` row, and the control is
   * beside it: a machine of **your own** has no name to miss and keeps its
   * line, once there is one.
   */
  it("says nothing about a machine it cannot name", () => {
    const unnamed: Answers = { ...EVERYTHING, size: "", shape: "" };
    for (const step of ORDER_CLOUD) {
      expect([step, factsAt(step, unnamed).join()]).toEqual([
        step,
        expect.not.stringContaining("machine"),
      ]);
    }
    /* The control, twice over: the same step with a name draws the line,
       and the own-machine path draws its own without needing one. */
    expect(factsAt("agent")).toEqual(["Small machine, starting …"]);
    expect(
      factsAt("agent", { ...EVERYTHING, own: true, size: "", shape: "", hostId: "h_1" }),
    ).toEqual([`${copy.YOUR_OWN_MACHINE} ✓`]);
  });

  /** No agent connected is no agent row, and the control beside it. */
  it("leaves the agent off where none was connected", () => {
    expect(factsAt("ready", { ...EVERYTHING, agent: "" }).join()).not.toContain("Claude");
    expect(factsAt("ready").join()).toContain("Claude Code");
  });
});

/**
 * **The answers that have to survive the provider, through the real writer
 * and the real reader.**
 *
 * This is the one part of the flow that is not client-side state: the
 * browser leaves this origin and comes back with nothing. `sessionStorage`
 * carries two answers across, and both are read on the far side by
 * something a person can see — the step count, and the `where` summary row
 * with the machine's name on it. It carried three; `ask` went with the step
 * that asked for it.
 *
 * **Written because deleting the whole `carry` argument from the hand-off
 * left the suite at 3477 passing, unchanged.** `heldFrom` was tested
 * thoroughly and `leaveForTheProvider` was not tested at all, so the reader
 * was proved against blobs nothing in the product had written. These drive
 * the two together: `carried` builds it, the real `leaveForTheProvider`
 * serialises it into the real key, and the real `heldFrom` reads it back.
 *
 * `window` is stubbed rather than mocked away, because what is under test
 * includes *which key it is written under* and *that it is written before
 * the page is told to leave* — both of which a fake store would let through.
 */
describe("what crosses the payment provider", () => {
  const stubWindow = () => {
    const store = new Map<string, string>();
    const order: string[] = [];
    vi.stubGlobal("window", {
      sessionStorage: {
        getItem: (k: string) => store.get(k) ?? null,
        setItem: (k: string, v: string) => {
          order.push("held");
          store.set(k, v);
        },
        removeItem: (k: string) => void store.delete(k),
      },
      location: {
        hash: "#/organisation/pay",
        assign: () => void order.push("left"),
      },
    });
    return { store, order };
  };

  const leave = async (a: Answers) => {
    const { store, order } = stubWindow();
    await leaveForTheProvider({
      openPage: async () => ({ url: "https://provider.test/checkout" }),
      orgId: "o_acme",
      name: a.org,
      seats: a.seats,
      shape: null,
      carry: carried(a),
    });
    return { raw: store.get(HELD) ?? null, order };
  };

  it("carries the own-computer choice and the machine's name", async () => {
    const { raw } = await leave(EVERYTHING);
    const back = heldFrom(raw);
    expect(back).not.toBeNull();
    expect(back).toMatchObject({ own: false, size: "Small" });
  });

  /**
   * **And carries no job, because there is no step that asks for one.**
   *
   * Asserted on the serialised blob rather than on `carried`, because this
   * is about what crosses the provider: a key left in the writer would ride
   * across and be read back by a build that no longer has anywhere to put
   * it.
   */
  it("no longer carries a job across the provider", async () => {
    const { raw } = await leave(EVERYTHING);
    expect(raw).not.toBeNull();
    expect(JSON.parse(raw as string)).not.toHaveProperty("ask");
  });

  /**
   * **Both values of `own`**, because it decides how many steps the flow
   * has and `false` is the falsy one a dropped key is indistinguishable
   * from. The pair is the test: an implementation that carried nothing
   * would answer `undefined` to both, which `heldFrom` reads as *a
   * Firetower machine* — silently putting somebody who chose their own
   * computer back on the rented path with a step they never saw.
   */
  it("tells a computer of your own from a Firetower machine", async () => {
    const own = heldFrom((await leave({ ...EVERYTHING, own: true, size: "" })).raw);
    const rented = heldFrom((await leave({ ...EVERYTHING, own: false })).raw);
    expect(own?.own).toBe(true);
    expect(rented?.own).toBe(false);
  });

  /**
   * **Held before the page is told to leave.** The browser is about to go;
   * anything written after `assign` may never run, and what is lost is the
   * only copy of these answers.
   */
  it("writes the purchase down before it leaves", async () => {
    const { order } = await leave(EVERYTHING);
    expect(order).toEqual(["held", "left"]);
  });

  /**
   * **A purchase made by the other writer still names its machine.**
   *
   * `BuyOrganisation` writes the same blob through the same
   * `leaveForTheProvider`, and its `carry` type was written before `size`
   * existed — so it could not pass one even in principle. The far side of
   * its hand-off is the onboarding, because `Gate` keeps
   * `/organisation/paid` for the flow: an unpaid administrator who paid
   * *there* came back *here* and read *" machine, starting"* about the
   * machine they had just bought.
   *
   * Two writers and one reader. The type is `Held`'s own keys now, and the
   * flow falls back to the catalogue for a blob that still has none — so a
   * purchase written by any build names its machine.
   */
  it("reads a blob that carried no machine name", async () => {
    const back = heldFrom((await leave({ ...EVERYTHING, size: "" })).raw);
    expect(back).not.toBeNull();
    /* Absent rather than empty: `heldFrom` narrows a non-string away, and
       absent is what a blob from before the key looks like. The shape code
       is still there, which is what the catalogue is looked up by. */
    expect(back?.size ?? "").toBe("");
    /* The control: the other carried answer still came across, so this is a
       blob that was written rather than one that was not. */
    expect(back?.own).toBe(false);
    expect(back?.orgId).toBe("o_acme");
  });

  /**
   * The control on all of them: `carried` reads the answers it claims to,
   * and nothing else. Without it every assertion above is satisfied by a
   * `heldFrom` that happened to echo whatever it was handed.
   *
   * **`toEqual` and not `toMatchObject`**, which is what makes this the
   * check that `ask` is gone from the writer rather than merely unread.
   */
  it("carries these two answers and no others", () => {
    expect(carried(EVERYTHING)).toEqual({ own: false, size: "Small" });
  });
});
