/**
 * The menus, and the one search box in them.
 *
 * `Menu`, `Head` and `Opt` were module-local to `StartComposer` and then
 * exported from it, which is where every picker in the product had been drawn.
 * They are here now because a composer is not where shared furniture lives,
 * and because the thing below could not import them from there without a
 * cycle.
 *
 * **`Sift` exists because the search box had already been written twice** —
 * once in `RepoMenu` and once in `ProfileMenu`, near-identical, and about to
 * be written a third time for several hundred time zones. What varies between
 * them is which field the query is matched against, which is the caller's to
 * say; the box, the filtering, the empty line and the Enter-takes-the-only-one
 * habit are not.
 *
 * **`PickOne` is the pill form of the same thing**, for a row of settings
 * rather than a chip on a shelf: it draws the current value, opens the menu
 * through `Pop` so nothing clips it, and takes the search or leaves it out. It
 * replaces seven native `<select>`s in the schedules sheet — the one control
 * that cannot be made to match anything around it, which is why they leapt
 * out of a screen where everything else is ours.
 */
import { useMemo, useState } from "react";
import { ArrowUpRight, Check, ChevronDown, Search } from "lucide-react";
import { Pop } from "~/ui/Pop";
import { navigate } from "~/shims/next-navigation";

/**
 * The scrolling part of a menu, and only that part.
 *
 * `min-h-0` because `Pop` caps the card at the room the window actually has
 * and a flex child refuses to shrink below its content without it — the
 * flexbox rule in STYLE.md. Anything that should stay put while this scrolls,
 * a search box or a readiness footer, goes beside it rather than inside it.
 */
export function Menu({ children }: { children: React.ReactNode }) {
  return <div className="scroll-slim max-h-80 min-h-0 overflow-y-auto py-1">{children}</div>;
}

export function Head({ children }: { children: React.ReactNode }) {
  return <div className="px-3 pt-2 pb-1 text-micro text-mute">{children}</div>;
}

export function Opt({
  on,
  disabled,
  keepOpen,
  onPick,
  icon,
  title,
  sub,
  chip,
  testId,
}: {
  on: boolean;
  disabled?: boolean;
  keepOpen?: boolean;
  onPick: () => void;
  icon: React.ReactNode;
  title: string;
  sub?: string;
  chip?: string;
  /** The name a contract knows this row by. See `config/bits.tsx`'s `Blank`. */
  testId?: string;
}) {
  return (
    <button
      type="button"
      role="option"
      aria-selected={on}
      disabled={disabled}
      data-testid={testId}
      onClick={(e) => {
        if (keepOpen) e.stopPropagation();
        onPick();
      }}
      /* **A menu row, the menu rows' own class.** It drew a square band
         across the card on hover; the skills menu, "Add a file" and the
         avatar's menu draw `.prow` — rounded, inset by the card's padding,
         the same hover — and every picker built on this now does too. */
      className={`prow tight ${disabled ? "opacity-40 disabled:hover:bg-transparent" : ""}`}
    >
      <span className={`shrink-0 ${on ? "text-bone" : "text-dim"}`}>{icon}</span>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-ui text-bone">{title}</span>
        {sub && <span className="block truncate text-micro text-mute">{sub}</span>}
      </span>
      {chip && <span className="chip2">{chip}</span>}
      <Check
        className={`h-4 w-4 shrink-0 ${on ? "text-slate" : "text-transparent"}`}
        strokeWidth={2.5}
      />
    </button>
  );
}

/**
 * The way out of a picker: a list, and one row under it that leaves.
 *
 * **It was already drawn twice, by hand, in one file.** `StartComposer.tsx`
 * wrote it for *Manage skills & MCP* and again for *Create a profile* — same
 * classes, same 20px icon slot, same 14px glyph, same `ArrowUpRight`, same
 * `navigate` — and the second one's comment named the first as its source,
 * which is the shape of a primitive waiting to be extracted. The repository
 * picker and the machine picker both wanted it, so without this it would have
 * been written a third and a fourth time. `components/ui/reuse.test.ts` is the
 * ratchet that counts, and it counts this row now.
 *
 * Here rather than in `components/ui`, beside `Menu`/`Head`/`Opt`/`Sift`, for
 * the reason at the top of this file: it only means anything at the foot of a
 * menu, and it carries `.prow`, which `Opt` next to it already carries.
 *
 * ## The two rules the row keeps
 *
 * **It leaves, and it says so.** `ArrowUpRight` is the whole of that
 * statement. A row with no arrow in a list of pickable rows reads as a sixth
 * option.
 *
 * **It is absent when the empty block is drawn.** Both pickers already answer
 * *there is nothing here* with a block that carries its own verb — `RepoMenu`'s
 * *Connect a repository*, `NoMachine`'s *Add a machine*. Two routes to one
 * screen in forty pixels read as two different facts until you have read both,
 * so the condition is the caller's and every caller states it.
 */
export function Exit({
  icon,
  label,
  to,
  onLeave,
  testId,
}: {
  /** A 14px lucide glyph, in its own 20px column so the labels line up. */
  icon: React.ReactNode;
  label: string;
  /** Where it goes. */
  to: string;
  /** Shut whatever this is the foot of, before the address changes. */
  onLeave?: () => void;
  testId?: string;
}) {
  return (
    <button
      type="button"
      className="prow tight mt-1 border-t border-line pt-2 text-dim"
      data-testid={testId}
      onClick={() => {
        onLeave?.();
        navigate(to);
      }}
    >
      <span className="grid h-5 w-5 shrink-0 place-items-center">{icon}</span>
      <span className="lbl flex-1">{label}</span>
      <ArrowUpRight className="h-3.5 w-3.5 shrink-0 text-mute" strokeWidth={1.6} />
    </button>
  );
}

