/**
 * Every word the sign-in code step says, in one place.
 *
 * Two halves, and they have different owners.
 *
 * ## The server's half, quoted
 *
 * Eight refusals on this path are already written, in
 * `crates/ft-server/src/auth/copy.rs`. They went through the copy standard,
 * they say what to do rather than what failed, and two clients inventing
 * their own wording for one condition is how a single state ends up
 * described three ways. So the client **shows what the server sent** and
 * never writes its own sentence for any of them.
 *
 * They are also reproduced here as constants, which is a second thing and
 * worth being explicit about: `POST /auth/challenge/answer` answers all four
 * of its refusals with the same status and the same `ErrorCode`, and three of
 * the four end the attempt while the fourth leaves you on the code form with
 * a guess spent. **Nothing but the sentence tells them apart.** `ApiError`'s
 * own documentation says an interface should switch on `code` and write its
 * own copy; there is no code here to switch on, and this ticket is told to
 * use the server's words, so the sentence is the discriminator.
 *
 * That is a fragile thing to do quietly and a safe thing to do loudly:
 * `signin-copy-port.test.ts` reads `auth/copy.rs` and fails if any of these
 * drifts by a character. A reworded refusal on the server is a red client
 * suite, which is the point.
 *
 * ## The client's half
 *
 * The rest — the heading, the field, the counter, the two controls — is the
 * client's own, because the server never says it. Written against the copy
 * standard and kept here rather than inline so the set can be read as a set.
 *
 * `mobile/src/ui/signin-copy.ts` is a port of this file and
 * `signin-copy-port.test.ts` holds the two in agreement, for the reason
 * `org-copy-port.test.ts` gives: there is no shared package between the two
 * clients, and a person moves between the two surfaces.
 */

/* ── The server's, quoted verbatim from crates/ft-server/src/auth/copy.rs ── */

/** A code that does not match, with guesses left. Stays on the code form. */
export const WRONG_CODE = "That isn't the code that was sent.";

/** The last guess. This attempt is over; the account is not shut. */
export const OUT_OF_GUESSES = "Too many wrong codes. Enter your password again for a new one.";

/** A code past its ten minutes. */
export const CODE_EXPIRED = "That code has expired. Enter your password again for a new one.";

/** Never existed, already used, replaced by a newer code, or lost to a restart. */
export const CHALLENGE_UNKNOWN = "This sign-in has expired. Enter your password again.";

/** More codes than one window allows. The code already sent still works. */
export const TOO_MANY_CODES = "Too many codes sent. Wait a few minutes and try again.";

/**
 * The password was right and the account has nowhere to send a code.
 *
 * Not a 401, and the sentence promises the password alone will do — which it
 * will, because `POST /auth/login` admits such an account deliberately. The
 * client has to honour that promise rather than only print it.
 */
export const NO_ADDRESS_TO_SEND_TO =
  "This account has no email address, so no code can be sent. Your password alone will sign you in until an administrator adds one.";

/** The relay refused or was unreachable. Nothing the person can do. */
export const COULD_NOT_SEND =
  "The code could not be sent. This Firetower's mail server is not working. Tell an administrator.";

/** A code asked for on a deployment that does not send them. */
export const NO_CODE_NEEDED = "This Firetower signs in with a password. There is no code.";

/**
 * A password sent to `POST /auth/login` where the deployment wants a code.
 *
 * **The sentence this ticket exists to stop anybody seeing.** It is read
 * rather than displayed: a client that gets it has guessed wrong about the
 * deployment, and the remedy is to walk the second step, not to tell somebody
 * to update an app that is already current.
 */
export const NEEDS_A_CODE =
  "This Firetower sends a sign-in code by email. Update Firetower on this device to sign in.";

/* ── The client's own ─────────────────────────────────────────────────── */

/** The code step's heading. What to do, not what happened. */
export const CHECK_YOUR_EMAIL = "Check your email";

/**
 * Which inbox to open, and how long it is worth opening.
 *
 * **The address is the whole point of this line.** Somebody with a work
 * address and a personal one cannot act on "a code was sent"; the server
 * masks it to a first letter and a domain (`k•••@gmail.com`) and that is
 * enough to settle which account and which mailbox.
 *
 * The expiry is here because it is a time limit, and the minutes are read
 * from the response rather than written down, so a server that changes how
 * long a code lives changes this sentence with it.
 */
export const sentTo = (masked: string, minutes: number) =>
  `A code went to ${masked}. It expires in ${minutes} minutes.`;

/**
 * The account has nowhere to send a code.
 *
 * Names the panel below it, which then carries the two facts the heading
 * cannot: the password alone still works, and an administrator is who adds
 * an address.
 */
export const NO_ADDRESS_HERE = "No address on this account";

/**
 * The relay is broken.
 *
 * The one state on this path with no way forward. The panel below adds what
 * is wrong and who to tell.
 */
export const NOTHING_SENT = "The code could not be sent";

/** The field, for a screen reader. It is eight boxes and one value. */
export const CODE_FIELD = "Sign-in code";

/**
 * One box, for a screen reader.
 *
 * The group is called [`CODE_FIELD`] and these are its parts, so each one
 * says which part it is. Without it a screen reader meets eight controls all
 * called *edit* and there is no way to hear where you are in the code.
 *
 * **There is no placeholder any more and nothing replaced it.** The field was
 * one box saying *8-digit code*; it is eight boxes, which says the same thing
 * and says it in the shape of the field rather than in words somebody has to
 * read and then delete.
 *
 * **The desk's, and declared on both.** The phone draws its boxes over a
 * single field and names that one [`CODE_FIELD`], so there are no parts there
 * to name — the two clients hold one set of words, and a set with a hole in
 * it is a set the port test cannot check.
 */
export const codeBox = (n: number, of: number) => `Digit ${n} of ${of}`;

/**
 * How many guesses are left, after one has gone.
 *
 * **Shown from the first wrong code rather than at the last one**, which is
 * the difference between knowing where you are and being told you have
 * arrived.
 *
 * It counts the wrong codes this client has sent since the password, which is
 * the server's own counter in the ordinary case and can overstate in one: the
 * server keeps wrong guesses per account for a fifteen-minute window, so
 * somebody who already guessed wrong on another device inside that window has
 * fewer left than this says. It can never understate. Running out early lands
 * on [`OUT_OF_GUESSES`], which says what to do and costs one more email.
 */
export const triesLeft = (n: number) => (n === 1 ? "1 try left" : `${n} tries left`);

/** Ask for another one. Says what pressing it does. */
export const ANOTHER_CODE = "Send another code";

/** While that is in flight. */
export const SENDING = "Sending…";

/**
 * A new code went out.
 *
 * **The second sentence is the one that matters.** `challenge::open` replaces
 * the live code rather than adding to it, so somebody who asks twice and then
 * types the first message's digits is typing a dead code. Without this they
 * would read that as the second code not having arrived either.
 */
export const ANOTHER_CODE_SENT = "A new code is on its way. The last one has stopped working.";

/**
 * The way back to the password.
 *
 * The server's own remedy, worded the way the server words it: two of its
 * refusals end *Enter your password again for a new one*, and the control
 * that does it should not be called something else.
 */
export const BACK_TO_PASSWORD = "Enter your password again";
