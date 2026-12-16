/**
 * Signed in, in an organisation, and holding no seat.
 *
 * ## The one hard stop in this design, and everywhere else offers
 *
 * Three places have to enforce a seat count and they do not all refuse.
 * Inviting somebody **offers** — the sheet carries the cost and the submit
 * does both acts. Adding somebody directly **offers**, for the same reason.
 * Signing in with no seat is the one that stops.
 *
 * **An offer needs somebody who can accept it.** The administrator inviting
 * can; the person signing in cannot — they have no authority to spend their
 * employer's money and no way to see the bill. So this is the one place the
 * project's rule applies in full: a hard, legible stop with the way forward
 * attached, and the way forward is a **person** rather than a screen,
 * because there is no screen this reader can reach.
 *
 * ## It is reachable, and rarely
 *
 * A seat is held from the moment an invitation is sent, so somebody
 * accepting an invitation is never turned away — theirs was spent when it
 * was sent, and `billing::seats` holds that. What reaches this door is a
 * seat count and a member count that disagree: a directory that provisions
 * people, or an organisation whose seat count was reduced at the provider
 * rather than through the sheet that refuses to take an occupied seat.
 *
 * ## It is a door, not a gate
 *
 * `NoOrganisation`'s arrangement exactly, and for its reason: the rail is
 * not drawn, because every destination behind it is a refusal waiting. The
 * two screens are the same `.first` card with their two strings written to
 * the same shape — `NO_ORGANISATION` / `askForAnInvitation` become
 * `noSeatAt` / `ASK_FOR_A_SEAT`.
 *
 * **Sign out is the only control on the surface.** There is nothing else
 * this reader can press that would do anything.
 */
import { useMutation } from "@tanstack/react-query";
import { Building2 } from "lucide-react";
import { useLogout } from "~/api/generated/auth/auth";
import { useBackendKey, dropCache } from "~/backend";
import { forget } from "~/servers";
import * as copy from "~/ui/config/billing-copy";

export function NoSeat({
  /** The organisation, which the heading names. */
  org,
  onSignOut,
}: {
  org: string;
  onSignOut: () => void;
}) {
  const key = useBackendKey();
  const logout = useLogout();

  /* The same act the profile menu's row performs, and the same order as
     `NoOrganisation`'s: the session is revoked on the server first, then
     this client forgets it. A refusal on the way out is swallowed — a token
     the server has already stopped accepting is one of the cases this is
     used in. */
  const leave = useMutation({
    mutationFn: async () => {
      await logout.mutateAsync(undefined as never).catch(() => {});
      forget(key);
      dropCache(key);
    },
    onSuccess: onSignOut,
  });

  return (
    <div className="first" data-testid="no-seat">
      <div className="card">
        <span className="mk" aria-hidden="true">
          <Building2 className="h-6 w-6" strokeWidth={1.75} />
        </span>

        <h1>{copy.noSeatAt(org)}</h1>
        <p>{copy.ASK_FOR_A_SEAT}</p>

        <button
          data-testid="no-seat-signout"
          disabled={leave.isPending}
          onClick={() => leave.mutate()}
          className="alt mt-6 block w-full bg-transparent hover:text-bone"
        >
          {copy.SIGN_OUT}
        </button>
      </div>
    </div>
  );
}
