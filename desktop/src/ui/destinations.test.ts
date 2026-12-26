import { describe, expect, test } from "vitest";
import { PANES, paneAt } from "~/ui/config/panes";
import { DESTINATIONS, destinationAt } from "./destinations";

describe("the rail's own shape", () => {
  /* Four, and nothing under them. Dashboard folded up into the organisation
     row at the top; Customize, Repositories, Machines and Organisation folded
     down into the Settings page. `destinations.ts` argues both. */
  test("four destinations", () => {
    expect(DESTINATIONS).toHaveLength(4);
  });

  /**
   * **The order, written down, because somebody will want to move one.**
   *
   * It used to be the keyboard's order and that was the reason for pinning it:
   * a destination slipped into the middle moved everybody's number keys. There
   * are no number keys, so the cost of a reorder is a reader's moment and
   * nothing else — and this test is cheap insurance that the moment was
   * deliberate rather than a merge artefact.
   *
   * Start something, then what arrived, then what was made, then what runs on
   * its own.
   */
  test("the rail is in the order it is drawn", () => {
    expect(DESTINATIONS.map((d) => [d.id, d.label, d.href])).toEqual([
      ["new", "New", "/new"],
      ["tasks", "Tasks", "/tasks"],
      ["artifacts", "Artifacts", "/artifacts"],
      ["schedules", "Schedules", "/schedules"],
    ]);
  });

  /**
   * **The inversion, and it is the point of the ticket rather than a tidy-up.**
   *
   * This used to read `every((d) => !!d.key)`: a place in the rail always had
   * a number, which is what stopped a keyless icon being added back without
   * the argument being had again. Keyless is now the rule. `⌘1`–`⌘8` were
   * deleted rather than renumbered — see `destinations.ts` — so what has to be
   * guarded is the opposite: nobody may quietly put a number back on a row and
   * start the "second remap in three releases" hazard over.
   *
   * `"key" in d` rather than a type-level claim, because the type is exactly
   * what a well-meaning change would widen first.
   */
  test("nothing in the rail carries a key, and nothing in it is Settings or Updates", () => {
    expect(DESTINATIONS.filter((d) => "key" in d)).toEqual([]);
    expect(DESTINATIONS.map((d) => d.id)).not.toContain("settings");
    expect(DESTINATIONS.map((d) => d.id)).not.toContain("updates");
  });

  /* **And no Search**, which the owner asked to be left out for now: the
     row, the view and any placeholder are absent rather than hidden. `⌘K`
     kept the job from the palette for a while; the palette has gone too, so
     there is no search anywhere and that is the owner's call twice over. */
  test("there is no Search row", () => {
    expect(DESTINATIONS.map((d) => d.id)).not.toContain("search");
    expect(DESTINATIONS.map((d) => d.label)).not.toContain("Search");
  });

  /* **The four that left are not in here by another name.** Each of them has
     a home in this change — Dashboard the organisation row, the rest the
     Settings menu — and the way this list goes wrong is one of them being put
     back as a fifth row rather than wired to its new home. */
  test("the four that left are gone, not renamed", () => {
    for (const id of ["home", "customize", "repos", "machines", "organisation"]) {
      expect(DESTINATIONS.map((d) => d.id)).not.toContain(id);
    }
    expect(DESTINATIONS.map((d) => d.href)).not.toContain("/");
    expect(DESTINATIONS.filter((d) => d.href.startsWith("/configuration"))).toEqual([]);
  });
});

/**
 * **Every pane has an index, and that is the whole invariant.**
 *
 * **Being in `PANES` was never what made a pane reachable**, which is the
 * defect behind this change. `PANES` told `paneAt` that an address resolves
 * and nothing more; a pane was reachable when a panel drew a row for it, and
 * the Vault sat in the gap — listed, looking indexed, and reachable only from
 * a menu row called *Settings* that was later removed.
 *
 * **The gap is closed, and this describe is what is left of the table that
 * stood in it.** `PANE_HOME` mapped each pane onto the rail icon that owned
 * it, so that the panel beside the rail could draw that destination's index.
 * The Settings menu is the index now and it is the *rendering* of `PANES`, so
 * being listed and having a row are the same fact and there is no second
 * table to check against.
 *
 * What is checked here is the arithmetic and the resolution. Which row is
 * drawn, and whether pressing it lands on the pane it names, is
 * `nav-reachability.test.tsx`'s — it presses the door rather than reading a
 * table.
 */
