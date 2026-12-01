/**
 * The project's other artifacts, in a workspace's right rail.
 *
 * The **Artifacts & links** panel already lists what this workspace's own
 * family published. A workspace that belongs to a project gains a second
 * sub-heading under it for the rest of what the project published — the same
 * rows, one step out.
 *
 * The four ways this goes quietly wrong are each a case here:
 *
 * - **The same artifact under two headings.** The band above is this
 *   workspace's; the band below has to be only the others.
 * - **A heading over nothing.** No project, or a project with nothing else in
 *   it, draws no sub-heading — the rule the whole feature follows.
 * - **A second read.** `GET /projects/{id}/artifacts` is what filters each
 *   artifact on its own path, because an artifact does not share its
 *   project's audience. The hook is the only route, and a workspace with no
 *   `projectId` must not ask at all.
 * - **A recovered `projectId`.** It is visibility-gated on the wire and
 *   absent when the asker cannot see the project, so an absent one is the
 *   answer rather than a case to work around.
 */
import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { OverviewTab } from "~/ui/OverviewTab";
import { COPY } from "~/ui/projects/copy";
import { getProjectArtifactsQueryKey } from "~/api/generated/artifacts/artifacts";
import { getListHostsQueryKey } from "~/api/generated/hosts/hosts";
import type { Artifact, Session } from "~/api/generated/model";

/* The two things the Overview needs that are not data: `useSocket` throws
   outside its provider, and `useConversation` is the one store in the app
   with no server snapshot. Same pair `agent-marks.test.tsx` stands up. */
vi.mock("~/api/socket", async (orig) => ({
  ...(await orig<typeof import("~/api/socket")>()),
  useSocket: () => ({ follow: () => () => {}, live: true }),
}));
vi.mock("~/api/conversation", async (orig) => {
  const real = await orig<typeof import("~/api/conversation")>();
  return {
    ...real,
    useConversation: () => ({
      conversation: real.nothing,
      echo: () => {},
      settle: () => {},
      remember: () => {},
      stopping: false,
      older: { more: false, loading: false, load: () => {} },
    }),
  };
});

const PROJECT = "p_acme";

/** The panel's own heading, as the markup spells it. */
const PANEL = "Artifacts &amp; links";

const session = (projectId: string | null): Session =>
  ({
    id: "s_1",
    name: "ledger rounding",
    status: "Working",
    agent: "ClaudeCode",
    createdAt: "2026-11-07T09:00:00Z",
    projectId,
  }) as Session;

const artifact = (id: string, title: string): Artifact =>
  ({
    id,
    path: `u/kevin/${id}`,
    title,
    slug: id,
    version: 1,
    versionId: `arv_${id}`,
    bytes: 2048,
    hasPoster: true,
    mayShare: true,
    mine: true,
    fromSessionId: "s_1",
    fromWorkspaceName: "ledger rounding",
    updatedAt: "2026-11-07T09:00:00Z",
    url: `http://localhost/a/${id}`,
    posterUrl: `/api/v1/artifacts/${id}/poster`,
  }) as Artifact;

/**
 * The panel, for a workspace in `projectId`, with `mine` of its own and
 * `project` behind the endpoint.
 *
 * The project's list is seeded on the real query key, so a read of anything
 * else — or of nothing, for a workspace in no project — shows up as an empty
 * band rather than passing quietly.
 */
function draw(projectId: string | null, mine: Artifact[], project: Artifact[]) {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  cache.setQueryData(getListHostsQueryKey(), []);
  cache.setQueryData(getProjectArtifactsQueryKey(PROJECT), project);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <OverviewTab
        session={session(projectId)}
        lead={null}
        team={[]}
        artifacts={mine}
        onOpenArtifact={() => {}}
      />
    </QueryClientProvider>,
  );
}

describe("a workspace in a project sees what the rest of it made", () => {
  it("draws the sub-heading under this workspace's own artifacts", () => {
    const html = draw(PROJECT, [artifact("art_1", "Pricing, three tiers")], [
      artifact("art_1", "Pricing, three tiers"),
      artifact("art_2", "Onboarding"),
    ]);

    expect(html).toContain(PANEL);
    expect(html).toContain(COPY.overview.artifacts);
    /* Under, not above: the workspace's own band comes first. */
    expect(html.indexOf(">Artifacts<")).toBeLessThan(html.indexOf(COPY.overview.artifacts));
  });

  it("lists its own once, above, and not again below", () => {
    const html = draw(PROJECT, [artifact("art_1", "Pricing, three tiers")], [
      artifact("art_1", "Pricing, three tiers"),
      artifact("art_2", "Onboarding"),
    ]);

    expect(html.match(/Pricing, three tiers/g)).toHaveLength(1);
    expect(html).toContain("Onboarding");
  });

  it("gives the project's rows the same shape as the ones above them", () => {
    const html = draw(PROJECT, [], [artifact("art_2", "Onboarding")]);

    /* Same `FileText`, same truncation, same `open` — one `ArtifactLine`
       rather than a row transcribed a second time. */
    expect(html).toContain("lucide-file-text");
    expect(html).toContain("truncate text-meta text-text");
    expect(html).toContain(">open<");
  });

  it("draws no sub-heading when the workspace is in no project", () => {
    const html = draw(null, [artifact("art_1", "Pricing, three tiers")], [
      artifact("art_2", "Onboarding"),
    ]);

    expect(html).not.toContain(COPY.overview.artifacts);
    expect(html).not.toContain("Onboarding");
  });

  it("draws no sub-heading when the project has nothing the workspace has not", () => {
    const html = draw(PROJECT, [artifact("art_1", "Pricing, three tiers")], [
      artifact("art_1", "Pricing, three tiers"),
    ]);

    expect(html).toContain(PANEL);
    expect(html).not.toContain(COPY.overview.artifacts);
  });

  it("draws nothing at all when the project has published nothing", () => {
    const html = draw(PROJECT, [], []);

    expect(html).not.toContain(PANEL);
    expect(html).not.toContain(COPY.overview.artifacts);
    /* And the panel's absence is not two absences: the "nothing else yet"
       line is still the one thing said, rather than said beside an empty
       panel. */
    expect(html).toContain("Nothing else yet.");
  });

  /**
   * A workspace that published nothing itself still shows the project's.
   *
   * The panel is conditional on having something to show, and this is
   * something to show — the whole point of the band is reaching work done
   * elsewhere in the project.
   */
  it("opens the panel for the project's artifacts alone", () => {
    const html = draw(PROJECT, [], [artifact("art_2", "Onboarding")]);

    expect(html).toContain(PANEL);
    expect(html).toContain(COPY.overview.artifacts);
    expect(html).toContain("Onboarding");
    /* One heading, not two: there are no artifacts of this workspace's own
       to put a band over. */
    expect(html).not.toContain(">Artifacts<");
    expect(html).not.toContain("Nothing else yet.");
  });
});
