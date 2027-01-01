/**
 * The states this build can be driven into, and how.
 *
 *   import { SHOTS, fresh, attach } from "./states.mjs";
 *
 * **One table, two readers.** It began inside `shoot-app.mjs`, which
 * photographs each state; `assert-design.mjs` now walks the same states and
 * checks the rules the design states in writing. Two tables would drift, and
 * the one that drifted would be the one nobody was looking at.
 *
 * **A state this build cannot reach is the finding.** `skip` records why in
 * the index rather than quietly shooting the nearest screen, because a
 * reconciliation whose gaps are invisible is a reconciliation of the states
 * that happened to work.
 */
import { readFileSync } from "node:fs";

export const PROTO = new URL("../../.firetower/reconcile/proto", import.meta.url).pathname;
const APP = process.env.APP ?? "http://localhost:5273";
const HERE = process.env.HERE ?? "http://localhost:4401";

export const REGISTRY = JSON.stringify([
  { url: HERE, serverId: "o_1", org: "Acme", user: "kevin", token: "tok", addedAt: "2026-09-21T09:00:00Z" },
  { url: "http://localhost:4499", serverId: "o_2", org: "Apex", user: "kp", token: "tok", addedAt: "2026-09-22T09:00:00Z" },
]);

/** Set once by whoever opened Chrome; the table itself opens nothing. */
let browser = null;
export function attach(b) {
  browser = b;
}

/** A page per state: `theme.ts` writes the attribute at import, so a theme is a reload. */
export async function fresh(theme, { servers = REGISTRY, scene = "default", at = null, seed = null } = {}) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 824 }, deviceScaleFactor: 2 });
  page.on("pageerror", (e) => console.log("    pageerror:", String(e).slice(0, 160)));
  await page.request.post(`${HERE}/__reset?scene=${scene}`);
  if (at) {
    /* Pin the clock before any module runs, so `greeting()` reads the hour
       the state is named for. Only `Date.now` and the no-argument
       constructor move; everything that parses an ISO string still works. */
    await page.addInitScript((iso) => {
      const fixed = new Date(iso).getTime();
      const Real = Date;
      // @ts-expect-error — the harness is replacing the global on purpose.
      window.Date = class extends Real {
        constructor(...args) {
          super(...(args.length ? args : [fixed]));
        }
        static now() {
          return fixed;
        }
      };
    }, at);
  }
  await page.addInitScript(
    ([registry, choice, held]) => {
      if (registry) window.localStorage.setItem("firetower.servers", registry);
      else window.localStorage.removeItem("firetower.servers");
      window.localStorage.setItem("firetower.current", "o_1");
      window.localStorage.setItem("firetower.theme", choice);
      window.localStorage.removeItem("firetower.panel");
      /* A state that *is* a preference — the panel grouped by repository —
         has to be able to say so before the first render. */
      for (const [k, v] of Object.entries(held ?? {})) window.localStorage.setItem(k, v);
    },
    [servers, theme, seed],
  );
  return page;
}

const at = (page, path, wait = 1100) =>
  page.goto(`${APP}/#${path}`, { waitUntil: "networkidle" }).then(() => page.waitForTimeout(wait));
const byTitle = (page, t) => page.locator(`[title="${t}"]`).first();
const pause = (page, ms = 500) => page.waitForTimeout(ms);

/**
 * Press a task's *Start* and land where it takes you.
 *
 * The row is found by its title and the button inside it — `getByRole` over
 * the whole page would find the first *Start* on it, which is a different
 * task's.
 */
async function fromTask(page, title) {
  await at(page, "/tasks", 1500);
  await page.locator("div.r").filter({ hasText: title }).first().getByRole("button", { name: "Start" }).click();
  await pause(page, 1600);
}

/** The inspector's tabs are buttons in its header strip. */
async function inspectorTab(page, label) {
  await at(page, "/sessions/s_1", 1800);
  await page.getByRole("tab", { name: new RegExp(`^${label}`) }).first().click();
}

