/**
 * What a picker shows, and what tapping one should do.
 *
 * The renderer needs `react-native`, which is stubbed here, so what can be
 * checked is the decision the composer makes before it draws anything. Each
 * case below is a way the two kinds of agent differ: Claude and Codex take a
 * setting on the next turn, Kimi applies it by RPC and may refuse.
 */
import { describe, expect, it } from "vitest";
import { STOW_SLOP, cornerAction, dragBelongsToBox, planPick, putsAway, shownValue } from "./controls";

const model = { kind: "model" as const, current: "kimi-k2" };

describe("what an ACP picker shows", () => {
  it("shows what the agent confirmed, not what was just tapped", () => {
    // The tap is recorded the same way for either agent; only ACP ignores it.
    const shown = shownValue({ acp: true, control: model, chosen: { model: "kimi-k2-thinking" } });
    expect(shown).toBe("kimi-k2");
  });

  it("keeps the old value while a refusal is still possible", () => {
    // Nothing has come back yet, so the picker must not have moved.
    const before = shownValue({ acp: true, control: model, chosen: {} });
    const during = shownValue({ acp: true, control: model, chosen: { model: "kimi-k2-thinking" } });
    expect(during).toBe(before);
  });

  it("moves only once the agent reports the new value", () => {
    const after = shownValue({
      acp: true,
      control: { kind: "model", current: "kimi-k2-thinking" },
      chosen: { model: "kimi-k2-thinking" },
    });
    expect(after).toBe("kimi-k2-thinking");
  });

  it("never falls back to the tapped value when the agent has said nothing", () => {
    const shown = shownValue({
      acp: true,
      control: { kind: "model", current: null },
      chosen: { model: "kimi-k2-thinking" },
      model: "from the conversation",
    });
    expect(shown).toBe("from the conversation");
    expect(shown).not.toBe("kimi-k2-thinking");
  });
});

describe("what a Claude or Codex picker shows", () => {
  it("moves the moment it is tapped, because the next turn will take it", () => {
    const shown = shownValue({ acp: false, control: model, chosen: { model: "opus" } });
    expect(shown).toBe("opus");
  });

  it("falls back to what the agent reported when nothing was tapped", () => {
    expect(shownValue({ acp: false, control: model, chosen: {} })).toBe("kimi-k2");
  });
});

describe("what either picker falls back to", () => {
  it("uses the conversation's model for a control with no value yet", () => {
    const shown = shownValue({
      acp: false,
      control: { kind: "model", current: null },
      chosen: {},
      model: "sonnet",
    });
    expect(shown).toBe("sonnet");
  });

  it("uses the conversation's mode for the mode control", () => {
    const shown = shownValue({
      acp: false,
      control: { kind: "mode", current: null },
      chosen: {},
      mode: "acceptEdits",
    });
    expect(shown).toBe("acceptEdits");
  });

  it("has nothing to show for a control nobody has spoken for", () => {
    const shown = shownValue({ acp: true, control: { kind: "effort", current: null }, chosen: {} });
    expect(shown).toBeUndefined();
  });
});

describe("what tapping a choice does", () => {
  it("is ignored while a change is still in flight", () => {
    // The worker refuses a second configuration while the first is
    // outstanding, so offering one here would only desynchronise the label.
    expect(planPick({ acp: true, pending: true, kind: "model" })).toEqual({ act: "ignore" });
    expect(planPick({ acp: false, pending: true, kind: "model" })).toEqual({ act: "ignore" });
  });

  it("for ACP, writes nothing down and remembers nothing", () => {
    expect(planPick({ acp: true, pending: false, kind: "model" })).toEqual({
      act: "send",
      optimistic: false,
      remember: null,
    });
  });

  it("for ACP, does not remember a preference even for a remembered kind", () => {
    // The agent owns its configuration; a Firetower-side default would fight
    // whatever `session/load` reports on the next start.
    for (const kind of ["model", "mode", "effort"] as const) {
      expect(planPick({ acp: true, pending: false, kind })).toMatchObject({ remember: null });
    }
  });

  it("for Claude and Codex, shows the choice at once and remembers it", () => {
    expect(planPick({ acp: false, pending: false, kind: "model" })).toEqual({
      act: "send",
      optimistic: true,
      remember: "model",
    });
  });

  it("remembers the three kinds that are a preference, and not the one that is not", () => {
    // Carried as the kind itself: the callback that stores a preference takes
    // only these three, and this is what keeps the other one away from it.
    for (const kind of ["model", "mode", "effort"] as const) {
      expect(planPick({ acp: false, pending: false, kind })).toMatchObject({ remember: kind });
    }
    expect(planPick({ acp: false, pending: false, kind: "sandbox" })).toMatchObject({
      remember: null,
    });
  });
});

