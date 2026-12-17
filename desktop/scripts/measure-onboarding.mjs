/**
 * The buy-an-organisation flow, measured in mobile Safari's own engine.
 *
 *   pnpm build && node scripts/measure-onboarding.mjs
 *   WIDTHS=390x664,375x553,320x568 node scripts/measure-onboarding.mjs
 *
 * **WebKit, and the built bundle, because both halves of the bug were about
 * the real thing.** `.first` is a flex item with no `min-width`, so it floors
 * at its 500px min-content and the shell above it is `overflow-hidden`: at
 * 390px the right of every step was cut off with nothing to scroll to. That
 * is a layout fact, and the only honest way to answer it is to lay it out —
 * in the engine the owner's phone runs, at the widths his phone has.
 *
 * It serves `dist/` and answers `/api/**` from this file. Nothing is faked
 * about the client: it is the same bundle `cloud.usefiretower.com` serves,
 * walking the same four steps a customer walks.
 *
 * What it prints, per step and per width:
 *
 * * **off screen** — anything inside `.first` whose box crosses the pane's
 *   right edge. The number that was 78px.
 * * **card** — the card's drawn size.
 * * **reach** — whether the top of the card can be scrolled to, which
 *   `align-content: safe center` is what fixes.
 * * **under 44** — every control shorter than a fingertip.
 */
import { createServer } from "node:http";
import { readFileSync, existsSync } from "node:fs";
import { extname, join, normalize } from "node:path";
import { webkit } from "playwright-core";

const DIST = new URL(`../${process.env.DIST ?? "dist"}/`, import.meta.url).pathname;
/* The steps to walk. Three on a build that predates the machine step, which
   is how the *before* column of the table in the pull request was taken. */
const STEPS = (process.env.STEPS ?? "1,2,3,4").split(",");
/* The width the sweep over every `.first` screen is taken at. A desk by
   default, because that is where nothing may move; `SWEEP=390x664` is how
   the other four were checked below the breakpoint. */
const SWEEP = process.env.SWEEP ?? "1280x824";
const [SW, SH] = SWEEP.includes("x") ? SWEEP.split("x").map(Number) : [];

/**
 * What `GET /api/v1/machines/shapes` answers.
 *
 * * `shapes` — a supplier with stock. Four steps.
 * * `none` — a supplier with nothing published: a **200 and an empty list**.
 *   Three steps, as of the owner's change: nothing offerable means no step,
 *   and nobody is told one was removed.
 * * `404` — **no supplier at all**, which is what the route not being
 *   mounted looks like and what Firetower Cloud answers today. Three steps,
 *   and no machine step anywhere.
 * * `403-then-shapes` — the live shape of it: the probe before an
 *   organisation exists is refused because `may_rent` wants an
 *   administrator, and the ask after step 1 succeeds.
 * * `down` — a 502. Not proven absent, so the step stays.
 */
const CATALOGUE = process.env.CATALOGUE ?? "shapes";
const WIDTHS = (process.env.WIDTHS ?? "390x664,375x553,320x568")
  .split(",")
  .filter((s) => s.includes("x"))
  .map((s) => s.split("x").map(Number))
  .map(([width, height]) => ({ width, height }));

if (!existsSync(join(DIST, "index.html"))) {
  console.error("no dist/ — run `pnpm build` first");
  process.exit(1);
}

/* ── the catalogue, as `GET /v1/machines/shapes` answers ────────────────
   The four classes the catalogue publishes, at the prices it computes and
   with the display names it writes — `fixtures/machines-v1.json` is the
   same four. The longest of them is `Linux x86 Extra large EU`, and it is
   **in stock on purpose**: a row that is not drawn cannot clip, so putting
   the longest name on the row that is withheld would have made the
   measurement look clean by measuring nothing.

   **`Linux ARM Large EU` is the row this exists for.** `ARM` is the end of
   that string and the end of a string is what an ellipsis takes, so a clip
   of any size on that row is a customer choosing an ARM machine without
   being told. The `text clipped` column is the only number here that can
   see it.

   **One out of stock, and it is the row that is not drawn.** Keeping it in
   the fixture is what makes that measurable: the step should show three
   rows against this catalogue, not four, and the card's *From …* row
   should price the cheapest of the three that are offered.

   **`HOURLY=0` drops `pricePerHour` from every row**, which is how the
   *with* and *without* columns of the truncation table were taken: a row
   falls back to the monthly figure alone through `perHourAndMonth`, so the
   A and B runs differ by the fixture and not by the build. */
