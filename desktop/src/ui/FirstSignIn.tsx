/**
 * Setting up an account that has never had a password: an address, a code,
 * and a password of your own.
 *
 * `code+password`, drawn by `Connect`'s `Who` in place of the password
 * fields. Three states, one per step, and like `SignInCode` it is a function
 * of the [`Door`] and nothing else — no requests, no state of its own — so a
 * test can hand it a door the real sequencer produced and read what ends up
 * on screen.
 *
 * ## The code field is `SignInCode`'s, not a second one
 *
 * [`CodeBoxes`] is imported rather than reimplemented. Eight boxes,
 * paste-per-character, backspace stepping back, ⌘⌫ clearing the lot, one tab
 * stop, autofill asked for on every box, and the eighth digit sending
 * itself — all of that was argued and tested once, in that file, and a
 * second copy would be a second set of those decisions to keep in step.
 * What differs between the two paths is the heading above the field and what
 * the answer is worth, which is this file.
 *
 * ## What this screen does not have, and why
 *
 * **No *tries left* counter.** `password+code` draws one because the server
 * tells it apart: *that isn't the code* leaves you on the form with a guess
 * spent, and three other sentences end the attempt. The first-sign-in path
 * answers all four with one sentence on purpose — anything else would say
 * whether the address is one this Firetower knows — so there is no count to
 * draw and nothing to draw it from.
 *
 * **No masked address under the code field, and the address in the sentence
 * instead.** `password+code` shows `k•••@gmail.com` because the person got
 * there with a username and may not know which address is on the account.
 * Here they typed it themselves, so there is nothing to mask — this file used
 * to conclude *one screen ago* from that and draw nothing, which was right
 * about the masking and wrong about the showing. One screen ago is off
 * screen, and a typo is the likeliest reason nothing arrived. So the address
 * is in `codeMaybeSent`'s own sentence rather than in a line of its own: it
 * is the subject of what that sentence is promising.
 *
 * **No promise that a code was sent** — on the invitation path. See
 * `codeMaybeSent`. A signup made the account a moment ago, so that path says
 * the plain sentence; `door.viaSignup` is what chooses, and `codeSentTo` has
 * the argument.
 *
 * ## Signing up draws the same first screen, and it is now the same state
 *
 * `signup-address` and `first-address` were two states drawn by one branch,
 * telling each other apart by one sentence and two `data-testid`s. They are
 * one state — see `setUpAnAccount` in `signin.ts` — so the branch has one
 * set of ids, `setup-email` and `setup-send`, which is what the approved
 * drawing names them.
 *
 * The sentence went with the second state. It said *the address you were
 * invited at* on one screen and *Firetower sends a code to this address* on
 * the other; the first is false for a stranger and the merged screen cannot
 * know which it has, and the second sat between a field labelled *Email
 * address* and a button that says *Send a code*.
 */
import { Loader2 } from "lucide-react";
import { DIGITS, digits, minutes, type Door } from "~/signin";
import { CodeBoxes } from "~/ui/SignInCode";
import {
  AT_LEAST,
  BACK_TO_SIGN_IN,
  CHECK_YOUR_EMAIL,
  CHOOSE_THIS_PASSWORD,
  CHOOSE_YOUR_PASSWORD,
  CONFIRM_THIS_ADDRESS,
  EMAIL_FIELD,
  PASSWORD_AGAIN,
  PASSWORD_FIELD,
  SEND_A_CODE,
  SET_UP_YOUR_ACCOUNT,
  THE_SAME_AGAIN,
  ANOTHER_CODE,
  SENDING,
  codeMaybeSent,
  codeSentTo,
} from "~/ui/signin-copy";

