/**
 * Adding somebody, and the password that is handed over once.
 *
 * Two sheets rather than one, because they are two moments: the first asks
 * three questions, and the second exists only to carry something out of the
 * screen before it is gone. They are in one file because the second is
 * **always** reached from the first or from a reset, and splitting them would
 * put the whole of "a password is said once" in two places.
 *
 * ## Shown once, because the server keeps only a hash
 *
 * `create_user` and `reset_user_password` both answer with a plaintext password
 * and neither will answer with it again — there is nothing to ask. A screen
 * that treats that casually produces an account nobody can get into, so the
 * password is a field rather than a sentence: masked, revealable, and copyable
 * without being selected by hand.
 *
 * ### There are two routes to the clipboard, and the second one is the real one
 *
 * **`navigator.clipboard` is undefined on a non-secure origin**, and a
 * self-hoster reaching a bare address over plain http is an ordinary
 * deployment for this product — so the modern API is simply not there for a
 * large share of installations. `write()` falls through to a selection and
 * `document.execCommand("copy")`, which was driven on a real non-secure origin
 * rather than reasoned about: the clipboard genuinely receives the password,
 * `execCommand` reports it, and the button says *Copied* truthfully. With both
 * routes dead the button does **not** flash *Copied* and the line underneath
 * says so, which is the behaviour that matters — a silent success here loses
 * an account.
 *
 * **The mask is not selectable, and that is the part that was wrong.** Both
 * spans carried `select-all`, so dragging across the field while it was masked
 * put sixteen bullet characters on the clipboard with nothing to say they were
 * not a password — and the failure sentence told you to do exactly that. A
 * hand-selection can now only ever pick up the real thing, and a copy that
 * fails **reveals the password on its way to saying so**, because advice to
 * select something by hand is worth nothing against a row of dots.
 *
 * The message underneath is what somebody actually needs — a note to paste to a
 * colleague. **The password is hidden in the note on screen and whole on the
 * clipboard**, so reading over somebody's shoulder gets nothing while the paste
 * still works.
 *
 * It sends them to the Firetower itself rather than to a download. Signing in
 * is where the apps are offered, so that is one link instead of two, and the
 * order is the one that works.
 *
 * ## It spends a seat, so it offers one
 *
 * **Adding somebody directly and inviting them are the same act with the
 * same cost**: both end in a membership and both spend a seat. So where none
 * is free this sheet sells one rather than refusing — the cost on screen
 * above the form, before anybody types, because sending somebody to a
 * billing page to do arithmetic before a colleague can start work is
 * friction in the wrong place. `config/seat-offer.tsx` is that offer,
 * written once and drawn by both doors so neither can come to say something
 * different about one seat.
 *
 * **The gate is elsewhere and is untouched.** `accounts::create_user` takes
 * the same `Allowance` and calls the same `billing::seats::take` inside the
 * transaction that writes the membership, and it still answers
 * `seats::copy::NO_SEAT_FREE` for a seat that genuinely cannot be sold. What
 * is here is the screen that stops somebody meeting that refusal.
 *
 * **A deployment that sells no organisations sees none of it.** There is no
 * subscription to read, so there is no strip, no money row and no changed
 * word on the submit.
 */
import { useState } from "react";
import { Check, Clipboard, Eye, EyeOff, X } from "lucide-react";
import { IconButton, Segmented } from "~/components/ui";
import { write } from "~/components/ui/Copy";
import { useCreateUser } from "~/api/generated/organization/organization";
import { useSetupState } from "~/api/generated/setup/setup";
import { why } from "~/data";
import { ROLES } from "~/ui/config/organisation";
import * as billing from "~/ui/config/billing-copy";
import { SeatStrip } from "~/ui/config/SeatTiles";
import { SeatCost, titleOf, useSeatOffer } from "~/ui/config/seat-offer";

/** A password said once, and who it is for. */
export type Handed = {
  username: string;
  password: string;
  /** A new account, or a reset. The two are the same screen and not the same
   *  sentence: one says somebody is in, the other says their old one stopped. */
  fresh: boolean;
};

