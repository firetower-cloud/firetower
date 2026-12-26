/**
 * Every word the projects feature puts on screen, in one place.
 *
 * **Taken verbatim from the approved prototype's string table**, which is the
 * contract this was built against. They are here rather than inline in the
 * screens so the set can be read, reviewed and replaced as a set — and so the
 * pass that checks them against that table is reading one file.
 *
 * Some of them are the server's as well, because the server is what decides
 * them: the duplicate-name refusal arrives as the message on a 400, and the
 * form draws it live from what it already has in hand so somebody is not told
 * about it only after pressing the button. `crates/ft-server/src/projects.rs`
 * holds the other half, and the two have to say the same sentence.
 *
 * `picker.refused` is the same arrangement with the halves the other way
 * round: the server builds it and the screen only renders it. It is here so
 * that it can be read and reviewed with the rest, and `copy.test.ts` reads the
 * Rust to keep the pair from drifting.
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
     * **Two sentences, because there are two roots a project can be in.** The
     * directory form was removed while every project was personal — a string
     * that ships without a way to see it is one nobody can check — and it
     * comes back with the thing that makes it reachable: a project can be
     * made in a directory, and filed into one afterwards.
     */
    duplicate: (name: string) => `You already have a project called ${name}.`,
    duplicateIn: (directory: string, name: string) =>
      `${directory} already has a project called ${name}.`,
  },

  menu: {
    /** What the row's ⋯ is about, named for a screen reader. */
    label: "More for this project",
    edit: "Edit project…",
    delete: "Delete project",
  },

  /**
   * The composer's project control, and the one row in its panel that is
   * about having no project at all.
   *
   * **Never a bare value.** Set, the chip says a relation — `In Acme` cannot
   * be parsed as a location. Unset, it says its own name. The location chip
   * beside it elsewhere says a bare value in mono — `yours`, `d/backend` —
   * and never contains a preposition, so neither state can be read as the
   * same control.
   *
   * **`none` is its own key and reads differently on purpose.** The chip is a
   * control and names the field; `none` is one option in a list of them and
   * has to say what choosing it does, which `Project` in a column of project
   * names would not. §07 specifies `home-project-chip · unset` and
   * `home-project-none` separately, and they used to share a key — so the
   * chip's label took the option with it the moment it changed. That is the
   * `rail-ungrouped-seam` mistake, one control along.
   */
  chip: {
    unset: "Project",
    none: "Not in a project",
    set: (name: string) => `In ${name}`,
    title: "Which project this workspace belongs with",
  },

  /** Picking one, from the composer's shelf or from a workspace's own menu. */
  picker: {
    /**
     * The scope, named rather than refused afterwards.
     *
     * A workspace may only join a project filed under its own root, and this
     * is what says which that is — the client asks instead of guessing and
     * then being told no. A workspace filed in Backend is offered Backend's
     * projects and not yours, and the heading is what says so.
     *
     * The directory form was unreachable while every project was personal.
     * It is the prototype's own string, restored rather than rewritten.
     */
    scope: (directory?: string | null) =>
      directory ? `Projects in ${directory}` : "Your projects",
    /** Nothing to offer because there is nothing: no projects exist yet. */
    none: "None yet.",
    /**
     * Nothing to offer because none of them may hold *this* workspace.
     *
     * **Its own key, and not `none`'s, because the two cases are different
     * and must read differently.** Somebody who owns three projects, opening
     * this on a workspace that is not theirs, was told `None yet.` — which is
     * false; they have three. The list is scoped by D3 rather than empty, and
     * this says which rule did the scoping instead of apologising for an
     * absence.
     *
     * **It states the rule rather than one route to it.** Every way a
     * workspace reaches this line is the same rule: it is filed somewhere the
     * offered projects are not. Naming one route — a directory, somebody
     * else's space — would be true of that one and false of the next.
     *
     * **It said `Only your own workspaces can be in a project.` and that
     * stopped being true.** A workspace filed in `d/backend` can be in a
     * project filed there, so the sentence told somebody looking at exactly
     * that case the opposite. The rule is, and always was, a shared
     * permission root — D3, unchanged — so the line says that, and the key
     * says it too: `yoursOnly` named a rule this is not.
     */
    samePlaceOnly: "A workspace can only join a project filed in the same place.",
    /**
     * The same rule, said by the server, when the client offered it anyway.
     *
     * **The third string the server owns.** `samePlaceOnly` above is what the
     * picker draws instead of a choice it knows will be refused; this is what
     * arrives on the 400 when one is made regardless — a list read a moment
     * ago, or the workspace moved in another window. It is not constructed
     * here: `assign` in `crates/ft-server/src/projects.rs` builds it and the
     * rail renders whatever came back. It is written down because it goes on
     * screen, and a sentence nobody can find is a sentence nobody reviews.
     *
     * `copy.test.ts` holds the two halves to the same words.
     */
    refused: (project: string, there: string, here: string) =>
      `${project} is in ${there} and this workspace is in ${here}. A project can only hold workspaces filed in the same place.`,
    find: "Find a project",
    new: "New project…",
  },

  /**
   * The rail's own words: the band over what is in no project, and the `+` on
   * the Projects row.
   *
   * **`ungrouped` is its own key even though it reads the same as
   * `chip.unset`.** §07 specifies `rail-ungrouped-seam` and
   * `home-project-chip · unset` independently and they happen to agree today;
   * the seam was reading the chip's, so rewording the one the prototype spends
   * two paragraphs arguing about would silently reword a band in the rail.
   * `add.head` is the same sentence given its own key for the same reason.
   *
   * **`create` is that arrangement a third time.** The owner's screenshot of
   * the row shows *Create project* on the `+`'s tooltip, which is the word
   * `form.create` already holds — and `form.create` is the **submit button on
   * the new-project form**. Pointing the rail at that key would tie a door to
   * a form's action: reword the button to *Create* and the tooltip follows it
   * without anybody deciding to. Two controls, two keys, the same sentence
   * today.
   *
   * It is the `+`'s accessible name as well as its tooltip, because the two
   * are the same string here. The row beside it is a different control with a
   * different name — `Projects`, which goes to the list — so the pair never
   * reads as one thing said twice.
   *
   * `Start something here` is not here. It was the one row an empty group
   * unfolded to, and an empty project is a plain button now rather than a
   * disclosure: a chevron promises rows underneath, and unfolding one to
   * reveal a single line telling you to go elsewhere is a promise it cannot
   * keep. The head opens the project directly, so there is no row and no
   * string — one with no way to see it is one nobody can check.
   */
  rail: {
    ungrouped: "Not in a project",
    create: "Create project",
    /* The chevron's own name. The head carries two targets — the name opens
       the project, the chevron folds its rows — and anybody not looking at it
       has to be told which one they are on. */
    fold: (name: string) => `Hide the workspaces in ${name}`,
    unfold: (name: string) => `Show the workspaces in ${name}`,
  },

  /** A workspace's own menu. */
  workspace: {
    add: "Add to a project…",
    move: "Move to another project…",
    takeOut: (project: string) => `Take out of ${project}`,
  },

  /** One project's page: what it holds, and the way to put more in it. */
  one: {
    workspaces: "Workspaces",
    /**
     * The pages this project's workspaces published.
     *
     * **Not *Recent artifacts*, which is Home's.** There they are the last
     * three of everything; here they are the three most recent of what this
     * project made, so the word that changes is *which ones* rather than how
     * recent — it is the owner's own phrase and not a paraphrase of it.
     *
     * It is also what keeps the two sections apart on one screen: the rail of
     * a workspace in this project says `overview.artifacts`, which is the
     * same relation from the other side. Neither can be read as the other.
     *
     * There is no empty-state string to go with it. A project with nothing
     * published has no section, for the reason Home's was removed: a section
     * with nothing in it is not a thing to narrate.
     *
     * *View all* and *View less* are not here. They are `ViewAll`'s, in
     * `~/ui/Home` — one control with one pair of words, drawn by Home's
     * chips, Home's artifacts and this section alike, which is the only way
     * three buttons that look the same stay the same.
     */
    artifacts: "Artifacts of this project",
    /* `Open {project}` is not here. §07 gives it to `workbench-project`,
       which is §06's element and is not built; it was being drawn on the list
       row's name button instead, which is a different thing on a different
       screen. A string with no way to see it is one nobody can check — the
       same argument `form.duplicate` makes above — so it comes back with the
       header it belongs to. */
  },


  /**
   * The workbench's right rail, in a workspace that belongs to a project.
   *
   * **Its own word, because it is the other side of the same relation.** The
   * project page says `one.artifacts` over everything the project made; a
   * workspace in it says this over everything the project made *except its
   * own*, which the sub-heading directly above already lists. Saying
   * `Artifacts` twice in one panel would be the same heading over two
   * different lists.
   *
   * No empty form. A workspace in no project, and a project with nothing else
   * published, draw no sub-heading at all — the rule the rest of this feature
   * follows.
   */
  overview: {
    artifacts: "Artifacts of the project",
  },

  /**
   * Filing a workspace into a directory takes it out of its project.
   *
   * **It is not a warning and is not drawn as one.** The project is lost as a
   * consequence of the move, and this is the last thing somebody reads before
   * it happens, so it belongs in the sentence that describes the move rather
   * than in a box beside it.
   */
  filing: {
    leaving: (project: string, directory: string) =>
      `It leaves ${project} too. That project is yours, and this will be ${directory}’s.`,

    /**
     * Filing a **project** hands its workspaces over with it.
     *
     * This is the consequence that has to be said out loud. A project grants
     * nothing; what filing one does is move the workspaces in it to the same
     * root, so a grant on the directory reaches them. Somebody filing a
     * project is filing everything in it, and this is the last thing they
     * read before it happens.
     *
     * Counted, and the count is what *they* can see: the read model asks
     * `filed_where` on the workspaces, so a number here is a number of things
     * this person could open.
     *
     * Three branches rather than one with a number in it, for the reason
     * `remove.body` gives: "1 workspaces" is what makes somebody distrust the
     * rest of a dialog at the moment they most need to believe it. Nothing is
     * said at zero — an empty project moving is only the project moving.
     */
    carries: (n: number, directory: string) =>
      n === 1
        ? `The workspace in it goes too, and becomes ${directory}’s.`
        : `Its ${n} workspaces go too, and become ${directory}’s.`,
    /** The same move read backwards: taking a project back into your own space. */
    carriesBack: (n: number) =>
      n === 1
        ? "The workspace in it comes too, and becomes yours."
        : `Its ${n} workspaces come too, and become yours.`,

    /**
     * Something of that name is already filed where a workspace would land.
     *
     * **The server's, like `picker.refused`.** `Access::transfer_in` builds
     * it and the sheet renders whatever came back; it is here so it can be
     * read and reviewed with the rest, and `copy.test.ts` holds the two
     * halves to the same words.
     *
     * Two names, because a display name and its label are not the same
     * thing. Renaming is not offered as the way out: renaming a workspace
     * does not move it.
     */
    inTheWay: (theirs: string, mine: string) =>
      `There is already a workspace called ${theirs} where this would go, so the project stays where it is. Take ${mine} out of the project and file the project again.`,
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
