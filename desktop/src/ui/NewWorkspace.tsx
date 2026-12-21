/**
 * Starting work.
 *
 * A workspace is a checkout on a machine with agents in it, so the form has to
 * ask for all three — and the contract is `NewSession`, not what seems like
 * enough. An earlier version of this asked for a name, one repository, a branch
 * and a first message, which is a plausible-looking form that cannot express
 * half of what a workspace is: several repositories cut at different bases,
 * which machine, whose subscription, and
 * how it competes for that machine when other agents are already on it.
 *
 * The UI is this client's own. The fields, their meaning and the payload are
 * the web build's, because there is one control plane and it has one idea of
 * what starting work means.
 *
 * **No prompt is sent, ever** — including from a task. The agent starts and
 * waits; what you want doing is said in the conversation, where it can be
 * answered. A task seeds the composer instead, unsent.
 */
import { useEffect, useMemo, useRef, useState } from "react";
import { Check, ChevronDown, Cpu, GitBranch, Plus, Search, Server, UsersRound, X } from "lucide-react";
import { HostMark, Icon } from "~/components/ui";
import { AgentMark, AGENT_LABEL } from "~/components/AgentMark";
import { useListRoles } from "~/api/generated/roles/roles";
import { canRun, NoMachine, resolve, type Where } from "~/components/WhereItRuns";
import { useCanRent } from "~/ui/config/can-rent";
import { Readout, isReady } from "~/components/HostReadiness";
import { useHostReadiness } from "~/api/generated/hosts/hosts";
import { machineLabel, machines } from "~/api/environments";
import type { Agent } from "~/api/generated/model";
import { useCreateSession } from "~/api/generated/sessions/sessions";
import { usable } from "~/api/accounts";
import { useAccounts, useAgents, useHostOf, useHosts, useRepos } from "~/data";
import { ConnectAccount } from "~/ui/config/ConnectAccount";
import type { Backend } from "~/fleet";
import { navigate } from "~/shims/next-navigation";
import { leaveDraft } from "~/workspace/draft";
import { isMac } from "~/platform";

export type Seed = {
  title?: string;
  repo?: string;
  issue?: string;
  taskKey?: string;
  taskUrl?: string;
  /** The composer, pre-filled — how "Create with AI" arrives from a config
   *  screen, with a line like "I want to create a skill that " already typed. */
  prompt?: string;
  /** Another agent in an existing workspace rather than a new one. */
  workspaceId?: string;
};

type Checkout = { id: string; slug: string; base?: string };

/** `auth refactor` → `agent/auth-refactor`, the way the web build suggests one. */
const slug = (name: string) =>
  name.trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");

