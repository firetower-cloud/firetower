/**
 * Finding out whether there is a Firetower at an address, and what it is.
 *
 * `GET /api/v1/bootstrap` is unauthenticated and cheap, which is what makes it
 * the right first move: the client can name the organisation, the version and
 * how to sign in **before** it asks anybody for a password. Typing the address
 * of the wrong company's Firetower should be caught by reading its name, not by
 * handing it your credentials and seeing what happens.
 *
 * Ported from `desktop/src/probe.ts`, with one branch deliberately gone.
 *
 * ## There is no "refused" here
 *
 * The desktop has a third outcome between *reachable* and *not*: a server that
 * answered but would not talk to the app, because a webview's pages have an
 * origin and the control plane's CORS allowlist may not contain it. React
 * Native's `fetch` is not a browser — it sends no `Origin` and enforces no
 * same-origin policy — so that state cannot occur, and the `no-cors` probe the
 * desktop uses to tell the two apart has nothing to tell apart.
 *
 * This also means `CLIENT_ORIGINS` in `ft-server` needs no new entry for the
 * phone. Worth writing down, because it is the first thing anybody will ask.
 */
export type Bootstrap = {
  version: string;
  eventsPath: string;
  /**
   * Which Firetower this is, independent of its address **and of any
   * organisation on it**. The field to key local state on.
   */
  installationId?: string | null;
  /**
   * Deprecated on the server, and read here only as a fallback for a control
   * plane too old to answer `installationId`. It is the installation's
   * *organisation* id, which stops being an answer to "which Firetower is
   * this" the moment an installation has two organisations.
   */
  serverId?: string | null;
  organization?: string | null;
  authModes: string[];
  /**
   * Where somebody pays for an organisation, where this deployment sells
   * them.
   *
   * **Read by `signin.ts`, which is a port of the desk's, and drawn by
   * nothing here.** Signing up is web-only for now, so the phone's door has
   * no signup line — the field is declared because the two sequencers are one
   * file and `signin-copy-port.test.ts` compares them whole.
   *
   * Null on every self-hosted Firetower, and absent from a control plane
   * older than this release.
   */
  billingUrl?: string | null;
};

/**
 * Which Firetower this is, as this client files it.
 *
 * The port of `desktop/src/probe.ts`'s `firetowerId`, and the same three
 * sources in the same order: the installation's own id, then the
 * installation's organisation id for a server too old to have one, then the
 * address for a server that has neither because it has not finished setting
 * up.
 *
 * **An address this phone already knows keeps the key it was filed under.**
 * The token for it is in the Keychain under that key (`native/servers.ts`'s
 * `slot`) and `api/identity.ts` builds the cache identity from it, so
 * re-connecting to a Firetower already in the registry has to land on the
 * same row. The upgrade happens for connections made from here on.
 */
export function firetowerId(
  at: Pick<Bootstrap, "installationId" | "serverId">,
  url: string,
  known: readonly { url: string; serverId: string }[],
): string {
  const already = known.find((s) => s.url === url);
  if (already) return already.serverId;
  return at.installationId || at.serverId || url;
}

export type Reached =
  | { ok: true; url: string; at: Bootstrap }
  | { ok: false; why: "unreachable" | "not-firetower" | "too-old"; detail: string };

/**
 * The oldest control plane this app can talk to.
 *
 * Its own floor, not the desktop's. The desktop's 0.34.1 is about the
 * cross-origin headers a webview needs, which this client does not; the phone's
 * floor is whichever version first carries device registration for push, since
 * below it the app connects and works but can never tell you anything.
 */
export const MIN_SERVER = "0.34.1";

/**
 * Firetower Cloud, which is where the phone looks first.
 *
 * **The one address this app knows without being told.** Every other
 * Firetower is somebody's own and has to be typed, which is the whole
 * argument at the top of `app/connect.tsx` — a code carries no address and
 * there is nowhere to look one up that would not be a hosted service holding
 * every install's whereabouts. The cloud is the exception for the plain
 * reason that it *is* that hosted service, so its address is not a lookup.
 *
 * It is reached through [`reach`] like any other, so nothing about it is
 * assumed: what it offers at the door is whatever its own `/bootstrap`
 * answers, and a phone that cannot get to it says so and offers the address
 * field instead.
 */
