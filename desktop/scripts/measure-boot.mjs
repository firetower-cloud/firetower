/**
 * What the window is painted in before `theme.ts` runs, and after.
 *
 * **Run against `dist`, never the dev server.** That distinction is the whole
 * reason this file exists. The dev server has no `<link>`: `main.tsx` imports
 * the stylesheet and it is injected once the bundle runs, so `index.html`'s
 * inline block is the only thing styling the page beforehand and any fix to
 * it looks right. The built page puts the stylesheet in the head, where it
 * wins over that inline block at equal specificity in the same layer — so a
 * boot colour can be correct in development and inert everywhere a customer
 * goes. It was, and QA found it.
 *
 * `ui/boot-theme.test.ts` holds the *rule* that makes the two agree and says
 * plainly that it cannot see the cascade. This is the part that can.
 *
 *     pnpm build && pnpm measure:boot
 *
 * It reports, per theme, the ground and ink computed on the first styled
 * frame and again once the bundle has written `data-theme`. A step in dark
 * is the defect; the one remaining step in light is stated rather than
 * hidden, because nothing can know that preference before the script that
 * reads it runs.
 */
import { chromium } from "playwright-core";
import http from "node:http";
import { readFileSync, existsSync } from "node:fs";

const PORT = Number(process.env.PORT ?? 4355);
/** How long the bundle is parked for, so the styled-but-scriptless frame can be read. */
const HOLD = 1_500;

if (!existsSync("dist/index.html")) {
  console.error("No dist/. Run `pnpm build` first — the dev server cannot answer this.");
  process.exit(1);
}

const server = http.createServer((req, res) => {
  const path = new URL(req.url, "http://x").pathname;
  const json = (body, code = 200) => {
    res.writeHead(code, { "content-type": "application/json" });
    res.end(JSON.stringify(body));
  };
  if (path === "/api/v1/bootstrap")
    return json({ version: "0", eventsPath: "/e", organization: "Acme", authModes: [], billingUrl: null });
  if (path.startsWith("/api/v1/auth/me"))
    return json({
      user: { id: "u", username: "k", email: "k@a", role: "admin", mustChangePassword: false },
      organizations: [{ id: "o", name: "Acme", role: "admin" }],
      current: { id: "o", name: "Acme" },
      mustSubscribe: false,
    });
  if (path.startsWith("/api/v1/setup"))
    return json({ needsOrganization: false, completed: true, organization: { id: "o", name: "Acme" } });
  if (path.startsWith("/api/v1/")) return json([]);
  const file = `dist${path === "/" ? "/index.html" : path}`;
  if (!existsSync(file)) {
    res.writeHead(200, { "content-type": "text/html" });
    return res.end(readFileSync("dist/index.html"));
  }
  const type = file.endsWith(".js")
    ? "text/javascript"
    : file.endsWith(".css")
      ? "text/css"
      : file.endsWith(".svg")
        ? "image/svg+xml"
        : "text/html";
  res.writeHead(200, { "content-type": type });
  res.end(readFileSync(file));
});
await new Promise((r) => server.listen(PORT, r));

const browser = await chromium.launch({ channel: "chrome" }).catch(() => chromium.launch());
const painted = () =>
  ({
    ground: getComputedStyle(document.documentElement).backgroundColor,
    ink: getComputedStyle(document.body).color,
    attribute: document.documentElement.getAttribute("data-theme"),
  });

let stepped = false;
for (const theme of ["dark", "light"]) {
  const ctx = await browser.newContext({ viewport: { width: 900, height: 600 } });
  const page = await ctx.newPage();
  /* The bundle is parked so the styled-but-scriptless frame can be read.
     Everything else — including the stylesheet — is served normally, which
     is the state this is about. */
  await page.route(`http://localhost:${PORT}/assets/*.js`, async (route) => {
    await new Promise((r) => setTimeout(r, HOLD));
    await route.continue();
  });
  await page.addInitScript((t) => {
    localStorage.setItem("firetower.theme", t);
    localStorage.setItem(
      "firetower.servers",
      JSON.stringify([
        { url: location.origin, serverId: "s", org: "Acme", user: "k", token: "t", addedAt: new Date().toISOString() },
      ]),
    );
  }, theme);

  await page.goto(`http://localhost:${PORT}/`, { waitUntil: "commit" });
  await page.waitForTimeout(HOLD / 2);
  const before = await page.evaluate(painted);
  await page.waitForFunction(() => document.documentElement.hasAttribute("data-theme"), { timeout: 15_000 });
  await page.waitForTimeout(200);
  const after = await page.evaluate(painted);

  const step = before.ground !== after.ground || before.ink !== after.ink;
  if (theme === "dark" && step) stepped = true;
  console.log(
    `${theme.padEnd(6)} before ${before.ground} / ${before.ink} (data-theme=${before.attribute})\n` +
      `       after  ${after.ground} / ${after.ink} (data-theme=${after.attribute})\n` +
      `       step   ${step ? "YES" : "none"}${theme === "light" && step ? "  (expected: the preference is not readable before the script that reads it)" : ""}`,
  );
  await ctx.close();
}

await browser.close();
server.close();
if (stepped) {
  console.error("\nThe dark window changes colour under the waiting surface.");
  process.exit(1);
}
