/**
 * The library, and everything reached from it.
 *
 * **One list, two sections.** *Waiting for you* leads — a proposal an agent
 * made, or a schedule Firetower stopped — and *Your schedules* is the rest,
 * in the order they next run. The list does not reorder when a switch is
 * flipped: a list that rearranges itself under your hand is the
 * status-grouping mistake already rejected for the workspaces panel.
 *
 * **A row carries one time.** Both times are named columns instead, which is
 * what makes two timestamps on one row legible rather than a house-rule
 * break: *Next run* and *Last run*, written once over the table.
 *
 * **The empty state is the examples.** No illustration, no sentence about
 * emptiness — eight things a team would actually put on a clock, and a way to
 * start from one.
 */
import { useMemo, useState } from "react";
import { ArrowLeft, Clock, GitPullRequest, MoreHorizontal, Play, Plus } from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { Icon, IconButton } from "~/components/ui";
import { Section } from "~/ui/config/bits";
import { ContextMenu, useMenu, type MenuItem } from "~/ui/ContextMenu";
import { useConfirm } from "~/ui/Confirm";
import { navigate } from "~/shims/next-navigation";
import {
  useListSchedules,
  useAllRuns,
  getListSchedulesQueryKey,
  deleteSchedule,
  pauseSchedule,
  resumeSchedule,
  approveSchedule,
  runScheduleNow,
} from "~/api/generated/schedules/schedules";
import type { Schedule } from "~/api/generated/model";
import { EXAMPLES, watched, type Example } from "./examples";
import { NewSchedule } from "./NewSchedule";
import { ScheduleDetail } from "./ScheduleDetail";
import { Review } from "./Review";
import { RunMark, nextRun, ran, runLine, took, watchingOf, type Watching } from "./view";
import * as COPY from "./copy";
import { offWord, pauseTag, stoppedByFiretower } from "./words";

export function SchedulesPage({ open, runs }: { open?: string | null; runs?: boolean }) {
  const library = useListSchedules();
  const everything = useMemo(() => library.data ?? [], [library.data]);
  /* `?new=1` is how the panel's own row opens the sheet: it is over this
     screen, so the row has to land here and then open it. Read once, on the
     way in — afterwards the sheet is this component's state like any other. */
  const [making, setMaking] = useState<Example | null | false>(() =>
    typeof window !== "undefined" && window.location.hash.includes("new=1") ? null : false,
  );

  const opened = open ? everything.find((s) => s.id === open) : undefined;
  if (open && opened) {
    /* A proposal is a different screen from a schedule: it is about deciding
       rather than about reading, and nothing on it is a control until it has
       been turned on. */
    return opened.made.byAgent && !opened.approvedAt ? (
      <Review schedule={opened} />
    ) : (
      <ScheduleDetail schedule={opened} />
    );
  }

  return (
    <>
      {runs ? <AllRuns /> : <Library library={library} schedules={everything} onNew={setMaking} />}
      {making !== false && <NewSchedule from={making} onClose={() => setMaking(false)} />}
    </>
  );
}

