/**
 * Signing in, in one or two steps, as a state the door draws.
 *
 * `POST /auth/login` is one request and has always been enough. A deployment
 * whose standing way is `password+code` needs three more states and two more
 * endpoints, and the server has had all of them since #640 while no client
 * could walk them: setting `FIRETOWER_AUTH_METHODS=password+code` answered
 * *"Update Firetower on this device to sign in"* and there was no newer
 * client to update to.
 *
 * ## What is in here and what is not
 *
 * This file decides **what the door is showing**. It takes what the server
 * answered and returns the next [`Door`]; it draws nothing and holds no
 * React state. That split is what lets a test put a real server answer in one
 * end and assert the markup that comes out of the other, rather than watching
 * a request fire and assuming the screen followed.
 *
 * `probe.ts`'s `signIn` is left exactly as it was and is still the whole of
 * the password-only path. [`knock`] calls it and does nothing else when the
 * deployment has not asked for a code, which is what makes this release
 * invisible to every installation that exists.
 *
 * ## Why the refusals are matched on their words
 *
 * `POST /auth/challenge/answer` answers `WRONG_CODE`, `OUT_OF_GUESSES`,
 * `CODE_EXPIRED` and `CHALLENGE_UNKNOWN` with the same status and the same
 * `ErrorCode`, and the first of them keeps you on the code form while the
 * other three end the attempt. The sentence is the only thing that separates
 * them. `ui/signin-copy.ts` holds them, and a port test fails the moment the
 * server rewords one.
 *
 * A port of `desktop/src/signin.ts`, held to it by `signin-port.test.ts`.
 * The only differences are the two import paths below.
 */
import { signIn, type Bootstrap } from "~/api/probe";
import {
  ANOTHER_CODE_SENT,
  CHALLENGE_UNKNOWN,
  CODE_EXPIRED,
  COULD_NOT_SEND,
  FIRST_SIGNIN_OVER,
  GOOGLE_DID_NOT_SIGN_YOU_IN,
  GOOGLE_DOMAIN_NOT_ACCEPTED,
  GOOGLE_SIGNIN_OVER,
  NEEDS_A_CODE,
  NO_ADDRESS_TO_SEND_TO,
  NO_CODE_NEEDED,
  OUT_OF_GUESSES,
  PASSWORDS_DIFFER,
  TOO_MANY_CODES,
  WRONG_CODE,
} from "~/ui/signin-copy";

/**
 * How many wrong codes one attempt is worth.
 *
 * `WRONG` in `crates/ft-server/src/auth/challenge.rs`, which does not publish
 * it: the refusal carries no count, so a client that wants to show one has to
 * know the number. Held to the server's by `signin-port.test.ts`, which reads
 * the Rust.
 */
export const GUESSES = 5;

/**
 * How many digits a code is.
 *
 * `DIGITS` in `crates/ft-server/src/auth/challenge.rs`, which does not
 * publish it either: the challenge carries no length, so a field that draws
 * one box per digit has to know the number. Held to the server's by
 * `signin-port.test.ts`, which reads the Rust.
 */
export const DIGITS = 8;

/**
 * The digits in whatever arrived, and no more than a code's worth of them.
 *
 * **One rule for typing and for pasting, which is the point of it.** A code
 * copied out of the message brings whatever was around it: a space, a line
 * ending, the sentence it sat in. None of that is a digit anybody meant to
 * type, so `1234 5678`, `12345678\n` and the whole line they were on all
 * come out as the same eight characters.
 *
 * The server does the same to what it receives — `as_typed` in
 * `auth/challenge.rs` — so this is the field being pleasant rather than the
 * only thing between somebody and their own code. It was the only thing once,
 * and the answer was *That isn't the code that was sent.*
 */
export const digits = (text: string): string => text.replace(/\D+/g, "").slice(0, DIGITS);

