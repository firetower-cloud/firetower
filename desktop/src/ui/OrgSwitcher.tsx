/**
 * The organisation you are looking at, at the top of the rail.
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
 * The two controls answer two questions and only one of them can be asked in
 * a browser: the rail says **which organisation**, and in a window the title
 * bar still says **which Firetower**. That is also why this popover carries
 * no Firetower row — in a browser there is nothing to offer, and in a window
 * the title bar already offers it.
 *
 * ## With one organisation it draws the mark, and it cannot be pressed
 *
 * Which is every installation today and most self-hosters for ever. **This
 * reverses what shipped**, and the reversal is the point: `chrome.at ===
 * "nothing"` returned null for one membership, and `Titlebar.tsx` draws
 * nothing at all in a browser — so on the surface this bundle is actually
 * for, the name of the organisation you were standing in appeared nowhere on
 * screen. *Deliberate, not empty* cannot be built out of null.
 *
 * Identity is not a choice. The mark says **where you are**; with several
 * organisations it also lets you leave. Same object, same place, same size,
 * one of its two jobs withheld where it has no object — which `at: "gone"`
 * already does, so a non-pressable mark in this rail has precedent in this
 * component rather than being a new kind of thing.
 *
 * **A card with one organisation in it was drawn and rejected.** A press that
 * produces no choice teaches people the control is not worth pressing,
 * including on the installations where it later is.
 *
 * ## Where you are is a head, not a row in the list of places you are not
 *
 * With four organisations, *— you are here* was a grey suffix on one of four
 * identical rows: every open cost a scan to find yourself, and the
 * organisation you are in occupied a slot that should have been a
 * destination. It is a head above the list now, and the list below it is only
 * places you can go. `YOU_ARE_HERE` is still exported and the phone still
 * draws it — see the note in `org-copy.ts`.
 *
 * ## Shape
 *
 * `.rbtn`'s geometry — 34px, 11px radius, the rail's own hover ground — with
 * a 26px `.server-mark` in it, so the only new thing in the product is one
 * square above a hairline. The monogram is `markOf()`, the same derivation
 * the fleet switcher has drawn organisation marks with all along, and it is
 * never a colour: a colour-coded organisation would put a second loud thing
 * next to ember and be unreadable to a dichromat.
 *
 * **The one thing this redesign draws that was not here before is a shape.**
 * `STYLE.md`: *"anything new is identified by shape, weight, or position —
 * never by a new hue."* Several organisations give the mark a stacked edge, a
 * sliver of a second square behind the first in `--color-line`. It is 2px of
 * an existing colour, and it is the whole of the new drawing.
 */
import { useState } from "react";
import { markOf } from "~/fleet";
import { Pop } from "~/ui/Pop";
import * as copy from "~/ui/org-copy";
import { useOrgs, type Org } from "~/ui/orgs";

/** Above eight the list scrolls and gains a field. */
const MANY = 8;

/** Your role there, in words. Both are shown; neither goes unsaid. */
const roleWord = (role: string) => (role === "admin" ? copy.ROLE.admin : copy.ROLE.member);

/**
 * The control, and nothing where there is no choice to offer.
 *
 * Renders the hairline with itself: a rule under nothing is a rule across the
 * top of every rail that has one organisation.
 */
