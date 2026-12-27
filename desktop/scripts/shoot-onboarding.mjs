/**
 * The cloud onboarding, driven rather than reasoned about.
 *
 * Three defects were found on production by walking the flow, and all three
 * were invisible to a suite of 3,500 tests — because the parts that were
 * wrong were expressions inside a component and the mock was already in the
 * state they broke in. This drives the real screens against
 * `mock-server.mjs`, and it starts where a customer starts.
 *
 *   pnpm mock &   pnpm dev &   node scripts/shoot-onboarding.mjs
 *
 * `PORT` and `WEB` override the two addresses, because the ports on a
 * machine running several of these are shared.
 *
 * What it walks, in order:
 *
 *   1. `#/organisation/paid` — **a customer's own path back from Stripe**,
 *      through `Gate`'s cloud branch and not through the dev preview. The
 *      `agent` step has to open with an agent already chosen and both marks
 *      drawn; this checks the *first paint*, because the defect it replaces
 *      was an effect correcting the screen a tick later.
 *   2. The other agent, its device code, and **Connect**.
 *   3. `code` on a fresh signup: connect GitHub, and the repositories the
 *      account can see.
 *   4. A host with no repositories, and one that refuses — the two
 *      outcomes that used to draw as the same empty box. The third, still
 *      asking, is a race to catch in a browser and is pinned in
 *      `repositories.test.ts` and `code.test.tsx` instead.
 *
 * `channel: "chrome"` for `shoot.mjs`'s reason: it drives the Chrome
 * already on the machine, so `playwright-core` is the whole dependency.
 */
import { chromium } from "playwright-core";
import { mkdirSync } from "node:fs";

const PORT = process.env.PORT ?? "4401";
const WEB = process.env.WEB ?? "http://localhost:5273";
const API = `http://localhost:${PORT}`;
const OUT = process.env.OUT ?? new URL("../../.firetower/screenshots", import.meta.url).pathname;
mkdirSync(OUT, { recursive: true });

const REGISTRY = JSON.stringify([
  { url: API, serverId: "o_1", org: "Acme", user: "kevin", token: "tok", addedAt: "2026-09-21T09:00:00Z" },
]);

/** What `leaveForTheProvider` writes before the browser leaves this origin. */
const HELD = JSON.stringify({
  orgId: "o_1",
  name: "Kevin's Firetower",
  seats: 1,
  shape: "small-2x8",
  size: "Small",
  ask: "Find and fix a failing test",
  own: false,
});

const browser = await chromium.launch({ channel: "chrome" });
const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });
const page = await ctx.newPage();
page.on("pageerror", (e) => fail(`page threw: ${String(e).slice(0, 200)}`));

let bad = 0;
const ok = (yes, what) => {
  console.log(`  ${yes ? "ok  " : "FAIL"}  ${what}`);
  if (!yes) bad++;
};
const fail = (what) => ok(false, what);
const shot = async (name) => page.screenshot({ path: `${OUT}/onboarding-${name}.png` });
const scene = (s) => page.request.post(`${API}/__reset?scene=${s}`);

/** The step on screen, and what its picker and list are doing. */
const look = () =>
  page.evaluate(() => {
    const s = document.querySelector("[data-step]");
    if (!s) return null;
    const seg = s.querySelector('[data-testid="ob-agent"]');
    return {
      step: s.getAttribute("data-step"),
      pressed: seg
        ? [...seg.querySelectorAll("button")]
            .filter((b) => b.getAttribute("aria-pressed") === "true")
            .map((b) => b.getAttribute("data-testid"))
        : [],
      marks: seg ? seg.querySelectorAll('svg[data-mark="agent"]').length : 0,
      ids: [...s.querySelectorAll("[data-testid]")].map((e) => e.getAttribute("data-testid")),
      text: s.innerText,
    };
  });

