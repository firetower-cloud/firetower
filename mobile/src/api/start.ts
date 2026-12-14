/**
 * What the home composer is about to start, worked out from what it has.
 *
 * The form at `/new` asked six questions — a name, a branch, which
 * repositories, which machine, which agent, whose account — and five of them
 * have an obvious answer. **Asking for an answer you already have is most of
 * why a form was the wrong shape for a phone**, so this is where the answers
 * live: the machine is the first one online, the agent is whatever the profile
 * pins or else one the machine can actually run, the account is that agent's
 * default, and the name and the branch come off the first line you typed.
 *
 * Everything stays changeable. A resolved default is drawn as a *value*, not
 * as a decision somebody made for you — `StartBox`'s picks open over it.
 *
 * ## One of those answers is not ours to give
 *
 * **The account is resolved inside the workspace's limit policy.** `POST
 * /sessions` holds a named `accountId` to the boundary somebody ticked and
 * refuses anything outside it, so an answer given here without asking the
 * policy is an answer the server will throw back — which is exactly what it
 * did: *this workspace is not set up to use that plan*, on a phone, for a
 * plan the phone had chosen. See `authorised` below.
 *
 * ## Why it is here and not in the screen
 *
 * `react-native` is stubbed under the test runner and there is no renderer, so
 * a component's behaviour cannot be asserted at all. The same reason `opens`
 * and `agentName` live in `workspaces.ts`: the interesting questions are a
 * fold over the contract, and a fold can be checked.
 *
 * ## The branch rule is the desk's, retyped rather than imported
 *
 * `slug`, `fewWords` and `branchFor` are `desktop/src/ui/StartComposer.tsx`'s,
 * to the character, because a branch named two ways is two branches within a
 * release. There is no module the two clients share — `workspaces.ts` and
 * `ship.ts` came over the same way — so the rule is stated twice and tested
 * twice, and the test is what keeps the two readings honest.
 */
import { usable } from "~/api/accounts";
import type { Account, Agent, AgentTeam, AgentView, ControlKind, Host, Preferred, Project, Repo, Role } from "~/api/generated/model";

/* The whole of it, uncapped: the length cap belongs to `fewWords`, which is
   the only thing that knows where a word ends. */
const slug = (s: string) => s.trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");

/**
 * A few words of a title, cut on a word boundary.
 *
 * *Quota meter goes amber too early on the free plan* becomes
 * `quota-meter-goes-amber` — enough to recognise in `git branch` and not a
 * sentence. Cut between words, never mid-word, because a branch ending in
 * `…-ea` reads as a typo.
 *
 * And never left ending on an article or a preposition. *Quota meter rounds
 * the wrong way* cut at twenty-four is `quota-meter-rounds-the`, which reads
 * as a sentence that was interrupted; dropping a trailing word of three
 * letters or fewer gives `quota-meter-rounds`, which reads as a name.
 */
export function fewWords(s: string, within = 24): string {
  const full = slug(s);
  if (full.length <= within) return full;
  const cut = full.slice(0, within + 1);
  const at = cut.lastIndexOf("-");
  const kept = at > 0 ? cut.slice(0, at) : full.slice(0, within);
  const parts = kept.split("-");
  return parts.length > 1 && parts[parts.length - 1].length <= 3
    ? parts.slice(0, -1).join("-")
    : kept;
}

/**
 * The branch a workspace will be cut on.
 *
 * **With a task key, the key leads**: `agent/nw-4120-quota-meter-goes-amber`.
 * It is stable, short, greppable and survives the title being edited; a few
 * words of the title follow because a branch list of bare keys tells you
 * nothing about what any of them was.
 *
 * Without one, this is the first line, slugged. A task with a URL and no key
 * falls back to exactly that.
 *
 * **The home never passes a key.** A task goes to `/new`, which is the one
 * arrival that carries one — and it is also the only arrival where the desk
 * draws the branch on screen, because that is where what is about to happen
 * is not otherwise visible. So nothing on the home draws a branch; it is
 * computed here and sent.
 */
