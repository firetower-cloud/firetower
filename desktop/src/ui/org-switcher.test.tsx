/**
 * Which organisation the chrome says you are in, and every state the approved
 * prototype names.
 *
 * ## The assertion is what the page says, never what the control was told
 *
 * The easy test here drives the control and then asserts the control changed,
 * which passes whether or not the switcher reads the right field. So what is
 * asked throughout is: **with `/auth/me` answering `organization: Acme` and
 * `current: Northwind`, what name does the rail draw?** An implementation
 * that reads `me.organization` — which is the field that populates the chrome
 * today, and so the obvious transcription — draws *Acme* and fails here. One
 * that reads `bootstrap.serverId` has nothing to draw at all.
 *
 * `renderToStaticMarkup` with a seeded cache, as the rest of `ui/` does. The
 * decision itself is `orgChrome`, which is pure and exported for exactly this
 * reason: a popover that can only be opened by a pointer would otherwise have
 * no test of its states in either client.
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getListSessionsQueryKey } from "~/api/generated/sessions/sessions";
import { getGetUpdatesQueryKey, getListRunsQueryKey } from "~/api/generated/updates/updates";
import type { Backend, Fleet } from "~/fleet";
import { landing, movedUnderneath, orgChrome, setSeveralOrganisations, type Org } from "~/ui/orgs";

const shell = vi.hoisted(() => ({
  bridge: {
    native: true,
    setTitle: () => {},
    setBadge: () => {},
    notify: () => {},
    minimize: () => {},
    zoom: () => {},
    close: () => {},
    save: async () => null,
    shoot: async () => null,
    canShoot: async () => false,
    loadArtifact: null,
    secrets: null,
  },
}));
vi.mock("~/bridge", () => shell);

const HERE: Backend = {
  id: "ft_01",
  org: "Acme",
  user: "kevin",
  mark: "Ac",
  url: "https://acme.example",
  reach: "live",
};
const fleet = vi.hoisted(() => ({ rows: [] as unknown[] }));
vi.mock("~/fleet", async (orig) => ({
  ...(await orig<typeof import("~/fleet")>()),
  useFleet: () => fleet.rows,
}));
vi.mock("~/servers", async (orig) => ({
  ...(await orig<typeof import("~/servers")>()),
  servers: () => [{ serverId: HERE.id, url: HERE.url, org: HERE.org, user: HERE.user, token: "t", addedAt: 0 }],
}));

const ACME: Org = { id: "o_acme", name: "Acme", role: "admin" };
const NORTHWIND: Org = { id: "o_north", name: "Northwind", role: "member" };
const LEDGER: Org = { id: "o_ledger", name: "Ledger Ops", role: "member" };

/**
 * `/auth/me`, with the installation's organisation pinned to Acme throughout.
 *
 * It is pinned deliberately. `organization` is the **installation's** and a
 * switch does not move it, so leaving it as Acme in every case below is what
 * makes reading the wrong field visible rather than invisible.
 */
const me = (orgs: Org[], current: Org | null) => ({
  user: { username: "kevin", slug: "kevin", role: "admin", orgId: ACME.id },
  organization: { id: ACME.id, name: ACME.name },
  organizations: orgs,
  current: current ? { id: current.id, name: current.name } : null,
});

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

function cache(answer: ReturnType<typeof me> | undefined) {
  const c = new QueryClient({ defaultOptions: { queries: { retry: false, refetchOnMount: false } } });
  /* Deliberately left unseeded for the loading case: a `useQuery` with no
     data is exactly the state a browser is in on every page load. */
  if (answer) c.setQueryData(getMeQueryKey(), answer);
  c.setQueryData(getListSessionsQueryKey(undefined), []);
  c.setQueryData(getListRunsQueryKey(), []);
  c.setQueryData(getGetUpdatesQueryKey(), { current: "0.58.0", updateAvailable: false, hosts: [] });
  return c;
}

