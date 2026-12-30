/**
 * The Overview tab of the Inspector — a Manager's cockpit.
 *
 * Three live reads of the work, stacked: the **team** it spawned (children, by
 * status), the **artifacts and links** the work produced, and the **plan** it's
 * following. It is only drawn for a workspace that has something to show — a
 * team, artifacts, or a plan — so a solo agent never meets an empty panel. It
 * mostly reads what the app already holds: the sessions list, this
 * workspace's artifacts, the conversation's plan.
 *
 * **The one read of its own is the project's artifacts**, for the band under
 * them. It is `GET /projects/{id}/artifacts` and not a filter written here,
 * because an artifact is born at its owner's root and does not share the
 * project's audience — that endpoint is where the per-artifact check lives.
 *
 * Token-per-child spend is a deliberate follow-up: it is recorded server-side
 * (`consumption_events`) but not yet exposed per session, so it isn't drawn.
 */
import { useMemo } from "react";
import { Check, ExternalLink, FileText, Gauge, GitBranch, GitPullRequest, LayoutList, Link2, TriangleAlert } from "lucide-react";
import { navigate } from "~/shims/next-navigation";
import { AgentMark } from "~/components/AgentMark";
import { StatusMark } from "~/components/BeatMark";
import { BEAT_TONE, beatOf, elapsed, minutesSince } from "~/api/view";
import { useConversation } from "~/api/conversation";
import { useProjectArtifacts } from "~/api/generated/artifacts/artifacts";
import { COPY } from "~/ui/projects/copy";
import { COPY as PUBLISHING, type Trouble } from "~/ui/artifacts/publishing";
import { relays } from "~/api/relay";
import { useHosts } from "~/data";
import { whereItRuns } from "~/components/WhereItRuns";
import type { Agent, Artifact, PlanStep, Session, SessionStatus } from "~/api/generated/model";
import { CAP, working, type Member } from "~/ui/team-tree";
import { ownsItsWorkspace, useLimitPolicy, workspaceOf } from "~/api/limit-policy";
import { LimitSettingRow } from "~/ui/limits/SettingRow";

/**
 * There is no token bar here, and that is deliberate.
 *
 * This panel carried a four-colour stacked bar, `229.8M tokens total`, and a
 * percentage beside every agent. It is out: four hues in one panel is four
 * more than a screen is allowed, identity in this system is a *mark* and
 * never a hue, and the rail got measurably louder for a number nobody opened
 * the workspace to read.
 *
 * **The numbers were real.** `POST /api/v1/sessions/token-usage` answers a
 * per-session figure and is in the generated client — this was not dropped
 * because it could only have been invented. It is a feature that may come
 * back somewhere it belongs, which is not the team rail.
 */

/** A delegated child is named `"<lead> / <agent>"`; inside the lead's own rail
 *  the prefix is noise, so show just the agent part. */
function agentName(name: string | undefined): string {
  /* **Guarded, because an answer that is not this shape should not take the
     panel down.** `name` is required on the wire and a server that sends
     something else — one version out, a proxy, a mock's catch-all — made
     `lastIndexOf` throw and the whole Overview became the error boundary.
     That is the third crash from exactly this, after the skill review and
     the account sheet, so it is a habit rather than an incident.

     **The type, not the truthiness.** `!name` only catches `undefined`,
     `null` and `""` — a number walked straight through it into the very
     `lastIndexOf` call this exists to protect, which is the shape that
     actually arrived. Mobile's `agentName` guards it this way too. */
  if (typeof name !== "string" || !name) return "Untitled";
  const at = name.lastIndexOf(" / ");
  return at >= 0 ? name.slice(at + 3) : name;
}

