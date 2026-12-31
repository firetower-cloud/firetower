/**
 * Everything you set up once, as an index and one pane at a time.
 *
 * **One page became too many things.** It was five sections on one scroll —
 * fine at five, and this is sixteen panes now. What makes it survivable is the
 * index beside it: `~/ui/SettingsRail` draws all sixteen, flat, in the groups
 * `config/panes.ts` carries, and it **replaces the rail** rather than standing
 * beside it. Two rails side by side was a busy screen where one of them was
 * always irrelevant, and that is still the thing being avoided — it is avoided
 * by there being one.
 *
 * Every pane that resolves has a row there by construction, because the menu
 * is the rendering of `PANES` rather than a second list of it. That is the gap
 * the Vault fell through: it sat in the index looking reachable while its only
 * door was a menu row called *Settings*, and when Settings emptied out the
 * Vault had no index at all.
 *
 * **A pane at a time is also a pane's worth of requests.** The old page asked
 * for machines, repositories, providers, trackers, agents, accounts and secrets
 * on every open, because all of it was on screen. Now opening Machines asks for
 * machines. That is the practical reason for the split, and it is the reason
 * there are no counts in the index: a number beside every item would fetch all
 * nine lists to render nine numbers, which is the thing this stopped doing.
 *
 * The pane is a path segment rather than state, so a pane can be linked to and
 * the back button works.
 */
import { usePathname } from "~/shims/next-navigation";
import { askedFor } from "~/ui/opened";
import { FIRST, paneAt } from "~/ui/config/panes";
import { Machines } from "~/ui/config/Machines";
import { Repos } from "~/ui/config/Repos";
import { Environments } from "~/ui/config/environments/Environments";
import { GitHosts } from "~/ui/config/GitHosts";
import { Agents } from "~/ui/config/Agents";
import { Library } from "~/ui/config/Library";
import { Roles } from "~/ui/config/Roles";
import { AgentTeams } from "~/ui/config/AgentTeams";
import { Secrets } from "~/ui/config/Secrets";
import { SpeechToText } from "~/ui/config/SpeechToText";
import { Deployment } from "~/ui/config/Deployment";
import { DeleteOrganisation } from "~/ui/config/DeleteOrganisation";
import { People } from "~/ui/config/People";
import { Teams } from "~/ui/config/Teams";
import { Directories } from "~/ui/config/Directories";
import { Usage } from "~/ui/config/Usage";
import { Billing } from "~/ui/config/Billing";
import { useMe } from "~/api/generated/auth/auth";
import {
  deploymentMode,
  mayManageBilling,
  mayOperateDeployment,
  roleRead,
} from "~/ui/config/organisation";
import { Settling, Trouble } from "~/ui/config/bits";
import { trouble, why } from "~/data";

export function Configuration() {
  const path = usePathname();

  return (
    /* No wrapper. Every pane is a `.pg` and brings its own width and its own
       padding — which is what `data-wide` was an escape hatch from, once two
       panes had been rebuilt and the 48rem column was drawing a 770px page
       inside a 1120px one. */
    <div className="scroll-slim flex h-full min-h-0 flex-col overflow-y-auto">
      <Pane at={paneAt(path)} open={askedFor(path, 2)} />
    </div>
  );
}

/* `open` is the id after the pane's own segment — `/configuration/plugins/sk_1`.
   The panes keep their own "which is open" state because most of the time it
   is opened by clicking a row; this is how an address gets a word in. */
