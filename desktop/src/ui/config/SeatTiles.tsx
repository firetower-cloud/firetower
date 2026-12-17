/**
 * Seats, drawn as occupancy — at two sizes.
 *
 * A tile per seat. The held ones carry who holds them; the empty ones are
 * dashed, and **the empty ones are the control** — pressing one opens the
 * invitation sheet. That is the owner's model drawn literally: *available
 * seats*, and *assign a seat* by inviting somebody.
 *
 * A number could have been drawn — *3 of 5 seats used* with a meter under it
 * — and it was rejected for one reason: **a meter has nowhere to press.**
 * The empty seats are the affordance, so they have to be objects rather than
 * the unfilled part of a bar.
 *
 * **Told apart by the mark and the border, never by a hue.** `STYLE.md`:
 * *"anything new is identified by shape, weight, or position — never by a
 * new hue."* Ember is the only loud thing in this product and a seat grid is
 * not an alarm.
 *
 * ## Two components, one model
 *
 * [`Seats`] is the grid the pane and the reduce sheet draw. [`SeatStrip`] is
 * the same thing at 28px, which the invitation sheet carries above its
 * address field — so both sheets show the same picture: the mark about to be
 * filled, and the empty ones left after it.
 *
 * The arithmetic for both is in `config/seats.ts`, which is the one place
 * this client says `held = members + outstanding invitations`.
 */
import { Mail, Plus } from "lucide-react";
import { Avatar, Icon } from "~/components/ui";
import type { Invitation } from "~/api/generated/model/invitation";
import type { User } from "~/api/generated/model/user";
import * as copy from "~/ui/config/billing-copy";
import { free, grid, held, strip } from "~/ui/config/seats";

/**
 * The grid: one child per seat, always.
 *
 * `onAssign` is what an empty tile opens. The reduce sheet passes none —
 * there, an empty seat is the thing being given back rather than a door to
 * fill it, and a dashed box in a grid of faces needs no word to be read as
 * an empty chair.
 */
export function Seats({
  users,
  invitations,
  cap,
  seatPrice,
  onAssign,
  testId = "seat-grid",
}: {
  users: User[];
  invitations: Invitation[];
  /** The seat count this grid is standing on. The stepper moves it. */
  cap: number;
  /** What one more costs a month, for the tile that buys one. */
  seatPrice?: string;
  onAssign?: () => void;
  testId?: string;
}) {
  const inert = !onAssign;
  const tiles = grid(users, invitations, cap, { withAdd: !inert });
  return (
    <div className="seats" data-testid={testId}>
      {tiles.map((tile) => {
        if (tile.held === "member") {
          /* Inert. Roles, passwords and removal are People's, and a second
             place to do them is a second place to keep right. */
          return (
            <div key={tile.key} className="seat" data-held="member" data-testid={`seat-held-${tile.key}`}>
              <Avatar name={tile.name} size={24} />
              <span className="tx">
                <b>{tile.name}</b>
              </span>
            </div>
          );
        }
        if (tile.held === "invited") {
          /* A seat held by an invitation that is out. Withdrawing frees it,
             from People, with no money moving — which is what makes holding
             one at send safe. */
          return (
            <div
              key={tile.key}
              className="seat"
              data-held="invited"
              data-testid={`seat-invited-${tile.key}`}
            >
              <span className="g">
                <Icon of={Mail} size={16} />
              </span>
              <span className="tx">
                <b>{tile.email}</b>
                <s>{copy.INVITED}</s>
              </span>
            </div>
          );
        }
        if (tile.held === "free") {
          const n = tile.key.slice("free-".length);
          return inert ? (
            <div key={tile.key} className="seat" data-held="free" data-testid={`seat-free-${n}`} />
          ) : (
            <button
              key={tile.key}
              type="button"
              className="seat"
              data-held="free"
              data-testid={`seat-free-${n}`}
              onClick={onAssign}
            >
              <span className="g">
                <Icon of={Plus} size={16} />
              </span>
              <span className="tx">
                <b>{copy.ASSIGN_A_SEAT}</b>
              </span>
            </button>
          );
        }
        /* **The one tile in the grid that spends money**, in the position a
           free tile would be in, and it carries the price for that reason:
           two identical dashed tiles that cost nothing and $15 is how
           somebody buys a seat with their muscle memory. */
        return (
          <button
            key={tile.key}
            type="button"
            className="seat"
            data-held="free"
            data-testid="seat-add"
            onClick={onAssign}
          >
            <span className="g">
              <Icon of={Plus} size={16} />
            </span>
            <span className="tx">
              <b>{copy.ADD_A_SEAT}</b>
              {seatPrice ? <s>{copy.perMonth(seatPrice)}</s> : null}
            </span>
          </button>
        );
      })}
    </div>
  );
}

