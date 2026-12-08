/**
 * Connecting a subscription.
 *
 * One modal, two ways in, decided by the agent. Claude Code prints a token on
 * your own machine (`claude setup-token`) and the token is what is pasted
 * here; Codex signs a machine in with a code you approve in a browser, and the
 * credential comes back to the server from there. Either way the sequence is
 * the web's: make the named account first (`create_account`), then attach the
 * credential to it, then optionally make it the default.
 *
 * Opened with an existing `account` it reconnects that one instead — the same
 * steps, against the row that is already there.
 *
 * **A third way in, for the harness whose models span providers.** pi's
 * connection is a key *for a provider*, optionally *at a URL*, so it asks two
 * questions the others have no use for. Which provider turns the same key into
 * an API key, a gateway or a custom endpoint — see `connections.ts`. A
 * provider and a base URL are set when the connection is made and not
 * afterwards: changing where somebody's key is sent is a decision about the
 * credential, not about the row.
 */
import { useEffect, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Check, ChevronDown, X } from "lucide-react";
import { AgentMark } from "~/components/AgentMark";
import { ProviderMark } from "~/components/ProviderMark";
import { CopyButton } from "~/components/ui";
import type { Account, AgentView } from "~/api/generated/model";
import { getListAgentsQueryKey, useSignAgentIn } from "~/api/generated/agents/agents";
import { getListAccountsQueryKey, useCreateAccount, useListAccounts, useUpdateAccount } from "~/api/generated/accounts/accounts";
import { why } from "~/data";
import { DeviceCode } from "~/ui/config/bits";
import {
  A_BASE_URL,
  A_KEY,
  A_PROVIDER_ID,
  BASE_URL,
  CHOOSE_A_PROVIDER,
  PROVIDER_NAME,
  PROVIDER_NAME_RULE,
  SEARCH_PROVIDERS,
  SERVED_BY,
  USE_A_CUSTOM_ENDPOINT,
  noProviderMatched,
} from "~/ui/config/connections";

