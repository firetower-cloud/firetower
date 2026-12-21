/**
 * Every word the Environments feature puts on screen, in one place.
 *
 * **Taken verbatim from the approved prototype**, which is the contract this
 * was built against —
 * `docs/prototypes/environments/index.html`. They are here rather than inline
 * in the screens so the set can be read, reviewed and replaced as a set, and
 * so the pass that compares them against the prototype is reading one file.
 * `copy.test.ts` is that pass: it looks every string below up in the
 * prototype's own source.
 *
 * Some of them are the server's as well, because the server is what decides
 * them. The duplicate-name refusal and the D3 refusal arrive as the message on
 * a 400, and `crates/ft-server/src/environments.rs` holds the other half —
 * `taken` and the sentence `select` builds. The form draws the first live from
 * what it already has in hand so somebody is not told about it only after
 * pressing the button; `copy.test.ts` reads the Rust to keep the pair from
 * drifting.
 *
 * **Four strings here are nobody's but mine** — `remove.bodyNone`,
 * `variables.noneAdded` and the pair in `repoPicker`. Each covers a state the
 * prototype does not draw and each went through the `human-ui-copy` skill.
 * (This line said *two*, and named three of them.)
 *
 * **Five more are the Vault screen's**, word for word: the reveal control and
 * its receipt, which `Secrets.tsx` has drawn since it was written. Reused
 * rather than rewritten, because two wordings of one act read as two features.
 *
 * Every one of the nine is marked where it is declared, and `copy.test.ts`
 * checks each against whatever does authorise it.
 */

/**
 * `4 variables`, `1 variable`.
 *
 * The prototype's own `plural()`, which is what every count below is built
 * from — including its special case: the naive `s` makes `repositorys`, so the
 * plural of a repository is given rather than derived.
 */
const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