/**
 * The grid at the size a sheet can carry.
 *
 * Four kinds of mark and nothing in it is a word. **The count is the
 * drawing**: no number, no meter and no *"leaving 2"*.
 *
 * **There is no dashed mark after the solid one on the last free seat**, and
 * that is the whole of how the sheet says this is the last. Nothing is
 * announced, nothing turns amber and no line appears — which is also why
 * somebody sending two invitations in a row is not ambushed by the second:
 * the strip ran out in front of them on the first.
 *
 * **`role="img"` with a label, and every mark `aria-hidden`.** A row of
 * discs reads as nothing at all aloud, so the label is the one place this
 * design states the count and the consequence in words. The opposite call
 * from the accrual bar's, for the opposite reason: both of that bar's
 * numbers are already text.
 */
export function SeatStrip({
  users,
  invitations,
  seats,
  typed,
  adding,
}: {
  users: User[];
  invitations: Invitation[];
  seats: number;
  /** The address as it is being typed. The strip answers the field. */
  typed: string;
  /** Whether this sheet is buying the seat it is about to fill. */
  adding: boolean;
}) {
  const marks = strip(users, invitations, seats, typed);
  const freeNow = free(seats, held(users, invitations));
  return (
    <div className="fld" data-testid="invite-seats">
      <span className="text-ui text-bone">{copy.SEATS}</span>
      <div
        className="seatline"
        role="img"
        data-testid="invite-seat-strip"
        aria-label={`${copy.freeOfSeats(freeNow, seats)} ${adding ? copy.ADDS_ONE : copy.TAKES_ONE}`}
      >
        {marks.map((mark, n) => {
          if (mark.held === "member") {
            return (
              <span
                key={mark.key}
                className="s"
                data-held="member"
                data-testid={`invite-seat-held-${n}`}
                aria-hidden="true"
              >
                {mark.mark}
              </span>
            );
          }
          if (mark.held === "invited") {
            return (
              <span
                key={mark.key}
                className="s"
                data-held="invited"
                data-testid={`invite-seat-invited-${n}`}
                aria-hidden="true"
              >
                <Icon of={Mail} size={12} />
              </span>
            );
          }
          if (mark.held === "fold") {
            return (
              <span
                key={mark.key}
                className="s"
                data-held="fold"
                data-testid="invite-seat-fold"
                aria-hidden="true"
              >
                +{mark.count}
              </span>
            );
          }
          if (mark.held === "taking") {
            /* **The seat this sheet is about to fill.** Solid where the
               empty ones are dashed, and it carries the initial of the
               address as it is typed — the closest a screen gets to showing
               a consequence before it happens. */
            return (
              <span
                key={mark.key}
                className="s"
                data-held="taking"
                data-testid="invite-seat-taking"
                aria-hidden="true"
              >
                {mark.mark ?? <Icon of={Plus} size={12} />}
              </span>
            );
          }
          const n2 = mark.key.slice("free-".length);
          return (
            <span
              key={mark.key}
              className="s"
              data-held="free"
              data-testid={`invite-seat-free-${n2}`}
              aria-hidden="true"
            />
          );
        })}
      </div>
    </div>
  );
}
