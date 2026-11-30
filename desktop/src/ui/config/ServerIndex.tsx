/**
 * `This Firetower`'s own index, in the page it indexes.
 *
 * The deployment pane holds more than one screen now, and there is no rail row
 * for a sub-pane — so this is the only way between them, the same job
 * `SettingsIndex` does for the panes Settings owns and drawn as the same
 * component: groups stacked over their items, plain text with an underline,
 * no icons. Two indexes that looked different would be two conventions for
 * one idea.
 *
 * **Gated on the path rather than passed a flag**, which is `SettingsIndex`'s
 * reason and holds here for the same words: a sub-pane is navigable the moment
 * it is in `INSIDE` and nobody has to remember to thread a prop through
 * `Section`.
 *
 * ## And nothing at all while there is one
 *
 * `FILLED` is one entry until the mail pane lands, and **an index of one is
 * not an index** — it is a group label and a single tab, above the page it is
 * already on, pointing at where you are. `SettingsIndex` reached the same
 * conclusion from the other direction, having lost panes rather than waiting
 * for them, and the count is written rather than the list deleted for exactly
 * this case: the day the second slot is filled, the index appears without
 * anybody having to notice it should.
 */
import { navigate, usePathname } from "~/shims/next-navigation";
import { paneAt } from "~/ui/config/panes";
import { FILLED, insideAt } from "~/ui/config/server-panes";

export function ServerIndex() {
  const path = usePathname();
  if (paneAt(path) !== "server") return null;
  // An index of one is a tab pointing at the page under it. See above.
  if (FILLED.length < 2) return null;

  const at = insideAt(path.split("/").filter(Boolean)[2]);

  return (
    <nav className="snav" aria-label="This Firetower">
      <div className="sgroup">
        <span className="slabel">This Firetower</span>
        <span className="sitems">
          {FILLED.map((p) => (
            <button
              key={p.at}
              onClick={() => navigate(`/configuration/server${p.at ? `/${p.at}` : ""}`)}
              aria-current={p.at === at ? "page" : undefined}
              className="sitem"
            >
              {p.label}
              {p.at === at && <span className="ul" />}
            </button>
          ))}
        </span>
      </div>
    </nav>
  );
}
