/**
 * Starting work, docked at the foot of the Dashboard.
 *
 * It was a page of its own at `/new`, with a "Good afternoon" over it and the
 * workspace list somewhere else entirely — so starting something meant leaving
 * the screen that told you whether you should. It is one screen now: this
 * frames the Dashboard and carries the composer, and `/new` lands here.
 *
 * **The shelf is the two things a workspace *is*** — the repository and the
 * machine — on their own plane above the input, because on this screen those
 * choices are *unmade* and making them is the act of starting work. The footer
 * carries who does it and how. Inside a workspace all of that is settled, so
 * the composer there has no shelf; that is `Composer.tsx` and it stays as it
 * is.
 *
 * **It takes the whole screen's drops.** The surface is this wrapper rather
 * than the scroller inside it — the overlay is positioned against it, and an
 * overlay inside a scroller slides off the top as soon as the page is
 * scrolled. The Dashboard's own content is `children`, which is what lets one
 * drop handler cover both.
 *
 * What you type **is** the first message, delivered once the workspace is set
 * up. Leave it empty and the agent comes up idle. The data hooks, the fields
 * and the `NewSession` payload are shared with the rest of the client; only
 * the shape on screen is this one's own.
 */
import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  ArrowUp,
  Check,
  ChevronDown,
  CircleAlert,
  ExternalLink,
  FolderGit2,
  GitBranch,
  Network,
  Paperclip,
  Plus,
  Puzzle,
  Server,
  ServerOff,
  TriangleAlert,
  UserPlus,
  UserRound,
  X,
} from "lucide-react";
import { Icon } from "~/components/ui";
import { AgentMark } from "~/components/AgentMark";
import { RunPicker } from "~/ui/RunPicker";
import { NewPlanControl } from "~/ui/limits/NewPlanControl";
import { Mic } from "~/ui/voice/Mic";
import { VoiceDialog } from "~/ui/voice/Dialogs";
import { useVoice } from "~/ui/voice/useVoice";
import { useAgentControls } from "~/api/generated/agents/agents";
import { Pop } from "~/ui/Pop";
import { Exit, Head, Menu, Opt, Sift, looselyMatches } from "~/ui/menus";
import { Readout, isReady } from "~/components/HostReadiness";
import { useHostReadiness } from "~/api/generated/hosts/hosts";
import { useListRoles } from "~/api/generated/roles/roles";
import {
  createProject,
  getListProjectsQueryKey,
  useListProjects,
} from "~/api/generated/projects/projects";
import { useMe } from "~/api/generated/auth/auth";
import { useQueryClient } from "@tanstack/react-query";
import { ProjectChip } from "~/ui/projects/ProjectChip";
import { ProjectForm } from "~/ui/projects/ProjectForm";
import { useProjectEnvironments } from "~/ui/projects/environment";
import { useCreateSession } from "~/api/generated/sessions/sessions";
import { machineLabel, machines } from "~/api/environments";
import { canRun, NoMachine, resolve, type Where } from "~/components/WhereItRuns";
import { useCanRent } from "~/ui/config/can-rent";
import * as rent from "~/ui/config/machines-copy";
import { usable } from "~/api/accounts";
import { useAccounts, useAgentTeams, useAgents, useHosts, useRepos, useSkills } from "~/data";
import { ConnectAccount } from "~/ui/config/ConnectAccount";
import { navigate, usePathname } from "~/shims/next-navigation";
import { leaveDraft } from "~/workspace/draft";
import { post, whichServer } from "~/workspace/outbox";
import { base64, chipFor, Chips, Dropping, sift, type Chip } from "~/ui/attach";
import { MentionRows, rows, useTrigger, type Suggestion } from "~/ui/mention";
import { handleFor, rankArtifacts, withoutHandle } from "~/mentions";
import { useListArtifacts } from "~/api/generated/artifacts/artifacts";
import { folderRefusals, useFileDrop } from "~/ui/drop";
import { openExternal } from "~/open";
import { isMac } from "~/platform";
import { useListLibrary } from "~/api/generated/library/library";
import { Mark } from "~/ui/config/Library";
import { dropSeed, seedWaiting, type Seed } from "~/start";
import type { Agent, AgentTeam, Control, ControlKind, Role } from "~/api/generated/model";

type Checkout = { id: string; slug: string };

/**
 * What a new workspace opens with: this person's always-on bundles.
 *
 * **A default, not a resolution.** It is the value the picker beside the
 * composer opens with, and anybody may untick a row before they send — so
 * there is no union to predict and no switch to explain. A session started
 * from a profile takes that profile's closed set instead, which the server
 * decides, because a profile is the same agent whoever starts it.
 *
 * **A repository's defaults are no longer part of this.** Per-repository
 * assignment is deleted: what a repository needs, a repository commits —
 * reviewed in a pull request and working in plain Claude Code. `checkouts` is
 * still taken because both callers have it and the shape of the call is worth
 * keeping while the route that wrote those rows is still on the wire.
 *
 * Exported for its own test, and shared with the schedule sheet rather than
 * written twice: the two copies of this line were once wrong in the same way.
 */
export function defaultSkills<S extends { alwaysOn: boolean; defaultIn: string[] }>(
  skills: S[],
  checkouts: { slug: string }[],
): S[] {
  void checkouts;
  return skills.filter((s) => s.alwaysOn);
}

/** One row of the "+" menu's skills list, and whether it is on. */
export type SkillChoice<S> = {
  skill: S;
  /**
   * Beyond what the profile or team brings. Off until somebody switches it
   * on, and on for the one session they are starting.
   */
  extra: boolean;
  /** Whether this session starts with it. */
  on: boolean;
  /** On and immovable: a required built-in a Firetower feature is built on. */
  locked: boolean;
  /** A server nobody has authorized, so the warning takes the switch's place. */
  short: boolean;
};

/**
 * Every skill the "+" menu offers, in the order it draws them.
 *
 * **A profile narrows what is *on*, not what is *offered*.** It used to decide
 * both: with a profile picked the menu was built from `skillScope` alone, so
 * the rest of the person's library was unreachable by construction and there
 * was no way to hand one agent one extra skill for one run. The profile's set
 * comes first and on, as it did; the rest of the library follows it, off, and
 * switching one on lasts exactly as long as the session being started.
 *
 * **Selection is both additive and subtractive, which is why it is two sets.**
 * `muted` was the whole model — the offered list minus what was unticked — and
 * that cannot say "additionally on". Neither is persisted: nothing here edits
 * the profile, the team or the library.
 *
 * **One list, read three times.** The menu draws it, the payload is the `on`
 * rows, and anything that counts them counts the same rows. The count and the
 * list beside it have disagreed here before, which is what one source fixes.
 *
 * `scope` is `null` when nothing is picked: then there is one group, the
 * person's whole library, on by default, and the menu reads as it always has.
 * A profile's own set is **not** filtered by `installed` — a profile may name
 * a skill its starter never added, and that is the profile's to decide.
 *
 * Exported for its own test.
 */
export function skillChoices<S extends { id: string }>(
  /** Everything reachable, in the library's order. */
  all: S[],
  /** The profile's or team's own set, or `null` when neither is picked. */
  scope: string[] | null,
  /** What the library says about each row. */
  seen: { installed: Set<string>; required: Set<string>; unconnected: Set<string> },
  /** This session's own edits, and nothing anybody saved. */
  session: { muted: Set<string>; added: Set<string> },
): SkillChoice<S>[] {
  const row = (skill: S, extra: boolean): SkillChoice<S> => {
    const locked = seen.required.has(skill.id);
    const short = seen.unconnected.has(skill.id);
    /* The default is the group: what a profile brings is on until it is
       muted, and what the library adds is off until it is added. */
    const chose = extra ? session.added.has(skill.id) : !session.muted.has(skill.id);
    return { skill, extra, locked, short, on: locked || (chose && !short) };
  };
  const mine = all.filter((s) => seen.installed.has(s.id));
  if (scope === null) return mine.map((s) => row(s, false));
  return [
    ...all.filter((s) => scope.includes(s.id)).map((s) => row(s, false)),
    ...mine.filter((s) => !scope.includes(s.id)).map((s) => row(s, true)),
  ];
}

/* The engine and account last started with, kept on this machine so the New
   page opens on them. Model, effort and permissions already come back through
   the agent's remembered controls, so only these two need a home here. */
const LAST_AGENT = "ft:new:agent";
const LAST_ACCOUNT = "ft:new:account";
const remember = (key: string, value: string) => {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* private mode, or no storage — not worth failing a start over. */
  }
};
const recall = (key: string) => {
  try {
    return localStorage.getItem(key) ?? "";
  } catch {
    return "";
  }
};

/* The whole of it, uncapped. The length cap belongs to `fewWords`, which is
   the only thing that knows where a word ends — it used to be a `.slice(0, 48)`
   here, and the two of them in sequence left the mid-word cut this was written
   to remove. */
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
const fewWords = (s: string, within = 24) => {
  const full = slug(s);
  if (full.length <= within) return full;
  const cut = full.slice(0, within + 1);
  const at = cut.lastIndexOf("-");
  const kept = at > 0 ? cut.slice(0, at) : full.slice(0, within);
  const parts = kept.split("-");
  return parts.length > 1 && parts[parts.length - 1].length <= 3
    ? parts.slice(0, -1).join("-")
    : kept;
};

/**
 * The words a derived name is never built out of.
 *
 * Articles, prepositions, conjunctions, the copula and its auxiliaries,
 * pronouns and the intensifiers that pad spoken English. What is left is the
 * nouns and the verbs, which is the part that says what the work is.
 *
 * **Not negations.** `no` and `not` are short and look like filler and are
 * nothing of the kind: dropping them from *do not retry the webhook* leaves a
 * name that says the opposite of the work.
 *
 * **Not phrasal particles** either — `out`, `up`, `down`, `over`, `into`.
 * *Roll out the meter* is not *roll the meter*, and a list that cannot tell a
 * preposition from a particle should keep both.
 */
