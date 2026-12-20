/**
 * The projects list page, against the contract it was drawn to.
 *
 * **These assert names and words, not layout.** The approved prototype carries
 * the ids a later pass checks by name and a table of every string it puts on
 * screen; inventing either breaks every downstream check, so the strings are
 * compared character for character and the ids are looked for by name.
 *
 * The states are the prototype's own: loading, nothing yet, and a list. A
 * project with no workspaces is an ordinary row rather than a missing one —
 * you make one first and fill it after.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { ProjectsPage, sheetOn } from "~/ui/projects/ProjectsPage";
import { ProjectForm } from "~/ui/projects/ProjectForm";
import { COPY } from "~/ui/projects/copy";
import { duplicateIn, permissionRoot } from "~/ui/projects/scope";
import { ConfirmProvider } from "~/ui/Confirm";
import { getListProjectsQueryKey } from "~/api/generated/projects/projects";
import { getListDirectoriesQueryKey } from "~/api/generated/access/access";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import type { Directory, Me, Project } from "~/api/generated/model";

const ME: Me = {
  user: {
    id: "u_1",
    orgId: "o_1",
    username: "kevin",
    slug: "kevin",
    role: "admin",
    mustChangePassword: false,
  },
  organization: null,
  organizations: [],
};

const backend: Directory = {
  id: "d_1",
  name: "Backend",
  slug: "backend",
  workspaces: 0,
  hosts: 0,
  agentAccounts: 0,
  projects: 0,
  secrets: 0,
  skills: 0,
  environments: 0,
};

const project = (over: Partial<Project> = {}): Project => ({
  id: "p_acme",
  path: "u/kevin/acme",
  name: "Acme",
  workspaces: 0,
  mayWrite: true,
  createdAt: new Date().toISOString(),
  updatedAt: new Date().toISOString(),
  ...over,
});

function draw(
  projects: Project[] | undefined,
  { makeOne, directories = [backend] }: { makeOne?: boolean; directories?: Directory[] } = {},
) {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  cache.setQueryData(getMeQueryKey(), ME);
  cache.setQueryData(getListDirectoriesQueryKey(), directories);
  if (projects) cache.setQueryData(getListProjectsQueryKey(), projects);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <ConfirmProvider>
        <ProjectsPage makeOne={makeOne} />
      </ConfirmProvider>
    </QueryClientProvider>,
  );
}

function form(project: Project | null, siblings: Project[], directories: Directory[] = [backend]) {
  return renderToStaticMarkup(
    <ProjectForm
      project={project}
      siblings={siblings}
      directories={directories}
      me={ME.user}
      onSave={async () => {}}
      onClose={() => {}}
    />,
  );
}

describe("the page's three states", () => {
  it("says the shape of the rows while they are coming", () => {
    const html = draw(undefined);
    expect(html).toContain('data-testid="projects-page"');
    expect(html).toContain('data-testid="projects-loading"');
    // Nothing is claimed about the list until the list arrives.
    expect(html).not.toContain('data-testid="projects-empty"');
    expect(html).not.toContain('data-testid="projects-rows"');
  });

  it("offers the one way to start when there are none, and only there", () => {
    const html = draw([]);
    expect(html).toContain('data-testid="projects-empty"');
    expect(html).toContain(COPY.page.emptyTitle);
    expect(html).toContain(COPY.page.emptyNote);
    expect(html).toContain('data-testid="projects-empty-new"');
    /* **The head does not wear it too.** The blank's own button is the same
       action with the sentence that explains it, and two primaries on one
       screen is the habit `config/bits.tsx` names. */
    expect(html).not.toContain('data-testid="projects-new"');
  });

  it("lists what there is, with the head's action back", () => {
    const html = draw([project(), project({ id: "p_q4", name: "Q4 Launch", path: "u/kevin/q4_launch" })]);
    expect(html).toContain('data-testid="projects-rows"');
    expect(html).toContain('data-testid="projects-row-p_acme"');
    expect(html).toContain('data-testid="projects-row-p_q4"');
    expect(html).toContain('data-testid="projects-new"');
    expect(html).not.toContain('data-testid="projects-empty"');
  });
});