function Panel({
  title,
  note,
  lit,
  children,
}: {
  title: string;
  note?: string;
  /** The live one. A faint wash from the top and a slate heading, so the eye
   *  lands on the thing that is still moving rather than on the record of
   *  what already happened. */
  lit?: boolean;
  children: React.ReactNode;
}) {
  return (
    <section
      className="px-3 py-3"
      style={lit ? { background: "linear-gradient(180deg, rgb(63 134 207 / 0.06), transparent 60%)" } : undefined}
    >
      {/* A section label is a sentence, not a map legend. Tracked-out capitals
          read as shouting and are harder to scan than the words they replaced;
          see `STYLE.md`. */}
      <div className="mb-2 flex items-center gap-2">
        <h4 className={`text-ui font-mid ${lit ? "text-slate" : "text-dim"}`}>{title}</h4>
        {note && <span className="ml-auto text-meta tabular-nums text-mute">{note}</span>}
      </div>
      {children}
    </section>
  );
}

/** How long since it last moved, in the rail's own shorthand. */
const age = (at: string) => elapsed(minutesSince(at));

/**
 * One artifact in the rail, under whichever sub-heading it belongs to.
 *
 * Defined once because the panel draws two lists of them — this workspace's
 * and the rest of the project's — and a row transcribed a second time is the
 * one that loses the truncation or the *open* the first one has.
 */
function ArtifactLine({ artifact, onOpen }: { artifact: Artifact; onOpen: () => void }) {
  return (
    <button
      onClick={onOpen}
      className="flex w-full items-center gap-2.5 rounded-md px-1.5 py-1.5 text-left hover:bg-raise"
    >
      <FileText className="h-3.5 w-3.5 shrink-0 text-dim" strokeWidth={1.75} />
      <span className="min-w-0 flex-1 truncate text-meta text-text">{artifact.title}</span>
      <span className="shrink-0 font-mono text-micro text-slate">open</span>
    </button>
  );
}

/* `TeamMark` was here. It is `StatusMark` in `~/components/BeatMark` now,
   because the home's chips were drawing the same alphabet a second way —
   a plain `.dot` for every beat, so a failed workspace was a brick circle
   there and a triangle here. */

/** The manager at the top of the Team panel — the level above. The active card
 *  when it is this workspace, a link up when it is the parent of a child.
 *
 *  Exported for `manager-row.test.tsx`, which pins the mark it draws: the row
 *  held a literal where the status goes, and the only instrument that notices
 *  a mark asserted rather than read is one that renders it. */
export function ManagerRow({ manager, active }: { manager: Session; active: boolean }) {
  const inner = (
    <>
      {/* **The status leads, and every row has one.** It used to be the last
          thing on the row, after the agent mark, the name and a second line
          that began with the status *word* — so the thing you scan for was
          the thing you reached last, and it was said twice.

          The active row carries a mark too. It was left bare on the argument
          that this is the workspace you are reading and its state is the
          title bar — but a row with no mark in a column of marks reads as
          missing, and the manager's state is a fact like any other.

          **And it is the manager's own status in both cases.** The row used
          to assert `"Working"` whenever it was not the workspace being read,
          on the assumption that a manager with a child open must be running.
          A manager hands back, comes to rest, asks you something or fails,
          and its children outlive none of that — so from inside a child the
          row animated forever, and a manager that had *failed* or was
          *waiting on an answer* read as healthy progress. `manager` is a
          live `Session` off the polled list; its status was there all
          along. */}
      <span className="lead">
        <StatusMark status={manager.status} />
      </span>
      <span className="tx one">
        <b>{agentName(manager.name)}</b>
        {/* **`here` says where you are, not how it is going.** Placement and
            status are two different facts and both belong. On the name line
            rather than the mark slot: at ~40px in a 16px slot it printed
            `hereAda`. */}
        {active && <span className="here-badge">here</span>}
      </span>
      <span className="rt">
        <span className="ag">
          <AgentMark agent={manager.agent as Agent} size={15} />
        </span>
        <span className="age">{age(manager.createdAt)}</span>
      </span>
    </>
  );
  return active ? (
    <div data-here="true" className="tm">
      {inner}
    </div>
  ) : (
    <button onClick={() => navigate(`/sessions/${manager.id}`)} className="tm">
      {inner}
    </button>
  );
}

/** One agent on the team. The active one — the session you're reading — is a
 *  plain highlighted row; the rest are links to open them.
 *
 *  Exported for `overview-names.test.tsx`, which pins the name it draws: the
 *  choice between `name` and `title` is only half made here, and the half
 *  that was wrong put one workspace's name on every agent in it. */
