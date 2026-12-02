/**
 * Putting workspaces in projects, as the screens draw it.
 *
 * **The rule these are written around is D3**: a workspace may only join a
 * project filed under its own permission root. The server enforces it; what
 * these check is that the client never *offers* the thing the server would
 * refuse — §8's "deciding in the client what the server decides" read the
 * right way round, where the client asks the rule rather than guessing at the
 * answer afterwards.
 */
import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { ProjectPanel } from "~/ui/projects/ProjectChip";
import { COPY } from "~/ui/projects/copy";
import { assign } from "~/ui/projects/assign";
import { byActivity, joinableBy, latestIn, permissionRoot } from "~/ui/projects/scope";
import type { Project, Session } from "~/api/generated/model";

/**
 * The one call `assign` makes, so a refusal can be handed to it. Partial, not
 * whole: `useSessions` reads `useListSessions` out of the same module and the
 * panel below is drawn through it.
 */
const server = vi.hoisted(() => ({ setProject: vi.fn() }));
vi.mock("~/api/generated/sessions/sessions", async (orig) => ({
  ...(await orig<typeof import("~/api/generated/sessions/sessions")>()),
  setProject: server.setProject,
}));

const project = (over: Partial<Project> = {}): Project => ({
  id: "p_acme",
  path: "u/kevin/acme",
  name: "Acme",
  workspaces: 0,
  mayWrite: true,
  createdAt: "2026-11-01T00:00:00Z",
  updatedAt: "2026-11-01T00:00:00Z",
  ...over,
});

function panel(
  projects: Project[],
  chosen: Project | null = null,
  as?: "home-project" | "project-picker",
  owned?: number,
) {
  const cache = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <ProjectPanel
        projects={projects}
        chosen={chosen}
        onPick={() => {}}
        onNew={() => {}}
        as={as}
        owned={owned}
      />
    </QueryClientProvider>,
  );
}

describe("the project selector", () => {
  /**
   * The scope is named rather than refused after the fact. Every project is
   * personal in v1, so it always reads this — and it stays a heading so the
   * day a project can be filed in a directory it has somewhere true to say
   * so.
   */
  it("names the scope in its heading", () => {
    const html = panel([project()]);
    expect(html).toContain('data-testid="home-project-scope"');
    expect(html).toContain("Your projects");
  });

  it("offers being in none at all, and says it in words", () => {
    const html = panel([project()]);
    expect(html).toContain('data-testid="home-project-none"');
    expect(html).toContain(COPY.chip.none);
    expect(html).toContain('data-testid="home-project-p_acme"');
  });

  /** `New project…` is pinned beside the scroller, never inside it. */
  it("always offers making one", () => {
    expect(panel([])).toContain('data-testid="home-project-new"');
    expect(panel([])).toContain(COPY.picker.new);
    expect(panel([])).toContain('data-testid="home-project-empty"');
    expect(panel([])).toContain(COPY.picker.none);
  });

  /**
   * `Sift`'s own rule: a search field over a list you can read is furniture
   * pretending to be a control.
   */
  it("offers a search only past five", () => {
    const five = [1, 2, 3, 4, 5].map((n) => project({ id: `p_${n}`, name: `P${n}` }));
    expect(panel(five)).not.toContain(COPY.picker.find);
    expect(panel([...five, project({ id: "p_6", name: "P6" })])).toContain(COPY.picker.find);
  });

  /**
   * **The name and nothing else.** A count and a description belong to the
   * list page, where you are surveying what you have. Here you are choosing
   * where this conversation goes, and on a young Firetower every row reads
   * `empty` — a column of the same word, standing where the answer should be.
   */
  it("offers the name and nothing else", () => {
    const html = panel([project({ workspaces: 3, description: "Client work." })]);
    expect(html).toContain("Acme");
    expect(html).not.toContain("3 workspaces");
    expect(html).not.toContain("Client work.");
    expect(panel([project({ workspaces: 0 })])).not.toContain("empty");
  });
});

/**
 * One control, reached two ways, and the contract names it twice.
 *
 * The shelf and a workspace's own menu ask the same question. Building two of
 * it is the second copy that drifts; naming one of them twice costs a prop.
 */