const SKIP = new Set(
  ("a about am an and any are as at be because been being but by can could did do does for from" +
    " had has have he her hers him his how i if in is it its just may me might mine must my of on" +
    " or our ours really she should so some than that the their theirs them then there these they" +
    " this those to too us very was we were what when where which while who why will with would" +
    " you your yours").split(" "),
);

/**
 * How many significant words a derived name is worth, and how long in
 * characters whatever those words came to.
 *
 * Both are `ft_core::slugify`'s, which is the rule this has to match. A word
 * count is not a length: five long compound words make a name nobody reads at
 * a glance, so the count is the ceiling and the width is the cap.
 */
const WORDS = 5;
const WIDTH = 32;

/** Filler dropped, the first few of what is left. */
const significant = (s: string) =>
  slug(s)
    .split("-")
    .filter((w) => w && !SKIP.has(w))
    .slice(0, WORDS)
    .join("-");

/**
 * The branch a workspace will be cut on — shown in the composer's footer
 * before you commit to it, rather than discovered afterwards.
 *
 * **With a task key, the key leads**: `agent/nw-4120-quota-meter-goes-amber`.
 * It is stable, short, greppable and survives the title being edited; a few
 * words of the title follow because a branch list of bare keys tells you
 * nothing about what any of them was. That shape is untouched by the rule
 * below: the key already says what the work is, so the words after it are
 * there to recognise rather than to name.
 *
 * **Must agree with `ft_core::slugify`.** Without a key this used to be the
 * whole first line, slugged and cut at 48 — and the first line of a composer
 * is a sentence, so the branch was one too:
 * `agent/okay-so-there-is-a-team-that-is-working-security-design`. The server
 * has derived a name properly since before the composer existed, and never got
 * to: the composer sends an explicit branch, and
 * `crates/ft-server/src/api/sessions.rs` only derives one when nobody sent it.
 * So the rule is the server's rule, here as well as there, pinned by the same
 * list of cases on both sides — `seeded.test.ts` and
 * `a_slug_is_the_rule_the_composer_draws`.
 */
export function branchFor(first: string, taskKey?: string | null): string {
  const key = taskKey ? slug(taskKey) : "";
  const stem = key ? [key, fewWords(first)].filter(Boolean).join("-") : fewWords(significant(first), WIDTH);
  return `agent/${stem || "work"}`;
}

/**
 * What the composer opens with, from whatever the launch already knew.
 *
 * **A task prefills it.** This was the premise that needed correcting: the
 * composer was never prefilled — `useState(seed?.prompt ?? "")`, and a task's
 * Start sets `title`, `repo`, `issue`, `taskKey` and `taskUrl` and never
 * `prompt`. The title and URL did reach the agent, as a draft handed over
 * *after* the session started, so nobody saw them before pressing send and
 * the page you landed on was blank — indistinguishable from *Start did
 * nothing*.
 *
 * The URL is on its own line under the title because that is what the agent
 * needs to go and read the thing, and because it is the one part nobody wants
 * to retype.
 */
/**
 * What the page says when you arrived carrying a task.
 *
 * The greeting is stateless by design, and arriving from a task makes the
 * loudest thing on the screen contradict the arrival. This names the thing —
 * and **deliberately does not repeat the title**, which is three inches below
 * it in the composer.
 *
 * A URL with no key is the state no fixture has: a tracker that does not give
 * its issues short names. *Start this task* is as specific as the launch can
 * honestly be, and it is still about the thing you came here for.
 */
export function taskHeadline(seed?: Seed): string {
  return seed?.taskKey ? `Start ${seed.taskKey}` : "Start this task";
}

export function seeded(seed?: Seed): string {
  if (seed?.prompt) return seed.prompt;
  if (!seed?.taskKey && !seed?.taskUrl) return "";
  return [seed.title, seed.taskUrl].filter(Boolean).join("\n");
}

