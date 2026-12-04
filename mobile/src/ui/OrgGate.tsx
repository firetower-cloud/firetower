/**
 * What stands between the app and a membership that has ended.
 *
 * Above the `Stack` rather than inside a screen, because there is no screen
 * behind those tabs whose reads survive: the organisation they all read from
 * has gone. See `OrgRevoked` for why that differs from the desk, which keeps
 * its rail.
 */
import { OrgRevoked } from "~/ui/OrgRevoked";
import { useOrgs } from "~/api/orgs";

export function OrgGate({ children }: { children: React.ReactNode }) {
  const { chrome } = useOrgs();
  if (chrome.at !== "gone") return <>{children}</>;
  return <OrgRevoked lost={chrome.lost} others={chrome.others} />;
}
