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
 * A code that will not open a first sign-in.
 *
 * **One sentence for seven states**, which is the server's decision and not
 * this file's: no account at that address, an account that already has a
 * password, an account switched off, no live code, an expired code, a wrong
 * code, and the last wrong code. Anything that varied between them would say
 * whether the address is one this Firetower knows.
 *
 * It is why the first-sign-in code form has no *tries left* counter. There
 * is nothing to count: the server will not say whether a guess was spent.
 */
export const NOT_THE_FIRST_CODE = "That code is wrong or has expired. Send another code.";

/** The ten minutes between the code and the password have run out. */
export const FIRST_SIGNIN_OVER = "This sign-in has expired. Start again with your email address.";

/**
 * An administrator changed the account while somebody was choosing a
 * password for it.
 */
export const ALREADY_HAS_A_PASSWORD =
  "This account has changed since your code was sent. Ask an administrator to set it up again.";

/** A first sign-in asked for on a deployment that does not offer one. */
export const NO_FIRST_SIGNIN_HERE =
  "This Firetower doesn't set up accounts with a code. Ask an administrator for a password.";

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

/* ── Setting up an invited account ────────────────────────────────────── */

/**
 * The one line under the password form.
 *
 * **It asks the question before it offers the answer**, because the people
 * who should press it have been sent here by an email and the people who
 * should not have a password and will read past it. The sibling line beside
 * it — *Forgotten it? Ask an administrator to reset it* — has the same
 * shape.
 *
 * **It used to be the first of two, and the second is deleted.**
 * `SIGNUP_LINK` said *New here? Set up an account* under it: eleven
 * characters apart, for a different reader, and with nothing in either of
 * them a reader could act on to tell which was theirs. This one survives
 * because it is true of both. *First time here?* holds for somebody who was
 * invited and for somebody with no account at all, and *your account* is
 * correct either way — the invited one is theirs already, and the
 * stranger's will be.
 *
 * **What pressing it does is a fact about the deployment, never about the
 * person.** See `setUpAnAccount` in `signin.ts`, and `canSetUpAnAccount` for
 * whether it is drawn at all.
 */
export const FIRST_TIME_HERE = "First time here? Set up your account";

/**
 * The heading over the address field, and the words the invitation email
 * uses for the same act.
 *
 * `invitations::copy::invited` says *Set up your account at {origin}*, so
 * somebody arriving from that message is looking for these four words.
 */
export const SET_UP_YOUR_ACCOUNT = "Set up your account";

/* `WHERE_TO_SEND` was here and said *Firetower sends a code to the address
   you were invited at.* It is deleted with the screen it belonged to: there
   is one address screen now, and it cannot claim anybody was invited. The
   field below names the thing and the button names the act, which is the
   whole of what the sentence between them was adding. */

/** The address field. */
export const EMAIL_FIELD = "Email address";

/** Ask for the code. */
export const SEND_A_CODE = "Send a code";

/**
 * What the server will say about a code it may or may not have sent.
 *
 * **The conditional is the honest sentence and it is not hedging.**
 * `POST /auth/first-signin` answers identically for an address with an
 * account waiting and for one this Firetower has never heard of, so that
 * nobody can learn which addresses have been invited by typing them in. A
 * client that wrote *a code is on its way* would be stating something the
 * response does not say.
 *
 * **It names the address, and that is the only feedback this path can
 * give.** It used to say *that address* — a demonstrative with no referent,
 * because the field it points at is a screen behind by the time this is
 * read. So somebody who typed `ana@acme.con` met a sentence that could not
 * tell them, waited ten minutes for a code that was never sent, and asked
 * for another.
 *
 * The server cannot help, and not only for the reason above.
 * `api::auth::first_signin` builds one answer *before any lookup* —
 * `same_either_way` — and returns it for five different outcomes: no account
 * at that address, over the allowance, mail not configured, the message
 * could not be built, and the send failed. The handler says so itself at the
 * last of them: *"this is the one failure on this path that nobody is told
 * about. The person is looking at 'a code is on its way'; the only place the
 * truth appears is here."* Four of those five are invisible to everybody but
 * an operator reading logs. A typo is the fifth, and it is the only one the
 * person in front of the screen can fix.
 *
 * **Echoing it discloses nothing.** The oracle guards what the *server*
 * knows about which addresses exist; this is the caller's own input handed
 * back, and they typed it. Same guarantee, one word shorter.
 *
 * The expiry is read from the response rather than written down, so a server
 * that changes how long a code lives changes this sentence with it.
 */
