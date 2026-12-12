/**
 * Signed in, and in no organisation.
 *
 * ## It is a door, not a gate, and that is the decision to read first
 *
 * `OrgGate` is the surface that looks like this one and it is **not** the
 * precedent. It keeps the rail, and its own documentation says why: *"the
 * destinations are where the organisations you are still in will take you."*
 * That is true for a revoked membership and false at zero. With no
 * organisation at all, seven live destinations are seven refusals waiting,
 * and every one of them fires an organisation-scoped read on the way — against
 * a session that resolves no organisation, which is the one state the product
 * has never been in.
 *
 * So this goes in `Gate`'s chain beside `Setup` and `ReplacePassword`, which
 * already replace everything, and for their reason: it is a door rather than
 * an explanation. The rail is not drawn, so there is no `org-control` on this
 * screen — the approved drawing's state table says *absent*, and that is the
 * shape rather than a styling choice.
 *
 * ## Two states, and which one you get is about this deployment
 *
 * **Where organisations can be bought**, there is something to do and the
 * screen says so: the heading is the act, the control hands off to billing,
 * and the line under it says that a payment is involved and that it happens
 * somewhere else. Every string is the approved drawing's, character for
 * character.
 *
 * **Where they cannot** — every self-hosted installation, and the phone — the
 * only thing a person can do is wait for somebody to invite them. The drawing
 * does not name this state and its heading cannot be borrowed: *Set up an
 * organisation* over a screen with no way to set one up is a promise the
 * surface does not keep. `NO_ORGANISATION` and `askForAnInvitation` are that
 * state's own words and are new in this ticket.
 *
 * It is reachable without signup and was before this release:
 * `api::auth::choose_first_password` logs *"chose a first password, and
 * belongs to no organisation"* for anybody whose invitation was withdrawn or
 * expired while they were reading their code. What they saw was the setup
 * wizard, naming an organisation they are not in.
 *
 * ## Nothing here creates an organisation, and that is still true
 *
 * The control routes; it makes no request. What creates the organisation is
 * `BuyOrganisation`'s first step, three screens along, and the decision it
 * reverses is named there rather than smuggled: `provisioning.rs` rejected
 * letting a tenant mint tenants, under two surfaces where billing was the
 * system of record and called *in* with a provisioning credential. That
 * console is deleted, so there is no outside caller left — the choice is not
 * between a button and billing, it is between a button and nobody. What
 * remains of the guard is the rule on the route: an account with no
 * organisation may create exactly one, and becomes its administrator. The
 * call that does it is `POST /api/v1/organizations/for-me`, and it is made
 * three screens away from here rather than by this control.
 */
import { useMutation } from "@tanstack/react-query";
import { Building2 } from "lucide-react";
import { useLogout } from "~/api/generated/auth/auth";
import { useBackendKey, dropCache } from "~/backend";
import { navigate } from "~/shims/next-navigation";
import { forget } from "~/servers";
import * as copy from "~/ui/org-copy";

/* `siteOf` was here, and went with `copy.paidOn`. Nothing parses the billing
   address any more, because nothing is sent to it: the control routes to the
   first step of a flow on this surface, and `billingUrl` is now read only as
   a flag. */

export function NoOrganisation({
  /** The address on this account, which both sentences name. */
  email,
  /**
   * Whether this deployment sells organisations.
   *
   * **A flag, and no longer an address to open.** It was both; nothing opens
   * it now, because the control routes to step 1 of a flow on this surface.
   * Kept as the URL rather than narrowed to a boolean because `/bootstrap`
   * answers a URL and narrowing it here would be this component having an
   * opinion about the contract.
   */
  billingUrl,
  onSignOut,
}: {
  email: string;
  billingUrl: string | null;
  onSignOut: () => void;
}) {
  const key = useBackendKey();
  const logout = useLogout();

  /* The same act the profile menu's row performs, and the same order as
     `OrgGate`'s: the session is revoked on the server first, then this client
     forgets it. A refusal on the way out is swallowed — a token the server
     has already stopped accepting is one of the cases this is used in. */
  const leave = useMutation({
    mutationFn: async () => {
      await logout.mutateAsync(undefined as never).catch(() => {});
      forget(key);
      dropCache(key);
    },
    onSuccess: onSignOut,
  });

  return (
    <div className="first">
      <div className="card">
        <span className="mk" aria-hidden="true">
          <Building2 className="h-6 w-6" strokeWidth={1.75} />
        </span>

        <h1 data-testid="org-unplaced">
          {billingUrl ? copy.SET_UP_AN_ORGANISATION : copy.NO_ORGANISATION}
        </h1>
        <p data-testid="org-unplaced-wait">
          {billingUrl ? copy.orWait(email) : copy.askForAnInvitation(email)}
        </p>

        {billingUrl && (
          <>
            {/* **In-app, and no longer a browser.** The flow it routes to
                is `BuyOrganisation`, three steps along. The line that used to
                sit under this control — *You pay for it on firetower.com.* —
                is deleted rather than reworded, because it stopped being
                true: nothing leaves for a billing site any more, and the
                money fact it carried now lives on the card step where the
                amount is known. */}
            <button
              data-testid="org-unplaced-create"
              onClick={() => navigate("/organisation/pay")}
              className="btn primary go"
            >
              {copy.SET_ONE_UP}
            </button>
          </>
        )}

        <button
          data-testid="org-unplaced-signout"
          disabled={leave.isPending}
          onClick={() => leave.mutate()}
          className="alt block w-full bg-transparent hover:text-bone"
        >
          {copy.SIGN_OUT}
        </button>
      </div>
    </div>
  );
}