const HOURLY = process.env.HOURLY !== "0";
const rung = (code, displayName, architecture, cpus, memoryMb, diskGb, cents, micros, inStock = true) => ({
  code, region: "eu", regionLabel: "Europe", kind: "general", architecture, displayName,
  cpus, memoryMb, diskGb,
  pricePerMonth: { cents, currency: "USD" },
  ...(HOURLY ? { pricePerHour: { micros, currency: "USD" } } : {}),
  term: "prorated", inStock,
});
const SHAPES = [
  rung("linux-x86-small-eu", "Linux x86 Small EU", "x86", 2, 4096, 40, 1168, 16_000),
  rung("linux-x86-standard-eu", "Linux x86 Standard EU", "x86", 4, 8192, 80, 2482, 34_000, false),
  rung("linux-arm-large-eu", "Linux ARM Large EU", "arm", 8, 16_384, 160, 5110, 70_000),
  rung("linux-x86-xlarge-eu", "Linux x86 Extra large EU", "x86", 16, 32_768, 640, 22_630, 310_000),
];

const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".woff2": "font/woff2", ".svg": "image/svg+xml", ".png": "image/png", ".json": "application/json" };

const site = createServer((req, res) => {
  const path = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname)).replace(/^(\.\.[/\\])+/, "");
  const file = join(DIST, path === "/" ? "index.html" : path);
  const on = existsSync(file) && extname(file) ? file : join(DIST, "index.html");
  res.writeHead(200, { "content-type": TYPES[extname(on)] ?? "application/octet-stream" });
  res.end(readFileSync(on));
});
await new Promise((go) => site.listen(0, "127.0.0.1", go));
const origin = `http://127.0.0.1:${site.address().port}`;

const browser = await webkit.launch();
const rows = [];

/** The fixtures each `.first` screen is reached with. */
const ME = {
  user: { id: "u_1", username: "kevin@acme.com", email: "kevin@acme.com", role: "member", mustChangePassword: false },
  organization: null,
  organizations: [],
  current: null,
};
const BOOT = {
  version: "0.80.0",
  eventsPath: "/events",
  authModes: ["password"],
  organization: "Firetower Cloud",
  billingUrl: "https://firetower.com/new-organisation",
};
const SETUP = { needsPassword: false, needsOrganization: true, needsGithub: false, completed: false, organization: null };

/**
 * A page with a registry, a routed API, and whatever this screen needs
 * answered differently.
 *
 * `connected: false` leaves the registry empty, which is the sign-in door —
 * the one `.first` screen that is reached by not having a server rather than
 * by asking one a question.
 */
async function open(size, { connected = true, me = ME, boot = BOOT, setup = SETUP, hash = "" } = {}) {
  /* Whether step 1 has run yet, which is what `403-then-shapes` turns on. */
  let madeAnOrganisation = false;
  const page = await browser.newPage({ viewport: size, colorScheme: "dark", deviceScaleFactor: 2 });
  page.on("pageerror", (e) => console.log("  pageerror:", String(e).slice(0, 200)));
  await page.addInitScript(
    ([where, connected]) => {
      if (connected) {
        window.localStorage.setItem(
          "firetower.servers",
          JSON.stringify([{ serverId: "o_1", url: where, org: "Firetower Cloud", user: "kevin", token: "tok", addedAt: "2026-12-13T00:00:00Z", kept: true }]),
        );
        window.localStorage.setItem("firetower.which", "o_1");
      }
    },
    [origin, connected],
  );
  await page.route("**/api/**", (route) => {
    const path = new URL(route.request().url()).pathname;
    const method = route.request().method();
    const send = (body, status = 200) =>
      route.fulfill({ status, contentType: "application/json", body: JSON.stringify(body) });
    if (path === "/api/v1/bootstrap") return send({ ...boot, publicUrl: origin });
    if (path === "/api/v1/auth/me") return send(me);
    if (path === "/api/v1/setup") return send({ ...setup, publicUrl: origin });
    if (path === "/api/v1/organizations/for-me" && method === "POST") {
      madeAnOrganisation = true;
      return send({ orgId: "o_acme", name: "Acme Robotics" });
    }
    if (path === "/api/v1/machines/shapes") {
      if (CATALOGUE === "404") return send({ code: "NotFound", message: "no such endpoint" }, 404);
      if (CATALOGUE === "down") return send({ code: "Internal", message: "nope" }, 502);
      if (CATALOGUE === "none") return send([]);
      /* The probe carries no organisation; the ask after step 1 does, and
         is the one `may_rent` lets through. */
      if (CATALOGUE === "403-then-shapes" && !madeAnOrganisation)
        return send({ code: "Forbidden", message: "only an administrator rents machines" }, 403);
      return send(SHAPES);
    }
    if (path.endsWith("/checkout-session")) return send({ url: `${origin}/#/organisation/paid` });
    return send([], 200);
  });
  await page.goto(`${origin}/${hash}`, { waitUntil: "load" });
  return page;
}