/** The rail, inside the provider that answers it, as the window draws it. */
async function rail(
  answer: ReturnType<typeof me> | undefined,
  { installed = false, hash = "#/" }: { installed?: boolean; hash?: string } = {},
): Promise<string> {
  vi.resetModules();
  vi.stubGlobal("navigator", { platform: "MacIntel" });
  stubWindow(hash);
  shell.bridge.native = installed;
  fleet.rows = [{ backend: HERE, sessions: [], error: null } satisfies Fleet];
  const [{ Rail }, { OrgProvider }, { StartProvider }] = await Promise.all([
    import("~/ui/Rail"),
    import("~/ui/orgs"),
    import("~/start"),
  ]);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache(answer)}>
      <OrgProvider backendId={HERE.id} reach="live">
        <StartProvider>
          <Rail backend={HERE} onSwitch={() => {}} onForgot={() => {}} />
        </StartProvider>
      </OrgProvider>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  shell.bridge.native = true;
  setSeveralOrganisations(false);
});

/* ── 1 · The field it reads ───────────────────────────────────────────── */

describe("which organisation the chrome names", () => {
  /**
   * **The one that would ship broken.**
   *
   * `me.organization` and `bootstrap.serverId` are both the installation's
   * organisation and neither moves on a switch, so a rail drawn from either
   * keeps saying *Acme* after somebody has moved to Northwind. Both renders
   * below answer `organization: Acme`; only `current` differs.
   */
  it("follows me.current, while me.organization stays where it is", async () => {
    const inAcme = await rail(me([ACME, NORTHWIND], ACME));
    const inNorthwind = await rail(me([ACME, NORTHWIND], NORTHWIND));

    expect(inAcme).toContain('data-testid="org-control-name"');
    expect(name(inAcme)).toBe("Acme");
    expect(name(inNorthwind)).toBe("Northwind");
    /* And the monogram with it — the mark is derived from the name, so a
       rail that changed the name and not the mark would be half-switched. */
    expect(mark(inAcme)).toBe("Ac");
    expect(mark(inNorthwind)).toBe("No");
  });

  /**
   * **The label, character for character.** The prototype declares it and a
   * QA pass compares it that way, including the case after the dash, which
   * is lower in the markup and capitalised in the table of strings only
   * because the table is naming the string rather than quoting the
   * attribute.
   */
  it("says which organisation and what pressing it does", async () => {
    const html = await rail(me([ACME, NORTHWIND], NORTHWIND));
    expect(html).toContain('title="Northwind — switch organisation"');
    expect(html).toContain('aria-label="Northwind — switch organisation"');
    expect(html).toContain('aria-haspopup="menu"');
  });

  it("names the one you are in even when it is not the first you belong to", () => {
    const chrome = orgChrome({
      me: me([ACME, NORTHWIND, LEDGER], LEDGER),
      answered: true,
      lastSeen: null,
      reach: "live",
    });
    expect(chrome).toMatchObject({ at: "here", here: LEDGER });
  });
});

/* ── 2 · One organisation draws nothing ───────────────────────────────── */

describe("one organisation", () => {
  /**
   * Every installation today, and most self-hosters for ever. No mark, no
   * hairline, no space where one would be — the same claim
   * `browser-chrome.test.tsx` makes about the title bar, and for the same
   * reason: an emptied control is the defect, not the fix.
   */
  it("draws no control and no rule", async () => {
    const one = await rail(me([ACME], ACME));
    expect(one).not.toContain('data-testid="org-control"');
    expect(one).not.toContain("server-mark");
    expect(one).not.toContain("w-[22px]");
  });

  it("gains both the moment there is a second", async () => {
    const two = await rail(me([ACME, NORTHWIND], ACME));
    expect(two).toContain('data-testid="org-control"');
    expect(two).toContain("server-mark");
    expect(two).toContain("w-[22px]");
  });

  /* The rail is otherwise untouched: eight destinations and the avatar,
     exactly as before. The easy mistake is a control that pushes the
     destinations down or takes the foot's place. */
  it("leaves the destinations alone", async () => {
    for (const html of [await rail(me([ACME], ACME)), await rail(me([ACME, NORTHWIND], ACME))]) {
      for (const label of ["Dashboard", "Tasks", "Artifacts", "Schedules", "Machines", "Organisation"]) {
        expect(html).toContain(`aria-label="${label}"`);
      }
    }
  });
});

