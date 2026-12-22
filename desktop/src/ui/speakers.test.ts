import { describe, expect, it } from "vitest";
import { speakers } from "~/ui/Chat";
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