export function FirstStep({
  door,
  email,
  onEmail,
  code,
  onCode,
  password,
  onPassword,
  again,
  onAgainTyped,
  onSend,
  onAnswer,
  onChoose,
  onBack,
  busy,
  sending,
}: {
  door: Door;
  email: string;
  onEmail: (v: string) => void;
  code: string;
  onCode: (v: string) => void;
  password: string;
  onPassword: (v: string) => void;
  /** The second password field, which the server never sees. */
  again: string;
  onAgainTyped: (v: string) => void;
  /** Ask for a code, and ask again from the code screen. */
  onSend: () => void;
  /**
   * Answer the code.
   *
   * Takes the code rather than reading it off `code` above, for
   * `SecondStep`'s reason: the eighth digit sends the request itself, and at
   * that moment the state holding it has not been written yet.
   */
  onAnswer: (code?: string) => void;
  onChoose: () => void;
  /** Back to the password form, which is where this was entered from. */
  onBack: () => void;
  busy: boolean;
  sending: boolean;
}) {
  if (door.at === "first-address") {
    /* **One screen for both ways in**, because they were always the same
       three controls asking the same thing, and which of the two requests
       the button makes is a fact about the deployment. The heading names the
       act and the field names the thing; the sentence that used to sit
       between them is deleted. */
    return (
      <>
        <h1 className="mt-6">{SET_UP_YOUR_ACCOUNT}</h1>

        <label className="in">
          <input
            autoFocus
            type="email"
            value={email}
            onChange={(e) => onEmail(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && email.trim() && onSend()}
            placeholder={EMAIL_FIELD}
            aria-label={EMAIL_FIELD}
            data-testid="setup-email"
            spellCheck={false}
            autoCapitalize="off"
            autoComplete="email"
            className="bg-transparent placeholder:text-mute focus:outline-none"
          />
        </label>

        {door.said && <p className="mt-2.5 text-center text-meta text-brick">{door.said}</p>}

        <button
          disabled={busy || !email.trim()}
          onClick={onSend}
          className="btn primary go"
          data-testid="setup-send"
        >
          {busy ? <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} /> : SEND_A_CODE}
        </button>

        <button onClick={onBack} className="alt block w-full hover:text-bone">
          {BACK_TO_SIGN_IN}
        </button>
      </>
    );
  }

  if (door.at === "first-code") {
    const ready = digits(code).length === DIGITS;
    return (
      <>
        <h1 className="mt-6">{CHECK_YOUR_EMAIL}</h1>
        {/* **The one sentence that differs between the two paths**, and
            neither of them claims a code was sent: a signup at an address
            that already has a password gets no mail, so *a code genuinely
            goes* was never true here. What differs is what each path must
            not say — an invitation must not say which addresses it knows.
            See `codeSentTo`. */}
        <p>
          {(door.viaSignup ? codeSentTo : codeMaybeSent)(
            door.email,
            minutes(door.expiresInSeconds),
          )}
        </p>

        {/* Remounted when the attempt moves on, which is what puts the
            cursor back in the first box. `SecondStep` keys on the challenge
            and the guesses spent; there is neither here, so it is the
            sentence under the field that changes when a code is refused. */}
        <CodeBoxes
          key={`${door.email}:${door.said ?? ""}`}
          code={code}
          onCode={onCode}
          onFull={onAnswer}
          busy={busy}
        />

        {door.said && <p className="mt-2.5 text-center text-meta text-brick">{door.said}</p>}

        <button
          disabled={busy || !ready}
          onClick={() => onAnswer()}
          className="btn primary go"
          data-testid="first-answer"
        >
          {busy ? (
            <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} />
          ) : (
            CONFIRM_THIS_ADDRESS
          )}
        </button>

        <button
          disabled={sending || busy}
          onClick={onSend}
          className="btn plain mt-2 w-full justify-center"
        >
          {sending ? SENDING : ANOTHER_CODE}
        </button>

        <button onClick={onBack} className="alt block w-full hover:text-bone">
          {BACK_TO_SIGN_IN}
        </button>
      </>
    );
  }

  if (door.at !== "first-password") return null;

  const ready = password.length > 0 && again.length > 0;
  return (
    <>
      <h1 className="mt-6">{CHOOSE_YOUR_PASSWORD}</h1>

      <label className="in !mt-4">
        <input
          autoFocus
          type="password"
          value={password}
          onChange={(e) => onPassword(e.target.value)}
          placeholder={AT_LEAST}
          aria-label={PASSWORD_FIELD}
          data-testid="first-password"
          autoComplete="new-password"
          className="bg-transparent placeholder:text-mute focus:outline-none"
        />
      </label>
      <label className="in !mt-2.5">
        <input
          type="password"
          value={again}
          onChange={(e) => onAgainTyped(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && ready && onChoose()}
          placeholder={THE_SAME_AGAIN}
          aria-label={PASSWORD_AGAIN}
          data-testid="first-password-again"
          autoComplete="new-password"
          className="bg-transparent placeholder:text-mute focus:outline-none"
        />
      </label>

      {door.said && <p className="mt-2.5 text-center text-meta text-brick">{door.said}</p>}

      <button
        disabled={busy || !ready}
        onClick={onChoose}
        className="btn primary go"
        data-testid="first-choose"
      >
        {busy ? (
          <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} />
        ) : (
          CHOOSE_THIS_PASSWORD
        )}
      </button>
    </>
  );
}
