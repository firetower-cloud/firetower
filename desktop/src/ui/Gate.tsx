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
 * ## The same screen again, reached from the other side
 *
 * *"This Firetower is set up"* is what the owner of a cloud organisation got
 * after deleting it — the sentence above, drawn by the build that was
 * supposed to have made it unreachable. The door below is keyed on being in
 * no organisation, and he was in none; what was wrong was how that question
 * was asked. `orgChrome` has **two** zero-membership states, and this read
 * only one of them: `unplaced` is never having been anywhere, and `gone`
 * with nothing in `others` is the last membership ending under this page,
 * which is exactly what a delete leaves behind. So the guard read false, the
 * fall-through found `setup`, and `GET /api/v1/setup` answers
 * `completed: false` to a memberless request — correctly — which is the
 * wizard again.
 *
 * `useGate` now asks *in no organisation at all* rather than *unplaced*, and
 * the two states stay distinct everywhere else: `gone` can name what went,
 * and the rail, the switcher and `OrgRevoked` all read that name.
 * `OrgRevoked` is what would otherwise have drawn here, and it could not —
 * `OrgGate` is mounted two layers inside this component.
 *
 * ## A third time, and the third time the question moved
 *
 * The same screen again, for the owner of **two** organisations who deleted
 * one of them. Zero memberships was fixed above; one remaining membership
 * was not, and it is the same wizard over the same dead button. A hard
 * refresh did not clear it, for a reason worth keeping: a reload drops the
 * `current` this page had *seen*, so `orgChrome` cannot name what went and
 * answers `nothing` rather than `gone` — a second route to the same screen,
 * reached by the first thing anybody tries.
 *
 * Both routes are one mistake. The guard above decides whether `Setup` may
 * be drawn from a client-side reading of **memberships**, and the question
 * `Setup` asks is whether this **request** is acting in an organisation.
 * Those are the same answer right up until somebody belongs to two and is
 * acting in neither.
 *
 * **So the third fix is not a third widening.** `useGate` reads the
 * server's answer — `GET /api/v1/setup` reports `principal.org` as
 * `organization`, and answers null when there is none — and `setup` is
 * false whenever it is. Widening `memberless` again would have drawn *"Set
 * up an organisation"* at somebody who has one, which is a different wrong
 * answer rather than fewer wrong answers. It would also have been
 * unimplementable without a self-hoster regression: a trusted proxy's
 * caller is `current: null` with memberships too, which is indistinguishable
 * here and is a working session that still needs its wizard on a fresh
 * install.
 *
 * What `gone`-with-others reaches instead is `OrgRevoked`, two layers in,
 * which has been the right screen for it all along and never got to draw.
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
import { Flow } from "~/ui/onboarding/Flow";
import { ReplacePassword } from "~/ui/ReplacePassword";
import { Loading } from "~/ui/Loading";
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
  const { setup, locked, memberless, unpaid, paid, ownMachine, email, ready } = useGate();
  /* Unauthenticated, and about the deployment rather than about any
     organisation — so it is the one read the door below may make.

     **It keeps asking.** The door holds while this is failing rather than
     guessing which half it is, so a read that stays failed is a screen that
     stays blank — and the deployment default is one retry, which is a
     handful of seconds. The backoff is what makes holding safe: the person
     is not required to do anything for the door to arrive. */
  const boot = useBootstrap({
    query: {
      staleTime: 60_000,
      retry: 4,
      retryDelay: (attempt: number) => Math.min(1_000 * 2 ** attempt, 30_000),
    },
  });
  const path = usePathname();

  /**
   * **Nothing of the product until this gate has an answer.**
   *
   * Every branch below was guarded by `ready &&` and the last line of this
   * function was `return <>{children}</>`, so *the gate has not decided* fell
   * through to the product. On a signed-in load that is `/auth/me` and then
   * `/setup` — two sequential round trips — and what a person saw was the
   * application painting and then being replaced by a door. The owner
   * reported the yank rather than the wait, and asked for a deliberate
   * waiting surface instead.
   *
   * It is the file's own mistake one level up. `ready` was read as *may the
   * product be drawn*, and it answers *has this been decided* — a value
   * standing in for a question it agrees with on one side only. The two come
   * apart for exactly as long as the reads take, which is the whole of the
   * defect.
   *
   * **In front of `locked` as well**, which is the one ordering choice here:
   * `locked` is read off `/auth/me` and is false until it answers, so
   * drawing the password form the moment `ready` turns true is already what
   * happens — this only stops the product being drawn in front of it.
   *
   * **The `ready &&` terms are gone from the branches below rather than left
   * in.** They are true wherever they are now reached, and a guard that
   * cannot be false is a rule somebody has to re-derive before they can
   * change the line next to it.
   *
   * `desktop/index.html` paints the same surface before any of this runs.
   * Without that half, what this buys is a white gap instead of an app
   * flash, which is a different ugly rather than a fix — the renderer is
   * served by the control plane, so the first paint is a network away.
   */
  if (!ready) return <Loading />;

  if (locked && !path.startsWith("/account")) {
    return <ReplacePassword username={backend.user} onForgot={onForgot} />;
  }

  /* **Coming back from the provider, and in front of the no-organisation
   * door.**
   *
   * **One address now, and it was two.** `/organisation/pay` was the door's
   * own control one step through, and it had a term of its own while
   * `BuyOrganisation` was the screen at the end of it. The flow is reached
   * from the **state** rather than from an address — `memberless` already
   * covers everybody who used to press that control — so the address is a
   * path nothing branches on, and it keeps working for that reason rather
   * than by being named. `NoOrganisation` still routes to it for a
   * self-hoster, for whom nothing about this changed.
   *
   * `/organisation/paid` is where the provider sends somebody who **paid**,
   * and it is deliberately not behind that condition. Step 1 of the flow
   * writes the organisation and the membership, so by the time somebody
   * comes back from paying they are no longer memberless — nesting this under
   * the door would make it unreachable for exactly the person it exists
   * for. Drawn behind it, the screen they got was the setup wizard, and the
   * subscription they had just paid for was never recorded. That is what
   * driving a real payment in a browser found.
   *
   * **It is matched exactly and not by a prefix over the pair.**
   * `/organisation/paid` does not begin with `/organisation/pay` — `pai`
   * and `pay` part at the third letter — so a prefix match over the shorter
   * one silently covers neither case properly. The distinction outlives the
   * second term: a `startsWith("/organisation/pay")` here would claim the
   * return address as well, which is the one address that must reach the
   * screen that records a payment.
   *
   * **And only where this deployment sells organisations**, which is the
   * hardest rule in the brief. `billingUrl` is the one flag, read off
   * `/bootstrap` and never guessed at from the environment: a self-hoster
   * who typed either address — or followed a link, or had one in their
   * history — gets the door that is true for them. `boot.data` is undefined
   * while the read is pending *and* while it has failed, and neither is
   * "this deployment sells nothing", so both hold here rather than
   * guessing. */
  const payingForAnOrganisation = path.startsWith("/organisation/paid");

  /* **The two addresses an unpaid administrator is let through to**, and
   * they are a pair rather than a list.
   *
   * `/account` has always been one: signing out and forgetting the server
   * live there, and both are legitimate answers to being stuck.
   *
   * `/schedules` is the second, and it is owed rather than offered. An
   * organisation whose subscription lapsed keeps its schedules, and the
   * clock refuses to fire them (`schedules::due`) — so the automation is
   * standing, costing nothing, and invisible. The server opens exactly three
   * routes from behind the paywall for it: the list, one schedule, and the
   * delete (`auth::a_schedule_route_while_unpaid`). **Those three reached
   * nobody**, because the gate held the person at a payment screen on every
   * path but one: the capability existed and no human could get to it.
   *
   * **It is this condition and not a new screen.** Letting the path through
   * draws the ordinary shell — rail, sheet and all — which is exactly what
   * `/account` has been doing for an unpaid administrator since this rule
   * was written. The rail's other destinations refuse, as they already do
   * there; the payment screen carries the control that points here, so
   * nobody arrives by guessing the address. **That control moved with the
   * person**: it was `BuyOrganisation`'s `paywall-see-schedules` and it is
   * the flow's `pay` step now, drawn from the same count and the same
   * sentence.
   *
   * **And it opens nothing the server has not.** `/schedules/<id>/runs` and
   * `/schedule-runs` are still refused, and both panels built on them say so
   * rather than drawing an empty list — `ScheduleDetail`'s `History` and
   * `SchedulesPage`'s `AllRuns`. Widening this prefix does not widen the
   * paywall: the routes are the server's decision and this is only which
   * screen is drawn over them.
   *
   * ## `/schedules/runs` is inside this, deliberately
   *
   * It is the one face of this screen whose whole content comes from a
   * refused read, so *do not open a screen we cannot populate* is a real
   * argument for leaving it out. It was not taken, for three reasons:
   *
   * **The panel had to be fixed either way.** `AllRuns` drew *Nothing has
   * run yet.* for every failed read, which it has been doing for paying
   * customers since it was written — a 500 or a dropped connection says it
   * too. So the blank face is not a consequence of opening this address,
   * and keeping the address shut would have left the defect in place for
   * everybody else.
   *
   * **These are one screen, not three.** `Routes` matches `/schedules`,
   * `/schedules/runs` and `/schedules/<id>` to a single `SchedulesPage`
   * with three faces, and the control that moves between the first two is
   * on the screen itself. A prefix that admitted two of the three would
   * mean a tab on a page somebody is permitted to be on throws them onto a
   * payment form — which is a worse answer to the same question, and a
   * half-open door of exactly the kind this programme keeps paying for.
   *
   * **The decision was about schedules and this face is not one.** True,
   * and it is why the face is *answered* rather than populated: it says the
   * organisation has no subscription and shows nothing. What the decision
   * refuses is the data, and the data is still refused — by the server,
   * which is the only thing that can refuse it. */
  /* **The path, or a path under it — not the prefix.** `startsWith` was
     what this read, and the comment beside it claimed `/schedulesomething`
     could not be reached while nothing ran that case. It could. Nothing was
     permitted by it — the router matches the same prefix and the server's
     allowlist is a separate decision — but a false sentence inside a change
     about exactly this distinction is the thing that has cost this
     repository days. `a_selling_route_for_one_organisation` writes its own
     version of this down one file over, and it is the same mistake it
     documents.

     **Read here rather than beside the branch that holds it**, because the
     screen an unpaid administrator is held at moved up the file and the
     exemption had to move with it. Same rule, same person; only the screen
     it holds them away from is different. */
  const seeingSchedulesWhileUnpaid =
    path === "/schedules" || path.startsWith("/schedules/");

  /* **And the third person this screen is for: somebody whose organisation
   * exists and was never paid for.**
   *
   * Step 1 writes the organisation and adopts the caller into it, so leaving
   * the flow there — or just reloading — used to land somebody inside a
   * working product nobody had paid for. The server closes that now: every
   * request in such an organisation is refused with
   * `SubscriptionRequired`, and `crate::billing::paywall` is where that is
   * argued. **This is the routing half and it is cosmetic**; a client that
   * did not have it would be a client whose every screen was an error, not
   * a client that got in.
   *
   * **At no address of its own.** The two above are places somebody is sent
   * to; this is a state they are already in, on whatever page they opened.
   * So it is not conditioned on the path — it is the screen, wherever they
   * are — with `/account` left out, as it is for the two doors either side,
   * because signing out and forgetting the server live there and both are
   * legitimate answers to being stuck.
   *
   * **Administrators only, which is `useGate`'s decision rather than this
   * one.** `unpaid` is already null for anybody who cannot pay: the payment
   * page is behind `administered()` on the server, so sending an ordinary
   * member into this flow would be a screen that refuses them at the first
   * button. What they get instead is the product, refused — which is the
   * honest state, and a state the product cannot actually produce, because
   * every route that could add a second person to an unpaid organisation is
   * behind the same gate. See the note on `Me::mustSubscribe`.
   *
   * It is **behind** `payingForAnOrganisation` in the same condition rather
   * than in front of it: somebody returning from the provider has paid but
   * is not recorded yet, so both are true of them, and the one that must
   * win is the one that records the payment. `BuyOrganisation` resolves
   * that itself — a held return beats everything — and passing `unpaid`
   * alongside is harmless. */
  /* **The one branch that mounts the new onboarding, and the hold in front
   * of it.** T10.
   *
   * `beforeTheProduct` is the states that draw one of the screens below
   * rather than the work: in no organisation, in one that has not finished
   * being set up, or back from the provider with a payment to record.
   *
   * ## `unpaid` **is** one of them now, and the two things that blocked it
   * are gone
   *
   * It was the one state of the chain the flow could not take, and the
   * reason was not routing. Driven in a browser rather than argued:
   * somebody who abandoned at the provider and came back got the flow,
   * walked to `pay`, pressed **Continue to Stripe** and was refused —
   * `POST /organizations/for-me` answers `409 Conflict, you already have
   * an organisation`, because step 1 had written theirs and the flow's
   * `answers.orgId` does not survive a reload. No way forward. And no way
   * out either: `BuyOrganisation` drew `paywall-delete-organisation` for
   * exactly this person — the client half of the owner's *"in the end, you
   * can never delete your organisation"* — and the flow's `pay` step had
   * no equivalent.
   *
   * Both halves are built. `onboarding/resume.ts` takes `unpaid` as a
   * fourth fact and seeds `orgId` and `org` from it, so step 1 is
   * **skipped** rather than refused — the walk forward reaches the
   * provider. `pay` carries the delete, and the schedules still standing,
   * from the same hook and the same sentences the paywall used. So the
   * flow replaces the whole `NoOrganisation` → `BuyOrganisation` →
   * `Setup` chain, which is what the specification asks of it.
   *
   * **And this branch is where that person is claimed, exactly once.** The
   * term came off the `BuyOrganisation` branch rather than being left
   * there behind this one — two branches that can both claim one person
   * are two answers to one question, and the one that never runs is the
   * one nobody reads. That left the branch with no reachable term at all,
   * so it is gone; the note where it stood says what is left of the
   * component. §6 and §7 of `buy-organisation.test.tsx` are re-pointed at
   * the screen this person actually gets.
   *
   * **`setup` is still excluded, and that is the narrowing that stays.**
   * It is the server's answer to *has this organisation finished
   * onboarding*, which is a different question that mostly agreed — see
   * the branch's own note below. It is also true of an unpaid
   * administrator for a reason worth keeping: `useGate` disables the
   * `/setup` read for them, but *disabled* only stops a refetch and the
   * read has already been fired on the first render, so the answer stays
   * in the cache. `unpaid` is the term that claims them, and `setup`
   * claims nobody.
   *
   * **`/schedules` is held out of it**, which is the one exemption carried
   * over whole. An organisation whose subscription lapsed keeps its
   * schedules and the server opens exactly three routes for them from
   * behind the paywall; the gate held them at `BuyOrganisation` on every
   * path but `/account`, and moving the screen without moving the
   * exemption would shut that door again. `pay` carries the control that
   * points at it, as the paywall did.
   *
   * **`/organisation/pay` is not a term**, and it is the one condition the
   * screen this replaced had that is not reproduced. It was the door one
   * step through, and the door and the step were two surfaces; the
   * onboarding is one, reached from the state rather than from an address,
   * and `memberless` already covers everybody who used to press that
   * control. The address keeps working — it is `memberless` at a path
   * nothing branches on — and `NoOrganisation` still routes to it for a
   * self-hoster, for whom nothing about this changed.
   *
   * **`/organisation/paid` is a term**, for the reason the note below
   * gives in full: somebody coming back from the provider has paid and is
   * not recorded yet, and the screen that records it has to be the one that
   * wins. `Flow` resumes a held return itself — `heldReturn()`, then
   * `recordAndRent` — so the rule survives whole rather than being
   * re-derived.
   *
   * **And the hold is in front of all four screens now, not only the
   * door.** `boot.data` is undefined while the read is pending *and* while
   * it has failed, and neither is *this deployment sells nothing*; the door
   * has held for both since `9caa6d4f`'s second half, and the wizard did
   * not. Letting the wizard through on an unanswered read is a cloud
   * customer getting the self-hoster's finishing screen for a frame and
   * then the tower — this work's defect arriving as a flash instead of as a
   * screen. What it costs a self-hoster is a blink on a `/bootstrap` that is
   * unauthenticated, cheap, served by the same process and already retried
   * four times with backoff. `onboarding/self-hosted-gate.test.tsx` records
   * both halves of that trade.
   *
   * It is **behind** `locked`: a password the server will not accept any
   * work under is replaced before anything else, on cloud as on a
   * self-hosted box, and `ReplacePassword` is the same form either way. */
  const beforeTheProduct =
    payingForAnOrganisation ||
    ((memberless || !!unpaid || setup) && !path.startsWith("/account"));

  if (beforeTheProduct && (boot.isPending || boot.isError)) return null;

  /**
   * **The flow is for somebody who has no organisation.** That is the whole
   * condition, and it is the question the branch is actually asking.
   *
   * It was `memberless || setup`, with exclusions bolted on for the states
   * that turned out to be wrong. `setup` is the server's answer to *has
   * this organisation finished onboarding*, which is a different question
   * that mostly agreed — and the fourth time on this branch that one value
   * stood in for another it happened to agree with.
   *
   * **What it cost.** `useGate().setup` is not role-scoped, so a plain
   * **member** of a cloud organisation with `completed: false` was mounted
   * at `task` and walked to `pay`, where they were asked to buy an
   * organisation they already belong to —
   * `api::selling::register_my_organisation` refuses a single `member`
   * membership outright. No way forward and no way out. And it is not a
   * corner: §6 established that an existing cloud organisation only ever
   * got `completed` written by somebody pressing **Open Firetower**, so
   * every organisation whose owner closed that tab has `completed: false`
   * and every colleague in it would have hit this on their first sign-in
   * after the release.
   *
   * The same is true of an administrator who has paid and not finished —
   * `for-me` would heal their organisation rather than refuse it, and then
   * send them to the provider for a **second** subscription on an
   * organisation that already has one.
   *
   * So: no organisation. `memberless` is both of `orgChrome`'s
   * zero-membership states, and the server agrees about what it admits —
   * `[] => None` is the create branch, and every membership-holding shape
   * but one is `ALREADY_IN_AN_ORGANISATION`.
   *
   * `/organisation/paid` is the second term, and it is the one person with
   * a membership who belongs here: step 1 of the flow wrote it a moment ago
   * and the held purchase proves it. See below.
   *
   * **And `unpaid` is the third, which is a membership too and is the same
   * kind of fact.** An organisation that exists and was never paid for is
   * one step 1 wrote and nobody finished, so the person in it is past the
   * question this branch asks and short of the one `pay` asks. It is
   * deliberately **not** `setup`, which is the value that happens to agree
   * with it for an abandoned signup and disagrees for every colleague of
   * every owner who closed that tab. `useGate` has already decided that
   * `unpaid` is null for anybody who cannot pay.
   */
  if (
    boot.data?.billingUrl &&
    (payingForAnOrganisation ||
      ((memberless || (!!unpaid && !seeingSchedulesWhileUnpaid)) &&
        !path.startsWith("/account")))
  ) {
    {
      return (
        <Flow
          email={email}
          /* **Where somebody who reloads this address belongs**, which is a
             question about the organisation and not about the held
             purchase: the blob is spent the moment the subscription is
             recorded, and reloading used to drop a paying customer back on
             step 1 with no way forward. `onboarding/resume.ts` is the
             decision; this is the fact it is made from, and it comes from
             `useGate` so that it is the same organisation the rail names.

             `null` for the memberless person this branch's other term is
             for, so nothing changes for a first-time signup. */
          paid={paid}
          /* **And the same organisation when it still owes a
             subscription**, which is the other half of the same fact and
             the one that stops the flow asking for an organisation that
             exists. `useGate` reads both off the same membership row
             against the same field, so they cannot both be null for
             somebody who is plainly one or the other — and a second
             reading of `organizations.length` here would be a fourth
             answer free to disagree with the name on the rail.

             It is what `pay` draws the delete and the schedules from too:
             one organisation, named once, for the routing and for the way
             out of it. */
          unpaid={unpaid}
          /* **And which of the two step orders that flow is on**, which is
             the other thing a reload cannot reconstruct: `own` rode in the
             same spent blob. `ready` already waits on `/setup`, so this has
             answered by the time the flow's first render reads it — which it
             must, because that render is where the step is decided. */
          ownMachine={ownMachine}
          onSignOut={onForgot}
          /* **A reload, as `onDone` below is and for its reason.** The
             organisation, the subscription, the agent account and
             `setup.completed` are all written by the time this runs, and
             what is stale is this client's idea of every one of them.
             Navigating would re-enter `Gate` against a `/setup` that still
             says *not finished*, which is this branch again — the flow
             drawn over a flow that is done. */
          onLanded={() => window.location.assign("/")}
        />
      );
    }
  }

  /* **And `BuyOrganisation` is no longer mounted here at all**, which is
     the end of the chain the flow was specified to replace rather than a
     branch being tidied away.

     Three terms reached this component. Two of them — `/organisation/paid`
     and a memberless session at `/organisation/pay` — have been shadowed
     by the branch above since that branch was written: both are subsets of
     its condition, so neither could fire. `unpaid` was the one live term
     and it has moved up there, because the two things that kept it here
     are built. What is left over is nothing, and a branch reached by
     nothing is the shape this file has paid for twice already.

     **The component is not deleted and neither are its tests.** `Flow` and
     `pay` import `TEAM`, `MAX_SEATS`, `outcomeOf` and `sentenceOf` from
     it, the purchase sequence both flows run is `purchase.ts`, and
     removing a 1,600-line screen is a decision with its own blast radius
     rather than a consequence of this one. What has gone is the route, and
     `buy-organisation.test.tsx` now asserts the screen this person really
     gets. */

  /* **Before `Setup`.** See the header: a memberless session answers
     `completed: false`, so leaving this second would draw the wizard for
     somebody with nothing to set up and a button that can only refuse.
     The order is the guard — `setup` is still computed and still true
     here — which is why swapping these two is a red suite rather than a
     subtle one.

     `memberless` is **both** of `orgChrome`'s zero-membership states, not
     just `unplaced`. Reading only `unplaced` is what sent somebody who had
     deleted their own organisation to the wizard.

     **The order is no longer the only thing holding**, and that is worth
     saying rather than discovering: `setup` is now false for any request
     acting in no organisation, which both of these states are, so the
     wizard is unreachable for them by value as well. The order stays
     because the door is still the screen they are owed — this is about
     which of two right screens wins, not about keeping a wrong one away.

     `/account` stays reachable, as it does for the two doors either side:
     signing out and forgetting the server live there, and both are
     legitimate answers to being stuck here. */
  if (memberless && !path.startsWith("/account")) {
    /* **Nothing until `/bootstrap` has answered**, which is `orgs.tsx`'s
       rule for the mark one surface along: *drawing it would be a wrong name
       corrected a moment later*. The two halves of this door are two
       different headings, and which one it is depends on a field nothing
       seeds — in a browser this read starts on every page load. Drawn
       eagerly it says *You are not in an organisation* and then changes its
       mind, which is worse than the blink.

       **Failed is not answered, and that distinction is the whole of this
       line.** `boot.data` is undefined either way, so a guard that asks only
       whether the read is still in flight lets an *error* through with
       `billingUrl` reading null — which is not "this deployment sells
       nothing", it is "we could not find out". The screen that comes out of
       it tells somebody who is paying for Firetower Cloud to go and ask an
       administrator for an invitation, with no way to buy, on the one
       surface whose entire job is to offer that.

       `9caa6d4f` is this line, written for the pending half and stopping
       there, so this is the same bug class twice on the same guard. The
       empty-handed states a read has are *pending* and *failed*, and a door
       that cannot be drawn without a field must hold for both. */
    if (boot.isPending || boot.isError) return null;

    return (
      <NoOrganisation
        email={email}
        billingUrl={boot.data?.billingUrl ?? null}
        onSignOut={onForgot}
      />
    );
  }

  /* **And `setup` is the server's answer about this request**, not a count
     of memberships made here. It is false for a request acting in no
     organisation however that came about — never placed, the last
     membership gone, one of two deleted, or a reload that can no longer
     name what went — because `complete_setup` refuses in all four and this
     screen does not render the refusal. `useGate` has the argument. */
  /**
   * **And not where this deployment sells organisations**, which is the
   * other half of T10 and the end of §6.
   *
   * *"{their own organisation} is set up"* over **Open Firetower** is the
   * self-hoster's finishing screen, and a cloud customer reached it on the
   * way back from Stripe. `ready` calling `complete_setup` removes it for
   * anybody who finishes the flow; this removes it for everybody else —
   * the colleague invited into an organisation whose owner never pressed
   * that button, and the administrator who closed the tab. Both have an
   * organisation, both are owed the product, and neither has anything to
   * set up.
   *
   * It is the branch rather than the value, because the value is right: the
   * server really is saying *this organisation has not been onboarded*.
   * What is wrong is that the sentence it draws is written for somebody who
   * has just named a server. There is exactly one finishing screen on each
   * deployment now — `ready` on the cloud, this one everywhere else.
   *
   * `boot.data?.billingUrl` is read behind the hold above, which covers
   * `setup` as one of its terms: a pending read is undefined here too, and
   * drawing this on one would be the same flash from the other side.
   */
  if (setup && !boot.data?.billingUrl && !path.startsWith("/account")) {
    return <Setup onDone={() => navigate("/")} />;
  }
  return <>{children}</>;
}
