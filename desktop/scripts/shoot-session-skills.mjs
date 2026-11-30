/**
 * The composer's skills menu with a profile picked, driven and photographed.
 *
 *   node scripts/mock-server.mjs 4471 &   pnpm dev --port 5293 &
 *   HERE=http://localhost:4471 APP=http://localhost:5293 node scripts/shoot-session-skills.mjs
 *
 * **The state that could not be reached, which is why the bug shipped.** No
 * role in the shared mock carries a `skillScope` and the mock serves no
 * `/api/v1/library` at all, so "a profile is picked and the skills menu is
 * open" has never been on camera — and that is exactly the state where the
 * menu drew the profile's set and hid everything else. Both are supplied on
 * the wire, the way `shoot-profile-skills.mjs` reaches a saved state the mock
 * has no fixture for: nothing in `mock-server.mjs` moves, so no other script's
 * screenshots move either.
 *
 * It asserts as well as shoots. The order *is* the requirement — the profile's
 * own skills first and on, the rest of the library under them and off — and no
 * eye checks reliably that every switch reports what the payload would carry.
 */
import { chromium } from "playwright-core";
import { mkdirSync } from "node:fs";
import { attach, fresh } from "./states.mjs";

const OUT = process.env.OUT ?? new URL("../../.firetower/shots/session-skills", import.meta.url).pathname;
const APP = process.env.APP ?? "http://localhost:5293";
const HERE = process.env.HERE ?? "http://localhost:4471";
mkdirSync(OUT, { recursive: true });

/** What the default profile is scoped to: `firetower-surfaces` and `claude-api`. */
const SCOPE = ["sk_2", "sk_3"];
/** An MCP server nobody has authorized, so the amber warning's place in the
 *  new group is photographed rather than assumed. */
const UNCONNECTED = "sk_7";
/** And one a Firetower feature is built on, so "on and will not move" is too. */
const REQUIRED = "sk_6";

const browser = await chromium.launch({ channel: "chrome" });
attach(browser);

let failed = 0;
const ok = (what, cond, saw) => {
  console.log(`  ${cond ? "✓" : "✗"} ${what}${cond ? "" : `  — saw ${saw}`}`);
  if (!cond) failed++;
};

/** The library this person has, built from whatever the mock's skills are. */
const libraryFor = (skills) =>
  skills.map((k) => ({
    id: `${k.id}:SKILL.md`,
    skillId: k.id,
    name: k.name,
    displayName: k.name.replace(/(^|-)([a-z])/g, (_, s, c) => (s ? " " : "") + c.toUpperCase()),
    description: k.description,
    kind: k.id === UNCONNECTED ? "server" : "skill",
    connected: k.id === UNCONNECTED ? false : null,
    required: k.id === REQUIRED,
    whyRequired: k.id === REQUIRED ? "A Firetower feature is built on it." : null,
    needsClientId: false,
    builtin: k.builtin,
    on: k.alwaysOn,
    logo: null,
    from: null,
    server: null,
    url: null,
    auth: null,
    setup: [],
  }));

/** A page with a library behind it, and optionally a scope on the default profile. */
async function page_(theme, { scoped }) {
  const page = await fresh(theme);
  const skills = await page.request.get(`${HERE}/api/v1/skills`).then((r) => r.json());
  await page.route(/\/api\/v1\/library$/, (route) =>
    route.request().method() === "GET" ? route.fulfill({ json: libraryFor(skills) }) : route.fallback(),
  );
  if (scoped)
    await page.route(/\/api\/v1\/roles$/, async (route) => {
      if (route.request().method() !== "GET") return route.fallback();
      const res = await route.fetch();
      const rows = await res.json();
      await route.fulfill({
        response: res,
        json: rows.map((r) => (r.isDefault ? { ...r, skillScope: SCOPE } : r)),
      });
    });
  await page.goto(`${APP}/#/`, { waitUntil: "networkidle" });
  await page.waitForTimeout(1400);
  return page;
}

const openMenu = async (page) => {
  await page.getByRole("button", { name: "Add files and skills" }).first().click();
  await page.waitForTimeout(500);
};

/** Every skill row the menu drew: its label, its heading, and its state. */
const rows = (page) =>
  page.evaluate(() => {
    const card = document.querySelector('.pop[role="menu"]');
    if (!card) return [];
    const out = [];
    let head = null;
    for (const el of card.querySelectorAll(".prow, .text-micro")) {
      if (!el.classList.contains("prow")) {
        const t = el.textContent.trim();
        if (t) head = t;
        continue;
      }
      const tog = el.querySelector('[role="switch"]');
      const warn = el.querySelector(".text-ember");
      const label = el.querySelector(".lbl")?.textContent?.trim();
      if (!label || (!tog && !warn)) continue;
      out.push({
        label,
        head,
        on: tog ? tog.getAttribute("aria-checked") === "true" : false,
        locked: tog ? tog.hasAttribute("disabled") : false,
        warned: !!warn,
      });
    }
    return out;
  });

