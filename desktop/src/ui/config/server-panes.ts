/**
 * What `This Firetower` holds, and the only place its order is decided.
 *
 * The deployment pane grew sub-panes because the operator's half of
 * configuration grew: it was one screen of facts, and the mail path is a
 * second screen of settings that is nobody else's. `panes.ts` makes the same
 * argument for the configuration index at the level above — *here rather than
 * in the component because two files need it* — and this is that argument one
 * level down. The nav draws this; `Deployment.tsx` maps a row to a component.
 *
 * ## Why Mail is in here and Single sign-on is not
 *
 * They look like the same kind of thing and they are owned by different
 * people, which is the whole of the answer:
 *
 * | | Whose | Where |
 * |---|---|---|
 * | Mail | the operator's — **we** run the mail path in cloud | here, and absent for a hosted tenant |
 * | Single sign-on | the organisation's — each customer registers their own Google client | beside `Sign-in` in the Organisation panes |
 *
 * Single sign-on moved out as a consequence of dropping the broker. While one
 * shared Google application served every hosted tenant, a tenant never needed
 * to reach that configuration and operator-only was right. Now that each
 * customer registers their own client, they must — and they never see this
 * pane. The asymmetry is deliberate rather than an inconsistency: one is ours
 * to run, the other is theirs to own.
 *
 * ## An unfilled slot is listed here and drawn nowhere
 *
 * `filled: false` is a slot that exists in this table and has no component
 * yet. **It is not navigable**, because a row that opens a blank page is a
 * dead end somebody ships by accident; it is here so that filling it is one
 * line rather than a search, and so that a reader can see what is coming.
 *
 * Both slots are filled now. The mechanism stays because it is what made
 * joining T1's pane to this navigation three one-line edits instead of a
 * search — and because `Single sign-on` is a second-slice pane that will want
 * it. Note that it does **not** go here: it moved to the Organisation panes
 * beside `Sign-in` when the broker was dropped, for the reason in the table
 * above.
 */
export type ServerPane = {
  /** The segment after `server`. Empty for the pane itself. */
  at: string;
  label: string;
  /** Whether anything draws it yet. See above. */
  filled: boolean;
};

export const INSIDE: ServerPane[] = [
  { at: "", label: "Deployment", filled: true },
  /* Filled at integration. It was a named empty slot while T1 built `Mail`
     as a standalone component with no routing of its own — which is what made
     wiring it the three one-line edits it turned out to be: this `true`, the
     `case` in `Deployment.tsx`, and deleting the placeholder render at the
     foot of that pane. */
  { at: "mail", label: "Mail", filled: true },
];

/** The slots with something behind them, in order. */
export const FILLED = INSIDE.filter((p) => p.filled);

/**
 * Which slot an address means, falling back rather than drawing nothing.
 *
 * The same rule as `paneAt` one level up: an address from an older build, or
 * one somebody typed, lands on a real screen. `mail` falls back to Deployment
 * while its slot is unfilled, so the address T1's work will answer is not a
 * blank page in the meantime.
 */
export function insideAt(at: string | null | undefined): string {
  const asked = at ?? "";
  return FILLED.some((p) => p.at === asked) ? asked : "";
}
