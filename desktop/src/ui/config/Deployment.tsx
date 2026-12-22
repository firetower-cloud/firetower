/**
 * The installation itself: what it is called, what it reports, what is running
 * on it, and how it lets people in.
 *
 * **It was two panes' worth of different subjects under one heading.** The
 * renderer's *This Firetower* carried the deployment's version beside the
 * address this Mac reached it on, who you are signed in as, and a Disconnect —
 * three facts about *you and this window*, which `destinations.ts` says belong
 * to the profile menu, and which the Account screen already draws for
 * everybody, Forget included. Those are gone from here rather than duplicated
 * a third time; what is left is the organisation's installation, which is why
 * this pane can be an administrator's at all.
 *
 * ## Three of this ticket's four named capabilities did not exist
 *
 * The approved specification's F3 names single sign-on configuration, password
 * policy, trusted-proxy configuration and deployment settings. Established by
 * enumerating every write endpoint in the API: **only the last exists.** The
 * password minimum is `const MINIMUM_PASSWORD: usize = 5`, compiled in. Single
 * sign-on and the trusted proxy are `FIRETOWER_AUTH`,
 * `FIRETOWER_TRUSTED_PROXY_HEADER` and `FIRETOWER_TRUSTED_PROXY` — environment
 * variables read once by `auth::load()` at boot into an immutable policy. There
 * is no settings table in any migration, and the administration site had no
 * screen for any of the three either.
 *
 * So this moves what exists — the name and telemetry — and **reads back** the
 * sign-in configuration rather than pretending to set it. Making those three
 * editable is not an endpoint: it needs somewhere to store them, a way to apply
 * them without a restart, and for the proxy pair an interface that can lock
 * every administrator out of the control plane. That is authentication work,
 * which this run is fenced off from.
 *
 * ## What the sign-in panel may say, and what it may not
 *
 * **The client is never told the values**, and that settles most of it:
 * `/bootstrap` carries `authModes` — the *result* of the policy — and not the
 * header name or the trusted address list. Printing those would need an API
 * change, which is the thing this pane exists to avoid inventing. So it names
 * the three variables so an operator knows where to look, says which modes the
 * server actually accepts, and says plainly that the two proxy values are not
 * sent here rather than leaving a blank somebody reads as *unset*.
 *
 * **The fail-closed case is not drawn**, deliberately: `auth::load()` refuses
 * to start when a header is trusted from nowhere, so a server a client can
 * reach is by construction not in that state. A panel that drew it would be
 * drawing a state it can never observe.
 *
 * **`open` is the one state worth saying loudly**, and it is said in brick
 * rather than ember — ember means an agent is waiting on you. It is also
 * narrower than it looks: start-up refuses an open policy on anything but a
 * loopback bind, so an installation that got here by accident is one somebody
 * can still reach only from the machine it runs on.
 */
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Badge, Button } from "~/components/ui";
import { getMeQueryKey, useMe } from "~/api/generated/auth/auth";
import { getBootstrapQueryKey, useBootstrap } from "~/api/generated/meta/meta";
import { useRenameOrganization } from "~/api/generated/organization/organization";
import { getPreviewQueryKey, usePreview, useSetTelemetrySettings } from "~/api/generated/telemetry/telemetry";
import { useBackendKey } from "~/backend";
import { renamed } from "~/servers";
import { trouble, why } from "~/data";
import { useConfirm } from "~/ui/Confirm";
import { telemetryState } from "~/ui/config/organisation";
import { Facts, Section, Trouble } from "~/ui/config/bits";

/**
 * The ways in, in words.
 *
 * `open` reads in brick because it is not a setting so much as a warning:
 * anything that can reach the port is in, and an installation that got there
 * by accident should find out here rather than from somebody else.
 *
 * **Every mode `/bootstrap` can report needs an entry**, because the
 * fallback is `SIGN_IN[m]?.label ?? m` — the raw token, with an em dash
 * where its meaning should be. `password+code` had been falling through
 * that way since codes shipped, and `code+password` would have joined it:
 * two near-identical tokens side by side, neither explained, on the one
 * pane an administrator reads to find out how their Firetower lets people
 * in. `every_mode_this_pane_can_be_shown_has_words` is the check.
 *
 * **`google` is here although nothing can finish it**, because it is still
 * reachable: `SignIn::ways_offered` falls back to what is *permitted* when
 * nothing standing can be completed, so an administrator who permitted it on
 * a deployment whose relay has gone would see it on this pane. Its sentence
 * says so rather than describing a sign-in that does not exist.
 *
 * The two code entries are worded to be told apart at a glance rather than
 * read carefully. One is a sequence everybody walks; the other is a first
 * sign-in that **nobody with a password can use**, which is the fact that
 * stops it reading as an alternative door.
 */
