import { describe, expect, test } from "vitest";
import { PANES } from "~/ui/config/panes";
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

  /* **And no Search**, which the owner asked to be left out for now: the row,
     the view and any placeholder are absent rather than hidden. `⌘K` keeps the
     job, from the palette. */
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
 * defect behind this change. `PANES` tells `paneAt` that an address resolves
 * and, since the prefactor, carries the grouping the Settings menu draws —
 * but while the second panel is still the thing doing the drawing, a pane is
 * reachable only if `PANE_HOME` names the panel that lists it. The Vault sat
 * in `PANES` looking indexed while its only way in was a menu row called
 * *Settings*, so removing that row without giving the pane an index would have
 * left the secret store reachable only by typing its address.
 *
 * **This describe is scaffolding with a removal date.** `PANE_HOME` exists to
 * keep the panel's indexes working mid-rewrite and is deleted with the panel;
 * `nav-reachability.test.tsx` is the check that outlives it, because it
 * presses the door rather than reading the table.
 */
describe("every configuration pane is indexed", () => {
  /** Every pane name that has an address, from the index itself. */
  const every = PANES.flatMap((g) => g.items.map((i) => i.at));

  /* The whole point. A pane added to `PANES` with no entry in `PANE_HOME`
     appears in no panel — indistinguishable from a pane nobody finished
     building. */
  test("every pane in the index is listed by a panel", () => {
    expect(every.filter((at) => destinationAt(`/configuration/${at}`) === null)).toEqual([]);
  });

  /* **The paired assertion.** The filter above is also empty if `PANES` is
     empty or its shape changed under this file, so the check would pass while
     reading no panes at all — the same trap `configuration-panes.test.ts`
     guards with its own. */
  test("found the panes it is checking", () => {
    expect(every).toHaveLength(16);
    expect(every).toContain("vault");
  });

  /**
   * **The Vault, named, because it is the one that nearly fell out.**
   *
   * It is the pane with the fewest doors and always has been, so it is the
   * first thing a navigation change strands. `config/organisation.test.ts`
   * holds the other half — that `panesFor` offers a row to get there.
   */
  test("the Vault is listed by the Organisation panel", () => {
    expect(destinationAt("/configuration/vault")).toBe("organisation");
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

  /* ── The second panel's indexes, until it has none ──────────────────────
     Four surfaces no rail row points at. They are what keeps fifteen panes
     indexed between the rail shrinking and the Settings menu existing, and
     they are deleted with `RailPanel`. */
  test("the configuration panes are listed by the panel that holds them", () => {
    expect(destinationAt("/configuration/plugins")).toBe("customize");
    expect(destinationAt("/configuration/roles")).toBe("customize");
    expect(destinationAt("/configuration/agents")).toBe("customize");
    expect(destinationAt("/configuration/agent-teams")).toBe("customize");
    expect(destinationAt("/configuration/repositories")).toBe("repos");
    expect(destinationAt("/configuration/environments")).toBe("repos");
    expect(destinationAt("/configuration/git-hosts")).toBe("repos");
    expect(destinationAt("/configuration/machines")).toBe("machines");
    expect(destinationAt("/configuration/trackers")).toBe("tasks");
    expect(destinationAt("/configuration/people")).toBe("organisation");
    expect(destinationAt("/configuration/teams")).toBe("organisation");
    expect(destinationAt("/configuration/directories")).toBe("organisation");
    expect(destinationAt("/configuration/billing")).toBe("organisation");
    expect(destinationAt("/configuration/usage")).toBe("organisation");
    expect(destinationAt("/configuration/server")).toBe("organisation");
    expect(destinationAt("/configuration/vault")).toBe("organisation");
  });

  /* An address from an older build, or one somebody typed. It resolves the way
     `Configuration.tsx` resolves it — through `paneAt`, which falls back to
     Repositories rather than drawing an empty screen — so the index agrees
     with the pane on screen. */
  test("a pane nobody recognises lands wherever the pane it falls back to is", () => {
    expect(destinationAt("/configuration/nonsense")).toBe("repos");
    expect(destinationAt("/configuration")).toBe("repos");
    expect(destinationAt("/configuration/integrations")).toBe("repos");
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