/** Open a file from the inspector's tree, as a preview or kept. */
async function openFile(page, { keep, named = "quota.rs", under = "src" } = {}) {
  await inspectorTab(page, "Files");
  await pause(page, 900);
  /* The tree is lazy: a folder has to be opened before its files exist. */
  await page.locator("aside button", { hasText: under }).first().click();
  await pause(page, 700);
  const row = page.locator("aside button", { hasText: named }).first();
  if (keep) await row.dblclick();
  else await row.click();
  await pause(page, 1200);
}

/** Add a machine, type an address, and probe it. */
async function probeMachine(page, settle) {
  await at(page, "/configuration/machines", 1400);
  await page.getByRole("button", { name: /Add a machine/ }).first().click();
  await pause(page, 500);
  await page.getByPlaceholder("192.0.2.10").fill("10.4.0.22");
  await page.getByRole("button", { name: /Add it|Reaching it/ }).first().click();
  await pause(page, settle);
}

/** Press the microphone in a workspace. */
async function dictate(page) {
  await at(page, "/sessions/s_1", 1800);
  await page.locator('[title^="Dictate"]').first().click();
  await pause(page, 1000);
}

/**
 * The first-run flow: type an address and submit it.
 *
 * **Enter, not the button** — and the button is *Continue* (`Connect.tsx`),
 * which is worth saying because this comment used to claim it pressed
 * *Connect*. Nothing here ever named that button, so the prose was the only
 * trace of the old label left in the file; #381 was filed against the two
 * `/^Connect$/` handles below on the strength of it, and those are the git
 * host screen's, where *Connect* is still what the application draws.
 */
async function address(page, typed, settle) {
  await page.goto(`${APP}/#/`, { waitUntil: "domcontentloaded" });
  await page.waitForTimeout(700);
  const box = page.getByPlaceholder("ft-e1.tail9c2b.ts.net");
  await box.fill(typed);
  await page.keyboard.press("Enter");
  await page.waitForTimeout(settle);
}

/* ── The table ────────────────────────────────────────────────────────────
   id: the prototype's own, from `shoot-proto.mjs`.
   go: drives a fresh page into the state. scene/servers set up the mock.   */
