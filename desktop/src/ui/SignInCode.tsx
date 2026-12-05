/**
 * The second step of `password+code`, and the two states where it could not
 * start.
 *
 * Drawn by `Connect`'s `Who` in place of the password fields. It is a
 * function of the [`Door`] and nothing else — no state, no requests — so a
 * test can hand it the door a real server answer produced and assert what
 * ends up on screen. The screen is the thing this ticket is about; a test
 * that watched the request go and assumed the rest is the defect it is
 * guarding against.
 *
 * ## The words are mostly not this file's
 *
 * Every refusal on this path is the server's, shown as it arrived. See
 * `ui/signin-copy.ts` for why that is not merely tidiness.
 */
import { KeyRound, Loader2 } from "lucide-react";
import { Icon } from "~/components/ui";
import { minutes, type Door } from "~/signin";
import {
  ANOTHER_CODE,
  ANOTHER_CODE_SENT,
  BACK_TO_PASSWORD,
  CHECK_YOUR_EMAIL,
  CODE_FIELD,
  CODE_PLACEHOLDER,
  NO_ADDRESS_HERE,
  NOTHING_SENT,
  sentTo,
  SENDING,
  triesLeft,
} from "~/ui/signin-copy";

export function SecondStep({
  door,
  code,
  onCode,
  onAnswer,
  onAgain,
  onOnward,
  onPassword,
  busy,
  sending,
}: {
  door: Door;
  code: string;
  onCode: (v: string) => void;
  onAnswer: () => void;
  onAgain: () => void;
  /** Sign in on the password alone, which is what `no-address` promises. */
  onOnward: () => void;
  /**
   * Back to the password field.
   *
   * Not `onBack`, which on this card means the address question and is
   * counted by `connect-stages.test.ts`. Two different ways out of two
   * different questions.
   */
  onPassword: () => void;
  busy: boolean;
  sending: boolean;
}) {
  if (door.at === "no-address") {
    return (
      <>
        <h1 className="mt-6">{NO_ADDRESS_HERE}</h1>
        <p>{door.said}</p>
        <button disabled={busy} onClick={onOnward} className="btn primary go">
          {busy ? <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} /> : "Sign in"}
        </button>
      </>
    );
  }

  if (door.at === "cannot-send") {
    return (
      <>
        <h1 className="mt-6">{NOTHING_SENT}</h1>
        <p>{door.said}</p>
        <button disabled={sending} onClick={onAgain} className="btn primary go">
          {sending ? <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} /> : "Try again"}
        </button>
        <button onClick={onPassword} className="alt block w-full hover:text-bone">
          {BACK_TO_PASSWORD}
        </button>
      </>
    );
  }

  if (door.at !== "code") return null;

  /* The one thing on this screen that is not a refusal. A new code is good
     news and is drawn as such; everything else here went wrong. */
  const good = door.said === ANOTHER_CODE_SENT;
  const ready = code.trim().length > 0;

  return (
    <>
      <h1 className="mt-6">{CHECK_YOUR_EMAIL}</h1>
      <p>{sentTo(door.sentTo, minutes(door.expiresInSeconds))}</p>

      <label className="in">
        <Icon of={KeyRound} size={16} className="shrink-0 text-mute" />
        <input
          autoFocus
          value={code}
          onChange={(e) => onCode(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && ready && onAnswer()}
          placeholder={CODE_PLACEHOLDER}
          aria-label={CODE_FIELD}
          inputMode="numeric"
          /* So the system offers the code out of the message rather than
             making somebody switch applications to read it. */
          autoComplete="one-time-code"
          spellCheck={false}
          className="bg-transparent font-mono tracking-[0.18em] placeholder:font-sans placeholder:tracking-normal placeholder:text-mute focus:outline-none"
        />
      </label>

      {(door.said || door.left !== undefined) && (
        <p className={`mt-2.5 text-center text-meta ${good ? "text-dim" : "text-brick"}`}>
          {door.said}
          {door.left !== undefined && (
            /* The space is inside the text and not only in the margin: read
               aloud, `…that was sent.4 tries left` is one word. */
            <>
              {" "}
              <span className="text-mute">{triesLeft(door.left)}</span>
            </>
          )}
        </p>
      )}

      <button disabled={busy || !ready} onClick={onAnswer} className="btn primary go">
        {busy ? <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} /> : "Sign in"}
      </button>

      <button
        disabled={sending || busy}
        onClick={onAgain}
        className="btn plain mt-2 w-full justify-center"
      >
        {sending ? SENDING : ANOTHER_CODE}
      </button>

      <button onClick={onPassword} className="alt block w-full hover:text-bone">
        {BACK_TO_PASSWORD}
      </button>
    </>
  );
}
