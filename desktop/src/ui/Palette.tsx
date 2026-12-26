/**
 * ⌘K.
 *
 * The one interaction that, more than any amount of chrome, makes an app read as
 * a tool rather than a page. It is also the first place the multi-server idea
 * has to hold up under speed: you type three letters and the thing you want is
 * on someone else's machine, and that has to be obvious without being loud.
 *
 * So every result carries its server as a mark, never as a colour — the same
 * rule as the strip and the rows.
 */
import { useEffect, useMemo, useRef, useState } from "react";
import { CornerDownLeft, Search } from "lucide-react";
import { useFleet } from "~/fleet";
import { Fragment } from "react";
import { group, shortRepo } from "~/api/workspaces";
import { navigate } from "~/shims/next-navigation";
import { advertisedKey, installedApp } from "~/installed-app";
import { DESTINATIONS } from "~/ui/destinations";
import { orgCommands } from "~/ui/OrgSwitcher";
import { useOrgs } from "~/ui/orgs";

type Item = {
  id: string;
  label: string;
  hint?: string;
  mark?: string;
  kind: "session" | "command";
  run: () => void;
};

/**
 * Every address this palette offers, in order.
 *
 * Every destination the rail has, so the palette is a second way to the same
 * places rather than a shorter list of its own. "Everything, across servers"
 * used to open `/fleet`; that screen went with the "all" scope, and the fleet
 * is a menu under the avatar now.
 *
 * **No keycaps on the destinations, because they have no keys.** `⌘1`–`⌘8` are
 * deleted rather than renumbered — `destinations.ts` argues it — so there is
 * nothing to advertise. `⌘N` survives and is the one hint left here, on the
 * row it actually opens.
 *
 * **New is one row, not two.** It was a destination *and* a written-out *New
 * workspace* command, both navigating to `/new`, because `/new` had no rail
 * icon to be the one row. It has one now, so the palette says what the rail
 * says and carries the key that opens it.
 *
 * ## The five doors below are written out, and four of them are temporary
 *
 * **Settings and Updates set the precedent**: they were in the mapped list
 * while they were doors in the rail, and taking them out of the rail would
 * have quietly taken them out of here too — which is the one place that would
 * hurt, because the palette is the second way to everything.
 *
 * Dashboard, Customize, Repositories, Machines and Organisation are in exactly
 * that position now. The rail has four rows and none of them is these.
 * **Dashboard is permanent here**: the organisation row at the top of the rail
 * is its door, and a palette that could not reach `/` would be the one address
 * you can only get to by pointing at a logo. The other four are **scaffolding
 * with a removal date**: they are the only remaining index for fifteen
 * configuration panes until the Settings page draws its own menu, and they go
 * when it does, replaced by one row that says Settings.
 *
 * **Exported because the list is longer than the palette draws at rest.** Nine
 * rows are shown until somebody types, so the entries at the bottom are the
 * ones a static render can never see. A test that could only read the rendered
 * list would have asserted nothing about them, which is the failure this whole
 * file exists to stop.
 */
export function commands(): Item[] {
  return [
    ...DESTINATIONS.map((d) => ({
      id: `c:${d.id}`,
      label: d.label,
      /* The one destination with a key, and it is a key for an *act* rather
         than for a position in a list. */
      hint: d.id === "new" ? advertisedKey("N") : undefined,
      kind: "command" as const,
      run: () => navigate(d.href),
    })),
    { id: "c:home", label: "Dashboard", kind: "command", run: () => navigate("/") },
    /* ── Until the Settings menu exists ─────────────────────────────────
       The four addresses the rail used to carry as icons. Every
       configuration pane is indexed by the panel one of these opens, so
       removing them before there is a Settings page to replace them would
       leave fifteen panes reachable only by typing an address — which is
       precisely the Vault's bug, at ten times the size. Labels are the ones
       these rows have always had. */
    { id: "c:customize", label: "Customize", kind: "command", run: () => navigate("/configuration/skills") },
    { id: "c:repos", label: "Repositories", kind: "command", run: () => navigate("/configuration/repositories") },
    { id: "c:machines", label: "Machines", kind: "command", run: () => navigate("/configuration/machines") },
    { id: "c:organisation", label: "Organisation", kind: "command", run: () => navigate("/configuration/people") },
    { id: "c:updates", label: "Updates", kind: "command", run: () => navigate("/updates") },
    { id: "c:account", label: "Account", kind: "command", run: () => navigate("/account") },
    /* **The one command that needs more than one Firetower to mean
       anything.** It is the switcher's second row by another route, and the
       palette is still openable in a browser from the panel's Search glyph —
       so leaving it here would be the one place a served page still offered
       to connect to somewhere else. The rest of this list is addresses within
       this Firetower and is everybody's. */
    ...(installedApp()
      ? [{ id: "c:connect", label: "Connect to a Firetower…", kind: "command" as const, run: () => navigate("/connect") }]
      : []),
    ...(import.meta.env.DEV ? [{ id: "c:style", label: "Open the style guide", kind: "command" as const, run: () => navigate("/style") }] : []),
  ];
}

