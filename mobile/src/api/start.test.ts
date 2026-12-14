/**
 * The five answers the composer gives instead of asking.
 *
 * The home's start flow is a component and there is no renderer here, so what
 * is pinned is the fold underneath it: the name, the branch, the profile
 * order, what a search for a profile means, and whether the agent is a control
 * or a statement. Those are the parts that can be silently wrong — a branch
 * cut mid-word, a profile list that files Managers last, a pinned engine the
 * picker lets you change anyway.
 *
 * `branchFor` and `fewWords` are the desk's, retyped (there is no shared
 * module), so their cases are the desk's too: the two clients have to agree
 * about what a title is called, or one release cuts two branches for one
 * sentence.
 */
import { describe, expect, it } from "vitest";
import type { Account, AgentTeam, AgentView, Host, Position, Project, Repo, Role } from "~/api/generated/model";
import {
  branchFor,
  consequence,
  fewWords,
  firstLine,
  nameFor,
  orderProfiles,
  pinnedAgent,
  profileMatches,
  projectLabel,
  repoLabel,
  resolveStart,
  runLabel,
  searchable,
  seededSettings,
  startLabel,
  startableMatches,
  startables,
  startedAs,
  type Chose,
} from "~/api/start";

const role = (over: Partial<Role> = {}): Role => ({
  id: "r1",
  name: "Engineer",
  does: "Writes the code and the tests",
  canDelegate: false,
  createdAt: "2026-01-01T00:00:00Z",
  updatedAt: "2026-01-01T00:00:00Z",
  delegateScope: [],
  includeAlwaysOn: true,
  includeRepoDefaults: true,
  instructions: "",
  isDefault: false,
  mayShare: true,
  mayWrite: true,
  path: "u/kev",
  placement: "lead",
  settings: {},
  skillScope: [],
  ...over,
});

const host = (over: Partial<Host> = {}): Host =>
  ({
    id: "h1",
    name: "build-box",
    state: "Online",
    cpus: 8,
    ...over,
  }) as Host;

const agentView = (over: Partial<AgentView> = {}): AgentView =>
  ({
    kind: "ClaudeCode",
    label: "Claude Code",
    supported: true,
    enabled: true,
    credentialSet: true,
    needsCredential: true,
    signsInWithACode: false,
    hosts: [{ hostId: "h1", hostName: "build-box", installed: true, behind: false, coveredByToken: true, mayUpdate: true }],
    ...over,
  }) as AgentView;

const account = (over: Partial<Account> = {}): Account =>
  ({
    id: "a1",
    kind: "ClaudeCode",
    name: "Work",
    enabled: true,
    state: "connected",
    credentialSet: true,
    isDefault: true,
    limits: [],
    mode: "Subscription",
    path: "u/kev",
    revision: 1,
    ...over,
  }) as Account;

const repo = (over: Partial<Repo> = {}): Repo =>
  ({ id: "p1", slug: "firetower-cloud/firetower", remote: "git@github.com:firetower-cloud/firetower.git", ...over }) as Repo;

const at = (over: Partial<Position> = {}): Position =>
  ({
    id: "pos1",
    name: "Engineer",
    does: "writes it",
    profile: "r1",
    parent: null,
    ordinal: 0,
    extraInstructions: "",
    redacted: false,
    ...over,
  }) as Position;

const team = (over: Partial<AgentTeam> = {}): AgentTeam =>
  ({
    id: "t1",
    name: "Product",
    path: "u/kev/product",
    positions: [at()],
    mayWrite: true,
    mayShare: true,
    schedules: 0,
    createdAt: "",
    updatedAt: "",
    ...over,
  }) as AgentTeam;

const project = (over: Partial<Project> = {}): Project =>
  ({
    id: "j1",
    name: "Q4 launch",
    path: "u/kev/q4",
    mayWrite: true,
    workspaces: 0,
    createdAt: "",
    updatedAt: "",
    ...over,
  }) as Project;