describe("what the composer's corner offers", () => {
  /* The four states the corner has to tell apart. Written out rather than
     looped, because the interesting one is a single cell of this table and a
     loop would hide which. */
  it("stops the agent when it is working and there is nothing to send", () => {
    expect(cornerAction({ working: true, written: false })).toBe("stop");
  });

  it("sends while the agent is working, rather than making you stop it first", () => {
    // The defect: `working` used to win outright, so the only way to get a
    // second message to a working agent was to end its turn. `⏎` is a newline
    // on a phone, so the corner was the only way out and it was taken.
    expect(cornerAction({ working: true, written: true })).toBe("send");
  });

  it("sends when the agent is idle and something is written", () => {
    expect(cornerAction({ working: false, written: true })).toBe("send");
  });

  it("offers the microphone when nothing is running and nothing is written", () => {
    // Unchanged, and the reason the rule is three-valued rather than a
    // boolean: the resting corner is not a disabled send.
    expect(cornerAction({ working: false, written: false })).toBe("mic");
  });

  it("never offers the microphone once something is written", () => {
    // The mic replaces the draft it would be dictating over, so reaching it
    // with words in the box loses them.
    for (const working of [true, false]) {
      expect(cornerAction({ working, written: true })).not.toBe("mic");
    }
  });

  it("never stops the agent when the tap was meant to send", () => {
    // Stated as its own assertion because it is the consequence that costs
    // somebody a turn, and `toBe("send")` above would still pass if a fourth
    // state were added that also interrupted.
    expect(cornerAction({ working: true, written: true })).not.toBe("stop");
  });
});

describe("what puts a box away", () => {
  /* A drag that only travelled, and a flick that only had speed. The two are
     the separate halves of the rule and each case below is the other one's
     control: slow-and-far must go on distance alone, fast-and-short on speed
     alone, so an `&&` written where the `||` is reddens both. */
  const far = { translationY: 40, velocityY: 0 };
  const quick = { translationY: 14, velocityY: 900 };

  it("goes on a long pull, however slowly the finger left", () => {
    expect(putsAway(far)).toBe(true);
  });

  it("goes on a flick too short to have passed the distance", () => {
    // The gesture people actually do: the finger is gone before it has
    // travelled 28pt. Requiring distance as well refuses it.
    expect(putsAway(quick)).toBe(true);
  });

  it("stays for a drag that reached the threshold and no further", () => {
    // Exactly 28, which the rule does not accept — `>=` here would be a
    // different control and this is the assertion that can tell.
    expect(putsAway({ translationY: 28, velocityY: 0 })).toBe(false);
    expect(putsAway({ translationY: 29, velocityY: 0 })).toBe(true);
  });

  it("stays for a flick that reached the speed and no further", () => {
    expect(putsAway({ translationY: 0, velocityY: 500 })).toBe(false);
    expect(putsAway({ translationY: 0, velocityY: 501 })).toBe(true);
  });

  it("stays for a nudge that is neither far enough nor fast enough", () => {
    // The bait: everything below is one number short of going, so a rule
    // that had lost a threshold entirely would be red here and nowhere else.
    expect(putsAway({ translationY: 27, velocityY: 499 })).toBe(false);
  });

  it("never goes on an upward gesture, however hard it is thrown", () => {
    /* Reaching *up* into the box is fast and long and means the opposite.
       `Math.abs` on either half — the obvious spelling, and wrong — puts the
       composer away on the one movement that was asking for it. */
    expect(putsAway({ translationY: -120, velocityY: -1800 })).toBe(false);
    expect(putsAway({ translationY: -120, velocityY: 0 })).toBe(false);
    expect(putsAway({ translationY: 0, velocityY: -1800 })).toBe(false);
  });

  it("will not fire before the gesture is the box's to read", () => {
    /* `STOW_SLOP` is what the pan waits for and `putsAway` is what it then
       decides, so a slop raised past the distance threshold would make the
       slow drag above unreachable — the rule would still be green and the
       gesture would never arrive at it. The two numbers have to stay in this
       order and nothing else checks that they do. */
    expect(STOW_SLOP).toBeLessThan(29);
  });
});

describe("whose drag it is", () => {
  /* The numbers here are measured, not invented. They are what a field on an
     iPhone 17e actually reported, read out of the running app. */

  it("is the box's for a draft that fits, which never scrolls at all", () => {
    expect(dragBelongsToBox({ offsetY: 0 })).toBe(true);
  });

  it("is the box's for a long draft sitting at its top", () => {
    /* **The bait.** A seven-line draft, visibly at its first line, reported
       `0.333` — not zero. `offsetY === 0` and `offsetY > 0` are both the
       obvious spelling and both would answer *scrolled* here, which disables
       the drag on a box that looks exactly like one where it works. That is
       the silent half of this: it would still pass every other case. */
    expect(dragBelongsToBox({ offsetY: 0.333 })).toBe(true);
  });

  it("is the draft's once it is actually scrolled", () => {
    // Caret at the end of a four-paragraph draft, measured the same way.
    expect(dragBelongsToBox({ offsetY: 132.667 })).toBe(false);
  });

  it("changes hands within a point of the top", () => {
    /* The boundary, stated both ways so widening the slack to absorb a
       future off-by-something reddens here rather than passing quietly. */
    expect(dragBelongsToBox({ offsetY: 1 })).toBe(true);
    expect(dragBelongsToBox({ offsetY: 2 })).toBe(false);
  });

  it("is the box's above the top, where a bouncing field reports a negative", () => {
    /* iOS reports a negative offset while a scroll view bounces past its own
       first line. `Math.abs` would read that as scrolled by 30 points and
       hand the drag to a draft that is further from scrolled than it has
       ever been. */
    expect(dragBelongsToBox({ offsetY: -30 })).toBe(true);
  });

  it("hands the common case to the box, which is what makes the rule free", () => {
    /* The claim the whole trade rests on: a draft short enough not to scroll
       is always at its top, so nothing changes for the person who writes one
       sentence — and that is almost everybody. Said as its own assertion
       because it is the reason this is not a regression. */
    for (const offsetY of [0, 0.333, 0.5, 1]) {
      expect(dragBelongsToBox({ offsetY }), `a draft at ${offsetY} is at its top`).toBe(true);
    }
  });
});
