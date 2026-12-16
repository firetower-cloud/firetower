/**
 * Signed in, and in no organisation.
 *
 * ## The before, which is what every case here is written against
 *
 * `GET /api/v1/setup` answers `completed: false` to a request acting in no
 * organisation — correctly, there is nothing onboarded — so `useGate` read
 * `setup: true` and `Gate` drew the wizard. On a cloud control plane the
 * installation *is* named, so that screen rendered **"{somebody else's
 * organisation} is set up"** over a button calling `complete_setup`, which
 * refuses without an organisation and whose refusal `Setup.tsx` does not
 * render. The button did nothing, for ever.
 *
 * So every case below seeds `/setup` with `completed: false` and a named
 * organisation. **That is the bait**: with an unnamed installation, or with
 * `completed: true`, these would pass against the build they exist to
 * refuse.
 *
 * ## Driven rather than constructed
 *
 * The door is reached through the real `OrgProvider` and the real `useGate`
 * from a seeded `/auth/me`, which is where the decision actually lives. A
 * test that handed `Gate` a prop saying *you are unplaced* would pass against
 * a `useGate` that never computes it.
 *
 * `renderToStaticMarkup` with a seeded cache, as the rest of `ui/` does —
 * there is no DOM in this suite.
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getSetupStateQueryKey } from "~/api/generated/setup/setup";
import { getBootstrapQueryKey } from "~/api/generated/meta/meta";
import * as copy from "~/ui/org-copy";
import { orgChrome, type OrgChrome } from "~/ui/orgs";
import type { Backend } from "~/fleet";

const ACME = { id: "o_acme", name: "Acme", role: "admin" };
/** The installation's own organisation, which is somebody else's here. */
const WESTLABS = "Westlabs";
const BILLING = "https://firetower.com/new-organisation";

const BACKEND: Backend = {
  id: "e1",
  url: "https://ft.westlabs.test",
  user: "ana",
  org: WESTLABS,
  mark: "We",
  reach: "live",
};

function stubWindow(hash = "#/") {
  vi.stubGlobal("window", {
    localStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
    location: { hash, search: "", origin: "https://acme.example", protocol: "https:" },
    history: { pushState: () => {}, replaceState: () => {}, back: () => {}, forward: () => {} },
    addEventListener: () => {},
    removeEventListener: () => {},
    setTimeout: () => 0,
    innerWidth: 1440,
  });
}

/** `/auth/me`, with however many memberships. */
const me = (orgs: typeof ACME[]) => ({
  user: {
    id: "u_ana",
    username: "ana@acme.com",
    email: "ana@acme.com",
    role: "member",
    mustChangePassword: false,
  },
  /** The **installation's**, which is not this person's and never moves. */
  organization: { id: "o_west", name: WESTLABS },
  organizations: orgs,
  current: orgs[0] ? { id: orgs[0].id, name: orgs[0].name } : null,
});

/**
 * The cache a browser is holding by the time the gate decides.
 *
 * `/setup` is seeded with the answer that used to draw the wizard — not
 * finished, and naming an organisation. See the header.
 */
/**
 * What `/bootstrap` has done by the time the gate decides.
 *
 * Three states, because a read has three and the door has to tell them
 * apart: it **answered**, it is still **asking**, or it **failed**. The third
 * is not a variant of the second — `data` is undefined in both, which is
 * exactly how the failure used to be drawn as an answer.
 */
type Bootstrap = "answered" | "asking" | "failed";

