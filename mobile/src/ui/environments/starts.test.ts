/**
 * The three answers, held to the server's own three.
 *
 * `Environments::starting_point` is the thing this agrees with or does not,
 * and the whole reason it is worth a test is the third answer: a project
 * pointing at an environment the asker cannot read has to be told apart from
 * a project pointing at none. Folding the two together is a one-character
 * change — `?? null` instead of a branch — and it draws *None* over a project
 * whose next session `api::sessions` is going to refuse.
 *
 * **The negative assertions have bait.** `AGENTS.md`: *"a negative assertion
 * needs bait. 'They reach nothing' passes against a fixture holding nothing
 * for them to reach."* So the unreadable cases are run against a list that
 * does hold environments — the wrong ones — rather than against an empty one,
 * which every branch would answer `unreadable` for.
 */
import { describe, expect, it } from "vitest";
import type { Environment, Project } from "~/api/generated/model";
import { landsIn, permissionRoot, slugsOf, startsWith } from "~/ui/environments/starts";

const environment = (over: Partial<Environment> = {}): Environment => ({
  createdAt: "2026-01-01T00:00:00Z",
  updatedAt: "2026-01-01T00:00:00Z",
  id: "env_01",
  name: "Acme production",
  path: "d/backend/acme_production",
  mayAdminister: false,
  projects: 2,
  repos: ["r_web", "r_ledger"],
  variables: ["NODE_ENV", "DATABASE_URL"],
  envFile: ".env",
  setup: "pnpm install --frozen-lockfile",
  ...over,
});

const project = (over: Partial<Project> = {}): Project =>
  ({
    createdAt: "2026-01-01T00:00:00Z",
    updatedAt: "2026-01-01T00:00:00Z",
    id: "p_01",
    name: "Ledger rounding",
    path: "d/backend/ledger_rounding",
    mayWrite: true,
    workspaces: 4,
    environmentId: "env_01",
    ...over,
  }) as Project;

/** The wrong ones, so nothing below passes for want of anything to find. */
const BAIT = [
  environment({ id: "env_other", name: "Acme sandbox", path: "d/backend/acme_sandbox" }),
  environment({ id: "env_mine", name: "Mine", path: "u/kevin/mine" }),
];

describe("what a project starts its sessions with", () => {
  it("is nothing when it points at none", () => {
    expect(startsWith(project({ environmentId: null }), [environment(), ...BAIT])).toEqual({
      reads: "nothing",
    });
  });

  /* `environmentId` is optional on the wire as well as nullable, and an absent
     field and a null one are the same state. */
  it("is nothing when the field is absent rather than null", () => {
    const { environmentId: _gone, ...without } = project();
    expect(startsWith(without as Project, [environment(), ...BAIT])).toEqual({ reads: "nothing" });
  });

  /* The server's `Nothing` covers "no such project as far as this person is
     concerned", which is what a missing row is on this side. */
  it("is nothing when there is no project", () => {
    expect(startsWith(null, [environment(), ...BAIT])).toEqual({ reads: "nothing" });
  });

  it("is the environment when it is one this person can read", () => {
    const one = environment();
    const got = startsWith(project(), [...BAIT, one]);
    expect(got).toEqual({ reads: "with", environment: one });
  });

  /**
   * The pointer is set and the row is not in what came back.
   *
   * `listEnvironments` returns what the asker may see and nothing else, so
   * this is the `Viewer` half of `starting_point`'s second query answered from
   * the list the screen already has. The one route to it is
   * `Access::set_exception` naming a single project row.
   */
  it("is unreadable when the pointer names nothing it was given", () => {
    expect(startsWith(project(), BAIT)).toEqual({ reads: "unreadable" });
  });

  /**
   * D3, re-asserted rather than trusted.
   *
   * `starting_point` asks `subpath(e.path, 0, 2) = subpath(p.path, 0, 2)` a
   * second time even though `select` checked it and `Access::transfer` clears
   * the pointer from either end. The client asks again for the same reason,
   * and this is the case that tells the two apart: the row is *visible* and
   * still not startable.
   */
  it("is unreadable when the environment is visible but under another root", () => {
    const elsewhere = environment({ path: "d/platform/acme_production" });
    expect(startsWith(project(), [...BAIT, elsewhere])).toEqual({ reads: "unreadable" });
  });

  /* The inverse, so the rule above is not satisfied by refusing everything. */
  it("reads a project in somebody's own space against an environment there", () => {
    const mine = environment({ id: "env_mine2", path: "u/kevin/mine" });
    const yours = project({ path: "u/kevin/ledger", environmentId: "env_mine2" });
    expect(startsWith(yours, [...BAIT, mine])).toEqual({ reads: "with", environment: mine });
  });
});

describe("the permission root", () => {
  it("is the first two labels and nothing else", () => {
    expect(permissionRoot("d/backend/acme_production")).toBe("d/backend");
    expect(permissionRoot("u/kevin/mine")).toBe("u/kevin");
  });

  /* A root is two labels; a path that is already two is its own root. */
  it("is the whole path when the path is already a root", () => {
    expect(permissionRoot("d/backend")).toBe("d/backend");
  });
});

describe("where the file lands", () => {
  it("is one line per repository, the checkout then the path inside it", () => {
    expect(landsIn(["acme/web", "acme/ledger"], ".env")).toEqual([
      "acme/web/.env",
      "acme/ledger/.env",
    ]);
  });

  it("is nothing when the environment brings no repositories", () => {
    expect(landsIn([], ".env")).toEqual([]);
  });
});

describe("naming the repositories", () => {
  const repos = [
    { id: "r_web", slug: "acme/web" },
    { id: "r_ledger", slug: "acme/ledger" },
  ];

  it("is the slugs, in the environment's own checkout order", () => {
    expect(slugsOf(environment({ repos: ["r_ledger", "r_web"] }), repos)).toEqual([
      "acme/ledger",
      "acme/web",
    ]);
  });

  /**
   * A repository row this person cannot see.
   *
   * The server resolves an environment's repositories through `repos.remote`
   * to the asker's own row, so a reader at `Viewer` on the environment can
   * hold an id with no row of their own behind it. The id is what is left, and
   * it is better than an empty cell: it says a repository is there.
   */
  it("falls back to the id when there is no row to name it", () => {
    expect(slugsOf(environment({ repos: ["r_web", "r_gone"] }), repos)).toEqual([
      "acme/web",
      "r_gone",
    ]);
  });
});
