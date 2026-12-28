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
 *   1. `where` and `pay` from the top, which is where the flow now starts.
 *      The question, the `/mo` on the size tiles, and the receipt the owner
 *      drew: a seat with a month on it, a machine with an hour *and* a
 *      month, the rule under it, `Today`, and none of the three rows he
 *      took off. The arithmetic is checked against what the catalogue
 *      actually answered, read off the API in the same pass.
 *   2. `#/organisation/paid` — **a customer's own path back from Stripe**,
 *      through `Gate`'s cloud branch and not through the dev preview. The
 *      `agent` step has to open with an agent already chosen and both marks
 *      drawn; this checks the *first paint*, because the defect it replaces
 *      was an effect correcting the screen a tick later.
 *   3. The other agent, its device code, and **Connect** — watching every
 *      write to `/agent-accounts`, because this path used to make two: one
 *      that got the credential and one that got made the default.
 *   4. `code` on a fresh signup with sixteen repositories on the account:
 *      that the list scrolls inside its own box rather than growing the
 *      page, that the search narrows it, that more than one can be ticked,
 *      and that the button counts them.
 *   5. What is actually imported, and that **nothing is started** — the
 *      whole point of this reframe. A session POST now is a defect.
 *   6. A host with no repositories, and one that refuses — the two
 *      outcomes that used to draw as the same empty box. The third, still
 *      asking, is a race to catch in a browser and is pinned in
 *      `repositories.test.ts` and `code.test.tsx` instead.
 *   7. An import that refuses partway through a selection, which is a
 *      state the step only gained when it started taking more than one:
 *      what landed stays imported, nobody is moved on, and pressing again
 *      does not ask the server for a repository it has already made.
 *   8. **A purchase driven end to end and then reloaded.** The product
 *      writes the held blob and the product clears it, so what the reload
 *      meets is the state the product actually leaves: the return address,
 *      no blob, a paid organisation. It opened at step 1 for that person —
 *      a customer who had just been charged — and walking forward was
 *      refused by Firetower Cloud.
 *   9. The other half of the agent step: a pasted token, where an account
 *      *should* be created.
 *  10. **The two radios on `where`, read out of Chrome**, in both themes and
 *      at rest, hovered, focused and selected. The colour is not in the
 *      component — it arrives through a stylesheet the suite never loads,
 *      which is how an ember disc and a pulsing ember halo shipped on the
 *      first screen of the flow.
 *  11. **My own machine, bought and then skipped**, end to end: the copy,
 *      the counter growing to five, the step's *Do this later*, and then
 *      every screen behind it — the facts card drawing no machine it cannot
 *      claim, the agent step saying there is none rather than promising a
 *      code, nothing asked of `/agent-accounts` against the control plane's
 *      own `localhost`, and `ready`'s third line. A skip that leads to a
 *      different dead end is the defect, not the fix.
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

/**
 * What `leaveForTheProvider` writes before the browser leaves this origin.
 *
 * **No `ask`.** The step that asked for a job is deleted and the key is
 * gone from `Held`. A blob that still carries one is read — `heldFrom`
 * spreads it — but nothing writes one, and this is the writer's shape.
 */
