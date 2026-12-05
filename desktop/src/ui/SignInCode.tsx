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
 *
 * ## Nothing in here holds a hook
 *
 * Both components below are plain functions of their arguments, and that is
 * load-bearing rather than incidental. `ui/` has no DOM under test — the
 * suite renders to a string — so the only way to press a control or paste
 * into a field is to call the component and walk what it returns. A
 * `useState` anywhere in here would make every one of those cases impossible
 * to write, and the ones about [`CodeBoxes`] are the ones this ticket is
 * for. What would have needed state is done without it: the focused box is
 * `:focus` in the sheet, and moving focus reads the boxes off the event's own
 * element.
 */
import { Loader2 } from "lucide-react";
import { DIGITS, digits, minutes, type Door } from "~/signin";
import {
  ANOTHER_CODE,
  ANOTHER_CODE_SENT,
  BACK_TO_PASSWORD,
  CHECK_YOUR_EMAIL,
  CODE_FIELD,
  codeBox,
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
  /**
   * Answer the code.
   *
   * **Takes the code rather than reading it off `code` above**, because the
   * eighth digit sends the request itself and the state holding it has not
   * been written yet at the moment that happens. `Who` defaults the argument
   * to what it is holding, so the button below can still call it with
   * nothing.
   */
  onAnswer: (code?: string) => void;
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
  const ready = digits(code).length === DIGITS;

  return (
    <>
      <h1 className="mt-6">{CHECK_YOUR_EMAIL}</h1>
      <p>{sentTo(door.sentTo, minutes(door.expiresInSeconds))}</p>

      {/* **Remounted when the attempt moves on, which is what puts the
          cursor back.** `autoFocus` is honoured once, at mount, so a field
          that stayed mounted through a wrong code would clear itself and
          leave the caret in the eighth box. The key changes when the
          challenge is replaced or a guess is spent — both of which empty the
          field — and the fresh mount focuses the first box again. */}
      <CodeBoxes
        key={`${door.challenge}:${door.left ?? ""}`}
        code={code}
        onCode={onCode}
        onFull={onAnswer}
        busy={busy}
      />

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

      {/* **Still here, with the code sending itself.** Somebody who pasted
          with a key chord the page never saw, or whose eighth digit landed
          while the last request was in flight, needs a thing to press — and
          a form with no visible way to submit it is a screen you have to
          have been told about. */}
      <button disabled={busy || !ready} onClick={() => onAnswer()} className="btn primary go">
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

/**
 * Eight boxes, one per digit, holding one value between them.
 *
 * ## Why eight controls rather than one wearing a costume
 *
 * The other way to draw this is one real field with eight boxes painted
 * behind it, its text and its caret transparent. That buys native paste,
 * native select-all and one control for a screen reader, and it was the
 * first plan here. What it cannot buy is the rest of what this field has to
 * do: *backspace at an empty box steps back and clears it*, *the arrows move
 * between boxes* and *the cursor is in the third box* are all statements
 * about a box, and a field whose caret position is a number nobody can see
 * has to invent every one of them from `selectionStart` anyway — and then be
 * wrong about it the moment somebody clicks into the middle.
 *
 * So there are eight, and the three things that bought are given back
 * deliberately rather than lost:
 *
 * - **Paste** is distributed by hand, from the first box, through
 *   [`digits`]. `sign-in-code.test.tsx` asserts the markup box by box.
 * - **Autofill** is asked for on *every* box rather than on one, which is
 *   the configuration both known browser behaviours work from. See the
 *   `autoComplete` below; the browser rendering of this bundle is the
 *   primary surface, so this is the half that had to fall its way.
 * - **Clearing the lot** is ⌘⌫, the chord that clears a line everywhere
 *   else, because ⌘A can only ever select the box it is pressed in.
 *
 * ## It is still one value to a screen reader
 *
 * Three things together, because the labels alone are not enough:
 *
 * - A **group with a name**, [`CODE_FIELD`] — the shape `RailPanel`'s
 *   `.seg2` already uses for a set of controls that answer one question.
 * - Each box **says which digit it is**. Eight controls all called *edit* is
 *   the thing this avoids: there would be no way to hear where you are.
 * - **One tab stop.** The other seven boxes are out of the tab order, so the
 *   field is entered once and left once, the way a field is.
 *
 * It is still eight controls, and somebody arrowing through them hears eight
 * names. That is the honest cost of drawing a code as eight boxes; what is
 * avoided is the version of it that is unusable.
 *
 * ## What a paste does
 *
 * **It fills from the first box, whichever box it was dropped into.** A paste
 * here is the code — nobody copies three digits of one — so it is taken as
 * the whole value rather than as an insertion at a position. [`digits`]
 * strips everything that is not a digit first, so `1234 5678`, a trailing
 * newline and the whole sentence the code was sitting in all arrive as the
 * same eight characters.
 *
 * ## What a full field does
 *
 * **Sends it.** Eight digits is the whole of the answer and there is nothing
 * left to decide, so pressing a button afterwards is a step the product can
 * take for you. It fires on the change that completes the code and on no
 * other, so seven digits send nothing and the eighth sends once.
 */
export function CodeBoxes({
  code,
  onCode,
  onFull,
  busy,
}: {
  code: string;
  onCode: (v: string) => void;
  /** The eighth digit has landed, and here is the whole of it. */
  onFull: (code: string) => void;
  busy: boolean;
}) {
  /* One slot per box. A space is a box nobody has filled, which is a state
     this field can be in: clear the fourth box of a full code and the four
     after it are still what they were. `digits` reads straight past them, so
     a field with a hole in it is simply not complete. */
  const slots = code.padEnd(DIGITS, " ").slice(0, DIGITS).split("");

  /** The field with `typed` written into it from `at` onwards. */
  const written = (at: number, typed: string) => {
    const next = [...slots];
    for (let i = 0; i < typed.length && at + i < DIGITS; i++) next[at + i] = typed[i];
    return next.join("").trimEnd();
  };

  /** Write it, and send the code if that was the eighth digit. */
  const put = (at: number, typed: string) => {
    const next = written(at, typed);
    onCode(next);
    if (digits(next).length === DIGITS) onFull(digits(next));
  };

  /**
   * The box the field hands focus to: the first empty one, or the first box
   * where there is no empty one left.
   *
   * It is both where the cursor opens and the field's **one tab stop**. Eight
   * inputs is eight tab stops by default, and tabbing eight times through one
   * value is the cost of drawing it as eight boxes — so the other seven are
   * taken out of the tab order and reached by typing, by the arrows and by
   * the pointer, which is how a roving tab stop works everywhere else.
   */
  const cursor = Math.max(0, slots.findIndex((c) => c === " "));

  return (
    <div className="code" role="group" aria-label={CODE_FIELD} data-testid="code">
      {slots.map((held, at) => (
        <input
          key={at}
          autoFocus={at === cursor}
          tabIndex={at === cursor ? 0 : -1}
          value={held.trim()}
          onChange={(e) => {
            const typed = digits(e.target.value);
            /* **More than one is not a mistake.** Safari's own one-time-code
               autofill puts the whole code into the box it was offered on,
               and so does a paste a browser routes through `change`. Spread
               it rather than keeping the first digit and dropping seven. */
            if (typed) {
              put(at, typed);
              step(e.currentTarget, at + typed.length);
            } else if (!e.target.value) {
              /* Emptied — cut, or a letter typed over a selection of one.
                 A key that is not a digit and took nothing with it writes
                 nothing and must not clear the digit already there. */
              onCode(written(at, " "));
            }
          }}
          onPaste={(e) => {
            const typed = digits(e.clipboardData.getData("text"));
            if (!typed) return;
            e.preventDefault();
            put(0, typed);
            step(e.currentTarget, typed.length);
          }}
          onKeyDown={(e) => {
            if (e.key === "Backspace" && (e.metaKey || e.ctrlKey)) {
              /* **Clear the lot.** ⌘⌫ deletes to the start of a line in
                 every text field on this platform, and eight boxes that are
                 one value have no other way to be emptied in one go: ⌘A
                 selects the box it is pressed in and nothing more. */
              e.preventDefault();
              onCode("");
              step(e.currentTarget, 0);
            } else if (e.key === "Backspace") {
              e.preventDefault();
              /* A box with something in it empties. An empty one takes the
                 box before it with it, which is the only way back out of a
                 field you have filled by typing forwards. */
              const from = held.trim() ? at : at - 1;
              if (from < 0) return;
              onCode(written(from, " "));
              step(e.currentTarget, from);
            } else if (e.key === "Delete") {
              e.preventDefault();
              onCode(written(at, " "));
            } else if (e.key === "ArrowLeft") {
              e.preventDefault();
              step(e.currentTarget, at - 1);
            } else if (e.key === "ArrowRight") {
              e.preventDefault();
              step(e.currentTarget, at + 1);
            } else if (e.key === "Enter" && digits(code).length === DIGITS) {
              onFull(digits(code));
            }
          }}
          /* So what is already there is replaced by the next thing typed,
             rather than fighting it for the one character the box holds. On
             the click as well as on the focus: clicking a box that already
             has focus moves the caret and does not focus it again, and a
             caret beside a digit is how a box comes to hold two. */
          onFocus={(e) => e.currentTarget.select()}
          onClick={(e) => e.currentTarget.select()}
          disabled={busy}
          aria-label={codeBox(at + 1, DIGITS)}
          inputMode="numeric"
          /* **On every box, which is deliberate and was the other way
             round first.** The two browser behaviours that exist both work
             from here and only one of them works from the hint on a single
             box: WebKit recognises a *run* of `one-time-code` fields and
             fills them a character each, and a browser that fills one field
             with the whole code hands it to `onChange`, which spreads it.
             Putting `off` on seven of them would switch the first of those
             off to avoid a suggestion appearing more than once, and the
             browser rendering of this bundle is the primary surface — a code
             somebody has to retype because the suggestion never came is the
             more expensive of the two. */
          autoComplete="one-time-code"
          spellCheck={false}
          data-at={at}
          className="box"
        />
      ))}
    </div>
  );
}

/**
 * Put the cursor in box `to`, counted from the one an event came from.
 *
 * **The boxes are found through the DOM rather than held in refs**, which is
 * what keeps [`CodeBoxes`] a plain function — see the note at the top of this
 * file. Everything here is optional: called with an element that has no
 * document under it, as the suite does, it finds nothing and does nothing.
 */
function step(from: EventTarget & HTMLInputElement, to: number) {
  const all = Array.from(from.parentElement?.querySelectorAll("input") ?? []);
  const box = all[Math.min(Math.max(to, 0), all.length - 1)];
  box?.focus();
  box?.select();
}
