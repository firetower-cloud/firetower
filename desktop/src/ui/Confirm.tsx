/**
 * Asking before something is undone.
 *
 * The app's own dialog rather than the browser's `confirm()`: a webview has
 * no browser chrome to put a system sheet in, and a question nobody can see
 * is answered "no". Asked as a promise — `if (!(await confirm({…}))) return;`
 * — so the code that asks reads like the sentence it puts on screen.
 *
 * `prompt` is the same dialog with a field in it, for the one question that
 * wants an answer rather than a yes: a new name.
 */
import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { overlay } from "~/ui/overlay";

type Ask = {
  title: string;
  body?: ReactNode;
  /** The verb on the button: "End workspace", "Disconnect", "Remove". */
  action: string;
  cancel?: string;
  /** Destructive reads in brick; anything else in bone. */
  tone?: "danger" | "plain";
  /**
   * The name a contract knows this question by.
   *
   * The dialog wears it and the button that goes through with it wears
   * `<testId>-go`, which is the pair a design contract names. Same reason
   * `config/bits.tsx`'s `Blank` takes one: an id is worth more on the element
   * it describes than on a wrapper added to hold it.
   */
  testId?: string;
};
type Question = Ask & {
  field?: {
    placeholder?: string;
    initial?: string;
    /**
     * The exact text that unlocks the action.
     *
     * **For the one question where a yes is too cheap.** Destroying a
     * rented machine takes its disk with it and nothing on it is
     * recoverable — no snapshot, no console, no undo — so the gate is
     * typing its name, which is what GitHub and Stripe ask for before the
     * same class of thing. A pointer cannot do it by accident and a muscle
     * memory cannot do it at all.
     *
     * Absent on an ordinary prompt, where any non-empty answer will do.
     */
    mustMatch?: string;
  };
};

type Pending = Question & { resolve: (answer: string | boolean | null) => void };

const Ctx = createContext<{ ask: (q: Question) => Promise<string | boolean | null> } | null>(null);

export function ConfirmProvider({ children }: { children: ReactNode }) {
  const [pending, setPending] = useState<Pending | null>(null);
  const ask = useCallback((q: Question) => new Promise<string | boolean | null>((resolve) => setPending({ ...q, resolve })), []);
  const settle = (answer: string | boolean | null) => {
    pending?.resolve(answer);
    setPending(null);
  };
  return (
    <Ctx.Provider value={{ ask }}>
      {children}
      {pending && <Dialog q={pending} onSettle={settle} />}
    </Ctx.Provider>
  );
}

/** Yes or no. */
export function useConfirm() {
  const ctx = useContext(Ctx);
  return useCallback(async (q: Ask) => (ctx ? (await ctx.ask(q)) === true : false), [ctx]);
}

/** A line of text, or nothing. */
export function usePrompt() {
  const ctx = useContext(Ctx);
  return useCallback(
    async (q: Ask & { placeholder?: string; initial?: string }) => {
      if (!ctx) return null;
      const answer = await ctx.ask({ ...q, field: { placeholder: q.placeholder, initial: q.initial } });
      return typeof answer === "string" ? answer : null;
    },
    [ctx],
  );
}

/**
 * Yes, but only once they have typed the thing's name.
 *
 * **For an action with no way back.** It is `useConfirm` with the button
 * dead until the field matches exactly — the shape GitHub and Stripe use
 * before deleting a repository or an account, and the reason is the same:
 * the cost of being wrong is unbounded and a yes is one pointer movement.
 */
export function useConfirmByName() {
  const ctx = useContext(Ctx);
  return useCallback(
    async (q: Ask & { name: string; placeholder?: string }) => {
      if (!ctx) return false;
      const answer = await ctx.ask({
        ...q,
        /* The instruction lives in the field rather than in a sentence above
           it: a line telling somebody to type a name, directly above the box
           to type it in, narrates the control beside it and costs the dialog
           a row. */
        field: { placeholder: q.placeholder ?? q.name, mustMatch: q.name },
      });
      return answer === q.name;
    },
    [ctx],
  );
}

function Dialog({ q, onSettle }: { q: Pending; onSettle: (answer: string | boolean | null) => void }) {
  const [value, setValue] = useState(q.field?.initial ?? "");
  const go = useRef<HTMLButtonElement>(null);
  /* **A name that has to match, matches exactly.** Trimmed, because a
     trailing space from a paste is not a different answer — but not
     case-folded: two machines called `build` and `Build` are two machines,
     and the whole point of this gate is that the right one is named. */
  const unlocked = q.field?.mustMatch === undefined || value.trim() === q.field.mustMatch;
  const yes = () => {
    if (!unlocked) return;
    onSettle(q.field ? value.trim() || null : true);
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onSettle(q.field ? null : false);
      if (e.key === "Enter" && !q.field) yes();
    };
    window.addEventListener("keydown", onKey);
    if (!q.field) go.current?.focus();
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  /* **On the body, and above everything that could have asked.** The dialog
     was `z-[60]` inside `#root` and every sheet is `z-[60]` portalled to the
     body, so at equal `z-index` paint order fell back to document order — the
     portal is a later child than `#root`, and the sheet won. Pressing *Move
     it* in the sharing sheet raised a question that painted underneath it,
     and the move could not be completed at all.

     Both halves are needed and neither is the other's spare. `ask` is the top
     of the scale in `styles.css`, which settles it against a menu at `pop`
     and the reading room at `room` as well as against a sheet. The portal is
     what keeps that true: a `z-index` on any ancestor opens a stacking
     context a child cannot leave however large its own is, and this is asked
     from inside whatever is on top. See `~/ui/overlay`. */
  return overlay(
    <div className="fixed inset-0 z-(--z-ask) grid place-items-start justify-center bg-scrim pt-[18vh] backdrop-blur-[2px]" onMouseDown={() => onSettle(q.field ? null : false)}>
      <div onMouseDown={(e) => e.stopPropagation()} role="dialog" aria-modal data-testid={q.testId} className="dlg">
        <div>
          <h2>{q.title}</h2>
          {q.body && <div className="say">{q.body}</div>}
          {q.field && (
            <input
              autoFocus
              value={value}
              onChange={(e) => setValue(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && yes()}
              autoCapitalize="off"
              autoCorrect="off"
              spellCheck={false}
              placeholder={q.field.placeholder}
              className="mt-4 h-11 w-full rounded-xl bg-ground px-4 text-ui text-bone placeholder:text-mute focus:outline-none focus:ring-[1.5px] focus:ring-bone focus:ring-inset"
            />
          )}
        </div>
        {/* On the same ground as the words. A tinted strip under the buttons
            is a second surface and a rule, for a box with four lines in it. */}
        <div className="dlgfoot">
          <button onClick={() => onSettle(q.field ? null : false)} className="btn quiet">{q.cancel ?? "Cancel"}</button>
          <button ref={go} onClick={yes} disabled={(!!q.field && !value.trim()) || !unlocked} data-testid={q.testId && `${q.testId}-go`} className={`btn ${q.tone === "danger" ? "harm" : "primary"} disabled:opacity-50`}>
            {q.action}
          </button>
        </div>
      </div>
    </div>,
  );
}