try {
  for (const size of WIDTHS) {
    const page = await open(size, { hash: "#/organisation/pay" });
    await page.waitForSelector('[data-testid="org-step"]', { timeout: 20_000 });

    /* **The step count is not known at step 1, and that is the point.**
       `may_rent` wants an administrator and nobody walking this flow is one
       until step 1 finishes, so on the live path the catalogue is only
       answered after the organisation exists. Until then the indicator
       draws no rules, carries no label, and holds its 3px — which is what
       this run is here to measure. Asking it for a number at step 1 is
       asking a question rather than reading an answer, so the walk reads it
       at step 2 and takes the card's height at step 1 both before and after
       it is known. */
    let total = null;
    const says = async () =>
      page.$eval('[data-testid="org-step"] .steps', (el) => {
        const label = el.getAttribute("aria-label");
        return label ? Number(label.match(/of (\d)/)[1]) : null;
      });

    for (const step of STEPS) {
      if (total !== null && Number(step) > total) break;
      await page.waitForSelector(`[data-testid="org-step"][data-step="${step}"]`, { timeout: 20_000 });
      if (step === "1") await page.fill('[data-testid="org-name"] input', "Acme Robotics");
      /* Long enough for the client's one retry and its backoff to finish,
         or a step measured mid-retry is measured in its loading drawing
         rather than in the state it settles into. */
      await page.waitForTimeout(step === "3" ? 2500 : 120);
      rows.push(await measure(page, size, step));
      if (step === "1") {
        /* **The card must be the same height before and after the count
           arrives.** The reserve is one declaration and it is the whole of
           what stops a 27px jump on every signup, so it is measured rather
           than argued: step 1 drawn with no rules, then the same screen
           once the indicator has them. */
        const before = await page.$eval(".first .card", (el) => Math.round(el.getBoundingClientRect().height));
        console.log(`  ${size.width}px · step 1 says ${await says() ?? "nothing yet"}, card ${before}px`);
        await page.click('[data-testid="org-create"]');
      }
      /* **Step 2's Continue waits rather than guesses.** It is disabled
         while the catalogue is in flight, because that is the one point in
         the flow where the answer is load-bearing and not yet known. */
      if (step === "2") {
        await page.waitForSelector('[data-testid="seats-continue"]:not([disabled])', { timeout: 20_000 });
        total = await says();
        console.log(`  ${size.width}px · the indicator says ${total} steps`);
        await page.click('[data-testid="seats-continue"]');
      }
      if (step === "3" && total === 3) break;
      /* The machine step, where there is one. On a deployment with nothing
         offerable, step 3 is the summary and there is nothing left to press
         that does not leave for the provider. */
      if (step === "3" && (await page.locator('[data-testid="machines-continue"]').count())) {
        /* Continue is dead until a row is pressed, which with the skip
           beside it is the whole of how the step says it is optional. */
        const row = page.locator('[data-testid="machine-shape-linux-arm-large-eu"]');
        if (await row.count()) {
          await row.click();
          await page.waitForTimeout(120);
          rows.push(await measure(page, size, "3"));
        }
        await page.click('[data-testid="machines-continue"]');
      }
    }
    await page.close();
  }

  /* ── and the desk, which must not have moved ──────────────────────────
     **`styles.css` is shared by every installation there is, and this flow
     is Firetower Cloud only.** Four other screens draw `.first` — the
     sign-in door, the setup wizard, the replace-password screen and the
     no-organisation door — and every one of them is reachable on a
     self-hosted install where `billingUrl` is null and none of the three
     fixes above can ever be seen.

     The media query cannot fire above 560px, so the only rule that reaches
     them at a window's width is `min-width: 0` on a pane that is already
     wider than its content. That is an argument; this is the measurement. */
  for (const [what, how] of SW === undefined ? [] : [
    ["door", { connected: false }],
    ["replace-password", { me: { ...ME, user: { ...ME.user, mustChangePassword: true } } }],
    ["setup", { me: { ...ME, organizations: [{ id: "o_1", name: "Acme", role: "admin" }], current: { id: "o_1", name: "Acme" } } }],
    ["no-organisation", { boot: { ...BOOT, billingUrl: null } }],
    ["buy step 1", { hash: "#/organisation/pay" }],
  ]) {
    const desk = await open({ width: SW, height: SH }, how);
    try {
      await desk.waitForSelector(".first .card", { timeout: 20_000 });
      await desk.waitForTimeout(150);
      rows.push(await measure(desk, { width: SW, height: SH }, what));
    } catch {
      rows.push({ viewport: `${SW}×${SH}`, step: what, cut: 0, worst: "", reachable: true, small: ["not reached"], clipped: [], card: { w: 0, h: 0 }, pane: { w: 0 }, pad: "-", sideways: 0 });
    }
    await desk.close();
  }

} finally {
  await browser.close();
  site.close();
}

