/**
 * What a workspace says when a page the agent wrote did not become an
 * artifact.
 *
 * **This exists because the answer used to be nothing at all.** The client
 * polls `GET /sessions/{id}/artifacts` for folders under
 * `.firetower/artifacts/` and publishes each one it has not seen. Both halves
 * swallowed their failures — the control plane answered every failed listing
 * with an empty list, and the watcher's `.catch(() => {})` discarded every
 * failed publish. An agent could say it had published a page, the page could
 * be sitting in the workspace, and no surface in the product carried a word
 * about why it was nowhere. That is how a cross-tenant defect in
 * `publish_artifact` reached production and stayed there.
 *
 * ## The rule, which took three attempts to get right
 *
 * > Say something only when **this workspace is here, this folder is a page,
 * > and we still could not publish it**.
 *
 * Everything else is ordinary and says nothing, exactly as before. The first
 * version of this treated every non-empty outcome as an error and was worse
 * than the silence it replaced, in four ways QA found by driving it:
 *
 * | what happened | was drawn as | is |
 * |---|---|---|
 * | the session has ended | "Firetower can't read this workspace" | the ordinary end of every piece of work here |
 * | the machine is off | the same | shown by the machine's own status, not by this |
 * | the folder has no HTML page | a permanent failure, retried for ever | not an artifact. `capture_session_artifacts` passes over it too |
 * | one folder of four will not list | **all four** suppressed | three of them published fine before the change |
 *
 * The first two are refused by `session_context` *before* a listing is
 * attempted, and Overview is the default tab — so that pair put a red line
 * on most of the workspaces anybody opens.
 *
 * ## Which leaves one code
 *
 * `publish_artifact` can fail at seven points. Six of them are either a
 * session or machine condition the product shows elsewhere, or one of the
 * three shapes that mean *this folder is not an artifact* — a slug that is
 * not a slug, a folder over the size cap, a folder with no page — and
 * `capture_session_artifacts` skips all three without comment.
 *
 * The seventh is the write, and it is the only point at which the folder is
 * known to be a page and the publish is known to have failed. It answers
 * `Internal`. That is the owner's bug, both halves of it: the null `path`
 * and the `artifacts_by_path` collision were both that write.
 *
 * ## And it draws its own words
 *
 * `ApiError`'s own documentation says the message is *for humans and logs*
 * and that the interface should switch on `code` and write its own copy.
 * Rendering `message` broke that contract and put `duplicate key value
 * violates unique constraint "artifacts_by_path"` on a customer's screen.
 * Nothing here draws a server string.
 *
 * The strings live here rather than inline in `OverviewTab` so they can be
 * read and replaced as a set, which is the arrangement `ui/projects/copy.ts`
 * already uses. There is no approved prototype for this state; they are
 * written to `human-ui-copy` and are the engineer's, not a contract.
 */
import type { ErrorCode } from "~/api/generated/model";

/** A folder that is a page, and did not publish. */
export type Unpublished = {
  /** The folder under `.firetower/artifacts/`, as the agent named it. */
  folder: string;
};

/**
 * Whether a refused publish is worth a word.
 *
 * **One code, and the list is short on purpose.** Every other way this
 * route refuses is a thing that has not gone wrong: a session that ended, a
 * machine that is off, a folder that was never an artifact. Reporting those
 * is the mistake that made the first version of this worse than the silence
 * — and a rule written the other way round, "report everything except
 * these", is the one that grows an arm every time a new code appears and is
 * wrong by default until somebody notices.
 *
 * `Internal` is the write failing, which is the only moment the folder is
 * known to be a page and the publish is known not to have happened.
 */
export function worthSaying(code?: ErrorCode): boolean {
  return code === "Internal";
}

export const COPY = {
  /**
   * The sub-heading, beside "Artifacts" in the same panel.
   *
   * "Could not publish" rather than "Not published", because a folder
   * part-way through its first publish is also not published and this is
   * only ever drawn for one that failed.
   */
  heading: "Could not publish",
  /**
   * Under the list, once.
   *
   * The whole of what there is to say: the heading names the state, the
   * rows name the folders, and this says not to do anything about it.
   * There is no useful *why* to add — the one code drawn here means the
   * write failed on our side, and the cause is in the operator's log.
   */
  retrying: "Firetower keeps trying.",
} as const;

/**
 * The code the API refused with, if it said.
 *
 * `ApiError.from` builds `new ApiError(body.code, body.message, status)`, so
 * it lands on the error object itself — which is where every other screen in
 * this app reads it. A rejection with no code is a connection that went away
 * before an answer, which is transient and retried, and says nothing.
 */
export function codeOf(e: unknown): ErrorCode | undefined {
  if (typeof e !== "object" || !e) return undefined;
  const { code } = e as { code?: unknown };
  return typeof code === "string" ? (code as ErrorCode) : undefined;
}

/**
 * The folders worth telling somebody about, or nothing.
 *
 * `undefined` rather than an empty list, so the panel can decide whether to
 * exist on one value.
 */
export function troubleFrom(
  /**
   * Whether the run being watched has ended.
   *
   * A finished workspace publishes nothing and nothing is wrong with it.
   * `Workbench` also stops polling one, so this is the beat where the
   * sessions list has not caught up — a session ending while somebody
   * watches it is the most common transition in the product.
   */
  ended: boolean,
  /** What each folder's publish was refused with, by folder. */
  unpublished: Record<string, ErrorCode | undefined>,
): Unpublished[] | undefined {
  if (ended) return undefined;
  const folders = Object.entries(unpublished)
    .filter(([, code]) => worthSaying(code))
    .map(([folder]) => ({ folder }));
  return folders.length > 0 ? folders : undefined;
}
