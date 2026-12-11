/**
 * What stands between the app and having no organisation to read.
 *
 * Two states now, and they are different surfaces: a membership that **has
 * ended**, which `OrgRevoked` names, and never having had one, which
 * `NoOrganisation` says plainly. `orgChrome` keeps them apart and asks the
 * first one first — somebody who watched an organisation go is owed its name.
 *
 * Above the `Stack` rather than inside a screen, because there is no screen
 * behind those tabs whose reads survive: the organisation they all read from
 * has gone, or was never there. See `OrgRevoked` for why that differs from
 * the desk, which keeps its rail.
 *
 * **This is the phone's whole answer to signing up.** `Gate` is the desk's
 * and this client has none, which is why the no-organisation state has to be
 * handled on this surface rather than in front of it.
 */
import { useMe } from "~/api/generated/auth/auth";
import { OrgRevoked } from "~/ui/OrgRevoked";
import { NoOrganisation } from "~/ui/NoOrganisation";
import { useOrgs } from "~/api/orgs";

export function OrgGate({ children }: { children: React.ReactNode }) {
  const { chrome } = useOrgs();
  const me = useMe();
  if (chrome.at === "gone") {
    return <OrgRevoked lost={chrome.lost} others={chrome.others} />;
  }
  /* **Signed in and a member of nothing**, which is what a signup leaves and
     what an invitation withdrawn between the code and the password has
     always left. The desk answers it in `Gate`, which this client does not
     have; here it is the same surface as a revocation and the screen says
     the difference. Without it the five tabs each ask a question the server
     refuses and the chip names the Firetower as though it were where you
     are. */
  if (chrome.at === "unplaced") {
    return <NoOrganisation email={me.data?.user?.email ?? ""} />;
  }
  return <>{children}</>;
}
