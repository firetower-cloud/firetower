/**
 * What stands between the work surface and a membership that has ended.
 *
 * `Gate` is the precedent and the difference is deliberate: a password that
 * must be replaced and a server mid-setup are doors, so the gate replaces the
 * rail with them. This is not a door. The rail stays, because the control at
 * the top of it is what this surface is explaining, and the destinations are
 * where the organisations you are still in will take you.
 *
 * Only what belongs to the organisation is replaced — the work, and the panel
 * beside it, which `Rail` drops for the same reason. Every read behind both
 * is refused now.
 */
import { useMutation } from "@tanstack/react-query";
import { useLogout } from "~/api/generated/auth/auth";
import { useBackendKey, dropCache } from "~/backend";
import { forget } from "~/servers";
import { OrgRevoked } from "~/ui/OrgSwitcher";
import { useOrgs } from "~/ui/orgs";

export function OrgGate({ onSignOut, children }: { onSignOut: () => void; children: React.ReactNode }) {
  const { chrome } = useOrgs();
  const key = useBackendKey();
  const logout = useLogout();

  /* The same act the profile menu's row performs, and the same order: the
     session is revoked on the server first, then this client forgets it.
     A refusal on the way out is swallowed — a token the server has already
     stopped accepting is the case this is being used for. */
  const leave = useMutation({
    mutationFn: async () => {
      await logout.mutateAsync(undefined as never).catch(() => {});
      forget(key);
      dropCache(key);
    },
    onSuccess: onSignOut,
  });

  if (chrome.at !== "gone") return <>{children}</>;
  return <OrgRevoked lost={chrome.lost} others={chrome.others} onSignOut={() => leave.mutate()} />;
}
