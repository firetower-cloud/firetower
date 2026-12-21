/**
 * Whose subscription this conversation is running on, and what to do when it
 * runs out.
 *
 * Two pieces with one state between them. `AccountNotice` sits above the
 * input and draws the three states the product has and did not draw — a full
 * window that is not a stop, a selection with nothing left in it, and a
 * switcher that turned itself off — plus what a switch did.
 * `AccountSwitcher` wraps it, holds the state and draws the confirmation.
 * `src/api/accounts.ts` is the contract: which limit is a refusal, what the
 * candidates are, and `switchAccount` with the permission-change
 * acknowledgement when the hand-off is to another agent.
 *
 * **`AccountLine` is gone.** `account · on limit · Switch` was three answers
 * about one subject in a hint row under the bar; all three are on the one
 * plan control now (`~/ui/limits/PlanControl`) and in its menu.
 *
 * A turn in flight does not disable any of it. The account that stopped the
 * conversation is usually the one still holding a turn or an approval, and
 * waiting for either to clear means waiting for the limit to reset. The server
 * stops the agent as the first step of the switch, so `working` is something
 * to say here, not something to refuse on.
 */
import { createContext, useContext, useMemo, useState } from "react";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { X } from "lucide-react";
import { AgentMark } from "~/components/AgentMark";
import { Review } from "~/components/ui";
import { accountsKey, exhausted, quota, sessionAccountKey, switchAccount, usable, useAccounts, useSessionAccount } from "~/api/accounts";
import { useLimitPolicy, useResumeSwitching } from "~/api/limit-policy";
import { useNow } from "~/ui/clock";
import { LimitNotice } from "~/ui/limits/PlanMenu";
import { clockSaid, COPY, resetSaid } from "~/ui/limits/copy";
import { binding, refusingNow, shortName, windowShort, type Plan } from "~/ui/limits/rules";
import type { Account, Agent, AgentView, Limit, Session, Switch } from "~/api/generated/model";
import { getGetSessionQueryKey, getListSessionsQueryKey } from "~/api/generated/sessions/sessions";
import { useAgents, useHosts, why } from "~/data";
import { navigate } from "~/shims/next-navigation";
import { ConnectAccount } from "~/ui/config/ConnectAccount";

type Shared = {
  session: Session;
  label: string;
  account?: Account | null;
  loaded: boolean;
  blocked?: Limit;
  last?: Switch;
  pending: boolean;
  error: unknown;
  accounts: Account[];
  open: () => void;
  continueWith: (id: string) => void;
  /** Offer this one, with the confirmation the list offers. */
  pickFrom: (id: string) => void;
};

const Ctx = createContext<Shared | null>(null);

