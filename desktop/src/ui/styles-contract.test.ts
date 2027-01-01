/**
 * The rules the screens are drawn with are still in the sheet.
 *
 * **A stylesheet is the one source in this app with no compiler behind it.**
 * `tsc` does not read `styles.css`, the 1777 unit tests do not read it, and
 * `vite build` reads it only far enough to parse — so a rule that disappears
 * takes a screen's design with it and nothing goes red. That is not a
 * hypothetical: merge `65c9c22b` resolved a conflict in this file by
 * reconstruction and dropped twenty-four selectors' worth of rules on the
 * floor. Discover on Skills & MCP rendered as a vertical stack of unstyled
 * text with strikethrough through every description, the skill detail page's
 * Connect button wrapped onto two lines, and the branch was green.
 *
 * So the selectors the components depend on are named here, by screen, and
 * asserted to exist. The list is the artifact: it is what a reconstruction has
 * to satisfy, and it is checked in both directions — a name that no component
 * references any more fails too, so it shrinks deliberately rather than
 * rotting.
 *
 * Three things beyond mere existence, each a way this file has actually
 * broken:
 *
 * - **Balanced braces.** A previous unbalanced-brace break here passed `tsc`,
 *   the whole unit suite and `check-style` while leaving a rule unclosed.
 * - **No nested layer.** `482385b6` found `@layer components` opened inside
 *   another that had not closed. The braces balanced and the file parsed; what
 *   changed was the cascade, because a nested layer loses to an equal-specificity
 *   rule in the layer containing it. Every `@layer` here is top-level.
 * - **The declarations that carry the symptom**, not just the selector. `.act`
 *   without `white-space: nowrap` is the two-line Connect button, and a
 *   selector-only check would call that restored.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const SHEET = new URL("../styles.css", import.meta.url);
const css = readFileSync(SHEET, "utf8");

/** Comments out, newlines kept, so reported positions stay honest. */
const blanked = (s: string) => s.replace(/[^\n]/g, " ");
const bare = css
  .replace(/\/\*[\s\S]*?\*\//g, blanked)
  .replace(/"(?:[^"\\\n]|\\.)*"/g, blanked)
  .replace(/'(?:[^'\\\n]|\\.)*'/g, blanked);

/**
 * One linear pass over the sheet: every rule, its selectors, its declarations,
 * and whether a layer encloses it. A regex over a file this size backtracks
 * for seconds; this is a scanner.
 */
type Rule = { selectors: string[]; declarations: string; layered: boolean };

const rules: Rule[] = [];
const nestedLayers: string[] = [];
let unbalanced = false;

{
  type Frame = { at: boolean; layer: boolean; start: number; selectors: string[] };
  const open: Frame[] = [];
  let buf = "";
  for (let i = 0; i < bare.length; i++) {
    const ch = bare[i];
    if (ch === "{") {
      const prelude = buf.trim().replace(/\s+/g, " ");
      buf = "";
      const at = prelude.startsWith("@");
      const layer = /^@layer\b/.test(prelude);
      if (layer && open.length > 0) nestedLayers.push(prelude);
      open.push({
        at,
        layer,
        start: i + 1,
        selectors: at ? [] : prelude.split(",").map((p) => p.trim().replace(/\s+/g, " ")),
      });
    } else if (ch === "}") {
      const frame = open.pop();
      buf = "";
      if (!frame) {
        unbalanced = true;
        continue;
      }
      if (!frame.at) {
        rules.push({
          selectors: frame.selectors,
          declarations: bare.slice(frame.start, i),
          layered: open.some((f) => f.layer),
        });
      }
    } else if (ch === ";") {
      buf = "";
    } else {
      buf += ch;
    }
  }
  if (open.length > 0) unbalanced = true;
}

/** Every class selector the sheet defines, one entry per comma-separated part. */
const defined = new Set<string>();
for (const rule of rules) {
  for (const sel of rule.selectors) if (sel.startsWith(".")) defined.add(sel);
}

/** The declarations of the first rule whose selector list contains `sel`. */
function declarations(sel: string): string {
  return rules.find((r) => r.selectors.includes(sel))?.declarations ?? "";
}

