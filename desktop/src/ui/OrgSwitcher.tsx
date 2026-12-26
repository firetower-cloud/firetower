/**
 * The organisation you are looking at — named at the top of the rail, and
 * switched at its foot.
 *
 * ## Why the rail, and not the title bar
 *
 * The browser rendering of this bundle is the surface this is for; the Tauri
 * wrapper is deprecated and inherits whatever the bundle does. So the anchor
 * has to be chrome that **both** renderings draw, and there is exactly one:
 * `installed-only.test.tsx` records `Titlebar.tsx` as drawing *nothing at
 * all* in a browser — not an emptied bar, no row and no space — and
 * `Rail.tsx` as drawn in both. Anchoring on the title bar would have put the
 * switcher in the surface that is going away.
 *
 * ## The two jobs were one control, and are two now
 *
 * This answered *which organisation* and *take me to another one* from one
 * 34px square at the top of a 50px rail. The approved navigation splits them,
 * and the split is what makes each of them legible:
 *
 * - **At the top, the organisation row.** The product's mark, the
 *   organisation's name, and the Dashboard behind it. It says where you are
 *   and it is the only door to `/` — the Dashboard has no row of its own,
 *   because a second row underneath saying *Dashboard* would be the same door
 *   drawn twice.
 * - **At the foot, *Switch organisation*.** A row in the gear's menu, beside
 *   *Switch Firetower*, which is the other question of the same kind. It is
 *   drawn only where there is more than one membership, and `OrgMenu` below
 *   is unchanged — it is the same card, opened from somewhere else.
 *
 * **The stacked mark has gone with the merge.** It was a sliver of a second
 * square behind the first, saying *there is more than one of these* at the
 * moment the control became pressable. The top row is pressable for every
 * membership count now and leads to the Dashboard, so a mark about *how many
 * organisations* on it would be a signal about the thing it no longer does.
 * The count is said in words on the row that does it: *2 organisations*.
 *
 * ## With one organisation the row still draws, and it is still pressable
 *
 * Which is every installation today and most self-hosters for ever. The name
 * of the organisation you are standing in has to be on screen — `chrome.at
 * === "nothing"` returning null was how it came to be nowhere at all, since
 * `Titlebar.tsx` draws nothing in a browser. What changes with one membership
 * is only that the gear offers no switch.
 *
 * ## Where you are is a head, not a row in the list of places you are not
 *
 * With four organisations, *— you are here* was a grey suffix on one of four
 * identical rows: every open cost a scan to find yourself, and the
 * organisation you are in occupied a slot that should have been a
 * destination. It is a head above the list now, and the list below it is only
 * places you can go. `YOU_ARE_HERE` is still exported and the phone still
 * draws it — see the note in `org-copy.ts`.
 */
import { useState } from "react";
import { markOf } from "~/fleet";
import { navigate, usePathname } from "~/shims/next-navigation";
import { Mark as Tower } from "~/ui/Mark";
import { Pop } from "~/ui/Pop";
import * as copy from "~/ui/org-copy";
import { useOrgs, type Org } from "~/ui/orgs";

/** Above eight the list scrolls and gains a field. */
const MANY = 8;

/** Your role there, in words. Both are shown; neither goes unsaid. */
const roleWord = (role: string) => (role === "admin" ? copy.ROLE.admin : copy.ROLE.member);

/**
 * The organisation row at the top of the rail, and the Dashboard behind it.
 *
 * Four states, and the first two of them draw no name on purpose. A remembered
 * name over a `/bootstrap` that has not answered is a wrong name corrected a
 * moment later, and a rail drawn where there is no membership at all is a row
 * above a door — `Gate` has replaced the body in that case.
 */
