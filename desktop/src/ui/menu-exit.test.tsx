/**
 * The way out of a picker — one row, four call sites.
 *
 * `Exit` was hand-rolled twice in `StartComposer.tsx` before it was a thing,
 * and the repository and machine pickers would have made it four. What is
 * asserted here is what a fourth copy could drift on and nothing would
 * notice: the arrow that says the row leaves, the testid a later pass looks
 * for by name, and — the one that actually bit — **where the row sits
 * relative to the scroller**.
 *
 * ## The fixture has more than one value in it
 *
 * The repository picker is the longest list on the page and the one that was
 * reported. A three-row fixture is how its scroll bug shipped: three rows fit,
 * so nothing scrolls, so a row drawn *inside* `Menu` looks identical to one
 * drawn after it. These render fourteen — `Menu` is `max-h-80`, which is 320px
 * against rows of about 36 — and one slug long enough to need truncating, so
 * the two states the real list is in are the two states the test is in.
 *
 * ## What this suite cannot see, said plainly
 *
 * `renderToStaticMarkup` keeps attributes and drops handlers, so no click
 * happens here and `to` never reaches the markup. That the row goes to the
 * *right* page is held one level down, by `Exit` being the only thing that
 * draws this row at all — `components/ui/reuse.test.ts` is what keeps that
 * true, and the four destinations are read in review rather than asserted.
 *
 * The skills menu and the machine menu are drawn inline inside `StartComposer`
 * and cannot be mounted on their own, so their two rows are checked against
 * the source rather than the markup. That is the same trade `reuse.test.ts`
 * makes, for the same reason: the question is about the call site, not pixels.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { FolderGit2 } from "lucide-react";
import { Exit } from "~/ui/menus";
import { ProfileMenu, RepoMenu } from "~/ui/StartComposer";
import type { Role } from "~/api/generated/model";

/* ── The fixture, with enough in it to be the real list ──────────────────── */

/**
 * Fourteen, which overflows `Menu`'s `max-h-80`, and one slug of 74 characters
 * so the truncating row is drawn as well as the comfortable ones. The long one
 * is in the middle rather than last: a bug in the row's own layout shows at any
 * position, and a bug in the *list* shows only when something follows it.
 */
const LONG = "firetower-cloud/a-repository-with-a-name-nobody-would-ever-type-in-full";
const repos = Array.from({ length: 14 }, (_, i) => ({
  id: `r_${String(i).padStart(2, "0")}`,
  slug: i === 7 ? LONG : `acme/service-${i}`,
  defaultBranch: i % 3 === 0 ? "main" : null,
}));

const role = (id: string, name: string) => ({ id, name }) as Role;

/**
 * Whether a testid is drawn outside the scrolling part of the menu.
 *
 * **A depth walk, because the question is about nesting** and nesting is the
 * whole of the bug: a row inside `Menu` scrolls away under the pointer, and in
 * a flat string search it looks exactly like one that does not. Counts `<div>`
 * opens and closes from the scroller's own tag until it balances, then asks
 * whether the testid landed inside that span.
 */
function outsideScroller(html: string, testId: string): boolean {
  const start = html.indexOf('class="scroll-slim max-h-80');
  if (start === -1) throw new Error("no scroller in this menu — the fixture is wrong");
  const open = html.lastIndexOf("<div", start);
  let depth = 0;
  let i = open;
  for (; i < html.length; i++) {
    if (html.startsWith("<div", i)) depth++;
    else if (html.startsWith("</div>", i)) {
      depth--;
      if (depth === 0) {
        i += 6;
        break;
      }
    }
  }
  const at = html.indexOf(`data-testid="${testId}"`);
  expect(at).toBeGreaterThan(-1);
  return at >= i;
}

/* ── The primitive ───────────────────────────────────────────────────────── */

describe("the row that leaves", () => {
  const html = renderToStaticMarkup(
    <Exit
      icon={<FolderGit2 className="h-4 w-4" strokeWidth={1.6} />}
      label="Import more repositories"
      to="/configuration/repositories"
      testId="probe"
    />,
  );

  it("says it leaves, with the arrow that is the whole of that statement", () => {
    // A row with no arrow, in a list of pickable rows, reads as one more option.
    expect(html).toContain("lucide-arrow-up-right");
  });

  it("carries the label and the name a later pass looks for", () => {
    expect(html).toContain("Import more repositories");
    expect(html).toContain('data-testid="probe"');
  });

  it("is a button rather than a row that only looks like one", () => {
    expect(html).toContain('type="button"');
  });
});

/* ── Call site ③: the repository picker ──────────────────────────────────── */

