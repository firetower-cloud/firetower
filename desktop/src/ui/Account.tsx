/**
 * Who you are on this server, and the ways out.
 *
 * `auth/me` is asked on every visit rather than trusted from the sign-in: the
 * stored user can be stale, and whether a password still has to be replaced is
 * a fact about the server, not about this client.
 *
 * **A password form in both shells, and an email form in a tab.** The
 * password is `NewPassword`, the same form the forced-replacement screen
 * draws. The installed app used to send you to the old administration site
 * for it instead, on the reasoning that the site is never a version behind the
 * server; but `POST /auth/password` is as old as the app, so there was never a
 * version to be behind.
 *
 * The email form is the tab's only for that very reason: `PUT /auth/email`
 * is newer than the apps already installed, and an app can be talking to a
 * server that does not have it yet. A page is always served by its own
 * server, so it always does.
 *
 * What is left here is the two things that are about this client rather than
 * about the account: sign out revokes this client's token on the server, and
 * forget drops the server from it without asking the server anything — for
 * the day it is no longer reachable.
 *
 * **Forget is the installed app's alone.** It is half of being able to hold
 * several Firetowers at once, and a page served by one can only ever reach
 * that one — see `~/installed-app`. Sign out is everybody's.
 */
import { useState, type FormEvent } from "react";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { KeyRound, LogOut, Trash2 } from "lucide-react";
import { getMeQueryKey, useChangeEmail, useLogout, useMe } from "~/api/generated/auth/auth";
import { Button } from "~/components/ui";
import { useBackendKey, dropCache } from "~/backend";
import { installedApp } from "~/installed-app";
import { forget, servers } from "~/servers";
import { navigate } from "~/shims/next-navigation";
import { NewPassword } from "~/ui/NewPassword";
import type { Backend } from "~/fleet";

import { why } from "~/data";
import { useConfirm } from "~/ui/Confirm";

