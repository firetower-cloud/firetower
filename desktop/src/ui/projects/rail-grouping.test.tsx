/**
 * The rail panel, grouped by project.
 *
 * **The first test is the hardest criterion in the ticket and the easiest to
 * fail by accident**: somebody with no projects must see the panel exactly as
 * it is today. No seam, no group, no empty state, and a switch with *two*
 * options — Project absent rather than inert, because an option that cannot
 * do anything is the same defect in a smaller shape.
 *
 * `renderToStaticMarkup` with a seeded cache, as the rest of `ui/` does: no
 * jsdom, no testing-library, no network. `localStorage` is a real object here
 * rather than a stub that forgets, because what R13 is about is a value that
 * survives — a test against a stub that always answers `null` would pass for
 * the wrong reason.
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getListSessionsQueryKey } from "~/api/generated/sessions/sessions";
import { getListProjectsQueryKey } from "~/api/generated/projects/projects";
import { getListReposQueryKey } from "~/api/generated/repos/repos";
import { COPY } from "~/ui/projects/copy";
import type { Project, Session } from "~/api/generated/model";

const fleet = vi.hoisted(() => ({ rows: [] as unknown[] }));
vi.mock("~/fleet", async (orig) => ({
  ...(await orig<typeof import("~/fleet")>()),
  useFleet: () => fleet.rows,
}));

/** A `localStorage` that actually remembers, because R13 is about memory. */
function storage(seed: Record<string, string> = {}) {
  const held = { ...seed };
  return {
    held,
    api: {
      getItem: (k: string) => held[k] ?? null,
      setItem: (k: string, v: string) => {
        held[k] = v;
      },
      removeItem: (k: string) => {
        delete held[k];
      },
    },
  };
}

/** Somebody already in Project banding, with the migration behind them. */
const inProjectBanding = () =>
  storage({
    "firetower.workspaces-by": "project",
    "firetower.projectsBandingApplied": "1",
  });

const session = (over: Partial<Session> = {}): Session =>
  ({
    id: "s_1",
    owner: "u_1",
    path: "u/kevin/ledger_rounding",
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
  }) as Session;

const project = (over: Partial<Project> = {}): Project => ({
  id: "p_acme",
  path: "u/kevin/acme",
  name: "Acme",
  workspaces: 1,
  mayWrite: true,
  createdAt: "2026-11-01T00:00:00Z",
  updatedAt: "2026-11-01T00:00:00Z",
  ...over,
});

/** Enough of a window for the navigation shim and the preferences. */
function stubWindow(store: ReturnType<typeof storage>) {
  vi.resetModules();
  vi.stubGlobal("navigator", { platform: "MacIntel" });
  vi.stubGlobal("window", {
    localStorage: store.api,
    location: { hash: "#/", search: "", origin: "https://acme.example", protocol: "https:" },
    history: { pushState: () => {}, replaceState: () => {}, back: () => {}, forward: () => {} },
    addEventListener: () => {},
    removeEventListener: () => {},
    setTimeout: () => 0,
    clearTimeout: () => {},
    innerWidth: 1440,
  });
}

async function draw({
  sessions = [],
  projects = [],
  store = storage(),
}: {
  sessions?: Session[];
  projects?: Project[];
  store?: ReturnType<typeof storage>;
} = {}) {
  stubWindow(store);

  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  cache.setQueryData(getMeQueryKey(), {
    user: { id: "u_1", username: "kevin", slug: "kevin", role: "admin" },
    organization: { name: "Acme" },
  });
  cache.setQueryData(getListSessionsQueryKey(undefined), sessions);
  cache.setQueryData(getListProjectsQueryKey(), projects);
  cache.setQueryData(getListReposQueryKey(), []);

  const [panel, start] = await Promise.all([import("~/ui/RailPanel"), import("~/start")]);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <start.StartProvider>
        <panel.RailPanel
          at="home"
          floating={false}
          stale={false}
          pin={{ pinned: true, set: () => {} }}
          onEnter={() => {}}
          onLeave={() => {}}
        />
      </start.StartProvider>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  fleet.rows = [];
});

