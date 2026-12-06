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
import {
  ArrowUpRight,
  CircleSlash2,
  ExternalLink,
  MoreHorizontal,
  Pencil,
  Radio,
  ShieldAlert,
  Square,
  TriangleAlert,
} from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { Icon, IconButton } from "~/components/ui";
import { WhereTo } from "~/ui/config/bits";
import { navigate } from "~/shims/next-navigation";
import { useConfirm } from "~/ui/Confirm";
import { ContextMenu, useMenu, type MenuItem } from "~/ui/ContextMenu";
import {
  checkHook,
  deleteSchedule,
  getListSchedulesQueryKey,
  pauseSchedule,
  resumeSchedule,
  approveSchedule,
  useOneSchedule,
  useScheduleDeliveries,
  useScheduleRuns,
} from "~/api/generated/schedules/schedules";
import { destroySession, sessionWork } from "~/api/generated/sessions/sessions";
import { useRepos } from "~/data";
import type { Schedule, ScheduleRun, TriggerDelivery } from "~/api/generated/model";
import { BackToSchedules, RunNowButton, saysWhen } from "./SchedulesPage";
import { NewSchedule } from "./NewSchedule";
import { PickOne } from "~/ui/menus";
import {
  RunMark,
  clockOf,
  fires,
  inFlight,
  keptWhy,
  ran,
  runLine,
  stillMoving,
  took,
  watchingOf,
  type Watching,
} from "./view";
import * as COPY from "./copy";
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
  /* The clock, where this schedule's cause is one. A zone, an expression and
     three next fire times are the cron arm's and a merge has none of them. */
  const clock = clockOf(trigger);
  /* And the repository, where the cause is a merge. Everything below that
     differs between the two kinds asks one of these two rather than reading
     `kind` again. */
  const watching = watchingOf(trigger);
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
        /* **A trigger's body names the hook.** Deleting writes to a third
           party under this person's own account, which is worth stating
           before a destructive press — and it is best effort (D9), so the
           sentence says what is removed rather than promising it lands.
           Only where there is a registration to remove. */
        body:
          watching && watching.hook
            ? COPY.deleteBody(watching.repo.name)
            : live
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
            {/* **The trigger's own sentence, the server's**, then what the
                host has or has not said. A clock's line is unchanged. */}
            <p className="sub" data-testid={watching ? "trg-page-reads" : undefined}>
              {watching ? watching.says : `${saysWhen(it)}.`}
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
            ) : watching ? (
              /* **`Run now` is not offered on a GitHub trigger**, and it is
                 absent rather than disabled. On a clock it replays the spec at
                 a fire time; a trigger has no event, so there is no delivery
                 to compose a block of identifiers from — and inventing them is
                 what D14 exists to forbid. Offering it would mean fabricating
                 the facts or sending an empty block, and a disabled control is
                 a promise that pressing it would do the thing. Replaying a
                 delivery that actually happened is the real answer to this
                 want, and it is a later pass.

                 **Stopping a run is still offered**, above: a triggered run is
                 a session exactly as a scheduled one is. */
              null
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

        {/* **The three listening states, and the two controls beside
            them.** `Check again` has nothing periodic behind it in pass one,
            which makes it the whole of the health story — and `Delete
            trigger` is beside it because `GitHub does not have this hook.` has
            to have a way out in the same place it is said. */}
        {watching && <Listening schedule={it} watching={watching} onGone={refresh} />}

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
                {trigger?.reads} <span className="mono">{clock?.timezone}</span>
                {it.active && (clock?.nextFires ?? []).length > 0 ? (
                  <span className="s-fires">
                    Next three runs: {(clock?.nextFires ?? []).map(fires).join(", ")}.
                  </span>
                ) : (
                  <span className="s-fires">Will not run until you turn it on.</span>
                )}
                <Travelling zone={clock?.timezone} />
              </p>
            </div>

            {watching ? (
              <WhatArrived schedule={it} />
            ) : (
            <div className="s-blk">
              <h2 className="s-h3">
                Run history <span className="n">{it.runsTotal}</span>
              </h2>
              <History
                runs={runs}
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
            )}
          </div>

          <aside>
            {/* **`On GitHub`, not `Trigger`** — which would collide with the
                destination's own name — and it mirrors the list's section
                heading so the same two words name the same thing in both
                places. */}
            {watching && (
              <Facts
                title={COPY.FACTS_GITHUB}
                rows={[
                  [COPY.FACTS_REPO, watching.repo.name, true],
                  [COPY.FACTS_BASE, watching.base ?? COPY.BASE_ANY, true],
                  /* **A timestamp, not an assertion** (D17), and an em dash
                     for a trigger nothing has ever spoken to. It keeps
                     ticking while paused, because a pause writes nothing to
                     github.com — the hook stays registered and Firetower is
                     the one ignoring what it delivers. */
                  [
                    COPY.FACTS_HEARD,
                    watching.hook?.listeningAt ? ran(watching.hook.listeningAt) : "—",
                  ],
                  /* Whose sign-in registered the hook. One Firetower holds
                     one token per person per host, so this is the owner. */
                  [COPY.FACTS_WHO, it.made.byAgent ? it.made.who : "You", true],
                ]}
              />
            )}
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
            {/* **Four facts about a merge starting nothing, which had
                nowhere else to live.** Every one of them is a thing somebody
                finds out afterwards otherwise, and the second is the most
                load-bearing sentence in the pass: there is no queue and no
                redelivery reader, so a merge that lands while Firetower is
                not running leaves no history row at all. */}
            {watching && (
              <div className="facts-card s-stack" data-testid="trg-facts-nothing">
                <h3>{COPY.FACTS_NOTHING}</h3>
                <dl>
                  <dt>{COPY.FACTS_BUSY_K}</dt>
                  <dd>{COPY.FACTS_BUSY_V}</dd>
                  <dt>{COPY.FACTS_DOWN_K}</dt>
                  <dd>{COPY.FACTS_DOWN_V}</dd>
                  <dt>{COPY.FACTS_DISK_K}</dt>
                  <dd>{COPY.FACTS_DISK_V}</dd>
                  {/* Widened from *If this trigger is paused*, so it covers a
                      trigger waiting for approval as well as one somebody
                      switched off. Both lose merges the same way. */}
                  <dt>{COPY.FACTS_PAUSED_K}</dt>
                  <dd>{COPY.FACTS_PAUSED_V}</dd>
                </dl>
              </div>
            )}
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
                {/* **A trigger has no occurrence to miss**, so the row is
                    dropped rather than reworded: it describes a clock, and
                    the merge equivalent is `If Firetower is not running`
                    above. */}
                {!watching && (
                  <>
                    <dt>If a run is missed</dt>
                    <dd>
                      A run whose time passes while Firetower is down is recorded as missed. It is
                      never run late.
                    </dd>
                  </>
                )}
                <dt>If a run overruns</dt>
                {/* The shipped sentence adds that the next run is skipped,
                    which for a trigger is the irrecoverable case and has its
                    own row above. */}
                <dd>
                  {watching ? (
                    COPY.FACTS_OVERRUN_V
                  ) : (
                    <>
                      It is never stopped. The next run is skipped, and a second overrun pauses the
                      schedule.
                    </>
                  )}
                </dd>
                <dt>If a machine is low on disk</dt>
                <dd>
                  {watching ? (
                    COPY.FACTS_DISK_V
                  ) : (
                    <>
                      The run is refused and nothing starts. It does not count as a failure, so this
                      never pauses the schedule.
                    </>
                  )}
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
 * The three listening states, and the two controls that belong beside them.
 *
 * **Listening is proven, not asserted** (D12's companion). GitHub sends a
 * delivery the moment a hook is created, and with nothing polling behind the
 * webhook it is the only thing that will ever say a trigger is alive — so a
 * registration with no proof is `Not listening.` and a trigger that has never
 * been turned on is neither, because it has no hook at all. Collapsing those
 * into one grey row is the failure the states exist to prevent.
 *
 * **`Check again` is the whole of pass one's health story, and somebody has
 * to press it.** Nothing periodic reads the hook — that is a later ticket —
 * so a hook an organisation disabled, or a repository administrator removed
 * by hand, becomes visible only here. That is the single most important thing
 * for anyone deciding whether to leave a trigger switched on unattended.
 *
 * **No address, in any state.** Not the payload URL, not the secret. Nobody
 * ever sees either: the scope Firetower already asks for grants full
 * administration of repository hooks, so there is nothing for a person to
 * copy anywhere, and a field here would be the one honest-looking escape
 * hatch the design exists to avoid.
 */
function Listening({
  schedule,
  watching,
  onGone,
}: {
  schedule: Schedule;
  watching: Watching;
  onGone: () => void;
}) {
  const confirm = useConfirm();
  /* `null` is "not asked since this page opened", which is the ordinary
     state. `false` is GitHub answering that it does not have the hook. */
  const [found, setFound] = useState<boolean | null>(null);
  const [asking, setAsking] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);

  /* **A paused trigger does not read as a dead one.** Its hook stays
     registered and GitHub goes on delivering — a pause writes nothing to
     github.com, which is what lets a phone do it — so what the page says is
     that somebody switched it off, not that nothing is listening. */
  const says = !schedule.active
    ? COPY.PAUSED_FULL_STOP
    : found === false
      ? COPY.STATE_NO_HOOK
      : !watching.hook
        ? COPY.STATE_SETUP
        : watching.hook.listeningAt
          ? COPY.STATE_LISTENING
          : COPY.STATE_NOT_LISTENING;

  const testid = !schedule.active
    ? undefined
    : found === false
      ? "trg-state-nohook"
      : !watching.hook
        ? "trg-state-setup"
        : watching.hook.listeningAt
          ? "trg-state-listening"
          : "trg-state-notlistening";

  return (
    <div className="s-conseq" data-tone={found === false ? "brick" : "neutral"}>
      <Icon of={found === false ? TriangleAlert : Radio} size={16} />
      <div>
        <p data-testid={testid}>
          <b>{says}</b>
        </p>
        {/* The prototype's own least favourite string. It survives because
            pass one still cannot show the difference between a hook GitHub
            refused and one it created and never used. */}
        {says === COPY.STATE_NOT_LISTENING && (
          <p data-testid="trg-state-notlistening-why">{COPY.STATE_NOT_LISTENING_WHY}</p>
        )}
        {refused && <p>{refused}</p>}
        <div className="acts mt-2">
          {watching.hook && (
            <button
              className="btn plain"
              data-testid="trg-act-checkagain"
              disabled={asking}
              onClick={async () => {
                setAsking(true);
                setRefused(null);
                try {
                  setFound((await checkHook(schedule.id)).found);
                } catch (e) {
                  /* The server's own sentence, which is the copy sheet's
                     trigger-page variant of whichever refusal this is. */
                  setFound(null);
                  setRefused(e instanceof Error ? e.message : COPY.ERR_WRITE);
                } finally {
                  setAsking(false);
                }
              }}
            >
              {COPY.CHECK_AGAIN}
            </button>
          )}
          <button
            className="btn plain"
            data-testid="trg-act-delete"
            onClick={async () => {
              const sure = await confirm({
                title: `Delete ${schedule.name}?`,
                body: watching.hook
                  ? COPY.deleteBody(watching.repo.name)
                  : "The schedule stops. Its run history is deleted and cannot be recovered. Workspaces from past runs are not affected, and a run in progress carries on — to stop that, use Stop the run first.",
                action: "Delete schedule",
                tone: "danger",
              });
              if (!sure) return;
              await deleteSchedule(schedule.id);
              onGone();
              navigate("/schedules");
            }}
          >
            {COPY.DELETE_TRIGGER}
          </button>
        </div>
      </div>
    </div>
  );
}

/**
 * Every delivery GitHub made, and what each one started.
 *
 * **Not the run history, and that is the point.** A redelivery carries the
 * same derived key as the delivery that already ran, so it could not be a run
 * row at all — the claim's unique index would refuse it — and a duplicate
 * that cannot be recorded is a duplicate the screen cannot explain. One
 * repository counts hundreds of these against a handful of runs.
 *
 * **The outcome is read through the run, never off the delivery.** A delivery
 * that was admitted says `started` whatever became of the run, so a run the
 * capacity gate refused has a delivery row claiming it started. The run is
 * the only honest answer to "and what did it do".
 *
 * **A row is a number and a sentence, and there is no title.** The record of
 * what arrived holds the derived key, the host's delivery id, the outcome and
 * a timestamp, and nothing else — no payload, and no sentence composed out of
 * one. Rendering a title would mean storing one, and storing it is what was
 * decided against: discarding plaintext after receiving it is retention
 * rather than confidentiality. So the reference is handed over and anyone who
 * wants the prose follows it to GitHub, which is the discipline the prompt
 * applies to an agent, applied to a person.
 */
function WhatArrived({ schedule }: { schedule: Schedule }) {
  const [only, setOnly] = useState<"all" | "started" | "nothing">("all");
  /* A cursor, and a stack of where each page began — the same shape the run
     history uses, and for the same reason. `receivedAt` is not unique within
     a trigger, so the cursor carries the row's id as a tie-break. */
  const [older, setOlder] = useState<{ before: string; beforeId: string }[]>([]);
  const at = older[older.length - 1];
  const page = useScheduleDeliveries(schedule.id, {
    limit: 10,
    only,
    before: at?.before,
    beforeId: at?.beforeId,
  });
  const rows = useMemo(() => page.data?.deliveries ?? [], [page.data]);
  const total = page.data?.total ?? 0;

  return (
    <div className="s-blk">
      <h2 className="s-h3" data-testid="trg-hist-title">
        {COPY.HISTORY_TITLE} <span className="n">{total}</span>
      </h2>
      {/* **Three filters, and `Started` is one word of the receiver's own
          vocabulary.** Everything else is `Nothing started`, which is what
          makes an outcome a later build writes fall on the right side rather
          than disappearing from both. The filter is applied by the server, so
          the count below is the count of what is being paged. */}
      <div className="mt-2">
        <span className="seg2" role="group" aria-label={COPY.HISTORY_TITLE}>
          {(
            [
              ["all", COPY.FILTER_ALL, "trg-hist-all"],
              ["started", COPY.FILTER_STARTED, "trg-hist-started"],
              ["nothing", COPY.FILTER_NOTHING, "trg-hist-nothing"],
            ] as const
          ).map(([id, says, testid]) => (
            <button
              key={id}
              aria-pressed={only === id}
              data-testid={testid}
              onClick={() => {
                setOnly(id);
                setOlder([]);
              }}
            >
              {says}
            </button>
          ))}
        </span>
      </div>
      {rows.length === 0 ? (
        <p className="s-foot-note">Nothing has arrived yet.</p>
      ) : (
        <>
          <div className="colhead">
            <span className="w-4" />
            <span className="flex-1" data-testid="trg-hist-col-did">
              {COPY.COL_DID}
            </span>
            <span className="w-[132px]" data-testid="trg-hist-col-when">
              {COPY.COL_ARRIVED}
            </span>
            <span className="w-[80px]" data-testid="trg-hist-col-took">
              {COPY.COL_TOOK}
            </span>
            <span className="w-5" />
          </div>
          <div className="s-runs">
            {rows.map((d) => (
              <Arrived key={d.id} delivery={d} />
            ))}
          </div>
          {/* A pager only where there is something to page, as the run
              history does. */}
          {(rows.length === 10 || older.length > 0) && (
            <div className="s-pager">
              <button
                className="btn plain"
                disabled={older.length === 0}
                onClick={() => setOlder((seen) => seen.slice(0, -1))}
              >
                Newer
              </button>
              <button
                className="btn plain"
                data-testid="trg-hist-older"
                disabled={rows.length < 10}
                onClick={() =>
                  setOlder((seen) => {
                    const last = rows[rows.length - 1];
                    return last ? [...seen, { before: last.receivedAt, beforeId: last.id }] : seen;
                  })
                }
              >
                {COPY.OLDER}
              </button>
            </div>
          )}
          <p className="s-foot-note" data-testid="trg-hist-count">
            {COPY.countOf(rows.length, total)}
          </p>
        </>
      )}
      {/* The schedule's own version of this says the next run will be
          attempted at its usual time, which is false for a trigger: each
          merge that was refused is gone. */}
      {rows.some((d) => d.run?.errorCode === "NoCapacity") && (
        <WhereTo className="mt-[22px]">
          <span data-testid="trg-nocapacity">{COPY.NO_CAPACITY}</span>
        </WhereTo>
      )}
    </div>
  );
}

/**
 * One delivery, as a row.
 *
 * **The lead column is a number and a link, and never a title.** See
 * [`WhatArrived`] for why. The number is drawn in mono: at this size five
 * characters in the slot that used to hold a name read as a name that failed
 * to load, where mono reads as a reference you can follow — which is what it
 * now is.
 *
 * **A declined row opens the request on GitHub**, because there is no run to
 * open. That completes the number's job rather than leaving it decorative.
 */
function Arrived({ delivery }: { delivery: TriggerDelivery }) {
  const run = delivery.run;
  const workspace = run?.workspaceKept && run.sessionId ? run.sessionId : null;
  /* The run's sentence where there is a run — a delivery that was admitted
     says `started` whatever became of it — and the delivery's own where
     nothing started. */
  const says = run ? runLine(run) : (delivery.detail ?? "");

  return (
    <button
      className="s-run"
      data-gone={!workspace && !delivery.url}
      title={says}
      onClick={() => {
        if (workspace) return navigate(`/sessions/${workspace}`);
        if (delivery.url) window.open(delivery.url, "_blank", "noopener,noreferrer");
      }}
    >
      <span className="g">
        {run ? (
          <RunMark run={run} />
        ) : (
          <Icon
            of={CircleSlash2}
            size={14}
            className="text-[var(--color-mute)]"
            aria-label="no agent started"
          />
        )}
      </span>
      {/* **Two lines, not an ellipsis.** Two of these sentences are kept
          deliberately long and the end of each is the clause that makes it
          true — `and this merge will not be picked up later`. Truncated, the
          row reads as a sentence about a cron occurrence, where missing one
          costs nothing because the next is coming; for a merge that is false,
          and false in the exact way the `skipped` vocabulary exists to make
          legible. A row that truncates it is worse than a row with no
          sentence at all, because it reads as fine. */}
      <span className="flex-1">
        {delivery.number ? <span className="mono">#{delivery.number}</span> : null}{" "}
        {says}
      </span>
      <span className="w-[132px] tabular-nums">{ran(delivery.receivedAt)}</span>
      <span className="w-[80px] tabular-nums">{run ? took(run) : "—"}</span>
      <span className="w-5">
        {workspace ? <Icon of={ArrowUpRight} size={14} /> : delivery.url ? <Icon of={ExternalLink} size={14} /> : null}
      </span>
    </button>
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
 */
function History({
  runs,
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