export function NewWorkspace({
  backend,
  seed,
  onClose,
}: {
  backend: Backend;
  seed?: Seed;
  onClose: () => void;
}) {
  const hostOf = useHostOf();
  const { data: repos, loading: findingRepos } = useRepos();
  const { data: hosts } = useHosts();
  const { data: agents } = useAgents();
  const { data: accounts } = useAccounts();
  const create = useCreateSession();

  const [name, setName] = useState(seed?.title ?? "");
  const [checkouts, setCheckouts] = useState<Checkout[]>([]);
  const [branch, setBranch] = useState("");
  const [typed, setTyped] = useState(false);
  const [where, setWhere] = useState<Where>({ machine: "", hostId: "", agent: "" });
  const [profileId, setProfileId] = useState<string | null>(null);
  const [accountId, setAccountId] = useState("");
  const [adding, setAdding] = useState(false);
  const [connecting, setConnecting] = useState(false);

  /* A task names a repository; the id it maps to is only knowable once the
     server has answered. */
  useEffect(() => {
    if (checkouts.length > 0 || repos.length === 0) return;
    const wanted = seed?.repo ? repos.find((r) => r.slug === seed.repo) : undefined;
    if (wanted) setCheckouts([{ id: wanted.id, slug: wanted.slug }]);
  }, [repos, seed?.repo, checkouts.length]);

  const all = useMemo(() => machines(hosts), [hosts]);
  /* Whether there is a second verb in the blocked moment. False on every
     self-hosted installation, where this draws exactly what it always has. */
  const { canRent } = useCanRent();
  const { host } = useMemo(() => resolve(hosts, where), [hosts, where]);

  const runsHere = (kind: Agent) => {
    const a = agents.find((x) => x.kind === kind);
    return !!a && !!host && canRun(a, host.id);
  };

  /* The profiles you can start a workspace as. A profile that pins an engine
     decides it; the picker then shows it rather than offering a choice. */
  const profiles = useListRoles().data ?? [];
  const profile = profiles.find((p) => p.id === profileId);
  const pinned = (profile?.agent ?? undefined) as Agent | undefined;

  const kind = (pinned ||
    where.agent ||
    agents.find((a) => host && canRun(a, host.id))?.kind ||
    agents[0]?.kind) as Agent | undefined;

  /* The accounts this can run on. There is no "default" entry: the default
     is one of these, preselected, and with none of them there is nothing to
     start on. */
  const mine = useMemo(() => accounts.filter((a) => a.kind === kind && usable(a)), [accounts, kind]);
  const account = mine.find((a) => a.id === accountId);
  useEffect(() => {
    if (account || mine.length === 0) return;
    setAccountId((mine.find((a) => a.isDefault) ?? mine[0]).id);
  }, [account, mine]);

  const suggested = name ? `agent/${slug(name)}` : "";
  const shown = typed ? branch : suggested;
  // The same readout the panel shows, for this machine and this agent, so a
  // missing agent is an Install button here and not a refusal after Start.
  const readiness = useHostReadiness(host?.id ?? "", { agent: kind }, { query: { enabled: !!host && !!kind, retry: false, staleTime: 5000 } });
  /* **A repository is not required.** With none, this is a bare agent: a
     directory on the machine with an agent waiting in it and nothing checked
     out. The name is, because it is all such a workspace has to be listed
     under — there is no branch to fall back on. */
  const ready = !!name.trim() && !!host && !!kind && !!account && isReady(readiness.data) && !create.isPending;

  /* Escape belongs to whatever is on top.
     The repository list is a layer of its own, and sending Escape past it to
     the sheet threw away a half-filled form because somebody changed their
     mind about one field. The list shuts; everything typed stays. */
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (adding) setAdding(false);
        else onClose();
      }
      if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) go();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const go = () => {
    if (!ready || !kind || !account) return;
    create.mutate(
      {
        data: {
          name: name.trim(),
          taskKey: seed?.taskKey,
          taskUrl: seed?.taskUrl,
          workspaceId: seed?.workspaceId as never,
          repos: checkouts.map((c) => ({ repoId: c.id, base: c.base })),
          agent: kind,
          profile: profileId ?? undefined,
          accountId: account.id,
          // Nothing to cut a branch from, and the field above is not drawn.
          branch: checkouts.length ? shown.trim() || undefined : undefined,
          hostId: host?.id,
        },
      },
      {
        onSuccess: (made) => {
          onClose();
          const session = made as { id: string; workspaceId?: string | null };
          // The issue lands in the composer, unsent. Add "let's plan this
          // before touching anything", delete half of it, or send it unchanged.
          if (seed?.taskUrl) leaveDraft(session.id, `${seed.title ?? ""}\n${seed.taskUrl}`.trim());
          navigate(`/sessions/${session.workspaceId ?? session.id}`);
        },
      },
    );
  };

  const unpicked = repos.filter((r) => !checkouts.some((c) => c.id === r.id));
  /* The list of repositories: fixed to the window rather than to the sheet,
     because the sheet clips what leaves it, and a list of ten repositories
     leaves it. Filtered as you type; ↵ takes the first match. */
  const [wanted, setWanted] = useState("");
  const addAt = useRef<HTMLButtonElement>(null);
  const [listAt, setListAt] = useState<{ left: number; top: number } | null>(null);
  const openList = () => {
    const r = addAt.current?.getBoundingClientRect();
    if (r) setListAt({ left: Math.min(r.left, window.innerWidth - 22 * 16 - 12), top: r.bottom + 6 });
    setWanted("");
    setAdding(!adding);
  };
  const needle = wanted.trim().toLowerCase();
  const offered = needle ? unpicked.filter((r) => r.slug.toLowerCase().includes(needle)) : unpicked;
  const take = (r: (typeof repos)[number]) => {
    setCheckouts((held) => [...held, { id: r.id, slug: r.slug }]);
    setAdding(false);
  };

  return (
    <div
      className="fixed inset-0 z-(--z-sheet) flex items-start justify-center overflow-y-auto bg-scrim py-[7vh] backdrop-blur-[3px]"
      onMouseDown={onClose}
    >
      <div
        onMouseDown={(e) => e.stopPropagation()}
        className="w-[38rem] overflow-hidden rounded-2xl border border-line bg-panel shadow-(--shadow-float)"
      >
        <div className="flex items-center gap-3 border-b border-line px-5 py-3.5">
          <h2 className="text-title text-bone">{seed?.workspaceId ? "Another agent" : "New workspace"}</h2>
          {seed?.issue && (
            <span className="rounded-md border border-line bg-raise px-2 py-0.5 font-mono text-micro text-dim">
              {seed.issue}
            </span>
          )}
          <button
            onClick={onClose}
            className="ml-auto grid h-7 w-7 place-items-center rounded-md text-mute transition-colors hover:bg-raise hover:text-bone"
          >
            <X className="h-4 w-4" strokeWidth={1.75} />
          </button>
        </div>

        <div className="space-y-4 px-5 py-4">
          <Field label="Name" hint="What this branch is for">
            <input
              autoFocus
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="auth refactor"
              className="w-full rounded-lg border border-line bg-ground px-3 py-2 text-ui text-bone placeholder:text-mute focus:border-slate-deep focus:outline-none"
            />
          </Field>

          <Field
            label="Repository"
            hint={
              checkouts.length > 1
                ? "One branch, cut in each"
                : checkouts.length === 0
                  ? "Optional"
                  : undefined
            }
          >
            <div className="flex flex-wrap items-center gap-1.5">
              {checkouts.map((c) => (
                <Chip
                  key={c.id}
                  checkout={c}
                  onBase={(base) =>
                    setCheckouts((held) => held.map((h) => (h.id === c.id ? { ...h, base } : h)))
                  }
                  onRemove={() => setCheckouts((held) => held.filter((h) => h.id !== c.id))}
                />
              ))}

              <div className="relative">
                {/* Named outright. `Field` is a `<label>`, a `<button>` is
                    labelable, so without this the trigger answers to
                    everything else in the field — the hint, the chips, and
                    now the `esc` key beside the search. */}
                <button
                  ref={addAt}
                  aria-label={checkouts.length === 0 ? "Choose a repository" : "Add another repository"}
                  onClick={openList}
                  className="control border border-dashed border-line-soft text-mute hover:bg-raise hover:text-bone"
                >
                  {checkouts.length === 0 ? "Choose a repository" : "+ another"}
                </button>

                {adding && listAt && (
                  <>
                    <button className="catcher z-[60]" onClick={() => setAdding(false)} />
                    <div style={listAt} className="fixed z-[70] w-[22rem] overflow-hidden rounded-lg border border-line lift shadow-(--shadow-float)">
                      <div className="flex items-center gap-2 border-b border-line px-2.5">
                        <Search className="h-3.5 w-3.5 shrink-0 text-mute" strokeWidth={1.75} />
                        <input
                          autoFocus
                          value={wanted}
                          onChange={(e) => setWanted(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter" && offered[0]) take(offered[0]);
                          }}
                          placeholder="Find a repository"
                          className="min-w-0 flex-1 bg-transparent py-2 text-ui text-bone placeholder:text-mute focus:outline-none"
                        />
                        {/* The way out, written where it is used. Changing your
                            mind about the repository is as ordinary as picking
                            one, and a list whose only exits are a keystroke and
                            a click on nothing reads as a trap. */}
                        <button
                          type="button"
                          onClick={() => setAdding(false)}
                          title="Close this list"
                          className="keycap shrink-0 transition-colors hover:bg-raise hover:text-bone"
                        >
                          {/* The word on the key, not `⎋`. At 11px the glyph
                              is a circle with an arrow in it and reads as a
                              reload control, which is the opposite of what it
                              does to a form somebody has half filled in. */}
                          esc
                        </button>
                      </div>
                      <div className="scroll-slim max-h-56 overflow-y-auto p-1">
                        {offered.length === 0 && (
                          <p className="px-2.5 py-2 text-meta text-mute">
                            {findingRepos
                              ? "Reading your repositories…"
                              : repos.length === 0
                                ? "Nothing connected yet."
                                : needle
                                  ? "No repository matches."
                                  : "All of them are in."}
                          </p>
                        )}
                        {offered.map((r) => (
                          <button key={r.id} onClick={() => take(r)} className="row w-full">
                            <HostMark kind={hostOf(r.slug)?.kind} size={12} className="shrink-0 text-mute" />
                            <span className="truncate font-mono text-ui text-text">{r.slug}</span>
                          </button>
                        ))}
                      </div>
                      {/* Connecting one lives in Configuration; this is the door. */}
                      <button
                        onClick={() => {
                          setAdding(false);
                          onClose();
                          navigate("/configuration#repositories");
                        }}
                        className="flex w-full items-center gap-2 border-t border-line px-3 py-2 text-left text-ui text-dim transition-colors hover:bg-raise hover:text-bone"
                      >
                        <Plus className="h-3.5 w-3.5 shrink-0" strokeWidth={1.75} />
                        Connect another repository…
                      </button>
                    </div>
                  </>
                )}
              </div>
            </div>
          </Field>

          {checkouts.length > 0 && (
            <Field label="Branch" hint="Cut from the base above">
              <div className="relative">
                <GitBranch
                  className="pointer-events-none absolute top-1/2 left-3 h-3.5 w-3.5 -translate-y-1/2 text-mute"
                  strokeWidth={1.75}
                />
                <input
                  value={shown}
                  onChange={(e) => {
                    setTyped(true);
                    setBranch(e.target.value);
                  }}
                  placeholder="agent/…"
                  spellCheck={false}
                  title={typed ? undefined : "Following the name — edit to fix it"}
                  className={`w-full rounded-lg border border-line bg-ground py-2 pr-3 pl-8 font-mono text-ui focus:border-slate-deep focus:outline-none ${
                    typed ? "text-bone" : "text-dim"
                  }`}
                />
              </div>
            </Field>
          )}

          {/* What this workspace is for, before the details of where it runs.
              A profile shapes the agent and decides whether it may delegate. */}
          <Field label="Start as">
            <div className="space-y-2">
              <div className="flex items-center gap-2">
                <Icon of={UsersRound} size={14} className="shrink-0 text-mute" />
                <select
                  value={profileId ?? ""}
                  onChange={(e) => setProfileId(e.target.value || null)}
                  className="min-w-0 flex-1 rounded-md border border-line bg-panel px-2 py-1.5 text-ui text-bone focus:outline-none"
                >
                  <option value="">Just an agent — no profile</option>
                  {profiles.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name}
                      {p.canDelegate ? " — manager" : ""}
                    </option>
                  ))}
                </select>
              </div>
              {profile && (
                <p className="px-0.5 text-micro text-mute">
                  {profile.does}
                  {profile.canDelegate
                    ? " · can hand work to your profiles"
                    : " · does the work itself"}
                </p>
              )}
            </div>
          </Field>

          {/* Machine, mode and agent are one control because what decides
              whether an agent can start is the three of them together. */}
          <Field label="Where it runs">
            {all.length === 0 ? (
              /* The shared block, not an empty select with a non-choice in it:
                 there is one thing to do and this is where it is said. The
                 agent chips go with it — with no machine there is nothing for
                 an agent to be installed on. */
              <div className="rounded-lg border border-line bg-ground">
                <NoMachine
                  canRent={canRent}
                  onAddMachine={() => navigate("/configuration/machines/add")}
                  onCreate={() => navigate("/configuration/machines/create")}
                />
              </div>
            ) : (
            <div className="space-y-2 rounded-lg border border-line bg-ground p-2.5">
              <div className="flex items-center gap-2">
                <Icon of={Server} size={14} className="shrink-0 text-mute" />
                <select
                  value={where.machine || (all[0]?.key ?? "")}
                  onChange={(e) => setWhere({ ...where, machine: e.target.value, hostId: "" })}
                  className="min-w-0 flex-1 rounded-md border border-line bg-panel px-2 py-1.5 text-ui text-bone focus:outline-none"
                >
                  {all.map((m) => (
                    <option key={m.key} value={m.key}>
                      {machineLabel(m)}
                    </option>
                  ))}
                </select>
              </div>

              {pinned ? (
                <div className="flex items-center gap-2 px-0.5 py-1 text-ui text-dim">
                  <AgentMark agent={pinned} size={13} className="text-dim" />
                  <span className="text-bone">{AGENT_LABEL[pinned]}</span>
                  <span className="text-micro text-mute">· set by the “{profile?.name}” profile</span>
                </div>
              ) : (
                <div className="flex flex-wrap gap-1.5 pt-0.5">
                  {agents.map((a) => {
                    const ok = runsHere(a.kind);
                    return (
                      <button
                        key={a.kind}
                        onClick={() => setWhere({ ...where, agent: a.kind })}
                        className={`control border ${
                          kind === a.kind
                            ? "border-line bg-overlay text-bone"
                            : "border-line bg-panel text-mute hover:bg-raise"
                        }`}
                        title={ok ? undefined : "Not installed there, or no account connected"}
                      >
                        <AgentMark agent={a.kind} size={12} />
                        {a.label}
                        {!ok && <span className="text-micro text-kind-data">·</span>}
                      </button>
                    );
                  })}
                </div>
              )}

              {host && kind && (
                <div className="overflow-hidden rounded-md border border-line bg-panel">
                  <Readout key={`${host.id}:${kind}`} host={host} agent={kind} agentLabel={agents.find((a) => a.kind === kind)?.label} />
                </div>
              )}
            </div>
            )}
          </Field>

          <Field label="Account" hint="Whose subscription this runs on">
            {mine.length > 0 ? (
              <div className="relative">
                <select
                  value={account?.id ?? ""}
                  onChange={(e) => setAccountId(e.target.value)}
                  className="w-full appearance-none rounded-lg border border-line bg-ground py-2 pr-8 pl-3 text-ui text-bone focus:border-slate-deep focus:outline-none"
                >
                  {mine.map((a) => (
                    <option key={a.id} value={a.id}>
                      {a.name}
                      {a.isDefault ? " · Default" : ""}
                    </option>
                  ))}
                </select>
                <ChevronDown
                  className="pointer-events-none absolute top-1/2 right-3 h-3.5 w-3.5 -translate-y-1/2 text-mute"
                  strokeWidth={2}
                />
              </div>
            ) : (
              <div className="flex items-center gap-3 rounded-lg border border-line bg-ground px-3 py-2">
                <span className="min-w-0 flex-1 text-ui text-kind-data">
                  No {agents.find((a) => a.kind === kind)?.label ?? "agent"} account connected.
                </span>
                {kind && agents.some((a) => a.kind === kind) && (
                  <button
                    type="button"
                    onClick={() => setConnecting(true)}
                    className="control h-7 border border-line bg-raise text-meta text-bone hover:bg-overlay"
                  >
                    <Icon of={Plus} size={12} />
                    Connect an account
                  </button>
                )}
              </div>
            )}
          </Field>

          {create.isError && (
            <p className="rounded-lg border border-brick-deep bg-brick-tint px-3 py-2 font-mono text-meta text-brick">
              {(create.error as { code?: string })?.code === "NoCapacity"
                ? "No host is available to take this."
                : ((create.error as { message?: string })?.message ?? "Couldn't create it.")}
            </p>
          )}
        </div>

        <div className="flex items-center gap-3 border-t border-line bg-ground/40 px-5 py-3">
          <span className="flex min-w-0 items-center gap-1.5 text-meta text-mute">
            <Icon of={Cpu} size={12} />
            {/* Truncating, for the same reason the composer's chip does: the
                machine's name is its owner's and `machineLabel` adds
                ` · user@host` to it. Here the row ends in Cancel and Create,
                so an untruncated name pushes the buttons rather than
                overflowing — the name is what gives way. */}
            <span className="truncate">
              {host ? machineLabel(all.find((m) => m.hosts.some((h) => h.id === host.id)) ?? all[0]) : backend.org}
            </span>
          </span>
          <button onClick={onClose} className="control ml-auto text-mute hover:bg-raise hover:text-bone">
            Cancel
          </button>
          <button
            disabled={!ready}
            onClick={go}
            className="control border border-line bg-bone font-medium text-ground transition-opacity hover:opacity-90 disabled:bg-raise disabled:text-mute"
          >
            {create.isPending ? "Starting…" : "Start it"}
            <span className="keycap ml-1">{isMac ? "⌘⏎" : "Ctrl+⏎"}</span>
          </button>
        </div>
      </div>
      {connecting && kind && agents.some((a) => a.kind === kind) && (
        <ConnectAccount
          agent={agents.find((a) => a.kind === kind)!}
          onClose={() => setConnecting(false)}
          onConnected={(made) => setAccountId(made.id)}
        />
      )}
    </div>
  );
}

