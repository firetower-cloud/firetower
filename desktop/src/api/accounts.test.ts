import { describe, expect, test } from "vitest";
import { exhausted } from "./accounts";
import type { Limit } from "~/api/generated/model";

/* One window, with whatever this test is about put on top. `observedAt` is on
   every `Limit` and read by none of these: exhaustion is about the status and
   the reset, and the age is for whoever has to decide how much to trust the
   number beside it. */
const window = (over: Partial<Limit>): Limit => ({
  scope: "account",
  status: "allowed",
  resetsAt: null,
  usedPercent: null,
  observedAt: "2026-11-09T12:00:00Z",
  ...over,
});

describe("account exhaustion", () => {
  test("unknown statuses and temporary throttling do not exhaust an account", () => {
    for (const status of ["allowed", "allowed_warning", "unknown", "rate_limit_exceeded", "authentication_error"]) {
      expect(exhausted(window({ status }))).toBe(false);
    }
  });
  /**
   * The one the desk and the server disagreed about.
   *
   * `quota.rs` halts an agent on an explicit provider refusal and on nothing
   * else, so a window reading 100% keeps answering turns. While `reached`
   * counted here the desk drew those accounts as spent and offered a switch
   * the server would never make.
   */
  test("a window that is full has not refused anything, so it is not exhaustion", () => {
    expect(exhausted(window({ scope: "five_hour", status: "reached", usedPercent: 100 }))).toBe(false);
    // Including when it says when it comes back, which is what made it look
    // like the two refusing statuses beside it.
    expect(exhausted(window({ scope: "five_hour", status: "reached", resetsAt: 9_999_999_999 }), 0)).toBe(false);
  });
  test("an elapsed reset makes a window eligible to retry", () => {
    const rejected = window({ scope: "five_hour", status: "rejected", resetsAt: 100 });
    expect(exhausted(rejected, 99)).toBe(true);
    expect(exhausted(rejected, 101)).toBe(false);
  });
  test("a blocking error without a reset remains visible", () => {
    expect(exhausted(window({ status: "blocked" }))).toBe(true);
  });
});
