/**
 * What the list and the trigger page say about a schedule whose cause is a
 * merge.
 *
 * Rendered against a seeded cache under the keys the data hooks store under,
 * so what is here is what each screen did with the answers it was handed — no
 * network. The same harness `sheet.test.tsx` uses, and for the same reason: a
 * prop shape that does not fit is a white screen rather than a type error.
 *
 * **Every assertion here is a decision rather than markup.** The first column
 * being a timestamp, the two row tags that exist and the three that do not,
 * `Run now` being absent rather than disabled, a declined row standing on a
 * number because there is no title to draw — each one is something a
 * reasonable person would have built the other way.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { SchedulesPage } from "./SchedulesPage";
import { ScheduleDetail } from "./ScheduleDetail";
import { NewSchedule } from "./NewSchedule";
import {
  getListSchedulesQueryKey,
  getOneScheduleQueryKey,
  getScheduleDeliveriesQueryKey,
  getScheduleRunsQueryKey,
  getTriggerReachabilityQueryKey,
} from "~/api/generated/schedules/schedules";
import { getListReposQueryKey } from "~/api/generated/repos/repos";
import { getListHostsQueryKey } from "~/api/generated/hosts/hosts";
import { getListAgentsQueryKey } from "~/api/generated/agents/agents";
import { getListAccountsQueryKey } from "~/api/generated/accounts/accounts";
import { getListSkillsQueryKey } from "~/api/generated/skills/skills";
import { getListRolesQueryKey } from "~/api/generated/roles/roles";
import type { Host, Repo, Schedule, TriggerDelivery } from "~/api/generated/model";
import * as COPY from "./copy";

const host = {
  id: "h_01machine",
  name: "wren",
  state: "Online",
  compute: { type: "Server" },
  agents: [{ kind: "ClaudeCode", installed: true }],
} as unknown as Host;

const repo = {
  id: "r_01ft",
  slug: "firetower-cloud/firetower",
  remote: "https://github.com/firetower-cloud/firetower.git",
  defaultBranch: "main",
} as Repo;

/** Everything a schedule row needs, with its cause left to the caller. */
const schedule = (over: Partial<Schedule> & { triggers: Schedule["triggers"] }): Schedule =>
  ({
    id: "sch_01trg",
    name: "Changelog for anything user-visible",
    prompt: "read the diff and add an entry",
    repoId: repo.id,
    repoSlug: repo.slug,
    repos: [{ id: repo.id, slug: repo.slug }],
    base: null,
    hostId: host.id,
    hostName: host.name,
    active: true,
    pausedReason: null,
    approvedAt: "2026-12-01T08:30:00Z",
    revision: 1,
    deleteCleanRuns: false,
    workspacesKept: 0,
    runsTotal: 0,
    lastRun: null,
    streak: { failures: 0, counted: 0, unreachable: 0, questions: 0 },
    made: { byAgent: false, who: "You", fromSessionId: null, fromWorkspaceName: null, at: "2026-12-01T08:00:00Z" },
    createdAt: "2026-12-01T08:00:00Z",
    updatedAt: "2026-12-01T08:00:00Z",
    choices: { agent: "ClaudeCode", accountId: "acct_work", profile: null, settings: {}, skills: [] },
    ...over,
  }) as unknown as Schedule;

/** A GitHub trigger, with the registration left to the caller. */
const watching = (hook: { listeningAt: string | null } | null = { listeningAt: null }) =>
  [
    {
      id: "trg_01gh",
      kind: "github",
      enabled: true,
      reads: "firetower-cloud/firetower, when a pull request is merged into main",
      says: "When a pull request is merged into main of firetower-cloud/firetower.",
      repo: { id: 1296269, name: "firetower-cloud/firetower" },
      event: "pullRequestMerged",
      base: "main",
      hook: hook && { listeningAt: hook.listeningAt, createdAt: "2026-12-01T08:31:00Z" },
    },
  ] as unknown as Schedule["triggers"];

