/**
 * The configuration index, and the only place its order and its grouping are
 * decided.
 *
 * ## Being in here is what draws a row, and that is new
 *
 * It used to be that **nothing rendered this list**. It was the set of names
 * `paneAt` accepts — so an address in it resolves instead of falling back to
 * Repositories — and the rows a person could actually press were written by
 * hand, per destination, in a second panel beside the rail. Two tables, one
 * of which was prose, and the index and the menu could disagree without
 * anything failing. Those four hand-written lists have gone with the panel;
 * `~/ui/SettingsRail` draws this one.
 *
 * That distinction cost one bug and is worth keeping the paragraph for. The
 * Vault sat in here under *Credentials*, looking indexed, while the only way
 * to it was a profile-menu row called *Settings* — and when the rest of
 * Settings emptied out, the row was a door to one room and the Vault had no
 * index at all. **A pane was reachable when a panel drew a row for it**, not
 * when it appeared here.
 *
 * That gap is closed by deleting the second table: the Settings menu is the
 * *rendering* of this array, group headings included, so a pane listed here
 * has a row by construction and the two cannot drift. The `group` field below
 * is therefore load-bearing rather than documentation — it is the heading
 * somebody reads, and `config/organisation.ts`'s `settingsFor` is the only
 * thing between this array and the screen.
 *
 * `configuration-panes.test.ts` checks this list against `Configuration`'s
 * switch, so a pane listed here with nothing to draw fails rather than
 * quietly rendering Repositories under its own name.
 *
 * ## The grouping
 *
 * Grouped by what a thing *is*, not by what it produces. An earlier draft put
 * Integrations and Repositories under "Sources", which reads as a promise that
 * both feed the same pipe.
 *
 * **Integrations was two jobs under one word**, and splitting it is why
 * *Git hosts* is a pane of its own rather than half of one. Git hosts are what
 * you clone and push with; trackers were where work was read from. Sharing a
 * pane meant every git host was drawn twice — once to connect, once in the
 * tracker list saying "connects above" — so three hosts filled six rows with
 * three things. The split outlived the tracker: the pane that is left is the
 * half that was doing the work, under the name that says what it does.
 *
 * **Trackers has gone from this list, and that is what takes the row away.**
 * It had a group to itself, *Work*, and both the row and the heading went with
 * it; the owner asked for the tracker to stop being visible rather than to be
 * removed, so `/configuration/trackers` is in `MOVED` below and the screen
 * behind it is untouched. A group with one member is the cheapest kind to
 * retire — nothing else was under the heading to rehome.
 *
 * **Machines joined the repositories under *Your setup*.** They were a group
 * of their own called *Compute*, which is a category word for a single row;
 * what a machine has in common with a repository and an environment is that
 * it is a thing you point Firetower at once and then stop thinking about.
 * `Machines.tsx` already records *Compute* being wrong over the page itself.
 *
 * **The Vault and This Firetower are one group, *Advanced*.** They were
 * *Credentials* and *Server*, one row each — two headings for two rows at the
 * bottom of a fifteen-row menu, where the thing being said is the same thing
 * both times: most people never open these. One heading says it once, and a
 * group that holds two rows is a group rather than a label.
 *
 * **Repositories goes first and is where Settings opens.** It is the job; the
 * hosts underneath it are the prerequisite, touched once. That only works
 * because the Repositories screen can connect a host on its own — see `Repos`
 * — so landing there with nothing set up is a start rather than a dead end.
 * `FIRST` below is that decision, and it is now the *only* one: the Settings
 * page opens on the first item of its own menu, so the address fallback and
 * the page agree by construction rather than by two functions answering
 * separately.
 */
