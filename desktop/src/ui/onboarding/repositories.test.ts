/**
 * What the `code` step offers, and the four outcomes of asking a host.
 *
 * The reported defect was that all four drew the same empty box. Three of
 * them are now different screens, and the fourth — the rows themselves —
 * was coming from the wrong endpoint entirely.
 *
 * **The fixture has five repositories across two hosts, and they differ.**
 * Different push dates, out of the order they are written in; two hosts, so
 * the interleave is real; `private` both ways. A fixture whose members
 * differ in nothing can only prove that a loop runs, which is what two of
 * this week's vacuous tests were.
 */
import { describe, expect, it } from "vitest";
import type { ProviderStatus, RemoteRepo, Repo } from "~/api/generated/model";
import { alreadyHeld, offeredRepos, type HostAnswer } from "~/ui/onboarding/repositories";

const host = (id: string, label: string): ProviderStatus =>
  ({ id, kind: id.split("_")[0], label, connected: true }) as unknown as ProviderStatus;

const GITHUB = host("github", "GitHub");
const GITLAB = host("gitlab_01j", "GitLab (internal)");

const remote = (slug: string, pushedAt: string | null, isPrivate = false): RemoteRepo => ({
  slug,
  remote: `https://example.invalid/${slug}.git`,
  defaultBranch: slug === "acme/docs" ? "trunk" : "main",
  private: isPrivate,
  pushedAt,
});

const WEB = remote("acme/web", "2026-12-22T09:14:00Z");
const API = remote("acme/api", "2026-12-26T17:41:00Z", true);
const DOCS = remote("acme/docs", "2026-10-04T11:55:00Z");
const DEPLOY = remote("platform/infra/deploy", "2026-12-25T07:30:00Z", true);
const RUNNER = remote("platform/runner", "2026-12-01T16:10:00Z", true);

const answered = (data: RemoteRepo[]): HostAnswer => ({ data, isPending: false });
const out: HostAnswer = { isPending: true };
const broke = (error: unknown): HostAnswer => ({ error, isPending: false });

describe("the rows", () => {
  /**
   * **Most recently pushed first, across the hosts and not within them.**
   *
   * The dates are deliberately out of order in the fixture and the two
   * hosts interleave in the answer, so a function that concatenated the
   * two lists — or sorted each one separately — gives a different order
   * from this and fails.
   */
  it("interleaves the hosts, newest push first", () => {
    const { rows } = offeredRepos(
      [answered([WEB, API, DOCS]), answered([DEPLOY, RUNNER])],
      [GITHUB, GITLAB],
    );
    expect(rows.map((r) => r.repo.slug)).toEqual([
      "acme/api",
      "platform/infra/deploy",
      "acme/web",
      "platform/runner",
      "acme/docs",
    ]);
  });

  /**
   * **Which host each row came from, carried.**
   *
   * The import writes it down: with two accounts on one hostname the
   * remote alone cannot say which token opens the repository. Dropping it
   * would leave the list looking identical and the import wrong.
   */
  it("keeps the host each row came from", () => {
    const { rows } = offeredRepos([answered([WEB]), answered([DEPLOY])], [GITHUB, GITLAB]);
    expect(rows.find((r) => r.repo.slug === "acme/web")?.host.id).toBe("github");
    expect(rows.find((r) => r.repo.slug === "platform/infra/deploy")?.host.id).toBe("gitlab_01j");
  });

  /** A repository with no push date sorts last rather than throwing. */
  it("puts one that has never been pushed at the end", () => {
    const never = remote("acme/empty", null);
    const { rows } = offeredRepos([answered([never, DOCS, API])], [GITHUB]);
    expect(rows.map((r) => r.repo.slug)).toEqual(["acme/api", "acme/docs", "acme/empty"]);
  });
});

describe("the four outcomes of asking a host", () => {
  /**
   * **All four in one test**, because each one on its own passes against a
   * step stuck in it — which is exactly what shipped.
   */
  it("tells out, answered, empty and refused apart", () => {
    const stillOut = offeredRepos([out], [GITHUB]);
    expect(stillOut.waiting).toBe(true);
    expect(stillOut.rows).toEqual([]);
    expect(stillOut.refused).toBeUndefined();

    const got = offeredRepos([answered([WEB, API])], [GITHUB]);
    expect(got.waiting).toBe(false);
    expect(got.rows).toHaveLength(2);
    expect(got.refused).toBeUndefined();

    const none = offeredRepos([answered([])], [GITHUB]);
    expect(none.waiting).toBe(false);
    expect(none.rows).toEqual([]);
    expect(none.refused).toBeUndefined();

    const no = new Error("the token has expired");
    const refused = offeredRepos([broke(no)], [GITHUB]);
    expect(refused.waiting).toBe(false);
    expect(refused.rows).toEqual([]);
    expect(refused.refused).toBe(no);
  });

  /**
   * **Nothing connected is not the same as nothing offered.**
   *
   * With no connected host there is no query, so nothing is pending and
   * nothing refused — and the step is on its other half. A `waiting` that
   * answered true here would hang the first screen of the step on a
   * spinner for a request nobody made.
   */
  it("is not waiting when nothing was asked", () => {
    expect(offeredRepos([], [])).toEqual({ rows: [], waiting: false, refused: undefined });
  });

  /**
   * One host answering and one still out is still waiting, and the rows
   * that did arrive are already there.
   */
  it("waits on the slow one while showing the quick one", () => {
    const { rows, waiting } = offeredRepos([answered([WEB]), out], [GITHUB, GITLAB]);
    expect(waiting).toBe(true);
    expect(rows.map((r) => r.repo.slug)).toEqual(["acme/web"]);
  });

  /** A host that refused does not hide the one that answered. */
  it("shows what came back even when another host refused", () => {
    const no = new Error("GitLab did not reply");
    const { rows, refused } = offeredRepos([answered([WEB, API]), broke(no)], [GITHUB, GITLAB]);
    expect(rows.map((r) => r.repo.slug)).toEqual(["acme/api", "acme/web"]);
    expect(refused).toBe(no);
  });
});

describe("a repository this Firetower already holds", () => {
  const held = (id: string, slug: string, r: string): Repo =>
    ({ id, slug, remote: r }) as unknown as Repo;

  const HELD = [
    held("r_web", "acme/web", "https://example.invalid/acme/web.git"),
    held("r_api", "acme/api", "https://example.invalid/acme/api"),
  ];

  /**
   * **`.git` off both sides**, which is the comparison `Repos.tsx` makes.
   * The two held rows here are written the two ways on purpose: one with
   * the suffix and one without, so a check that compared the strings as
   * they came would match one and miss the other.
   */
  it("matches whether or not either side carries .git", () => {
    expect(alreadyHeld(HELD, "https://example.invalid/acme/web.git")?.id).toBe("r_web");
    expect(alreadyHeld(HELD, "https://example.invalid/acme/web")?.id).toBe("r_web");
    expect(alreadyHeld(HELD, "https://example.invalid/acme/api.git")?.id).toBe("r_api");
    expect(alreadyHeld(HELD, "https://example.invalid/acme/api")?.id).toBe("r_api");
  });

  /** And says so when it is not held, which is every row in onboarding. */
  it("finds nothing for a repository that has never been imported", () => {
    expect(alreadyHeld(HELD, "https://example.invalid/acme/docs.git")).toBeUndefined();
    expect(alreadyHeld([], "https://example.invalid/acme/web.git")).toBeUndefined();
  });
});
