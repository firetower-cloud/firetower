/**
 * The Billing pane and both its sheets, measured in mobile Safari's own
 * engine.
 *
 *   pnpm build && node scripts/measure-billing.mjs
 *   WIDTHS=390x844,375x667 node scripts/measure-billing.mjs
 *
 * **WebKit, and the built bundle, because a clip is a layout fact.** The
 * flow next door was 78px off screen at 390 with every unit test green: a
 * flex item with no `min-width` floors at its min-content and the shell above
 * it is `overflow-hidden`, so the right of the screen was simply cut off with
 * nothing to scroll to. jsdom computes no layout and would have said nothing
 * about it. `measure-onboarding.mjs` is this script's older sibling and the
 * argument there is the argument here.
 *
 * This pane has two of its own reasons to be measured rather than reasoned
 * about:
 *
 * * **every sheet in the product is `w-[29rem]`**, which is 464px — 74px
 *   wider than the viewport the owner reads on. The fix is one utility, and
 *   this is what says whether it worked.
 * * **`.pg` is `padding: 52px 44px 64px` at every width**, which is 88px of
 *   furniture around 302px of content at 390. The pane shell eleven
 *   configuration screens share had never had a narrow rule.
 *
 * What it prints, per screen and per width:
 *
 * * **off screen** — anything whose box crosses the viewport's right edge,
 *   and the widest offender. The number that was 78px.
 * * **scrolls x** — whether the document can be scrolled sideways at all,
 *   which is the same fault seen from the other end.
 * * **content** — the width left for content inside `.pg` once its padding
 *   is taken off.
 * * **under 44** — every control shorter than a fingertip, split into the
 *   ones this design drew and the ones it inherited.
 *
 * ## What it fails on, and what it only reports
 *
 * **It fails on a clip and on a sideways scroll, at any width.** Those are
 * faults wherever they come from.
 *
 * **It reports tap targets and fails only on this design's own.** Almost
 * every control under 44px at 390 is a shape that already ships and is drawn
 * on a dozen other screens — `.out` is 36px and is what *Talk to us* wears,
 * `.btn` is 33px and is every sheet's footer, the rail's glyphs are 34px.
 * Failing on those would make this script a gate on a decision nobody has
 * taken about the whole product. What it does hold is the two things the
 * approved design claims for itself: a seat tile is 56px, and the stepper's
 * buttons take `.first`'s own `max-[560px]` rule and grow to 44.
 *
 * ## One thing this measured and did not fix
 *
 * **With the panel pinned, every configuration pane is 80px wide at 390.**
 * The rail and its panel take about 310px of a 390px window and nothing
 * folds them, so Usage is cut off by 362px, People by 222 and this pane by
 * 120 — measured, on the shipped bundle, before any of this work. It is a
 * standing fault of the shell rather than of any pane, and it is reported
 * rather than fixed here because the fix is a decision about the whole
 * chrome. So this script folds the panel, which is what `⌘\` does, and
 * measures the pane at the width it is then given.
 */
import { createServer } from "node:http";
import { readFileSync, existsSync } from "node:fs";
import { extname, join, normalize } from "node:path";
import { webkit } from "playwright-core";

const DIST = new URL(`../${process.env.DIST ?? "dist"}/`, import.meta.url).pathname;
const WIDTHS = (process.env.WIDTHS ?? "390x844,375x667")
  .split(",")
  .filter((s) => s.includes("x"))
  .map((s) => s.split("x").map(Number))
  .map(([width, height]) => ({ width, height }));
/** The desk, which must not have moved. */
const DESK = process.env.DESK ?? "1280x824";
const [DW, DH] = DESK.split("x").map(Number);

if (!existsSync(join(DIST, "index.html"))) {
  console.error("no dist/ — run `pnpm build` first");
  process.exit(1);
}

const TYPES = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".css": "text/css",
  ".woff2": "font/woff2",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".json": "application/json",
};

const site = createServer((req, res) => {
  const path = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname)).replace(
    /^(\.\.[/\\])+/,
    "",
  );
  const file = join(DIST, path === "/" ? "index.html" : path);
  const on = existsSync(file) && extname(file) ? file : join(DIST, "index.html");
  res.writeHead(200, { "content-type": TYPES[extname(on)] ?? "application/octet-stream" });
  res.end(readFileSync(on));
});
await new Promise((go) => site.listen(0, "127.0.0.1", go));
const origin = `http://127.0.0.1:${site.address().port}`;