describe("what a row says", () => {
  it("counts the workspaces in it, and says empty rather than zero", () => {
    expect(draw([project({ workspaces: 0 })])).toContain(">empty<");
    expect(draw([project({ workspaces: 1 })])).toContain(">1 workspace<");
    expect(draw([project({ workspaces: 7 })])).toContain(">7 workspaces<");
  });

  /** An empty project still appears. You make one first and fill it after. */
  it("shows a project holding nothing", () => {
    expect(draw([project({ workspaces: 0 })])).toContain('data-testid="projects-row-p_acme"');
  });

  it("wears its description under the name when it has one", () => {
    expect(draw([project({ description: "Everything for the April release." })])).toContain(
      "Everything for the April release.",
    );
  });

  /**
   * Where it sits, in the location chip's own words. `yours` for your own
   * space, the directory root for a directory — never the whole path, which
   * is a name with separators in it and not the permission.
   */
  it("says where it is", () => {
    const mine = draw([project()]);
    expect(mine).toContain('data-testid="projects-row-p_acme-where"');
    expect(mine).toContain(">yours<");

    const theirs = draw([project({ path: "d/backend/acme" })]);
    expect(theirs).toContain(">d/backend<");
  });

  /**
   * **And it is the control, not a label.** The chip opens the same sharing
   * sheet the rest of the app opens: a project is Placed, so it files the way
   * everything else files. It was a `span` while nothing could move one.
   *
   * A `button` is what makes that true in the markup, and `title` is the
   * word every other location chip in the product carries.
   */
  it("is the control that moves it, not a label", () => {
    const html = draw([project()]);
    const chip = html.slice(html.indexOf('projects-row-p_acme-where'));
    expect(chip.slice(0, 200)).toContain("<button");
    expect(chip.slice(0, 200)).toContain("Who can access it");
  });

  /**
   * A control somebody does not have is not drawn. A viewer reads the row and
   * is offered nothing on it, rather than a menu that refuses.
   */
  it("draws the menu only for somebody who may change it", () => {
    const writable = draw([project({ mayWrite: true })]);
    expect(writable).toContain('data-testid="projects-row-p_acme-menu"');
    expect(writable).toContain(COPY.menu.label);

    const read_only = draw([project({ mayWrite: false })]);
    expect(read_only).not.toContain('data-testid="projects-row-p_acme-menu"');
  });

  /**
   * **An id that selects three things selects none.** The `⋯` is C3's
   * deliberate deviation and the detail page's `project-menu` is §02's name
   * for *the one menu on one project*; a list wearing it once per row hands a
   * check an arbitrary project. The row already names its parts.
   */
  it("gives each row's menu the row's own name, not the detail page's", () => {
    const html = draw([project(), project({ id: "p_q4", name: "Q4 Launch" })]);
    expect(html).toContain('data-testid="projects-row-p_acme-menu"');
    expect(html).toContain('data-testid="projects-row-p_q4-menu"');
    expect(html).not.toContain('data-testid="project-menu"');
  });

  /**
   * F6 — `projects-row-<id>-open` was never declared, and `Open {project}` is
   * §07's string for the workbench header. The row says its own name.
   */
  it("opens under its own name and borrows no id for it", () => {
    const html = draw([project()]);
    expect(html).not.toContain("projects-row-p_acme-open");
    expect(html).not.toContain("Open Acme");
    expect(html).toContain('title="Acme"');
  });
});