/* ── 3 · Before /auth/me answers ──────────────────────────────────────── */

describe("the startup window", () => {
  /**
   * **In a browser this is every page load, not once per app launch.**
   * `/bootstrap` answers first and carries an organisation name; drawing it
   * would be a wrong name corrected a moment later. So nothing names an
   * organisation until `current` is in hand.
   */
  it("draws a settling block and names nothing", async () => {
    const html = await rail(undefined);
    expect(html).toContain('data-state="loading"');
    expect(html).toContain("settling");
    expect(html).toContain('aria-busy="true"');
    /* **No name, and no monogram either** — the mark is the name in two
       letters, so drawing one from `backend.org`, which the rail is handed
       as a prop and which carries `/bootstrap`'s organisation name, would be
       the guess this state exists to refuse. */
    expect(html).not.toContain('data-testid="org-control-name"');
    expect(html).not.toContain("server-mark");
    expect(name(html)).toBe("");
  });

  it("settles into nothing rather than pulsing for ever when the Firetower is not answering", () => {
    expect(orgChrome({ me: undefined, answered: false, lastSeen: null, reach: "unreachable" })).toEqual({
      at: "nothing",
    });
    expect(orgChrome({ me: undefined, answered: false, lastSeen: null, reach: "live" })).toEqual({
      at: "settling",
    });
  });
});

/* ── 4 · A membership that ends while you are looking at it ───────────── */

describe("revoked", () => {
  /**
   * The organisation leaves `organizations` and `current` empties. Naming the
   * one that went needs having seen it, which is why the state is a
   * transition rather than a snapshot.
   */
  it("is the organisation this page was in, and the ones left are offered", () => {
    expect(
      orgChrome({ me: me([NORTHWIND], null), answered: true, lastSeen: ACME, reach: "live" }),
    ).toEqual({ at: "gone", lost: ACME, others: [NORTHWIND] });
  });

  it("is still that state when there are none left", () => {
    expect(orgChrome({ me: me([], null), answered: true, lastSeen: ACME, reach: "live" })).toEqual({
      at: "gone",
      lost: ACME,
      others: [],
    });
  });

  /**
   * **A caller with no session row is not told they were removed from
   * anything.** `/auth/me` answers `current: null` for somebody a trusted
   * proxy identified, who has no `user_sessions` row to hold one — the same
   * answer it gives after a revocation. What tells them apart is having
   * watched the transition, so a page that never saw a `current` claims
   * nothing.
   */
  it("claims nothing when this page never saw an organisation", () => {
    expect(
      orgChrome({ me: me([ACME, NORTHWIND], null), answered: true, lastSeen: null, reach: "live" }),
    ).toEqual({ at: "nothing" });
  });

  it("claims nothing when the one last seen is still a membership", () => {
    expect(
      orgChrome({ me: me([ACME, NORTHWIND], null), answered: true, lastSeen: ACME, reach: "live" }),
    ).toEqual({ at: "nothing" });
  });
});

/* ── 5 · Where a switch lands ─────────────────────────────────────────── */

describe("what survives a switch", () => {
  /**
   * The destination, and not the object in it. Everything you can be looking
   * at belongs to the organisation you are leaving — `/sessions/abc` is a 404
   * in the next one — so the switch goes to the href of the destination you
   * are in.
   */
  it("keeps the destination and drops the object", () => {
    expect(landing("/sessions/s_1")).toBe("/");
    expect(landing("/")).toBe("/");
    expect(landing("/tasks")).toBe("/tasks");
    expect(landing("/configuration/repositories")).toBe("/configuration/repositories");
    expect(landing("/artifacts/a_1")).toBe("/artifacts");
    /* A screen that is nobody's destination lands on the Dashboard rather
       than on a blank rail. */
    expect(landing("/account")).toBe("/");
  });

  /**
   * **And every list goes with it.**
   *
   * The chrome taking a new name over the old organisation's rows is the
   * defect this control would otherwise introduce, and is why the switcher
   * was held back until a request actually resolved from the session. Asked
   * of a real `QueryClient` with real entries in it, because "the cache is
   * cleared" is the kind of claim that passes by being written down.
   */
  it("throws away everything the old organisation answered", async () => {
    vi.resetModules();
    vi.stubGlobal("navigator", { platform: "MacIntel" });
    stubWindow("#/configuration/repositories");
    const { arrived } = await import("~/ui/orgs");
    const c = cache(me([ACME, NORTHWIND], ACME));
    c.setQueryData(getListSessionsQueryKey(undefined), [{ id: "s_acme" }]);
    expect(c.getQueryCache().getAll().length).toBeGreaterThan(0);

    arrived(c, HERE.id, "/configuration/repositories");

    expect(c.getQueryCache().getAll()).toHaveLength(0);
    expect(c.getQueryData(getListSessionsQueryKey(undefined))).toBeUndefined();
    expect(c.getQueryData(getMeQueryKey())).toBeUndefined();
  });
});

