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
 */
import { Check } from "lucide-react";
import type { ProviderStatus, Repo } from "~/api/generated/model";
import {
  CODE_HEADING,
  CODE_SUB,
  CONNECT_GITHUB,
  GITEA,
  GITLAB,
  NO_CODE_FOR_THIS_ONE,
  REPOSITORY_GROUP,
  USE_THIS_ONE,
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
  chosen,
  onConnect,
  onChoose,
  onUse,
  onNoCode,
  connecting,
}: {
  /** What this deployment can connect, so a host it does not have is not offered. */
  hosts: ProviderStatus[];
  /** The repositories a connected host has. Empty until one is connected. */
  repos: Repo[];
  /** The chosen repository's slug — `acme/backend` — or empty. */
  chosen: string;
  onConnect: (host: ProviderStatus) => void;
  onChoose: (slug: string) => void;
  onUse: () => void;
  onNoCode: () => void;
  /** The node `useConnect` wants drawn: a device-code modal, or a token field. */
  connecting: React.ReactNode;
}) {
  const connected = hosts.some((h) => h.connected);

  return (
    <>
      <div>
        <h1>{CODE_HEADING}</h1>
        <p>{CODE_SUB}</p>
      </div>

      {connecting}

      {!connected ? (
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
          <div role="group" aria-label={REPOSITORY_GROUP} className="ob-repos">
            {repos.map((repo) => (
              <button
                key={repo.slug}
                aria-pressed={repo.slug === chosen}
                onClick={() => onChoose(repo.slug)}
                data-testid={`ob-repo-${repo.slug}`}
                data-on={repo.slug === chosen}
              >
                <span>{repo.slug}</span>
                {repo.slug === chosen && <Check size={18} strokeWidth={2} aria-hidden />}
              </button>
            ))}
          </div>
          <button
            disabled={!chosen}
            onClick={onUse}
            data-testid="ob-continue"
            className="go"
          >
            {USE_THIS_ONE}
          </button>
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
