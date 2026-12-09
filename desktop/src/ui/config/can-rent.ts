/**
 * Whether this installation rents machines, and whether this person may.
 *
 * **One question, one boolean, asked once.** `/auth/me` answers
 * `canRentMachines`, which is `true` only when this deployment has a machine
 * supplier *and* the person asking administers the organisation. Everything
 * in the interface that draws or hides the rent verb reads this and nothing
 * else.
 *
 * ## Why the catalogue is not the gate
 *
 * The obvious shortcut is to call `GET /api/v1/machines/shapes` and treat
 * its failure as "no supplier". That route is **not mounted** without one,
 * so on every self-hosted installation it is a 404 — and row 5 of the
 * no-regression gate says the catalogue must return absence cleanly and
 * never be an error state. Asking a route that is not there, on every fresh
 * install, every time somebody opens Machines, is the opposite of that.
 *
 * So the capability comes from a route every installation always serves, and
 * the catalogue is only ever read **after** the answer is yes. That is also
 * what makes the published contract safe: a generated method that is never
 * called does not 404.
 *
 * ## It is not a security boundary
 *
 * `docs/which-surface.md` is explicit that what the app draws does not stop
 * anybody calling the route behind it. `machines::permission` on the server
 * refuses every one of the four routes on its own, and would refuse just as
 * hard if this returned `true` on a machine that could not rent.
 */
import { useMe } from "~/api/generated/auth/auth";
import { useListShapes } from "~/api/generated/machines/machines";
import type { Shape } from "~/api/generated/model";

export function useCanRent(): { canRent: boolean; shapes: Shape[] } {
  const me = useMe();
  const canRent = me.data?.canRentMachines === true;

  /* **Only asked when the answer is yes.** `enabled: false` means a
     self-hosted installation never sends this request at all — not a request
     that fails quietly, not one that 404s into a cache. Nothing about
     renting leaves the client on an installation that does not rent. */
  const catalogue = useListShapes({ query: { enabled: canRent, staleTime: 60_000 } });

  return { canRent, shapes: catalogue.data ?? [] };
}