export function StartComposer({
  placement = "dock",
  into,
  above,
  bare,
  testId,
  children,
}: {
  /**
   * Where this is drawn. **The composer is the same one in all three; only
   * the frame around it moves.** Nothing here changes the shelf, the bar, the
   * payload or `NewSession`.
   *
   * `dock` — at the foot of the page, with the page above it as `children`.
   *
   * `mid` — the home's arrangement: `.home > .hcol > .air + .mid`, a greeting
   * above and what is waiting below. This owns the column and the scroller,
   * which is why it takes the page's content as `children`.
   *
   * `inline` — **only `.mid`**, leaving the column, the heading and whatever
   * is under it to the caller. The project page is a head and one named
   * section with a composer between them, so it cannot hand its whole body to
   * this; it draws its own column and drops the composer into it. `children`
   * is not rendered here, because there is no column of this one's to put it
   * in.
   */
  placement?: "dock" | "mid" | "inline";
  /**
   * The project this composer starts work in, fixed by where it is drawn.
   *
   * **R10 — the project page draws no project chip.** The `h1` is the
   * project and the composer is under it; a chip repeating the heading four
   * inches below is the heading said twice. Containment is what says where
   * this is going, and it does its own job rather than being narrated.
   *
   * The home has no such containment, so it carries the selector instead.
   */
  into?: string | null;
  /** What goes above it. On the home, the greeting. Only `mid` draws it. */
  above?: React.ReactNode;
  /** Nothing waiting and nothing published: first run, centred. */
  bare?: boolean;
  /**
   * The name a contract knows this composer by — `home-composer` on the home,
   * `project-composer` on a project's page. The box and the send button take
   * it with a suffix, which is how the design contract names all three.
   *
   * There is one composer per screen and two screens, so the pair are named
   * separately rather than one id being drawn twice.
   */
  testId?: string;
  children: React.ReactNode;
}) {
  const mid = placement === "mid";
  const inline = placement === "inline";
  /* **Read without taking, and dropped when this goes away.** The read is
     idempotent because it happens twice for one press — `StrictMode`
     double-invokes the factory — and because a remount between the navigation
     and the first paint would otherwise hand the seed to the instance that is
     discarded. `start.tsx` has the measurement. */
  const seed = useMemo(() => seedWaiting(), []);
  useEffect(() => (seed ? () => dropSeed(seed) : undefined), [seed]);

  const { data: repos } = useRepos();
  const skillsQ = useSkills();
  const allSkills = skillsQ.data;
  const { data: hosts } = useHosts();
  const { data: agents } = useAgents();
  const { data: accounts } = useAccounts();
  const profiles = useListRoles().data ?? [];
  const teams = useAgentTeams().data;
  const create = useCreateSession();

  const [prompt, setPrompt] = useState(() => seeded(seed));
  /** Arrived from a task's *Start*, carrying what it was. */
  const task = !!(seed?.taskKey || seed?.taskUrl);
  const [checkouts, setCheckouts] = useState<Checkout[]>([]);
  const [where, setWhere] = useState<Where>(() => ({
    machine: "",
    hostId: "",
    agent: recall(LAST_AGENT) as Where["agent"],
  }));
  const [profileId, setProfileId] = useState<string | null>(null);
  /* **The team, beside the profile and not instead of it.** Picking a team
     starts its lead, so the request carries both: the server reads the team,
     resolves its lead, and refuses a profile that is not that lead. Holding
     the pair here is what lets the chip say "Product" while the engine pill
     reads the lead's pinned engine. */
  const [teamId, setTeamId] = useState<string | null>(null);
  /* Which project this is going into, when the shelf is what decides. A page
     that fixes it — the project's own — passes `into` and draws no chip. */
  const cache = useQueryClient();
  const me = useMe().data?.user;
  const projects = useListProjects().data ?? [];
  const [projectId, setProjectId] = useState<string | null>(null);
  const [makingProject, setMakingProject] = useState(false);
  /* What the project sheet's environment field draws, and the route that
     makes one. The list is a query the app already holds. */
  const projectEnvironments = useProjectEnvironments();
  const project = into ?? projectId;
  // Start as the profile the person marked default, once the list is in — but
  // only the first time, so changing it here afterwards sticks.
  const defaulted = useRef(false);
  useEffect(() => {
    if (defaulted.current || profiles.length === 0) return;
    defaulted.current = true;
    const def = profiles.find((p) => p.isDefault);
    if (def) setProfileId(def.id);
  }, [profiles]);
  const [accountId, setAccountId] = useState(() => recall(LAST_ACCOUNT));
  const [connecting, setConnecting] = useState(false);
  const [open, setOpen] = useState<{ which: string; at: HTMLElement } | null>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  // Dictation writes into the prompt like a second pair of hands, the same way
  // the conversation's composer takes it.
  const voice = useVoice({ text: prompt, setText: setPrompt, box });

  /* What is attached, under the rules in `~/ui/attach` — the same caps and the
     same refusal lines the conversation's composer applies, because a limit
     written twice is a limit that disagrees with itself within a release.

     A picture is read here and now: that is arithmetic on bytes the browser
     already has. Everything else keeps its `File` and goes nowhere yet —
     `attach_file` needs a workspace, and there is no workspace until `create`
     has answered and the worker has made one. `~/workspace/outbox` does that
     part, once there is somewhere to put them. */
  const [chips, setChips] = useState<Chip[]>([]);
  const [refused, setRefused] = useState<string | null>(null);
  const nextId = useRef(0);
  /* How many are held, read synchronously: two drops in the same tick both
     have to see the slots the other took, and state would not have landed yet.
     Reconciled from the real list after every render. */
  const held = useRef(0);
  useEffect(() => {
    held.current = chips.length;
  }, [chips]);

  const take = async (list: FileList | File[] | null, refusals: string[] = []) => {
    const offered = [...(list ?? [])];
    if (offered.length === 0 && refusals.length === 0) return;
    setRefused(null);
    const sifted = sift(held.current, offered, refusals);
    if (sifted.refusals.length) setRefused(sifted.refusals.join(" "));
    if (sifted.taken.length === 0) return;

    /* A picture's chip is pending until its bytes are read. A file's is not
       pending at all: nothing is going to happen to it on this page, so a
       spinner would be promising work that is not being done. */
    const made = sifted.taken.map((file) => {
      const picture = file.type.startsWith("image/");
      return { file, chip: { ...chipFor(nextId.current++, file, picture), file: picture ? undefined : file } };
    });
    held.current += made.length;
    setChips((all) => [...all, ...made.map((m) => m.chip)]);

    for (const { file, chip } of made) {
      if (chip.kind !== "image") continue;
      try {
        const data = await base64(file);
        setChips((all) =>
          all.map((c) => (c.id === chip.id ? { ...c, image: { mediaType: file.type, data }, pending: false } : c)),
        );
      } catch {
        setChips((all) => all.filter((c) => c.id !== chip.id));
        held.current = Math.max(0, held.current - 1);
        setRefused((was) => [was, `${file.name} could not be read.`].filter(Boolean).join(" "));
      }
    }
  };

  const unattach = (c: Chip) => {
    setChips((all) => all.filter((x) => x.id !== c.id));
    held.current = Math.max(0, held.current - 1);
    /* Removing the chip removes the handle, as it does in the conversation:
       the chip is the attachment, and a handle left behind would read as a
       reference the agent cannot follow. */
    const handle = c.handle;
    if (handle) setPrompt((was) => withoutHandle(was, handle));
  };

  /* **`@` here too, and only the artifacts half of it.**
     The list, the keys and what a pick writes into the sentence are
     `~/ui/mention`'s, shared with the conversation's composer so the two
     cannot drift. Files are not offered: `list_files` reads a worktree and
     there is not one yet — which is the same reason the page itself cannot be
     placed here. A pick only holds the artifact, and `~/workspace/outbox`
     puts it in the workspace with the files once `create_session` has
     answered and the worker has built one. */
  const published = useListArtifacts();
  const trigger = useTrigger(prompt, setPrompt, box);
  const token = trigger.token?.kind === "@" ? trigger.token : undefined;
  const artifacts = trigger.open && token ? rankArtifacts(published.data ?? [], token.query, "") : [];
  const suggestions = rows(artifacts, []).suggestions;
  /* An empty library is said once, so the feature can be found at all; the
     line goes as soon as a query is typed. */
  const libraryEmpty = published.isSuccess && (published.data?.length ?? 0) === 0;
  const panel = trigger.open && !!token && (suggestions.length > 0 || token.query !== "" || libraryEmpty);

  /* The box grows under what a pick just wrote into it, the way it grows
     under typing — a frame later, because the draft is not in it yet. */
  const grow = () => {
    const el = box.current;
    requestAnimationFrame(() => {
      if (!el) return;
      el.style.height = "auto";
      el.style.height = Math.min(el.scrollHeight, 240) + "px";
    });
  };

  const accept = (chosen: Suggestion | undefined) => {
    /* Only an artifact, and only one that is still on the list: a library
       that answered again while the keyboard was on row five leaves a number
       with no row under it. */
    if (chosen?.kind !== "artifact") return;
    const artifact = chosen.artifact;
    const mentioned = chips.flatMap((c) => (c.artifact && c.handle ? [{ artifact: c.artifact, handle: c.handle }] : []));
    const handle = handleFor(artifact, mentioned);
    trigger.replace(`@${handle} `);
    grow();
    /* The same artifact twice is one chip and one handle — `handleFor` has
       already given back the handle it is wearing. */
    if (chips.some((c) => c.artifact?.id === artifact.id)) return;
    held.current += 1;
    setChips((all) => [
      ...all,
      { id: nextId.current++, name: artifact.title, kind: "artifact", size: `v${artifact.version}`, artifact, handle },
    ]);
  };

  /* The whole page, not the box. The composer is a strip in the middle of a
     tall empty page and the page is where a hand goes — the same reasoning,
     and the same hook, as the conversation pane. There is exactly one surface,
     because `drop` bubbles and a second handler inside this one would attach
     every file twice. */
  const { over, surface } = useFileDrop(({ files, folders }) => void take(files, folderRefusals(folders)));

  /** A picture still being read. The message is not complete without it. */
  const busy = chips.some((c) => c.pending);

  /* Arriving from "Create with AI", the composer is already half-written — put
     the cursor after it and grow the box, so the person just keeps typing.

     And arriving by ⌘N, the box takes focus empty: the gesture means "I want
     to say something", and landing on a screen with the cursor somewhere else
     makes somebody click before they can type. Not on an ordinary visit to
     the Dashboard, where the thing to read is the question an agent asked,
     not the box.

     **From a task, the cursor lands at the end of the first line** rather
     than at the end of the text. The last line is the issue URL, which is the
     one part nobody is going to edit; the title is the part you might. */
  const asked = usePathname().startsWith("/new");
  useEffect(() => {
    const el = box.current;
    if (!el || (!seed?.prompt && !task && !asked)) return;
    el.focus();
    const at = task && !seed?.prompt ? el.value.indexOf("\n") : -1;
    const caret = at < 0 ? el.value.length : at;
    el.setSelectionRange(caret, caret);
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, 240) + "px";
  }, [seed?.prompt, task, asked]);

  /* A task seeds the repository once the server has mapped its slug to an id. */
  useEffect(() => {
    if (checkouts.length > 0 || repos.length === 0 || !seed?.repo) return;
    const wanted = repos.find((r) => r.slug === seed.repo);
    if (wanted) setCheckouts([{ id: wanted.id, slug: wanted.slug }]);
  }, [repos, seed?.repo, checkouts.length]);

  const all = useMemo(() => machines(hosts), [hosts]);
  /* Whether there is a second verb in the blocked moment. False on every
     self-hosted installation, where this draws exactly what it always has. */
  const { canRent } = useCanRent();
  const { host } = useMemo(() => resolve(hosts, where), [hosts, where]);
  const machine =
    all.find((m) => m.key === where.machine) ??
    (host ? all.find((m) => m.hosts.some((h) => h.id === host.id)) : undefined) ??
    all[0];

  // Skills: the ones that apply by default — always-on, or a default in a
  // repository you've added — unless you change the set.
  const defaultSkillIds = useMemo(
    () =>
      defaultSkills(allSkills, checkouts)
        .map((s) => s.id),
    [allSkills, checkouts],
  );
  /* **Switched here, for this conversation only.** The prefill is a default
     and not a decision: nothing in it is edited, nothing persists, and the
     next session opens the same way. Held as the two *edits* rather than as
     the set, so a plugin turned on in the library while this page is open
     still arrives — the alternative is a snapshot that silently goes stale
     between opening the page and sending.

     `muted` is what was switched off and `added` what was switched on, and
     both are needed: the model was `muted` alone, which can only ever
     subtract from what was offered. */
  const library = useListLibrary({ query: { select: (r) => r ?? [] } });
  const [muted, setMuted] = useState<Set<string>>(new Set());
  const [added, setAdded] = useState<Set<string>>(new Set());
  const [look, setLook] = useState("");
  const team = teams.find((t) => t.id === teamId);
  const lead = team?.positions.find((p) => !p.parent);
  // A team is started as its lead, so everything downstream — the engine it
  // pins, the settings it carries — reads the lead's profile.
  const profile = profiles.find((p) => p.id === (lead?.profile ?? profileId));

  /* **Shown whatever is picked, which it was not.** A profile replaces the
     selection rather than narrowing it, and the chip used to be hidden on
     exactly that case — so at the one moment the question matters, somebody
     starting a profile was told nothing about what their agent would have.
     The answer differs; the question does not. */
  /* **Everything you have, not a saved subset.** There used to be a switch
     in the library writing `skill_defaults`, and this read that — so with the
     switch gone nothing wrote it and a thing installed a minute ago never
     reached the composer at all. Having something *is* the decision; which
     run uses it is the question asked here. */
  /* `null` is "nothing picked", which is the whole library on by default.
     A profile or a team names its own set, and the rest of the library is
     offered under it rather than hidden — see `skillChoices`. */
  const scope = !profileId && !teamId ? null : (profile?.skillScope ?? []);
  /* What a profile decided, named, so nobody wonders what chose it — now on
     the heading over its own rows rather than on the "+"'s tooltip, where it
     also had to claim those were the only skills on offer. */
  const decidedBy = teamId ? team?.name : profileId ? profile?.name : null;
  /* The only thing that can actually block a start: tools the agent would be
     handed and cannot call, because nobody has authorized them. Read from the
     library, which already answers "have *you* connected it" per person. */
  const required = new Set(
    (library.data ?? []).filter((i) => i.required).map((i) => i.skillId),
  );
  const needsHand = new Set(
    (library.data ?? []).filter((i) => i.needsClientId).map((i) => i.skillId),
  );
  const unconnected = new Set(
    (library.data ?? [])
      .filter((i) => i.kind === "server" && i.connected === false)
      .map((i) => i.skillId),
  );
  const installed = new Set((library.data ?? []).map((i) => i.skillId));
  /* **Counted from what is shown, not from the person's own defaults.** The
     chip read `8 — Engineer` for a profile holding two, because the number
     came from one source and the list beside it from another. One source —
     and this is it, for the menu below and for the payload alike. */
  const choices = skillChoices(allSkills, scope, { installed, required, unconnected }, { muted, added });
  const selectedSkills = choices.filter((c) => c.on).map((c) => c.skill.id);
  /* **Sent only once the lists it was read from have answered.** An absent
     list asks the server to resolve one — the profile's own set, or this
     person's defaults — and an empty list says "none", which it honours. Both
     are right answers to different questions, and a start pressed in the
     half-second before these two queries land would send the second while
     meaning the first.

     **And not while the thing that scopes them is unresolved.** A profile or
     a team that is picked but not in `profiles` leaves `scope` empty, which
     draws every row off and would say "none" — so that case asks the server
     for the profile's own set rather than sending it a list built out of not
     knowing. */
  const skillsKnown = !skillsQ.loading && !library.isPending && (scope === null || !!profile);
  /* What the search box leaves. Both fields, because the readable name is
     what somebody sees and the slug is what they may have read in a
     manifest — and across both groups, which is the point of the box now. */
  const shownSkills = choices.filter((c) => {
    const t = look.trim().toLowerCase();
    return !t || `${c.skill.displayName ?? ""} ${c.skill.name}`.toLowerCase().includes(t);
  });
  /* Headings only where there are two groups to tell apart, and only while
     the first of them can be named. Nothing picked is one group — everything
     this person has — and that list needs no heading, which is how the menu
     has always read. */
  const grouped = scope !== null && !!decidedBy;

  const pinned = (profile?.agent ?? undefined) as Agent | undefined;
  // A saved engine is used only while it still exists and is supported — one
  // that was uninstalled falls back rather than leaving a dead selection.
  const picked = agents.some((a) => a.kind === where.agent) ? (where.agent as Agent) : undefined;
  const kind = (pinned ||
    picked ||
    agents.find((a) => host && canRun(a, host.id))?.kind ||
    agents[0]?.kind) as Agent | undefined;

  const mine = useMemo(() => accounts.filter((a) => a.kind === kind && usable(a)), [accounts, kind]);
  const account = mine.find((a) => a.id === accountId);
  useEffect(() => {
    if (account || mine.length === 0) return;
    setAccountId((mine.find((a) => a.isDefault) ?? mine[0]).id);
  }, [account, mine]);

  /* Model, effort and permissions — the same picker the conversation uses,
     fed the choices Firetower knows for this agent before one is running. A
     fresh set each time the engine changes, since a model is one agent's. */
  const controlsQ = useAgentControls(kind ?? "", { query: { enabled: !!kind } });
  const controls = (kind ? (controlsQ.data ?? []) : []) as Control[];
  const [chosen, setChosen] = useState<Partial<Record<ControlKind, string>>>({});
  // Start from what the profile pins, when one is chosen and runs this engine —
  // the person can still change any of them before starting. Otherwise a clean
  // slate, so a change of engine never carries a stale model forward.
  useEffect(() => {
    const pins = profile?.agent === kind ? profile?.settings : undefined;
    const seed: Partial<Record<ControlKind, string>> = {};
    if (pins) {
      (["model", "effort", "mode", "sandbox"] as ControlKind[]).forEach((k) => {
        if (pins[k]) seed[k] = pins[k]!;
      });
    }
    setChosen(seed);
  }, [kind, profileId]);
  const valueOf = (c: Control) => chosen[c.kind] ?? c.current ?? undefined;

  const readiness = useHostReadiness(
    host?.id ?? "",
    { agent: kind },
    { query: { enabled: !!host && !!kind, retry: false, staleTime: 5000 } },
  );
  const hostReady = !!host && !!kind && isReady(readiness.data);
  /* `busy`: pressing Start while a picture is still being read would start a
     workspace and send it a message with the picture missing. */
  const ready = hostReady && !!account && !create.isPending && !busy;

  /* **One subscription, for the life of the page.**
     This had no dependency array at all, so it tore itself down and
     re-registered after *every* render — and that is what let one keystroke
     both pick a row and start a workspace. A keydown is a discrete event:
     the composer's own handler accepted the mention, React flushed that
     update synchronously inside the same dispatch, this effect re-registered
     while the event was still bubbling, and the listener that finally
     received it was a new closure over a `panel` the keystroke had already
     falsified. The guard read `false` and started a session.

     So it subscribes once and reads the current `go` — which is rebuilt
     every render — through a ref. And there is deliberately **no** "is the
     list open" test here: that is the guard that failed, and any state read
     at this point in the dispatch has had a render to go stale in. What the
     list consumes is stopped in the composer instead, at the instant the
     answer is still true. `go` is declared below, so the ref starts empty
     and is filled before anything can fire: layout effects run before this
     one subscribes. */
  const start = useRef<() => void>(() => {});
  useLayoutEffect(() => {
    start.current = go;
  });
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) start.current();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  /* Whether this page is still the one on screen by the time the create
     answers. It navigates on success, and somebody who has moved on — to
     another screen, or to another Firetower, which unmounts this — should not
     be pulled onto a workspace they stopped waiting for. The delivery below
     does not ask: that happens either way. */
  const onScreen = useRef(true);
  useEffect(() => {
    onScreen.current = true;
    return () => {
      onScreen.current = false;
    };
  }, []);

  /* **What this will be, computed in render rather than in `go`.** The branch
     is drawn in the footer before it is cut, and a branch shown on screen and
     a branch sent to the server that are computed in two places are two
     branches within a release. */
  const first = prompt.split("\n")[0].trim();
  const name = (seed?.title || first || checkouts[0]?.slug || "Workspace").slice(0, 80);
  const branch = checkouts.length ? branchFor(first || name, seed?.taskKey) : undefined;

  const go = () => {
    if (!ready || !kind || !account) return;
    // What was actually used, so the next New page opens on it.
    remember(LAST_AGENT, kind);
    remember(LAST_ACCOUNT, account.id);

    /* With something attached the prompt cannot ride along with the launch.
       `NewSession` carries text and nothing else, and the message this has to
       send is the text *plus* the pictures and the paths of the files — paths
       that do not exist until there is a workspace to put them in. So the
       prompt is held back and the whole first message is delivered by
       `~/workspace/outbox` once the agent is up.

       With nothing attached, none of that applies and this is exactly what it
       has always been: the prompt goes in the payload and the worker hands it
       to the agent as its opening prompt. */
    const images = chips.flatMap((c) => (c.image ? [c.image] : []));
    const files = chips.flatMap((c) => (c.file ? [c.file] : []));
    /* A mention is an attachment too, and the one that most needs the delay:
       `mention_artifact` puts the page in the workspace and answers with the
       path the block under the message names, and neither exists until the
       worker has built one. So a mention holds the prompt back exactly as a
       file does, and the whole first message goes through the outbox. */
    const mentions = chips.flatMap((c) =>
      c.kind === "artifact" && c.artifact && c.handle ? [{ handle: c.handle, artifact: c.artifact }] : [],
    );
    const attached = images.length > 0 || files.length > 0 || mentions.length > 0;
    /* Which Firetower this is being started on, read here rather than when the
       create answers. The client has one current backend and the sidebar can
       move it while the request is in flight, so reading it on the way back
       would address the parcel — the person's file — to the server they
       switched to. */
    const server = whichServer();

    /* `mutateAsync` rather than `mutate`'s `onSuccess`: switching Firetower
       unmounts this page (the provider is keyed on the server), and react-query
       does not call the callbacks passed to `mutate` once that has happened.
       The workspace is made regardless, so what was attached and what was typed
       would have gone nowhere with nobody told. This runs either way, and
       because the parcel carries the server it was started on, a window that
       has moved hears about it when it comes back rather than never. */
    void create
      .mutateAsync({
        data: {
          name,
          prompt: attached ? undefined : prompt.trim() || undefined,
          taskKey: seed?.taskKey,
          taskUrl: seed?.taskUrl,
          workspaceId: seed?.workspaceId as never,
          repos: checkouts.map((c) => ({ repoId: c.id })),
          agent: kind,
          profile: team ? undefined : (profileId ?? undefined),
          team: teamId ?? undefined,
          accountId: account.id,
          branch,
          hostId: host?.id,
          // What it belongs with, which the server files it into once the
          // workspace exists. Undefined rather than null for a workspace
          // going nowhere in particular: the field is optional and "no
          // project" is its absence.
          projectId: project ?? undefined,
          skills: skillsKnown ? selectedSkills : undefined,
          settings: {
            model: chosen.model,
            effort: chosen.effort,
            mode: chosen.mode,
            sandbox: chosen.sandbox,
          },
        },
      })
      .then((made) => {
        const s = made as { id: string; workspaceId?: string | null };
        /* The words, in `draft.ts` as well as in the outbox. With something
           attached the prompt is not in the payload above — the first message
           has to be the text, the pictures and the paths together — so from
           here until the agent is listening the only copy of what was asked
           would otherwise be the one `post` holds, and a document that reloads
           under a long setup script takes it. A sentence is exactly what that
           handoff is for; the pictures cannot go in it and do not. Written
           before `post`, which takes it out again as soon as the attempt is
           over, whichever way it went.

           **The task's own line is not added here any more.** It used to be:
           the composer was never prefilled, so the title and the URL were
           handed over as a draft after the session started. They are in the
           prompt now, which means adding them here would hand the agent the
           same two lines twice — once as what was asked and once as a draft
           underneath it. Seeding the composer and this line are the same fact
           said in two places, and only one of them is visible before send. */
        const handoff = attached ? prompt.trim() : "";
        if (handoff) leaveDraft(s.id, handoff);
        /* The session's id, not the workspace's: a turn and an attachment are
           both addressed to the agent running in it. The workspace's too,
           though, because what gets read is a conversation chosen from the runs
           in it and a trouble has to reach whichever one that is. And the
           server, which is the one thing this page knows and the delivery
           cannot work out for itself. */
        if (attached) post({ server, sessionId: s.id, workspaceId: s.workspaceId }, { text: prompt.trim(), images, files, mentions });
        if (onScreen.current) navigate(`/sessions/${s.workspaceId ?? s.id}`);
      })
      .catch(() => {
        /* Said under the button, from the mutation's own state — which
           `mutateAsync` records as `mutate` does. Swallowed here because an
           unhandled rejection is not a second way of telling anybody. */
      });
  };

  const toggleRepo = (r: { id: string; slug: string }) =>
    setCheckouts((cs) =>
      cs.some((c) => c.id === r.id) ? cs.filter((c) => c.id !== r.id) : [...cs, { id: r.id, slug: r.slug }],
    );

  const close = () => setOpen(null);
  /* The "+" menu returns focus to the "+" when it closes from inside —
     Escape, or a row — so the keyboard is back where it started. A click
     elsewhere moves focus there instead, and this does not fight it. */
  const plus = useRef<HTMLButtonElement>(null);
  const file = useRef<HTMLInputElement>(null);
  /* Opening it puts the keyboard on its first row. After a frame, because the
     menu measures itself before it is placed; `autoFocus` inside the portal
     did not take. */
  const addFile = useRef<HTMLButtonElement>(null);
  const plusOpen = open?.which === "plus";
  useEffect(() => {
    if (!plusOpen) return;
    const frame = requestAnimationFrame(() => addFile.current?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [plusOpen]);
  const closePlus = () => {
    const inside = !!document.activeElement?.closest('[role="menu"]');
    close();
    if (inside) plus.current?.focus();
  };
  const toggle = (which: string, at: HTMLElement) =>
    setOpen((o) => (o?.which === which ? null : { which, at }));

  return (
    /* The surface is this wrapper rather than the scroller inside it: the
       overlay is positioned against it, and an overlay inside a scroller
       slides off the top as soon as the page is scrolled. */
    <div
      /* **Inline does not take the height.** The other two own the page and
         stretch to it; inline is one block in somebody else's column, and a
         `flex-1` there would push the section under it off the bottom. The
         drop surface stays either way — a file dropped on the project page's
         composer is the same gesture as one dropped on the home's. */
      className={
        inline
          ? "relative min-w-0"
          : "relative flex min-w-0 flex-1 flex-col overflow-hidden"
      }
      {...surface}
    >
      {over && <Dropping />}
      {placement === "dock" && children}

      <Frame on={!inline} className={mid ? "home" : "dock"}>
        <Frame on={!inline} className={mid ? "hcol" : "wrap"} bare={mid && bare}>
          {/* **What the page says, when you arrived carrying something.** The
              greeting is stateless by design, and arriving from a task makes
              the loudest thing on the screen contradict the arrival. It names
              the task instead, and deliberately does not repeat the title —
              which is three inches below it, in the composer. */}
          {mid && (
            <div className="air">
              {task ? (
                <>
                  <h1>{taskHeadline(seed)}</h1>
                  <p className="hsub">
                    {seed?.repo
                      ? "Edit anything below, then send it."
                      : "This task names no repository, so there is nothing to check out yet."}
                  </p>
                </>
              ) : (
                above
              )}
            </div>
          )}
          <div className={placement === "dock" ? "contents" : "mid"}>
          {/* What was not taken — too big, too many, a folder — in the words
              the conversation's composer uses for the same refusals. */}
          {refused && (
            <p className="mx-2.5 mb-2 flex items-center gap-2 text-meta text-brick">
              <X className="h-3.5 w-3.5 shrink-0" strokeWidth={2} />
              {refused}
            </p>
          )}

          {/* Only a blocker that needs *you* surfaces here. Readiness lives in
              the machine chip's menu, where the machine is.

              **One notice at a time, and the machine comes first.** An agent
              account cannot be checked without a machine to check it on —
              `hostReady` depends on `host` — so drawing both would report a
              fact nobody can yet know above the one thing that is actually
              stopping you. */}
          {all.length === 0 ? (
            /* **Amber, not ember.** Ember means an agent is waiting on you,
                and this is not that: it is a thing *you* have not done yet.
                `--color-amber-soft` for a mark on the page is the token's own
                stated job. The glyph is what makes it more than a hue. */
            <div className="mx-2.5 mb-2 flex items-center gap-3 rounded-xl border border-amber-deep bg-amber-tint px-3 py-2">
              <span className="grid shrink-0 place-items-center text-amber-soft">
                <Icon of={ServerOff} size={14} />
              </span>
              <span className="min-w-0 flex-1 text-meta text-bone">No machine to run on yet.</span>
              {/* **The same two verbs as the blocked moment, and the same
                  weight.** This strip is the home screen's version of
                  `NoMachine` — somebody here is stuck in exactly the way
                  somebody in the new-workspace form is — so it cannot offer
                  one verb while that offers two.

                  With no supplier it is one verb and one press, unchanged:
                  `canRent` is false on every self-hosted installation. */}
              {canRent && (
                <button
                  onClick={() => navigate("/configuration/machines/create")}
                  className="control h-7 bg-bone font-medium text-meta text-ground hover:opacity-90"
                >
                  {rent.CREATE_A_CLOUD_MACHINE}
                </button>
              )}
              <button
                onClick={() => navigate("/configuration/machines/add")}
                className="control h-7 border border-line bg-panel text-meta text-bone hover:bg-raise"
              >
                {canRent ? (
                  rent.CONNECT_ONE_YOU_OWN
                ) : (
                  <>
                    <Icon of={Plus} size={12} />
                    Add a machine
                  </>
                )}
              </button>
            </div>
          ) : host && kind && mine.length === 0 ? (
            <div className="mx-2.5 mb-2 flex items-center gap-3 rounded-xl border border-amber-deep bg-amber-tint px-3 py-2">
              <span className="min-w-0 flex-1 text-meta text-bone">
                No {agents.find((a) => a.kind === kind)?.label ?? kind} account connected.
              </span>
              <button
                onClick={() => setConnecting(true)}
                className="control h-7 border border-line bg-panel text-meta text-bone hover:bg-raise"
              >
                <Icon of={Plus} size={12} />
                Connect an account
              </button>
            </div>
          ) : null}
          {create.isError && (
            <p className="mx-2.5 mb-2 rounded-xl border border-brick-deep bg-brick-tint px-3 py-2 text-meta text-brick">
              {(create.error as { code?: string })?.code === "NoCapacity"
                ? "No host is available to take this."
                : ((create.error as { message?: string })?.message ?? "Couldn't start it.")}
            </p>
          )}

          {/* The shelf: what the workspace will be made of. */}
          <div className="shelf">
            {/* **Given, not chosen — and first, because it is why you are
                here.** `taskKey` and `taskUrl` are parameters of the workspace
                exactly as the repository and the machine are, and they travel
                into `NewSession` beside them. It wears a link-out glyph and
                **no chevron**: the other two are pickers, this one arrived
                with you and cannot be changed here. The missing chevron is the
                statement — the drawing makes the same point by dropping the
                ring these chips carry there, which has no analogue here
                because ours carry none. */}
            {task && (
              <button
                onClick={() => seed?.taskUrl && void openExternal(seed.taskUrl)}
                disabled={!seed?.taskUrl}
                data-set="true"
                data-given="true"
                className="chip"
                title={seed?.taskUrl ? `${seed.taskKey ?? "The task"} — opens the tracker` : (seed?.taskKey ?? "The task")}
              >
                <span className="grid place-items-center text-mute">
                  <Icon of={CircleAlert} size={14} />
                </span>
                <span className="lbl">{seed?.taskKey ?? seed?.issue ?? "The task"}</span>
                {seed?.taskUrl && <Icon of={ExternalLink} size={12} className="text-mute" />}
              </button>
            )}
            {/* **Leftmost, before Repository.** What this belongs with is a
                fact about the work; what it checks out and where it runs are
                facts about the machine. The one a person decides first reads
                first. The project page passes `into` and draws none of this —
                R10. */}
            {placement !== "inline" && (
              <ProjectChip
                projects={projects}
                chosen={projects.find((p) => p.id === projectId) ?? null}
                onPick={(p) => setProjectId(p?.id ?? null)}
                onNew={() => setMakingProject(true)}
              />
            )}
            <button
              onClick={(e) => toggle("repo", e.currentTarget)}
              data-set={checkouts.length > 0}
              data-which="repo"
              className="chip"
              title="Which repositories this workspace checks out"
            >
              <span className="grid place-items-center text-mute">
                <Icon of={FolderGit2} size={14} />
              </span>
              <span className="lbl">
                {checkouts.length === 0
                  ? "Add a repository"
                  : checkouts.length === 1
                    ? checkouts[0].slug
                    : `${checkouts.length} repositories`}
              </span>
              <Icon of={ChevronDown} size={12} className="text-mute" />
            </button>
            <button
              onClick={(e) => toggle("machine", e.currentTarget)}
              data-set={!!where.machine}
              data-which="machine"
              className="chip"
              title={machine ? "Where it runs" : "No machine to run on"}
            >
              {/* **No hue on the chip, and a different glyph instead.** One
                  coloured object for one fact — the notice above — and the
                  chip agrees with it by *shape*. That is "never hue alone"
                  honoured in both directions at once. It read "Where it runs"
                  in `--color-dim`, which is indistinguishable from "Add a
                  repository" beside it. */}
              <span className="grid place-items-center text-mute">
                <Icon of={machine ? Server : ServerOff} size={14} />
              </span>
              {/* The whole name on the label, because the label is the part
                  that gets cut — the button keeps saying what it *does*, so
                  hovering the chevron still explains the control and hovering
                  the name reads it back in full. */}
              <span className="lbl" title={machine ? machineLabel(machine) : undefined}>
                {machine ? machineLabel(machine) : "No machine"}
              </span>
              {host && kind && (
                <span
                  className={`h-[5px] w-[5px] shrink-0 rounded-full ${hostReady ? "bg-sage" : "bg-amber-soft"}`}
                  title={hostReady ? "Ready" : "Needs setup — open to see"}
                />
              )}
              <Icon of={ChevronDown} size={12} className="text-mute" />
            </button>
          </div>

          <div className="composer" data-testid={testId}>
            <Chips chips={chips} onDrop={unattach} className="pb-3" />

            {/* Docked above the box rather than floated at the caret, which is
                where the conversation's composer puts it: the card grows
                upward and there is nothing to clip or to position. No
                horizontal margin — this card pads itself. */}
            {panel && token && (
              <div id="composer-suggestions" role="listbox" aria-label="Artifacts to mention" className="mb-3 overflow-hidden rounded-lg border border-line bg-overlay">
                <MentionRows
                  artifacts={artifacts}
                  files={[]}
                  sessionId=""
                  query={token.query}
                  libraryEmpty={libraryEmpty}
                  offersFiles={false}
                  pick={trigger.pick}
                  onHover={trigger.setPick}
                  onPick={accept}
                />
              </div>
            )}

            <textarea
              ref={box}
              value={prompt}
              aria-autocomplete="list"
              aria-expanded={panel}
              aria-controls={panel ? "composer-suggestions" : undefined}
              aria-activedescendant={panel && suggestions.length > 0 ? `composer-option-${trigger.pick}` : undefined}
              onSelect={(e) => trigger.moved(e.currentTarget.selectionStart ?? e.currentTarget.value.length)}
              onChange={(e) => {
                trigger.moved(e.target.selectionStart ?? e.target.value.length);
                setPrompt(e.target.value);
                voice.typed(e.target.value);
                const el = e.target;
                el.style.height = "auto";
                el.style.height = Math.min(el.scrollHeight, 240) + "px";
              }}
              onKeyDown={(e) => {
                /* **The list has the keyboard while it is open, and what it
                   takes does not reach the window.** `⌘⏎` is also this
                   page's start shortcut, on a `window` listener; stopping
                   the event here is the only place the answer is reliable,
                   because by the time it bubbles that far this handler has
                   already re-rendered the screen under it. React's
                   `stopPropagation` stops the native event too, and React's
                   own listener sits below `window`. */
                if (panel) {
                  /* **Suspended, not redefined.** `⌘⏎` starts a workspace
                     and is not the mention key, so while you are picking it
                     does nothing at all: nothing starts, no newline is
                     typed, and the list and the highlight stay as they were.
                     Ahead of the branch below, which would otherwise take it
                     as a plain Enter. */
                  if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) { e.preventDefault(); e.stopPropagation(); return; }
                  if (suggestions.length > 0) {
                    if (e.key === "ArrowDown") { e.preventDefault(); e.stopPropagation(); trigger.setPick((n) => Math.min(n + 1, suggestions.length - 1)); return; }
                    if (e.key === "ArrowUp") { e.preventDefault(); e.stopPropagation(); trigger.setPick((n) => Math.max(n - 1, 0)); return; }
                    if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) { e.preventDefault(); e.stopPropagation(); accept(suggestions[trigger.pick]); return; }
                  }
                  /* Leaves the sentence exactly as typed and stays away until
                     the next trigger. */
                  if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); trigger.dismiss(); return; }
                }
                if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
                // Enter sends; a modifier makes a newline. Cmd/Ctrl+Enter is the
                // one asked for; Shift+Enter keeps its native newline so it never
                // sends by surprise.
                if (e.shiftKey) return;
                if (e.metaKey || e.ctrlKey) {
                  e.preventDefault();
                  const el = e.currentTarget;
                  const at = el.selectionStart ?? prompt.length;
                  const end = el.selectionEnd ?? at;
                  const next = prompt.slice(0, at) + "\n" + prompt.slice(end);
                  setPrompt(next);
                  voice.typed(next);
                  requestAnimationFrame(() => {
                    el.selectionStart = el.selectionEnd = at + 1;
                    el.style.height = "auto";
                    el.style.height = Math.min(el.scrollHeight, 240) + "px";
                  });
                  return;
                }
                e.preventDefault();
                go();
              }}
              onPaste={(e) => {
                // A screenshot straight off the clipboard, as the conversation
                // takes one. Text pastes are left entirely alone.
                if (e.clipboardData.files.length) void take(e.clipboardData.files);
              }}
              placeholder="Start something new…"
              data-testid={testId && `${testId}-input`}
              rows={1}
              className="in scroll-slim resize-none bg-transparent placeholder:text-mute focus:outline-none"
            />

            {/* The footer: who does the work, and how. */}
            <div className="bar">
              {/* **One "+" for everything that goes in with the message**:
                  a file, and the skills the agent opens with. It used to be
                  a paperclip and a puzzle chip side by side, two doors for
                  one question. The skills are still changeable here for
                  nothing — before the first message there is no prompt cache
                  to invalidate — and the menu is where they are listed.

                  The file input lives out here rather than in the menu, so
                  it outlives the menu closing while the system's file
                  dialog is open. Same input as the paperclip had. */}
              <button
                ref={plus}
                type="button"
                onClick={(e) => toggle("plus", e.currentTarget)}
                aria-haspopup="menu"
                aria-expanded={open?.which === "plus"}
                aria-label="Add files and skills"
                title="Add files and skills"
                className={`grid aspect-square h-(--send) shrink-0 place-items-center rounded-full text-mute transition-colors hover:bg-raise hover:text-bone ${
                  open?.which === "plus" ? "bg-raise text-bone" : ""
                }`}
              >
                <Plus className="h-4 w-4" strokeWidth={1.75} />
              </button>
              <input ref={file} type="file" multiple className="hidden" onChange={(e) => void take(e.target.files)} />
              <button
                onClick={(e) => toggle("profile", e.currentTarget)}
                data-set={!!profile || !!team}
                className="chip"
                title={
                  team
                    ? `Starts ${lead?.name ?? "its lead"}, ${team.name}'s lead, with the team behind it`
                    : "Which profile the agent wears"
                }
              >
                <span className="grid place-items-center text-mute">
                  {pinned ? <AgentMark agent={pinned} size={15} /> : <UserRound className="h-[15px] w-[15px]" strokeWidth={1.8} />}
                </span>
                <span className="lbl">{team ? team.name : profile ? profile.name : "Just an agent"}</span>
                <Icon of={ChevronDown} size={12} className="text-mute" />
              </button>
              {kind && (
                /* `accounts={mine}` — the whole account, not three of its
                   fields. `limits[]` has been populated on the wire all
                   along and was narrowed away one line before the only place
                   that wanted it, which is why the picker could not say how
                   much was left on a plan. */
                <RunPicker
                  agent={kind}
                  agentLabel={agents.find((a) => a.kind === kind)?.label}
                  agents={agents.filter((a) => a.supported).map((a) => ({ kind: a.kind, label: a.label }))}
                  accounts={mine}
                  accountId={account?.id ?? ""}
                  agentLocked={!!pinned}
                  controls={controls}
                  valueOf={valueOf}
                  onPickAgent={(k) => setWhere({ ...where, agent: k })}
                  onPickAccount={(id) => setAccountId(id)}
                  onPickControl={(k, v) => setChosen((p) => ({ ...p, [k]: v }))}
                />
              )}

              {/* **Shown, not asked.** The policy this workspace will be
                  started with, written on the bar where it can be changed
                  before anything starts rather than put in the way as a
                  question. Changing it here changes it for next time;
                  changing it mid-conversation does not, and its menu is the
                  one place that says so. */}
              {kind && account && <NewPlanControl agent={kind} accountId={account.id} />}

              {/* **The branch, before you commit to it rather than after.**
                  Mono, quiet, and it tracks the first line as you type, so
                  editing the title is visibly editing the branch. It is drawn
                  only from a task, because that is the arrival where what is
                  about to happen is not otherwise on the screen.

                  `margin-left: auto` so it right-aligns whether or not
                  dictation is available on this machine; the mic and send
                  keep their own, as one group. */}
              {task && (
                <span
                  className="br"
                  title={branch ? `The branch this will be cut on` : "Nothing is checked out, so there is no branch to cut"}
                >
                  <Icon of={GitBranch} size={12} />
                  {branch ? <b>{branch}</b> : "no branch — nothing checked out"}
                </span>
              )}

              {/* **At the right-hand end, directly beside send**: the chips on
                  the left are what this run will be, and dictation is a way
                  of typing — it belongs beside the thing that sends what was
                  typed, not in the middle of the settings. One group with one
                  `margin-left: auto`: the mic used to carry its own and so
                  did `.send`, and two auto margins split the slack, which
                  left the mic floating a long way from the button it serves.
                  The session's composer draws it in the same place. */}
              <span className="ml-auto flex shrink-0 items-center gap-1.5">
                {voice.possible && <Mic state={voice.state} onStart={voice.start} onStop={voice.stop} pair="h-(--send) rounded-full" />}
                {/* Already disabled, correctly, by `ready`. Its title said
                    **Start it** either way, which is the one thing it cannot
                    do. */}
                <button
                  onClick={go}
                  disabled={!ready}
                  title={
                    busy
                      ? "Waiting for the images"
                      : all.length === 0
                        ? "Add a machine first"
                        : "Start it   ⏎"
                  }
                  aria-label={all.length === 0 ? "Add a machine first" : "Start it"}
                  data-testid={testId && `${testId}-send`}
                  className="send"
                >
                  <ArrowUp className="h-[17px] w-[17px]" strokeWidth={2.5} />
                </button>
              </span>
            </div>
          </div>
          </div>
          {/* The sections the home puts under the composer. */}
          {mid && children}
        </Frame>
      </Frame>

      {/* Making a project without leaving what you were starting — the
          precedent `Sharing.tsx` set for making a container in the middle of
          filing something into it. */}
      {makingProject && (
        <ProjectForm
          project={null}
          siblings={projects}
          environments={projectEnvironments.environments}
          environmentsLoading={projectEnvironments.environmentsLoading}
          onCreateEnvironment={projectEnvironments.onCreateEnvironment}
          me={me}
          onSave={async (draft) => {
            /* One statement: a new project and what it starts with land
               together, or neither does — see `environment.ts`. */
            const made = await createProject(draft);
            setProjectId(made.id);
            await cache.invalidateQueries({ queryKey: getListProjectsQueryKey() });
          }}
          onClose={() => setMakingProject(false)}
        />
      )}

      {/* ---------- the pill menus ---------- */}
      {open?.which === "profile" && (
        <Pop anchor={open.at} onClose={close} width={248}>
          <ProfileMenu
            profiles={profiles}
            teams={teams}
            profileId={profileId}
            teamId={teamId}
            onPick={(id, pickedTeam) => {
              setProfileId(id);
              setTeamId(pickedTeam ?? null);
              close();
            }}
          />
        </Pop>
      )}

      {open?.which === "plus" && (
        <Pop anchor={open.at} onClose={closePlus} width={248} align="left">
          {/* **No paragraph.** A list of switches explains itself, and the
              sentence that used to sit above it said three things nobody had
              asked: what the list was, that unticking is temporary, and what
              it is not. */}
          <div className="py-1">
            {/* First, because it is the thing the paperclip was: the same
                input, and the same chips under the box after it. */}
            <button
              ref={addFile}
              type="button"
              className="prow tight"
              onClick={() => {
                file.current?.click();
                closePlus();
              }}
            >
              <span className="grid h-5 w-5 shrink-0 place-items-center text-mute">
                <Paperclip className="h-4 w-4" strokeWidth={1.6} />
              </span>
              <span className="lbl flex-1">Add a file</span>
            </button>
            {choices.length > 0 && (
              <div className="mt-1 border-t border-line pt-1">
                {choices.length > 5 && (
                  <input
                    value={look}
                    onChange={(e) => setLook(e.target.value)}
                    placeholder="Search"
                    aria-label="Search skills"
                    className="mb-1 w-full border-b border-line bg-transparent px-3 pb-2 pt-1 text-ui text-bone outline-none placeholder:text-mute"
                  />
                )}
                {/* **The always-on ones are here too, switched on and fixed.**
                    They used to be left out, because a row with nothing to
                    change costs height to say "you cannot change this". The
                    chip that counted them has gone into this menu, so this
                    list is now the one place that says everything the agent
                    will have — and a required one says so by a switch that is
                    on and will not move. */}
                {/* **Capped, and the list scrolls inside the cap.** Everything a
                    person has went in one growing column, so a library of twenty
                    drew a menu taller than the window with the search at the top
                    of it scrolled off. The search and the way out stay put; only
                    the rows move. */}
                <div className="max-h-[264px] overflow-y-auto">
                {shownSkills.length === 0 && (
                  <div className="px-3 py-3 text-center text-micro text-mute">
                    No skill matches “{look.trim()}”.
                  </div>
                )}
                {shownSkills
                  .map((c, i) => {
                    const s = c.skill;
                    const { on, locked: always, short } = c;
                    return (
                      <Fragment key={s.id}>
                      {/* **A heading only where the list is in two parts.**
                          Nothing picked is one group — everything this person
                          has, on — and a heading over the whole of it would
                          name nothing. Drawn at the group's first surviving
                          row, so searching moves it rather than leaving it
                          over a gap. */}
                      {grouped && (i === 0 || shownSkills[i - 1].extra !== c.extra) && (
                        <Head>{c.extra ? "Your other skills" : `From ${decidedBy}`}</Head>
                      )}
                      <div className="prow tight">
                        <Mark logo={s.logo} name={s.displayName || s.name} />
                        {/* **The name for people, which this screen was still
                            missing.** The library and the detail screens were
                            given `displayName` and the composer was not — so the
                            one list somebody opens every time they start an agent
                            was the one still saying `google-sheets`. */}
                        <span className="lbl flex-1 truncate">{s.displayName || s.name}</span>
                        {/* The one thing that stops it working gets the only
                            colour, and takes the switch's place: a server nobody
                            authorized has nothing to turn on. */}
                        {short ? (
                          <span
                            className="grid h-4 w-4 shrink-0 place-items-center text-ember"
                            title={
                              needsHand.has(s.id)
                                ? `${s.displayName || s.name} needs an OAuth application you create once — open it from Skills & MCP and use Set it up.`
                                : `${s.displayName || s.name} is not connected, so its tools will not answer. Connect it from Skills & MCP.`
                            }
                          >
                            <TriangleAlert className="h-4 w-4" strokeWidth={1.75} />
                          </span>
                        ) : (
                          <button
                            type="button"
                            role="switch"
                            aria-checked={on}
                            aria-label={s.name}
                            disabled={always}
                            title={
                              always
                                ? "Always on — it loads every time"
                                : c.extra
                                  ? "On for this session only"
                                  : undefined
                            }
                            className="tog shrink-0"
                            /* Which set the switch writes to is which group it
                               is in: the profile's rows start on and are
                               muted, the library's start off and are added.
                               One of them subtracts and the other adds, and
                               neither leaves this page. */
                            onClick={() =>
                              c.extra
                                ? setAdded((a) => {
                                    const next = new Set(a);
                                    if (on) next.delete(s.id);
                                    else next.add(s.id);
                                    return next;
                                  })
                                : setMuted((m) => {
                                    const next = new Set(m);
                                    if (on) next.add(s.id);
                                    else next.delete(s.id);
                                    return next;
                                  })
                            }
                          >
                            <i />
                          </button>
                        )}
                      </div>
                      </Fragment>
                    );
                  })}
                </div>
              </div>
            )}
            <Exit
              icon={<Puzzle className="h-4 w-4" strokeWidth={1.6} />}
              label="Manage skills &amp; MCP"
              to="/configuration/plugins"
              onLeave={close}
              testId="skills-menu-manage"
            />
          </div>
        </Pop>
      )}

      {open?.which === "repo" && (
        <Pop anchor={open.at} onClose={close} width={340}>
          <RepoMenu repos={repos} checkouts={checkouts} onToggle={toggleRepo} onClose={close} />
        </Pop>
      )}

      {open?.which === "machine" && (
        <Pop anchor={open.at} onClose={close} width={340}>
          <Menu>
            {/* The shared block, which has somewhere to go: this said "No
                machine connected." and left whoever read it in a menu with
                nothing in it. */}
            {all.length === 0 && (
              <NoMachine
                canRent={canRent}
                onAddMachine={() => {
                  close();
                  navigate("/configuration/machines/add");
                }}
                onCreate={() => {
                  close();
                  navigate("/configuration/machines/create");
                }}
              />
            )}
            {all.map((m) => (
              <Opt
                key={m.key}
                on={m.key === machine?.key}
                onPick={() => {
                  setWhere({ machine: m.key, hostId: "", agent: where.agent });
                  close();
                }}
                icon={<Server className="h-4 w-4" strokeWidth={1.8} />}
                title={machineLabel(m)}
              />
            ))}
          </Menu>
          {/* Outside the scroller: it is what the machine you picked is up to,
              not another machine to pick, and it has to stay readable while a
              long list of them scrolls under the pointer. */}
          {host && kind && (
            <div className="shrink-0 border-t border-line-soft py-1">
              <Readout
                key={`${host.id}:${kind}`}
                host={host}
                agent={kind}
                agentLabel={agents.find((a) => a.kind === kind)?.label}
              />
            </div>
          )}
          {/* **The way out, after the readout rather than before it.** The
              readout is about the machine you picked; this is about leaving.

              Absent when the list is empty, for `RepoMenu`'s reason: the
              block above carries *Add a machine* — or *Create a cloud
              machine* and *Connect one you own* where a supplier exists — and
              a menu that offers one thing twice has said it twice. */}
          {all.length > 0 && (
            <Exit
              icon={<Server className="h-4 w-4" strokeWidth={1.6} />}
              label="Manage machines"
              to="/configuration/machines"
              onLeave={close}
              testId="machine-menu-manage"
            />
          )}
        </Pop>
      )}

      {connecting && kind && agents.some((a) => a.kind === kind) && (
        <ConnectAccount
          agent={agents.find((a) => a.kind === kind)!}
          onClose={() => setConnecting(false)}
        />
      )}

      {voice.blocked && (
        <VoiceDialog
          blocked={voice.blocked}
          onDismiss={voice.dismiss}
          onConfigure={voice.configure}
          local={voice.local}
        />
      )}
    </div>
  );
}

