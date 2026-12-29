/**
 * The two run surfaces, and the sentence they both used to get wrong.
 *
 * **It said *No runs yet* about a history it had been refused.** `runs` is
 * `history.data ?? []`, so every way that read can fail arrived at the panel
 * as zero rows — and the heading above it counts the real total off
 * `GET /schedules/{id}`, which is a different request and was answered. So
 * the screen stated a falsehood with the number contradicting it one line up.
 *
 * It became routine when `Gate` let an unpaid administrator into
 * `/schedules`: the list and one schedule are open from behind the paywall
 * and `/schedules/{id}/runs` is not, so this is the first screen in the
 * product that normally draws a schedule whose history it may not read. It
 * was never only the paywall — a 500, a dropped connection or a revoked
 * session all produced the same sentence.
 *
 * **Both faces, because both had it.** `ScheduleDetail`'s `History` said *No
 * runs yet*; `SchedulesPage`'s `AllRuns` said *Nothing has run yet.* — the
 * same positive claim about a fleet whose history nobody had been able to
 * ask about. The second is reached one tap from the first through `Faces`,
 * and `Gate` now puts an unpaid administrator on that screen, so the two are
 * one defect with one fix and are held together here.
 *
 * Rendered with `renderToStaticMarkup`, as the rest of `ui/` is. What these
 * assert is what is drawn in a state. `History` is driven directly — its
 * three states differ by two props — and `AllRuns` through `SchedulesPage`,
 * because it reads its own query and the thing worth proving is the chain
 * from a refused read to the sentence.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { History } from "./ScheduleDetail";
import { SchedulesPage } from "./SchedulesPage";
import {
  getAllRunsQueryKey,
  getListSchedulesQueryKey,
} from "~/api/generated/schedules/schedules";
import type { ScheduleRun } from "~/api/generated/model";

/** A settled run, with the fields the panel reads. */
const RAN = {
  id: "run_1",
  scheduleId: "sch_1",
  fireAt: "2026-12-01T08:30:00Z",
  state: "finished",
  outcome: "clean",
  source: "cron",
  workspaceKept: false,
  revision: 1,
} as unknown as ScheduleRun;

function panel(runs: ScheduleRun[], unreadable: string | null) {
  return renderToStaticMarkup(
    <History
      runs={runs}
      unreadable={unreadable}
      norepo={false}
      keepall={false}
      total={7}
      size={10}
      onSize={() => {}}
      page={1}
      more={false}
      onOlder={() => {}}
      onNewer={() => {}}
    />,
  );
}

describe("a history that could not be read", () => {
  /**
   * **The assertion this is all for.**
   *
   * The sentence is the server's own — `billing::paywall::copy::
   * NOT_SUBSCRIBED`, arriving through `why` — rather than a phrasing of this
   * panel's. One gate saying two things about one state is how a customer
   * comes to believe the screen and the paywall disagree about whether they
   * have paid.
   */
  it("says it was refused rather than that there are none", () => {
    const html = panel([], "This organisation does not have a subscription.");
    expect(html).toContain("This organisation does not have a subscription.");
    expect(html).not.toContain("No runs yet");
  });

  /**
   * **Any failure, not only the paywall.** The branch is on *the read
   * failed*, so a server fault says what the server said rather than
   * claiming the schedule has never run.
   */
  it("says what went wrong for a failure that is not a refusal", () => {
    const html = panel([], "That didn't work.");
    expect(html).toContain("That didn&#x27;t work.");
    expect(html).not.toContain("No runs yet");
  });

  /**
   * **The control, and without it everything above passes on a build that
   * deleted the empty state.**
   *
   * A read that worked and found nothing is still *No runs yet*. That is the
   * sentence this panel is supposed to say, and the bug was that it said it
   * in one more state than it should.
   */
  it("still says there are none when the read worked and found none", () => {
    const html = panel([], null);
    expect(html).toContain("No runs yet");
    expect(html).not.toContain('data-testid="runs-unreadable"');
  });

  /**
   * **And the second control: rows win.** A refusal cannot hide a history
   * that did arrive — the panel is only ever empty-or-refused, never both.
   */
  it("draws the rows it has, whatever else failed", () => {
    const html = panel([RAN], null);
    expect(html).toContain("What the run did");
    expect(html).not.toContain("No runs yet");
  });
});

