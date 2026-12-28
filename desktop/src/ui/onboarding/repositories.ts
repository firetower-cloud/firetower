/**
 * What the `code` step offers, which is the host's repositories.
 *
 * **Not `/repos`.** That is the list of repositories already imported into
 * this Firetower, and a cloud organisation twenty minutes old has imported
 * none — so somebody who connected GitHub during onboarding got an empty
 * outlined box and a dead **Use this one**, for ever, with no wait and no
 * refusal because nothing had gone wrong. It was the wrong list.
 *
 * What the step means by *your repositories* is the ones the account they
 * have just authorised can see: `/providers/{id}/repos`.
 * `config/Repos.tsx`'s *Not imported yet* group already reads exactly that.
 *
 * No React in here, for `answers.ts`'s reason: the suite has no DOM, and a
 * rule inside a component is a rule only its source text can be asked
 * about. The query results are passed in as the three fields that matter.
 */
import type { ProviderStatus, RemoteRepo, Repo } from "~/api/generated/model";

/** One host's answer, narrowed to what this file reads. */
export type HostAnswer = {
  data?: RemoteRepo[];
  error?: unknown;
  isPending: boolean;
};

/** A repository, and the host that offered it. */
export type Offered = { repo: RemoteRepo; host: ProviderStatus };

/**
 * The rows, whether anything is still out, and the first refusal.
 *
 * **Four outcomes, and they shipped as one.** A list is a request: it is
 * out, it answered with rows, it answered with none, or it refused. All
 * four drew the same empty box, because the only thing the step read was
 * `repos.map`. Each is now a different screen.
 *
 * Sorted by what was pushed most recently across the whole set rather than
 * host by host, which is `Repos.tsx`'s order and what `RemoteRepo.pushedAt`
 * documents as the one people want.
 *
 * `waiting` is *pending*, not *loading*: a host that has never answered is
 * pending with no data, and that is the state worth drawing a wait for.
 * With no connected host there is no query, nothing is pending, and the
 * step is on its other half anyway.
 */
export function offeredRepos(
  answers: readonly HostAnswer[],
  hosts: readonly ProviderStatus[],
): { rows: Offered[]; waiting: boolean; refused: unknown } {
  const rows = answers
    .flatMap((a, i) => (a.data ?? []).map((repo) => ({ repo, host: hosts[i] })))
    .filter((r): r is Offered => !!r.host)
    .sort((a, b) => (b.repo.pushedAt ?? "").localeCompare(a.repo.pushedAt ?? ""));
  return {
    rows,
    waiting: answers.some((a) => a.isPending),
    refused: answers.find((a) => a.error)?.error,
  };
}

/**
 * The repository this Firetower already holds for a remote, if it does.
 *
 * **Not the onboarding's own case** — a fresh organisation holds none — but
 * `ready` can go back to `code` and forward again, and the second pass must
 * reuse the row rather than ask for a duplicate. `.git` is normalised off
 * both sides, which is `Repos.tsx`'s comparison: a host offers
 * `…/web.git` and an imported row may carry either.
 */
export function alreadyHeld(held: readonly Repo[], remote: string): Repo | undefined {
  const bare = (r: string) => r.replace(/\.git$/, "");
  return held.find((r) => bare(r.remote) === bare(remote));
}
