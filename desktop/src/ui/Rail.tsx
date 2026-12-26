/**
 * The rail, and the panel it still opens.
 *
 * **Where you can go**, as a short list of named rows. `RailPanel` is the other
 * half — **what is in the place you are pointing at** — and it is being taken
 * apart: its indexes move into the rail and into the Settings page, and the
 * panel itself goes with the last of them.
 *
 * Four destinations. `destinations.ts` carries the argument for which four and
 * for the four that left.
 *
 * ## There are no number keys and no keycaps
 *
 * `⌘1`–`⌘8` are gone — deleted rather than renumbered, which is the whole of
 * the decision and is argued in `destinations.ts`. Nothing in this file binds a
 * digit, so there is nothing for a keycap to advertise and nothing for the
 * rail's tooltips to promise.
 *
 * That also retires an old asymmetry this file used to explain at length:
 * Chrome delivers `⌘1`–`⌘8` to a page and Safari never does, so the numbers
 * were a window-only affordance whose keycaps had to be withheld in a browser.
 * With no numbers there is no half-kept promise to manage. `~/installed-app`.
 *
 * What is left on the keyboard is the keys that name an act rather than a
 * position: `⌘K` opens the palette, `⌘N` starts a workspace, `⌘\` toggles the
 * panel for as long as there is one to toggle.
 *
 * ## It is always open, and it is the panel's width
 *
 * There is no 50px icon-only state and no hover-to-reveal. The rail was a
 * 50px column of icons that floated a second 252px panel in when you pointed
 * at it, and the owner's complaint was the pair: two surfaces, one of which
 * appeared under the pointer, where one straightforward menu would do.
 *
 * So the rail takes `--panel`'s width — `--rail` is that value now, from one
 * declaration, so the two cannot drift apart while the panel is still being
 * taken apart — and every row is an icon **and** a name. That is the whole of
 * what the previous width bought: labels were withheld because 50px could not
 * hold them, and the tooltip was the only place a destination said what it
 * was.
 *
 * **At every width.** No breakpoint collapses it, hides it or turns it back
 * into icons. A rail that is sometimes a different control is the thing being
 * removed, not a smaller version of it.
 *
 * ## The organisation is named at the top and switched at the foot
 *
 * `OrgControl` did both from one 34px square. The organisation row at the top
 * names where you are and opens the Dashboard; *Switch organisation* is a row
 * in the gear's menu at the foot, beside *Switch Firetower*. `OrgSwitcher`
 * carries that argument, and `ProfileMenu` carries the two menus.
 *
 * ## The second panel stopped being collapsible, and that is forced
 *
 * The panel had three ways to shut and **one way back for a pointer**:
 * hovering a rail icon floated it in as a preview, and the glyph on that
 * preview's head pinned it. Retiring hover retires that route — and the
 * window's title bar, which held the other one, draws nothing at all in a
 * browser. A control that shuts a surface with no way to reopen it is a
 * one-way door, and the surface behind this one is the only index fifteen
 * configuration panes have until the Settings page exists.
 *
 * So the panel is drawn whenever there is something to draw. The head's
 * toggle, the title bar's toggle and `⌘\` go with the state they were three
 * doors to. They were controls over scaffolding: the panel is deleted with
 * its indexes, and `⌘\` inside a workspace is the workbench's and is
 * untouched.
 */
import { Fragment, useEffect, useState } from "react";
import { FileClock, type LucideIcon } from "lucide-react";
import { navigate, usePathname } from "~/shims/next-navigation";
import { useFleet, waitingIn, type Backend } from "~/fleet";
import { installedApp } from "~/installed-app";
import { isGlobalMod } from "~/platform";
import { useStart } from "~/start";
import { DESTINATIONS, destinationAt, type Surface } from "~/ui/destinations";
import { OrgRow } from "~/ui/OrgSwitcher";
import { useOrgs } from "~/ui/orgs";
import { Palette } from "~/ui/Palette";
import { RailFoot } from "~/ui/ProfileMenu";
import { SettingsHead, SettingsPanes } from "~/ui/SettingsRail";
import { RailProjects } from "~/ui/RailProjects";
import { RailPanel } from "~/ui/RailPanel";

/**
 * What a keystroke means to the window, or nothing.
 *
 * **Pure and exported, because the gate it carries is otherwise inside a
 * `useEffect`** — which `renderToStaticMarkup` cannot reach, so until this
 * existed the rail's keyboard had no test at all, in either client.
 * `Inspector.tsx`'s `tabsFor` and `shownTab` set the precedent for a
 * component exporting the rule it is drawn from; `installed-only.test.tsx`
 * asserts every key below on both sides of the shell question.
 *
 * It is a transcription of the handler it came from and nothing more. The
 * caller does the `preventDefault`, once, for whatever this claims — which is
 * exactly the branches that used to call it themselves, and for a keystroke
 * this returns `null` for nothing is prevented, as before.
 *
 * **Nothing at all on a served page.** Each of these is still a control
 * somewhere a pointer can reach — the panel's two glyphs, the New workspace
 * row — so withholding the chord in a browser costs nobody an ability. See
 * `~/installed-app`.
 *
 * **`{ at: "go" }` has gone with the number keys.** It was the one variant
 * that carried an address, and the only thing that produced one was matching a
 * digit against `DESTINATIONS`. The icons call `go()` directly and always did;
 * what has been removed is the keyboard's way of reaching it, not the rail's.
 *
 * `inTerminal` is a function rather than a boolean, deliberately: it walks the
 * focused element's ancestors, and this runs on every keystroke anywhere in
 * the app. The cheap tests go first and that walk happens only for a chord
 * this would otherwise claim — which is the order `Chat.tsx` and
 * `ArtifactTab.tsx` already read it in.
 */