export const PANES: { group: string; items: { at: string; label: string }[] }[] = [
  {
    group: "Your setup",
    items: [
      { at: "repositories", label: "Repositories" },
      /* **Between the two.** An environment is default repositories, a setup
         script and variables — a repository's settings one level up — so it
         belongs beside them. It holds secrets, which is the argument for
         putting it with the vault, and that argument proves too much: a
         repository holds them too and is here. What the group names is what a
         thing *is*. */
      { at: "environments", label: "Environments" },
      { at: "git-hosts", label: "Git hosts" },
      /* Last of the four, because it is the one you point at hardware rather
         than at code, and because *Your setup* reads outward from the work. */
      { at: "machines", label: "Machines" },
    ],
  },
  {
    /* What shapes how an agent runs, rather than where. Firetower is a harness
       for coding agents; this is the part of it you configure — the agents it
       can run, the profiles they take on and delegate to, and the skills they
       can read.

       **The heading is the owner's word and is kept as given.** It names how
       you will feel rather than what is under it, which the other six do not
       do; *How agents work* would name these four accurately. Said once here
       so the choice is on the record, and left alone. */
    group: "Make it yours",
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
      // *people* and is in the Organisation group below.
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
    /* *Organisation* rather than *Access*: the three rows are the people, the
       groups they sit in and where their work is filed, and only the last of
       those is about what anybody may reach. */
    group: "Organisation",
    items: [
      { at: "people", label: "People" },
      { at: "teams", label: "Teams" },
      { at: "directories", label: "Directories" },
    ],
  },
  /* **What you pay, which is the pair of *What it cost* below it.** One is
     money standing and the other is tokens already spent, and they are two
     groups rather than one because neither label covers both.

     After Organisation because seats are the hinge between the money and the
     people: assigning a seat is inviting somebody and releasing one is
     removing somebody, so it belongs beside People rather than three groups
     away.

     **In this index for everybody, and drawn for almost nobody.** Being here
     is what makes `/configuration/billing` resolve rather than falling back
     to Repositories; whether a row is drawn is `config/organisation.ts`'s
     `panesFor`, and whether the pane renders at all is `Configuration.tsx`.
     It is the one conditional row in the whole menu, and it was conditional
     before this change. */
  { group: "What you pay", items: [{ at: "billing", label: "Billing" }] },
  /* **Usage, and it is called Usage rather than Spend.** *Spend* is the
     specification's feature name; the interface has said Usage since the
     screen was written, the route it came from is `/organization/usage`, and
     the figure on it is tokens rather than money — a pane called Spend with no
     currency on it raises a question the screen cannot answer.

     **Its own group, and never merged into Billing.** `/consumption` has no
     role check at all — it narrows by `filed_within` with no administrator
     bypass — so Usage is every member's on every deployment, while Billing is
     `canManageBilling` and has no route mounted on a self-hosted Firetower.
     One row for the pair would put Usage behind a billing gate and cost every
     member and every self-hoster a page they have today. */
  { group: "What it cost", items: [{ at: "usage", label: "Usage" }] },
  /* **Last, and holding the two rows most people never open.** The Vault is
     everybody's and This Firetower is the self-hosted operator's, so the
     group is never empty on any deployment for any role — which is the
     property that matters, because a heading with nothing under it is the
     only way a group here can misbehave.

     *Advanced* rather than *Credentials* and *Server*: those were two
     headings over one row each, both of them saying the same thing about who
     needs this. Its position last already says the rest. */
  {
    group: "Advanced",
    items: [
      { at: "vault", label: "Vault" },
      // Where dictation is turned into text: a model on this computer, or the
      // server's OpenAI key. Beside the Vault because the key lives there.
      { at: "speech-to-text", label: "Speech to text" },
      { at: "server", label: "This Firetower" },
    ],
  },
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
  /* **Trackers is not here any more and the address still is.** The pane was
     taken out of the index — see the grouping above — and an address is not a
     pane: this one is in histories, in links and in anything that remembered
     where somebody was. Without the line it would fall through to `FIRST`,
     which is Repositories and is not what the word meant.
     *Git hosts* is where it goes because it is the half of the old
     *Integrations* pane that survived, and because a git host is the only
     thing on that screen a tracker ever shared — the same connection, the
     same credential. */
  trackers: "git-hosts",
  /* Two panes became one. Without this, a remembered address — which is what
     Customize opened on — fell through to Repositories, so pressing Customize
     landed somewhere nobody asked for. Customize has gone as a destination and
     this redirect has not: the address is still in histories and in messages. */
  skills: "plugins",
};

export const FIRST = "repositories";

/** Which pane a path means, falling back rather than drawing nothing. */
export function paneAt(path: string): string {
  const asked = path.split("/").filter(Boolean)[1] ?? "";
  if (PANES.some((g) => g.items.some((i) => i.at === asked))) return asked;
  return MOVED[asked] ?? FIRST;
}

/**
 * **There is no `groupOf` any more, and the absence is the point.**
 *
 * It answered *which heading does this pane sit under* for a panel that drew
 * rows one at a time and had to ask. The Settings menu renders this array
 * whole — group, heading and rows together — so the question cannot come up:
 * a row is drawn under its heading because it is drawn *inside* it.
 *
 * It replaced four hand-written `<Label>`s placed by pane name, which was two
 * sources for one fact. One source is better than two, and none is better
 * still.
 */
