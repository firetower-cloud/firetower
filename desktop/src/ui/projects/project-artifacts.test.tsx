/**
 * What a project page says about the pages its workspaces published.
 *
 * The section is organisational and nothing more: the tile is Home's own
 * `Poster`, the heading is §07's word, and the artifact is still filed exactly
 * where it was. What is asserted here is the contract — the id, the word, and
 * the two states the section has.
 *
 * **One of those states is "absent".** There is no empty state and no string
 * to go with it. Home's was removed because a section with nothing in it is
 * not a thing to narrate, and the same argument is why a project with nothing
 * published draws no heading at all rather than a heading over a blank.
 *
 * The access rule this section leans on is the server's and is tested there —
 * `projects.rs`'s `somebody_in_a_project_is_not_shown_artifacts_they_cannot_open`.
 * The page draws what it was handed; what it is handed is already filtered.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { ProjectArtifacts, ProjectPage } from "~/ui/projects/ProjectPage";
import { TILES } from "~/ui/Home";
import { COPY } from "~/ui/projects/copy";
import { ConfirmProvider } from "~/ui/Confirm";
import { getProjectArtifactsQueryKey } from "~/api/generated/artifacts/artifacts";
import { getListProjectsQueryKey, getOneProjectQueryKey } from "~/api/generated/projects/projects";
import { getListSessionsQueryKey } from "~/api/generated/sessions/sessions";
import { getListDirectoriesQueryKey } from "~/api/generated/access/access";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import type { Artifact, Me, Project } from "~/api/generated/model";

const ID = "p_acme";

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

const ACME: Project = {
  id: ID,
  path: "u/kevin/acme",
  name: "Acme",
  workspaces: 1,
  mayWrite: true,
  createdAt: new Date().toISOString(),
  updatedAt: new Date().toISOString(),
};

const artifact = (over: Partial<Artifact> = {}): Artifact => ({
  id: "art_1",
  path: "u/kevin/pricing" as Artifact["path"],
  title: "Pricing, three tiers",
  slug: "pricing",
  version: 1,
  versionId: "arv_1",
  bytes: 2048,
  hasPoster: true,
  mayShare: true,
  mine: true,
  fromSessionId: "s_1",
  fromWorkspaceName: "ledger rounding",
  updatedAt: new Date().toISOString(),
  url: "http://localhost/a/pricing",
  posterUrl: "/api/v1/artifacts/art_1/poster?v=arv_1",
  ...over,
});

/** `n` of them, so the cap is read off a list rather than a literal. */
const many = (n: number): Artifact[] =>
  Array.from({ length: n }, (_, i) =>
    artifact({ id: `art_${i + 1}`, title: `Page ${i + 1}`, slug: `page-${i + 1}` }),
  );

/** The section on its own, at the state the page would hold it in. */
const section = (artifacts: Artifact[], open: boolean) =>
  renderToStaticMarkup(<ProjectArtifacts list={artifacts} open={open} onAll={() => {}} />);

function draw(artifacts: Artifact[]) {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  cache.setQueryData(getMeQueryKey(), ME);
  cache.setQueryData(getListDirectoriesQueryKey(), []);
  cache.setQueryData(getListProjectsQueryKey(), [ACME]);
  cache.setQueryData(getOneProjectQueryKey(ID), ACME);
  cache.setQueryData(getListSessionsQueryKey(), []);
  cache.setQueryData(getProjectArtifactsQueryKey(ID), artifacts);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <ConfirmProvider>
        <ProjectPage id={ID} />
      </ConfirmProvider>
    </QueryClientProvider>,
  );
}

describe("the artifacts a project's workspaces made", () => {
  it("lists them under §07's word, in Home's own tile", () => {
    const html = draw([artifact(), artifact({ id: "art_2", title: "Onboarding", slug: "onboarding" })]);

    expect(html).toContain('data-testid="project-artifacts"');
    expect(html).toContain(COPY.one.artifacts);
    expect(html).toContain("Pricing, three tiers");
    expect(html).toContain("Onboarding");
    /* `Poster`'s own marks, which is how a second tile that drifted would
       show up here rather than only on somebody's screen. */
    expect(html).toContain('class="three"');
    expect(html).toContain('class="art"');
  });

  it("draws no section at all when the project has published nothing", () => {
    const html = draw([]);

    expect(html).toContain('data-testid="project-page"');
    expect(html).not.toContain('data-testid="project-artifacts"');
    /* Not a heading over a blank, and not a sentence explaining the blank.
       The whole section is absent. */
    expect(html).not.toContain(`<h2>${COPY.one.artifacts}</h2>`);
  });

  it("leaves the workspaces section to say its own word", () => {
    const html = draw([artifact()]);

    // Two sections, two headings, and the artifacts one does not borrow
    // Home's — there these are everything the project made, not the recent
    // three of everything.
    expect(html).not.toContain("Recent artifacts");
    expect(COPY.one.artifacts).not.toEqual(COPY.one.workspaces);
  });
});

/**
 * Home's cap, and the way past it.
 *
 * The section used to draw every artifact a project had, which made a project
 * with forty of them into a very long page. It shows `TILES` — one row of the
 * `.three` grid — and offers the rest in place, because there is no
 * project-filtered Artifacts page to send anybody to and none is being
 * invented for this.
 *
 * The control is `ViewAll`, the same component `Recent` draws one section up,
 * so the words are one definition rather than two that agree today. What is
 * asserted here is the three states the section has: capped, expanded, and no
 * control at all when nothing is behind it.
 */
describe("three of them, and the rest in place", () => {
  it("shows only the first three of a longer list", () => {
    const html = section(many(5), false);

    expect(html).toContain("Page 1");
    expect(html).toContain("Page 3");
    expect(html).not.toContain("Page 4");
    expect(html).not.toContain("Page 5");
    /* One row of `.three`, which is what the grid is for. */
    expect(html.match(/class="art"/g)).toHaveLength(TILES);
  });

  it("offers View all when there is more behind the cap", () => {
    const html = section(many(5), false);

    expect(html).toContain("View all");
    expect(html).not.toContain("View less");
    /* On the row rather than off it: `.sect .all[hidden]` is what takes it
       off, so the attribute is the whole of the difference. */
    expect(html).toContain('<button class="all">');
  });

  it("expanded, it draws every one and reads View less", () => {
    const html = section(many(5), true);

    expect(html).toContain("Page 4");
    expect(html).toContain("Page 5");
    expect(html.match(/class="art"/g)).toHaveLength(5);
    expect(html).toContain("View less");
    expect(html).not.toContain("View all");
  });

  it("hides the control at the cap and under it, where nothing is behind it", () => {
    for (const n of [1, 2, TILES]) {
      const html = section(many(n), false);
      expect(html.match(/class="art"/g)).toHaveLength(n);
      /* `hidden`, which is the attribute `Recent` uses when its chips fit —
         there is nothing behind the cap, so there is nothing to offer. */
      expect(html).toContain('<button hidden="" class="all">');
      expect(html).not.toContain('<button class="all">');
    }
  });

  it("the page draws the capped section, not every artifact", () => {
    const html = draw(many(5));

    expect(html).toContain('data-testid="project-artifacts"');
    expect(html).toContain("Page 3");
    expect(html).not.toContain("Page 4");
    expect(html).toContain("View all");
  });
});