function Pane({ at, open }: { at: string; open: string | null }) {
  /* Already answered for every screen in this window — the gate reads it —
     so asking costs nothing. */
  const me = useMe({ query: { staleTime: 60_000 } });

  /**
   * **A pane that is not this person's falls back to the one the destination
   * opens on**, rather than drawing a refusal.
   *
   * The deployment pane is listed for a self-hosted administrator and nobody
   * else, and *not listed* is not *not reachable*: `/configuration/server` was
   * Settings' and everybody's until this change, so it is in somebody's
   * history and somebody's bookmark. Drawing *you cannot see this* for them
   * would turn a moved pane into a forbidden one, which is precisely what the
   * destination is not allowed to contain.
   *
   * Falling back is what `paneAt` already does for an address nobody
   * recognises — "falls back to a real pane rather than drawing an empty
   * screen" — and the rail agrees either way, because `destinationAt` says
   * Organisation for this path whoever is asking.
   *
   * ## Pending is not refusal, and a failed read is not a member
   *
   * This asked `mayOperateDeployment(mode, me.data?.user)` and nothing else,
   * so a role still in flight answered **false** and People mounted over the
   * address somebody had typed — fetched its list, painted its skeleton, and
   * was replaced a beat later. And a `/auth/me` that *failed* answered false
   * for good: an administrator opening their own bookmark landed on People
   * with nothing on screen saying the pane they asked for exists.
   *
   * So the three states `roleRead` names are the three things drawn. While it
   * is reading, the skeleton both candidates share — no title, because naming
   * a pane is already an answer about whose it is. When it could not be read,
   * the read's own trouble with a retry, because the question is answerable
   * and nobody has answered it. Only a role that *arrived* and says no falls
   * back, which is the case the paragraphs above are about.
   *
   * The Settings menu beside this is the same question with a milder answer:
   * `settingsFor` cannot list a pane it has no role for, so the row arrives
   * when the role does. That is a list filling in rather than a wrong screen,
   * and it is left as it is.
   */
  const role = roleRead({ pending: me.isPending, error: me.error, user: me.data?.user });
  const deployment = at === "server";

  if (deployment && role.kind === "reading") {
    return (
      <div className="pg">
        <Settling />
      </div>
    );
  }
  if (deployment && role.kind === "unreadable") {
    return (
      <div className="pg">
        <Trouble kind={trouble(role.error) ?? "error"} error={why(role.error)} onRetry={() => void me.refetch()} />
      </div>
    );
  }
  /* **Two panes whose address resolves for everybody and whose screen does
     not.** The deployment pane has been one all along; Billing is the second
     and for a sharper reason — on a self-hosted Firetower there is no
     subscription behind it, no route mounted, and nothing it could draw.
     Answering People is what makes *no new route for a self-hoster* true of
     the address and not only of the rail. */
  const refused =
    (deployment && !mayOperateDeployment(deploymentMode(), me.data?.user)) ||
    (at === "billing" && !mayManageBilling(me.data));

  /* **One answer for where Settings opens, and it is `FIRST`.** This read
     `opensOn()`, which said *people* while `panes.ts` said *repositories* —
     two functions answering one question, both tested, and the fallback for a
     refused address therefore landing somewhere the menu does not open on.
     `opensOn` has gone; the Settings page opens on the first row of its own
     menu and so does this. */
  switch (refused ? FIRST : at) {
    case "repositories":
      return <Repos live open={open} />;
    case "environments":
      return <Environments open={open} />;
    case "git-hosts":
      return <GitHosts live />;
    /* **No `trackers` arm, and its absence is enforced rather than noticed.**
       `configuration-panes.test.ts` reads this switch both ways: a pane in
       `PANES` with no case fails, and a case no index lists fails too. The
       pane left the index when the tracker stopped being visible, so the arm
       had to leave with it — a screen with no row is the Vault bug `panes.ts`
       keeps the paragraph about. `Trackers.tsx` itself is untouched and
       unrendered; `/configuration/trackers` lands on Git hosts, through
       `MOVED`. */
    case "machines":
      return <Machines live open={open} />;
    case "agents":
      return <Agents live />;
    case "plugins":
      return <Library open={open} />;
    case "roles":
      return <Roles />;
    case "agent-teams":
      return <AgentTeams open={open} />;
    case "people":
      return <People />;
    case "teams":
      return <Teams />;
    case "directories":
      return <Directories />;
    case "usage":
      return <Usage />;
    case "billing":
      return <Billing />;
    case "vault":
      return <Secrets />;
    case "speech-to-text":
      return <SpeechToText />;
    case "server":
      /* **Two components on one pane, and the second is its own file.** The
         organisation's name is edited here and deleting it belongs beside
         that — but a parallel change is rewriting `Deployment`, and a
         control whose worst outcome is unbounded is better read on its own
         than found halfway down a pane about sign-in modes. It draws
         nothing at all unless this deployment sells organisations; see
         `DeleteOrganisation`. */
      return (
        <>
          <Deployment />
          <DeleteOrganisation />
        </>
      );
    /* **The arm nothing reaches, kept because the type requires one.** `at`
       is a `string` — `paneAt` cannot narrow it without `PANES` being a
       literal — so the switch needs a fallback, and the honest fallback is
       `paneAt`'s own: `FIRST`, which is Repositories.

       It used to be unreachable by nobody having noticed. It is unreachable
       by a check now: `configuration-panes.test.ts` asserts every pane in
       `PANES` is named above, so a pane added to the index without a
       component fails there rather than quietly drawing this. */
    default:
      return <Repos live open={open} />;
  }
}