function Library({
  library,
  schedules,
  onNew,
}: {
  library: ReturnType<typeof useListSchedules>;
  schedules: Schedule[];
  onNew: (from: Example | null) => void;
}) {
  /* **Waiting for you**: anything nobody has approved, and anything Firetower
     stopped. Both want a decision, which is the whole of what this section
     means — it is not "anything unusual".

     **It used to filter on `made.byAgent && !approvedAt`, and that hid the
     case this feature creates.** An edit clears the approval, so a trigger
     somebody made *themselves* and then edited fell outside this section —
     while its hook stayed registered, GitHub went on delivering, and every
     merge was declined with nothing on screen saying a person was needed.
     The history row says it; the place somebody actually looks did not.

     The filter is shared with clock schedules and is fixed for both, which is
     deliberate: an edit clearing the approval with nothing on screen saying
     so is the same defect for a clock as for an event, and duplicating the
     filter to keep a known hole open on the cron side would be worse.
     Nothing breaks — something hidden becomes visible. */
  const waiting = schedules.filter((s) => !s.approvedAt || stoppedByFiretower(s));
  const rest = schedules.filter((s) => !waiting.includes(s));
  /* One list, two sections (D16). A trigger is a second kind on an object
     that exists, not a parallel feature — so these are two tables under one
     heading rather than two destinations. */
  const onGithub = rest.filter((s) => watchingOf(s.triggers[0]));
  const onAClock = rest.filter((s) => !watchingOf(s.triggers[0]));
  const proposals = waiting.filter((s) => s.made.byAgent && !s.approvedAt).length;

  return (
    <div className="scroll-slim h-full overflow-y-auto">
      <Section
        title="Schedules"
        /* **Not renamed, and that is a ruling rather than an oversight.** The
           rename reaches `propose_schedule`, `list_schedules`,
           `pause_schedule`, the MCP surface and every sentence in the product
           that says schedule — a second product-wide breaking change, and not
           in this pass. The awkwardness is real and is flagged for a reviewer
           rather than fixed. */
        note={COPY.PAGE_NOTE}
        action={
          <button className="btn primary" onClick={() => onNew(null)}>
            <Icon of={Plus} size={16} />
            New schedule
          </button>
        }
        settling={library.isPending}
        error={library.error ? "That did not load." : null}
        trouble={library.error ? "error" : null}
        onRetry={() => library.refetch()}
      >
        {schedules.length === 0 ? (
          <Examples first onPick={onNew} />
        ) : (
          <>
            {waiting.length > 0 && (
              <section className="lsec">
                <h2>
                  Waiting for you <span className="n">{waiting.length}</span>
                </h2>
                {proposals > 0 && (
                  <div className="review">
                    <h3>Proposed by an agent</h3>
                    <p>
                      These are off until you turn them on. Check the repository, the account and
                      what the agent is asked to do before you approve.
                    </p>
                  </div>
                )}
                {/* **Two sets of heads, because one set cannot say `Next
                    run` over a GitHub row.** The page already uses this shape
                    — `Waiting for you` and the sections below each call
                    `ColumnHeads` — so a waiting section holding both kinds
                    draws a table each rather than one table that lies about
                    half its rows. */}
                {waiting.some((s) => watchingOf(s.triggers[0])) && (
                  <>
                    <ColumnHeads watching />
                    <div className="lrows">
                      {waiting
                        .filter((s) => watchingOf(s.triggers[0]))
                        .map((s) => (
                          <Row key={s.id} schedule={s} />
                        ))}
                    </div>
                  </>
                )}
                {waiting.some((s) => !watchingOf(s.triggers[0])) && (
                  <>
                    <ColumnHeads />
                    <div className="lrows">
                      {waiting
                        .filter((s) => !watchingOf(s.triggers[0]))
                        .map((s) => (
                          <Row key={s.id} schedule={s} />
                        ))}
                    </div>
                  </>
                )}
              </section>
            )}

            {onGithub.length > 0 && (
              <section className="lsec">
                <h2 data-testid="trg-sec-github">
                  {COPY.SECTION_GITHUB} <span className="n">{onGithub.length}</span>
                </h2>
                <ColumnHeads watching />
                <div className="lrows">
                  {onGithub.map((s) => (
                    <Row key={s.id} schedule={s} />
                  ))}
                </div>
              </section>
            )}

            <section className="lsec">
              <h2 data-testid="trg-sec-clock">
                {COPY.SECTION_CLOCK} <span className="n">{onAClock.length}</span>
              </h2>
              <ColumnHeads />
              <div className="lrows">
                {onAClock.map((s) => (
                  <Row key={s.id} schedule={s} />
                ))}
              </div>
            </section>

            <Examples onPick={onNew} />
          </>
        )}
      </Section>
    </div>
  );
}

/**
 * The names over the two columns.
 *
 * Once per table, and both tables get one: an unlabelled second time cell is
 * the thing this is fixing.
 *
 * **`watching` is the GitHub table, and its first column is `Last heard`**
 * (D17) — never `Listening`. A timestamp is proof, a real moment GitHub
 * spoke, where `Yes` is an assertion, and it is the same assertion whether
 * the last proof was four minutes or four months old. A column of `Yes` stops
 * being read within a week.
 *
 * Two heads for one column — `Schedule` and `Trigger` — which is part of the
 * awkwardness the unrenamed destination buys, and is flagged rather than
 * fixed.
 */
