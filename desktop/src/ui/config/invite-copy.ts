/**
 * Every word the invitation flow says, in one place.
 *
 * The shape `org-copy.ts` established, and here for its reasons: a set of
 * strings can be read, reviewed and replaced without reading the components,
 * and an approved prototype declared these character for character. A QA pass
 * compares them that way.
 *
 * British spelling, as `destinations.ts` has it.
 *
 * ## Where these came from, which is not this file
 *
 * The approved prototype, `.firetower/artifacts/org-switcher-and-invites/`.
 * Every string below is either its, or the server's, or already in the
 * product. Nothing here was written for this module.
 *
 * **Desk only, so there is no port test.** `docs/which-surface.md`: *"Mobile
 * reads and starts work. It writes no access of any kind."* Inviting is a
 * write to access, so the phone has no screen for this to drift from.
 *
 * ## The three sentences that are the server's
 *
 * [`NO_WAY_TO_PROVE_AN_ADDRESS`], [`NO_WAY_IN_FOR_A_NEW_ACCOUNT`] and
 * [`ONLY_AN_ADMINISTRATOR_MAY_INVITE`] are quoted from
 * `crates/ft-server/src/invitations/copy.rs` and are **not drawn from here**.
 * The sheet renders whatever the server said; these copies exist so the sheet
 * can tell *where* a refusal belongs — under the address when it is about the
 * address, at sheet level when it is about the deployment or the asker. See
 * [`aboutTheDeployment`].
 *
 * `invite-copy-port.test.ts` holds them to the Rust, character for character,
 * and `desktop.yml` runs on that file for exactly that reason. A reworded
 * server sentence is a placement bug here, and it is silent without the test.
 */

/** The pane's primary action where an address can be proven. */
export const INVITE = "Invite somebody";

/**
 * The pane's primary action where it cannot, unchanged from what ships.
 *
 * **It says nothing about what it cannot do.** The server already made this
 * decision in [`NO_WAY_TO_PROVE_AN_ADDRESS`] — *"Add the account in People
 * instead"* — and a Firetower with no mail is a state rather than a failure.
 * A banner explaining an absent feature to somebody who never knew it existed
 * is how a deliberate state is made to feel like a broken one.
 */
export const ADD_A_PERSON = "Add a person";

/**
 * Under the sheet's title.
 *
 * It drops the mechanism, which differs per deployment, and keeps the one
 * fact that changes what the administrator expects: they will not be in
 * People yet. Dropping the mechanism was right twice over — `code+password`
 * has since changed it and this sentence did not have to.
 */
export const INVITE_SAYS = "They join once they confirm this address.";

/** The address. No hint: the sub-head one line above says the same thing. */
export const EMAIL = "Email";

/** @see EMAIL */
export const EMAIL_PLACEHOLDER = "ana@acme.com";

/** Which of the two they arrive as. `ROLES` carries the words and the reasons. */
export const ROLE = "Role";

/** The sheet's submit, and what it says while the request is in flight. */
export const INVITE_ACTION = "Invite";
/** @see INVITE_ACTION */
export const INVITING = "Inviting…";

/** The way out, as every sheet in the product says it. */
export const CANCEL = "Cancel";

/** The second group under People, drawn only when there is at least one. */
export const INVITED = "Invited";

/**
 * What a row's sub-line says.
 *
 * A deadline as a date rather than a countdown, matching the date the
 * invitation email gives the invitee. The inviter is dropped rather than
 * invented when that account has since been removed.
 */
export const invitedBy = (who: string, expires: string) =>
  `Invited by ${who}. Expires ${expires}.`;

/** @see invitedBy */
export const expires = (expires: string) => `Expires ${expires}.`;

/**
 * The deadline, as a day.
 *
 * **`en-GB` rather than the host's locale**, which is the one place this
 * module departs from `ui/limits/copy.ts`'s `on()`. The prototype declares
 * *Expires 20 December.* and QA compares it character for character; the same
 * call with `undefined` draws *December 20* on a machine set to en-US, so the
 * declared string would be right in London and wrong in New York. The rest of
 * the product is British-spelled for the same reason — see `destinations.ts`.
 *
 * No year. The window is fourteen days, so the year is never the thing in
 * doubt, and the invitation email names it in full for the person who has to
 * act on it.
 */