/** What the door is showing. */
export type Door =
  /** The username and password. `said` is a refusal to draw under them. */
  | { at: "password"; said?: string }
  /**
   * The code form.
   *
   * `challenge` is the handle from `POST /auth/challenge`; without it the
   * answer endpoint cannot be reached at all. `left` is absent until a guess
   * has been spent, so the counter appears when it starts meaning something.
   */
  | {
      at: "code";
      challenge: string;
      sentTo: string;
      expiresInSeconds: number;
      said?: string;
      left?: number;
    }
  /**
   * The password was right and the account has no address.
   *
   * Its own state rather than a message on the password form, because there
   * is a different thing to do: the server's sentence promises that the
   * password alone will sign them in, and [`onward`] is how that promise is
   * kept. Only an administrator can take this state away.
   */
  | { at: "no-address"; said: string }
  /**
   * The deployment believes it can send mail and cannot.
   *
   * A dead end on purpose. Falling back to `POST /auth/login` here would be
   * wrong twice over: that endpoint refuses a bare password on this
   * deployment, and a relay that is down is not a reason to admit somebody on
   * one step where two were asked for.
   */
  | { at: "cannot-send"; said: string }
  /**
   * The address, for anybody setting an account up.
   *
   * Where `code+password` starts. Reached from the password form rather than
   * replacing it: somebody who has signed in before is in the right place
   * already, and somebody who has not was sent here by an email or has no
   * account at all.
   *
   * **One state, and it used to be two.** `signup-address` stood beside this
   * on the argument that what the next press does is a different request.
   * [`setUpAnAccount`] is the answer to that: the next press is one sequence
   * whose first call is conditional on [`canSignUp`], which the client has
   * already read off `/bootstrap` to decide whether to draw the line under
   * the password form. Nothing about the person decides it, so nothing about
   * the person needs a state of its own. The screen is drawn once and says
   * one thing.
   */
  | { at: "first-address"; said?: string }
  /**
   * The code, for a first sign-in.
   *
   * **Its own state rather than `code` with a flag**, because what it holds
   * is different: an address instead of a challenge handle, since
   * `POST /auth/first-signin` deliberately hands back nothing that depends
   * on the address it was given. The *field* is the same field — `CodeBoxes`
   * draws both.
   *
   * There is no `left`. The server answers every refusal on this path with
   * one sentence, so there is no count to keep.
   */
  | {
      at: "first-code";
      email: string;
      expiresInSeconds: number;
      said?: string;
      /**
       * Whether the address was signed up a moment ago rather than invited.
       *
       * **A flag on this state rather than a state of its own**, which is
       * the call the address screen above now makes too: what the controls
       * do here is identical — the same endpoint, the same field, the same
       * *Send another code* — and only the sentence under the field differs.
       * A second state would be `FirstStep`'s code branch written twice to
       * change one line.
       *
       * What it decides: `codeSentTo` rather than `codeMaybeSent`. Not
       * because a code is more certain on this path — it is not. A signup
       * at an address that already has a password answers exactly as a new
       * one does and gets no mail, so *a code genuinely goes either way* was
       * false, and neither sentence may claim a send. What differs is what
       * each one must not say: `codeMaybeSent` hedges on whether the address
       * *has an account waiting*, which `/auth/first-signin` must not
       * disclose; `codeSentTo` is reached by somebody who has just typed an
       * address into a signup form, where that hedge reads as doubt about
       * their own typing. Both answers are uniform across addresses, which
       * is the guarantee neither sentence is allowed to spend.
       */
      viaSignup?: boolean;
    }
  /**
   * The password, once the code has come back.
   *
   * `setup` is the handle from `POST /auth/first-signin/answer`, spent on
   * first use. Without it the endpoint that writes a first password cannot
   * be reached.
   */
  | { at: "first-password"; setup: string; expiresInSeconds: number; said?: string }
  /**
   * The one page: Google, or an address.
   *
   * **Where a cloud door opens, and it replaces the password form rather
   * than standing beside it.** A deployment offering `code` holds no
   * password worth asking for, so a username field there is a dead end
   * somebody would type into first. [`atTheDoor`] is what chooses.
   *
   * It is not [`first-address`], and the two are held apart deliberately
   * even though both are one address field. That one is the first of three
   * steps and ends in a password; this one is the first of two and ends in
   * a session. A shared state would mean [`FirstStep`]'s third screen is
   * reachable from a door that has no third screen.
   */
  | { at: "door"; said?: string }
  /**
   * The code, for a door that signs in with one.
   *
   * No `challenge`, because `POST /auth/code` deliberately hands back
   * nothing that depends on the address it was given — the same reason
   * [`first-code`] carries an address instead. No `left`, because the
   * server answers every refusal on this path with one sentence, so there
   * is no count to keep.
   */
  | { at: "sent"; email: string; expiresInSeconds: number; said?: string }
  /** In. */
  | { at: "in"; token: string; user: string; mustChangePassword: boolean };

/**
 * Where every door starts, and where the three refusals that end an attempt
 * send it back to.
 *
 * A named constant rather than a literal at each site, so that the one state
 * the whole flow returns to is one thing.
 */
export const AT_THE_PASSWORD: Door = { at: "password" };

/** The code form, narrowed. The two controls on it both need one. */
export type CodeDoor = Extract<Door, { at: "code" }>;

/** The first-sign-in code form, narrowed. */
export type FirstCodeDoor = Extract<Door, { at: "first-code" }>;

/** The first-sign-in password form, narrowed. */
export type FirstPasswordDoor = Extract<Door, { at: "first-password" }>;

/** The code form of a passwordless door, narrowed. */
export type SentDoor = Extract<Door, { at: "sent" }>;

/**
 * Where a passwordless door opens.
 *
 * [`AT_THE_PASSWORD`]'s counterpart, and a named constant for its reason:
 * the state a whole flow returns to should be one thing rather than a
 * literal at each site.
 */
export const AT_THE_DOOR: Door = { at: "door" };

/** Whether this deployment asks for a code after the password. */
export function asksForACode(boot: Pick<Bootstrap, "authModes">): boolean {
  return boot.authModes.includes("password+code");
}

/**
 * Whether this deployment lets an account that has never had a password set
 * one up with an emailed code.
 *
 * A named function beside [`asksForACode`], which is the established shape
 * for reading `authModes`. It decides one thing: whether the password form
 * draws the one line under it at all. A deployment that cannot send mail
 * draws no line and has one way in, a username and a password.
 *
 * **It is the union of the two conditions it replaced**, because
 * [`canSignUp`] is `billingUrl` *and* this. So the line is drawn wherever
 * either of the two it merges would have been.
 *
 * **It says nothing about the person in front of it**, and cannot. Who may
 * walk the way is `users.has_had_a_password`, which is a database fact the
 * client never sees — so the control is drawn for everybody and the server
 * answers everybody the same.
 */
export function canSetUpAnAccount(boot: Pick<Bootstrap, "authModes">): boolean {
  return boot.authModes.includes("code+password");
}