/* ---------------- small building blocks ---------------- */

function Pill({
  icon,
  label,
  sub,
  lock,
  set,
  after,
  onClick,
}: {
  icon: React.ReactNode;
  label: string;
  sub?: string;
  lock?: string;
  set?: boolean;
  after?: React.ReactNode;
  onClick: (el: HTMLElement) => void;
}) {
  return (
    <button
      onClick={(e) => onClick(e.currentTarget)}
      className="group inline-flex h-8 items-center gap-2 rounded-lg px-2 text-meta transition-colors hover:bg-raise/60"
    >
      <span className={set ? "text-slate" : "text-mute"}>{icon}</span>
      <span className={set ? "text-bone" : "text-dim group-hover:text-text"}>{label}</span>
      {sub && <span className="text-mute">{sub}</span>}
      {lock && <span className="text-sage/90">· {lock}</span>}
      {after}
      <ChevronDown className="h-3 w-3 text-mute/60 transition-colors group-hover:text-mute" strokeWidth={2} />
    </button>
  );
}

/**
 * Which repositories a query leaves.
 *
 * By slug and case-insensitively, which is how everybody types a repository
 * name — and on a substring rather than a prefix, because a slug is
 * `owner/name` and the half anybody remembers is the second one. Exported for
 * its own test: the rule is one line and silently wrong if the fold or the
 * trim goes missing.
 */