export function AccountSwitcher({ session, working, children }: { session: Session; working: boolean; children: React.ReactNode }) {
  const cache = useQueryClient();
  const current = useSessionAccount(session.id);
  const accounts = useAccounts();
  const agents = useAgents();
  const [choosing, setChoosing] = useState(false);
  const [selected, setSelected] = useState("");
  const [permissionChange, setPermissionChange] = useState(false);
  const [connecting, setConnecting] = useState<AgentView | null>(null);

  const own = agents.data.find((a) => a.kind === session.agent);
  const label = (kind: string) => agents.data.find((a) => a.kind === kind)?.label ?? kind;
  const account = current.data?.account;
  /* **Guarded on shape, not on presence.** `current.data?.limits` only
     guards `data`; an answer that is *there* but is not this shape — the
     mock's catch-all `[]`, a server one version out, a proxy returning
     something else — makes `.limits` undefined and `.find` throws, which
     takes the whole workspace down to the error boundary. Opening a child
     agent from the team rail did exactly that. Nothing here needs to be
     clever: the empty list is a correct answer for "no limits". */
  const limits = Array.isArray(current.data?.limits) ? current.data.limits : [];
  const switches = Array.isArray(current.data?.switches) ? current.data.switches : [];
  const blocked = limits.find((l) => exhausted(l));
  /* Not a candidate until it is known which one is current: a list drawn
     before the answer arrives would offer the account already in use. */
  const candidates = useMemo(() => {
    if (!current.data) return [];
    const list = (accounts.data ?? []).filter((a) => usable(a) && a.id !== account?.id);
    list.sort((a, b) => Number(b.kind === session.agent) - Number(a.kind === session.agent));
    return list;
  }, [accounts.data, account?.id, session.agent, current.data]);
  const chosen = candidates.find((a) => a.id === selected);
  const changesAgent = !!chosen && chosen.kind !== session.agent;
  const installedHere = (a: Account) => !!agents.data.find((x) => x.kind === a.kind)?.hosts.some((h) => h.hostId === session.hostId && h.installed);
  /* Named, because "this machine" named the control plane's own container and
     a session runs on a machine somebody added. Undefined for a machine this
     Firetower no longer has, which is a thing that can be said generically. */
  const on = useHosts().data.find((h) => h.id === session.hostId);
  /* `switches` is read off `current.data` through an `Array.isArray` guard
     above: `?.` guards `data` and not the field, and an answer that is there
     but is not this shape threw and took the workspace down. */
  const inFlight = switches.some((s) => s.state === "switching");
  const last = switches.at(-1);

  const switcher = useMutation({
    mutationFn: (accountId: string) => switchAccount(session.id, accountId, changesAgent && permissionChange),
    onSuccess: async (result) => {
      setChoosing(false);
      setSelected("");
      await Promise.all([
        cache.invalidateQueries({ queryKey: sessionAccountKey(session.id) }),
        cache.invalidateQueries({ queryKey: accountsKey }),
        cache.invalidateQueries({ queryKey: getGetSessionQueryKey(session.id) }),
        cache.invalidateQueries({ queryKey: getListSessionsQueryKey() }),
      ]);
      if (result.sessionId !== session.id) navigate(`/sessions/${result.sessionId}`);
    },
  });
  const pending = switcher.isPending || inFlight;

  const shared: Shared | null =
    own && !own.needsCredential
      ? null
      : {
          session,
          label: own?.label ?? session.agent,
          account,
          loaded: !!current.data,
          blocked,
          last,
          pending,
          error: switcher.error,
          accounts: accounts.data ?? [],
          open: () => setChoosing(true),
          pickFrom: (id) => {
            setSelected(id);
            setPermissionChange(false);
            setChoosing(true);
          },
          continueWith: (id) => {
            setSelected(id);
            switcher.mutate(id);
          },
        };

  return (
    <Ctx.Provider value={shared}>
      {children}

      {choosing && (
        <div className="fixed inset-0 z-(--z-sheet) flex items-start justify-center bg-scrim pt-[10vh] backdrop-blur-[3px]" onMouseDown={() => setChoosing(false)}>
          <div onMouseDown={(e) => e.stopPropagation()} className="w-[32rem] overflow-hidden rounded-2xl border border-line bg-panel shadow-(--shadow-float)">
            <div className="flex items-center gap-3 border-b border-line px-5 py-3.5">
              <h2 className="text-title text-bone">Continue this task</h2>
              <button onClick={() => setChoosing(false)} className="ml-auto grid h-7 w-7 place-items-center rounded-md text-mute hover:bg-raise hover:text-bone"><X className="h-4 w-4" strokeWidth={1.75} /></button>
            </div>

            <div className="space-y-3 px-5 py-4">
              <p className="text-ui text-dim">Your files, changes and branch stay in this workspace.</p>
              <div className="grid gap-1.5">
                {candidates.map((a) => {
                  const here = installedHere(a);
                  const handoff = a.kind !== session.agent;
                  return (
                    <button key={a.id} disabled={!here || pending} onClick={() => { setSelected(a.id); setPermissionChange(false); }} className={`flex items-start gap-3 rounded-lg border px-3 py-2.5 text-left disabled:opacity-50 ${selected === a.id ? "border-line bg-overlay" : "border-line-soft bg-ground hover:bg-raise"}`}>
                      <AgentMark agent={a.kind as Agent} size={12} className="mt-1 shrink-0 text-dim" />
                      <span className="min-w-0 flex-1">
                        <span className="block text-ui text-bone">{label(a.kind)} · {a.name}</span>
                        <span className="block text-meta text-mute">{here ? quota(a) : `Not installed on ${on?.name ?? "that machine"}`}</span>
                      </span>
                      {handoff && here && <span className="shrink-0 text-micro text-mute">hands off</span>}
                    </button>
                  );
                })}
                {current.data && candidates.length === 0 && <p className="text-meta text-mute">No other connected account.</p>}
                {!current.data && <p className="text-meta text-mute">Reading which account this runs on…</p>}
              </div>
              {changesAgent && (
                <>
                  <p className="text-ui text-dim">This starts another agent with a hand-off of the request and the progress so far. Its conversation opens in a new tab; this one stays.</p>
                  <label className="flex items-start gap-2 text-meta text-dim">
                    <input type="checkbox" checked={permissionChange} onChange={(e) => setPermissionChange(e.target.checked)} className="mt-0.5" />
                    Use the destination agent's default permissions: {chosen?.kind === "Codex" ? "workspace sandbox with network access and approvals on request" : "Claude Code auto permission mode; some tool calls may be approved automatically"}. Existing approvals are not carried over.
                  </label>
                </>
              )}
              {working && <p className="text-meta text-mute">The turn running now is stopped and picked up on the account you choose. Any approval it is waiting on is asked again from there.</p>}
              <div className="flex flex-wrap gap-4">
                {agents.data.filter((a) => a.supported && a.needsCredential).map((a) => (
                  <button key={a.kind} onClick={() => { setChoosing(false); setConnecting(a); }} className="text-meta text-dim hover:text-bone">+ Connect {a.label} account</button>
                ))}
              </div>
            </div>

            <div className="flex items-center gap-2 border-t border-line bg-ground/40 px-5 py-3">
              <button onClick={() => setChoosing(false)} className="control ml-auto text-mute hover:bg-raise hover:text-bone">Cancel</button>
              <button disabled={!chosen || pending || (changesAgent && !permissionChange)} onClick={() => switcher.mutate(selected)} className="control bg-bone font-medium text-ground hover:opacity-90 disabled:bg-raise disabled:text-mute">
                {pending ? "Switching…" : changesAgent ? "Hand off and continue" : "Switch and continue"}
              </button>
            </div>
          </div>
        </div>
      )}

      {connecting && (
        <ConnectAccount
          agent={connecting}
          onClose={() => setConnecting(null)}
          onConnected={(made) => {
            setSelected(made.id);
            if (made.kind === session.agent) switcher.mutate(made.id);
            else setChoosing(true);
          }}
        />
      )}
    </Ctx.Provider>
  );
}

