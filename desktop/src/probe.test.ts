import { afterEach, describe, expect, it, vi } from "vitest";
import { atLeast, candidates, firetowerId, MIN_SERVER, ownFiretowerFrom, packaged, PACKAGED_ORIGINS, reach, signIn } from "./probe";

const fine = { version: MIN_SERVER, eventsPath: "/api/v1/events", serverId: "o_1", organization: "Kev", authModes: ["password"] };

/** A `fetch` that answers `https://ft` the way each kind of server does. */
function server(kind: "answers" | "refuses" | "missing" | "old") {
  return vi.fn(async (_url: string, init?: RequestInit) => {
    if (init?.mode === "no-cors") {
      if (kind === "missing") throw new TypeError("Load failed");
      return new Response(null, { status: 200 });
    }
    if (kind === "refuses" || kind === "missing") throw new TypeError("Load failed");
    const body = kind === "old" ? { ...fine, version: "0.34.0" } : fine;
    return new Response(JSON.stringify(body), { status: 200, headers: { "content-type": "application/json" } });
  });
}

describe("reach", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("keeps a server that answers", async () => {
    vi.stubGlobal("fetch", server("answers"));
    const got = await reach("ft");
    expect(got.ok).toBe(true);
    if (got.ok) expect(got.url).toBe("https://ft");
  });

  it("tells a server that refused the app from one that is not there", async () => {
    vi.stubGlobal("fetch", server("refuses"));
    expect(await reach("ft")).toMatchObject({ ok: false, why: "refused" });
  });

  it("calls a route that is missing unreachable, after trying both schemes", async () => {
    const f = server("missing");
    vi.stubGlobal("fetch", f);
    expect(await reach("ft")).toMatchObject({ ok: false, why: "unreachable" });
    const urls = f.mock.calls.map((c) => c[0]);
    expect(urls).toContain("https://ft/api/v1/bootstrap");
    expect(urls).toContain("http://ft/api/v1/bootstrap");
  });

  it("does not go on to the password for a server older than it needs", async () => {
    vi.stubGlobal("fetch", server("old"));
    expect(await reach("ft")).toMatchObject({ ok: false, why: "too-old", detail: "Firetower 0.34.0" });
  });
});

describe("atLeast", () => {
  it("reads three numbers", () => {
    expect(atLeast("0.34.1", "0.34.1")).toBe(true);
    expect(atLeast("0.35.0", "0.34.1")).toBe(true);
    expect(atLeast("1.0.0", "0.99.99")).toBe(true);
    expect(atLeast("0.34.0", "0.34.1")).toBe(false);
    expect(atLeast("0.34.1-rc.1", "0.34.1")).toBe(true);
  });
});

describe("candidates", () => {
  it("tries https before http for a bare name", () => {
    expect(candidates("ft2.westlabs.dev")).toEqual(["https://ft2.westlabs.dev", "http://ft2.westlabs.dev"]);
  });
});

describe("what a refusal means", () => {
  it("is the server being behind, for a client that ships", () => {
    for (const origin of PACKAGED_ORIGINS) expect(packaged(origin)).toBe(true);
  });

  it("is this build being a dev build, when the pages come from vite", () => {
    // No production allowlist has this, and none should: it would let any page
    // on anybody's dev server call a real control plane.
    expect(packaged("http://localhost:5273")).toBe(false);
    expect(packaged("")).toBe(false);
  });
});

/**
 * A page served by a control plane knows which Firetower it is for.
 *
 * The reason this is worth a table rather than two assertions: the browser
 * answer and the shell answer have to be *different*, and the shell's has to be
 * the one it already gives. A regression here is either a self-hoster being
 * asked for the address they just typed, or a shell window adopting itself as a
 * control plane — and neither of those shows up as an error anywhere.
 */
describe("ownFiretower", () => {
  const seen = (over: Partial<Parameters<typeof ownFiretowerFrom>[0]>) =>
    ownFiretowerFrom({ protocol: "https:", origin: "https://ft.westlabs.dev", shell: false, dev: false, ...over });

  it("takes the origin it was served from, over https", () => {
    expect(seen({})).toEqual({ ask: false, url: "https://ft.westlabs.dev" });
  });

  it("takes it over http on a port too — a laptop install is not behind a certificate", () => {
    expect(seen({ protocol: "http:", origin: "http://192.168.1.20:4400" })).toEqual({
      ask: false,
      url: "http://192.168.1.20:4400",
    });
  });

  it("still asks inside the shell, which is loaded from a file and cannot know", () => {
    expect(seen({ shell: true })).toEqual({ ask: true });
    // Including when the shell's own origin looks like an ordinary web page,
    // which on Windows and Linux it does.
    expect(seen({ shell: true, protocol: "http:", origin: "http://tauri.localhost" })).toEqual({ ask: true });
  });

  it("still asks at an origin a shipped shell serves itself from, even with no shell to be seen", () => {
    // Two of these pass the protocol test, so without `packaged()` a shell
    // window whose native API was late would probe itself for a control plane.
    for (const origin of PACKAGED_ORIGINS) {
      expect(ownFiretowerFrom({ protocol: "http:", origin, shell: false, dev: false })).toEqual({ ask: true });
    }
  });

  it("still asks from a file, and from any protocol with no server behind it", () => {
    expect(seen({ protocol: "file:", origin: "null" })).toEqual({ ask: true });
    expect(seen({ protocol: "tauri:", origin: "tauri://localhost" })).toEqual({ ask: true });
    expect(seen({ protocol: "firetower:", origin: "firetower://open" })).toEqual({ ask: true });
  });

  it("still asks in a dev build, where the pages come from vite and the server is elsewhere", () => {
    expect(seen({ dev: true, protocol: "http:", origin: "http://localhost:5273" })).toEqual({ ask: true });
  });

  it("still asks with no origin to adopt", () => {
    expect(seen({ origin: "" })).toEqual({ ask: true });
    expect(seen({ origin: "null" })).toEqual({ ask: true });
  });
});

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