const clock = () =>
  [
    {
      id: "trg_01cron",
      kind: "cron",
      cadence: { kind: "weekdays", at: "08:30" },
      timezone: "Europe/Paris",
      enabled: true,
      expr: "30 8 * * 1-5",
      reads: "Every weekday at 08:30",
      nextFires: [],
      nextFireAt: null,
    },
  ] as unknown as Schedule["triggers"];

function cache(schedules: Schedule[], extra?: (c: QueryClient) => void) {
  const c = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  c.setQueryData(getListSchedulesQueryKey(), schedules);
  c.setQueryData(getListReposQueryKey(), [repo]);
  c.setQueryData(getListHostsQueryKey(), [host]);
  c.setQueryData(getListAgentsQueryKey(), []);
  c.setQueryData(getListAccountsQueryKey(), []);
  c.setQueryData(getListSkillsQueryKey(), []);
  c.setQueryData(getListRolesQueryKey(), []);
  extra?.(c);
  return c;
}

const list = (schedules: Schedule[]) =>
  renderToStaticMarkup(
    <QueryClientProvider client={cache(schedules)}>
      <SchedulesPage />
    </QueryClientProvider>,
  );

describe("the list, with both kinds in it", () => {
  /**
   * **One list, two sections** (D16). A trigger is a second kind on an object
   * that exists, not a parallel feature — so the repository page is a second
   * way in and this is the home, because the run history has to be in one
   * place.
   */
  it("draws On GitHub and On a clock under one heading", () => {
    const html = list([
      schedule({ triggers: watching() }),
      schedule({ id: "sch_02cron", name: "Dependency audit", triggers: clock() }),
    ]);
    expect(html).toContain('data-testid="trg-sec-github"');
    expect(html).toContain(COPY.SECTION_GITHUB);
    expect(html).toContain('data-testid="trg-sec-clock"');
    expect(html).toContain(COPY.SECTION_CLOCK);
    // And the old heading is gone: it stops distinguishing anything once a
    // row can be an event.
    expect(html).not.toContain("Your schedules");
  });

  /**
   * **The destination is not renamed.** `Schedules` at ⌘5, `New schedule` as
   * the primary action. The rename would reach `propose_schedule`,
   * `list_schedules`, `pause_schedule`, the MCP surface and every sentence in
   * the product that says schedule — a second product-wide breaking change,
   * and not in this pass.
   */
  it("keeps the destination's name and its primary action", () => {
    const html = list([schedule({ triggers: watching() })]);
    expect(html).toContain("New schedule");
    expect(html).not.toContain("New trigger");
  });

  /**
   * **`Last heard`, never `Listening`** (D17). A timestamp is proof — a real
   * moment GitHub spoke — where `Yes` is an assertion, and the same assertion
   * whether the last proof was four minutes or four months old.
   */
  it("leads the GitHub table with Last heard", () => {
    const html = list([schedule({ triggers: watching() })]);
    expect(html).toContain('data-testid="trg-col-heard"');
    expect(html).toContain(COPY.COL_HEARD);
    expect(html).toContain(COPY.COL_TRIGGER);
    // The heads over the GitHub table, in order: the name, then the proof.
    const heads = html.slice(html.indexOf('data-testid="trg-col-name"'));
    expect(heads.indexOf('data-testid="trg-col-heard"')).toBeLessThan(
      heads.indexOf('data-testid="trg-col-lastrun"'),
    );
  });

  /**
   * **Two row tags, and the three the prototype drew for health are not
   * among them.** Each of those needs a periodic read of the hook, which is a
   * later ticket, so nothing in this pass can set one — and a tag describing
   * a failure the system cannot detect is worse than a missing tag, because
   * it reads as coverage that does not exist.
   */
  it("tags a registration nothing has spoken to, and nothing it cannot detect", () => {
    const html = list([schedule({ triggers: watching({ listeningAt: null }) })]);
    expect(html).toContain('data-testid="trg-tag-notlistening"');
    expect(html).toContain(COPY.TAG_NOT_LISTENING);
    for (const cut of ["Signed out of GitHub", "GitHub turned it off", "Repository gone"]) {
      expect(html).not.toContain(cut);
    }
  });

  /**
   * **A trigger that has never been turned on carries no tag at all.** It has
   * no hook, so there is nothing that has failed to speak: the switch being
   * off is the whole of that state, and `Not listening` must not appear on it.
   */
  it("says nothing about a trigger that has never been turned on", () => {
    const html = list([
      schedule({ approvedAt: null, active: false, triggers: watching(null) }),
    ]);
    expect(html).not.toContain(COPY.TAG_NOT_LISTENING);
    expect(html).not.toContain(COPY.TAG_PAUSED);
  });

  /**
   * **`Paused` is a tag on a GitHub row and not on a clock row.** A clock
   * row's *Next run* column already says it; this table's first column is
   * `Last heard`, which keeps ticking while paused because the hook stays
   * registered and GitHub goes on delivering. A paused trigger must not read
   * as a dead one.
   */
  it("tags a trigger somebody switched off", () => {
    const html = list([
      schedule({ active: false, triggers: watching({ listeningAt: "2026-12-05T09:00:00Z" }) }),
    ]);
    expect(html).toContain('data-testid="trg-tag-paused"');
    expect(html).toContain(COPY.TAG_PAUSED);
  });

  /**
   * **`Waiting for you` can see a trigger somebody made themselves.**
   *
   * It filtered on `made.byAgent && !approvedAt`, so a trigger made by hand
   * and then edited fell outside it — the edit cleared the approval, the hook
   * stayed registered, GitHub went on delivering and every merge was
   * declined, while the list said nothing about a person being needed. The
   * history row said it; the place somebody actually looks did not.
   *
   * Fixed for both kinds, deliberately: an edit clearing the approval with
   * nothing on screen saying so is the same defect for a clock as for an
   * event.
   */
  it("shows anything nobody has approved, whoever made it", () => {
    const html = list([
      schedule({ approvedAt: null, active: false, triggers: watching() }),
      schedule({ id: "sch_02cron", name: "Dependency audit", approvedAt: null, active: false, triggers: clock() }),
    ]);
    expect(html).toContain("Waiting for you");
    // Both rows are in it, so neither section below holds one.
    const waiting = html.slice(html.indexOf("Waiting for you"), html.indexOf("Start from an example"));
    expect(waiting).toContain("Changelog for anything user-visible");
    expect(waiting).toContain("Dependency audit");
  });
});

