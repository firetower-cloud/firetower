/**
 * The verb that adds a machine — one verb or two, depending on whether this
 * installation has anything to rent.
 *
 * ## The collapsed state is the one that matters
 *
 * **With no supplier, `Add a machine` goes straight to the connect sheet.**
 * No menu, no chevron, no single-item list. A menu with one item in it adds
 * a click to something that was previously immediate, and that is the
 * regression a self-hoster reports — row 2 of the no-regression gate, and
 * `the_menu_collapses_with_no_supplier` is it asserted.
 *
 * It is also **absent, not disabled**. There is no greyed-out *Create a
 * cloud machine* with "available on Firetower Cloud" beneath it, and no
 * quieter second line on the empty screen hinting machines can be bought.
 * The AGPL build does not advertise, and a control that is drawn and then
 * refused teaches people not to trust the controls.
 *
 * ## There is no quota badge, and that is a decision
 *
 * The prototype puts `2 left` on *Connect one you own* — the verb the plan
 * ceiling actually bounds — so that a rented machine is *visibly* not
 * consuming it and nothing anywhere has to say so. Good device, and it
 * depends on the ceiling being real.
 *
 * **It is not.** `max_machines` is seeded, copied onto the tenant, drawn on
 * a plan card and used as the ceiling of a usage gauge, and enforced by
 * nothing: a customer can attach fifty machines today. Drawing the badge
 * has no good exit from there. A badge that *stops* somebody at zero starts
 * enforcing a limit nobody decided to enforce, arriving as a side effect of
 * a machines feature; a badge that does not stop them is a lie, and the
 * first person to test it stops believing the rest of the screen.
 *
 * So the distinction goes **unstated rather than stated wrongly**. The
 * entitlement is still carried on the catalogue, so if the ceiling is ever
 * made real the badge is a small addition rather than a route.
 *
 * Strings are `./machines-copy`, lifted from the approved prototype. Prices
 * come from the catalogue with their own currency and are rendered by
 * `~/api/money`; there is no currency symbol anywhere in this file.
 */
import { useState } from "react";
import { ChevronDown, Cloud, Plus, Server as ServerIcon } from "lucide-react";
import { Icon, MenuItem } from "~/components/ui";
import { Pop } from "~/ui/Pop";
import * as copy from "~/ui/config/machines-copy";
import { cheapest, cheapestRate, perHourAndMonth } from "~/api/money";
import type { Shape } from "~/api/generated/model";

/**
 * Whether this installation rents machines, and whether this person may.
 *
 * One boolean off `/auth/me`, answering the one question the interface
 * asks. It is **not** a security boundary — `docs/which-surface.md` is
 * explicit — and every one of the four routes refuses on its own.
 */
export type CanRent = boolean;

export function AddMachineVerb({
  canRent,
  shapes,
  attachedLeft,
  onConnect,
  onCreate,
  look = "primary",
}: {
  canRent: CanRent;
  /** The catalogue, for the *From …* line. Empty is fine and silent. */
  shapes: Shape[];
  /**
   * How many more machines this plan allows somebody to attach.
   *
   * **`undefined` draws nothing, and that is the designed failure.** The
   * count is a tenant entitlement that nothing on this side knows yet —
   * firetower has never been told `max_machines` — so until the catalogue
   * carries one, this slot is simply absent rather than empty or zero.
   *
   * The badge exists to make a rented machine *visibly* not consume the
   * attach quota. If the number never arrives, that distinction goes
   * unstated, which is the right way to lose it: a quota stated wrongly on
   * the verb that bounds it is worse than one not stated at all.
   *
   * **Nothing here enforces it.** Drawing a ceiling and refusing on it are
   * different decisions, and whether a number that may have been advertised
   * and unenforced starts restricting existing customers is not this
   * component's to take.
   */
  attachedLeft?: number;
  onConnect: () => void;
  onCreate: () => void;
  look?: "primary" | "boxed";
}) {
  const [at, setAt] = useState<HTMLElement | null>(null);
  const className = look === "primary" ? "btn primary" : "control border border-line bg-panel text-ui text-bone hover:bg-overlay";

  /* **Collapsed.** The whole of row 2: one verb, one press, the sheet the
     machine is added in. Not a menu with the second item hidden — there is
     no menu at all, and no chevron to suggest there might be. */
  if (!canRent) {
    return (
      <button onClick={onConnect} className={className}>
        <Icon of={Plus} size={look === "primary" ? 14 : 12} />
        Add a machine
      </button>
    );
  }

  // The floor of each column, not one shape's pair — see
  // `CreateCloudMachine`'s `kinds`, which makes the same choice.
  const from = cheapest(shapes.map((s) => s.pricePerMonth));
  const fromHour = cheapestRate(shapes.map((s) => s.pricePerHour));

  return (
    <div>
      <button
        type="button"
        className={className}
        aria-haspopup="menu"
        aria-expanded={at !== null}
        onClick={(e) => setAt(at ? null : e.currentTarget)}
      >
        <Icon of={Plus} size={look === "primary" ? 14 : 12} />
        Add a machine
        <ChevronDown className="h-4 w-4" strokeWidth={1.75} />
      </button>
      {at && (
        <Pop anchor={at} onClose={() => setAt(null)}>
          <div className="w-72 py-1">
            <MenuItem
              onClick={() => {
                setAt(null);
                onConnect();
              }}
            >
              <span className="flex w-full items-center gap-2.5">
                <ServerIcon className="h-4 w-4 shrink-0 text-dim" strokeWidth={1.5} />
                <span className="flex min-w-0 flex-1 flex-col">
                  <span className="text-ui text-bone">{copy.CONNECT_ONE_YOU_OWN}</span>
                  <span className="text-meta text-mute">{copy.OVER_SSH}</span>
                </span>
              </span>
            </MenuItem>
            <MenuItem
              onClick={() => {
                setAt(null);
                onCreate();
              }}
            >
              <span className="flex w-full items-center gap-2.5">
                <Cloud className="h-4 w-4 shrink-0 text-dim" strokeWidth={1.5} />
                <span className="flex min-w-0 flex-1 flex-col">
                  <span className="text-ui text-bone">{copy.CREATE_A_CLOUD_MACHINE}</span>
                  {/* Silent when the catalogue is empty or spans currencies:
                      a *From* line with no figure, or with a figure in a
                      currency somebody is not paying in, is worse than none. */}
                  {from && <span className="text-meta text-mute">{copy.from(perHourAndMonth(fromHour, from))}</span>}
                </span>
              </span>
            </MenuItem>
          </div>
        </Pop>
      )}
    </div>
  );
}