export function MemberRow({
  member,
  active,
  shared,
  under,
}: {
  member: Session;
  active: boolean;
  shared: boolean;
  /** What started it, where the rail has stopped saying so. See `CAP`. */
  under: string | null;
}) {
  /* **One line, and the second one is gone entirely.**
     It was the branch, then what the agent was doing, then the status word
     in front of that. The branch said nothing — every child of one workspace
     is on the same one. The status word was a fallback prefix, absent half
     the time and duplicating the glyph the other half. And the check-in,
     which was the last thing left, went too: asked for twice, after seeing
     it both ways.

     What a row is now: a status mark, a name, whose agent, and how long.
     Four facts, one line, and every row in the rail the same shape. */
  // A same-workspace child's `name` is the shared workspace's; its own name is
  // its `title`. Everyone else reads off the workspace name.
  const label = agentName(shared ? member.title : member.name);
  const inner = (
    <>
      <span className="lead">
        <StatusMark status={member.status} />
      </span>
      <span className="tx one">
        <b>{label}</b>
        {active && <span className="here-badge">here</span>}
        {/* Past the cap the rail stops moving right, so the row carries the
            one fact the indentation was carrying. */}
        {under && <span className="via">· under {agentName(under)}</span>}
      </span>
      <span className="rt">
        <span className="ag">
          <AgentMark agent={member.agent as Agent} size={15} />
        </span>
        <span className="age">{age(member.createdAt)}</span>
      </span>
    </>
  );
  return active ? (
    <div data-here="true" className="tm">
      {inner}
    </div>
  ) : (
    <button onClick={() => navigate(`/sessions/${member.id}`)} className="tm">
      {inner}
    </button>
  );
}

