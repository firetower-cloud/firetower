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
 * ## Hover previews, and so does focus
 *
 * With the panel collapsed, pointing at a destination floats its panel in
 * without navigating; with it open, pointing does nothing but highlight.
 * Pressing it commits. It is a convenience rather than a load-bearing thing —
 * the rail works without it — but **focus does exactly what hover does**, so
 * nothing in here is reachable by pointer only. 180ms in and 240ms out, with
 * the panel itself cancelling both, so a diagonal path from an icon to a row
 * does not flicker.
 */
import { useEffect, useRef, useState } from "react";
import type { LucideIcon } from "lucide-react";
import { navigate, usePathname } from "~/shims/next-navigation";
import { useFleet, waitingIn, type Backend } from "~/fleet";
import { installedApp } from "~/installed-app";
import { isGlobalMod } from "~/platform";
import { useStart } from "~/start";
import { DESTINATIONS, destinationAt, type Surface } from "~/ui/destinations";
import { usePanel } from "~/ui/panel";
import { OrgControl } from "~/ui/OrgSwitcher";
import { useOrgs } from "~/ui/orgs";
import { Palette } from "~/ui/Palette";
import { ProfileMenu } from "~/ui/ProfileMenu";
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
export type RailKey = { at: "palette" } | { at: "new" } | { at: "panel" } | null;