function ColumnHeads({ watching }: { watching?: boolean }) {
  return (
    <div className="colhead">
      <span className="w-4" />
      <span className="flex-1" data-testid={watching ? "trg-col-name" : undefined}>
        {watching ? COPY.COL_TRIGGER : "Schedule"}
      </span>
      <span className="w-[132px]" data-testid={watching ? "trg-col-heard" : undefined}>
        {watching ? COPY.COL_HEARD : "Next run"}
      </span>
      <span className="w-[108px]" data-testid={watching ? "trg-col-lastrun" : undefined}>
        {watching ? COPY.COL_LAST_RUN : "Last run"}
      </span>
      <span className="w-[76px]" />
    </div>
  );
}

function Row({ schedule }: { schedule: Schedule }) {
  const client = useQueryClient();
  const menu = useMenu<Schedule>();
  const confirm = useConfirm();
  const tag = pauseTag(schedule);
  const trigger = schedule.triggers[0];
  const watching = watchingOf(trigger);

  const refresh = () => client.invalidateQueries({ queryKey: getListSchedulesQueryKey() });

  const flip = async () => {
    if (schedule.active) await pauseSchedule(schedule.id);
    else if (schedule.approvedAt) await resumeSchedule(schedule.id);
    else await approveSchedule(schedule.id, { revision: schedule.revision });
    await refresh();
  };

  const items: MenuItem[] = [
    { label: schedule.active ? "Pause future runs" : "Turn it on", onPick: flip },
    /* **`Run now` is not offered on a GitHub trigger.** On a clock it replays
       the spec at a fire time; a trigger has no event, so there is no
       delivery to compose a block of identifiers from — and inventing them is
       precisely what D14 forbids. Offering it would mean fabricating the
       facts or sending an empty block. The real answer to this want is
       replaying a delivery that actually happened, which is a later pass.

       Absent rather than disabled: a disabled control is a promise that
       pressing it would do the thing, and nothing here ever will. */
    ...(watching
      ? []
      : [
          {
            label: "Run now",
            /* It leaves the clock where it is, and the run is marked
               `manual` — so three presses that each ask something cannot
               pause a schedule that has never failed on its own clock. */
            disabled: !schedule.approvedAt,
            onPick: async () => {
              await runScheduleNow(schedule.id);
              await refresh();
            },
          } satisfies MenuItem,
        ]),
    "-",
    {
      label: "Delete",
      tone: "danger",
      onPick: async () => {
        const sure = await confirm({
          title: `Delete ${schedule.name}?`,
          /* Says what stops, what is deleted, and what carries on. The run in
             flight is the fact somebody would otherwise discover afterwards.

             **A trigger's body names the hook**, because deleting writes to a
             third party under this person's own account and that is worth
             stating before a destructive press. Only where there is one: a
             trigger that has never been turned on has no hook to remove, and
             the shipped sentence is already true of it. */
          body:
            watching && watching.hook
              ? COPY.deleteBody(watching.repo.name)
              : "The schedule stops. Its run history is deleted and cannot be recovered. Workspaces from past runs are not affected, and a run in progress carries on — to stop that, use Stop the run first.",
          action: "Delete schedule",
          tone: "danger",
        });
        if (!sure) return;
        await deleteSchedule(schedule.id);
        await refresh();
      },
    },
  ];

  return (
    <>
      <button
        className="r"
        data-off={!schedule.active}
        onClick={() => navigate(`/schedules/${schedule.id}`)}
        title={`${schedule.name}. ${trigger?.reads ?? ""}`}
      >
        <span className="g">{schedule.lastRun ? <RunMark run={schedule.lastRun} /> : null}</span>
        <span className="tx flex-1">
          <b>{schedule.name}</b>
          <s>{saysWhen(schedule)}</s>
        </span>
        {/* **The tag carries the reason, because the column already carries
            the fact.** One you paused reads *Paused* under *Next run*; one
            Firetower stopped reads *Stopped*. So who did it is answered by
            honest layout, and the tag is free to say why — which is what
            somebody needs, because the remedy differs. */}
        {tag && <span className="s-tag">{tag}</span>}
        {/* **Two row tags, and only two.** The prototype draws three more —
            `Signed out of GitHub`, `GitHub turned it off`, `Repository gone` —
            and nothing in pass one can set any of them, because each needs
            the periodic health read that is a later ticket. A tag describing
            a failure the system cannot detect is worse than a missing tag: it
            reads as coverage that does not exist.

            `Paused` is here and not on a clock row because a clock row's
            *Next run* column already says it and this table's first column is
            `Last heard` — which keeps ticking while paused, since the hook
            stays registered and GitHub goes on delivering. A paused trigger
            must not read as a dead one. */}
        {watching && pausedByHand(schedule) && (
          <span className="s-tag" data-testid="trg-tag-paused">
            {COPY.TAG_PAUSED}
          </span>
        )}
        {watching && notListening(watching) && (
          <span className="s-tag" data-testid="trg-tag-notlistening">
            {COPY.TAG_NOT_LISTENING}
          </span>
        )}
        {schedule.made.byAgent && !schedule.approvedAt && (
          <span className="s-tag">Proposed by an agent</span>
        )}
        {/* **A timestamp, not an assertion** (D17). An em dash for a trigger
            that has never been turned on: it has no hook, nothing has ever
            spoken to it, and that is a correct resting state rather than a
            failure. */}
        <span className="w-[132px] tabular-nums" data-testid={watching ? "trg-row-heard" : undefined}>
          {watching
            ? watching.hook?.listeningAt
              ? ran(watching.hook.listeningAt)
              : "—"
            : schedule.active
              ? nextRun(trigger)
              : offWord(schedule)}
        </span>
        <span className="w-[108px] tabular-nums">
          {schedule.lastRun ? ran(schedule.lastRun.fireAt) : "—"}
        </span>
        <button
          type="button"
          className="tog"
          aria-checked={schedule.active}
          role="switch"
          aria-label={schedule.active ? "Pause future runs" : "Turn it on"}
          title={schedule.active ? "Pause future runs" : "Turn it on"}
          onClick={async (e) => {
            e.stopPropagation();
            await flip();
          }}
        >
          <i />
        </button>
        <IconButton
          of={MoreHorizontal}
          label="More"
          className="hov"
          onClick={(e) => menu.show(e, schedule)}
        />
      </button>
      {menu.open && <ContextMenu at={menu.open.at} items={items} onClose={menu.close} />}
    </>
  );
}

