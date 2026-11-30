/**
 * Every word the projects feature puts on screen, in one place.
 *
 * **Taken verbatim from the approved prototype's string table**, which is the
 * contract this was built against. They are here rather than inline in the
 * screens so the set can be read, reviewed and replaced as a set — and so the
 * pass that checks them against that table is reading one file.
 *
 * Two of them are the server's as well, because the server is what decides
 * them: the duplicate-name refusal arrives as the message on a 400, and the
 * form draws it live from what it already has in hand so somebody is not told
 * about it only after pressing the button. `crates/ft-server/src/projects.rs`
 * holds the other half, and the two have to say the same sentence.
 */

export const COPY = {
  page: {
    title: "Projects",
    note: "Group workspaces that belong together.",
    new: "New project",
    /** The count on a row, which says "empty" rather than "0 workspaces". */
    holds: (n: number) => (n === 0 ? "empty" : n === 1 ? "1 workspace" : `${n} workspaces`),
    emptyTitle: "No projects yet",
    emptyNote: "Make one, then put workspaces in it.",
  },

  form: {
    newTitle: "New project",
    editTitle: "Edit project",
    name: "Name",
    namePlaceholder: "Q4 launch",
    description: "Description",
    descriptionHint: "Optional",
    create: "Create project",
    save: "Save",
    cancel: "Cancel",
    close: "Close",
    /**
     * That name is taken where this would go.
     *
     * Scoped, because the rule is: names are unique within a permission root
     * rather than across the organisation, so "that name is taken" would
     * describe a rule nobody can see the edge of.
     *
     * **One sentence, because v1 has one root a project can be in.** A project
     * is born in its creator's own space and there is nothing that moves one,
     * so every project a person can reach is theirs. The prototype draws a
     * second form naming a directory — `Backend already has a project called
     * Acme.` — and it is not here: it cannot be reached, and a string that
     * ships without a way to see it is one nobody can check. It comes back
     * with the thing that makes it true.
     */
    duplicate: (name: string) => `You already have a project called ${name}.`,
  },

  menu: {
    /** What the row's ⋯ is about, named for a screen reader. */
    label: "More for this project",
    edit: "Edit project…",
    delete: "Delete project",
  },

  /**
   * Deleting a project releases its workspaces. The copy has to be
   * unmistakable, and it is three sentences rather than one with a number in
   * it: "1 workspaces" is the kind of thing that makes somebody distrust the
   * rest of the dialog at the moment they most need to believe it.
   */
  remove: {
    title: (name: string) => `Delete ${name}?`,
    body: (n: number) =>
      n === 0
        ? "It holds no workspaces. The name is free to use again."
        : n === 1
          ? "The workspace in it is not deleted and nothing in it stops. It goes back to the list, no longer in a project."
          : `Its ${n} workspaces are not deleted and nothing in them stops. They go back to the list, no longer in a project.`,
    action: "Delete it",
  },
} as const;
