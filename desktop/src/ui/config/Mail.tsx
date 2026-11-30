/**
 * How this Firetower sends email — `This Firetower → Mail`.
 *
 * **A component, deliberately, rather than a pane with a route.** It reads its
 * own data, knows nothing about where it is mounted, and does no routing and
 * no path reads. The `This Firetower` sub-navigation that gives it a heading
 * of its own belongs to the ticket that adds the third tier to `panesFor`;
 * until that lands this draws as a section inside the deployment pane, and
 * when it lands nothing here changes.
 *
 * It is the operator's by where it is mounted. `mayOperateDeployment` already
 * keeps a member and a hosted tenant off that pane, and this does not check
 * again — one gate, in the place that owns the question. The server checks
 * too, which is the gate that counts.
 *
 * ## The four states, and the one exception to absent-never-greyed
 *
 * Nothing configured, configured, a test that failed, and values the operator
 * set in the environment. The last is the exception and the distinction is the
 * whole point: a capability somebody may not have is **absent** — a hosted
 * tenant never sees this at all — while a value they own but set somewhere
 * else is **shown, locked, and says where**. Hiding it would make the pane lie
 * about what the deployment is doing while silently discarding the edit.
 *
 * ## The password can only ever say *set* or *not set*
 *
 * Nothing reads it back — it is in the vault, and no route returns it — so it
 * is drawn as a state with a *Replace* beside it rather than as a field with
 * dots in it that somebody might expect to edit. The constraint is visible
 * rather than worked around.
 */
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Lock, Mail as MailIcon, Send, TriangleAlert } from "lucide-react";
import { Button, Icon, Segmented } from "~/components/ui";
import { useMe } from "~/api/generated/auth/auth";
import {
  getMailSettingsQueryKey,
  useMailSettings,
  useSendTestMail,
  useSetMailSettings,
} from "~/api/generated/mail/mail";
import type { Field, MailSettings, Security } from "~/api/generated/model";
import { trouble, why } from "~/data";
import { Blank, Section, Trouble, WhereTo } from "~/ui/config/bits";

/**
 * Every string on this screen, in one place.
 *
 * All of it is the approved prototype's copy table, verbatim, including the
 * two numbers that have to agree across the feature. Nothing here was
 * reworded: `Deployment.tsx`'s `SIGN_IN` is the precedent for keeping a
 * pane's prose at the top of it rather than inline, so it can be read as copy
 * and replaced as a set.
 */
const SAYS = {
  title: "Mail",
  note: "How this Firetower sends sign-in codes and invitations.",

  emptyTitle: "No mail configured",
  emptyBody:
    "Sign-in codes and invitations both need a way to send. Until this is set, signing in with a code is unavailable and an invitation falls back to a temporary password you hand over yourself.",
  emptyAction: "Set up mail",

  server: "Server",
  serverHint: "Host and port. Most providers want 587 with STARTTLS, or 465 with TLS.",
  encryption: "Encryption",
  encryptionHint:
    "None sends your credentials in the clear. Only reasonable on a host you control.",
  username: "Username",
  password: "Password",
  passwordHint:
    "Stored in the vault and never read back. This row can only say whether there is one.",
  from: "From",
  fromHint: "The name and address people will see, and reply to.",
  publicAddress: "Public address",
  publicHint:
    "Every link in every message is built from this and never from the address a request arrived on.",
  saveAside: "Takes effect at once. No restart.",

  testHeading: "Test it",
  testNote: "Sends one message to you and reports exactly what the server said.",
  testOk:
    "Sent. Check that it arrived — a message that leaves here can still be refused further along.",
  /** `{host} refused it.` */
  testFailed: (host: string) => `${host} refused it.`,
  theServersOwnAnswer: "The server’s own answer",
  /**
   * **This one asserts a behaviour, and the server implements it.**
   *
   * It was flagged rather than reworded when the specification was silent on
   * whether a passed test should gate anything; the ruling was that the
   * drawing is right. `mail::available` now takes a message having got
   * through, so the second sentence describes what the code does — a relay
   * with one wrong character is a button to press rather than an organisation
   * locked out.
   */
  testFailedNote:
    "Nothing was saved as working. Signing in with a code stays unavailable until a test gets through.",

  lockedByEnvironment:
    "This deployment sets its mail path in the environment. The values below are what the container was started with. Change them where they are set and restart.",
  lockedTestAside: "Testing still works. Only editing is somewhere else.",

  set: "Set",
  notSet: "Not set",
  replace: "Replace",
  cancel: "Cancel",
  save: "Save",
  saving: "Saving…",
  sending: "Sending…",
  /** `Send a test to {address}` */
  sendTestTo: (address: string) => `Send a test to ${address}`,
  sendTest: "Send a test",
} as const;