/**
 * Substring, folded, and `_` read as a space.
 *
 * The default rule, written for the list that needed one most: there are
 * several hundred IANA zones and the half anybody remembers is the city. So
 * `paris` finds `Europe/Paris`, `qatar` finds `Asia/Qatar`, and `new york`
 * finds `America/New_York` — the underscore is a wire format, not something
 * anybody types.
 *
 * Substring rather than prefix for the same reason `matching` is: the part of
 * a name you remember is rarely the first part of it.
 */
export function looselyMatches(text: string, query: string): boolean {
  const q = query.trim().toLowerCase().replace(/_/g, " ");
  if (!q) return true;
  return text.toLowerCase().replace(/_/g, " ").includes(q);
}

/**
 * A menu with a filter above it.
 *
 * The box is this component's; the rows are the caller's, because what a
 * query means differs per list — a repository matches on its slug, a profile
 * on its name or what it does, a zone on the whole path. `match` says which,
 * and `children` draws whatever survived it.
 *
 * `when` is how a list short enough to read offers no box at all: five
 * cadences do not need searching, and a search field over five items is
 * furniture pretending to be a control.
 */
export function Sift<T>({
  items,
  match = (item, q) => looselyMatches(String(item), q),
  when = true,
  placeholder,
  noun,
  onlyOne,
  testId,
  children,
}: {
  items: T[];
  /** Whether one item survives a query. Defaults to [`looselyMatches`]. */
  match?: (item: T, query: string) => boolean;
  /** Whether to offer the box at all. */
  when?: boolean;
  placeholder: string;
  /** For the line that says nothing matched — "No zone matches “x”." */
  noun: string;
  /**
   * Enter takes the only one left, which is what typing three characters and
   * reaching for the keyboard means. The old sheet did this and the habit
   * came with the people.
   */
  onlyOne?: (item: T) => void;
  /**
   * The name a contract knows the box by — `home-project-find`,
   * `add-workspaces-find`. On the input rather than the band around it,
   * because what the design contract names is the field and its placeholder.
   */
  testId?: string;
  children: (shown: T[], query: string) => React.ReactNode;
}) {
  const [q, setQ] = useState("");
  const shown = useMemo(() => items.filter((i) => match(i, q)), [items, q, match]);

  return (
    <>
      {when && (
        <div className="shrink-0 border-b border-line-soft p-2">
          <div className="flex items-center gap-2 rounded-md bg-ground px-2.5 py-1.5">
            <Search className="h-3.5 w-3.5 shrink-0 text-mute" strokeWidth={1.8} />
            <input
              autoFocus
              value={q}
              onChange={(e) => setQ(e.target.value)}
              onKeyDown={(e) => {
                if (e.key !== "Enter" || shown.length !== 1 || !onlyOne) return;
                e.preventDefault();
                onlyOne(shown[0]);
              }}
              placeholder={placeholder}
              data-testid={testId}
              className="w-full bg-transparent text-meta text-bone placeholder:text-mute focus:outline-none"
            />
          </div>
        </div>
      )}
      <Menu>
        {children(shown, q)}
        {q.trim() !== "" && shown.length === 0 && (
          <div className="px-3 py-3 text-center text-micro text-mute">
            No {noun} matches “{q}”.
          </div>
        )}
      </Menu>
    </>
  );
}

/** One thing a [`PickOne`] offers. */
export type Choice = {
  value: string;
  label: string;
  /**
   * The half that says what picking it asks for next — *Choose a day*,
   * *Cron expression*. A native `<option>` cannot draw two lines, which is
   * why these used to be joined onto the label with an em dash.
   */
  note?: string;
};

/**
 * A pill that opens a menu: the product's answer to a native `<select>`.
 *
 * Through `Pop`, so it is portaled out of whatever is clipping it — a sheet's
 * body, a card, a scroller. That is the one thing a picker in a form has to
 * get right, and it is why this is not another absolutely-positioned panel.
 *
 * The pill is `.s-pill`, which is what the row it sits in already draws.
 */
export function PickOne({
  value,
  options,
  onPick,
  label,
  title,
  search,
  noun = "option",
  width = 260,
}: {
  value: string;
  options: Choice[];
  onPick: (value: string) => void;
  /** What a screen reader calls it. */
  label: string;
  title?: string;
  /** Offer a filter. Off by default: most of these lists are short. */
  search?: boolean;
  noun?: string;
  width?: number;
}) {
  const [open, setOpen] = useState<HTMLElement | null>(null);
  const chosen = options.find((o) => o.value === value);

  return (
    <>
      <button
        type="button"
        className="s-pill"
        aria-label={label}
        aria-haspopup="listbox"
        title={title}
        onClick={(e) => setOpen((at) => (at ? null : e.currentTarget))}
      >
        <span className="lbl">{chosen?.label ?? value}</span>
        <ChevronDown className="h-3 w-3 shrink-0 text-mute" strokeWidth={2} />
      </button>
      {open && (
        <Pop anchor={open} onClose={() => setOpen(null)} width={width}>
          <Sift
            items={options}
            match={(o, q) => looselyMatches(`${o.label} ${o.value}`, q)}
            when={!!search}
            placeholder={`Search ${noun}s`}
            noun={noun}
            onlyOne={(o) => {
              onPick(o.value);
              setOpen(null);
            }}
          >
            {(shown) =>
              shown.map((o) => (
                <Opt
                  key={o.value}
                  on={o.value === value}
                  onPick={() => {
                    onPick(o.value);
                    setOpen(null);
                  }}
                  icon={null}
                  title={o.label}
                  sub={o.note}
                />
              ))
            }
          </Sift>
        </Pop>
      )}
    </>
  );
}