/**
 * Whether a person switched this off, as opposed to Firetower stopping it or
 * nobody having turned it on yet.
 *
 * Three off states and one tag between them: `Firetower stopped it` is
 * [`pauseTag`]'s, a trigger nobody has approved carries none at all, and this
 * is the third.
 */
function pausedByHand(schedule: Schedule): boolean {
  return !schedule.active && !!schedule.approvedAt && !schedule.pausedReason;
}

/**
 * Whether a hook exists and the host has never come back.
 *
 * **Only with a registration.** A trigger that has never been turned on has
 * no hook, so there is nothing that has failed to speak, and `Not listening`
 * must not appear on it — the switch being off is the whole of that state.
 */
function notListening(watching: Watching): boolean {
  return !!watching.hook && !watching.hook.listeningAt;
}

/**
 * What a row says under the name, in the server's words.
 *
 * **The zone belongs to a clock and nothing else.** `reads` is written by the
 * server for both kinds — one string with one author, so this line and the
 * read-back cannot disagree — and the zone is appended only where there is a
 * time of day for it to qualify. A GitHub trigger's sentence already names
 * the repository and the branch and has nothing a zone would mean.
 */
export function saysWhen(schedule: Schedule): string {
  const trigger = schedule.triggers[0];
  if (!trigger) return "No trigger";
  return trigger.kind === "cron" ? `${trigger.reads} ${trigger.timezone}` : trigger.reads;
}

function Examples({ first, onPick }: { first?: boolean; onPick: (e: Example) => void }) {
  return (
    <section className="lsec">
      <h2>
        Start from an example <span className="n">{EXAMPLES.length}</span>
      </h2>
      {/* Nothing under the heading the first time: the cards say what they
          are. Once there are schedules, one line on what picking one does. */}
      {!first && (
        <p className="note" data-testid="sch-eg-note">
          {COPY.EXAMPLES_NOTE}
        </p>
      )}
      <div className="s-egs">
        {EXAMPLES.map((e) => (
          <button className="s-eg" key={e.name} onClick={() => onPick(e)}>
            {/* The glyph says which kind of cause this is, which is the one
                thing the card's own words do not: `Every Monday at 07:00` and
                `When a pull request is merged into main` read as two kinds of
                sentence, and the mark says so before either is read. */}
            <span className="ic">
              <Icon of={watched(e) ? GitPullRequest : Clock} size={16} />
            </span>
            <b>{e.name}</b>
            <s>{e.says}</s>
            <p>{e.does}</p>
            <span className="makes">{e.makes}</span>
          </button>
        ))}
      </div>
    </section>
  );
}

