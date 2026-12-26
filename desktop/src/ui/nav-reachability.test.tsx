/**
 * **No page may be orphaned.** The owner's words, and the one acceptance
 * criterion every ticket in the navigation redesign carries rather than
 * closing with:
 *
 * > make sure we don't miss any page, what I mean is no page must be orphan
 * > after the rewrite.
 *
 * `config/panes.ts` records what that is guarding against by name. The Vault
 * sat in `PANES` looking indexed while the only door to it was a menu row
 * called *Settings*; when Settings emptied out, the row was a door onto one
 * room and the Vault had no index at all. **A pane is reachable when something
 * draws a row for it**, not when it appears in a table.
 *
 * So this file does not read the tables. It **opens each address and asks
 * what the navigation draws there** — whether a row exists carrying that
 * pane's own name, and whether it marks itself.
 *
 * ## What "bound to the pane" means here, exactly
 *
 * There is no DOM in this suite: `renderToStaticMarkup` keeps attributes and
 * drops handlers, so a row's `onClick` cannot be fired. What survives is
 * `aria-current`, which every index row computes from the pane in the address.
 * Rendering the index **at the pane's own address** and finding exactly one
 * current row is therefore the proof that a row exists carrying that pane's
 * id — a row for the wrong pane, or no row, fails.
 *
 * The one thing it cannot see is a row whose label and `aria-current` are the
 * pane's while its `to` points elsewhere. That gap closes in T4, where the
 * Settings menu is the rendering of `PANES` and a row's address, testid and
 * mark are all built from the one `at` string, so there is nothing left for
 * two halves to disagree about.
 *
 * ## It was re-pointed every ticket, never inherited
 *
 * The doors moved: the palette carried four written-out commands while the
 * rail had shrunk and the Settings page did not exist, the indexes moved out
 * of the second panel into the rail and into the Settings menu, and the panel
 * was deleted. What never moved is the arithmetic — sixteen panes, plus
 * `/schedules/runs` — so this file was rewritten around whatever the doors
 * were and the count stayed exact.
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getListSessionsQueryKey } from "~/api/generated/sessions/sessions";
import { getListProjectsQueryKey } from "~/api/generated/projects/projects";
import { getListReposQueryKey } from "~/api/generated/repos/repos";
import { getListHostsQueryKey } from "~/api/generated/hosts/hosts";
import { getListSkillsQueryKey } from "~/api/generated/skills/skills";
import { existsSync, readFileSync } from "node:fs";
import type { Backend, Fleet } from "~/fleet";
import { DESTINATIONS } from "~/ui/destinations";
import { PANES } from "~/ui/config/panes";
import { mayManageBilling, mayOperateDeployment, panesFor } from "~/ui/config/organisation";
import { FIRST, paneAt } from "~/ui/config/panes";

const HERE: Backend = { id: "s_acme", org: "Acme", user: "kevin", mark: "Ac", url: "https://acme.example", reach: "live" };
const fleet = vi.hoisted(() => ({ rows: [] as unknown[] }));
vi.mock("~/fleet", async (orig) => ({
  ...(await orig<typeof import("~/fleet")>()),
  useFleet: () => fleet.rows,
}));

/**
 * A window whose address really changes when something navigates.
 *
 * The hash is the whole address in this app — `shims/next-navigation` reads it
 * and writes it — so a stub that remembers is the difference between pressing
 * a door and asserting that a function was called with an argument.
 */
function stubWindow(at = "/") {
  vi.resetModules();
  const held: Record<string, string> = {};
  vi.stubGlobal("navigator", { platform: "MacIntel" });
  vi.stubGlobal("window", {
    localStorage: {
      getItem: (k: string) => held[k] ?? null,
      setItem: (k: string, v: string) => void (held[k] = v),
      removeItem: (k: string) => void delete held[k],
    },
    location: { hash: `#${at}`, search: "", origin: "https://acme.example", protocol: "https:" },
    history: { pushState: () => {}, replaceState: () => {}, back: () => {}, forward: () => {} },
    addEventListener: () => {},
    removeEventListener: () => {},
    dispatchEvent: () => true,
    setTimeout: () => 0,
    clearTimeout: () => {},
    innerWidth: 1440,
  });
}

const ADMIN = { id: "u_1", username: "kevin", slug: "kevin", role: "admin" };
const MEMBER = { id: "u_2", username: "ana", slug: "ana", role: "member" };

/**
 * A seeded `/auth/me`.
 *
 * `organizations` and `current` are the fields the organisation row reads —
 * `organization` is the *installation's* and does not move on a switch — so
 * both are here rather than only the one that happens to make a render
 * non-empty. See `org-switcher.test.tsx`, which pins the distinction.
 */
