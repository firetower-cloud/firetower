/**
 * *Import your repositories* — two states, and the second one only exists
 * once the first has been answered.
 *
 * `noHost`: nothing is connected, so the step offers the three git hosts the
 * product supports and a way past. `hosted`: something is, so it offers the
 * repositories that host has and a button that imports what was ticked.
 *
 * **Three hosts, as drawn.** The brief describes this step as *connect
 * GitHub / no, just start*; the prototype offers GitHub, GitLab and Gitea,
 * and the product supports all three — `config/GitHosts.tsx` is the pane,
 * and the server's `needs_github` is documented as meaning *nothing here can
 * be connected* rather than GitHub specifically. Built as drawn.
 *
 * ## It asked a question and it now states an action
 *
 * It was *Does it need your code? — Only if this job is about a project you
 * already have.* Both halves pointed at the job typed at step 2, and there
 * is no job: the step imports repositories into a Firetower, which is
 * something the account keeps whether or not anybody runs anything today.
 *
 * ## Three behaviours the owner asked for, looking at fifteen repositories
 *
 * **Multi-select.** It imported one — *Use this one*. Importing a single
 * repository at signup is the unusual case, and a list with a radio button
 * on it was asking a narrower question than the heading does.
 *
 * **The list scrolls inside its own box.** With fifteen rows the page grew
 * and pushed the button off the bottom of the window, so the control that
 * ends the step was reachable only by scrolling past everything it was
 * about.
 *
 * **A search above it.** Fifteen is already too many to pick out of by eye,
 * and an account with two hundred is ordinary. The field is controlled from
 * `Flow` rather than held here, so *filtered to nothing* is a state this
 * file can be rendered in rather than one only a browser can reach.
 *
 * ## The connecting itself is `useConnect`'s
 *
 * That hook returns a node precisely so it can be dropped into screens that
 * draw their own rows, which is what this is. Both ways in come across
 * unchanged, including the decision that a device code takes over the screen
 * and a pasted token stays inline — a code sends you to another device, so
 * it should not be competing with a list that is still re-flowing behind it.
 *
 * ## *Not now* is an answer, not a skip
 *
 * `answers.ts` records it as `noCode` rather than inferring it from an empty
 * selection — *has not chosen any* and *decided against* are different
 * states and only one of them is an answer.
 *
 * ## `hosted` is five states and shipped as one
 *
 * Somebody connected GitHub here on production and got an empty outlined
 * box with a greyed-out **Use this one** under it. The list is a request to
 * a host, so it has four outcomes — out, answered with rows, answered with
 * none, refused — and all four drew the same empty box, because the only
 * thing this step read was `repos.map`. The search adds a fifth: rows that
 * exist and none of them matching.
 *
 * So the ones that are not a list say what happened, and **the button is
 * absent rather than dead when there is nothing it could import**. That is
 * the prototype's own rule, borrowed from the step before this one: `agent`
 * draws **Connect** only when `canConnect`, on the grounds that a control
 * that cannot act is worse than no control.
 */
import { Check, Loader2, Search } from "lucide-react";
import type { ProviderStatus, RemoteRepo } from "~/api/generated/model";
import {
  CODE_HEADING,
  CODE_SUB,
  CONNECT_GITHUB,
  FIND_A_REPOSITORY,
  GITEA,
  GITLAB,
  NOT_NOW,
  REPOSITORY_GROUP,
  asking,
  importRepositories,
  noRepositories,
  noRepositoryMatches,
} from "~/ui/onboarding/onboarding-copy";
import { matching } from "~/ui/onboarding/repositories";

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
  query,
  onQuery,
  busy,
  onConnect,
  onToggle,
  onImport,
  onNotNow,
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
  /** The selected repositories, by slug. */
  chosen: string[];
  /** What is typed in the search field. */
  query: string;
  onQuery: (v: string) => void;
  /** Whether the selection is being imported right now. */
  busy: boolean;
  onConnect: (host: ProviderStatus) => void;
  onToggle: (repo: RemoteRepo) => void;
  onImport: () => void;
  onNotNow: () => void;
  /** The node `useConnect` wants drawn: a device-code modal, or a token field. */
  connecting: React.ReactNode;
}) {
  const connected = hosts.filter((h) => h.connected);
  /* Named for the sentence, which says which host answered with nothing.
     Across two connected hosts it is the first — the sentence is about an
     account, and naming one of two is better than naming neither. */
  const asked = connected[0]?.label ?? "";
  const shown = matching(repos, query);
  const picked = new Set(chosen);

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
          <button onClick={onNotNow} data-testid="ob-no-code" className="alt">
            {NOT_NOW}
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

          {/* **The field comes with the list and not with the step.** There
              is nothing to search while a host is still being asked, and a
              box over a sentence saying the account has none would be a
              control for filtering an empty set. */}
          {repos.length > 0 && (
            <label className="ob-find" data-testid="ob-find">
              <Search size={16} strokeWidth={1.8} aria-hidden />
              <input
                value={query}
                onChange={(e) => onQuery(e.target.value)}
                placeholder={FIND_A_REPOSITORY}
                aria-label={FIND_A_REPOSITORY}
                data-testid="ob-search"
              />
            </label>
          )}

          {shown.length > 0 && (
            <div role="group" aria-label={REPOSITORY_GROUP} className="ob-repos">
              {shown.map((repo) => (
                <button
                  key={repo.slug}
                  aria-pressed={picked.has(repo.slug)}
                  onClick={() => onToggle(repo)}
                  data-testid={`ob-repo-${repo.slug}`}
                  data-on={picked.has(repo.slug)}
                >
                  <span>{repo.slug}</span>
                  {picked.has(repo.slug) && <Check size={18} strokeWidth={2} aria-hidden />}
                </button>
              ))}
            </div>
          )}

          {/* **Rows exist and the query matches none of them.** A different
              fact from the account having none, and it names what was
              typed, because the thing to change is in the box above. */}
          {repos.length > 0 && shown.length === 0 && (
            <p className="ob-blank" data-testid="ob-no-match">
              {noRepositoryMatches(query)}
            </p>
          )}

          {/* The host's refusal, or the import's, in the server's words —
              `agent`'s `ob-agent-trouble` in the same shape. */}
          {trouble && (
            <div className="ob-told" data-testid="ob-repos-trouble">
              <b>{trouble}</b>
            </div>
          )}

          {/* **Counted, and absent at zero.** The count is the whole of what
              tells somebody the step took more than the row they pressed
              last. Nothing selected means nothing to import, and a dead
              button under a list says less than no button does. */}
          {chosen.length > 0 && (
            <button onClick={onImport} disabled={busy} data-testid="ob-continue" className="go">
              {busy ? (
                <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} />
              ) : (
                importRepositories(chosen.length)
              )}
            </button>
          )}
          {/* Still available with a host connected: connecting one does not
              commit the account to importing from it. */}
          <button onClick={onNotNow} data-testid="ob-no-code" className="alt">
            {NOT_NOW}
          </button>
        </div>
      )}
    </>
  );
}
