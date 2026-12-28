/**
 * The screens, behind the hash router.
 *
 * Native rather than the web components: a window is not a page, and the two
 * want different density, different chrome and different navigation. What is
 * shared is the part that should be — `group()`, `doing()`, `Signal`,
 * `AgentMark`, the tokens — so the two clients say the same things about the
 * same fleet without one of them being a smaller copy of the other.
 */
import { Home } from "~/ui/Home";
import { ArtifactsPage } from "~/ui/ArtifactsPage";
import { ProjectsPage } from "~/ui/projects/ProjectsPage";
import { ProjectPage } from "~/ui/projects/ProjectPage";
import { SchedulesPage } from "~/ui/schedules/SchedulesPage";
import { Workbench } from "~/ui/Workbench";
import { Configuration } from "~/ui/Configuration";
import { Updates } from "~/ui/Updates";
import { Account } from "~/ui/Account";
import { Setup } from "~/ui/Setup";
import { navigate } from "~/shims/next-navigation";
import type { Backend } from "~/fleet";
import { usePathname } from "~/shims/next-navigation";
import { askedFor } from "~/ui/opened";

export function Routes({ backend, onSwitch, onForgot }: { backend: Backend; onSwitch: (serverId: string) => void; onForgot: () => void }) {
  const path = usePathname();

  /* `/new` was a page of its own; the composer is on the home now. The
     address still works, because it is in people's history and in links the
     app itself has handed out — it just lands on the screen that took the
     job over. */
  if (path.startsWith("/new")) return <Home backend={backend} onSwitch={onSwitch} />;
  /* **`/tasks` has no screen any more and is deliberately not listed.** The
     tracker's browser was taken out of the product — `destinations.ts` carries
     the owner's words and what stayed behind it — so the address falls off the
     end of this function and lands on the Dashboard, the same way `/new` lands
     on the composer. It is in histories and in links this app handed out, so
     landing somewhere beats a blank screen. Nothing on the server went with
     it: `/api/v1/tasks` still answers, and an older copy of this client still
     draws the page from it. */
  /* `startsWith` matched `/artifacts/a_1` and rendered the library, so a
     link that named an artifact opened the list of them. The id is read
     here and the page opens it. */
  if (path.startsWith("/artifacts")) return <ArtifactsPage open={askedFor(path, 1)} />;
  /* `/schedules`, `/schedules/runs` and `/schedules/<id>`. One screen with
     three faces rather than three routes, and the control that moves between
     the first two is on the screen itself — `SchedulesPage`'s `Faces`. It was
     a row in the rail, which is the thing the owner asked to be rid of: one
     Schedules entry in the menu, and runs inside the page it belongs to. */
  if (path.startsWith("/schedules")) {
    const asked = askedFor(path, 1);
    return <SchedulesPage open={asked === "runs" ? null : asked} runs={asked === "runs"} />;
  }
  /* **A rail destination, as of the owner's correction.** This read *not a
     rail destination* and argued the rail was full; `destinations.ts` carries
     what overturned it. The row is `projects` and it lands here, so every
     address below is one the rail points at rather than one reached only from
     the tree beside it. */
  if (path.startsWith("/projects")) {
    /* `/projects`, `/projects/new` and `/projects/<id>`. `new` cannot be an
       id — they are minted `p_<ulid>` — so the one word is safe to spend on
       the thing the rail's `+` points at. */
    const asked = askedFor(path, 1);
    if (asked === "new") return <ProjectsPage makeOne />;
    return asked ? <ProjectPage id={asked} /> : <ProjectsPage />;
  }
  if (path.startsWith("/configuration")) return <Configuration />;
  if (path.startsWith("/updates")) return <Updates />;
  if (path.startsWith("/account")) return <Account backend={backend} onForgot={onForgot} />;
  if (path.startsWith("/setup")) return <Setup onDone={() => navigate("/")} />;

  if (path.startsWith("/sessions/")) {
    const id = decodeURIComponent(path.split("/").filter(Boolean).pop() ?? "");
    return <Workbench backend={backend} workspace={id} />;
  }

  return <Home backend={backend} onSwitch={onSwitch} />;
}