describe("the repository picker's way out", () => {
  const drawn = (list: typeof repos, checkouts: { id: string; slug: string }[] = []) =>
    renderToStaticMarkup(
      <RepoMenu repos={list} checkouts={checkouts} onToggle={() => {}} onClose={() => {}} />,
    );

  it("offers it once there is a list, with every row still drawn", () => {
    const html = drawn(repos);
    expect(html).toContain('data-testid="repo-menu-import"');
    expect(html).toContain("Import more repositories");
    // All fourteen, including the one that has to truncate.
    for (const r of repos) expect(html).toContain(r.slug);
  });

  it("keeps it out of the scroller, where it stays put under the pointer", () => {
    expect(outsideScroller(drawn(repos), "repo-menu-import")).toBe(true);
  });

  /**
   * **Absent on the empty list**, because the block above already carries
   * *Connect a repository*. Two routes to one screen in forty pixels read as
   * two different facts until you have read both.
   */
  it("says nothing when the empty block has already said it", () => {
    const html = drawn([]);
    expect(html).toContain("Connect a repository");
    expect(html).not.toContain('data-testid="repo-menu-import"');
  });

  /**
   * The owner's deletion. *"No repository: a bare workspace with no code in
   * it."* was a sentence describing an empty list, drawn directly above the
   * empty list that already showed it.
   */
  it("no longer describes an empty list in words beside the empty list", () => {
    for (const html of [drawn([]), drawn(repos)]) {
      expect(html).not.toContain("bare workspace");
      expect(html).not.toContain("No repository:");
    }
  });

  /**
   * And the branch that stayed. This one carries a consequence nothing else on
   * the screen shows — that each checkout is a *copy*, cut from its default
   * branch — so it is not the same kind of sentence at all.
   */
  it("still says what ticking another one actually does", () => {
    const html = drawn(repos, [
      { id: "r_00", slug: "acme/service-0" },
      { id: "r_01", slug: "acme/service-1" },
    ]);
    expect(html).toContain("2 checked out.");
    expect(html).toContain("Each one gets its own copy of the code, cut from its default branch.");
  });

  it("asks that of the checkouts rather than of the list", () => {
    // Nothing ticked: the consequence has no subject, so it is not drawn —
    // while the way out, which is about the list, still is.
    const html = drawn(repos);
    expect(html).not.toContain("checked out.");
    expect(html).toContain('data-testid="repo-menu-import"');
  });
});

/* ── Call site ②: the profile picker ─────────────────────────────────────── */

describe("the profile picker's way out", () => {
  it("offers making one only when there is none to pick", () => {
    const empty = renderToStaticMarkup(
      <ProfileMenu profiles={[]} profileId={null} onPick={() => {}} />,
    );
    expect(empty).toContain('data-testid="profile-menu-new"');
    expect(empty).toContain("Create a profile");
  });

  it("stays out of the way once there is one", () => {
    const some = renderToStaticMarkup(
      <ProfileMenu profiles={[role("p_01", "Ada, the lead")]} profileId={null} onPick={() => {}} />,
    );
    expect(some).toContain("Ada, the lead");
    expect(some).not.toContain('data-testid="profile-menu-new"');
  });
});

/* ── Call sites ① and ④, which cannot be mounted on their own ────────────── */

describe("the two rows drawn inside the composer", () => {
  const source = readFileSync(
    fileURLToPath(new URL("./StartComposer.tsx", import.meta.url)),
    "utf8",
  );

  /**
   * Both were hand-rolled here — these two were copies one and two, and the
   * point of extracting is that there is now one. A `<button>` carrying
   * `ArrowUpRight` in this file again is the thing that must not come back;
   * `reuse.test.ts` holds the class string, and this holds the import.
   */
  it("reaches the shared row rather than drawing its own", () => {
    expect(source).toMatch(/import \{[^}]*\bExit\b[^}]*\} from "~\/ui\/menus"/);
    expect(source).not.toContain("ArrowUpRight");
  });

  it("names the skills menu's row and the machines menu's row", () => {
    expect(source).toContain('testId="skills-menu-manage"');
    expect(source).toContain('testId="machine-menu-manage"');
  });

  /**
   * **Guarded, for the same reason the other two are.** `NoMachine` above
   * carries *Add a machine* — or *Create a cloud machine* and *Connect one you
   * own* where a supplier exists — and a menu that offers one thing twice has
   * said it twice.
   */
  it("keeps the machines row off the menu that has nothing in it", () => {
    const at = source.indexOf('testId="machine-menu-manage"');
    expect(at).toBeGreaterThan(-1);
    expect(source.slice(Math.max(0, at - 400), at)).toContain("all.length > 0 && (");
  });
});