async function cache(
  orgs: typeof ACME[],
  billingUrl: string | null,
  bootstrap: Bootstrap = "answered",
) {
  /* `retryOnMount: false` is what makes the failed case reach the component
     at all, and it is worth knowing why rather than copying. While
     react-query is still *retrying* a failed read it reports `isPending`,
     not `isError` — so the old guard held, correctly, for as long as the
     retries ran. The wrong half was drawn only once the read had settled
     into a failure nobody was retrying, which is the state this reproduces
     and the state a browser reaches a few seconds in. */
  const c = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false, retryOnMount: false } },
  });
  c.setQueryData(getMeQueryKey(), me(orgs));
  c.setQueryData(getSetupStateQueryKey(), {
    needsPassword: false,
    needsOrganization: false,
    needsGithub: false,
    publicUrl: "https://ft.westlabs.test",
    completed: false,
    organization: { id: "o_west", name: WESTLABS },
  });
  /* Deliberately left unseeded for one case: in a browser this read starts
     on every page load, and nothing in the app seeds it. */
  if (bootstrap === "answered") {
    c.setQueryData(getBootstrapQueryKey(), {
      version: "0.78.0",
      eventsPath: "/events",
      authModes: ["password", "code+password"],
      organization: WESTLABS,
      billingUrl,
    });
  }
  /* **A real failed read, through the client's own path**, rather than a
     hand-built cache entry. The product reads this with `useBootstrap`, and
     what it branches on is the status react-query derives — so a fixture
     that set the status itself would be asserting against a shape this test
     invented. Letting a rejecting `queryFn` run leaves the query in the
     state a refused request leaves it in. */
  if (bootstrap === "failed") {
    await c
      .fetchQuery({
        queryKey: getBootstrapQueryKey(),
        queryFn: () => Promise.reject(new Error("the control plane did not answer")),
        retry: false,
      })
      .catch(() => {});
  }
  return c;
}

/** The gate, inside the providers the window draws it in. */
async function gate(
  orgs: typeof ACME[],
  {
    billingUrl = BILLING as string | null,
    bootstrap = "answered" as Bootstrap,
  }: { billingUrl?: string | null; bootstrap?: Bootstrap } = {},
): Promise<{ html: string; client: QueryClient }> {
  vi.resetModules();
  stubWindow();
  const [{ Gate }, { OrgProvider }] = await Promise.all([
    import("~/ui/Gate"),
    import("~/ui/orgs"),
  ]);
  const client = await cache(orgs, billingUrl, bootstrap);
  const html = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <OrgProvider backendId={BACKEND.id} reach="live">
        <Gate backend={BACKEND} onForgot={() => {}}>
          <main data-testid="the-work">the work</main>
        </Gate>
      </OrgProvider>
    </QueryClientProvider>,
  );
  return { html, client };
}

/**
 * The same gate, handed an `orgChrome` **outright** rather than letting
 * `OrgProvider` build one.
 *
 * `OrgProvider` decides `gone` from a transition — it has to have *seen* an
 * organisation in `current` before watching it leave — and this suite renders
 * once, to a static string, with no DOM and no second pass. So the state a
 * delete leaves behind is unreachable through the provider here.
 *
 * What keeps this honest is that the value handed over is **built by the real
 * `orgChrome`** from the `/auth/me` a deleted organisation actually produces.
 * The fixture is that function's output, not a state written out by hand, so
 * it cannot drift from what the app computes — and `useGate`'s reading of it
 * is still the code under test.
 */
async function gateGiven(
  chrome: OrgChrome,
  { hash = "#/", billingUrl = BILLING as string | null }: { hash?: string; billingUrl?: string | null } = {},
): Promise<{ html: string; client: QueryClient }> {
  vi.resetModules();
  stubWindow(hash);
  const [{ Gate }, { OrgsGiven }] = await Promise.all([import("~/ui/Gate"), import("~/ui/orgs")]);
  const client = await cache([], billingUrl);
  const html = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <OrgsGiven value={{ chrome, pending: null, trouble: null, stale: false, switchTo: () => {} }}>
        <Gate backend={BACKEND} onForgot={() => {}}>
          <main data-testid="the-work">the work</main>
        </Gate>
      </OrgsGiven>
    </QueryClientProvider>,
  );
  return { html, client };
}

/**
 * `/auth/me` as it answers once the organisation this page was in has been
 * deleted: no memberships left, and no current organisation.
 */
const afterTheDelete = () =>
  orgChrome({ me: { organizations: [], current: null }, answered: true, lastSeen: ACME, reach: "live" });

beforeEach(() => vi.unstubAllGlobals());

/* ── 1 · The door, in place of the wizard ─────────────────────────────── */

describe("a session with no membership", () => {
  /** **The acceptance criterion, as one assertion each way.** */
  it("reaches the door and not the setup wizard", async () => {
    const { html } = await gate([]);
    expect(html).toContain('data-testid="org-unplaced"');
    /* `Setup`'s two headings, neither of which may appear. The first is the
       one that carried the disclosure. */
    expect(html).not.toContain("is set up");
    expect(html).not.toContain("Name this Firetower");
    /* And the body is replaced: it is a door, not an explanation beside the
       work. Seven destinations' worth of organisation-scoped reads are not
       mounted because of this line. */
    expect(html).not.toContain('data-testid="the-work"');
  });

  /**
   * **The self-hosted regression, and the control on the case above.**
   *
   * The same `/setup` answer — not finished, organisation named — for
   * somebody who *is* in an organisation still draws the wizard, exactly as
   * it always has. Without this, the assertion above holds for a `Gate` that
   * had stopped drawing `Setup` at all.
   */
  it("leaves the wizard where it is for a first administrator", async () => {
    const { html } = await gate([ACME]);
    expect(html).toContain("is set up");
    expect(html).not.toContain('data-testid="org-unplaced"');
    expect(html).not.toContain('data-testid="the-work"');
  });
});

