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
 * Four do. `New` is the composer, `Artifacts` is what was made, `Schedules` is
 * what runs without being asked, `Projects` is what the work is filed under.
 * They are the things you go to during a day's work, and each is a page rather
 * than an index of pages.
 *
 * **Projects was argued against here, and is a row anyway.** This file left
 * it out, and the reasoning was that the rail is full and `/projects` is
 * reached from the tree in the rail and from the composer's selector, so a row
 * would be a second door to a place that already had one. The owner has
 * overruled it in as many words — *"I want a PAGE, a link in the rail like we
 * have a page for schedules"* — and he is describing something the argument
 * got wrong rather than something it traded away. The heading over the project
 * tree was a band with a rule through it: it read as a label for the list
 * underneath, not as a place, and the page behind it went unfound. A
 * destination says *this is somewhere you go*, which is what `ProjectsPage` is.
 *
 * The count was never what the argument turned on. Four rows is not the
 * problem seven icons in a 50px column were, and the question each entry
 * answers is the one above: Projects is a place, it has a page, and now it has
 * the row that says so.
 *
 * Six do not, and they left by three different doors:
 *
 * - **Dashboard folded upward.** It is the organisation row at the top of the
 *   rail — the mark, the organisation's name, and pressing it opens `/`. A
 *   second row underneath saying *Dashboard* would be the same door drawn
 *   twice, which is the argument that took Settings out of the rail in the
 *   first place and is just as good here.
 * - **Customize, Repositories, Machines and Organisation folded downward**,
 *   into the Settings page and its fifteen-row menu. They were destinations
 *   because the configuration index was not a screen; it is one again, so a
 *   rail icon standing for *four panes under a category word* is a door to a
 *   list rather than a place. `config/panes.ts` is that list, and the Settings
 *   menu is its rendering.
 * - **Tasks left the product rather than moving.** It was the tracker's
 *   browser — a read-only list of somebody else's issues, with *Start* on each
 *   row. The owner asked for it to stop being visible: *"I want to descope it
 *   without breaking backward compat and I just want this feature not to be
 *   visible so nobody uses it or minds about it because it's confusing."* So
 *   this is a door being taken off, not a door being moved: there is no second
 *   way in and no redirect to write, because the thing the address named is
 *   not somewhere else now. `/tasks` falls through to the Dashboard the way
 *   `/new` falls through to the composer — see `Routes.tsx`.
 *
 *   **Nothing behind it was removed.** The routes still answer, `task_key` is
 *   still written and still means what it meant, and an older copy of this
 *   client talking to an upgraded control plane still works. Only the doors
 *   are gone. The whole removal — the server, the schema, the four tracker
 *   integrations — is specified separately and is blocked on a waiver for the
 *   additive-only check; this is deliberately the half of it that leaves the
 *   contract alone.
 *
 * The previous arrangement's own notes called seven near the limit and
 * nominated a merge — Repositories and Machines into one — as the remedy. That
 * escape hatch is spent differently and more cheaply here: both are rows in a
 * menu that can hold fifteen without the count being the problem. Which is
 * also why Projects arriving as a row costs nothing: the pressure was on a
 * column of unlabelled icons, and there is no such column.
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
import { type LucideIcon, Clock, Layers, Plus, Shapes } from "lucide-react";

/** The rail's four, by id. */
export type DestinationId = "new" | "artifacts" | "schedules" | "projects";

/**
 * What surface a path is in — the four above, and the Dashboard.
 *
 * **It held four more while there was a second panel.** That panel was a
 * per-destination surface and was the only index fifteen configuration panes
 * had, so `customize`, `repos`, `machines` and `organisation` had to keep
 * resolving while it was. The Settings page draws its own fifteen-row menu
 * now — `~/ui/SettingsRail`, rendered from `PANES` — so a `/configuration`
 * address is that page's and no rail row is current for it.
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
 * was made, then what runs on its own, then where it is all filed. Nothing
 * downstream depends on the positions, so moving one costs a reader a moment
 * and nobody anything else — which is the whole of what deleting the numbers
 * bought.
 *
 * **It read *then what arrived* in second place, and that was Tasks.** The
 * clause went with the row rather than being left to describe one.
 *
 * **Projects is last, and that one position is load-bearing.** The project
 * groups and their workspaces are drawn immediately beneath the rail's rows,
 * so Projects sitting last puts the destination directly above the tree it
 * heads. Anywhere else and the row that offers `+` stands apart from the list
 * it adds to.
 */
export const DESTINATIONS: Destination[] = [
  { id: "new", label: "New", icon: Plus, href: "/new" },
  { id: "artifacts", label: "Artifacts", icon: Shapes, href: "/artifacts" },
  { id: "schedules", label: "Schedules", icon: Clock, href: "/schedules" },
  /* **`Layers` is the project glyph everywhere else** — the list page, a
     project's own page, the composer's chip, a group's head in the rail. A
     destination drawing a different one would be the same thing wearing two
     marks. */
  { id: "projects", label: "Projects", icon: Layers, href: "/projects" },
];

/**
 * Which surface a path is in.
 *
 * A workspace keeps the Dashboard's — you are still in Dashboard when you are
 * reading one — and so does `/`, which is the organisation row at the top of
 * the rail rather than a row among the four. `null` is for the screens that are
 * nobody's: the account, the style page, the connect and setup screens,
 * Updates, and `/tasks` — and for every `/configuration` address, which the
 * Settings menu indexes rather than the rail. Nothing as current is the honest
 * answer in every case.
 *
 * **`/tasks` is nobody's by falling off the end**, not by a branch of its own.
 * It is in histories and in links this app handed out, so it still resolves —
 * `Routes.tsx` lands it on the Dashboard — and no row lights, because there is
 * no row. A branch here naming it would be the rail keeping a fact about a
 * destination it no longer has.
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
