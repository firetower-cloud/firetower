import { afterEach, describe, expect, it, vi } from "vitest";
import { firetowerId, signIn } from "./probe";

/**
 * A temporary password is accepted and then refuses everything.
 *
 * The server answers 200 with a token for a password that has to be replaced,
 * and then refuses every path but four until it is. So the only thing standing
 * between that and an app full of "could not reach the control plane" is this
 * field being carried out of the sign-in rather than dropped — which is
 * exactly what used to happen, on the phone, where nothing read it at all.
 */
describe("signIn", () => {
  afterEach(() => vi.unstubAllGlobals());

  const answering = (user: Record<string, unknown>) =>
    vi.fn(async () =>
      new Response(JSON.stringify({ token: "t_1", user }), {
        status: 200,
        headers: { "content-type": "application/json" },
      }),
    );

  it("carries out that the password it just accepted has to be replaced", async () => {
    vi.stubGlobal("fetch", answering({ username: "bob", mustChangePassword: true }));
    expect(await signIn("https://ft", "bob", "temporary")).toEqual({
      ok: true,
      token: "t_1",
      user: "bob",
      mustChangePassword: true,
    });
  });

  it("says no for an ordinary password, rather than leaving it undefined", async () => {
    vi.stubGlobal("fetch", answering({ username: "bob", mustChangePassword: false }));
    expect(await signIn("https://ft", "bob", "their own")).toMatchObject({
      ok: true,
      mustChangePassword: false,
    });
  });

  // A server from before the field existed, and a client that must not read
  // the absence of it as "blocked" — which would lock every account out.
  it("treats a server that does not mention it as nothing to do", async () => {
    vi.stubGlobal("fetch", answering({ username: "bob" }));
    expect(await signIn("https://ft", "bob", "their own")).toMatchObject({
      ok: true,
      mustChangePassword: false,
    });
  });

  it("is not ok when the password was wrong", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () =>
        new Response(JSON.stringify({ code: "Unauthorized", message: "no" }), { status: 401 }),
      ),
    );
    expect(await signIn("https://ft", "bob", "wrong")).toMatchObject({ ok: false, why: "no" });
  });
});

/**
 * Which Firetower this is, and why it is no longer an organisation id.
 *
 * `/bootstrap`'s `serverId` is `installation.org_id` — the id of the
 * organisation this Firetower was seeded with. That answered *which Firetower
 * is this* for exactly as long as an installation had one organisation to be
 * confused with. `installationId` belongs to the installation and to nothing
 * else, and this client files its token, its cache and its registry row under
 * it.
 *
 * The one hazard worth naming: a client that namespaces its cache on the old
 * value would file organisation B's answers under organisation A's key. It
 * does not, because the value does not move on a switch either way — but it
 * is why the identity has to be the deployment's rather than any
 * organisation's.
 */
describe("firetowerId", () => {
  const nothingKnown: { url: string; serverId: string }[] = [];

  it("prefers the installation's own id to the organisation's", () => {
    expect(firetowerId({ installationId: "ft_01", serverId: "o_acme" }, "https://ft", nothingKnown)).toBe("ft_01");
  });

  /* A control plane from before the field existed still has to be filed
     under something, and its organisation id is what every release until now
     used. A server that old cannot have two organisations. */
  it("falls back to serverId for a server too old to answer", () => {
    expect(firetowerId({ serverId: "o_acme" }, "https://ft", nothingKnown)).toBe("o_acme");
    expect(firetowerId({ installationId: null, serverId: "o_acme" }, "https://ft", nothingKnown)).toBe("o_acme");
  });

  /* Neither: a Firetower that has not finished being set up. The address is
     all there is. */
  it("falls back to the address when the server has no identity yet", () => {
    expect(firetowerId({ installationId: null, serverId: null }, "https://ft", nothingKnown)).toBe("https://ft");
  });

  /**
   * **An address this client already knows keeps the key it was filed
   * under.** The token is in the keychain under that key and the cache is
   * warm under it, so re-connecting to a Firetower already in the registry
   * has to land on the same row rather than adding a second one for the same
   * machine. Which is also what makes this release not a sign-out.
   */
  it("leaves a connection already filed where it is", () => {
    const known = [{ url: "https://ft", serverId: "o_acme" }];
    expect(firetowerId({ installationId: "ft_01", serverId: "o_acme" }, "https://ft", known)).toBe("o_acme");
    /* A different address is a different machine until something says
       otherwise, and it takes the new identity. */
    expect(firetowerId({ installationId: "ft_01", serverId: "o_acme" }, "https://other", known)).toBe("ft_01");
  });
});
