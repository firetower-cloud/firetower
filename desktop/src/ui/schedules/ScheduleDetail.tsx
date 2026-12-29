/**
 * One schedule, opened.
 *
 * The skill detail's shape: a head, the thing itself, and a rail of facts
 * cards beside it.
 *
 * Three things on this screen are decisions rather than layout.
 *
 * **Pausing the clock and stopping a run are two controls.** *Stop the run*
 * is present only while one is going, and pausing never touches it. A
 * schedule that paused itself with a run still going is the shape of the
 * overrun stop, and it is the reason these cannot be one button.
 *
 * **A refused run is drawn as a fact, not an error.** Nothing broke: the
 * schedule is on, its clock is untouched, and the next occurrence will be
 * attempted. So no triangle, no banner — a banner is what *Firetower stopped
 * this schedule* gets, and that is a state change, which this is not. And
 * nothing in it is pressable, because there is nothing to offer: no view of
 * workspaces by machine and no control to free space. A refusal that offers
 * nothing is a legitimate thing to ship; dressing it as though it offers
 * something is not.
 *
 * **The count of kept workspaces is drawn in both switch states.** There is
 * no cap and no ceiling. With nothing deleting to make room, this number is
 * the only thing that says whether somebody's machines are filling.
 */
import { useEffect, useMemo, useState } from "react";
import { ArrowUpRight, MoreHorizontal, Pencil, ShieldAlert, Square, TriangleAlert } from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { Icon, IconButton } from "~/components/ui";
import { WhereTo } from "~/ui/config/bits";
import { navigate } from "~/shims/next-navigation";
import { useConfirm } from "~/ui/Confirm";
import { ContextMenu, useMenu, type MenuItem } from "~/ui/ContextMenu";
import {
  deleteSchedule,
  getListSchedulesQueryKey,
  pauseSchedule,
  resumeSchedule,
  approveSchedule,
  useOneSchedule,
  useScheduleRuns,
} from "~/api/generated/schedules/schedules";
import { destroySession, sessionWork } from "~/api/generated/sessions/sessions";
import { useRepos, why } from "~/data";
import type { Schedule, ScheduleRun } from "~/api/generated/model";
import { BackToSchedules, RunNowButton, saysWhen } from "./SchedulesPage";
import { NewSchedule } from "./NewSchedule";
import { PickOne } from "~/ui/menus";
import { RunMark, fires, inFlight, keptWhy, ran, runLine, stillMoving, took } from "./view";
import { pauseSays, stoppedByFiretower } from "./words";

/**
 * What the `…` offers.
 *
 * **Delete stays in here**, and that is deliberate: a destructive action
 * drawn beside *Run now* — a control somebody presses repeatedly — is how a
 * schedule somebody meant to pause gets deleted. Overflow is the right home
 * for it.
 *
 * **But a `…` concealing one item reads as a disabled control**, which is the
 * objection the trigger cell's one-item dropdown was rejected for, and this
 * menu held only Delete. So it holds the other act a schedule has — making
 * another one like it — with the separator the product uses to set a
 * destructive item apart.
 *
 * Pure and exported so `sheet.test.tsx` can hold the rule: more than one
 * item, and the destructive one last.
 */
export function actions(acts: { onCopy: () => void; onDelete: () => void }): MenuItem[] {
  return [
    { label: "Duplicate", onPick: acts.onCopy },
    "-",
    { label: "Delete", tone: "danger", onPick: acts.onDelete },
  ];
}

