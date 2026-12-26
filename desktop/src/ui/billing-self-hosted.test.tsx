/**
 * **A self-hosted Firetower sees no new route, no new control and no new
 * behaviour.**
 *
 * The hardest standing constraint on this seam, and the reason this file is
 * on its own rather than folded into `billing.test.tsx`: it is the
 * regression somebody will cause, and a test about it should be findable by
 * its name.
 *
 * Almost every Firetower is self-hosted. There is no `AppState::selling`, so
 * there is no subscription to draw, no route mounted behind the pane, and no
 * feature here to be told you do not have. The pane is **absent rather than
 * greyed**, which is `config/organisation.ts`'s own rule: *"a disabled pane
 * invites a support question; an absent one does not."*
 *
 * Three things are pinned, because the pane could leak through any of them:
 *
 * * the **rail** must draw no row — `panesFor`;
 * * the **address** must not resolve to it — `Configuration`, which answers
 *   People exactly as it already does for the deployment pane;
 * * a **member** of a deployment that does sell gets the same, because a
 *   subscription has no per-person narrowing and there is no reduced version
 *   of it to show.
 *
 * **And a fourth, since the machine classes arrived.** A class is called
 * `Linux ARM Large EU` now and carries an hourly rate, a monthly figure and
 * an architecture. None of that may reach a Firetower with no supplier:
 * `api::router_for` does not mount the machines routes without one, so
 * `GET /v1/machines/shapes` is a 404 and there is no catalogue to draw —
 * and the one control that survives on that installation, *Add a machine*,
 * has to say nothing about price or architecture when it has no shapes to
 * say it about. There is no setting to turn any of this off, because there
 * is nothing to turn off.
 */
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import type { Host, Me, Shape, User } from "~/api/generated/model";
import { mayManageBilling, panesFor } from "~/ui/config/organisation";
import { FIRST, PANES } from "~/ui/config/panes";
import { paneAt } from "~/ui/config/panes";
/* **Imported at the top rather than awaited inside the test**, which is
   `configuration-route.test.tsx`'s arrangement: the navigation shim takes
   over `window.history` when its module first runs, and it only skips that
   where there is no `window` at all. A dynamic import inside the test runs
   it against the stub below, which has a location and no history. */
import { Configuration } from "~/ui/Configuration";

const had = Object.getOwnPropertyDescriptor(globalThis, "window");

beforeAll(() => {
  /* The navigation shim reads `window.location.hash` and nothing else during
     a render; with no location a hash router answers `/` and every state
     would be the same state. `configuration-route.test.tsx` stubs it the
     same way, for the same reason. */
  Object.defineProperty(globalThis, "window", {
    configurable: true,
    value: { location: { hash: "#/configuration/billing" } },
  });
});
afterAll(() => {
  if (had) Object.defineProperty(globalThis, "window", had);
  else delete (globalThis as { window?: unknown }).window;
});

const ADMIN: User = {
  id: "u_kevin",
  username: "kevin",
  slug: "kevin",
  email: "kevin@acme.com",
  role: "admin",
  orgId: "org_1",
  mustChangePassword: false,
  disabled: false,
};
const MEMBER: User = { ...ADMIN, id: "u_ana", username: "ana", role: "member" };

const me = (user: User, canManageBilling: boolean): Me => ({
  user,
  organization: { id: "org_1", name: "Acme" },
  current: { id: "org_1", name: "Acme" },
  organizations: [],
  canManageBilling,
});

const listed = (user: User, canManageBilling: boolean) =>
  panesFor("self-hosted", user, me(user, canManageBilling)).map((p) => p.at);

describe("the rail draws no Billing row where there is no billing", () => {
  it("leaves it out for a self-hoster", () => {
    expect(listed(ADMIN, false)).not.toContain("billing");
    /* **And nothing else is taken with it.** The list was five panes written
       out here; it is the sixteen-row index minus the one row, so what is
       asserted is the subtraction rather than a second copy of the index —
       which is the drift this change removed. */
    expect(listed(ADMIN, false), "the rest of the index is untouched").toEqual(
      PANES.flatMap((g) => g.items.map((i) => i.at)).filter((at) => at !== "billing"),
    );
  });

  /** A capability nobody asked about is a capability that is false. */
  it("leaves it out when nothing says otherwise at all", () => {
    expect(panesFor("self-hosted", ADMIN).map((p) => p.at)).not.toContain("billing");
    expect(mayManageBilling(undefined)).toBe(false);
    expect(mayManageBilling(null)).toBe(false);
    expect(mayManageBilling({})).toBe(false);
  });

  /**
   * **And not for a member of a deployment that does sell.** Usage and the
   * Vault are ungated because the server narrows them per person; a
   * subscription has no per-person narrowing, so there is no reduced version
   * of this to draw.
   */
  it("leaves it out for a member", () => {
    expect(listed(MEMBER, false)).not.toContain("billing");
  });

  /**
   * **The control.** Without this the three above pass on a `panesFor` that
   * never lists Billing for anybody.
   */
  it("lists it for an administrator where organisations are sold", () => {
    const panes = listed(ADMIN, true);
    expect(panes).toContain("billing");
    /* Between Access and *What it cost*, which is where `panes.ts` puts it
       and the order the panel follows: the group label is written over the
       row by position. */
    expect(panes.indexOf("billing")).toBe(panes.indexOf("directories") + 1);
    expect(panes.indexOf("billing")).toBeLessThan(panes.indexOf("usage"));
  });
});

