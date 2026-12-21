/**
 * Every modal sheet mounts on the body.
 *
 * **What this is defending.** A `z-index` on any ancestor opens a stacking
 * context, and a child cannot escape it however large its own `z-index` is.
 * The sharing sheet is `z-60` and the project page's `.ptop` — the header the
 * chip sits in — is `z-index: 1`, so the sheet painted at the header's level
 * and the composer below it covered the footer. It looked open and its
 * buttons could not be clicked, at 1024, 1180, 1440 and 1680.
 *
 * **What this cannot do.** It cannot see the symptom. The suite renders to
 * static markup in Node with no DOM, so there is no layout, no paint, and
 * nothing to ask whether one box covers another — that needs a browser. What
 * it can do is pin the *cause*: the mount point. A sheet portalled to the
 * body has no ancestor to be trapped by, and a sheet that stops being
 * portalled is the regression.
 *
 * So one half asks `overlay` what it does, and the other reads the sheets to
 * see that they go through it. Reading source as a test is the arrangement
 * `projects/copy.test.ts` already uses to hold two halves of one sentence
 * together, and the reason is the same: the alternative is a second
 * transcription that can drift while the build stays green.
 */
import { readFileSync, readdirSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { overlay } from "~/ui/overlay";

const read = (file: string) => readFileSync(new URL(file, import.meta.url), "utf8");

/**
 * One spelling of a path, whichever platform produced it.
 *
 * **`readdirSync` answers in the platform's separator and everything that
 * reads its answer here is written with `/`.** On Windows the sweep below
 * keyed its files `ui\Annotate.tsx`, the exception lists are keyed
 * `ui/Annotate.tsx`, so nothing matched and all seven known exceptions
 * reported as offences — green on macOS and Linux, red on the third leg,
 * which is the shape of every path bug. `api/generated` in the filter beside
 * it had the same break and was merely unreachable.
 *
 * Both separators, rather than `path.sep`: `sep` is `/` on this machine, so a
 * check written against it would pass here while saying nothing about the
 * platform it is for. This one is the same function everywhere, which is what
 * lets the test below be a real known-positive rather than a tautology.
 */
const slashed = (file: string) => file.split(/[\\/]/).join("/");

/**
 * A modal root: fixed, covering the window, on a layer it names.
 *
 * `.veil` is the same object written as a class, which is why both spellings
 * count. The layer is captured so the sweep below can tell a name from the
 * number that used to be written there.
 */
const MODAL_ROOT = /className="(?:fixed inset-0 z-(\(--z-[a-z]+\)|\[\d+\]|\d+)|veil)[^"]*"/g;

/**
 * **Anything positioned against the window that declares a layer.**
 *
 * `MODAL_ROOT` above only matches a `className` that *begins* `fixed inset-0
 * z-…`, which is the shape a scrim-backed sheet happens to be written in.
 * Six window-level overlays are written differently — `pop fixed z-50`,
 * `fixed top-24 left-1/2 z-50`, a template literal that decides `fixed` at
 * runtime — and every one of them sailed through the first version of this
 * rule. A sweep whose net is the shape of the files it was written against
 * is a sweep that finds what you already knew.
 *
 * So this asks the question properly: does this element position itself
 * against the window, and does it name a layer. Template literals count,
 * because one of the six is one.
 */
const WINDOW_LAYER = /className=(?:"([^"]*)"|\{`([^`]*)`\})/g;
/* A whole class token, because a `className` is space-separated and nothing
   else is a layer. `\b` after `z-[60]` is the trap: `]` and a space are both
   non-word, so there is no boundary between them and the bracketed form
   silently never matched — which this file's own known-positive caught. The
   token form also declines `z-(--z-sheet)`, which is the thing being asked
   for rather than the thing being reported. */
const RAW_LAYER = /(?:^|\s)z-(\[\d+\]|\d+)(?=\s|$)/;

describe("where a sheet mounts", () => {
  /**
   * The branch the suite itself runs in. `renderToStaticMarkup` cannot render
   * a portal at all, so an unconditional one would make every sheet
   * untestable — and a test that cannot see the thing it is about is the kind
   * that passes while the screen is broken.
   */
  it("returns the sheet in place where there is no document", () => {
    expect(typeof document).toBe("undefined");
    const sheet = <div data-testid="x" />;
    expect(overlay(sheet)).toBe(sheet);
  });

  /** And a portal to the body wherever there is one. */
  it("portals to the body where there is a document", () => {
    const body = { nodeType: 1 } as unknown as HTMLElement;
    (globalThis as { document?: unknown }).document = { body };
    try {
      const out = overlay(<div />) as { $$typeof?: symbol; containerInfo?: unknown };
      expect(out.$$typeof).toBe(Symbol.for("react.portal"));
      expect(out.containerInfo).toBe(body);
    } finally {
      delete (globalThis as { document?: unknown }).document;
    }
  });
});