/** Nothing chosen by hand — the state the composer opens in. */
const NOTHING: Chose = {
  profileId: null,
  teamId: null,
  projectId: null,
  repoIds: [],
  hostId: "",
  agentKind: "",
  accountId: "",
};

const world = (over: Parameters<typeof resolveStart>[0] extends infer T ? Partial<T> : never = {}) =>
  resolveStart({
    draft: "Fix the amber meter",
    chose: { ...NOTHING },
    profiles: [],
    teams: [],
    projects: [],
    repos: [repo()],
    hosts: [host()],
    agents: [agentView()],
    accounts: [account()],
    ...over,
  });

describe("the name", () => {
  it("is the first line and nothing after it", () => {
    expect(firstLine("Fix the amber meter\nand the legend under it")).toBe("Fix the amber meter");
    expect(nameFor(firstLine("Fix the amber meter\nmore"))).toBe("Fix the amber meter");
  });

  it("caps at 80, because it is a name and not a sentence", () => {
    const long = "a".repeat(200);
    expect(nameFor(long)).toHaveLength(80);
  });

  it("falls back to the repository, then to Workspace", () => {
    expect(nameFor("", "firetower-cloud/firetower")).toBe("firetower-cloud/firetower");
    expect(nameFor("")).toBe("Workspace");
  });
});

describe("the branch", () => {
  it("is the first line, slugged, under agent/", () => {
    expect(branchFor("Fix the amber meter")).toBe("agent/fix-the-amber-meter");
  });

  it("never cuts mid-word", () => {
    const cut = branchFor("Quota meter goes amber too early on the free plan");
    expect(cut.endsWith("-")).toBe(false);
    expect(cut.length).toBeLessThanOrEqual("agent/".length + 48);
    // The whole of the last word it kept, not three letters of the next one.
    expect(cut).toBe("agent/quota-meter-goes-amber-too-early-on-the-free");
  });

  it("drops a trailing article, so it reads as a name", () => {
    expect(fewWords("Quota meter rounds the wrong way")).toBe("quota-meter-rounds");
  });

  it("lets the task key lead, when there is one", () => {
    expect(branchFor("Quota meter goes amber too early", "NW-4120")).toBe(
      "agent/nw-4120-quota-meter-goes-amber",
    );
  });

  it("is agent/work rather than a bare agent/ when there are no words", () => {
    expect(branchFor("   ")).toBe("agent/work");
  });

  it("is absent with nothing checked out", () => {
    expect(world({ chose: { ...NOTHING } }).branch)
      .toBeUndefined();
    expect(world({ chose: { ...NOTHING, repoIds: ["p1"] } }).branch)
      .toBe("agent/fix-the-amber-meter");
  });
});

describe("the profile list", () => {
  it("files alphabetically, and no longer floats the ones that can delegate", () => {
    /* The desk dropped that sort when teams arrived: teams are their own
       group above these rows, so a delegating profile sorted to the top
       claimed a precedence the group above it already has. `Board lead` and
       `Another lead` are the bait — under the old rule they came first. */
    const list = [
      role({ id: "1", name: "Zoe the QA" }),
      role({ id: "2", name: "Engineer" }),
      role({ id: "3", name: "Board lead", canDelegate: true }),
      role({ id: "4", name: "Another lead", canDelegate: true }),
    ];
    expect(orderProfiles(list).map((p) => p.name)).toEqual([
      "Another lead",
      "Board lead",
      "Engineer",
      "Zoe the QA",
    ]);
  });

  it("puts a delegating profile where its name files, not at the top", () => {
    // The assertion above cannot tell the two rules apart — both orders agree
    // on that fixture, because `A` and `B` lead. This one separates them.
    const list = [
      role({ id: "1", name: "Alice" }),
      role({ id: "2", name: "Zoe the lead", canDelegate: true }),
    ];
    expect(orderProfiles(list).map((p) => p.name)).toEqual(["Alice", "Zoe the lead"]);
  });

  it("does not disturb what it was handed", () => {
    const list = [role({ id: "1", name: "B" }), role({ id: "2", name: "A" })];
    orderProfiles(list);
    expect(list.map((p) => p.name)).toEqual(["B", "A"]);
  });

  it("offers a search field only above three", () => {
    expect(searchable(3)).toBe(false);
    expect(searchable(4)).toBe(true);
  });
});

