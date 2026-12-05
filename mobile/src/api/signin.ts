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
  NEEDS_A_CODE,
  NO_ADDRESS_TO_SEND_TO,
  NO_CODE_NEEDED,
  OUT_OF_GUESSES,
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

/** Whether this deployment asks for a code after the password. */
export function asksForACode(boot: Pick<Bootstrap, "authModes">): boolean {
  return boot.authModes.includes("password+code");
}

/**
 * Whether the door has moved past the password field.
 *
 * Three of the five states replace the form rather than annotating it. Asked
 * as a function because the screen asks it once and a test asks it of every
 * state.
 */
export function pastThePassword(door: Door): boolean {
  return door.at === "code" || door.at === "no-address" || door.at === "cannot-send";
}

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
  if (asksForACode(boot)) return (await askForACode(url, username, password)).door;

  const out = await signIn(url, username, password);
  if (out.ok) return admitted(out);
  // **The one place this client reads `NEEDS_A_CODE`.** `/bootstrap` is read
  // before anybody types, so arriving here means the deployment changed under
  // an open door. Walking the step it is asking for is the answer; telling
  // somebody to update a client that already knows how is the defect this
  // ticket was opened for.
  if (out.why === NEEDS_A_CODE) return (await askForACode(url, username, password)).door;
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
  const { door: fresh, status } = await askForACode(url, username, password);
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

/** The password check and the send, as a door state and what answered it. */
async function askForACode(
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
