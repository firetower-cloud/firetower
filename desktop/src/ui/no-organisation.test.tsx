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

function stubWindow() {
  vi.stubGlobal("window", {
    localStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
    location: { hash: "#/", search: "", origin: "https://acme.example", protocol: "https:" },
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