export function OrgRow() {
  const { chrome, stale } = useOrgs();
  const path = usePathname();

  /* `unplaced` beside `nothing` because the rail is not drawn at all when
     there is no organisation — `Gate` has replaced the body with the door.
     Named rather than left to the catch-all so that a surface which *does*
     draw a rail in that state gets nothing here rather than a crash on
     `chrome.here`. */
  if (chrome.at === "nothing" || chrome.at === "unplaced") return null;

  if (chrome.at === "settling") {
    /* **On every page load in a browser**, not once per app launch.
       `/bootstrap` answers first and carries an organisation name; drawing it
       would be a wrong name corrected a moment later. So: a block, and never
       a remembered name. */
    return (
      <span
        data-testid="nav-home"
        data-state="loading"
        aria-busy="true"
        aria-label={copy.WHICH_ORGANISATION}
        className="rbrand"
      >
        <span className="settling h-[19px] w-[19px] rounded-sm" />
        <span className="settling h-3 w-24 rounded-sm" />
      </span>
    );
  }

  /* The membership behind the row has gone. The row stays — taking it away
     would leave the surface that says so with no explanation above it — and
     it cannot be pressed, because the Dashboard it would open is the
     organisation's and the organisation is what has been lost. */
  if (chrome.at === "gone") {
    return (
      <span data-testid="nav-home" data-state="gone" aria-label={copy.WHICH_ORGANISATION} className="rbrand">
        <span className="grid place-items-center text-dim">
          <Tower size={19} />
        </span>
        <span className="nm text-dim">{chrome.lost.name}</span>
      </span>
    );
  }

  const here = chrome.here;
  return (
    <button
      data-testid="nav-home"
      data-state="here"
      onClick={() => navigate("/")}
      aria-current={path === "/" ? true : undefined}
      title={here.name}
      aria-label={here.name}
      className="rbrand"
    >
      <span className={`grid place-items-center ${stale ? "text-dim" : "text-bone"}`}>
        <Tower size={19} />
      </span>
      {/* **The name, once.** There was a second copy of it here, `sr-only`
          under `org-control-name`, and its comment claimed it was *for a test
          that has to read what the page says rather than what it was told*.
          It did the opposite. While this control was a 34px mark with no
          visible text the hidden span genuinely was the only name, and the
          test helper read it; the row gained a visible name and the span
          stayed, so the helper went on reading the copy nobody sees. QA
          proved it: replacing the line below with a literal left the whole
          suite green. One name, read by the test that is about it. */}
      <span className="nm">{here.name}</span>
    </button>
  );
}

function Mark({ name, dark }: { name: string; dark?: boolean }) {
  return (
    <span
      className="server-mark grid h-[26px] w-[26px] shrink-0 place-items-center text-micro"
      data-reach={dark ? "unreachable" : "live"}
      aria-hidden
    >
      {markOf(name)}
    </span>
  );
}

/**
 * Where you are, and the organisations you could go to.
 *
 * **The one you are in is a head, not a row.** It used to be a row like any
 * other with *— you are here* appended, which cost a scan on every open and
 * spent a destination's slot on somewhere you already were. Above the line it
 * is read once and never looked for again, and everything below the line is a
 * place you can go.
 *
 * The head is **not a button and is not in the tab order**: there is nothing
 * to do to the organisation you are already in. Nothing in it is focusable,
 * so tabbing into the card reaches the filter where one is drawn and the
 * first row where one is not — both in document order, and neither needing
 * focus to be moved for them.
 *
 * **It stays open until the switch lands.** A refusal belongs beside the row
 * that caused it; closing on the press and reopening to report a failure is
 * startling, and a notice somewhere else loses the connection.
 * `AccountSwitcher` already works this way.
 *
 * There is no confirmation and no sentence about what survives being read
 * twice. Switching destroys nothing and switching back is one gesture; what
 * people are actually afraid of is answered once, under the list.
 *
 * **It takes no `onClose`.** That existed for one case: pressing the row you
 * were already on, which closed the card because there was nothing to switch
 * to. That row is the head now and is not pressable, so dismissal is `Pop`'s
 * alone — and a switch deliberately keeps the card open until the server
 * answers.
 */
