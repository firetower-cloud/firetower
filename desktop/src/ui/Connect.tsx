/**
 * Connecting this Mac to a Firetower.
 *
 * Two questions, asked in order and never at the same time: **where** it is,
 * and **who you are there**. They are separate because only the first one has
 * an answer that is the same for everybody at a company, and because knowing
 * the answer to the first is what lets the client tell you whose Firetower you
 * are about to hand a password to.
 *
 * One field takes the address. Not a code: a code carries no address, and a
 * fleet of self-hosted servers has nowhere to look one up that would not be a
 * hosted service holding every install's whereabouts — which is the thing this
 * architecture exists to avoid.
 */
import { useEffect, useState } from "react";
import { ArrowRight, CircleSlash2, Loader2, Lock, Server, UserRound, X } from "lucide-react";
import { Icon, IconButton } from "~/components/ui";
import { markOf } from "~/fleet";
import { Mark } from "~/ui/Mark";
import { candidates, firetowerId, MIN_SERVER, packaged, reach, type Bootstrap } from "~/probe";
import { remember, servers } from "~/servers";
import { holdTemporary } from "~/ui/NewPassword";
import { SecondStep } from "~/ui/SignInCode";
import { FirstStep } from "~/ui/FirstSignIn";
import { CloudDoor } from "~/ui/CloudSignIn";
import { Onboarding } from "~/ui/onboarding/Onboarding";
import { FIRST_TIME_HERE } from "~/ui/signin-copy";
import { installedApp } from "~/installed-app";
import {
  again,
  answer,
  answerACode,
  answerFirstCode,
  anotherCode,
  anotherFirstCode,
  askForACode,
  atTheDoor,
  isTheCloud,
  AT_THE_ADDRESS,
  AT_THE_DOOR,
  canSetUpAnAccount,
  chooseFirstPassword,
  claimGoogle,
  GOOGLE_HANDLE,
  GOOGLE_PROBLEM,
  landedFromGoogle,
  settingUp,
  setUpAnAccount,
  signsInWithACode,
  signsInWithGoogle,
  startGoogle,
  AT_THE_PASSWORD,
  knock,
  onward,
  pastThePassword,
  type Door,
} from "~/signin";

type Stage =
  | { at: "where" }
  | { at: "reaching" }
  | { at: "unreachable"; typed: string; detail: string }
  | { at: "refused"; typed: string; detail: string }
  | { at: "who"; url: string; boot: Bootstrap }
  | { at: "joining" };

