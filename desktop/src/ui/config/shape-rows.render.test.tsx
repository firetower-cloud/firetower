/**
 * Writes the chooser's rows out as markup, for `scripts/measure-shape-rows.mjs`.
 *
 * **Not an assertion; a renderer.** Node cannot import `.tsx` and this
 * repository carries no standalone TypeScript loader, so the one way to get
 * the *component's own* markup into a measuring script is to render it here
 * — the test runner is the TypeScript pipeline that already exists. A copy
 * of the markup written into the script would measure a copy, and a row's
 * grid is exactly the thing a copy gets wrong.
 *
 *   pnpm vitest run src/ui/config/shape-rows.render.test.tsx
 *   HOURLY=0 pnpm vitest run src/ui/config/shape-rows.render.test.tsx
 *
 * `HOURLY=0` drops `pricePerHour` from every row, so the *with* and
 * *without* columns of a measurement differ by the data and not the build.
 * It writes `dist/shape-rows.html`, beside the stylesheet the script serves.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { ShapeRow } from "./CreateCloudMachine";
import type { Shape } from "~/api/generated/model";

const HOURLY = process.env.HOURLY !== "0";

/* The four classes the catalogue publishes, at the prices it computes and
   with the display names it writes — `fixtures/machines-v1.json` is the
   same four. The longest name is the last one, which is the row a
   measurement is actually about; `Linux ARM Large EU` is the row the rule
   is about, because `ARM` is the end of the string and the end is what an
   ellipsis takes. */
const rung = (
  code: string,
  displayName: string,
  architecture: "x86" | "arm",
  cpus: number,
  memoryMb: number,
  diskGb: number,
  cents: number,
  micros: number,
): Shape => ({
  code,
  region: "eu",
  regionLabel: "Europe",
  kind: "general",
  architecture,
  displayName,
  cpus,
  memoryMb,
  diskGb,
  pricePerMonth: { cents, currency: "USD" },
  ...(HOURLY ? { pricePerHour: { micros, currency: "USD" } } : {}),
  term: "prorated",
  inStock: true,
});

const SHAPES: Shape[] = [
  rung("linux-x86-small-eu", "Linux x86 Small EU", "x86", 2, 4096, 40, 1168, 16_000),
  rung("linux-x86-standard-eu", "Linux x86 Standard EU", "x86", 4, 8192, 80, 2482, 34_000),
  rung("linux-arm-large-eu", "Linux ARM Large EU", "arm", 8, 16_384, 160, 5110, 70_000),
  rung("linux-x86-xlarge-eu", "Linux x86 Extra large EU", "x86", 16, 32_768, 640, 22_630, 310_000),
];

/* The cents are 730 hours of the micros beside them, which is what the
   catalogue computes — a row measured at a price the API does not send is a
   row measured at the wrong width. */
for (const s of SHAPES) {
  const hourly = s.pricePerHour;
  if (hourly && s.pricePerMonth.cents !== Math.round((hourly.micros * 730) / 10_000)) {
    throw new Error(`${s.code}: the monthly figure is not 730 hours of the rate`);
  }
}

describe("the chooser's rows, as markup", () => {
  it("writes them where the measuring script reads them", () => {
    const html = SHAPES.map(
      (shape) =>
        `<div data-code="${shape.code}">` +
        renderToStaticMarkup(<ShapeRow shape={shape} on={false} onPick={() => {}} />) +
        `</div>`,
    ).join("\n");

    const out = join(dirname(fileURLToPath(import.meta.url)), "../../../dist/shape-rows.html");
    mkdirSync(dirname(out), { recursive: true });
    writeFileSync(out, html);

    // A row that rendered nothing would be measured as fitting perfectly.
    expect(html).toContain("linux-x86-xlarge-eu");
    expect(html).toContain(HOURLY ? "/h" : "/mo");
    /* **And the names are in the markup that gets measured.** The row drew
       no name at all until this change, and a measurement of a row with no
       name in it is a measurement of the wrong row — which is the defect
       this file's own note is about, one layer up. */
    for (const shape of SHAPES) expect(html).toContain(shape.displayName);
  });
});