export const onDay = (at: string) =>
  new Date(at).toLocaleDateString("en-GB", { day: "numeric", month: "long" });

/** The row's sub-line while it is being sent again. */
export const SENDING = "Sending…";

/** The row menu. `Withdraw` opens nothing: it destroys nothing and inviting
 *  again undoes it, and a confirmation on a reversible act teaches people to
 *  dismiss confirmations. */
export const SEND_AGAIN = "Send it again";

/** The reason to press it. The window is a real limit with a real unit. */
export const SEND_AGAIN_NOTE = "Starts the 14 days again";

/** @see SEND_AGAIN */
export const WITHDRAW = "Withdraw";

/** What the row's menu is about, named for a screen reader. People's own shape. */
export const whatToDoWith = (email: string) => `What to do with ${email}`;

/**
 * The environment variable a relay can be named in without a test send.
 *
 * Its own export because [`MAIL_UNPROVEN`] is built from it and the pane draws
 * it in the monospace face: the remedy is a thing somebody types.
 */
export const SMTP_URL = "FIRETOWER_SMTP_URL";

/**
 * A relay is configured here and nothing has ever got through it.
 *
 * **Longer than the draft, and deliberately.** There is no mail pane in this
 * product to send anybody to — `useMailSettings`, `useSetMailSettings` and
 * `useSendTestMail` are generated and nothing calls them — so the remedy has
 * to be in the words or it does not exist. Each sentence earns its place:
 * what is wrong, what fixes it, and why moving the same values to the
 * environment helps, without which the instruction reads as superstition.
 *
 * **It is about the relay, not about invitations.** A relay with one wrong
 * character looks configured and delivers nothing, which is a standing fault
 * in the installation whether or not anybody wanted to invite anybody.
 */
export const MAIL_UNPROVEN =
  "A relay is set up here and no message has got through it, so this Firetower will not send. " +
  `Set it in ${SMTP_URL} and restart. A relay named there is used without a test.`;

/* ── the server's, quoted so a refusal can be placed ──────────────────── */

/**
 * An address on an account that already has a password, where nothing
 * permitted here could prove an address.
 *
 * Verbatim from `invitations::copy::NO_WAY_TO_PROVE_AN_ADDRESS`.
 */
export const NO_WAY_TO_PROVE_AN_ADDRESS =
  "Invitations need a way of signing in that proves an email address, and this Firetower " +
  "has none. Add the account in People instead.";

/**
 * An address with no account at all, where nothing permitted here could let a
 * passwordless account in.
 *
 * Verbatim from `invitations::copy::NO_WAY_IN_FOR_A_NEW_ACCOUNT`. **A
 * different refusal, and the pair is kept apart on purpose**: an
 * administrator who forbids `code+password` keeps the first and loses this
 * one, so one sentence for both would be wrong half the time.
 */
export const NO_WAY_IN_FOR_A_NEW_ACCOUNT =
  "Inviting somebody who has no account needs a first sign-in by email code, and this " +
  "Firetower has none. Add the account in People instead.";

/**
 * The asker stopped being an administrator between the pane drawing and the
 * sheet submitting.
 *
 * Verbatim from `invitations::copy::ONLY_AN_ADMINISTRATOR_MAY_INVITE`.
 */
export const ONLY_AN_ADMINISTRATOR_MAY_INVITE = "only an administrator can invite somebody";

/**
 * Whether a refusal is about the deployment or the asker rather than about
 * the address that was typed.
 *
 * **Three of the sheet's refusals are not about the address**, so putting them
 * under the address field would point at the one thing that is fine. The
 * other two — already a member, and whatever `accounts::check_address` says —
 * are, and go under it.
 *
 * Asked by matching the sentence because nothing else tells them apart: the
 * two door refusals and *already here* are all `InvalidRequest`. The role
 * refusal is a 403 and is caught by status, which is why a reword of that one
 * cannot move it.
 *
 * **An unrecognised refusal goes under the field**, which is where
 * `check_address`'s unbounded set belongs.
 */
export function aboutTheDeployment(status: number | undefined, said: string): boolean {
  if (status === 401 || status === 403) return true;
  return said === NO_WAY_TO_PROVE_AN_ADDRESS || said === NO_WAY_IN_FOR_A_NEW_ACCOUNT;
}
