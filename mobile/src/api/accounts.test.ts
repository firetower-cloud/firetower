import { describe, expect, it } from "vitest";
import { exhausted } from "./accounts";
import type { Limit } from "./generated/model/limit";

const at = (status: string, resetsAt: number | null = 9_999_999_999): Limit =>
  ({ scope: "five_hour", status, resetsAt } as unknown as Limit);

describe("exhausted", () => {
  it("counts a provider refusing", () => {
    expect(exhausted(at("rejected"))).toBe(true);
    expect(exhausted(at("blocked"))).toBe(true);
  });

  it("does not count a full meter, which the server keeps running on", () => {
    expect(exhausted(at("reached"))).toBe(false);
  });

  it("does not count throttling or an unknown status", () => {
    expect(exhausted(at("allowed"))).toBe(false);
    expect(exhausted(at("rate_limited"))).toBe(false);
  });

  it("stops counting a refusal once its window has reset", () => {
    expect(exhausted(at("rejected", 1))).toBe(false);
  });
});
