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

/* The four rungs `20261216000003` seeds, at the prices it computes and with
   the display names it writes. The longest name in the catalogue is the
   last one, which is the row a measurement is actually about. */
const rung = (
  code: string,
  displayName: string,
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
  rung("standard-2x4", "Standard · 2 vCPU · 4 GB", 2, 4096, 40, 1000, 14_858),
  rung("standard-2x8", "Standard · 4 vCPU · 8 GB", 4, 8192, 80, 1500, 22_858),
  rung("standard-4x16", "Standard · 8 vCPU · 16 GB", 8, 16_384, 160, 2700, 42_286),
  rung("standard-8x32", "Standard · 16 vCPU · 32 GB", 16, 32_768, 320, 5000, 80_143),
];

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
    expect(html).toContain("standard-8x32");
    expect(html).toContain(HOURLY ? "/h" : "/mo");
  });
});
