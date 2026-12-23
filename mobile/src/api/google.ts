/**
 * The browser half of signing in with Google, which is the half a phone does
 * differently.
 *
 * ## It is not a device flow, and the reason is worth keeping
 *
 * `Connect.tsx`'s proxy branch says *that needs a browser, and the app cannot
 * do it yet*, and `signin.ts`'s [`signsInWithGoogle`] repeats it: an
 * installed app has nowhere to receive a redirect. That is true of a
 * **packaged desktop app**, which is where it was written, and it is not true
 * here. An Expo app registers a URL scheme — `scheme: "firetower"` in
 * `app.config.ts` — and the system hands it every navigation that matches.
 * So the phone has somewhere for a redirect to land, and the device flow a
 * proxy sign-in would need is a different problem that this one does not
 * share.
 *
 * ## The app never talks to Google
 *
 * This is worth being exact about, because it decides a task somebody has to
 * do in a console and it is easy to get backwards.
 *
 * `oauth::google::redirect_uri` builds the `redirect_uri` from the server's
 * own `api_url` whoever started the sign-in, so what Google is told is
 * always `https://<the deployment>/api/v1/auth/google/callback` — the
 * address that is already registered. **The app needs no OAuth client of its
 * own, and no second redirect URI.** There is no client id in this file, no
 * PKCE in this file, and no `id_token` ever reaches the phone: the server
 * does the whole exchange and the phone receives a one-time handle it trades
 * for a session.
 *
 * The three legs:
 *
 * 1. `POST /auth/google/start` — the server mints its state and answers
 *    where to send the browser. [`APP_LANDING`] is what it is told to come
 *    back to.
 * 2. The system browser, opened here. Google returns to the **server**,
 *    which exchanges the code and redirects to [`APP_LANDING`] carrying the
 *    handle. The browser matches the scheme, closes itself, and hands the
 *    whole URL back to [`throughTheBrowser`].
 * 3. `POST /auth/google/claim` — the handle becomes a session. In
 *    `signin.ts`, with everything else that decides a [`Door`].
 *
 * ## The decisions are in the sequencer and the navigation is here
 *
 * The desk's `Connect.tsx` splits it exactly this way and says why: leaving
 * the page is the caller's act, so that a test can drive the whole sequence
 * without a browser to open. The same split is what makes [`cameBackWith`]
 * below a pure function over a string — the one part of this that is about a
 * URL, and the one part a test can hold.
 */
import * as WebBrowser from "expo-web-browser";
import { GOOGLE_PROBLEM, landedFromGoogle } from "~/api/signin";

/**
 * Where this app receives the end of a Google sign-in.
 *
 * **The server holds the same literal** — `api::auth::APP_LANDING` — and
 * matches it whole before it will redirect anywhere off its own interface.
 * Two strings and one round trip, so a drift in either is a sign-in that
 * silently never comes back: the browser would sit on a page it does not
 * recognise and the app would wait for a navigation that never matches.
 * `signin-copy-port.test.ts` reads the Rust, which is what makes that a red
 * suite rather than a bug report.
 *
 * Written out rather than built with `Linking.createURL`, which answers
 * whatever scheme the running build has — `exp://…` under Expo Go, a tunnel
 * address under a shared dev server. The server compares a constant, so this
 * has to be one.
 */
export const APP_LANDING = "firetower://auth/google/callback";

/**
 * What the browser came back with, as the search string `landedFromGoogle`
 * reads.
 *
 * **A navigation that matched our scheme and carried nothing is a refusal,
 * not silence.** The contract is that the callback appends one of two
 * parameters to every exit it takes, so arriving with neither is a server
 * doing something this build does not understand — and `landedFromGoogle`'s
 * own rule for that is already written down: *anything this build does not
 * recognise reads as `refused`*, which is the sentence that offers the other
 * way in. Saying it with the server's own token keeps every door in the
 * sequencer rather than building one here.
 *
 * Split on the first `?` rather than parsed: the value is a URL on a scheme
 * no `URL` implementation has to understand, and everything after that
 * character is exactly what a search string is.
 *
 * **The question it asks is `landedFromGoogle`'s own**, and not whether the
 * string looks empty. The first version of this checked the length, which
 * is a different question with the same answer in the obvious case and the
 * wrong one in three real ones: `?ftGoogleProblem=` and `?somethingElse=1`
 * are both longer than a character and both read as `nothing`. Asking the
 * function that will read it is the only way to promise what this promises
 * — `google.test.ts` drives every case through to the door for that reason.
 */
export function cameBackWith(url: string): string {
  const at = url.indexOf("?");
  const search = at === -1 ? "" : url.slice(at);
  return landedFromGoogle(search).what === "nothing" ? `?${GOOGLE_PROBLEM}=refused` : search;
}

/** Either what the round trip carried, or nobody finished it. */
export type CameBack = { back: true; search: string } | { back: false };

/**
 * Open the system browser at Google, and wait for it to come back.
 *
 * **`openAuthSessionAsync` rather than `openBrowserAsync`**, which is the
 * whole of why this is one call: it is `ASWebAuthenticationSession` on iOS
 * and a Custom Tab on Android, it watches for a navigation matching
 * [`APP_LANDING`], and it closes itself and answers with the URL when one
 * happens. Opening a plain browser would need a deep-link listener, a
 * screen that survives being backgrounded, and something to close the tab.
 *
 * **Anything but `success` is nobody finishing**, and the screen says
 * nothing about it. The two that reach here are *cancel* — the button the
 * browser draws over Google's page — and *dismiss*. Both are somebody
 * deciding not to, and a refusal drawn under the door after that would be
 * the app arguing with a choice that was just made.
 *
 * **A throw is the same answer, and that is why there is a `catch` rather
 * than nothing.** This call rejects when it cannot present at all — two
 * sessions at once is the documented one — and an async handler whose
 * promise rejects leaves the screen's `busy` on forever, so the button
 * greys itself out permanently and the only way back is killing the app.
 * Answering *nobody finished* instead puts somebody back at the door with
 * the button live, which is also the remedy for the case that causes it.
 */
export async function throughTheBrowser(to: string): Promise<CameBack> {
  let out: WebBrowser.WebBrowserAuthSessionResult;
  try {
    out = await WebBrowser.openAuthSessionAsync(to, APP_LANDING);
  } catch {
    return { back: false };
  }
  if (out.type !== "success") return { back: false };
  return { back: true, search: cameBackWith(out.url) };
}