describe("searching for a profile", () => {
  const p = role({ name: "Security_advisor", does: "Reads a diff for anything that leaks" });

  it("matches the name or what it does", () => {
    expect(profileMatches(p, "advisor")).toBe(true);
    expect(profileMatches(p, "leaks")).toBe(true);
    expect(profileMatches(p, "designer")).toBe(false);
  });

  it("folds case, and reads an underscore as a space", () => {
    expect(profileMatches(p, "SECURITY ADVISOR")).toBe(true);
    expect(profileMatches(p, "security_advisor")).toBe(true);
  });

  it("leaves everything when nothing is typed", () => {
    expect(profileMatches(p, "   ")).toBe(true);
  });
});

describe("what the profile pins", () => {
  it("locks the agent pick when it names an engine", () => {
    const pinning = role({ id: "r9", agent: "Codex" });
    expect(pinnedAgent(pinning)).toBe("Codex");
    const r = world({ profiles: [pinning], chose: { ...NOTHING, profileId: "r9" }, agents: [agentView(), agentView({ kind: "Codex", label: "Codex", hosts: [] })] });
    expect(r.locked).toBe(true);
    expect(r.agent?.kind).toBe("Codex");
  });

  it("leaves it a control when it names none", () => {
    const plain = role({ id: "r8" });
    expect(pinnedAgent(plain)).toBeNull();
    expect(world({ profiles: [plain], chose: { ...NOTHING, profileId: "r8" } }).locked).toBe(false);
  });

  it("is not locked by there being no profile at all", () => {
    expect(world().locked).toBe(false);
    expect(pinnedAgent(null)).toBeNull();
  });

  it("seeds the settings only while its own engine is the one running", () => {
    const pinning = role({ agent: "Codex", settings: { model: "gpt-5", effort: "high" } });
    expect(seededSettings(pinning, "Codex")).toEqual({ model: "gpt-5", effort: "high" });
    expect(seededSettings(pinning, "ClaudeCode")).toEqual({});
    expect(seededSettings(null, "Codex")).toEqual({});
  });

  it("shows a pinned engine the machine cannot run, rather than substituting one", () => {
    const pinning = role({ id: "r9", agent: "Codex" });
    const r = world({
      profiles: [pinning],
      chose: { ...NOTHING, profileId: "r9" },
      agents: [agentView(), agentView({ kind: "Codex", label: "Codex", hosts: [] })],
    });
    expect(r.agent?.kind).toBe("Codex");
    expect(r.ready).toBe(false);
    expect(r.why).toEqual({ tone: "brick", say: "Codex is not installed on build-box." });
  });
});