describe("the same panel, from a workspace's own menu", () => {
  it("answers to the picker's names", () => {
    const html = panel([project()], null, "project-picker");
    expect(html).toContain('data-testid="project-picker"');
    expect(html).toContain('data-testid="project-picker-scope"');
    expect(html).toContain('data-testid="project-picker-p_acme"');
    expect(html).toContain('data-testid="project-picker-new"');
    expect(panel([], null, "project-picker")).toContain('data-testid="project-picker-none"');
  });

  /**
   * **And offers no `Not in a project` row.** Taking a workspace out is its
   * own entry in the menu this opens from; a second way to do it on the card
   * is a card that disagrees with itself. The shelf does offer it, because a
   * workspace being started has to be able to go nowhere.
   */
  it("leaves taking it out to the menu that opened it", () => {
    expect(panel([project()], null, "project-picker")).not.toContain(
      'data-testid="home-project-none"',
    );
    expect(panel([project()])).toContain('data-testid="home-project-none"');
  });
});

describe("what order projects come in", () => {
  const busy = project({ id: "p_busy", workspaces: 2, updatedAt: "2026-11-30T00:00:00Z" });
  const newer = project({ id: "p_new", workspaces: 1, updatedAt: "2026-11-01T00:00:00Z" });
  const empty = project({ id: "p_empty", workspaces: 0, updatedAt: "2026-11-30T00:00:00Z" });

  const place = (
    id: string,
    projectId: string | null,
    updatedAt: string,
    status: Session["status"] = "Working",
  ) =>
    ({
      id,
      name: id,
      startedAt: updatedAt,
      runs: [{ id: `s_${id}`, projectId, updatedAt, status } as unknown as Session],
    }) as unknown as Parameters<typeof latestIn>[0][number];

  /**
   * **A4 is about the workspaces, not the project row.** `p_busy` has the
   * later `updatedAt` of the two projects and the older work in it; what
   * decides is the work. Ordering on the project's own clock would put them
   * the other way round, which is the bug this pins.
   */
  it("puts the most recently worked-in first, not the most recently renamed", () => {
    const latest = latestIn([
      place("w_busy", "p_busy", "2026-11-02T00:00:00Z"),
      place("w_new", "p_new", "2026-11-25T00:00:00Z"),
    ]);
    expect(byActivity([busy, newer], latest).map((p) => p.id)).toEqual(["p_new", "p_busy"]);
  });

  /** A5 — an empty project still appears, and sorts last whatever its date. */
  it("sorts one nobody has worked in last, without hiding it", () => {
    const latest = latestIn([place("w_busy", "p_busy", "2026-11-02T00:00:00Z")]);
    expect(byActivity([empty, busy], latest).map((p) => p.id)).toEqual(["p_busy", "p_empty"]);
  });

  /** A workspace in no project contributes nothing to anybody's order. */
  it("ignores workspaces that are in no project", () => {
    expect(latestIn([place("w_loose", null, "2026-11-30T00:00:00Z")]).size).toBe(0);
  });

  /**
   * **A4 is about recent work, and the rule is asked once.** The rail dropped
   * ended runs before it grouped anything and the composer's shelf did not, so
   * a project whose only recent work had since finished sorted high in one
   * list and low in the other, in the same window, at the same moment. The
   * filter is inside `latestIn` now, so whichever list is handed in gets the
   * same answer.
   */
  it("does not count work that has ended", () => {
    const latest = latestIn([
      place("w_done", "p_busy", "2026-11-30T00:00:00Z", "Ended"),
      place("w_live", "p_new", "2026-11-02T00:00:00Z"),
    ]);
    expect(latest.get("p_busy")).toBeUndefined();
    expect(byActivity([busy, newer], latest).map((p) => p.id)).toEqual(["p_new", "p_busy"]);
  });

  /** With nothing to go on it still answers, on the projects' own clocks. */
  it("falls back to the project's own clock rather than refusing to sort", () => {
    expect(byActivity([newer, busy]).map((p) => p.id)).toEqual(["p_busy", "p_new"]);
  });
});

describe("the scope a workspace may be filed into", () => {
  /**
   * D3, as the client reads it. The `Add workspaces` list offers only
   * workspaces under the project's own root, so the control the server would
   * refuse is never drawn.
   */
  it("is the first two labels of the path and nothing deeper", () => {
    expect(permissionRoot("u/kevin/ledger_rounding")).toBe("u/kevin");
    expect(permissionRoot("d/backend/eu/west/fire_01")).toBe("d/backend");
  });

  it("does not match a workspace filed in a directory against a personal project", () => {
    const workspace: Pick<Session, "path"> = { path: "d/backend/ledger_rounding" };
    expect(permissionRoot(String(workspace.path))).not.toBe(
      permissionRoot(project().path),
    );
  });
});

