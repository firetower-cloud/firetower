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
 *   2. The other agent, its device code, and **Connect** — watching every
 *      write to `/agent-accounts`, because this path used to make two: one
 *      that got the credential and one that got made the default.
 *   3. `code` on a fresh signup: connect GitHub, and the repositories the
 *      account can see.
 *   4. What the first session is actually started with — the agent, the
 *      account, the job typed at step 2 and the repository.
 *   5. A host with no repositories, and one that refuses — the two
 *      outcomes that used to draw as the same empty box. The third, still
 *      asking, is a race to catch in a browser and is pinned in
 *      `repositories.test.ts` and `code.test.tsx` instead.
 *   6. The other half of the agent step: a pasted token, where an account
 *      *should* be created.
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

/* Every write that decides which agent account the first session runs
   under, from before anything is driven — the first of them happens
   inside an effect, so a listener attached later misses exactly the one
   that matters. */
const made = [];
const signedIn = [];
const defaulted = [];
const started = [];
page.on("request", (r) => {
  const u = r.url();
  const body = () => { try { return JSON.parse(r.postData() ?? "{}"); } catch { return {}; } };
  if (r.method() === "POST" && u.endsWith("/agent-accounts")) made.push(body());
  if (r.method() === "POST" && /\/agents\/[^/]+\/login$/.test(u)) signedIn.push(body());
  if (r.method() === "PUT" && u.includes("/agent-accounts/")) defaulted.push(u.split("/agent-accounts/")[1]);
  if (r.method() === "POST" && u.endsWith("/api/v1/sessions")) started.push(body());
});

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

/* **One account on this path, and the default is the one that was signed
   in.** It made two: the device-code effect created one and signed it in,
   then **Connect** created a second with `secret: null` and made *that*
   the default and the id the session starts under. A customer who
   approved their Codex code in a browser reached *Your Firetower is up*
   on an account holding no credential, with the one holding theirs
   orphaned beside it. */
ok(made.length === 1, `one account is made on the Codex path (${made.length})`);
ok(signedIn.length === 1, `and signed in once (${signedIn.length})`);
const credentialled = signedIn[0]?.accountId;
ok(
  defaulted.length === 1 && defaulted[0] === credentialled,
  `the account made default is the one the code was issued against (${defaulted.join() || "none"} vs ${credentialled})`,
);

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

/* ── 4 · What the first session is actually started with ─────────────── */

console.log("\nopening it, which spends everything the flow collected");
await page.getByTestId("ob-open").click();
await page.waitForTimeout(2000);
ok(started.length === 1, `one session is started (${started.length})`);
const job = started[0] ?? {};
ok(
  job.accountId === credentialled,
  `it runs under the account that holds the credential (${job.accountId} vs ${credentialled})`,
);
ok(job.agent === "Codex", `under the agent that was connected (${job.agent})`);
ok(job.prompt === "Find and fix a failing test", `on the job typed at step 2 (${job.prompt})`);
ok(job.repos?.[0]?.repoId === held[0]?.id, `with the repository that was chosen (${job.repos?.[0]?.repoId})`);

/* ── 5 · The two outcomes that are not a list ─────────────────────────── */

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

/* ── 6 · The other half of the agent step ─────────────────────────────
   Codex above is the device-code path. This is the one that pastes a
   token, and it is where an account *should* be created — so that
   "Connect makes no second account" is about the path that already has
   one rather than about a step that stopped creating accounts at all. */

console.log("\npasting a token instead, without ever pressing an agent");
made.length = 0;
defaulted.length = 0;
started.length = 0;
await scene("cloud");
/* **`#/organisation/paid` again and not the preview.** The job typed at
   step 2 rides across the provider in the held blob, so only this route
   has one — and *the job is still started* is the assertion this pass
   exists for. The preview opens the flow with no answers, where no
   session is correct and the check would pass saying nothing.
   `addInitScript` re-seeds the blob on every document, so a reload puts
   the purchase back. */
await page.goto(`${WEB}/#/organisation/paid`);
await page.reload({ waitUntil: "networkidle" });
await page.waitForTimeout(2500);

ok((await look())?.pressed.join() === "ob-agent-ClaudeCode", "it opens on the token agent");
await page.getByTestId("ob-token").fill("sk-ant-pasted-by-hand");
await page.waitForTimeout(200);
await page.getByTestId("ob-connect").click();
await page.waitForTimeout(1500);

ok(made.length === 1, `one account is made on the token path (${made.length})`);
ok(
  made[0]?.secret === "sk-ant-pasted-by-hand",
  `carrying the token that was pasted (${made[0]?.secret})`,
);
ok(defaulted.length === 1, `and exactly one is made default (${defaulted.length})`);
ok((await look())?.step === "code", "and it moves on");
await shot("7-agent-token-path");

/* **Nothing was pressed in the picker on this pass, and that is the
   point.** Connecting the agent the step *opened* on is the ordinary path
   now that one is chosen by default — and `connectTheAgent` is the only
   thing that records the kind for it, because `onChoose` never ran. With
   the kind unrecorded `finish` starts no session at all, so the job typed
   at step 2 is dropped silently by the commonest route through the flow.
   Walking to the end is what catches that; stopping at `code` does not. */
await page.getByTestId("ob-no-code").click();
await page.waitForTimeout(800);
ok((await look())?.step === "ready", "on to the end without choosing a repository");
await page.getByTestId("ob-open").click();
await page.waitForTimeout(2000);

ok(started.length === 1, `the job typed at step 2 is still started (${started.length})`);
ok(
  started[0]?.agent === "ClaudeCode",
  `under the agent the step opened on, never pressed (${started[0]?.agent})`,
);
ok(
  started[0]?.accountId === defaulted[0],
  `and under the account the token went on (${started[0]?.accountId} vs ${defaulted[0]})`,
);
ok(started[0]?.repos?.length === 0, "with no repository, which is what was answered");

console.log(`\n${bad === 0 ? "all good" : `${bad} failed`} — screenshots in ${OUT}`);
await browser.close();
process.exit(bad === 0 ? 0 : 1);