describe("somebody who has never made a project", () => {
  /**
   * **The constraint the whole feature is built around.** A user who never
   * creates a project sees what they see today — so this asserts the absence
   * of every piece of new chrome at once, rather than one of them.
   */
  it("sees the panel exactly as it ships", async () => {
    const html = await draw({ sessions: [session()] });
    expect(html).not.toContain("rail-projects-seam");
    expect(html).not.toContain("rail-ungrouped-seam");
    expect(html).not.toContain("pgroup");
    expect(html).not.toContain("pkids");
    expect(html).not.toContain("Not in a project");
    // The workspace is still there, drawn the way it always was.
    expect(html).toContain("Ledger rounding");
  });

  /** Absent, not inert. A third option that does nothing is the same defect. */
  it("gets a switch with two options and no Project", async () => {
    const html = await draw({ sessions: [session()] });
    expect(html).toContain('data-testid="rail-by-status"');
    expect(html).toContain('data-testid="rail-by-repo"');
    expect(html).not.toContain('data-testid="rail-by-project"');
  });

  /** And nothing is written to their preferences on the way past. */
  it("has nothing migrated out from under them", async () => {
    const store = storage({ "firetower.workspaces-by": "repo" });
    await draw({ sessions: [session()], store });
    expect(store.held["firetower.workspaces-by"]).toBe("repo");
    expect(store.held["firetower.projectsBandingApplied"]).toBeUndefined();
  });
});

/**
 * **The words, which nothing in this file used to assert.** P3's strings — the
 * seam, the link, the invitation on an empty group — were drawn here and
 * checked nowhere, so the one string §07 flags as deliberately reworded this
 * round was the one with no test on it.
 *
 * They are asserted against `COPY`, and `COPY` is asserted against the
 * prototype in `copy.test.ts`; between the two a reworded label has to pass a
 * check that has read the contract.
 */
describe("the words the rail puts on screen", () => {
  const banded = {
    store: inProjectBanding(),
    sessions: [
      session({ id: "s_in", workspaceId: "w_in", name: "In it", projectId: "p_acme" }),
      session({ id: "s_out", workspaceId: "w_out", name: "Loose" }),
    ],
    projects: [project()],
  };

  /**
   * **Its own key, not the composer chip's.** The two read the same today and
   * §07 specifies them separately; the seam was borrowing `chip.unset`, so
   * rewording the chip — the one the prototype spends two paragraphs arguing
   * about — would have reworded a band in the rail with it.
   */
  it("names the loose band with the rail's own string", async () => {
    const html = await draw(banded);
    expect(html).toContain(`<span>${COPY.rail.ungrouped}</span>`);
  });

  it("says Projects on the seam, and names the way to make one", async () => {
    const html = await draw(banded);
    expect(html).toContain(`>${COPY.page.title}</button>`);
    expect(html).toContain(`title="${COPY.page.new}"`);
  });
});