export const codeMaybeSent = (email: string, minutes: number) =>
  `If ${email} has an account waiting, a code is on its way. It expires in ${minutes} minutes.`;

/**
 * What answering the code does.
 *
 * Not *Sign in*, which is what the same control says on the `password+code`
 * form: this one confirms the address and moves on to choosing a password.
 * Nobody is signed in until that is done.
 */
export const CONFIRM_THIS_ADDRESS = "Confirm this address";

/** The heading over the password fields. */
export const CHOOSE_YOUR_PASSWORD = "Choose your password";

/**
 * The two fields, and their hints.
 *
 * The same four words `NewPassword` uses on the password-replacement screen,
 * because they are the same two fields asking the same thing. *New* is left
 * off: there is no old one.
 */
export const PASSWORD_FIELD = "Password";
export const PASSWORD_AGAIN = "Password, again";
export const AT_LEAST = "At least 5 characters";
export const THE_SAME_AGAIN = "The same again";

/**
 * The two did not match.
 *
 * Checked here rather than at the server, which never sees the second one.
 */
export const PASSWORDS_DIFFER = "The two passwords differ.";

/** Set it, and be signed in. `ReplacePassword` names its button the same. */
export const CHOOSE_THIS_PASSWORD = "Choose this password";

/** The way out of setting up, back to the password form. */
export const BACK_TO_SIGN_IN = "Sign in with a password";

/* ── Signing up, where the deployment sells organisations ─────────────── */

/* Two strings were here and both are deleted.

   `SIGNUP_LINK` — *New here? Set up an account* — was the second of two
   lines under the password form. [`FIRST_TIME_HERE`] is the one that
   survives, and carries the argument for why it is that one.

   `WHERE_TO_SEND_NEW` — *Firetower sends a code to this address.* — was the
   signup screen's sub-head, and that screen has merged with the invitation
   one. It goes the way of `WHERE_TO_SEND` above, and for the extra reason
   that it sat between a field labelled *Email address* and a button that
   says *Send a code*, saying both again.

   What is left in this section is the one sentence that still belongs to the
   signup path alone, and which of it and [`codeMaybeSent`] is drawn is a
   fact about the deployment rather than about the person. */

/**
 * What the signup path says about the code.
 *
 * **It characterises the code rather than claiming one was sent**, and that
 * is the whole of its correctness. *A code sent to this address expires in
 * so many minutes* is true of all three cases this screen is reached in — a
 * brand-new account, an account that has never had a password, and an
 * account that already has one and gets no mail at all — with one constant
 * string, no branch, and no internal condition named to the reader.
 *
 * **The premise the sentence before it rested on is false.** That one said a
 * code goes either way. `api::auth::signup` answers 202 whatever it finds
 * and sends nothing itself; the send comes from `first_signin`, which asks
 * `account_without_a_password_at` and finds no row for an address that
 * already has a password. So somebody who had been here before was promised
 * mail that was never coming. The repair after that named the condition out
 * loud — *unless that address already has a password* — which is true and
 * still wrong for this screen: it explains our state machine to somebody who
 * can do nothing with it, and it tells every reader that *this address has a
 * password* is a state worth probing for, which is the one thing this flow
 * is built not to reveal.
 *
 * **What did not rest on that premise, and still holds:** the answer is
 * uniform. An address with an account waiting and one this Firetower has
 * never heard of are answered identically, by this screen and by the
 * endpoint behind it.
 *
 * **Separate from [`codeMaybeSent`], deliberately.** `door.viaSignup` still
 * chooses between them. That one hedges on whether the address *has an
 * account waiting*, which is a fact about this Firetower that
 * `/auth/first-signin` must not disclose — a different guarantee from this
 * one, carried by a screen reached from a different flow. Collapsing the two
 * into one string would hide that difference.
 *
 * It names the address, which is the only feedback here that a typo can be
 * acted on: `codeMaybeSent` carries the whole of that argument. The expiry is
 * read from the response rather than written down, so a server that changes
 * how long a code lives changes this sentence with it.
 */