/**
 * Above the input, only when there is something to deal with.
 *
 * Three states the product has today and did not draw, in the prototype's
 * own words: a window that is full **without being a stop**, a selection with
 * nothing left in it, and a switcher that has turned itself off. The fourth
 * thing here is the one that was always drawn — what a switch did, or why it
 * would not.
 */
/**
 * The switch confirmation, for whoever offers the plan to switch to.
 *
 * The account pane in the plan menu is that surface now. `pick` opens the
 * same confirmation the list in this file opens, with the cross-engine
 * permission acknowledgement on it, because changing engine changes what the
 * agent is allowed to do without asking. Null outside a session that has an
 * account at all.
 */
export function useAccountSwitch(): { pick: (accountId: string) => void } | null {
  const s = useContext(Ctx);
  return s ? { pick: s.pickFrom } : null;
}

export function AccountNotice({ onChoosePlans }: { onChoosePlans?: () => void } = {}) {
  const s = useContext(Ctx);
  if (!s) return null;
  return <LimitNotices shared={s} onChoosePlans={onChoosePlans} />;
}

function LimitNotices({ shared, onChoosePlans }: { shared: Shared; onChoosePlans?: () => void }) {
  const { session, blocked, last, account } = shared;
  const now = useNow();
  const policy = useLimitPolicy(session).data;
  const resume = useResumeSwitching(session);
  const accounts = (useAccounts().data ?? []) as Plan[];
  const pool = accounts.filter((a) => usable(a) && !!policy?.selection.includes(a.id));
  const said = shared.error ? why(shared.error) : null;

  /* A switch that disabled itself. The notice names the plan that failed, or
     names none when none was at fault: `accounts.rs:1147-1156` catches *any*
     `Err` out of the switch path, including a transient unreachable host, and
     the absence of a name is the whole difference between the two readings. */
  /* **These never drew falsely, and only by luck.** Every one of them reads
     a *negative* — switching is off, every plan is refusing — off a policy
     that fell back to an empty default, and the default happens to say
     switching is on. Flip that one line and every reload would have shown
     `Automatic switching is off`. A notice is a claim about the world and
     needs the world to have answered. */
  const stopped = policy && !policy.switchingEnabled ? policy.stopped : null;
  const switchingOff = !!policy && !policy.switchingEnabled;

  /* Every plan inside the selection is refusing. A dead end by design:
     nothing outside the ticks is offered, even here, which is the only thing
     that makes silent switching safe. */
  const spent = !!policy && pool.length > 0 && pool.every((a) => refusingNow(a));

  /* A full window is **not** a stop. The server keeps running until the
     provider refuses, and this says so rather than drawing a dead end. */
  const bind = account ? binding(account as Plan) : null;
  const full =
    !!bind && !blocked && (bind.status === "reached" || (bind.usedPercent ?? 0) >= 100);

  if (!switchingOff && !spent && !full && !blocked && !last && !said) return null;

  return (
    <>
      {switchingOff && (
        <LimitNotice
          title={
            stopped?.accountId
              ? COPY.notice.stopped(
                  accounts.find((a) => a.id === stopped.accountId)?.name ?? "another plan",
                  clockSaid(stopped.at),
                )
              : COPY.notice.stoppedNoPlan(clockSaid(stopped?.at))
          }
          sub={COPY.notice.stoppedSub}
          actions={
            <>
              <button
                className="btn primary sm"
                disabled={resume.isPending}
                onClick={() => resume.mutate()}
                data-testid="limit-resume"
              >
                {COPY.notice.resume}
              </button>
              {onChoosePlans && (
                <button className="btn quiet sm" onClick={onChoosePlans}>
                  {COPY.menu.choosePlans}
                </button>
              )}
            </>
          }
        />
      )}

      {!switchingOff && spent && (
        <LimitNotice
          title={COPY.notice.spent}
          sub={COPY.notice.spentSub(resetGroups(pool, now))}
          actions={
            onChoosePlans && (
              <button className="btn plain sm" onClick={onChoosePlans}>
                {COPY.menu.choosePlans}
              </button>
            )
          }
        />
      )}

      {!switchingOff && !spent && full && account && bind && (
        <LimitNotice
          title={COPY.notice.windowFull(
            account.name,
            windowShort(bind.scope),
            resetSaid(bind.resetsAt, now),
          )}
        />
      )}

      {/* What the switch did, and the way through to a conversation it
          started somewhere else. Unchanged. */}
      {(last || said) && (
        <Review tone="slate" className="mt-0 mb-2" testId="composer-notice">
          {last && (
            <p className={`text-meta ${last.state === "failed" ? "text-brick" : "text-mute"}`}>
              {last.detail ??
                (last.state === "switching"
                  ? "Account switch in progress…"
                  : `Continued on ${shared.accounts.find((a) => a.id === last.toAccountId)?.name ?? "another account"}.`)}
              {last.nextSessionId && (
                <button onClick={() => navigate(`/sessions/${last.nextSessionId}`)} className="ml-2 text-bone underline decoration-line underline-offset-2">Open continuation</button>
              )}
            </p>
          )}
          {said && <p className="mt-1 text-meta text-brick">{said}</p>}
        </Review>
      )}
    </>
  );
}

/**
 * Who comes back when: one clause per distinct reset, names joined.
 *
 * `Kevin and Alex reset at 18:40. Damien resets on Friday.` Grouped rather
 * than listed per plan, because four plans on one provider share a reset and
 * four identical clauses is the same fact said four times.
 */
function resetGroups(pool: Plan[], now: number): { names: string[]; reset: string }[] {
  const groups = new Map<string, string[]>();
  for (const a of pool) {
    const reset = resetSaid(binding(a)?.resetsAt, now);
    if (!reset) continue;
    groups.set(reset, [...(groups.get(reset) ?? []), shortName(a)]);
  }
  return [...groups].map(([reset, names]) => ({ names, reset }));
}
