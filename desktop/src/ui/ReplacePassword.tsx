/**
 * A password somebody else chose, replaced here before anything else.
 *
 * The server holds an account like this to four requests — replacing the
 * password, signing out, and the two reads this screen is drawn from — so this
 * is the whole of the window until it is done. It is a password an
 * administrator set: the first one, out of a file; somebody's, reset; a person
 * just added. Whoever chose it has seen it.
 *
 * **The form is here, in both shells.** It used to be a button that opened the
 * old administration site, on the reasoning that the screen deciding whether
 * anybody can get in should exist once and be the same version as the server.
 * The first stopped being true when the Account page grew the same form, and
 * the second never applied: `POST /auth/password` is as old as the lock, so no
 * app talks to a server that lacks it. And the site is going.
 *
 * Reached two ways, both through `Gate`: right after signing in with a
 * temporary password (`Connect` keeps the session and hands over what was just
 * typed, so it is not asked for again), and mid-session, when an administrator
 * resets a password under a running app — every request then starts coming
 * back refused, and without this the app would be a wall of errors for a
 * server answering perfectly.
 *
 * It does not say "first sign-in". The same flag is raised by an administrator
 * resetting somebody's password years in, and a screen that tells a four-year
 * employee they are new is a screen they stop believing.
 */
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { KeyRound } from "lucide-react";
import { useLogout } from "~/api/generated/auth/auth";
import { dropCache, useBackendKey } from "~/backend";
import { forget } from "~/servers";
import { NewPassword } from "~/ui/NewPassword";

export function ReplacePassword({ username, onForgot }: { username?: string; onForgot: () => void }) {
  const cache = useQueryClient();
  const key = useBackendKey();
  const logout = useLogout();
  /* The other answer to being stuck, kept from the old screen: leaving. The
     same as the Account page's Sign out — revoke this token, drop the server. */
  const leave = useMutation({
    mutationFn: async () => {
      await logout.mutateAsync(undefined as never).catch(() => {});
      forget(key);
      dropCache(key);
    },
    onSuccess: onForgot,
  });

  return (
    <div className="first">
      <div className="card">
        {/* **Not ember.** Ember means an agent is waiting on you. A password
            that has to be replaced is a door. */}
        <span className="mk">
          <KeyRound className="h-6 w-6" strokeWidth={1.75} />
        </span>
        <h1>Choose your own password</h1>
        <p>
          {username ? <><span className="text-text">{username}</span>&apos;s password </> : "Your password "}
          was set by an administrator, who has seen it. Choose your own to carry on.
        </p>

        {/* Everything — not the two keys this screen reads. Being let in
            changes the answer to every question the app has already asked and
            cached as a refusal, and `Gate` then goes wherever is next: setup
            if the server still has some, the app otherwise. */}
        <NewPassword serverId={key} temporary door onChanged={() => void cache.invalidateQueries()} />

        <p className="alt">Everything of yours stays exactly where it is while you do.</p>

        {/* The door's footer link, as `Connect` draws its own way out. */}
        <button
          type="button"
          disabled={leave.isPending}
          onClick={() => leave.mutate()}
          className="mx-auto mt-5 block text-meta text-mute transition-colors hover:text-dim"
        >
          Sign out
        </button>
      </div>
    </div>
  );
}