export function ConnectAccount({
  agent,
  account,
  onClose,
  onConnected,
}: {
  agent: AgentView;
  /** Reconnect this one rather than make a new one. */
  account?: Account;
  onClose: () => void;
  /** After Done, with the account as it now is. */
  onConnected?: (account: Account) => void;
}) {
  const cache = useQueryClient();
  const create = useCreateAccount();
  const update = useUpdateAccount();
  const login = useSignAgentIn();
  const [name, setName] = useState(account?.name ?? "");
  const [secret, setSecret] = useState("");
  const [made, setMade] = useState<Account | null>(null);
  const [makeDefault, setMakeDefault] = useState(!account || account.isDefault);
  const [trouble, setTrouble] = useState<string | null>(null);
  const device = agent.signsInWithACode;
  const reconnecting = !!account;

  /* pi, and nothing else: the list is empty for a harness that authenticates
     against one provider. */
  const connects = agent.providers.length > 0;
  const [search, setSearch] = useState("");
  const [picking, setPicking] = useState(false);
  const [provider, setProvider] = useState(account?.provider ?? "");
  const [baseUrl, setBaseUrl] = useState(account?.baseUrl ?? "");
  const [custom, setCustom] = useState(!!account?.provider && !agent.providers.some((p) => p.id === account.provider));
  const matching = agent.providers.filter((p) => p.name.toLowerCase().includes(search.trim().toLowerCase()) || p.id.includes(search.trim().toLowerCase()));
  /* A custom endpoint is nothing without an address, so the button that saves
     it stays off until there is one. */
  const connectionReady = !connects || reconnecting || (!!provider.trim() && (!custom || !!baseUrl.trim()));

  /* Poll while a code is out: the row's revision moves past the one we
     started from once the provider confirms it, and its state says so when
     it does not. */
  const polling = !!made && device && !!login.data;
  const accounts = useListAccounts({ query: { enabled: polling, refetchInterval: 2000 } });
  const seen = accounts.data?.find((a) => a.id === made?.id);
  const confirmed = polling && seen && seen.state === "connected" && seen.revision > (made?.revision ?? 0) ? seen : undefined;
  const failed = polling && !confirmed && seen?.state === "sign-in failed";
  const ready = !!made && (!device || !!confirmed);

  const refresh = () => Promise.all([cache.invalidateQueries({ queryKey: getListAccountsQueryKey() }), cache.invalidateQueries({ queryKey: getListAgentsQueryKey() })]);

  const save = async () => {
    setTrouble(null);
    try {
      let row: Account;
      if (account) {
        row = await update.mutateAsync({ id: account.id, data: { name: name.trim(), ...(device ? {} : { secret }) } });
      } else {
        row = await create.mutateAsync({
          data: {
            kind: agent.kind,
            name: name.trim(),
            mode: (connects ? "ApiKey" : "Subscription") as never,
            secret: device ? null : secret,
            ...(connects ? { provider: provider.trim(), baseUrl: baseUrl.trim() || null } : {}),
          },
        });
      }
      setMade(row);
      await refresh();
      if (device) await login.mutateAsync({ kind: agent.kind, data: { accountId: row.id } });
    } catch (e) {
      setTrouble(why(e));
    }
  };

  const again = async () => {
    if (!made) return;
    setTrouble(null);
    login.reset();
    try {
      await login.mutateAsync({ kind: agent.kind, data: { accountId: made.id } });
    } catch (e) {
      setTrouble(why(e));
    }
  };

  const finish = async () => {
    if (!made) return;
    try {
      const row = await update.mutateAsync({ id: made.id, data: { name: name.trim(), ...(makeDefault ? { isDefault: true } : {}) } });
      await refresh();
      onConnected?.(row);
      onClose();
    } catch (e) {
      setTrouble(why(e));
    }
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const title = ready
    ? connects
      ? "Connection added"
      : "Account connected"
    : connects
      ? `${reconnecting ? "Reconnect" : "Add"} a ${agent.label} connection`
      : `${reconnecting ? "Reconnect" : "Connect"} a ${agent.label} account`;
  const hostHasIt = agent.hosts.some((h) => h.installed);
  const canSave = !made && !!name.trim() && connectionReady && !create.isPending && !update.isPending && (device ? hostHasIt : !!secret.trim());

  return (
    <div className="fixed inset-0 z-50 flex items-start justify-center bg-scrim pt-[10vh] backdrop-blur-[3px]" onMouseDown={onClose}>
      <div onMouseDown={(e) => e.stopPropagation()} className="w-[32rem] overflow-hidden rounded-2xl border border-line bg-panel shadow-(--shadow-float)">
        <div className="flex items-center gap-3 border-b border-line px-5 py-3.5">
          <AgentMark agent={agent.kind} size={16} className="text-dim" />
          <h2 className="text-title text-bone">{title}</h2>
          <button onClick={onClose} className="ml-auto grid h-7 w-7 place-items-center rounded-md text-mute hover:bg-raise hover:text-bone"><X className="h-4 w-4" strokeWidth={1.75} /></button>
        </div>

        <div className="space-y-4 px-5 py-4">
          <label className="block">
            <span className="text-ui text-dim">{connects ? "Connection name" : "Account name"} <span className="text-meta text-mute">— what you'll recognise when switching</span></span>
            <input autoFocus value={name} onChange={(e) => setName(e.target.value)} disabled={!!made && !ready} placeholder="Personal Claude, Work, Client Acme…" maxLength={80} className="mt-1.5 w-full rounded-lg border border-line bg-ground px-3 py-2 text-ui text-bone placeholder:text-mute focus:border-slate-deep focus:outline-none disabled:text-dim" />
          </label>

          {!made && connects && !reconnecting && (
            <div className="space-y-2.5">
              <label className="block">
                <span className="text-ui text-dim">{SERVED_BY}</span>
                {/* **One visible selected value, not a list you cannot tell
                    your selection in.** The closed state says what is chosen;
                    opening it searches. The previous shape put a typed value
                    and a list row side by side and they read as the same
                    thing. */}
                <button
                  onClick={() => setPicking((open) => !open)}
                  className="mt-1.5 flex w-full items-center gap-2 rounded-lg border border-line bg-ground px-3 py-2 text-left text-ui text-bone hover:border-slate-deep focus:border-slate-deep focus:outline-none"
                >
                  {custom ? (
                    <span className="truncate text-dim">{USE_A_CUSTOM_ENDPOINT}</span>
                  ) : provider ? (
                    <>
                      <ProviderMark provider={provider} size={14} className="shrink-0 text-dim" />
                      <span className="truncate">{agent.providers.find((p) => p.id === provider)?.name ?? provider}</span>
                    </>
                  ) : (
                    <span className="truncate text-mute">{CHOOSE_A_PROVIDER}</span>
                  )}
                  <ChevronDown className="ml-auto h-4 w-4 shrink-0 text-mute" strokeWidth={1.75} />
                </button>
              </label>

              {picking && (
                <div className="rounded-lg border border-line bg-ground p-1">
                  <input
                    autoFocus
                    value={search}
                    onChange={(e) => setSearch(e.target.value)}
                    placeholder={SEARCH_PROVIDERS}
                    className="w-full rounded-md bg-transparent px-2 py-1.5 text-ui text-bone placeholder:text-mute focus:outline-none"
                  />
                  <div className="scroll-slim max-h-44 space-y-0.5 overflow-y-auto border-t border-line pt-1">
                    {matching.map((p) => (
                      <button
                        key={p.id}
                        onClick={() => { setCustom(false); setProvider(p.id); setBaseUrl(""); setPicking(false); setSearch(""); }}
                        className={`flex w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-ui ${provider === p.id && !custom ? "bg-raise text-bone" : "text-dim hover:bg-raise hover:text-bone"}`}
                      >
                        <ProviderMark provider={p.id} size={14} className="shrink-0" />
                        <span className="truncate">{p.name}</span>
                        {provider === p.id && !custom && <Check className="ml-auto h-3.5 w-3.5 shrink-0" strokeWidth={2} />}
                      </button>
                    ))}
                    {matching.length === 0 && (
                      <p className="px-2.5 py-1.5 text-meta text-mute">{noProviderMatched(search.trim())}</p>
                    )}
                    <button
                      onClick={() => { setCustom(true); setProvider(""); setPicking(false); setSearch(""); }}
                      className={`flex w-full items-center gap-2 rounded-md border-t border-line px-2.5 py-1.5 text-left text-ui ${custom ? "bg-raise text-bone" : "text-dim hover:bg-raise hover:text-bone"}`}
                    >
                      <ProviderMark provider="?" size={14} className="shrink-0" />
                      <span className="truncate">{USE_A_CUSTOM_ENDPOINT}</span>
                      {custom && <Check className="ml-auto h-3.5 w-3.5 shrink-0" strokeWidth={2} />}
                    </button>
                  </div>
                </div>
              )}

              {/* **A base URL only where there is no address already.** A
                  provider Firetower offers knows where it lives, and asking
                  for it would be asking somebody to supply what we have. */}
              {custom && (
                <>
                  <label className="block">
                    <span className="text-ui text-dim">{PROVIDER_NAME} <span className="text-meta text-mute">{PROVIDER_NAME_RULE}</span></span>
                    <input value={provider} onChange={(e) => setProvider(e.target.value.toLowerCase())} placeholder={A_PROVIDER_ID} className="mt-1.5 w-full rounded-lg border border-line bg-ground px-3 py-2 text-ui text-bone placeholder:text-mute focus:border-slate-deep focus:outline-none" />
                  </label>
                  <label className="block">
                    <span className="text-ui text-dim">{BASE_URL}</span>
                    <input value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder={A_BASE_URL} className="mt-1.5 w-full rounded-lg border border-line bg-ground px-3 py-2 font-mono text-ui text-bone placeholder:text-mute focus:border-slate-deep focus:outline-none" />
                  </label>
                </>
              )}

              <input value={secret} onChange={(e) => setSecret(e.target.value)} type="password" placeholder={A_KEY} className="w-full rounded-lg border border-line bg-ground px-3 py-2 font-mono text-ui text-bone placeholder:text-mute focus:border-slate-deep focus:outline-none" />
            </div>
          )}

          {!made && connects && reconnecting && (
            <input value={secret} onChange={(e) => setSecret(e.target.value)} type="password" placeholder={A_KEY} className="w-full rounded-lg border border-line bg-ground px-3 py-2 font-mono text-ui text-bone placeholder:text-mute focus:border-slate-deep focus:outline-none" />
          )}

          {!made && !connects && !device && agent.tokenCommand && (
            <div className="space-y-2.5">
              <p className="text-ui text-dim">Sign in with the intended account on your own machine, then run:</p>
              <div className="flex items-center gap-2 rounded-lg border border-line bg-ground px-3 py-2 font-mono text-ui text-bone">
                <span className="text-mute">$</span>
                <span className="flex-1">{agent.tokenCommand}</span>
                <CopyButton text={agent.tokenCommand} />
              </div>
              <p className="text-meta text-mute">It opens a browser and prints a token. Paste it here; every machine uses it.</p>
              <input value={secret} onChange={(e) => setSecret(e.target.value)} type="password" placeholder="Subscription token" className="w-full rounded-lg border border-line bg-ground px-3 py-2 font-mono text-ui text-bone placeholder:text-mute focus:border-slate-deep focus:outline-none" />
            </div>
          )}

          {!made && device && (
            <p className="text-ui text-dim">
              {hostHasIt
                ? "Continue to sign in, then approve the connection with the account you want to use."
                : `Signing in with a code needs ${agent.label} installed on a machine first.`}
            </p>
          )}

          {made && device && !confirmed && login.data && !failed && (
            <DeviceCode code={login.data.userCode} url={login.data.verificationUri} note="Check that you sign in with the intended account. You can close this window; the pending connection stays in the account list." />
          )}

          {made && device && !confirmed && (failed || (!login.data && !login.isPending)) && (
            <p className="text-ui text-brick">{failed ? "Sign-in could not be saved. This identity may already be connected; check the account list or try again." : "The sign-in did not start."}</p>
          )}

          {ready && (
            <>
              <p className="text-ui text-dim">{agent.label} · {confirmed?.identity ?? made?.identity ?? "Credential connected."}</p>
              <label className="flex items-center gap-2 text-ui text-dim"><input type="checkbox" checked={makeDefault} onChange={(e) => setMakeDefault(e.target.checked)} />Use by default for new work</label>
            </>
          )}

          {trouble && <p className="text-meta text-brick">{trouble}</p>}
        </div>

        <div className="flex items-center gap-2 border-t border-line bg-ground/40 px-5 py-3">
          <button onClick={onClose} className="control ml-auto text-mute hover:bg-raise hover:text-bone">{made && !ready ? "Close" : "Cancel"}</button>
          {ready ? (
            <button disabled={!name.trim() || update.isPending} onClick={finish} className="control bg-bone font-medium text-ground hover:opacity-90 disabled:bg-raise disabled:text-mute">{update.isPending ? "Saving…" : "Done"}</button>
          ) : made && device ? (
            <button disabled={login.isPending || (!!login.data && !failed)} onClick={again} className="btn plain">{login.isPending ? "Asking for a code…" : "Try again"}</button>
          ) : (
            <button disabled={!canSave} onClick={save} className="control bg-bone font-medium text-ground hover:opacity-90 disabled:bg-raise disabled:text-mute">
              {create.isPending || update.isPending ? "Connecting…" : device ? "Continue to sign in" : "Connect account"}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
