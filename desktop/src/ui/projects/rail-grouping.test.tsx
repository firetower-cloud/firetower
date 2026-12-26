/**
 * The projects in the rail, and the workspaces in them.
 *
 * **It was the second panel's, and the switch it was one of three bandings
 * of has gone.** Project, Status and Repository were three mutually exclusive
 * groupings; the navigation redesign keeps the first and gives up the other
 * two deliberately — `~/ui/RailProjects` carries that argument, and the
 * Dashboard is what answers *what is waiting on me across everything* now.
 *
 * So the tests about the switch, about the one-time migration into Project
 * banding and about somebody *not* in it are retired here rather than
 * relaxed: there is one grouping and everybody is in it. What is kept is
 * every assertion about the tree itself — the seam, the groups, the fold, the
 * rollup mark, the subtraction that stops a row being drawn twice — because
 * none of those was ever about the switch.
 *
 * `renderToStaticMarkup` with a seeded cache, as the rest of `ui/` does: no
 * jsdom, no testing-library, no network. `localStorage` is a real object here
 * rather than a stub that forgets, because what R13 is about is a value that
 * survives — a test against a stub that always answers `null` would pass for
 * the wrong reason.
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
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

  const [{ RailProjects }, start] = await Promise.all([import("~/ui/RailProjects"), import("~/start")]);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <start.StartProvider>
        <RailProjects stale={false} />
      </start.StartProvider>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  fleet.rows = [];
});

/**
 * **Retired: everything about somebody *not* in Project banding.**
 *
 * Three tests stood here — the panel drawn exactly as it shipped, a switch
 * with two options and no Project, and nothing migrated out from under
 * somebody who had never made one. Their subject was the switch, and the
 * switch is given up: there is one grouping and everybody is in it, so the
 * state they described cannot be reached.
 *
 * `firetower.workspaces-by` and `firetower.projectsBandingApplied` are left
 * in whatever storage they are in. Nothing reads them, and a migration that
 * deletes a key to tidy up is a migration that can only fail.
 *
 * What the first of them was really protecting — *somebody with no projects
 * still sees their workspaces* — is not given up with it, and is asserted
 * below under its own name.
 */
