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
 *
 * ## Which deployment these are driven on, after T10
 *
 * The door, the wizard and `OrgRevoked` are **self-hosted screens** now.
 * Where `/bootstrap` answers a `billingUrl`, `Gate` draws the onboarding in
 * place of all three, so a case about one of them is a case about a
 * deployment that sells nothing — and `gate()` defaults to that, where it
 * used to default to a cloud bootstrap and nobody noticed. See its note:
 * three of the cases below are the QA plan's named self-hosted
 * no-regression gate, and until this release they were all cloud.
 *
 * Several cases below now come in pairs, one deployment each. That is on
 * purpose and it is the only thing keeping either half honest: *the door,
 * not the wizard* holds for a `Gate` that had stopped drawing the flow, and
 * *the flow, not the wizard* holds for one that had stopped drawing the
 * door. Neither holds for one that fell through to the wizard, which is the
 * dead end all six sections of this file are about.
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

/**
 * `/auth/me`, with however many memberships and whichever one is being
 * looked at.
 *
 * **`looking` is a parameter rather than `orgs[0]`, because the two come
 * apart** and the gap between them is where this file's last section lives.
 * `current` is the session's `user_sessions.current_org_id`, checked against
 * `memberships` on every request; `organizations` is every membership.
 * Deleting the organisation a session was in sets that column null and leaves
 * the memberships alone — `accounts::delete_organization` says so in as many
 * words — so *memberships with nothing current* is a real answer this
 * endpoint gives, and it is also what a trusted proxy's caller gets, who has
 * no session row to hold one at all.
 */