export const codeSentTo = (email: string, minutes: number) =>
  `A code sent to ${email} expires in ${minutes} minutes.`;

/* ── The one page: Google, or an address and a code ───────────────────── */
//
// **The approved prototype's words, character for character.** Everything in
// this block is drawn on the cloud sign-in page and was settled before any
// of it was built; `cloud-signin.test.tsx` compares the markup against these
// constants, so a reword here is a reword of the page and nothing else is
// needed to make it one.
//
// Five of them are the server's and are quoted the way the eight above are —
// see the head of this file for why that is not merely tidiness.

/** The page's heading. */
export const SIGN_IN_TO_FIRETOWER = "Sign in to Firetower";

/** What Firetower is, under the heading. */
export const RUN_ANY_CODING_AGENT = "Run any coding agent, on your own servers";

/** The Google button. Google's own wording, which their brand terms ask for. */
export const CONTINUE_WITH_GOOGLE = "Continue with Google";

/**
 * Between the two ways in.
 *
 * Upper case because it is a divider rather than a word in a sentence, and
 * it is in here rather than inline so the page has no strings of its own.
 */
export const OR = "OR";

/** What the address field expects. A placeholder, not a label. */
export const EMAIL_PLACEHOLDER = "you@company.com";

/**
 * The terms, under the two controls.
 *
 * **It is on the first screen and not the second**, because that is where
 * the decision is: *continuing* is pressing either of the two controls above
 * it, and a notice under a code field would be after the fact.
 *
 * The two links are the page's; this is the sentence they sit in.
 */
export const BY_CONTINUING = "By continuing you agree to the";
export const TERMS = "Terms";
export const PRIVACY_POLICY = "Privacy Policy";

/**
 * What a code sent by the one page says.
 *
 * **It states the send plainly where `codeMaybeSent` hedges**, and the
 * difference is what each one must not say rather than how sure either is.
 * That one hedges on whether the address *has an account waiting*, which
 * `/auth/first-signin` must not disclose. This door makes an account for an
 * address it does not know, so there is no such fact to protect: a code goes
 * to every address that can receive one, and saying so is true for the
 * reader and discloses nothing about this Firetower.
 *
 * **What it still does not claim** is that the message arrived. An account
 * switched off, a relay that refused and an allowance already spent all
 * answer exactly as a send does — which is four outcomes behind one
 * sentence, and the one the person can act on is a typo. The address is
 * echoed for that reason and for `codeMaybeSent`'s: it is their own input
 * handed back.
 *
 * The expiry is read from the response rather than written down, so a server
 * that changes how long a code lives changes this sentence with it.
 */
export const weSentACodeTo = (email: string, minutes: number) =>
  `We sent a code to ${email}. It expires in ${minutes} minutes.`;

/* The heading over the code and the button that asks for one are
   [`CHECK_YOUR_EMAIL`] and [`SEND_A_CODE`] above, reused rather than
   restated. Two constants holding one string is how one of them comes to be
   reworded alone.

   **They are no longer what the cloud door draws.** The new onboarding gives
   its first step seven words of its own, in
   `ui/onboarding/onboarding-copy.ts`, and `CloudSignIn.tsx` takes them from
   there. These stay exactly as they are because three other screens draw
   them — `FirstSignIn.tsx`, `SignInCode.tsx` and the phone's `connect.tsx` —
   and none of those is the onboarding. `signin-copy-port.test.ts` holds this
   file and the phone's together, so editing one of these in place would have
   reworded a self-hoster's invitation screen and a phone screen to change a
   cloud heading. */