await page.addInitScript(
  ([registry, held]) => {
    window.localStorage.setItem("firetower.servers", registry);
    window.localStorage.setItem("firetower.scope", "o_1");
    window.sessionStorage.setItem("firetower.buying-an-organisation", held);
  },
  [REGISTRY, HELD],
);

/* ── 1 · Back from Stripe ─────────────────────────────────────────────── */

console.log("\nback from the payment, at #/organisation/paid");
await scene("cloud");
await page.goto(`${WEB}/#/organisation/paid`, { waitUntil: "networkidle" });
/* **Deliberately short.** The defect this replaces was an unanswered
   picker on the first paint, corrected once an effect ran. */
await page.waitForTimeout(150);
const first = await look();
ok(first?.step === "agent", `lands on the agent step (${first?.step})`);
ok(first?.pressed.length === 1, `one agent chosen on the first paint (${first?.pressed.join() || "none"})`);
ok(first?.marks === 2, `both marks drawn (${first?.marks})`);
ok(first?.text.includes("claude setup-token"), "the chosen agent's half is under it");
await shot("1-agent-on-arrival");

/* ── 2 · The other agent, and connecting it ───────────────────────────── */

console.log("\npressing the other agent");
await page.getByTestId("ob-agent-Codex").click();
await page.waitForTimeout(2500);
const codex = await look();
ok(codex?.pressed.join() === "ob-agent-Codex", `Codex is chosen (${codex?.pressed.join()})`);
ok(codex?.ids.includes("ob-device-code"), "its device code is on screen");
ok(codex?.ids.includes("ob-connect"), "and Connect can be pressed");
await shot("2-agent-device-code");

await page.getByTestId("ob-connect").click();
await page.waitForTimeout(1500);
ok((await look())?.step === "code", "Connect moves on to the code step");

/* ── 3 · Connecting GitHub, on an account that has imported nothing ───── */

console.log("\nconnecting GitHub on a fresh signup");
const fresh = await look();
ok(fresh?.ids.includes("ob-connect-github"), "nothing is connected yet");
await shot("3-code-no-host");

await page.getByTestId("ob-connect-github").click();
await page.waitForTimeout(5000);
const hosted = await look();
const rows = (hosted?.ids ?? []).filter((i) => i.startsWith("ob-repo-"));
ok(rows.length > 1, `the account's repositories are there (${rows.length})`);
ok(!hosted?.ids.includes("ob-no-repos"), "and it does not claim there are none");
await shot("4-code-repositories");

await page.getByTestId(rows[0]).click();
await page.waitForTimeout(200);
await page.getByTestId("ob-continue").click();
await page.waitForTimeout(1500);
ok((await look())?.step === "ready", "Use this one connects it and moves on");
const held = await (await page.request.get(`${API}/api/v1/repos`)).json();
ok(held.length === 1, `the repository was imported, so a session has an id (${held.length})`);
await shot("5-ready");

/* ── 4 · The two outcomes that are not a list ─────────────────────────── */

for (const [s, want, says] of [
  ["no-remote-repos", "ob-no-repos", "a host with none says so"],
  ["remote-repos-error", "ob-repos-trouble", "a host that refuses says what it said"],
]) {
  console.log(`\nthe ${s} state`);
  await scene(s);
  /* **`goto` then `reload`.** Only the hash differs between these two, and
     a `goto` that changes nothing but the hash does not remount the app —
     so without the reload the second scene is photographed showing the
     first one's cached answer. */
  await page.goto(`${WEB}/#/onboarding-preview?live=1&step=code`);
  await page.reload({ waitUntil: "networkidle" });
  await page.waitForTimeout(4000);
  const seen = await look();
  ok(seen?.ids.includes(want), says);
  ok(!seen?.ids.includes("ob-continue"), "and draws no Use this one it could not use");
  await shot(`6-${s}`);
}

console.log(`\n${bad === 0 ? "all good" : `${bad} failed`} — screenshots in ${OUT}`);
await browser.close();
process.exit(bad === 0 ? 0 : 1);
