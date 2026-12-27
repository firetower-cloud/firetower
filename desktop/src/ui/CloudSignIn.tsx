/**
 * The one page: Google, or an address and a code.
 *
 * Drawn by `Connect`'s `Who` in place of the password fields, on a
 * deployment whose `/bootstrap` offers `code` or `google`. It is a function
 * of the [`Door`] and nothing else — no state, no requests — for
 * `SignInCode.tsx`'s reason: the question worth asking of a sign-in screen
 * is what it *draws*, and a test can only ask that of a component it can
 * call and walk the output of.
 *
 * ## Two screens and one card, which is the approved design
 *
 * The prototype is two states of one page: the address and the code. There
 * is no third. `code+password`'s third screen — *Choose your password* —
 * is the whole of what this way does not have, and `FirstSignIn.tsx` is
 * still where it lives for the deployments that do.
 *
 * **`FirstSignIn.tsx` is not deleted, and that is deliberate against the
 * letter of the request.** The page the owner wants gone is the second
 * screen *on the cloud*, and on the cloud there is no second screen: this
 * file is the whole door. That component is also the invitation screen a
 * self-hosted installation draws for `code+password`, and deleting it would
 * take the only way an invited colleague completes their account on every
 * installation that is not the cloud — which is the regression the whole
 * release is shaped around avoiding. Nothing routes to it from here.
 *
 * ## The words are the prototype's, and they now come from two modules
 *
 * This is the onboarding's first step, so its own seven words —
 * the heading, the sub-head, the code button, the rule between the two ways
 * in, the two legal link labels and the code screen's instruction — are
 * `ui/onboarding/onboarding-copy.ts`'s. Everything the prototype had no way
 * to draw stays in `ui/signin-copy.ts`: the resend control, and the line
 * naming the address a code went to and how long it lasts.
 *
 * The import below says why the seven moved rather than being edited where
 * they were. `cloud-signin.test.tsx` compares the markup against whichever
 * module holds each one, so the page still cannot drift from the design
 * without a red suite.
 *
 * ## It is also drawn in two frames
 *
 * `Connect` mounts it inside the onboarding surface — the tower at night,
 * beam sweeping — wherever the address is fixed, which is every browser
 * served by a control plane and therefore every cloud signup. In the
 * installed app, where somebody picked which Firetower to sign in to, it
 * keeps the `.first` card, because the panel naming that Firetower and the
 * way back out of it still have to be on the screen. Neither frame changes a
 * prop or a state of this component.
 */
import { Loader2 } from "lucide-react";
import { CodeBoxes } from "~/ui/SignInCode";
import { DIGITS, digits, minutes, type Door } from "~/signin";
import {
  ANOTHER_CODE,
  CHECK_YOUR_EMAIL,
  CODE_SENT,
  RUN_ANY_CODING_AGENT,
  SENDING,
  SIGN_IN,
  SIGN_IN_TO_FIRETOWER,
  USE_A_DIFFERENT_ADDRESS,
  weSentACodeTo,
} from "~/ui/signin-copy";
/* **The door's own seven words come from the onboarding's copy module, not
   from `signin-copy.ts`.** They are the first step of the flow, and
   `onboarding-copy.ts` is where that flow's strings live.

   It is also the only way to take them without rewording three screens that
   are nothing to do with this. `SIGN_IN_TO_FIRETOWER`, `RUN_ANY_CODING_AGENT`,
   `SEND_A_CODE`, `CHECK_YOUR_EMAIL`, `OR`, `TERMS` and `PRIVACY_POLICY` are
   drawn by `FirstSignIn.tsx` and `SignInCode.tsx` as well — the self-hosted
   invitation door and the code step — and every one of them is held
   character-for-character against `mobile/src/ui/signin-copy.ts` by
   `signin-copy-port.test.ts`. Editing them in place would reword the
   self-hoster's screens and the phone's, which is the regression this
   release is shaped around avoiding.

   What stays from `signin-copy.ts` is everything the prototype had no way to
   draw: the resend control, and `weSentACodeTo`, which names the address the
   code went to and how long it lasts. */
import {
  BY_CONTINUING,
  CONTINUE_WITH_GOOGLE,
  EMAIL_FIELD,
  EMAIL_PLACEHOLDER,
  EMAIL_ME_A_CODE,
  ENTER_THE_CODE,
  OR,
  PRIVACY_POLICY,
  SIGN_HEADING,
  SIGN_SUB,
  TERMS,
} from "~/ui/onboarding/onboarding-copy";