export function AddPerson({
  onClose,
  onAdded,
}: {
  onClose: () => void;
  onAdded: (handed: Handed) => void;
}) {
  const create = useCreateUser();
  const [username, setUsername] = useState("");
  const [email, setEmail] = useState("");
  const [role, setRole] = useState("member");
  const ready = username.trim() !== "" && email.trim() !== "";

  /* **This door spends a seat too**, so it offers one where none is free
     rather than refusing — the same act with the same cost as inviting, and
     the same offer from the same place. On a Firetower that sells no
     organisations the hook answers with no plan and nothing below changes.

     The server still refuses: `accounts::create_user` takes the same
     `Allowance` and calls the same `billing::seats::take` inside the
     transaction that writes the membership. This is what stops somebody
     meeting that refusal. */
  const offer = useSeatOffer();
  /** Either leg in flight. One press, two acts, one word for both. */
  const pending = create.isPending || offer.buying;

  /* The refusals are the server's and they are specific: *there is already a
     user called ana*, *ana@acme.com is already somebody's here*. Both are
     shown as the sentence the server wrote rather than reduced to "that did
     not work" — the whole value of the message is which of the two it is. */
  const add = () =>
    create.mutate(
      { data: { username: username.trim(), email: email.trim(), role } },
      { onSuccess: (made) => onAdded({ username: made.user.username, password: made.password, fresh: true }) },
    );

  const go = () => {
    if (!ready || pending || offer.quoting || !!offer.failed) return;
    /* **The seat first, then the account.** The only order that never
       leaves a membership holding a seat nobody paid for, and a no-op where
       no seat has to be bought. */
    offer.buyThen(add);
  };

  return (
    <Sheet label="Add a person" title="Add a person" says="The server makes them a password and shows it to you once." onClose={onClose}>
      <div className="dbody scroll-slim">
        <div className="form">
          {/* **First child of the form**, so the cost is read before the
              submit rather than under it — the invitation sheet's own
              arrangement, and for its reason. */}
          {offer.plan ? (
            <SeatStrip
              users={offer.users}
              invitations={offer.invitations}
              seats={offer.plan.seats}
              typed={email}
              adding={offer.adding}
            />
          ) : null}

          <SeatCost
            offer={offer}
            plan={offer.plan ? titleOf(offer.plan.plan) : ""}
            ids={{
              added: "add-person-seat-added",
              error: "add-person-seat-error",
              settling: "add-person-seat-settling",
              cost: "add-person-seat-cost",
            }}
          />

          <label className="fld">
            <span>Username</span>
            <span className="hint">What they sign in with. It cannot be changed later.</span>
            <span className="box mono">
              <input
                autoFocus
                value={username}
                onChange={(e) => setUsername(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && go()}
                placeholder="ana"
                spellCheck={false}
              />
            </span>
          </label>

          {/* Required from now on, and absent on the accounts that predate it.
              Nothing is invented for those: a placeholder cannot be told apart
              from a real address that bounces, which is the question that
              matters the first time anything is sent. */}
          <label className="fld">
            <span>Email</span>
            <span className="hint">Where we will write to them. One address, one account.</span>
            <span className="box">
              <input
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && go()}
                placeholder="ana@acme.com"
                spellCheck={false}
              />
            </span>
          </label>

          {/* **A segmented control, which is what two mutually exclusive things
              are.** The administration site drew two bordered cards with a
              radio dot and a paragraph in each, which is a lot of furniture for
              a choice between two words — and the reason to pick one is a
              sentence that only matters for whichever is chosen, so it reads
              underneath as a consequence rather than twice as a comparison. */}
          <div role="group" aria-label="Role" className="fld">
            <span>Role</span>
            <Segmented
              className="flex self-start"
              label="Role"
              value={role}
              onChange={setRole}
              options={ROLES.map((r) => [r.value, r.label] as const)}
            />
            <span className="hint">{ROLES.find((r) => r.value === role)?.says}</span>
          </div>

          {create.error ? <p className="bad">{why(create.error)}</p> : null}
        </div>
      </div>

      <div className="sh-foot">
        <button onClick={onClose} className="btn quiet ml-auto">
          Cancel
        </button>
        {/* **Five words when a seat has to be bought, and the shipped word
            otherwise.** `Add a seat and add` doubles the verb and reads as a
            typo, so the purchase takes `payFor`'s own `Pay for` — the words
            this feature already uses on the one other control that charges a
            card on press. The amount is on the line above; this says what
            happens. */}
        <button
          data-testid="add-person-submit"
          disabled={!ready || pending || offer.quoting || !!offer.failed}
          onClick={go}
          className="btn primary disabled:opacity-50"
        >
          {pending ? "Adding…" : offer.adding && !offer.bought ? billing.PAY_AND_ADD : "Add"}
        </button>
      </div>
    </Sheet>
  );
}