const HELD = JSON.stringify({
  orgId: "o_1",
  name: "Kevin's Firetower",
  seats: 1,
  shape: "small-2x8",
  size: "Small",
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
const asked = [];
page.on("request", (r) => {
  const u = r.url();
  const body = () => { try { return JSON.parse(r.postData() ?? "{}"); } catch { return {}; } };
  if (r.method() === "POST" && u.endsWith("/agent-accounts")) made.push(body());
  if (r.method() === "POST" && /\/agents\/[^/]+\/login$/.test(u)) signedIn.push(body());
  if (r.method() === "PUT" && u.includes("/agent-accounts/")) defaulted.push(u.split("/agent-accounts/")[1]);
  if (r.method() === "POST" && u.endsWith("/api/v1/sessions")) started.push(body());
  /* **Every repository this flow asks to import**, by slug. The count that
     matters on a retry is how many were *asked for*, not how many exist:
     a client holding a stale list asks for one it already has, and the
     server answers with the row it already made, so the list is the same
     size either way. */
  if (r.method() === "POST" && u.endsWith("/api/v1/repos")) asked.push(body().slug);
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
    const list = s.querySelector(".ob-repos");
    const text = (id) => s.querySelector(`[data-testid="${id}"]`)?.innerText ?? null;
    return {
      step: s.getAttribute("data-step"),
      pressed: seg
        ? [...seg.querySelectorAll("button")]
            .filter((b) => b.getAttribute("aria-pressed") === "true")
            .map((b) => b.getAttribute("data-testid"))
        : [],
      marks: seg ? seg.querySelectorAll('svg[data-mark="agent"]').length : 0,
      ids: [...s.querySelectorAll("[data-testid]")].map((e) => e.getAttribute("data-testid")),
      count: text("ob-count"),
      /* What the browser is still holding from the hand-off, which is the
         thing section 7 is about: it is written before leaving this origin
         and cleared once the subscription is recorded. */
      held: window.sessionStorage.getItem("firetower.buying-an-organisation"),
      /* The facts card's title, which held the promise for the whole flow. */
      factsTitle: s.querySelector('[data-testid="ob-facts"] b')?.innerText ?? null,
      /* **And its lines, each with whether it is ticked.** The card is a
         receipt, so a line that is *there* and a line that is *ticked* are
         two different claims and the own-machine defect was the second one:
         *Your own machine ✓* for somebody who had connected nothing. */
      facts: [...s.querySelectorAll('[data-testid="ob-facts"] .f')].map((f) => ({
        text: f.querySelector("span")?.innerText ?? "",
        ok: !!f.querySelector("svg"),
        wait: !!f.querySelector(".wk"),
      })),
      /* The collapsed rows, which are what was *said* rather than what was
         set up — the two come apart when a step is skipped. */
      said: [...s.querySelectorAll('[id^="ob-said-"]')].map((e) => e.innerText),
      /* The receipt, cell by cell rather than as one blob, so an assertion
         about the hourly column cannot be satisfied by the monthly one. */
      receipt: {
        seats: text("ob-seats-price"),
        machine: text("ob-machine-price"),
        rate: text("ob-machine-rate"),
        note: text("ob-machine-note"),
        today: text("ob-today-amount"),
        go: text("ob-continue"),
      },
      /* **The list's own box, measured.** `scrollHeight > clientHeight` is
         the whole of *it scrolls inside itself*, and `clientHeight` under
         the viewport is the whole of *the page did not grow instead*. */
      list: list
        ? { rows: list.querySelectorAll("button").length, box: list.clientHeight, all: list.scrollHeight }
        : null,
      rows: [...s.querySelectorAll('[data-testid^="ob-repo-"]')].map((b) => ({
        slug: b.getAttribute("data-testid").replace("ob-repo-", ""),
        on: b.getAttribute("data-on") === "true",
      })),
      /* Whether the button that ends the step is where somebody can press
         it without scrolling, which is what the owner reported. */
      buttonInView: (() => {
        const b = s.querySelector('[data-testid="ob-continue"]');
        return b ? b.getBoundingClientRect().bottom <= window.innerHeight : null;
      })(),
      text: s.innerText,
    };
  });

/**
 * **What the two radios on `where` are actually painted**, read out of
 * Chrome rather than off the stylesheet.
 *
 * The suite cannot see this: `where.test.tsx` renders the component and the
 * colour arrives through a stylesheet it never loads. That is precisely how
 * an ember disc and a pulsing ember halo shipped on the first screen of the
 * flow — `.ob-pick .dot` named itself after the home's workspace mark,
 * overrode its width, its height and its radius, and never its background.
 *
 * `::after` is read as well as the element: the halo was a pseudo-element,
 * so an assertion about the dot alone is green over it.
 */
const inkOn = () =>
  page.evaluate(() => {
    const read = (el, pseudo) => {
      const cs = getComputedStyle(el, pseudo);
      return {
        background: cs.backgroundColor,
        boxShadow: cs.boxShadow,
        content: pseudo ? cs.content : null,
        animation: pseudo ? cs.animationName : null,
      };
    };
    return [...document.querySelectorAll(".ob-pick")].map((pick) => {
      const mark = pick.querySelector(".tick") ?? pick.querySelector(".dot");
      return {
        testid: pick.querySelector("button")?.getAttribute("data-testid"),
        on: pick.getAttribute("data-on"),
        cls: mark?.className ?? null,
        self: mark ? read(mark, null) : null,
        after: mark ? read(mark, "::after") : null,
        hover: null,
      };
    });
  });

/** Every ember the step paints, element and pseudo-element alike. */
const emberOn = () =>
  page.evaluate(() =>
    [...document.querySelectorAll("[data-step] *")].flatMap((el) =>
      [null, "::before", "::after"].flatMap((pseudo) => {
        const cs = getComputedStyle(el, pseudo);
        const ink = [cs.backgroundColor, cs.color, cs.boxShadow, cs.borderColor].join(" ");
        return /rgb\(255,\s*94,\s*26\)/.test(ink)
          ? [`${el.className?.toString?.().slice(0, 30)}${pseudo ?? ""}`]
          : [];
      }),
    ),
  );

await page.addInitScript(
  ([registry, held]) => {
    window.localStorage.setItem("firetower.servers", registry);
    window.localStorage.setItem("firetower.scope", "o_1");
    /* **Seeded on every document, except where a section is driving the
       real hand-off.** This runs before each load, so a blob the product
       has just cleared comes straight back — which is what the whole flow
       wants when the round trip is being stood in for, and exactly what
       must not happen when the thing under test is a reload *after* the
       blob was spent. The flag lives in `localStorage`, so it survives the
       reload it is there for. */
    if (window.localStorage.getItem("shoot.hold-the-purchase") !== "no") {
      window.sessionStorage.setItem("firetower.buying-an-organisation", held);
    }
  },
  [REGISTRY, HELD],
);

/** Whether the harness stands in for the hand-off, or the product does it. */
const seedTheHeldPurchase = (on) =>
  page.evaluate(
    (v) => window.localStorage.setItem("shoot.hold-the-purchase", v),
    on ? "yes" : "no",
  );

/* ── 1 · The top of the flow: where, then pay ─────────────────────────
   `#/organisation/pay` with a memberless cloud account is `Gate`'s own
   route to the flow — the same branch a new customer lands on, not the dev
   preview. The held blob is seeded on every document, but `heldReturn()`
   wants `#/organisation/paid`, so this opens at step 1. */

console.log("\nthe flow from the top, at #/organisation/pay");
await scene("cloud");
await page.goto(`${WEB}/#/organisation/pay`, { waitUntil: "networkidle" });
await page.waitForTimeout(1200);

const first = await look();
ok(first?.step === "where", `opens on where, not on a job (${first?.step})`);
/* **The step that asked for a job is gone, and so is the counter it
   padded.** Four counted steps on the rented path, where there were five. */
ok(first?.count === "1 of 4", `and it is step 1 of 4 (${first?.count})`);
ok(
  first?.text.includes("Where should your agents run?"),
  "it asks where the agents run, with no it to point at",
);
/* **Machine, which the whole own-machine path now says.** It read
   *computer* against *A Firetower machine* one line below it. */
ok(first?.text.includes("They need a machine that stays on."), "and says why they need one");
ok(!/first job|What should we do/i.test(first?.text ?? ""), "nothing asks for a first job");

/* **No Back on the first step, and this is the screen that proves why.**

   It drew one, and the chevron went to `sign` — `Connect`'s step, which
   `Flow` has no body for — so a customer pressing the first control on the
   first screen got an empty card with nothing on it to leave by. It was
   true of `task` while `task` was first; `where` is what everybody sees.

   Driven rather than asserted in a table because the table and the header
   are two files and a chevron can be right in one and drawn by the other.
   Mutation: restore `at(step, own) > 0` in `hasBack` and this reddens. */
ok(!first?.ids.includes("ob-back"), "the first step draws no Back");

/* **The catalogue, read in the same pass.** Every figure below is checked
   against what the server actually answered rather than against a number
   written into this script. */
const shapes = await (await page.request.get(`${API}/api/v1/machines/shapes`)).json();
const offered = shapes.filter((s) => s.kind === "general" && s.term === "prorated" && s.inStock);
ok(offered.length >= 2, `the chooser has more than one size to compare (${offered.length})`);

/* **`/mo` on the tiles**, which printed a bare figure under a head reading
   `$0.016 an hour`. Checked per shape against the catalogue's own cents. */
const tiles = await page.evaluate(() =>
  Object.fromEntries(
    [...document.querySelectorAll('[data-testid^="ob-size-price-"]')].map((e) => [
      e.getAttribute("data-testid").replace("ob-size-price-", ""),
      e.innerText,
    ]),
  ),
);
for (const shape of offered) {
  const want = `${(shape.pricePerMonth.cents / 100).toLocaleString("en-US", {
    style: "currency",
    currency: shape.pricePerMonth.currency,
    minimumFractionDigits: Number.isInteger(shape.pricePerMonth.cents / 100) ? 0 : 2,
    maximumFractionDigits: Number.isInteger(shape.pricePerMonth.cents / 100) ? 0 : 2,
  }).replace("US$", "$")}/mo`;
  ok(tiles[shape.code] === want, `${shape.code} is ${want} on its tile (${tiles[shape.code]})`);
}
await shot("0-where");

/* **The machine that quotes no hour.** `pricePerHour` is optional on the
   wire, and this is the shape the catalogue publishes without one — so the
   row that follows has a month and nothing else, rather than a figure this
   client worked out by dividing. */
const hourless = offered.find((s) => !s.pricePerHour);
const priced = offered.find((s) => s.pricePerHour);
ok(!!hourless && !!priced, "the catalogue offers one shape with an hour and one without");

await page.getByTestId(`ob-size-${priced.code}`).click();
await page.waitForTimeout(200);
const head = await page.getByTestId("ob-cloud-price").innerText();
ok(head.endsWith("/h"), `the chosen machine's head carries the hour (${head})`);
ok(!/a month|an hour/.test((await look())?.text ?? ""), "and the screen has one register, not two");

await page.getByTestId("ob-continue").click();
await page.waitForTimeout(600);

/* ── 2 · The receipt the owner drew ──────────────────────────────────── */

console.log("\nthe pay card");
const pay = await look();
ok(pay?.step === "pay", `Continue goes to pay (${pay?.step})`);
ok(pay?.count === "2 of 4", `which is step 2 of 4 (${pay?.count})`);
/* **And the step after it does draw one**, so the check above is about the
   front of the flow rather than about a chevron that stopped appearing
   anywhere. It is pressed further down. */
ok(pay?.ids.includes("ob-back"), "the step after it does draw Back");

/* **The figures, against the catalogue and against the plan.** The machine's
   two are the catalogue's own; the seat's is the plan's $15. Nothing here
   multiplies anything. */
const money = (m) =>
  (m.cents / 100)
    .toLocaleString("en-US", {
      style: "currency",
      currency: m.currency,
      minimumFractionDigits: Number.isInteger(m.cents / 100) ? 0 : 2,
      maximumFractionDigits: Number.isInteger(m.cents / 100) ? 0 : 2,
    })
    .replace("US$", "$");
const rate = (r) =>
  (r.micros / 1_000_000)
    .toLocaleString("en-US", {
      style: "currency",
      currency: r.currency,
      minimumFractionDigits: 2,
      maximumFractionDigits: 4,
    })
    .replace("US$", "$");

ok(pay?.receipt.seats === "$15/mo", `one seat is $15/mo (${pay?.receipt.seats})`);
ok(
  pay?.receipt.machine === `${money(priced.pricePerMonth)}/mo`,
  `the machine's month is the catalogue's ${money(priced.pricePerMonth)}/mo (${pay?.receipt.machine})`,
);
ok(
  pay?.receipt.rate === `${rate(priced.pricePerHour)}/h`,
  `and its hour is the catalogue's ${rate(priced.pricePerHour)}/h (${pay?.receipt.rate})`,
);
ok(
  pay?.receipt.note === "Stop it any time. You pay for the hours it runs.",
  `the rule under it says what kind of charge it is (${pay?.receipt.note})`,
);
ok(pay?.receipt.today === "$15", `Today is the seats alone (${pay?.receipt.today})`);
ok(pay?.receipt.go === "Continue", `and the button says Continue (${pay?.receipt.go})`);

/* **THE ARITHMETIC, against the catalogue rather than against this file.**
   What a customer pays has no monthly cap, so for them the hour times 730
   *is* the month. The client never computes it — the two checks above are
   that it printed the catalogue's own figures — and this is the check that
   the catalogue's two figures agree, which is where the arithmetic
   actually lives. */
const hours = 730;
const derived = (priced.pricePerHour.micros * hours) / 1_000_000;
const published = priced.pricePerMonth.cents / 100;
ok(
  Math.abs(derived - published) < 0.02,
  `the catalogue's hour times ${hours} is its month ($${derived.toFixed(2)} vs $${published.toFixed(2)})`,
);

/* **The three rows the owner took off.** Each by its own words, because a
   total that came back as a differently-worded row is the same defect. */
for (const gone of ["Each month", "Charged once it is ready", "a month each", "is charged today"]) {
  ok(!pay?.text.includes(gone), `no "${gone}" on the card`);
}
ok(!pay?.ids.includes("ob-total"), "and no monthly total row");
/* The sum the deleted row stated, which must appear nowhere. */
const summed = money({ cents: 1500 + priced.pricePerMonth.cents, currency: "USD" });
ok(!pay?.text.includes(summed.replace("$", "")), `nothing adds the two to ${summed}`);
await shot("0b-pay");

/* **The right-hand panel's title**, which headed every screen from here on
   with the job somebody had typed and the flow never started. */
ok(pay?.factsTitle === "Your Firetower", `the panel is headed Your Firetower (${pay?.factsTitle})`);

/* **And a machine the catalogue prices by the month alone.** Back to
   `where`, pick the hourless shape, forward again: a month and no hour,
   rather than one divided out of the other. */
await page.getByTestId("ob-back").click();
await page.waitForTimeout(400);
await page.getByTestId(`ob-size-${hourless.code}`).click();
await page.waitForTimeout(200);
await page.getByTestId("ob-continue").click();
await page.waitForTimeout(600);
const noRate = await look();
ok(
  noRate?.receipt.machine === `${money(hourless.pricePerMonth)}/mo`,
  `the hourless shape still states its month (${noRate?.receipt.machine})`,
);
ok(noRate?.receipt.rate === null, `and quotes no hour it would have to invent (${noRate?.receipt.rate})`);
await shot("0c-pay-no-hourly");

/* ── 3 · Back from Stripe ─────────────────────────────────────────────── */

console.log("\nback from the payment, at #/organisation/paid");
await scene("cloud");
/* **`goto` then `reload`.** Only the hash differs from the pass above, and
   a `goto` that changes nothing but the hash does not remount the app — so
   without the reload this photographs the `pay` step the last section left
   on screen. The same trap the two list scenes below carry a note about. */
await page.goto(`${WEB}/#/organisation/paid`);
await page.reload({ waitUntil: "networkidle" });
/* **Deliberately short.** The defect this replaces was an unanswered
   picker on the first paint, corrected once an effect ran. */
await page.waitForTimeout(150);
const arrived = await look();
ok(arrived?.step === "agent", `lands on the agent step (${arrived?.step})`);
ok(arrived?.pressed.length === 1, `one agent chosen on the first paint (${arrived?.pressed.join() || "none"})`);
ok(arrived?.marks === 2, `both marks drawn (${arrived?.marks})`);
ok(arrived?.text.includes("claude setup-token"), "the chosen agent's half is under it");
await shot("1-agent-on-arrival");

/* ── 4 · The other agent, and connecting it ───────────────────────────── */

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

/* ── 5 · Connecting GitHub, on an account that has imported nothing ───── */

console.log("\nconnecting GitHub on a fresh signup");
const fresh = await look();
ok(fresh?.ids.includes("ob-connect-github"), "nothing is connected yet");
ok(fresh?.text.includes("Import your repositories"), "the step states what it does");
ok(
  fresh?.text.includes("Agents can open the ones you import."),
  "and says what importing is for",
);
ok(!/this job|Does it need/i.test(fresh?.text ?? ""), "and points at no job");
ok(fresh?.text.includes("Not now"), "the way past says Not now");
await shot("3-code-no-host");

await page.getByTestId("ob-connect-github").click();
await page.waitForTimeout(5000);
const hosted = await look();
const rows = (hosted?.ids ?? []).filter((i) => i.startsWith("ob-repo-"));
ok(rows.length > 10, `the account's repositories are there, and there are many (${rows.length})`);
ok(!hosted?.ids.includes("ob-no-repos"), "and it does not claim there are none");

/* **The list scrolls inside its own box.** This is the owner's report: with
   fifteen repositories the page grew, and the button that ends the step
   went off the bottom of the window. Both halves measured — the box has
   more in it than it shows, *and* the button is on screen without
   scrolling. */
ok(
  hosted?.list && hosted.list.all > hosted.list.box,
  `the list has more in it than its box shows (${hosted?.list?.box} of ${hosted?.list?.all}px)`,
);
ok(
  hosted?.list && hosted.list.box < 400,
  `and the box is a box rather than the whole list (${hosted?.list?.box}px)`,
);
const pageGrew = await page.evaluate(
  () => document.documentElement.scrollHeight > window.innerHeight + 2,
);
ok(!pageGrew, "the page itself did not grow to fit them");
await shot("4-code-repositories");

/* **Nothing is selected, so there is no button to press.** A dead *Use this
   one* under the list is the half of the reported defect that was about
   the control. */
ok(!hosted?.ids.includes("ob-continue"), "no import button before anything is ticked");

/* **The search narrows it.** Two of the sixteen are under another owner, so
   a query can answer with some rather than with all or none. */
await page.getByTestId("ob-search").fill("kevin/");
await page.waitForTimeout(300);
const found = await look();
ok(found?.rows.length === 2, `searching narrows the list (${found?.rows.length} of ${rows.length})`);
ok(
  found?.rows.every((r) => r.slug.startsWith("kevin/")),
  `and leaves only what matches (${found?.rows.map((r) => r.slug).join()})`,
);
await shot("4b-code-search");

await page.getByTestId("ob-search").fill("kubernetes");
await page.waitForTimeout(300);
const nothing = await look();
ok(nothing?.ids.includes("ob-no-match"), "a query that matches none of them says so");
ok(
  nothing?.text.includes("No repository matches kubernetes."),
  "naming what was typed, which is the thing to change",
);
ok(!nothing?.ids.includes("ob-no-repos"), "and never claims the account has none");
await shot("4c-code-no-match");

/* **More than one, which is what the step is for now.** Ticked across a
   search, because a selection that survives the list being refiltered is
   the thing a person actually does with fifteen repositories. */
await page.getByTestId("ob-search").fill("acme/a");
await page.waitForTimeout(300);
await page.getByTestId("ob-repo-acme/api").click();
await page.waitForTimeout(150);
await page.getByTestId("ob-repo-acme/analytics").click();
await page.waitForTimeout(150);
await page.getByTestId("ob-search").fill("kevin/dot");
await page.waitForTimeout(300);
await page.getByTestId("ob-repo-kevin/dotfiles").click();
await page.waitForTimeout(150);
await page.getByTestId("ob-search").fill("");
await page.waitForTimeout(300);

const picked = await look();
const on = picked?.rows.filter((r) => r.on).map((r) => r.slug).sort() ?? [];
ok(
  JSON.stringify(on) === JSON.stringify(["acme/analytics", "acme/api", "kevin/dotfiles"]),
  `three are ticked, and they survived the search being retyped (${on.join()})`,
);
ok(
  picked?.receipt.go === "Import 3 repositories",
  `the button counts them (${picked?.receipt.go})`,
);
ok(picked?.buttonInView === true, "and it is on screen without scrolling the page");
await shot("4d-code-multi-select");

await page.getByTestId("ob-continue").click();
await page.waitForTimeout(2500);
ok((await look())?.step === "ready", "importing them moves on");
const held = await (await page.request.get(`${API}/api/v1/repos`)).json();
ok(held.length === 3, `all three were imported, not just the first (${held.length})`);
ok(
  held.map((r) => r.slug).sort().join() === "acme/analytics,acme/api,kevin/dotfiles",
  `and they are the three that were ticked (${held.map((r) => r.slug).join()})`,
);
await shot("5-ready");

/* ── 6 · What finishing does, which is no longer starting anything ──── */

/* **The last screen says nothing has started, and nothing has.**

   This is the whole of the reframe. The step used to create a session out
   of the job typed at step 2 and tell somebody *your agent has started on
   its first job* — a promise kept by one call that could fail without
   changing the sentence, in a flow whose own owner reported that nothing
   starts on its own when you reach the end of it.

   Both halves: the words, and the wire. A sentence removed from the copy
   while the call stayed would be half a fix, and a call removed while the
   sentence stayed would be the defect again. */
console.log("\nopening it, which marks the onboarding finished and starts nothing");
const last = await look();
ok(
  last?.text.includes("Everything is connected. Give it a job whenever you like."),
  "the last line is the one that was already honest",
);
ok(
  !/has started on its first job|close this tab/i.test(last?.text ?? ""),
  "and nothing claims an agent is already working",
);
ok(last?.factsTitle === "Your Firetower", `the panel is still Your Firetower (${last?.factsTitle})`);

await page.getByTestId("ob-open").click();
await page.waitForTimeout(2000);
ok(started.length === 0, `no session is started by finishing (${started.length})`);

/* ── 7 · A purchase driven end to end, and the reload after it ─────────

   **The defect this is here for.** The flow decided where to open from
   `heldReturn()` — the return address *and* a held purchase. The address is
   permanent; the blob is single-use, cleared by `recordAndRent` the moment
   the subscription is recorded, and that clearing has to stay, because a
   stale held purchase is how somebody gets charged twice. So the first
   arrival spent the token and a **reload of the same URL** fell through to
   step 1: a customer who had just paid, back at *Where should your agents
   run?*, and refused by Firetower Cloud when they walked forward —
   *This organisation already has a subscription. Nothing was charged.*

   Every other section stands the hand-off in by seeding the blob. This one
   does not: the product writes it, the product clears it, and what is
   checked is the state the product actually leaves behind. That is the
   only arrangement in which the reload means anything. */

console.log("\na purchase from the top, through the provider and back");
await scene("cloud");
await seedTheHeldPurchase(false);
await page.goto(`${WEB}/#/organisation/pay`);
await page.reload({ waitUntil: "networkidle" });
await page.waitForTimeout(1200);

ok((await look())?.step === "where", "a fresh signup starts at the top");
await page.getByTestId(`ob-size-${priced.code}`).click();
await page.waitForTimeout(200);
await page.getByTestId("ob-continue").click();
await page.waitForTimeout(600);
ok((await look())?.step === "pay", "and reaches pay");

/* The name is typed rather than assumed, because what the reload has to
   bring back is **theirs** — the server's record of it, since the blob
   that used to carry it is spent by then. */
const THEIRS = "Kevin's Firetower";
await page.getByTestId("ob-org").fill(THEIRS);
await page.waitForTimeout(150);
await page.getByTestId("ob-continue").click();
/* Out to the stand-in provider on another origin and back, which is a real
   document load each way — `leaveForTheProvider` writes the blob, the page
   leaves, and `#/organisation/paid` is a fresh document. */
await page.waitForTimeout(5000);

const arrival = await look();
ok(arrival?.step === "agent", `the purchase lands past pay (${arrival?.step})`);
ok(arrival?.held === null, "and the held purchase is spent, as it must be");
const recorded = await (await page.request.get(`${API}/api/v1/auth/me`)).json();
ok(recorded?.mustSubscribe === false, "the subscription is recorded");
ok(
  recorded?.organizations?.[0]?.name === THEIRS,
  `and the organisation is the one they named (${recorded?.organizations?.[0]?.name})`,
);
await shot("7-paid-first-arrival");

/* ── and the reload, which is the bug ──────────────────────────────── */

console.log("\nreloading #/organisation/paid with the purchase already made");
await page.reload({ waitUntil: "networkidle" });
await page.waitForTimeout(1500);

const again = await look();
ok(again?.held === null, "there is no held purchase to resume from");
/* **The assertion.** Past `pay`, not at `where`. Stated as the position in
   the order rather than as a step name, so a flow that opened on some
   other screen behind the payment would still fail it. */
const PAST_PAY = ["agent", "code", "ready", "computer"];
ok(
  PAST_PAY.includes(again?.step ?? ""),
  `a reload opens past pay rather than at step 1 (${again?.step})`,
);
ok(again?.step !== "where", `and specifically not back at where (${again?.step})`);
ok(again?.count === "3 of 4", `the counter agrees (${again?.count})`);

/* **And it knows whose Firetower it is**, from the organisation rather than
   from the blob: the `pay` row carries the name they typed. */
ok(
  again?.text.includes(THEIRS),
  `the organisation they named is on screen (${again?.text.slice(0, 60).replace(/\n/g, " ")})`,
);
/* **The machine is named**, from the lease on the fleet, because nothing
   carried the name across. `" machine, starting"` with a leading space is
   the state this replaces, and it is the exact string a customer saw about
   a machine they had just bought. */
ok(
  !/(^|\n)\s+machine,/.test(again?.text ?? ""),
  "and no unnamed machine on the facts card",
);
await shot("7b-paid-after-reload");

/* **There is a way on, and it is not the way back through the payment.**
   Walking forward from step 1 reached `checkout-session`, which Firetower
   Cloud refuses for an organisation that already has a subscription. The
   mock answers that refusal now; nothing on this screen should be asking
   for it. */
ok(
  !again?.text.includes("already has a subscription"),
  "nothing is refusing them about a payment already made",
);
ok(
  (again?.ids ?? []).some((i) => i === "ob-connect" || i === "ob-later" || i === "ob-token"),
  `and the step they are on can be finished (${(again?.ids ?? []).join() || "nothing"})`,
);

/* Back to standing the hand-off in, which is what the sections below
   expect. */
await seedTheHeldPurchase(true);

/* ── 8 · The two outcomes that are not a list ─────────────────────────── */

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

/* ── 9 · An import that refuses halfway ───────────────────────────────
   The step takes a selection now, so *all of them failed* and *some of
   them failed* are different states. `import-refused-after-one` lets the
   first through and refuses the rest, which is the only scene that can
   show the second: what landed stays imported, the server's own sentence
   is drawn, nobody is moved on, and pressing again does not import the
   same repository twice. */

console.log("\nan import that refuses partway through the selection");
await scene("import-refused-after-one");
const before = (await (await page.request.get(`${API}/api/v1/repos`)).json()).length;
await page.goto(`${WEB}/#/onboarding-preview?live=1&step=code`);
await page.reload({ waitUntil: "networkidle" });
await page.waitForTimeout(4000);

for (const slug of ["acme/checkout", "acme/billing", "acme/search"]) {
  await page.getByTestId(`ob-repo-${slug}`).click();
  await page.waitForTimeout(120);
}
ok((await look())?.receipt.go === "Import 3 repositories", "three are selected");

asked.length = 0;
await page.getByTestId("ob-continue").click();
await page.waitForTimeout(2500);
const refused = await look();
ok(refused?.step === "code", `a refusal leaves them on the step (${refused?.step})`);
ok(refused?.ids.includes("ob-repos-trouble"), "and says what went wrong");
ok(
  refused?.text.includes("github.com refused: repository not found"),
  "in the server's own words",
);
const afterOne = await (await page.request.get(`${API}/api/v1/repos`)).json();
ok(
  afterOne.length === before + 1,
  `what landed before the refusal stays imported (${afterOne.length} vs ${before})`,
);
/* **And it stopped at the first refusal** rather than carrying on through
   a host that has already said no three times. */
ok(asked.length === 2, `it stopped asking after the refusal (asked ${asked.join()})`);
await shot("8-import-refused");

/* **Pressing again does not ask for the one that landed.**

   The imported list is re-read after every attempt — `staleTime` is five
   seconds and nothing else refetches it, so without that invalidation the
   client is still holding the list from before the import and asks the
   server for a repository it has already made.

   **Counted as requests, not as rows.** The server answers a duplicate
   with the row it already has, so the list is the same length either way
   and a count of rows is green over both. What differs is what went out
   on the wire. */
const landed = asked[0];
asked.length = 0;
await page.getByTestId("ob-continue").click();
await page.waitForTimeout(2500);
ok(
  !asked.includes(landed),
  `the one that landed is not asked for again (${landed}; asked ${asked.join() || "nothing"})`,
);
ok(asked.length > 0, `and the ones that did not are (${asked.join()})`);
const afterTwo = await (await page.request.get(`${API}/api/v1/repos`)).json();
ok(
  new Set(afterTwo.map((r) => r.slug)).size === afterTwo.length,
  "with nothing in the imported list twice",
);

/* ── 10 · The other half of the agent step ─────────────────────────────
   Codex above is the device-code path. This is the one that pastes a
   token, and it is where an account *should* be created — so that
   "Connect makes no second account" is about the path that already has
   one rather than about a step that stopped creating accounts at all. */

console.log("\npasting a token instead, without ever pressing an agent");
made.length = 0;
defaulted.length = 0;
started.length = 0;
await scene("cloud");
/* **`#/organisation/paid` again and not the preview**, because this pass
   is about the step somebody lands on after paying — the agent picker
   opening with a choice already made. `addInitScript` re-seeds the held
   purchase on every document, so a reload puts it back. */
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

/* **And out the other end with nothing imported**, which is the other way
   through `code` and the second of the two routes to `ready`. The line
   there is the one for somebody who did connect an agent, and it still
   promises nothing: *Not now* is an answer about repositories, not about
   whether work begins. */
await page.getByTestId("ob-no-code").click();
await page.waitForTimeout(800);
const skipped = await look();
ok(skipped?.step === "ready", "on to the end without importing anything");
ok(
  skipped?.text.includes("Everything is connected. Give it a job whenever you like."),
  "and says what is true: it is connected and waiting",
);

/* **Marked finished, and nothing started.** `complete_setup` is the one
   call this step still makes — without it `Gate` draws the self-hoster's
   finishing screen to a cloud customer on the next load. A session POST
   from here is the defect this whole reframe is about. */
const finished = [];
page.on("request", (r) => {
  if (r.method() === "POST" && r.url().endsWith("/api/v1/setup/complete")) finished.push(1);
});
await page.getByTestId("ob-open").click();
await page.waitForTimeout(2000);

ok(started.length === 0, `nothing is started on this route either (${started.length})`);
const setup = await (await page.request.get(`${API}/api/v1/setup`)).json();
ok(setup?.completed === true, `and the onboarding is marked finished (${setup?.completed})`);

/* ── 11 · The ring on the radio, read out of the browser ──────────────
   The owner reported an orange halo on both choices at `where`. `.ob-pick
   .dot` shares its name with the home's workspace mark, which carries
   `--color-ember` and a pulsing `::after`; the onboarding rule overrode the
   width, the height and the radius and never the background, so the
   unselected radio was a solid ember disc and **both** wore the halo.

   `STYLE.md`: *Nothing else may use ember. Not a badge, not a hover, not a
   chart.* `design-handoff.md`: one accent per screen, and ember means an
   agent is waiting on you.

   Driven rather than asserted in a table because the colour is not in the
   component — it arrives through a stylesheet the suite does not load,
   which is how it survived 3,600 tests. Four states, both themes. */

const EMBER = /rgb\(255,\s*94,\s*26\)/;

for (const theme of ["dark", "light"]) {
  console.log(`\nthe radios on where, in ${theme}`);
  await scene("cloud");
  await seedTheHeldPurchase(false);
  await page.goto(`${WEB}/#/organisation/pay`);
  await page.reload({ waitUntil: "networkidle" });
  await page.evaluate((t) => document.documentElement.setAttribute("data-theme", t), theme);
  await page.waitForTimeout(1200);

  ok((await look())?.step === "where", "on the step with the radios");

  const rest = await inkOn();
  ok(rest.length === 2, `both choices are drawn (${rest.length})`);
  /* **The class name, which is the whole defect.** Anything under
     `.ob-pick` called `dot` inherits the ember mark again. */
  ok(
    rest.every((p) => p.cls === "tick"),
    `the mark is a tick and not the home's dot (${rest.map((p) => p.cls).join()})`,
  );
  /* **No halo on either**, which is the part that was on the *selected*
     card too — a fix that only reached the unselected one is not a fix. */
  ok(
    rest.every((p) => p.after.content === "none"),
    `neither radio draws a halo (${rest.map((p) => p.after.content).join()})`,
  );
  ok(
    rest.every((p) => p.after.animation === "none"),
    `and nothing is pulsing (${rest.map((p) => p.after.animation).join()})`,
  );
  /* The unselected one is an empty ring, not a filled disc of any colour. */
  const off = rest.find((p) => p.on === "false");
  ok(
    off?.self.background === "rgba(0, 0, 0, 0)",
    `an unselected radio is an empty ring (${off?.self.background})`,
  );
  ok(!EMBER.test(JSON.stringify(rest)), `no ember on either radio (${theme})`);

  /* **And none anywhere on the step.** The rule is about the screen, not
     about one element, so this is the assertion that catches ember moved
     rather than removed. */
  const embers = await emberOn();
  ok(embers.length === 0, `the step spends no ember at all (${embers.join() || "none"})`);
  await shot(`9-where-radios-${theme}`);

  /* ── the four states, which a ring at rest can hide ────────────────
     The composer shipped with no focus state because its resting ring read
     well enough to pass for one. Hover and focus are read as the deltas
     they are: against the same card in the same render pass. */
  const hdOf = (id) => page.evaluate((i) => {
    const hd = document.querySelector(`[data-testid="${i}"]`);
    const cs = getComputedStyle(hd);
    return { background: cs.backgroundColor, outline: `${cs.outlineStyle} ${cs.outlineWidth} ${cs.outlineColor}` };
  }, id);

  const plain = await hdOf("ob-pick-own");
  await page.getByTestId("ob-pick-own").hover();
  await page.waitForTimeout(200);
  const hovered = await hdOf("ob-pick-own");
  ok(
    hovered.background !== plain.background,
    `hovering a choice says it is pressable (${plain.background} → ${hovered.background})`,
  );

  /* **Landed on by keyboard, and landed on deliberately.**
     `:focus-visible` is a heuristic about how focus arrived, so this has to
     arrive the way a keyboard does. Tab-*away*-and-back rather than tabbing
     forward from the other card: the size grid sits between the two, so
     forward from `ob-pick-cloud` lands on a size tile and reports no ring
     on a control that draws one perfectly well.

     The pointer is parked off the card first, so the delta being read is
     focus rather than a hover left behind by the check above. */
  await page.mouse.move(1380, 60);
  await page.waitForTimeout(150);
  await page.getByTestId("ob-pick-own").focus();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Shift+Tab");
  await page.waitForTimeout(250);
  const focused = await hdOf("ob-pick-own");
  ok(
    await page.getByTestId("ob-pick-own").evaluate((e) => e.matches(":focus-visible")),
    "the choice is what the keyboard is on",
  );
  ok(
    focused.outline.startsWith("solid"),
    `keyboard focus draws a ring of its own (${focused.outline})`,
  );
  /* **Outside, where selection is inside.** Both are bone, so the only
     thing telling them apart is the geometry — and somebody tabbing onto
     the choice they have already made wears both at once. */
  ok(plain.outline.startsWith("none"), `and only when focused (${plain.outline})`);

  await page.getByTestId("ob-pick-own").click();
  await page.waitForTimeout(250);
  const picked = (await inkOn()).find((p) => p.testid === "ob-pick-own");
  ok(picked?.on === "true", "pressing a choice selects it");
  ok(
    picked?.self.background !== "rgba(0, 0, 0, 0)" && !EMBER.test(picked?.self.background ?? ""),
    `a selected radio is filled, and not in ember (${picked?.self.background})`,
  );
  ok((await emberOn()).length === 0, "still no ember with one chosen");
  await shot(`9-where-radios-${theme}-selected`);
}

await page.evaluate(() => document.documentElement.setAttribute("data-theme", "dark"));

/* ── 12 · My own machine, skipped, all the way to the end ─────────────

   The owner's second report: the copy says *machine*, and the step must
   stop blocking — *no need to push back to the onboarding to configure it,
   we can simply let the user continue and configure it later*.

   This drives the **real** own-machine purchase rather than seeding a blob,
   for section 7's reason: `own` rides across the provider in what the
   product writes, and `recordAndRent` reads it to decide which step the
   return lands on. Standing that in would be testing the harness.

   What it is here to catch is everything downstream of the skip. A skip
   that leads to a different dead end is the defect, not the fix. */

console.log("\nmy own machine, bought and then skipped");
await scene("cloud");
await seedTheHeldPurchase(false);
made.length = 0;
signedIn.length = 0;
started.length = 0;
await page.goto(`${WEB}/#/organisation/pay`);
await page.reload({ waitUntil: "networkidle" });
await page.waitForTimeout(1200);

const atTop = await look();
ok(atTop?.step === "where", `starts at the top (${atTop?.step})`);
/* **The copy, on the step that offers it.** */
ok(atTop?.text.includes("My own machine"), "the choice is My own machine");
ok(!/my own computer/i.test(atTop?.text ?? ""), "and nothing still says computer");
ok(
  atTop?.text.includes("They need a machine that stays on."),
  "the subhead says machine too",
);

await page.getByTestId("ob-pick-own").click();
await page.waitForTimeout(250);
/* **Five steps, not four** — choosing your own machine is the one answer
   that changes the length of the flow, and the counter moves with it. */
ok((await look())?.count === "1 of 5", `the counter grows to five (${(await look())?.count})`);
await page.getByTestId("ob-continue").click();
await page.waitForTimeout(600);
ok((await look())?.step === "pay", "and reaches pay");

const OWN_ORG = "Kevin's Own Firetower";
await page.getByTestId("ob-org").fill(OWN_ORG);
await page.waitForTimeout(150);
await page.getByTestId("ob-continue").click();
await page.waitForTimeout(5000);

const onComputer = await look();
ok(onComputer?.step === "computer", `the own-machine purchase lands on computer (${onComputer?.step})`);
ok(onComputer?.text.includes("Connect your machine"), "which asks to connect your machine");
ok(!/connect your computer/i.test(onComputer?.text ?? ""), "and not your computer");
ok(
  onComputer?.text.includes("you@your-machine") ||
    (await page.getByTestId("ob-address").getAttribute("placeholder")) === "you@your-machine",
  "with a machine-shaped placeholder",
);
/* **The step that must stop blocking has a way past it.** */
ok(onComputer?.ids.includes("ob-later"), "and offers Do this later");
await shot("10-machine-step");

/* **Pressed with nothing typed**, which is the state somebody who cannot
   reach their machine right now is actually in. */
await page.getByTestId("ob-later").click();
await page.waitForTimeout(1500);

const afterSkip = await look();
ok(afterSkip?.step === "agent", `skipping goes on to agent (${afterSkip?.step})`);
/* **The facts card draws no machine**, which is the defect this would have
   shipped: `factsFor` ticked *Your own machine ✓* off `own` — the path they
   chose — rather than off a host that exists. */
ok(
  !afterSkip?.facts.some((f) => /machine/i.test(f.text)),
  `no machine on the receipt (${JSON.stringify(afterSkip?.facts)})`,
);
/* **And not the leading-space bug either**, which is the other way this
   card has been wrong twice. */
ok(
  !/(^|\n)\s+machine,/.test(afterSkip?.text ?? ""),
  "and no unnamed machine line",
);
/* **The row they answered stays**, because they did answer it — the row is
   what was said, the card is what was set up, and only the second is a
   claim about a machine. It is also the way back to change the answer. */
ok(
  afterSkip?.said.includes("My own machine"),
  `the where row still echoes their answer (${afterSkip?.said.join(" | ")})`,
);

/* ── the agent step, with no machine behind it ────────────────────────
   The device-code half genuinely needs one: the agent is installed on a
   machine before a code can be asked for. */

await page.getByTestId("ob-agent-Codex").click();
await page.waitForTimeout(2500);

const codeHalf = await look();
ok(codeHalf?.ids.includes("ob-no-machine"), "the code half says there is no machine");
ok(
  codeHalf?.text.includes("This agent signs in on a machine, and there isn't one yet."),
  "in words that are true of it",
);
ok(
  !codeHalf?.ids.includes("ob-code-wait"),
  "and does not promise a code that is never coming",
);
ok(
  !codeHalf?.text.includes("as soon as the machine is ready"),
  "nor wait on a machine that does not exist",
);
/* **And asks for nothing.** This is the assertion the `localhost` mispick
   fails: `/hosts` is not empty for a fresh cloud account — `accounts.rs`
   calls `ensure_host("localhost", …)`, so the control plane's own container
   is on the list — and `hosts.data?.[0]?.id` would have found it ready and
   asked for a device code to install an agent on Firetower itself.

   Mutation: restore `answers.hostId || hosts.data?.[0]?.id || ""` in
   `Flow` and both of these redden. */
ok(made.length === 0, `no account is made against a machine nobody has (${made.length})`);
ok(signedIn.length === 0, `and no sign-in is asked for (${signedIn.length})`);
/* **There is always a way off**, which is what stops this being a dead end
   one step past the skip: no code means no Connect, so the quiet second
   answer is the only control left and it has to be there. */
ok(codeHalf?.ids.includes("ob-later"), "Do this later is still the way on");
ok(!codeHalf?.ids.includes("ob-connect"), "and there is genuinely no Connect to press");
await shot("10-agent-no-machine");

/* **The other half still works**, because it does not want a machine:
   `claude setup-token` runs on their own computer and the token they paste
   is the credential. A skip must not take the one path that still works. */
await page.getByTestId("ob-agent-ClaudeCode").click();
await page.waitForTimeout(800);
const tokenHalf = await look();
ok(tokenHalf?.ids.includes("ob-token"), "the token half is offered with no machine");
ok(!tokenHalf?.ids.includes("ob-no-machine"), "and says nothing about a machine it does not need");

await page.getByTestId("ob-later").click();
await page.waitForTimeout(1200);
ok((await look())?.step === "code", "and on to code");

await page.getByTestId("ob-no-code").click();
await page.waitForTimeout(1000);

/* ── the end of it ────────────────────────────────────────────────── */

const atTheEnd = await look();
ok(atTheEnd?.step === "ready", `the skipped flow reaches the end (${atTheEnd?.step})`);
/* **The third line.** Neither of the other two is true of this person:
   *Everything is connected* is false outright, and *sign in to an agent and
   it can start working* promises an agent with nowhere to run. */
ok(
  atTheEnd?.text.includes("Connect a machine whenever you like and your agents have somewhere to run."),
  `and says what is true of it (${atTheEnd?.text.split("\n").slice(0, 3).join(" / ")})`,
);
ok(
  !atTheEnd?.text.includes("Everything is connected"),
  "rather than telling them everything is connected",
);
ok(
  !atTheEnd?.text.includes("Sign in to an agent whenever you like"),
  "and not the agent line either, because the machine is what blocks",
);
ok(
  !atTheEnd?.facts.some((f) => /machine/i.test(f.text)),
  `the receipt still claims no machine (${JSON.stringify(atTheEnd?.facts)})`,
);
await shot("10-ready-no-machine");

/* **And nothing started**, which is this flow's standing rule. */
ok(started.length === 0, `nothing is started on the skipped route (${started.length})`);
await page.getByTestId("ob-open").click();
await page.waitForTimeout(2000);
const owned = await (await page.request.get(`${API}/api/v1/setup`)).json();
ok(owned?.completed === true, `the onboarding is marked finished (${owned?.completed})`);

/* **Where they configure it afterwards, shown rather than explained.**
   `WhereItRuns`'s `NoMachine` draws *No machine to run on* over **Connect
   one you own** at the moment somebody tries to run something — so the
   product shows the route and no string in the onboarding writes one. This
   is the check that it is actually there for somebody who skipped. */
await scene("no-machines");
await page.goto(`${WEB}/#/`);
await page.reload({ waitUntil: "networkidle" });
await page.waitForTimeout(2500);
const inProduct = await page.evaluate(() => document.body.innerText);
ok(
  /No machine to run on/i.test(inProduct) || /Connect one you own|Add a machine/i.test(inProduct),
  "the product itself offers to connect a machine when there is none",
);
await shot("10-product-no-machine");

/* **The whole flow says machine**, which is the copy half of the report
   checked as a set rather than string by string. */
const saidComputer = await page.evaluate(() => document.body.innerText.match(/\bcomputer\b/gi) ?? []);
ok(
  saidComputer.length === 0,
  `nothing in the product calls it a computer (${saidComputer.join()})`,
);

console.log(`\n${bad === 0 ? "all good" : `${bad} failed`} — screenshots in ${OUT}`);
await browser.close();
process.exit(bad === 0 ? 0 : 1);