/**
 * Google's mark, as their brand guidelines require it: the four-colour G,
 * unmodified, beside the words *Continue with Google*.
 *
 * Inline rather than from `lucide-react`, which has no brand marks and
 * should not: a lucide glyph recoloured to look like this would be a
 * trademark we drew ourselves.
 */
function GoogleMark() {
  return (
    <svg width="16" height="16" viewBox="0 0 48 48" aria-hidden="true" className="shrink-0">
      <path
        fill="#4285F4"
        d="M45.1 24.5c0-1.6-.1-3.1-.4-4.5H24v8.5h11.8c-.5 2.7-2 5-4.4 6.6v5.5h7.1c4.1-3.8 6.6-9.4 6.6-16.1z"
      />
      <path
        fill="#34A853"
        d="M24 46c6 0 11-2 14.6-5.4l-7.1-5.5c-2 1.3-4.5 2.1-7.5 2.1-5.8 0-10.6-3.9-12.4-9.1H4.3v5.7C7.9 41 15.4 46 24 46z"
      />
      <path
        fill="#FBBC05"
        d="M11.6 28.1c-.4-1.3-.7-2.7-.7-4.1s.3-2.8.7-4.1v-5.7H4.3C2.8 17.1 2 20.4 2 24s.8 6.9 2.3 9.8l7.3-5.7z"
      />
      <path
        fill="#EA4335"
        d="M24 10.8c3.3 0 6.2 1.1 8.5 3.3l6.3-6.3C35 4.3 30 2 24 2 15.4 2 7.9 7 4.3 14.2l7.3 5.7c1.8-5.2 6.6-9.1 12.4-9.1z"
      />
    </svg>
  );
}

