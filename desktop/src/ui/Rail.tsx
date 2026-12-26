/**
 * The rail. One menu, always open, and the only navigation there is.
 *
 * **It was two surfaces.** A 50px column of icons, and a second 252px panel
 * beside it that appeared on hover or on a toggle and carried both
 * sub-navigation and every page index. The owner found the pair overwhelming
 * and asked for one straightforward always-open menu, closer to Claude Code,
 * with everything reachable without a second surface. This is that menu, and
 * the second panel is gone: its configuration indexes are the Settings page's,
 * and its workspace tree is in here.
 *
 * The organisation at the top with the Dashboard behind it, five destinations,
 * the projects and their workspaces, and two menus at the foot.
 * `destinations.ts` carries the argument for which five and for the four that
 * left.
 *
 * **`/schedules/runs` is not one of them, and it was.** It was a row here, one
 * indent under Schedules, and the owner rejected it on sight: one Schedules
 * entry in the menu, with runs inside the Schedules page. So the door is the
 * `Faces` control on `~/ui/schedules/SchedulesPage` rather than a row in this
 * file, and the address is unchanged — a deep link to it still resolves, and
 * the control is where pressing it lands you.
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
 * ## And there is no palette either
 *
 * `⌘K` opened one. The owner's answer when told it had become undiscoverable
 * — the second panel's *Find anything* glyph was its only pointer door, and
 * Search is deliberately out of the rail — was the one he gave the number
 * keys: remove it. So the chord is unbound and `Palette.tsx` is deleted.
 *
 * **In a browser this removes something already unreachable.** `railKey`
 * returns null for every chord on a served page, and the glyph went with the
 * panel in T2 — so a tab has had no way to open it since. The removal is the
 * installed client's.
 *
 * Nothing it reached is lost. Every destination, the Dashboard, the projects
 * and Settings are rows in this rail; Updates, Account, the style guide, the
 * two switchers and *Connect a Firetower…* are rows in the two menus at its
 * foot. QA drove each one and compared the landing address.
 *
 * **`⌘N` is the last chord this file claims**, and it starts a workspace —
 * an act rather than a position, which is the only kind that survived.
 *
 * ## It is always open, and it is the panel's width
 *
 * There is no 50px icon-only state and no hover-to-reveal. The rail was a
 * 50px column of icons that floated a second 252px panel in when you pointed
 * at it, and the owner's complaint was the pair: two surfaces, one of which
 * appeared under the pointer, where one straightforward menu would do.
 *
 * The rail takes `--panel`'s width — one declaration, and `--panel` outlives
 * the panel it was named for — and every row is an icon **and** a name. That
 * is the whole of what the previous width bought: labels were withheld
 * because 50px could not hold them, and the tooltip was the only place a
 * destination said what it was.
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
 * ## There is nothing to collapse, and so nothing collapses it
 *
 * The second panel could be shut three ways — its own head, the window's
 * title bar and `⌘\` — and reopened by one: hovering a rail icon floated it
 * in as a preview. Retiring hover retired the only pointer route back, so the
 * collapse and its three controls went with it, and now the panel has gone
 * too. `⌘\` inside a workspace is the workbench's, collapsing the inspector,
 * and is untouched.
 */
import { Fragment, useEffect, useState, type ReactNode } from "react";
import { Plus, type LucideIcon } from "lucide-react";
import { IconButton } from "~/components/ui";
import { navigate, usePathname } from "~/shims/next-navigation";
import { useFleet, waitingIn, type Backend } from "~/fleet";
import { installedApp } from "~/installed-app";
import { isGlobalMod } from "~/platform";
import { useStart } from "~/start";
import { DESTINATIONS, destinationAt, type Surface } from "~/ui/destinations";
import { OrgRow } from "~/ui/OrgSwitcher";
import { useOrgs } from "~/ui/orgs";
import { RailFoot } from "~/ui/ProfileMenu";
import { SettingsHead, SettingsPanes } from "~/ui/SettingsRail";
import { COPY } from "~/ui/projects/copy";
import { RailProjects } from "~/ui/RailProjects";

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
export type RailKey = { at: "new" } | null;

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
     would be a third way in beside the gear and the address, which nobody
     asked for. */
  /* **`⌘\` is not the rail's any more.** It toggled the second panel, and the
     panel has no collapsed state to toggle into. Inside a workspace the
     backslash was always the workbench's, collapsing the inspector, and that
     is unchanged: `workbenchKey` claims it there and this never did. */
  /* **`⌘K` is nobody's at the window level now.** It opened the palette, and
     the palette has gone — see the note at the top of this file. Inside the
     terminal it still clears the buffer, which is shipped behaviour and
     untouched: `Shell.tsx` claims it before the key reaches here at all, and
     the terminal guard above has already returned by then. */
  if (e.key.toLowerCase() === "n") return { at: "new" };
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

  /* **Pressing a row navigates, and that is all pointing at one does now.**
     The hysteresis timer, the peek state and the floating preview have gone
     with the collapsed rail: there is nothing to reveal, so there is nothing
     for a pointer to reveal it with. */
  const go = (href: string) => navigate(href);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      /* **Escape was handled above the rule and is not any more.** It closed
         the palette, which is the one thing in this file that could be open.
         Nothing here opens, so swallowing Escape would be taking a key from
         whatever is on screen. */
      const act = railKey(e, {
        installed: installedApp(),
        inTerminal: () => !!(document.activeElement as HTMLElement | null)?.closest(".xterm"),
        path,
      });
      if (!act) return;
      e.preventDefault();
      start();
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
                      /* **The one row that offers something as well as going
                         somewhere.** Projects heads the tree drawn below it,
                         and making the first one was the band's `+`; the band
                         is gone, so the `+` is here. Quiet until the row is
                         pointed at or holds focus — `.prowpair .hov` — because
                         a control only a pointer can find is the second
                         panel's mistake, and that panel was deleted for it. */
                      after={
                        d.id === "projects" && (
                          <IconButton
                            of={Plus}
                            label={COPY.rail.create}
                            onClick={() => go("/projects/new")}
                            testId="nav-projects-new"
                            className="hov"
                          />
                        )
                      }
                    />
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

      {/* **The second panel, while it still has indexes to carry.** Not in a
          workspace: the sheet there is a conversation and the room belongs to
          it, which is the one thing the panel's per-path answer was ever
          really saying. And nothing once the membership behind this
          organisation has gone — its reads are refused too, and a list of the
          organisation you were removed from, beside the surface saying so, is
          the defect wearing the fix's clothes. */}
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
 *
 * **`after` is a second target on the same line**, which only Projects has: a
 * `+` that makes one rather than going to the list of them. A button inside a
 * button is not a thing, so the pair is a flex line with the row taking the
 * width — the shape `.pgroup` already uses for a project head's two targets,
 * said once more here rather than drawn a second way.
 */
function RailRow({
  id,
  icon: Glyph,
  label,
  on,
  onPick,
  after,
}: {
  id: string;
  icon: LucideIcon;
  label: string;
  on: boolean;
  onPick: () => void;
  after?: ReactNode;
}) {
  const row = (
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
  if (!after) return row;
  return (
    <div className="prowpair">
      {row}
      {after}
    </div>
  );
}
