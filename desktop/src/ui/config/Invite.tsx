/**
 * Inviting somebody, by an address they will have to prove.
 *
 * **Two fields, because the record has two.** `NewInvitation` is an address
 * and a role, and nothing else identifies the person: an invitation is an
 * offer to whoever proves they hold that address. There is no link to send,
 * no acceptance screen, and nothing here produces either — membership follows
 * a proven address and that is the whole mechanism.
 *
 * ## Every refusal is the server's own sentence
 *
 * Rendered as written, never reduced to *that did not work*: the value of a
 * refusal is which refusal it is, and `AddPerson.tsx` decided this for the
 * direct-create path. The address stays in the field so it can be edited.
 *
 * **What this file decides is where the sentence lands, not what it says.**
 * Two of the refusals are about the address that was typed — already a
 * member, and whatever `accounts::check_address` found — and go under the
 * field. Three are not: the two door refusals are about the deployment and
 * the role one is about the asker, so putting any of them under the address
 * would point at the one thing that is fine. `invite-copy.ts`'s
 * `aboutTheDeployment` is that decision, and a port test holds the two
 * sentences it matches to the Rust.
 *
 * ## It cannot know which door refusal applies, and does not try
 *
 * The gate on *Invite somebody* is two questions — `canProveAnAddress` for an
 * address that already has an account, `canSetUpAnAccount` for one that does
 * not — and which applies depends on who is at the address, which only the
 * server knows. So `People` draws the control when **either** is true and the
 * refusal arrives here, at submit. Withholding a control that works for most
 * addresses because it fails for some is the greyed-button mistake.
 *
 * ## Nothing is handed over
 *
 * `Invited.password` is always absent since `code+password` shipped: an
 * invited account is created with no password at all and chooses its own. So
 * this closes and refreshes the lists, and the hand-over panel stays where it
 * is — opened by `AddPerson` and by *Reset password*, on a password being
 * **present**. Nothing anywhere switches on the outcome's name; a client that
 * did would now open an empty panel.
 *
 * ## The seat, which is what this release adds
 *
 * **A seat is held from the moment an invitation is sent, not from the moment
 * it is accepted.** So sending one spends a seat whether or not one has to be
 * bought, and the strip above the field says so without a word: one mark per
 * seat, the one about to be filled drawn solid, and what is left after it
 * dashed. Both sheets are then the same picture.
 *
 * **When no seat is free it offers rather than refuses.** The sheet knows the
 * count when it opens, so the cost is on screen above the address field
 * rather than arriving as a refusal after it — that is the moment the product
 * grows, and sending somebody to a billing page to do arithmetic before a
 * colleague can start work is friction in the wrong place.
 *
 * **It costs the shipped sheet nothing.** On a deployment that sells no
 * organisations there is no subscription to read, so there is no strip, no
 * money row and no changed word: `canManageBilling` is false, and this is the
 * sheet that ships today. All five of its `data-testid`s are unchanged.
 *
 * ## The order the two acts happen in
 *
 * The seat is bought, then the invitation is sent. That is the only order
 * that never leaves an invitation holding a seat nobody paid for, and it has
 * one bad case: **the seat is bought and the address is refused.** The money
 * row is replaced by two words, the submit reverts to *Invite*, and the
 * server's own sentence goes under the field. The button changing back is how
 * the screen says the seat exists; the two words are there because a button
 * cannot say that money moved. Nothing is lost — the seat is now free, the
 * grid has a free tile, and inviting again charges nothing.
 */
import { useState } from "react";
import { Segmented } from "~/components/ui";
import { useInvite } from "~/api/generated/organization/organization";
import { why } from "~/data";
import { ROLES } from "~/ui/config/organisation";
import { Sheet } from "~/ui/config/AddPerson";
import * as copy from "~/ui/config/invite-copy";
import * as billing from "~/ui/config/billing-copy";
import { SeatStrip } from "~/ui/config/SeatTiles";
import { SeatCost, titleOf, useSeatOffer } from "~/ui/config/seat-offer";