export type RailKey = { at: "palette" } | { at: "new" } | null;

export function railKey(
  e: { key: string; ctrlKey: boolean; altKey: boolean; metaKey: boolean },
  /** `path` is kept on the shape the handler passes; nothing left here reads
   *  it, because the one key that was path-sensitive was `⌘\`. */
  where: { installed: boolean; inTerminal: () => boolean; path?: string },
): RailKey {
  if (!where.installed) return null;
  /* The *global* modifier only. ⌃ is the inspector's inside a workspace, and
     `e.metaKey || e.ctrlKey` would take it here first. */
  if (!isGlobalMod(e)) return null;
  /* A focused terminal owns the keyboard, exactly as the workbench's own
     handler has it. Everything here is a window-level gesture, so none of it
     is the one exception. */
  if (where.inTerminal()) return null;

  /* **⌘, is not bound, and that is deliberate.** It survived the rail's
     Settings door on the argument that a window-level gesture belongs to the
     window rather than to the menu listing it. Settings is a place again —
     its own page with its own sixteen-row menu — and binding a key to it
     would be a fourth way in beside the gear, the palette and the address,
     none of which anybody asked for. */
  /* **Inside the terminal ⌘K clears the buffer**, which is shipped behaviour
     and stays — the guard above has already returned by then, and `Shell.tsx`
     stops the key reaching here at all. Everywhere else it opens the palette. */
  /* **`⌘\` is not the rail's any more.** It toggled the second panel, and the
     panel has no collapsed state to toggle into — see the note at the top of
     this file. Inside a workspace the backslash was always the workbench's,
     collapsing the inspector, and that is unchanged: `workbenchKey` claims it
     there and this never did. */
  const k = e.key.toLowerCase();
  if (k === "k") return { at: "palette" };
  if (k === "n") return { at: "new" };
  return null;
}