/* ── 2 · The read that is not fired ───────────────────────────────────── */

describe("while the door is up", () => {
  /**
   * **`GET /api/v1/setup` is not asked**, which is the reason this is a door
   * rather than a gate.
   *
   * It reads `state.connections`, which resolves the *installation's*
   * organisation — so asking it on behalf of somebody in no organisation is
   * an organisation-scoped read fired for a person with no claim on that
   * organisation.
   *
   * Read off the query the real hook created, rather than off a `fetch` spy:
   * there is no DOM here, so nothing fetches either way and a spy would be
   * green against a build that asks for it.
   */
  const enabledFor = (client: QueryClient, key: readonly unknown[]) =>
    (
      client
        .getQueryCache()
        .getAll()
        .find((q) => JSON.stringify(q.queryKey) === JSON.stringify(key))
        ?.options as { enabled?: unknown } | undefined
    )?.enabled;

  it("asks the server nothing about an organisation", async () => {
    const { client } = await gate([]);
    expect(enabledFor(client, getSetupStateQueryKey())).toBe(false);
  });

  /* The control. With a membership the same read is on, so the assertion
     above is about this state rather than about a query that is never
     enabled for anybody. */
  it("asks it as it always did once there is one", async () => {
    const { client } = await gate([ACME]);
    expect(enabledFor(client, getSetupStateQueryKey())).not.toBe(false);
  });
});

/* ── 3 · The disclosure ───────────────────────────────────────────────── */