export function ScheduleDetail({ schedule: given }: { schedule: Schedule }) {
  const client = useQueryClient();
  const confirm = useConfirm();
  const menu = useMenu<Schedule>();
  /* For the branch row: a repository knows its own default, and a schedule
     with no `base` cuts from it. */
  const repos = useRepos();

  /**
   * **This page follows a run while one is moving.**
   *
   * Starting a run answers with its id and nothing else — the launch happens
   * off the request, on the sweep's own task — so the state that matters
   * arrives *after* the press. Without this the screen kept whatever it had
   * when the button was released, which for a refused run was a claimed row
   * and no sentence, and it never corrected itself.
   *
   * Five seconds while something is unsettled, and nothing at all when
   * nothing is: a launch takes seconds, and a it at rest changes a few
   * times a day.
   */
  const [moving, setMoving] = useState(false);
  /* **The same sheet the create screen uses**, filled in. `?edit=1` is read
     once on the way in, for the rail's row and for a link somebody kept;
     afterwards this is ordinary state, like the create sheet on the library
     screen. */
  /* Opens the same sheet with every control filled in and Create writing a
     new schedule — which, like everything that merely creates, arrives
     switched off for somebody to read and turn on. */
  const [copying, setCopying] = useState(false);
  /* Changing the page size starts again at the newest page: the cursors in
     the stack are boundaries of pages that no longer exist at the new size,
     and keeping them would skip or repeat whatever fell across the seam. */
  const resize = (n: number) => {
    setSize(n);
    setOlder([]);
  };
  const [editing, setEditing] = useState(
    () => typeof window !== "undefined" && window.location.hash.includes("edit=1"),
  );
  const watch = moving ? 5_000 : false;

  /**
   * **A page of history, and a stack of where the pages began.**
   *
   * Ten by default. The screen used to read a fixed twenty and draw the lot,
   * which is fine for a schedule that has run twice and is 365 rows in a
   * browser for one that has run daily for a year.
   *
   * The cursor is the `fireAt` of the last row drawn, and going back is
   * popping the stack rather than subtracting a page — see
   * `api::schedules::RunPage` for why this is a cursor at all. A stack
   * because a cursor only knows how to go forward: `older` holds the
   * boundary each page after the first started at, so its depth is also the
   * page number.
   */
  const [size, setSize] = useState(10);
  const [older, setOlder] = useState<string[]>([]);
  const before = older[older.length - 1];
  const history = useScheduleRuns(
    given.id,
    { limit: size, before },
    // **Only the newest page follows a moving run.** An older page cannot
    // change: every run on it settled before the one that is moving started.
    { query: { refetchInterval: before ? false : watch } },
  );
  const runs = useMemo(() => history.data ?? [], [history.data]);
  /* The schedule itself, read here rather than taken from the list, so the
     count of runs and the rows under it come from the same moment. They did
     not, and the footnote said "the last 2 of 1 runs". */
  const fresh = useOneSchedule(given.id, { query: { refetchInterval: watch } });
  /* **The fresh copy, under a name of its own**, and the one handed in is
     `given` so that nothing below can read a value from the moment the list
     was last fetched. That is what let the count and the rows disagree. */
  const it = fresh.data ?? given;

  useEffect(() => setMoving(stillMoving(runs)), [runs]);

  const refresh = () => {
    client.invalidateQueries({ queryKey: getListSchedulesQueryKey() });
    fresh.refetch();
    history.refetch();
  };
  const trigger = it.triggers[0];
  const norepo = !it.repoId;
  /* Nothing is deleted automatically when the switch is off, and also when
     there is no repository to tell a clean run from a dirty one. Both keep
     everything, and both show the count. */
  const keepall = !it.deleteCleanRuns || norepo;
  const live = inFlight(runs);
  const refused = runs[0]?.state === "refused" ? runs[0] : null;
  const said = pauseSays(it, machineNamed(runs));

  const items: MenuItem[] = actions({
    onCopy: () => setCopying(true),
    onDelete: async () => {
      const sure = await confirm({
        title: `Delete ${it.name}?`,
        body: live
          ? "The schedule stops. Its run history is deleted and cannot be recovered. One run is in progress — it will finish and its workspace stays. To stop it, close this and use Stop the run."
          : "The schedule stops. Its run history is deleted and cannot be recovered. Workspaces from past runs are not affected.",
        action: "Delete it",
        tone: "danger",
      });
      if (!sure) return;
      await deleteSchedule(it.id);
      await refresh();
      navigate("/schedules");
    },
  });

  return (
    <div className="scroll-slim h-full overflow-y-auto">
      <div className="pg">
        <BackToSchedules />

        <div className="s-head">
          <div>
            <h1>{it.name}</h1>
            <p className="sub">
              {saysWhen(it)}.
              {it.active ? "" : stoppedByFiretower(it) ? " Stopped by Firetower." : " Paused."}
            </p>
          </div>
          <div className="acts">
            {/* **Stopping a run and pausing the clock are two controls**, and
                this one is only here while a run is going. Pausing never
                touches a run in flight — the schedule that paused itself with
                a run still going is the shape of the overrun stop, and it is
                why these cannot be one button.

                It ends the agent in this run, not the workspace: what it
                leaves behind is the thing somebody opens afterwards to find
                out why it would not finish. */}
            {live ? (
              <button
                className="btn plain"
                title="Stops this run and any agents it started. The workspace stays."
                onClick={async () => {
                  if (!live.sessionId) return;
                  const work = await sessionWork(live.sessionId).catch(() => []);
                  const uncommitted = work.reduce((n, c) => n + (c.uncommitted ?? 0), 0);
                  const sure = await confirm({
                    title: "Stop this run?",
                    body: uncommitted
                      ? `The agent stops and its workspace stays, with ${uncommitted} uncommitted file${uncommitted === 1 ? "" : "s"} in it. The schedule is unchanged and will run again at its usual time.`
                      : "The agent stops and its workspace stays. The schedule is unchanged and will run again at its usual time.",
                    action: "Stop the run",
                  });
                  if (!sure) return;
                  await destroySession(live.sessionId, { workspace: false });
                  history.refetch();
                  await refresh();
                }}
              >
                <Icon of={Square} size={14} />
                Stop the run
              </button>
            ) : (
              <RunNowButton schedule={it} onDone={refresh} />
            )}
            <button className="btn plain" onClick={() => setEditing(true)}>
              <Icon of={Pencil} size={14} />
              Edit
            </button>
            {/* **A button, like `SkillSources`' own switch.** A `span` with
                `tabIndex` draws correctly and does nothing from a keyboard —
                no Enter, no Space — because nothing gives a span a button's
                activation behaviour. */}
            <button
              type="button"
              className="tog"
              role="switch"
              aria-checked={it.active}
              aria-label={it.active ? "Pause future runs" : "Turn it on"}
              title={it.active ? "Pause future runs" : "Turn it on"}
              onClick={async () => {
                if (it.active) await pauseSchedule(it.id);
                else if (it.approvedAt) await resumeSchedule(it.id);
                else await approveSchedule(it.id, { revision: it.revision });
                await refresh();
              }}
            >
              <i />
            </button>
            <span className="text-body text-dim">{it.active ? "On" : "Off"}</span>
            <IconButton of={MoreHorizontal} label="More" onClick={(e) => menu.show(e, it)} />
          </div>
        </div>

        {/* **It cannot run.** In brick, leading with the fix. A different
            thing from a it that stopped itself, which is amber. */}
        {it.active && cannotRun(it, runs) && (
          <div className="s-conseq" data-tone="brick">
            <Icon of={TriangleAlert} size={16} />
            <div>
              <p>{cannotRun(it, runs)}</p>
            </div>
          </div>
        )}

        {said && (
          <div className="s-conseq" data-tone="amber">
            <Icon of={ShieldAlert} size={16} />
            <div>
              <p>
                <b>{said.headline}</b>
              </p>
              <p>{said.because}</p>
            </div>
          </div>
        )}

        <div className="s-two">
          <div>
            <div>
              <h2 className="s-h3">Prompt</h2>
              <div className="s-prompt">{it.prompt}</div>
            </div>

            <div className="s-blk">
              <h2 className="s-h3">Schedule</h2>
              <p className="s-reads">
                {trigger?.reads} <span className="mono">{trigger?.timezone}</span>
                {it.active && (trigger?.nextFires ?? []).length > 0 ? (
                  <span className="s-fires">
                    Next three runs: {(trigger?.nextFires ?? []).map(fires).join(", ")}.
                  </span>
                ) : (
                  <span className="s-fires">Will not run until you turn it on.</span>
                )}
                <Travelling zone={trigger?.timezone} />
              </p>
            </div>

            <div className="s-blk">
              <h2 className="s-h3">
                Run history <span className="n">{it.runsTotal}</span>
              </h2>
              <History
                runs={runs}
                /* **Why there are no rows, when there are none.** An empty
                   list and a refused read are different facts and the panel
                   drew the first for both — see `History`. */
                unreadable={history.isError ? why(history.error) : null}
                norepo={norepo}
                keepall={keepall}
                total={it.runsTotal}
                size={size}
                onSize={resize}
                page={older.length + 1}
                onOlder={() =>
                  setOlder((seen) =>
                    runs.length > 0 ? [...seen, runs[runs.length - 1].fireAt] : seen,
                  )
                }
                onNewer={() => setOlder((seen) => seen.slice(0, -1))}
                /* There is more below when this page came back full. A short
                   page is the end of the history, which is cheaper and more
                   honest than counting what is left. */
                more={runs.length === size}
              />
              {refused && refused.errorCode === "NoCapacity" && (
                <WhereTo className="mt-[22px]">
                  <b>Runs are being refused rather than started.</b> Nothing is deleted to make
                  room. A refused run is not a failure, so this is not moving the schedule
                  towards pausing itself, and the next run will be attempted at its usual time.
                </WhereTo>
              )}
            </div>
          </div>

          <aside>
            <Facts
              title="Environment"
              rows={[
                [
                  it.repos.length > 1 ? "Repositories" : "Repository",
                  it.repos.length > 0 ? it.repos.map((r) => r.slug).join(", ") : "None",
                  true,
                ],
                // **The branch it will actually cut from, not an em dash.**
                // An absent `base` is not "nothing" — `NewSession.base` is
                // documented as "omit for the repository's default", so the
                // run cuts from whatever that is. The row said `—` about a
                // schedule with a repository, which is the one case where
                // there is always an answer. Dropped entirely without a
                // repository, where there is genuinely nothing to branch
                // from.
                ...(it.repos.length > 0
                  ? [["Base branch", baseOf(it, repos.data), true] as [string, string, boolean]]
                  : []),
                // **Named, and never "first available" again.** A schedule
                // names the machine it runs on. One written before it did
                // names none, and the note under this card says what that
                // means rather than the row saying words the ruling retired.
                ["Machine", it.hostName ?? "Not named", true],
              ]}
            />
            {/* A schedule from before machines were named. It still runs —
                `NewSession.host_id` of `None` is the old policy, and the
                launch path places it — so this says what will happen and how
                to change it rather than drawing a state the rule now calls
                impossible. Nothing migrates it behind somebody's back:
                choosing where their work runs is theirs, and saving an edit
                pins one, because the sheet always names a machine now. */}
            {!it.hostId && (
              <WhereTo className="mt-[14px]">
                This schedule was made before a schedule named its machine. Each run starts on
                whichever machine is free; <b>Edit</b> it to pin one.
              </WhereTo>
            )}
            {/* **Stacked, because every value here is a sentence.** The
                ordinary card puts the value beside its label on one line
                with an ellipsis, which is right for *First available* and
                wrong for five sentences — all five truncated, at every
                width, with no tooltip to recover them. */}
            <div className="facts-card s-stack">
              <h3>When a run cannot finish</h3>
              <dl>
                <dt>If approval is needed</dt>
                <dd>The action is blocked. The run carries on.</dd>
                <dt>If the agent needs you</dt>
                <dd>
                  After 15 minutes it stops waiting. The workspace stays open and the question is
                  kept, so you can still answer it.
                </dd>
                <dt>If a run is missed</dt>
                <dd>
                  A run whose time passes while Firetower is down is recorded as missed. It is never
                  run late.
                </dd>
                <dt>If a run overruns</dt>
                <dd>
                  It is never stopped. The next run is skipped, and a second overrun pauses
                  the schedule.
                </dd>
                <dt>If a machine is low on disk</dt>
                <dd>
                  The run is refused and nothing starts. It does not count as a failure, so this
                  never pauses the schedule.
                </dd>
              </dl>
            </div>

            <div className="facts-card">
              <h3>Workspace</h3>
              <dl>
                <dt>Created</dt>
                <dd>New for each run</dd>
                <dt>Visible to</dt>
                <dd>Only you</dd>
              </dl>
              {norepo ? (
                <div className="s-pop" data-k="kept">
                  <div className="s-poph">
                    <b>Kept</b>
                    <span>{it.workspacesKept} open</span>
                  </div>
                  <span className="line warn">
                    <i />
                    Every run, however it ends
                  </span>
                  <p className="s-cardnote">
                    Nothing is checked out, so git never sees this workspace and cannot say what a
                    run left in it. Deleting one would delete every file the agent made. Nothing
                    here is deleted automatically.
                  </p>
                </div>
              ) : it.deleteCleanRuns ? (
                <>
                  <div className="s-pop" data-k="gone">
                    <div className="s-poph">
                      <b>Deleted</b>
                      <span>as each run finishes</span>
                    </div>
                    <span className="line ok">
                      <i />A run that finished clean
                    </span>
                    <p className="s-cardnote">
                      The workspace and its conversation go inside a minute. The run history line
                      stays.
                    </p>
                  </div>
                  <div className="s-pop" data-k="kept">
                    <div className="s-poph">
                      <b>Kept</b>
                      <span data-loud={!!refused}>{it.workspacesKept} open</span>
                    </div>
                    <span className="line warn">
                      <i />A run that failed
                    </span>
                    <span className="line warn">
                      <i />A run that stopped because it needed you
                    </span>
                    <span className="line warn">
                      <i />A run that left files uncommitted or unpushed
                    </span>
                    <span className="line warn">
                      <i />A run whose machine could not be reached when it finished
                    </span>
                    <p className="s-cardnote">
                      Nothing bounds this. Each kept workspace holds between 0.5 and 2&nbsp;GB on
                      its machine. When a machine runs low, runs are refused instead of started, and
                      nothing is deleted to make room. <b>This count is the only warning.</b>
                    </p>
                  </div>
                </>
              ) : (
                <div className="s-pop" data-k="kept">
                  <div className="s-poph">
                    <b>Kept</b>
                    <span>{it.workspacesKept} open</span>
                  </div>
                  <span className="line warn">
                    <i />
                    Every run, clean or not
                  </span>
                  <p className="s-cardnote">
                    Nothing is deleted automatically and nothing bounds the total. One run&rsquo;s
                    conversation has measured 9.3&nbsp;MB.
                  </p>
                </div>
              )}
            </div>

            <Facts
              title="Who made it"
              rows={
                it.made.byAgent
                  ? [
                      ["Proposed by", it.made.who, true],
                      ["In", it.made.fromWorkspaceName ?? "a conversation", true],
                    ]
                  : [["Made by", "You"]]
              }
            />
          </aside>
        </div>
      </div>
      {menu.open && <ContextMenu at={menu.open.at} items={items} onClose={menu.close} />}
      {editing && (
        <NewSchedule
          from={null}
          editing={it}
          onClose={() => {
            setEditing(false);
            void refresh();
          }}
        />
      )}
      {copying && (
        <NewSchedule from={null} copyOf={it} onClose={() => setCopying(false)} />
      )}
    </div>
  );
}