export function OverviewTab({
  session,
  lead,
  team,
  artifacts,
  publishing,
  onOpenArtifact,
}: {
  session: Session;
  /** The manager that started this one, when it is a child. */
  lead: Session | null;
  team: Member[];
  artifacts: Artifact[];
  /**
   * Pages the agent wrote that did not become artifacts, and why.
   *
   * `undefined` is the ordinary case. It is drawn in this panel rather than
   * anywhere louder because this is where the artifact would have been, and
   * the question somebody has is "where is the thing it said it made".
   */
  publishing?: Trouble;
  onOpenArtifact: (id: string, title: string) => void;
}) {
  const conversation = useConversation(session.id).conversation;
  // The live one first: Claude Code's todo list and Codex's own plan arrive on
  // the turn stream and update as the agent works. Only when there is none do
  // we fall back to what an agent set through `firetower:plan` — the
  // cross-engine path, which rides on the session and so lands a poll later.
  const live: PlanStep[] = conversation.plan;
  const plan: PlanStep[] = live.length > 0 ? live : (session.plan ?? []);
  // The top of this local view: the workspace itself when it leads a team, or
  // the manager that started it when this is a child — one level up.
  const manager = lead ?? session;
  /* Everyone under the manager, every generation of them, already in tree
     order and sorted within each sibling group — see `team-tree.ts`. The one
     that is this session is just drawn as the active card. */
  const roster = team;
  const busy = working(team);
  const done = plan.filter((s) => String(s.status) === "Completed").length;

  /**
   * The rest of the project's artifacts: what the other workspaces in it
   * published.
   *
   * **The endpoint, and never a second read written here.** `artifacts` is
   * born at its owner's root rather than in the project's, so being let into
   * a project grants nothing over the pages made in it — the server checks
   * each one on its own path and hands back only what this person could open.
   * A list filtered client-side would be that disclosure put back.
   *
   * **`projectId` absent is the whole of the no-project case**, including the
   * case where the project exists and this person may not see it: the read
   * that answers a session leaves the field out rather than refusing, so such
   * a workspace has no band here and nothing tries to recover one.
   */
  const inProject = session.projectId ?? null;
  const theProject =
    useProjectArtifacts(inProject ?? "", { query: { enabled: !!inProject } }).data ?? [];
  /* **Only the others.** The band above already lists this workspace's own,
     and the same tile under two headings is the panel saying one thing twice.
     By id and not by session, because `artifacts` is the whole family's —
     whatever is drawn above is what is taken out below. */
  const mine = new Set(artifacts.map((a) => a.id));
  const alsoInProject = theProject.filter((a) => !mine.has(a.id));

  const links: { icon: typeof GitBranch; label: string; href?: string }[] = [];
  if (session.branch) links.push({ icon: GitBranch, label: session.branch });
  if (session.pullRequest) links.push({ icon: GitPullRequest, label: session.pullRequest, href: session.pullRequest });
  if (session.repo) links.push({ icon: Link2, label: session.repo });

  // There is a tree to show whenever this workspace leads a team or hangs off
  // a manager; otherwise it is solo and the panel is skipped.
  const hasTeam = !!lead || roster.length > 0;
  const hosts = useHosts();
  const where = whereItRuns(hosts.data.find((h) => h.id === session.hostId), hosts.data);

  return (
    <div className="divide-y divide-line-soft">
      {/* ── Where this is ──
          The facts that used to run along the bottom edge in one line of mono.
          A strip of chrome that is always there is a strip nobody reads, and
          these are not chrome — they are what the workspace *is*. As
          sentences, at the top of the thing that describes it. */}
      <section className="px-3 py-3">
        <p className="text-ui text-text">
          {session.repo ? (
            <>
              In <span className="text-bone">{session.repo}</span>
              {session.branch && (
                <>
                  , on <span className="font-mono text-meta text-slate">{session.branch}</span>
                </>
              )}
            </>
          ) : (
            "No repository — a bare agent."
          )}
        </p>
        <p className="mt-1 text-ui text-dim">
          {where ? where.name : "Waiting for a machine"}
          {", "}
          {elapsed(minutesSince(session.createdAt))} in
          {where?.quiet && <span className="text-mute"> · not answering</span>}
          {where?.draining && <span className="text-mute"> · draining</span>}
        </p>

        {/* ── On limit ──
            Which plans this may run on, and who orders them. A fact about
            the workspace, beside the other two.

            **The workspace is the only level that can change it.** A child
            shows its lead's and says where that is: `docs/delegation.md`
            rules out an inherited-and-overridable value, so there is nothing
            here to diverge and nothing to reconcile — which is also why
            there is no tree view of this. A tree would draw the same answer
            at every node. */}
        <div className="lrows">
          <LimitRow session={session} lead={lead} />
        </div>
      </section>

      {/* ── Team ── The local tree around this workspace: the manager at the
          top — this workspace when it leads, or the one that started it when
          this is a child — and the agents under it below. A solo workspace has
          neither, so it gets nothing. */}
      {hasTeam && (
        <Panel
          title="Team"
          note={roster.length ? `${roster.length} agent${roster.length > 1 ? "s" : ""}${busy ? ` · ${busy} working` : ""}` : undefined}
        >
          <div>
            <ManagerRow manager={manager} active={manager.id === session.id} />
            {/* Under the manager — the whole team, indented under a hairline.
                The one you are reading is the active card; the rest are links
                to open them. */}
            {/* **One rail per level, up to `CAP`.** A team is a tree and the
                panel draws it as one; past three levels the rail stops moving
                right, because six of them is 78px of a 300px panel and every
                name after that is an ellipsis. `data-depth` is what the
                stylesheet reads to stop. */}
            <div className="kids">
              {roster.map((r) => (
                <div key={r.session.id} data-depth={Math.min(r.depth, CAP)} className="tier">
                  <MemberRow
                    member={r.session}
                    active={r.session.id === session.id}
                    under={r.under}
                    // An agent in the workspace of the one that started it
                    // shares that workspace's name, so the name says nothing —
                    // its own is the session title. Resolved by the walk, per
                    // member: this was a comparison written here against the
                    // top manager's workspace, which is right for the
                    // manager's own children and wrong for every agent under a
                    // child that cut a workspace of its own. See `Member`.
                    shared={r.shared}
                  />
                </div>
              ))}
            </div>
          </div>
        </Panel>
      )}

      {/* ── Plan ── Between the team and what they produced: the live thing,
          above the record of what already came out. Only when there is one —
          an agent that keeps no plan is not nagged with an empty panel. */}
      {plan.length > 0 && (
        <Panel title="Plan" lit note={`${done} / ${plan.length} · live`}>
          <div className="mb-2.5 h-1 overflow-hidden rounded-full bg-ground">
            <div
              className="h-full rounded-full bg-sage transition-[width] duration-500"
              style={{ width: `${Math.round((done / plan.length) * 100)}%` }}
            />
          </div>
          <ol className="space-y-1.5">
            {plan.map((s, i) => {
              const state = String(s.status);
              const finished = state === "Completed";
              const doing = state === "InProgress";
              return (
                <li key={i} className="flex items-start gap-2.5 text-meta">
                  <span
                    className={`mt-[3px] grid h-3 w-3 shrink-0 place-items-center rounded-full ${
                      finished ? "bg-sage" : doing ? "animate-pulse border-2 border-slate" : "border border-line"
                    }`}
                  >
                    {finished && <Check className="h-2 w-2 text-ground" strokeWidth={4} />}
                  </span>
                  <span className={finished ? "text-mute line-through" : doing ? "text-bone" : "text-text"}>
                    {s.step}
                  </span>
                </li>
              );
            })}
          </ol>
        </Panel>
      )}

      {/* ── Artifacts & links ── */}
      {(artifacts.length > 0 || alsoInProject.length > 0 || links.length > 0 || !!publishing) && (
        <Panel title="Artifacts & links">
          {artifacts.length > 0 && (
            <>
              <p className="mb-1 px-1 text-micro text-mute">Artifacts</p>
              {artifacts.map((a) => (
                <ArtifactLine key={a.id} artifact={a} onOpen={() => onOpenArtifact(a.id, a.title)} />
              ))}
            </>
          )}
          {/* **The rest of what the project published**, between this
              workspace's own and the links — a third sub-heading in this
              panel rather than a panel of its own, because it is the same
              kind of thing one step out.

              Absent when there is nothing: a workspace in no project, and a
              project whose only artifacts are the ones already listed above,
              both draw no heading at all. */}
          {alsoInProject.length > 0 && (
            <>
              <p className="mb-1 mt-2 px-1 text-micro text-mute">{COPY.overview.artifacts}</p>
              {alsoInProject.map((a) => (
                <ArtifactLine key={a.id} artifact={a} onOpen={() => onOpenArtifact(a.id, a.title)} />
              ))}
            </>
          )}
          {/* **What did not publish**, under this workspace's own artifacts
              and above the links, because it is the same question one step
              short of an answer: the agent wrote a page and there is no
              card for it.

              Drawn at all only because both layers under this used to say
              nothing. The control plane answered a failed listing with an
              empty list and the watcher caught a failed publish and
              discarded it, so an agent that could not publish produced
              exactly the screen of an agent that published nothing. */}
          {publishing && (
            <div data-testid="publishing-trouble">
              <p className="mb-1 mt-2 px-1 text-micro text-mute">{PUBLISHING.heading}</p>
              {publishing.workspace !== undefined ? (
                <p className="px-1.5 py-1 text-meta text-brick">
                  {PUBLISHING.workspace(publishing.workspace)}
                </p>
              ) : (
                <>
                  {publishing.folders.map((f) => (
                    <div key={f.folder} className="flex items-start gap-2.5 px-1.5 py-1.5">
                      <TriangleAlert className="mt-0.5 h-3.5 w-3.5 shrink-0 text-brick" strokeWidth={1.75} />
                      <div className="min-w-0 flex-1">
                        <p className="truncate text-meta text-text">{f.folder}</p>
                        <p className="text-micro text-mute">{f.why ?? PUBLISHING.noReason}</p>
                      </div>
                    </div>
                  ))}
                  {publishing.folders.length > 0 && (
                    <p className="mt-0.5 px-1.5 text-micro text-mute">{PUBLISHING.retrying}</p>
                  )}
                </>
              )}
            </div>
          )}
          {links.length > 0 && (
            <>
              <p className="mb-1 mt-2 px-1 text-micro text-mute">Changes & links</p>
              {links.map((l, i) =>
                l.href ? (
                  <a
                    key={i}
                    href={l.href}
                    target="_blank"
                    rel="noreferrer"
                    className="flex w-full items-center gap-2.5 rounded-md px-1.5 py-1.5 text-left hover:bg-raise"
                  >
                    <l.icon className="h-3.5 w-3.5 shrink-0 text-dim" strokeWidth={1.75} />
                    <span className="min-w-0 flex-1 truncate text-meta text-text">{l.label}</span>
                    <ExternalLink className="h-3 w-3 shrink-0 text-mute" strokeWidth={1.75} />
                  </a>
                ) : (
                  <div key={i} className="flex items-center gap-2.5 px-1.5 py-1.5">
                    <l.icon className="h-3.5 w-3.5 shrink-0 text-dim" strokeWidth={1.75} />
                    <span className="min-w-0 flex-1 truncate font-mono text-meta text-text">{l.label}</span>
                  </div>
                ),
              )}
            </>
          )}
        </Panel>
      )}

      {/* Before the agent has made a plan or delegated anything there is
          nothing *more* to show — say so rather than draw empty panels. The
          two sentences at the top are always there, which is why this no
          longer has to carry the branch. */}
      {!hasTeam &&
        artifacts.length === 0 &&
        alsoInProject.length === 0 &&
        links.length === 0 &&
        !publishing &&
        plan.length === 0 && (
          <p className="px-3 py-6 text-meta text-mute">
            Nothing else yet. The plan it&rsquo;s following, any agents it delegates to and the artifacts it
            produces all appear here.
          </p>
        )}
    </div>
  );
}