export function CloudDoor({
  door,
  email,
  onEmail,
  code,
  onCode,
  withGoogle,
  withACode,
  selling,
  onGoogle,
  onSend,
  onAnswer,
  onBack,
  busy,
  sending,
  sent,
}: {
  door: Door;
  email: string;
  onEmail: (v: string) => void;
  code: string;
  onCode: (v: string) => void;
  /**
   * Whether to draw the Google button.
   *
   * **Two conditions and the caller holds both**, because one of them is
   * not the server's. `/bootstrap` says whether the deployment offers
   * Google; whether *this client* can receive a browser redirect is a fact
   * about the shell, and an installed app cannot. See `Connect`'s `Who`.
   */
  withGoogle: boolean;
  /** Whether to draw the address field at all. */
  withACode: boolean;
  /**
   * **Whether this deployment is the product that is sold**, which decides
   * the two lines above the controls and nothing else.
   *
   * `/bootstrap`'s `billingUrl`, resolved by the caller — `Connect`'s `Who`
   * — so the card and the frame around it read one answer. The same seam
   * `Gate` mounts the onboarding behind and `canSignUp` forks on.
   *
   * **This component had no idea which deployment it was on**, and drew the
   * onboarding's words unconditionally. A self-hosted installation
   * configured for emailed codes answers `code` in `authModes` and null
   * here, so it got the cloud's own sentence — *a machine that stays awake
   * when your laptop doesn't* — where the build before this release said
   * *Run any coding agent, on your own servers*. Both pairs already
   * existed; what was missing was the question.
   */
  selling: boolean;
  onGoogle: () => void;
  onSend: () => void;
  /**
   * Answer the code.
   *
   * Takes the code rather than reading it off `code`, for `SecondStep`'s
   * reason: the eighth digit sends the request itself, and the state
   * holding it has not been written at the moment that happens.
   */
  onAnswer: (code?: string) => void;
  /** Back to the address. Clears the code with it. */
  onBack: () => void;
  busy: boolean;
  sending: boolean;
  /** Whether another code has just been asked for, for the resend control. */
  sent: boolean;
}) {
  if (door.at === "sent") {
    const ready = digits(code).length === DIGITS;
    return (
      <>
        {/* **The heading does not change when the code does.** The prototype
            keeps *Your coding agents, always on* over both states and adds
            the instruction on the second — the question *who are you* has
            not been answered yet, so a heading announcing a new step would
            be describing one that has not happened.

            **On a deployment that sells nothing, both lines are the ones
            that were here before this release.** `Check your email` over
            the address and the expiry is what a self-hoster signing in with
            a code has always seen, and it is still what they see. See
            `selling`. */}
        <h1 className="mt-6">{selling ? SIGN_HEADING : CHECK_YOUR_EMAIL}</h1>
        {selling && <p>{ENTER_THE_CODE}</p>}
        {/* **Kept, and the prototype has nothing like it.** A mock has no
            address to name and no code that expires. Both are facts somebody
            needs: which of their addresses it went to, and that waiting too
            long means asking for another. */}
        <p className="alt" data-testid="code-sent-to">
          {weSentACodeTo(door.email, minutes(door.expiresInSeconds))}
        </p>

        {/* Remounted when the attempt moves on, which is what puts the
            cursor back — `SignInCode`'s note has the whole of it. The key
            is the address and whatever was last said, because those are
            the two things that change when the field is emptied. */}
        <CodeBoxes
          key={`${door.email}:${door.said ?? ""}`}
          code={code}
          onCode={onCode}
          onFull={onAnswer}
          busy={busy}
        />

        {door.said && (
          <p className="mt-2.5 text-center text-meta text-brick" data-testid="code-said">
            {door.said}
          </p>
        )}

        {/* Still here with the code sending itself, for `SecondStep`'s
            reason: a form with no visible way to submit it is a screen you
            have to have been told about. */}
        <button
          disabled={busy || !ready}
          onClick={() => onAnswer()}
          data-testid="sign-in"
          className="btn primary go"
        >
          {busy ? <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} /> : SIGN_IN}
        </button>

        <button
          disabled={sending || busy}
          onClick={onSend}
          data-testid="another-code"
          className="alt block w-full hover:text-bone"
        >
          {sending ? SENDING : sent ? CODE_SENT : ANOTHER_CODE}
        </button>

        <button
          onClick={onBack}
          data-testid="different-address"
          className="alt block w-full hover:text-bone"
        >
          {USE_A_DIFFERENT_ADDRESS}
        </button>
      </>
    );
  }

  return (
    <>
      {/* **The two lines the whole door turns on, and the only thing on
          this screen that is about the deployment rather than the person.**
          The onboarding's where organisations are sold; the pair that
          shipped before this release where they are not. Neither is new
          copy — this restores the second rather than writing one. */}
      <h1 className="mt-6">{selling ? SIGN_HEADING : SIGN_IN_TO_FIRETOWER}</h1>
      <p>{selling ? SIGN_SUB : RUN_ANY_CODING_AGENT}</p>

      {withGoogle && (
        <button
          disabled={busy}
          onClick={onGoogle}
          data-testid="continue-with-google"
          className="btn plain go"
        >
          <GoogleMark />
          {CONTINUE_WITH_GOOGLE}
        </button>
      )}

      {/* **Only between two things.** A deployment standing one of the two
          ways draws one control, and a rule saying OR over nothing is the
          screen describing a choice it is not offering. */}
      {withGoogle && withACode && <div className="or">{OR}</div>}

      {withACode && (
        <>
          <label className="in" aria-label={EMAIL_FIELD}>
            <input
              autoFocus
              type="email"
              value={email}
              onChange={(e) => onEmail(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && email.trim() && onSend()}
              placeholder={EMAIL_PLACEHOLDER}
              aria-label={EMAIL_FIELD}
              spellCheck={false}
              autoCapitalize="off"
              autoCorrect="off"
              autoComplete="email"
              data-testid="email"
              className="bg-transparent placeholder:text-mute focus:outline-none"
            />
          </label>

          <button
            disabled={busy || sending || !email.trim()}
            onClick={onSend}
            data-testid="send-a-code"
            className="btn primary go"
          >
            {busy || sending ? (
              <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} />
            ) : (
              EMAIL_ME_A_CODE
            )}
          </button>
        </>
      )}

      {/* Everything the server said about the address, including a refusal
          carried back from a Google round trip that did not finish. */}
      {door.at === "door" && door.said && (
        <p className="mt-2.5 text-center text-meta text-brick" data-testid="door-said">
          {door.said}
        </p>
      )}

      {/* **Under the controls, not the code field**, because *continuing*
          is pressing one of the two above it and a notice on the second
          screen is after the fact. */}
      <p className="alt" data-testid="terms">
        {BY_CONTINUING} <a href="https://usefiretower.com/terms">{TERMS}</a> and{" "}
        <a href="https://usefiretower.com/privacy">{PRIVACY_POLICY}</a>.
      </p>
    </>
  );
}