export function railKey(
  e: { key: string; ctrlKey: boolean; altKey: boolean; metaKey: boolean },
  where: { installed: boolean; inTerminal: () => boolean; path: string },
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
  const k = e.key.toLowerCase();
  if (k === "k") return { at: "palette" };
  if (k === "n") return { at: "new" };
  /* The workbench owns the backslash inside a workspace — there it is the
     inspector rail that collapses, which is the one the width is being argued
     over. */
  if (e.key === "\\" && !where.path.startsWith("/sessions")) return { at: "panel" };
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

  /* Which destination the panel is showing, when it is not the one you are
     in. Null means "the one you are in". */
  const [peek, setPeek] = useState<Surface | null>(null);
  const [pinned, setPinned] = usePanel(path);
  /* ⌘K. It lived in `Palette.tsx` with nothing importing it, no key opening
     it and nothing rendering it — so the tooltip-shaped promise of a palette
     has been in the tree for some time without one existing. */
  const [palette, setPalette] = useState(false);

  /* Hysteresis. One timer, because a pointer leaving an icon and arriving at
     the panel fires both edges and whichever lands last has to win. */
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const hold = () => clearTimeout(timer.current);
  /**
   * Whether pointing at a destination should preview it.
   *
   * | panel | preview |
   * |---|---|
   * | open | **no**, for every destination — the panel is already on screen |
   * | collapsed | **yes**, for every destination, the one you are on included |
   *
   * It used to preview any destination but the active one even with the
   * panel open, so running the pointer down the rail on the way somewhere
   * swapped a panel somebody had chosen to keep open out from under them.
   * Before that it was "anything but the one you are on", which made the
   * active destination the one place a collapsed panel could never be
   * glimpsed — exactly the case somebody with the panel shut is in most of
   * the time. Focus follows the same rule.
   */
  const previews = !pinned;

  const startPeek = (to: Surface) => {
    hold();
    if (!previews) return;
    timer.current = setTimeout(() => setPeek(to), 180);
  };
  const showPeek = (to: Surface) => {
    hold();
    setPeek(previews ? to : null);
  };
  const endPeek = () => {
    hold();
    timer.current = setTimeout(() => setPeek(null), 240);
  };
  useEffect(() => hold, []);

  /* Leaving a destination is leaving its preview. Without this, pressing an
     icon would navigate *and* keep showing the panel of wherever the pointer
     drifted to on the way back. */
  useEffect(() => setPeek(null), [path]);

  /* **Pressing a destination navigates and nothing else.** The panel is
     open or shut because somebody chose it, and that choice persists. What
     a collapsed panel gives up is not the ability to see what is in a
     destination — hovering previews it — only the ability to see it without
     asking. The toggle and `⌘\` are the two things that change the choice. */
  const go = (href: string) => {
    hold();
    setPeek(null);
    navigate(href);
  };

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
        setPeek(null);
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
      else if (act.at === "new") start();
      else {
        setPeek(null);
        setPinned(!pinned);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const showing = peek ?? here ?? "home";
  /* **No panel once the membership behind this organisation has gone.** Its
     reads are refused too, and a list of the organisation you have been
     removed from, beside the surface saying so, is the defect wearing the
     fix's clothes. */
  const revoked = org.chrome.at === "gone";
  const floating = !pinned && !!peek;

  return (
    <>
      <nav
        aria-label="Destinations"
        onMouseLeave={endPeek}
        className="rail relative z-5 flex w-(--rail) shrink-0 flex-col items-center gap-1 pt-0.5 pb-3.5"
      >
        {/* **Above the destinations, and nothing at all with one
            organisation.** The rail is the one piece of chrome both
            renderings of this bundle draw, which is what decides that the
            organisation lives here rather than on the title bar. See
            `~/ui/OrgSwitcher`. */}
        <OrgControl />

        {DESTINATIONS.map((d) => (
          <RailButton
            key={d.id}
            icon={d.icon}
            label={d.label}
            on={d.id === here}
            peeked={peek === d.id && previews}
            onPick={() => go(d.href)}
            onPoint={() => startPeek(d.id)}
            onFocus={() => showPeek(d.id)}
          />
        ))}

        {/* Nothing sits at the foot of the rail but the avatar, so the spacer
            is unconditional again. It was skipped while Organisation was a
            destination drawn with `mt-auto`, which took the room first. */}
        <span className="flex-1" />

        <ProfileMenu backend={backend} waitingElsewhere={elsewhere} onSwitch={onSwitch} onForgot={onForgot} />
      </nav>

      <Palette open={palette} onClose={() => setPalette(false)} />

      {(pinned || floating) && !revoked && (
        <RailPanel
          at={showing}
          floating={floating}
          stale={backend.reach === "unreachable"}
          /* **Both directions, because the panel's head draws both.** It used
             to be given only the collapse — the way back was the title bar's
             toggle, and a browser has no title bar. Pinning from a preview
             clears the peek for the same reason collapsing does: a pinned
             panel is the destination you are *in*, and leaving the peek set
             would snap it over the moment the pointer left. */
          pin={{
            pinned,
            set: (next) => {
              setPeek(null);
              setPinned(next);
            },
          }}
          onEnter={hold}
          onLeave={endPeek}
        />
      )}
    </>
  );
}

/**
 * One destination.
 *
 * The icon is drawn heavier than an icon inside a list — 1.8, and 2 when it is
 * the one you are on — because a rail icon is read before it is clicked and
 * there is no label under it to help. That is why these do not go through
 * `Icon`, which exists to stop exactly this kind of per-site weight: the rule
 * it enforces is right, and this is the one surface that argues with it.
 *
 * **The title is the label and nothing else.** It used to append a keycap when
 * the window was listening for one; there are no number keys now, so the
 * tooltip has one thing to say. `STYLE.md`'s fifth rule is that the window says
 * what it can do, and a keycap for a key nothing binds is that rule inverted.
 */
function RailButton({
  icon: Glyph,
  label,
  on,
  peeked,
  onPick,
  onPoint,
  onFocus,
}: {
  icon: LucideIcon;
  label: string;
  on: boolean;
  peeked: boolean;
  onPick: () => void;
  onPoint: () => void;
  onFocus: () => void;
}) {
  return (
    <button
      onClick={onPick}
      onMouseEnter={onPoint}
      onFocus={onFocus}
      aria-current={on ? "page" : undefined}
      aria-label={label}
      title={label}
      data-peek={peeked}
      className="rbtn"
    >
      {/* **No dot can appear on a destination**, in any state. The one mark
          the rail ever carried — *a newer build is out* — is on the avatar
          now, beside the menu row that says which version.
          
          That includes a schedule waiting to be approved. A proposal is
          announced where a held skill's is: a *Waiting for you* section in
          the panel that destination owns, and nothing above it. */}
      <Glyph size={20} strokeWidth={on ? 2 : 1.8} aria-hidden />
    </button>
  );
}
