/**
 * Current, new, again — the one password form in the app.
 *
 * Two screens draw it. The Account page, for somebody who knows their password
 * and wants another. And `ReplacePassword`, for somebody holding one that an
 * administrator chose — a temporary password, which the server will not let do
 * anything else until it is replaced. The form is the same; only what the first
 * field is called changes, and whether it has to be asked at all.
 *
 * **Drawn the way this app draws a form**, not the way the web site did:
 * `.form` of `.fld` labels over `.box` fields, as the profile editor and the
 * invite sheet have them. The button and its message are the Name row's in
 * Deployment: a plain `Button`, and an `aside1` that turns brick only for
 * something that failed.
 *
 * The length rule is the server's and so is its sentence: it is checked there,
 * and a second copy here would be a second number to keep in step. Only the
 * one thing the server cannot see is checked before asking — that the two new
 * ones agree.
 *
 * **The server answers a change with a fresh token and ends every other
 * session, this one included**, so the token is swapped before anything else
 * can be refused (`updateToken`).
 */
import { useState, type FormEvent } from "react";
import { Loader2, Lock } from "lucide-react";
import { useChangePassword } from "~/api/generated/auth/auth";
import { Button, Icon } from "~/components/ui";
import { why } from "~/data";
import { updateToken } from "~/servers";

/**
 * The temporary password somebody has just typed at the door, kept for the
 * screen that asks them to replace it — so it is not asked for twice in as many
 * seconds. In memory only, keyed by server, and dropped once it has been used.
 *
 * Read without being removed, because a render may run twice (`StrictMode`
 * does, on purpose) and the second must see what the first did.
 */
const held = new Map<string, string>();

export function holdTemporary(serverId: string, password: string) {
  held.set(serverId, password);
}

export function NewPassword({
  serverId,
  temporary = false,
  door = false,
  onChanged,
}: {
  serverId: string;
  /** A password somebody else chose, being replaced before anything else. */
  temporary?: boolean;
  /**
   * Drawn on a door — a `.first` card, as `Connect` draws sign-in — so the
   * submit is that screen's own action: the full-width primary `.go`, 12px
   * under the last field, a spinner while it waits, and the trouble centred
   * above it. On a page it stays the plain button beside its message.
   */
  door?: boolean;
  /** After the token has been swapped. */
  onChanged?: () => void;
}) {
  /* On the forced screen, the temporary password that was just accepted at
     the door, when there is one. The field comes back if the server refuses
     anything, which is the one moment it might be what needs changing. */
  const [known] = useState(() => (temporary ? held.get(serverId) : undefined));
  const [current, setCurrent] = useState(known ?? "");
  const [asking, setAsking] = useState(!known);
  const [next, setNext] = useState("");
  const [again, setAgain] = useState("");
  const [done, setDone] = useState(false);
  const [trouble, setTrouble] = useState<string | null>(null);
  /* The swap is the hook's own `onSuccess`, which runs before anything the
     caller passes to `mutate`: the old token is dead the moment the server
     answered, and every request until this runs is refused. */
  const change = useChangePassword({ mutation: { onSuccess: ({ token }) => updateToken(serverId, token) } });

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!current || !next || change.isPending) return;
    setDone(false);
    setTrouble(null);
    if (next !== again) return setTrouble("The two new passwords differ.");
    change.mutate(
      { data: { current, new: next } },
      {
        onSuccess: () => {
          held.delete(serverId);
          setCurrent("");
          setNext("");
          setAgain("");
          setDone(true);
          onChanged?.();
        },
        onError: (err) => {
          setTrouble(why(err));
          setAsking(true);
        },
      },
    );
  };

  const field = (label: string, value: string, set: (v: string) => void, autoComplete: string, placeholder: string) => (
    <label className="fld">
      <span>{label}</span>
      <span className="box tight">
        <input
          type="password"
          value={value}
          onChange={(e) => set(e.target.value)}
          autoComplete={autoComplete}
          placeholder={placeholder}
          spellCheck={false}
        />
      </span>
    </label>
  );

  const fields = (
    <>
      {asking &&
        (temporary
          ? field("Temporary password", current, setCurrent, "current-password", "The one you were given")
          : field("Current password", current, setCurrent, "current-password", "Your current password"))}
      {field("New password", next, setNext, "new-password", "At least 5 characters")}
      {field("New password, again", again, setAgain, "new-password", "The same again")}
    </>
  );
  const ready = !!current && !!next && !!again && !change.isPending;

  /* **The door's own fields and action, exactly as `Connect` draws sign-in**:
     `.in` with a lock in front of a bare input, the name in the placeholder,
     22px above the first, 10px between, and the full-width `.go` 12px under
     the last. Same sizes as the "Who are you here?" fields, because they are
     those fields. */
  if (door) {
    const doorField = (
      name: string,
      value: string,
      set: (v: string) => void,
      autoComplete: string,
      first: boolean,
    ) => (
      <label className={`in ${first ? "" : "!mt-2.5"}`}>
        <Icon of={Lock} size={16} className="shrink-0 text-mute" />
        <input
          type="password"
          value={value}
          onChange={(e) => set(e.target.value)}
          placeholder={name}
          aria-label={name}
          autoComplete={autoComplete}
          spellCheck={false}
          className="bg-transparent placeholder:text-mute focus:outline-none"
        />
      </label>
    );
    return (
      <form onSubmit={submit}>
        {asking &&
          doorField(temporary ? "Temporary password" : "Current password", current, setCurrent, "current-password", true)}
        {doorField("New password", next, setNext, "new-password", !asking)}
        {doorField("New password, again", again, setAgain, "new-password", false)}
        {trouble && (
          <p role="alert" className="mt-2.5 text-center text-meta text-brick">
            {trouble}
          </p>
        )}
        <button type="submit" disabled={!ready} className="btn primary go">
          {change.isPending ? (
            <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} />
          ) : temporary ? (
            "Choose this password"
          ) : (
            "Change password"
          )}
        </button>
      </form>
    );
  }

  return (
    <form onSubmit={submit} className="form mt-[11px]">
      {fields}
      <div className="flex flex-wrap items-center gap-3">
        <Button type="submit" disabled={!current || !next || !again || change.isPending}>
          {change.isPending ? "Changing…" : temporary ? "Choose this password" : "Change password"}
        </Button>
        {trouble ? (
          <span role="alert" className="aside1 !text-brick">{trouble}</span>
        ) : (
          done && !temporary && <span className="aside1">Password changed.</span>
        )}
      </div>
    </form>
  );
}