export function Palette({ open, onClose }: { open: boolean; onClose: () => void }) {
  const fleet = useFleet();
  /* **The organisations, as commands.** The switcher gets no key of its own:
     the keys that are left name acts rather than places, and *which
     organisation* is a place. It gets rows here instead, which cost nothing
     and are where somebody typing a name already looks — and a row at the
     foot of the rail, which is where it is pressed. Nothing at all with one
     organisation. */
  const orgs = useOrgs();
  const [q, setQ] = useState("");
  const [at, setAt] = useState(0);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) {
      setQ("");
      setAt(0);
      // A frame later: the element is not focusable until it is on screen.
      requestAnimationFrame(() => input.current?.focus());
    }
  }, [open]);

  const items = useMemo<Item[]>(() => {
    // Workspaces, not raw sessions: it is the place you want to go to, and
    // three agents in one worktree should not be three results.
    const sessions: Item[] = fleet.flatMap(({ backend: b, sessions: all }) =>
      group(all.filter((s) => s.status !== "Ended")).groups.flatMap(([repo, places]) =>
        places.map((p) => ({
          id: `${b.id}:${p.id}`,
          label: p.name,
          hint: `${shortRepo(repo)} · ${p.branch ?? "—"}`,
          mark: b.mark,
          kind: "session" as const,
          run: () => navigate(`/sessions/${p.id}`),
        })),
      ),
    );

    const all = [...sessions, ...commands(), ...orgCommands(orgs)];
    if (!q.trim()) return all.slice(0, 9);

    // Subsequence match, the way every palette worth using does it: "vs" finds
    // "vault scoping".
    const needle = q.toLowerCase().replace(/\s+/g, "");
    const scored = all
      .map((i) => ({ i, s: score(needle, i.label.toLowerCase()) }))
      .filter((x) => x.s > 0)
      .sort((a, b) => b.s - a.s);
    return scored.slice(0, 9).map((x) => x.i);
  }, [q, fleet, orgs]);

  useEffect(() => setAt(0), [q]);

  if (!open) return null;

  const choose = (i?: Item) => {
    if (!i) return;
    i.run();
    onClose();
  };

  return (
    <div
      className="fixed inset-0 z-(--z-sheet) flex items-start justify-center bg-scrim pt-[14vh] backdrop-blur-[2px]"
      onMouseDown={onClose}
    >
      <div
        className="w-[560px] overflow-hidden rounded-2xl bg-panel shadow-(--shadow-float)"
        onMouseDown={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2 border-b border-line-soft px-3.5">
          <Search className="h-3.5 w-3.5 shrink-0 text-mute" strokeWidth={2} />
          <input
            ref={input}
            value={q}
            onChange={(e) => setQ(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") onClose();
              if (e.key === "ArrowDown") {
                e.preventDefault();
                setAt((n) => Math.min(n + 1, items.length - 1));
              }
              if (e.key === "ArrowUp") {
                e.preventDefault();
                setAt((n) => Math.max(n - 1, 0));
              }
              if (e.key === "Enter") choose(items[at]);
            }}
            placeholder="Go to a session, or run something"
            className="h-11 flex-1 bg-transparent text-body text-bone placeholder:text-mute focus:outline-none"
          />
        </div>

        <div className="scroll-slim max-h-[52vh] overflow-y-auto p-1.5">
          {items.length === 0 && <div className="px-2 py-3 text-ui text-mute">Nothing matches.</div>}
          {items.map((i, n) => (
            <Fragment key={i.id}>
              {/* **Grouped, not one flat list.** A workspace and a place to go
                  are different kinds of answer, and a reader scanning for one
                  should not have to read the other. The heading appears at the
                  first item of its kind and nowhere else. */}
              {i.kind !== items[n - 1]?.kind && <p className="klab">{i.kind === "session" ? "Workspaces" : "Go to"}</p>}
              <button
                onMouseEnter={() => setAt(n)}
                onClick={() => choose(i)}
                data-on={n === at}
                className="row w-full text-left"
                style={{ gridTemplateColumns: "18px 1fr auto", height: "32px" }}
              >
                <span className="text-micro font-mid text-mute" style={{ fontFamily: "var(--font-narrow)" }}>
                  {i.mark ?? "›"}
                </span>
                <span className="flex min-w-0 items-baseline gap-2">
                  <span className={`truncate text-ui ${n === at ? "text-bone" : "text-text"}`}>{i.label}</span>
                  {i.hint && <span className="truncate text-meta text-mute">{i.hint}</span>}
                </span>
                {n === at && <CornerDownLeft className="h-3 w-3 text-dim" strokeWidth={2} />}
              </button>
            </Fragment>
          ))}
        </div>

        {/* The keys, and the one fact about this list that is not obvious:
            it spans every connected Firetower, and the mark says whose. */}
        <div className="kfoot">
          <span className="flex items-center gap-1.5">
            <span className="keycap">↑↓</span> move
          </span>
          <span className="flex items-center gap-1.5">
            <span className="keycap">⏎</span> open
          </span>
          <span className="flex items-center gap-1.5">
            <span className="keycap">Esc</span> close
          </span>
          <span className="ml-auto">Results from every Firetower. The mark says whose.</span>
        </div>
      </div>
    </div>
  );
}

/** Subsequence, rewarding runs and word starts. Enough to feel right. */
function score(needle: string, hay: string): number {
  let s = 0;
  let at = -1;
  let run = 0;
  for (const ch of needle) {
    const found = hay.indexOf(ch, at + 1);
    if (found === -1) return 0;
    run = found === at + 1 ? run + 1 : 0;
    s += 1 + run * 2 + (found === 0 || hay[found - 1] === " " ? 3 : 0);
    at = found;
  }
  return s;
}
