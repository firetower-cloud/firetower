import { describe, expect, test } from "vitest";
import { PANES } from "~/ui/config/panes";
import { DESTINATIONS, destinationAt } from "./destinations";

describe("the rail's own shape", () => {
  /* Eight, and nothing under them. Settings and Updates used to be two doors
     below a rule, keyless because they were doors rather than destinations;
     they are rows in the profile menu now and nothing else. */
  test("eight destinations, each on its own number", () => {
    expect(DESTINATIONS).toHaveLength(8);
    expect(DESTINATIONS.map((d) => d.key)).toEqual(["1", "2", "3", "4", "5", "6", "7", "8"]);
  });

  /**
   * **The order, written down, because it is the keyboard's.**
   *
   * Schedules sits after Customize: the rail reads as what is happening and
   * then what is set up, and a schedule is closer to a thing you set up than
   * to a machine. It shipped appended at `⌘7` first, on the argument that
   * these numbers do not move; it was moved once both arrangements had been
   * seen, and Repositories and Machines went down one with it.
   *
   * What this test is for has not changed — a destination slipped into the
   * middle moves everybody's keys, so moving one is a deliberate act that
   * includes editing this list.
   */
  test("the rail is in the order the keyboard is", () => {
    expect(DESTINATIONS.map((d) => [d.id, d.key])).toEqual([
      ["home", "1"],
      ["tasks", "2"],
      ["artifacts", "3"],
      ["customize", "4"],
      ["schedules", "5"],
      ["repos", "6"],
      ["machines", "7"],
      ["organisation", "8"],
    ]);
  });

  /**
   * **Organisation was appended, and that is the whole point of it.**
   *
   * Schedules was inserted at `⌘5` and moved two destinations down with it —
   * a cost `destinations.ts` records as paid once, deliberately. Paying it
   * again two releases later is what makes a numbered rail something people
   * stop learning, so this pins the seven that were already here to the
   * numbers they already had, independently of the list above.
   */
  test("appending the eighth renumbered none of the seven", () => {
    const keys = Object.fromEntries(DESTINATIONS.map((d) => [d.id, d.key]));
    expect(keys.home).toBe("1");
    expect(keys.tasks).toBe("2");
    expect(keys.artifacts).toBe("3");
    expect(keys.customize).toBe("4");
    expect(keys.schedules).toBe("5");
    expect(keys.repos).toBe("6");
    expect(keys.machines).toBe("7");
  });

  /* What the keyless doors used to prove, from the other side: a place in the
     rail now always has a number, which is what stops a seventh keyless icon
     being added back without the argument being had again. */
  test("nothing in the rail is keyless, and nothing in it is Settings or Updates", () => {
    expect(DESTINATIONS.every((d) => !!d.key)).toBe(true);
    expect(DESTINATIONS.map((d) => d.id)).not.toContain("settings");
    expect(DESTINATIONS.map((d) => d.id)).not.toContain("updates");
  });
});

/**
 * **Every pane has a destination, and that is the whole invariant now.**
 *
 * There used to be two tables: a pane belonged either to a destination
 * (`PANE_HOME`, read through `destinationAt`) or to Settings' own list in
 * `config/panes.ts`, and this file checked it was in exactly one. Settings
 * has gone — the profile-menu row, the `⌘,` binding and the palette command
 * with it — so there is one table, and the check gets *stronger* rather than
 * weaker: a pane in no table is a pane nothing can reach.
 *
 * **Being in `PANES` was never what made a pane reachable**, which is the
 * defect behind this change. Nothing renders `PANES`; it tells `paneAt` that
 * an address resolves and nothing more. The Vault sat in it looking indexed
 * while its only way in was a menu row called *Settings*, so removing that
 * row without giving the pane a destination would have left the secret store
 * reachable only by typing its address.
 */
describe("every configuration pane is reachable", () => {
  /** Every pane name that has an address, from the index itself. */
  const every = PANES.flatMap((g) => g.items.map((i) => i.at));

  /* The whole point. A pane added to `PANES` with no entry in `PANE_HOME`
     lights no rail icon and appears in no panel — indistinguishable from a
     pane nobody finished building. */
  test("every pane in the index is owned by a destination", () => {
    expect(every.filter((at) => destinationAt(`/configuration/${at}`) === null)).toEqual([]);
  });

  /* **The paired assertion.** The filter above is also empty if `PANES` is
     empty or its shape changed under this file, so the check would pass while
     reading no panes at all — the same trap `configuration-panes.test.ts`
     guards with its own. */
  test("found the panes it is checking", () => {
    expect(every.length).toBeGreaterThan(10);
    expect(every).toContain("vault");
  });

  /**
   * **The Vault, named, because it is the one that nearly fell out.**
   *
   * `SETTINGS_HOME` — the profile menu's row, `⌘,` and the palette's command,
   * all three pointed at it — was the only navigation to `/configuration/vault`
   * anywhere in the client. It answered `null` here while that was true, which
   * was right then: the rail cannot point at a row in a menu. Now the menu row
   * has gone, so it has to light something, and `panesFor` has to offer a row
   * to get there. `config/organisation.test.ts` holds that second half.
   */
  test("the Vault is the Organisation destination's", () => {
    expect(destinationAt("/configuration/vault")).toBe("organisation");
  });
});

