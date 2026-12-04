/**
 * How much room the composer's bar actually has, so it can give things up in
 * a fixed order rather than all at once.
 *
 * **Measured on the bar, not on the viewport.** The same composer is drawn
 * with a panel open beside it and with the window maximised, and what decides
 * whether a label fits is the room the label has. A media query would hide
 * the context figure on a wide window with two panels open and keep it on a
 * narrow one with none.
 *
 * `compactLevel` in `rules.ts` holds the thresholds and the order; this is
 * only the measuring.
 */
import { useEffect, useState } from "react";
import type { RefObject } from "react";
import { compactLevel } from "./rules";

export function useCompact(of: RefObject<HTMLElement | null>): 0 | 1 | 2 | 3 {
  /* Starts at 0 — everything shown — because the first paint happens before
     anything has been measured, and a bar that starts stripped and fills in
     is a worse first frame than one that starts whole and gives up a word. */
  const [width, setWidth] = useState(1024);
  useEffect(() => {
    const el = of.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(([entry]) => setWidth(entry.contentRect.width));
    watch.observe(el);
    setWidth(el.getBoundingClientRect().width);
    return () => watch.disconnect();
  }, [of]);
  return compactLevel(width);
}