/**
 * One of the frame's two columns, or nothing at all.
 *
 * `inline` renders only the composer itself, so both wrappers go. A component
 * rather than a conditional in the tree because the alternative is drawing the
 * composer twice — and the one thing this placement must not do is become a
 * second copy of the composer that drifts from the first.
 */
function Frame({
  on,
  className,
  bare,
  children,
}: {
  on: boolean;
  className: string;
  /** Nothing waiting and nothing published: first run, centred. */
  bare?: boolean;
  children: React.ReactNode;
}) {
  if (!on) return <>{children}</>;
  return (
    <div className={className} data-bare={bare ? "true" : undefined}>
      {children}
    </div>
  );
}

export function matching<T extends { slug: string }>(repos: T[], q: string): T[] {
  const query = q.trim().toLowerCase();
  return query ? repos.filter((r) => r.slug.toLowerCase().includes(query)) : repos;
}

/**
 * The repository list — the longest list on this page, and the one that was
 * reported.
 *
 * The sheet this page replaced filtered from the first repository and this does
 * too, because a connected account brings every repository it can see and
 * scrolling to one by name is not a thing anybody wants to do twice. The only
 * case without a box is the one with nothing to filter.
 *
 * Unlike the profile menu this is a multi-select, so picking leaves the menu
 * and the query where they are: the row you just ticked stays in front of you.
 * Remounts each time the menu opens, so the search starts empty.
 */