/**
 * The same rule read from the workspace's end, which is the end the rail's
 * menu asks from.
 *
 * **The picker used to be handed every project there is.** A workspace filed
 * in `d/backend` was offered every `u/<you>/…` project, the server refused the
 * one that was picked, and the refusal went nowhere — the broken button §8
 * names, built out of a list nobody had scoped.
 */
describe("which projects a workspace may actually join", () => {
  const mine = project();
  const anas = project({ id: "p_ana", path: "u/ana/acme" });

  it("offers the ones under its own root and no others", () => {
    expect(joinableBy([mine, anas], "u/kevin/ledger_rounding").map((p) => p.id)).toEqual([
      "p_acme",
    ]);
  });

  /**
   * D3 — the same root, which is what this has always asked. Neither of
   * these two is filed in `d/backend`, so neither is offered; a project that
   * *was* filed there would be.
   */
  it("offers a workspace filed in a directory only what is filed there too", () => {
    expect(joinableBy([mine, anas], "d/backend/ledger_rounding")).toEqual([]);
    const backends = { ...mine, id: "p_backend", path: "d/backend/q4" };
    expect(
      joinableBy([mine, anas, backends], "d/backend/ledger_rounding").map((p) => p.id),
    ).toEqual(["p_backend"]);
  });

  it("is not fooled by a path with more labels than a root", () => {
    expect(joinableBy([mine], "u/kevin/deep/er/still").map((p) => p.id)).toEqual(["p_acme"]);
  });

  /**
   * And the panel says which of the two empties it is.
   *
   * **`None yet.` is about the world, not about this workspace.** Somebody
   * who owns three projects, opening this on a workspace that is not theirs,
   * was told they had none — which is false; the list is scoped by D3, not
   * empty. The two cases read differently and are chosen between on what the
   * person owns, not on what survived the scoping.
   */
  it("says the rule scoped the list, not that there are no projects", () => {
    const html = panel(
      joinableBy([mine], "d/backend/ledger_rounding"),
      null,
      "project-picker",
      1,
    );
    expect(html).toContain('data-testid="project-picker-yours-only"');
    expect(html).toContain(COPY.picker.samePlaceOnly);
    expect(html).not.toContain(COPY.picker.none);
    expect(html).not.toContain('data-testid="project-picker-p_acme"');
  });

  /**
   * **And in the other way a workspace stops being yours.** Somebody else's
   * personal space, shared with you, scopes to nothing for the same reason a
   * directory does — which is why the sentence states the rule rather than
   * naming the directory, and why there is no third branch here.
   */
  it("says the same thing about a workspace in somebody else's space", () => {
    const html = panel(joinableBy([mine], "u/sam/ledger_rounding"), null, "project-picker", 1);
    expect(html).toContain('data-testid="project-picker-yours-only"');
    expect(html).toContain(COPY.picker.samePlaceOnly);
  });

  it("still says there are none to somebody who has none", () => {
    const html = panel(joinableBy([], "d/backend/ledger_rounding"), null, "project-picker", 0);
    expect(html).toContain('data-testid="project-picker-none"');
    expect(html).toContain(COPY.picker.none);
    expect(html).not.toContain('data-testid="project-picker-yours-only"');
  });

  /** The shelf is never handed a scoped list, so it never says the other thing. */
  it("leaves the composer's shelf with the one empty line it has always had", () => {
    const html = panel([], null, "home-project");
    expect(html).toContain('data-testid="home-project-empty"');
    expect(html).not.toContain('data-testid="project-picker-yours-only"');
  });
});

/**
 * **And the refusal is caught even so.** Filtering means the UI cannot reach
 * it; a list read a moment ago, or the workspace being moved in another
 * window, still can. Swallowing it is what made the first one invisible.
 */
