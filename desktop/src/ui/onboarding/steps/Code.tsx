/**
 * *Does it need your code?* — two states, and the second one only exists
 * once the first has been answered.
 *
 * `noHost`: nothing is connected, so the step offers the three git hosts the
 * product supports and a way past. `hosted`: something is, so it offers the
 * repositories that host has and *Use this one*.
 *
 * **Three hosts, as drawn.** The brief describes this step as *connect
 * GitHub / no, just start*; the prototype offers GitHub, GitLab and Gitea,
 * and the product supports all three — `config/GitHosts.tsx` is the pane,
 * and the server's `needs_github` is documented as meaning *nothing here can
 * be connected* rather than GitHub specifically. Built as drawn.
 *
 * ## The connecting itself is `useConnect`'s
 *
 * That hook returns a node precisely so it can be dropped into screens that
 * draw their own rows, which is what this is. Both ways in come across
 * unchanged, including the decision that a device code takes over the screen
 * and a pasted token stays inline — a code sends you to another device, so
 * it should not be competing with a list that is still re-flowing behind it.
 *
 * ## *No code for this one* is an answer, not a skip
 *
 * It is a decision about the job, `ready` names it on the facts card, and
 * `answers.ts` records it as `noCode` rather than inferring it from an empty
 * repository — *has not chosen one* and *decided against one* are different
 * states and only one of them is an answer.
 *
 * ## `hosted` is four states and shipped as one
 *
 * Somebody connected GitHub here on production and got an empty outlined
 * box with a greyed-out **Use this one** under it. The list is a request to
 * a host, so it has four outcomes — out, answered with rows, answered with
 * none, refused — and all four drew the same empty box, because the only
 * thing this step read was `repos.map`.
 *
 * So the three that are not a list say what happened, and **the button is
 * absent rather than dead when there is nothing it could use**. That is the
 * prototype's own rule, borrowed from the step before this one: `agent`
 * draws **Connect** only when `canConnect`, on the grounds that a control
 * that cannot act is worse than no control. A disabled button under a list
 * is a different thing and stays — the rows above it are what to press
 * first.
 */
import { Check, Loader2 } from "lucide-react";
import type { ProviderStatus, RemoteRepo } from "~/api/generated/model";
import {
  CODE_HEADING,
  CODE_SUB,
  CONNECT_GITHUB,
  GITEA,
  GITLAB,
  NO_CODE_FOR_THIS_ONE,
  REPOSITORY_GROUP,
  USE_THIS_ONE,
  asking,
  noRepositories,
} from "~/ui/onboarding/onboarding-copy";

/** The three the prototype draws, in its order, with the words it uses. */
const HOSTS: { kind: string; says: string; primary: boolean }[] = [
  { kind: "github", says: CONNECT_GITHUB, primary: true },
  { kind: "gitlab", says: GITLAB, primary: false },
  { kind: "gitea", says: GITEA, primary: false },
];

export function Code({
  hosts,
  repos,
  loading,
  trouble,
  chosen,
  busy,
  onConnect,
  onChoose,
  onUse,
  onNoCode,
  connecting,
}: {
  /** What this deployment can connect, so a host it does not have is not offered. */
  hosts: ProviderStatus[];
  /**
   * The repositories the connected hosts offer.
   *
   * **The host's, not Firetower's.** This took `/repos` — the repositories
   * already imported into this Firetower — which for somebody who signed up
   * twenty minutes ago is the empty list for ever. See `Flow.tsx`.
   */
  repos: RemoteRepo[];
  /** Whether a host is still being asked. */
  loading: boolean;
  /** Whatever a host or an import said went wrong. Its words. */
  trouble: string | null;
  /** The chosen repository's slug — `acme/backend` — or empty. */
  chosen: string;
  /** Whether the chosen repository is being connected right now. */
  busy: boolean;
  onConnect: (host: ProviderStatus) => void;
  onChoose: (repo: RemoteRepo) => void;
  onUse: () => void;
  onNoCode: () => void;
  /** The node `useConnect` wants drawn: a device-code modal, or a token field. */
  connecting: React.ReactNode;
}) {
  const connected = hosts.filter((h) => h.connected);
  /* Named for the sentence, which says which host answered with nothing.
     Across two connected hosts it is the first — the sentence is about an
     account, and naming one of two is better than naming neither. */
  const asked = connected[0]?.label ?? "";

  return (
    <>
      <div>
        <h1>{CODE_HEADING}</h1>
        <p>{CODE_SUB}</p>
      </div>

      {connecting}

      {connected.length === 0 ? (
        <div className="ob-ends" data-testid="ob-no-host">
          {HOSTS.map(({ kind, says, primary }) => {
            const host = hosts.find((h) => h.kind === kind);
            if (!host) return null;
            return (
              <button
                key={kind}
                onClick={() => onConnect(host)}
                data-testid={`ob-connect-${kind}`}
                className={primary ? "go" : "ob-alt-host"}
              >
                {says}
              </button>
            );
          })}
          <button onClick={onNoCode} data-testid="ob-no-code" className="alt">
            {NO_CODE_FOR_THIS_ONE}
          </button>
        </div>
      ) : (
        <div className="ob-ends" data-testid="ob-hosted">
          {loading && (
            <div className="ob-wait" data-testid="ob-repos-waiting">
              <span className="wk" aria-hidden>
                <i />
                <i />
                <i />
              </span>
              <span>{asking(asked)}</span>
            </div>
          )}

          {/* **Answered, with nothing.** Not the same screen as *still
              asking*, and not the same as *refused*: this one is a fact
              about the account that was connected, and the sentence names
              it so that the next move is obvious. */}
          {!loading && !trouble && repos.length === 0 && (
            <p className="ob-blank" data-testid="ob-no-repos">
              {noRepositories(asked)}
            </p>
          )}

          {repos.length > 0 && (
            <div role="group" aria-label={REPOSITORY_GROUP} className="ob-repos">
              {repos.map((repo) => (
                <button
                  key={repo.slug}
                  aria-pressed={repo.slug === chosen}
                  onClick={() => onChoose(repo)}
                  data-testid={`ob-repo-${repo.slug}`}
                  data-on={repo.slug === chosen}
                >
                  <span>{repo.slug}</span>
                  {repo.slug === chosen && <Check size={18} strokeWidth={2} aria-hidden />}
                </button>
              ))}
            </div>
          )}

          {/* The host's refusal, or the import's, in the server's words —
              `agent`'s `ob-agent-trouble` in the same shape. */}
          {trouble && (
            <div className="ob-told" data-testid="ob-repos-trouble">
              <b>{trouble}</b>
            </div>
          )}

          {repos.length > 0 && (
            <button
              disabled={!chosen || busy}
              onClick={onUse}
              data-testid="ob-continue"
              className="go"
            >
              {busy ? <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} /> : USE_THIS_ONE}
            </button>
          )}
          {/* Still available with a host connected: connecting one does not
              commit the job to using it. */}
          <button onClick={onNoCode} data-testid="ob-no-code" className="alt">
            {NO_CODE_FOR_THIS_ONE}
          </button>
        </div>
      )}
    </>
  );
}