export function Invite({ onClose, onInvited }: { onClose: () => void; onInvited: () => void }) {
  const ask = useInvite();
  const [email, setEmail] = useState("");
  const [role, setRole] = useState("member");
  const ready = email.trim() !== "";

  /* **The same offer the add-person door makes**, from one place, so the
     two cannot come to say different things about one seat. */
  const offer = useSeatOffer();

  /** Either leg in flight. One press, two acts, one word for both. */
  const pending = ask.isPending || offer.buying;
  const send = () =>
    ask.mutate({ data: { email: email.trim(), role } }, { onSuccess: () => onInvited() });

  const go = () => {
    if (!ready || pending || offer.quoting || !!offer.failed) return;
    /* **The seat first, then the invitation**, and the second is not
       conditional on being able to undo the first — `buyThen` is that order,
       and it is a no-op where no seat has to be bought.

       **The invitation's own answer is thrown away, and that is the whole of
       the change `code+password` asked of this screen.** `Invited` is an
       invitation, an outcome and a password, and the password is now always
       absent — so there is nothing to carry out of here and no panel to
       open. Reading `outcome` instead and opening on `accountCreated` is the
       mistake the field's own documentation names: it would draw an empty
       hand-over. */
    offer.buyThen(send);
  };

  /* One slot, the server's sentence, and the only branch is which slot. */
  const said = ask.error ? why(ask.error) : null;
  const atSheet =
    said !== null &&
    copy.aboutTheDeployment((ask.error as { status?: number } | null)?.status, said);

  return (
    <Sheet
      label={copy.INVITE}
      title={copy.INVITE}
      says={copy.INVITE_SAYS}
      testId="invite-sheet"
      onClose={onClose}
    >
      <div className="dbody scroll-slim">
        <div className="form">
          {/* **First child of the form, above Email**, so it is read before
              the submit rather than under it. */}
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
              added: "invite-seat-added",
              error: "invite-seat-error",
              settling: "invite-seat-settling",
              cost: "invite-seat-cost",
            }}
          />

          {/* **No hint under this field.** The draft read *The address they
              will confirm. One address, one account.* — the first sentence
              repeats the sub-head one line above it, and the second
              pre-empts a refusal that says it better when it happens. */}
          <label className="fld">
            <span>{copy.EMAIL}</span>
            <span className="box">
              <input
                autoFocus
                data-testid="invite-email"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && go()}
                placeholder={copy.EMAIL_PLACEHOLDER}
                spellCheck={false}
              />
            </span>
            {said && !atSheet ? (
              <span className="bad" data-testid="invite-error">
                {said}
              </span>
            ) : null}
          </label>

          {/* `AddPerson`'s control and `AddPerson`'s two sentences. The role
              is the same decision on both doors, so it reads the same. */}
          <div role="group" aria-label={copy.ROLE} className="fld">
            <span>{copy.ROLE}</span>
            <Segmented
              className="flex self-start"
              label={copy.ROLE}
              testId="invite-role"
              value={role}
              onChange={setRole}
              options={ROLES.map((r) => [r.value, r.label] as const)}
            />
            <span className="hint">{ROLES.find((r) => r.value === role)?.says}</span>
          </div>

          {said && atSheet ? (
            <p className="bad" data-testid="invite-error">
              {said}
            </p>
          ) : null}
        </div>
      </div>

      <div className="sh-foot">
        <button data-testid="invite-cancel" onClick={onClose} className="btn quiet ml-auto">
          {copy.CANCEL}
        </button>
        {/* The one control on either of these sheets that is ever greyed, and
            it is the form's own submit with nothing in the field — now also
            while the quote is in flight, because nobody presses a button to
            spend money whose figure has not arrived. */}
        <button
          data-testid="invite-submit"
          disabled={!ready || pending || offer.quoting || !!offer.failed}
          onClick={go}
          className="btn primary disabled:opacity-50"
        >
          {pending
            ? copy.INVITING
            : offer.adding && !offer.bought
              ? billing.ADD_AND_INVITE
              : copy.INVITE_ACTION}
        </button>
      </div>
    </Sheet>
  );
}