const shot = (page, id) => page.screenshot({ path: `${OUT}/${id}.png` });
const show = (drawn) =>
  console.log(
    "\n  the menu, in order:\n" +
      drawn
        .map(
          (r) =>
            `    ${(r.head ?? "(no heading)").padEnd(20)} │ ${r.label}${r.on ? " ✓on" : " ·off"}${r.locked ? " locked" : ""}${r.warned ? " ⚠" : ""}`,
        )
        .join("\n") +
      "\n",
  );

/* ── A profile is picked ──────────────────────────────────────────────── */
{
  const page = await page_("dark", { scoped: true });
  await openMenu(page);
  const drawn = await rows(page);
  show(drawn);

  const heads = [...new Set(drawn.map((r) => r.head))];
  ok("the profile's group comes first, named", heads[0] === "From Reviewer", heads.join(" / "));
  ok("the rest of the library comes under it", heads[1] === "Your other skills", heads.join(" / "));

  const theirs = drawn.filter((r) => r.head === "From Reviewer");
  const extras = drawn.filter((r) => r.head === "Your other skills");
  ok("the profile's two skills are listed", theirs.length === 2, `${theirs.length}`);
  ok("and both are on", theirs.every((r) => r.on), theirs.map((r) => `${r.label}=${r.on}`).join(","));
  ok("the rest of the library is listed too", extras.length >= 4, `${extras.length}`);
  ok(
    "and each of them is off, bar the required one",
    extras.every((r) => !r.on || r.locked),
    extras.filter((r) => r.on && !r.locked).map((r) => r.label).join(","),
  );
  ok("a required skill in the new group is on and will not move", extras.some((r) => r.locked && r.on), "none");
  ok("an unconnected server keeps the warning instead of a switch", extras.some((r) => r.warned), "none");
  ok("the search box is offered", (await page.locator('[aria-label="Search skills"]').count()) === 1, "absent");
  await shot(page, "profile-picked-dark");

  /* Switching one on, for this session. */
  const target = extras.find((r) => !r.on && !r.warned);
  await page.locator('.pop [role="switch"]').nth(drawn.findIndex((r) => r.label === target.label)).click();
  await page.waitForTimeout(250);
  const after = await rows(page);
  ok(`“${target.label}” is on after one press`, after.find((r) => r.label === target.label)?.on === true, "still off");
  ok(
    "and nothing else moved",
    after.filter((r) => r.on).length === drawn.filter((r) => r.on).length + 1,
    `${after.filter((r) => r.on).length} on, was ${drawn.filter((r) => r.on).length}`,
  );
  await shot(page, "extra-switched-on-dark");

  /* And one of the profile's own off, which is the other half of the bug. */
  await page.locator('.pop [role="switch"]').nth(drawn.findIndex((r) => r.head === "From Reviewer")).click();
  await page.waitForTimeout(250);
  const off = await rows(page);
  ok(`“${theirs[0].label}” switches off`, off.find((r) => r.label === theirs[0].label)?.on === false, "still on");
  await shot(page, "profile-skill-switched-off-dark");

  /* The search, across both groups. */
  await page.locator('[aria-label="Search skills"]').fill("data");
  await page.waitForTimeout(300);
  const found = await rows(page);
  ok(
    "searching reaches the group the profile did not name",
    found.length > 0 && found.every((r) => /data/i.test(r.label)),
    found.map((r) => r.label).join(",") || "nothing",
  );
  await shot(page, "searched-dark");
  await page.close();
}

/* Light, for the pair every visible change is reviewed as. */
{
  const page = await page_("light", { scoped: true });
  await openMenu(page);
  await shot(page, "profile-picked-light");
  await page.close();
}

/* ── Nothing picked, which must read exactly as it always has ─────────── */
{
  const page = await page_("dark", { scoped: false });
  await page.locator("button.chip").filter({ hasText: "Reviewer" }).first().click();
  await page.waitForTimeout(400);
  await page.getByText("Just an agent", { exact: true }).first().click();
  await page.waitForTimeout(400);
  await openMenu(page);
  const drawn = await rows(page);
  show(drawn);
  ok("no profile: one group, no heading", drawn.length > 0 && drawn.every((r) => r.head === null), [...new Set(drawn.map((r) => r.head))].join("/"));
  ok(
    "no profile: everything this person has, on",
    drawn.every((r) => r.on || r.warned),
    drawn.filter((r) => !r.on && !r.warned).map((r) => r.label).join(","),
  );
  await shot(page, "no-profile-dark");
  await page.close();
}

await browser.close();
console.log(`\n  ${OUT}`);
if (failed) {
  console.error(`\n  ${failed} assertion(s) failed.`);
  process.exit(1);
}
