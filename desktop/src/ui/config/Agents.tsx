/**
 * Agents and the accounts they run on.
 *
 * An agent is a thing installed on a host; an account is whose subscription
 * it uses. Connecting one is `ConnectAccount`; this is the list — what each
 * account is called, whether it is connected, what is left of its allowance,
 * and which one new work runs on.
 */
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Check, ChevronDown, Download, Plus, Puzzle, RefreshCw, Trash2 } from "lucide-react";
import { AgentMark } from "~/components/AgentMark";
import { Icon } from "~/components/ui";
import type { Account, AgentView, Updated } from "~/api/generated/model";
import { getListAgentsQueryKey, useCheckAgents, useConfigureAgent, useForgetAgent, useInstallAgent, useUpdateAgent } from "~/api/generated/agents/agents";
import { getListAccountsQueryKey, useTestAccount, useUpdateAccount } from "~/api/generated/accounts/accounts";
import { ADD_A_CONNECTION, CONNECTIONS, ONLY_HARNESS_WITH_A_BASE_URL, TEST, WHY_FEWER_MODELS, connectionNote } from "~/ui/config/connections";
import { quota } from "~/api/accounts";
import { useAccounts, useAgents, useHosts } from "~/data";
import { Group, Rows, Section, WhereTo } from "~/ui/config/bits";
import { WhoCanAccess } from "~/ui/Sharing";
import { useDirectories } from "~/data";
import { ConnectAccount } from "~/ui/config/ConnectAccount";
import { useConfirm } from "~/ui/Confirm";

export function Agents({ live }: { live: boolean }) {

  const cache = useQueryClient();
  const agents = useAgents();
  const accounts = useAccounts();
  const check = useCheckAgents();
  const [open, setOpen] = useState<string | null>(null);
  const [connecting, setConnecting] = useState<{ agent: AgentView; account?: Account } | null>(null);

  return (
    <>
      <Section
        title="Agents"
        note="What is installed where, and whether it is signed in."
        settling={agents.loading}
        trouble={agents.trouble}
        error={agents.error}
        action={live && <button disabled={check.isPending} onClick={() => check.mutate(undefined as never, { onSuccess: () => cache.invalidateQueries({ queryKey: getListAgentsQueryKey() }) })} className="btn plain"><Icon of={RefreshCw} size={12} />{check.isPending ? "Checking…" : "Check all"}</button>}
      >
        <Group>
        <Rows feed={agents} icon={Puzzle} empty="No agent configured"
          note="An agent is installed on a machine and runs on somebody’s subscription.">
          {agents.data.map((a) => (
            <div key={a.kind}>
              <button onClick={() => setOpen(open === a.kind ? null : a.kind)} className="r">
                <span className="g">
                  <AgentMark agent={a.kind} size={16} />
                </span>
                <span className="tx">
                  <b>{a.label}</b>
                  <s>{a.hosts.filter((h) => h.installed).length} of {a.hosts.length} machine{a.hosts.length === 1 ? "" : "s"} · {accounts.data.filter((x) => x.kind === a.kind).length} account{accounts.data.filter((x) => x.kind === a.kind).length === 1 ? "" : "s"}</s>
                </span>
                {/* The word, and a dot beside it. Never a filled block: this is
                    a fact about the row, not a warning about it. */}
                <span className="said">{a.credentialSet ? "signed in" : a.needsCredential ? "needs an account" : "no credential needed"}</span>
                <span className="st" data-s={a.credentialSet ? "ok" : a.needsCredential ? "warn" : "off"} />
                <span className="g">
                  <ChevronDown className={`h-3.5 w-3.5 transition-transform ${open === a.kind ? "rotate-180" : "-rotate-90"}`} strokeWidth={2} />
                </span>
              </button>
              {open === a.kind && live && <AgentDetail agent={a} accounts={accounts.data.filter((x) => x.kind === a.kind)} onConnect={(account) => setConnecting({ agent: a, account })} />}
            </div>
          ))}
        </Rows>
        </Group>

        <WhereTo>
          When an account runs out, a workspace can be <b>handed to another one mid-conversation</b>
          — the composer offers it, and says plainly if the hand-off changes what the agent is
          allowed to do.
        </WhereTo>
      </Section>
      {connecting && <ConnectAccount agent={connecting.agent} account={connecting.account} onClose={() => setConnecting(null)} />}
    </>
  );
}