/* ── 9 · A switch made somewhere else ─────────────────────────────────── */

describe("another tab of this browser switched", () => {
  /**
   * **The property is per sign-in, not per browser tab.**
   * `user_sessions.current_org_id` is one row per sign-in and two tabs share
   * a token, so a switch in either moves both. That is the honest reading of
   * session state and it is what makes a reload survive — and it means a tab
   * nobody touched can find itself in another organisation.
   *
   * What it must not do is find itself there quietly. Every request from that
   * tab already resolves from the moved column, so a chrome still naming the
   * old organisation over the new one's rows is the defect the switcher
   * exists to prevent arriving by the back door.
   */
  it("is a move, and this page's own switch is not", () => {
    expect(movedUnderneath("o_acme", "o_north")).toBe(true);
    /* Settled nowhere yet: the first `current` this page ever reads is not
       somebody else having moved it. */
    expect(movedUnderneath(null, "o_acme")).toBe(false);
    /* Unchanged, which is every other re-read of `/auth/me`. */
    expect(movedUnderneath("o_acme", "o_acme")).toBe(false);
    /* Revoked: `current` empties, and that is the revoked surface's state
       rather than an arrival somewhere. */
    expect(movedUnderneath("o_acme", null)).toBe(false);
  });
});

/** The name the rail actually drew, read back out of the markup. */
function name(html: string): string {
  return html.match(/data-testid="org-control-name"[^>]*>([^<]*)</)?.[1] ?? "";
}

/** The monogram beside it. */
function mark(html: string): string {
  return html.match(/class="server-mark[^"]*"[^>]*>([^<]*)</)?.[1] ?? "";
}

/* ── 6 · The popover, in each of its states ───────────────────────────── */

/** The menu, handed a state outright, as the window would draw it. */
async function menu(
  value: Partial<import("~/ui/orgs").Orgs> & { orgs?: Org[]; here?: Org },
): Promise<string> {
  vi.resetModules();
  vi.stubGlobal("navigator", { platform: "MacIntel" });
  stubWindow();
  const [{ OrgMenu }, { OrgsGiven }] = await Promise.all([
    import("~/ui/OrgSwitcher"),
    import("~/ui/orgs"),
  ]);
  const orgs = value.orgs ?? [ACME, NORTHWIND, LEDGER];
  const here = value.here ?? ACME;
  return renderToStaticMarkup(
    <QueryClientProvider client={cache(me(orgs, here))}>
      <OrgsGiven
        value={{
          chrome: { at: "here", here, orgs },
          pending: value.pending ?? null,
          trouble: value.trouble ?? null,
          stale: value.stale ?? false,
          switchTo: () => {},
        }}
      >
        <OrgMenu here={here} orgs={orgs} onClose={() => {}} />
      </OrgsGiven>
    </QueryClientProvider>,
  );
}