const ORG = "o_acme";

/** Five seats, two members and one invitation out: two free. */
const USERS = [
  { id: "u_kevin", username: "Kevin Piacentini", slug: "kevin", email: "ana@acme.com", role: "admin", orgId: ORG, mustChangePassword: false, disabled: false },
  { id: "u_ana", username: "Ana Moreau", slug: "ana", email: "a@acme.com", role: "member", orgId: ORG, mustChangePassword: false, disabled: false },
];
const INVITATIONS = [
  { id: "i_sam", email: "sam@acme.com", role: "member", orgId: ORG, invitedBy: "kevin", createdAt: "2026-12-06T12:00:00Z", expiresAt: "2026-12-20T12:00:00Z" },
];

const subscription = (seats, over = {}) => ({
  orgId: ORG,
  stripeSubscriptionId: "sub_1",
  plan: "team",
  seats,
  priceCentsPerSeat: 1500,
  monthlyCents: seats * 1500,
  currency: "USD",
  status: "active",
  currentPeriodEnd: "2027-01-14T12:00:00Z",
  cancelAtPeriodEnd: false,
  ...over,
});

const ME = {
  user: USERS[0],
  organization: { id: ORG, name: "Acme" },
  organizations: [{ id: ORG, name: "Acme", role: "admin" }],
  current: { id: ORG, name: "Acme" },
  canManageBilling: true,
  canRentMachines: false,
  mustSubscribe: false,
};
const BOOT = {
  version: "0.82.0",
  eventsPath: "/events",
  authModes: ["password"],
  organization: "Acme",
  billingUrl: "https://firetower.com/new-organisation",
};

const browser = await webkit.launch();
const rows = [];

/* The four classes the catalogue publishes — `fixtures/machines-v1.json`
   is the same four, and `pricePerMonth` is 730 hours of the rate because
   that is what a customer pays. `Linux x86 Small EU` is the cheapest, so
   it is the name the *From …* row carries. */
const klass = (code, displayName, architecture, cpus, memoryMb, diskGb, micros) => ({
  code, region: "eu", regionLabel: "Europe", kind: "general", architecture, displayName,
  cpus, memoryMb, diskGb,
  pricePerMonth: { cents: Math.round((micros * 730) / 10_000), currency: "USD" },
  pricePerHour: { micros, currency: "USD" },
  term: "prorated", inStock: true,
});
const SHAPES = [
  klass("linux-x86-small-eu", "Linux x86 Small EU", "x86", 2, 4096, 40, 16_000),
  klass("linux-x86-standard-eu", "Linux x86 Standard EU", "x86", 4, 8192, 80, 34_000),
  klass("linux-arm-large-eu", "Linux ARM Large EU", "arm", 8, 16_384, 160, 70_000),
  klass("linux-x86-xlarge-eu", "Linux x86 Extra large EU", "x86", 16, 32_768, 640, 310_000),
];

async function open(size, { plan = subscription(5), hash = "#/configuration/billing" } = {}) {
  const page = await browser.newPage({ viewport: size, colorScheme: "dark", deviceScaleFactor: 2 });
  page.on("pageerror", (e) => console.log("  pageerror:", String(e).slice(0, 200)));
  await page.addInitScript(
    ([where, org]) => {
      window.localStorage.setItem(
        "firetower.servers",
        JSON.stringify([
          { serverId: org, url: where, org: "Acme", user: "kevin", token: "tok", addedAt: "2026-12-13T00:00:00Z", kept: true },
        ]),
      );
      window.localStorage.setItem("firetower.which", org);
      /* **The panel folded away, which is what a 390px tab is.** The rail
         and its panel take about 310px of a 390px window, so with the panel
         pinned every configuration pane gets 80px of column and every one of
         them is cut off — Usage by 362px, People by 222px, this one by 120.
         That is a standing fault of the shell rather than of any pane, it
         predates this work, and it is reported rather than fixed here.

         What this script is for is the pane's **own** layout at the width
         the owner reads it at, which is the width the approved design draws
         its phone frames at. So the panel is folded, and `⌘\` is what folds
         it by hand. */
      window.localStorage.setItem("firetower.panel", JSON.stringify({ chrome: false, work: false }));
    },
    [origin, ORG],
  );
  await page.route("**/api/**", (route) => {
    const path = new URL(route.request().url()).pathname;
    const send = (body, status = 200) =>
      route.fulfill({ status, contentType: "application/json", body: JSON.stringify(body) });
    if (path === "/api/v1/bootstrap") return send({ ...BOOT, publicUrl: origin });
    if (path === "/api/v1/auth/me") return send(ME);
    if (path === "/api/v1/setup")
      return send({ needsPassword: false, needsOrganization: false, needsGithub: false, completed: true, organization: "Acme", publicUrl: origin });
    if (path === `/api/v1/organizations/${ORG}/subscription`) return send(plan);
    if (path === "/api/v1/users") return send(USERS);
    if (path === "/api/v1/invitations") return send(INVITATIONS);
    /* **The catalogue, so the cloud-machines row is actually drawn.** It
       fell through to `[]` and the row is absent on an empty catalogue —
       so the longest string on that row was being measured by measuring
       nothing, which is a clipping check that cannot fail. These are the
       four classes `fixtures/machines-v1.json` publishes; the floor is the
       first and its name is what the row carries. */
    if (path === "/api/v1/machines/shapes") return send(SHAPES);
    if (path.endsWith("/subscription/seats"))
      /* A plausible quote, so the money row and the credit line are drawn at
         their real length rather than as a skeleton. */
      return send({ preview: { amountDueCents: -1403, monthlyCents: 6000, currency: "USD", nextInvoiceAt: null }, applied: false, subscription: null });
    return send([], 200);
  });
  await page.goto(`${origin}/${hash}`, { waitUntil: "load" });
  return page;
}