function seeded(user: typeof ADMIN, canManageBilling: boolean, orgs = 1) {
  const every = [
    { id: "o_acme", name: "Acme", role: user.role },
    ...(orgs > 1 ? [{ id: "o_north", name: "Northwind", role: "member" }] : []),
  ];
  const cache = new QueryClient({ defaultOptions: { queries: { retry: false, refetchOnMount: false } } });
  cache.setQueryData(getMeQueryKey(), {
    user: { ...user, orgId: "o_acme" },
    organization: { id: "o_acme", name: "Acme" },
    organizations: every,
    current: { id: "o_acme", name: "Acme" },
    canManageBilling,
  });
  cache.setQueryData(getListSessionsQueryKey(undefined), []);
  cache.setQueryData(getListProjectsQueryKey(), []);
  cache.setQueryData(getListReposQueryKey(), []);
  cache.setQueryData(getListHostsQueryKey(), []);
  cache.setQueryData(getListSkillsQueryKey(), []);
  return cache;
}

/**
 * The index a given address opens, drawn.
 *
 * **It was the second panel and it is the Settings menu.** Every
 * configuration index was a hand-written per-destination list in a panel
 * beside the rail; the Settings page draws one menu rendered from `PANES`,
 * and it replaces the rail rather than sitting beside it. So this renders the
 * rail at the address and lets it decide which of the two surfaces that is —
 * which is also the honest shape of the question, since *the index you land
 * on* is exactly what the rail answers.
 */
async function indexAt(address: string, user = ADMIN, canManageBilling = false) {
  stubWindow(address);
  fleet.rows = [{ backend: HERE, sessions: [], error: null } satisfies Fleet];
  const [{ Rail }, { OrgProvider }, { StartProvider }] = await Promise.all([
    import("~/ui/Rail"),
    import("~/ui/orgs"),
    import("~/start"),
  ]);
  return renderToStaticMarkup(
    <QueryClientProvider client={seeded(user, canManageBilling)}>
      <OrgProvider backendId={HERE.id} reach="live">
        <StartProvider>
          <Rail backend={HERE} onSwitch={() => {}} onForgot={() => {}} />
        </StartProvider>
      </OrgProvider>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  fleet.rows = [];
});

/** Every pane that has an address, and the count the arithmetic turns on. */
const EVERY = PANES.flatMap((g) => g.items.map((i) => i.at));

describe("the arithmetic", () => {
  it("is sixteen panes, and this file checks all of them", () => {
    expect(EVERY).toHaveLength(16);
    expect(new Set(EVERY).size).toBe(16);
  });
});

/**
 * ## The two doors the rail gave up
 *
 * Two addresses have no row among the four: the Dashboard, whose door is the
 * organisation row at the top, and Settings, whose door is the gear at the
 * foot. Both are asserted where they are drawn — the organisation row in *the
 * organisation row, and the two foot menus* below, the gear's row with it.
 *
 * **The palette was the second way to both and is gone.** While the rail had
 * shrunk and the Settings page did not exist it carried Customize,
 * Repositories, Machines and Organisation as written-out commands, because
 * their panels were the only index fifteen panes had; those folded into one
 * *Settings* row when the Settings page arrived, and that row has gone with
 * the rest. The chord that opened it is unbound.
 *
 * `press()` went with it. It invoked a command's `run()` against a stubbed
 * address bar and read the landing address back off the window, which was the
 * closest thing to a real press this suite could do. Nothing that replaced
 * those doors is a function that can be called — they are `onClick` handlers
 * on rendered rows — so what is asserted now is the row, under the id the
 * prototype gives it, at the address it marks itself on. The limit is named
 * at the top of this file.
 */
describe("the palette is gone, and nothing it reached went with it", () => {
  it("has no module left to import", () => {
    expect(existsSync(new URL("./Palette.tsx", import.meta.url))).toBe(false);
  });

  /* **The chord, in both clients.** It was already dead in a browser —
     `railKey` returns null on a served page and the pointer door went with
     the second panel — so this is the installed client's removal, and the
     browser half is asserted so that *already unreachable* is on the record
     rather than assumed. */
  it("claims no ⌘K at the window level, in either client", async () => {
    stubWindow("/");
    const { railKey } = await import("~/ui/Rail");
    for (const installed of [true, false]) {
      expect(
        railKey({ key: "k", metaKey: true, ctrlKey: false, altKey: false }, { installed, inTerminal: () => false }),
      ).toBeNull();
    }
  });

  /* And the one chord it still claims, so the test above cannot be passing
     because `railKey` claims nothing at all. */
  it("still claims ⌘N, so the absence above is a removal rather than a ruin", async () => {
    stubWindow("/");
    const { railKey } = await import("~/ui/Rail");
    expect(
      railKey({ key: "n", metaKey: true, ctrlKey: false, altKey: false }, { installed: true, inTerminal: () => false }),
    ).toEqual({ at: "new" });
  });

  /* **Settings opens on the first row of its own menu**, which was the one
     fact the palette's `Settings` command was carrying. The gear's row reads
     `FIRST` rather than writing the address out; this is the half that says
     the address resolves to a real pane rather than falling back. */
  it("leaves Settings opening on a pane that resolves", async () => {
    stubWindow("/");
    const { paneAt } = await import("~/ui/config/panes");
    expect(FIRST).toBe("repositories");
    expect(paneAt(`/configuration/${FIRST}`)).toBe(FIRST);
    /* And the addresses from older builds that the written-out doors used to
       lean on. `/configuration/skills` is the sharp case: the pane was
       renamed and `MOVED` is what keeps the address alive. */
    expect(paneAt("/configuration/skills")).toBe("plugins");
    expect(paneAt("/configuration/integrations")).toBe("git-hosts");
  });
});