export const SIGN_IN: Record<string, { label: string; says: string; loud?: boolean }> = {
  password: { label: "Password", says: "A username and a password, kept here." },
  "password+code": {
    label: "Password, then a code",
    says: "A password, then an eight-digit code emailed to the address on the account.",
  },
  "code+password": {
    label: "First sign-in by code",
    says:
      "Somebody invited who has never had a password chooses one, with a code emailed to " +
      "their address. An account that has a password cannot use it.",
  },
  code: {
    label: "Emailed code",
    says:
      "An eight-digit code emailed to the address, and nothing else. Anybody who can read " +
      "an account's email can sign in as them, including accounts that have a password.",
    loud: true,
  },
  google: {
    label: "Google",
    says:
      "Google signs somebody in, and makes them an account if this deployment sells " +
      "organisations. Needs a client id and secret in the environment.",
  },
  proxy: {
    label: "Trusted proxy",
    says: "Identity comes from whatever sits in front of this server.",
  },
  open: {
    label: "Nothing",
    says: "Anyone who can reach the port is in. Start-up allows this on a loopback address only.",
    loud: true,
  },
};

/**
 * The three variables that decide it, and what each one does.
 *
 * Prose, with no markup in it: the first of these read *"Set it to `none`"*
 * and the backticks came out as backticks, because nothing on this pane runs
 * a formatter over a string. A value worth setting apart goes in `<Mono>`
 * where it is drawn, not in a notation nothing reads.
 */
const DECIDED_BY: { name: string; says: React.ReactNode }[] = [
  {
    name: "FIRETOWER_AUTH",
    says: (
      <>
        Set it to <Mono>none</Mono> and no password is asked for.
      </>
    ),
  },
  {
    name: "FIRETOWER_TRUSTED_PROXY_HEADER",
    says: "The header a proxy in front sets to say who the request is from.",
  },
  {
    name: "FIRETOWER_TRUSTED_PROXY",
    says: "Which addresses that header is believed from. Addresses or CIDR blocks.",
  },
];

/** A value, where the individual characters carry meaning. */
function Mono({ children }: { children: React.ReactNode }) {
  return <span className="font-mono text-bone">{children}</span>;
}

export function Deployment() {
  const boot = useBootstrap({ query: { staleTime: 60_000 } });
  const modes = boot.data?.authModes ?? [];

  return (
    <Section
      title="This Firetower"
      note="The installation everybody here signs in to — what it is called, what it reports, and how it lets people in."
    >
      <Name />
      <Telemetry />

      <section className="lsec">
        <h2>What is running</h2>
        {/* Two rows, because the version alone cannot answer what this
            section is read for. `version` is the last release's number, so
            every image built from `main` between two releases carries the
            same one — a deployment that pulled a new image and one that
            silently did not both say 0.59.1. `build` is taken from the
            interface actually compiled in, so it moves whenever the interface
            does. Absent on a server too old to send it, and on one built
            without the bundles. */}
        <Facts
          of={[
            ["Version", boot.data?.version ?? "—", true],
            ...(boot.data?.build
              ? [["Build", boot.data.build, true] as [string, string, boolean]]
              : []),
          ]}
        />
      </section>

      <section className="lsec">
        <h2>How signing in works here</h2>
        <p className="note">
          Read here and set where the server starts. These are not stored, so there is nothing on
          this screen to change — the three names below are where an operator changes them.
        </p>
        <Facts
          of={[
            [
              "Accepted",
              <span key="modes" className="flex flex-wrap items-center gap-2">
                {modes.length === 0 && "—"}
                {modes.map((m) => (
                  <Badge key={m} tone={SIGN_IN[m]?.loud ? "brick" : "neutral"}>
                    {SIGN_IN[m]?.label ?? m}
                  </Badge>
                ))}
              </span>,
            ],
            ...modes.map(
              (m) => [SIGN_IN[m]?.label ?? m, SIGN_IN[m]?.says ?? "—"] as [string, React.ReactNode],
            ),
          ]}
        />
        <div className="lrows mt-3">
          {DECIDED_BY.map((v) => (
            <div key={v.name} className="r">
              <span className="tx">
                <b className="font-mono">{v.name}</b>
                <s>{v.says}</s>
              </span>
            </div>
          ))}
        </div>
        {/* Said rather than left blank. An empty value here reads as *unset*,
            which is a different and much worse thing to believe about a proxy
            than *not told*. */}
        <p className="mt-2 text-meta text-mute">
          The last two are never sent to a client, so their values are not shown here. What the
          server accepts because of them is above.
        </p>
      </section>
    </Section>
  );
}