describe("the index, and what resolves", () => {
  /** Every pane name that has an address, from the index itself. */
  const every = PANES.flatMap((g) => g.items.map((i) => i.at));

  test("is sixteen panes, each with a distinct name", () => {
    expect(every).toHaveLength(16);
    expect(new Set(every).size).toBe(16);
    expect(every).toContain("vault");
  });

  /* Every pane's own address resolves to that pane, rather than falling back
     to the first. A pane in the index whose address does not resolve is a row
     that opens somewhere else. */
  test("every pane's address resolves to itself", () => {
    expect(every.filter((at) => paneAt(`/configuration/${at}`) !== at)).toEqual([]);
  });

  /**
   * **No configuration address is a rail row's, and that is the change.**
   *
   * `PANE_HOME` answered one of four surfaces for each of these and the rail
   * lit the icon that owned them. Settings replaces the rail while it is
   * open, so nothing in the rail is current for a pane — and a row that lit
   * for one would be a row claiming a page that is not on screen.
   */
  test("and none of them lights a row in the rail", () => {
    expect(every.filter((at) => destinationAt(`/configuration/${at}`) !== null)).toEqual([]);
  });
});

describe("which surface a path is in", () => {
  test("the rail's four, from their own addresses", () => {
    expect(destinationAt("/new")).toBe("new");
    expect(destinationAt("/tasks")).toBe("tasks");
    expect(destinationAt("/artifacts")).toBe("artifacts");
    expect(destinationAt("/schedules")).toBe("schedules");
  });

  /* **`/new` is its own destination now and used to be the Dashboard's.** It
     had no rail icon, so the rail lit Dashboard while the composer was open;
     it has a row of its own, so the row that is lit is the row that was
     pressed. */
  test("the composer is its own destination rather than the Dashboard's", () => {
    expect(destinationAt("/new")).not.toBe("home");
  });

  /* And every schedules route, including one schedule opened and the runs
     page — the rail stays lit on Schedules while any of its routes is open. */
  test("every schedules route is the Schedules destination", () => {
    expect(destinationAt("/schedules")).toBe("schedules");
    expect(destinationAt("/schedules/sch_1")).toBe("schedules");
    expect(destinationAt("/schedules/runs")).toBe("schedules");
  });

  /* **The Dashboard, which has no rail row and is still a surface.** It is
     the organisation row at the top of the rail, and a workspace is read
     while you are in it — so `/` and `/sessions/<id>` answer the same thing
     and no row lights for either. */
  test("the Dashboard and a workspace are the same surface, and no row is it", () => {
    expect(destinationAt("/")).toBe("home");
    expect(destinationAt("/sessions/w_1")).toBe("home");
    expect(DESTINATIONS.map((d) => d.id)).not.toContain(destinationAt("/"));
  });

  /**
   * **A configuration address belongs to the Settings menu, not to the rail.**
   *
   * This asserted sixteen panes onto four panel surfaces — the table that
   * told the rail which icon to light. Settings replaces the rail while it is
   * open, so there is no row to light and `null` is the honest answer; which
   * row of the Settings menu is current is `SettingsRail`'s, through
   * `paneAt`.
   *
   * Asserted rather than deleted: a surface quietly coming back here would
   * mean the rail drawing a mark for a page that has replaced it.
   */
  test("every configuration address is the Settings menu's, including the ones nobody recognises", () => {
    for (const at of ["plugins", "repositories", "machines", "people", "vault", "server", "trackers"]) {
      expect(destinationAt(`/configuration/${at}`)).toBeNull();
    }
    /* An address from an older build, or one somebody typed. `paneAt` still
       falls back to a real pane — `Configuration.tsx` draws it and the menu
       marks it — and the rail is still nobody's. */
    expect(destinationAt("/configuration/nonsense")).toBeNull();
    expect(destinationAt("/configuration")).toBeNull();
    expect(paneAt("/configuration/nonsense")).toBe("repositories");
    expect(paneAt("/configuration/integrations")).toBe("git-hosts");
  });

  /* The screens that are nobody's. Lighting a row for the account screen
     would say you are somewhere you are not. */
  test("and the screens that belong to no surface say so", () => {
    expect(destinationAt("/account")).toBeNull();
    expect(destinationAt("/connect")).toBeNull();
    expect(destinationAt("/setup")).toBeNull();
    expect(destinationAt("/style")).toBeNull();
    /* Updates is a row in the profile menu, and a mark on the avatar above
       it — neither is a rail row. */
    expect(destinationAt("/updates")).toBeNull();
  });
});