export const CLOUD = "https://cloud.usefiretower.com";

/** `a` is at least `b`, reading the first three dotted numbers of each. */
export function atLeast(a: string, b: string): boolean {
  const num = (v: string) =>
    v
      .split(".")
      .slice(0, 3)
      .map((p) => parseInt(p, 10) || 0);
  const [x, y] = [num(a), num(b)];
  for (let i = 0; i < 3; i++) {
    if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0);
  }
  return true;
}

/**
 * What somebody typed, as a URL.
 *
 * A bare host is the common case — `ft-e1.tail9c2b.ts.net` is what Tailscale
 * shows you — so a scheme is added rather than demanded. `https` first, because
 * anything reachable over a mesh is usually behind a proxy that has a
 * certificate, and `http` after, because a laptop install is not.
 */
export function candidates(typed: string): string[] {
  const raw = typed.trim().replace(/\/+$/, "");
  if (!raw) return [];
  if (/^https?:\/\//i.test(raw)) return [raw];
  // A port on its own means a local install, which is never https.
  if (/^(localhost|127\.0\.0\.1|10\.0\.2\.2|\[::1\])(:\d+)?$/i.test(raw)) return [`http://${raw}`];
  return [`https://${raw}`, `http://${raw}`];
}

/** Whether this address is carried in the clear. Said out loud, never blocked. */
export const cleartext = (url: string) => url.startsWith("http://");

async function ask(url: string, signal: AbortSignal): Promise<Reached> {
  let res: Response;
  try {
    res = await fetch(`${url}/api/v1/bootstrap`, { signal, redirect: "follow" });
  } catch (e) {
    return { ok: false, why: "unreachable", detail: String((e as Error)?.message ?? e) };
  }

  if (!res.ok) return { ok: false, why: "not-firetower", detail: `answered ${res.status}` };

  try {
    const at = (await res.json()) as Bootstrap;
    // Something answered; whether it is a Firetower is a different question.
    if (typeof at.version !== "string" || !Array.isArray(at.authModes)) {
      return { ok: false, why: "not-firetower", detail: "that is not a Firetower" };
    }
    if (!atLeast(at.version, MIN_SERVER)) {
      return { ok: false, why: "too-old", detail: `Firetower ${at.version}` };
    }
    return { ok: true, url, at };
  } catch {
    return { ok: false, why: "not-firetower", detail: "that is not a Firetower" };
  }
}

/** Tries each candidate in turn and keeps the first that answers. */
export async function reach(typed: string, ms = 6000): Promise<Reached> {
  const tries = candidates(typed);
  if (tries.length === 0) return { ok: false, why: "not-firetower", detail: "nothing typed" };

  let last: Reached = { ok: false, why: "unreachable", detail: "nothing tried" };
  for (const url of tries) {
    const stop = new AbortController();
    const timer = setTimeout(() => stop.abort(), ms);
    try {
      const answer = await ask(url, stop.signal);
      if (answer.ok) return answer;
      last = answer;
      // A wrong scheme is worth retrying; a wrong server is not.
      if (answer.why !== "unreachable") return answer;
    } finally {
      clearTimeout(timer);
    }
  }
  return last;
}

/** Signs in with a password, against the endpoint that already exists. */
export async function signIn(
  url: string,
  username: string,
  password: string,
): Promise<
  | { ok: true; token: string; user: string; mustChangePassword: boolean }
  | { ok: false; why: string }
> {
  let res: Response;
  try {
    res = await fetch(`${url}/api/v1/auth/login`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ username, password }),
    });
  } catch (e) {
    return { ok: false, why: String((e as Error)?.message ?? e) };
  }

  const body = await res.json().catch(() => null);
  if (!res.ok) {
    return { ok: false, why: body?.message ?? `signing in failed (${res.status})` };
  }
  const token = body?.token ?? body?.session?.token;
  if (!token) return { ok: false, why: "no token came back" };

  // Carried out of here rather than asked for again. The password that was
  // just accepted may be a temporary one, and the gate on the server refuses
  // everything but four paths until it is replaced — so a client that threw
  // this away would sign somebody in and then show them a broken app.
  return {
    ok: true,
    token,
    user: body?.user?.username ?? username,
    mustChangePassword: !!body?.user?.mustChangePassword,
  };
}
