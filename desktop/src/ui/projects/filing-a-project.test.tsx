/**
 * What the move dialog says when what is moving is a project.
 *
 * **Filing a project hands its workspaces over with it**, and that is the
 * consequence somebody is agreeing to. A project grants nothing: what filing
 * one does is move the workspaces in it to the same root, so a grant on the
 * directory reaches them through their own paths. The sentence has to say so,
 * and it has to say how many.
 *
 * The count is what *this person* can see — `projects.rs` asks `filed_where`
 * on the workspaces it counts — so a number here is a number of things they
 * could open.
 *
 * These assert the words character for character against `COPY`, which
 * `copy.test.ts` has already matched against the approved prototype's §07.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { carriedBy } from "~/ui/Sharing";
import { COPY } from "~/ui/projects/copy";
import { mayMove } from "~/filing";

const html = (node: React.ReactNode) => renderToStaticMarkup(<>{node}</>);

describe("the sentence that says the workspaces go too", () => {
  it("names the directory and counts them", () => {
    const out = html(carriedBy(3, "Backend"));
    expect(out).toContain('data-testid="directory-move-project-holds"');
    expect(out).toContain("Its 3 workspaces go too, and become Backend’s.");
    expect(out).toContain(COPY.filing.carries(3, "Backend"));
  });

  /** Never "1 workspaces", which is what makes somebody stop believing the
   *  rest of a dialog at the moment they most need to. */
  it("does not say 1 workspaces", () => {
    const out = html(carriedBy(1, "Backend"));
    expect(out).toContain("The workspace in it goes too, and becomes Backend’s.");
    expect(out).not.toContain("1 workspaces");
  });

  /** Taking it back: the same move read the other way. */
  it("says it the other way round when it is coming home", () => {
    const back = html(carriedBy(3));
    expect(back).toContain('data-testid="directory-move-back-project-holds"');
    expect(back).toContain("Its 3 workspaces come too, and become yours.");
    expect(html(carriedBy(1))).toContain("The workspace in it comes too, and becomes yours.");
  });

  /**
   * An empty project moving is a project moving and nothing else, and every
   * other kind this sheet files holds no workspaces at all. Saying nothing is
   * the right amount to say.
   */
  it("says nothing when there is nothing to carry", () => {
    expect(carriedBy(0, "Backend")).toBe(null);
    expect(carriedBy(null, "Backend")).toBe(null);
    expect(carriedBy(undefined, "Backend")).toBe(null);
  });
});

/**
 * **The client asks the same question the server does.** `mayMove` mirrors
 * `may_share`, which takes no kind — it asks `path_of` and then the root, and
 * that is the same question for a project as for a workspace. §8 of
 * `docs/paths-and-ownership.md` is a list of what happens when a screen works
 * it out for itself instead.
 */
describe("who may file a project", () => {
  const me = { slug: "kevin", role: "member" };
  const admin = { slug: "root", role: "admin" };
  const dirs = [
    { slug: "backend", level: "writer" },
    { slug: "ledger_work", level: "admin" },
  ];

  it("lets somebody move a project in their own space", () => {
    expect(mayMove("u/kevin/acme", me, dirs)).toBe(true);
  });

  it("does not let them move one in somebody else's", () => {
    expect(mayMove("u/ana/acme", me, dirs)).toBe(false);
  });

  /** Admin to take something out, writer to put one in — which is what stops
   *  a member pulling somebody else's work out of a directory. */
  it("wants admin on the directory a project is filed in", () => {
    expect(mayMove("d/ledger_work/acme", me, dirs)).toBe(true);
    expect(mayMove("d/backend/acme", me, dirs)).toBe(false);
  });

  /** And a personal root is nobody's but its owner's, administrator or not. */
  it("does not let an administrator take a project out of somebody's space", () => {
    expect(mayMove("u/ana/acme", admin, [])).toBe(false);
    expect(mayMove("d/backend/acme", admin, [])).toBe(true);
  });
});
