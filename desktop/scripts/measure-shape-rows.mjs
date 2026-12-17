/**
 * The machine chooser's rows, measured in WebKit at a phone width.
 *
 *   pnpm build && node scripts/measure-shape-rows.mjs
 *   SHEET=420 node scripts/measure-shape-rows.mjs    # a narrower sheet
 *
 * **Why this exists beside `measure-onboarding.mjs`.** That script walks the
 * signup flow and measures the step-3 row, which is reachable by clicking.
 * `Configuration → Machines → Create` is behind a modal inside the
 * authenticated app, and the row this draws — `CreateCloudMachine.ShapeRow`
 * — is the one a customer picks from for the rest of the product's life. It
 * is the surface the hourly rate was added to, so it is the surface that has
 * to be measured.
 *
 * **The markup is the component's, not a copy of it.** It is rendered with
 * the same `renderToStaticMarkup` the component tests use and dropped into a
 * page carrying the built stylesheet, so the classes, the grid and the font
 * are the shipped ones. What it cannot do is prove the modal around it is
 * the width assumed below; `SHEET` carries that assumption out loud.
 *
 * What it prints, per width and per row:
 *
 * * **text clipped** — any leaf whose `scrollWidth` exceeds its `clientWidth`.
 *   A column with `min-width: 0` never overflows its parent, it ellipsises
 *   inside its own cell, so this is the only number that can see a machine's
 *   figures losing their last characters.
 * * **overflow** — the row's own content wider than the row.
 *
 * **Measured headroom, at the time of writing.** The row carries both
 * figures down to a **500px** sheet and breaks at 480px, against a real
 * width of 600px. So the pair sits on it with about 100px to spare, and
 * the thing that would take that away is a narrower sheet rather than a
 * narrower window.
 */
import { createServer } from "node:http";
import { readFileSync, existsSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { webkit } from "playwright-core";

const DIST = new URL(`../${process.env.DIST ?? "dist"}/`, import.meta.url).pathname;
/* **One width by default, because the row has one width.** The sheet is
   fixed, so sweeping viewports prints the same row three times and reads
   like coverage it is not. `880` is the desktop shell's own floor;
   `SHEET=` is the knob that actually moves this row. */
const WIDTHS = (process.env.WIDTHS ?? "880").split(",").map(Number);

/** **The sheet is a fixed `w-[40rem]`**, so the row's width does not depend
 *  on the viewport at all: 640px less the body's `px-5` either side is
 *  600px, at every window size. The widths swept below therefore say
 *  nothing about this row on their own — they are kept because a narrower
 *  *sheet* is the change somebody would reach for if this row ever needed
 *  one, and this is where the answer would be measured.
 *
 *  `SHEET=` overrides it. The desktop shell's own floor is `minWidth: 880`
 *  in `tauri.conf.json`, and the same bundle is served in a browser where
 *  there is no floor — but a fixed-width modal overflows a 390px viewport
 *  whole, which is a property of the modal and not of this row. */
const SHEET = () => Number(process.env.SHEET ?? 600);

if (!existsSync(join(DIST, "index.html"))) {
  console.error("no dist/ — run `pnpm build` first");
  process.exit(1);
}
const css = readdirSync(join(DIST, "assets")).find((f) => f.endsWith(".css"));

/* **The markup comes from the component, rendered by the test runner.**
   Node cannot import `.tsx`, and this repository has no standalone TS
   loader — so `shape-rows.html` is written by
   `src/ui/config/shape-rows.render.test.tsx`, which calls the same
   `renderToStaticMarkup` the component tests use:

       pnpm vitest run src/ui/config/shape-rows.render.test.tsx

   A copy of the markup written here instead would measure a copy. */
const ROWS = process.env.ROWS ?? join(DIST, "shape-rows.html");
if (!existsSync(ROWS)) {
  console.error(
    `no ${ROWS} — run:\n  pnpm vitest run src/ui/config/shape-rows.render.test.tsx`,
  );
  process.exit(1);
}
const rowsHtml = readFileSync(ROWS, "utf8");

const site = createServer((req, res) => {
  if (req.url.endsWith(".css")) {
    res.writeHead(200, { "content-type": "text/css" });
    return res.end(readFileSync(join(DIST, "assets", css)));
  }
  res.writeHead(200, { "content-type": "text/html" });
  res.end(`<!doctype html><html class="dark"><head><link rel="stylesheet" href="/a.css"></head>
    <body><div id="sheet">${rowsHtml}</div></body></html>`);
});
await new Promise((go) => site.listen(0, "127.0.0.1", go));
const origin = `http://127.0.0.1:${site.address().port}`;

const browser = await webkit.launch();
const out = [];
for (const width of WIDTHS) {
  const page = await browser.newPage({ viewport: { width, height: 700 } });
  await page.goto(origin);
  await page.evaluate((w) => {
    document.getElementById("sheet").style.width = `${w}px`;
  }, SHEET());
  await page.waitForTimeout(80);
  out.push(
    ...(await page.evaluate(() => {
      const rows = [];
      for (const box of document.querySelectorAll("[data-code]")) {
        const row = box.querySelector("button");
        const clipped = [];
        for (const el of row.querySelectorAll("*")) {
          if (el.children.length > 0) continue;
          const over = el.scrollWidth - el.clientWidth;
          if (over > 1 && el.textContent.trim()) {
            clipped.push(`${el.textContent.trim()} −${Math.round(over)}px`);
          }
        }
        rows.push({
          code: box.getAttribute("data-code"),
          w: Math.round(row.getBoundingClientRect().width),
          overflow: Math.round(row.scrollWidth - row.clientWidth),
          clipped,
        });
      }
      return rows;
    })),
  );
  for (const r of out) if (r.viewport === undefined) r.viewport = width;
  await page.close();
}
await browser.close();
site.close();

const pad = (s, n) => String(s).padEnd(n);
console.log(
  `\nrows from ${ROWS}\n\n` +
    pad("viewport", 10) + pad("shape", 16) + pad("row", 8) + pad("overflow", 10) + "text clipped",
);
for (const r of out) {
  console.log(
    pad(`${r.viewport}px`, 10) + pad(r.code, 16) + pad(`${r.w}px`, 8) +
      pad(r.overflow > 0 ? `${r.overflow}px` : "none", 10) +
      (r.clipped.length ? r.clipped.join(", ") : "none"),
  );
}
const bad = out.filter((r) => r.overflow > 0 || r.clipped.length);
console.log(bad.length ? `\n${bad.length} row(s) clipped or overflowing` : "\nnothing clipped, nothing overflowing");
process.exit(bad.length ? 1 : 0);
