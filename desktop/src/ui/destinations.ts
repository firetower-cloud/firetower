/**
 * The four places the rail takes you.
 *
 * ## Four, because the rail is one list now
 *
 * This was eight icons in a 50px column, each with a number key, and a second
 * 252px panel beside it carrying everything the icons could not say. The owner
 * found the pair overwhelming and asked for one always-open menu where
 * everything is reachable without a second surface — so the question each entry
 * now has to answer is not *is this a place* but **does this earn a row in the
 * one menu there is**.
 *
 * Four do. `New` is the composer, `Tasks` is what came in, `Artifacts` is what
 * was made, `Schedules` is what runs without being asked. They are the things
 * you go to during a day's work, and each is a page rather than an index of
 * pages.
 *
 * Four do not, and they left by two different doors:
 *
 * - **Dashboard folded upward.** It is the organisation row at the top of the
 *   rail — the mark, the organisation's name, and pressing it opens `/`. A
 *   second row underneath saying *Dashboard* would be the same door drawn
 *   twice, which is the argument that took Settings out of the rail in the
 *   first place and is just as good here.
 * - **Customize, Repositories, Machines and Organisation folded downward**,
 *   into the Settings page and its sixteen-row menu. They were destinations
 *   because the configuration index was not a screen; it is one again, so a
 *   rail icon standing for *four panes under a category word* is a door to a
 *   list rather than a place. `config/panes.ts` is that list, and the Settings
 *   menu is its rendering.
 *
 * The previous arrangement's own notes called seven near the limit and
 * nominated a merge — Repositories and Machines into one — as the remedy. That
 * escape hatch is spent differently and more cheaply here: both are rows in a
 * menu that can hold sixteen without the count being the problem.
 *
 * ## There are no number keys, and that is the decision rather than a casualty
 *
 * `⌘1`–`⌘8` are **deleted, not renumbered**, and this file no longer carries a
 * `key` field for anything to renumber. The argument this file used to make at
 * length was that a remap is paid by everybody every day, so the numbering must
 * not move — and it had already moved twice: Schedules was inserted at `⌘5` and
 * pushed two destinations down, then Organisation was appended at `⌘8`
 * specifically to avoid paying it a third time.
 *
 * Going from eight destinations to four is exactly the remap that argument was
 * written to prevent. **Deleting the numbers settles it instead of incurring
 * it.** Nothing in the rail advertises a key, so nothing has a key to learn,
 * and the hazard cannot come back a release later: there is no field to put a
 * number in.
 *
 * What survives is the keys that name an *act* rather than a position — `⌘K`
 * for the palette, `⌘N` for a new workspace, `⌘J` for the terminal. Those are
 * `Rail.tsx`'s and `Workbench.tsx`'s, and none of them moves when a list is
 * reordered.
 *
 * ## Labels are drawn, not hidden
 *
 * The old rail argued that labels under icons double its width to say what
 * hover, focus and the tooltip already say. The rail is the panel's width now
 * and is always open, so there is no width to save and nothing for a tooltip to
 * be the only carrier of. **Icon plus name, every row.**
 *
 * It is `organisation` in this client's prose and `organization` on the wire.
 * The prose here is British — *organisation*, *colleague*, *filed* — and the
 * generated client is the contract's spelling; the two meet at the import and
 * nowhere else, which is cheaper than either side pretending.
 */
import { type LucideIcon, Clock, ListTodo, Plus, Shapes } from "lucide-react";
import { paneAt } from "~/ui/config/panes";

/** The rail's four, by id. */
export type DestinationId = "new" | "tasks" | "artifacts" | "schedules";

/**
 * What surface a path is in — the four above, and the five the second panel
 * still draws.
 *
 * **The five are a bridge and nothing more.** `RailPanel` is a per-destination
 * surface keyed on these ids, and it is deleted with its indexes in T6; until
 * then a configuration address has to resolve to the panel that lists it or
 * fifteen panes lose the only index they have. The rail points at none of
 * them — no row carries these ids — so nothing lights for them, which is
 * already the shape the redesign ends in.
 */
export type Surface = DestinationId | "home" | "customize" | "repos" | "machines" | "organisation";

export type Destination = {
  id: DestinationId;
  label: string;
  icon: LucideIcon;
  /** Where pressing it lands. */
  href: string;
};

/**
 * The four, in the order the rail draws them.
 *
 * Order is a reading order rather than a keyboard's: start something, then what
 * arrived, then what was made, then what runs on its own. Nothing downstream
 * depends on the positions, so moving one costs a reader a moment and nobody
 * anything else — which is the whole of what deleting the numbers bought.
 */
export const DESTINATIONS: Destination[] = [
  { id: "new", label: "New", icon: Plus, href: "/new" },
  /* **Tasks stays**, and stays first of the three. The tracker's removal is
     specified separately and has been deprioritised; until it lands, `/tasks`
     and `/tasks/mine` resolve and `trackers` is a Settings pane. Removing the
     tracker later deletes both together. */
  { id: "tasks", label: "Tasks", icon: ListTodo, href: "/tasks" },
  { id: "artifacts", label: "Artifacts", icon: Shapes, href: "/artifacts" },
  { id: "schedules", label: "Schedules", icon: Clock, href: "/schedules" },
];

/**
 * Which configuration pane the second panel lists, while there is one.
 *
 * **This table has no future and says so.** Its job was to tell the rail which
 * of eight icons to light for a `/configuration/*` address, and to tell the
 * panel beside it which index to draw. The icons have gone; the panel has not
 * yet, and nothing else indexes these panes until the Settings menu does. So
 * what is left is the second half, kept verbatim so that no pane loses its door
 * mid-rewrite, and deleted whole with `RailPanel`.
 *
 * `config/panes.ts` records what this guards against by name: the Vault sat in
 * the index looking reachable while the only door to it was a menu row called
 * *Settings*, and when Settings emptied out the Vault had no index at all. **A
 * pane is reachable when something draws a row for it** — being listed is not
 * being reachable, and that is true of this table in both directions.
 */
const PANE_HOME: Record<string, Surface> = {
  skills: "customize",
  plugins: "customize",
  roles: "customize",
  "agent-teams": "customize",
  agents: "customize",
  repositories: "repos",
  environments: "repos",
  "git-hosts": "repos",
  machines: "machines",
  trackers: "tasks",
  people: "organisation",
  teams: "organisation",
  directories: "organisation",
  billing: "organisation",
  usage: "organisation",
  server: "organisation",
  vault: "organisation",
};

/**
 * Which surface a path is in.
 *
 * A workspace keeps the Dashboard's — you are still in Dashboard when you are
 * reading one — and so does `/`, which is the organisation row at the top of
 * the rail rather than a row among the four. `null` is for the screens that are
 * nobody's: the account, the style page, the connect and setup screens, and
 * Updates. Nothing as current is the honest answer there.
 */
export function destinationAt(path: string): Surface | null {
  if (path.startsWith("/configuration")) {
    /* Through `paneAt`, so this agrees with the pane the screen actually
       draws. An address from an older build, or one somebody typed, falls back
       to a real pane — and the index has to be the one that holds *that* one. */
    return PANE_HOME[paneAt(path)] ?? null;
  }
  const found = DESTINATIONS.find((d) => path.startsWith(d.href));
  if (found) return found.id;
  if (path === "/" || path.startsWith("/sessions")) return "home";
  return null;
}