/** Answer it. Not *Confirm this address*, which is `code+password`'s word
    for a step that is not the last one: this one signs you in. */
export const SIGN_IN = "Sign in";

/** Start again with a different address. */
export const USE_A_DIFFERENT_ADDRESS = "Use a different address";

/** What the resend control says once it has been pressed. */
export const CODE_SENT = "Code sent";

/* ── The server's, quoted verbatim from crates/ft-server/src/auth/copy.rs ── */

/** A code that will not sign anybody in. Six states, one sentence. */
export const NOT_THE_CODE = "That code is wrong or has expired. Send another code.";

/** A code sign-in asked for where the deployment does not offer one. */
export const NO_CODE_SIGNIN_HERE =
  "This Firetower doesn't sign in with a code. Ask an administrator for a password.";

/** Google asked for where there is no registered client. */
export const NO_GOOGLE_HERE =
  "This Firetower doesn't sign in with Google. Ask an administrator for a password.";

/**
 * The round trip to Google did not come back with an account.
 *
 * Five states, one sentence, and it names the other way in because there is
 * one on the same page.
 */
export const GOOGLE_DID_NOT_SIGN_YOU_IN =
  "Google didn't sign you in. Try again, or use your email address.";

/** The handle the redirect carried is spent, expired, or lost to a restart. */
export const GOOGLE_SIGNIN_OVER = "This sign-in has expired. Start again.";

/** A Google account on a domain this installation does not accept. */
export const GOOGLE_DOMAIN_NOT_ACCEPTED =
  "That Google account isn't on a domain this Firetower accepts. Ask an administrator.";

/* ── The phone's, declared here and drawn only there ─────────────────── */

/**
 * The three the phone needs and the desk does not draw.
 *
 * **Declared on both clients, like `codeSentTo` in the other direction.**
 * The two copy modules are one set and `signin-copy-port.test.ts` compares
 * their names, so a sentence on one is a name on the other. Nothing checks
 * which client draws what; this paragraph is the whole of the enforcement.
 *
 * The desk has no use for any of them, and the reason is the same for all
 * three: **it is served by the deployment it signs you in to.** A page on
 * `cloud.usefiretower.com` is already at the cloud and cannot fail to reach
 * it, and a page served by a self-hosted Firetower is already at that one
 * and has no address to go and type. The phone is the only client that
 * holds both and has to ask which.
 */

/**
 * The way to the address screen, under the cloud door.
 *
 * **The inverse of *You don't have a Firetower yet? Self host one***, which
 * is the line this mirrors and which still sits under the address field it
 * sends you to. The two are the same control pointing opposite ways, so
 * they are the same shape: a muted question, then the action.
 *
 * The owner's words were *Using self hosted Firetower?*, kept bar the
 * article — it is the one string in the product that would otherwise be
 * ungrammatical.
 */
export const USING_SELF_HOSTED = "Using a self-hosted Firetower?";

/** And what pressing it does. `Self host one`'s counterpart. */
export const CONNECT_TO_IT = "Connect to it";

/**
 * The cloud did not answer.
 *
 * **Not `NoRoute`'s heading**, which names the address somebody typed and
 * then asks after Tailscale and the mesh — all of it right for a Firetower
 * on a private network and none of it right for this one. What is wrong
 * here is the internet or the cloud itself, and the phone cannot tell which,
 * so it says neither and offers the two things that are worth doing: try
 * again, and the server you run yourself, which may well be reachable when
 * this is not.
 */
export const NO_CLOUD = "Can’t reach Firetower Cloud";