export function HandOver({ handed, onClose }: { handed: Handed; onClose: () => void }) {
  /* **The server's own answer, not this tab's address.** The interface and the
     control plane can be two names behind a proxy, so a sign-in link read off
     `window.location` is right only on the installation it happens to be
     served from. Asked for here rather than by the pane, so a member — who
     never reaches this sheet — never asks for it either. */
  const setup = useSetupState();
  const [shown, setShown] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  /* Flashes on the button that was pressed and goes away again, so pressing it
     twice looks like two things rather than one. */
  const [took, setTook] = useState<"password" | "note" | null>(null);

  const hidden = "•".repeat(16);
  const where = setup.data?.publicUrl ?? "";
  /* **The address line is dropped rather than left dangling.** `publicUrl` is
     required on the wire and always arrives from a real server, but the answer
     can still be in flight when this opens — and *Sign in at* with nothing
     after it is a line somebody pastes to a colleague who then cannot find the
     thing. The username and the password are the part that cannot be guessed;
     an address they are about to be told anyway is the part that can wait. */
  /* **It stopped promising a download.** The line used to end *"you can
     download the Mac or Windows app from the same page"*, and since the
     renderer took the control plane's root there is no such page: `/` is the
     application itself and carries nothing to download. The sentence survived
     the move because nothing reads an invite note, which is exactly how a
     message somebody pastes to a colleague came to send them looking for a
     button that is not there.

     Deleted rather than re-aimed. There is a downloads page still exported at
     `/index`, and nothing links to it on purpose — a product that no longer
     asks anybody to download anything should not open by asking. */
  const note = (password: string) =>
    `Hi ${handed.username}, you have an account on Firetower.\n\n` +
    (where ? `Sign in at ${where}\n` : "") +
    `Username: ${handed.username}\n` +
    `Password: ${password}  (you will be asked to change it)`;

  /* Through `write`, which the rest of the product already uses: it falls back
     to a selection when `navigator.clipboard` is missing or refuses — a
     self-hosted Firetower is often reached over plain http, where the modern
     API is simply `undefined` — and says so when neither works. */
  const put = (what: "password" | "note", text: string, confirm: string) => {
    void write(text).then((ok) => {
      if (ok) {
        setSaid(confirm);
        setTook(what);
        window.setTimeout(() => setTook((now) => (now === what ? null : now)), 1600);
        return;
      }
      /* Nothing reached the clipboard by either route, so the only way this
         password leaves the screen is somebody reading it — and it is still
         masked. Revealing it is the whole of the advice; the sentence alone
         would send them to select a row of dots. */
      setShown(true);
      setSaid("That didn’t copy. It is shown now — select it and copy by hand.");
    });
  };

  return (
    <Sheet
      label={`A password for ${handed.username}`}
      title={handed.fresh ? `${handed.username} is in` : `A new password for ${handed.username}`}
      says="This password is shown once. The server keeps no readable copy."
      /* **Named, and still reached from exactly two places.** `AddPerson`
         above and *Reset password* on a row. An invitation never opens this:
         `Invited.password` is always absent now, and `People` opens the panel
         on a password being *present* rather than on an outcome being named —
         which is why the title can go on saying *is in*. */
      testId="handover"
      onClose={onClose}
    >
      <div className="dbody scroll-slim">
        <div className="form">
          <div className="fld">
            <span>Temporary password</span>
            <div className="flex items-stretch gap-2">
              <span className="box mono min-w-0 flex-1" data-testid="handover-password">
                {/* **`select-all` on the password and `select-none` on the
                    mask.** The two used to share one span, so a drag across a
                    masked field quietly yielded sixteen bullets — the shape of
                    a password, on the clipboard, for an account whose real one
                    is never shown again. */}
                {shown ? (
                  <span className="truncate select-all">{handed.password}</span>
                ) : (
                  <span className="truncate select-none" aria-hidden>
                    {hidden}
                  </span>
                )}
              </span>
              {/* The two controls act on the same thing, so they sit together
                  and apart from it. */}
              <span className="flex shrink-0 items-center gap-0.5">
                <IconButton
                  of={shown ? EyeOff : Eye}
                  label={shown ? "Hide it" : "Show it"}
                  onClick={() => setShown((v) => !v)}
                />
                {/* **The button answers, not only the line underneath it.** A
                    tick two lines away from the thing you pressed is read by
                    nobody. */}
                <IconButton
                  of={took === "password" ? Check : Clipboard}
                  label={took === "password" ? "Copied" : "Copy the password"}
                  testId="handover-copy"
                  className={took === "password" ? "text-sage" : ""}
                  onClick={() => put("password", handed.password, "Password copied.")}
                />
              </span>
            </div>
            <span className="hint">
              {said ?? "They are asked to change it the first time they sign in."}
            </span>
          </div>

          <div className="fld">
            <span>Send them this</span>
            <pre
              data-testid="handover-note"
              className="scroll-slim max-h-44 overflow-y-auto rounded-xl border border-line bg-ground px-3 py-2.5 text-meta leading-relaxed whitespace-pre-wrap text-text"
            >
              {note(hidden)}
            </pre>
            <span className="hint">The password is hidden here and copied in full.</span>
          </div>
        </div>
      </div>

      <div className="sh-foot">
        <button
          onClick={() => put("note", note(handed.password), "Copied, with the password in it.")}
          className="btn plain"
        >
          {took === "note" ? "Copied" : "Copy instructions with password"}
        </button>
        <button data-testid="handover-done" onClick={onClose} className="btn primary ml-auto">
          Done
        </button>
      </div>
    </Sheet>
  );
}