/** One repository, and the branch it is cut from. */
function Chip({
  checkout,
  onBase,
  onRemove,
}: {
  checkout: Checkout;
  onBase: (base: string) => void;
  onRemove: () => void;
}) {
  const hostOf = useHostOf();
  const [editing, setEditing] = useState(false);

  return (
    <span className="flex items-center gap-1.5 rounded-lg border border-line bg-ground py-1 pr-1 pl-2.5">
      <HostMark kind={hostOf(checkout.slug)?.kind} size={12} className="shrink-0 text-mute" />
      <span className="font-mono text-ui text-bone">{checkout.slug}</span>

      {editing ? (
        <input
          autoFocus
          defaultValue={checkout.base ?? ""}
          onBlur={(e) => {
            onBase(e.target.value.trim());
            setEditing(false);
          }}
          onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
          placeholder="main"
          className="w-24 rounded border border-line bg-panel px-1.5 py-0.5 font-mono text-micro text-bone focus:outline-none"
        />
      ) : (
        <button
          onClick={() => setEditing(true)}
          title="The branch to cut from"
          className="rounded px-1.5 py-0.5 font-mono text-micro text-mute hover:bg-raise hover:text-dim"
        >
          from {checkout.base || "default"}
        </button>
      )}

      <button
        onClick={onRemove}
        className="grid h-5 w-5 place-items-center rounded text-mute transition-colors hover:bg-raise hover:text-bone"
      >
        <X className="h-3 w-3" strokeWidth={2} />
      </button>
    </span>
  );
}

function Field({
  label,
  hint,
  children,
}: {
  label: string;
  hint?: string;
  children: React.ReactNode;
}) {
  return (
    <label className="block">
      <span className="mb-1.5 flex items-baseline gap-2">
        <span className="text-ui text-dim">{label}</span>
        {hint && <span className="text-meta text-mute">{hint}</span>}
      </span>
      {children}
    </label>
  );
}