/**
 * The run history, twenty rows.
 *
 * **It survives its workspace being deleted.** The line, the outcome, the
 * timing and the summary are on the run rather than joined from the session,
 * so a purged workspace leaves the row exactly as it was. The arrow is the
 * whole difference somebody can act on — a row with one opens a workspace, a
 * row without one is a record and nothing more — and it is drawn rather than
 * left to hover, because a tooltip is not an affordance on a surface that can
 * be touched.
 *
 * **Exported for its tests**, the way `actions` and `baseOf` are. The three
 * states it draws — rows, nothing yet, and *the read was refused* — differ by
 * two props, and reaching them through the whole screen would mean seeding a
 * schedule, its triggers, its repositories and its machine to assert on a
 * sentence none of those decide.
 */
export function History({
  runs,
  unreadable,
  norepo,
  keepall,
  total,
  size,
  onSize,
  page,
  more,
  onOlder,
  onNewer,
}: {
  runs: ScheduleRun[];
  /**
   * What the server said, when the history could not be read at all.
   *
   * `null` is a read that worked — which is the only state in which an
   * empty list means *there are none*.
   */
  unreadable: string | null;
  norepo: boolean;
  keepall: boolean;
  /** Every run this schedule has ever had, which is what the heading counts. */
  total: number;
  size: number;
  onSize: (n: number) => void;
  /** Which page this is, counting from one. */
  page: number;
  /** Whether there is anything older than this page. */
  more: boolean;
  onOlder: () => void;
  onNewer: () => void;
}) {
  /**
   * **A refused read is not an empty history, and this panel said it was.**
   *
   * `runs` is `history.data ?? []`, so every way the read can fail arrived
   * here as zero rows and drew *No runs yet* — under a heading counting the
   * real total off `GET /schedules/{id}`, which is answered. So the panel
   * stated a falsehood with the number contradicting it one line up.
   *
   * It became reachable when `Gate` let an unpaid administrator into
   * `/schedules`: the list and one schedule are open from behind the paywall
   * and `/schedules/{id}/runs` is not, so this is the first screen in the
   * product that routinely draws a schedule whose history it may not read.
   * It was never only the paywall, though — a 500, a dropped connection or a
   * revoked session all landed in the same sentence, which is why the branch
   * is on *the read failed* rather than on the status.
   *
   * **The words are the server's own**, through `why`, rather than a
   * sentence of this panel's. There is one refusal on this path and it is
   * `billing::paywall::copy::NOT_SUBSCRIBED`; a second phrasing here is how
   * a customer comes to believe the screen and the gate disagree about
   * whether they have paid. `why` is already the house answer to *what did
   * the server say* and already carries the one substitution that needs
   * making.
   */
  if (unreadable) {
    return (
      <p className="s-foot-note" data-testid="runs-unreadable">
        {unreadable}
      </p>
    );
  }
  if (runs.length === 0) {
    return <p className="s-foot-note">No runs yet. It will not run until you turn it on.</p>;
  }
  return (
    <>
      <div className="colhead">
        <span className="w-4" />
        <span className="flex-1">What the run did</span>
        <span className="w-[132px]">Ran</span>
        <span className="w-[80px]">Took</span>
        <span className="w-5" />
      </div>
      <div className="s-runs">
        {runs.map((r) => (
          <button
            className="s-run"
            key={r.id}
            data-gone={!r.workspaceKept}
            title={keptWhy(r, { norepo, keepall })}
            onClick={() => r.workspaceKept && r.sessionId && navigate(`/sessions/${r.sessionId}`)}
          >
            <span className="g">
              <RunMark run={r} />
            </span>
            <span className="flex-1">{runLine(r)}</span>
            <span className="w-[132px] tabular-nums">{ran(r.fireAt)}</span>
            <span className="w-[80px] tabular-nums">{took(r)}</span>
            <span className="w-5">
              {r.workspaceKept && r.sessionId ? <Icon of={ArrowUpRight} size={14} /> : null}
            </span>
          </button>
        ))}
      </div>
      {/* **The pager, and only when there is something to page.** A
          schedule with four runs and a page of ten is the whole history, and
          a row of controls under it would be furniture. */}
      {(more || page > 1) && (
        <div className="s-pager">
          <button className="btn plain" disabled={page === 1} onClick={onNewer}>
            Newer
          </button>
          <button className="btn plain" disabled={!more} onClick={onOlder}>
            Older
          </button>
          <span className="s-pagesize">
            <PickOne
              label="Runs per page"
              value={String(size)}
              options={[5, 10, 20].map((n) => ({ value: String(n), label: `${n} per page` }))}
              onPick={(v) => onSize(Number(v))}
            />
          </span>
        </div>
      )}
      <p className="s-foot-note">
        {/* **It cannot say "the last 2 of 1".** It did, because the rows came
            from one read and the total from another, taken at a different
            moment. Both come from the same refetch now, and the sentence is
            still written so that a total which has not caught up says the
            plain thing rather than an impossible one.
            **And it cannot say "all 10" of a history with 365.** A page is a
            subset the moment paging exists, so the sentence says which page
            it is rather than implying there is nothing else. */}
        {total > runs.length
          ? page === 1
            ? `Showing the newest ${runs.length} of ${total} runs. `
            : `Page ${page}, showing ${runs.length} of ${total} runs. `
          : `Showing ${runs.length === 1 ? "the one run" : `all ${runs.length} runs`}. `}
        {norepo
          ? "Without a repository, runs are not summarised. The outcome and the timing are still kept."
          : "Each line is the agent’s own summary, written when it hands back. A run without one shows what git can see instead."}
      </p>
    </>
  );
}

