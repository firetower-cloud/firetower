/**
 * The generated client's one mutator, for a Mac that talks to several servers.
 *
 * `orval.config.ts` points every generated operation at a single `http`, and
 * this is it — which is how the desktop gets a **current backend**: a mutator
 * that read one base URL and one token from module scope, as the deleted web
 * console's did, is exactly what cannot work for N servers. Everything here is
 * a real request with the token that server minted; nothing is faked.
 */
import { servers, signedOut } from "~/servers";

export class ApiError extends Error {
  constructor(
    readonly code: string,
    message: string,
    readonly status: number,
  ) {
    super(message);
    this.name = "ApiError";
  }

  /** From a refusal, the way the web's client reads one. */
  static async from(res: Response): Promise<ApiError> {
    try {
      const body = (await res.json()) as { code?: string; message?: string };
      return new ApiError(body.code ?? "Internal", body.message ?? res.statusText, res.status);
    } catch {
      return new ApiError("Internal", res.statusText || "request failed", res.status);
    }
  }
}

/** Which server the generated client is talking to: a `serverId` from `/bootstrap`. */
let current: string | null = null;
export function useBackendId(id: string) {
  current = id;
}
export const currentBackend = () => current;

function here() {
  return servers().find((s) => s.serverId === current);
}

export const apiBase = () => here()?.url ?? "";
export const wsBase = () => apiBase().replace(/^http/, "ws");
export const token = () => here()?.token ?? "";
/* The web keeps its token in the browser; the desktop keeps one per server in
   the registry, so these are the web's names for things the desktop does elsewhere. */
export function rememberToken(_: string) {}
export function forgetToken() {}
/**
 * Whether a refusal means the session is over rather than this one request
 * being refused.
 *
 * Only `Unauthorized`. `Forbidden` is being told no about one thing and must
 * not end a session — on the web that mistake signed people out at random
 * while they typed, because a repository the token could not see answered the
 * same way as a session that had ended.
 *
 * Nothing here is exempt by path. The desktop signs in through `probe.ts`
 * with a plain `fetch`, so a wrong password never reaches this mutator and
 * cannot be read as a session ending underneath it.
 */
export const meansSignedOut = (code: string) => code === "Unauthorized";

/** Called by every generated operation as `http(url, init)`. */
export const http = async <T>(url: string, init: RequestInit = {}): Promise<T> => {
  const server = here();
  if (!server) throw new ApiError("NoServer", "no Firetower is selected", 0);

  const headers = new Headers(init.headers);
  if (!headers.has("content-type")) headers.set("content-type", "application/json");
  headers.set("authorization", `Bearer ${server.token}`);

  const res = await fetch(`${server.url}${url}`, { ...init, headers });
  if (!res.ok) {
    const error = await ApiError.from(res);

    // The token this Mac holds is no longer good — replaced in a browser,
    // reset by an administrator, signed out on another device, expired. Said
    // once, here, because this is the only place that sees every refusal.
    //
    // Without it each screen rendered the server's "sign in to use this
    // Firetower" in its own corner and the app went on drawing a dashboard
    // around them, with no way back to a password field short of forgetting
    // the server and typing its address again.
    //
    // **Only if the refused token is still the one held.** A changed password
    // ends every session and answers with a new token; a request that left
    // with the old one and is refused after the swap is not this client being
    // signed out, and treating it as one would throw the new token away.
    if (meansSignedOut(error.code) && here()?.token === server.token) signedOut(server.serverId);

    throw error;
  }
  if (res.status === 204 || res.headers.get("content-length") === "0") return undefined as T;
  const text = await res.text();
  return (text ? JSON.parse(text) : undefined) as T;
};
