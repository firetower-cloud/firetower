/**
 * The telemetry pane draws the state the rule gives it, and says who sends it.
 *
 * **`telemetryState` had a test and this pane had none**, which is not the
 * same thing: reverting the call site to `q.data?.enabled ?? true` left the
 * whole suite green at 1570 while the pane went back to claiming *on* over a
 * read that had failed, and offering a brick control for a state the server
 * denies. A rule nothing is asserted to consult is a rule that governs
 * nothing — the same shape as `bodyFor` being re-derived inline by the window,
 * and as the security headers' guard never calling `serve`.
 *
 * So each of the three states is rendered. The one that catches the revert is
 * the unread one: the old expression had no way to say it.
 *
 * `renderToStaticMarkup` with a seeded cache — no jsdom, no network.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { Bootstrap } from "~/api/generated/model";
import { getBootstrapQueryKey } from "~/api/generated/meta/meta";
import { getPreviewQueryKey } from "~/api/generated/telemetry/telemetry";
import { Telemetry } from "./Deployment";

/** What `/telemetry/preview` answers, with the field under test varied. */
const preview = (enabled?: boolean) => ({
  enabled,
  endpoint: "https://telemetry.usefiretower.com/v1/digest",
  waiting: 2,
  example: { day: "2026-11-25" },
});

/**
 * What `/bootstrap` answers, with the one field this pane reads varied.
 *
 * **`null` is stated rather than left out.** An absent `billingUrl` and a
 * `billingUrl` of `null` draw the same thing, and only one of them is the
 * claim worth making: *this deployment sells nothing and keeps its switch*.
 * A fixture that omitted the field would pass against a pane that had not
 * read `/bootstrap` at all.
 */
const bootstrap = (billingUrl: string | null): Bootstrap => ({
  version: "0.81.0",
  eventsPath: "/api/v1/events",
  authModes: ["password"],
  billingUrl,
});

function draw(data?: ReturnType<typeof preview>, boot?: Bootstrap): string {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  // Nothing seeded is the read that has not landed, which is one of the three
  // states and the one a defaulted boolean cannot express.
  if (data) cache.setQueryData(getPreviewQueryKey(), data);
  if (boot) cache.setQueryData(getBootstrapQueryKey(), boot);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <Telemetry />
    </QueryClientProvider>,
  );
}

describe("the telemetry pane", () => {
  it("says on, and offers the way off, when the server says on", () => {
    const html = draw(preview(true));
    expect(html).toContain("Turn telemetry off");
    expect(html).toContain("Waiting");
    expect(html).toContain("2 days");
    expect(html).not.toContain("Turn telemetry on");
  });

  it("says off, and offers the way on, when the server says off", () => {
    const html = draw(preview(false));
    expect(html).toContain("Turn telemetry on");
    expect(html).toContain("Nothing is being collected or sent.");
    expect(html).not.toContain("Turn telemetry off");
  });

  /* A successful read with no `enabled` is a server older than the field, and
     collection was on there. The optimistic default survives exactly here. */
  it("reads a server too old to answer as on", () => {
    expect(draw(preview(undefined))).toContain("Turn telemetry off");
  });

  /**
   * **The assertion the revert fails.**
   *
   * `q.data?.enabled ?? true` has no third answer, so a read that had not
   * landed drew *Telemetry on* with a brick *Turn telemetry off* beside it. A
   * switch that cannot read its own position says so instead, and offers the
   * read again rather than a control that would act on a guess.
   */
  it("asserts nothing about a switch it has not read", () => {
    const html = draw();
    expect(html).toContain("Reading whether it is on");
    expect(html).not.toContain("Turn telemetry off");
    expect(html).not.toContain("Turn telemetry on");
  });

  /**
   * And the pane asks the rule, which is a different claim from the rule
   * being right.
   *
   * **A read that *failed* cannot be produced here**, and that is a limit of
   * the harness rather than a choice: a static render performs no fetch, so
   * there is nothing to fail — a cache entry forced into `error` is still
   * reported as pending by a fresh observer. The failed read is the state QA
   * caught the old expression lying about, so it is asserted where it can be:
   * `organisation.test.ts` holds `telemetryState` answering `unread` for it,
   * and this holds that the pane is the thing asking.
   *
   * Source-level, and said so. Swapping the boolean back on its own is
   * behaviourally identical while the early return stands, so there is no
   * render that could tell them apart — what there is to protect is that the
   * rule is consulted at all, and that no second expression quietly answers
   * the same question beside it.
   */
  it("asks the rule rather than keeping a second opinion", () => {
    /* Comments stripped first. Both files that explain this defect quote the
       expression that caused it, and a check that counted those would be
       measuring the explanation rather than the code — which is how the
       `setStage` counter in `connect-stages.test.ts` first read two. */
    const pane = readFileSync(new URL("./Deployment.tsx", import.meta.url), "utf8")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/^\s*\/\/.*$/gm, "");
    expect(pane).toContain("telemetryState({ pending: q.isPending, error: q.error, data: q.data })");
    expect(pane).toContain('if (state === "unread")');
    // The expression that was the defect, in any of its spellings.
    expect(pane).not.toMatch(/enabled\s*\?\?\s*true/);
  });

  /**
   * **A rename moves one word and used to refetch the whole window.**
   *
   * `invalidateQueries()` with no key matches everything this server's cache
   * holds — sessions, workspaces, repositories, machines, skills, profiles and
   * the consumption ledger — a hundred requests and a visible stutter, to
   * change a name. Only two reads carry it: `/auth/me`, which this field and
   * the account screen read, and `/bootstrap`, which the sign-in and switcher
   * screens read. Nothing else on the server knows it.
   *
   * At the source, and comments stripped first for the reason above: the
   * pane renders identically either way, so there is no drawn difference to
   * assert on. That is why it went in unguarded.
   */
  it("invalidates the two reads that carry the name, not the whole cache", () => {
    const pane = readFileSync(new URL("./Deployment.tsx", import.meta.url), "utf8")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/^\s*\/\/.*$/gm, "");
    expect(pane).toContain("getMeQueryKey()");
    expect(pane).toContain("getBootstrapQueryKey()");
    /* The defect in any spelling: a call with nothing to narrow it. */
    expect(pane).not.toMatch(/invalidateQueries\(\s*\)/);
  });
});