export function OrgControl() {
  const { chrome, stale } = useOrgs();
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);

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
      <>
        <span
          data-testid="org-control"
          data-state="loading"
          aria-busy="true"
          aria-label={copy.WHICH_ORGANISATION}
          className="grid h-[34px] w-[34px] shrink-0 place-items-center"
        >
          <span className="settling h-[26px] w-[26px] rounded-sm" />
        </span>
        <Rule />
      </>
    );
  }

  /* The membership behind the mark has gone. The control stays — taking it
     away would leave the surface that says so with no explanation above it —
     and it cannot be opened, because the list is on that surface. */
  if (chrome.at === "gone") {
    return (
      <>
        <span
          data-testid="org-control"
          data-state="gone"
          aria-label={copy.WHICH_ORGANISATION}
          className="grid h-[34px] w-[34px] shrink-0 place-items-center"
        >
          <Mark name={chrome.lost.name} dark />
        </span>
        <Rule />
      </>
    );
  }

  /* One membership. The mark and the rule, and nothing to open — so no
     button, no `aria-haspopup`, and the name said outright rather than
     through *switch organisation*, which is not on offer here. The existing
     `gone` state above withholds the press the same way and does **not** say
     the name; that is a gap in it rather than the precedent to follow. */
  if (chrome.at === "only") {
    return (
      <>
        <span
          data-testid="org-control"
          data-state="only"
          aria-label={copy.WHICH_ORGANISATION}
          title={chrome.here.name}
          className="grid h-[34px] w-[34px] shrink-0 place-items-center"
        >
          <Mark name={chrome.here.name} dark={stale} />
          <span data-testid="org-control-name" className="sr-only">
            {chrome.here.name}
          </span>
        </span>
        <Rule />
      </>
    );
  }

  const label = copy.switchOrganisationFrom(chrome.here.name);
  return (
    <>
      <button
        data-testid="org-control"
        data-state="here"
        onClick={(e) => setAnchor((held) => (held ? null : e.currentTarget))}
        aria-haspopup="menu"
        aria-expanded={!!anchor}
        title={label}
        aria-label={label}
        className="rbtn"
      >
        <StackedMark name={chrome.here.name} dark={stale} />
        {/* The name, for a screen reader and for a test that has to read what
            the page says rather than what it was told. */}
        <span data-testid="org-control-name" className="sr-only">
          {chrome.here.name}
        </span>
      </button>
      <Rule />
      {anchor && (
        <Pop anchor={anchor} onClose={() => setAnchor(null)} width={296} beside="top">
          <OrgMenu here={chrome.here} orgs={chrome.orgs} />
        </Pop>
      )}
    </>
  );
}

function Rule() {
  return <span className="my-[5px] h-px w-[22px] shrink-0 bg-line" />;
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
 * The same mark, with a sliver of a second one behind it.
 *
 * **The only new drawn thing in the whole switcher, and it is a shape.** It
 * says *there is more than one of these* at the moment that becomes true,
 * which is also the moment the control becomes pressable — so the affordance
 * and the fact arrive together. A hue would have been the obvious answer and
 * is forbidden: `STYLE.md` keeps ember as the one loud thing on screen, and a
 * colour-coded organisation is unreadable to a dichromat anyway.
 *
 * Behind the mark rather than beside it, so the control keeps its 26px and
 * the rail keeps its column.
 */
function StackedMark({ name, dark }: { name: string; dark?: boolean }) {
  return (
    <span className="relative grid h-[26px] w-[26px] shrink-0 place-items-center">
      <span
        aria-hidden
        className="absolute inset-0 rounded-sm border border-line bg-ground"
        style={{ transform: "translate(2.5px,-2.5px)" }}
      />
      <span
        className="server-mark relative grid h-[26px] w-[26px] shrink-0 place-items-center text-micro"
        data-reach={dark ? "unreachable" : "live"}
        aria-hidden
      >
        {markOf(name)}
      </span>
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
            <OrgRow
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
function OrgRow({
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
          <OrgRow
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

/** The ⌘K commands, one per organisation. No new keyboard shortcut is spent. */
export function orgCommands(orgs: {
  chrome: ReturnType<typeof useOrgs>["chrome"];
  switchTo: (o: Org) => void;
}): { id: string; label: string; kind: "command"; run: () => void }[] {
  const chrome = orgs.chrome;
  const list =
    chrome.at === "here"
      ? chrome.orgs.filter((o) => o.id !== chrome.here.id)
      : chrome.at === "gone"
        ? chrome.others
        : [];
  return list.map((o) => ({
    id: `c:org:${o.id}`,
    label: copy.switchTo(o.name),
    kind: "command" as const,
    run: () => orgs.switchTo(o),
  }));
}
