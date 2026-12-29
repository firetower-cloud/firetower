/**
 * The run-history panel, and the sentence it used to get wrong.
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
 * Rendered with `renderToStaticMarkup`, as the rest of `ui/` is. What these
 * assert is what is drawn in a state.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { History } from "./ScheduleDetail";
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
