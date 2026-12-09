/**
 * Renting a machine, photographed — and the state that proves nothing
 * changed for everybody else.
 *
 * **The pair that matters is 1 and 2**: the collapsed single-verb state a
 * self-hoster gets, beside the two-verb menu a Cloud tenant gets. Row 2 of
 * the no-regression gate is that the first is one press and not a menu with
 * one item in it, and the two shots are side by side so that is readable
 * rather than argued.
 *
 *   pnpm mock &   pnpm dev &   node scripts/shoot-machines.mjs
 *
 * `channel: "chrome"` and the viewport are `shoot.mjs`'s, so these land in
 * the same album at the same size as everything else.
 */
import { chromium } from "playwright-core";
import { mkdirSync } from "node:fs";

const API = "http://localhost:4401";
const APP = "http://localhost:5273";
const OUT = process.env.OUT ?? new URL("../../../.firetower/screenshots", import.meta.url).pathname;
mkdirSync(OUT, { recursive: true });

const REGISTRY = JSON.stringify([
  { url: API, serverId: "o_1", org: "Acme", user: "kevin", token: "tok", addedAt: "2026-09-21T09:00:00Z" },
]);

const browser = await chromium.launch({ channel: "chrome" });
const page = await browser.newPage({
  viewport: { width: 1440, height: 900 },
  deviceScaleFactor: 2,
  colorScheme: "dark",
});
page.on("pageerror", (e) => console.log("pageerror:", String(e).slice(0, 300)));

await page.addInitScript(([registry]) => {
  window.localStorage.setItem("firetower.servers", registry);
  window.localStorage.setItem("firetower.scope", "o_1");
}, [REGISTRY]);

const shot = async (name) => {
  await page.screenshot({ path: `${OUT}/${name}.png` });
  console.log("shot", name);
};

/** Play a scene, land on a screen, let the queries settle. */
const at = async (scene, route, wait = 900) => {
  await page.request.post(`${API}/__reset?scene=${scene}`);
  await page.goto(`${APP}/#${route}`, { waitUntil: "networkidle" });
  await page.reload({ waitUntil: "networkidle" });
  await page.waitForTimeout(wait);
};

/* ── 1. No supplier: exactly what it was ──────────────────────────────── */

await at("default", "/configuration/machines");
await shot("machines-1-no-supplier");

/* The header verb, pressed. It opens the connect sheet directly — there is
   no menu to open, which is the whole of row 2. */
await page.getByRole("button", { name: "Add a machine" }).first().click();
await page.waitForTimeout(500);
await shot("machines-2-no-supplier-goes-straight-to-connect");
await page.keyboard.press("Escape");

/* And the empty screen, which keeps its sentence because there is one verb. */
await at("no-machines", "/configuration/machines");
await shot("machines-3-no-supplier-empty");

/* ── 2. With a supplier: two verbs ────────────────────────────────────── */

await at("rents", "/configuration/machines");
await shot("machines-4-rents-fleet");

await page.getByRole("button", { name: "Add a machine" }).first().click();
await page.waitForTimeout(500);
await shot("machines-5-rents-two-verbs");
await page.keyboard.press("Escape");

/* The create sheet: kind, then shape, then the price in the verb. */
await at("rents", "/configuration/machines/create");
await shot("machines-6-create-kind");

await page.getByTestId("kind-general").click();
await page.waitForTimeout(400);
await shot("machines-7-create-shape");

await page.getByTestId("shape-standard-16x32").click();
await page.waitForTimeout(300);
await shot("machines-8-create-priced");

/* The top of the ladder: sold by the month, so the footer gains the second
   money line and the shape cannot be resized. */
await page.getByTestId("shape-dedicated-8x64").click();
await page.waitForTimeout(300);
await shot("machines-9-create-term-shape");

/* An empty catalogue is a state, not a failure. */
await at("rents-nothing", "/configuration/machines/create");
await shot("machines-10-nothing-to-rent");

/* ── 3. A rented machine, and the two verbs it has ───────────────────── */

await at("rents", "/configuration/machines");
await page.getByText("standard-4x8", { exact: true }).first().click();
await page.waitForTimeout(700);
await shot("machines-13-rented-panel");

/* Destroy, with the live work named and the money sentence under it. */
await page.getByTestId("destroy").click();
await page.waitForTimeout(400);
await shot("machines-14-destroy");
await page.keyboard.press("Escape");

/* Resize: the ladder both ways, nothing dimmed, the current size marked. */
await page.getByTestId("resize").click();
await page.waitForTimeout(400);
await shot("machines-15-resize-ladder");
await page.getByTestId("resize-to-standard-16x32").click();
await page.waitForTimeout(300);
await page.getByTestId("resize-go").click();
await page.waitForTimeout(400);
await shot("machines-16-resize-confirm");
await page.keyboard.press("Escape");

/* ── 4. The blocked moment, both ways ─────────────────────────────────── */

await at("no-machines", "/new");
await shot("machines-11-blocked-no-supplier");

await at("rents-empty", "/new");
await shot("machines-12-blocked-rent-is-primary");

await browser.close();
console.log("done —", OUT);