describe("which destination a path is in", () => {
  test("the first three, from their own addresses", () => {
    expect(destinationAt("/")).toBe("home");
    expect(destinationAt("/tasks")).toBe("tasks");
    expect(destinationAt("/artifacts")).toBe("artifacts");
  });

  /* And the seventh, including one schedule opened — the rail stays lit on
     Schedules while any of its routes is open, the way it stays lit on
     Customize while you read one skill. */
  test("every schedules route is the Schedules destination", () => {
    expect(destinationAt("/schedules")).toBe("schedules");
    expect(destinationAt("/schedules/sch_1")).toBe("schedules");
    expect(destinationAt("/schedules/runs")).toBe("schedules");
  });

  /* A detail screen keeps its destination's rail mark: you are still in
     Dashboard when you are reading one workspace, and still in Customize when
     you are reading one skill. */
  test("a workspace is still the Dashboard", () => {
    expect(destinationAt("/sessions/w_1")).toBe("home");
    expect(destinationAt("/new")).toBe("home");
  });

  /* The twelve configuration panes used to be one screen behind one rail
     entry. Every one of them belongs to the destination it is about now —
     the Vault was the last holdout, and the describe above checks that there
     is no holdout left. */
  test("every configuration pane a destination owns", () => {
    expect(destinationAt("/configuration/plugins")).toBe("customize");
    expect(destinationAt("/configuration/roles")).toBe("customize");
    expect(destinationAt("/configuration/agents")).toBe("customize");
    expect(destinationAt("/configuration/repositories")).toBe("repos");
    expect(destinationAt("/configuration/git-hosts")).toBe("repos");
    expect(destinationAt("/configuration/machines")).toBe("machines");
    expect(destinationAt("/configuration/trackers")).toBe("tasks");
  });

  /**
   * **The three that moved, and the rail lights for all three.**
   *
   * They answered `null` while they were Settings' — which was right then, and
   * is the thing that changed. A member pressing `⌘8` has to land on a
   * destination that is lit, on a pane that is populated; a rail that marks
   * nothing while People is on screen would say the pane belongs to nobody.
   */
  test("People, Teams and Directories are the Organisation destination", () => {
    expect(destinationAt("/configuration/people")).toBe("organisation");
    expect(destinationAt("/configuration/teams")).toBe("organisation");
    expect(destinationAt("/configuration/directories")).toBe("organisation");
  });

  /**
   * **And so is the deployment pane, for everybody who reaches the address.**
   *
   * Which destination owns a pane and whether a pane is *listed* are two
   * questions with two answers: this table says the first, and
   * `config/organisation.ts`'s `panesFor` says the second. The rail has to
   * light the same icon either way — somebody who typed an address that used
   * to be Settings' gets a destination that makes sense, and what they are
   * drawn is `Configuration.tsx`'s business.
   */
  test("the deployment pane is the Organisation destination too", () => {
    expect(destinationAt("/configuration/server")).toBe("organisation");
  });

  /* **And the Vault lights Organisation, which it did not used to.** The
     argument for marking nothing was that it was reached from the profile
     menu and the rail cannot point at a row in a menu. That row has gone, so
     marking nothing would now leave the pane with no index at all — which is
     the complaint this change answers, not a property to preserve. */
  test("the Vault lights the destination that owns it", () => {
    expect(destinationAt("/configuration/vault")).toBe("organisation");
  });

  /* An address from an older build, or one somebody typed. It resolves the way
     `Configuration.tsx` resolves it — through `paneAt`, which falls back to
     Repositories rather than drawing an empty screen — so the mark agrees with
     the pane on screen. It used to answer "settings" for both of these while
     the page drew Repositories. */
  test("a pane nobody recognises lights whoever owns the pane it falls back to", () => {
    expect(destinationAt("/configuration/nonsense")).toBe("repos");
    expect(destinationAt("/configuration")).toBe("repos");
    expect(destinationAt("/configuration/integrations")).toBe("repos");
  });

  /* The screens that are nobody's. Lighting the Dashboard for the account
     screen would say you are somewhere you are not. */
  test("and the screens that belong to no destination say so", () => {
    expect(destinationAt("/account")).toBeNull();
    expect(destinationAt("/connect")).toBeNull();
    expect(destinationAt("/setup")).toBeNull();
    expect(destinationAt("/style")).toBeNull();
    /* Updates joined them when its door went. It is a row in the profile
       menu, and a mark on the avatar above it — neither is a rail icon. */
    expect(destinationAt("/updates")).toBeNull();
  });
});