export function branchFor(first: string, taskKey?: string | null): string {
  const key = taskKey ? slug(taskKey) : "";
  const stem = key ? [key, fewWords(first)].filter(Boolean).join("-") : fewWords(first, 48);
  return `agent/${stem || "work"}`;
}

/**
 * What the workspace is listed under: the first line of what you typed.
 *
 * Capped at 80 because it is a name a person reads in a list and not a
 * sentence, and `NewSession.name` says as much. The repository's slug is the
 * fallback — a bare workspace with nothing typed is *Workspace*, which is at
 * least true.
 */
export function nameFor(first: string, repoSlug?: string): string {
  return (first || repoSlug || "Workspace").slice(0, 80);
}

/** The first line of a draft, trimmed — the one both derivations read. */
export function firstLine(draft: string): string {
  return draft.split("\n")[0].trim();
}

/**
 * Alphabetical, and **no longer delegating-first**.
 *
 * This used to float the `canDelegate` profiles to the top, on the desk's own
 * argument that the lead you would start a board as is the one you reach for
 * most. The desk has since dropped that sort — see the head of its
 * `ProfileMenu`: *that column is gone and a team is what delegation now is, so
 * teams inherit the position rather than the sort*. Teams are a group above
 * these rows now, so a delegating profile sorted up here claimed a precedence
 * the group above it already has.
 *
 * `localeCompare` rather than `<`, so an accented name files where a person
 * would look for it.
 */
export function orderProfiles(profiles: Role[]): Role[] {
  return [...profiles].sort((a, b) => a.name.localeCompare(b.name));
}

/**
 * Whether a query leaves a profile.
 *
 * On the name **or** on what it does, which is how somebody looks for one
 * they set up months ago. `looselyMatches`' rule, which folds case and reads
 * an underscore as a space — a profile called `security_advisor` has to be
 * findable by typing *security advisor*.
 */
export function profileMatches(p: Pick<Role, "name" | "does">, query: string): boolean {
  const q = query.trim().toLowerCase().replace(/_/g, " ");
  if (!q) return true;
  return `${p.name} ${p.does ?? ""}`.toLowerCase().replace(/_/g, " ").includes(q);
}

/**
 * Above how many profiles the sheet offers a search field.
 *
 * The desk's `when={profiles.length > 3}`, kept: a box over three rows you can
 * read at a glance is furniture pretending to be a control. And on a phone it
 * costs more than on a desk — see `ProfileSheet`, which must not focus it.
 */
export const SEARCH_ABOVE = 3;

/** Whether this many profiles earn a search field. */
export function searchable(count: number): boolean {
  return count > SEARCH_ABOVE;
}

/* ── What a send can start ────────────────────────────────────────────────

   The desk's `ProfileMenu`, as a fold. Everything below is its reasoning and
   its words; the sheet that draws them is `ProfileSheet`. */

/**
 * One thing the profile sheet can start.
 *
 * **You never talk to a team. You talk to its lead, with the team behind it.**
 * So a team entry is a way of starting its lead, and it names that lead and
 * says how many agents the pick can run — because picking something that
 * quietly starts eight is the misleading case this list is shaped around.
 *
 * A profile that leads a team therefore appears **twice** — once bare, once as
 * the team. They start different things and the rows say which, so that is the
 * clearest statement available rather than a collision.
 *
 * A position is never here. A position only means something inside its tree.
 */
export type Startable =
  | { kind: "team"; id: string; name: string; lead: string; agent: Agent | null; size: number }
  | { kind: "profile"; id: string; name: string; does: string; agent: Agent | null };

/**
 * Everything startable, **teams first and each group alphabetical**.
 *
 * The desk's order, and the grouping is the whole of what the phone was
 * missing: it drew `orderProfiles` flat and offered no way to start a team at
 * all, so every profile a team is built out of was on screen with nothing
 * saying which team it belonged to or how to start one.
 *
 * The lead is the position with no `parent`. `AgentTeam.positions` says it is
 * always first and this does not rely on that — a team whose tree arrives in
 * another order should name its lead, not the wrong agent.
 */
