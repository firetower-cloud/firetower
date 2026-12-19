/**
 * The team around a workspace, as deep as it actually goes.
 *
 * **It was one level.** `Workbench` built the Team panel's list as the
 * manager's *direct* children, so a team drawn three deep — a lead, an
 * engineer, and the two advisors the engineer started — showed four of its
 * six agents and gave no sign the other two existed. Reported from a real
 * run, where the agents that were missing were the ones doing the work.
 *
 * Nothing had to be fetched for this. Every session already carries its
 * `parentId`; the filter simply stopped at the first generation.
 *
 * ## Order is per sibling group, not global
 *
 * A flat sort by status would interleave generations — a grandchild that is
 * working would jump above the parent that started it, and the rail would
 * draw a child above its own manager. So each group of siblings is sorted on
 * its own and the tree order is kept: working first, then by name, among the
 * agents that actually share a parent.
 *
 * ## Depth is carried, not derived
 *
 * The panel draws a rail per level and stops indenting past {@link CAP} — a
 * six-deep team would otherwise spend half a 300px panel on indentation and
 * clip every name. The row needs to know how deep it is to do that, and
 * counting ancestors at render time would be the same walk done again.
 *
 * ## A torn-down agent is not on the team
 *
 * Removing a child is a teardown, and what it leaves behind depends on where
 * that child lived. One with a workspace of its own goes completely: the
 * workspace row is purged — on the spot, or by `reclaim::sweep` inside the
 * minute — and `on delete cascade` takes the session row with it. One that
 * shared its manager's workspace cannot go that way, because the manager is
 * still working in that directory, so its row stays at `Ended` exactly as
 * *End this agent* leaves one. That is the shape `spawn` makes by default, so
 * it is the common one, and a manager that had tidied up after twenty
 * children was drawing twenty dead rows above the three still working.
 *
 * They did not open, either. Every list in this app reads a live session list
 * — `status !== "Ended"` in Home, the dashboard, the rail, the palette and the
 * workbench itself — so an ended run belongs to no workspace the workbench can
 * find, and clicking its row resolved to the place's primary agent instead. A
 * row that opens somebody else is worse than no row.
 *
 * So they are off the roster, and {@link tornDown} is the whole of the test.
 */
import type { Session } from "~/api/generated/model";
import { workspaceOf } from "~/api/limit-policy";

/** Working first, then what needs somebody, then the rest as they finish.
 *  `Ended` keeps a rank because a forgotten agent keeps its row — see
 *  {@link tornDown} — and that row belongs at the bottom. */
const RANK: Record<string, number> = {
  Working: 0,
  Starting: 0,
  NeedsYou: 1,
  /* **Beside `NeedsYou`, not below `Ended`.** A limited agent stopped
     because its subscription refused a turn: the work is intact and another
     plan resumes it, so it is live and it is blocked — which is exactly what
     `BEAT` says about it. Without an entry it fell through to the `?? 9`
     below and sorted under a torn-down workspace, which is the one place
     nobody looks for something still going. */
  Limited: 1,
  Ready: 2,
  HandedBack: 3,
  Failed: 4,
  Ended: 5,
};

/**
 * How many levels are drawn as indentation before the rail stops moving.
 *
 * Three, because `MAX_DEPTH` on a team is 6 and six rails is 78px of a panel
 * that is 300px wide with a name, an agent mark and an age already in it.
 * Past this the row says whose it is instead — the information survives and
 * the width does.
 */
export const CAP = 3;

/**
 * Whether this agent was torn down, rather than having finished its work.
 *
 * **`Ended` is the whole of it, and that is not a guess about a word.** It is
 * the state machine's only terminal state — "branch shipped, workspace
 * destroyed" — and nothing writes it that is not a teardown: the worker, once
 * it has handled a `Destroy`, and the control plane on a forced removal. An
 * agent that finished its work hands back and rests at `HandedBack`; one that
 * broke rests at `Failed`. Both keep their row, and both still open —
 * `only_a_removal_ends_a_child_that_finished_its_work` in `ft-server` is where
 * that is asserted rather than assumed.
 *
 * **Except a forgotten one, which is drawn.** `forgottenAt` is the removal
 * where the teardown never happened: the machine was not answering, so the
 * workspace was taken off here without it being told, and — in its own doc's
 * words — the agent may well still be running there. The control plane stops
 * accepting status for anything in that workspace from that moment, so
 * nothing in it is *known* to have stopped. Hiding an agent that may still be
 * spending somebody's allowance is not a trade a tidier panel is worth.
 */
const tornDown = (s: Session) => s.status === "Ended" && !s.forgottenAt;