/**
 * **The half that fails when somebody un-portals a sheet.**
 *
 * Anchored to the modal root rather than to the word `overlay`, so it is
 * about the thing that matters: a full-window scrim at a high `z-index` is a
 * sheet, and a sheet is mounted on the body. Adding one that is not is what
 * this catches, which is how the sharing sheet shipped broken on one of its
 * two surfaces.
 */
describe("the sheets go through it", () => {
  const SHEETS: [string, string][] = [
    ["Sharing.tsx", read("./Sharing.tsx")],
    ["projects/ProjectForm.tsx", read("./projects/ProjectForm.tsx")],
    /* **The one that was the counter-example.** The confirmation dialog was
       returned in place from `ConfirmProvider`, which is inside `#root` — so
       a sheet portalled to the body was a later child and covered it at the
       same `z-index`. It is a modal root like the two above and it is held
       to the same rule now. */
    ["Confirm.tsx", read("./Confirm.tsx")],
  ];

  it.each(SHEETS)("%s mounts every modal root on the body", (_name, source) => {
    const roots = [...source.matchAll(MODAL_ROOT)];
    expect(roots.length).toBeGreaterThan(0);

    for (const root of roots) {
      /* What returns it. Within the few lines above the root's own element,
         because that is where a `return` for it has to be. */
      const before = source.slice(Math.max(0, root.index - 400), root.index);
      expect(
        before,
        `a modal root in ${_name} is returned in place rather than through overlay()`,
      ).toMatch(/return overlay\(|overlay\(sheet\)|const sheet = \(/);
    }
  });

  /** And the helper is imported rather than each sheet rolling its own. */
  it.each(SHEETS)("%s uses the one helper", (_name, source) => {
    expect(source).toContain('from "~/ui/overlay"');
    expect(source).not.toContain("createPortal");
  });
});

/**
 * **What covers what, and the rule that keeps anything off the scale.**
 *
 * The mount point above is half the answer. The other half is the layer, and
 * it is the half that shipped broken: the confirmation dialog was `z-[60]`
 * and so was every sheet, so a sheet portalled to the body — a later child
 * than `#root` — painted over the question it had just raised. Pressing
 * *Move it* in the sharing sheet put up a dialog nobody could read or click,
 * and the move could not be completed at all.
 *
 * **A number cannot say what it is above.** That is the whole defect: four
 * spellings of "a modal sheet" existed (`z-50`, `58`, `z-[60]`, `80`) and
 * nothing could tell them apart or tell any of them from the dialog. So the
 * stylesheet names the layers and this holds three things about them — the
 * order, the top, and that nothing writes a number instead of a name.
 *
 * The sweep is the one that would have caught it. A new sheet written
 * `fixed inset-0 z-[60]` is exactly how this arrived, and it is red here
 * before it is a screenshot in a bug report.
 */
describe("what covers what", () => {
  const STYLES = readFileSync(new URL("../styles.css", import.meta.url), "utf8");

  /**
   * Every layer the stylesheet declares, in the order it declares them.
   *
   * **Read rather than transcribed.** A list written out here would be a
   * second copy of the scale, and the rung it could not see is the one
   * somebody adds in the middle — which is the shape of the defect this is
   * about. A ninth layer appears here the moment it is declared, and has to
   * earn its place in the order like the rest.
   */
  const LADDER = [...STYLES.matchAll(/^\s*--z-([a-z]+):\s*(\d+);/gm)].map(
    (m) => [m[1], Number(m[2])] as const,
  );
  const at = (layer: string) => {
    const found = LADDER.find(([name]) => name === layer);
    expect(found, `--z-${layer} is not declared in styles.css`).toBeDefined();
    return found![1];
  };

  /** The eight the rest of this file and `styles.css` talk about by name. */
  const NAMED = ["drawer", "ctx", "under", "sheet", "over", "pop", "room", "ask"];

  it("declares the layers the product places things on", () => {
    expect(LADDER.map(([name]) => name)).toEqual(expect.arrayContaining(NAMED));
  });

  it("is one ladder, and every rung is above the last", () => {
    const rungs = LADDER.map(([, z]) => z);
    expect(rungs.length, "no layers found — the scale moved out of styles.css").toBeGreaterThan(1);
    expect(rungs).toEqual([...rungs].sort((a, b) => a - b));
    expect(new Set(rungs).size, "two layers share a value, which is the defect").toBe(rungs.length);
  });

  /**
   * **The requirement, stated rather than implied.** A question is asked from
   * whatever is on top — a sheet, a sheet a sheet opened, an anchored menu,
   * the reading room — so it has to be above all of them and not merely above
   * the one that was reported.
   */
  it("puts the question above every surface it can be asked from", () => {
    const others = LADDER.filter(([name]) => name !== "ask").map(([, z]) => z);
    expect(at("ask")).toBeGreaterThan(Math.max(...others));
  });

  /** And the dialog is actually on that layer, rather than near it. */
  it("asks on the top layer", () => {
    expect(read("./Confirm.tsx")).toContain("z-(--z-ask)");
  });

  /**
   * Every `.tsx` under `src`, because the defect is not in a file anybody
   * would have listed — it is in whichever one is written next.
   *
   * **Not the suites.** A `.test.tsx` draws no screen, and the first run of
   * this rule reported the known-positive two tests below as an offender,
   * which is the rule working and the net being one file too wide.
   */
  const sources = readdirSync(new URL("../", import.meta.url), { recursive: true })
    .map(String)
    .map(slashed)
    .filter((f) => f.endsWith(".tsx") && !f.endsWith(".test.tsx") && !f.includes("api/generated"))
    .map((f) => [f, read(`../${f}`)] as const);

  /** Every layer written as a number on something positioned against the window. */
  const numbered = (source: string) => {
    const found: string[] = [];
    for (const m of source.matchAll(WINDOW_LAYER)) {
      const value = m[1] ?? m[2];
      if (!value || !/\bfixed\b/.test(value)) continue;
      for (const token of value.split(/\s+/)) {
        const z = RAW_LAYER.exec(` ${token}`);
        if (z) found.push(z[1]);
      }
    }
    return found;
  };

  /**
   * **Window-level, and deliberately under everything modal.**
   *
   * These six are not sheets. A sheet takes the screen behind a scrim; each
   * of these is something you dismiss by clicking away from, or a pane, or a
   * pill that cannot be clicked at all — so none of them is placed by saying
   * which layer of the modal stack it is on. Their numbers are relative to
   * their own catcher, and the property that makes that safe is the one
   * asserted below: a modal always covers them.
   *
   * **Listed rather than ignored.** A rule with a silent hole in it reads as
   * coverage, and `Annotate` is why that matters: it is an anchored popover
   * at `z-50`, which is *not* where the anchored menus went, and the first
   * version of this sweep could not see it. It is named here so that reading
   * the rule tells you about it.
   *
   * **Moving one is a behaviour change, not a rename.** Annotate's card is
   * `z-50` over a `catcher z-40`; putting the card on `pop` without moving
   * the catcher would leave the catcher under four layers it is supposed to
   * be catching clicks in front of. That is a decision about what covers
   * what, and it is not this change's to make quietly.
   */
  const UNDER_EVERYTHING: Record<string, string> = {
    "ui/Resize.tsx": "the window's own resize strips — under a modal on purpose, which that file argues at length",
    "ui/Annotate.tsx": "a note popover over the code you selected, paired with a catcher a layer below it",
    "ui/AddAgent.tsx": "the same pair — a centred card with a catcher rather than a scrim",
    "components/WhereItRuns.tsx": "a hover card, and `fixed` only when it is handed a point to sit at",
    "ui/ArtifactTab.tsx": "the artifact filling the window below the chrome: a pane, not an overlay",
    "ui/ArtifactsPage.tsx": "a notice pill, `pointer-events-none`, which can never take a click",
  };

  /**
   * **Inside a root that owns a stacking context, so the number never
   * reaches the window.**
   *
   * `NewWorkspace`'s directory list is `fixed z-[70]` over a `catcher
   * z-[60]`, both inside the sheet's own root — and a child cannot leave the
   * stacking context its ancestor opened, however large its `z-index` is.
   * That is the rule `~/ui/overlay` is built on, read the other way round:
   * here it is the thing keeping these two honest, so 60 and 70 are local
   * and mean nothing against the scale.
   *
   * Found by this sweep rather than by anybody reading: the first token
   * matcher ended `z-(\[\d+\]|\d+)\b`, and `]` followed by a space is not
   * a word boundary, so every bracketed layer was invisible to it.
   */
  const SCOPED: Record<string, string> = {
    "ui/NewWorkspace.tsx": "the directory list and its catcher, inside the sheet's own root",
  };

  /**
   * **The known-positive for the keys**, and it runs red on every platform
   * rather than only on the one that broke. A Windows-shaped path is handed
   * in by hand, because this machine never produces one — and a check that
   * can only fail where it is already failing is not a check.
   */
  it("keys a file the same way whichever platform listed it", () => {
    expect(slashed("ui\\Annotate.tsx")).toBe("ui/Annotate.tsx");
    expect(slashed("ui/Annotate.tsx")).toBe("ui/Annotate.tsx");
    expect(slashed("ui\\config\\profile\\ProfileForm.tsx")).toBe("ui/config/profile/ProfileForm.tsx");
  });

  /** And the sweep's own keys are in that spelling, so the lists can match. */
  it("sweeps files under keys the exception lists can match", () => {
    expect(sources.length).toBeGreaterThan(50);
    expect(sources.filter(([f]) => f.includes("\\"))).toEqual([]);
    for (const file of [...Object.keys(UNDER_EVERYTHING), ...Object.keys(SCOPED)]) {
      expect(sources.map(([f]) => f), `${file} is listed but the sweep never sees it`).toContain(file);
    }
  });

  it("has no window-level overlay that writes a number instead of a name", () => {
    const offenders = sources
      .filter(([file]) => !(file in UNDER_EVERYTHING) && !(file in SCOPED))
      .filter(([, source]) => numbered(source).length > 0)
      .map(([file, source]) => `${file}: z-${numbered(source).join(", z-")}`);
    expect(offenders, "name the layer in styles.css and use z-(--z-<name>)").toEqual([]);
  });

  /**
   * **The exceptions are claims, and this is what makes them true.**
   *
   * Each one says *a modal covers me*. `under` is the lowest layer anything
   * modal sits on, so that is the line. Somebody raising one of these to get
   * it over a sheet goes red here rather than discovering later which of the
   * two the screen picked.
   */
  it("keeps every exception below the lowest modal layer", () => {
    const floor = at("under");
    for (const [file, why] of Object.entries(UNDER_EVERYTHING)) {
      for (const z of numbered(read(`../${file}`))) {
        expect(Number(z.replace(/\[|\]/g, "")), `${file} — ${why}`).toBeLessThan(floor);
      }
    }
  });

  /**
   * **And what makes a scoped one true is the root above it.** Take the
   * layer off that root and the children stop being scoped — they are
   * `fixed`, so they go straight to the window carrying 60 and 70, over a
   * sheet and under a menu, which is nobody's intention.
   */
  it("scopes every local layer inside a root that is on the scale", () => {
    for (const [file, why] of Object.entries(SCOPED)) {
      expect(read(`../${file}`), `${file} — ${why}`).toMatch(/fixed inset-0 z-\(--z-[a-z]+\)/);
    }
  });

  /**
   * And a stale entry is a hole of its own: a file brought onto the scale and
   * left in a list quietly waives the next raw number somebody writes in it.
   */
  it("holds no exception that has stopped being one", () => {
    const listed = [...Object.keys(UNDER_EVERYTHING), ...Object.keys(SCOPED)];
    const stale = listed.filter((f) => numbered(read(`../${f}`)).length === 0);
    expect(stale, "these are on the scale now — take them out of the exception lists").toEqual([]);
  });

  /**
   * **The known-positives.** A healthy tree and a broken rule both report
   * nothing, so the rule is shown two lines as they actually shipped and has
   * to still call both out: the confirmation dialog's own root, and the
   * spelling that defeated the first version of this sweep.
   */
  it("still finds the defect it was written for", () => {
    const asItShipped = `<div className="fixed inset-0 z-[60] grid place-items-start justify-center bg-scrim pt-[18vh] backdrop-blur-[2px]">`;
    expect(numbered(asItShipped)).toEqual(["[60]"]);
  });

  it("still finds the one the first version of it could not see", () => {
    const annotate = `<div className="pop fixed z-50 min-w-0 overflow-hidden rounded-xl p-0">`;
    const runtime = 'className={`${at ? "fixed" : "absolute bottom-7 left-3"} z-40 w-[22rem]`}';
    expect(numbered(annotate)).toEqual(["50"]);
    expect(numbered(runtime)).toEqual(["40"]);
  });
});