/**
 * What the people who run it call it.
 *
 * One field, saved on Enter or on the button, with the server's own refusal
 * underneath. It is the organisation's rather than the deployment's, strictly
 * — but it is the one thing on this pane a hosted tenant would still own, and
 * it is one field, so it sits here rather than becoming a pane of its own.
 */
function Name() {
  const me = useMe();
  const cache = useQueryClient();
  const key = useBackendKey();
  const rename = useRenameOrganization();
  const current = me.data?.organization?.name ?? "";
  const [draft, setDraft] = useState<string | null>(null);
  const [said, setSaid] = useState<string | null>(null);

  const value = draft ?? current;
  const changed = value.trim() !== "" && value.trim() !== current;

  const save = () => {
    if (!changed || rename.isPending) return;
    setSaid(null);
    rename
      .mutateAsync({ data: { name: value.trim() } })
      .then((org) => {
        setDraft(null);
        /* **Both halves, or the promise above is a lie.** Invalidating moves
           what is read off the server — this field, the account screen's
           heading. The chrome is the other half and does not come from there:
           the title bar, the profile menu and the switcher all read
           `Backend.org`, which is a *stored* field on this Mac's registry row,
           written once at sign-in. Without this the old name survived even a
           reload, because a reload rehydrates from that row. `renamed` writes
           it and `fleet.ts` repaints on the registry changing. */
        renamed(key, org.name);
        /* **The two reads that carry the name, not every read in the
           window.** A bare `invalidateQueries()` matches everything: renaming
           the organisation re-fetched sessions, workspaces, repositories,
           machines, skills, profiles and the consumption ledger — a hundred
           requests and a visible stutter across the whole app, to move one
           word. `/auth/me` carries `organization.name`, which this field and
           the account screen read; `/bootstrap` carries `organization`, which
           the sign-in and switcher screens read. Nothing else on the server
           knows it. `Telemetry` below already names its one key. */
        return Promise.all([
          cache.invalidateQueries({ queryKey: getMeQueryKey() }),
          cache.invalidateQueries({ queryKey: getBootstrapQueryKey() }),
        ]);
      })
      .catch((e) => setSaid(why(e)));
  };

  return (
    <section className="lsec">
      <h2>Name</h2>
      {/* **Named by what actually draws it.** This said *the rail*, which
          draws the name nowhere — the rail is eight icons and an avatar, and
          the closest it comes is that avatar's tooltip. The title bar is the
          one that carries `org / user` at rest, and it was also the one that
          went on saying the old name. A sentence that promises the wrong
          furniture is how the thing it promises goes unchecked. */}
      <p className="note">
        What this Firetower is called, wherever it names itself — the title bar, the Firetower
        switcher, and the sign-in screen on a machine that has never seen it.
      </p>
      <div className="card1 flex flex-wrap items-center gap-3">
        <input
          value={value}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") save();
            if (e.key === "Escape") setDraft(null);
          }}
          aria-label="What this Firetower is called"
          placeholder="Acme"
          spellCheck={false}
          className="w-64 rounded-md border border-line bg-ground px-2 py-1 text-ui text-bone focus:border-dim focus:outline-none"
        />
        <Button disabled={!changed || rename.isPending} onClick={save}>
          {rename.isPending ? "Saving…" : "Save"}
        </Button>
        {said ? (
          <span className="aside1 !text-brick">{said}</span>
        ) : (
          /* Only once something has actually changed. A row that says *renaming
             takes nothing away* at rest is a sentence about an action nobody
             has started. */
          changed && <span className="aside1">Renaming moves nothing and takes nothing away.</span>
        )}
      </div>
    </section>
  );
}