describe("once there is a project", () => {
  it("offers the third banding and lands in it", async () => {
    const html = await draw({
      store: inProjectBanding(),
      sessions: [session()],
      projects: [project()],
    });
    expect(html).toContain('data-testid="rail-by-project"');
    expect(html).toContain('data-testid="rail-projects-seam"');
    expect(html).toContain('data-testid="panel-projects-link"');
    expect(html).toContain('data-testid="panel-new-project"');
  });

  it("draws a group per project, with the loose ones under their own seam", async () => {
    const html = await draw({
      store: inProjectBanding(),
      sessions: [
        session({ id: "s_in", workspaceId: "w_in", name: "In it", projectId: "p_acme" }),
        session({ id: "s_out", workspaceId: "w_out", name: "Loose" }),
      ],
      projects: [project()],
    });
    expect(html).toContain('data-testid="rail-group-p_acme"');
    expect(html).toContain('data-testid="rail-group-p_acme-rows"');
    expect(html).toContain('data-testid="rail-ungrouped-seam"');
    expect(html).toContain("In it");
    expect(html).toContain("Loose");
  });

  /**
   * **A project filed in a directory holds what it holds.**
   *
   * Its workspaces are the directory's, so they arrive in the shared band
   * rather than in your own — and the group read only your own. A project
   * holding three drew as `0` with no chevron, which is the empty-group
   * treatment applied to a project that is not empty: the one thing that
   * state is supposed to mean.
   *
   * The rows are drawn under the project and not again under `Shared with
   * you`, which is the same subtraction the ungrouped seam makes for yours.
   */
  it("holds the workspaces of a project filed in a directory", async () => {
    const html = await draw({
      store: inProjectBanding(),
      sessions: [
        session({
          id: "s_there",
          workspaceId: "w_there",
          name: "Theirs in it",
          path: "d/backend/ledger_rounding",
          projectId: "p_backend",
        }),
        session({
          id: "s_also",
          workspaceId: "w_also",
          name: "Theirs loose",
          path: "d/backend/spare",
        }),
      ],
      projects: [project({ id: "p_backend", path: "d/backend/acme", workspaces: 1 })],
    });
    // The chevron is the proof it is not being treated as empty.
    expect(html).toContain('data-testid="rail-group-p_backend-fold"');
    expect(html).toContain('data-testid="rail-group-p_backend-rows"');
    expect(html).toContain("Theirs in it");
    // And the one that is in no project is still under the shared band.
    expect(html).toContain("Shared with you");
    expect(html).toContain("Theirs loose");
    /* Drawn once, not once per band. By the row's own id rather than its
       name, which a row prints twice — once as text and once as a title. */
    expect(html.split('data-testid="ws-row-w_there"').length - 1).toBe(1);
  });

  /**
   * **A5 — you make one first and fill it after**, so an empty project still
   * appears. But it is a plain button that opens it, not a disclosure: a
   * chevron promises rows underneath, and unfolding one to reveal a single
   * line telling you to go elsewhere is a promise it cannot keep.
   */
  it("shows an empty project as a button, not a disclosure", async () => {
    const html = await draw({
      store: inProjectBanding(),
      sessions: [session()],
      projects: [project({ workspaces: 0 })],
    });
    expect(html).toContain('data-testid="rail-group-p_acme"');
    expect(html).not.toContain('data-testid="rail-group-p_acme-rows"');
    expect(html).not.toContain('data-testid="rail-group-p_acme-start"');
  });

  /**
   * **R9 — the two are never nested.** Choosing Status or Repository draws
   * flat bands and no project groups at all, which is byte for byte what the
   * panel does today. Cutting the switch instead would be a capability
   * regression arriving as a side effect of making a folder.
   */
  it("draws no project groups in Status or Repository", async () => {
    for (const by of ["status", "repo"]) {
      const store = storage({
        "firetower.workspaces-by": by,
        // Already migrated, so the choice below is a real one.
        "firetower.projectsBandingApplied": "1",
      });
      const html = await draw({
        sessions: [session({ projectId: "p_acme" })],
        projects: [project()],
        store,
      });
      expect(html, by).not.toContain("rail-projects-seam");
      expect(html, by).not.toContain('data-testid="rail-group-p_acme"');
      expect(html, by).not.toContain("rail-ungrouped-seam");
      // And the third option is still offered, because they have a project.
      expect(html, by).toContain('data-testid="rail-by-project"');
    }
  });

  /**
   * Somebody who was in Project banding and then removed their last project
   * has a stored value with nothing behind it. The panel falls back rather
   * than drawing a mode with nothing in it — and the stored choice is left
   * alone, so making one again restores it.
   */
  it("falls back when the last project goes, without forgetting the choice", async () => {
    const store = storage({
      "firetower.workspaces-by": "project",
      "firetower.projectsBandingApplied": "1",
    });
    const html = await draw({ sessions: [session()], projects: [], store });
    expect(html).not.toContain("rail-projects-seam");
    expect(html).not.toContain('data-testid="rail-by-project"');
    expect(store.held["firetower.workspaces-by"]).toBe("project");
  });
});

