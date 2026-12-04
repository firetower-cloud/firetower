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
 * ## With one organisation it draws nothing
 *
 * No mark, no hairline, nothing. Which is every installation today and most
 * self-hosters for ever: a person with one organisation cannot start an agent
 * on the wrong company's repository, so the *name* stays where it is on every
 * surface and the *choosing* appears only when there is a choice.
 *
 * ## Shape
 *
 * `.rbtn`'s geometry — 34px, 11px radius, the rail's own hover ground — with
 * a 26px `.server-mark` in it, so the only new thing in the product is one
 * square above a hairline. The monogram is `markOf()`, the same derivation
 * the fleet switcher has drawn organisation marks with all along, and it is
 * never a colour: a colour-coded organisation would put a second loud thing
 * next to ember and be unreadable to a dichromat.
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

  if (chrome.at === "nothing") return null;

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

  const label = copy.switchOrganisationFrom(chrome.here.name);
  return (
    <>
      <button
        data-testid="org-control"
        onClick={(e) => setAnchor((held) => (held ? null : e.currentTarget))}
        aria-haspopup="menu"
        aria-expanded={!!anchor}
        title={label}
        aria-label={label}
        className="rbtn"
      >
        <Mark name={chrome.here.name} dark={stale} />
        {/* The name, for a screen reader and for a test that has to read what
            the page says rather than what it was told. */}
        <span data-testid="org-control-name" className="sr-only">
          {chrome.here.name}
        </span>
      </button>
      <Rule />
      {anchor && (
        <Pop anchor={anchor} onClose={() => setAnchor(null)} width={296} beside="top">
          <OrgMenu here={chrome.here} orgs={chrome.orgs} onClose={() => setAnchor(null)} />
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
 * The organisations you belong to.
 *
 * **It stays open until the switch lands.** A refusal belongs beside the row
 * that caused it; closing on the press and reopening to report a failure is
 * startling, and a notice somewhere else loses the connection.
 * `AccountSwitcher` already works this way.
 *
 * There is no confirmation and no sentence about what survives being read
 * twice. Switching destroys nothing and switching back is one gesture; what
 * people are actually afraid of is answered once, under the list.
 */
export function OrgMenu({ here, orgs, onClose }: { here: Org; orgs: Org[]; onClose: () => void }) {
  const { pending, trouble, stale, switchTo } = useOrgs();
  const [filter, setFilter] = useState("");

  /* A membership the server has just refused leaves the list. The row going
     is the showing; the line under it is the saying. */
  const offered = orgs.filter((o) => !(trouble?.kind === "gone" && trouble.org === o.name));
  const many = offered.length > MANY;
  const q = filter.trim().toLowerCase();
  const shown = many && q ? offered.filter((o) => o.name.toLowerCase().includes(q)) : offered;

  return (
    /* `contents`, so the card's own flex column is unchanged and the
       scrolling list still shrinks against the header above it — `Pop` argues
       that layout. The element is here for its name: QA checks these by
       name, and `Pop`'s card is shared by every menu in the app. */
    <div data-testid="org-menu" className="contents">
      {many && (
        <div className="mx-0.5 mt-0.5 mb-1.5 flex h-[30px] items-center gap-2 rounded-lg border border-line-soft bg-ground px-2.5">
          <input
            data-testid="org-menu-filter"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder={copy.FIND_AN_ORGANISATION}
            autoComplete="off"
            className="min-w-0 flex-1 border-0 bg-transparent text-meta text-bone outline-none placeholder:text-mute"
          />
        </div>
      )}

      <div className={many ? "max-h-[268px] overflow-y-auto" : undefined}>
        {shown.length === 0 ? (
          <p data-testid="org-menu-nomatch" className="px-2.5 py-1.5 text-meta text-mute">
            {copy.NOTHING_MATCHES}
          </p>
        ) : (
          shown.map((o) => (
            <OrgRow
              key={o.id}
              org={o}
              here={o.id === here.id}
              busy={pending === o.id}
              /* Every other row dims while one is in flight, and nothing in
                 the list can be pressed while the server is unreachable:
                 these rows are last known. */
              dim={(!!pending && pending !== o.id) || stale}
              onPick={() => {
                if (o.id === here.id) {
                  onClose();
                  return;
                }
                switchTo(o);
              }}
            />
          ))
        )}
      </div>

      <Foot trouble={trouble} stale={stale} />
    </div>
  );
}

/**
 * One organisation.
 *
 * The same row the Firetower switcher draws, down to *— you are here*, so the
 * two read the same. The role is on every row because you can run one
 * organisation and be an ordinary member of another, and it changes what you
 * will find when you arrive.
 */
function OrgRow({
  org,
  here,
  busy,
  dim,
  onPick,
}: {
  org: Org;
  here: boolean;
  busy: boolean;
  dim: boolean;
  onPick: () => void;
}) {
  return (
    <button
      data-testid={`org-menu-row-${org.id}`}
      onClick={onPick}
      disabled={dim}
      className={`mrow items-start py-2 ${dim ? "stale" : ""}`}
    >
      <span
        className="server-mark mt-px grid h-[26px] w-[26px] shrink-0 place-items-center text-micro"
        data-reach={dim ? "unreachable" : "live"}
        aria-hidden
      >
        {markOf(org.name)}
      </span>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-bone">
          {org.name}
          {here && <span className="text-mute">{copy.YOU_ARE_HERE}</span>}
        </span>
        <span className="block truncate text-meta text-mute">
          {busy ? copy.SWITCHING : roleWord(org.role)}
        </span>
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
            here={false}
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