export const SHOTS = [
  /* Starting work.

     The home's six states. The greeting comes off the machine's clock, so
     the two greeting tiles are driven by moving the clock rather than by a
     prop — which is also the only way to check that the boundaries are where
     `greeting()` says they are. */
  { id: "starting-work__home-waiting-and-artifacts", scene: "waiting", go: (p) => at(p, "/") },
  { id: "starting-work__home-nothing-waiting", scene: "calm", go: (p) => at(p, "/") },
  { id: "starting-work__home-no-artifacts-yet", scene: "no-artifacts", go: (p) => at(p, "/") },
  { id: "starting-work__home-neither", scene: "bare", go: (p) => at(p, "/") },
  { id: "starting-work__home-good-morning", scene: "waiting", at: "2026-11-07T09:30:00", go: (p) => at(p, "/") },
  { id: "starting-work__home-good-evening", scene: "waiting", at: "2026-11-07T21:30:00", go: (p) => at(p, "/") },
  /* **Recent agents**, the one section that replaced three. Two rows of
     chips clipped off a measurement, so the three states worth driving are
     the one that spills, the one that does not, and the long name that is
     what breaks a row of chips in the first place. Forty is where the
     ember count is taken. */
  { id: "starting-work__recent-agents-two-lines", scene: "waiting", go: (p) => at(p, "/") },
  { id: "starting-work__recent-agents-one-row", scene: "ws-few", go: (p) => at(p, "/") },
  { id: "starting-work__recent-agents-a-long-name", scene: "longname", go: (p) => at(p, "/") },
  { id: "starting-work__recent-agents-forty", scene: "ws-many", go: (p) => at(p, "/", 1600) },
  {
    /* Expanded. *View all* opens the row in place — the version that opened
       the workspaces panel instead was withdrawn, because the panel is
       usually already pinned and the press would have done nothing. */
    id: "starting-work__recent-agents-expanded",
    scene: "ws-many",
    go: async (p) => {
      await at(p, "/", 1600);
      await p.locator(".sect", { hasText: "Recent agents" }).locator(".all").click();
      await pause(p, 600);
    },
  },
  /* The four states proposition C was chosen against. The panel's argument
     is entirely about what it does at forty rows. */
  { id: "starting-work__panel-forty-workspaces", scene: "ws-many", go: (p) => at(p, "/", 1600) },
  {
    id: "starting-work__panel-grouped-by-repository",
    scene: "ws-many",
    seed: { "firetower.workspaces-by": "repo" },
    go: (p) => at(p, "/", 1600),
  },
  { id: "starting-work__panel-nothing-running", scene: "ws-none", go: (p) => at(p, "/", 1400) },
  /* **Who can access it** — the sharing card, and the directory picker inside
     it. Never driven before, which is half of why a card painted with the
     recessed fill was reported three times and reported closed twice: the
     rule that would have caught it only ever ran on screens this sheet drives,
     and this was not one of them. */
  {
    /* The toolbar control's `title` carries the path, so it is matched by its
       `aria-label` — which is the stable half of what it says. */
    id: "in-a-workspace__who-can-access-it",
    go: async (p) => {
      await at(p, "/sessions/s_1", 1800);
      await p.getByRole("button", { name: "Who can access it" }).first().click();
      await pause(p, 800);
    },
  },
  { id: "starting-work__tasks-has-work", go: (p) => at(p, "/tasks") },
  /* **The seeded home** — proposition 5. Driven through the task's own Start,
     because what is being checked is that the seed survives the navigation:
     `consumeSeed` was read once and cleared as it read, and one press counts
     two reads. A state that set the seed directly would not have found it. */
  { id: "starting-work__seeded-home", go: (p) => fromTask(p, "Quota meter rounds the wrong way at 99.5%") },
  {
    id: "starting-work__seeded-home-no-repository",
    go: (p) => fromTask(p, "Decide whether we keep the v1 embed"),
  },
  { id: "starting-work__tasks-nothing-open", scene: "no-tasks", go: (p) => at(p, "/tasks") },
  { id: "starting-work__tasks-not-connected", scene: "no-trackers", go: (p) => at(p, "/tasks") },
  {
    id: "starting-work__agent-model-effort",
    go: async (p) => {
      await at(p, "/");
      await p.locator(".composer .control").first().click();
      await pause(p);
    },
  },
  {
    id: "starting-work__which-repository",
    go: async (p) => {
      await at(p, "/");
      await byTitle(p, "Which repositories this workspace checks out").click();
      await pause(p);
    },
  },
  {
    id: "starting-work__which-machine",
    go: async (p) => {
      await at(p, "/");
      await byTitle(p, "Where it runs").click();
      await pause(p);
    },
  },
  {
    id: "starting-work__which-profile",
    go: async (p) => {
      await at(p, "/");
      await byTitle(p, "Which profile the agent wears").click();
      await pause(p);
    },
  },

  /* In a workspace */
  /* The `team` scene, because the Overview's team rail is half of what this
     screen is and every other scene leaves the workspace solo. */
  { id: "in-a-workspace__conversation", scene: "team", go: (p) => at(p, "/sessions/s_1", 2200) },
  /* A child that failed. `OverviewTab` has always drawn it and nothing here
     could reach the state, so the mark was never photographed. */
  { id: "in-a-workspace__the-team-a-child-failed", scene: "team-failed", go: (p) => at(p, "/sessions/s_1", 2200) },
  { id: "in-a-workspace__a-file", go: (p) => openFile(p, { keep: true }) },
  /* **The drawing's diff panel, which this build no longer has.** The Diff
     tab was removed — the owner asked for it — so there is no Diff in the
     inspector's strip to click and nothing behind this state. A changed file
     in the transcript opens the file instead, which is
     `in-a-workspace__a-file` above and not a picture of this one.

     `skip` rather than deleted, which is the rule this table follows and the
     same call the three Ship states below make: `shoot-app.mjs` checks every
     prototype state is here exactly once, so deleting a row fails the run
     outright — and even without that check, a reconciliation that quietly
     stopped listing a state would report a build and a drawing that agree.
     The index prints a skipped row as *not reachable yet*, which reads as a
     promise this one is not making; `docs/redesign-reconciliation.md` under
     *In a workspace* carries what actually happened. */
  { id: "in-a-workspace__a-diff", skip: "the Diff tab has been removed from the inspector; the drawing still has it" },
  {
    id: "in-a-workspace__preview",
    go: async (p) => {
      await at(p, "/sessions/s_1", 1800);
      await byTitle(p, "Preview a port").click();
      await pause(p, 600);
      /* The suggestions come off the conversation; the field is always there
         and defaults to 3000, which is what the drawing previews. */
      await p.getByRole("button", { name: "Open" }).first().click();
      await pause(p, 1800);
    },
  },
  { id: "in-a-workspace__a-picture", go: (p) => openFile(p, { keep: true, named: "shot.png", under: "docs" }) },
  {
    id: "in-a-workspace__noting-code",
    go: async (p) => {
      await openFile(p, { keep: true });
      /* Headless Chromium produces no selection from a synthetic drag, so the
         range is made programmatically and the `mouseup` React's delegated
         listener hears is dispatched by hand. */
      await p.evaluate(() => {
        const cells = document.querySelectorAll("table td:last-child");
        const line = cells[Math.min(12, cells.length - 1)];
        if (!line) return;
        const r = document.createRange();
        r.selectNodeContents(line);
        const sel = window.getSelection();
        sel?.removeAllRanges();
        sel?.addRange(r);
      });
      await p.locator("table").first().dispatchEvent("mouseup");
      await pause(p, 900);
    },
  },
  { id: "in-a-workspace__notes-kept", skip: "a kept note follows sending the note above, which posts a turn to the agent" },
  {
    id: "in-a-workspace__terminal",
    go: async (p) => {
      await at(p, "/sessions/s_1", 1800);
      await p.keyboard.press("Meta+j");
      await pause(p, 900);
    },
  },
  {
    id: "in-a-workspace__find-in-the-conversation",
    go: async (p) => {
      await at(p, "/sessions/s_1", 1800);
      await p.keyboard.press("Meta+f");
      await pause(p, 700);
    },
  },
  {
    id: "in-a-workspace__right-click-a-file",
    go: async (p) => {
      await at(p, "/sessions/s_1", 1800);
      await openFile(p, { keep: true });
      await p.locator("aside button", { hasText: "quota.rs" }).first().click({ button: "right" });
      await pause(p, 600);
    },
  },
  {
    id: "in-a-workspace__another-agent-here",
    go: async (p) => {
      await at(p, "/sessions/s_1", 1800);
      await byTitle(p, "Another agent here").click();
      await pause(p, 700);
    },
  },
  {
    id: "in-a-workspace__repositories-here",
    go: async (p) => {
      await at(p, "/sessions/s_1", 1800);
      await byTitle(p, "Repositories in this workspace").click();
      await pause(p, 700);
    },
  },
  /* **The drawing's three Ship states, which this build can no longer be
     driven into.** The tab has been removed — the owner asked for it — so
     there is no Ship in the inspector's strip to click and the three states
     below have no screen behind them. They stay here as `skip` rather than
     being deleted, which is this table's whole rule: the drawing still draws
     them, and a reconciliation that quietly stopped listing them would report
     a build and a drawing that agree. `scripts/check-hook-delta.mjs` carries
     the removal itself; these are the three pictures it costs.

     The mock's `one-repo` and `merged` scenes are left in `mock-server.mjs`:
     they are what the drawing's single-repository and merged Ship were posed
     against, and putting the tab back means posing them again. */
  { id: "in-a-workspace__ship-uncommitted", skip: "the Ship tab has been removed from the inspector; the drawing still has it" },
  { id: "in-a-workspace__ship-two-repositories", skip: "as above — no Ship tab to open" },
  { id: "in-a-workspace__ship-merged", skip: "as above — no Ship tab to open" },
  {
    id: "in-a-workspace__which-skills",
    go: async (p) => {
      await at(p, "/sessions/s_1", 1800);
      await byTitle(p, "Which skills this agent is reading").click();
      await pause(p, 700);
    },
  },

  /* Artifacts and skills */
  { id: "artifacts-and-skills__artifacts-the-library", go: (p) => at(p, "/artifacts", 1600) },
  {
    id: "artifacts-and-skills__reading-one",
    /* **Either look, because the library picks one and the harness is not
       the machine it picks for.** `.art` is the grid's poster and `.ar` is
       the list's row; `ArtifactsPage` defaults to `posters ? "grid" : "list"`
       until somebody chooses, and in a browser driven by the mock nothing
       expects a poster — so the library draws rows and `.art` matched
       nothing at all. What this state is of is the *reader*, not the way in,
       so it takes whichever the library drew rather than forcing a view. */
    go: async (p) => {
      await at(p, "/artifacts", 1600);
      await p.locator(".art, .ar").first().click();
      await pause(p, 1400);
    },
  },
  { id: "artifacts-and-skills__writing-a-note-on-one", skip: "annotating an artifact needs a selection inside the viewer frame" },
  { id: "artifacts-and-skills__notes-kept", skip: "as above — the kept note follows the selection" },
  { id: "artifacts-and-skills__skills", go: (p) => at(p, "/configuration/skills", 1400) },
  {
    id: "artifacts-and-skills__one-skill",
    go: async (p) => {
      await at(p, "/configuration/skills", 1400);
      /* Not the first row — that is the held one, which is its own state. */
      await p.locator(".sk", { hasText: "pr-screenshots" }).first().click();
      await pause(p, 1100);
    },
  },
  {
    id: "artifacts-and-skills__a-new-version",
    /* **The held one**, which is `deploy-runbook` and not `pr-screenshots`.
       This opened a skill nobody had dropped a version on and then clicked
       Versions, which draws the note about who takes the next one — a real
       screen, and not the one the drawing names. The state the drawing shows
       is the review that replaces the tabs when a folder has arrived. */
    go: async (p) => {
      await at(p, "/configuration/skills", 1400);
      await p.locator(".sk", { hasText: "deploy-runbook" }).first().click();
      await pause(p, 1100);
    },
  },
  {
    id: "artifacts-and-skills__create-with-ai",
    go: async (p) => {
      await at(p, "/configuration/skills", 1400);
      await p.getByRole("button", { name: /Add a skill/ }).first().click();
      await pause(p, 400);
      await p.getByText("Create with AI").click();
      await pause(p, 1100);
    },
  },
  {
    id: "artifacts-and-skills__held-for-review",
    go: async (p) => {
      /* The build lands a held skill on the gallery rather than at the end of
         a create flow — criterion 43's "both create flows land in the
         held-for-review state". This is that card. */
      /* The held skill, opened — what an agent wrote and is waiting on. */
      await at(p, "/configuration/skills", 1400);
      await p.locator(".sk", { hasText: "deploy-runbook" }).first().click();
      await pause(p, 1100);
    },
  },
  {
    id: "artifacts-and-skills__upload-a-folder",
    go: async (p) => {
      await at(p, "/configuration/skills", 1400);
      await p.getByRole("button", { name: "Add a skill" }).click();
      await pause(p, 400);
      await p.getByText("Upload a folder").click();
      await pause(p, 900);
    },
  },

  /* Agent profiles and agents */
  { id: "agent-profiles-and-agents__profiles", go: (p) => at(p, "/configuration/roles", 1400) },
  {
    id: "agent-profiles-and-agents__one-profile",
    go: async (p) => {
      await at(p, "/configuration/roles", 1400);
      await p.getByText("Reviewer", { exact: true }).first().click();
      await pause(p, 900);
    },
  },
  {
    id: "agent-profiles-and-agents__new-profile",
    go: async (p) => {
      await at(p, "/configuration/roles", 1400);
      await p.getByRole("button", { name: /New profile/ }).first().click();
      await pause(p, 400);
      await p.getByText("Write it myself").click();
      await pause(p, 900);
    },
  },
  {
    id: "agent-profiles-and-agents__read-only-profile",
    go: async (p) => {
      /* `Triager` is the one in a directory this person may read and not
         write — criterion 39's case. */
      await at(p, "/configuration/roles", 1400);
      await p.getByText("Triager", { exact: true }).first().click();
      await pause(p, 900);
    },
  },
  { id: "agent-profiles-and-agents__what-it-may-reach", skip: "the scope sheet opens from a profile being edited; the mock's roles are read-only to this user" },
  { id: "agent-profiles-and-agents__agents", go: (p) => at(p, "/configuration/agents", 1400) },

  /* Sources */
  { id: "sources__repositories", go: (p) => at(p, "/configuration/repositories", 1400) },
  { id: "sources__git-hosts", go: (p) => at(p, "/configuration/git-hosts", 1400) },
  {
    id: "sources__connect-choose-a-way",
    go: async (p) => {
      await at(p, "/configuration/git-hosts", 1400);
      await p.getByRole("button", { name: /Add a host/ }).first().click();
      await pause(p, 700);
    },
  },
  {
    id: "sources__connect-device-code",
    go: async (p) => {
      await at(p, "/configuration/git-hosts", 1400);
      await p.getByRole("button", { name: /^Connect$/ }).first().click();
      await pause(p, 1200);
    },
  },
  /**
   * **There is no button that chooses the token, and there never was.**
   *
   * `useConnect` branches on `host.auth === "token"` and asks inline; the
   * device code takes over the screen. So the way in is *which host's*
   * Connect you press, not a second press after it — and the handle here
   * was `/token|paste/i`, which matches nothing on the page. It cost the
   * sweep thirty seconds a theme and photographed the device-code modal,
   * which is the state above.
   *
   * It cannot be pressed on the right host either, because `mock-server.mjs`
   * leaves `auth` off its git hosts altogether — one of four fields
   * `ProviderStatus` requires and the mock does not send (`appPage`, `auth`,
   * `baseUrl`, `tokenPage`), and its `authModes` say `deviceCode` where the
   * contract's enum is `device`. `host.auth` is therefore `undefined` for
   * every host the mock serves, the token branch is unreachable, and this is
   * the gap recorded rather than the nearest screen shot in its place.
   */
  { id: "sources__connect-paste-a-token", skip: "the token field opens on a host whose `auth` is `token`; the mock omits `auth` from every git host, so only the device-code branch can be reached" },
  { id: "sources__connect-connected", scene: "host-connected", go: (p) => at(p, "/configuration/git-hosts", 1600) },
  { id: "sources__machines", go: (p) => at(p, "/configuration/machines", 1400) },
  {
    id: "sources__add-a-machine",
    go: async (p) => {
      await at(p, "/configuration/machines", 1400);
      await p.getByRole("button", { name: /Add a machine/ }).first().click();
      await pause(p, 700);
    },
  },
  { id: "sources__add-a-machine-probing", scene: "probe-slow", go: (p) => probeMachine(p, 1200) },
  { id: "sources__add-a-machine-no-answer", scene: "probe-fails", go: (p) => probeMachine(p, 2500) },
  { id: "sources__add-a-machine-reached-it", go: (p) => probeMachine(p, 2500) },
  { id: "sources__trackers", go: (p) => at(p, "/configuration/trackers", 1400) },

  /* Settings */
  { id: "settings__people", go: (p) => at(p, "/configuration/people", 1400) },
  { id: "settings__teams", go: (p) => at(p, "/configuration/teams", 1400) },
  { id: "settings__directories", go: (p) => at(p, "/configuration/directories", 1400) },
  { id: "settings__vault", go: (p) => at(p, "/configuration/vault", 1400) },
  { id: "settings__this-firetower", go: (p) => at(p, "/configuration/server", 1400) },
  {
    id: "settings__who-can-access",
    go: async (p) => {
      await at(p, "/configuration/directories", 1400);
      await p.locator("button", { hasText: "Platform" }).first().click();
      await pause(p, 900);
    },
  },
  { id: "settings__where-it-lives", skip: "the \u201cwhere it lives\u201d sheet is opened from a skill or a secret being filed, not from Directories" },
  {
    id: "settings__new-directory",
    go: async (p) => {
      await at(p, "/configuration/directories", 1400);
      await p.getByRole("button", { name: /New directory/ }).first().click();
      await pause(p, 700);
    },
  },
  { id: "settings__account", go: (p) => at(p, "/account", 1400) },
  { id: "settings__account-password-held", scene: "locked", go: (p) => at(p, "/account", 1400) },
  { id: "settings__updates-what-is-running", go: (p) => at(p, "/updates", 1600) },
  {
    id: "settings__updates-what-it-will-write",
    go: async (p) => {
      await at(p, "/updates", 1600);
      await p.getByRole("button", { name: /^Upgrade to/ }).first().click();
      await pause(p, 1200);
    },
  },
  { id: "settings__updates-upgrading", scene: "upgrading", go: (p) => at(p, "/updates", 1800) },

  /* Every list, in all five states */
  { id: "every-list-in-all-five-states__has-things", go: (p) => at(p, "/configuration/repositories", 1400) },
  /* **`no-hosts`, not `no-repos`.** The prototype's *Empty* is the page body
     with nothing in it and one action; `no-repos` leaves GitHub connected, so
     the app drew the *section* note instead — the same screen, one rung down,
     against a reference tile of a different state. Nothing registered is the
     state the drawing is of. */
  { id: "every-list-in-all-five-states__empty", scene: "no-hosts", go: (p) => at(p, "/configuration/repositories", 1400) },
  {
    id: "every-list-in-all-five-states__slow",
    scene: "slow-repos",
    go: async (p) => {
      /* `networkidle` never settles while the list is hanging, which is the
         point of the state. */
      await p.goto(`${APP}/#/configuration/repositories`, { waitUntil: "domcontentloaded" });
      await pause(p, 2600);
    },
  },
  { id: "every-list-in-all-five-states__refused", scene: "repos-error", go: (p) => at(p, "/configuration/repositories", 1400) },
  { id: "every-list-in-all-five-states__not-allowed", scene: "repos-denied", go: (p) => at(p, "/configuration/repositories", 1400) },
  {
    id: "every-list-in-all-five-states__server-dark",
    servers: JSON.stringify([{ url: "http://localhost:4499", serverId: "o_1", org: "Acme", user: "kevin", token: "tok", addedAt: "2026-09-21T09:00:00Z" }]),
    go: (p) => at(p, "/configuration/repositories", 2200),
  },

  /* Getting in, and being held at the door */
  { id: "getting-in-and-being-held-at-the-door__the-address", servers: "", go: (p) => at(p, "/", 900) },
  {
    id: "getting-in-and-being-held-at-the-door__looking-for-it",
    servers: "",
    /* An address that neither answers nor refuses, so the looking frame holds. */
    go: (p) => address(p, "10.255.255.1", 900),
  },
  { id: "getting-in-and-being-held-at-the-door__no-answer", servers: "", go: (p) => address(p, "localhost:4499", 4000) },
  { id: "getting-in-and-being-held-at-the-door__not-a-firetower", servers: "", go: (p) => address(p, APP.replace(/^https?:\/\//, ""), 4000) },
  { id: "getting-in-and-being-held-at-the-door__who-are-you-here", servers: "", go: (p) => address(p, HERE.replace(/^https?:\/\//, ""), 3000) },
  {
    id: "getting-in-and-being-held-at-the-door__replace-this-password",
    servers: "",
    scene: "locked",
    go: async (p) => {
      await address(p, HERE.replace(/^https?:\/\//, ""), 3000);
      await p.getByPlaceholder("Username").fill("kevin");
      await p.getByPlaceholder("Password").fill("temporary");
      await p.keyboard.press("Enter");
      await pause(p, 2200);
    },
  },
  { id: "getting-in-and-being-held-at-the-door__name-this-firetower", scene: "needs-setup", go: (p) => at(p, "/setup", 1400) },
  { id: "getting-in-and-being-held-at-the-door__set-up", scene: "setup-done", go: (p) => at(p, "/setup", 1400) },
  { id: "getting-in-and-being-held-at-the-door__held-password-reset", scene: "locked", go: (p) => at(p, "/", 1400) },
  { id: "getting-in-and-being-held-at-the-door__held-mid-setup", scene: "needs-setup", go: (p) => at(p, "/", 1400) },

  /* Over any screen */
  {
    id: "over-any-screen__k-the-palette",
    go: async (p) => {
      await at(p, "/");
      await p.keyboard.press("Meta+k");
      await pause(p, 700);
    },
  },
  {
    id: "over-any-screen__p-go-to-a-file",
    /* **With something typed.** It opened the sheet and photographed it
       empty, which is a state the drawing does not draw — the drawing has
       `quota` in it and five of a hundred and forty-eight files listed. An
       empty sheet cannot be compared against a full one, so the shot settled
       nothing either way. */
    go: async (p) => {
      await at(p, "/sessions/s_1", 1800);
      await p.keyboard.press("Meta+p");
      await pause(p, 700);
      await p.keyboard.type("quota", { delay: 40 });
      await pause(p, 900);
    },
  },
  {
    id: "over-any-screen__before-something-is-undone",
    go: async (p) => {
      /* Any confirmation draws the same dialog; the vault's remove is the
         one this mock can reach without a workspace somebody may end. */
      await at(p, "/configuration/vault", 1400);
      await p.locator(".r").first().hover();
      await pause(p, 200);
      await p.getByRole("button", { name: "Remove" }).first().click();
      await pause(p, 700);
    },
  },
  { id: "over-any-screen__a-usage-limit-is-reached", scene: "limit-hit", go: (p) => at(p, "/sessions/s_1", 2000) },
  {
    id: "over-any-screen__what-happens-on-a-limit",
    go: async (p) => {
      await at(p, "/sessions/s_1", 1800);
      await p.getByText("on limit", { exact: false }).first().click();
      await pause(p, 700);
    },
  },
  { id: "over-any-screen__a-screen-that-threw", scene: "throws", go: (p) => at(p, "/configuration/skills", 1600) },
  {
    id: "over-any-screen__switch-firetower",
    go: async (p) => {
      await at(p, "/");
      await p.getByRole("button", { name: "You, and which Firetower you are in" }).click();
      await pause(p, 400);
      await p.getByText("Switch Firetower").first().click();
      await pause(p, 500);
    },
  },
  {
    id: "over-any-screen__the-profile-menu",
    go: async (p) => {
      await at(p, "/");
      await p.getByRole("button", { name: "You, and which Firetower you are in" }).click();
      await pause(p, 500);
    },
  },
  { id: "over-any-screen__dictation-blocked", skip: "a microphone permission answer Chrome will not fake in a headless context" },
  { id: "over-any-screen__dictation-key-refused", scene: "voice-rejected", go: (p) => dictate(p) },
  { id: "over-any-screen__dictation-no-key", scene: "voice-unset", go: (p) => dictate(p) },
  { id: "over-any-screen__dictation-server-too-old", skip: "needs a server under the voice minimum; the mock is at MIN_SERVER by design" },
  {
    id: "over-any-screen__dictation-set-the-key",
    scene: "voice-unset",
    go: async (p) => {
      await dictate(p);
      await p.getByRole("button", { name: /add|set|key/i }).first().click().catch(() => {});
      await pause(p, 700);
    },
  },
];