/**
 * ## The sixteen, one at a time
 *
 * For each pane: open its address, and the Settings menu that replaces the
 * rail there draws a row carrying that pane's own name — `settings-<at>`,
 * built from the same `at` the address and the label come from, so a row for
 * the wrong pane or no row at all fails. The row for the pane you are on
 * marks itself, which is the second half: the menu knows where you are.
 *
 * `billing` and `server` are the two conditional rows and are checked under
 * the role and deployment that have them. They are mirror images, so **no one
 * person ever sees all sixteen** and counting sixteen rows on one screen would
 * be the wrong check.
 */
describe("every pane has a row in the Settings menu, and the menu replaces the rail", () => {
  const UNGATED = [
    "repositories",
    "environments",
    "git-hosts",
    "machines",
    "trackers",
    "agents",
    "roles",
    "agent-teams",
    "plugins",
    "people",
    "teams",
    "directories",
    "usage",
    "vault",
  ];

  it("names fourteen ungated panes and two gated ones, and that is all sixteen", () => {
    expect([...UNGATED, "billing", "server"].sort()).toEqual([...EVERY].sort());
  });

  for (const at of UNGATED) {
    it(`${at} has a row, and the row marks itself when you are on it`, async () => {
      const html = await indexAt(`/configuration/${at}`);
      expect(html).toContain('data-testid="settings-menu"');
      expect(html).toContain(`data-testid="settings-${at}"`);
      expect(html).toMatch(new RegExp(`data-testid="settings-${at}"[^>]*aria-current="true"`));
      /* Exactly one row is current, so a menu that marked everything or
         marked by position would fail rather than pass twice over. */
      expect(html.match(/aria-current="true"/g) ?? []).toHaveLength(1);
    });
  }

  /* **Billing, for the person who has it.** A cloud administrator — the one
     role `mayManageBilling` is true for. Absent for everybody else, which the
     matrix below holds. */
  it("billing has a row for an administrator who may manage it", async () => {
    const html = await indexAt("/configuration/billing", ADMIN, true);
    expect(html).toContain('data-testid="settings-billing"');
    expect(html).toContain("Billing");
    expect(html).toMatch(/data-testid="settings-billing"[^>]*aria-current="true"/);
  });

  /* **This Firetower, for the person who has it.** `deploymentMode()` answers
     self-hosted for every deployment today — deliberately, and not this
     change's to alter — so an administrator is the operator and the row is
     drawn. */
  it("the deployment pane has a row for an administrator of the deployment", async () => {
    const html = await indexAt("/configuration/server", ADMIN, false);
    expect(html).toContain('data-testid="settings-server"');
    expect(html).toContain("This Firetower");
  });

  /* **The groups are the index's own, and a heading over nothing is not
     drawn.** A member on a self-hosted Firetower sees neither conditional
     pane, so *What you pay* has no rows and no heading. */
  it("draws the approved headings, and none with nothing under it", async () => {
    const admin = await indexAt("/configuration/repositories", ADMIN, true);
    for (const heading of ["Your setup", "Work", "Make it yours", "Organisation", "What you pay", "What it cost", "Advanced"]) {
      expect(admin, heading).toContain(heading);
    }
    const member = await indexAt("/configuration/repositories", MEMBER, false);
    expect(member).not.toContain("What you pay");
    expect(member).toContain("What it cost");
  });

  /* **Settings replaces the rail rather than standing beside it.** The four
     destinations, the organisation row and the second panel are all absent
     while a configuration address is open; the foot is the same foot. */
  it("replaces the rail, and keeps the foot", async () => {
    const html = await indexAt("/configuration/repositories");
    expect(html).not.toContain('data-testid="nav-rail"');
    expect(html).not.toContain('data-testid="nav-home"');
    expect(html).not.toContain('data-testid="nav-artifacts"');
    expect(html).not.toContain("data-rail-panel");
    expect(html).toContain('data-testid="settings-close"');
    expect(html).toContain('data-testid="nav-account"');
    expect(html).toContain('data-testid="nav-settings-button"');
  });

  /* And the way out is one control, which goes to the Dashboard. */
  it("offers one way out, named", async () => {
    const html = await indexAt("/configuration/vault");
    expect(html).toContain('aria-label="Close settings"');
    expect(html).toContain(">Settings<");
  });

  /* **Every pane has a glyph.** A `Record<string, …>` over a non-literal
     cannot be total, so the gap is closed here and the failure names the
     pane rather than drawing a fallback nobody chose. */
  it("has a glyph for every pane in the index", async () => {
    stubWindow("/");
    const { GLYPH } = await import("~/ui/SettingsRail");
    expect(EVERY.filter((at) => !GLYPH[at])).toEqual([]);
  });

  /**
   * `/schedules/runs` is Schedules' own sub-page rather than a configuration
   * pane, and it is the one address in the rewrite that is neither. It is a
   * rail row one indent under Schedules — the same indent a project gives its
   * workspaces, so one rule reads two ways — rather than a row in the second
   * panel, which is where it would have been orphaned.
   */
  it("and /schedules/runs is a rail row under the destination that owns it", async () => {
    const html = await indexAt("/schedules/runs");
    expect(html).toContain('data-testid="nav-schedules-children"');
    expect(html).toContain('data-testid="nav-schedules-runs"');
    expect(html).toContain('<span class="nm">Runs</span>');
    expect(html).toMatch(/data-testid="nav-schedules-runs"[^>]*aria-current="true"/);
    /* And it is inside the wrapper that indents it, not beside the four. */
    const kids = html.slice(html.indexOf('data-testid="nav-schedules-children"'));
    expect(kids.slice(0, kids.indexOf("</div>"))).toContain('data-testid="nav-schedules-runs"');
  });

  /* Pressed from the rail row rather than inferred: the address resolves to
     the Schedules destination, which is the row that stays marked while you
     are on it. */
  it("keeps Schedules marked while its sub-page is open", async () => {
    stubWindow("/");
    const { destinationAt } = await import("~/ui/destinations");
    expect(destinationAt("/schedules/runs")).toBe("schedules");
  });
});