/* ── the trigger page ──────────────────────────────────────────────────── */

const delivery = (over: Partial<TriggerDelivery> = {}): TriggerDelivery =>
  ({
    id: "dlv_01",
    deliveryId: "7e1b-aaaa",
    event: "pull_request",
    outcome: "started",
    detail: null,
    receivedAt: "2026-12-05T14:40:00Z",
    number: 4830,
    url: "https://github.com/firetower-cloud/firetower/pull/4830",
    run: null,
    ...over,
  }) as TriggerDelivery;

const page = (it: Schedule, deliveries: TriggerDelivery[] = []) =>
  renderToStaticMarkup(
    <QueryClientProvider
      client={cache([it], (c) => {
        c.setQueryData(getOneScheduleQueryKey(it.id), it);
        c.setQueryData(getScheduleRunsQueryKey(it.id, { limit: 10, before: undefined }), []);
        c.setQueryData(
          getScheduleDeliveriesQueryKey(it.id, {
            limit: 10,
            only: "all",
            before: undefined,
            beforeId: undefined,
          }),
          { deliveries, total: deliveries.length },
        );
      })}
    >
      <ScheduleDetail schedule={it} />
    </QueryClientProvider>,
  );

describe("the trigger page", () => {
  /**
   * **The three listening states**, and listening is proven rather than
   * asserted: GitHub sends a delivery the moment a hook is created, and with
   * nothing polling behind the webhook it is the only thing that will ever
   * say a trigger is alive.
   */
  it("says which of the three listening states this is", () => {
    const never = page(schedule({ triggers: watching({ listeningAt: null }) }));
    expect(never).toContain('data-testid="trg-state-notlistening"');
    expect(never).toContain(COPY.STATE_NOT_LISTENING);
    expect(never).toContain(COPY.STATE_NOT_LISTENING_WHY);

    const live = page(schedule({ triggers: watching({ listeningAt: "2026-12-05T09:00:00Z" }) }));
    expect(live).toContain('data-testid="trg-state-listening"');
    expect(live).toContain(COPY.STATE_LISTENING);

    const fresh = page(schedule({ triggers: watching(null) }));
    expect(fresh).toContain('data-testid="trg-state-setup"');
    expect(fresh).toContain(COPY.STATE_SETUP);
  });

  /**
   * **`Check again` is the whole of pass one's health story**, and `Delete
   * trigger` is beside it because `GitHub does not have this hook.` has to
   * have a way out in the place it is said.
   */
  it("offers the manual health read and the way out beside it", () => {
    const html = page(schedule({ triggers: watching() }));
    expect(html).toContain('data-testid="trg-act-checkagain"');
    expect(html).toContain(COPY.CHECK_AGAIN);
    expect(html).toContain('data-testid="trg-act-delete"');
    expect(html).toContain(COPY.DELETE_TRIGGER);
  });

  /**
   * **`Run now` is not offered, and it is absent rather than disabled.** A
   * trigger has no event, so there is no delivery to compose a block of
   * identifiers from — and fabricating identifiers is what D14 forbids. A
   * disabled control is a promise that pressing it would do the thing.
   */
  it("does not offer Run now", () => {
    expect(page(schedule({ triggers: watching() }))).not.toContain("Run now");
    // And a clock still has it, so this is a branch rather than a removal.
    expect(page(schedule({ triggers: clock() }))).toContain("Run now");
  });

  /**
   * **No webhook address and no secret, in any state.** Nobody ever sees
   * either: the scope Firetower already asks for grants full administration
   * of repository hooks, so there is nothing for a person to copy anywhere.
   */
  it("never draws the address GitHub posts to", () => {
    const html = page(schedule({ triggers: watching({ listeningAt: "2026-12-05T09:00:00Z" }) }));
    expect(html).not.toContain("/hooks/github/");
    expect(html.toLowerCase()).not.toContain("secret");
  });

  /** The facts rail's own card, and the four facts about a merge starting nothing. */
  it("draws what a merge starting nothing means", () => {
    const html = page(schedule({ triggers: watching() }));
    expect(html).toContain(COPY.FACTS_GITHUB);
    expect(html).toContain('data-testid="trg-facts-nothing"');
    expect(html).toContain(COPY.FACTS_DOWN_V);
    expect(html).toContain(COPY.FACTS_PAUSED_K);
    expect(html).toContain(COPY.FACTS_PAUSED_V);
    // A trigger has no occurrence to miss, so that row describes a clock and
    // is dropped rather than reworded.
    expect(html).not.toContain("recorded as missed");
    expect(html).toContain(COPY.FACTS_OVERRUN_V);
  });

  /**
   * **A declined row stands on a number and a sentence.** The record of what
   * arrived holds the derived key, the delivery id, the outcome and a
   * timestamp, and nothing else — so there is no title, no branch and no
   * author login to draw, and there is none on a row that started something
   * either. Rendering a title would mean storing one, and storing it is what
   * was decided against.
   */
  it("draws a declined delivery as a number and the sentence", () => {
    const html = page(
      schedule({ triggers: watching() }),
      [
        delivery({
          outcome: "busy",
          detail:
            "Nothing started. The previous run was still going, and this merge will not be picked up later.",
        }),
      ],
    );
    expect(html).toContain(COPY.HISTORY_TITLE);
    expect(html).toContain("#4830");
    // The number is mono, because five characters in the slot that used to
    // hold a name read as a name that failed to load.
    expect(html).toContain('class="mono"');
    // The whole sentence, including the clause that makes it true. Truncated
    // at the comma it reads as a sentence about a cron occurrence, where
    // missing one costs nothing.
    expect(html).toContain("and this merge will not be picked up later.");
  });

  /**
   * **The outcome is read through the run, never off the delivery.** A
   * delivery that was admitted says `started` whatever became of the run, so
   * a run the capacity gate refused has a delivery row claiming it started.
   */
  it("reads a refused run through the run and not off the delivery", () => {
    const html = page(
      schedule({ triggers: watching() }),
      [
        delivery({
          outcome: "started",
          detail: null,
          run: {
            id: "run_01",
            state: "refused",
            errorCode: "NoCapacity",
            detail:
              "Refused. Nothing started. There was no room on wren, and this merge will not be picked up later.",
            workspaceKept: false,
          } as unknown as TriggerDelivery["run"],
        }),
      ],
    );
    expect(html).toContain("There was no room on wren");
    // And the rail's own sentence, not the schedule's — which promises the
    // next run will be attempted at its usual time, and that is false for a
    // merge.
    expect(html).toContain('data-testid="trg-nocapacity"');
    expect(html).toContain("Each merge that was refused is gone");
    expect(html).not.toContain("the next run will be attempted at its usual time");
  });

  /** The three filters, which the server applies so the count matches. */
  it("offers All, Started and Nothing started", () => {
    const html = page(schedule({ triggers: watching() }), [delivery()]);
    expect(html).toContain('data-testid="trg-hist-all"');
    expect(html).toContain('data-testid="trg-hist-started"');
    expect(html).toContain('data-testid="trg-hist-nothing"');
    expect(html).toContain(COPY.FILTER_NOTHING);
  });
});