describe("resolving what was never asked for", () => {
  it("takes the first online machine, and ignores one that is not", () => {
    expect(world({ hosts: [host({ id: "h0", name: "down", state: "Unreachable" }), host()] }).host?.id).toBe("h1");
    expect(world({ hosts: [host({ state: "Unreachable" })] }).host).toBeNull();
  });

  /* `listHosts` returns the control plane's own container first and nothing
     is installed on it — the case `mock-server.mjs` carries `localhost` to
     reproduce. "The first online machine" would default every workspace onto
     a machine that can run nothing. */
  it("skips an online machine with no agent on it", () => {
    const r = world({ hosts: [host({ id: "localhost", name: "localhost" }), host({ id: "h1", name: "this Mac" })] });
    expect(r.host?.id).toBe("h1");
    expect(r.ready).toBe(true);
  });

  it("prefers a machine the pinned engine runs on", () => {
    const pinning = role({ id: "r9", agent: "Codex" });
    const r = world({
      profiles: [pinning],
      chose: { ...NOTHING, profileId: "r9" },
      hosts: [host({ id: "h1", name: "claude-box" }), host({ id: "h2", name: "codex-box" })],
      agents: [
        agentView(),
        agentView({ kind: "Codex", label: "Codex", hosts: [{ hostId: "h2", hostName: "codex-box", installed: true, behind: false, coveredByToken: true, mayUpdate: true }] as never }),
      ],
      accounts: [account({ kind: "Codex" })],
    });
    expect(r.host?.id).toBe("h2");
    expect(r.ready).toBe(true);
  });

  it("still takes a machine chosen by hand, whatever is on it", () => {
    const r = world({
      hosts: [host({ id: "localhost", name: "localhost" }), host({ id: "h1" })],
      chose: { ...NOTHING, hostId: "localhost" },
    });
    expect(r.host?.id).toBe("localhost");
    expect(r.why?.say).toBe("Claude Code is not installed on localhost.");
  });

  it("falls back from a held machine that has gone unreachable", () => {
    const r = world({
      hosts: [host({ id: "h1", state: "Unreachable" }), host({ id: "h2", name: "spare" })],
      agents: [agentView({ hosts: [{ hostId: "h2", hostName: "spare", installed: true, behind: false, coveredByToken: true, mayUpdate: true }] as never })],
      chose: { ...NOTHING, hostId: "h1" },
    });
    expect(r.host?.id).toBe("h2");
    expect(r.ready).toBe(true);
  });

  it("takes an agent the machine can actually run", () => {
    const r = world({
      agents: [agentView({ kind: "Codex", label: "Codex", hosts: [] }), agentView()],
    });
    expect(r.agent?.kind).toBe("ClaudeCode");
  });

  it("takes that agent's default account, and never another agent's", () => {
    const r = world({
      accounts: [
        account({ id: "x", kind: "Codex", name: "Codex one" }),
        account({ id: "y", name: "Spare", isDefault: false }),
        account({ id: "z", name: "Mine", isDefault: true }),
      ],
    });
    expect(r.account?.id).toBe("z");
    expect(r.mine.map((a) => a.id)).toEqual(["y", "z"]);
  });

  it("will not offer an account that cannot spend", () => {
    const r = world({ accounts: [account({ credentialSet: false })] });
    expect(r.account).toBeNull();
    expect(r.ready).toBe(false);
    expect(r.why?.tone).toBe("dim");
  });

  it("needs no account for an agent that needs no credential", () => {
    const r = world({ agents: [agentView({ kind: "Shell", label: "Shell", needsCredential: false })], accounts: [] });
    expect(r.ready).toBe(true);
    expect(r.why).toBeNull();
  });
});

describe("why it will not send", () => {
  it("says the machine first, because an agent cannot be checked without one", () => {
    const r = world({ hosts: [], agents: [] });
    expect(r.why?.say).toMatch(/^No machine is online/);
  });

  it("calls an absence dim and a failure brick", () => {
    expect(world({ hosts: [] }).why?.tone).toBe("dim");
    expect(world({ agents: [agentView({ hosts: [] })] }).why?.tone).toBe("brick");
  });

  it("lets the server's refusal win the line", () => {
    const r = world({ refused: "No host is available to take this." });
    expect(r.why).toEqual({ tone: "brick", say: "No host is available to take this." });
  });

  /* The ↑ is the only control that can clear a refusal, so a refusal must not
     be allowed to disable it — otherwise escaping one means retyping the
     sentence. */
  it("but does not put the send button out", () => {
    expect(world({ refused: "No host is available to take this." }).ready).toBe(true);
  });

  it("is not ready on an empty draft, and says nothing about it", () => {
    const r = world({ draft: "   " });
    expect(r.ready).toBe(false);
    expect(r.why).toBeNull();
  });
});