describe("what happens when the server refuses the move", () => {
  it("hands the server's own sentence to the screen", async () => {
    const refusal = new Error(
      "Acme is in u/kevin and this workspace is in d/backend. A project can only hold workspaces filed in the same place.",
    );
    server.setProject.mockRejectedValueOnce(refusal);
    const said: (string | null)[] = [];
    const refresh = vi.fn(async () => {});

    await assign("s_1", "p_acme", (t) => said.push(t), refresh);

    expect(said).toEqual([null, refusal.message]);
    /* Nothing is re-read, because nothing changed. */
    expect(refresh).not.toHaveBeenCalled();
  });

  it("re-reads and says nothing when it worked", async () => {
    server.setProject.mockResolvedValueOnce(undefined);
    const said: (string | null)[] = [];
    const refresh = vi.fn(async () => {});

    await assign("s_1", null, (t) => said.push(t), refresh);

    expect(server.setProject).toHaveBeenCalledWith("s_1", { projectId: null });
    expect(said).toEqual([null]);
    expect(refresh).toHaveBeenCalledOnce();
  });
});

/** Every string P2 adds, against the prototype's §07 table. */
describe("the words, as the prototype wrote them", () => {
  it("matches the string table", () => {
    expect(COPY.chip.unset).toBe("Project");
    expect(COPY.chip.none).toBe("Not in a project");
    expect(COPY.chip.set("Acme")).toBe("In Acme");
    expect(COPY.chip.title).toBe("Which project this workspace belongs with");

    /* Both forms. A workspace in a directory is offered that directory's
       projects and the heading says so, which is the boundary named rather
       than an error after the fact. */
    expect(COPY.picker.scope()).toBe("Your projects");
    expect(COPY.picker.scope("Design")).toBe("Projects in Design");
    expect(COPY.picker.none).toBe("None yet.");
    expect(COPY.picker.samePlaceOnly).toBe("A workspace can only join a project filed in the same place.");
    expect(COPY.picker.find).toBe("Find a project");
    expect(COPY.picker.new).toBe("New project…");

    expect(COPY.workspace.add).toBe("Add to a project…");
    expect(COPY.workspace.move).toBe("Move to another project…");
    expect(COPY.workspace.takeOut("Acme")).toBe("Take out of Acme");

    expect(COPY.one.workspaces).toBe("Workspaces");


    expect(COPY.filing.leaving("Acme", "Backend")).toBe(
      "It leaves Acme too. That project is yours, and this will be Backend’s.",
    );

    /* Filing a project hands its workspaces over with it, and the dialog
       says how many. Three branches so that "1 workspaces" never reaches
       anybody — the argument `remove.body` already makes. */
    expect(COPY.filing.carries(3, "Backend")).toBe(
      "Its 3 workspaces go too, and become Backend’s.",
    );
    expect(COPY.filing.carries(1, "Backend")).toBe(
      "The workspace in it goes too, and becomes Backend’s.",
    );
    expect(COPY.filing.carriesBack(3)).toBe("Its 3 workspaces come too, and become yours.");
    expect(COPY.filing.carriesBack(1)).toBe(
      "The workspace in it comes too, and becomes yours.",
    );
    expect(COPY.form.duplicateIn("Backend", "Acme")).toBe(
      "Backend already has a project called Acme.",
    );
  });

  /**
   * **A location chip is a bare value in mono and never contains a
   * preposition.** That is categorical, not stylistic, and it is what keeps
   * the two pill-shaped controls from reading as the same one.
   *
   * The two halves defend it differently. Set, the chip says a relation —
   * `In Acme` cannot be parsed as a location. Unset, it names itself:
   * `Project` is the control's own word, not any value it could hold, so
   * there is still nothing on the shelf a location chip could be confused
   * with. What must never happen is the chip rendering a bare name.
   */
  it("names itself when unset, and says a relation when set", () => {
    expect(COPY.chip.set("Acme")).toMatch(/^In /);
    expect(COPY.chip.set("Acme")).not.toBe("Acme");
    expect(COPY.chip.unset).toBe("Project");
    expect(COPY.chip.unset).not.toMatch(/[/]/);
  });

  /**
   * **And the option in its panel is a second string, not the same one.**
   * The chip names the field; the row names what picking it does, in a column
   * where `Project` would be one word among project names. They shared a key
   * until the chip's label changed, which took the row with it — the
   * `rail-ungrouped-seam` mistake, one control along.
   */
  it("does not let the panel's option follow the chip's label", () => {
    expect(COPY.chip.none).not.toBe(COPY.chip.unset);
    expect(panel([project()])).toContain(`>${COPY.chip.none}<`);
  });
});