/**
 * The sheet both of these are: a head, a scrolling body and a foot.
 *
 * The shape `config/AgentTeams.tsx`'s *New team* already is, written once here
 * because this file needs two of them. Not `.dlg` — that is `Confirm`'s, and it
 * is a question with a yes; these have fields in them and a body that scrolls.
 *
 * **Exported because a third sheet needs it.** `config/Invite.tsx` is the same
 * head, body and foot, and a second drawing of it would be the shape
 * `reuse.test.ts` was written about. Lifting it to `bits.tsx` was the
 * alternative and buys nothing: it is still one file's worth of sheet, and it
 * is still reached from here.
 */
export function Sheet({
  label,
  title,
  says,
  testId,
  onClose,
  children,
}: {
  label: string;
  title: string;
  says: string;
  /** The name a contract knows this sheet by. See `Blank`. */
  testId?: string;
  onClose: () => void;
  children: React.ReactNode;
}) {
  return (
    <div
      className="fixed inset-0 z-(--z-sheet) grid place-items-start justify-center bg-scrim pt-[10vh] backdrop-blur-[2px]"
      onMouseDown={onClose}
    >
      <div
        onMouseDown={(e) => e.stopPropagation()}
        role="dialog"
        aria-modal
        aria-label={label}
        data-testid={testId}
        /* **`max-w-` is not this design's bug, and it is this design's
           find.** Every sheet in the product is 464px wide with no maximum,
           so every one of them overflows a 390px viewport by 74px — found by
           drawing the invitation sheet at the width the owner reads it at.
           One utility, and it fixes this sheet, the invitation sheet and
           everything else that opens over a narrow window. */
        className="flex max-h-[80vh] w-[29rem] max-w-[calc(100vw-24px)] flex-col overflow-hidden rounded-xl border border-line lift shadow-(--shadow-float)"
      >
        <div className="flex items-start gap-2 border-b border-line px-4 py-3">
          <span className="min-w-0 flex-1">
            <span className="block text-ui text-bone">{title}</span>
            <span className="block text-micro text-mute">{says}</span>
          </span>
          <IconButton of={X} label="Close" onClick={onClose} />
        </div>
        {children}
      </div>
    </div>
  );
}