/**
 * The boundary, which the server enforces and this client used not to ask
 * about.
 *
 * **The composer offered every connected subscription and resolved its
 * default from all of them**, so a person whose selection was narrower than
 * their account list pressed ↑ and got *this workspace is not set up to use
 * that plan* back from `accounts::authorised_by` — with nothing on the screen
 * having said which plan or why. Picking another one "worked" because that
 * one happened to be inside the selection.
 *
 * Every case below plants `Northwind` as the account this fold would have
 * chosen on its own: it is the **default**, it is first in the list, and it
 * is usable. A fixture whose only account is the authorised one would pass
 * with the filter deleted, which is the shape of a check that cannot fail.
 */
describe("the plans a workspace may actually spend", () => {
  /** Two connected plans for the same engine, and only one of them ticked. */
  const two = {
    accounts: [
      /* The bait. Default and first, so dropping the filter resolves to it.
         `isDefault: false` on the other half, because the two cannot both be
         the default and the one the fold prefers has to be the wrong one. */
      account({ id: "northwind", name: "Northwind", isDefault: true }),
      account({ id: "acme", name: "Acme", isDefault: false }),
    ],
    authorised: ["acme"],
  };

  it("resolves the account inside the selection, not the default outside it", () => {
    const r = world(two);
    expect(r.account?.id).toBe("acme");
    expect(r.ready).toBe(true);
  });

  it("refuses a plan named by hand that the selection does not hold", () => {
    const r = world({ ...two, chose: { ...NOTHING, accountId: "northwind" } });
    expect(r.account?.id).toBe("acme");
  });

  it("keeps the unticked plan in the list, so the picker can say why", () => {
    const r = world(two);
    expect(r.mine.map((a) => a.id)).toEqual(["northwind", "acme"]);
    expect(r.spendable.map((a) => a.id)).toEqual(["acme"]);
  });

  /* **`null` is *not read yet*, and is not an empty selection.** The two are
     different sentences and a surface cannot tell them apart once a fallback
     has happened — an empty default would blank the account and claim the
     workspace has no plan, for the moment before it knew. */
  it("filters nothing until the policy has been read", () => {
    const r = world({ accounts: two.accounts, authorised: null });
    expect(r.spendable).toHaveLength(2);
    expect(r.account?.id).toBe("northwind");
  });

  /* The server refuses this case rather than falling back to whatever
     credential is on the machine, so the composer says so before the press —
     and it says the one thing a phone can do about it as well as the one it
     cannot. */
  it("says so when a plan exists for this engine and none of it is ticked", () => {
    const r = world({ accounts: two.accounts, authorised: [] });
    expect(r.ready).toBe(false);
    expect(r.why?.say).toBe(
      "None of this workspace's plans can run Claude Code. Choose another agent, or tick a plan for it from the desktop or the web console.",
    );
  });

  /* Holding no plan at all is host-local authentication, which names no plan
     and is a different sentence. The two were one branch and must not be. */
  it("still says something else when there is no account at all", () => {
    const r = world({ accounts: [], authorised: [] });
    expect(r.why?.say).toMatch(/^No account for Claude Code\./);
  });
});

describe("what the controls read", () => {
  it("prefers the model to the engine, and says so when there is neither", () => {
    expect(runLabel(agentView(), "Opus 5")).toBe("Opus 5");
    expect(runLabel(agentView(), undefined)).toBe("Claude Code");
    expect(runLabel(null, undefined)).toBe("No agent");
  });

  it("asks to connect only when there is nothing to add", () => {
    expect(repoLabel([], 0)).toBe("Connect a repository");
    expect(repoLabel([], 4)).toBe("Add a repository");
    expect(repoLabel([repo()], 4)).toBe("firetower-cloud/firetower");
    expect(repoLabel([repo(), repo({ id: "p2" }), repo({ id: "p3" })], 4)).toBe("3 repositories");
  });
});