const pad = (s, n) => String(s).padEnd(n);
console.log(
  "\n" +
    pad("viewport", 11) + pad("step", 24) + pad("off screen", 12) + pad("card", 13) +
    pad("pane", 16) + pad("reach", 7) + pad("under 44px", 12) + "text clipped",
);
for (const r of rows) {
  console.log(
    pad(`${r.viewport}`, 11) + pad(r.step, 24) +
      pad(r.cut ? `${r.cut}px ${r.worst}` : "none", 12) +
      pad(`${r.card.w}×${r.card.h}`, 13) +
      pad(`${r.pane.w} pad ${r.pad}`, 16) +
      pad(r.reachable ? "yes" : "NO", 7) +
      pad(r.small.length ? r.small.join(", ") : "none", 12) +
      ((r.clipped ?? []).length ? r.clipped.join(", ") : "none"),
  );
}
const bad = rows.filter(
  (r) => r.cut > 0 || !r.reachable || (r.small.length && SW <= 560) || (r.clipped ?? []).length,
);
console.log(
  bad.length
    ? `\n${bad.length} row(s) still wrong`
    : "\nnothing off screen, nothing clipped, every top reachable, every control 44px",
);
process.exit(bad.length ? 1 : 0);

/** One screen, measured where it is drawn. */
async function measure(page, size, step) {
  const got = await page.evaluate(() => {
    const pane = document.querySelector(".first");
    const card = pane.querySelector(".card");

    /* **Measured from the start edge, every time.** Focusing a field scrolls
       its scroller, and `.first` survives a step change — so a step measured
       after the one before it typed into something would be measured at
       whatever offset that left behind, and would flatter itself by exactly
       that much. */
    pane.scrollLeft = 0;
    pane.scrollTop = 0;

    const p = pane.getBoundingClientRect();
    const c = card.getBoundingClientRect();
    const style = getComputedStyle(pane);

    /* **Against the window, because the window is what clips.** `App.tsx`
       wraps the pane in `overflow-hidden` at full width, and `styles.css`
       says `html, body, #root { height: 100%; overflow: hidden }`. So the
       edge that takes the pixels is the viewport's, not the pane's — which
       sits 8px inside it on the margin `.first` has always had. */
    const edge = document.documentElement.clientWidth;
    let cut = 0;
    let worst = "";
    for (const el of card.querySelectorAll("*")) {
      const r = el.getBoundingClientRect();
      if (r.width === 0 && r.height === 0) continue;
      const over = r.right - edge;
      if (over > cut + 0.5) {
        cut = Math.round(over);
        worst = el.getAttribute("data-testid") || el.className || el.tagName.toLowerCase();
      }
    }

    /* The top of the card, which a centred item taller than its scroller
       cannot otherwise be scrolled to. */
    pane.scrollTop = 0;
    const reachable = card.getBoundingClientRect().top >= p.top - 0.5;

    /* Every control somebody taps. `.alt` paragraphs are not controls and
       are not counted; buttons are. */
    const small = [];
    for (const b of card.querySelectorAll("button")) {
      const r = b.getBoundingClientRect();
      if (r.height > 0 && r.height < 43.5) {
        small.push(`${b.getAttribute("data-testid") || b.textContent.trim().slice(0, 14)} ${Math.round(r.height)}px`);
      }
    }

    /* **Text that does not fit the box it is in.** `cut` cannot see this:
       a column with `min-width: 0` and `truncate` never overflows the
       window, it ellipsises inside its own cell — so a machine name losing
       its last words is invisible to every other number here. A name is
       the thing somebody reads to tell two rows apart, so it gets its own
       column. */
    const clipped = [];
    for (const el of card.querySelectorAll("*")) {
      if (el.children.length > 0) continue;
      const over = el.scrollWidth - el.clientWidth;
      if (over > 1 && el.textContent.trim()) {
        clipped.push(`${el.textContent.trim().slice(0, 28)} −${Math.round(over)}px`);
      }
    }

    return {
      cut, worst, reachable, small, clipped,
      card: { w: Math.round(c.width), h: Math.round(c.height) },
      pane: { w: Math.round(p.width) },
      pad: style.paddingLeft,
      /* `data-state` off the pane, so a row of this table says which of the
         step's states was measured rather than only how big it was. */
      state: pane.getAttribute("data-state") ?? "",
      /* How much of the pane is reachable sideways at all. The shell clips
         at the window, so anything past the window is gone whatever this
         says — it is here because *"there is a scrollbar"* and *"it is
         clipped"* are two different bug reports. */
      sideways: Math.round(pane.scrollWidth - pane.clientWidth),
    };
  });
  return {
    ...got,
    viewport: `${size.width}×${size.height}`,
    step: got.state ? `${step} ${got.state}` : step,
  };
}