/** The tab's icon, exported so the Inspector's TABS can name it. */
export const OverviewIcon = LayoutList;

/**
 * What happens to this workspace when a plan runs out, and where that is set.
 *
 * One row, two readings, and **which one is not decided by having a lead.**
 * It is decided by whether this session *is* a workspace. A child started
 * into its own workspace owns that workspace's policy and may set it; a child
 * started into its lead's shares that one and may not. Both have a lead, and
 * only the second is a row with no control on it — so `lead` picks the name
 * to show and `ownsItsWorkspace` picks the row.
 *
 * The policy itself always comes from **this session**, never from the lead:
 * `workspaceOf` resolves what the server resolves (`Limits::of_session` —
 * *its workspace's, never its own*), so a child with its own workspace reads
 * its own and a child sharing its lead's reads the shared one, with no
 * special case here for either.
 */
function LimitRow({ session, lead }: { session: Session; lead?: Session | null }) {
  const policy = useLimitPolicy(session).data;
  /* A row is a statement of fact about this workspace. An empty fallback
     made it state `Smart, across 0 plans` — that work cannot start here —
     for as long as the read was out. */
  if (!policy) return null;
  const named = policy.selections.find(
    (s) =>
      s.accountIds.length === policy.selection.length &&
      s.accountIds.every((id) => policy.selection.includes(id)),
  );
  const common = {
    mode: policy.mode,
    selectionName: named?.name ?? null,
    plans: policy.selection.length,
  };

  if (ownsItsWorkspace(session)) {
    return (
      <LimitSettingRow
        level="workspace"
        {...common}
        glyph={<Gauge className="h-4 w-4" strokeWidth={1.5} />}
        /* The control is the plan menu in the composer, which is where the
           headroom it governs is already being read. A second editor over
           one value is two designs that agree until one of them changes. */
        onChange={() => document.querySelector<HTMLButtonElement>('[data-testid="composer-plan"]')?.click()}
      />
    );
  }
  /* Named by the lead only when the lead is actually in this workspace. A
     lead in a different one would be a name for somewhere the value does not
     come from, which is the whole thing this row exists to get right. */
  const sharing = lead && workspaceOf(lead) === workspaceOf(session) ? lead : null;
  return (
    <LimitSettingRow
      level="child"
      {...common}
      workspace={sharing?.title || workspaceOf(session)}
    />
  );
}