export function OrgMenu({ here, orgs }: { here: Org; orgs: Org[] }) {
  const { pending, trouble, stale, switchTo } = useOrgs();
  const [filter, setFilter] = useState("");

  /* A membership the server has just refused leaves the list. The row going
     is the showing; the line under it is the saying. */
  const offered = orgs.filter((o) => !(trouble?.kind === "gone" && trouble.org === o.name));
  /* **The threshold counts the others, not the memberships.** The head is not
     in the list, so a person in nine organisations is choosing between eight
     and does not need a field to do it. */
  const others = offered.filter((o) => o.id !== here.id);
  const many = others.length > MANY;
  const q = filter.trim().toLowerCase();
  const shown = many && q ? others.filter((o) => o.name.toLowerCase().includes(q)) : others;

  return (
    /* `contents`, so the card's own flex column is unchanged and the
       scrolling list still shrinks against the header above it — `Pop` argues
       that layout. The element is here for its name: QA checks these by
       name, and `Pop`'s card is shared by every menu in the app. */
    <div data-testid="org-menu" className="contents">
      <div
        data-testid="org-menu-here"
        className="mb-1 flex items-center gap-[11px] px-2.5 pt-1.5 pb-2.5"
      >
        <Mark name={here.name} dark={stale} />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-ui text-bone">{here.name}</span>
          <span className="block truncate text-meta text-dim">{roleWord(here.role)}</span>
        </span>
      </div>
      <span className="mx-2.5 block h-px bg-line-soft" />

      {many && (
        <div className="mx-0.5 mt-0.5 mb-1.5 flex h-[30px] items-center gap-2 rounded-lg border border-line-soft bg-ground px-2.5">
          <input
            data-testid="org-menu-filter"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder={copy.FIND_AN_ORGANISATION}
            aria-label={copy.FIND_AN_ORGANISATION}
            autoComplete="off"
            className="min-w-0 flex-1 border-0 bg-transparent text-meta text-bone outline-none placeholder:text-mute"
          />
        </div>
      )}

      <p data-testid="org-menu-others" className="px-2.5 pt-2 pb-1 text-meta text-mute">
        {copy.YOUR_OTHER_ORGANISATIONS}
      </p>

      <div className={many ? "max-h-[232px] overflow-y-auto" : undefined}>
        {shown.length === 0 ? (
          <p data-testid="org-menu-nomatch" className="px-2.5 py-1.5 text-meta text-mute">
            {copy.NOTHING_MATCHES}
          </p>
        ) : (
          shown.map((o) => (
            <MembershipRow
              key={o.id}
              org={o}
              busy={pending === o.id}
              /* Every other row dims while one is in flight, and nothing in
                 the list can be pressed while the server is unreachable:
                 these rows are last known. */
              dim={(!!pending && pending !== o.id) || stale}
              onPick={() => switchTo(o)}
            />
          ))
        )}
      </div>

      <Foot trouble={trouble} stale={stale} />
    </div>
  );
}

/**
 * One organisation you could go to.
 *
 * **One line rather than two.** The role was the whole second line of every
 * row, which with four organisations read *Member / Administrator / Member /
 * Member* — the role matters, and as a sub-line on every row it carries
 * almost no discriminating information. It moves to the right of the name,
 * where it is read when it is wanted and scanned past when it is not.
 *
 * It is on every row because you can run one organisation and be an ordinary
 * member of another, and it changes what you will find when you arrive. At
 * `text-dim` rather than `text-mute` now, which is 4.58:1 rather than 2.93:1
 * — it is read, so it passes.
 *
 * **No *— you are here*.** The organisation you are in is the head above this
 * list and is not in it.
 *
 * The sub-line it gave up is where a per-organisation activity count would
 * drop in, at which point `RUNNING_CARRIES_ON` under the list goes. That read
 * has no endpoint — see `org-copy.ts`.
 */