export function startables(profiles: Role[], teams: AgentTeam[]): Startable[] {
  const asTeams: Startable[] = [...teams]
    .sort((a, b) => a.name.localeCompare(b.name))
    .map((t) => {
      const lead = t.positions.find((p) => !p.parent);
      return {
        kind: "team" as const,
        id: t.id,
        name: t.name,
        /* **A team entry that does not name its lead is a defect**, so the
           absence is said rather than left blank. The desk's own word. */
        lead: lead?.name ?? "nobody",
        agent: (lead?.agent ?? null) as Agent | null,
        size: t.positions.length,
      };
    });
  const asProfiles: Startable[] = orderProfiles(profiles).map((p) => ({
    kind: "profile" as const,
    id: p.id,
    name: p.name,
    does: p.does,
    agent: (p.agent ?? null) as Agent | null,
  }));
  return [...asTeams, ...asProfiles];
}

/**
 * Whether a query leaves a startable.
 *
 * A team matches on its name or its lead's, a profile on its name or what it
 * does — which is how somebody looks for one they set up months ago. It
 * matches both groups, which is why typing `product` returns the Product team
 * and the Product Designer profile, each under its own heading.
 */
export function startableMatches(x: Startable, query: string): boolean {
  const against = x.kind === "team" ? `${x.name} ${x.lead}` : `${x.name} ${x.does ?? ""}`;
  return profileMatches({ name: against, does: "" }, query);
}

/**
 * What the pick commits to, said rather than implied.
 *
 * One agent or eight is the whole of what this choice decides, and it is not
 * visible anywhere else on the screen — the chip shows a name, and a name says
 * nothing about how many agents a send will start. The desk's `consequence`,
 * word for word.
 *
 * Empty when nothing is chosen: the other branches are all about a *choice*,
 * and before one is made there is none to state.
 */
export function consequence(
  profiles: Role[],
  teams: AgentTeam[],
  profileId: string | null,
  teamId: string | null,
): string {
  const team = teams.find((t) => t.id === teamId);
  if (team) {
    const lead = team.positions.find((p) => !p.parent);
    const others = Math.max(0, team.positions.length - 1);
    return others === 0
      ? `Starts ${lead?.name ?? "its lead"}, ${team.name}'s lead. Nothing is under it yet, so it cannot hand work to anybody.`
      : `Starts ${lead?.name ?? "its lead"}, ${team.name}'s lead. It can hand work to ${others} other agent${others === 1 ? "" : "s"} in the team.`;
  }
  const profile = profiles.find((p) => p.id === profileId);
  if (profile) {
    return `Starts ${profile.name} on its own. It cannot hand work to anybody — a team is what gives a profile somebody to hand to.`;
  }
  return "";
}

/**
 * What the profile pick reads on the composer.
 *
 * A team wins, because a team is what will be started — the profile under it
 * is the lead and the chip would be naming the wrong thing. The desk's
 * `team ? team.name : profile ? profile.name : "Just an agent"`.
 */
export function startLabel(profile: Role | null, team: AgentTeam | null): string {
  if (team) return team.name;
  return profile?.name ?? "Just an agent";
}

/**
 * The two fields a launch carries for who it starts, from the one pick.
 *
 * **`profile` goes out undefined when a team is named**, which is not tidiness:
 * `NewSession.team` says *naming a team and a profile that is not its lead is
 * refused*, so sending the profile that happened to be picked before a team was
 * would be refused by the server for a choice nobody made. The desk sends
 * `profile: team ? undefined : profileId` for this reason. The pick keeps both
 * halves of state so that going back to a profile does not lose which one.
 */
export function startedAs(
  profileId: string | null,
  teamId: string | null,
): { profile: string | undefined; team: string | undefined } {
  return {
    profile: teamId ? undefined : (profileId ?? undefined),
    team: teamId ?? undefined,
  };
}

/**
 * What the project chip reads.
 *
 * **Never a bare value**, which is the desk's `COPY.chip` and its argument:
 * set, it says a relation — `In Acme` cannot be read as a location chip, which
 * says a bare value and never carries a preposition. Unset, it says the
 * control's own name, because a control reading `Project` is legible and one
 * reading nothing is furniture.
 */