describe("somebody who has never made a project", () => {
  /**
   * **Somebody with no projects still sees their workspaces**, which is what
   * this test has always really been protecting.
   *
   * **Re-pointed off the seam.** It asserted `rail-projects-seam` and
   * `panel-new-project` beside the workspaces, because the band carried the
   * way to make a first project. The band is gone: `Projects` is a rail
   * destination and the `+` is on that row, both of which are `Rail.tsx`'s
   * and are asserted in `nav-reachability.test.tsx` where the rail is drawn.
   * This component does not draw them, so asserting them here would be
   * asserting something this render cannot produce.
   *
   * What stays is the half that is this component's: the workspaces are
   * listed, under the band that names them.
   */
  it("still sees their workspaces, under the band that names them", async () => {
    const html = await draw({ sessions: [session()] });
    expect(html).toContain("Ledger rounding");
    expect(html).toContain('data-testid="rail-ungrouped-seam"');
    expect(html).toContain('data-testid="rail-place-w_1"');
    /* And no group, because there is no project to group by. */
    expect(html).not.toContain("pgroup");
  });

  /** Nothing is written to their preferences on the way past. */
  it("has nothing migrated out from under them", async () => {
    const store = storage({ "firetower.workspaces-by": "repo" });
    await draw({ sessions: [session()], store });
    expect(store.held["firetower.workspaces-by"]).toBe("repo");
    expect(store.held["firetower.projectsBandingApplied"]).toBeUndefined();
  });

  /**
   * **And with nothing at all, it says nothing.**
   *
   * **Inverted, not deleted.** This read *the empty state says so rather than
   * nothing* and asserted `rail-empty` and the words `Nothing here.` The
   * owner saw that state rendered and rejected it: *"when it's an empty state
   * I don't want to show 'Projects' 'Not in a project' 'nothing here' it's
   * shitty as fuck."* So the assertion is turned around rather than dropped
   * — the state still has a test, and what it has to be is empty.
   *
   * The sentence is deleted rather than reworded, which is the principle and
   * not a preference: a line whose only job is to say a list is empty has no
   * job, because the empty space already says it. The way to make a first
   * project is the `+` on the Projects row, one level up in `Rail.tsx`.
   */
  it("draws nothing at all when there is nothing in it", async () => {
    const html = await draw();
    expect(html).not.toContain('data-testid="rail-empty"');
    expect(html).not.toContain("Nothing here.");
    expect(html).not.toContain('data-testid="rail-ungrouped-seam"');
    expect(html).not.toContain(COPY.rail.ungrouped);
    /* The wrapper and nothing in it — so this cannot pass by the component
       having stopped rendering altogether. */
    expect(html).toContain('data-testid="rail-projects"');
    expect(html).not.toContain("pband");
    expect(html).not.toContain("pquiet");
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

  /**
   * **Re-pointed to the row that replaced the seam.**
   *
   * It read *says Projects on the seam, and names the way to make one* and
   * asserted the band's link and its `+` title. Both are the rail's own row
   * now — `nav-projects` and `nav-projects-new` — and neither is drawn by
   * this component, so the assertion moved to `nav-reachability.test.tsx`
   * with the markup.
   *
   * What is left here is the words, which is what this describe is for: the
   * `+`'s name is the rail's own key rather than the new-project form's
   * submit button, so rewording that button cannot silently reword a tooltip
   * in the rail. The same guard `ungrouped` has against `chip.unset`, and
   * the one `assignment.test.tsx` records by name as having been got wrong.
   */
  it("gives the + its own string rather than the form's submit button", () => {
    expect(COPY.rail.create).toBe("Create project");
    expect(COPY.rail.create).not.toBe(COPY.page.new);
    /* They read the same today and are separately owned. A test that only
       compared the values would pass if one key were pointed at the other. */
    expect(COPY.rail.create).toBe(COPY.form.create);
    const src = readFileSync(new URL("./copy.ts", import.meta.url), "utf8");
    expect(src).toMatch(/create: "Create project",[\s\S]*?rail: \{/);
    expect(src).toMatch(/rail: \{[\s\S]*?create: "Create project",/);

    /* **And the rail reads its own key.** Two keys holding one sentence buys
       nothing if the control points at the wrong one — the values are equal,
       so every rendered assertion passes either way and only the source says
       which. This is the `rail-ungrouped-seam` defect exactly: the band read
       `chip.unset`, rendered correctly, and would have followed the chip the
       day somebody reworded it. */
    const rail = readFileSync(new URL("../Rail.tsx", import.meta.url), "utf8");
    expect(rail).toContain("COPY.rail.create");
    expect(rail).not.toContain("COPY.form.create");
    expect(rail).not.toContain("COPY.page.new");
  });
});

describe("once there is a project", () => {
  /**
   * **Re-pointed twice now.** It first asserted that a third banding was
   * offered and landed in; the switch went, and what was left was the seam's
   * two controls. The seam has gone the same way — to a rail destination and
   * a `+` on it — so what this component draws at the top is nothing at all,
   * and that is what is asserted.
   *
   * Written as an absence rather than deleted, because the band is the thing
   * a revert would bring back: it is three lines of JSX and it looked right
   * for a release.
   */
  it("draws no heading of its own above the groups", async () => {
    const html = await draw({
      store: inProjectBanding(),
      sessions: [session()],
      projects: [project()],
    });
    expect(html).not.toContain('data-testid="rail-projects-seam"');
    expect(html).not.toContain('data-testid="panel-projects-link"');
    expect(html).not.toContain('data-testid="panel-new-project"');
    /* The groups themselves are untouched, which is the owner's *"all the
       projects directly in the same left rail"* and is not in question. */
    expect(html).toContain('data-testid="rail-group-p_acme"');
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
    expect(html.split('data-testid="rail-place-w_there"').length - 1).toBe(1);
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
   * **Retired: *draws no project groups in Status or Repository*.**
   *
   * It read the stored banding, rendered twice and asserted that neither
   * drew a seam or a group — byte for byte what the panel did before
   * projects existed. There is no Status and no Repository to choose, so
   * both renders would now draw the tree and the assertion would be false
   * rather than vacuous. The capability it guarded is given up deliberately
   * and is named in the specification under *what is deliberately given up*.
   *
   * **Retired: *falls back when the last project goes*.** It asserted that
   * somebody stored in Project banding with no projects left fell back to
   * Status without the stored choice being forgotten. There is nothing to
   * fall back to; what that person sees is the seam and their workspaces
   * under *Not in a project*, which the first describe asserts.
   */
  it("draws the tree whatever is in storage, and leaves the stored choice alone", async () => {
    const store = storage({
      "firetower.workspaces-by": "repo",
      "firetower.projectsBandingApplied": "1",
    });
    const html = await draw({
      sessions: [session({ projectId: "p_acme" })],
      projects: [project()],
      store,
    });
    expect(html).toContain('data-testid="rail-projects"');
    expect(html).toContain('data-testid="rail-group-p_acme"');
    /* The dead key is not read and not written. Deleting it would be a
       migration that can only fail; reading it would be the switch back. */
    expect(store.held["firetower.workspaces-by"]).toBe("repo");
  });
});

/**
 * **Retired: the one-time move to Project banding.**
 *
 * Four tests and `moveToProjectBanding` with them. They decided *when* to move
 * somebody from Status to Project — on the first render with a project rather
 * than on app load, once, with the mark landing in the same step as the move —
 * and every one of them was about a transition between two bandings.
 *
 * There is one grouping. Nobody is moved into it because nobody is outside
 * it, so the function has no decision left to make and the tests have no
 * state to tell apart. `firetower.projectsBandingApplied` is left wherever it
 * is: nothing reads it.
 */

/**
 * R3 — collapsing must never hide an agent waiting on you.
 *
 * Because the rows underneath are gone the mark **replaces** them rather than
 * adding to them, so the ember budget comes out even or better. A collapsed
 * group holding nothing urgent wears no mark at all.
 */
describe("a collapsed group", () => {
  const shut = () => storage({ "firetower.projects-collapsed": JSON.stringify({ p_acme: true }) });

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