/**
 * R13 — the migration fires on the first render with a project, not on app
 * load. A key bump would reset somebody who still has no projects, who would
 * then make their first one and see nothing change: the exact failure this
 * exists to prevent.
 */
describe("the one-time move to Project banding", () => {
  /** With a real `localStorage` behind it, because what it decides is memory. */
  async function asked(projects: number, seed: Record<string, string> = {}) {
    const store = storage(seed);
    stubWindow(store);
    const { moveToProjectBanding } = await import("~/ui/RailPanel");
    return { moved: moveToProjectBanding(projects), store };
  }

  it("moves somebody the first time they have a project", async () => {
    const { moved, store } = await asked(1, { "firetower.workspaces-by": "status" });
    expect(moved).toBe("project");
    expect(store.held["firetower.projectsBandingApplied"]).toBe("1");
  });

  /**
   * **The trigger is the project, not the app starting.** A key bump fires on
   * load, when the person may still have no projects: they would be reset,
   * then make their first project and still see nothing change, which is the
   * failure this exists to prevent.
   */
  it("leaves somebody with no projects exactly as they were", async () => {
    const { moved, store } = await asked(0, { "firetower.workspaces-by": "repo" });
    expect(moved).toBeNull();
    expect(store.held["firetower.workspaces-by"]).toBe("repo");
    expect(store.held["firetower.projectsBandingApplied"]).toBeUndefined();
  });

  it("fires once, so any choice made afterwards sticks", async () => {
    const first = await asked(1);
    expect(first.moved).toBe("project");

    const { moved } = await asked(1, { "firetower.projectsBandingApplied": "1" });
    expect(moved).toBeNull();
  });

  /** And the mark lands in the same step as the move, never a render later. */
  it("marks it done at the moment it decides to move", async () => {
    const store = storage();
    stubWindow(store);
    const { moveToProjectBanding } = await import("~/ui/RailPanel");
    expect(moveToProjectBanding(2)).toBe("project");
    expect(moveToProjectBanding(2)).toBeNull();
  });
});

/**
 * R3 — collapsing must never hide an agent waiting on you.
 *
 * Because the rows underneath are gone the mark **replaces** them rather than
 * adding to them, so the ember budget comes out even or better. A collapsed
 * group holding nothing urgent wears no mark at all.
 */
describe("a collapsed group", () => {
  const shut = () =>
    storage({
      "firetower.workspaces-by": "project",
      "firetower.projectsBandingApplied": "1",
      "firetower.projects-collapsed": JSON.stringify({ p_acme: true }),
    });

  it("hides its rows and survives a reload", async () => {
    const html = await draw({
      sessions: [session({ name: "In it", projectId: "p_acme" })],
      projects: [project()],
      store: shut(),
    });
    expect(html).toContain('data-testid="rail-group-p_acme"');
    expect(html).toContain('aria-expanded="false"');
    expect(html).not.toContain('data-testid="rail-group-p_acme-rows"');
    expect(html).not.toContain("In it");
  });

  it("still surfaces a workspace waiting on an answer", async () => {
    const html = await draw({
      sessions: [session({ name: "In it", projectId: "p_acme", status: "NeedsYou" })],
      projects: [project()],
      store: shut(),
    });
    expect(html).toContain('data-testid="rail-group-p_acme-mark"');
    // And the row it stands for is gone, so the budget comes out even.
    expect(html).not.toContain("In it");
  });

  it("wears no mark when nothing in it is waiting", async () => {
    const html = await draw({
      sessions: [session({ name: "In it", projectId: "p_acme", status: "Ended" })],
      projects: [project({ workspaces: 0 })],
      store: shut(),
    });
    expect(html).not.toContain('data-testid="rail-group-p_acme-mark"');
  });
});
