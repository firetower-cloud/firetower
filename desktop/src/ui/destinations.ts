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

/** The rail's four, by id. */
export type DestinationId = "new" | "tasks" | "artifacts" | "schedules";

/**
 * What surface a path is in — the four above, and the Dashboard.
 *
 * **It held four more until the Settings page existed.** `RailPanel` is a
 * per-destination surface and was the only index fifteen configuration panes
 * had, so `customize`, `repos`, `machines` and `organisation` had to keep
 * resolving while that was true. The Settings page draws its own
 * sixteen-row menu now — `~/ui/SettingsRail`, rendered from `PANES` — so a
 * `/configuration` address is that page's and no rail row is current for it.
 */
export type Surface = DestinationId | "home";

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
 * Which surface a path is in.
 *
 * A workspace keeps the Dashboard's — you are still in Dashboard when you are
 * reading one — and so does `/`, which is the organisation row at the top of
 * the rail rather than a row among the four. `null` is for the screens that are
 * nobody's: the account, the style page, the connect and setup screens, and
 * Updates — and for every `/configuration` address, which the Settings menu
 * indexes rather than the rail. Nothing as current is the honest answer in
 * both cases.
 */
export function destinationAt(path: string): Surface | null {
  /* **A configuration address is the Settings page's, and no rail row is
     it.** `PANE_HOME` used to map every pane onto the rail icon that owned
     it; the Settings menu is the index now and it replaces the rail rather
     than lighting a row in it, so there is nothing here to answer. Which row
     of *that* menu is current is `SettingsRail`'s, through `paneAt`. */
  if (path.startsWith("/configuration")) return null;
  const found = DESTINATIONS.find((d) => path.startsWith(d.href));
  if (found) return found.id;
  if (path === "/" || path.startsWith("/sessions")) return "home";
  return null;
}
