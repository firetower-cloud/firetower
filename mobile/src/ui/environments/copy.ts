/**
 * Every word the phone's Environment screen puts on screen.
 *
 * **A port of the facts half of `desktop/src/ui/config/environments/copy.ts`,
 * and it has to stay one.** `environments-copy-port.test.ts` holds each member
 * below to that file *and* to the approved prototype,
 * `docs/prototypes/environments/index.html`, which is the contract both
 * clients were built against. There is no package the two share, so nothing
 * but that test stops the phone calling a row *Env file* where the desk calls
 * it *File* about the same bundle. A person moves between the two surfaces.
 *
 * ## Why this is five labels and not a feature's worth of words
 *
 * The prototype's mobile pose is titled *reads. no editor.* and says it in
 * full: "No picker, no toggle, no add row, no remove, and the environment's
 * name links nowhere. The editor does not exist on this surface."
 * `docs/which-surface.md` reaches the same place from the other end —
 * "Mobile reads and starts work. It writes no access of any kind." So the
 * desk's `page`, `form`, `one`, `variables`, `repoPicker`, `remove` and
 * `filing` sections are not *missing* here; every one of them is words for a
 * control this surface is not allowed to grow, and declaring them would put
 * the vocabulary for a write on the client that must not make one.
 *
 * The desk's `picker` section is the one that is half facts and half
 * controls, so this takes it member by member rather than whole, which is
 * `org-copy.ts`'s arrangement rather than `limits/copy.ts`'s. What is left
 * behind is named in the port test's `DESK_ONLY`, with the reason for each,
 * so taking one is a decision somebody writes down.
 *
 * ## The member neither client invented
 *
 * `unreadable`, and **the server owns it**. The desk declares it too now —
 * `EnvironmentSection` drew `None` over an unreadable pointer until #761 — so
 * both surfaces say one sentence and `environments-copy-port.test.ts` holds
 * them to it. See its note.
 */
export const COPY = {
  /**
   * What a project starts its sessions with.
   *
   * The desk's `picker` section, keeping its key names so the two files can
   * be compared without a translation table in the middle.
   */
  picker: {
    /** The subject of the screen, and the label on its first row. */
    title: "Environment",
    /**
     * Pointing at none.
     *
     * **Drawn in one place and it is a defensive one.** The prototype's rule
     * is that off states draw nothing, and this surface honours it by not
     * offering the way in at all when a project points at no environment —
     * which is also `workspaces.tsx`'s rule for a pushed route: it is entered
     * from a control that only exists when there is something to open. A
     * screen reached anyway — a project that stopped pointing at one while
     * the sheet was open — has to answer the question it is named for, and
     * this is the desk's own word for that answer.
     */
    none: "None",
    /**
     * The facts, which are the whole of this surface.
     *
     * **Names, never counts, and never values.** The reader is deciding
     * whether this is the right bundle before they start work in the project,
     * so it says what is in it rather than how much. `Environment.variables`
     * is names and there is no route that hands a value back.
     */
    factVariables: "Variables",
    factFile: "File",
    factRepositories: "Repositories",
    factSetup: "Setup script",
    /**
     * The project points at an environment this person cannot read.
     *
     * **The server's sentence, verbatim, and that is the point.**
     * `Environments::starting_point` answers in three states rather than two —
     * `Nothing`, `With` and `Unreadable` — because "points at one you cannot
     * read" is not a kind of nothing: a session started there comes up missing
     * the variables and repositories somebody configured it to have.
     * `api::sessions` refuses the launch rather than starting it quietly, and
     * this is the sentence it refuses with.
     *
     * So the read says what the launch would say. Drawing *None* here would
     * tell somebody their sessions start bare when they will in fact be
     * refused — which is what the desk's own section did, from a bare `find`
     * on a list that cannot contain the row, until #761 fixed it. Both
     * surfaces now take the sentence whole rather than rewording it, because
     * two sentences for one fact is how a person comes to distrust both;
     * `environments-copy-port.test.ts` reads the Rust for the words and holds
     * the two clients to each other wherever they both say them.
     */
    unreadable:
      "This project starts its sessions with an environment you can't read. Ask whoever administers it for access.",
  },

  /**
   * The two states a read has that the prototype does not draw.
   *
   * **Both are the app's own words rather than new ones**, which is the
   * `one.saving` arrangement on the desk: a second word for a thing every
   * other screen here already says is how one product becomes two. The port
   * test checks them against the screens that say them rather than taking
   * them on trust.
   */
  screen: {
    /**
     * `STYLE.md`: *say what is being fetched*. A spinner names neither the
     * thing nor whose fault it is if it never comes. `ScheduleDetail` says
     * *Reading this schedule* and `config.tsx` *Reading the repositories*.
     */
    reading: "Reading this environment",
    /**
     * Gone while somebody was looking at it. `workspace/overview.tsx`'s own
     * sentence for the same state, about the thing this screen is addressed
     * by.
     */
    gone: "That project is not here any more.",
  },
} as const;