/**
 * Daily counts about this installation.
 *
 * **Asymmetric, and that half of the web's decision is kept**: turning it on
 * is one click, turning it off asks. It is the one direction worth a sentence,
 * because somebody who has read what is actually collected — one click away,
 * below — usually leaves it on. It still goes through; this is a question, not
 * a wall.
 *
 * **What is not kept is the typed confirmation.** The administration site made
 * somebody type `TURN IT OFF`. Nothing in this client requires typing to
 * confirm anything — not removing a person, not deleting a team, both of which
 * destroy something — so porting it would have made switching off a daily
 * counter the most guarded act in the window. The ticket is explicit that these
 * follow the panes already here rather than the administration site's.
 *
 * **And where the deployment sells organisations there is no way off at all.**
 * Somebody signed in to Firetower Cloud is a tenant on an installation
 * somebody else operates, and the digest is about the installation. So the
 * control is absent rather than disabled, and nothing is written in its place:
 * a sentence explaining why a switch is missing is an answer to a question
 * nobody asked, and it argues with somebody who had not thought to argue.
 * `Telemetry` has the rest, including why *on* is still offered.
 */
/**
 * The telemetry switch, its three states, and who actually does the sending.
 *
 * Exported for `deployment-telemetry.test.tsx`, which renders it in each of
 * the three. **Its rule being tested was not the same as this asking it**:
 * reverting the line below to `q.data?.enabled ?? true` left the whole suite
 * green, because `telemetryState` had a test and nothing asserted that this
 * pane consulted it. That is the same shape as `bodyFor` being exported,
 * tested and re-derived inline by the window.
 */