/**
 * Whether this deployment signs people in with an emailed code and nothing
 * else.
 *
 * A fourth named function beside [`asksForACode`] and [`canSetUpAnAccount`],
 * and the one that decides which door is drawn at all — see [`atTheDoor`].
 *
 * **`code` is not `code+password` and not the second step of
 * `password+code`.** Three tokens, one word apart, and the server holds them
 * apart for exactly this reason: a client that read `includes("code")` as
 * *this deployment sends codes* would draw a passwordless door on every
 * installation with a relay. The token is matched whole.
 */
export function signsInWithACode(boot: Pick<Bootstrap, "authModes">): boolean {
  return boot.authModes.includes("code");
}

/**
 * Whether this deployment signs people in with Google.
 *
 * **It says nothing about whether *this client* can walk it**, which is the
 * half a caller has to add. Google is a browser redirect and an installed
 * app has nowhere to receive one — `Connect`'s proxy branch already says so
 * in those words — so the button is drawn where [`inABrowser`] is true and
 * nowhere else. The server offers the way; the client knows whether it has
 * a browser.
 */
export function signsInWithGoogle(boot: Pick<Bootstrap, "authModes">): boolean {
  return boot.authModes.includes("google");
}

/**
 * Whether this deployment's door is the passwordless one.
 *
 * **One question asked once**, rather than two conditions spread over the
 * card. A deployment offering either `code` or `google` is one where the
 * password form is the wrong first thing to draw: it holds no password worth
 * asking for, and a username field would be a dead end somebody types into
 * before reading anything.
 *
 * It is `||` rather than `&&` on purpose. A deployment standing `google`
 * alone has no email door and still must not draw a password form; one
 * standing `code` alone has no Google button and the same is true.
 */
export function atTheDoor(boot: Pick<Bootstrap, "authModes">): boolean {
  return signsInWithACode(boot) || signsInWithGoogle(boot);
}

/**
 * Whether this deployment is the product that is **sold**, which is a
 * different question from how you sign in to it.
 *
 * `billingUrl` is the one signal, read off `/bootstrap` and never guessed
 * at — the same seam `canSignUp` above forks on and the same one `Gate`
 * mounts the onboarding behind. `deploymentMode()` is hardcoded
 * `"self-hosted"` and answers every deployment wrongly.
 *
 * **It exists because `atTheDoor` was used for it and they are not the
 * same.** A deployment offering `code` or `google` is one where a password
 * form is the wrong thing to draw; that is a fact about *how* somebody gets
 * in. Whether the screen may say *Your coding agents, always on* over a
 * tower is a fact about *what this is*. A self-hosted installation
 * configured for emailed codes answers yes to the first and no to the
 * second, and reading the first for the second put cloud marketing — *a
 * machine that stays awake when your laptop doesn't* — on a self-hoster's
 * own door, where the build before this release said *on your own
 * servers*.
 */
export function isTheCloud(boot: Pick<Bootstrap, "billingUrl">): boolean {
  return !!boot.billingUrl;
}

/**
 * Whether the door has moved past the one page.
 *
 * [`pastThePassword`]'s counterpart for the passwordless door, and asked for
 * its reason: the heading belongs to the step.
 */
export function atTheCode(door: Door): boolean {
  return door.at === "sent";
}

/**
 * Whether this deployment lets a stranger make an account.
 *
 * **Two conditions, and both are the server's.** `billingUrl` is what the
 * approved design turns the whole of the cloud half on — one flag rather than
 * three, because a deployment that can take money is a deployment that can
 * sell organisations and wants strangers to sign up. `code+password` is the
 * way in a signed-up account walks, so a deployment that cannot finish one
 * would take an address, make an account and then dead-end.
 *
 * `api::auth::signup_is_offered` asks exactly these two, and refuses with
 * `NO_SIGNUP_HERE` where they do not hold. Asking them here before
 * [`setUpAnAccount`] calls that endpoint is the same rule one layer up: a
 * self-hosted installation would take the refusal and turn a working door
 * into an error, so the call is not made there at all.
 *
 * **It decides a request, not a screen.** It used to draw a second line
 * under the password form; that line is deleted and the surviving one is
 * drawn on [`canSetUpAnAccount`], which this implies. So a deployment that
 * sells gains nothing on screen and one that does not loses nothing.
 *
 * **It says nothing about the person in front of it**, and cannot: whether
 * that address already has an account is something only the server knows, and
 * it deliberately will not say. The same sequence runs for everybody and the
 * server answers everybody the same.
 */
export function canSignUp(boot: Pick<Bootstrap, "authModes" | "billingUrl">): boolean {
  return !!boot.billingUrl && canSetUpAnAccount(boot);
}

/**
 * The ways whose end is a demonstration that somebody holds the address.
 *
 * `Way::proves_email() && !only_without_a_password()`, evaluated over the
 * five ways the server declares and written down rather than derived because
 * a client has no steps to read them off.
 *
 * **`code+password` is deliberately not in it.** It proves an address, and
 * only an account that has **never had a password** may walk it — so it is no
 * use to the colleague who already has one. That is [`canSetUpAnAccount`]'s
 * question, and merging the two would strand every invitation sent to an
 * existing account on a deployment standing only that way.
 *
 * `ui/config/invite-door-port.test.ts` derives the same set from the steps
 * each way is made of in `crates/ft-server/src/auth/policy.rs`, so a sixth
 * way is a red suite on the commit that adds it.
 */
const PROVES_AN_ADDRESS = ["password+code", "code", "google"];