/**
 * The create sheet follows the address.
 *
 * **`/projects` and `/projects/new` draw the same component at the same
 * position**, so React keeps the instance between them and anything seeded in
 * a `useState` initialiser is read once and never again. The rail's `+` from
 * the list page was therefore dead: the hash changed, the sheet did not open,
 * and the address described a screen that was not up. Same on
 * close-then-reopen, because the address still said `new`.
 *
 * There is no DOM in this suite, so the press itself is not simulated; what is
 * pinned is that the answer is a function of the address and of what is being
 * edited, read fresh, with nothing latched at mount.
 */
describe("opening the create sheet", () => {
  it("is shut on the list and open on new", () => {
    expect(draw([project()])).not.toContain('data-testid="project-form"');

    const made = draw([project()], { makeOne: true });
    expect(made).toContain('data-testid="project-form"');
    expect(made).toContain(COPY.form.newTitle);
  });

  /** The press that was missed: already on `/projects`, nothing being edited. */
  it("opens when the address turns to new under a page that is already up", () => {
    expect(sheetOn(undefined, null)).toBeUndefined();
    expect(sheetOn(true, null)).toBeNull();
  });

  /**
   * And the address is what shuts it again — which is why Cancel gives it
   * back. Nothing is latched in either direction.
   */
  it("shuts when the address goes back to the list", () => {
    expect(sheetOn(true, null)).toBeNull();
    expect(sheetOn(undefined, null)).toBeUndefined();
  });

  /** Editing one that exists is the page's own state and outranks the route. */
  it("shows the project being edited over the new one", () => {
    const acme = project();
    expect(sheetOn(true, acme)).toBe(acme);
    expect(sheetOn(undefined, acme)).toBe(acme);
  });

  it("opens over the blank state too", () => {
    const blank = draw([], { makeOne: true });
    expect(blank).toContain('data-testid="projects-empty"');
    expect(blank).toContain('data-testid="project-form"');
  });
});

describe("the form", () => {
  it("is New project with a Create button, and Edit project with Save", () => {
    const made = form(null, []);
    expect(made).toContain('data-testid="project-form"');
    expect(made).toContain(COPY.form.newTitle);
    expect(made).toContain(COPY.form.create);
    expect(made).toContain('data-testid="project-form-name"');
    expect(made).toContain('data-testid="project-form-description"');
    expect(made).toContain('data-testid="project-form-cancel"');
    expect(made).toContain('data-testid="project-form-close"');
    expect(made).toContain(COPY.form.namePlaceholder);
    expect(made).toContain(COPY.form.descriptionHint);

    const editing = form(project(), []);
    expect(editing).toContain(COPY.form.editTitle);
    expect(editing).toContain(COPY.form.save);
  });

  it("cannot be sent with no name", () => {
    expect(form(null, [])).toContain(
      '<button disabled="" class="btn primary disabled:opacity-50" data-testid="project-form-submit">',
    );
  });

  /**
   * The live duplicate state, scoped to the permission root. The sentence
   * names whose root it is, because "taken" would describe a rule nobody can
   * see the edge of.
   */
  it("says the name is taken, and says whose it is", () => {
    const mine = form(project({ id: "p_new", name: "Acme" }), [project()]);
    expect(mine).toContain('data-testid="project-form-duplicate"');
    expect(mine).toContain("You already have a project called Acme.");
  });

  /**
   * **The other root, and the other sentence.** A project filed in a
   * directory is the directory's, so the refusal names it rather than saying
   * "you" — which would be false to everybody but one person, and is what
   * the server says too.
   *
   * This branch existed in `COPY` and had no call site: the form drew the
   * personal sentence over a project in `Backend`, so the client and the
   * server said different things about the same collision.
   */
  it("names the directory when the project is in one", () => {
    const there = project({ id: "p_new", name: "Acme", path: "d/backend/acme" });
    const taken = project({ id: "p_old", name: "Acme", path: "d/backend/acme_other" });
    const html = form(there, [taken]);
    expect(html).toContain('data-testid="project-form-duplicate"');
    expect(html).toContain("Backend already has a project called Acme.");
    expect(html).not.toContain("You already have a project called Acme.");
  });

  /**
   * The slug is worse than the name and better than nothing. The directory
   * list may not have arrived; the path always has.
   */
  it("falls back to the slug when the directory is not known", () => {
    const there = project({ id: "p_new", name: "Acme", path: "d/backend/acme" });
    const taken = project({ id: "p_old", name: "Acme", path: "d/backend/acme_other" });
    expect(form(there, [taken], [])).toContain("backend already has a project called Acme.");
  });

  /** Editing a project does not collide with itself. */
  it("does not refuse a project its own name", () => {
    expect(form(project(), [project()])).not.toContain('data-testid="project-form-duplicate"');
  });
});