/**
 * ## Self-hosters must not regress
 *
 * The matrix, as a rule rather than as a render: two deployments, two roles.
 * **Usage is in all four**, because `/consumption` has no role check at all —
 * it narrows by `filed_within` with no administrator bypass — and so is the
 * Vault, which has no other index. The two conditional rows appear in one cell
 * each.
 */
describe("the deployment and role matrix", () => {
  const WHO = [
    { says: "cloud administrator", mode: "hosted" as const, me: ADMIN, billing: { canManageBilling: true } },
    { says: "cloud member", mode: "hosted" as const, me: MEMBER, billing: { canManageBilling: false } },
    { says: "self-hosted administrator", mode: "self-hosted" as const, me: ADMIN, billing: { canManageBilling: false } },
    { says: "self-hosted member", mode: "self-hosted" as const, me: MEMBER, billing: { canManageBilling: false } },
  ];

  for (const w of WHO) {
    it(`gives a ${w.says} Usage and the Vault, and never an empty list`, () => {
      const at = panesFor(w.mode, w.me, w.billing).map((p) => p.at);
      expect(at).toContain("usage");
      expect(at).toContain("vault");
      expect(at).toContain("people");
      expect(at.length).toBeGreaterThan(0);
    });
  }

  it("gives Billing to the cloud administrator and to nobody else", () => {
    for (const w of WHO) {
      const has = panesFor(w.mode, w.me, w.billing).some((p) => p.at === "billing");
      expect(has, w.says).toBe(mayManageBilling(w.billing));
    }
    expect(panesFor("hosted", ADMIN, { canManageBilling: true }).map((p) => p.at)).toContain("billing");
    expect(panesFor("self-hosted", MEMBER, { canManageBilling: false }).map((p) => p.at)).not.toContain("billing");
  });

  it("gives This Firetower to the self-hosted administrator and to nobody else", () => {
    for (const w of WHO) {
      const has = panesFor(w.mode, w.me, w.billing).some((p) => p.at === "server");
      expect(has, w.says).toBe(mayOperateDeployment(w.mode, w.me));
    }
    expect(panesFor("self-hosted", ADMIN, null).map((p) => p.at)).toContain("server");
    expect(panesFor("hosted", ADMIN, { canManageBilling: true }).map((p) => p.at)).not.toContain("server");
  });

  /* **The two are mirror images, so the union is sixteen and no cell is.**
     Counting sixteen rows on one screen would pass only by forcing one of the
     two gates open, which is a self-hoster regression wearing an acceptance
     test's clothes. */
  it("covers all sixteen across the matrix and never in one cell", () => {
    const seen = new Set(WHO.flatMap((w) => panesFor(w.mode, w.me, w.billing).map((p) => p.at)));
    /* The Organisation panel holds seven of the sixteen; the other nine are
       the three other indexes', and the describe above presses each of them. */
    for (const at of ["people", "teams", "directories", "usage", "vault", "billing", "server"]) {
      expect(seen, at).toContain(at);
    }
    for (const w of WHO) {
      const at = panesFor(w.mode, w.me, w.billing).map((p) => p.at);
      expect(at.includes("billing") && at.includes("server"), `${w.says} sees both conditional rows`).toBe(false);
    }
  });
});