/**
 * Whether anybody who already has an account here could prove their address.
 *
 * A third named function beside [`asksForACode`] and [`canSetUpAnAccount`],
 * because it is a third question. The desk's People pane asks it to decide
 * whether to draw *Invite somebody* at all: an invitation becomes a
 * membership at the moment the address is proven, so a deployment where
 * nobody could ever prove one would strand every invitation written on it.
 *
 * **Nothing on the phone calls it**, and it is here anyway because this file
 * and `mobile/src/api/signin.ts` are one file: `signin-copy-port.test.ts`
 * compares them whole, bar the header and the import, so a reading of
 * `authModes` that lived on one client only would be a fork of the
 * sequencer rather than an export. `docs/which-surface.md` is why there is
 * no caller there — *"Mobile reads and starts work. It writes no access of
 * any kind."*
 *
 * **It is not [`asksForACode`], and for a while it could not be told from
 * it.** That one asks whether the password form has a second step; this one
 * asks whether finishing a way demonstrates control of a mailbox. Both read
 * `password+code` and nothing else, and the note that stood here said they
 * *would come apart the day Google is implemented*. They did, in 0.92.0, and
 * this one was not moved: on `FIRETOWER_AUTH_METHODS=code,google` — the
 * hosted product, which has no password door in it at all — it answered
 * false, the People pane fell back to *Add a person*, and an owner was asked
 * to choose a colleague's username and hand over a password this deployment
 * never issues.
 *
 * **A transcription of a server rule, and now a checked one.**
 * `SignIn::can_prove_an_address` asks `Way::proves_email() &&
 * completable(there) && !only_without_a_password()` over the ways this
 * deployment offers. `/bootstrap` has already applied the middle term by the
 * time `authModes` arrives here, and [`PROVES_AN_ADDRESS`] is the other two —
 * held to `policy.rs` by `ui/config/invite-door-port.test.ts` rather than to
 * a comment, which is what the paragraph this replaces lacked.
 *
 * **One gap is left open deliberately.** `SignIn::ways_offered` has a
 * last-resort branch that advertises ways nothing here can finish, loudly,
 * rather than an empty list; in that state the server answers false and this
 * answers true, and the sheet takes the server's refusal at submit. Closing
 * it needs a first-class field beside `authModes`, as `MailSettings.available`
 * is for mail — written down and ticketed, not made here.
 *
 * **It says nothing about the person at the address**, and cannot. Which of
 * the two questions applies depends on whether that address has an account,
 * which only the server knows — so the pane draws the control when either
 * this or [`canSetUpAnAccount`] is true and takes the refusal at submit.
 */
export function canProveAnAddress(boot: Pick<Bootstrap, "authModes">): boolean {
  return PROVES_AN_ADDRESS.some((way) => boot.authModes.includes(way));
}

/**
 * Whether the door has moved past the password field.
 *
 * Three of the five states replace the form rather than annotating it. Asked
 * as a function because the screen asks it once and a test asks it of every
 * state.
 */
export function pastThePassword(door: Door): boolean {
  return (
    door.at === "code" ||
    door.at === "no-address" ||
    door.at === "cannot-send" ||
    settingUp(door)
  );
}

/**
 * Whether the door is somewhere in the first sign-in.
 *
 * Three screens, one card, whichever of the two things the first press did:
 * signing up is the first sign-in with one request in front of it, which is
 * the whole argument for the shape. `Connect`'s `Who` asks this to decide
 * whether `FirstStep` is what draws.
 */
export function settingUp(door: Door): boolean {
  return (
    door.at === "first-address" ||
    door.at === "first-code" ||
    door.at === "first-password"
  );
}

/** Where setting an account up starts, on either kind of deployment. */
export const AT_THE_ADDRESS: Door = { at: "first-address" };

/** How long a code is worth, as the sentence under the field says it. */
export const minutes = (seconds: number) => Math.max(1, Math.round(seconds / 60));

/**
 * The password step.
 *
 * On a deployment that has not asked for a code this is `signIn` and nothing
 * else: no extra request, no intermediate state, nothing to flicker.
 */
export async function knock(
  url: string,
  boot: Pick<Bootstrap, "authModes">,
  username: string,
  password: string,
): Promise<Door> {
  if (asksForACode(boot)) return (await askAfterAPassword(url, username, password)).door;

  const out = await signIn(url, username, password);
  if (out.ok) return admitted(out);
  // **The one place this client reads `NEEDS_A_CODE`.** `/bootstrap` is read
  // before anybody types, so arriving here means the deployment changed under
  // an open door. Walking the step it is asking for is the answer; telling
  // somebody to update a client that already knows how is the defect this
  // ticket was opened for.
  if (out.why === NEEDS_A_CODE) return (await askAfterAPassword(url, username, password)).door;
  return { at: "password", said: out.why };
}

/**
 * Answer the code.
 *
 * Takes the door rather than a challenge id, because a wrong code goes back
 * to the same form with one more guess spent and everything else unchanged.
 */
