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
 */
import { useState } from "react";
import { Segmented } from "~/components/ui";
import { useInvite } from "~/api/generated/organization/organization";
import { why } from "~/data";
import { ROLES } from "~/ui/config/organisation";
import { Sheet } from "~/ui/config/AddPerson";
import * as copy from "~/ui/config/invite-copy";

export function Invite({ onClose, onInvited }: { onClose: () => void; onInvited: () => void }) {
  const ask = useInvite();
  const [email, setEmail] = useState("");
  const [role, setRole] = useState("member");
  const ready = email.trim() !== "";

  const go = () => {
    if (!ready || ask.isPending) return;
    /* **The answer is thrown away, and that is the whole of the change
       `code+password` asked of this screen.** `Invited` is an invitation, an
       outcome and a password, and the password is now always absent — so
       there is nothing to carry out of here and no panel to open. Reading
       `outcome` instead and opening on `accountCreated` is the mistake the
       field's own documentation names: it would draw an empty hand-over. */
    ask.mutate({ data: { email: email.trim(), role } }, { onSuccess: () => onInvited() });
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
            it is the form's own submit with nothing in the field. */}
        <button
          data-testid="invite-submit"
          disabled={!ready || ask.isPending}
          onClick={go}
          className="btn primary disabled:opacity-50"
        >
          {ask.isPending ? copy.INVITING : copy.INVITE_ACTION}
        </button>
      </div>
    </Sheet>
  );
}
