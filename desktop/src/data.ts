/**
 * What the screens read: one hook per thing, off the generated client, with
 * the loading and error states already shaped for a screen.
 */
import { useListSessions } from "~/api/generated/sessions/sessions";
import { useListRepos } from "~/api/generated/repos/repos";
import { useListTasks } from "~/api/generated/tasks/tasks";
import { useListHosts } from "~/api/generated/hosts/hosts";
import { isBeingMade, isStillSettling } from "~/api/environments";
import { useListAgents } from "~/api/generated/agents/agents";
import { useListProviders } from "~/api/generated/providers/providers";
import { useListAccounts } from "~/api/generated/accounts/accounts";
import { useListDirectories } from "~/api/generated/access/access";
import { useListAgentTeams } from "~/api/generated/agent-teams/agent-teams";
import {
  useListSkills,
  useListVersions,
  useSessionSkills,
  useSkillDetail as useSkillDetailQuery,
} from "~/api/generated/skills/skills";
import { useMe } from "~/api/generated/auth/auth";
import { useOrgs } from "~/ui/orgs";
import { useSetupState } from "~/api/generated/setup/setup";
import { useGetUpdates } from "~/api/generated/updates/updates";
import { updatesRow } from "~/api/updates";
import { useBuild } from "~/update";
import { useListTrackers, useListTrackerScopes } from "~/api/generated/trackers/trackers";
import {
  getListSessionsQueryKey,
  useGetSession,
  useListFiles,
  useSessionDiff,
} from "~/api/generated/sessions/sessions";
import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { tokenUsage } from "~/api/generated/sessions/sessions";
import type {
  AgentTeam,
  DiffSince,
  FileDiff,
  Host,
  ListTasksParams,
  Page,
  ProviderStatus,
  Repo,
  Session,
  Task,
  TaskScope,
} from "~/api/generated/model";

/** Everything a screen needs to know about where its data came from. */
export type Feed<T> = { data: T; loading: boolean; error: string | null; trouble?: Trouble | null };

/**
 * Which of the three bad answers this is.
 *
 * They are not one state. *Refused* is the server answering with a problem and
 * is worth a retry; *denied* is the server answering correctly and a retry
 * will say the same thing; *dark* is nothing answering at all, where the last
 * thing we knew is still the most useful thing on the screen. Drawing all
 * three as one line of brick text — or, worse, as an empty list — is how
 * "you have no repositories" came to mean "the server said 503".
 */
export type Trouble = "denied" | "dark" | "error";

export function trouble(e: unknown): Trouble | null {
  if (!e) return null;
  const status = (e as { status?: number }).status;
  /* No status at all is a fetch that never reached anybody: DNS, the VPN, a
     laptop lid. `ApiError` always carries one. */
  if (typeof status !== "number") return "dark";
  if (status === 401 || status === 403) return "denied";
  return "error";
}

/**
 * What the server said, off any thrown thing.
 *
 * With one substitution. A password that has to be replaced is refused on
 * every path at once, so every list on screen asks its own question and gets
 * the same sentence back — and a sentence written as a reason, repeated eight
 * times down a rail, reads as eight things being broken. The screen that
 * explains it is already up; these are the places behind it, and what they owe
 * is to be brief and to agree with it.
 */
export function why(e: unknown): string {
  return said(e) ?? "That didn't work.";
}

/* The two fallbacks differ on purpose — one ends a sentence of its own, the
   other is dropped into one — so they are kept, and only the reading of the
   error is shared. */
function whyOrNull(e: unknown): string | null {
  if (!e) return null;
  return said(e) ?? "that request did not work";
}

function said(e: unknown): string | null {
  if ((e as { code?: string })?.code === "PasswordChangeRequired") {
    return "Replace your password to see this.";
  }
  return (e as { message?: string })?.message ?? null;
}

/**
 * Every session this person can see.
 *
 * **Polled, because this one list is most of the app.** The rail, the chip
 * strip in a workspace and the dashboard all read it, so anything that happens
 * to somebody else's fleet — a colleague starting a second agent in a
 * workspace you are in, a workspace being shared with you — only appeared when
 * something else happened to invalidate it. Which in practice meant
 * navigating away and back.
 *
 * Ten seconds: below what anybody reads as stale, and one small request per
 * client per ten seconds is not worth a second mechanism. The transcript is
 * already live over the socket, so this is for the shape of the fleet rather
 * than for anything inside a conversation.
 *
 * A broadcast on that socket would be cheaper and instant, and needs the
 * server to work out who should hear about each change — the access predicate,
 * per connected client. Worth it when polling proves too slow or too chatty,
 * and not before.
 */