export async function answer(url: string, door: CodeDoor, code: string): Promise<Door> {
  const out = await post(url, "/api/v1/auth/challenge/answer", {
    challenge: door.challenge,
    code: code.trim(),
  });

  if (out.ok) {
    const body = out.body as SignedIn;
    if (!body?.token) return { at: "password", said: NO_TOKEN };
    return {
      at: "in",
      token: body.token,
      user: body.user?.username ?? "",
      mustChangePassword: !!body.user?.mustChangePassword,
    };
  }

  // Wrong, with guesses left: the same form, one fewer. The count is this
  // client's own — see `triesLeft` in `ui/signin-copy.ts`.
  if (out.why === WRONG_CODE) {
    return { ...door, said: WRONG_CODE, left: Math.max(0, (door.left ?? GUESSES) - 1) };
  }

  // The three that end the attempt. All of them say *enter your password
  // again*, so that is where the door goes, carrying the sentence that
  // explains why it moved. Leaving somebody on a code form whose challenge
  // the server has thrown away is the stranding this ticket names.
  if (out.why === OUT_OF_GUESSES || out.why === CODE_EXPIRED || out.why === CHALLENGE_UNKNOWN) {
    return { at: "password", said: out.why };
  }

  // Nothing answered at all: the challenge is untouched, so the form stays
  // and the engine's own words go under it. Anything the server refused for a
  // reason this build does not know ends the attempt, like the three above.
  if (out.status === undefined) return { ...door, said: out.why };
  return { at: "password", said: out.why };
}

/**
 * Ask for another code.
 *
 * **A success replaces the challenge and keeps the guess count.**
 * `challenge::open` carries wrong guesses across codes on purpose — without
 * that, asking again would buy another five — so a client that reset the
 * counter here would promise guesses the server will not honour.
 *
 * **A refusal keeps the challenge.** `open_for` puts the account's entry back
 * untouched when it is over its allowance, so the code already in somebody's
 * inbox still works and the form they are looking at is still the right one.
 * The same is true of a request that never arrived.
 */
export async function again(
  url: string,
  door: CodeDoor,
  username: string,
  password: string,
): Promise<Door> {
  const { door: fresh, status } = await askAfterAPassword(url, username, password);
  if (fresh.at === "code") return { ...fresh, said: ANOTHER_CODE_SENT, left: door.left };
  if (fresh.at === "password" && (fresh.said === TOO_MANY_CODES || status === undefined)) {
    return { ...door, said: fresh.said };
  }
  return fresh;
}

/**
 * Sign in on the password alone, from [`no-address`].
 *
 * The server's refusal is explicit that `POST /auth/login` will admit this
 * account, because `create_first_admin` never asks for an address and
 * refusing would shut out the one account that could add one. Honouring that
 * is this function; printing the sentence and offering nothing would make it
 * a lie.
 */
export async function onward(url: string, username: string, password: string): Promise<Door> {
  const out = await signIn(url, username, password);
  return out.ok ? admitted(out) : { at: "password", said: out.why };
}

/**
 * Ask for a first-sign-in code.
 *
 * **A success here says nothing about whether a code went.** The server
 * answers the same body for an address with an invited account waiting and
 * for one it has never heard of, so this moves to the code form either way
 * and the sentence under it is conditional. Anything else would make this
 * endpoint a way to ask which addresses exist.
 *
 * **It is five outcomes, not two, and only the first two are commonly
 * imagined.** `api::auth::first_signin` builds one answer before any lookup
 * and returns it for: no account at that address, over the allowance, mail
 * not configured, the message could not be built, and the send failed. The
 * last four are invisible to everybody but an operator reading logs, which
 * is why `codeMaybeSent` names the address — a typo is the one of the five
 * that the person in front of the screen can fix.
 *
 * **There are two allowances here and only one of them is a refusal**, which
 * is the thing to get straight before changing this.
 *
 * The *account's* allowance is not. `challenge::open` lets one account be
 * sent five codes per window, and asking past that answers `Ok` like the
 * rest — one of the five outcomes above, invisible to everybody but an
 * operator. Saying so would be saying which addresses have an account
 * waiting.
 *
 * The *network address's* is. `auth::first_signins` bounds how many codes
 * one address may ask for, and past it the server answers **429
 * `TooManyFirstCodes`**, which lands in the refusal branch below and is
 * drawn under the field. It is safe to say out loud for the reason the other
 * one is not: it is decided entirely by requests this caller made, so it is
 * identical for every address they try. **Only a deployment that signs
 * people up answers it** — the budget sits behind `billing.is_on()`, so no
 * self-hosted Firetower reaches it.
 *
 * Neither is `TOO_MANY_CODES`, which belongs to `password+code`: there
 * `api::auth::challenge` raises it as an `ErrorCode::Unauthorized` and the
 * door drops back to the password form. The two were transposed once in
 * review and the transposition is easy — both paths email an eight-digit
 * code and both call `challenge::open`.
 *
 * So the refusal branch below is reached by `NO_FIRST_SIGNIN_HERE`, by an
 * address `check_address` would not take, by the transport, and now by the
 * network budget.
 */
export async function askForAFirstCode(url: string, email: string): Promise<Door> {
  const typed = email.trim();
  const out = await post(url, "/api/v1/auth/first-signin", { email: typed });
  if (!out.ok) return { at: "first-address", said: out.why };
  const body = out.body as { expiresInSeconds?: number };
  return { at: "first-code", email: typed, expiresInSeconds: body?.expiresInSeconds ?? 0 };
}

