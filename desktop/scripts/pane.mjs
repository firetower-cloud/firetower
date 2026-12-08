/**
 * Where the pickers' panes actually land, measured in a browser.
 *
 * It was argued about three times and fixed twice without being looked at.
 * The second fix capped the pane at `min(26rem,60vh)` — 416px on an 800px
 * window — and the pane wanted 387, so the cap never fired: the card hung off
 * a trigger 358px down the page and rendered at `top: -35`, with the rows
 * above the window edge unreachable and nothing for `overflow-y-auto` to
 * scroll. A constant cannot see the gap it is supposed to fit into. Only the
 * browser knows, and only at render.
 *
 * So this asks it. Two windows, because the whole class of bug is a number
 * that happens to work on the one you develop on, and every pane of both
 * pickers, because the pane that grew first is not the only one that grows.
 * `top >= 0` is the invariant; a list longer than its pane must scroll.
 *
 *   node scripts/mock-server.mjs 4461 &
 *   pnpm dev --port 5281 --strictPort &
 *   MOCK=4461 APP=5281 node scripts/pane.mjs
 */
import { chromium } from "playwright-core";
import { mkdirSync } from "node:fs";

const MOCK = process.env.MOCK ?? "4461";
const APP = process.env.APP ?? "5281";
const OUT = process.env.OUT ?? "/tmp/ft-pane";
mkdirSync(OUT, { recursive: true });

const REGISTRY = JSON.stringify([
  { url: `http://localhost:${MOCK}`, serverId: "o_1", org: "Acme", user: "kevin", token: "tok", addedAt: "2026-09-21T09:00:00Z" },
]);

/** A laptop, and a laptop with a dock and a browser's own furniture on it. */
const WINDOWS = [
  { width: 1280, height: 800 },
  { width: 1280, height: 700 },
];

const browser = await chromium.launch({ channel: "chrome" });
let bad = 0;

/** The card, where it is, and whether the rows inside it have anywhere to go. */
async function look(page, viewport, what, mustScroll) {
  const seen = await page.evaluate(() => {
    const card = document.querySelector('[role="menu"]');
    if (!card) return null;
    const box = card.getBoundingClientRect();
    const rows = card.querySelector(".overflow-y-auto .overflow-y-auto, [data-testid] .overflow-y-auto");
    const trigger = document.querySelector('[data-testid="run-picker"]') ?? document.querySelector('[role="menu"]');
    return {
      top: Math.round(box.top),
      bottom: Math.round(box.bottom),
      height: Math.round(box.height),
      anchor: Math.round(trigger.getBoundingClientRect().top),
      shown: rows?.clientHeight ?? Math.round(box.height),
      all: rows?.scrollHeight ?? Math.round(card.scrollHeight),
    };
  });
  if (!seen) {
    console.log(`  ${what}: no menu on screen`);
    return bad++;
  }
  const onScreen = seen.top >= 0 && seen.bottom <= viewport.height;
  const scrolls = seen.all > seen.shown;
  const ok = onScreen && (!mustScroll || scrolls);
  if (!ok) bad++;
  console.log(
    `  ${what.padEnd(18)} top ${String(seen.top).padStart(4)}  bottom ${String(seen.bottom).padStart(4)}  ` +
      `h ${String(seen.height).padStart(3)}  rows ${seen.shown}/${seen.all}  ` +
      `${onScreen ? "on screen" : "OFF SCREEN"}${mustScroll ? (scrolls ? ", scrolls" : ", DOES NOT SCROLL") : ""}`,
  );
}

for (const viewport of WINDOWS) {
  console.log(`\n${viewport.width}×${viewport.height}`);
  const page = await browser.newPage({ viewport, colorScheme: "dark" });
  page.on("pageerror", (e) => console.log("  pageerror:", String(e).slice(0, 200)));
  await page.addInitScript(([registry]) => {
    window.localStorage.setItem("firetower.servers", registry);
    window.localStorage.setItem("firetower.scope", "o_1");
  }, [REGISTRY]);

  // ── the start bar's picker, on the screen where the composer sits mid-page
  await page.goto(`http://localhost:${APP}/#/`, { waitUntil: "networkidle" });
  await page.waitForTimeout(1200);

  // Off the pinned profile first: a profile that names an engine draws the
  // harness as a heading rather than a row, and pi is the engine this is
  // about — only a pi connection carries a list of 369.
  await page.getByRole("button", { name: /Reviewer/ }).first().click();
  await page.waitForTimeout(300);
  await page.getByRole("menu").getByText("Just an agent", { exact: true }).click();
  await page.waitForTimeout(400);

  const menu = () => page.getByRole("menu");
  const into = async (row) => {
    await menu().getByText(row, { exact: true }).click();
    await page.waitForTimeout(250);
  };

  await page.getByTestId("run-picker").first().click();
  await page.waitForTimeout(250);
  await look(page, viewport, "front", false);

  await into("Harness");
  await look(page, viewport, "harness", false);
  await into("pi");
  await page.waitForTimeout(400);

  await into("Connection");
  await look(page, viewport, "connection", false);
  await menu().getByText("Connection", { exact: true }).click();
  await page.waitForTimeout(250);

  await into("Model");
  await look(page, viewport, "model (369)", true);
  await page.screenshot({ path: `${OUT}/start-model-${viewport.height}.png` });

  // ── and the conversation's, where the composer is at the foot of the page
  await page.goto(`http://localhost:${APP}/#/sessions/w_1`, { waitUntil: "networkidle" });
  await page.waitForTimeout(1800);
  await page.getByRole("button", { name: /Opus|Claude Code/ }).first().click();
  await page.waitForTimeout(300);
  await look(page, viewport, "session front", false);
  await into("Model");
  await look(page, viewport, "session model", false);
  await page.screenshot({ path: `${OUT}/session-model-${viewport.height}.png` });

  await page.close();
}

await browser.close();
console.log(bad ? `\n${bad} pane(s) wrong` : "\nevery pane on screen, and the long one scrolls");
process.exit(bad ? 1 : 0);
