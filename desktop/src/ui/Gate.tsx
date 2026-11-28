/**
 * What stands between a connected server and the app proper.
 *
 * Two things, answered here in order. A password the server will not accept
 * any work under is replaced on the spot — `ReplacePassword` is the form, and
 * once it is done the answer to the next question changes on its own. Then a
 * server that has not finished being set up shows the setup screen.
 *
 * Checked on every visit rather than at sign-in, because both are facts about
 * the server and both can become true under a running app: an administrator
 * can reset a password at any time, and the app would otherwise turn into a
 * wall of "could not reach the control plane" for a server answering perfectly.
 *
 * `/account` stays reachable while locked, because signing out and forgetting
 * the server live there and both are legitimate answers to being stuck.
 */
import { useGate } from "~/data";
import { usePathname } from "~/shims/next-navigation";
import { Setup } from "~/ui/Setup";
import { ReplacePassword } from "~/ui/ReplacePassword";
import { navigate } from "~/shims/next-navigation";
import type { Backend } from "~/fleet";

export function Gate({
  backend,
  onForgot,
  children,
}: {
  backend: Backend;
  /** After signing out from the password screen: what the window does next. */
  onForgot: () => void;
  children: React.ReactNode;
}) {
  const { setup, locked, ready } = useGate();
  const path = usePathname();

  if (ready && locked && !path.startsWith("/account")) {
    return <ReplacePassword username={backend.user} onForgot={onForgot} />;
  }

  if (ready && setup && !path.startsWith("/account")) return <Setup onDone={() => navigate("/")} />;
  return <>{children}</>;
}