export function Rail({ backend, onSwitch, onForgot }: { backend: Backend; onSwitch: (serverId: string) => void; onForgot: () => void }) {
  const path = usePathname();
  const here = destinationAt(path);
  const start = useStart();
  const fleet = useFleet();
  const org = useOrgs();
  /* One ember dot on the avatar, meaning *waiting somewhere you are not*. It
     is the whole of what the "all servers" scope and the Fleet screen used to
     do inside the window; the dock badge and the island still carry the
     machine-wide count. */
  const elsewhere = fleet.some((f) => f.backend.id !== backend.id && f.backend.reach === "live" && waitingIn(f.sessions) > 0);

  /* ⌘K. It lived in `Palette.tsx` with nothing importing it, no key opening
     it and nothing rendering it — so the tooltip-shaped promise of a palette
     has been in the tree for some time without one existing. */
  const [palette, setPalette] = useState(false);

  /* **Pressing a row navigates, and that is all pointing at one does now.**
     The hysteresis timer, the peek state and the floating preview have gone
     with the collapsed rail: there is nothing to reveal, so there is nothing
     for a pointer to reveal it with. */
  const go = (href: string) => navigate(href);

  /* The panel's find glyph opens the same palette the key does. An event
     rather than a prop: the panel is three components down and nothing else
     between here and there has any business knowing about ⌘K. */
  useEffect(() => {
    const open = () => setPalette(true);
    window.addEventListener("firetower:palette", open);
    return () => window.removeEventListener("firetower:palette", open);
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setPalette(false);
        return;
      }
      /* **Escape is above the rule, deliberately.** It is not a chord and it
         is not the window's to withhold: the palette is still openable from
         the panel's Search glyph on a served page, and a thing you can open
         has to be closable. Everything else is `railKey`'s. */
      const act = railKey(e, {
        installed: installedApp(),
        inTerminal: () => !!(document.activeElement as HTMLElement | null)?.closest(".xterm"),
        path,
      });
      if (!act) return;
      e.preventDefault();
      if (act.at === "palette") setPalette((o) => !o);
      else start();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  /* `home` is the Dashboard, the composer and a workspace, and none of the
     three has a panel. `new` answers `new`, which has none either — the rail
     above is what either address is read through now. */
  const showing = here ?? "home";
  /* **No panel once the membership behind this organisation has gone.** Its
     reads are refused too, and a list of the organisation you have been
     removed from, beside the surface saying so, is the defect wearing the
     fix's clothes. */
  const revoked = org.chrome.at === "gone";

  /* **Settings replaces the rail with its own menu.** The owner asked for one
     menu rather than two, so while a configuration address is open the four
     destinations and the workspace tree are not drawn and the second panel is
     not either — the Settings menu *is* the index those surfaces were
     offering. What does not change is the foot: who you are and the gear, in
     the same place, so the two surfaces differ in their middle and nowhere
     else. `~/ui/SettingsRail`. */
  const settings = path.startsWith("/configuration");

  return (
    <>
      <nav
        /* **Firetower, not *Destinations*.** The rail holds more than the four
           places: the organisation above them, the workspaces below, and two
           menus at the foot. Naming it for one of its parts is what an
           icon-only column could get away with. */
        aria-label={settings ? "Settings" : "Firetower"}
        data-testid={settings ? "settings-menu" : "nav-rail"}
        className="rail relative z-5 flex w-(--rail) shrink-0 flex-col px-2 pt-0.5 pb-3.5"
      >
        {settings ? (
          <SettingsHead />
        ) : (
          /* **The organisation, and the Dashboard behind it.** The rail is the
             one piece of chrome both renderings of this bundle draw, which is
             what decides that the organisation lives here rather than on the
             title bar. It is the only door to `/`: the Dashboard has no row of
             its own, because a second row underneath saying *Dashboard* would
             be the same door drawn twice. See `~/ui/OrgSwitcher`. */
          <OrgRow />
        )}

        <div className="scroll-slim min-h-0 flex-1 overflow-y-auto pt-2">
          {settings ? (
            <SettingsPanes path={path} />
          ) : (
            <>
              <div className="flex flex-col gap-px">
                {DESTINATIONS.map((d) => (
                  <Fragment key={d.id}>
                    <RailRow
                      id={d.id}
                      icon={d.icon}
                      label={d.label}
                      on={d.id === here}
                      onPick={() => go(d.href)}
                    />
                    {/* **Schedules' own sub-page, under the item that owns
                        it.** `/schedules/runs` is not a configuration pane, so
                        it is not in the Settings menu; it is one indent in,
                        the same indent a project gives its workspaces, so one
                        rule reads two ways. It was a row in the second panel,
                        which is where it would have been orphaned. */}
                    {d.id === "schedules" && (
                      <div className="pkids" data-testid="nav-schedules-children">
                        <RailRow
                          id="schedules-runs"
                          icon={FileClock}
                          label="Runs"
                          on={path.startsWith("/schedules/runs")}
                          onPick={() => go("/schedules/runs")}
                        />
                      </div>
                    )}
                  </Fragment>
                ))}
              </div>

              {/* The projects, and the workspaces in them. Half of what the
                  second panel was; `~/ui/RailProjects` carries the argument
                  for the grouping that was given up with it. */}
              {!revoked && <RailProjects stale={backend.reach === "unreachable"} />}
            </>
          )}
        </div>

        {/* Who you are, and the overflow beside you. `~/ui/ProfileMenu` holds
            what is in each of the two menus and why the division falls where
            it does. */}
        <RailFoot backend={backend} waitingElsewhere={elsewhere} onSwitch={onSwitch} onForgot={onForgot} />
      </nav>

      <Palette open={palette} onClose={() => setPalette(false)} />

      {/* **The second panel, while it still has indexes to carry.** Not in a
          workspace: the sheet there is a conversation and the room belongs to
          it, which is the one thing the panel's per-path answer was ever
          really saying. And nothing once the membership behind this
          organisation has gone — its reads are refused too, and a list of the
          organisation you were removed from, beside the surface saying so, is
          the defect wearing the fix's clothes. */}
      {/* **What is left of the second panel.** Tasks, Artifacts and Schedules
          still have indexes in it; the Dashboard's went into the rail above
          and the configuration panes went into the Settings menu, so neither
          `/` nor a `/configuration` address draws one. It goes entirely with
          those three. */}
      {!settings && showing !== "home" && showing !== "new" && !path.startsWith("/sessions") && !revoked && (
        <RailPanel at={showing} stale={backend.reach === "unreachable"} />
      )}
    </>
  );
}

/**
 * One destination: an icon and its name.
 *
 * `.prow` — the row shape the panel, the menus and the Settings index all use,
 * at 36px with a 9px gap. The rail used to draw `.rbtn`, a 34px square holding
 * a 20px glyph at a heavier stroke, on the argument that a rail icon with no
 * label under it is read before it is clicked and needs the help. There is a
 * label now, so the icon sits at the weight every other icon in the product
 * sits at and the row is the shape every other row is.
 *
 * `aria-label` as well as the visible name, because the two are the same
 * string and nothing should have to infer that from the text node.
 */
function RailRow({
  id,
  icon: Glyph,
  label,
  on,
  onPick,
}: {
  id: string;
  icon: LucideIcon;
  label: string;
  on: boolean;
  onPick: () => void;
}) {
  return (
    <button
      onClick={onPick}
      data-testid={`nav-${id}`}
      aria-current={on ? true : undefined}
      aria-label={label}
      title={label}
      className="prow"
    >
      <span className="ic">
        <Glyph size={17} strokeWidth={1.6} aria-hidden />
      </span>
      <span className="nm">{label}</span>
    </button>
  );
}
