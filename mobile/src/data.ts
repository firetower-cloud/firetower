/**
 * What the screens read: one hook per thing, off the generated client, with
 * the loading and error states already shaped for a screen.
 */
import { useListSessions } from "~/api/generated/sessions/sessions";
import { useListRepos } from "~/api/generated/repos/repos";
import { useListTasks } from "~/api/generated/tasks/tasks";
import { useListHosts } from "~/api/generated/hosts/hosts";
import { useListAgents } from "~/api/generated/agents/agents";
import { useListProviderRepos, useListProviders } from "~/api/generated/providers/providers";
import { useListAccounts } from "~/api/generated/accounts/accounts";
import { useListRoles } from "~/api/generated/roles/roles";
import { useListAgentTeams } from "~/api/generated/agent-teams/agent-teams";
import { useListProjects } from "~/api/generated/projects/projects";
import { useMe } from "~/api/generated/auth/auth";
import { useGetUpdates } from "~/api/generated/updates/updates";
import { showsDot } from "~/api/updates";
import { useListTrackers, useListTrackerScopes } from "~/api/generated/trackers/trackers";
import { useListSkills, useSessionSkills } from "~/api/generated/skills/skills";
import {
  getListSessionsQueryKey,
  useGetSession,
  useListFiles,
  useSessionDiff,
} from "~/api/generated/sessions/sessions";
import { useMemo } from "react";
import { useQueryClient } from "@tanstack/react-query";
import type {
  AgentTeam,
  DiffSince,
  FileDiff,
  Project,
  ListTasksParams,
  Page,
  RemoteRepo,
  Repo,
  Role,
  Session,
  Skill,
  Task,
  TaskScope,
} from "~/api/generated/model";

/** Everything a screen needs to know about where its data came from. */
export type Feed<T> = { data: T; loading: boolean; error: string | null };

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

export function useSessions(): Feed<Session[]> {
  const q = useListSessions();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null };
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
  return { data: q.data ?? null, loading: !!id && q.isPending, error: q.error ? why(q.error) : null };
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
    data: page?.tasks ?? [],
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
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null };
}

export function useHosts() {
  const q = useListHosts();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null };
}

export function useAgents() {
  const q = useListAgents();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null };
}

/** GitHub and the rest: whether they are connected, and as whom. */
export function useProviders() {
  const q = useListProviders();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null };
}

/**
 * What a git host says this person can clone.
 *
 * Asked with the token the control plane already holds, which is the whole
 * reason the phone can connect a repository without authorizing anything: the
 * account was connected once, on a desk, and this is the list that came with
 * it. Nothing here starts a device flow.
 *
 * The id is nullable because the screen renders before the providers have
 * arrived, and a query enabled against an empty id asks for `/providers//repos`.
 */
export function useProviderRepos(id: string | null): Feed<RemoteRepo[]> {
  const q = useListProviderRepos(id ?? "", { query: { enabled: !!id } });
  return { data: q.data ?? [], loading: !!id && q.isPending, error: q.error ? why(q.error) : null };
}

/**
 * Whether this server will accept any work under this account yet.
 *
 * Read from `auth/me` on every visit rather than remembered from the sign-in:
 * an administrator can reset a password under a running app, and the stored
 * user would go on saying everything is fine while every request was being
 * refused. That is what this exists to catch — without it the phone shows
 * "could not reach the control plane" on every screen for a server that is
 * answering perfectly.
 *
 * Only the password. A server that has not finished being set up is set up
 * from a desk, not from a phone, so there is nothing for this to say about it.
 */
export function useGate(): { locked: boolean; ready: boolean } {
  const me = useMe({ query: { staleTime: 60_000 } });
  return { locked: !!me.data?.user?.mustChangePassword, ready: !me.isPending };
}

/** The dot on Updates in the rail. Asked rarely: the answer changes monthly. */
export function useUpdatesDot(): boolean {
  const q = useGetUpdates({ query: { refetchInterval: 10 * 60_000, retry: false, staleTime: 60_000 } });
  return showsDot(q.data);
}