/**
 * Every run from every schedule, newest first, banded by day.
 *
 * A page behind a row in the panel rather than a scope behind a switch, and
 * built from the same rows each schedule's own history draws — so the two
 * cannot disagree about what happened.
 *
 * **There was a filter here for one round and it is gone.** It read *Still
 * holding a workspace* and was the destination of a link from a refused run —
 * the remedy half of the disk floor. It is out of scope by ruling, and
 * removing it is the point rather than an omission: it listed only scheduled
 * workspaces, so the machine it pointed at could be full of work the list
 * never showed.
 */
function AllRuns() {
  const feed = useAllRuns({ limit: 50 });
  const runs = useMemo(() => feed.data ?? [], [feed.data]);
  const bands = useMemo(() => {
    const today: typeof runs = [];
    const yesterday: typeof runs = [];
    const earlier: typeof runs = [];
    const now = new Date();
    for (const r of runs) {
      const when = new Date(r.fireAt);
      if (when.toDateString() === now.toDateString()) today.push(r);
      else if (new Date(now.getTime() - 86_400_000).toDateString() === when.toDateString())
        yesterday.push(r);
      else earlier.push(r);
    }
    return [
      ["Today", today],
      ["Yesterday", yesterday],
      ["Earlier", earlier],
    ] as const;
  }, [runs]);

  return (
    <div className="scroll-slim h-full overflow-y-auto">
      <Section
        title="All runs"
        // **"The newest", not "every".** This reads a bounded window —
        // `useAllRuns({ limit })` — so a fleet with a year of history has
        // more than is on screen, and the heading was promising all of it.
        // Not paged like one schedule's history is: a cursor across
        // schedules needs a tie-break, because two of them can fire at the
        // same instant, and that wants `(fire_at, id)` and an index to match.
        note="The newest runs from every schedule."
        settling={feed.isPending}
      >
        {bands
          .filter(([, rows]) => rows.length > 0)
          .map(([band, rows]) => (
            <section className="lsec" key={band}>
              <h2>
                {band} <span className="n">{rows.length}</span>
              </h2>
              <div className="colhead">
                <span className="w-4" />
                <span className="flex-1">Schedule, and what the run did</span>
                <span className="w-[132px]">Ran</span>
                <span className="w-[80px]">Took</span>
              </div>
              <div className="lrows">
                {rows.map((r) => (
                  <button
                    className="r"
                    key={r.id}
                    onClick={() => navigate(`/schedules/${r.scheduleId}`)}
                    title={runLine(r)}
                  >
                    <span className="g">
                      <RunMark run={r} />
                    </span>
                    <span className="tx flex-1">
                      <b>{r.scheduleName}</b>
                      <s>{runLine(r)}</s>
                    </span>
                    <span className="w-[132px] tabular-nums">{ran(r.fireAt)}</span>
                    <span className="w-[80px] tabular-nums">{took(r)}</span>
                  </button>
                ))}
              </div>
            </section>
          ))}
        {runs.length === 0 && <p className="note">Nothing has run yet.</p>}
      </Section>
    </div>
  );
}

/** The way back, for a detail screen. */
export function BackToSchedules() {
  return (
    <button className="out" onClick={() => navigate("/schedules")}>
      <Icon of={ArrowLeft} size={14} />
      Schedules
    </button>
  );
}

/** Start one now, where a run is not already going. */
export function RunNowButton({ schedule, onDone }: { schedule: Schedule; onDone: () => void }) {
  return (
    <button
      className="btn plain"
      disabled={!schedule.approvedAt}
      title="Starts a run now. The schedule is unchanged, and the run waits if it needs you."
      onClick={async () => {
        await runScheduleNow(schedule.id);
        onDone();
      }}
    >
      <Icon of={Play} size={14} />
      Run now
    </button>
  );
}