/** The three encryption choices, in the order the prototype draws them. */
const ENCRYPTION: readonly (readonly [Security, string])[] = [
  ["starttls", "STARTTLS"],
  ["tls", "TLS"],
  ["none", "None"],
] as const;

/** Which variable took a field, if the environment took it. */
function lockedBy(settings: MailSettings | undefined, field: Field): string | undefined {
  return settings?.locked.find((l) => l.field === field)?.by;
}

/**
 * What the form holds while somebody is editing it.
 *
 * The password is absent from this on purpose: it is not a value that can be
 * read back, so there is nothing to prefill and nothing to keep in step. It
 * is its own piece of state below.
 */
type Draft = {
  host: string;
  port: string;
  security: Security;
  username: string;
  from: string;
  publicUrl: string;
};

function draftOf(settings: MailSettings): Draft {
  return {
    host: settings.host ?? "",
    port: settings.port != null ? String(settings.port) : "",
    security: settings.security,
    username: settings.username ?? "",
    from: settings.from ?? "",
    publicUrl: settings.publicUrl ?? "",
  };
}

/**
 * **A pane of its own, under `This Firetower`.**
 *
 * It was written as a section at the foot of the deployment pane, because the
 * sub-navigation that gives it a pane belonged to another ticket. It is drawn
 * as `Section` now, which is what the prototype draws — a page head rather
 * than a heading — and, more to the point, is what puts `ServerIndex` above
 * it. Without that there was no way back out: Mail rendered its own
 * `.lsec` with no page chrome, so the index that is the only route between
 * these two sub-panes was absent on one of them.
 *
 * Nothing inside changed. `Mail` still reads its own data and still makes no
 * assumption about where it is mounted.
 */