/**
 * Make an account from an address, and ask for its first code.
 *
 * **Two requests, and the second one is the shipped path untouched.**
 * `POST /auth/signup` writes an account with no password and no membership;
 * `POST /auth/first-signin` is then what sends the code, which is why this
 * ends on the same `first-code` state the invitation path does. The server
 * deliberately does not send the code itself — the expiry the sentence under
 * the field quotes comes back from the second request, and an endpoint that
 * answered anything about the address would be the oracle the first one
 * exists to shut.
 *
 * **A refusal from either goes back to the address**, which is the screen it
 * was asked from and the only one there is. It used to go back to a second
 * address screen whose sub-head was written for a stranger; there is one
 * screen now and it says nothing either kind of reader has to disown.
 *
 * **A success says nothing about what was found.** The first request answers
 * 202 for an address with no account, for one that has an account and for one
 * that has a password, in body, status and elapsed time alike. So does the
 * second. What differs is only whether a message arrives, which is a fact
 * about a mailbox this client cannot see.
 *
 * **Not called directly by a screen.** [`setUpAnAccount`] is what the one
 * line under the password form reaches, and it is what keeps this off a
 * self-hosted installation.
 */
export async function signUp(url: string, email: string): Promise<Door> {
  const typed = email.trim();
  const made = await post(url, "/api/v1/auth/signup", { email: typed });
  if (!made.ok) return { at: "first-address", said: made.why };

  const next = await askForAFirstCode(url, typed);
  if (next.at === "first-code") return { ...next, viaSignup: true };
  return next;
}

/**
 * The first press on the address screen, whichever deployment this is.
 *
 * **One control, one sequence, and the fork is a deployment flag.** The two
 * lines under the password form were merged into one, and this is where the
 * question the second of them used to ask went. The person is never shown
 * it and is never asked it:
 *
 * * `billingUrl` set — Firetower Cloud. `POST /auth/signup` and then
 *   `POST /auth/first-signin`. Signup makes an account where there is none
 *   and answers identically where there is one, so the pair is correct for
 *   somebody who was invited and for a stranger with no branch between them.
 * * `billingUrl` null, `code+password` offered — self-hosted with mail.
 *   `POST /auth/first-signin` alone. **`signup` must not be called here**:
 *   `api::auth::signup_is_offered` refuses it with `NO_SIGNUP_HERE`, and a
 *   client that asked anyway would turn a working invitation screen into an
 *   error for every self-hoster. [`canSignUp`] is the same pair of questions
 *   that endpoint asks, read before anything is sent.
 * * `code+password` not offered — self-hosted without mail. This is
 *   unreachable: `canSetUpAnAccount` is false, so the line is not drawn.
 *
 * **Which sentence the code screen then carries follows from this and not
 * from the person.** `viaSignup` is set only on the first branch, and
 * `codeSentTo` against `codeMaybeSent` is what it chooses. On a self-hosted
 * installation no account is created, so *a code is on its way* would be
 * false for an address that has none.
 *
 * It takes `boot` rather than a boolean so that the rule is read off
 * `/bootstrap` in one place. A caller that passed its own flag would be a
 * second answer to a question the server has already answered.
 */
export async function setUpAnAccount(
  url: string,
  boot: Pick<Bootstrap, "authModes" | "billingUrl">,
  email: string,
): Promise<Door> {
  return canSignUp(boot) ? signUp(url, email) : askForAFirstCode(url, email);
}

/**
 * Ask for another code, from the code form.
 *
 * **It exists to carry `viaSignup` across**, which is the one thing
 * [`askForAFirstCode`] cannot do: that function is handed an address and has
 * no way to know which door the address came through, so a resend would
 * quietly put the hedged sentence under a screen that had the plain one. A
 * rule in the sequencer rather than a spread at the call site, for this
 * file's whole reason.
 *
 * **It does not sign anybody up again.** The account exists by now; asking
 * again is the first-sign-in endpoint and nothing else.
 */
export async function anotherFirstCode(url: string, door: FirstCodeDoor): Promise<Door> {
  const next = await askForAFirstCode(url, door.email);
  if (next.at === "first-code" && door.viaSignup) return { ...next, viaSignup: true };
  return next;
}

/**
 * Answer a first-sign-in code.
 *
 * **Every refusal keeps the form**, which is the opposite of [`answer`]'s
 * three-of-four. There the sentence said whether the attempt was over; here
 * the server deliberately will not, so the only honest thing to do is leave
 * somebody where the remedy is — the *Send another code* control is on this
 * screen.
 *
 * That is the whole of the difference between the two halves of this path:
 * **this one keeps the form on every refusal, and
 * [`askForAFirstCode`] has no refusal to keep it for.**
 */
export async function answerFirstCode(
  url: string,
  door: FirstCodeDoor,
  code: string,
): Promise<Door> {
  const out = await post(url, "/api/v1/auth/first-signin/answer", {
    email: door.email,
    code: code.trim(),
  });
  if (!out.ok) return { ...door, said: out.why };

  const body = out.body as { setup?: string; expiresInSeconds?: number };
  if (!body?.setup) return { ...door, said: NO_SETUP };
  return {
    at: "first-password",
    setup: body.setup,
    expiresInSeconds: body.expiresInSeconds ?? 0,
  };
}

/**
 * Choose the first password, and be signed in.
 *
 * **The handle is spent whether or not this works**, so a refusal that is
 * not about the password itself ends the attempt and goes back to the
 * address. A password the server would not take — too short — is refused
 * before the handle is touched, so that one stays on the form.
 *
 * **The two fields are compared here**, before anything is sent. The server
 * is never given the second one, so this is the only thing between a typo
 * and an account whose password nobody knows. It lives in the sequencer
 * rather than in the card for this file's whole reason: a rule in here is a
 * pure function a test can drive, and a rule in a handler is a thing
 * somebody has to click.
 */
