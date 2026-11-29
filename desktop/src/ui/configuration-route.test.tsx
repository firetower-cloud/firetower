/**
 * A tiered pane's address draws one of four things, and *pending* is not one
 * of the refusals.
 *
 * The deployment pane is listed for a self-hosted administrator and nobody
 * else, and the pane decides whether to fall back to People. That decision
 * used to be one expression — `!mayOperateDeployment(mode, me.data?.user)` —
 * which answers **false for a role that has not arrived**, so People mounted
 * over the address somebody had typed, fetched its list and painted its
 * skeleton before being replaced a beat later. And for a `/auth/me` that
 * *failed* it answered false for good: an administrator opening their own
 * bookmark landed on People with nothing saying the pane they asked for
 * exists.
 *
 * **There are two such panes now**, on two different tiers: `server` is the
 * operator's and `sign-in` is the administrator's. Both are addresses somebody
 * can hold without being able to open, so both need the four states — and the
 * guard is written once over the two rather than copied, because the original
 * bug was a single expression and two copies of its replacement would be two
 * places for it to come back. These tests run over both.
 *
 * `renderToStaticMarkup` with a seeded cache. `window` is stubbed to the one
 * field the navigation shim reads, because a hash router with no location
 * answers `/` and every state would be the same state.
 */
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getBootstrapQueryKey } from "~/api/generated/meta/meta";
import { Configuration } from "~/ui/Configuration";

const had = Object.getOwnPropertyDescriptor(globalThis, "window");

/** The address under test. Mutated by `at` below, read by the shim. */
const location = { hash: "#/configuration/server" };

/** Point the router at a pane. */
function at(pane: string) {
  location.hash = `#/configuration/${pane}`;
}

beforeAll(() => {
  /* The shim reads `window.location.hash` and nothing else during a render —
     its listeners go on in an effect, which a static render never runs. */
  Object.defineProperty(globalThis, "window", {
    configurable: true,
    value: { location },
  });
});
afterAll(() => {
  if (had) Object.defineProperty(globalThis, "window", had);
  else delete (globalThis as { window?: unknown }).window;
});

/** What `/auth/me` answered, or how it failed to. */
function draw(
  me?: { role: string } | { failed: true } | { noRole: true },
  deployment = "self-hosted",
): string {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false, retryOnMount: false } },
  });
  cache.setQueryData(getBootstrapQueryKey(), {
    version: "0.63.0",
    eventsPath: "/api/v1/events",
    authModes: ["password"],
    deployment,
  });
  if (me && "role" in me) {
    cache.setQueryData(getMeQueryKey(), { user: { id: "u_1", username: "kevin", role: me.role } });
  } else if (me && "noRole" in me) {
    /* A 200 with a body this client cannot get a role out of. */
    cache.setQueryData(getMeQueryKey(), { user: { id: "u_1", username: "kevin" } });
  } else if (me && "failed" in me) {
    const entry = cache.getQueryCache().build(cache, { queryKey: getMeQueryKey() } as never);
    entry.setState({
      status: "error",
      error: Object.assign(new Error("Something went wrong."), { status: 500 }),
      fetchStatus: "idle",
      errorUpdatedAt: Date.now(),
      errorUpdateCount: 1,
    } as never);
  }
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <Configuration />
    </QueryClientProvider>,
  );
}

/** People is unmistakable: it is the only one of the four with this heading. */
const isPeople = (html: string) => html.includes("<h1>People</h1>");

/** Both tiered panes, for the states that are the same on either. */
const TIERED = ["server", "sign-in"];

