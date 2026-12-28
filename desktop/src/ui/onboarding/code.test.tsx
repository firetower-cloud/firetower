/**
 * *Import your repositories* — two states, and which one draws is whether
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
 *
 * **The search makes it five.** Rows that exist, and a query matching none
 * of them, is a sixth screen for the same box and a different fact from the
 * account having none.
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
  /* **A fourth, under a different owner.** Three slugs sharing a prefix
     cannot tell a search over the whole slug from one over the repository
     name, and cannot show a query that narrows rather than one that
     matches everything or nothing. */
  repo("acme/payments", { pushedAt: "2026-11-02T09:00:00Z", private: true }),
];

const draw = (on: Partial<Parameters<typeof Code>[0]> = {}) =>
  renderToStaticMarkup(
    <Code
      hosts={ALL}
      repos={[]}
      loading={false}
      trouble={null}
      chosen={[]}
      query=""
      onQuery={() => {}}
      busy={false}
      onConnect={() => {}}
      onToggle={() => {}}
      onImport={() => {}}
      onNotNow={() => {}}
      connecting={null}
      {...on}
    />,
  ).replace(/&#x27;/g, "'");

describe("the step", () => {
  it("states what it does, in the owner's words", () => {
    const html = draw();
    expect(html).toContain(copy.CODE_HEADING);
    expect(html).toContain(copy.CODE_SUB);
  });

  /**
   * **And it no longer asks about a job.**
   *
   * It was *Does it need your code? — Only if this job is about a project
   * you already have.* Both halves pointed at the step that asked for a
   * job, which is deleted, so *it* and *this job* referred to nothing.
   */
  it("points at no job, because there is none to point at", () => {
    const html = draw({ hosts: CONNECTED, repos: REPOS });
    expect(html).not.toMatch(/this job|does it need/i);
    const strings = Object.values(copy).filter((v) => typeof v === "string") as string[];
    expect(strings.join(" ")).not.toContain("Does it need your code");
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
    expect((html.match(/data-testid="ob-repo-/g) ?? []).length).toBe(REPOS.length);
  });
});

/**
 * **The step takes a selection, and it used to take one row.**
 *
 * *Use this one* is the right words for a single pick and the wrong ones for
 * a list somebody has ticked four things on. Importing a single repository
 * at signup is the unusual case.
 */
describe("choosing more than one", () => {
  const twoPicked = {
    hosts: CONNECTED,
    repos: REPOS,
    chosen: ["firetower-cloud/docs", "acme/payments"],
  };

  /**
   * **Every selected row is marked, and no other row is.**
   *
   * Both halves in one assertion, over the whole list: a step that marked
   * everything and a step that marked only the first both satisfy *the
   * chosen one is on*.
   */
  it("marks exactly the rows that were chosen", () => {
    const html = draw(twoPicked);
    expect(html).toMatch(/data-testid="ob-repo-firetower-cloud\/docs" data-on="true"/);
    expect(html).toMatch(/data-testid="ob-repo-acme\/payments" data-on="true"/);
    expect(html).toMatch(/data-testid="ob-repo-firetower-cloud\/website" data-on="false"/);
    expect(html).toMatch(/data-testid="ob-repo-firetower-cloud\/firetower" data-on="false"/);
    expect((html.match(/aria-pressed="true"/g) ?? []).length).toBe(2);
  });

  /**
   * **The button counts, and the count is the whole of how the step says it
   * took more than the row pressed last.**
   *
   * Three values, because one is a plural the counter could be hard-coded
   * to and one is the singular English changes.
   */
  it("counts what it is about to import", () => {
    expect(draw({ ...twoPicked, chosen: ["acme/payments"] })).toContain("Import 1 repository");
    expect(draw(twoPicked)).toContain("Import 2 repositories");
    expect(draw({ ...twoPicked, chosen: REPOS.map((r) => r.slug) })).toContain(
      "Import 4 repositories",
    );
    expect(copy.importRepositories(1)).toBe("Import 1 repository");
    expect(copy.importRepositories(3)).toBe("Import 3 repositories");
  });

  /**
   * **No button at all when nothing is selected**, rather than a dead one.
   *
   * `agent`'s rule for **Connect**: a control that cannot act is worse than
   * no control. It was a disabled *Use this one*, which is the half of the
   * reported defect that was about the button rather than the list.
   */
  it("draws no button until something is selected", () => {
    expect(draw({ hosts: CONNECTED, repos: REPOS })).not.toContain('data-testid="ob-continue"');
    expect(draw(twoPicked)).toContain('data-testid="ob-continue"');
  });

  /**
   * While the selection is being imported, the button cannot be pressed
   * twice. Both halves.
   */
  it("holds the button while the selection is being imported", () => {
    expect(draw({ ...twoPicked, busy: true })).toMatch(
      /<button[^>]*disabled[^>]*data-testid="ob-continue"/,
    );
    expect(draw({ ...twoPicked, busy: true })).not.toContain("Import 2 repositories");
    expect(draw(twoPicked)).toContain("Import 2 repositories");
  });
});

/**
 * **The search, which exists because fifteen repositories is ordinary and
 * two hundred is not unusual.**
 *
 * It is controlled from `Flow` rather than held in the step, so *filtered
 * to nothing* is a state this file can render rather than one only a
 * browser can reach.
 */
describe("searching the list", () => {
  const hosted = { hosts: CONNECTED, repos: REPOS };

  it("draws the field over the list, named for a screen reader", () => {
    const html = draw(hosted);
    expect(html).toContain('data-testid="ob-search"');
    expect(html).toContain(`placeholder="${copy.FIND_A_REPOSITORY}"`);
    expect(html).toContain(`aria-label="${copy.FIND_A_REPOSITORY}"`);
    /* Above the list, which is where it is for. */
    expect(html.indexOf('data-testid="ob-search"')).toBeLessThan(html.indexOf("ob-repos"));
  });

  /**
   * **And only where there is a list to filter.** A box over a sentence
   * saying the account has none is a control for narrowing an empty set.
   */
  it("comes with the list rather than with the step", () => {
    expect(draw({ ...hosted, repos: [] })).not.toContain('data-testid="ob-search"');
    expect(draw({ ...hosted, repos: [], loading: true })).not.toContain(
      'data-testid="ob-search"',
    );
    expect(draw()).not.toContain('data-testid="ob-search"');
  });

  /**
   * **It narrows, and the rows it leaves out are the test.**
   *
   * A filter that kept everything and one that kept the first row both
   * satisfy *the match is there*, which is why the fixture has a fourth
   * repository under another owner.
   */
  it("keeps what matches and drops what does not", () => {
    const html = draw({ ...hosted, query: "pay" });
    expect(html).toContain('data-testid="ob-repo-acme/payments"');
    expect((html.match(/data-testid="ob-repo-/g) ?? []).length).toBe(1);

    /* A prefix three of them share, so this one narrows to three. */
    const theirs = draw({ ...hosted, query: "firetower-cloud/" });
    expect((theirs.match(/data-testid="ob-repo-/g) ?? []).length).toBe(3);
    expect(theirs).not.toContain('data-testid="ob-repo-acme/payments"');

    /* Case and surrounding space are not part of the question. */
    expect(draw({ ...hosted, query: "  PAYMENTS " })).toContain(
      'data-testid="ob-repo-acme/payments"',
    );

    /* And an empty query is every row rather than none. */
    expect((draw(hosted).match(/data-testid="ob-repo-/g) ?? []).length).toBe(REPOS.length);
  });

  /**
   * **Matching nothing says what was typed**, and is a different screen
   * from the account having no repositories at all — that one is a fact
   * about the account, and this one is about the box above the list.
   */
  it("says so when the query matches none of them", () => {
    const html = draw({ ...hosted, query: "kubernetes" });
    expect(html).toContain('data-testid="ob-no-match"');
    expect(html).toContain(copy.noRepositoryMatches("kubernetes"));
    /* Not the other sentence, which would be a lie about the account. */
    expect(html).not.toContain('data-testid="ob-no-repos"');
    /* And no empty outlined box under it. */
    expect(html).not.toContain("ob-repos");
    /* The control, so this is about the query rather than the list. */
    expect(draw(hosted)).not.toContain('data-testid="ob-no-match"');
  });

  /**
   * **And the account with none is still its own screen.** The two were
   * one empty box once; three states of one list is how that happened.
   */
  it("tells a filtered-out list from an account with nothing in it", () => {
    const empty = draw({ ...hosted, repos: [], query: "anything" });
    expect(empty).toContain('data-testid="ob-no-repos"');
    expect(empty).not.toContain('data-testid="ob-no-match"');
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
  it("draws no import button when there is nothing it could import", () => {
    for (const on of [{ loading: true }, { loading: false }, { trouble: "No." }]) {
      expect(draw({ hosts: CONNECTED, repos: [], ...on })).not.toContain(
        'data-testid="ob-continue"',
      );
    }
    expect(
      draw({ hosts: CONNECTED, repos: REPOS, chosen: ["firetower-cloud/docs"] }),
    ).toContain('data-testid="ob-continue"');
  });

  /**
   * **And no empty outlined box.** `.ob-repos` is the box somebody
   * reported; with no rows in it, it is not drawn.
   */
  it("draws no empty list box", () => {
    expect(draw({ hosts: CONNECTED, repos: [] })).not.toContain("ob-repos");
    expect(draw({ hosts: CONNECTED, repos: REPOS })).toContain("ob-repos");
  });

});

describe("not now", () => {
  /**
   * **It is available in both states**, because connecting a host does not
   * commit the job to using it — somebody can connect GitHub, see the list
   * and decide this job is not about any of them.
   */
  it("is offered whether or not a host is connected", () => {
    expect(draw()).toContain('data-testid="ob-no-code"');
    expect(draw({ hosts: CONNECTED, repos: REPOS })).toContain('data-testid="ob-no-code"');
    expect(draw()).toContain(copy.NOT_NOW);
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
      { repos: REPOS, query: "nothing matches this" },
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
