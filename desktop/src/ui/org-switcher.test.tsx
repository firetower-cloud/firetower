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

/**
 * The gear's menu, inside the provider that answers it.
 *
 * **This is where the switch lives now.** `OrgControl` asked *which
 * organisation* and *take me to another* from one square at the top of the
 * rail; the approved navigation splits them, so the top row is the
 * organisation and the Dashboard and this is the other half.
 */
async function gear(
  answer: ReturnType<typeof me> | undefined,
  { installed = false }: { installed?: boolean } = {},
): Promise<string> {
  vi.resetModules();
  vi.stubGlobal("navigator", { platform: "MacIntel" });
  stubWindow();
  shell.bridge.native = installed;
  fleet.rows = [{ backend: HERE, sessions: [], error: null } satisfies Fleet];
  const [{ SettingsMenu }, { OrgProvider }] = await Promise.all([
    import("~/ui/ProfileMenu"),
    import("~/ui/orgs"),
  ]);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache(answer)}>
      <OrgProvider backendId={HERE.id} reach="live">
        <SettingsMenu
          backend={HERE}
          elsewhere={false}
          onSwitchFiretower={() => {}}
          onSwitchOrganisation={() => {}}
          onGetTheApp={() => {}}
          onClose={() => {}}
        />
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

    /* The element the name is read out of, named — so a helper that found
       nothing and answered "" fails as a missing row rather than as a wrong
       name. */
    expect(inAcme).toContain('data-testid="nav-home"');
    expect(name(inAcme)).toBe("Acme");
    expect(name(inNorthwind)).toBe("Northwind");
    /* **The monogram is not on this row any more and the assertion moved
       with it.** The top row draws the product's own mark — the same glyph
       in every organisation — because what it opens is the Dashboard rather
       than a switcher. Checking `server-mark` here would have gone on
       passing over the one in the panel's rows, which is not about the
       organisation at all. The derivation is still the thing worth proving,
       so it is proved where the monogram is actually drawn. */
    expect(mark(inAcme)).toBe("");
    const acmeCard = await menu({ here: ACME, orgs: [ACME, NORTHWIND] });
    const northCard = await menu({ here: NORTHWIND, orgs: [ACME, NORTHWIND] });
    expect(mark(acmeCard)).toBe("Ac");
    expect(mark(northCard)).toBe("No");
  });

  /**
   * **Re-pointed, because the row stopped being a switcher.**
   *
   * It asserted `Northwind — switch organisation` on the title and the
   * label, and `aria-haspopup` on the control. The top row opens the
   * Dashboard now — it is the Dashboard's only door, which is why the
   * Dashboard has no row of its own — so a label promising a switch would be
   * `STYLE.md`'s fifth rule inverted, and `aria-haspopup` would be a lie
   * told to a screen reader.
   *
   * The string it was checking has not gone: it is the row in the gear's
   * menu, asserted below.
   */
  it("says which organisation, and opens the Dashboard", async () => {
    const html = await rail(me([ACME, NORTHWIND], NORTHWIND));
    expect(html).toContain('data-testid="nav-home"');
    expect(html).toContain('title="Northwind"');
    expect(html).toContain('aria-label="Northwind"');
    expect(control(html)).not.toContain("aria-haspopup");
    expect(control(html)).not.toContain("switch organisation");
  });

  /** And the switch, at the foot, where the owner's list puts it. */
  it("offers the switch at the foot, with the number of organisations on it", async () => {
    const html = await gear(me([ACME, NORTHWIND], NORTHWIND));
    expect(html).toContain('data-testid="menu-switch-org"');
    expect(html).toContain("Switch organisation");
    expect(html).toContain("2 organisations");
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

/* ── 2 · One organisation draws the mark ──────────────────────────────── */

describe("one organisation", () => {
  /**
   * **This reverses what shipped, and the reversal is the finding.** It used
   * to assert *draws no control and no rule* — no mark, no hairline, no space
   * where one would be. That was wrong in a way nothing here could see:
   * `browser-chrome.test.tsx` records `Titlebar.tsx` as drawing nothing at
   * all in a browser, so on the surface this bundle is actually for, the
   * organisation you were standing in was named nowhere on screen. *Deliberate,
   * not empty* cannot be built out of null.
   *
   * The assertion is converted rather than deleted, because what has to be
   * true about this state is still a question about one render: the mark is
   * drawn, the name is readable, and there is nothing to press.
   */
  it("names the organisation and opens the Dashboard, and offers no switch", async () => {
    const one = await rail(me([ACME], ACME));
    /* The name is on the page, which is the whole of what this state gained
       when the title bar went. A visible row, a `title` for a pointer and an
       `sr-only` span for a screen reader. */
    expect(name(one)).toBe("Acme");
    expect(one).toContain('title="Acme"');
    expect(one).toContain('aria-label="Acme"');
    /* **Pressable, and that is the reversal.** It used to be a `<span>` with
       one organisation, because a press that produced no choice teaches
       people the control is not worth pressing. The press does something
       else now — it opens the Dashboard — which is true whatever the
       membership count is. */
    expect(control(one)).toMatch(/^<button /);
    expect(control(one)).not.toContain("aria-haspopup");

    /* **And the switch is absent, not inert.** One membership is every
       installation today; a row that opens a card with nothing in it is the
       rejected design by another route. */
    const cog = await gear(me([ACME], ACME));
    expect(cog).not.toContain('data-testid="menu-switch-org"');
    expect(cog).not.toContain("Switch organisation");
  });

  /**
   * **Re-pointed to where the affordance went.**
   *
   * It asserted that the top control gained a press, `aria-haspopup` and a
   * stacked edge — a sliver of a second mark behind the first — the moment
   * there was a second organisation. The top row is pressable at one
   * membership now and leads somewhere else, so all three of those would
   * have been assertions about a control that no longer answers the
   * question. The stacked mark is deleted with them: a shape saying *there
   * is more than one of these* on a row that opens the Dashboard is a signal
   * about something the row does not do.
   *
   * What arrives at two is a **row**, and it says the count in words, which
   * is what the shape was standing in for.
   */
  it("gains the switch row at the foot the moment there is a second", async () => {
    const one = await gear(me([ACME], ACME));
    const two = await gear(me([ACME, NORTHWIND], ACME));

    expect(one).not.toContain('data-testid="menu-switch-org"');
    expect(two).toContain('data-testid="menu-switch-org"');
    expect(two).toContain("2 organisations");

    /* And the top row is unchanged by the count, in either direction. */
    const railOne = await rail(me([ACME], ACME));
    const railTwo = await rail(me([ACME, NORTHWIND], ACME));
    for (const html of [railOne, railTwo]) {
      expect(control(html)).toMatch(/^<button /);
      expect(control(html)).not.toContain("aria-haspopup");
    }
    /* The stacked edge, in any spelling: it is the thing a revert brings
       back and it would be drawn on a row that no longer switches. */
    for (const html of [railOne, railTwo]) expect(html).not.toContain("translate(2.5px,-2.5px)");
  });

  /**
   * **The decision itself, so the title bar's half is anchored too.**
   *
   * `OrgProvider` sets `setSeveralOrganisations(chrome.at === "here")`, and
   * §8 below asserts what the bar does with that flag. What connects the two
   * is this: one membership is `only` and is **not** `here`, so the bar goes
   * on naming the organisation where the rail is the only thing saying it.
   * Making `only` a kind of `here` would take the name off the bar on every
   * installation that exists.
   */
  it("is its own state, and is not the one the title bar reads", () => {
    const read = (orgs: Org[], current: Org | null) => ({
      me: me(orgs, current),
      answered: true,
      lastSeen: null,
      reach: "live" as const,
    });
    expect(orgChrome(read([ACME], ACME))).toEqual({ at: "only", here: ACME });
    expect(orgChrome(read([ACME, NORTHWIND], ACME))).toEqual({
      at: "here",
      here: ACME,
      orgs: [ACME, NORTHWIND],
    });
    /* And no membership at all is its own state now. It used to be
       `nothing`, which is also what an unreachable Firetower answers — so
       the screens above could not tell *you are in no organisation* from
       *this Firetower is not answering*, and they want opposite surfaces.
       The rail still draws nothing for it; what changed is that something
       else can draw something. */
    expect(orgChrome(read([], null))).toEqual({ at: "unplaced" });
  });

  /* The rail is otherwise untouched: every destination and the avatar,
     exactly as before. The easy mistake is a control that pushes the
     destinations down or takes the foot's place.

     **Re-pointed, not relaxed, twice.** Four of the six labels it named —
     Dashboard, Machines, Organisation — stopped being rail rows in the
     redesign, and Tasks stopped being one when the tracker was taken out of
     view, so naming any of them would make this a test about those changes
     rather than about the organisation control. It asserts the four that are
     there, and it asserts the count, so a row quietly going missing under the
     control still fails here. */
  it("leaves the destinations alone", async () => {
    for (const html of [await rail(me([ACME], ACME)), await rail(me([ACME, NORTHWIND], ACME))]) {
      for (const label of ["New", "Artifacts", "Schedules", "Projects"]) {
        expect(html).toContain(`aria-label="${label}"`);
      }
      /* Counted inside the rail's row block: the projects below it and the
         menus at its foot draw `.prow` rows too, and the organisation control
         borrows the row's geometry, so an unscoped count would count all of
         them.

         **Four, and it has been four before for other reasons.** It was four
         destinations plus the `/schedules/runs` child row, then five
         destinations and no child row, and it is four destinations now that
         Tasks has gone. The number has been the same through two changes that
         moved different rows, which is precisely why the labels above are
         what tell them apart — `Projects` asserted by name, `Runs` and
         `Tasks` by their absence, or this count would go on passing through a
         swap of one row for another. */
      const rows = html.slice(html.indexOf('class="flex flex-col gap-px"'));
      const block = rows.slice(0, rows.indexOf('data-testid="rail-projects"'));
      expect(block.match(/class="prow"/g) ?? []).toHaveLength(4);
      expect(block).not.toContain('aria-label="Runs"');
      expect(block).not.toContain('aria-label="Tasks"');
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
    /* **The row is drawn and carries no name**, which is the state. It used
       to be asserted by the absence of the `sr-only` span; that span has gone
       and its absence would have been true of every state. The row's own
       name slot is what says it. */
    expect(html).toContain('data-testid="nav-home"');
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

  /**
   * **And it stays that state when there are none left**, which is the one
   * the no-organisation door must not take.
   *
   * Both of these are zero memberships. What separates them is having
   * watched the transition: somebody whose last membership was revoked under
   * this page is owed the surface that *names what went*, and the door
   * cannot name it — it is for people who were never anywhere. So `gone` is
   * asked before `unplaced` in `orgChrome`, and this case is what holds the
   * order.
   */
  it("is still that state when there are none left", () => {
    expect(orgChrome({ me: me([], null), answered: true, lastSeen: ACME, reach: "live" })).toEqual({
      at: "gone",
      lost: ACME,
      others: [],
    });

    /* The control: the same empty list with nothing watched is the door. A
       `gone` that had quietly become unreachable would pass the case above
       on its own. */
    expect(orgChrome({ me: me([], null), answered: true, lastSeen: null, reach: "live" })).toEqual({
      at: "unplaced",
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
   * The place, and not the object in it. Everything you can be looking at
   * belongs to the organisation you are leaving — `/sessions/abc` is a 404 in
   * the next one — so the switch goes to the address of the place you are in.
   *
   * **The configuration panes still land on themselves**, which is what they
   * did when each of them belonged to a rail destination and is the half of
   * this that the rail going down to four would otherwise have taken. The
   * Vault is the sharp case: it used to land on People, because People was
   * what the Organisation destination opened on, and it lands on the Vault
   * now.
   */
  it("keeps the place and drops the object", () => {
    expect(landing("/sessions/s_1")).toBe("/");
    expect(landing("/")).toBe("/");
    expect(landing("/new")).toBe("/new");
    expect(landing("/configuration/repositories")).toBe("/configuration/repositories");
    expect(landing("/configuration/vault")).toBe("/configuration/vault");
    /* An address from an older build resolves the way the page resolves it,
       rather than landing on a pane that draws nothing. `trackers` is the
       newer of the two and the same shape: the pane left the index when the
       tracker stopped being visible, and the address did not. */
    expect(landing("/configuration/skills")).toBe("/configuration/plugins");
    expect(landing("/configuration/trackers")).toBe("/configuration/git-hosts");
    /* **`/tasks` was `expect(landing("/tasks")).toBe("/tasks")`**, which said
       a switch keeps you where you are. It is not a destination any more, so
       it falls to the clause below it rather than naming itself — and that is
       worth asserting rather than deleting: a retired address has to land
       somewhere real in the organisation being switched into, and the
       Dashboard is the same answer `/account` gets. */
    expect(landing("/tasks")).toBe("/");
    expect(landing("/artifacts/a_1")).toBe("/artifacts");
    /* A screen that is nobody's lands on the Dashboard rather than on a
       blank rail. */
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

/**
 * The name the rail actually drew, read back out of the markup.
 *
 * **It read a hidden copy of the name and now reads the visible one, which is
 * the whole of what it was always claiming to do.** `OrgRow` drew the name
 * twice — once as the row's text and once `sr-only` under
 * `org-control-name` — and this matched only the second. QA proved what that
 * cost: replacing the *visible* name with a literal left all 3,226 tests
 * green, including the one directly above whose entire subject is the rail
 * naming the wrong organisation after a switch. The hidden span is deleted
 * and this reads the row.
 *
 * Scoped to the organisation row rather than matched loosely, because `.nm`
 * is the name slot on every row in the rail — the five destinations, the
 * projects, the person at the foot. An unscoped match would read whichever
 * came first and pass for the wrong reason, which is the same defect wearing
 * different clothes.
 */
function name(html: string): string {
  const at = html.indexOf('data-testid="nav-home"');
  if (at === -1) return "";
  const next = html.indexOf('data-testid="nav-new"', at);
  const row = html.slice(at, next === -1 ? undefined : next);
  return row.match(/<span class="nm[^"]*">([^<]*)</)?.[1] ?? "";
}

/** The monogram beside it. */
function mark(html: string): string {
  return html.match(/class="server-mark[^"]*"[^>]*>([^<]*)</)?.[1] ?? "";
}

/**
 * The control's own opening tag.
 *
 * Whether it is a button and whether it offers to open something are facts
 * about **this** element, and the rail has six other buttons in it — two of
 * which, the person's row and the gear, legitimately carry `aria-haspopup`.
 * A whole-rail assertion about that attribute is a test of the wrong element
 * that happens to pass.
 */
function control(html: string): string {
  return html.match(/<[a-z]+ data-testid="nav-home"[^>]*>/)?.[0] ?? "";
}

/* ── 6 · The popover, in each of its states ───────────────────────────── */

/** Nine memberships: you, and eight others. One short of the filter. */
const nine = (): Org[] =>
  Array.from({ length: 9 }, (_, i) => ({ id: `o_${i}`, name: `Org ${i}`, role: "member" }));

/** Ten: you, and the nine others that bring the field. */
const ten = (): Org[] => [...nine(), { id: "o_9", name: "Org 9", role: "member" }];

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
        <OrgMenu here={here} orgs={orgs} />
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
    /* The two the redesign adds: where you are, and the label over the rest. */
    expect(html).toContain('data-testid="org-menu-here"');
    expect(html).toContain('data-testid="org-menu-others"');
    expect(html).toContain("Your other organisations");
    /* A row is somewhere you are not. `o_acme` is the head in this fixture. */
    expect(html).toContain('data-testid="org-menu-row-o_north"');
    expect(await menu({ orgs: ten(), here: ten()[0] })).toContain('data-testid="org-menu-filter"');
    expect(await menu({ trouble: { kind: "gone", org: "Northwind" } })).toContain('data-testid="org-menu-error"');
  });

  /**
   * **Where you are is a head, and is not in the list of places you are not.**
   *
   * This used to assert *— you are here* as a grey suffix on one of four
   * otherwise identical rows, which is the finding the redesign is answering:
   * every open cost a scan to find yourself, and the organisation you were in
   * took a slot that should have been a destination. Converted rather than
   * deleted — the claim it was making, *the card names every organisation and
   * your role in each*, is still true and is still worth pinning. What
   * changed is where the one you are in is drawn.
   *
   * `YOU_ARE_HERE` is still exported, because the phone still draws it and
   * `org-copy-port.test.ts` holds the two modules to the same names. That it
   * is no longer drawn **here** is a third deliberate difference between the
   * clients and is written into both files.
   */
  it("names every one with your role in it, and puts where you are above the list", async () => {
    const html = await menu({});
    expect(html).toContain("Acme");
    expect(html).toContain("Northwind");
    expect(html).toContain("Ledger Ops");
    /* Both words. Showing it only for administrators would make *member*
       look like information that is missing. */
    expect(html).toContain("Administrator");
    expect(html).toContain("Member");

    /* The one you are in is the head and nothing else. A row for it would be
       the old defect wearing the new drawing. */
    const head = html.slice(html.indexOf("org-menu-here"), html.indexOf("org-menu-others"));
    expect(head).toContain("Acme");
    expect(head).toContain("Administrator");
    expect(html).not.toContain('data-testid="org-menu-row-o_acme"');
    expect(html).not.toContain("— you are here");
  });

  /**
   * **The head is not a button and is not in the tab order.** There is
   * nothing to do to the organisation you are already in, and a control that
   * does nothing is the degraded list one size smaller.
   */
  it("offers nothing to press on the organisation you are in", async () => {
    const html = await menu({});
    const head = html.slice(html.indexOf("org-menu-here"), html.indexOf("org-menu-others"));
    expect(head).not.toContain("<button");
    expect(head).not.toContain("tabindex");
    expect(head).not.toContain("role=\"menuitem\"");
  });

  /**
   * **The role is read, so it passes.** It moved off the sub-line and onto
   * the row, which also moved it from `text-mute` at 2.93:1 to `text-dim` at
   * 4.58:1 — the second of those is a contrast ratio somebody can actually
   * read a word at.
   */
  it("draws the role at a contrast a word can be read at", async () => {
    const html = await menu({});
    const row = html.slice(html.indexOf("org-menu-row-o_north"), html.indexOf("org-menu-row-o_ledger"));
    expect(row).toContain("text-dim");
    expect(row).not.toContain("text-mute");
  });

  /**
   * **The role is the one in *that* organisation.** You can run one and be an
   * ordinary member of another, which is the whole reason it is drawn per
   * row — and the reason it comes off `memberships.role` rather than off
   * `user.role`, which is one scalar and here says `admin` for everybody.
   */
  it("gives each organisation its own role rather than the account's", async () => {
    const html = await menu({});
    /* The head carries one too, and it is the role in *that* organisation —
       `user.role` is one scalar and says `admin` for this person everywhere. */
    const acme = html.slice(html.indexOf("org-menu-here"), html.indexOf("org-menu-others"));
    const northwind = html.slice(html.indexOf("org-menu-row-o_north"), html.indexOf("org-menu-row-o_ledger"));
    expect(acme).toContain("Administrator");
    expect(northwind).toContain("Member");
    expect(northwind).not.toContain("Administrator");

    /* And the head follows where you are, not where the account was filed:
       standing in Northwind, the head says Member. */
    const inNorthwind = await menu({ here: NORTHWIND });
    const head = inNorthwind.slice(inNorthwind.indexOf("org-menu-here"), inNorthwind.indexOf("org-menu-others"));
    expect(head).toContain("Northwind");
    expect(head).toContain("Member");
    expect(head).not.toContain("Administrator");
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
    /* The rest of the list stays. The refused row is the only thing that
       goes — and the organisation you are in is above the list either way. */
    expect(html).toContain('data-testid="org-menu-row-o_ledger"');
    expect(html).toContain('data-testid="org-menu-here"');
    expect(html).toContain("Acme");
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

  /**
   * Above eight the list scrolls and gains a field.
   *
   * **The threshold counts the others, not the memberships**, which is what
   * moved: the organisation you are in is no longer one of the rows, so a
   * person in nine of them is choosing between eight and does not need a
   * field to do it. The boundary is asserted from both sides, because a
   * threshold tested only on the side that passes is a threshold nobody has
   * tested.
   */
  it("offers a filter once there are more than eight to choose between", async () => {
    expect(await menu({ orgs: nine(), here: nine()[0] })).not.toContain(
      'data-testid="org-menu-filter"',
    );
    expect(await menu({ orgs: ten(), here: ten()[0] })).toContain('data-testid="org-menu-filter"');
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