/* ── the dead end ──────────────────────────────────────────────────────── */

const authoring = (reachable: boolean, address: string) =>
  renderToStaticMarkup(
    <QueryClientProvider
      client={cache([], (c) =>
        c.setQueryData(getTriggerReachabilityQueryKey(), { reachable, address }),
      )}
    >
      <NewSchedule from={{
        name: "Changelog for anything user-visible",
        icon: "merge",
        says: "When a pull request is merged into main",
        makes: "Opens a pull request",
        does: "Reads the diff",
        prompt: "Read pull request {request number}",
        watch: { base: "main" },
      }} onClose={() => {}} />
    </QueryClientProvider>,
  );

describe("the reachability dead end", () => {
  /**
   * **A dead end, drawn as one.** No `Try anyway`, no `Advanced`, no form
   * behind it: a trigger created there would be a row that never fires. Met
   * on the way in rather than at Create, because by Create somebody has
   * written a prompt and picked a machine.
   */
  it("replaces the GitHub half, with no way through and no address to copy", () => {
    const html = authoring(false, "http://localhost:8099");
    expect(html).toContain('data-testid="trg-dead-head"');
    expect(html).toContain(COPY.DEAD_HEAD);
    expect(html).toContain(COPY.deadLocalhost("http://localhost:8099"));
    expect(html).toContain(COPY.DEAD_CLOCK);
    expect(html).toContain(COPY.DEAD_ACTION);
    // No form behind it, and nothing to press.
    expect(html).not.toContain("Try anyway");
    expect(html).not.toContain(COPY.FIELD_BASE);
    // And no read-back either: there is nothing to read back about a trigger
    // that cannot be made.
    expect(html).not.toContain('data-testid="trg-reads"');
    expect(html).toMatch(/class="btn primary"[^>]*disabled=""/);
    // **And no payload URL**, which is the state it would be most tempting
    // in: if GitHub cannot reach this Firetower, pasting an address somewhere
    // does not make it reachable.
    expect(html).not.toContain("/hooks/github/");
  });

  /** **Nothing is said where it is reachable.** No banner, no badge, no
   *  edition label anywhere. */
  it("says nothing at all where GitHub can reach it", () => {
    const html = authoring(true, "https://ft.acme.com");
    expect(html).not.toContain(COPY.DEAD_HEAD);
    expect(html).not.toContain(COPY.DEAD_ACTION);
    // And the GitHub half is drawn instead.
    expect(html).toContain(COPY.EVENT_MERGED);
    expect(html).toContain(COPY.FIELD_BASE);
    expect(html).toContain(COPY.CREATE_AND_TURN_ON);
  });
});
