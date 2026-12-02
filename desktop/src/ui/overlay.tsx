/**
 * Where a modal sheet mounts: the body, never where it was opened from.
 *
 * **A sheet rendered in place is only as high as its ancestors allow.** A
 * `z-index` on any ancestor opens a stacking context, and a child cannot
 * escape it however large its own `z-index` is — so a sheet at `z-60` inside
 * a header at `z-1` paints at the header's level and whatever follows in the
 * document covers it. The sheet looks open and its footer cannot be clicked,
 * which reads as a dead button rather than as a sheet behind something.
 *
 * That is not hypothetical: the project page's `.ptop` is `position:
 * absolute; z-index: 1`, and the sharing sheet opened from the chip in it was
 * covered by the composer below at every width under 1920. The map drawer
 * (`.mapdrawer`, `z-index: 31`) traps the same sheet opened from a profile.
 *
 * So the rule is the mount point, not a bigger number: a portal to
 * `document.body` has no ancestor to be trapped by, and the next `z-index`
 * somebody adds above a sheet cannot reach it.
 *
 * **Returned in place where there is no document.** The suite renders to
 * static markup in Node, and `renderToStaticMarkup` cannot render a portal at
 * all — an unconditional one would make every sheet untestable, and a test
 * that cannot see the thing it is about is the kind that passes while the
 * screen is broken.
 */
import type { ReactNode } from "react";
import { createPortal } from "react-dom";

export function overlay(sheet: ReactNode): ReactNode {
  return typeof document === "undefined" ? sheet : createPortal(sheet, document.body);
}