/** One agent on the team, and how far under the manager it sits. */
export type Member = {
  session: Session;
  /** 1 for the manager's own children. */
  depth: number;
  /** What started it, where that is not the manager. For the rows past the
   *  cap, which say so rather than showing it. */
  under: string | null;
  /**
   * Whether it sits in the workspace of the agent that started it — in which
   * case its `name` is that *workspace's* name and its own name is its
   * `title`. The row has to know which of the two to draw.
   *
   * **Answered here because here is the only place the parent is in hand.**
   * The panel used to ask it of the top manager's workspace — one comparison
   * for every row, at every depth — which is right for the manager's own
   * children and wrong for everybody under a child that cut a workspace of
   * its own. A lead that started a sub-team into a new workspace drew all
   * three of its grandchildren as that workspace's name, four identical rows
   * with nothing to tell them apart, while the same team read correctly from
   * inside the workspace itself. Sharing is a fact about an agent and the one
   * that started it, so it is settled per member, against that one.
   */
  shared: boolean;
};

/** Everything one agent started, under the id that started it. */
function byTheirManager(sessions: Session[]): Map<string, Session[]> {
  const byParent = new Map<string, Session[]>();
  for (const s of sessions) {
    if (!s.parentId) continue;
    const group = byParent.get(s.parentId);
    group ? group.push(s) : byParent.set(s.parentId, [s]);
  }
  return byParent;
}

/**
 * Every agent still on the team under `managerId`, in tree order, each with
 * its depth. The ones that were torn down are not on it — see {@link tornDown}
 * — so the length of what comes back is the length of what gets drawn, and the
 * panel's count and its rows cannot disagree.
 *
 * Cycles cannot happen — a child's parent is set once, at spawn, to a session
 * that already exists — but a `seen` set costs nothing and a render loop is a
 * frozen window rather than a wrong number.
 */
export function teamUnder(sessions: Session[], managerId: string): Member[] {
  const byParent = byTheirManager(sessions);
  for (const group of byParent.values()) {
    group.sort(
      (a, b) => (RANK[a.status] ?? 9) - (RANK[b.status] ?? 9) || a.name.localeCompare(b.name),
    );
  }

  const out: Member[] = [];
  const seen = new Set<string>([managerId]);
  /* The manager as a session and not just an id, because {@link Member.shared}
     is a comparison against the workspace of whatever started the row. Absent
     only if the manager is not in the list it is being asked about, which is
     not a state the panel reaches — `Workbench` reads both from the same live
     sessions — so it costs one `?? null` rather than a decision. */
  const top = sessions.find((s) => s.id === managerId) ?? null;
  const walk = (
    parent: Session | null,
    parentId: string,
    depth: number,
    parentName: string | null,
  ) => {
    for (const s of byParent.get(parentId) ?? []) {
      if (seen.has(s.id)) continue;
      seen.add(s.id);
      if (tornDown(s)) {
        /* Not a row — but what it started can still be running for the moment
           the teardown takes to reach it, and that is a live agent somebody
           may want to open. So the walk carries on through it, at this level
           rather than one in: a survivor is drawn where its manager was,
           instead of indented under a row that is not there. */
        /* `s` stays the parent even so. The depth and the `under` label are
           about what is *drawn*, and move up a level; which name a survivor
           carries is about what *started* it, and a teardown does not rewrite
           that. The child of a removed agent that shared its workspace still
           has that workspace's name and its own in `title`. */
        walk(s, s.id, depth, parentName);
        continue;
      }
      out.push({
        session: s,
        depth,
        under: depth > CAP ? parentName : null,
        shared: !!parent && workspaceOf(s) === workspaceOf(parent),
      });
      walk(s, s.id, depth + 1, s.name);
    }
  };
  walk(top, managerId, 1, null);
  return out;
}

/**
 * The manager and everyone it ever started, torn-down agents included.
 *
 * **A different question from {@link teamUnder}, and the two stopped having
 * the same answer the moment a removed agent came off the roster.** That one
 * is *who to draw*. This one is *whose work belongs to this piece of work* —
 * and a removed child's does. A manager removes a child **because** it
 * finished, so the artifact it left is the point of its having existed;
 * `artifacts.from_session_id` is copied provenance with no foreign key for
 * exactly that reason, so the thing outlives the conversation on purpose.
 * Scoping the Overview's artifacts by the roster lost the deliverable at the
 * moment of tidying up, which is a worse bug than the dead rows.
 *
 * Manager included, rather than the descendants for a caller to add the head
 * back to, so what this is tested on is what `Workbench` holds. No order, no
 * depth and no names: the sort that makes a roster readable is work a set has
 * no use for.
 */
export function familyOf(sessions: Session[], managerId: string): Set<string> {
  const byParent = byTheirManager(sessions);
  /* Seeded with the manager, which makes it the loop guard as well — the one
     `teamUnder` keeps as `seen`, for the same reason it gives. */
  const found = new Set<string>([managerId]);
  const walk = (parentId: string) => {
    for (const s of byParent.get(parentId) ?? []) {
      if (found.has(s.id)) continue;
      found.add(s.id);
      walk(s.id);
    }
  };
  walk(managerId);
  return found;
}

/** How many of them are doing something right now. */
export function working(team: Member[]): number {
  return team.filter((m) => m.session.status === "Working" || m.session.status === "Starting")
    .length;
}
