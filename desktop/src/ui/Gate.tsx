/**
 * What stands between a connected server and the app proper.
 *
 * Three things, answered here in order. A password the server will not accept
 * any work under is replaced on the spot — `ReplacePassword` is the form, and
 * once it is done the answer to the next question changes on its own. Then a
 * session that is in **no organisation** gets the door that says so. Then a
 * server that has not finished being set up shows the setup screen.
 *
 * ## Why the no-organisation door is third in the file and second in the
 * chain
 *
 * It is in front of `Setup`, and that order is the whole of the disclosure
 * this ticket fixes. `GET /api/v1/setup` answers `completed: false` to a
 * request acting in no organisation — correctly, there is nothing onboarded —
 * so `useGate` read `setup: true` and this drew the wizard. On a cloud
 * control plane the installation *is* named, so the wizard rendered
 * *"{somebody else's organisation} is set up"* over a button that called
 * `complete_setup`, which refuses without an organisation and whose refusal
 * that screen does not render. The button did nothing, for ever.
 *
 * The server half is fixed too — `setup.rs` no longer answers the
 * installation's organisation to a request acting in none — so the wizard
 * would now say *"This Firetower is set up"* instead. That is a better
 * sentence about the wrong screen. This is the right screen.
 *
 * ## And it is here rather than beside `OrgGate`
 *
 * `OrgGate` keeps the rail, because the destinations are where the
 * organisations you are still in will take you. At zero there are none, and
 * seven live destinations would be seven refusals, each firing an
 * organisation-scoped read. `OrgGate` is also two layers *inside* this
 * component rather than a sibling of it — see `App.tsx`. `NoOrganisation`
 * has the argument in full.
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
import { useBootstrap } from "~/api/generated/meta/meta";
import { usePathname } from "~/shims/next-navigation";
import { NoOrganisation } from "~/ui/NoOrganisation";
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
  const { setup, locked, unplaced, email, ready } = useGate();
  /* Unauthenticated, and about the deployment rather than about any
     organisation — so it is the one read the door below may make. */
  const boot = useBootstrap({ query: { staleTime: 60_000 } });
  const path = usePathname();

  if (ready && locked && !path.startsWith("/account")) {
    return <ReplacePassword username={backend.user} onForgot={onForgot} />;
  }

  /* **Before `Setup`.** See the header: a memberless session answers
     `completed: false`, so leaving this second would draw the wizard for
     somebody with nothing to set up and a button that can only refuse.

     `/account` stays reachable, as it does for the two doors either side:
     signing out and forgetting the server live there, and both are
     legitimate answers to being stuck here. */
  if (ready && unplaced && !path.startsWith("/account")) {
    /* **Nothing until `/bootstrap` has answered**, which is `orgs.tsx`'s
       rule for the mark one surface along: *drawing it would be a wrong name
       corrected a moment later*. The two halves of this door are two
       different headings, and which one it is depends on a field nothing
       seeds — in a browser this read starts on every page load. Drawn
       eagerly it says *You are not in an organisation* and then changes its
       mind, which is worse than the blink. */
    if (boot.isPending) return null;
    return (
      <NoOrganisation
        email={email}
        billingUrl={boot.data?.billingUrl ?? null}
        onSignOut={onForgot}
      />
    );
  }

  if (ready && setup && !path.startsWith("/account")) return <Setup onDone={() => navigate("/")} />;
  return <>{children}</>;
}