export function projectLabel(project: Project | null): string {
  return project ? `In ${project.name}` : "Project";
}

/** Which engine a profile pins, if it pins one. Absent means the lead chooses. */
export function pinnedAgent(profile: Role | null | undefined): Agent | null {
  return (profile?.agent as Agent | undefined) ?? null;
}

/**
 * What the settings picker opens on, when a profile has an opinion.
 *
 * Only while the profile's own engine is the one that will run: a model is one
 * agent's, so carrying `claude-opus-4` into a Codex session would seed a
 * picker with a value it cannot offer. The desk's rule, from the effect above
 * `valueOf`.
 */
export function seededSettings(
  profile: Role | null | undefined,
  kind: Agent | null,
): Partial<Record<ControlKind, string>> {
  if (!profile || !kind || profile.agent !== kind) return {};
  const pins: Preferred = profile.settings ?? {};
  const seed: Partial<Record<ControlKind, string>> = {};
  (["model", "effort", "mode", "sandbox"] as ControlKind[]).forEach((k) => {
    const value = pins[k];
    if (value) seed[k] = value;
  });
  return seed;
}

/**
 * Why the composer cannot send, said once, above the card.
 *
 * `brick` is a failure and `dim` is an absence, and `STYLE.md` makes that
 * distinction load-bearing: a machine that is not there has not failed. Ember
 * is neither — it answers *is an agent waiting on you*, and this is a thing
 * **you** have not done yet.
 */
export type Refusal = { tone: "brick" | "dim"; say: string };

/** What the composer would send, and what is stopping it. */
export type Start = {
  /**
   * The profile whose engine and settings are in force.
   *
   * **With a team picked this is the team's lead's profile**, not whatever was
   * picked before it: a team is started as its lead, so everything downstream
   * — the engine it pins, the settings it carries — reads the lead's. The
   * desk's `profiles.find((p) => p.id === (lead?.profile ?? profileId))`.
   */
  profile: Role | null;
  /** The team that will be started, when a team is what was picked. */
  team: AgentTeam | null;
  /** The project the workspace is filed into. `null` is *not in a project*. */
  project: Project | null;
  /** The engine the profile pins. Non-null means the agent is shown, not chosen. */
  pinned: Agent | null;
  /** True when the agent pick is a statement rather than a control. */
  locked: boolean;
  host: Host | null;
  agent: AgentView | null;
  account: Account | null;
  /** Only this agent's accounts, and only the ones that can actually spend. */
  mine: Account[];
  /**
   * Of those, the ones the limit policy actually authorises.
   *
   * **The boundary, and the whole of the refusal this exists to stop.**
   * `POST /sessions` resolves a governing policy and refuses any `accountId`
   * outside its selection — so a composer that offers one is a composer
   * offering an action it already knows cannot succeed. `accounts::
   * authorised_by` is the gate; `Limits::seed_for` is the policy it reads,
   * and `useNewWorkspaceLimitPolicy` is that same call on this side.
   *
   * The rest of `mine` is still drawn, blocked and with the reason on it:
   * a plan that is quietly absent is a plan somebody goes looking for.
   */
  spendable: Account[];
  /** The repositories that will be checked out, in the order they were picked. */
  repos: Repo[];
  name: string;
  /** Absent with nothing checked out: there is nothing to cut a branch from. */
  branch: string | undefined;
  ready: boolean;
  why: Refusal | null;
};

/** What has been chosen by hand, each empty until somebody chooses. */
export type Chose = {
  profileId: string | null;
  /**
   * The team to start, when a team is what was picked.
   *
   * Beside `profileId` and not instead of it — see `startedAs`, which is what
   * decides which of the two a launch actually carries.
   */
  teamId: string | null;
  /** Which project the workspace is filed into. `null` is *not in a project*. */
  projectId: string | null;
  repoIds: string[];
  hostId: string;
  agentKind: string;
  accountId: string;
};