describe("the organisations it offers", () => {
  /**
   * **The names are the contract.** The prototype declares them and QA checks
   * them by name, so an implementation that draws the right thing under the
   * wrong id has shipped something nobody downstream can see. `org-menu` is
   * the one that is easy to lose: the card it would naturally sit on is
   * `Pop`'s, which every menu in the app shares.
   */
  it("carries the names the prototype declared", async () => {
    const html = await menu({});
    expect(html).toContain('data-testid="org-menu"');
    expect(html).toContain('data-testid="org-menu-note"');
    expect(html).toContain('data-testid="org-menu-row-o_acme"');
    const many = Array.from({ length: 9 }, (_, i) => ({ id: `o_${i}`, name: `Org ${i}`, role: "member" }));
    expect(await menu({ orgs: many, here: many[0] })).toContain('data-testid="org-menu-filter"');
    expect(await menu({ trouble: { kind: "gone", org: "Northwind" } })).toContain('data-testid="org-menu-error"');
  });

  it("names every one, with your role in it and where you are", async () => {
    const html = await menu({});
    expect(html).toContain('data-testid="org-menu-row-o_acme"');
    expect(html).toContain('data-testid="org-menu-row-o_north"');
    expect(html).toContain("Acme");
    expect(html).toContain("Northwind");
    expect(html).toContain("Ledger Ops");
    /* Both words. Showing it only for administrators would make *member*
       look like information that is missing. */
    expect(html).toContain("Administrator");
    expect(html).toContain("Member");
    expect(html).toContain("— you are here");
  });

  /**
   * **The role is the one in *that* organisation.** You can run one and be an
   * ordinary member of another, which is the whole reason it is drawn per
   * row — and the reason it comes off `memberships.role` rather than off
   * `user.role`, which is one scalar and here says `admin` for everybody.
   */
  it("gives each organisation its own role rather than the account's", async () => {
    const html = await menu({});
    const acme = html.slice(html.indexOf("org-menu-row-o_acme"), html.indexOf("org-menu-row-o_north"));
    const northwind = html.slice(html.indexOf("org-menu-row-o_north"), html.indexOf("org-menu-row-o_ledger"));
    expect(acme).toContain("Administrator");
    expect(northwind).toContain("Member");
    expect(northwind).not.toContain("Administrator");
  });

  /* The row's sub-line becomes *Switching…* and every other row dims. The
     menu stays open: a refusal belongs beside the row that caused it. */
  it("says which row is in flight and dims the rest", async () => {
    const html = await menu({ pending: NORTHWIND.id });
    const northwind = html.slice(html.indexOf("org-menu-row-o_north"), html.indexOf("org-menu-row-o_ledger"));
    expect(northwind).toContain("Switching…");
    expect(northwind).not.toContain("stale");
    const ledger = html.slice(html.indexOf("org-menu-row-o_ledger"));
    expect(ledger).toContain("stale");
    expect(ledger).toContain("disabled");
  });

  /**
   * **A refusal can only mean the membership has gone**, because every row
   * offered came from this client's own `organizations`. The server answers
   * an organisation you are not in exactly as it answers one that does not
   * exist, so its message is unusable and is not shown; the row leaves the
   * list and one line replaces it.
   */
  it("says the membership went, and takes the row with it", async () => {
    const html = await menu({ trouble: { kind: "gone", org: "Northwind" } });
    expect(html).toContain('data-testid="org-menu-error"');
    expect(html).toContain("You are no longer a member of Northwind.");
    expect(html).not.toContain('data-testid="org-menu-row-o_north"');
    expect(html).toContain('data-testid="org-menu-row-o_acme"');
  });

  /* Dimmed, never red: nothing failed. The rows are last known and cannot be
     acted on. */
  it("says the Firetower is not answering, and lets nothing be pressed", async () => {
    const html = await menu({ stale: true, trouble: { kind: "unreachable" } });
    expect(html).toContain("Can’t reach this Firetower.");
    expect(html).not.toContain("brick");
    expect(html).toContain("disabled");
  });

  /**
   * **The sentence the activity counts were going to replace.** The
   * prototype cut it because *2 running* beside the organisation you left
   * shows the same fact; those counts need an API that cannot answer them
   * and are not built, so the sentence is here instead. Not both, and never
   * neither.
   */
  it("answers what switching does not do, while there is no count to show it", async () => {
    const html = await menu({});
    expect(html).toContain("Agents keep running in the organisation you leave.");
    /* And it gives way to a failure: a refusal beside the row that caused it
       is the more urgent of the two. */
    const refused = await menu({ trouble: { kind: "gone", org: "Northwind" } });
    expect(refused).not.toContain("Agents keep running");
  });

  /* Above eight the list scrolls and gains a field. */
  it("offers a filter once there are more than eight", async () => {
    const many = Array.from({ length: 9 }, (_, i) => ({ id: `o_${i}`, name: `Org ${i}`, role: "member" }));
    expect(await menu({ orgs: many, here: many[0] })).toContain('data-testid="org-menu-filter"');
    expect(await menu({})).not.toContain('data-testid="org-menu-filter"');
  });
});

