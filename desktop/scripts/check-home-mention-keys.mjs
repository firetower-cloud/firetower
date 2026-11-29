/**
 * The home composer's `@` list against the page's own `⌘⏎`, pressed for real.
 *
 * `mention.test.tsx` covers what the list holds and `start-composer.test.ts`
 * what a pick writes. Neither could have caught the defect this exists for,
 * and no test in `pnpm test` could: the desktop suite is `renderToStaticMarkup`
 * and pure functions, so nothing in it dispatches an event, and the bug was
 * entirely in the *dispatch*.
 *
 * What went wrong. `⌘⏎` starts a workspace from anywhere on this page, on a
 * listener attached to `window`. The composer's own `onKeyDown` runs first —
 * React's listener sits on the root container, below `window` — and it
 * accepted the highlighted mention. A keydown is a discrete event, so React
 * flushed that update synchronously, inside the same native dispatch; the
 * effect holding the window listener had no dependency array, so it tore
 * itself down and re-registered; and the still-bubbling event was then
 * received by a *new* closure, over a `panel` that accepting the mention had
 * just turned false. One keystroke picked the row and created the session.
 *
 * The shape of the proof is the pair below, and it is why this file drives two
 * queries rather than one:
 *
 *   `@pri`   — rows, so Enter accepts, so there is a re-render.  Started. Bug.
 *   `@zzqq`  — no rows, so nothing accepts, so there is no re-render, and the
 *              old guard held.  Not started.
 *
 * A fix that only reads better has to make the first case behave like the
 * second. Both are asserted here, with the closed-list case beside them so
 * that suppressing the shortcut cannot quietly become removing it.
 *
 * Exits non-zero if any assertion fails, so it can be run as a check.
 *
 *   node scripts/mock-server.mjs 4487 &
 *   pnpm dev --port 5377 --strictPort &
 *   API=http://localhost:4487 APP=http://localhost:5377 \
 *     node scripts/check-home-mention-keys.mjs
 */
import { chromium } from "playwright-core";

const API = process.env.API ?? "http://localhost:4487";
const APP = process.env.APP ?? "http://localhost:5377";

const REGISTRY = JSON.stringify([
  { url: API, serverId: "o_1", org: "Acme", user: "kevin", token: "tok", addedAt: "2026-11-01T09:00:00Z" },
]);

let failed = 0;
function ok(what, got, want) {
  const same = JSON.stringify(got) === JSON.stringify(want);
  if (!same) failed++;
  console.log(`  ${same ? "ok  " : "FAIL"}  ${what}${same ? "" : `\n          got  ${JSON.stringify(got)}\n          want ${JSON.stringify(want)}`}`);
}

const browser = await chromium.launch({ channel: "chrome" });
const page = await browser.newPage({ viewport: { width: 1280, height: 900 }, colorScheme: "dark" });
page.on("pageerror", (e) => console.log("pageerror:", String(e).slice(0, 200)));
await page.addInitScript(([r]) => {
  window.localStorage.setItem("firetower.servers", r);
  window.localStorage.setItem("firetower.scope", "o_1");
}, [REGISTRY]);

/* Two things the mock cannot answer, supplied here rather than in it: an
   account this client counts as usable — `usable()` wants `connected` and the
   mock says `ready` — and the create itself, which it does not serve. Without
   the first, `go()` returns before it asks for anything and every case below
   would pass by doing nothing. */
await page.route(`${API}/api/v1/agent-accounts`, async (route) => {
  const answer = await route.fetch();
  await route.fulfill({ json: (await answer.json()).map((a) => ({ ...a, state: "connected" })) });
});
let started = [];
await page.route(`${API}/api/v1/sessions`, async (route) => {
  if (route.request().method() !== "POST") return route.continue();
  started.push(JSON.parse(route.request().postData() ?? "{}"));
  await route.fulfill({ json: { id: "s_started", workspaceId: "w_started" } });
});

const list = page.locator("#composer-suggestions");
const box = () => page.getByPlaceholder("Start something new…");
/* A failure here is the composer having gone with the page, which is exactly
   what the regression did — so it is reported as a wrong value rather than
   thrown, and the rest of the run still prints. */
const draft = () => box().inputValue({ timeout: 2000 }).catch(() => "<the composer is gone>");

/**
 * Back to the home with an empty composer, and nothing started yet.
 *
 * Reloaded rather than navigated: the router is hash-based, so a `goto` to
 * the hash already in the address bar leaves the page — and the draft in it —
 * exactly where it was, and the next block types onto the end of the last
 * one's sentence.
 */
async function home() {
  started = [];
  await page.goto(`${APP}/#/`);
  await page.reload({ waitUntil: "networkidle" });
  await page.waitForTimeout(1600);
  await box().click();
}

console.log("\n  ⌘⏎ while the `@` list is open");

await home();
await page.keyboard.type("Make it match @pri");
await page.waitForTimeout(800);
ok("the list is open on a query that matches", await list.count(), 1);
await page.keyboard.press("Meta+Enter");
await page.waitForTimeout(900);
/* The regression. This started a workspace and navigated away from the home. */
ok("nothing is started", started.length, 0);
ok("the home is still on screen", await page.evaluate(() => location.hash), "#/");
ok("the list is still open", await list.count(), 1);
ok("the draft is untouched", await draft(), "Make it match @pri");

/* The other half of the pair, which passed even before the fix: with no rows
   there is nothing to accept, so there was no re-render to outrun the guard.
   It is here so that the two cases are known to agree now. */
await home();
await page.keyboard.type("Make it match @zzqq");
await page.waitForTimeout(800);
ok("the list is open on a query that matches nothing", await list.count(), 1);
await page.keyboard.press("Meta+Enter");
await page.waitForTimeout(900);
ok("nothing is started there either", started.length, 0);
ok("the home is still on screen", await page.evaluate(() => location.hash), "#/");

console.log("\n  ⌘⏎ with no list open");

await home();
await page.keyboard.type("Start something ordinary");
await page.waitForTimeout(500);
ok("no list", await list.count(), 0);
await page.keyboard.press("Meta+Enter");
await page.waitForTimeout(1200);
/* Suppressing the shortcut must not become removing it. */
ok("a workspace is started", started.length, 1);
ok("and it is the one on screen", await page.evaluate(() => location.hash), "#/sessions/w_started");

console.log("\n  the keys the list does own");

/* The bare `@`, because the arrows need more than the one row `@pri` leaves. */
await home();
await page.keyboard.type("Make it match @");
await page.waitForTimeout(800);
await page.keyboard.press("ArrowDown");
await page.waitForTimeout(150);
ok("↓ moves the highlight", await box().getAttribute("aria-activedescendant"), "composer-option-1");
await page.keyboard.press("ArrowUp");
await page.waitForTimeout(150);
ok("↑ moves it back", await box().getAttribute("aria-activedescendant"), "composer-option-0");
await page.keyboard.press("Escape");
await page.waitForTimeout(300);
ok("esc closes it and leaves the sentence", [await list.count(), await draft()], [0, "Make it match @"]);
ok("and esc starts nothing", started.length, 0);

await home();
await page.keyboard.type("Make it match @pri");
await page.waitForTimeout(800);
await page.keyboard.press("Enter");
await page.waitForTimeout(600);
ok("⏎ mentions", await draft(), "Make it match @pricing ");
ok("⏎ starts nothing", started.length, 0);
ok("and leaves a chip", await page.getByRole("button", { name: /^Remove / }).count(), 1);

await browser.close();
console.log(failed ? `\n  ${failed} failed\n` : "\n  all good\n");
process.exit(failed ? 1 : 0);