/** Named agent connections — whose subscription a session runs on. */
export function useAccounts() {
  const q = useListAccounts();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null };
}

/**
 * Agent profiles — the personas a session can be started as.
 *
 * `/api/v1/roles` has been generated into this client since the contract grew
 * them and nothing here read it: the phone could start a workspace and not say
 * who it was starting it as. The home composer's profile pick is the first
 * consumer.
 *
 * *Roles* on the wire and *profiles* in the interface, which is the naming the
 * other two clients already use — `Role` is the contract's word and no screen
 * says it.
 */
export function useProfiles(): Feed<Role[]> {
  const q = useListRoles();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null };
}

/**
 * The agent teams, for the home composer's pick.
 *
 * *Teams* in the interface and `agent_teams` on the wire, which is the
 * distinction the other two clients already draw: an **agent team** is a shape
 * of agents, and the word *team* on its own is a tracker's scope
 * (`useTrackerScopes`). Two different things, and the hook names say which.
 *
 * Generated into this client since the contract grew it, and nothing read it:
 * the phone listed the profiles a team is built out of and offered no way to
 * start the team. `useAgentTeams` is the desk's own name for the same answer.
 */
export function useAgentTeams(): Feed<AgentTeam[]> {
  const q = useListAgentTeams();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null };
}

/**
 * The projects a new workspace can be filed into.
 *
 * Read-only here, and that is the whole of the parity gap: the desk offers
 * *New project…* inside the same picker, which needs a name, a description and
 * a form — a project is authored on a desk, and this client files work into one.
 * The picker says where one is made instead. Same arrangement as
 * `ProfileSheet`'s footer.
 */
export function useProjects(): Feed<Project[]> {
  const q = useListProjects();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null };
}

/** Where issues come from. */
export function useTrackers() {
  const q = useListTrackers();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null };
}

/** What one tracker's list can be narrowed to: repositories, or teams. */
export function useTrackerScopes(id: string, enabled: boolean): Feed<TaskScope[]> {
  const q = useListTrackerScopes(id, { query: { enabled: enabled && !!id } });
  return { data: q.data ?? [], loading: enabled && q.isPending, error: q.error ? why(q.error) : null };
}

/* ── skills ──────────────────────────────────────────────────────────────
   Both of these are the desk's, under the desk's names: `desktop/src/data.ts`
   has `useSkills` and `useSessionSkillIds` and the phone's sheet reads the
   same two answers. The wrapper is deliberately **not** called
   `useSessionSkills` — that is the generated hook's own name, and two hooks of
   one name in one app is how an import comes to resolve to the wrong one. */

/** Every skill this person can reach, with their own defaults folded in. */
export function useSkills(): Feed<Skill[]> {
  const q = useListSkills();
  return { data: q.data ?? [], loading: q.isPending, error: q.error ? why(q.error) : null };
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

/** One directory of a session's workspace, off the worker. */
export function useWorkspaceFiles(sessionId: string | null, path: string) {
  const on = !!sessionId;
  const q = useListFiles(sessionId ?? "", { path } as never, { query: { enabled: on } });
  return { data: q.data ?? [], loading: on && q.isPending, error: q.error ? why(q.error) : null };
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
export function useDiff(session: Pick<Session, "id" | "checkouts"> | null, since: DiffSince = "Base") {
  const on = !!session;
  const q = useSessionDiff(session?.id ?? "", { since }, { query: { enabled: on, refetchInterval: 8000 } });
  const data = useMemo<ChangedFile[]>(() => {
    const files = (q.data ?? []) as FileDiff[];
    const dirs = (session?.checkouts ?? []).map((c) => c.path).filter((p): p is string => !!p);
    const only = dirs.length === 1 ? dirs[0] : null;
    return files.map((d) => ({ ...d, at: only && !d.path.startsWith(`${only}/`) ? `${only}/${d.path}` : d.path }));
  }, [q.data, session?.checkouts]);
  return { data, loading: on && q.isPending, error: q.error ? why(q.error) : null };
}