/**
 * A card of short facts, label beside value.
 *
 * The third element of a row says the value may **wrap** rather than
 * ellipsise: a repository slug and a workspace name are long enough to lose
 * their ends on a 300px rail, and the end of `firetower-cloud/firetower` is
 * the half that says which repository. A value that is a whole *sentence*
 * belongs in `.s-stack` instead, not here.
 */
/**
 * The branch each run cuts from.
 *
 * **An absent `base` is the repository's default, not nothing.**
 * `NewSession.base` says so — "omit for the repository's default" — so the
 * row drew `—` about the one case where there is always an answer. Named
 * where the repository has told us what its default is, and described where
 * it has not: a repository can be connected before any worker has read it,
 * and `default_branch` is null until one does.
 *
 * Two repositories with different defaults cannot be named in one row, so
 * that one says what the rule is instead of picking a side.
 */
export function baseOf(
  schedule: Schedule,
  repos: { id: string; defaultBranch?: string | null }[],
): string {
  if (schedule.base) return schedule.base;
  if (schedule.repos.length > 1) return "Each repository's default";
  const its = repos.find((r) => r.id === schedule.repos[0]?.id);
  return its?.defaultBranch ?? "The repository's default";
}

function Facts({ title, rows }: { title: string; rows: [string, string, boolean?][] }) {
  return (
    <div className="facts-card">
      <h3>{title}</h3>
      <dl>
        {rows.map(([k, v, wrap]) => (
          <div key={k} className="contents">
            <dt>{k}</dt>
            <dd className={wrap ? "s-wrap" : undefined} title={v}>
              {v}
            </dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

/**
 * The schedule keeps its own zone when this computer is somewhere else.
 *
 * Said rather than converted: a schedule set for Europe/Paris runs at 07:00
 * in Paris whatever the laptop reading it thinks the time is, and the row has
 * to say what that means where you are standing.
 */
function Travelling({ zone }: { zone?: string }) {
  const here = Intl.DateTimeFormat().resolvedOptions().timeZone;
  if (!zone || !here || here === zone) return null;
  return (
    <span className="s-fires text-[var(--color-amber)]">
      This computer is set to {here}. The schedule keeps {zone}.
    </span>
  );
}

/**
 * Why this one cannot run, when the history says so plainly.
 *
 * Leads with the fix. Derived from the last run rather than stored, for the
 * same reason the pause sentence is.
 */
function cannotRun(schedule: Schedule, runs: ScheduleRun[]): string | null {
  const last = runs.find((r) => r.state === "failed");
  if (!last) return null;
  if (last.errorCode === "RepoNotConnected") {
    return `Cannot run: ${schedule.repoSlug ?? "the repository"} is not connected. There is nothing to check out — reconnect it on the Repositories screen, or point this schedule at a different one.`;
  }
  if (last.errorCode === "HostUnreachable" && last.hostName) {
    return `Cannot run: ${last.hostName} is not responding. Turn it back on, or set this schedule to use the first available machine.`;
  }
  return null;
}

/** The machine every failure in the streak named, when they all named one. */
function machineNamed(runs: ScheduleRun[]): string | null {
  const named = runs
    .filter((r) => r.errorCode === "HostUnreachable")
    .map((r) => r.hostName)
    .filter((n): n is string => !!n);
  if (named.length === 0) return null;
  return named.every((n) => n === named[0]) ? named[0] : null;
}