try {
  for (const size of [...WIDTHS, { width: DW, height: DH }]) {
    /* ── the pane ───────────────────────────────────────────────────── */
    let page = await open(size);
    await page.waitForSelector('[data-testid="billing-pane"]', { timeout: 20_000 });
    await page.waitForSelector('[data-testid="seat-grid"]', { timeout: 20_000 });
    await page.waitForTimeout(200);
    rows.push(await measure(page, size, "pane"));

    /* ── the change-seats sheet, which is the 464px one ──────────────── */
    await page.click('[data-testid="seats-reduce"]');
    await page.waitForSelector('[data-testid="reduce-seats-sheet"]', { timeout: 20_000 });
    await page.waitForTimeout(200);
    rows.push(await measure(page, size, "change seats"));
    /* And at the floor, where the way-forward row appears. */
    await page.click('[data-testid="reduce-less"]');
    await page.click('[data-testid="reduce-less"]');
    await page.waitForTimeout(400);
    rows.push(await measure(page, size, "change seats · floor"));
    await page.close();

    /* ── the invitation sheet, with the strip and the money row ──────── */
    page = await open(size, { plan: subscription(3, { monthlyCents: 4500 }) });
    await page.waitForSelector('[data-testid="seat-add"]', { timeout: 20_000 });
    await page.click('[data-testid="seat-add"]');
    await page.waitForSelector('[data-testid="invite-sheet"]', { timeout: 20_000 });
    await page.waitForTimeout(400);
    rows.push(await measure(page, size, "invite · buying a seat"));
    await page.close();

    /* ── fifty seats, where the grid and the strip are longest ───────── */
    page = await open(size, { plan: subscription(50, { monthlyCents: 75_000 }) });
    await page.waitForSelector('[data-testid="seat-grid"]', { timeout: 20_000 });
    await page.waitForTimeout(200);
    rows.push(await measure(page, size, "pane · 50 seats"));
    await page.close();
  }
} finally {
  await browser.close();
  site.close();
}

const pad = (s, n) => String(s).padEnd(n);
console.log(
  "\n" +
    pad("viewport", 11) +
    pad("screen", 26) +
    pad("off screen", 16) +
    pad("scrolls x", 11) +
    pad("content", 10) +
    pad("under 44 · ours", 22) +
    pad("under 44 · inherited", 34) +
    "text clipped · this pane",
);
for (const r of rows) {
  console.log(
    pad(r.viewport, 11) +
      pad(r.screen, 26) +
      pad(r.cut ? `${r.cut}px ${r.worst}` : "none", 16) +
      pad(r.sideways ? `${r.sideways}px` : "no", 11) +
      pad(r.content ? `${r.content}px` : "-", 10) +
      pad(r.ours.length ? r.ours.join(", ") : "none", 22) +
      pad(r.small.length ? r.small.join(", ").slice(0, 32) : "none", 34) +
      ((r.clipped ?? []).length ? r.clipped.join(", ") : "none"),
  );
}
/* **Tap targets are only asked about below the breakpoint**, which is the
   rule `.first` already follows: a pointer is not a fingertip, and a 30px
   stepper button on a desk is correct. And only this design's own, for the
   reason in the header. */
