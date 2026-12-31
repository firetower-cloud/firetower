/**
 * The Settings page's own menu, which replaces the rail while you are in it.
 *
 * **Not the gear's menu.** `ProfileMenu.tsx`'s `SettingsMenu` is the five-row
 * popover that hangs off the gear at the foot of the rail and is `data-testid`
 * `nav-settings-menu`; this is the sixteen-row index the Settings page is read
 * through, and it is `settings-menu`. One of them is a door and the other is
 * the room.
 *
 * ## Sixteen rows, flat, and every one of them is `PANES`'s own
 *
 * No second level and no hover. The labels and the group headings are read
 * from `config/panes.ts` rather than written here, which is the whole of
 * technical decision 2: **the menu is the rendering of the index**, so a pane
 * that resolves has a row by construction and the two cannot drift. That is
 * not a tidiness argument — `panes.ts` records the bug it already cost. The
 * Vault sat in the index looking reachable while the only door to it was a
 * menu row called *Settings*, and when Settings emptied out the Vault had no
 * index at all.
 *
 * **Two rows are conditional, and they are mirror images.** Billing is a cloud
 * administrator's and This Firetower is a self-hosted administrator's, so no
 * one person ever sees all sixteen. `config/organisation.ts`'s `settingsFor`
 * holds both gates and this draws whatever it answers; a group left with no
 * rows is not drawn, because a heading over nothing is a greyed row one level
 * up.
 *
 * ## It replaces the rail rather than sitting beside it
 *
 * The owner asked for one menu, not two. So while a `/configuration` address
 * is open the rail's five destinations and the workspace tree are not drawn —
 * the way back is the one control at the top of this, and the organisation's
 * own row is what it goes back to. The foot is the same foot: who you are and
 * the gear, in the same place, so the two surfaces differ in their middle and
 * nowhere else.
 *
 * ## The glyphs are here and the labels are not
 *
 * A label is what a person reads and what a route resolves to, so it belongs
 * with the index. A glyph is this menu's drawing of it. `GLYPH` is checked
 * against `PANES` by test rather than typed as total, because a `Record<string,
 * …>` over a non-literal cannot be: what fails is a pane with no icon, named.
 */
import type { LucideIcon } from "lucide-react";
import {
  Blocks,
  ChartNoAxesColumn,
  ChevronLeft,
  CreditCard,
  FolderGit2,
  FolderOpen,
  GitBranch,
  KeyRound,
  Layers,
  Mic,
  Network,
  Puzzle,
  Server,
  Settings2,
  UserRound,
  UsersRound,
} from "lucide-react";
import { Icon } from "~/components/ui";
import { useMe } from "~/api/generated/auth/auth";
import { navigate } from "~/shims/next-navigation";
import { deploymentMode, settingsFor } from "~/ui/config/organisation";
import { paneAt } from "~/ui/config/panes";

/** One glyph per pane, by the pane's own name. */
export const GLYPH: Record<string, LucideIcon> = {
  repositories: FolderGit2,
  environments: Layers,
  "git-hosts": GitBranch,
  machines: Server,
  agents: Blocks,
  /* `roles` on the wire and *Profiles* to the person — see `panes.ts`. The
     glyph is the one the pane itself draws on every row. */
  roles: UsersRound,
  "agent-teams": Network,
  plugins: Puzzle,
  people: UserRound,
  teams: UsersRound,
  directories: FolderOpen,
  /* A card, which is what the pane is about and what `Change card` already
     draws beside a declined payment. */
  billing: CreditCard,
  usage: ChartNoAxesColumn,
  /* The same key the Vault draws on every row of its own page, so the way in
     and the thing it opens are marked alike. */
  vault: KeyRound,
  "speech-to-text": Mic,
  server: Settings2,
};

/**
 * The head: the way out, and the name of where you are.
 *
 * One control, and it goes to the Dashboard rather than to wherever you came
 * from. A back button that remembers is a different promise — it has to be
 * right about a history this app does not keep — and the organisation row is
 * what this is standing in place of.
 */
export function SettingsHead() {
  return (
    <div className="rbrand gap-1 pl-0">
      <button
        data-testid="settings-close"
        onClick={() => navigate("/")}
        title="Close settings"
        aria-label="Close settings"
        className="rcog"
      >
        <Icon of={ChevronLeft} size={16} />
      </button>
      <span className="nm">Settings</span>
    </div>
  );
}

/** The sixteen, grouped, with the one you are on marked. */
export function SettingsPanes({ path }: { path: string }) {
  /* Already answered for every screen in this window — the gate reads it —
     so asking costs nothing, and asking it here rather than threading a role
     down from `Rail` keeps the rule next to the rows it decides. */
  const me = useMe({ query: { staleTime: 60_000 } });
  /* Through `paneAt`, so the row that marks itself is the pane the page
     actually draws. An address from an older build falls back to a real pane
     and the mark follows it, rather than the menu marking nothing while
     Repositories is on screen. */
  const here = paneAt(path);
  const groups = settingsFor(deploymentMode(), me.data?.user, me.data);

  return (
    <>
      {groups.map((g) => (
        <div key={g.group}>
          <p className="legend px-2 pt-4 pb-1 first:pt-1">{g.group}</p>
          {g.items.map((p) => (
            <button
              key={p.at}
              onClick={() => navigate(`/configuration/${p.at}`)}
              data-testid={`settings-${p.at}`}
              aria-current={here === p.at ? true : undefined}
              className="prow"
            >
              <span className="ic">
                <Icon of={GLYPH[p.at] ?? Settings2} size={16} />
              </span>
              <span className="nm">{p.label}</span>
            </button>
          ))}
        </div>
      ))}
    </>
  );
}