export function Mail() {
  const cache = useQueryClient();
  const me = useMe();
  const q = useMailSettings();
  const save = useSetMailSettings();
  const test = useSendTestMail();

  const [draft, setDraft] = useState<Draft | null>(null);
  /** `null` is *keep what is there*; a string is a replacement. */
  const [password, setPassword] = useState<string | null>(null);
  const [started, setStarted] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  const [sent, setSent] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);

  const settings = q.data;

  /* A pane that cannot read its own settings must not draw a form over a
     guess, which is `Telemetry`'s rule on the same surface. */
  if (q.isPending || q.error || !settings) {
    return (
      <Section title={SAYS.title} note={SAYS.note}>
        {q.isPending ? (
          <p className="mt-2 text-ui text-mute">Reading how mail is set up…</p>
        ) : (
          <Trouble
            kind={trouble(q.error) ?? "error"}
            error={why(q.error)}
            onRetry={() => void q.refetch()}
          />
        )}
      </Section>
    );
  }

  const locked = {
    host: lockedBy(settings, "host"),
    port: lockedBy(settings, "port"),
    security: lockedBy(settings, "security"),
    username: lockedBy(settings, "username"),
    secret: lockedBy(settings, "secret"),
    from: lockedBy(settings, "from"),
    publicUrl: lockedBy(settings, "publicUrl"),
  };
  /**
   * Whether the **mail path** is the environment's, which is not the same
   * question as whether any field is locked.
   *
   * `FIRETOWER_PUBLIC_URL` is locked on every stack `compose.yaml` brings up,
   * and it is not a mail setting — it is the product's public address, used
   * for preview hostnames and redirect URIs as well as for links in
   * messages. Keying the banner and the state name on `locked.length > 0`
   * therefore told every default deployment, with no mail configured at all,
   * that the container had supplied its mail path and that editing was
   * somewhere else. All of it false, and it collapsed three of the
   * prototype's four named mail states into one wrong one: `pane-mail-empty`
   * and `pane-mail-set` were unreachable on any stack with a public URL set,
   * which is all of them.
   *
   * So this asks about the relay — the fields that are the mail path and
   * nothing else. A deployment that sets only the public address draws its
   * ordinary state with one locked field in it, which is what `da50ed88`
   * already made look right.
   */
  const relayLocked =
    locked.host != null ||
    locked.port != null ||
    locked.security != null ||
    locked.username != null ||
    locked.secret != null ||
    locked.from != null;
  const configured = settings.host != null || settings.from != null || relayLocked;

  /* **Nothing configured, and no control that cannot work.** It says what is
     unavailable and what happens instead — an invitation falls back to the
     temporary-password handoff, which is the fact an administrator about to
     add somebody actually needs. */
  if (!configured && !started) {
    return (
      <Section title={SAYS.title} note={SAYS.note}>
        {/* `plate` rather than `row`, which is `bits.tsx`'s default for an
            empty state: that shape is *one of this list's own rows*, and this
            screen is a form with no rows to draw an empty one of. It is also
            what the prototype draws here. */}
        <Blank
          icon={MailIcon}
          shape="plate"
          title={SAYS.emptyTitle}
          testId="pane-mail-empty"
          action={
            <Button variant="primary" onClick={() => setStarted(true)}>
              {SAYS.emptyAction}
            </Button>
          }
        >
          {SAYS.emptyBody}
        </Blank>
      </Section>
    );
  }

  const form = draft ?? draftOf(settings);
  const edit = (change: Partial<Draft>) => {
    setDraft({ ...form, ...change });
    setSaid(null);
  };

  const submit = () => {
    if (save.isPending) return;
    setSaid(null);
    /* **Only the fields this deployment has not taken.** A field the
       environment set is refused by the handler rather than stored and
       ignored, so sending it would be asking for a refusal the person cannot
       act on. */
    save
      .mutateAsync({
        data: {
          ...(locked.host ? {} : { host: form.host }),
          ...(locked.port ? {} : { port: form.port.trim() === "" ? null : Number(form.port) }),
          ...(locked.security ? {} : { security: form.security }),
          ...(locked.username ? {} : { username: form.username }),
          ...(locked.secret || password === null ? {} : { password }),
          ...(locked.from ? {} : { from: form.from }),
          ...(locked.publicUrl ? {} : { publicUrl: form.publicUrl }),
        },
      })
      .then(() => {
        setDraft(null);
        setPassword(null);
        return cache.invalidateQueries({ queryKey: getMailSettingsQueryKey() });
      })
      .catch((e) => setSaid(why(e)));
  };

  const sendTest = () => {
    if (test.isPending) return;
    setSent(false);
    setRefused(null);
    test
      .mutateAsync()
      .then(() => setSent(true))
      // The transport's own answer, as the server passed it on. Drawn
      // unchanged: a line like `535 5.7.8 Error: authentication failed` is the
      // only thing on this screen that says what to go and fix.
      .catch((e) => setRefused(why(e)));
  };

  const address = me.data?.user?.email ?? null;

  return (
    <Section title={SAYS.title} note={SAYS.note}>
      {relayLocked && (
        <WhereTo icon={<Icon of={Lock} size={16} />} className="mt-3">
          <b>{SAYS.lockedByEnvironment}</b>
        </WhereTo>
      )}

      <div
        /* **`lockfld` goes on the locked field, not on the form.** The drawing
           puts it on the form because in its environment state every field it
           draws is locked. Here the lock is per field — a deployment that sets
           only `FIRETOWER_PUBLIC_URL`, which is every stack `compose.yaml`
           brings up, has one locked field and five editable ones — and on the
           form the rule would paint every `.box` in it as locked, so the
           fields somebody can actually type in would look like the ones they
           cannot. */
        className="form"
        data-testid={relayLocked ? "pane-mail-env" : "pane-mail-set"}
      >
        {/* **Host and port as one field.** 587 and 465 are the two numbers
            anybody types and they mean different encryption, so they sit
            beside each other under one label and one hint. */}
        {locked.host ? (
          <Locked
            label={SAYS.server}
            value={`${settings.host ?? ""}${settings.port != null ? `:${settings.port}` : ""}`}
            from={locked.host}
          />
        ) : (
          <div className="fld">
            <label htmlFor="mail-host">{SAYS.server}</label>
            <span className="hint">{SAYS.serverHint}</span>
            <span className="box tight flex items-center gap-2">
              <input
                id="mail-host"
                value={form.host}
                onChange={(e) => edit({ host: e.target.value })}
                placeholder="smtp.example.com"
                spellCheck={false}
                style={{ flex: 3 }}
              />
              <span className="text-mute">:</span>
              <input
                value={form.port}
                onChange={(e) => edit({ port: e.target.value.replace(/\D/g, "") })}
                aria-label="Port"
                inputMode="numeric"
                placeholder="587"
                spellCheck={false}
                style={{ flex: "none", width: 68 }}
              />
            </span>
          </div>
        )}

        {!locked.security && (
          <div className="fld">
            <label>{SAYS.encryption}</label>
            <Segmented
              className="self-start"
              label={SAYS.encryption}
              options={ENCRYPTION}
              value={form.security}
              onChange={(security) => edit({ security })}
              testId="mail-encryption"
            />
            <span className="hint">{SAYS.encryptionHint}</span>
          </div>
        )}

        {!locked.username && (
          <div className="fld">
            <label htmlFor="mail-username">{SAYS.username}</label>
            <span className="box tight">
              <input
                id="mail-username"
                value={form.username}
                onChange={(e) => edit({ username: e.target.value })}
                spellCheck={false}
              />
            </span>
          </div>
        )}

        {/* **Set or not set, with a Replace beside it.** Never a field with
            dots in it: nothing can read the value back, so an editable-looking
            control would be promising something the server cannot do. */}
        <div className={locked.secret ? "fld lockfld" : "fld"}>
          <label>{SAYS.password}</label>
          <span className="hint">
            {locked.secret ? (
              <>
                Inside <span className="src">{locked.secret}</span>, and not shown anywhere.
              </>
            ) : (
              SAYS.passwordHint
            )}
          </span>
          {locked.secret ? (
            <span className="box tight">
              <span className="v">{settings.hasSecret ? SAYS.set : SAYS.notSet}</span>
              <span className="lk">
                <Icon of={Lock} size={14} />
              </span>
            </span>
          ) : password !== null ? (
            <span className="box tight flex items-center gap-3">
              <input
                autoFocus
                type="password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                aria-label={SAYS.password}
                className="grow"
              />
              <Button variant="quiet" onClick={() => setPassword(null)}>
                {SAYS.cancel}
              </Button>
            </span>
          ) : (
            <span className="box tight flex items-center gap-3">
              <span className="grow text-text">
                {settings.hasSecret ? SAYS.set : SAYS.notSet}
              </span>
              <Button variant="quiet" onClick={() => setPassword("")}>
                {SAYS.replace}
              </Button>
            </span>
          )}
        </div>

        {locked.from ? (
          <Locked label={SAYS.from} value={settings.from ?? ""} from={locked.from} />
        ) : (
          <div className="fld">
            <label htmlFor="mail-from">{SAYS.from}</label>
            <span className="hint">{SAYS.fromHint}</span>
            <span className="box tight">
              <input
                id="mail-from"
                value={form.from}
                onChange={(e) => edit({ from: e.target.value })}
                placeholder="Firetower <no-reply@example.com>"
                spellCheck={false}
              />
            </span>
          </div>
        )}

        {locked.publicUrl ? (
          <Locked
            label={SAYS.publicAddress}
            value={settings.publicUrl ?? ""}
            from={locked.publicUrl}
          />
        ) : (
          <div className="fld">
            <label htmlFor="mail-public-url">{SAYS.publicAddress}</label>
            <span className="hint">{SAYS.publicHint}</span>
            <span className="box tight">
              <input
                id="mail-public-url"
                value={form.publicUrl}
                onChange={(e) => edit({ publicUrl: e.target.value })}
                placeholder="https://firetower.example.com"
                spellCheck={false}
              />
            </span>
          </div>
        )}

        {/* Absent when there is nothing on this screen to save, which is a
            deployment whose every field came from the environment. */}
        {settings.locked.length < 7 && (
          <div className="flex flex-wrap items-center gap-3">
            <Button variant="primary" disabled={save.isPending} onClick={submit}>
              {save.isPending ? SAYS.saving : SAYS.save}
            </Button>
            {said ? (
              <span role="alert" className="aside1 !text-brick">
                {said}
              </span>
            ) : (
              <span className="aside1">{SAYS.saveAside}</span>
            )}
          </div>
        )}
      </div>

      {/* The relay said no, in its own words. Set apart because it is the one
          line on this screen that says what to go and fix. */}
      <section className="lsec" data-testid={refused ? "pane-mail-test-failed" : undefined}>
        <h2>{SAYS.testHeading}</h2>
        <p className="note">{SAYS.testNote}</p>
        <div className="card1 flex flex-wrap items-center gap-3">
          <Button disabled={test.isPending || !address} onClick={sendTest}>
            <Icon of={Send} size={14} />
            {test.isPending
              ? SAYS.sending
              : address
                ? SAYS.sendTestTo(address)
                : SAYS.sendTest}
          </Button>
          {refused ? (
            <span role="alert" className="aside1 !text-brick">
              {SAYS.testFailed(settings.host ?? SAYS.server.toLowerCase())}
            </span>
          ) : sent ? (
            <span className="aside1">{SAYS.testOk}</span>
          ) : relayLocked ? (
            <span className="aside1">{SAYS.lockedTestAside}</span>
          ) : null}
        </div>
        {refused && (
          <>
            <WhereTo icon={<Icon of={TriangleAlert} size={16} />}>
              <b>{SAYS.theServersOwnAnswer}</b>
              <br />
              <span className="font-mono text-meta text-dim">{refused}</span>
            </WhereTo>
            <p className="note mt-3">{SAYS.testFailedNote}</p>
          </>
        )}
      </section>
    </Section>
  );
}

/**
 * A field whose value this deployment sets in its environment.
 *
 * Shown rather than hidden, with a lock and the name of the variable that
 * took it. `.lockfld` in `styles.css` carries the argument.
 */
function Locked({ label, value, from }: { label: string; value: string; from: string }) {
  return (
    <div className="fld lockfld">
      <label>{label}</label>
      <span className="box tight">
        <span className="v">{value}</span>
        <span className="lk">
          <Icon of={Lock} size={14} />
        </span>
      </span>
      <span className="hint">
        From <span className="src">{from}</span>.
      </span>
    </div>
  );
}