export function Telemetry() {
  const cache = useQueryClient();
  const confirm = useConfirm();
  const boot = useBootstrap({ query: { staleTime: 60_000 } });
  const q = usePreview();
  const set = useSetTelemetrySettings();
  const [showing, setShowing] = useState(false);
  const [said, setSaid] = useState<string | null>(null);

  /* **Where the organisation was bought, turning collection off is not a
     tenant's to decide**, so the control is not drawn. Not drawn disabled
     with a sentence under it: a disabled switch is a thing to argue with, and
     the heading still says *on* beside the rows for where it goes and how
     much is waiting, which is what somebody on this pane came for. The
     absence is the answer.

     `billingUrl` is the deployment selling organisations, and it is the same
     fact `set_telemetry_settings` refuses on — `billing.is_on()` there is
     `billing.url().is_some()`, which is this field. One fact, read on both
     sides, so the interface cannot offer what the server would refuse.

     **This is cosmetic and is meant to be.** `set_telemetry_settings`
     refuses the write whatever a client draws, so deleting this line changes
     what is on screen and changes nothing about what the endpoint does. */
  const sold = Boolean(boot.data?.billingUrl);

  /* **Three states, not a defaulted boolean.** `q.data?.enabled ?? true` said
     *on* for a read that had failed, and offered the brick control to turn off
     something the server was already reporting as off. `telemetryState` is the
     rule; what it answers is what this draws. */
  const state = telemetryState({ pending: q.isPending, error: q.error, data: q.data });
  const on = state === "on";
  const waiting = q.data?.waiting ?? 0;

  const save = (enabled: boolean) => {
    setSaid(null);
    set
      .mutateAsync({ data: { enabled } })
      .then(() => cache.invalidateQueries({ queryKey: getPreviewQueryKey() }))
      .catch((e) => setSaid(why(e)));
  };

  /* What sits beside the control, which is nothing when there is no control.
     Each of these is about an action that is on offer: the first about the
     one below it, the second about the state collection is in. Where
     telemetry is on and cannot be turned off, neither applies and no third
     sentence replaces them. */
  const aside =
    said ??
    (on
      ? sold
        ? null
        : "Turning it off also discards anything computed and not yet sent."
      : "Nothing is being collected or sent.");

  /* A switch that cannot read its own position is not a switch. The rows
     below describe a setting this pane has not got, and the control under
     them would act on a guess — so the section says what happened and offers
     the read again, which is the shape every other list on this surface takes
     when its read fails. */
  if (state === "unread") {
    return (
      <section className="lsec">
        <h2>Telemetry</h2>
        <p className="note">
          Daily counts about this installation, so the people who build Firetower can tell how it is
          actually used.
        </p>
        {q.isPending ? (
          <p className="mt-2 text-ui text-mute">Reading whether it is on…</p>
        ) : (
          <Trouble kind={trouble(q.error) ?? "error"} error={why(q.error)} onRetry={() => void q.refetch()} />
        )}
      </section>
    );
  }

  return (
    <section className="lsec">
      <h2>
        Telemetry
        <span className="n">{on ? "on" : "off"}</span>
      </h2>
      <p className="note">
        Daily counts about this installation, so the people who build Firetower can tell how it is
        actually used.
      </p>

      {/* Two sentences: the promise, then the reason. The exhaustive version of
          both is one click away under *Show exactly what is sent*, which is the
          copy that cannot drift from the truth — it is the document. */}
      <p className="mt-2 max-w-[68ch] text-ui leading-relaxed text-dim">
        Nothing that could identify a person is ever sent — no prompts, no task names, nothing
        sensitive. It says which versions people are running and how usage is growing.
      </p>

      <Facts
        of={[
          ["Goes to", <span key="to" className="font-mono">{q.data?.endpoint ?? "—"}</span>],
          /* **Whichever client is open, and never this server.** It said
             *the desktop app*, which is false in the client most people now
             read it in: `startCourier` runs in the renderer, so a browser tab
             with Firetower open is the courier — QA watched one POST to the
             gateway while this row denied it. The sentence names both rather
             than picking the one it happens to be read in, because the thing
             somebody on a telemetry screen is asking is *what talks to the
             network*, and the answer is "a client, not the control plane" in
             either. `~/telemetry` carries the rest, including why a
             multi-seat organisation still sends one digest and not twelve. */
          [
            "Sent by",
            "Whichever client is open — this page in a browser, or the app on somebody's machine. This server never connects out.",
          ],
          ...(on
            ? ([["Waiting", `${waiting} ${waiting === 1 ? "day" : "days"}`]] as [string, React.ReactNode][])
            : []),
        ]}
      />

      <div className="card1 mt-3 flex flex-wrap items-center gap-3">
        <Button variant="quiet" onClick={() => setShowing((v) => !v)}>
          {showing ? "Hide" : "Show exactly what is sent"}
        </Button>
        {/* Nothing where there is no control. The sentence that was here is
            about turning it off, so on a deployment that offers no way to it
            is a sentence about an action nobody can take — the same mistake
            as the Name section's *renaming moves nothing* at rest. */}
        {aside && <span className="aside1">{aside}</span>}
        {on ? (
          /* Only where it can actually be flipped. */
          !sold && (
            <Button
              variant="danger"
              className="ml-auto"
              disabled={set.isPending}
              onClick={() =>
                void confirm({
                  title: "Turn telemetry off?",
                  body: "Firetower is free and open source, and these counts are most of how its authors can tell what is worth building. Nothing identifying is in them.",
                  action: "Turn it off",
                  tone: "danger",
                }).then((ok) => ok && save(false))
              }
            >
              {set.isPending ? "Working…" : "Turn telemetry off"}
            </Button>
          )
        ) : (
          /* On is permitted everywhere, including here: the server refuses
             the off write and nothing else, so a hosted installation that
             somebody switched off before this shipped still has its way
             back. Drawing nothing in that state would be a dead end. */
          <Button variant="primary" className="ml-auto" disabled={set.isPending} onClick={() => save(true)}>
            {set.isPending ? "Working…" : "Turn telemetry on"}
          </Button>
        )}
      </div>

      {showing && (
        <pre className="scroll-slim mt-2 max-h-80 overflow-auto rounded-xl border border-line bg-ground p-3 font-mono text-meta text-dim">
          {JSON.stringify(q.data?.example ?? {}, null, 2)}
        </pre>
      )}
    </section>
  );
}