/**
 * Discover, on Skills & MCP — the grid and its rows.
 *
 * `.offer .tx s` and `.offer .tx u` are the reason the unstyled page had a
 * line through it: they are `<s>` and `<u>` used as the two sub-lines of a
 * row, and `text-decoration: none` is what makes them typography rather than
 * strikethrough and underline.
 */
const DISCOVER = {
  file: "./config/Library.tsx",
  token: "offer",
  rules: [
    ".offers",
    ".offer",
    ".offer:hover",
    ".offer .g",
    ".offer .tx",
    ".offer .tx b",
    ".offer .tx s",
    ".offer .tx u",
    ".offer > span:last-child",
  ],
};

/**
 * One shape for the one action, wherever it is drawn — `config/Take.tsx` picks
 * the words, `ServerInside.tsx` and `profile/ProfilePlugins.tsx` draw it.
 *
 * The `.r`-scoped halves are the ones a reconstruction misses: they are `.act`
 * variants written under `.r`, so a search for blocks *starting* `.act` does
 * not find them, and without them the hover-reveal is half a component — the
 * control either never appears or never hides.
 */
const TAKE = {
  file: "./config/Take.tsx",
  token: "act",
  rules: [
    ".act",
    ".act:hover",
    ".act[disabled]",
    ".act-said",
    ".act-done",
    ".act-page",
    ".offer .act",
    ".r .act",
    ".offer:hover .act",
    ".offer:focus-within .act",
    ".r:hover .act",
    ".r:focus-within .act",
  ],
};

/**
 * The three the same merge took with it, each still drawn by a live screen and
 * none of them findable by a search for top-level selector names: `.prow.tight`
 * is a compound on a class that survived, and the other two are descendants.
 */
const ALSO = [
  { file: "./StartComposer.tsx", token: "prow tight", rules: [".prow.tight", ".prow.tight .plg", ".prow.tight .plg img"] },
  { file: "./StartComposer.tsx", token: "need", rules: [".chip .need", ".chip .need::before"] },
  { file: "./config/AgentTeams.tsx", token: "box stack", rules: [".fld .box.stack", ".fld .box.stack > input", ".fld .box.stack .rows"] },
  /* The project group, which moved out of the second panel and into the rail
     with everything else it drew. `.pgroup` and `.pkids` are top-level names
     a search finds; these are not — a compound on a class that exists for
     something else, and a sibling combinator that is the whole of how a
     collapsed group's mark and its count share the right edge.

     **`.pband.seam .lk` was here and was pinning dead CSS.** The `+` it
     styled moved onto the Projects rail row, and `.lk` lost its last
     consumer — but this entry keys on the token `pband seam`, which the
     surviving ungrouped band still writes, so the guard stayed green over a
     rule nothing used. That is the defect this file exists to catch,
     committed by this file. A rule listed here is required to exist, so
     listing one that is no longer worn makes the contract demand dead code. */
  { file: "./RailProjects.tsx", token: "pband seam", rules: [".pband.seam", ".pband.seam .gly"] },
  { file: "./RailProjects.tsx", token: "rollup", rules: [".pgroup .rollup", ".pgroup .rollup ~ .n"] },
];

/**
 * The sign-in code field: eight boxes, and the ring that says which one has
 * the cursor.
 *
 * Here for the reason at the top of this file and not as housekeeping. The
 * card has no other rule of its own for a row of inputs — `.in` is the
 * single-field shape — so losing these leaves eight browser-default text
 * boxes across a sign-in screen, full width, with the caret in whichever one
 * the operating system felt like showing. Nothing else in the app would go
 * red.
 */
const CODE = {
  file: "./SignInCode.tsx",
  /* **The attribute, not the word.** Every other entry here names a class by
     its bare token, which works because `offer` and `rollup` appear in that
     file for one reason. `code` appears in `SignInCode.tsx` about forty
     times and none of them would go away if the class did, so the token that
     means *this screen still asks for this rule* is the whole attribute. */
  token: 'className="code"',
  rules: [".first .code", ".first .code .box", ".first .code .box:focus"],
};

