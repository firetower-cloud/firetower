/**
 * The configuration index, and the only place its order is decided.
 *
 * ## Being in here does not make a pane reachable
 *
 * **Nothing renders this list.** It is the set of pane names `paneAt` accepts
 * — so an address in it resolves instead of falling back to Repositories —
 * and it is the order of record that the panels below it follow. The rows a
 * person can actually press are written by each destination's own panel in
 * `RailPanel.tsx`, from `destinations.ts`'s `PANE_HOME` and, for Organisation,
 * `config/organisation.ts`'s `panesFor`.
 *
 * That distinction is worth the paragraph because it has already cost one
 * bug. The Vault sat in here under *Credentials*, looking indexed, while the
 * only way to it was a profile-menu row called *Settings* — and when the rest
 * of Settings emptied out, the row was a door to one room and the Vault had
 * no index at all. **A pane is reachable when a panel draws a row for it**,
 * not when it appears here; `configuration-panes.test.ts` checks this list
 * against the switch, and `destinations.test.ts` checks it against the table
 * that gives a pane a destination.
 *
 * Grouped by what a thing *is*, not by what it produces. An earlier draft put
 * Integrations and Repositories under "Sources", which reads as a promise that
 * both feed the same pipe — and Linear yields no repositories. Services divide
 * badly by output: a git host gives code *and* work, a tracker gives only work.
 *
 * **Integrations was two jobs under one word.** Git hosts are what you clone
 * and push with; trackers are where you read work from. Sharing a pane meant
 * every git host was drawn twice — once to connect, once in the tracker list
 * saying "connects above" — so three hosts filled six rows with three things,
 * and the tracker half was pushed off the bottom as hosts were added.
 *
 * **Repositories goes first and is where Configuration opens.** It is the job;
 * the hosts underneath it are the prerequisite, touched once. That only works
 * because the Repositories screen can connect a host on its own — see `Repos`
 * — so landing there with nothing set up is a start rather than a dead end.
 */
export const PANES: { group: string; items: { at: string; label: string }[] }[] = [
  {
    group: "Code",
    items: [
      { at: "repositories", label: "Repositories" },
      /* **Between the two, and under Code rather than Credentials.** An
         environment is default repositories, a setup script and variables — a
         repository's settings one level up — so it belongs beside them. It
         holds secrets, which is the argument for putting it with the vault, and
         that argument proves too much: a repository holds them too and is here.
         What the group names is what a thing *is*. */
      { at: "environments", label: "Environments" },
      { at: "git-hosts", label: "Git hosts" },
    ],
  },
  { group: "Work", items: [{ at: "trackers", label: "Trackers" }] },
  {
    group: "Compute",
    items: [{ at: "machines", label: "Machines" }],
  },
  {
    // What shapes how an agent runs, rather than where. Firetower is a harness
    // for coding agents; this is the part of it you configure — the agents it
    // can run, the profiles they take on and delegate to, and the skills they
    // can read.
    group: "Harness",
    items: [
      // The connected accounts — Claude Code, Codex, Kimi — an agent runs on.
      { at: "agents", label: "Agents" },
      // The saved personas any agent can run — a lead, a developer, a reviewer,
      // a QA — and the teams between them. "Profiles" to the person, because one
      // is worn by a workspace's own agent as much as by a delegate; `roles` on
      // the wire, because the API and the spawn tool still say role.
      { at: "roles", label: "Profiles" },
      // Directly after Profiles, because it is the other half of the same
      // idea: a profile is what an agent is, and a team is where it sits and
      // who is under it. `agent-teams`, never `teams` — that one is teams of
      // *people* and is in the Access group below.
      { at: "agent-teams", label: "Agent teams" },
      // **One entry, both words.** Somebody scanning for "Skills" and
      // somebody scanning for "MCP" want the same page: one library listing
      // the real things — each skill, each server — with the marketplace
      // underneath. There were two panes and the older one still answered
      // `/configuration/skills`, which is where Customize landed.
      { at: "plugins", label: "Skills & MCP" },
    ],
  },
  {
    group: "Access",
    items: [
      { at: "people", label: "People" },
      { at: "teams", label: "Teams" },
      { at: "directories", label: "Directories" },
    ],
  },
  /* **What you pay, which is the pair of *What it cost* below it.** One is
     money standing and the other is tokens already spent, and they are two
     groups rather than one because neither label covers both.

     Between Access and Usage because seats are the hinge between the money
     and the people: assigning a seat is inviting somebody and releasing one
     is removing somebody, so it belongs beside People rather than three
     groups away.

     **In this index for everybody, and listed for almost nobody.** Being
     here is what makes `/configuration/billing` resolve rather than falling
     back to Repositories; whether a row is drawn is `config/organisation.ts`'s
     `panesFor`, and whether the pane renders at all is `Configuration.tsx` —
     which answers People for anybody who may not manage billing, exactly as
     it already does for the deployment pane. */
  { group: "What you pay", items: [{ at: "billing", label: "Billing" }] },
  /* **Usage, and it is called Usage rather than Spend.** *Spend* is the
     specification's feature name; the interface has said Usage since the
     screen was written, the route it came from is `/organization/usage`, and
     the figure on it is tokens rather than money — a pane called Spend with no
     currency on it raises a question the screen cannot answer.

     Its own group because it is the only pane here that is about what
     happened rather than about who may do what: *What it cost* is the sketch's
     own label, and it is what the Organisation panel writes over the row. */
  { group: "What it cost", items: [{ at: "usage", label: "Usage" }] },
  /* **The Vault, and the Organisation panel writes this group over its row**
     the way it writes *What it cost* over Usage. It was Settings' last pane,
     reached by a menu row named for a category it had outgrown; it has a
     destination now, so the order decided here is finally the order somebody
     sees. *Credentials* rather than Settings' old *Secrets* — the pane is
     titled Vault, and the word above it should say what a vault holds rather
     than repeat the page. */
  { group: "Credentials", items: [{ at: "vault", label: "Vault" }] },
  { group: "Server", items: [{ at: "server", label: "This Firetower" }] },
];

/**
 * What a path from before the split means now.
 *
 * `integrations` was one pane and is two. An address in somebody's history, or
 * a link in a message, should land somewhere sensible rather than falling back
 * to the first pane — and the git hosts are what that word mostly meant.
 */
const MOVED: Record<string, string> = {
  integrations: "git-hosts",
  /* Two panes became one. Without this, a remembered address — which is what
     Customize opens on — fell through to Repositories, so pressing Customize
     landed somewhere nobody asked for. */
  skills: "plugins",
};

export const FIRST = "repositories";

/** Which pane a path means, falling back rather than drawing nothing. */
export function paneAt(path: string): string {
  const asked = path.split("/").filter(Boolean)[1] ?? "";
  if (PANES.some((g) => g.items.some((i) => i.at === asked))) return asked;
  return MOVED[asked] ?? FIRST;
}