export function Connect({
  onDone,
  onCancel,
  at,
  fixed,
}: {
  /** Handed the new server's id, so the app can switch to it. */
  onDone: (serverId: string) => void;
  onCancel?: () => void;
  /**
   * An address already known to be a Firetower: signing in again to a server
   * this Mac is still connected to, whose token has stopped working.
   *
   * The first question is skipped rather than pre-filled. Asking somebody to
   * confirm an address they got right months ago, because a password changed
   * in a browser, is asking them to re-answer a question nothing has
   * invalidated.
   */
  at?: string;
  /**
   * Whether that address is **the only one there is**.
   *
   * True on a page a control plane served: the origin it came from is the
   * Firetower it is for, there is no second one to name, and `probe.ts`'s
   * `ownFiretower` is where that is decided — `{ ask: false }` *is* this.
   *
   * **It takes the whole address question away, not just the route to it.**
   * `#/connect` was shut first and that was not enough: four screens reach
   * the `where` stage by a back button, and a sign-in screen's *Use a
   * different address* is one step from the first thing a served page draws.
   * Driven, it attached a second Firetower and wrote its registry row — and
   * on a served page there is then no switcher to reach it and no *Forget* to
   * undo it, which is the state ticket 06 exists to make unreachable.
   *
   * So there is one way into that stage and this closes it: `back` below is
   * the only binding in this file that sets it, and the three screens that
   * offer a way out are handed that one binding. `connect-stages.test.ts`
   * counts both — one setter, three readers — so a fourth screen can be added
   * but cannot quietly open a fourth door.
   *
   * **Not `installedApp()`**, which is the predicate for everything else this
   * ticket gates and is the wrong one here: a `pnpm dev` tab has no shell
   * either, and it genuinely must ask — vite's origin is not a control plane,
   * so `ownFiretower` answers `{ ask: true }` there and the question is real.
   * The two differ in exactly that case, and this is the half that is about
   * the address rather than about the shell.
   */
  fixed?: boolean;
}) {
  const [typed, setTyped] = useState(at ?? "");
  const [stage, setStage] = useState<Stage>(at ? { at: "reaching" } : { at: "where" });
  /* The one way back to the address question, so there is one thing to take
     away. Undefined is what every screen below reads as "do not offer it". */
  const back = fixed ? undefined : () => setStage({ at: "where" });

  const find = async (address: string) => {
    setStage({ at: "reaching" });
    const found = await reach(address);
    if (!found.ok) {
      const at = found.why === "refused" || found.why === "too-old" ? "refused" : "unreachable";
      setStage({ at, typed: address, detail: found.detail });
      return;
    }
    setStage({ at: "who", url: found.url, boot: found.at });
  };

  // Only for the address handed in, and only once. `find` is redefined every
  // render, so depending on it would reach the server again on each one.
  useEffect(() => {
    if (at) void find(at);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [at]);

  const who = stage.at === "who" ? (
      <Who
        url={stage.url}
        boot={stage.boot}
        onBack={back}
        /* **A temporary password signs in like any other.** The session
           is kept and the app's `Gate` asks for a password of their own
           before anything else — handed the one just typed, so it is not
           asked for twice. It used to keep nothing and point at the old
           administration site to do the replacing. */
        onLocked={(password) => holdTemporary(firetowerId(stage.boot, stage.url, servers()), password)}
        onIn={(token, user) => {
          /* **Which Firetower this is, and it is no longer an
             organisation id.** `firetowerId` prefers `/bootstrap`'s
             `installationId`; `serverId`, which this used to read, is the
             installation's organisation and answers a different question
             the moment one has two. The registry field keeps its name
             because the rows on disk do. */
          const serverId = firetowerId(stage.boot, stage.url, servers());
          remember({
            url: stage.url,
            serverId,
            org: stage.boot.organization ?? stage.url.replace(/^https?:\/\//, ""),
            user,
            token,
            addedAt: new Date().toISOString(),
          });
          setStage({ at: "joining" });
          onDone(serverId);
        }}
      />
  ) : null;

  /* **The door, on the tower.** The onboarding's first step is this screen,
     so where the flow exists it is drawn on the flow's surface: the finished
     tower at night with the beam sweeping, which is what `sign` means in
     `scene.ts`. Nothing about the door changes — same component, same props,
     same states — only what is around it.

     It is returned before the card rather than nested inside it: the card is
     420px on a sheet with its own padding, and the surface is two full-height
     columns. One cannot contain the other. */
  if (stage.at === "who" && onTheTower(stage.boot, back)) {
    return (
      /* `own` is required rather than defaulted, so a step cannot forget it
         and quietly draw the seven-step counter on the eight-step path.
         Here it is false by construction: nothing has been chosen yet, and
         `sign` is index 0 of both orders, so neither the counter nor the
         chevron is drawn whatever it says. */
      <Onboarding step="sign" own={false}>
        {who}
      </Onboarding>
    );
  }

  return (
    /* On the sheet, with the window's own corners. It was centred on the bare
       desk, so the first thing anybody sees was the one screen in the product
       with no body under it. */
    <div className="first">
      <div className="card">
        {stage.at === "where" && (
          <Where typed={typed} onTyped={setTyped} onGo={() => find(typed)} onCancel={onCancel} />
        )}

        {stage.at === "reaching" && (
          /* **Typing dots, not a spinner.** A spinner is the shape this
             system uses for a page that has not arrived; this is a question
             being asked of a machine, which is the same thing an agent at
             work is doing, and it already has a mark. */
          <>
            <span className="mk">
              <Mark size={24} />
            </span>
            <h1>Looking for it…</h1>
            {/* **Only when two are being tried**, which `candidates` decides
                and this reads rather than guesses. An address that already
                names its scheme is asked exactly once — and so is the one a
                browser hands itself, which is the origin it was served from —
                so the sentence was describing a second request that was never
                made. It is still the right sentence for a bare host, where
                https is tried first and http after. */}
            <p>
              {candidates(typed).length > 1
                ? "Trying https, then http. Only the scheme that answers is kept."
                : "Asking what is at that address, and whether it is a Firetower."}
            </p>
            <div className="found">
              <span className="typing shrink-0">
                <i />
                <i />
                <i />
              </span>
              <span className="tx">
                <b>{typed}</b>
                <s>asking what is there</s>
              </span>
            </div>
          </>
        )}

        {/* **The moment after a sign-in, which drew nothing at all.** It is
            normally invisible: `onIn` sets this and hands the server id up,
            and the window swaps this whole screen for the app in the same
            render. It stops being invisible the moment the window *does not*
            swap — and there was a way for that to happen, because `remember`
            announced the new row before the token reached memory, so the
            window kept drawing this server's door. React reuses one
            component for both of the door's branches, so the same instance
            stayed mounted, on a stage with no case, with its `at` unchanged
            and therefore no effect to rerun: an empty card until the app was
            restarted. The notification is fixed in `servers.ts`; this is the
            other half, because a stage that can be reached must draw. */}
        {stage.at === "joining" && (
          <>
            <span className="mk">
              <Mark size={24} />
            </span>
            <h1>Signing you in…</h1>
            <p>One moment.</p>
          </>
        )}

        {stage.at === "unreachable" && (
          <NoRoute
            typed={stage.typed}
            detail={stage.detail}
            onRetry={() => find(stage.typed)}
            onBack={back}
          />
        )}

        {stage.at === "refused" && (
          <Refused
            typed={stage.typed}
            detail={stage.detail}
            onRetry={() => find(stage.typed)}
            onBack={back}
          />
        )}

        {stage.at === "who" && who}
      </div>
    </div>
  );
}

function Where({
  typed,
  onTyped,
  onGo,
  onCancel,
}: {
  typed: string;
  onTyped: (v: string) => void;
  onGo: () => void;
  onCancel?: () => void;
}) {
  return (
    <>
      <span className="mk">
        <Mark size={24} />
      </span>
      <h1>Where is your Firetower?</h1>
      <p>Enter the domain where your Firetower control plane has been installed.</p>

      <label className="in">
        <Icon of={Server} size={16} className="shrink-0 text-mute" />
        <input
          autoFocus
          value={typed}
          onChange={(e) => onTyped(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && typed.trim() && onGo()}
          placeholder="ft-e1.tail9c2b.ts.net"
          aria-label="The address of your Firetower"
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          className="bg-transparent placeholder:text-mute focus:outline-none"
        />
      </label>

      <button disabled={!typed.trim()} onClick={onGo} className="btn primary go">
        Continue
        <ArrowRight className="h-4 w-4" strokeWidth={2} />
      </button>

      {onCancel && (
        <button
          onClick={onCancel}
          className="mx-auto mt-5 block text-meta text-mute transition-colors hover:text-dim"
        >
          Cancel
        </button>
      )}
    </>
  );
}

/**
 * The state the memo predicts is the common one, written as what to do rather
 * than what went wrong.
 */
function NoRoute({
  typed,
  detail,
  onRetry,
  onBack,
}: {
  typed: string;
  detail: string;
  onRetry: () => void;
  /** Absent where the address is fixed: there is no other one to try. */
  onBack?: () => void;
}) {
  return (
    <>
      <span className="mk">
        <CircleSlash2 className="h-6 w-6" strokeWidth={1.5} />
      </span>
      <h1>Nothing answered there</h1>
      <p>The address reached nothing on https or http.</p>

      {/* **A brick rule, not a bordered box.** A refusal that fills a panel
          with colour reads as the app having broken; the common case here is
          that the address is wrong. The three questions stay — they are the
          remedy, and the drawing's own panel is where a remedy goes. */}
      <div className="bad">
        <b>Could not reach {typed}</b>
        <span className="block">
          A Firetower is never on the public internet, so it is reached over your mesh VPN.
        </span>
        <ul className="mt-2 space-y-1">
          <li>Is Tailscale running and signed in?</li>
          <li>Has this machine been shared the node?</li>
          <li>Is the address right — a name, not an IP behind a firewall?</li>
        </ul>
        <span className="mt-2 block font-mono text-micro text-mute">{detail}</span>
      </div>

      {/* One way out and one way back where there are two, and only the way
          back where the address is the one this page came from. */}
      <div className="mt-5 flex gap-2">
        {onBack && (
          <button onClick={onBack} className="btn plain flex-1 justify-center">
            Try another address
          </button>
        )}
        <button onClick={onRetry} className="btn primary flex-1 justify-center">
          Try again
        </button>
      </div>
    </>
  );
}

/**
 * Something answered and would not talk to the app.
 *
 * Told apart from no route by `probe.ts`, and drawn differently because the
 * remedy is different: the VPN is fine, so this is about which origins that
 * server answers.
 *
 * Two reasons, and they are not the same remedy, so this does not guess. A
 * shipped client's pages come from an origin every control plane from
 * `MIN_SERVER` on allows, so being refused means the server is behind. A
 * development build's pages come from vite, on an origin no production server
 * allows — and stating the first reason there sent somebody to check the
 * version of a server that was already current.
 */
function Refused({
  typed,
  detail,
  onRetry,
  onBack,
}: {
  typed: string;
  detail: string;
  onRetry: () => void;
  /** Absent where the address is fixed: there is no other one to try. */
  onBack?: () => void;
}) {
  return (
    <>
      <span className="mk">
        <CircleSlash2 className="h-6 w-6" strokeWidth={1.5} />
      </span>
      <h1>That is not a Firetower</h1>
      <div className="bad">
        <b>{typed} answered, and refused the app</b>
        {packaged() ? (
          <span className="block">
            It is running a Firetower older than {MIN_SERVER}, which only talks to its own web
            page. Upgrade it from its Updates screen, or with <span className="font-mono">firetower upgrade</span> on
            the machine, then try again.
          </span>
        ) : (
          <span className="block">
            This is a development build, and its pages come from{" "}
            <span className="font-mono">{globalThis.location?.origin}</span> — an address no
            control plane answers. Point it at a server you are running with{" "}
            <span className="font-mono">--dev</span>, or use an installed Firetower to reach
            this one.
          </span>
        )}
        <span className="mt-2 block font-mono text-micro text-mute">{detail}</span>
      </div>

      {/* One way out and one way back where there are two, and only the way
          back where the address is the one this page came from. */}
      <div className="mt-5 flex gap-2">
        {onBack && (
          <button onClick={onBack} className="btn plain flex-1 justify-center">
            Try another address
          </button>
        )}
        <button onClick={onRetry} className="btn primary flex-1 justify-center">
          Try again
        </button>
      </div>
    </>
  );
}

/**
 * Who you are, and it is the server that decides how.
 *
 * `authModes` comes from `/bootstrap`, so the client never guesses: a password
 * form shown to an SSO deployment is a dead end, and asking a one-person laptop
 * install for a browser round trip is rude.
 *
 * **Exported for one reason**, and it is the reason this ticket exists: the
 * question worth asking of a sign-in screen is what it *draws*, and the only
 * way to ask it here is to mount this card. `from` is what lets a test mount
 * it at a door the real sequencer returned. See `sign-in-code.test.tsx`.
 */
/**
 * Whether the door is drawn on the onboarding surface rather than in the
 * card.
 *
 * Two facts, both already on the screen, and one definition so the frame and
 * the panel inside it cannot disagree.
 *
 * **`isTheCloud`** is `/bootstrap`'s `billingUrl`, and it is the first
 * condition because it is the only one that answers *what this deployment
 * is*. It was not here, and `atTheDoor` alone stood in for it on the
 * argument that *a self-hosted installation offers neither `code` nor
 * `google`*. That is not true: a self-hosted installation can be configured
 * for emailed codes, and one that is drew the tower and the cloud's own
 * sentence about a machine that stays awake — the hardest standing
 * constraint on this release, broken on a path that needs no gate to reach.
 * The seam is the one `Gate` and `canSignUp` already fork on.
 *
 * **`atTheDoor`** is the passwordless door — `/bootstrap` offering `code` or
 * `google`. It stays, because the tower frame is the *flow's* first step and
 * a deployment that still asks for a password is not in the flow. It is the
 * same seam `Who` already uses twice for the heading and the
 * forgotten-password line.
 *
 * **No way back** means the address is fixed: the page was served by the
 * control plane it signs you in to, which is every browser signup and the
 * only place this flow exists. Where somebody *picked* a Firetower in the
 * installed app, the card stays — the panel naming which one, and the × out
 * of it, are the whole reason that frame has a header, and the prototype had
 * no concept of a second Firetower to drop them for.
 *
 * Exported so `cloud-signin.test.tsx` can assert all four combinations of
 * the two facts as a table. The self-hosted half of that table is the
 * hardest standing constraint on this release, and a branch inside a
 * component that needs a resolved network read to reach is not a thing a
 * static render can ask about.
 */
export function onTheTower(boot: Bootstrap, onBack?: () => void): boolean {
  return isTheCloud(boot) && atTheDoor(boot) && !onBack;
}

export function Who({
  url,
  boot,
  onIn,
  onLocked,
  onBack,
  from,
}: {
  url: string;
  boot: Bootstrap;
  onIn: (token: string, user: string) => void;
  /** The password was correct and temporary: handed over, before `onIn`, for
   *  the screen that replaces it. */
  onLocked: (password: string) => void;
  /** Absent where the address is fixed: there is no different one to use. */
  onBack?: () => void;
  /**
   * Where the door starts.
   *
   * The app never passes it: a door opens at the password. It is here so a
   * test can mount the real card at a state the real sequencer produced and
   * read what gets drawn, which is the only question this ticket is about.
   * `useState`'s own `initialState` parameter, and nothing more.
   */
  from?: Door;
}) {
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [sending, setSending] = useState(false);
  /* **Where the door opens is the deployment's, not this component's.** A
     Firetower that holds no passwords must not draw a username field, and
     one that holds nothing else must not draw an address field. `from` is
     the test seam and overrides both. */
  const [door, setDoor] = useState<Door>(from ?? (atTheDoor(boot) ? AT_THE_DOOR : AT_THE_PASSWORD));
  /* Whether another code has just been asked for, so the resend control can
     say so. Not on the `Door`: nothing about it survives a request, and a
     field on the state would have to be carried through every branch that
     builds one. */
  const [sentAgain, setSentAgain] = useState(false);
  /* The first sign-in's own three fields. Separate from `username` and
     `password` above because they are a different form: somebody who gets
     half way through setting up and goes back to sign in should not find
     their address in the username box. */
  const [email, setEmail] = useState("");
  const [chosen, setChosen] = useState("");
  const [chosenAgain, setChosenAgain] = useState("");

  const open = boot.authModes.includes("open");
  const proxyOnly = !boot.authModes.includes("password") && boot.authModes.includes("proxy");
  /**
   * Whether to draw the Google button.
   *
   * **Two conditions, and only the first is the server's.** `/bootstrap`
   * says whether the deployment offers Google; whether *this* client can
   * receive a browser redirect is a fact about the shell. An installed app
   * has no address bar for Google to come back to, which is the same thing
   * the proxy branch below has said in those words since it was written —
   * *that needs a browser, and the app cannot do it yet*.
   *
   * So the button is drawn on a served page and nowhere else, and the
   * phone and the packaged app go on drawing what they drew. A loopback
   * redirect through the system browser is the piece of work that changes
   * this, and it is not this one.
   */
  const withGoogle = signsInWithGoogle(boot) && !installedApp();

  useEffect(() => {
    // Nothing stands in front of this one; there is nobody to be.
    if (open) onIn("", "everyone");
  }, [open, onIn]);

  /**
   * What an answer does to the screen, and to the window above it.
   *
   * The one place a door is acted on, so there is one thing to read and one
   * thing to get wrong. A session leaves this card; everything else stays on
   * it, including the three refusals that go back to the password.
   */
  const apply = (next: Door) => {
    if (next.at !== "in") {
      setDoor(next);
      return;
    }
    // The password was right, and may be a temporary one: `Gate` asks for one
    // of their own, handed what was just typed so it is not asked for twice.
    if (next.mustChangePassword) onLocked(password);
    onIn(next.token, next.user);
  };

  const go = async () => {
    setBusy(true);
    const next = await knock(url, boot, username.trim(), password);
    setBusy(false);
    apply(next);
  };

  /**
   * The code, answered. A wrong one clears the field for the next eight.
   *
   * **The code is a parameter with the state as its default.** The eighth
   * digit sends the request itself, and at the moment it does, `setCode` has
   * been called and `code` is still the seven that were there before — so a
   * field that filled itself would answer with seven digits. The button below
   * calls this with nothing and gets what the field is holding.
   */
  const send = async (typed: string = code) => {
    if (door.at !== "code") return;
    setBusy(true);
    const next = await answer(url, door, typed);
    setBusy(false);
    if (next.at === "code") setCode("");
    apply(next);
  };

  /** Another code, or another attempt at the send that failed. */
  const resend = async () => {
    setSending(true);
    const next =
      door.at === "code"
        ? await again(url, door, username.trim(), password)
        : await knock(url, boot, username.trim(), password);
    setSending(false);
    apply(next);
  };

  /** The password alone, which is what `no-address` promises. */
  const anyway = async () => {
    setBusy(true);
    const next = await onward(url, username.trim(), password);
    setBusy(false);
    apply(next);
  };

  const toThePassword = () => {
    setCode("");
    setDoor(AT_THE_PASSWORD);
  };

  /* ── Setting up an account that has never had a password ──────────── */

  /** Into setting an account up, from the one line under the password form. */
  const toTheAddress = () => {
    setCode("");
    setChosen("");
    setChosenAgain("");
    setDoor(AT_THE_ADDRESS);
  };

  /**
   * Ask for a code, and ask again.
   *
   * One handler for both controls, because they are one request. `sending`
   * rather than `busy` once there is already a code form, so asking again
   * does not grey out the field somebody is typing in.
   */
  const sendAFirstCode = async () => {
    const asking = door.at === "first-code";
    if (asking) setSending(true);
    else setBusy(true);
    /* **Three requests behind one control, and the sequencer decides
       which.** `setUpAnAccount` reads `/bootstrap`: where this deployment
       sells, the first press makes the account and then asks; where it does
       not, it only asks, and `POST /auth/signup` — which a self-hosted
       installation refuses with `NO_SIGNUP_HERE` — is never sent. *Send
       another code* never signs anybody up again: `anotherFirstCode` is
       what carries which way this was across the resend, so the sentence
       under the field does not change when somebody asks twice. */
    const next = asking
      ? await anotherFirstCode(url, door)
      : await setUpAnAccount(url, boot, email);
    setSending(false);
    setBusy(false);
    if (next.at === "first-code") setCode("");
    apply(next);
  };

  /** The code, answered. The parameter defaults to the field, as `send`. */
  const confirmTheAddress = async (typed: string = code) => {
    if (door.at !== "first-code") return;
    setBusy(true);
    const next = await answerFirstCode(url, door, typed);
    setBusy(false);
    if (next.at === "first-code") setCode("");
    apply(next);
  };

  /**
   * The password, chosen.
   *
   * The two fields go to the sequencer together: comparing them is a rule
   * about the answer rather than about the screen, and it lives where the
   * other rules do.
   */
  const choosePassword = async () => {
    if (door.at !== "first-password") return;
    setBusy(true);
    const next = await chooseFirstPassword(url, door, chosen, chosenAgain);
    setBusy(false);
    if (next.at !== "in") {
      setChosen("");
      setChosenAgain("");
    }
    apply(next);
  };

  /* ── The one page: Google, or an address and a code ──────────────── */

  /**
   * Ask for a code, and ask again.
   *
   * One handler for both controls, because they are one request —
   * `sendAFirstCode`'s shape one door along, and `sending` rather than
   * `busy` once there is a code form so asking again does not grey out the
   * field somebody is typing in.
   */
  const sendACode = async () => {
    const asking = door.at === "sent";
    if (asking) setSending(true);
    else setBusy(true);
    const next = asking && door.at === "sent" ? await anotherCode(url, door) : await askForACode(url, email);
    setSending(false);
    setBusy(false);
    if (next.at === "sent") {
      setCode("");
      setSentAgain(asking);
    }
    apply(next);
  };

  /** The code, answered. The parameter defaults to the field, as `send`. */
  const answerTheCode = async (typed: string = code) => {
    if (door.at !== "sent") return;
    setBusy(true);
    const next = await answerACode(url, door, typed);
    setBusy(false);
    if (next.at === "sent") setCode("");
    apply(next);
  };

  /** Back to the address, from the code. */
  const toTheDoor = () => {
    setCode("");
    setSentAgain(false);
    setDoor(AT_THE_DOOR);
  };

  /**
   * Leave for Google.
   *
   * **The navigation is here and the decision is in the sequencer**, which
   * is this split's whole rule: `startGoogle` answers where to go or a
   * sentence saying why not, and assigning `location` is the one thing a
   * test cannot do. `back_to` is this page's own path so somebody who was
   * sent a deep link lands back on it.
   */
  const goToGoogle = async () => {
    setBusy(true);
    const leaving = await startGoogle(url, globalThis.location?.pathname ?? "/");
    if (!leaving.go) {
      setBusy(false);
      apply(leaving.door);
      return;
    }
    globalThis.location?.assign(leaving.to);
  };

  /**
   * Finish a Google round trip the browser has just come back from.
   *
   * **The handle is taken out of the address bar before it is spent**, and
   * that order is the point: it is good for one use, so a page that
   * reloaded with it still there would answer *this sign-in has expired*
   * to somebody who had in fact just signed in. Until it is stripped it is
   * also in history and in any referrer this page sends.
   *
   * Runs once, on mount. Nothing else in this component can put a handle
   * in the URL, so there is nothing to re-run for.
   */
  useEffect(() => {
    const landed = landedFromGoogle(globalThis.location?.search ?? "");
    if (landed.what === "nothing") return;

    const url_ = new URL(globalThis.location!.href);
    url_.searchParams.delete(GOOGLE_HANDLE);
    url_.searchParams.delete(GOOGLE_PROBLEM);
    globalThis.history?.replaceState({}, "", url_.toString());

    if (landed.what === "problem") {
      setDoor(landed.door);
      return;
    }
    setBusy(true);
    void claimGoogle(url, landed.handle).then((next) => {
      setBusy(false);
      apply(next);
    });
    // Once, on mount. See above.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <>
      {/* **What was found, before you say who you are.** It was a sage-ringed
          lock over the organisation's name — a signal colour on a screen where
          nothing has gone right or wrong yet. This is the drawing's: the mark
          the rail will use, the name, the address and the version, and a way
          back out of it.

          **Not on the tower**, which is the one frame where it would be
          describing a choice nobody made. `onTheTower` is only true where the
          address is fixed — the page was served by the Firetower it signs you
          in to — so there is no second one this could be telling you apart
          from and no × that could lead anywhere. Everywhere else it stays,
          including the installed app signing in to a cloud deployment, where
          somebody did pick and does need both. */}
      {!onTheTower(boot, onBack) && (
      <div className="found">
        {/* **A server's mark, not a person's.** `.face` is `Avatar`'s class
            and `Avatar` draws a *monogram* — one letter for a one-word name,
            because the row says the name in full beside it. A Firetower's
            mark is `markOf`, two letters from a one-word organisation, so
            that two whose names share a first letter stay apart. Same disc,
            different rule, and the rail and the title bar already draw this
            one as `.server-mark`. */}
        <span className="server-mark grid h-9 w-9 shrink-0 place-items-center" data-reach="live">
          {markOf(boot.organization ?? url)}
        </span>
        <span className="tx">
          <b>{boot.organization ?? "A Firetower"}</b>
          <s>
            {url.replace(/^https?:\/\//, "")} · {boot.version}
          </s>
        </span>
        {onBack && <IconButton of={X} onClick={onBack} label="Use a different address" />}
      </div>
      )}

      {/* **The heading belongs to the step, not to the card.** Past the
          password the question has been answered, and leaving *Who are you
          here?* over a code form is the screen describing the step before the
          one somebody is on. */}
      {!pastThePassword(door) && !atTheDoor(boot) && <h1 className="mt-6">Who are you here?</h1>}

      {door.at === "door" || door.at === "sent" ? (
        <CloudDoor
          door={door}
          email={email}
          onEmail={setEmail}
          code={code}
          onCode={setCode}
          withGoogle={withGoogle}
          withACode={signsInWithACode(boot)}
          /* **Which product this is, which the door's own two lines turn
             on.** The same `/bootstrap` field as the frame above, passed
             rather than re-read, so the card and what is around it cannot
             disagree about the deployment they are on. */
          selling={isTheCloud(boot)}
          onGoogle={goToGoogle}
          onSend={sendACode}
          onAnswer={answerTheCode}
          onBack={toTheDoor}
          busy={busy}
          sending={sending}
          sent={sentAgain}
        />
      ) : settingUp(door) ? (
        <FirstStep
          door={door}
          email={email}
          onEmail={setEmail}
          code={code}
          onCode={setCode}
          password={chosen}
          onPassword={setChosen}
          again={chosenAgain}
          onAgainTyped={setChosenAgain}
          onSend={sendAFirstCode}
          onAnswer={confirmTheAddress}
          onChoose={choosePassword}
          onBack={toThePassword}
          busy={busy}
          sending={sending}
        />
      ) : pastThePassword(door) ? (
        <SecondStep
          door={door}
          code={code}
          onCode={setCode}
          onAnswer={send}
          onAgain={resend}
          onOnward={anyway}
          onPassword={toThePassword}
          busy={busy}
          sending={sending}
        />
      ) : proxyOnly ? (
        <div className="rounded-xl border border-line bg-panel px-4 py-4 text-center">
          <p className="text-read text-dim">
            This server signs people in through something in front of it. That needs a browser,
            and the app cannot do it yet.
          </p>
          <p className="mt-2 text-meta text-mute">The device flow is the next thing to build.</p>
        </div>
      ) : (
        <>
          <label className="in">
            <Icon of={UserRound} size={16} className="shrink-0 text-mute" />
            <input
              autoFocus
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && password && go()}
              placeholder="Username"
              spellCheck={false}
              autoCapitalize="off"
              className="bg-transparent placeholder:text-mute focus:outline-none"
            />
          </label>
          <label className="in !mt-2.5">
            <Icon of={Lock} size={16} className="shrink-0 text-mute" />
            <input
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && username && go()}
              placeholder="Password"
              className="bg-transparent placeholder:text-mute focus:outline-none"
            />
          </label>

          {/* Everything the server said about the password, including the
              three refusals that sent the door back here from the code
              form. The sentences are the server's; see `ui/signin-copy.ts`. */}
          {door.at === "password" && door.said && (
            <p className="mt-2.5 text-center text-meta text-brick">{door.said}</p>
          )}

          <button
            disabled={busy || !username.trim() || !password}
            onClick={go}
            className="btn primary go"
          >
            {busy ? (
              <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} />
            ) : (
              "Sign in"
            )}
          </button>
        </>
      )}

      {/* The way out of this server is the × on the panel above; what belongs
          here is the answer to the question somebody stuck on this screen is
          actually asking. Only while the password is the question: the code
          step offers its own way back, and a forgotten password is not what
          anybody is stuck on there. */}
      {/* **Not on the passwordless door**, which has neither a password to
          have forgotten nor an account to set up: the one page does both,
          and `CloudDoor` draws its own two lines. */}
      {!pastThePassword(door) && !atTheDoor(boot) && (
        <>
          <p className="alt">Forgotten it? Ask an administrator to reset it.</p>
          {/* **One line, and only where the deployment offers it.**
              `code+password` needs a relay that has been proved, so on a
              Firetower that cannot send email this is not drawn at all
              rather than drawn and dead.

              `canSetUpAnAccount` is the union of the two conditions this
              replaces: the line beside it was drawn on `canSignUp`, which is
              `billingUrl` *and* this. So a deployment that sells draws the
              same single line as one that does not, and what pressing it
              does is `setUpAnAccount`'s to decide. */}
          {canSetUpAnAccount(boot) && (
            <button
              type="button"
              onClick={toTheAddress}
              data-testid="set-up-account"
              className="alt block w-full hover:text-bone"
            >
              {FIRST_TIME_HERE}
            </button>
          )}
        </>
      )}
    </>
  );
}