/* ── 7 · The surface that replaces the work ───────────────────────────── */

async function revoked(lost: Org, others: Org[]): Promise<string> {
  vi.resetModules();
  vi.stubGlobal("navigator", { platform: "MacIntel" });
  stubWindow();
  const [{ OrgRevoked }, { OrgsGiven }] = await Promise.all([
    import("~/ui/OrgSwitcher"),
    import("~/ui/orgs"),
  ]);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache(me(others, null))}>
      <OrgsGiven
        value={{ chrome: { at: "gone", lost, others }, pending: null, trouble: null, stale: false, switchTo: () => {} }}
      >
        <OrgRevoked lost={lost} others={others} onSignOut={() => {}} />
      </OrgsGiven>
    </QueryClientProvider>,
  );
}

describe("what a person sees when their membership ends", () => {
  it("names the organisation that went and offers the ones left", async () => {
    const html = await revoked(ACME, [NORTHWIND, LEDGER]);
    expect(html).toContain('data-testid="org-revoked"');
    expect(html).toContain("You are no longer a member of Acme.");
    expect(html).toContain("Your other organisations");
    expect(html).toContain('data-testid="org-revoked-others"');
    expect(html).toContain("Northwind");
    expect(html).toContain("Ledger Ops");
  });

  /* The empty space would otherwise read as loading, and there is exactly
     one thing left to do. */
  it("says so when there are none, and leaves one control", async () => {
    const html = await revoked(ACME, []);
    expect(html).toContain('data-testid="org-none"');
    expect(html).toContain("You are no longer a member of Acme.");
    expect(html).toContain("You are not in any other organisation.");
    expect(html).toContain('data-testid="org-revoked-signout"');
    expect(html).toContain("Sign out");
    expect(html).not.toContain("Your other organisations");
  });
});

/* ── 8 · The title bar stops naming an organisation ───────────────────── */

async function titlebar(several: boolean): Promise<string> {
  vi.resetModules();
  vi.stubGlobal("navigator", { platform: "MacIntel" });
  stubWindow();
  shell.bridge.native = true;
  fleet.rows = [{ backend: HERE, sessions: [], error: null } satisfies Fleet];
  /* The flag is set on the same module instance the bar reads, which
     `resetModules` makes a fresh one of per render. What sets it in the app
     is `OrgProvider`, from `chrome.at === "here"` — which is exactly what
     §1 and §2 above assert `orgChrome` answers for two organisations and
     withholds for one. */
  const { setSeveralOrganisations: set } = await import("~/ui/orgs");
  set(several);
  const { Titlebar } = await import("~/ui/Titlebar");
  return renderToStaticMarkup(
    <QueryClientProvider client={cache(me([ACME], ACME))}>
      <Titlebar serverId={HERE.id} onSwitch={() => {}} />
    </QueryClientProvider>,
  );
}

describe("the title bar, which answers the other question", () => {
  /**
   * **It names a Firetower, and `Backend.org` is an organisation.** The field
   * is written once at sign-in, so with two memberships it keeps saying the
   * one you signed in to while the rail says the one you are in. Taking the
   * name off is the half of the designer's finding that is free, because the
   * rail is saying the organisation one row below.
   */
  it("drops the organisation's name once there is more than one", async () => {
    const one = await titlebar(false);
    expect(one).toContain("Acme");
    expect(one).toContain("kevin");

    const several = await titlebar(true);
    expect(several).not.toContain("Acme");
    /* What it keeps is the Firetower: the mark, the account, and the way to
       the fleet. That is the axis a browser tab cannot ask about. */
    expect(several).toContain("kevin");
    expect(several).toContain("server-mark");
    expect(several).toContain("Switch Firetower");
  });
});