function AgentDetail({ agent, accounts, onConnect }: { agent: AgentView; accounts: Account[]; onConnect: (account?: Account) => void }) {

  const confirm = useConfirm();
  const cache = useQueryClient();
  const hosts = useHosts();
  const install = useInstallAgent();
  const update = useUpdateAgent();
  const configure = useConfigureAgent();
  const forget = useForgetAgent();
  const change = useUpdateAccount();
  const test = useTestAccount();
  /* pi, and nothing else: a harness that authenticates against one provider
     offers no choice of one. */
  const connects = agent.providers.length > 0;
  const refresh = () => Promise.all([cache.invalidateQueries({ queryKey: getListAgentsQueryKey() }), cache.invalidateQueries({ queryKey: getListAccountsQueryKey() })]);
  const [renaming, setRenaming] = useState<{ id: string; name: string } | null>(null);
  // Hosts the control plane can say are behind — never a host whose version it
  // could not read, and never one ahead of the feed. See `updates::agents`.
  // ...and that this person may actually move. A colleague's machine being
  // stale is worth seeing; offering a button that the endpoint would skip is
  // not. `mayUpdate` and the gate on the endpoint are one predicate.
  const stale = agent.hosts.filter((h) => h.behind && h.mayUpdate);
  // What an update run could not do. Shown rather than left to the rows: a host
  // that stayed behind because its update failed looks exactly like one nobody
  // pressed the button for.
  const [failed, setFailed] = useState<Updated[]>([]);
  // The version on screen is the version installed, even if a release lands
  // between the check and the press.
  const wanted = agent.latestVersion ?? undefined;

  return (
    <div className="space-y-3 border-t border-line-soft bg-ground/40 px-3.5 py-3">
      <div>
        <div className="flex items-center gap-2">
          <span className="text-meta text-dim">On each machine</span>
          {agent.latestVersion && <span className="font-mono text-micro text-mute">{agent.latestVersion} published</span>}
          {stale.length > 0 && agent.supported && (
            <button
              disabled={update.isPending}
              onClick={() => void confirm({
                title: `Update ${agent.label} on ${stale.length} machine${stale.length === 1 ? "" : "s"}?`,
                body: <>Fetches {agent.latestVersion} onto {stale.map((h) => h.hostName).join(", ")}. Sessions already running keep the copy they started with.</>,
                action: "Update all",
              }).then((ok) => ok && update.mutate({ kind: agent.kind }, { onSuccess: (results) => { setFailed(results.filter((r) => r.error)); void refresh(); } }))}
              className="control ml-auto h-6 border border-line bg-raise text-micro text-bone hover:bg-overlay disabled:text-mute"
            >
              <Icon of={Download} size={12} />{update.isPending ? "Updating…" : `Update all (${stale.length})`}
            </button>
          )}
        </div>
        {failed.length > 0 && <p className="mt-1.5 text-meta text-kind-data">{failed.map((r) => `${r.hostName}: ${r.error}`).join(" · ")}</p>}
        <div className="mt-1.5 space-y-1">
          {hosts.data.map((h) => {
            const on = agent.hosts.find((x) => x.hostId === h.id);
            return (
              <div key={h.id} className="flex items-center gap-2 rounded-md bg-ground px-2.5 py-1.5 text-ui">
                <span className="min-w-0 flex-1 truncate text-text">{h.name}</span>
                <span className="font-mono text-micro text-mute">{on?.installed ? (on.version ?? "installed") : "not installed"}{on?.loggedIn ? " · signed in" : ""}</span>
                {on?.behind && agent.latestVersion ? <span className="font-mono text-micro text-kind-data">→ {agent.latestVersion}</span> : null}
                <button disabled={install.isPending || update.isPending || !agent.supported || !on?.mayUpdate} onClick={() => install.mutate({ kind: agent.kind, data: { hostId: h.id, version: wanted } }, { onSuccess: refresh })} className="control h-6 border border-line bg-raise text-micro text-bone hover:bg-overlay disabled:text-mute"><Icon of={Download} size={12} />{on?.behind ? "Update" : on?.installed ? "Reinstall" : "Install"}</button>
              </div>
            );
          })}
          {hosts.data.length === 0 && <p className="text-meta text-mute">Add a machine first.</p>}
        </div>
      </div>

      {agent.needsCredential && (
        <div>
          <div className="flex items-center gap-2">
            <span className="text-meta text-dim">{connects ? CONNECTIONS : "Accounts"}</span>
            <button onClick={() => onConnect()} className="control ml-auto h-6 border border-line bg-raise text-micro text-bone hover:bg-overlay"><Icon of={Plus} size={12} />{connects ? ADD_A_CONNECTION : "Connect an account"}</button>
          </div>
          <div className="mt-1.5 space-y-1">
            {accounts.map((a) => {
              const connected = a.state === "connected" && a.credentialSet;
              return (
                <div key={a.id} className="flex items-center gap-2 rounded-md bg-ground px-2.5 py-1.5 text-ui">
                  {renaming?.id === a.id ? (
                    <input autoFocus value={renaming.name} onChange={(e) => setRenaming({ id: a.id, name: e.target.value })} onKeyDown={(e) => { if (e.key === "Enter") change.mutate({ id: a.id, data: { name: renaming.name } }, { onSuccess: () => { refresh(); setRenaming(null); } }); if (e.key === "Escape") setRenaming(null); }} className="min-w-0 flex-1 rounded border border-line bg-panel px-1.5 py-0.5 text-ui text-bone focus:outline-none" />
                  ) : (
                    <span className="min-w-0 flex-1">
                      <span className="block truncate text-text">
                        {a.name}
                        {a.isDefault && <span className="ml-1.5 text-micro text-mute">· default</span>}
                        {!a.enabled && <span className="ml-1.5 text-micro text-mute">· disabled</span>}
                      </span>
                      <span className={`block truncate text-micro ${connected ? "text-mute" : "text-kind-data"}`}>
                        {connected
                          ? connects
                            ? /* Nothing here is coloured: pi's options are pi's
                                 own, and an unpriced endpoint says so rather
                                 than showing a cost of zero. */
                              [connectionNote(agent, a), a.baseUrl].filter(Boolean).join(" · ")
                            : [a.identity, quota(a)].filter(Boolean).join(" · ")
                          : a.state === "connected" ? "no credential held" : a.state}
                      </span>
                    </span>
                  )}
                  {/* A subscription is shared by filing it where a team can
                      reach it. Its credential goes with it — re-sealed under the
                      directory — and a borrowed one still spends the quota of
                      whoever's subscription it is. */}
                  <WhoCanAccess look="chip" kind="agentAccount" id={a.id} path={a.path} />
                  {renaming?.id !== a.id && <button onClick={() => setRenaming({ id: a.id, name: a.name })} className="text-micro text-mute hover:text-bone">rename</button>}
                  {/* Every connection has an endpoint to ask: one Firetower
                      ships with has a known address, and anything else named
                      one. The list is read once when the connection is made,
                      because a session start that waits on somebody else's
                      server fails for a reason nobody can see — so this is
                      where "is it still right" is asked, and it is also how a
                      connection made before Firetower fetched lists gets
                      one. */}
                  {a.provider && connected && <button disabled={test.isPending} onClick={() => test.mutate({ id: a.id }, { onSuccess: refresh })} className="text-micro text-mute hover:text-bone disabled:text-mute">{test.isPending ? "Testing…" : TEST}</button>}
                  <button onClick={() => onConnect(a)} className="text-micro text-mute hover:text-bone">{connected ? "reconnect" : "finish connecting"}</button>
                  {!a.isDefault && a.enabled && connected && <button onClick={() => change.mutate({ id: a.id, data: { isDefault: true } }, { onSuccess: refresh })} className="text-micro text-mute hover:text-bone">make default</button>}
                  {!a.isDefault && <button onClick={() => change.mutate({ id: a.id, data: { enabled: !a.enabled } }, { onSuccess: refresh })} className="text-micro text-mute hover:text-bone">{a.enabled ? "disable" : "enable"}</button>}
                </div>
              );
            })}
            {accounts.length === 0 && <p className="text-meta text-mute">None yet. A workspace needs one to run on.</p>}
            {connects && <p className="text-meta text-mute">{ONLY_HARNESS_WITH_A_BASE_URL}</p>}
            {/* Why a count here is smaller than the provider's own total. */}
            {connects && accounts.some((a) => a.modelChoices.length > 0) && (
              <p className="text-meta text-mute">{WHY_FEWER_MODELS}</p>
            )}
          </div>
        </div>
      )}

      <div className="flex items-center gap-2">
        <label className="flex items-center gap-2 text-meta text-dim">
          <input type="checkbox" checked={agent.enabled} onChange={(e) => configure.mutate({ kind: agent.kind, data: { enabled: e.target.checked, mode: (agent.mode ?? "Subscription") as never } }, { onSuccess: refresh })} />
          Offered when starting work
        </label>
        <button onClick={() => void confirm({ title: `Forget ${agent.label}'s configuration on this server?`, action: "Forget", tone: "danger" }).then((ok) => ok && forget.mutate({ kind: agent.kind }, { onSuccess: refresh }))} className="control ml-auto text-mute hover:text-brick"><Trash2 className="h-3.5 w-3.5" strokeWidth={1.75} />Forget</button>
      </div>
    </div>
  );
}