/**
 * Who actually posts the digest.
 *
 * It said *the desktop app*, and QA watched a browser tab POST to the gateway
 * while this row denied it. `startCourier` runs in the renderer, so whichever
 * client is open is the courier — there is nothing native on that path. The
 * half that was always true, and is the half somebody on this screen is
 * really asking about, is that the control plane never connects out.
 */
describe("what the pane says about who sends it", () => {
  const html = draw(preview(true));

  it("does not name one client in a product with two", () => {
    expect(html).not.toContain("The desktop app, next time somebody opens it");
  });

  it("names both, and keeps the part about the server", () => {
    expect(html).toContain("this page in a browser");
    expect(html).toContain("machine");
    expect(html).toContain("This server never connects out.");
  });
});

/**
 * Whether the way off is drawn at all, which is the deployment's to answer and
 * not the person's.
 *
 * **The server is where this rule lives** — `set_telemetry_settings` refuses
 * the write on a deployment that sells organisations, and
 * `a_deployment_that_sells_organisations_refuses_to_turn_it_off` is that
 * asserted. What is here is the other half: a client that does not offer what
 * the server would refuse. Deleting every line of it would leave the product
 * correct and rude.
 *
 * **The self-hoster is pinned first and in full**, because that is the
 * constraint that outranks the feature. Almost every Firetower is one, the
 * switch has to keep working on all of them, and the failure this guards is a
 * refusal written slightly too wide. A `sold` that answered `true` for every
 * deployment, or one that read a field `/bootstrap` does not carry, takes the
 * control away from everybody — and both pass a suite that only renders the
 * hosted case.
 */
describe("whether the pane offers a way off at all", () => {
  it("keeps the switch, both ways, where the deployment sells nothing", () => {
    const on = draw(preview(true), bootstrap(null));
    expect(on).toContain("Turn telemetry off");
    expect(on).toContain("Turning it off also discards anything computed and not yet sent.");

    const off = draw(preview(false), bootstrap(null));
    expect(off).toContain("Turn telemetry on");
    expect(off).toContain("Nothing is being collected or sent.");
  });

  it("draws no way off where the deployment sells organisations", () => {
    const html = draw(preview(true), bootstrap("https://usefiretower.com/new"));
    expect(html).not.toContain("Turn telemetry off");
    // Nor the other one, which would be a control for a state it is not in.
    expect(html).not.toContain("Turn telemetry on");
  });

  /**
   * And nothing is written where the control was.
   *
   * A disabled switch with *your administrator has turned this off* under it
   * is the shape this deliberately is not: it answers a question nobody asked
   * and argues with somebody who had not thought to argue. The state is still
   * said — the heading carries *on*, and the rows carry where it goes and how
   * much is waiting — which is what somebody on this pane came for.
   */
  it("says the state, and explains nothing, where there is no control", () => {
    const html = draw(preview(true), bootstrap("https://usefiretower.com/new"));
    expect(html).toContain("Waiting");
    expect(html).toContain("2 days");
    expect(html).toContain("Goes to");

    // The sentence beside the control goes with the control: it is about
    // turning it off, and there is no turning it off here.
    expect(html).not.toContain("Turning it off also discards");
    // Nothing took its place. These are the sentences a later change would
    // most plausibly reach for.
    expect(html).not.toMatch(/administrator has|cannot be turned off|required on|not available on/i);
  });

  /**
   * **On is still offered, so a hosted installation is never stranded off.**
   *
   * The server refuses the write that turns collection *off* and nothing
   * else, so this mirrors it. An installation that somebody switched off
   * before this shipped would otherwise show no control in either direction
   * and have no way back — a rule that was supposed to keep telemetry on
   * holding it off for good.
   */
  it("still offers the way on where a selling deployment is somehow off", () => {
    const html = draw(preview(false), bootstrap("https://usefiretower.com/new"));
    expect(html).toContain("Turn telemetry on");
    expect(html).toContain("Nothing is being collected or sent.");
  });
});
