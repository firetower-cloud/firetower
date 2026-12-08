/**
 * **The phone shows a rented machine and offers nothing about it.**
 *
 * `docs/mobile.md` and `docs/which-surface.md` both say this surface writes
 * no access of any kind, and renting spends the organisation's money. The
 * owner chose to keep that line rather than reopen `which-surface.md`, which
 * makes the phone a deliberate dead end for a customer whose only device is
 * a phone — and the reason the control plane notes that moment rather than
 * letting it pass in silence.
 *
 * So two things are asserted: the states a phone can *read*, and that no
 * verb anywhere in `mobile/src` can rent, resize or destroy one.
 */
import { describe, expect, it } from "vitest";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { stateLabel } from "./environments";
import type { Host } from "./generated/model";

const machine = (over: Partial<Host> = {}): Host => ({
  id: "h_1",
  name: "build-box",
  compute: { type: "Server", host: "192.0.2.10", key: { type: "Managed" } },
  state: "Online",
  path: "u.kev.build-box",
  drained: false,
  reconnecting: false,
  docker: { status: "Unknown" },
  ...over,
});

const leased = (state: NonNullable<Host["lease"]>["state"], over: Partial<Host> = {}) =>
  machine({
    state: "Unreachable",
    lease: { reference: "l_1", shape: "standard-4x16", region: "eu", state },
    ...over,
  });

describe("what the phone says about a machine", () => {
  /** The four it always said, unchanged — every machine on a self-hosted
   *  installation has no lease and reaches none of the new answers. */
  it("says the same things about a machine somebody added themselves", () => {
    expect(stateLabel(machine())).toBe("Online");
    expect(stateLabel(machine({ state: "Draining" }))).toBe("Draining");
    expect(stateLabel(machine({ state: "Unreachable" }))).toBe("Unreachable");
    expect(
      stateLabel(machine({ state: "Unreachable", diagnosis: { cause: "WorkerMissing", summary: "", at: "2026-12-06T00:00:00Z" } })),
    ).toBe("No worker");
  });

  it("shows a machine that is still being made", () => {
    expect(stateLabel(leased("provisioning"))).toBe("Coming up");
    expect(stateLabel(leased("awaiting_stock"))).toBe("Waiting for stock");
    expect(stateLabel(leased("ready", { state: "Online" }))).toBe("Online");
  });

  /**
   * A failure has a remedy and every remedy is a write, so the phone does
   * not name one. `Unreachable` is true and says nothing the phone cannot
   * follow through on.
   */
  it("does not name a failure it could not offer to fix", () => {
    expect(stateLabel(leased("failed"))).toBe("Unreachable");
  });
});

describe("the phone offers no verb that spends money", () => {
  const read = (dir: string): string[] => {
    const out: string[] = [];
    for (const entry of readdirSync(dir)) {
      const path = join(dir, entry);
      if (statSync(path).isDirectory()) {
        if (entry === "generated" || entry === "node_modules") continue;
        out.push(...read(path));
      } else if (/\.(ts|tsx)$/.test(entry) && !/\.test\.tsx?$/.test(entry)) {
        out.push(path);
      }
    }
    return out;
  };

  /**
   * **The generated client has the four routes and the phone calls none of
   * them.** That is the design: publishing them means every client generates
   * a method, and the gate is that nothing calls it. On this surface nothing
   * ever should.
   */
  it("calls no rented-machine route anywhere in the app", () => {
    const forbidden = [
      "useRentMachine",
      "useResizeMachine",
      "useReleaseMachine",
      "rentMachine(",
      "resizeMachine(",
      "releaseMachine(",
    ];
    const offenders: string[] = [];
    for (const file of read(join(__dirname, ".."))) {
      const source = readFileSync(file, "utf8");
      for (const call of forbidden) {
        if (source.includes(call)) offenders.push(`${file}: ${call}`);
      }
    }
    expect(offenders).toEqual([]);
  });

  /** And no verb drawn for one, however it might be wired later. */
  it("draws no verb that rents, resizes or destroys", () => {
    const offenders: string[] = [];
    for (const file of read(join(__dirname, ".."))) {
      const source = readFileSync(file, "utf8");
      for (const verb of ["Create a cloud machine", "Destroy", "Resize"]) {
        if (source.includes(`"${verb}"`) || source.includes(`>${verb}<`)) {
          offenders.push(`${file}: ${verb}`);
        }
      }
    }
    expect(offenders).toEqual([]);
  });
});