/**
 * Resolve the whole start from the lists this server answered with.
 *
 * Order matters in two places and both are deliberate:
 *
 * - **A pin is a pin.** When the profile names an engine, that engine is what
 *   is shown even if the machine cannot run it — the notice says so. Quietly
 *   substituting another would start a persona as something it is not.
 * - **One notice at a time, and the machine comes first.** An agent cannot be
 *   checked without a machine to check it on, so drawing both would report a
 *   fact nobody can yet know above the one thing actually stopping you. The
 *   desk's reasoning, from the block above its own notices.
 */
export function resolveStart(input: {
  draft: string;
  chose: Chose;
  profiles: Role[];
  teams: AgentTeam[];
  projects: Project[];
  repos: Repo[];
  hosts: Host[];
  agents: AgentView[];
  accounts: Account[];
  /**
   * Which plans a workspace started right now would be allowed to spend.
   *
   * `useNewWorkspaceLimitPolicy().data?.selection` — what the *server* will
   * hold the launch to, read from the same call workspace creation makes, so
   * what this offers and what the control plane accepts cannot drift.
   *
   * **`null` is *not read yet* and is not an empty selection.** The two are
   * different sentences and a surface cannot tell them apart once a fallback
   * has happened: an empty default would blank the account on every cold open
   * and say the workspace has no plan, for the moment before it knew. Until
   * the answer arrives nothing is filtered, which is the desk's rule for the
   * same read.
   */
  authorised?: string[] | null;
  /** What the server said when a create was refused, already read for words. */
  refused?: string | null;
}): Start {
  const { draft, chose, profiles, teams, projects, repos, hosts, agents, accounts, authorised, refused } =
    input;

  /* **A team is started as its lead**, so the engine pin, the settings and the
     account all read the lead's profile rather than whatever profile was
     picked before the team was. The desk resolves it in exactly this order. */
  const team = teams.find((t) => t.id === chose.teamId) ?? null;
  const lead = team?.positions.find((p) => !p.parent) ?? null;
  const profile = profiles.find((p) => p.id === (lead?.profile ?? chose.profileId)) ?? null;
  /* Not defaulted to anything. A workspace in no project is the ordinary case
     and `NewSession.projectId` omitted is how it is said. */
  const project = projects.find((p) => p.id === chose.projectId) ?? null;
  const pinned = pinnedAgent(profile);
  const wanted = pinned ?? chose.agentKind;

  /**
   * Online only, and **the first one that can actually run something**.
   *
   * A machine the scheduler cannot reach has not failed; it is not there, and
   * `new.tsx`'s picker has never offered one — so a held id that has since
   * gone unreachable falls back rather than sticking.
   *
   * The second half is the one that bites. `listHosts` returns the control
   * plane's own container first — `accounts.rs` calls `ensure_host("localhost")`
   * — and nothing is installed on it. "The first online machine" therefore
   * defaults every workspace onto a machine that can run no agent at all, and
   * the composer's only remaining job is to explain why it will not start. So
   * the default prefers a machine the wanted engine is installed on, then one
   * that can run *any* supported engine, and only then the first that
   * answers. A machine chosen by hand wins outright, because it was chosen.
   */
  const online = hosts.filter((h) => h.state === "Online");
  const carries = (h: Host, kind?: string) =>
    agents.some(
      (a) =>
        a.supported &&
        (!kind || a.kind === kind) &&
        a.hosts.some((x) => x.hostId === h.id && x.installed),
    );
  const host =
    online.find((h) => h.id === chose.hostId) ??
    (wanted ? online.find((h) => carries(h, wanted)) : undefined) ??
    online.find((h) => carries(h)) ??
    online[0] ??
    null;

  const runsHere = (a: AgentView) =>
    !!host && a.hosts.some((h) => h.hostId === host.id && h.installed);
  let agent = agents.find((a) => a.kind === wanted && a.supported) ?? null;
  if (!pinned && (!agent || !runsHere(agent))) {
    agent =
      agents.find((a) => a.supported && runsHere(a)) ??
      agent ??
      agents.find((a) => a.supported) ??
      null;
  }

  /* Only accounts for the agent that will run, and only ones that can spend.
     Offering a Codex login to a Claude Code session is a choice that cannot
     work, which is what `new.tsx`'s own filter says. */
  const mine = accounts.filter((a) => !!agent && a.kind === agent.kind && usable(a));
  /* And then the boundary. Nothing outside the selection is offered or
     resolved to, which is the desk's `pool` and the reason that client never
     produces the refusal this one did. */
  const spendable = authorised ? mine.filter((a) => authorised.includes(a.id)) : mine;
  /* **Resolved inside the boundary, never outside it.** The default is
     whichever plan this person usually uses and knows nothing about any
     policy, so a selection holding only one client's plan would still have
     started on the other — named explicitly in the request, and refused. */
  const account =
    spendable.find((a) => a.id === chose.accountId) ??
    spendable.find((a) => a.isDefault) ??
    spendable[0] ??
    null;

  const chosenRepos = chose.repoIds
    .map((id) => repos.find((r) => r.id === id))
    .filter((r): r is Repo => !!r);

  const first = firstLine(draft);
  const name = nameFor(first, chosenRepos[0]?.slug);
  const branch = chosenRepos.length ? branchFor(first || name) : undefined;

  const installed = !!agent && runsHere(agent);
  const needsAccount = !!agent?.needsCredential;

  let why: Refusal | null = null;
  if (!host) {
    why = {
      tone: "dim",
      say: "No machine is online. Agents run on a machine added from the desktop app or the web console.",
    };
  } else if (!agent) {
    why = { tone: "dim", say: "No agent this server supports is installed." };
  } else if (!installed) {
    why = { tone: "brick", say: `${agent.label} is not installed on ${host.name}.` };
  } else if (needsAccount && !account && mine.length > 0) {
    /* A plan exists and none of it is ticked, as against holding none at all.
       The server draws the same distinction one line apart and refuses this
       case rather than falling back to whatever credential is on the machine
       — so it is said here, before the press, and it says the one thing a
       phone can do about it as well as the one it cannot. */
    why = {
      tone: "dim",
      say: `None of this workspace's plans can run ${agent.label}. Choose another agent, or tick a plan for it from the desktop or the web console.`,
    };
  } else if (needsAccount && !account) {
    why = {
      tone: "dim",
      say: `No account for ${agent.label}. One is added from the desktop or the web console.`,
    };
  }
  /* A refusal that came back from the server wins: it is the newest fact on
     the screen and it is the answer to the press that just failed.

     **It does not make the composer unready.** A refusal is about the attempt
     that failed, not about the launch — `NoCapacity` clears when a machine
     frees up and nothing on this screen changes when it does. Letting it put
     the ↑ out would leave the only control that could clear it disabled by
     the thing it would clear: you would have to retype the sentence to escape.
     The desk's `ready` leaves `create.isError` out for the same reason. */
  if (refused) why = { tone: "brick", say: refused };

  const ready =
    draft.trim().length > 0 && !!host && !!agent && installed && (!needsAccount || !!account);

  return {
    profile,
    team,
    project,
    pinned,
    locked: pinned !== null,
    host,
    agent,
    account,
    mine,
    spendable,
    repos: chosenRepos,
    name,
    branch,
    ready,
    why,
  };
}

/**
 * What the run pick reads: the model when the engine has said, else the
 * engine.
 *
 * The desk's `RunPicker` trigger does the same — a model is the thing you
 * change most and the thing you want to see without opening anything. An
 * agent that has not been resolved at all says so rather than drawing a
 * control that is a picture of one.
 */
export function runLabel(
  agent: AgentView | null,
  modelLabel: string | undefined,
): string {
  if (!agent) return "No agent";
  return modelLabel ?? agent.label;
}

/**
 * What the repository chip reads.
 *
 * Three sentences, and the first two are not the same one: with nothing on
 * this Firetower at all the chip is the way to connect one, and with
 * repositories present but none picked it is an invitation to add. A bare
 * workspace — no code, just an agent in a directory — is legitimate either
 * way; `new.tsx` has always been explicit about that, so neither label
 * refuses.
 */
export function repoLabel(picked: Repo[], available: number): string {
  if (picked.length === 0) return available === 0 ? "Connect a repository" : "Add a repository";
  if (picked.length === 1) return picked[0].slug;
  return `${picked.length} repositories`;
}
