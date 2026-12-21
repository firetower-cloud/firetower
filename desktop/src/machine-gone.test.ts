import { describe, expect, it } from "vitest";
import { machineGone } from "~/data";
import type { Host } from "~/api/generated/model";

const fleet = (hosts: Host[], over: { loading?: boolean; error?: string | null } = {}) => ({
  data: hosts,
  loading: false,
  error: null,
  ...over,
});

const host = (id: string): Host => ({
  id,
  name: id,
  compute: { type: "Server", host: id, key: { type: "Managed" } },
  state: "Online",
  path: `u/admin/${id}`,
  drained: false,
  reconnecting: false,
  docker: { status: "Unknown" },
});

/**
 * The state three surfaces used to arrive at by accident: the status bar drew
 * no machine segment, the rail dropped its glyph, and the composer stayed live
 * because the session is not `Ended`. One predicate, asked deliberately.
 */
describe("a session whose machine is no longer in the fleet", () => {
  it("is the one case where the host is missing from a list that loaded", () => {
    expect(machineGone("h_gone", fleet([host("build-box")]))).toBe(true);
    expect(machineGone("build-box", fleet([host("build-box")]))).toBe(false);
  });

  it("is not what a list that has not arrived means", () => {
    // Otherwise every workspace announces that its machine was removed for a
    // moment after each restart, which is both wrong and alarming.
    expect(machineGone("h_gone", fleet([], { loading: true }))).toBe(false);
    expect(machineGone("h_gone", fleet([], { error: "the server did not answer" }))).toBe(false);
  });

  it("says nothing about a session with no machine recorded at all", () => {
    expect(machineGone(undefined, fleet([host("build-box")]))).toBe(false);
    expect(machineGone("", fleet([host("build-box")]))).toBe(false);
  });
});

/**
 * **Somebody else's machine, which this client was never shown.**
 *
 * A workspace shared at `writer` runs on its owner's machine, filed in the
 * owner's own space — so it is absent from the reader's fleet for a reason
 * that has nothing to do with it being removed. Read without that, a healthy
 * workspace told a colleague its machine had been removed and shut the
 * composer behind the notice.
 */
describe("a session belonging to somebody else", () => {
  it("is never reported as having lost its machine", () => {
    // The exact shape of the report: the host is real and online, and simply
    // not in the list this person can see.
    expect(machineGone("h_theirs", fleet([host("mine")]), false)).toBe(false);
  });

  /* The bait. `mine = false` returning false for everything would pass the
     assertion above while making the notice unreachable for the person it was
     written for — who is the only one who can act on it. */
  it("still reports it for your own, which is who the notice is for", () => {
    expect(machineGone("h_gone", fleet([host("mine")]), true)).toBe(true);
  });

  /* And the default stays what every existing caller means. */
  it("treats an unstated owner as yours", () => {
    expect(machineGone("h_gone", fleet([host("mine")]))).toBe(true);
  });
});
