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
 * be sitting in the workspace, and no surface in the product would carry a
 * word about why it was nowhere. That is how a cross-tenant defect in
 * `publish_artifact` reached production and stayed there.
 *
 * The strings are here rather than inline in `OverviewTab` so they can be
 * read and replaced as a set, which is the arrangement `ui/projects/copy.ts`
 * already uses.
 *
 * **The server's own sentence is preferred wherever there is one.** It is the
 * half that knows what went wrong — `nothing in .firetower/artifacts/notes is
 * an HTML page` is worth more than anything that can be written here — and a
 * second phrasing of one refusal is a second thing to keep right. What is
 * below is the frame around it and the fallback for a failure that arrived
 * without words, which is what a dropped connection looks like.
 */

/** A folder that is in the workspace and is not an artifact. */
export type Unpublished = {
  /** The folder under `.firetower/artifacts/`, as the agent named it. */
  folder: string;
  /** What the control plane said, when it said anything. */
  why?: string;
};

/**
 * What the watcher has to report about one workspace.
 *
 * **A union rather than two optional fields**, because the two cases are
 * genuinely different facts and the optional-field shape could not tell
 * them apart: a workspace that could not be read, by a rejection that
 * carried no message, is `{ workspace: undefined, folders: [] }` — which
 * reads as nothing being wrong and drew a heading with nothing under it.
 * There is no value of this type that says nothing; the absence of one is
 * how the panel is told there is nothing to say.
 */
export type Trouble =
  /**
   * The workspace could not be read, so nothing will be found at all.
   *
   * There are deliberately no folders here. Anything still held from an
   * earlier poll was not found on this one, and listing it under a line
   * that says nothing will appear is the panel disagreeing with itself.
   */
  | { kind: "workspace"; why?: string }
  /** Folders that are in the workspace and did not publish. */
  | { kind: "folders"; folders: Unpublished[] };

export const COPY = {
  /** The sub-heading, beside "Artifacts" in the same panel. */
  heading: "Not published",
  /**
   * The whole workspace, which is a different fact from one folder failing:
   * nothing will appear, not just this one thing.
   */
  workspace: (why?: string) =>
    why
      ? `Firetower can't read this workspace, so nothing new will appear here. ${why}`
      : "Firetower can't read this workspace, so nothing new will appear here.",
  /** Under the list, once, rather than on every row. */
  retrying: "Firetower keeps trying.",
  /** When the refusal arrived without a reason. */
  noReason: "The last attempt failed.",
} as const;

/**
 * The server's own sentence, where it sent one.
 *
 * `ApiError.from` builds `new ApiError(body.code, body.message, status)`, so
 * the words land on `Error.message` — which is the property every other
 * screen in this app draws. A rejection with nothing on it is a connection
 * that went away before an answer, and there is genuinely nothing to say
 * about it beyond that the attempt failed.
 */
export function reasonOf(e: unknown): string | undefined {
  if (typeof e !== "object" || !e) return undefined;
  const { message } = e as { message?: unknown };
  return typeof message === "string" && message ? message : undefined;
}

/**
 * What the overview has to say about publishing, or nothing.
 *
 * **The workspace's failure hides the folders, and that is deliberate.**
 * They are not two reports of one fact: a workspace that cannot be read
 * yields no folders at all, so anything still in `unpublished` is left over
 * from an earlier poll and listing it under a line that says nothing will be
 * found would be the panel contradicting itself.
 *
 * `undefined` when there is nothing wrong, so the panel it feeds can decide
 * whether to exist on one value.
 */
export function troubleFrom(
  /** What `useSessionArtifactFolders` last failed with, if it failed. */
  listing: unknown,
  /** Folders that failed to publish, by folder, with whatever was said. */
  unpublished: Record<string, string | undefined>,
): Trouble | undefined {
  if (listing) return { kind: "workspace", why: reasonOf(listing) };
  const folders = Object.entries(unpublished).map(([folder, why]) => ({ folder, why }));
  return folders.length > 0 ? { kind: "folders", folders } : undefined;
}