export const COPY = {
  /** Configuration → Environments, under Code and beside Repositories. */
  page: {
    title: "Environments",
    new: "New environment",
    /**
     * The sub-line on a row: what the bundle is made of.
     *
     * Not a sentence about what an environment is. The reader is scanning a
     * list of them and wants to tell one from another.
     */
    holds: (variables: number, repos: number) =>
      `${count(variables, "variable")} · ${count(repos, "repository", "repositories")}`,
    /**
     * The right-hand fact on a row, and the one you want before opening a
     * shared bundle and changing it. A count, not a warning.
     */
    projects: (n: number) => count(n, "project"),
    /**
     * Nothing yet. `Blank` in row shape, with one button and no sentence
     * defining what an environment is.
     */
    emptyTitle: "No environment yet",
  },

  /** Making one: a name, and the path it will have. */
  form: {
    title: "New environment",
    name: "Name",
    namePlaceholder: "Acme production",
    create: "Create",
    cancel: "Cancel",
    /**
     * That name is taken where this would go.
     *
     * **The server's**, scoped the way a project's is: names are unique within
     * a permission root rather than across the organisation, so "that name is
     * taken" would describe a rule nobody can see the edge of.
     * `Environments::create` builds the same sentence and the form draws it
     * live, so the refusal arrives while somebody is typing rather than after
     * they press Create.
     */
    duplicate: (name: string) => `You already have an environment called ${name}.`,
    duplicateIn: (directory: string, name: string) =>
      `${directory} already has an environment called ${name}.`,
  },

  /** One environment's editor. */
  one: {
    /**
     * What points at it, under its name.
     *
     * Nothing at zero: an environment nothing points at yet is one somebody
     * has just made, and a page that opens by saying *Used by 0 projects* is
     * narrating an absence.
     */
    usedBy: (n: number) => `Used by ${count(n, "project")}.`,
    remove: "Remove",
    repositories: "Repositories",
    addRepository: "Add a repository…",
    variables: "Variables",
    setup: "Setup script",
    /** `Repos.tsx`'s own line, which is where this field comes from. */
    setupNote: "Runs after checkout, before the agent.",
    setupPlaceholder: "pnpm install",
    save: "Save",
    saved: "Saved",
    saving: "Saving…",
  },

  /**
   * The variables: one list, values covered until somebody asks for one.
   *
   * **The five reveal strings are the Vault screen's, word for word.**
   * `Secrets.tsx` has shown a held value by asking since it was written, and
   * the Environment variables list does it through the same route. Two
   * wordings of one act read as two features, so these are reused rather than
   * written: `copy.test.ts` holds them to that file.
   */
  variables: {
    namePlaceholder: "NAME",
    valuePlaceholder: "value",
    add: "Add",
    /** The one write a value gets. Lower case: it is a row action. */
    replace: "replace",
    /**
     * Putting a value on screen, and taking it back off.
     *
     * The tooltip says what pressing it costs: the read is written to the
     * access log, which is what makes a route that hands a credential back
     * defensible at all.
     */
    reveal: "Reveal the value",
    revealHint: "Reveal — this is logged",
    hide: "Hide the value",
    hideHint: "Hide",
    /**
     * Said on the screen that revealed it, rather than left in a log somebody
     * has to know exists. The read already happened; this is the receipt.
     */
    revealed: "Revealed by you, just now. The read is in the access log.",
    /** The field that replaces one. */
    newValuePlaceholder: "new value",
    saveValue: "save",
    cancelValue: "cancel",
    /** Named for whoever is not looking at the row. */
    removeLabel: (name: string) => `Remove ${name}`,
    /**
     * Two rows cannot write the same variable, said while the name is being
     * typed rather than after the button.
     */
    alreadyHere: (name: string) => `${name} is already here. Replace it on its row.`,

    /** Bulk paste, at equal weight with `add` on the same line. */
    paste: "Paste .env",
    pastePlaceholder:
      "DATABASE_URL=postgres://ledger@db.internal:5432/ledger\nOTEL_EXPORTER_OTLP_ENDPOINT=http://otel.internal:4318",
    /** What a pasted name already in the list is marked with, before you commit. */
    replaces: "replaces",
    /** Something was pasted and none of it is an assignment. */
    nothingToAdd: "Nothing to add.",
    /**
     * A refused paste stored nothing.
     *
     * **Not the prototype's, and the server does not say it either.** The
     * refusal names the line and the reason — `line 4: ...` — and somebody who
     * pasted twenty variables and reads a line-numbered complaint about one of
     * them will reasonably assume the other nineteen landed. They did not:
     * `put_all` is one transaction, so the whole set is refused together.
     *
     * Through `human-ui-copy`. The verb is the panel's own — the button is
     * `Add` and `nothingToAdd` is directly beside it — and it sits above the
     * server's sentence rather than joining it, because the server's begins
     * with its own `line 4:` and two colons in one line read as one message
     * that has gone wrong.
     */
    noneAdded: "Nothing was added.",
    pasteCancel: "Cancel",
    pasteAdd: "Add",

    /** The file option. One path, written into every repository's checkout. */
    file: "Also write a file",
    /** What the field is filled with when the switch goes on. A value, not a
     *  placeholder: the prototype's own field arrives holding it. */
    fileDefault: ".env",
    /**
     * Why the path cannot be used, stated as the fault rather than as the
     * rule.
     *
     * `check_env_file` on the server states the rule instead — "the file goes
     * somewhere inside the workspace — a relative path with no `..`" — and the
     * prototype's own findings record that the two should say the same thing,
     * with the fault as the more useful half. That is a change to the server's
     * string and has not been made; the field says the fault either way,
     * because it is what the field is for.
     */
    fileMissing: "Name the file.",
    fileAbsolute: "Remove the leading /.",
    fileEscapes: '".." goes outside the workspace.',
    /**
     * The toggle refuses rather than accepting a setting with nowhere to land.
     *
     * It points at a section rather than at a control, which the prototype's
     * findings record as watched rather than fixed: the alternative is a link
     * on a line whose job is to stop.
     */
    noRepositories: "Add a repository first.",
  },

  /**
   * Adding a repository to an environment.
   *
   * **Neither of these is the prototype's** — it cycles a fixed list and draws
   * no picker, so the two states a real one has are not covered. Both went
   * through `human-ui-copy`. The vocabulary is the Repositories pane's own
   * (*imported*), and *here* is this environment, which is the word
   * `variables.alreadyHere` already uses for it.
   */
  repoPicker: {
    nothingImported: "No repositories imported yet.",
    allAlreadyHere: "Every repository is already here.",
  },

  /**
   * Removing one.
   *
   * Deleting an environment releases the projects pointing at it rather than
   * deleting them — `on delete set null` — so what the dialog has to say is
   * what their next session will start with.
   *
   * Three branches rather than one with a number in it, for the reason the
   * projects feature gives: "1 projects use it" is what makes somebody
   * distrust the rest of a dialog at the moment they most need to believe it.
   */
  remove: {
    title: (name: string) => `Remove ${name}?`,
    body: (n: number) =>
      n === 1
        ? "1 project uses it. Its next session starts without it."
        : `${n} projects use it. Their next session starts without it.`,
    /**
     * **Not the prototype's.** It draws the dialog with two projects behind it
     * and never at zero. Through `human-ui-copy`: the question somebody has in
     * front of this dialog is whether removing it breaks anything, and at zero
     * the answer is the whole of the body.
     */
    bodyNone: "No project uses it.",
    action: "Remove",
  },

  /**
   * Moving an environment out of a directory breaks the projects in it.
   *
   * **D3 binds both ends** — a project may only point at an environment under
   * its own permission root — so losing the environment and the environment
   * leaving are the same thing to a project in that directory. Same
   * consequence as removing it, so it is the same sentence.
   *
   * It goes inside the sharing sheet's own move confirmation, in the slot
   * `carriedBy` occupies for a project's workspaces, which is why it begins
   * with a space.
   */
  filing: {
    breaks: (n: number, place: string) =>
      n === 1
        ? `1 project in ${place} uses it. Its next session starts without it.`
        : `${n} projects in ${place} use it. Their next session starts without it.`,
    /** Where it is now, when that is not a directory. */
    yourSpace: "your space",
  },

  /** The project's own section: which environment every session in it starts with. */
  picker: {
    title: "Environment",
    /** Pointing at none. One state rather than a thing to identify. */
    none: "None",
    /**
     * It points at one this reader cannot see.
     *
     * **The server's, and it is why there is no new string here.**
     * `api::sessions` refuses the launch with exactly this sentence —
     * `Starts::Unreadable` — and the mobile surface draws it too. Three
     * surfaces, one set of words, because they are one fact: a session started
     * here will not start.
     *
     * **Not the same state as `none`, and that is the defect this exists for.**
     * The section looked the environment up in the list it can read and drew
     * `None` when it was not there, which told somebody their sessions start
     * bare. They do not — they do not start at all. A pointer that is set and
     * a pointer that is unreadable are two states and a bare `find` cannot
     * tell them apart.
     *
     * `copy.test.ts` holds it to `api/sessions.rs`.
     */
    unreadable:
      "This project starts its sessions with an environment you can't read. Ask whoever administers it for access.",
    /** The one way through to the editor. Nothing in the section is editable. */
    edit: "Edit",
    /**
     * What the picker cannot offer, which it still lists.
     *
     * A row that simply vanishes is how somebody concludes the thing they made
     * a minute ago was not saved. Dimmed, never red: it has not failed, it is
     * not reachable from here.
     */
    notIn: (root: string) => `Not in ${root}`,
    /** The way out, on the row, opening the sharing sheet at *Where it lives*. */
    move: "Move…",
    new: "New environment",
    /** What a row in the picker says about itself. */
    says: (root: string, projects: number) => `${root} · ${count(projects, "project")}`,
    /**
     * The facts under the picker: names, never counts, and never values.
     *
     * The reader is deciding whether this is the right bundle, so it shows
     * what is in it rather than how much.
     */
    factVariables: "Variables",
    factFile: "File",
    factRepositories: "Repositories",
    factSetup: "Setup script",
    /**
     * The same rule, said by the server, when a project was pointed at an
     * environment outside its root anyway.
     *
     * **The server owns it.** The picker does not offer what it knows will be
     * refused; this is what arrives on the 400 when one is chosen regardless —
     * a list read a moment ago, or either side moved in another window.
     * `Environments::select` builds it and the screen renders whatever came
     * back. It is written down because it goes on screen, and `copy.test.ts`
     * holds the two halves to the same words.
     */
    refused: (environment: string, there: string, here: string) =>
      `${environment} is in ${there} and this project is in ${here}. A project can only start with an environment filed in the same place.`,
  },
} as const;
