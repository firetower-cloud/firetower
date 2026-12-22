import { describe, expect, it } from "vitest";
import { shortName, speakers, startsARun } from "~/ui/Chat";
import type { Item } from "~/api/conversation";

const said = (by?: { slug: string; name: string }): Item => ({
  id: Math.random().toString(36),
  kind: "UserMessage",
  text: "hello",
  output: "",
  ...(by ? { by } : {}),
});

const agent = (): Item => ({ id: "a", kind: "AssistantMessage", text: "hi", output: "" });

const kevin = { slug: "kevin", name: "Kevin" };
const dennis = { slug: "dennis", name: "Dennis Hu" };

describe("how many people have spoken", () => {
  it("is one in a workspace somebody works in alone", () => {
    // Every turn carries a name now, so without this a solo workspace would
    // grow a label over every message it has.
    expect(speakers([said(kevin), agent(), said(kevin)])).toBe(1);
  });

  it("is two once a colleague speaks", () => {
    expect(speakers([said(kevin), agent(), said(dennis)])).toBe(2);
  });

  /* **The case that predates marking.** Kevin's old turns carry nothing and
     Dennis's carry his name. That is two people, and a count that ignored the
     unmarked ones would call it one and draw no names at all — leaving the
     conversation exactly as unreadable as the bug this fixes. */
  it("counts an unmarked turn as the owner's, so mixed history reads as two", () => {
    expect(speakers([said(), agent(), said(dennis)])).toBe(2);
  });

  it("is one when every turn is unmarked, which is all of the old ones", () => {
    expect(speakers([said(), said(), agent()])).toBe(1);
  });

  it("ignores what the agent said, which is nobody's turn", () => {
    expect(speakers([agent(), agent()])).toBe(0);
  });
});

describe("a name short enough to sit over a message", () => {
  it("keeps the person and drops the mail provider", () => {
    expect(shortName("kevin.piac@gmail.com")).toBe("kevin.piac");
  });

  /* The real test. These two are the hardest pair this product will get, and
     a shortening that collapsed them would be worse than the addresses. */
  it("still tells the two hardest names apart", () => {
    expect(shortName("kevin.piac@gmail.com")).not.toBe(shortName("kevinpiac1@gmail.com"));
  });

  it("leaves a name that is not an address alone", () => {
    expect(shortName("Dennis Hu")).toBe("Dennis Hu");
    expect(shortName("dennis")).toBe("dennis");
  });

  /* An address with nothing before the @ has no local part to show, so the
     whole thing is better than an empty label. */
  it("does not reduce a name to nothing", () => {
    expect(shortName("@handle")).toBe("@handle");
  });
});

describe("where a run starts", () => {
  it("starts at the first turn", () => {
    expect(startsARun([said(kevin)], 0)).toBe(true);
  });

  it("does not start again for the same person speaking twice", () => {
    const items = [said(kevin), said(kevin)];
    expect(startsARun(items, 1)).toBe(false);
  });

  it("starts when somebody else speaks", () => {
    const items = [said(kevin), said(dennis)];
    expect(startsARun(items, 1)).toBe(true);
  });

  /* The break that matters most: a reply must never inherit the label above
     it, or the agent's answer reads as having been said by a person. */
  it("starts again after the agent has answered", () => {
    const items = [said(kevin), agent(), said(kevin)];
    expect(startsARun(items, 2)).toBe(true);
  });

  it("says nothing about a turn that is not a person's", () => {
    expect(startsARun([said(kevin), agent()], 1)).toBe(false);
  });

  /* Unmarked turns are the owner's, so two of them in a row are one run —
     which is what every conversation written before names looks like. */
  it("treats consecutive unmarked turns as one person", () => {
    expect(startsARun([said(), said()], 1)).toBe(false);
  });

  it("breaks between an unmarked turn and a named colleague", () => {
    expect(startsARun([said(), said(dennis)], 1)).toBe(true);
  });
});