function MembershipRow({
  org,
  busy,
  dim,
  onPick,
}: {
  org: Org;
  busy: boolean;
  dim: boolean;
  onPick: () => void;
}) {
  return (
    <button
      data-testid={`org-menu-row-${org.id}`}
      onClick={onPick}
      disabled={dim}
      className={`mrow ${dim ? "stale" : ""}`}
    >
      <span
        className="server-mark grid h-[26px] w-[26px] shrink-0 place-items-center text-micro"
        data-reach={dim ? "unreachable" : "live"}
        aria-hidden
      >
        {markOf(org.name)}
      </span>
      <span className="min-w-0 flex-1 truncate text-bone">{org.name}</span>
      <span className="shrink-0 text-meta text-dim">
        {busy ? copy.SWITCHING : roleWord(org.role)}
      </span>
    </button>
  );
}

/**
 * The one line under the list.
 *
 * A refusal, a Firetower that is not answering, or the fact the activity
 * counts were going to show instead of say. Never two at once: a failure
 * beside the row that caused it is the more urgent of the two.
 */
function Foot({ trouble, stale }: { trouble: ReturnType<typeof useOrgs>["trouble"]; stale: boolean }) {
  if (trouble?.kind === "gone") {
    return (
      <p data-testid="org-menu-error" className="px-2.5 pt-1 pb-1.5 text-meta leading-normal text-text">
        {copy.noLongerAMember(trouble.org)}
      </p>
    );
  }
  /* `stale` as well as the refusal: the Firetower can be known to be
     unreachable before anybody has pressed anything, and the rows are dim
     either way. A note about what switching does not do, over rows that
     cannot be switched to, would be answering a question nobody can ask. */
  if (stale || trouble?.kind === "unreachable") {
    return (
      <p data-testid="org-menu-error" className="px-2.5 pt-1 pb-1.5 text-meta leading-normal text-mute">
        {copy.UNREACHABLE}
      </p>
    );
  }
  return (
    <p data-testid="org-menu-note" className="px-2.5 pt-1 pb-1.5 text-meta leading-normal text-mute">
      {copy.RUNNING_CARRIES_ON}
    </p>
  );
}

/**
 * What replaces the work when the membership behind it ends.
 *
 * The heading names the organisation that went, and under it the ones you are
 * still in, pressable. The panel goes with the work: those reads are refused
 * too, and a list of the old organisation's workspaces beside this would be
 * the defect wearing the fix's clothes.
 */
export function OrgRevoked({ lost, others, onSignOut }: { lost: Org; others: Org[]; onSignOut: () => void }) {
  const { pending, switchTo } = useOrgs();

  if (others.length === 0) {
    return (
      <div data-testid="org-none" className="max-w-[560px] px-8 py-11">
        <h2 className="text-display font-medium text-bone">{copy.noLongerAMember(lost.name)}</h2>
        <p className="mt-2.5 text-body text-dim">{copy.NO_OTHER_ORGANISATION}</p>
        <div className="mt-6">
          <button data-testid="org-revoked-signout" onClick={onSignOut} className="btn primary">
            {copy.SIGN_OUT}
          </button>
        </div>
      </div>
    );
  }

  return (
    <div data-testid="org-revoked" className="max-w-[560px] px-8 py-11">
      <h2 className="text-display font-medium text-bone">{copy.noLongerAMember(lost.name)}</h2>
      <p className="mt-[26px] mb-1 text-meta text-mute">{copy.YOUR_OTHER_ORGANISATIONS}</p>
      <div data-testid="org-revoked-others" className="-mx-2.5 max-w-[340px]">
        {others.map((o) => (
          <MembershipRow
            key={o.id}
            org={o}
            busy={pending === o.id}
            dim={!!pending && pending !== o.id}
            onPick={() => switchTo(o)}
          />
        ))}
      </div>
    </div>
  );
}

/**
 * **There is no `orgCommands` any more, and nothing took its place.**
 *
 * It turned every other membership into a `⌘K` row — *Switch to Northwind* —
 * on the argument that the switcher deserved a second way in without
 * spending a keyboard shortcut on it. The palette has gone, and the first way
 * in is a row in the gear's menu at the foot of the rail, which is where it
 * is pressed. `copy.switchTo` went with it: it was the label on those rows
 * and nothing else ever drew it.
 */