describe.each(TIERED)("opening %s, a pane not everybody is listed", (pane) => {
  beforeAll(() => at(pane));

  /**
   * **Pending is not refusal.** Neither candidate is drawn, because neither
   * is known to be right — the shape both share is, and it carries no title,
   * since naming a pane is already an answer about whose it is.
   */
  it("draws neither pane while the role is still being read", () => {
    const html = draw();
    expect(isPeople(html)).toBe(false);
    expect(html).toContain("settling");
    expect(html).not.toContain("Telemetry");
    expect(html).not.toContain("That did not load");
  });

  /**
   * **A read that failed is not a member.** The question is answerable and
   * nobody has answered it, so it says so and offers the read again rather
   * than quietly landing an administrator somewhere else.
   */
  it("says the role could not be read, and offers it again, when the read failed", () => {
    const html = draw({ failed: true });
    expect(isPeople(html)).toBe(false);
    expect(html).toContain("That did not load");
    expect(html).toContain("Try again");
  });

  /** And the 200-with-no-role variant reaches the same screen. */
  it("says the same when the server answered with no role in it", () => {
    const html = draw({ noRole: true });
    expect(isPeople(html)).toBe(false);
    expect(html).toContain("That did not load");
    expect(html).toContain("Try again");
  });

  /**
   * **Only a role that arrived and says no falls back.** A moved pane must
   * not become a forbidden one, so a member gets the pane the destination
   * opens on rather than *you cannot see this*.
   */
  it("falls back to People for a member, once that is what the role says", () => {
    expect(isPeople(draw({ role: "member" }))).toBe(true);
  });

  /** An administrator gets the pane they asked for, on either tier. */
  it("draws it for a self-hosted administrator", () => {
    const html = draw({ role: "admin" });
    expect(isPeople(html)).toBe(false);
  });
});

/**
 * **`This Firetower` holds two sub-panes, and the index is the only way
 * between them.**
 *
 * There is no rail row for a sub-pane, so a sub-pane drawn without the index
 * is one you can reach and cannot leave — which is the defect that took the
 * Settings door out of the rail and put `SettingsIndex` into the page. `Mail`
 * was written as a section at the foot of the deployment pane, so it brought
 * no page chrome with it and rendered without the index on its own address.
 *
 * Asserted by driving both addresses, because the index is drawn by `Section`
 * rather than by either pane — so a pane that forgets to be a `Section`
 * loses it silently and nothing else fails.
 */
describe("the This Firetower sub-navigation", () => {
  it.each(["server", "server/mail"])("draws the index on %s", (where) => {
    at(where);
    const html = draw({ role: "admin" });
    expect(html).toContain('<nav class="snav" aria-label="This Firetower">');
    expect(html).toContain("Deployment");
    expect(html).toContain("Mail");
  });

  /** Each address draws its own pane, with its own head. */
  it("opens on the deployment itself and on Mail by name", () => {
    at("server");
    expect(draw({ role: "admin" })).toContain("<h1>This Firetower</h1>");
    at("server/mail");
    expect(draw({ role: "admin" })).toContain("<h1>Mail</h1>");
  });

  /** And it is this pane's index, not something every pane carries. */
  it("does not draw it on an Organisation pane", () => {
    at("sign-in");
    const html = draw({ role: "admin" });
    expect(html).not.toContain('aria-label="This Firetower"');
    expect(html).toContain("<h1>Sign-in</h1>");
  });
});

describe("what each tier answers for a hosted tenant", () => {
  /**
   * **D4.** The deployment pane is the operator's, and a hosted tenant is not
   * the operator. It is **absent**, so its address falls back to the pane the
   * destination opens on rather than drawing a greyed version of somebody
   * else's screen.
   */
  it("does not draw This Firetower for a hosted administrator", () => {
    at("server");
    const html = draw({ role: "admin" }, "hosted");
    expect(html).not.toContain("<h1>This Firetower</h1>");
    expect(isPeople(html)).toBe(true);
  });

  /**
   * **And Sign-in is drawn, which is the gap the third tier closed.** Policy
   * is the organisation's on both shapes: a hosted tenant does not operate
   * their container and does own what their people sign in with.
   */
  it("does draw Sign-in for a hosted administrator", () => {
    at("sign-in");
    const html = draw({ role: "admin" }, "hosted");
    expect(isPeople(html)).toBe(false);
    expect(html).toContain("<h1>Sign-in</h1>");
  });

  /** A member gets neither, on either shape. */
  it.each(TIERED)("falls back to People for a hosted member — %s", (pane) => {
    at(pane);
    expect(isPeople(draw({ role: "member" }, "hosted"))).toBe(true);
  });
});
