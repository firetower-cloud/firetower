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
 * ## Nothing here creates an organisation
 *
 * The control opens the billing site and makes no request of this Firetower.
 * `provisioning.rs` rejected letting a tenant mint tenants, and a *Set one
 * up* that called an endpoint here would be that decision undone by a button.
 * What creates the organisation is billing, server to server, through
 * `POST /api/v1/organizations/for-existing-account` and the provisioning
 * credential.
 */
import { useMutation } from "@tanstack/react-query";
import { Building2 } from "lucide-react";
import { useLogout } from "~/api/generated/auth/auth";
import { useBackendKey, dropCache } from "~/backend";
import { openExternal } from "~/open";
import { forget } from "~/servers";
import * as copy from "~/ui/org-copy";

/**
 * The host of the billing address, for the sentence that says where.
 *
 * `firetower.com` from `https://firetower.com/new-organisation`, which is the
 * approved drawing's sentence exactly. A deployment that sells from somewhere
 * else says somewhere else rather than naming a site it is not.
 *
 * Exported and pure because the alternative is a test that reads a sentence
 * off the DOM to find out whether a URL was parsed.
 */
export function siteOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    /* The server refuses to start on a value that is not an absolute http(s)
       URL — `billing::from_env` — so this is unreachable through a Firetower.
       Falling back to the whole string beats drawing a sentence with a hole
       in it. */
    return url;
  }
}

export function NoOrganisation({
  /** The address on this account, which both sentences name. */
  email,
  /** Where somebody pays, or null where nothing is sold here. */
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
            <button
              data-testid="org-unplaced-create"
              onClick={() => void openExternal(billingUrl)}
              className="btn primary go"
            >
              {copy.SET_ONE_UP}
            </button>
            {/* Under the control rather than over it: it is what happens
                after the press, and the press is the thing being decided. */}
            <p className="alt" data-testid="org-unplaced-where">
              {copy.paidOn(siteOf(billingUrl))}
            </p>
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
