/**
 * *Does it need your code?* — two states, and which one draws is whether
 * anything is connected.
 *
 * Both states are asserted in the same tests wherever they share a slot,
 * because *the repository list is absent* is also true of a step that
 * rendered nothing.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Code } from "~/ui/onboarding/steps/Code";
import type { ProviderStatus, Repo } from "~/api/generated/model";
import * as copy from "~/ui/onboarding/onboarding-copy";

const host = (kind: string, label: string, connected = false): ProviderStatus =>
  ({ id: `p_${kind}`, kind, label, connected, auth: "device", authModes: [] }) as unknown as ProviderStatus;

const ALL = [host("github", "GitHub"), host("gitlab", "GitLab"), host("gitea", "Gitea")];
const CONNECTED = [host("github", "GitHub", true), host("gitlab", "GitLab"), host("gitea", "Gitea")];

const repo = (slug: string): Repo => ({ id: `r_${slug}`, slug, remote: "", path: "" }) as unknown as Repo;
const REPOS = [
  repo("firetower-cloud/firetower"),
  repo("firetower-cloud/website"),
  repo("firetower-cloud/docs"),
];

const draw = (on: Partial<Parameters<typeof Code>[0]> = {}) =>
  renderToStaticMarkup(
    <Code
      hosts={ALL}
      repos={[]}
      chosen=""
      onConnect={() => {}}
      onChoose={() => {}}
      onUse={() => {}}
      onNoCode={() => {}}
      connecting={null}
      {...on}
    />,
  ).replace(/&#x27;/g, "'");

describe("the step", () => {
  it("asks the prototype's question, in the prototype's words", () => {
    const html = draw();
    expect(html).toContain(copy.CODE_HEADING);
    expect(html).toContain(copy.CODE_SUB);
  });

  /**
   * **Three hosts, which is the prototype and not the brief.**
   *
   * The brief describes this step as *connect GitHub / no, just start*. The
   * prototype offers all three and the product supports all three, so all
   * three are drawn.
   */
  it("offers every git host this deployment has", () => {
    const html = draw();
    expect(html).toContain(copy.CONNECT_GITHUB);
    expect(html).toContain(copy.GITLAB);
    expect(html).toContain(copy.GITEA);
    expect(html).toContain('data-testid="ob-connect-github"');
    expect(html).toContain('data-testid="ob-connect-gitlab"');
    expect(html).toContain('data-testid="ob-connect-gitea"');
  });

  /**
   * And never one it does not have. A deployment with only GitHub draws one
   * button rather than three, two of which would refuse.
   */
  it("never offers a host that is not there", () => {
    const html = draw({ hosts: [host("github", "GitHub")] });
    expect(html).toContain('data-testid="ob-connect-github"');
    expect(html).not.toContain('data-testid="ob-connect-gitlab"');
    expect(html).not.toContain('data-testid="ob-connect-gitea"');
    /* The control, so the two absences are about the deployment. */
    expect(draw()).toContain('data-testid="ob-connect-gitlab"');
  });

  /**
   * GitHub leads; the other two are quieter.
   *
   * Asserted as the attribute on each button rather than as *a `.go` exists
   * somewhere*: there is a `.go` on almost every step, so the loose version
   * passes on a screen where all three hosts look alike.
   */
  it("makes GitHub the primary and the other two secondary", () => {
    const html = draw();
    expect(html).toContain('data-testid="ob-connect-github" class="go"');
    expect(html).toContain('data-testid="ob-connect-gitlab" class="ob-alt-host"');
    expect(html).toContain('data-testid="ob-connect-gitea" class="ob-alt-host"');
  });
});

describe("the two states", () => {
  /**
   * **Which one draws is whether anything is connected**, and both are in
   * this test because either alone passes against a step stuck in it.
   */
  it("offers hosts until one is connected, then repositories", () => {
    const before = draw();
    expect(before).toContain('data-testid="ob-no-host"');
    expect(before).not.toContain('data-testid="ob-hosted"');

    const after = draw({ hosts: CONNECTED, repos: REPOS });
    expect(after).toContain('data-testid="ob-hosted"');
    expect(after).not.toContain('data-testid="ob-no-host"');
    expect(after).not.toContain(copy.CONNECT_GITHUB);
  });

  it("lists every repository the host has, and names the group", () => {
    const html = draw({ hosts: CONNECTED, repos: REPOS });
    for (const r of REPOS) expect(html).toContain(r.slug);
    expect(html).toContain(`aria-label="${copy.REPOSITORY_GROUP}"`);
    expect((html.match(/data-testid="ob-repo-/g) ?? []).length).toBe(3);
  });

  /** Nothing can be used until one is picked, and both halves are here. */
  it("holds Use this one until a repository is chosen", () => {
    const none = draw({ hosts: CONNECTED, repos: REPOS });
    expect(none).toMatch(/<button disabled[^>]*data-testid="ob-continue"/);
    const one = draw({ hosts: CONNECTED, repos: REPOS, chosen: "firetower-cloud/docs" });
    expect(one).not.toMatch(/<button disabled[^>]*data-testid="ob-continue"/);
    expect(one).toContain(copy.USE_THIS_ONE);
    expect(one).toMatch(/data-testid="ob-repo-firetower-cloud\/docs" data-on="true"/);
  });
});

describe("no code for this one", () => {
  /**
   * **It is available in both states**, because connecting a host does not
   * commit the job to using it — somebody can connect GitHub, see the list
   * and decide this job is not about any of them.
   */
  it("is offered whether or not a host is connected", () => {
    expect(draw()).toContain('data-testid="ob-no-code"');
    expect(draw({ hosts: CONNECTED, repos: REPOS })).toContain('data-testid="ob-no-code"');
    expect(draw()).toContain(copy.NO_CODE_FOR_THIS_ONE);
  });
});

describe("connecting", () => {
  /**
   * **Whatever `useConnect` wants drawn is drawn.**
   *
   * The hook returns a node — a device-code modal, or an inline token field
   * — and this step renders it rather than reimplementing either. A step
   * that dropped it would leave a *Connect GitHub* button that opens a
   * browser and then shows nothing.
   */
  it("draws the node the connect hook returns", () => {
    const html = draw({ connecting: <p data-testid="the-hook-node">code</p> });
    expect(html).toContain('data-testid="the-hook-node"');
    /* The control: with nothing to draw, nothing is drawn. */
    expect(draw()).not.toContain('data-testid="the-hook-node"');
  });
});