describe("what the sheet can start", () => {
  it("puts the teams above the profiles, each group alphabetical", () => {
    /* The whole of what the phone was missing. It drew the profiles flat,
       so every profile a team is built out of was on screen with nothing
       saying which team it belonged to — and no way to start one. */
    const shown = startables(
      [role({ id: "r1", name: "Zoe the QA" }), role({ id: "r2", name: "Engineer" })],
      [team({ id: "t2", name: "Security" }), team({ id: "t1", name: "Product" })],
    );
    expect(shown.map((x) => `${x.kind}:${x.name}`)).toEqual([
      "team:Product",
      "team:Security",
      "profile:Engineer",
      "profile:Zoe the QA",
    ]);
  });

  it("names the lead and counts the whole team, because that is what the pick commits to", () => {
    const [one] = startables([], [team({ positions: [at({ name: "Maya" }), at({ id: "p2", name: "Sam", parent: "pos1" })] })]);
    expect(one).toMatchObject({ kind: "team", lead: "Maya", size: 2 });
  });

  it("finds the lead by its missing parent, not by its position in the list", () => {
    // `AgentTeam.positions` says the lead is always first. A team whose tree
    // arrives in another order should still name its lead rather than the
    // wrong agent, so this does not lean on that.
    const [one] = startables(
      [],
      [team({ positions: [at({ id: "p2", name: "Sam", parent: "pos1" }), at({ name: "Maya" })] })],
    );
    expect(one).toMatchObject({ lead: "Maya" });
  });

  it("says so rather than going blank when a team has no lead at all", () => {
    const [one] = startables([], [team({ positions: [at({ parent: "ghost" })] })]);
    expect(one).toMatchObject({ kind: "team", lead: "nobody" });
  });

  it("lists a profile that leads a team twice, once as each", () => {
    // They start different things — one agent or the whole team — and the
    // rows say which. The desk's own reading, not a collision.
    const shown = startables([role({ id: "r1", name: "Engineer" })], [team({ name: "Product" })]);
    expect(shown.map((x) => x.kind)).toEqual(["team", "profile"]);
  });

  it("carries the engine the lead pins, so the mark on the row is the right one", () => {
    const [one] = startables([], [team({ positions: [at({ agent: "codex" })] })]);
    expect(one.agent).toBe("codex");
  });
});

describe("searching teams and profiles together", () => {
  const shown = startables(
    [role({ id: "r1", name: "Product Designer", does: "draws it" })],
    [team({ name: "Product", positions: [at({ name: "Maya" })] })],
  );

  it("returns both groups for one query, which is why they are searched as one list", () => {
    expect(shown.filter((x) => startableMatches(x, "product")).map((x) => x.kind)).toEqual([
      "team",
      "profile",
    ]);
  });

  it("finds a team by its lead's name", () => {
    const [found] = shown.filter((x) => startableMatches(x, "maya"));
    expect(found).toMatchObject({ kind: "team", name: "Product" });
  });

  it("finds a profile by what it does", () => {
    const [found] = shown.filter((x) => startableMatches(x, "draws"));
    expect(found).toMatchObject({ kind: "profile", name: "Product Designer" });
  });

  it("keeps everything for an empty query", () => {
    expect(shown.filter((x) => startableMatches(x, "  ")).length).toBe(shown.length);
  });
});

describe("what the pick commits to", () => {
  const profiles = [role({ id: "r1", name: "Engineer" })];

  it("counts the agents a team can hand work to, which is the misleading case", () => {
    const teams = [
      team({ positions: [at({ name: "Maya" }), at({ id: "p2", parent: "pos1" }), at({ id: "p3", parent: "pos1" })] }),
    ];
    expect(consequence(profiles, teams, null, "t1")).toBe(
      "Starts Maya, Product's lead. It can hand work to 2 other agents in the team.",
    );
  });

  it("says one agent rather than 1 agents", () => {
    const teams = [team({ positions: [at({ name: "Maya" }), at({ id: "p2", parent: "pos1" })] })];
    expect(consequence(profiles, teams, null, "t1")).toContain("1 other agent in the team");
  });

  it("says a team with nothing under it cannot hand work to anybody", () => {
    const teams = [team({ positions: [at({ name: "Maya" })] })];
    expect(consequence(profiles, teams, null, "t1")).toBe(
      "Starts Maya, Product's lead. Nothing is under it yet, so it cannot hand work to anybody.",
    );
  });

  it("says a profile starts on its own, and why", () => {
    expect(consequence(profiles, [], "r1", null)).toBe(
      "Starts Engineer on its own. It cannot hand work to anybody — a team is what gives a profile somebody to hand to.",
    );
  });

  it("says nothing before a choice is made", () => {
    // The other branches are all about a choice; this one has nothing to say.
    expect(consequence(profiles, [team()], null, null)).toBe("");
  });

  it("lets the team win when both are held", () => {
    // Which is the state after picking a profile and then a team — the pick
    // keeps both halves so that going back does not lose the profile.
    expect(consequence(profiles, [team({ positions: [at({ name: "Maya" })] })], "r1", "t1")).toContain(
      "Product's lead",
    );
  });
});