const bad = rows.filter(
  (r) => r.cut > 0 || r.sideways > 0 || (r.width <= 560 && r.ours.length) || (r.clipped ?? []).length,
);
console.log(
  bad.length
    ? `\n${bad.length} row(s) still wrong`
    : "\nnothing off screen, nothing scrolls sideways, and every control this " +
        "design drew is 44px below 560",
);
process.exit(bad.length ? 1 : 0);

/** One screen, measured where it is drawn. */
async function measure(page, size, screen) {
  const got = await page.evaluate(() => {
    /* **Against the window, because the window is what clips.** `App.tsx`
       wraps the pane in `overflow-hidden` at full width and `styles.css`
       says `html, body, #root { height: 100%; overflow: hidden }`, so the
       edge that takes the pixels is the viewport's. */
    const edge = document.documentElement.clientWidth;
    let cut = 0;
    let worst = "";
    for (const el of document.querySelectorAll("body *")) {
      const box = el.getBoundingClientRect();
      if (box.width === 0 && box.height === 0) continue;
      const over = Math.round(box.right - edge);
      if (over > cut) {
        cut = over;
        worst = (el.getAttribute("data-testid") || el.className || el.tagName).toString().slice(0, 28);
      }
    }

    /* The same fault from the other end: a document that can be dragged
       sideways is one whose content did not fit. */
    const sideways = Math.max(
      0,
      Math.round(document.documentElement.scrollWidth - document.documentElement.clientWidth),
    );

    /* What `.pg` leaves for content once its own padding is taken off. */
    const pg = document.querySelector(".pg");
    const content = pg
      ? Math.round(
          pg.getBoundingClientRect().width -
            parseFloat(getComputedStyle(pg).paddingLeft) -
            parseFloat(getComputedStyle(pg).paddingRight),
        )
      : 0;

    /* Every control a finger has to find, and whether it is big enough. A
       sheet is drawn over the pane, so when one is open only the sheet's
       controls are asked about — the ones underneath cannot be pressed. */
    const sheet = document.querySelector('[role="dialog"]');
    const within = sheet ?? document.body;
    const small = [];
    /* The ones this design drew, told apart by the ids it published. */
    const ours = [];
    const MINE = /^(seat-|reduce-(less|more)|invite-seat|machines-all)/;
    for (const el of within.querySelectorAll("button, a[href], input, [role='button']")) {
      const box = el.getBoundingClientRect();
      if (box.width === 0 && box.height === 0) continue;
      if (box.height < 44) {
        const id = el.getAttribute("data-testid") ?? "";
        const name = (id || el.getAttribute("aria-label") || el.textContent || el.tagName)
          .toString()
          .trim()
          .slice(0, 22);
        const said = `${name} ${Math.round(box.height)}px`;
        if (name && !small.includes(said)) small.push(said);
        if (MINE.test(id) && !ours.includes(said)) ours.push(said);
      }
    }
    /* **Text that does not fit the box it is in.** `cut` cannot see this:
       a column with `min-width: 0` never overflows the window, it
       ellipsises inside its own cell — so a row losing the end of its
       words is invisible to every other number here. `measure-onboarding`
       grew the same column for the same reason, after an 18px clip
       shipped. It matters on this pane because the cloud-machines row now
       carries a class name under its label, and a class name is the thing
       that says `ARM`.

       **Split the way the tap targets are**, because the chrome clips at
       every width including the desk — the organisation's own name does,
       at 1280 — and a column that counted that would be reporting the
       shell to somebody reading about this pane. Inside the pane or the
       open sheet is this design's; anything else is inherited. */
    const clipped = [];
    const inherited = [];
    const mine = sheet ?? document.querySelector('[data-testid="billing-pane"]');
    for (const el of document.querySelectorAll("body *")) {
      if (el.children.length > 0) continue;
      const over = el.scrollWidth - el.clientWidth;
      if (over > 1 && el.textContent.trim()) {
        const said = `${el.textContent.trim().slice(0, 24)} −${Math.round(over)}px`;
        (mine && mine.contains(el) ? clipped : inherited).push(said);
      }
    }

    return { cut, worst, sideways, content, small, ours, clipped, inherited };
  });
  return { viewport: `${size.width}×${size.height}`, width: size.width, screen, ...got };
}