const me = (orgs: typeof ACME[], looking: typeof ACME | null = orgs[0] ?? null) => ({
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
  current: looking ? { id: looking.id, name: looking.name } : null,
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

/**
 * What `GET /api/v1/setup` answers, as far as a case wants to vary it.
 *
 * **It is a fact about the request, not about the installation**, which is
 * the whole of what section 6 turns on. `organization` is the organisation
 * *this request is acting in* — `principal.org`, resolved from the session
 * and checked against `memberships` on every request — and `setup_state`
 * answers `null` when there is none. The server pins that in
 * `api::setup::tests::a_memberless_account_is_told_no_organisation_name`,
 * with the installation deliberately named so it has something to leak. It
 * is the only thing between somebody acting in no organisation and the
 * wizard now, so it is named here rather than left to be rediscovered.
 */
type SetupAnswer = {
  needsOrganization?: boolean;
  completed?: boolean;
  organization?: { id: string; name: string } | null;
};

async function cache(
  orgs: typeof ACME[],
  billingUrl: string | null,
  bootstrap: Bootstrap = "answered",
  { looking = orgs[0] ?? null, setup = {} as SetupAnswer }: { looking?: typeof ACME | null; setup?: SetupAnswer } = {},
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
  c.setQueryData(getMeQueryKey(), me(orgs, looking));
  c.setQueryData(getSetupStateQueryKey(), {
    needsPassword: false,
    needsOrganization: false,
    needsGithub: false,
    publicUrl: "https://ft.westlabs.test",
    completed: false,
    /* **The default is the bait and it stays the bait.** Every case in
       sections 1 to 5 is about a screen that must not print this name, and
       the overriding of it is section 6's business: the server answers
       `null` here to a request acting in no organisation, and *that* is what
       keeps the wizard away from somebody who still has organisations to
       go to. */
    organization: { id: "o_west", name: WESTLABS },
    ...setup,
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

/**
 * **What `Gate` is wrapped around, which is `OrgGate` and not the work.**
 *
 * `App.tsx` mounts them that way — `Gate > Rail > Boundary > OrgGate >
 * Routes` — and the nesting is the defect in section 6: a `Gate` that
 * short-circuits never renders its children, so the surface that explains a
 * membership ending is two layers inside the thing standing in front of it.
 * A helper that put `<main>` directly under `Gate` could only ever assert
 * *the wizard is gone*, never *the right screen arrived*.
 *
 * So `the-work` now means **both** gates handed over, which is strictly more
 * than it meant before and is what every `not.toContain` about it in this
 * file was already asking for.
 */
function body(): React.ReactNode {
  return <main data-testid="the-work">the work</main>;
}

/**
 * The gate, inside the providers the window draws it in.
 *
 * **`billingUrl` defaults to null — a self-hosted deployment — and it did
 * not use to.**
 *
 * It defaulted to `BILLING`, so every case in this file that did not say
 * otherwise was driving a **cloud** bootstrap. That was invisible while
 * `Gate` drew the same four screens either way. It stopped being invisible
 * with T10, which mounts the onboarding for a cloud session that has not
 * finished onboarding, and it turned out to matter most where it was least
 * expected: the three cases the QA plan names as the **self-hosted**
 * no-regression gate — *still asks a first administrator to name the
 * Firetower*, *still finishes setting up an installation that is named but
 * not onboarded*, *still draws the wizard for a trusted proxy's caller* —
 * were all cloud, and so tested nothing about a self-hosted deployment at
 * all.
 *
 * The door, the wizard and `OrgRevoked` are **self-hosted screens now**:
 * where this deployment sells organisations, `Gate` draws the flow in place
 * of all three. So the default is the deployment they are reached on, and a
 * case that wants the other one says `BILLING` and says why.
 *
 * What the cloud half of each of those states draws instead is
 * `onboarding/self-hosted-gate.test.tsx`'s last block, which is T10's
 * acceptance criterion and is the control on four goldens taken from this
 * same seeding.
 */
async function gate(
  orgs: typeof ACME[],
  {
    billingUrl = null as string | null,
    bootstrap = "answered" as Bootstrap,
    looking = undefined as typeof ACME | null | undefined,
    setup = {} as SetupAnswer,
  }: {
    billingUrl?: string | null;
    bootstrap?: Bootstrap;
    looking?: typeof ACME | null;
    setup?: SetupAnswer;
  } = {},
): Promise<{ html: string; client: QueryClient }> {
  vi.resetModules();
  stubWindow();
  const [{ Gate }, { OrgProvider }, { OrgGate }] = await Promise.all([
    import("~/ui/Gate"),
    import("~/ui/orgs"),
    import("~/ui/OrgGate"),
  ]);
  const client = await cache(orgs, billingUrl, bootstrap, {
    ...(looking === undefined ? {} : { looking }),
    setup,
  });
  const html = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <OrgProvider backendId={BACKEND.id} reach="live">
        <Gate backend={BACKEND} onForgot={() => {}}>
          <OrgGate onSignOut={() => {}}>{body()}</OrgGate>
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
  {
    hash = "#/",
    /** Self-hosted, for the reason [`gate`] gives above. */
    billingUrl = null as string | null,
    setup = {} as SetupAnswer,
  }: { hash?: string; billingUrl?: string | null; setup?: SetupAnswer } = {},
): Promise<{ html: string; client: QueryClient }> {
  vi.resetModules();
  stubWindow(hash);
  const [{ Gate }, { OrgsGiven }, { OrgGate }] = await Promise.all([
    import("~/ui/Gate"),
    import("~/ui/orgs"),
    import("~/ui/OrgGate"),
  ]);
  const client = await cache([], billingUrl, "answered", { setup });
  const html = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <OrgsGiven value={{ chrome, pending: null, trouble: null, stale: false, switchTo: () => {} }}>
        <Gate backend={BACKEND} onForgot={() => {}}>
          <OrgGate onSignOut={() => {}}>{body()}</OrgGate>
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

  /**
   * **Where organisations can be bought there is no door at all now, and
   * this is the case that used to pin its strings.**
   *
   * It asserted the approved drawing's buying half — *Set up an
   * organisation* over *Set one up*, routing to `/organisation/pay` — and
   * that half is unreachable after T10: `Gate` draws the onboarding for a
   * memberless session wherever `billingUrl` is set, so `NoOrganisation`
   * can only ever be rendered with it null. The four ids are named here
   * anyway, as **absent**, because a reader of the approved artifact will
   * come looking for them and is owed the answer in the file that had them.
   *
   * **What replaced the strings.** The flow's own copy module is where the
   * first screen a cloud customer now sees is pinned —
   * `onboarding/onboarding-copy.ts`, checked by
   * `onboarding/surface.test.tsx` — and which screen it is at all is
   * `onboarding/self-hosted-gate.test.tsx`'s criterion. Nothing is left
   * unpinned by this; it is pinned a module along, where the screen went.
   *
   * The rail and the money line it also carried moved to the self-hosted
   * half below, which is the half that still draws.
   *
   * `NoOrganisation.tsx` itself is deliberately **not** edited. Its
   * `billingUrl` ternary is dead on one side now, and cutting it is a
   * tidy-up with its own blast radius on a file three generations of this
   * bug are documented in. Dead and named beats edited in a routing ticket.
   */
  it("is not the door at all where organisations can be bought", async () => {
    const { html } = await gate([], { billingUrl: BILLING });
    expect(html).toContain('data-testid="onboarding"');
    /* Neither half of the door, and neither heading. */
    expect(html).not.toContain("Set up an organisation");
    expect(html).not.toContain("You are not in an organisation");
    expect(html).not.toContain(">Set one up<");
    for (const id of [
      "org-unplaced",
      "org-unplaced-wait",
      "org-unplaced-create",
      "org-unplaced-signout",
    ]) {
      expect(html, `${id} is still drawn`).not.toContain(`data-testid="${id}"`);
    }
    /* And not the wizard either, which is what falling past the flow would
       have found: this is a cloud `/setup` answering `completed: false`
       with the installation named, which is the bait the header describes. */
    expect(html).not.toContain("is set up");
    expect(html).not.toContain('data-testid="the-work"');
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
    expect(html).toContain('data-testid="org-unplaced"');
    expect(html).toContain('data-testid="org-unplaced-wait"');
    expect(html).toContain('data-testid="org-unplaced-signout"');
    expect(html).toContain(">Sign out<");
    expect(html).not.toContain('data-testid="org-unplaced-create"');
    expect(html).not.toContain('data-testid="org-unplaced-where"');
    expect(html).not.toContain("Set up an organisation");
    expect(html).not.toContain("You pay for it on");

    /* **The rail is not drawn**, which the drawing's state table says as
       *absent* rather than as a styling note: with no organisation there is
       no mark to put in it. `org-control` has not been rendered by anything
       since the organisation became a row — the testid is `nav-home` now —
       so the rail itself is named as well as the row.

       It was asserted on the buying half, which T10 made unreachable, so it
       moved to the half that still draws. */
    expect(html).not.toContain('data-testid="nav-home"');
    expect(html).not.toContain('data-testid="nav-rail"');

    /* **And the line that said where the money goes is gone.**
       `You pay for it on firetower.com.` stopped being true when the
       control stopped opening a browser. Asserted as absent rather than
       deleted quietly, because it is a string a reader of the approved
       artifact will go looking for. Moved here with the rail, for the same
       reason.

       And the tower is not on this box, whatever else is. */
    expect(html).not.toContain('data-testid="onboarding"');
    expect(html).not.toContain('class="sc"');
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
   * **The control, and the two cases above are worth nothing without it.**
   *
   * They assert that an unanswered `/bootstrap` draws *nothing* — and
   * nothing is also what a `Gate` that had stopped drawing anything at all
   * produces. This is the same seeding with the read **answered**, so the
   * hold above is a hold rather than a hole.
   *
   * **What it draws is the onboarding now, and that is the whole of what
   * moved here.** The case used to assert the door's buying half, because
   * that is what a cloud deployment answered with before T10. The claim is
   * unchanged and is the one that matters: what a failed read cost somebody
   * on a deployment that sells organisations was **the screen they were
   * owed**, and a guard that read failure as *sells nothing* told a paying
   * customer to go and ask an administrator for an invitation. The screen
   * they are owed is now the flow.
   *
   * The self-hosted half of the same control is `leaves the self-hosted
   * half exactly where it was`, below, which still draws the door.
   */
  it("draws the screen a cloud customer is owed once the same read answers", async () => {
    const { html } = await gate([], { billingUrl: BILLING });
    expect(html).toContain('data-testid="onboarding"');
    /* The sentence the failed read used to produce, which is the defect
       `9caa6d4f`'s second half was about and must never be what a cloud
       customer is shown. */
    expect(html).not.toContain("Ask an administrator to invite ana@acme.com.");
    expect(html).not.toContain("You are not in an organisation");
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
    /* **The self-hosted heading, where it used to be the buying one.** The
       case ran on a cloud bootstrap because that was `gateGiven`'s default
       — see its note — and the heading it asserted was the half T10 made
       unreachable. The claim it exists for is *the door, not the wizard*,
       and that is what is asserted on each deployment. */
    expect(html).toContain(">You are not in an organisation<");
    expect(html).not.toContain("is set up");
    expect(html).not.toContain("Name this Firetower");
    expect(html).not.toContain('data-testid="the-work"');
  });

  /**
   * **And the same delete on a deployment that sells organisations**, which
   * is where the owner actually pressed the button this whole section is
   * about.
   *
   * The pair is the test. The case above holds for a `Gate` that had
   * stopped drawing the flow, and this one holds for a `Gate` that had
   * stopped drawing the door; neither holds for one that fell through to
   * the wizard, which is the dead end 0.82.0 shipped and the only thing
   * both deployments must agree on.
   */
  it("reaches the onboarding, and still not the wizard, where they can be bought", async () => {
    const { html } = await gateGiven(afterTheDelete(), { billingUrl: BILLING });
    expect(html).toContain('data-testid="onboarding"');
    expect(html).not.toContain("is set up");
    expect(html).not.toContain("Name this Firetower");
    expect(html).not.toContain('data-testid="org-unplaced"');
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
   * **The way out still works from here**, which is the owner's realistic
   * next act: delete one, make another.
   *
   * **What this used to pin, and why it could not stay.** The door's *Set
   * one up* navigated to `/organisation/pay`, and `BuyOrganisation` was
   * behind the **same** predicate the delete fix widened — so the two were
   * connected by one expression and nothing else, and narrowing that
   * expression would have left the door drawing while its own button led
   * nowhere. The case asserted `org-step` at that address.
   *
   * **T10 removes the coupling rather than re-points it.** The onboarding
   * is one surface reached from the **state**, at any address: there is no
   * second screen behind a second address for the door to get out of step
   * with, so the failure this was written to catch can no longer be built.
   * What is asserted instead is the thing that is still worth holding — the
   * same session reaches the flow at that address too, which is the state
   * term rather than an address term doing the mounting.
   *
   * **And the self-hosted half is a real claim rather than a copy of it.**
   * A self-hoster who has that address in their history gets the door that
   * is true for them and never the purchase, which is `Gate`'s "hardest
   * rule in the brief" asserted at the one address where breaking it would
   * be invisible.
   */
  it("reaches the flow from the address the door's control used", async () => {
    const { html } = await gateGiven(afterTheDelete(), {
      hash: "#/organisation/pay",
      billingUrl: BILLING,
    });
    expect(html).toContain('data-testid="onboarding"');
    expect(html).not.toContain("is set up");
    expect(html).not.toContain('data-testid="the-work"');
  });

  it("gives a self-hoster at that address the door, and never a purchase", async () => {
    const { html } = await gateGiven(afterTheDelete(), { hash: "#/organisation/pay" });
    expect(html).toContain('data-testid="org-unplaced"');
    expect(html).toContain(">You are not in an organisation<");
    expect(html).not.toContain('data-testid="org-step"');
    expect(html).not.toContain('data-testid="onboarding"');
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
   * **Only the door is asserted on here.** What that person actually reaches
   * is section 6's subject, and it is asserted there against the screen they
   * are owed rather than against the absence of the wrong one.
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

/* ── 6 · Deleting one organisation when you are in another ───────────────

   The owner was in two: the owner of one, a member of the other. He deleted
   the one he owned and got the screen section 5 exists to make unreachable —
   *"This Firetower is set up"* over an **Open Firetower** button that does
   nothing. He then deleted the second, from its own account, and was
   immediately unstuck: with zero memberships the section-5 fix took over and
   drew the door. **One remaining membership was stuck and zero was correct**,
   which is backwards, and it is the whole clue.

   ## Two routes to it, and the second is why a refresh did not help

   `orgChrome` answers `gone` only for a transition this page *watched* — it
   has to have seen an organisation in `current` before watching it leave,
   because that is the only way it can name what went. So:

   | | `/auth/me` | `orgChrome` |
   |---|---|---|
   | the tab the delete was pressed in | `current: null`, `organizations: [Northwind]`, seen Acme | `gone`, `others: [Northwind]` |
   | **the same tab after a reload** | the same answer, nothing seen | **`nothing`** |

   A reload drops `lastSeen`, so the state is not `gone` at all. Both land on
   the wizard, by different routes, which is why hard-refreshing — the first
   thing anybody tries — changed nothing.

   ## One cause, and it is not the boolean

   Both routes are `Gate` deciding whether to draw `Setup` from a client-side
   reading of **memberships**, when the question `Setup` is asking is whether
   this **request** is acting in an organisation. Those come apart the moment
   somebody is a member of two and acting in neither, and only the server can
   answer the second: `principal.org` is `user_sessions.current_org_id`
   checked against `memberships` on every request, and `GET /api/v1/setup`
   already reports it as `organization`.

   So `useGate` reads that, rather than widening `memberless` a third time.
   Widening it would have sent somebody who still has an organisation to
   *"Set up an organisation"* — a different wrong answer rather than fewer
   wrong answers.

   **What the server-answered predicate subsumes.** `Setup` is now
   unreachable for every state that produces `principal.org == None`:
   `unplaced`, `gone` with nothing left, `gone` with others, and `nothing`
   with memberships and no current. The first two were already covered, by
   the *order* of the branches in `Gate` rather than by the predicate — the
   door is in front of the wizard. The order stays, because the door is still
   the right screen for them; it is simply no longer the only thing standing
   between a memberless session and the wizard. The last two had nothing in
   front of them at all, which is this ticket. */

describe("deleting one organisation when you belong to another", () => {
  const NORTHWIND = { id: "o_north", name: "Northwind", role: "member" };

  /**
   * **What the server answers a request acting in no organisation**, which
   * is the fixture every case below the first two is built on.
   *
   * Not a guess: `setup_state` resolves `organization` from `principal.org`
   * and answers `None` when there is none, and
   * `api::setup::tests::a_memberless_account_is_told_no_organisation_name`
   * is where that is pinned with the installation deliberately named so it
   * has something to leak. `completed` is false for the same reason — there
   * is no organisation to have onboarded.
   */
  const ACTING_IN_NONE: SetupAnswer = { completed: false, organization: null };

  /** The state the tab the delete was pressed in is left in. */
  const inTheTabHeDeletedFrom = () =>
    orgChrome({
      me: { organizations: [NORTHWIND], current: null },
      answered: true,
      lastSeen: ACME,
      reach: "live",
    });

  /* ── 6.1 · The tab the delete was pressed in ─────────────────────────── */

  /**
   * **The fixture is the real `orgChrome`'s output**, as section 5's is, so
   * it cannot quietly stop being what this situation produces. Asserted
   * first: everything below is worth nothing if this is some other state.
   */
  it("is `gone` with the other organisation still in it", () => {
    expect(inTheTabHeDeletedFrom()).toEqual({ at: "gone", lost: ACME, others: [NORTHWIND] });
  });

  /**
   * **The acceptance criterion, and it asserts the screen rather than the
   * absence of the wrong one.**
   *
   * `OrgRevoked` is what this state is owed and what `OrgGate` has drawn for
   * it all along — the organisation that went, named, over the ones still
   * reachable, pressable. It could never draw, because `OrgGate` is mounted
   * two layers *inside* `Gate` and `Gate` short-circuited to the wizard
   * before its children ever rendered.
   *
   * **Chosen over switching the person into `others[0]`**, which was the
   * other candidate and is a different product. Two populations reach this
   * state and the client cannot tell them apart: somebody who deleted the
   * organisation themselves and knows, and somebody an administrator removed
   * while they were looking at it and does not. A silent landing in another
   * organisation is right for the first and is, for the second, precisely
   * the defect `orgs.tsx` is written to prevent — `movedUnderneath` exists
   * because a workspace changing under somebody with no sentence saying why
   * is worse than no control at all. `OrgRevoked` is never wrong for either.
   */
  it("is told what went, with the organisation it still has reachable", async () => {
    const { html } = await gateGiven(inTheTabHeDeletedFrom(), { setup: ACTING_IN_NONE });

    expect(html).toContain('data-testid="org-revoked"');
    expect(html).toContain(copy.noLongerAMember(ACME.name));
    expect(html).toContain(copy.YOUR_OTHER_ORGANISATIONS);
    expect(html).toContain('data-testid="org-revoked-others"');
    expect(html).toContain("Northwind");

    /* The wizard, which is what he actually got. Both headings, because
       which one it draws depends on `needsOrganization` and this must not
       be either. */
    expect(html).not.toContain("is set up");
    expect(html).not.toContain("Name this Firetower");
    /* And not the door either: he has an organisation, so *Set up an
       organisation* would be the opposite lie to the one he was told. */
    expect(html).not.toContain('data-testid="org-unplaced"');
    expect(html).not.toContain("Set up an organisation");
  });

  /**
   * **From the pane the delete was pressed on.** `#/configuration/server`
   * belongs to the organisation that has just ceased to exist, and the
   * screen is owed from any address — section 5 makes the same point about
   * the door and for the same reason.
   */
  it("reaches it from the configuration pane it was pressed on", async () => {
    const { html } = await gateGiven(inTheTabHeDeletedFrom(), {
      hash: "#/configuration/server",
      setup: ACTING_IN_NONE,
    });
    expect(html).toContain('data-testid="org-revoked"');
    expect(html).not.toContain("is set up");
  });

  /* ── 6.2 · The same tab after a reload ───────────────────────────────── */

  /**
   * **The second route, and it is `nothing` rather than `gone`.**
   *
   * Asserted on its own, first, because the whole reason this route was
   * missed is that it does not look like the one that was diagnosed. A
   * reload loses the `current` this page had seen, so nothing can be named,
   * so `orgChrome` falls past `gone` to the catch-all — with a membership
   * still in the list.
   *
   * `org-switcher.test.tsx` already pins this answer under *claims nothing
   * when this page never saw an organisation*. What was not noticed is that
   * the gate above then draws the setup wizard for it.
   */
  it("is `nothing` after a reload, because there is no longer anything to name", () => {
    expect(
      orgChrome({
        me: { organizations: [NORTHWIND], current: null },
        answered: true,
        lastSeen: null,
        reach: "live",
      }),
    ).toEqual({ at: "nothing" });
  });

  /**
   * **Driven through the real `OrgProvider`**, not handed a chrome, because
   * this route is reachable that way: it needs no watched transition, only
   * the `/auth/me` a reload gets. So this case is the one that exercises
   * `orgChrome`, `useGate` and `Gate` together from a seeded cache.
   *
   * **What it must not be is the wizard**, which is what the refresh he was
   * told to try actually produced.
   *
   * **What it is instead is the work surface, with every read behind it
   * refused** — and that is asserted rather than hidden. It is better than
   * a wizard whose only button refuses for ever, and it is not good: the
   * honest screen is the one 6.1 gets, and it cannot be drawn here because
   * there is no name to put in the heading. `orgs.tsx`'s header says where
   * that is fixed — *an organisation-gone refusal needs a code of its own,
   * which is a separate ticket* — and until it is, this is the state. The
   * assertion is here so that a later fix changes a test rather than
   * slipping past one.
   */
  it("is not the setup wizard after a reload", async () => {
    const { html } = await gate([NORTHWIND], { looking: null, setup: ACTING_IN_NONE });

    expect(html).not.toContain("is set up");
    expect(html).not.toContain("Name this Firetower");
    /* Nor the door: a membership is a membership whether or not this page
       watched anything. */
    expect(html).not.toContain('data-testid="org-unplaced"');
    expect(html).not.toContain("Set up an organisation");

    expect(html).toContain('data-testid="the-work"');
  });

  /* ── 6.3 · The self-hoster, which is the standing constraint ─────────── */

  /**
   * **A first boot, where `/setup` legitimately answers `completed: false`.**
   *
   * This is the case the client-side reading existed to serve and the one
   * most likely to break by moving the question to the server, so it is a
   * test rather than a claim. `create_first_admin` writes the organisation
   * and the membership together, so the first administrator *is* acting in
   * one — `organization` is answered, `needsOrganization` is true because
   * `installation.named_at` is still empty, and the wizard's first step asks
   * for a name exactly as it always has.
   */
  it("still asks a first administrator to name the Firetower", async () => {
    const { html } = await gate([ACME], {
      setup: {
        needsOrganization: true,
        completed: false,
        organization: { id: "o_ft", name: "Firetower" },
      },
    });
    expect(html).toContain("Name this Firetower");
    expect(html).not.toContain('data-testid="the-work"');
    expect(html).not.toContain('data-testid="org-unplaced"');
  });

  /**
   * **And the step after it**, which is the same `completed: false` with the
   * installation now named. *"{name} is set up"* over **Open Firetower** is
   * the right screen here and the wrong one three cases up; what tells them
   * apart is the one field this change started reading.
   */
  it("still finishes setting up an installation that is named but not onboarded", async () => {
    const { html } = await gate([ACME], {
      setup: {
        needsOrganization: false,
        completed: false,
        organization: { id: "o_ft", name: "Firetower" },
      },
    });
    expect(html).toContain("Firetower is set up");
    expect(html).toContain("Open Firetower");
    expect(html).not.toContain('data-testid="the-work"');
  });

  /**
   * **The case that decides where the question belongs**, and the self-hoster
   * regression a client-side fix would have shipped.
   *
   * `/auth/me` answers `current: null` to a caller a **trusted proxy**
   * identified — they hold no `user_sessions` row for a current organisation
   * to live in — while `organizations` lists every membership they have.
   * That is the *same* `orgChrome` state as 6.2, character for character:
   * `at: "nothing"`, one membership, nothing current.
   *
   * And they are perfectly fine. `auth::admit` resolves their organisation
   * from the installation, so `principal.org` is set, every request works,
   * and on a fresh install they are the person the wizard is for. A fix that
   * had read *memberships with nothing current* off `orgChrome` and stopped
   * drawing `Setup` would have left a self-hosted deployment behind a proxy
   * with no way to finish setting up at all.
   *
   * The server already tells them apart, because the server is the only
   * thing that can. This is that difference, as one assertion.
   */
  it("still draws the wizard for a trusted proxy's caller, who looks identical", async () => {
    const { html } = await gate([ACME], {
      looking: null,
      setup: {
        needsOrganization: true,
        completed: false,
        organization: { id: "o_ft", name: "Firetower" },
      },
    });
    expect(html).toContain("Name this Firetower");
    expect(html).not.toContain('data-testid="org-unplaced"');
    expect(html).not.toContain('data-testid="the-work"');
  });

  /* ── 6.4 · The predicate itself ──────────────────────────────────────── */

  /**
   * **The whole change, as one pair of assertions on `useGate` directly.**
   *
   * Everything above is about a screen, and a screen can be kept away by the
   * *order* of `Gate`'s branches as easily as by the value — that is how the
   * two states before this one were covered, and it is why the third was
   * not. This asks the hook what it answers, with the two `/setup` bodies
   * differing in one field and nothing else.
   *
   * The second half is the control, and without it the first holds for a
   * `useGate` that had simply stopped answering `setup` to anybody.
   */
  it("answers `setup` from whether the request is acting in an organisation", async () => {
    vi.resetModules();
    stubWindow();
    const { useGate } = await import("~/data");
    const { OrgsGiven } = await import("~/ui/orgs");

    const asked = async (setup: SetupAnswer) => {
      const client = await cache([ACME], BILLING, "answered", { setup });
      let seen: boolean | null = null;
      function Probe() {
        seen = useGate().setup;
        return null;
      }
      renderToStaticMarkup(
        <QueryClientProvider client={client}>
          <OrgsGiven
            value={{
              chrome: { at: "only", here: ACME },
              pending: null,
              trouble: null,
              stale: false,
              switchTo: () => {},
            }}
          >
            <Probe />
          </OrgsGiven>
        </QueryClientProvider>,
      );
      return seen;
    };

    expect(await asked({ completed: false, organization: null })).toBe(false);
    expect(
      await asked({ completed: false, organization: { id: "o_ft", name: "Firetower" } }),
    ).toBe(true);
  });
});