export function useSessions(): Feed<Session[]> {
  const q = useListSessions(undefined, { query: { refetchInterval: 10_000 } });
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/**
 * One session, by id — the one a workspace is opened on.
 *
 * Its own query rather than a lookup in the list, because the header and the
 * verbs on offer follow it, and `applyEvent` keeps this key fresh from the
 * stream independently of the list.
 */
export function useSession(id: string | null): Feed<Session | null> {
  const q = useGetSession(id ?? "", { query: { enabled: !!id } });
  return { data: q.data ?? null, loading: !!id && q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/**
 * One page of tasks, plus what paging needs to know.
 *
 * `total` is null when the source will not say — Linear's connection carries
 * no count, so the heading falls back to what is on the page. `next` is the
 * cursor to resume from, and null for a source that pages by number.
 */
export type Tasks = Feed<Task[]> & { total: number | null; more: boolean; next: string | null };

/**
 * What could be worked on, from one tracker.
 *
 * The tracker is a parameter rather than a default, because `/tasks` answers
 * for one source per request and leaving it off means GitHub — which is how a
 * connected Linear ended up invisible on this screen.
 *
 * Nothing is filtered here. The chips and the box are query parameters the
 * source reads in its own dialect, so a row that arrives is a row to show;
 * narrowing it again locally only drops what the server already answered.
 */
export function useTasks(ask: ListTasksParams, enabled = true): Tasks {
  const q = useListTasks(ask, { query: { enabled } });
  const page = q.data as Page | undefined;
  return {
    /* Nothing, unless this question is one we are currently allowed to ask.
       React Query hands back the last good answer for a query that is failing
       *and* for one that has been switched off, and a revoked key produces the
       second: the tracker stops reporting itself as connected, so the screen
       disables the query, so it never errors, so the cache answers as if
       nothing had happened. A shared Linear key filed back out of a directory
       left everybody who had reached through it reading the tasks it had
       fetched, under a panel telling them Linear was not connected.

       Right for a flaky network, wrong for access that has been taken away:
       that has to look like it has been taken away. */
    data: enabled && !q.error ? (page?.tasks ?? []) : [],
    // `isPending` stays true for a query that was never allowed to run, which
    // would leave "Reading your trackers…" on screen for a tracker nobody has
    // connected yet.
    loading: enabled && q.isPending,
    error: q.error ? why(q.error) : null,
    total: page?.total ?? null,
    more: page?.more ?? false,
    next: page?.next ?? null,
  };
}

export function useRepos(): Feed<Repo[]> {
  const q = useListRepos();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/**
 * Which git host a repository is on, for whatever is drawn beside its name.
 *
 * Every row that shows a repository used to draw GitHub's logo, in thirteen
 * places, because there was one git host and it was GitHub. Now a slug can be a
 * GitLab project, so the mark and the word for a merge request both have to be
 * looked up — and they are looked up by slug, because a slug is all most of
 * those rows have.
 *
 * Two readings, in order: the host the repository was connected from, which is
 * written on the row; then the hostname of its remote, which is what answers
 * for every repository connected before there was more than one host. The same
 * two readings the server does, for the same reason.
 */
export function useHostOf(): (slug?: string | null) => ProviderStatus | undefined {
  const repos = useListRepos();
  const providers = useListProviders();

  return useMemo(() => {
    const hosts = providers.data ?? [];
    const byId = new Map(hosts.map((h) => [h.id, h]));
    const byHostname = new Map<string, ProviderStatus>();
    // First wins, and the list is built-in-first — so with two accounts on
    // github.com and no row to say which, the answer is the one that was
    // already there.
    for (const host of hosts) {
      if (!byHostname.has(host.gitHost)) byHostname.set(host.gitHost, host);
    }

    const bySlug = new Map<string, ProviderStatus>();
    for (const repo of repos.data ?? []) {
      const found =
        (repo.connectionId ? byId.get(repo.connectionId) : undefined) ??
        byHostname.get(hostnameOf(repo.remote));
      if (found) bySlug.set(repo.slug, found);
    }

    return (slug?: string | null) => (slug ? bySlug.get(slug) : undefined);
  }, [repos.data, providers.data]);
}

/** The hostname out of a clone URL, in either of git's two shapes. */
function hostnameOf(remote: string): string {
  const afterScheme = remote.includes("://") ? remote.split("://")[1]! : remote;
  const afterUser = afterScheme.includes("@") ? afterScheme.split("@").slice(1).join("@") : afterScheme;
  return (afterUser.split(/[/:]/)[0] ?? "").toLowerCase();
}

/**
 * The machines agents run on.
 *
 * **The retired one is excluded here, because the server still sends it.**
 * `Compute::Local` named the control plane's own container and nothing runs
 * agents there any more — but `accounts.rs` still calls
 * `ensure_host("localhost", ...)`, so `listHosts` returns it exactly as it
 * always did.
 *
 * The client was written believing otherwise. The note under `machineGone`
 * said a retired machine is "absent by construction, which is what keeps
 * every picker correct without an exclusion in it" — and there is no
 * exclusion in any of them, so every picker offered `localhost` and the
 * composer's chip defaulted to it. **An invariant nobody enforces is worse
 * than no invariant**: it is the reason nobody went looking. This is not
 * something our rewrite dropped; it reproduces on `main`.
 *
 * One place, which is what that note wanted and did not have. A session that
 * ran on the retired machine resolves to no host, which is what
 * `machineGone` already exists to say.
 */
/**
 * How often to look again while a machine is being made.
 *
 * **Only while one is.** The client turns polling off globally — *the stream
 * is the source of freshness* — and nothing pushes a host change down it, so
 * a machine coming up sat at `provisioning` on screen while the server
 * advanced it to Online behind the glass. The whole state was invisible: the
 * ring, the checklist and the machine arriving all drawn and never
 * repainted.
 *
 * One second. The watcher polls Firetower Cloud at two, so the client is
 * never the slower half of the lag — which it was, and a machine that was
 * up *way* before the screen said so is the whole complaint. Measured
 * create-to-Online is 55 seconds, so this is about fifty-five requests for
 * the whole of a purchase and **zero** at every other moment — including
 * every moment on every installation that does not rent, where no host has
 * a lease and the predicate is never true.
 *
 * A blanket interval would have been one line less and would have polled
 * every fleet on every screen forever, which is the thing `backend.tsx`
 * turned off on purpose.
 */
const WHILE_ONE_IS_COMING: number = 1_000;

/**
 * And the rate once ssh is answering and only the worker is outstanding.
 *
 * **Because that half has no upper bound.** The install is retried for about
 * half an hour, and when it finally gives up the lease is left `installing`
 * rather than moved on — so a machine whose key is genuinely wrong sits in
 * this state for as long as somebody leaves the screen open. One second
 * there is about thirty-six hundred requests an hour to watch something that
 * has already stopped happening.
 *
 * Five, so the fast window stays fast and the long tail stops being
 * expensive. The thing being waited on is a worker install measured at
 * fifteen seconds, so five is still four readings inside it.
 */
const WHILE_THE_WORKER_LANDS: number = 5_000;

export function useHosts() {
  const q = useListHosts({
    query: {
      /* **Two questions, and they used to share one answer.** This polled on
         `isBeingMade`, which goes false the moment ssh answers — about
         fifteen seconds before the worker does. So the list stopped asking
         mid-install and the row froze on *worker not installed* until
         somebody reloaded the page. What a poll wants to know is whether
         anything is still expected to change, which is a question about the
         lease. */
      refetchInterval: (query) => {
        const every = query.state.data ?? [];
        const settling = every.filter(isStillSettling);
        if (settling.length === 0) return false;
        /* Fast while a machine is still arriving, slower once every one of
           them is only waiting on its worker. */
        return settling.some(isBeingMade) ? WHILE_ONE_IS_COMING : WHILE_THE_WORKER_LANDS;
      },
    },
  });
  const every = q.data ?? [];
  return {
    data: every.filter((h) => h.compute.type === "Server"),
    loading: q.isPending,
    error: q.error ? why(q.error) : null,
    trouble: trouble(q.error),
  };
}

/**
 * Whether the machine a session ran on is no longer in this Firetower.
 *
 * **One place, deliberately.** `listHosts` does not return a machine that was
 * removed, and a retired one — the control plane's own container, which no
 * longer runs agents — is absent by construction, which is what keeps every
 * picker correct without an exclusion in it. So a session that ran there
 * resolves to no host at all, and every surface that reads a host off a
 * session has to answer this question. Three of them answered it by accident:
 * the status bar's machine segment silently did not render, the rail dropped
 * its glyph, and the composer stayed live because the session is not `Ended`.
 *
 * Inferred here rather than read off the server, because the server
 * deliberately does not say: those sessions are left exactly as they were, so
 * that nothing marks them `Ended` and `reclaim::sweep` deletes the
 * conversation that is the record of what ran in that container.
 *
 * `false` while the list is loading or failed. Not knowing is not the same as
 * knowing it is gone, and the difference is every workspace announcing that
 * its machine was removed for a moment after each restart.
 */
export function useMachineGone(hostId: string | null | undefined, mine = true): boolean {
  return machineGone(hostId, useHosts(), mine);
}

/**
 * The predicate itself, so it can be reasoned about without a cache.
 *
 * **`mine` is what stops absence being read as removal.** A workspace shared
 * at `writer` runs on its owner's machine, which is filed in the owner's own
 * space — so it is not in the reader's fleet, and the test below answers
 * "gone" about a machine that is online and running the agent they are
 * talking to. That is what a colleague saw: a healthy workspace reporting
 * that its machine had been removed, with the composer shut behind it.
 *
 * Not knowing is not knowing. For somebody else's workspace this client
 * cannot tell a removed machine from one it was never shown, so it says
 * nothing and lets the work proceed — which is the whole of what sharing a
 * workspace is supposed to buy. A machine that really is gone fails the next
 * message, loudly and recoverably; the alternative blocks every message to a
 * machine that is fine.
 */
export function machineGone(
  hostId: string | null | undefined,
  fleet: Feed<Host[]>,
  mine = true,
): boolean {
  if (!hostId || fleet.loading || fleet.error !== null) return false;
  if (!mine) return false;
  return !fleet.data.some((h) => h.id === hostId);
}

export function useAgents() {
  const q = useListAgents();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/** GitHub and the rest: whether they are connected, and as whom. */
export function useProviders() {
  const q = useListProviders();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/**
 * **How long the gate waits on a control plane that has not answered at
 * all**, before it opens the product instead.
 *
 * Not a guess at how slow a working deployment is: `/auth/me` retries once
 * with a second's backoff, so an answer that is coming has come long before
 * this. It is the point past which *waiting* and *never* are the same thing
 * to the person looking at the screen — and the screen has nothing on it.
 *
 * See [`useGate`]'s note: the cause of an unbounded wait is a `fetch` with
 * no deadline in `client/http.ts`, and fixing it there reaches every request
 * in the product.
 */
export const LONG_ENOUGH = 10_000;

/**
 * Whether this server still needs something before it is usable, and which of
 * two very different somethings it is. Asked on every visit, because both are
 * facts about the server rather than about this Mac.
 *
 * `locked` is a password the server will not accept any work under. It is kept
 * apart from `setup` rather than folded into one "needs something" flag,
 * because the two have opposite answers: setting up is finished here, and a
 * password is replaced in a browser. Folded together, the app showed its own
 * setup wizard to somebody whose only remaining task it cannot perform.
 *
 * It is read from `auth/me` on every visit rather than remembered from the
 * sign-in. An administrator can reset a password under a running app, and the
 * stored user would still say everything is fine while every request was being
 * refused.
 */
export function useGate(): {
  setup: boolean;
  locked: boolean;
  memberless: boolean;
  /**
   * An organisation that exists and has never been paid for, when the person
   * reading this is the one who can pay for it.
   *
   * `null` on every self-hosted Firetower, on every organisation somebody
   * has paid for, and for a member who does not administer this one — the
   * payment page is behind `administered()` on the server, so routing
   * anybody else into the buy flow would be a screen that refuses them at
   * the first button.
   *
   * `Gate` draws the buy flow from it, at the step after the one that is
   * already done. It is a **routing** signal and not a permission: the
   * server refuses this organisation on every other request whatever this
   * says, and `crate::billing::paywall` is what actually holds the line.
   */
  unpaid: { orgId: string; name: string } | null;
  /**
   * The organisation this account is in, where **there is nothing left to
   * pay on it** — the other side of the one question [`unpaid`] reads.
   *
   * `null` for somebody in no organisation, and `null` for an organisation
   * that owes a subscription. Not `null` on a self-hosted Firetower, where
   * nothing is sold and so nothing is owed: that is the honest answer to
   * the question as asked, and the branch that reads it is behind
   * `billingUrl` and the provider's return address, neither of which a
   * self-hoster has.
   *
   * **Not role-scoped, where `unpaid` is.** Whether a subscription exists
   * is a fact about the organisation; who may *buy* one is a fact about the
   * person, and that is what puts `administered()` behind the other field.
   *
   * `Gate` hands it to the onboarding, which is where somebody reloading
   * the provider's return address after a successful purchase is placed —
   * past `pay`, because that is what is true of them. See
   * `onboarding/resume.ts`.
   */
  paid: { orgId: string; name: string } | null;
  /**
   * **Whether this organisation's onboarding is on the own-machine path.**
   *
   * `GET /api/v1/setup`'s `ownMachine`, which the hand-off to the payment
   * provider is meant to write — and does not today, because that route is
   * refused on an unpaid organisation and every organisation is unpaid at
   * that moment. `onboarding/resume.ts` has it in full; the consequence
   * here is that this reads `false` for everybody until the server side is
   * fixed. Read beside [`paid`] because it answers the other
   * half of the same question — *where is this person in the flow* — for the
   * same person: somebody reloading the provider's return address, whose
   * held purchase has been spent. `own` decides whether `computer` sits
   * between `pay` and `agent`, and guessing it sent everybody who had chosen
   * a computer of their own past the step that connects one.
   *
   * `false` wherever `/setup` has not answered, which is the state the
   * absence has always meant. See `onboarding/resume.ts`.
   */
  ownMachine: boolean;
  email: string;
  ready: boolean;
} {
  const me = useMe({ query: { staleTime: 60_000 } });
  /**
   * **Signed in, and a member of nothing anywhere — read off `orgChrome`'s
   * states rather than counted again here.**
   *
   * That function is where every organisation-shaped state is told apart,
   * and three of them look alike from `/auth/me` alone: a membership that
   * ended under this page, a Firetower that is not answering, and never
   * having been in one. A second reading of `organizations.length` in this
   * file would be a fourth answer free to disagree with the three.
   *
   * **Two of those states are zero memberships, and this is the question
   * both answer yes to.** `unplaced` is never having been anywhere;
   * `gone` with nothing in `others` is the last membership ending under
   * this page — which is what deleting your only organisation leaves. They
   * stay different states, because `gone` can name what went and the rail,
   * the switcher and `OrgRevoked` all read that name.
   *
   * ## What it stopped answering, which is the fix the third time round
   *
   * This used to decide **two** things: which screen somebody with no
   * organisation is owed, and whether `Setup` may be drawn at all. It is
   * only named for the first, and the second is not a question about
   * memberships — it is whether *this request* is acting in an
   * organisation, which comes apart from membership the moment somebody
   * belongs to two and is acting in neither.
   *
   * It was widened twice for that second job and would have had to be
   * widened a third time. The third widening is the one that could not be
   * made: it would have had to answer true for `gone` with organisations
   * still in `others` — and `Gate` draws *"Set up an organisation"* from
   * this, at somebody who has one. A boolean that has to be wrong to be
   * right is the wrong boolean. See [`useGate`]'s `setup` below for where
   * the question went.
   *
   * `useOrgs` answers `nothing` outside a provider, so this is false
   * wherever there is no organisation context — which is every screen drawn
   * before a Firetower resolves.
   */
  const chrome = useOrgs().chrome;
  const memberless =
    chrome.at === "unplaced" || (chrome.at === "gone" && chrome.others.length === 0);
  /**
   * **An organisation that was never paid for**, matched to the one the rail
   * is already drawing rather than worked out a second way.
   *
   * `mustSubscribe` is about `current` — the organisation this session is
   * *looking at* — and `orgChrome` above is the one function that decides
   * which organisation that is. A second reading here would be free to
   * disagree with the name on screen, which is the defect the block above
   * exists to describe.
   *
   * The role comes off that same membership row, so somebody who
   * administers one organisation and is an ordinary member of another gets
   * the right answer in each. A member who cannot pay is deliberately left
   * at `null` — see the field's own note, and `Gate`, which is where what
   * they see instead is decided.
   */
  const here = chrome.at === "only" || chrome.at === "here" ? chrome.here : null;
  const unpaid =
    me.data?.mustSubscribe && here?.role === "admin"
      ? { orgId: here.id, name: here.name }
      : null;
  /* **Read off the same membership row** and against the same field, so
     the two cannot both be null for somebody who is plainly one or the
     other. An organisation this session is acting in, with `mustSubscribe`
     false, has been paid for — or is on a deployment that sells nothing,
     which is the same answer to *is anything outstanding*. */
  const paid = here && !me.data?.mustSubscribe ? { orgId: here.id, name: here.name } : null;
  /**
   * **Not asked while the no-organisation door is up**, and that is a
   * requirement rather than an optimisation.
   *
   * `GET /api/v1/setup` reads `state.connections`, which resolves the
   * *installation's* organisation — so asking it on behalf of somebody who is
   * in no organisation is an organisation-scoped read fired for a person with
   * no claim on that organisation. The door exists so the client makes almost
   * none of those; leaving this one in would be the one it does make, on
   * every render of the screen that is about not making them.
   *
   * It is also what the answer would have been used for: `Gate` draws the
   * door in place of `Setup`, so there is nothing left to decide.
   */
  /* **And not while the buy flow is up either**, for the same reason:
     `Gate` draws that in place of `Setup` too, so there is nothing left for
     this to decide — and it would be a read fired on behalf of somebody
     whose organisation the server is refusing every other request in. */
  const setup = useSetupState({
    query: { staleTime: 60_000, enabled: !memberless && !unpaid },
  });
  /**
   * **Whether this request is acting in an organisation, answered by the
   * server** — which is the only thing that can answer it.
   *
   * `setup_state` resolves `organization` from `principal.org`:
   * `user_sessions.current_org_id`, checked against `memberships` on every
   * request. It is `null` when there is none, and it is `null` for no other
   * reason — `create_first_admin` writes the organisation and the membership
   * together, so a first boot has one, and `auth::admit` resolves the
   * installation's for a caller a trusted proxy named or for
   * `FIRETOWER_AUTH=none`. So this is false in exactly the states where
   * `complete_setup` and `name_organization` would refuse, and true in every
   * state where the wizard has something to finish.
   *
   * **This is where the question moved to, and the move is the ticket.**
   * `Setup` was gated on a client-side count of memberships, twice widened
   * and still short: *acting in an organisation* and *a member of one* are
   * the same answer until somebody belongs to two and is acting in neither,
   * which is what deleting one of two leaves behind. `orgChrome` cannot tell
   * that apart from a trusted proxy's caller — both are `current: null` with
   * memberships, and one of them is a working session on a self-hosted box
   * that still needs its wizard. The server has never had to guess.
   *
   * It subsumes the two states the earlier fixes enumerated: `unplaced` and
   * `gone` with nothing left both act in no organisation, so the wizard is
   * now unreachable for them by value rather than only by the order of
   * `Gate`'s branches. That order stays — the door is still the screen they
   * are owed — it is simply no longer the only thing holding.
   *
   * **It is a routing signal, not a permission.** The server refuses
   * `POST /api/v1/setup/complete` without an organisation whatever this
   * says; `api::setup::complete_setup` is what actually holds the line, and
   * `Setup.tsx` does not render its refusal, which is how a button that
   * could only ever fail came to be the whole screen.
   */
  const actingInAnOrganisation = !!setup.data?.organization;
  /**
   * **Has this gate heard back at all**, which is the question `ready` is
   * named for and the one it was not answering.
   *
   * It is *every read this hook blocks on having settled*, which is
   * `/auth/me` plus — where `/auth/me` came back and left something to
   * decide — `/setup`.
   */
  const decided = !me.isPending && (me.isError || memberless || !!unpaid || !setup.isPending);
  /**
   * **And it is a one-way door**, which is the fix for a defect QA drove on
   * the wire and which this file caused.
   *
   * `decided` is *are the reads idle right now*, and that goes back and
   * forth for the life of the window: React Query puts a query with no data
   * back to `pending` whenever it refetches, and a fresh observer mounting
   * on a **failed** query refetches on mount by default. `Gate` draws the
   * product when this is true and a waiting surface when it is false — so
   * every flip unmounts or remounts the whole product, and the product
   * reads `/auth/me` itself, in `Rail`, `ProfileMenu` and `SettingsRail`.
   *
   * That closes a loop. Measured against a control plane answering 503:
   * attempt, retry a second later, settle to error, `decided` true, the
   * product mounts, its observers refetch on mount, `decided` false, the
   * product unmounts — **39 requests in 20 seconds** and a waiting surface
   * that never ended. The same oscillation exists on the build before this
   * one and costs nothing there, because both answers drew the product and
   * nothing was ever unmounted.
   *
   * **So the value is latched rather than the branches being reordered.**
   * *Has this gate heard back* is monotonic by nature — a later refetch does
   * not un-answer it — and writing it down as monotonic is what stops a
   * render from depending on a query's instantaneous fetch state. A ref,
   * because it is set during the render that earns it.
   *
   * Scoped to this mount, which is the right scope: `App` keys
   * `BackendProvider` on the server, so choosing a different Firetower
   * remounts `Gate` and asks again from nothing.
   */
  const heardBack = useRef(false);
  if (decided) heardBack.current = true;
  /**
   * **And a read that never answers at all is not a third state.**
   *
   * A refusal settles; a control plane that accepts the connection and goes
   * quiet does not, so `decided` stays false and the surface stays up. QA
   * drove that too.
   *
   * **The cause is not here and is deliberately not fixed here.** It is that
   * `client/http.ts` calls `fetch` with no deadline, so *no* read in this
   * product can fail by taking too long. Putting one there is the right
   * repair and it reaches every request in the app — uploads, worker
   * installs, long reads — which is a change with its own blast radius and
   * its own argument to have. This bounds the one wait that can hold a
   * person on a screen with nothing on it.
   *
   * What it opens is the product, with every read refused or hanging, which
   * is where this gate has always left somebody whose control plane is
   * unwell: it is legible, it says what is wrong read by read, and it has
   * the way out on it. A surface with no controls does not.
   *
   * Long enough that nothing which is merely slow meets it — `/auth/me`
   * retries once with a second's backoff, so a working answer is seconds at
   * worst — and short of the point where somebody decides the application
   * is broken.
   */
  const [waitedLongEnough, setWaitedLongEnough] = useState(false);
  useEffect(() => {
    if (heardBack.current) return;
    const t = setTimeout(() => setWaitedLongEnough(true), LONG_ENOUGH);
    return () => clearTimeout(t);
    // Once, on mount: this is a bound on the first wait, not a repeating one.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const answered = heardBack.current || waitedLongEnough;
  return {
    setup: !!setup.data && !setup.data.completed && actingInAnOrganisation,
    locked: !!me.data?.user?.mustChangePassword,
    memberless,
    unpaid,
    paid,
    /* Read off the same answer `setup` and `completed` come from, so a
       resumed flow and the wizard cannot disagree about which organisation
       they are describing. */
    ownMachine: !!setup.data?.ownMachine,
    /* The address on this account, which both of the door's sentences name.
       Empty where there is none — `create_first_admin` is the one path in the
       product that makes an account without one. */
    email: me.data?.user?.email ?? "",
    /**
     * **Whether this gate has an answer yet**, which `Gate` draws a waiting
     * surface for rather than falling through to the product.
     *
     * A disabled query stays `isPending` for ever, so waiting on it would
     * mean the door never drew. What has to have answered is `/auth/me`,
     * which is what decides between all three — and a **refused**
     * `/auth/me` is an answer: every question this hook asks is downstream
     * of that read, so once it has failed there is nothing left for
     * `/setup` to decide.
     *
     * It is [`decided`] above, and it is read through a latch and a clock
     * rather than directly. Both are there because of what this value turns
     * out to be, and the note on each says what went wrong without it.
     */
    ready: answered,
  };
}

/**
 * What the profile menu's Updates row says, from both of the things that answer
 * to it, and whether the avatar is marked.
 *
 * The deployment, asked every ten minutes because the answer changes monthly,
 * and this app's own build, which `src/update.ts` watches on the same beat.
 * Neither one on its own is the question somebody glancing at the avatar is
 * asking, which is simply whether there is an update to take.
 */
export function useUpdatesRow(): { label: string; dot: boolean } {
  const q = useGetUpdates({ query: { refetchInterval: 10 * 60_000, retry: false, staleTime: 60_000 } });
  const build = useBuild();
  return updatesRow(q.data, build.newer);
}

/** Named agent connections — whose subscription a session runs on. */
export function useAccounts() {
  const q = useListAccounts();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/**
 * The directories this person can reach, with what they may do in each.
 *
 * Where something is filed decides who can see it, so this is what the "Filed
 * in" choice is built from and what turns the `d/<slug>` in a path into a name.
 * Match on `slug`, not on `id`: the slug is the part that appears in a path, and
 * the name is free to change without anything moving.
 *
 * Only the ones that can be worked in are somewhere to put new work — being
 * allowed to look at a directory is not being allowed to file your own work
 * there, where you could then not follow it.
 */
/** Every skill this person can reach, with their own defaults folded in. */
export function useSkills() {
  const q = useListSkills();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/** The instructions and the file list of a skill's current version. */
export function useSkillDetail(id: string) {
  const q = useSkillDetailQuery(id);
  return { data: q.data, loading: q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

export function useSkillVersions(id: string) {
  const q = useListVersions(id);
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/** What one session is reading. Empty until somebody chooses. */
export function useSessionSkillIds(session: string) {
  const q = useSessionSkills(session);
  return {
    data: q.data?.selected ?? [],
    // Each of the session's repositories with this person's defaults there,
    // and what they have on everywhere: what "from defaults" is measured against.
    repos: q.data?.repos ?? [],
    alwaysOn: q.data?.alwaysOn ?? [],
    loading: q.isPending,
    error: q.error ? why(q.error) : null,
  };
}

/**
 * The agent teams: a lead profile and the tree of positions under it.
 *
 * Read in four places that have to agree — the Agent teams screen, the
 * profiles library (which teams use each profile), the composer's picker, and
 * the schedule editor — so it is one hook rather than four fetches.
 */
export function useAgentTeams() {
  const q = useListAgentTeams();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/** The names of the teams holding a position on this profile, each once. */
export function teamsUsing(teams: AgentTeam[], role: string): string[] {
  return teams.filter((t) => t.positions.some((p) => p.profile === role)).map((t) => t.name);
}

export function useDirectories() {
  const q = useListDirectories();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/** Where issues come from. */
export function useTrackers() {
  const q = useListTrackers();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/** What one tracker's list can be narrowed to: repositories, or teams. */
export function useTrackerScopes(id: string, enabled: boolean): Feed<TaskScope[]> {
  const q = useListTrackerScopes(id, { query: { enabled: enabled && !!id } });
  return { data: q.data ?? [], loading: enabled && q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/** One directory of a session's workspace, off the worker. */
export function useWorkspaceFiles(sessionId: string | null, path: string) {
  const on = !!sessionId;
  const q = useListFiles(sessionId ?? "", { path } as never, { query: { enabled: on } });
  return { data: q.data ?? [], loading: on && q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/** A changed file: `path` as the server names it, `at` where it sits in the workspace. */
export type ChangedFile = FileDiff & { at: string };

/**
 * What a session has changed, as the control plane sees it — polled the way
 * the web does, since edits are not on the event stream.
 *
 * With one checkout the server leaves paths repository-relative (the ship
 * flow wants them that way); with several it puts the checkout's directory in
 * front. The tree and the tabs are workspace-relative either way, so `at` is
 * the path with the directory always in front.
 */
export function useDiff(
  session: Pick<Session, "id" | "checkouts"> | null,
  since: DiffSince = "Base",
  /* For a caller that marks a tree rather than drawing a patch. The answer
     carries `fresh` and the line counts and nothing else, which is a few
     hundred bytes where the patches were megabytes — on an eight-second
     poll — and the worker never runs `git diff` at all. */
  namesOnly = false,
) {
  const on = !!session;
  const q = useSessionDiff(session?.id ?? "", { since, ...(namesOnly ? { namesOnly } : {}) }, { query: { enabled: on, refetchInterval: 8000 } });
  const data = useMemo<ChangedFile[]>(() => {
    const files = (q.data ?? []) as FileDiff[];
    const dirs = (session?.checkouts ?? []).map((c) => c.path).filter((p): p is string => !!p);
    const only = dirs.length === 1 ? dirs[0] : null;
    return files.map((d) => ({ ...d, at: only && !d.path.startsWith(`${only}/`) ? `${only}/${d.path}` : d.path }));
  }, [q.data, session?.checkouts]);
  return { data, loading: on && q.isPending, error: q.error ? why(q.error) : null, trouble: trouble(q.error) };
}

/**
 * Tokens spent by each of these sessions — a workspace and its children — for
 * the Overview tab's budget. One request for the whole set, keyed on the sorted
 * ids so it dedupes, refetched on a slow beat while a team is at work.
 */
export function useTokenUsage(ids: string[]) {
  const key = useMemo(() => [...ids].sort(), [ids]);
  const q = useQuery({
    queryKey: ["token-usage", key],
    queryFn: () => tokenUsage({ ids: key }),
    enabled: key.length > 0,
    refetchInterval: 15000,
  });
  return useMemo(() => {
    const m = new Map<string, number>();
    for (const r of q.data ?? []) m.set(r.sessionId, r.tokens);
    return m;
  }, [q.data]);
}