export function RepoMenu({
  repos,
  checkouts,
  onToggle,
  onClose,
}: {
  repos: { id: string; slug: string; defaultBranch?: string | null }[];
  checkouts: Checkout[];
  onToggle: (r: { id: string; slug: string }) => void;
  onClose: () => void;
}) {
  return (
    <>
      {/* The box, the filtering and the empty line are `Sift`'s — there is
          one of them in the product. What a query *means* is this list's:
          `matching` folds case and looks at the slug, which is the half of
          `owner/name` anybody remembers. */}
      <Sift
        items={repos}
        match={(r, q) => matching([r], q).length > 0}
        when={repos.length > 0}
        placeholder="Search repositories"
        noun="repository"
        onlyOne={onToggle}
      >
        {(shown) => (
          <>
            {/* **The shape `NoMachine` uses, because it is the same moment.**
                A line of grey saying "No repositories connected." states the
                problem and withholds the remedy, and this is the menu you
                opened looking for one. It names no host: which provider this
                install uses is not ours to assume, so it sends you to the
                page where every one of them is. */}
            {repos.length === 0 && (
              <div className="px-3 py-3">
                <p className="text-ui text-bone">No repository connected</p>
                <p className="mt-1 max-w-[46ch] text-meta text-dim">
                  Workspaces are cut from a repository you connect. You can start without one.
                </p>
                <button
                  onClick={() => {
                    onClose();
                    navigate("/configuration/repositories");
                  }}
                  className="control mt-2.5 border border-line bg-panel text-ui text-bone hover:bg-overlay"
                >
                  Connect a repository
                </button>
              </div>
            )}
            {shown.map((r) => (
              <Opt
                key={r.id}
                on={checkouts.some((c) => c.id === r.id)}
                onPick={() => onToggle(r)}
                keepOpen
                icon={<FolderGit2 className="h-4 w-4" strokeWidth={1.8} />}
                title={r.slug}
                sub={r.defaultBranch ?? undefined}
              />
            ))}
          </>
        )}
      </Sift>
      {/* What ticking another one actually does, and the one consequence
          nothing else on the screen shows. Outside the scroller, so it stays
          put while the list moves under the pointer.

          **Its condition is its own subject.** It used to be drawn whenever
          there was anything to tick, and at zero it said "No repository: a
          bare workspace with no code in it." — a sentence describing an empty
          list, which the empty list already shows. That branch is gone, so
          what is left is about the checkouts and is asked of them. */}
      {checkouts.length > 0 && (
        <div className="pkfoot">
          <b>{checkouts.length} checked out.</b> Each one gets its own copy of the code, cut from its
          default branch.
        </div>
      )}
      {/* **Inside `RepoMenu`, so it lands on both pickers at once.** This menu
          is drawn by the composer and by the schedules sheet, and putting the
          row at the call sites would be two more copies of the thing this
          component exists to stop.

          Not drawn when there is nothing to tick: the block above already
          carries *Connect a repository*, and two routes to one screen in forty
          pixels read as two different facts until you have read both. */}
      {repos.length > 0 && (
        <Exit
          icon={<FolderGit2 className="h-4 w-4" strokeWidth={1.6} />}
          label="Import more repositories"
          to="/configuration/repositories"
          onLeave={onClose}
          testId="repo-menu-import"
        />
      )}
    </>
  );
}