describe("the address does not resolve to a pane a self-hoster cannot have", () => {
  /** Being in the index is what makes the address resolve rather than fall
   *  back to Repositories; it is not what makes the pane reachable. */
  it("is in the index, so the address is not a fallback to somewhere else", () => {
    expect(paneAt("/configuration/billing")).toBe("billing");
  });

  /**
   * **And the screen is People.** The same answer `Configuration` already
   * gives for the deployment pane, which is what makes *no new route*
   * true of the address and not only of the rail.
   */
  /* **Re-pointed from People to Repositories.** `Configuration.tsx` read
     `opensOn()` for the fallback, which answered *people* while `panes.ts`
     said *repositories* — two functions for one question. Settings opens on
     the first row of its own menu, so the refused address falls back there
     too. */
  it("draws Repositories at /configuration/billing for a self-hoster", () => {
    const cache = new QueryClient({
      defaultOptions: { queries: { retry: false, refetchOnMount: false } },
    });
    cache.setQueryData(getMeQueryKey(), me(ADMIN, false));
    const html = renderToStaticMarkup(
      <QueryClientProvider client={cache}>
        <Configuration />
      </QueryClientProvider>,
    );
    expect(html).not.toContain('data-testid="billing-pane"');
    expect(html).not.toContain("Cards, invoices and cancelling are on Stripe.");
    expect(html, "it fell through to something other than Repositories").toContain("<h1>Repositories</h1>");
    expect(FIRST).toBe("repositories");
  });
});

/**
 * **The machine classes, which a self-hoster has none of.**
 *
 * The rail and the address are pinned above; this is the other route a
 * price could take onto a self-hosted screen, which is a component drawing
 * one from an empty catalogue rather than a pane being listed.
 */
describe("no machine class, and no figure from one, on a Firetower with no supplier", () => {
  const verb = async (canRent: boolean, shapes: Shape[]) => {
    const { AddMachineVerb } = await import("~/ui/config/AddMachine");
    const cache = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    return renderToStaticMarkup(
      <QueryClientProvider client={cache}>
        <AddMachineVerb
          canRent={canRent}
          shapes={shapes}
          onConnect={() => {}}
          onCreate={() => {}}
        />
      </QueryClientProvider>,
    );
  };

  /**
   * **One verb, one press, and no money on it.** `canRent` is false on
   * every installation that does not rent, and the collapsed control is
   * what it draws: no menu, no chevron, no *From …* line and no class.
   */
  it("draws the bare verb, with no price and no class on it", async () => {
    const html = await verb(false, []);
    expect(html).toContain("Add a machine");
    for (const leak of ["From", "/h", "/mo", "ARM", "x86", "Linux ARM Large EU"]) {
      expect(html, `${leak} reached a self-hoster`).not.toContain(leak);
    }
  });

  /**
   * **And an empty catalogue is silent on a deployment that does rent.**
   * The 404 and the empty list are different answers to the same question
   * and both of them mean *there is nothing to price*; a *From …* line
   * composed from no shapes would be a figure invented on the client.
   */
  it("says nothing when the catalogue answered with nothing", async () => {
    const html = await verb(true, []);
    expect(html).toContain("Add a machine");
    expect(html).not.toContain("From");
    expect(html).not.toContain("/mo");
  });

  /**
   * **The line that a rented machine's row carries is a rented machine's.**
   * Every machine on a self-hosted installation is one somebody connected
   * over ssh, so it has no lease, no class and nothing new on it — the same
   * line it has always had.
   */
  it("leaves a machine nobody rented reading exactly as it did", async () => {
    const { saidOf } = await import("~/ui/config/Machines");
    const mine = {
      id: "h_1",
      name: "atlas",
      path: "/",
      state: "Online",
      compute: { kind: "Server", host: "10.0.0.4" },
      cpus: 8,
      memoryMb: 16_384,
      workerVersion: "0.80.0",
    } as unknown as Host;
    /* No catalogue at all is what a self-hoster has; no lease is what every
       machine on one has. Either alone must be enough. */
    expect(saidOf(mine, [])).toBe("8 vCPU · 16 GB · worker 0.80.0");
  });
});