describe("which names a name has to be unique among", () => {
  const acme = project();
  const anas = project({ id: "p_ana", path: "u/ana/acme" });

  it("is the permission root, not the organisation", () => {
    expect(duplicateIn([acme], "u/kevin", "Acme")).toBe(true);
    expect(duplicateIn([acme], "u/kevin", "  acme ")).toBe(true);
    expect(duplicateIn([acme], "u/ana", "Acme")).toBe(false);
    expect(duplicateIn([acme, anas], "u/ana", "Acme")).toBe(true);
  });

  it("is only the first two labels, however deep a path goes", () => {
    expect(permissionRoot("d/backend/eu/west/acme")).toBe("d/backend");
  });

  it("does not count the project being edited", () => {
    expect(duplicateIn([acme], "u/kevin", "Acme", "p_acme")).toBe(false);
  });

  it("says nothing about an empty field", () => {
    expect(duplicateIn([acme], "u/kevin", "   ")).toBe(false);
  });

});

/**
 * Every string, against the prototype's §07 table, character for character.
 *
 * These look like a tautology and are not: the table is the contract, and this
 * is where a reworded label is caught by the build rather than by somebody
 * reading two screens side by side.
 */
describe("the words, as the prototype wrote them", () => {
  it("matches the string table", () => {
    expect(COPY.page.title).toBe("Projects");
    expect(COPY.page.note).toBe("Group workspaces that belong together.");
    expect(COPY.page.new).toBe("New project");
    expect(COPY.page.holds(7)).toBe("7 workspaces");
    expect(COPY.page.holds(1)).toBe("1 workspace");
    expect(COPY.page.holds(0)).toBe("empty");
    expect(COPY.page.emptyTitle).toBe("No projects yet");
    expect(COPY.page.emptyNote).toBe("Make one, then put workspaces in it.");

    expect(COPY.form.newTitle).toBe("New project");
    expect(COPY.form.editTitle).toBe("Edit project");
    expect(COPY.form.name).toBe("Name");
    expect(COPY.form.namePlaceholder).toBe("Q4 launch");
    expect(COPY.form.description).toBe("Description");
    expect(COPY.form.descriptionHint).toBe("Optional");
    expect(COPY.form.create).toBe("Create project");
    expect(COPY.form.save).toBe("Save");
    expect(COPY.form.cancel).toBe("Cancel");
    expect(COPY.form.duplicate("Acme")).toBe("You already have a project called Acme.");

    expect(COPY.menu.edit).toBe("Edit project…");
    expect(COPY.menu.delete).toBe("Delete project");

    expect(COPY.remove.title("Q4 launch")).toBe("Delete Q4 launch?");
    expect(COPY.remove.body(3)).toBe(
      "Its 3 workspaces are not deleted and nothing in them stops. They go back to the list, no longer in a project.",
    );
    expect(COPY.remove.body(1)).toBe(
      "The workspace in it is not deleted and nothing in it stops. It goes back to the list, no longer in a project.",
    );
    expect(COPY.remove.body(0)).toBe("It holds no workspaces. The name is free to use again.");
    expect(COPY.remove.action).toBe("Delete it");
  });
});