/**
 * The onboarding: the two-column surface, and what moves the tower.
 *
 * Here for this file's reason and not as housekeeping. The scene is 223
 * plain shapes with no animation of their own — every bit of motion it has
 * is the ten rules below, and the eight `@keyframes` they name. Lose them
 * and the tower still renders, fully built, in silence, on every step: a
 * screen that looks deliberate and is wrong, with nothing else in the app
 * going red. `.sc` itself is the only thing positioning the SVG inside its
 * column, so losing that one leaves an 800×860 picture in the corner of the
 * page.
 *
 * The chrome half is the same argument one step down: `.ob` is the two
 * columns, and without it the question and the scene stack as two blocks of
 * a document.
 */
const ONBOARDING = {
  file: "./onboarding/Onboarding.tsx",
  token: 'className="ob"',
  rules: [
    ".ob",
    ".ob-side",
    ".ob-head",
    ".ob-head .nm",
    ".ob-head .n",
    ".ob-head .bk",
    ".ob-head .out",
    ".ob-body",
    ".ob-card",
    ".ob-step",
    ".ob-step h1",
    ".ob-sums",
    ".ob-sum",
    ".ob-sum > i",
    ".ob-sum > span",
    ".ob-sum .ch",
    ".ob-step .go",
    ".ob-step .alt",
    ".ob-step .fld",
    ".ob-chips",
    ".ob-chip",
    ".ob-ends",
    ".ob-scene",
    ".ob-facts",
    ".ob-facts .f",
    ".wk",
    ".wk i",
  ],
};

/**
 * The waiting surface: the first thing on screen, and the last place a
 * missing rule would be noticed.
 *
 * `Gate` draws this while it is still asking, so it is what a person sees on
 * every signed-in load. Without `.load` the tower is a 144px drawing in the
 * top-left corner of an otherwise blank page with no ground under it; without
 * the two animation rules it is a still picture that looks deliberate and
 * says nothing is happening. Both fail in exactly the way this file exists
 * for — silently, on the screen nobody has a reason to open a second time.
 *
 * `index.html` paints the same markup before any JavaScript runs and these
 * rules are what move it once the stylesheet lands, so losing them takes the
 * boot copy with it. `ui/loading-surface.test.tsx` holds the two copies to
 * each other; this holds the rules they share.
 */
const LOADING = {
  file: "./Loading.tsx",
  token: 'className="load"',
  rules: [".load", ".load .beam", ".load .lamp"],
};

const TOWER = {
  file: "./onboarding/TowerScene.tsx",
  /* The attribute rather than the word: `sc` appears in that file's prose,
     and `CODE` above has the argument for why that matters. */
  token: 'className="sc"',
  rules: [
    ".sc",
    ".sc .t",
    ".sc .tw",
    ".sc .pulse",
    ".sc .puff",
    ".sc .drift",
    ".sc .sweep",
    ".sc .swing",
    ".sc .birds",
  ],
};

/**
 * The `where` step: two cards and a grid of sizes.
 *
 * Its own entry rather than more rows on `ONBOARDING`, so the list shrinks
 * with the screen. `.ob-pick[data-on="true"]` is the whole of how the chosen
 * option is shown — without it both cards look alike and the step is a
 * question with no visible answer.
 */
const WHERE = {
  file: "./onboarding/steps/Where.tsx",
  token: 'className="ob-pick"',
  rules: [
    ".ob-picks",
    ".ob-pick",
    ".ob-pick .hd",
    /* **`.tick`, which `.dot` used to be.** `.dot` is the home's workspace
       mark and carries ember plus a pulsing halo; sharing the name put an
       orange disc on the unselected radio and a halo on both. Pinned here
       so a rename back is a failure rather than a regression nobody sees —
       this suite does not render the sheet, and that is how it shipped. */
    ".ob-pick .tick",
    /* **Pressable, and focusable visibly.** The cards were the one control
       in the flow with neither: no hover at all, and a focus ring that was
       the same bone ring as selection. */
    ".ob-pick .hd:hover",
    ".ob-pick .hd:focus-visible",
    ".ob-pick .tx",
    ".ob-pick .tx b",
    ".ob-pick .tx s",
    ".ob-sizes",
    ".ob-size",
    ".ob-size b",
  ],
};

/**
 * The `computer` step: the key to install, and the server's refusal.
 *
 * `.ob-key code` is the one that carries the symptom — without
 * `white-space: nowrap` and the scroll, an ssh public key wraps across five
 * lines and cannot be read back to check it against the machine. `.ob-told`
 * without its brick rule is a refusal that looks like a note.
 */