describe("the door", () => {
  /**
   * **It names no organisation this person is not in.**
   *
   * The bait is in the fixture and it is in three places at once:
   * `/auth/me`'s `organization`, `/setup`'s `organization` and
   * `/bootstrap`'s. All three carry the installation's name, which is what
   * the wizard used to print, so a screen that reached for any of them
   * fails here.
   */
  it("names no organisation", async () => {
    const { html } = await gate([]);
    expect(html).not.toContain(WESTLABS);
  });

  /* The control: the name is genuinely in the cache, and the wizard still
     prints it for somebody who is in it. Without this the assertion above
     would hold for a fixture that never had a name to leak. */
  it("is a name the wizard does print for a member", async () => {
    const { html } = await gate([ACME]);
    expect(html).toContain(`${WESTLABS} is set up`);
  });

  /** Every string and every id the approved drawing names, verbatim. */
  it("says what the drawing says, where organisations can be bought", async () => {
    const { html } = await gate([]);
    expect(html).toContain(">Set up an organisation<");
    expect(html).toContain("Or wait for an invitation to ana@acme.com.");
    expect(html).toContain(">Set one up<");
    expect(html).toContain(">Sign out<");
    for (const id of [
      "org-unplaced",
      "org-unplaced-wait",
      "org-unplaced-create",
      "org-unplaced-signout",
    ]) {
      expect(html, `${id} is missing`).toContain(`data-testid="${id}"`);
    }
    /* The rail is not drawn, which the drawing's state table says as
       *absent* rather than as a styling note: with no organisation there is
       no mark to put in it. */
    expect(html).not.toContain('data-testid="org-control"');

    /* **And the line that said where the money goes is gone.**
       `You pay for it on firetower.com.` stopped being true when the control
       stopped opening a browser: nothing leaves for a billing site any more.
       Asserted as absent rather than deleted quietly, because it is a string
       a reader of the approved artifact will go looking for. */
    expect(html).not.toContain('data-testid="org-unplaced-where"');
    expect(html).not.toContain("You pay for it on");
  });

  /**
   * **And where they cannot, which is every self-hosted installation.**
   *
   * The drawing does not name this state. *Set up an organisation* over a
   * screen with no way to set one up would be a promise the surface does not
   * keep, so the heading states what is true and the line under it carries
   * the remedy.
   */
  it("offers no purchase where the deployment sells nothing", async () => {
    const { html } = await gate([], { billingUrl: null });
    expect(html).toContain(">You are not in an organisation<");
    expect(html).toContain("Ask an administrator to invite ana@acme.com.");
    expect(html).toContain('data-testid="org-unplaced-signout"');
    expect(html).not.toContain('data-testid="org-unplaced-create"');
    expect(html).not.toContain('data-testid="org-unplaced-where"');
    expect(html).not.toContain("Set up an organisation");
    expect(html).not.toContain("You pay for it on");
  });

  /**
   * **Nothing at all until `/bootstrap` has answered.**
   *
   * Which of the two doors this is depends on `billingUrl`, and in a browser
   * that read starts on every page load — nothing seeds it. Drawn eagerly it
   * says *You are not in an organisation*, with no way to set one up, and
   * changes its mind a round trip later. `orgs.tsx` takes the same line about
   * the mark in the rail and for the same reason.
   */
  it("draws nothing rather than the wrong half of itself", async () => {
    const { html } = await gate([], { bootstrap: "asking" });
    expect(html).not.toContain("You are not in an organisation");
    expect(html).not.toContain("Set up an organisation");
    expect(html).not.toContain('data-testid="org-unplaced"');
    /* And it is not the wizard either, which is what falling through would
       have drawn. */
    expect(html).not.toContain("is set up");
    expect(html).not.toContain('data-testid="the-work"');
  });

  /**
   * **And nothing when it has failed, which is the same guard's other half.**
   *
   * `boot.data` is undefined while a read is in flight *and* after it has
   * been refused, so `billingUrl` reads null for both — and null is not a
   * missing answer here, it is a specific one: *this deployment sells no
   * organisations*. A guard that asked only whether the read was still
   * pending therefore drew the **self-hosted** half over a failed read, and
   * told somebody paying for Firetower Cloud to go and ask an administrator
   * for an invitation, on the one screen whose job is to let them buy.
   *
   * It is the same bug class as the case above and on the same line:
   * `9caa6d4f` added that guard for pending and stopped there.
   *
   * The sentence asserted is the self-hosted one in particular, not merely
   * the absence of a door. A test that only checked `org-unplaced` was gone
   * would pass against a build that drew the *buying* half on a failed read,
   * which is wrong in the other direction and just as untrue.
   */
  it("draws nothing rather than the self-hosted half when /bootstrap fails", async () => {
    const { html } = await gate([], { bootstrap: "failed" });
    expect(html).not.toContain("Ask an administrator to invite ana@acme.com.");
    expect(html).not.toContain("You are not in an organisation");
    expect(html).not.toContain("Set up an organisation");
    expect(html).not.toContain('data-testid="org-unplaced"');
    expect(html).not.toContain("is set up");
    expect(html).not.toContain('data-testid="the-work"');
  });

  /**
   * **The control, and the case above is worth nothing without it.**
   *
   * The deployment in that fixture genuinely is a cloud one — `billingUrl`
   * is set — so what the failed read cost somebody was the half of the door
   * that lets them buy. Without this, the assertion above would hold for a
   * fixture that never had anything to sell, and for a `Gate` that had
   * stopped drawing the door at all.
   */
  it("still draws the buying half once the same read answers", async () => {
    const { html } = await gate([]);
    expect(html).toContain(">Set up an organisation<");
    expect(html).toContain('data-testid="org-unplaced-create"');
    expect(html).not.toContain("Ask an administrator to invite ana@acme.com.");
  });

  /**
   * **A self-hoster sees no change, which is the standing constraint.**
   *
   * The half that is correct for an installation that sells nothing is
   * reached from an **answered** read saying so, and it still is. What the
   * fix removed is only the path to it from a read that said nothing at all.
   */
  it("leaves the self-hosted half exactly where it was", async () => {
    const { html } = await gate([], { billingUrl: null });
    expect(html).toContain(">You are not in an organisation<");
    expect(html).toContain("Ask an administrator to invite ana@acme.com.");
    expect(html).not.toContain('data-testid="org-unplaced-create"');
  });

  /**
   * **The control routes and creates nothing**, which is the acceptance
   * criterion `provisioning.rs` is behind: it rejected letting a tenant mint
   * tenants, and a *Set one up* that called an endpoint here would be that
   * decision undone by a button.
   *
   * **It is still true now that the button leads somewhere.** The endpoint
   * exists and is session-authed, and the thing this asserts is that *this
   * screen* does not reach it: what the control does is navigate, and the
   * call is made three screens along where somebody has typed a name and a
   * billing address. A press here still charges nobody and creates nothing.
   *
   * Read off the source, which is what can answer it: there is no DOM in
   * this suite, so no press can be driven, and the claim is about what the
   * file is able to do rather than about one render of it.
   */
  it("reaches no endpoint of this Firetower", () => {
    const whole = readFileSync(new URL("./NoOrganisation.tsx", import.meta.url), "utf8");
    /* **The code, not the prose.** The header names
       `POST /api/v1/organizations/for-me` — the call the flow three screens
       along makes, which is the whole point of this screen not making it —
       so an assertion over the file as written would be red for saying
       so. */
    const source = whole.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
    // The control on the stripping: the comments really did carry it.
    expect(whole).toContain("/api/v1/");
    expect(source).not.toContain("/api/v1/");
    /* `useLogout` is the one request this screen can make, and it is the way
       out rather than the way on. Named, so the assertion above cannot be
       satisfied by a file that reaches an endpoint through a generated hook
       nobody listed. */
    expect([...source.matchAll(/use[A-Z]\w*\(/g)].map((m) => m[0]).sort()).toEqual([
      "useBackendKey(",
      "useLogout(",
      "useMutation(",
    ]);
    /* **And the control routes rather than calling.**
       `openExternal(billingUrl)` was here. It is a `navigate` now, and the
       address is the flow's first step — which is on this surface, so there
       is no browser to open and nothing to parse the billing URL for. */
    expect(source).toContain('navigate("/organisation/pay")');
    expect(source).not.toContain("openExternal");
    /* Nothing generated is imported but the way out. A second generated hook
       here is a request this screen can make. */
    expect([...source.matchAll(/from "~\/api\/generated\/[^"]+"/g)].map((m) => m[0])).toEqual([
      'from "~/api/generated/auth/auth"',
    ]);
  });
});

/* ── 4 · Where the money goes, which is no longer a sentence ─────────────

   `siteOf` and `copy.paidOn` were here, with two tests over them. Both are
   deleted rather than reworded: the control routes in-app, nothing parses
   the billing address, and *You pay for it on firetower.com.* would be
   false. What replaces them is the assertion above that neither the string
   nor its `data-testid` is drawn, and the money fact now lives on the card
   step where the amount is known. */

/* ── 5 · The organisation you deleted yourself ────────────────────────────

   0.82.0 shipped the delete and the owner of a cloud organisation used it on
   his own. What he got was the screen section 1 exists to make unreachable —
   *"This Firetower is set up"* over an **Open Firetower** button — because
   the door was keyed on `unplaced` and a delete does not leave you
   `unplaced`. It leaves you `gone` with nothing in `others`: this page had
   *seen* the organisation, so `orgChrome` can name what went, and the guard
   that only asked about `unplaced` read false and fell through to the
   wizard.

   Both states are zero memberships. The gate's question is whether `Setup`
   is a screen this person can do anything with, and it is not either way —
   `complete_setup` refuses without an organisation. */

describe("a session whose last organisation has just been deleted", () => {
  /**
   * **The fixture is the real `orgChrome`'s output**, not a state written
   * out by hand, so it cannot quietly stop being what a delete produces.
   * Asserted first, because everything below is worth nothing if this is
   * some other state.
   */
  it("is `gone` with nothing left, which is not `unplaced`", () => {
    expect(afterTheDelete()).toEqual({ at: "gone", lost: ACME, others: [] });
  });

  /**
   * **The acceptance criterion.** The door, and not the wizard, for somebody
   * who has just deleted their own organisation.
   *
   * `/setup` is seeded `completed: false` with a named installation, as
   * every case in this file is — see the header. That is the bait, and it is
   * the exact answer the server gives a memberless request, so a gate that
   * falls through to `Setup` renders *"is set up"* here and goes red.
   */
  it("reaches the door and not the setup wizard", async () => {
    const { html } = await gateGiven(afterTheDelete());
    expect(html).toContain('data-testid="org-unplaced"');
    expect(html).toContain(">Set up an organisation<");
    expect(html).not.toContain("is set up");
    expect(html).not.toContain("Name this Firetower");
    expect(html).not.toContain('data-testid="the-work"');
  });

  /**
   * **From the pane the delete was pressed on**, which is where the owner
   * actually was. `#/configuration/server` belongs to the organisation that
   * has just ceased to exist, and the door is owed from any address — the
   * navigation in `deleted` moves him off it, but a door that only worked at
   * the root would be a fix that depended on the redirect landing.
   */
  it("reaches it from the configuration pane it was pressed on", async () => {
    const { html } = await gateGiven(afterTheDelete(), { hash: "#/configuration/server" });
    expect(html).toContain('data-testid="org-unplaced"');
    expect(html).not.toContain("is set up");
  });

  /**
   * **`GET /api/v1/setup` is not asked either**, which section 2 requires of
   * the other memberless state for the same reason: it resolves the
   * *installation's* organisation, and this account has no claim on it.
   */
  it("asks the server nothing about an organisation", async () => {
    const { client } = await gateGiven(afterTheDelete());
    const q = client
      .getQueryCache()
      .getAll()
      .find((x) => JSON.stringify(x.queryKey) === JSON.stringify(getSetupStateQueryKey()));
    expect((q?.options as { enabled?: unknown } | undefined)?.enabled).toBe(false);
  });

  /**
   * **The self-hosted regression, pinned.** Almost every installation is
   * self-hosted, and `NoOrganisation` behaves differently without a
   * `billingUrl`: the remedy there is an invitation, not a purchase. A
   * memberless account on a self-hosted box must keep getting exactly what
   * it gets today.
   *
   * It is reachable there at all because a membership can end without any
   * delete — an administrator revoking the last one leaves this same state
   * on a deployment that sells nothing.
   */
  it("offers no purchase where the deployment sells nothing", async () => {
    const { html } = await gateGiven(afterTheDelete(), { billingUrl: null });
    expect(html).toContain(">You are not in an organisation<");
    expect(html).toContain("Ask an administrator to invite ana@acme.com.");
    expect(html).toContain('data-testid="org-unplaced-signout"');
    expect(html).not.toContain('data-testid="org-unplaced-create"');
    expect(html).not.toContain("Set up an organisation");
    expect(html).not.toContain("is set up");
  });

  /**
   * **And the way out of the door still works from here**, which is the
   * owner's realistic next act: delete one, make another.
   *
   * `NoOrganisation`'s *Set one up* navigates to `/organisation/pay`, and
   * that screen is behind the **same** predicate this change widened. Pinned
   * because the two are only connected by that one expression: narrow the
   * buy branch back to `unplaced` and the door would still draw while its
   * own button led nowhere, which is the dead end this ticket is about
   * wearing a different screen.
   */
  it("can still reach the screen its own button leads to", async () => {
    const { html } = await gateGiven(afterTheDelete(), { hash: "#/organisation/pay" });
    expect(html).toContain('data-testid="org-step"');
    expect(html).not.toContain("is set up");
    expect(html).not.toContain('data-testid="the-work"');
  });

  /**
   * **The control on all of it.** A membership that ended while there are
   * *others* left is not this state: that person is still in an
   * organisation, so the door would be a lie. `OrgGate` owes them
   * `OrgRevoked` with the rows to switch to.
   *
   * Without this, every assertion above would hold for a `useGate` that had
   * simply started answering true to `gone` outright — which would put the
   * buy-or-wait door in front of somebody who has somewhere to go.
   *
   * **Only the door is asserted on, deliberately.** What this state draws
   * *today* is the setup wizard, not `OrgRevoked`: `current` is null, so
   * `/setup` answers `completed: false` for the same reason it does to a
   * memberless request, and `Gate` reaches `Setup` before `OrgGate` is
   * mounted. That is the same family of defect as the one this section
   * fixes, reached from a third direction, and it is **not** this ticket —
   * it is reported on the pull request. Asserting the wizard here would pin
   * a bug in place; asserting `OrgRevoked` would be red for a reason this
   * change is not responsible for.
   */
  it("is not the door for somebody who still has another organisation", async () => {
    const stillSomewhere = orgChrome({
      me: { organizations: [{ id: "o_north", name: "Northwind", role: "member" }], current: null },
      answered: true,
      lastSeen: ACME,
      reach: "live",
    });
    expect(stillSomewhere.at).toBe("gone");
    const { html } = await gateGiven(stillSomewhere);
    expect(html).not.toContain('data-testid="org-unplaced"');
    expect(html).not.toContain("Set up an organisation");
  });
});
