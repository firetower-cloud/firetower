/**
 * *Does it need your code?* — two states, and which one draws is whether
 * anything is connected.
 *
 * Both states are asserted in the same tests wherever they share a slot,
 * because *the repository list is absent* is also true of a step that
 * rendered nothing.
 *
 * **The second state is itself four.** Somebody connected GitHub on
 * production and got an empty outlined box with a greyed-out *Use this
 * one* under it. Asking a host is a request: it is out, it answered with
 * rows, it answered with none, or it refused — and all four drew the same
 * box. Everything under *asking a host* below is that, and each of those
 * tests holds every state it is about, because any one of them alone
 * passes against a step stuck in it.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Code } from "~/ui/onboarding/steps/Code";
import type { ProviderStatus, RemoteRepo } from "~/api/generated/model";
import * as copy from "~/ui/onboarding/onboarding-copy";

const host = (kind: string, label: string, connected = false): ProviderStatus =>
  ({ id: `p_${kind}`, kind, label, connected, auth: "device", authModes: [] }) as unknown as ProviderStatus;

const ALL = [host("github", "GitHub"), host("gitlab", "GitLab"), host("gitea", "Gitea")];
const CONNECTED = [host("github", "GitHub", true), host("gitlab", "GitLab"), host("gitea", "Gitea")];

/**
 * **A host's repositories, and they differ from each other.**
 *
 * `RemoteRepo` and not `Repo`: this step draws what the connected account
 * can see, not what this Firetower has already imported — the second is
 * the list it used to draw and is empty for every new cloud customer.
 *
 * Three with different trunks, different push dates and `private` both
 * ways, because a fixture carrying one value everywhere can only show that
 * a loop runs.
 */
const repo = (slug: string, on: Partial<RemoteRepo> = {}): RemoteRepo => ({
  slug,
  remote: `https://github.com/${slug}.git`,
  defaultBranch: "main",
  private: false,
  pushedAt: "2026-12-01T00:00:00Z",
  ...on,
});
const REPOS = [
  repo("firetower-cloud/firetower", { pushedAt: "2026-12-26T09:00:00Z", private: true }),
  repo("firetower-cloud/website", { defaultBranch: "trunk", pushedAt: "2026-12-11T09:00:00Z" }),
  repo("firetower-cloud/docs", { pushedAt: "2026-09-02T09:00:00Z" }),
];

const draw = (on: Partial<Parameters<typeof Code>[0]> = {}) =>
  renderToStaticMarkup(
    <Code
      hosts={ALL}
      repos={[]}
      loading={false}
      trouble={null}
      chosen=""
      busy={false}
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

describe("asking a host", () => {
  /**
   * **The reported defect, as the three screens it should have been.**
   *
   * Each assertion names the other two states as absent, because *the box
   * is empty* is what all three looked like and an assertion about one
   * alone cannot tell them apart.
   */
  it("says it is asking, says there are none, or says what the host said", () => {
    const out = draw({ hosts: CONNECTED, repos: [], loading: true });
    expect(out).toContain('data-testid="ob-repos-waiting"');
    expect(out).toContain(copy.asking("GitHub"));
    expect(out).not.toContain('data-testid="ob-no-repos"');
    expect(out).not.toContain('data-testid="ob-repos-trouble"');

    const none = draw({ hosts: CONNECTED, repos: [], loading: false });
    expect(none).toContain('data-testid="ob-no-repos"');
    expect(none).toContain(copy.noRepositories("GitHub"));
    expect(none).not.toContain('data-testid="ob-repos-waiting"');
    expect(none).not.toContain('data-testid="ob-repos-trouble"');

    const no = draw({ hosts: CONNECTED, repos: [], trouble: "The token has expired." });
    expect(no).toContain('data-testid="ob-repos-trouble"');
    expect(no).toContain("The token has expired.");
    expect(no).not.toContain('data-testid="ob-no-repos"');
    expect(no).not.toContain('data-testid="ob-repos-waiting"');
  });

  /**
   * **A refusal is never reported as an absence.**
   *
   * *The host said no* and *the account has none* are different facts and
   * only one of them is about the person's account. Saying the second when
   * the first is true is the empty state that costs the most trust.
   */
  it("never says there are none when the host refused", () => {
    const html = draw({ hosts: CONNECTED, repos: [], trouble: "GitHub refused." });
    expect(html).not.toContain(copy.noRepositories("GitHub"));
  });

  /** The sentence names the host that was asked, not a hardcoded GitHub. */
  it("names whichever host is connected", () => {
    const gitlab = [host("github", "GitHub"), host("gitlab", "GitLab (internal)", true)];
    const html = draw({ hosts: gitlab, repos: [] });
    expect(html).toContain(copy.noRepositories("GitLab (internal)"));
    expect(html).not.toContain(copy.noRepositories("GitHub"));
  });

  /**
   * **The dead button, which is half of what was reported.**
   *
   * With nothing to use there is no *Use this one* at all — `agent`'s rule
   * for **Connect**, which the prototype draws only when it can act. With
   * a list there is, because the rows above it are what to press first.
   */
  it("draws no Use this one when there is nothing it could use", () => {
    for (const on of [{ loading: true }, { loading: false }, { trouble: "No." }]) {
      expect(draw({ hosts: CONNECTED, repos: [], ...on })).not.toContain(
        'data-testid="ob-continue"',
      );
    }
    expect(draw({ hosts: CONNECTED, repos: REPOS })).toContain('data-testid="ob-continue"');
  });

  /**
   * **And no empty outlined box.** `.ob-repos` is the box somebody
   * reported; with no rows in it, it is not drawn.
   */
  it("draws no empty list box", () => {
    expect(draw({ hosts: CONNECTED, repos: [] })).not.toContain("ob-repos");
    expect(draw({ hosts: CONNECTED, repos: REPOS })).toContain("ob-repos");
  });

  /**
   * While the chosen repository is being connected, the button says so and
   * cannot be pressed twice. Both halves.
   */
  it("holds Use this one while the repository is being connected", () => {
    const on = { hosts: CONNECTED, repos: REPOS, chosen: "firetower-cloud/docs" };
    expect(draw({ ...on, busy: true })).toMatch(
      /<button disabled[^>]*data-testid="ob-continue"/,
    );
    expect(draw({ ...on, busy: true })).not.toContain(copy.USE_THIS_ONE);
    expect(draw(on)).toContain(copy.USE_THIS_ONE);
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

  /**
   * **And in every one of the four**, which is what stops any of them
   * being a dead end. With no repositories and no *Use this one*, this is
   * the only way forward on the step.
   */
  it("is the way on from every state of the list", () => {
    for (const on of [
      { repos: [], loading: true },
      { repos: [], loading: false },
      { repos: [], trouble: "GitHub refused." },
      { repos: REPOS },
    ]) {
      expect(draw({ hosts: CONNECTED, ...on })).toContain('data-testid="ob-no-code"');
    }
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
