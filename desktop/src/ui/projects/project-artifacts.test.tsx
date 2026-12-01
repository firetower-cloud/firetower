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
import { ProjectPage } from "~/ui/projects/ProjectPage";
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