export async function chooseFirstPassword(
  url: string,
  door: FirstPasswordDoor,
  password: string,
  again: string,
): Promise<Door> {
  if (password !== again) return { ...door, said: PASSWORDS_DIFFER };

  const out = await post(url, "/api/v1/auth/first-signin/password", {
    setup: door.setup,
    password,
  });

  if (out.ok) {
    const body = out.body as SignedIn;
    if (!body?.token) return { at: "password", said: NO_TOKEN };
    return {
      at: "in",
      token: body.token,
      user: body.user?.username ?? "",
      // Never true on this path: the password was chosen by the person it
      // belongs to, so there is nothing to replace. Read off the response
      // rather than assumed, because assuming it would be a second place
      // that has to agree with the server.
      mustChangePassword: !!body.user?.mustChangePassword,
    };
  }

  // The handle has gone: spent, expired, or lost to a restart. Starting
  // again is the remedy and it begins at the address.
  if (out.why === FIRST_SIGNIN_OVER) return { at: "first-address", said: out.why };

  // Anything else — too short, the two differ, the account changed under
  // them — leaves the fields where they are with the reason under them.
  return { ...door, said: out.why };
}

/* ── The one page: an address and a code, or Google ──────────────────── */

/**
 * Ask for a sign-in code.
 *
 * **A success here says nothing about what was found, and this door has one
 * more thing to be quiet about than [`askForAFirstCode`] does.** That one
 * answers identically for an address with an invited account and one it has
 * never heard of. This one, on a deployment that signs people up, *creates*
 * an account for an address it does not know — so it must also not say
 * which addresses it already had. The server builds one answer before any
 * lookup; this moves to the code form on every one of them.
 *
 * The refusal branch is reached by an address `check_address` would not
 * take, by `NO_CODE_SIGNIN_HERE` where the deployment changed under an open
 * page, by the network budget's 429, and by the transport.
 */
export async function askForACode(url: string, email: string): Promise<Door> {
  const typed = email.trim();
  const out = await post(url, "/api/v1/auth/code", { email: typed });
  if (!out.ok) return { at: "door", said: out.why };
  const body = out.body as { expiresInSeconds?: number };
  return { at: "sent", email: typed, expiresInSeconds: body?.expiresInSeconds ?? 0 };
}

/**
 * Ask for another one.
 *
 * **It keeps the form on a refusal**, which is [`anotherFirstCode`]'s rule
 * and for its reason: the code already in somebody's inbox still works when
 * the server is over its allowance, so dropping them back to the address
 * would throw away a code that is fine.
 */
export async function anotherCode(url: string, door: SentDoor): Promise<Door> {
  const next = await askForACode(url, door.email);
  if (next.at === "sent") return { ...next, said: ANOTHER_CODE_SENT };
  if (next.at === "door") return { ...door, said: next.said };
  return next;
}

/**
 * Answer it, and be signed in.
 *
 * **Every refusal keeps the form**, which is [`answerFirstCode`]'s rule and
 * the opposite of [`answer`]'s three-of-four. The server will not say
 * whether a guess was spent — it answers one sentence for six states — so
 * the only honest thing to do is leave somebody where the remedy is, and
 * *Send another code* is on this screen.
 */
export async function answerACode(url: string, door: SentDoor, code: string): Promise<Door> {
  const out = await post(url, "/api/v1/auth/code/answer", {
    email: door.email,
    code: code.trim(),
  });
  if (!out.ok) return { ...door, said: out.why };

  const body = out.body as SignedIn;
  if (!body?.token) return { at: "door", said: NO_TOKEN };
  return {
    at: "in",
    token: body.token,
    user: body.user?.username ?? "",
    // Never true on this path — nobody chose this account a password — and
    // read off the response rather than assumed, because assuming it is a
    // second place that has to agree with the server.
    mustChangePassword: !!body.user?.mustChangePassword,
  };
}

/**
 * Where to send the browser for Google, or a refusal to draw.
 *
 * **It answers a URL and navigates nothing.** Leaving the page is the
 * caller's act, so that a test can drive the whole sequence without a
 * `location` to assign to — which is this file's rule and is the only
 * reason any of it is testable.
 */
export async function startGoogle(url: string, backTo: string): Promise<Leaving> {
  const out = await post(url, "/api/v1/auth/google/start", { backTo });
  if (!out.ok) return { go: false, door: { at: "door", said: out.why } };
  const body = out.body as { authorizeUrl?: string };
  if (!body?.authorizeUrl) return { go: false, door: { at: "door", said: NO_GOOGLE_URL } };
  return { go: true, to: body.authorizeUrl };
}

/**
 * Either somewhere to go, or the door to go back to.
 *
 * **A `Door` rather than a sentence, so the card never builds one.** Every
 * state this flow can be in is constructed in this file, which is what lets
 * a test drive the whole sequence — and `connect-stages.test.ts` reads
 * `Connect.tsx` for `{ at: "…" }` literals to find the card's own stages, so
 * a door built there is a stage that does not exist.
 */
export type Leaving = { go: true; to: string } | { go: false; door: Door };

/**
 * The query parameters a finished Google round trip lands with.
 *
 * **Declared on the server and quoted here**, like the refusals above:
 * `api::auth::HANDLE` and `api::auth::PROBLEM` are what the callback
 * appends, and a client that spelt either differently would be a sign-in
 * that silently never completes. `signin-copy-port.test.ts` reads the Rust.
 */
export const GOOGLE_HANDLE = "ftGoogle";
export const GOOGLE_PROBLEM = "ftGoogleProblem";