describe("what the composer sends for who it starts", () => {
  it("sends the profile when a profile is picked", () => {
    expect(startedAs("r1", null)).toEqual({ profile: "r1", team: undefined });
  });

  it("sends the team and withholds the profile, which the server would refuse", () => {
    /* `NewSession.team`: naming a team and a profile that is not its lead is
       refused. A profile picked before the team was is exactly that, so
       sending it would have the server refuse a choice nobody made. */
    expect(startedAs("r1", "t1")).toEqual({ profile: undefined, team: "t1" });
  });

  it("sends neither for Just an agent", () => {
    expect(startedAs(null, null)).toEqual({ profile: undefined, team: undefined });
  });
});

describe("what the two chips read", () => {
  it("names the team over the profile, because the team is what starts", () => {
    expect(startLabel(role({ name: "Engineer" }), team({ name: "Product" }))).toBe("Product");
  });

  it("names the profile when there is no team", () => {
    expect(startLabel(role({ name: "Engineer" }), null)).toBe("Engineer");
  });

  it("is Just an agent when neither is picked", () => {
    expect(startLabel(null, null)).toBe("Just an agent");
  });

  it("never says a bare project name, so it cannot be read as a location", () => {
    // The desk's argument: `In Acme` carries a preposition and a location
    // chip never does, so the two cannot be confused.
    expect(projectLabel(project({ name: "Acme" }))).toBe("In Acme");
  });

  it("names the control itself when no project is picked", () => {
    // A control reading `Project` is legible; one reading nothing is furniture.
    expect(projectLabel(null)).toBe("Project");
  });
});

describe("a team resolves its lead's engine and settings", () => {
  const leadProfile = role({ id: "r9", name: "Maya", agent: "codex" });
  const other = role({ id: "r1", name: "Engineer", agent: "claude" });

  it("reads the lead's profile and not whichever profile was picked before", () => {
    /* A team is started as its lead, so everything downstream — the engine it
       pins, the settings it carries — is the lead's. Picking Engineer and then
       a team Maya leads must start as Maya. */
    const r = world({
      profiles: [other, leadProfile],
      teams: [team({ positions: [at({ name: "Maya", profile: "r9", agent: "codex" })] })],
      chose: { ...NOTHING, profileId: "r1", teamId: "t1" },
    });
    expect(r.profile?.id).toBe("r9");
    expect(r.pinned).toBe("codex");
    expect(r.team?.name).toBe("Product");
  });

  it("goes back to the picked profile when the team is cleared", () => {
    const r = world({
      profiles: [other, leadProfile],
      teams: [team()],
      chose: { ...NOTHING, profileId: "r1", teamId: null },
    });
    expect(r.profile?.id).toBe("r1");
    expect(r.team).toBeNull();
  });

  it("resolves the project it was filed into, and nothing by default", () => {
    expect(world({ projects: [project()], chose: { ...NOTHING, projectId: "j1" } }).project?.name).toBe(
      "Q4 launch",
    );
    // No project is the ordinary case, and it does not default to the first.
    expect(world({ projects: [project()] }).project).toBeNull();
  });

  it("holds no project for an id that is not in the list", () => {
    expect(world({ projects: [project()], chose: { ...NOTHING, projectId: "gone" } }).project).toBeNull();
  });
});