/**
 * What can be started: the teams, then the profiles.
 *
 * **You never talk to a team. You talk to its lead, with the team behind
 * it.** So a team entry is a way of starting its lead, and every one of them
 * names that lead and says how many agents the pick can run — because picking
 * something that quietly starts eight is the misleading case this list is
 * shaped around.
 *
 * **Grouped, teams above.** This list used to float the `canDelegate`
 * profiles to the top, on the argument that the lead you'd start a board as is
 * the one you reach for most. That column is gone and a team is what
 * delegation now is, so teams inherit the position rather than the sort.
 *
 * A profile that leads a team therefore **appears twice** — once bare, once as
 * the team. They start different things and the rows say which, so that is the
 * clearest statement available rather than a collision. A name shared between
 * a team and a profile is resolved by the group labels, and neither is
 * renamed.
 *
 * A position is never here. A position only means something inside its tree.
 */
type Startable =
  | { kind: "team"; id: string; name: string; lead: string; agent: Agent | null; size: number }
  | { kind: "profile"; id: string; name: string; does: string; agent: Agent | null };

export function ProfileMenu({
  profiles,
  teams = [],
  profileId,
  teamId = null,
  onPick,
}: {
  profiles: Role[];
  teams?: AgentTeam[];
  profileId: string | null;
  teamId?: string | null;
  onPick: (id: string | null, team?: string | null) => void;
}) {
  const startable = useMemo<Startable[]>(() => {
    const asTeams: Startable[] = teams
      .map((t) => {
        const lead = t.positions.find((p) => !p.parent);
        return {
          kind: "team" as const,
          id: t.id,
          name: t.name,
          lead: lead?.name ?? "nobody",
          agent: (lead?.agent ?? null) as Agent | null,
          size: t.positions.length,
        };
      })
      .sort((a, b) => a.name.localeCompare(b.name));
    const asProfiles: Startable[] = [...profiles]
      .sort((a, b) => a.name.localeCompare(b.name))
      .map((p: Role) => ({
        kind: "profile" as const,
        id: p.id,
        name: p.name,
        does: p.does,
        agent: (p.agent ?? null) as Agent | null,
      }));
    return [...asTeams, ...asProfiles];
  }, [profiles, teams]);

  return (
    <>
      {/* The same box as the repository menu, from the same place. What a
          query means here is the name or what the thing *does*, which is how
          somebody looks for one they set up months ago — and it matches both
          groups, which is why typing `product` returns the Product team and
          the Product Designer profile, each under its own label. */}
      <Sift
        items={startable}
        match={(x, q) =>
          looselyMatches(
            x.kind === "team" ? `${x.name} ${x.lead}` : `${x.name} ${x.does ?? ""}`,
            q,
          )
        }
        when={startable.length > 3}
        placeholder="Search teams and profiles"
        noun="profile"
        onlyOne={(x) => (x.kind === "team" ? onPick(null, x.id) : onPick(x.id, null))}
      >
        {(shown, query) => (
          <>
            {/* Only with nothing typed: *Just an agent* is not a profile and
                cannot match a search for one. */}
            {!query.trim() && (
              <Opt
                on={!profileId && !teamId}
                onPick={() => onPick(null, null)}
                icon={<UserRound className="h-4 w-4" strokeWidth={1.8} />}
                title="Just an agent"
              />
            )}
            {shown.some((x) => x.kind === "team") && <Head>Teams</Head>}
            {shown
              .filter((x) => x.kind === "team")
              .map((x) => (
                <Opt
                  key={x.id}
                  on={x.id === teamId}
                  onPick={() => onPick(null, x.id)}
                  icon={
                    x.agent ? (
                      <AgentMark agent={x.agent} size={16} />
                    ) : (
                      <Network className="h-4 w-4" strokeWidth={1.8} />
                    )
                  }
                  title={x.name}
                  /* **A team entry that does not name its lead is a defect.**
                     And the count, because that is the other half of what the
                     pick commits to. */
                  sub={`Led by ${x.lead}`}
                  chip={`${x.size} agent${x.size === 1 ? "" : "s"}`}
                />
              ))}
            {shown.some((x) => x.kind === "profile") && <Head>Profiles</Head>}
            {shown
              .filter((x) => x.kind === "profile")
              .map((x) => (
                <Opt
                  key={x.id}
                  on={x.id === profileId && !teamId}
                  onPick={() => onPick(x.id, null)}
                  icon={
                    x.agent ? (
                      <AgentMark agent={x.agent} size={16} />
                    ) : (
                      <UserRound className="h-4 w-4" strokeWidth={1.8} />
                    )
                  }
                  title={x.name}
                  sub={x.kind === "profile" ? x.does : undefined}
                  chip="1 agent"
                />
              ))}
          </>
        )}
      </Sift>
      {/* **The consequence of what is picked, said rather than implied.**
          One agent or eight is the whole of what this choice decides, and it
          is not visible anywhere else on the screen — the chip shows a name,
          and a name says nothing about how many agents a send will start.
          Dim text in the menu, the way the skills menu says its own; it sat
          in a grey box, which was also drawn empty whenever there was
          nothing to say. Absent when nothing is picked: `consequence` is
          about a choice, and before one is made there is none to state. */}
      {consequence(profiles, teams, profileId, teamId) && (
        <p className="px-3 py-2 text-meta text-dim">{consequence(profiles, teams, profileId, teamId)}</p>
      )}
      {/* **The way out of an empty list, as a menu row.** The same row as
          the skills menu's "Manage skills & MCP": a rule above, the icon,
          the words and the arrow that says it leaves for another screen.
          Only when there is nothing to pick, as before. */}
      {profiles.length === 0 && (
        <Exit
          icon={<UserPlus className="h-4 w-4" strokeWidth={1.6} />}
          label="Create a profile"
          to="/configuration/roles"
          testId="profile-menu-new"
        />
      )}
    </>
  );
}

/**
 * What picking this starts, in one sentence.
 *
 * Both halves say the number, because the number is the thing: *starts
 * Engineering Manager, Product's lead, and it can hand work to 7 other agents
 * in the team* against *starts Engineering Manager on its own, and it cannot
 * hand work to anybody*. A profile has no reach of its own any more, so the
 * second sentence is a fact about every profile rather than about this one.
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
  /* **Nothing when nothing is chosen.** The line used to explain what a
     profile and a team are, to somebody who is looking at a list of their
     own profiles and teams and has not picked one yet. The other branches
     all say something about a *choice*; this one had nothing to say. */
  return "";
}