const COMPUTER = {
  file: "./onboarding/steps/Computer.tsx",
  token: 'className="ob-key"',
  rules: [".ob-step .fld.mono", ".ob-key", ".ob-key b", ".ob-key code", ".ob-told", ".ob-told b"],
};

/**
 * The `pay` step's receipt.
 *
 * `.ob-receipt .amt` is the one that carries the symptom: without
 * `tabular-nums` and a fixed width, two figures being compared in a column
 * disagree about where the decimal point is, which is the single worst
 * place in the product for that to happen.
 */
const PAY = {
  file: "./onboarding/steps/Pay.tsx",
  token: 'className="ob-receipt"',
  rules: [
    ".ob-label",
    ".ob-receipt",
    ".ob-receipt .row",
    ".ob-receipt .tx",
    ".ob-receipt .step",
    ".ob-receipt .step button",
    ".ob-receipt .amt",
    /* The hourly column, which the seats row leaves empty — it is what
       makes the two monthly figures line up under each other. */
    ".ob-receipt .rate",
    /* And the rule under the machine, which hangs off the row rather than
       sitting in it so it clears both figures. */
    ".ob-receipt .note",
    ".ob-receipt .total",
  ],
};

/**
 * The `agent` step: the picker, the command, the wait and the code.
 *
 * `.ob-code b` is the one carrying the symptom — a device code is read off
 * this screen and typed into another device, so losing its size and its
 * letter-spacing turns a nine-character code into a word somebody mistypes.
 */
const AGENT = {
  file: "./onboarding/steps/Agent.tsx",
  token: "ob-pick-agent",
  rules: [
    ".ob-step .seg",
    ".ob-step .seg button",
    ".ob-steps",
    ".ob-steps li",
    ".ob-steps .cmd",
    ".ob-steps .cmd code",
    ".ob-wait",
    ".ob-code",
    ".ob-code b",
  ],
};

/**
 * The `code` step's repository list.
 *
 * `.ob-repos button > span` is the one carrying the symptom: a repository
 * slug is the only thing on each row and it can be long, so without the
 * ellipsis it pushes the tick off the end of the row it belongs to.
 */
const CODE_STEP = {
  file: "./onboarding/steps/Code.tsx",
  token: 'className="ob-repos"',
  rules: [
    ".ob-alt-host",
    ".ob-repos",
    ".ob-repos button",
    ".ob-repos button > span",
    /* The search over the list. Without it the field has no outline and no
       room, which on this step is a box of text floating above the list it
       filters. */
    ".ob-find",
    ".ob-find input",
  ],
};

/**
 * The `sign` step: the cloud sign-in page, which is the onboarding's first.
 *
 * **Its own entry because the door is drawn in two frames and only one of
 * them had these rules.** `.first .or` and `.first .in` have existed since
 * the installed app's card; the surface a browser gets — `.ob-step`, which
 * is what an unauthenticated visitor to `cloud.usefiretower.com` sees — had
 * neither. So the divider fell back to a bare word with no rule either side
 * of it, and the address field to text on the panel with no field around
 * it. Both rendered, both were wrong, and nothing was red.
 *
 * `.ob-step .or::before` and `::after` are the rules themselves, so they
 * carry the whole of the symptom: the selector without them is a centred
 * word and nothing else.
 */
const SIGN = {
  file: "./CloudSignIn.tsx",
  token: 'className="or"',
  rules: [".ob-step .or", ".ob-step .or::before", ".ob-step .or::after"],
};

/**
 * The address field on that same page.
 *
 * A separate entry because it is a separate class the component asks for,
 * and the both-directions check above keys on one token per entry.
 * `.ob-step .in input` is the half that carries the symptom a selector
 * check would miss: without it the input keeps its intrinsic width and sits
 * in the corner of a field it does not fill.
 */
const SIGN_FIELD = {
  file: "./CloudSignIn.tsx",
  token: 'className="in"',
  rules: [".ob-step .in", ".ob-step .in input", ".ob-step .in:focus-within"],
};