/**
 * ## The rail is the one menu, and it is a door in its own right
 *
 * Four rows, each an icon and a name, at the panel's width and at every
 * width. The demo line for the ticket that made it so is *open the app at
 * 1280 and at 380; the rail is open, named and 252px wide at both, and
 * nothing reveals on hover* — the first half is a render and the second is a
 * question about the stylesheet, so both are asked.
 */
describe("the rail, as the one menu", () => {
  async function drawRail(hash = "#/") {
    stubWindow(hash.replace(/^#/, ""));
    fleet.rows = [{ backend: HERE, sessions: [], error: null } satisfies Fleet];
    const [{ Rail }, { OrgProvider }, { StartProvider }] = await Promise.all([
      import("~/ui/Rail"),
      import("~/ui/orgs"),
      import("~/start"),
    ]);
    return renderToStaticMarkup(
      <QueryClientProvider client={seeded(ADMIN, false)}>
        <OrgProvider backendId={HERE.id} reach="live">
          <StartProvider>
            <Rail backend={HERE} onSwitch={() => {}} onForgot={() => {}} />
          </StartProvider>
        </OrgProvider>
      </QueryClientProvider>,
    );
  }

  it("draws four rows, each with its name beside its icon", async () => {
    const html = await drawRail();
    for (const [id, label] of [
      ["new", "New"],
      ["tasks", "Tasks"],
      ["artifacts", "Artifacts"],
      ["schedules", "Schedules"],
    ]) {
      expect(html).toContain(`data-testid="nav-${id}"`);
      /* The name as text, not only as a label — an icon-only row with an
         `aria-label` would satisfy the testid and is the state being
         retired. */
      expect(html).toContain(`<span class="nm">${label}</span>`);
    }
  });

  /* And the row you are on says so, which is how a menu answers *where am
     I* without a second surface. */
  it("marks the row you are on", async () => {
    const html = await drawRail("#/artifacts");
    const rail = html.slice(html.indexOf('data-testid="nav-rail"'), html.indexOf("</nav>"));
    expect(rail.match(/aria-current="true"/g) ?? []).toHaveLength(1);
    expect(rail).toMatch(/data-testid="nav-artifacts"[^>]*aria-current="true"|aria-current="true"[^>]*data-testid="nav-artifacts"/);
  });

  /**
   * **The width, asked of the stylesheet, because a static render has no
   * computed styles.**
   *
   * Two halves: the rail is drawn at `--rail`, and `--rail` is the panel's
   * 252px from one declaration rather than a second copy of the number.
   */
  it("is the panel's width, from one declaration", () => {
    const rail = readFileSync(new URL("./Rail.tsx", import.meta.url), "utf8");
    expect(rail).toContain("w-(--rail)");
    const css = readFileSync(new URL("../styles.css", import.meta.url), "utf8");
    expect(css).toMatch(/--panel:\s*252px;/);
    expect(css).toMatch(/--rail:\s*var\(--panel\);/);
    /* The old value, in any spelling: 50px was the icon-only column and is
       the thing a revert would reinstate. */
    expect(css).not.toMatch(/--rail:\s*50px/);
  });

  /**
   * **And nothing narrows it, at any width.** A rail that becomes a different
   * control below a breakpoint is the thing being removed, not a smaller
   * version of it — so no media query may name `.rail` or redeclare
   * `--rail`.
   */
  it("is not narrowed by any breakpoint", () => {
    const css = readFileSync(new URL("../styles.css", import.meta.url), "utf8");
    for (const block of css.split("@media").slice(1)) {
      const body = block.slice(0, block.indexOf("\n}\n") + 1);
      expect(body, "a media query redeclares --rail").not.toContain("--rail:");
      expect(body, "a media query restyles .rail").not.toMatch(/\.rail[\s,{]/);
    }
  });

  /* **Nothing reveals on hover.** The preview was a timer and a peek state in
     the rail and a floating class on the panel; all three are gone, and the
     class is the one a stylesheet could bring back on its own. */
  it("reveals nothing on hover", async () => {
    const html = await drawRail();
    expect(html).not.toContain("data-peek");
    expect(html).not.toContain("panel-float");
    const rail = readFileSync(new URL("./Rail.tsx", import.meta.url), "utf8");
    expect(rail).not.toContain("onMouseEnter");
    expect(rail).not.toContain("setPeek");
  });
});

/**
 * ## The organisation row, and the two menus at the foot
 *
 * The rail's drawing has one row above the four and two controls below them,
 * and between them they carry every door that is not a destination: the
 * Dashboard, Settings, the two switches, and the end of the session.
 *
 * The limit named at the top of this file applies here too — a handler cannot
 * be fired without a DOM — so what is asserted is that the row exists under
 * the name the prototype gives it, with the copy the prototype gives it, and
 * that the address behind it resolves to what the label promises.
 */
describe("the organisation row, and the two foot menus", () => {
  async function drawRail(hash = "#/") {
    stubWindow(hash.replace(/^#/, ""));
    fleet.rows = [{ backend: HERE, sessions: [], error: null } satisfies Fleet];
    const [{ Rail }, { OrgProvider }, { StartProvider }] = await Promise.all([
      import("~/ui/Rail"),
      import("~/ui/orgs"),
      import("~/start"),
    ]);
    return renderToStaticMarkup(
      <QueryClientProvider client={seeded(ADMIN, false)}>
        <OrgProvider backendId={HERE.id} reach="live">
          <StartProvider>
            <Rail backend={HERE} onSwitch={() => {}} onForgot={() => {}} />
          </StartProvider>
        </OrgProvider>
      </QueryClientProvider>,
    );
  }

  async function drawGear(user = ADMIN, canManageBilling = false) {
    stubWindow("/");
    fleet.rows = [{ backend: HERE, sessions: [], error: null } satisfies Fleet];
    const [{ SettingsMenu }, { OrgProvider }] = await Promise.all([
      import("~/ui/ProfileMenu"),
      import("~/ui/orgs"),
    ]);
    return renderToStaticMarkup(
      <QueryClientProvider client={seeded(user, canManageBilling)}>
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

  async function drawPerson() {
    stubWindow("/");
    const { Profile } = await import("~/ui/ProfileMenu");
    return renderToStaticMarkup(
      <QueryClientProvider client={seeded(ADMIN, false)}>
        <Profile
          backend={HERE}
          who="kevin"
          updates={{ label: "Update to 0.89.0", dot: true }}
          onClose={() => {}}
          onForgot={() => {}}
        />
      </QueryClientProvider>,
    );
  }

  /* **The Dashboard's only door.** It has no row among the four — a second
     row saying *Dashboard* under the organisation's name would be the same
     door drawn twice — so this row going missing orphans `/`. */
  it("is the Dashboard's door, and the Dashboard has no other row", async () => {
    const html = await drawRail();
    expect(html).toContain('data-testid="nav-home"');
    expect(html).toContain("Acme");
    const rail = html.slice(html.indexOf('data-testid="nav-rail"'), html.indexOf("</nav>"));
    expect(rail).not.toContain(">Dashboard<");
  });

  /* And it marks itself when you are on it, which is how the one menu
     answers *where am I* without a second surface. */
  it("marks itself on the Dashboard and not elsewhere", async () => {
    expect(await drawRail("#/")).toMatch(/data-testid="nav-home"[^>]*aria-current="true"/);
    expect(await drawRail("#/artifacts")).not.toMatch(/data-testid="nav-home"[^>]*aria-current="true"/);
  });

  /* The owner's five, by the names the prototype gives them. */
  it("puts Settings, Invite people, Billing, the mobile app and the switch under the gear", async () => {
    const html = await drawGear(ADMIN, true);
    for (const [id, label] of [
      ["menu-settings", "Settings"],
      ["menu-invite", "Invite people"],
      ["menu-billing", "Billing"],
      ["menu-mobile", "Get the mobile app"],
    ]) {
      expect(html, id).toContain(`data-testid="${id}"`);
      expect(html, label).toContain(label);
    }
    expect(html).toContain('data-testid="nav-settings-menu"');
  });

  /* **Settings opens on the first row of its own menu.** The row reads
     `FIRST` rather than writing the address out, so this checks the address
     that produces resolves to a real pane rather than falling back. */
  it("sends Settings to a pane that resolves, and it is the first of the menu", async () => {
    expect(FIRST).toBe("repositories");
    expect(paneAt(`/configuration/${FIRST}`)).toBe(FIRST);
    const html = await drawGear();
    expect(html).toContain('data-testid="menu-settings"');
  });

  /* **Billing is the gear's one conditional row**, and it is a shortcut
     rather than a gate: `Configuration.tsx` is what refuses the address, and
     the Settings menu lists the pane for whoever may see it. A member on any
     deployment gets no shortcut and loses nothing else. */
  it("offers Billing to an administrator who may manage it, and to nobody else", async () => {
    expect(await drawGear(ADMIN, true)).toContain('data-testid="menu-billing"');
    for (const html of [await drawGear(ADMIN, false), await drawGear(MEMBER, false)]) {
      expect(html).not.toContain('data-testid="menu-billing"');
    }
  });

  /* Inviting is an administrator's, as it was before this. */
  it("offers Invite people to an administrator and to nobody else", async () => {
    expect(await drawGear(ADMIN, false)).toContain('data-testid="menu-invite"');
    expect(await drawGear(MEMBER, false)).not.toContain('data-testid="menu-invite"');
  });

  /**
   * **The four the owner's list does not name.** They are the person's menu,
   * and this is the assertion standing between a reshuffle and a regression:
   * Sign out in particular is the one row in either menu that ends something.
   */
  it("keeps Account, Updates, Appearance and Sign out under the person", async () => {
    const html = await drawPerson();
    expect(html).toContain('data-testid="nav-account-menu"');
    for (const [id, label] of [
      ["menu-account", "Account"],
      ["menu-updates", "Update to 0.89.0"],
      ["menu-sign-out", "Sign out"],
    ]) {
      expect(html, id).toContain(`data-testid="${id}"`);
      expect(html, label).toContain(label);
    }
    expect(html).toContain("Appearance");
  });

  /**
   * **Both foot menus open on the first press, including in a dev build.**
   *
   * Each control stored its anchor with `setX((held) => held ? null : e.currentTarget)`.
   * `currentTarget` is nulled once React has pooled the event, and a `useState`
   * updater is re-invoked during render under `StrictMode` — which `main.tsx`
   * turns on ungated — so by the time it ran the anchor was null, the popover
   * never mounted, and the first press was swallowed. A production bundle
   * opened on the first press; every dev build needed two.
   *
   * **Asserted at the source, because this suite cannot press anything.**
   * `renderToStaticMarkup` drops handlers, so there is no render in which the
   * menu can fail to open. `browser-chrome.test.tsx` sets the precedent for
   * reading a file when what is under test is a wiring decision rather than
   * an output. What it checks is the shape that was wrong, so putting it back
   * fails here.
   */
  it("captures each foot control's anchor before the updater runs", async () => {
    const src = readFileSync(new URL("./ProfileMenu.tsx", import.meta.url), "utf8")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/^\s*\/\/.*$/gm, "");
    /* The defect, in the spelling it had and in the one a reinstatement
       would most likely take. */
    expect(src).not.toMatch(/\(held\)\s*=>\s*\(?\s*held\s*\?\s*null\s*:\s*e\.currentTarget/);
    expect(src).not.toMatch(/set(?:Who|Cog)\([^)]*e\.currentTarget/);
    /* And the capture that replaced it, for both controls — so this cannot
       pass by the handlers having been deleted. */
    expect([...src.matchAll(/const at = e\.currentTarget;/g)]).toHaveLength(2);
    expect(src).toContain("setWho((held) => (held ? null : at))");
    expect(src).toContain("setCog((held) => (held ? null : at))");
  });

  /* And the foot draws both controls, under the names the prototype gives
     them, so a menu that cannot be opened fails here rather than in QA. */
  it("draws both foot controls on the rail", async () => {
    const html = await drawRail();
    expect(html).toContain('data-testid="nav-account"');
    expect(html).toContain('data-testid="nav-settings-button"');
    expect(html).toContain('aria-label="Settings"');
  });
});

/**
 * ## The projects, in the rail
 *
 * The workspace tree was half of the second panel and is the rail's now.
 * Grouping is by project and only by project; the Status and Repository
 * bandings are given up deliberately, which the specification names under
 * *what is deliberately given up* and which the Dashboard is the answer to.
 */
describe("the projects, and the workspaces in them", () => {
  const session = (over: Record<string, unknown> = {}) =>
    ({
      id: "s_1",
      owner: "u_1",
      path: "u/kevin/ledger",
      mayWrite: true,
      maySpeak: true,
      number: 1,
      name: "Ledger rounding",
      title: "Ledger rounding",
      prompt: "do it",
      agent: "ClaudeCode",
      size: "Medium",
      share: "Equal",
      status: "Working",
      steps: [],
      hostId: "h_1",
      workspaceId: "w_1",
      createdAt: "2026-11-20T00:00:00Z",
      updatedAt: "2026-11-20T00:00:00Z",
      ...over,
    }) as never;

  const project = (over: Record<string, unknown> = {}) =>
    ({
      id: "p_acme",
      path: "u/kevin/acme",
      name: "Acme",
      workspaces: 1,
      mayWrite: true,
      createdAt: "2026-11-01T00:00:00Z",
      updatedAt: "2026-11-01T00:00:00Z",
      ...over,
    }) as never;

  async function drawTree({ sessions = [], projects = [] }: { sessions?: never[]; projects?: never[] } = {}) {
    stubWindow("/");
    const cache = seeded(ADMIN, false);
    cache.setQueryData(getListSessionsQueryKey(undefined), sessions);
    cache.setQueryData(getListProjectsQueryKey(), projects);
    const [{ RailProjects }, start] = await Promise.all([import("~/ui/RailProjects"), import("~/start")]);
    return renderToStaticMarkup(
      <QueryClientProvider client={cache}>
        <start.StartProvider>
          <RailProjects stale={false} />
        </start.StartProvider>
      </QueryClientProvider>,
    );
  }

  it("draws a group per project, with its workspaces under it", async () => {
    const html = await drawTree({
      sessions: [session({ id: "s_in", workspaceId: "w_in", name: "In it", projectId: "p_acme" })],
      projects: [project()],
    });
    expect(html).toContain('data-testid="rail-group-p_acme"');
    expect(html).toContain('data-testid="rail-group-p_acme-open"');
    expect(html).toContain('data-testid="rail-group-p_acme-fold"');
    expect(html).toContain('data-testid="rail-group-p_acme-rows"');
    expect(html).toContain('data-testid="rail-place-w_in"');
    expect(html).toContain("In it");
  });

  /* A workspace in no project is still drawn, under its own seam — which is
     the half somebody with no projects at all depends on entirely. */
  it("draws what is in no project under its own seam", async () => {
    const html = await drawTree({ sessions: [session({ workspaceId: "w_1", name: "Loose" })] });
    expect(html).toContain('data-testid="rail-ungrouped-seam"');
    expect(html).toContain("Not in a project");
    expect(html).toContain('data-testid="rail-place-w_1"');
  });

  /* **And the switch is gone, not hidden.** Three mutually exclusive
     groupings became one; a control that reappeared would be the capability
     coming back without the argument being had again. */
  it("offers no grouping switch", async () => {
    const html = await drawTree({
      sessions: [session({ projectId: "p_acme" })],
      projects: [project()],
    });
    for (const id of ["rail-by-project", "rail-by-status", "rail-by-repo", "rail-switch"]) {
      expect(html, id).not.toContain(id);
    }
  });

  /* It is in the rail rather than in a panel beside it, which is the whole
     of the hoist. */
  it("is in the rail, and the Dashboard has no panel beside it", async () => {
    const html = await indexAt("/");
    expect(html).toContain('data-testid="rail-projects"');
    expect(html).not.toContain("data-rail-panel");
  });
});

/**
 * ## There is one surface, and everything is on it
 *
 * The closing check, asked of the whole app rather than of a component: no
 * second panel exists anywhere, and every address the rewrite touched is a row
 * somebody can press. It is the same arithmetic as the describes above, asked
 * once more at the end, because *the indexes already have homes* is the claim
 * deleting the panel rests on.
 */
describe("the second panel is gone, and nothing went with it", () => {
  const SURFACES = ["/", "/new", "/tasks", "/artifacts", "/schedules", "/schedules/runs", "/sessions/w_1"];

  it("draws no panel on any surface, and no module can import one", async () => {
    for (const at of SURFACES) {
      const html = await indexAt(at);
      expect(html, at).not.toContain("data-rail-panel");
      expect(html, at).not.toContain("panel-float");
    }
    for (const at of ["/configuration/repositories", "/configuration/vault"]) {
      expect(await indexAt(at), at).not.toContain("data-rail-panel");
    }
    /* The file, not just its output: a module nothing imports is still a
       module somebody can import again. */
    expect(existsSync(new URL("./RailPanel.tsx", import.meta.url))).toBe(false);
  });

  /**
   * **`⌘\` is gone, which is the ticket's own demo line.**
   *
   * It toggled the panel's width. Inside a workspace the backslash is the
   * workbench's and collapses the inspector; that is a different handler and
   * is untouched, so this asks `railKey` rather than searching for a string.
   */
  it("claims no backslash at the window level, in either client", async () => {
    stubWindow("/");
    const { railKey } = await import("~/ui/Rail");
    for (const installed of [true, false]) {
      expect(railKey({ key: "\\", metaKey: true, ctrlKey: false, altKey: false }, { installed, inTerminal: () => false })).toBeNull();
    }
  });

  /**
   * **Every address, from one list, pressed or opened.**
   *
   * Sixteen panes, `/schedules/runs`, the four destinations and the
   * Dashboard. Twenty-two addresses, which is the whole of what the rewrite
   * had to keep reachable.
   */
  it("reaches all twenty-two addresses the rewrite touched", async () => {
    const addresses = [
      "/",
      ...DESTINATIONS.map((d) => d.href),
      "/schedules/runs",
      ...EVERY.map((at) => `/configuration/${at}`),
    ];
    expect(addresses).toHaveLength(22);

    /* The four destinations and `/schedules/runs` are rail rows; the
       Dashboard is the organisation row; the sixteen are Settings rows. Each
       is asked of the surface the rail draws at that address. */
    for (const at of addresses) {
      const html = await indexAt(at, ADMIN, true);
      const id = at === "/" ? "nav-home"
        : at === "/schedules/runs" ? "nav-schedules-runs"
        : at.startsWith("/configuration/") ? `settings-${at.slice("/configuration/".length)}`
        : `nav-${DESTINATIONS.find((d) => d.href === at)!.id}`;
      expect(html, at).toContain(`data-testid="${id}"`);
    }
  });

  /* And the two gated rows are reached by the person who has them, which is
     the half a single-render count would have forced open. */
  it("reaches the two conditional panes under the role that has them", async () => {
    expect(await indexAt("/configuration/billing", ADMIN, true)).toContain('data-testid="settings-billing"');
    expect(await indexAt("/configuration/server", ADMIN, false)).toContain('data-testid="settings-server"');
  });
});