/**
 * What a page should do about the query string it was loaded with.
 *
 * **A pure function of the search string**, so the one piece of this flow
 * that is about a URL can be driven in a test without a browser. The caller
 * strips the parameter afterwards — see [`landedFromGoogle`]'s note.
 */
export type Landed =
  | { what: "nothing" }
  | { what: "claim"; handle: string }
  /** The door to go back to, built here for [`Leaving`]'s reason. */
  | { what: "problem"; door: Door };

/**
 * Read what the Google callback left in the address bar.
 *
 * **The handle has to be taken out of the URL by whoever acts on this.** It
 * is spent on first use, so a page that reloaded with it still there would
 * answer *this sign-in has expired* to somebody who had just signed in
 * successfully — and until it is stripped it sits in history and in any
 * referrer the page sends.
 *
 * **A token is turned into a sentence here rather than carried as one.**
 * The server sends `refused`, `expired` or `domain` and not prose, because
 * this value travels in a URL anybody can edit: a sentence would let
 * somebody put their own words on this Firetower's sign-in page with a
 * link. Anything this build does not recognise reads as `refused`, which is
 * the sentence that offers the other way in.
 */
export function landedFromGoogle(search: string): Landed {
  const q = new URLSearchParams(search.startsWith("?") ? search.slice(1) : search);
  const handle = q.get(GOOGLE_HANDLE);
  if (handle) return { what: "claim", handle };
  const problem = q.get(GOOGLE_PROBLEM);
  if (!problem) return { what: "nothing" };
  const said =
    problem === "expired"
      ? GOOGLE_SIGNIN_OVER
      : problem === "domain"
        ? GOOGLE_DOMAIN_NOT_ACCEPTED
        : GOOGLE_DID_NOT_SIGN_YOU_IN;
  return { what: "problem", door: { at: "door", said } };
}

/**
 * Trade the handle the redirect carried for a session.
 *
 * A refusal goes back to the door rather than staying anywhere, because
 * there is no form to stay on: whatever went wrong, the next thing to do is
 * press the button again.
 */
export async function claimGoogle(url: string, handle: string): Promise<Door> {
  const out = await post(url, "/api/v1/auth/google/claim", { handle });
  if (!out.ok) return { at: "door", said: out.why };

  const body = out.body as SignedIn;
  if (!body?.token) return { at: "door", said: NO_TOKEN };
  return {
    at: "in",
    token: body.token,
    user: body.user?.username ?? "",
    mustChangePassword: !!body.user?.mustChangePassword,
  };
}

/**
 * The password check and the send, as a door state and what answered it.
 *
 * **Named for the step before it rather than for the code**, because
 * [`askForACode`] above is a different request on a different way in: this
 * one is `POST /auth/challenge`, which checks a password first, and that one
 * is `POST /auth/code`, which asks for nothing. The two were both called
 * *ask for a code* for one commit and the compiler is what noticed.
 */
async function askAfterAPassword(
  url: string,
  username: string,
  password: string,
): Promise<{ door: Door; status?: number }> {
  const out = await post(url, "/api/v1/auth/challenge", {
    username: username.trim(),
    password,
  });

  if (out.ok) {
    const body = out.body as { challenge?: string; sentTo?: string; expiresInSeconds?: number };
    if (!body?.challenge) return { door: { at: "password", said: NO_CHALLENGE }, status: 200 };
    return {
      door: {
        at: "code",
        challenge: body.challenge,
        sentTo: body.sentTo ?? "",
        expiresInSeconds: body.expiresInSeconds ?? 0,
      },
      status: 200,
    };
  }

  const { why, status } = out;
  if (why === NO_ADDRESS_TO_SEND_TO) return { door: { at: "no-address", said: why }, status };
  if (why === COULD_NOT_SEND) return { door: { at: "cannot-send", said: why }, status };
  // The deployment stopped asking for codes between `/bootstrap` and here.
  // The password is already in hand and is now the whole of the way in.
  if (why === NO_CODE_NEEDED) return { door: await onward(url, username, password), status };
  return { door: { at: "password", said: why }, status };
}

type SignedIn = { token?: string; user?: { username?: string; mustChangePassword?: boolean } };

const admitted = (out: {
  token: string;
  user: string;
  mustChangePassword: boolean;
}): Door => ({
  at: "in",
  token: out.token,
  user: out.user,
  mustChangePassword: out.mustChangePassword,
});

/**
 * Two sentences for answers the contract says cannot happen.
 *
 * `probe.ts` already draws the first of them for the same reason: a 200 whose
 * body is missing its one required field is a server that is not the server
 * it claims to be, and saying so beats signing somebody in with nothing.
 */
const NO_TOKEN = "no token came back";
const NO_CHALLENGE = "no challenge came back";
const NO_SETUP = "no setup handle came back";
const NO_GOOGLE_URL = "no address to send you to came back";

type Answered = { ok: true; body: unknown } | { ok: false; why: string; status?: number };

/** An absent `status` means nothing answered, which is a different state. */
async function post(url: string, path: string, body: unknown): Promise<Answered> {
  let res: Response;
  try {
    res = await fetch(`${url}${path}`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    });
  } catch (e) {
    return { ok: false, why: String((e as Error)?.message ?? e) };
  }
  const read = await res.json().catch(() => null);
  if (!res.ok) {
    return {
      ok: false,
      why: read?.message ?? `signing in failed (${res.status})`,
      status: res.status,
    };
  }
  return { ok: true, body: read };
}