const SCREENS = [
  DISCOVER,
  TAKE,
  ...ALSO,
  CODE,
  LOADING,
  ONBOARDING,
  TOWER,
  WHERE,
  COMPUTER,
  PAY,
  AGENT,
  CODE_STEP,
  SIGN,
  SIGN_FIELD,
];

describe("the rules the plugin screens are drawn with", () => {
  it.each(SCREENS.flatMap((s) => s.rules.map((r) => [r] as const)))("defines %s", (rule) => {
    expect(defined).toContain(rule);
  });

  /**
   * The list only means something while the components still want these. A
   * screen that stops using one should shrink this file in the same commit,
   * rather than leaving a name here that nothing would miss.
   */
  it.each(SCREENS.map((s) => [s.file, s.token] as const))("%s still asks for .%s", (file, token) => {
    const src = readFileSync(new URL(file, import.meta.url), "utf8");
    expect(src).toContain(token);
  });

  /**
   * The declarations that carry the symptom, not just the selectors.
   *
   * `.sc .t` without its transition is a tower that teleports between steps
   * instead of building; `.sc` without `position: absolute` is a picture
   * outside the column it belongs to. A selector-only check calls both of
   * those restored.
   */
  it("keeps the crossfade and the scene's own position", () => {
    expect(declarations(".sc .t")).toMatch(/transition:/);
    expect(declarations(".sc .t")).toMatch(/fill 1\.4s ease/);
    expect(declarations(".sc")).toMatch(/position:\s*absolute/);
  });

  /**
   * The eight loops the rules above name, and the guard that stops them.
   *
   * `@keyframes` are at-rules, so the scanner above does not collect them —
   * a rule animating `tw` with no `@keyframes tw` is silent, and the part
   * simply does not move. The reduced-motion query is in the same check
   * because it is part of the block rather than an addition to it: without
   * it, seven infinite loops run for somebody who has asked for none.
   */
  it.each(["tw", "pl", "pf", "dr", "sw", "sg", "bd", "wk"])("defines @keyframes %s", (name) => {
    expect(css).toMatch(new RegExp(`@keyframes ${name}\\s*\\{`));
  });

  it("stops the tower for anybody who has asked for less motion", () => {
    expect(bare).toMatch(/@media \(prefers-reduced-motion: reduce\) \{\s*\.sc \*,\s*\.wk i \{/);
  });

  /**
   * **The three the waiting surface turns on**, which is the same argument
   * one screen over and a sharper case of it: the gate draws that surface on
   * every signed-in load, and a `@keyframes` that goes missing leaves a
   * tower standing still with its light out while the application decides
   * what to do. It renders, it is centred, it is the right colour, and it is
   * wrong — which is the failure this file was written for.
   */
  it.each(["turn", "dim", "lamp"])("defines @keyframes %s", (name) => {
    expect(css).toMatch(new RegExp(`@keyframes ${name}\\s*\\{`));
  });

  /**
   * And its own guard, which is not the tower's: `.sc *` cannot reach a
   * surface that is not inside the onboarding. Two blocks, two queries —
   * asserted separately so that deleting either is a red suite.
   */
  it("stops the waiting surface for anybody who has asked for less motion", () => {
    expect(bare).toMatch(
      /@media \(prefers-reduced-motion: reduce\) \{\s*\.load \.beam,\s*\.load \.lamp \{/,
    );
  });

  /**
   * **The ground and the ink the surface sets for itself.**
   *
   * `.load` without `background` is a transparent panel over whatever the
   * shell happens to be, and without `color` the tower's `currentColor`
   * structure takes the body tier under `App` and nothing at all in the boot
   * copy, which has no shell around it. Both are declarations a
   * selector-only check would call restored.
   */
  it("keeps the waiting surface's own ground and ink", () => {
    expect(declarations(".load")).toMatch(/background:\s*var\(--color-ground\)/);
    expect(declarations(".load")).toMatch(/color:\s*var\(--color-bone\)/);
    expect(declarations(".load")).toMatch(/place-items:\s*center/);
  });

  /** The scene becomes a band above the question at 860px, not a second column. */
  /**
   * **The chosen option, which the scanner above structurally cannot see.**
   *
   * `bare` blanks every quoted string so that a selector inside one cannot
   * be mistaken for a rule — which also blanks `[data-on="true"]` down to
   * `[data-on=   ]`, so these three can never appear in `defined`. They are
   * checked against the raw sheet instead.
   *
   * They are not decoration: without them both cards on `where` look
   * identical and the step is a question with no visible answer to it.
   */
  it.each([
    '.ob-pick[data-on="true"]',
    '.ob-pick[data-on="true"] .tick',
    '.ob-size[data-on="true"]',
  ])("shows which option was chosen, with %s", (selector) => {
    expect(css).toContain(selector);
  });

  it("keeps an ssh key on one line, where it can be read back", () => {
    expect(declarations(".ob-key code")).toMatch(/white-space:\s*nowrap/);
    expect(declarations(".ob-key code")).toMatch(/overflow-x:\s*auto/);
  });

  /**
   * **The repository list scrolls inside its own box, and it did not.**
   *
   * Reported by the owner looking at an account with fifteen repositories:
   * the page grew instead, and the button that ends the step went off the
   * bottom of the window — so the only way to reach the control was to
   * scroll past everything it was about.
   *
   * A CSS rule, so a test is the only thing that can hold it: there is no
   * DOM in this suite and nothing in the component says *scroll*. The
   * height is asserted as present rather than as a number, because the
   * number is a design choice and the bound is the behaviour.
   */
  it("scrolls the repository list rather than the page", () => {
    expect(declarations(".ob-repos")).toMatch(/overflow-y:\s*auto/);
    expect(declarations(".ob-repos")).toMatch(/max-height:\s*\d/);
  });

  it("marks a refusal with the brick rule rather than a brick box", () => {
    expect(declarations(".ob-told")).toMatch(/border-left: 2px solid var\(--color-brick\)/);
  });

  it("lines the money up, digit under digit", () => {
    expect(declarations(".ob-receipt .amt")).toMatch(/font-variant-numeric:\s*tabular-nums/);
    expect(declarations(".ob-receipt .total b")).toMatch(/font-variant-numeric:\s*tabular-nums/);
  });

  it("keeps a device code big enough to read off a screen", () => {
    expect(declarations(".ob-code b")).toMatch(/letter-spacing/);
    expect(declarations(".ob-code b")).toMatch(/font-family: var\(--font-mono\)/);
  });

  it("stacks the two columns on a narrow screen", () => {
    expect(bare).toMatch(/@media \(max-width: 860px\) \{[\s\S]*?\.ob \{\s*flex-direction: column;/);
  });

  /** The one media variant in the restored set; a row of cards at 900px wide. */
  it("keeps the single-column fallback for the Discover grid", () => {
    expect(bare).toMatch(/@media \(max-width: 900px\) \{\s*\.offers \{ grid-template-columns: 1fr; \}/);
  });
});

/**
 * The declarations that carry the reported symptoms. A selector that exists
 * with the wrong body is the same bug reported a second time.
 */
describe("what those rules actually have to say", () => {
  it("keeps the Connect button on one line", () => {
    const act = declarations(".act");
    expect(act).toContain("white-space: nowrap");
    expect(act).toContain("flex: none");
  });

  it("draws Discover as two columns of rows rather than a stack", () => {
    expect(declarations(".offers")).toContain("grid-template-columns: 1fr 1fr");
    expect(declarations(".offers")).toContain("display: grid");
  });

  /** Why the descriptions had a line through them when the rules were gone. */
  it("strips the browser's decoration off the row's two sub-lines", () => {
    expect(declarations(".offer .tx s")).toContain("text-decoration: none");
  });

  /**
   * The two that carry the sign-in field's whole shape.
   *
   * Eight boxes that do not share the width are eight boxes that overflow
   * the card, and a box with no ring is a field with no cursor in it — the
   * boxes are the cursor, because the caret inside them is deliberately
   * transparent.
   */
  it("spreads the code field's boxes across the card and rings the one in use", () => {
    expect(declarations(".first .code")).toContain("display: flex");
    expect(declarations(".first .code .box")).toContain("flex: 1");
    expect(declarations(".first .code .box")).toContain("text-align: center");
    expect(declarations(".first .code .box:focus")).toContain("box-shadow: inset 0 0 0 1.5px");
  });

  /** Opacity rather than display, so a row does not reflow under the pointer. */
  it("hides the row's action without taking its space", () => {
    expect(declarations(".offer .act")).toContain("opacity: 0");
    expect(declarations(".offer:hover .act")).toContain("opacity: 1");
  });

  /**
   * **The divider on the cloud sign-in page, which was a word on its own.**
   *
   * The rules are `::before` and `::after`, so the selector existing proves
   * nothing: without `flex: 1` they are two zero-width boxes and the word
   * is still a word sitting at the left edge of the card. The owner
   * reported exactly that, looking at production.
   *
   * `content` cannot be read off `declarations` — the scanner at the head
   * of this file blanks every quoted string, which is the same reason
   * `[data-on="true"]` is checked against the raw sheet — so the empty
   * string is asserted there and the property here.
   */
  it("rules the cloud divider on both sides and centres the word between them", () => {
    const or = declarations(".ob-step .or");
    expect(or).toContain("display: flex");
    expect(or).toContain("align-items: center");
    // The label treatment the card's own divider uses, rather than a new
    // grey and a new size: `.first .or` is the same two tokens.
    expect(or).toContain("font-size: var(--text-meta)");
    expect(or).toContain("color: var(--color-mute)");

    const rule = declarations(".ob-step .or::before");
    expect(rule).toContain("content:");
    expect(css).toContain('content: ""');
    expect(rule).toContain("flex: 1");
    expect(rule).toContain("background: var(--color-line)");
  });

  /**
   * **And the address field under it, which had no field around it.**
   *
   * `you@company.com` was a placeholder on the panel: no surface, no
   * corners, nothing to say there was anything to type into. The treatment
   * asserted here is `.ob-step .fld`'s — the one every other step of the
   * flow types into — rather than a colour invented for this screen, which
   * is why the two are checked for the same surface.
   */
  it("gives the cloud address field the flow's own filled surface", () => {
    for (const sel of [".ob-step .in", ".ob-step .fld"]) {
      expect(declarations(sel), sel).toContain("background: var(--color-raise)");
      expect(declarations(sel), sel).toContain("border-radius: 14px");
      expect(declarations(sel), sel).toContain("min-height: 50px");
    }
    // The input fills the field rather than sitting in the corner of one.
    expect(declarations(".ob-step .in input")).toContain("flex: 1");
    // And the field says when the cursor is in it, the way `.fld` does.
    expect(declarations(".ob-step .in:focus-within")).toContain("box-shadow: inset 0 0 0 1.5px");
  });

  /**
   * **The tap target belongs to the buttons, not to the paragraphs.**
   *
   * `.first button.alt` already says this; `.ob-step` was giving every
   * `.alt` a 44px floor and a hover that lights the text, and the cloud
   * door is the one step that writes the class on a `<p>` — the terms line,
   * and the line naming the address a code went to. Both halves here,
   * because moving the declaration to the wrong selector passes a check for
   * either one alone.
   */
  it("keeps the tap target on the flow's alternatives and off its paragraphs", () => {
    expect(declarations(".ob-step .alt")).not.toContain("min-height");
    expect(declarations(".ob-step button.alt")).toContain("min-height: 44px");
    expect(declarations(".ob-step button.alt:hover")).toContain("color: var(--color-bone)");
  });
});

/**
 * The structural guards. Neither of these is about any one rule — they are the
 * two ways this file has broken while every other check stayed green.
 */
describe("the shape of the sheet", () => {
  /**
   * A previous break here left a rule unclosed. `tsc` does not read this file,
   * the unit suite does not read it, and `check-style` did not notice.
   */
  it("balances its braces", () => {
    expect(unbalanced).toBe(false);
  });

  /**
   * **`@layer components` nested inside `@layer components` is the trap.** It
   * parses, it builds, and every rule inside it quietly loses to anything of
   * equal specificity below. So each one has to open at depth zero.
   */
  it("opens every layer at the top level", () => {
    expect(nestedLayers).toEqual([]);
  });

  /**
   * And the restored rules sit inside that layer rather than beside it. A
   * declaration outside every layer beats a layered one — which is right for
   * the three native ones at the head of this file, and wrong for a component:
   * it would put these above the utilities that are meant to override them.
   */
  it("keeps the restored rules inside a layer", () => {
    const wanted = new Set(SCREENS.flatMap((s) => s.rules));
    const outside = rules
      .filter((r) => !r.layered && r.selectors.some((s) => wanted.has(s)))
      .map((r) => r.selectors.join(", "));
    expect(outside).toEqual([]);
  });
});

/**
 * The composer's edge, and the focus state it never had.
 *
 * **Two defects in one rule.** The card was separated from the page by
 * `--shadow-float` alone — a lift on a surface that is the same colour
 * underneath it, white on white in light — and it drew *nothing* on focus:
 * `focus:outline-none` on the textarea, no rule on the card, and a
 * `transition: box-shadow 220ms` that had been sitting on a property nothing
 * ever changed since the day it was written.
 *
 * Both halves are asserted here rather than left to the eye, because a
 * stylesheet is the one source in this app with no compiler behind it and the
 * focus ring is the half somebody can use the product for a year without
 * seeing.
 *
 * **And the edge is declared once.** `.mid .composer` used to restate the
 * shadow per theme, so the home and the conversation disagreed the moment one
 * of them was changed — the same mistake the comment beside it records about
 * the font size. The last test is what stops it being restated again, and it
 * is the one that fails if somebody "fixes" the home by giving it its own
 * shadow back.
 */
describe("the composer's edge", () => {
  const ring = (sel: string) => declarations(sel).replace(/\s+/g, " ").trim();

  it("separates the card from the page with a hairline rather than a lift", () => {
    const base = ring(".composer");
    expect(base).toContain("0 0 0 1px var(--color-line)");
    // The contact half of `--shadow-raise`, which is what the schedules
    // sheet's composer already draws — not `--shadow-float`.
    expect(base).toContain("0 2px 6px rgb(22 22 23 / 0.06)");
    expect(base).not.toContain("--shadow-float");
  });

  it("gives focus a visible state, the one every other field uses", () => {
    expect(defined.has(".composer:focus-within")).toBe(true);
    const focus = ring(".composer:focus-within");
    // `--color-line` → `--color-dim`: `.fld .box:focus-within`'s own move.
    expect(focus).toContain("0 0 0 1px var(--color-dim)");
    expect(focus).not.toContain("var(--color-line)");
  });

  /**
   * **Keyed on `:root:not([data-theme])`, which is the half with no quotes
   * in it.** The scanner above blanks quoted strings before it reads a
   * prelude, so `[data-theme="dark"]` arrives here as `[data-theme= ]` and
   * looking for the literal finds nothing — a test that would have passed
   * vacuously on `undefined?.declarations` if it used `.find` and never
   * checked the rule was there.
   */
  const darkRule = (sel: string) =>
    rules.find((r) => r.selectors.includes(`:root:not([data-theme]) ${sel}`));

  it("inverts the elevation on a dark ground and keeps the same ring", () => {
    const dark = darkRule(".composer");
    expect(dark).toBeDefined();
    expect(dark!.declarations).toContain("inset 0 1px 0 rgb(255 255 255 / 0.04)");
    expect(dark!.declarations).toContain("0 0 0 1px var(--color-line)");

    const darkFocus = darkRule(".composer:focus-within");
    expect(darkFocus).toBeDefined();
    expect(darkFocus!.declarations).toContain("0 0 0 1px var(--color-dim)");
    expect(darkFocus!.declarations).not.toContain("var(--color-line)");
  });

  /**
   * **The theme with no attribute is the dark one**, and it has to be named
   * beside it. `:root:not([data-theme])` is how the rest of this sheet says
   * "dark by default"; a rule that lists only `[data-theme="dark"]` leaves
   * every first-run window drawing the light edge on a dark ground.
   */
  it("says both halves of dark — the attribute and its absence", () => {
    for (const sel of [".composer", ".composer:focus-within"]) {
      const rule = darkRule(sel);
      expect(rule).toBeDefined();
      expect(rule!.selectors.some((s) => /^:root\[data-theme=\s*\] /.test(s))).toBe(true);
    }
  });

  it("carries the edge in one place, so the home and the conversation agree", () => {
    const restated = rules
      .filter((r) => r.selectors.some((s) => /(^|\s)\.mid\s+\.composer$/.test(s)))
      .filter((r) => /box-shadow/.test(r.declarations))
      .map((r) => r.selectors.join(", "));
    expect(restated).toEqual([]);
  });
});