/* ── the same defect on the other face ──────────────────────────────────
 *
 * `/schedules/runs` is inside the term `Gate` opens for an unpaid
 * administrator, and its whole content comes from `/schedule-runs`, which is
 * refused. `Gate` carries the argument for why the address is in rather than
 * out; what is asserted here is that the face answers rather than lies. */

/** A refusal shaped the way `client/http.ts` builds one. */
const refusal = (message: string, code: string, status: number) =>
  Object.assign(new Error(message), { code, status });

/**
 * The All runs face, with `/schedule-runs` answering `bad` — or answering
 * with nothing at all, which is the control.
 *
 * `refetchOnMount` and `retryOnMount` are off for `buy-organisation`'s
 * reason: a seeded error that the hook is free to re-fetch is a hook that
 * renders *settling* instead, and the assertion would then be about a
 * skeleton.
 */
function allRuns(bad: Error | null) {
  const c = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false, retryOnMount: false } },
  });
  c.setQueryData(getListSchedulesQueryKey(), []);
  if (bad) {
    c.getQueryCache()
      .build(c, { queryKey: getAllRunsQueryKey({ limit: 50 }) })
      .setState({ status: "error", fetchStatus: "idle", error: bad });
  } else {
    c.setQueryData(getAllRunsQueryKey({ limit: 50 }), []);
  }
  return renderToStaticMarkup(
    <QueryClientProvider client={c}>
      <SchedulesPage runs />
    </QueryClientProvider>,
  );
}

describe("every schedule's runs, when they could not be read", () => {
  /**
   * **The assertion R2 turns on.**
   *
   * Driven through the real `SchedulesPage` rather than an exported inner,
   * so what is proved is the chain: a refused query → `feed.isError` →
   * `why` → the server's own sentence on the screen.
   */
  it("says it was refused rather than that nothing has run", () => {
    const html = allRuns(
      refusal("This organisation does not have a subscription.", "SubscriptionRequired", 402),
    );
    expect(html).toContain('data-testid="all-runs-unreadable"');
    expect(html).toContain("This organisation does not have a subscription.");
    expect(html).not.toContain("Nothing has run yet");
  });

  /**
   * **Any failure, not only the paywall**, which is the half that was
   * already wrong for paying customers. This face has drawn *Nothing has
   * run yet.* over a 500 since it was written.
   */
  it("says what went wrong for a failure that is not a refusal", () => {
    const html = allRuns(refusal("The server did not answer.", "Internal", 502));
    expect(html).toContain("The server did not answer.");
    expect(html).not.toContain("Nothing has run yet");
  });

  /**
   * **The control.** A read that worked and found nothing still says so —
   * which is the sentence this face is supposed to have, and the bug was
   * that it had it in one state too many.
   */
  it("still says nothing has run when the read worked and found none", () => {
    const html = allRuns(null);
    expect(html).toContain("Nothing has run yet");
    expect(html).not.toContain('data-testid="all-runs-unreadable"');
  });

  /**
   * **And it does not offer a retry.** `Section`'s own `trouble` draws
   * *That did not load* over a **Try again** button, which is a second
   * falsehood for a subscription refusal: pressing it cannot work. The
   * panel says what the server said and stops.
   */
  it("does not tell somebody to retry a refusal", () => {
    const html = allRuns(
      refusal("This organisation does not have a subscription.", "SubscriptionRequired", 402),
    );
    expect(html).not.toContain("That did not load");
    expect(html).not.toContain("Try again");
  });
});