export function Account({ backend, onForgot }: { backend: Backend; onForgot: () => void }) {
  const confirm = useConfirm();
  const key = useBackendKey();
  const me = useMe();
  const logout = useLogout();

  const leave = useMutation({
    mutationFn: async (revoke: boolean) => {
      if (revoke) await logout.mutateAsync(undefined as never).catch(() => {});
      forget(key);
      dropCache(key);
    },
    onSuccess: onForgot,
  });

  /* Dropping a Firetower is only meaningful where there can be another one.
     Read once: the email section and the sign-in row both ask it. */
  const canForget = installedApp();
  const user = me.data?.user;
  const org = me.data?.organization;
  const stored = servers().find((s) => s.serverId === key);

  /** The one-letter monogram, from whatever name there is. */
  const mark = (user?.username ?? backend.user ?? "?")
    .split(/[\s._-]+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((w) => w[0]?.toUpperCase() ?? "")
    .join("");

  return (
    <div className="scroll-slim h-full overflow-y-auto">
      <div className="pg" style={{ maxWidth: "640px" }}>
        {/* **A face beside the name.** The drawing opens this screen with a
            monogram, which is the one place in the app where the person
            looking is the subject rather than the operator. */}
        <div className="pg-head" style={{ alignItems: "flex-start" }}>
          <div className="flex min-w-0 items-center gap-[14px]">
            <span className="face2">{mark}</span>
            <div className="min-w-0">
              <h1 className="text-[1.75rem] leading-tight font-medium tracking-tight text-bone">{user?.username ?? backend.user}</h1>
              <p className="mt-[3px] text-read text-dim">
                {user?.role ?? "member"} at <span className="font-medium text-bone">{org?.name ?? backend.org}</span>
                {stored && <span className="text-mute"> · {stored.url.replace(/^https?:\/\//, "")}</span>}
              </p>
            </div>
          </div>
        </div>
        {me.error ? <p className="mt-2 text-meta text-brick">{why(me.error)}</p> : null}

        {/* Amber, not ember. **Ember means an agent is waiting on you and
            nothing else**, and a password that has to be replaced is not that
            — it is the other thing amber exists for, "you can carry on, but
            not for long". This read as ember for as long as there has been an
            Account screen. */}
        {user?.mustChangePassword && (
          <div className="warnbar">
            <span className="g"><KeyRound className="h-4 w-4" strokeWidth={1.75} /></span>
            <p>
              <b>This password has to be replaced before anything else here will work.</b> Choose your own
              below.
            </p>
          </div>
        )}

        {/* **Where your own work is filed**, which came here with the
            deployment pane: it was a row on *This Firetower* beside the
            address and the account, and those are this screen's subject rather
            than the installation's. `slug` rather than the username, because
            the two can differ and only one of them appears in a path — see
            `User.slug`, which exists so a rename never moves anything. */}
        {user?.slug && (
          <p className="mt-4 text-ui text-dim">
            Your own work is filed at <span className="font-mono text-bone">u/{user.slug}</span>.
            Anything there is yours and is reachable by nobody else until you share it.
          </p>
        )}

        {/* Above the password: it is the one of the two that is about how
            you are reached rather than how you get in. The tab's only — see
            the top of this file. */}
        {!canForget && (
          <section className="lsec">
            <h2>Email</h2>
            <p className="note">Where we will write to you. One address, one account.</p>
            <NewEmail current={user?.email ?? ""} />
          </section>
        )}

        {/* Both shells: the form is `NewPassword`, and it used to be a button
            out to the old administration site in the app. */}
        <section className="lsec">
          <h2>Password</h2>
          <p className="note">Changing it signs every other browser and app out.</p>
          <NewPassword serverId={key} />
        </section>

        {/* **The way out, and nothing said around it.** It had a heading,
            a note about connections and an aside on what signing out
            revokes; the user asked for the buttons alone. Sign out still
            revokes this client's token on the server. */}
        <section className="lsec">
          <div className="card1 flex flex-wrap items-center gap-3">
            <button disabled={leave.isPending} onClick={() => leave.mutate(true)} className="btn plain"><LogOut className="h-3.5 w-3.5" strokeWidth={1.75} />Sign out</button>
            {/* **Brick, and it says Firetower.** It was dim and said "server",
                which is the one control on this screen that cannot be undone
                drawn as the quietest thing on it.

                **And it is the installed app's only.** Forgetting a Firetower
                is half of multi-installation switching — it drops the token
                here and leaves the server alone, so that a client pointed at
                several can stop being pointed at one. A served page is pointed
                at the Firetower that sent it and nothing else, so forgetting
                it would sign somebody out of the page they are reading and
                land them back on its own door. Sign out is the control that
                means that, and it is right there. See `~/installed-app`. */}
            {canForget && (
              <button
                disabled={leave.isPending}
                onClick={() =>
                  void confirm({
                    title: `Forget ${backend.org} here?`,
                    body: "The token is dropped here; the server is not told, and its sessions carry on.",
                    action: "Forget this Firetower",
                    tone: "danger",
                  }).then((ok) => ok && leave.mutate(false))
                }
                className="btn danger ml-auto"
              >
                <Trash2 className="h-3.5 w-3.5" strokeWidth={1.75} />Forget this Firetower
              </button>
            )}
          </div>
        </section>
      </div>
    </div>
  );
}

/**
 * Your own address — the password form's shape, one field long.
 *
 * Prefilled with the one on file, and the button wakes only once it differs:
 * an untouched field has nothing to save. `me` is asked again afterwards, so
 * what the page shows is what the server now holds rather than what was typed.
 * The rules are the server's (`Accounts::set_email`), as the password's
 * length is, and its sentence is shown as it is said.
 */
function NewEmail({ current }: { current: string }) {
  const cache = useQueryClient();
  const [draft, setDraft] = useState<string | null>(null);
  const [done, setDone] = useState(false);
  const [trouble, setTrouble] = useState<string | null>(null);
  const change = useChangeEmail();
  const value = draft ?? current;
  const changed = value.trim() !== "" && value.trim() !== current;

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!changed || change.isPending) return;
    setDone(false);
    setTrouble(null);
    change.mutate(
      { data: { email: value } },
      {
        onSuccess: async () => {
          await cache.invalidateQueries({ queryKey: getMeQueryKey() });
          setDraft(null);
          setDone(true);
        },
        onError: (err) => setTrouble(why(err)),
      },
    );
  };

  /* `noValidate`: the browser's own bubble would answer a malformed address
     in its own voice before the server could, and the server's sentence is
     the one this page shows. */
  return (
    <form onSubmit={submit} noValidate className="form mt-[11px]">
      <label className="fld">
        <span>Email address</span>
        <span className="box tight">
          <input
            type="email"
            value={value}
            onChange={(e) => {
              setDraft(e.target.value);
              setDone(false);
            }}
            autoComplete="email"
            placeholder="you@example.com"
            spellCheck={false}
          />
        </span>
      </label>
      <div className="flex flex-wrap items-center gap-3">
        <Button type="submit" disabled={!changed || change.isPending}>
          {change.isPending ? "Updating…" : "Update email"}
        </Button>
        {trouble ? (
          <span role="alert" className="aside1 !text-brick">{trouble}</span>
        ) : (
          done && <span className="aside1">Email updated.</span>
        )}
      </div>
    </form>
  );
}
