/**
 * One Variables list, the values covered until somebody asks for one.
 *
 * **One route in the product hands a stored value back, and this list uses
 * it** — `POST /api/v1/secrets/{scope}/{name}/reveal`, at the scope
 * `environment:<id>`. It is a `POST` because it changes something: it writes a
 * `Reveal` into the access log before it answers, and that trail is what makes
 * putting a credential on screen defensible. So the row draws dots at rest, a
 * value is on screen only because somebody pressed *Reveal*, and the line
 * under it says the read was logged. The Vault screen has worked this way
 * since it was written; `Secrets.tsx` is the control, the icons and the words
 * this borrows, because two screens doing one thing should look like one
 * decision.
 *
 * **This said there was no such flow.** There was, and there always had been —
 * `api::secrets::reveal_secret` — so the sentence that read as a description
 * of the model was a wrong premise that had closed the question. The rest of
 * the model is unchanged: a read returns names, and `replace` is still the one
 * write a value gets.
 *
 * **Revealing takes `mayAdminister`, which the server asks for too.** A
 * variable name runs in a colleague's session, so every write here is admin;
 * the value is already obtainable at that level by pointing a project at the
 * environment and starting a session, which is why a reveal is the same level
 * and not a lower one. `api::secrets::reaching` is the server's half.
 *
 * **Precedence is one struck line under the variable and nothing else.** A
 * repository can set the same name and this wins; there is no toggle, no
 * resolution view and no way through to one. Repository variables are on a
 * deprecation path, so the drawing must not grow furniture that outlives them.
 *
 * The file option lives here rather than in its own section because it is what
 * these variables *do* — one path, written into every repository's checkout —
 * and the resolved list under it is the consequence, so no sentence has to
 * claim it.
 */
import { useState } from "react";
import { Eye, EyeOff, FileText, ScrollText, Variable as VariableGlyph, X } from "lucide-react";
import { Icon, IconButton } from "~/components/ui";
import { Group } from "~/ui/config/bits";
import { COPY } from "~/ui/config/environments/copy";
import {
  fileFaultFor,
  isVariableName,
  landsIn,
  overriddenBy,
  pastedNames,
} from "~/ui/config/environments/rules";

/** The dots a covered value is drawn as. */
const COVERED = "••••••••";

export function Variables({
  names,
  repos,
  repoVariables,
  mayAdminister,
  revealed,
  file,
  onFile,
  onAdd,
  onPaste,
  onReveal,
  onHide,
  onReplace,
  onRemove,
}: {
  /** What is set here. Names, in the order the server returned them. */
  names: string[];
  /** The repositories this environment brings, by slug, in checkout order. */
  repos: string[];
  /**
   * What each repository sets for itself, by slug.
   *
   * What the strike reads from. A repository's own variables are on a
   * deprecation path; until they are gone, this is where the fact comes from.
   */
  repoVariables: Record<string, string[]>;
  mayAdminister: boolean;
  /**
   * The values somebody has asked to see, by name.
   *
   * **Empty until a reveal comes back, and that is the whole of why a value is
   * ever on screen.** Nothing else fills it: the environment read carries names
   * and no values, so there is no other place one could arrive from.
   *
   * Held by the editor rather than by the row, which is the one difference
   * from `Secrets.tsx` and it is not cosmetic — the editor is keyed by the
   * environment, so moving to the next one cannot leave a value from the last
   * sitting under a variable of the same name.
   */
  revealed: Record<string, string>;
  /** The path the file is written at, or `null` for no file at all. */
  file: string | null;
  onFile: (next: string | null) => void;
  onAdd: (name: string, value: string) => void;
  /**
   * A whole `.env`, as text. The server parses it — one implementation of the
   * quoting, and it is not this one.
   *
   * Answers the refusal to put in the panel, or nothing when it worked. The
   * panel is what holds the file somebody has to fix, so it is where the
   * sentence naming a line in that file belongs.
   */
  onPaste: (text: string) => Promise<string | null>;
  /**
   * Ask for one value, which is a `POST` and a line in the access log.
   *
   * The refusal goes where this screen puts every other one — the page's own
   * line under the sections — rather than onto the row. `Secrets.tsx` shows
   * nothing at all when a reveal is refused, which is the "clicking it does
   * nothing" its own header was written about.
   */
  onReveal: (name: string) => void;
  /** Take one back off the screen. Nothing is asked and nothing is logged. */
  onHide: (name: string) => void;
  onReplace: (name: string, value: string) => void;
  onRemove: (name: string) => void;
}) {
  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const [editing, setEditing] = useState<string | null>(null);
  const [pasting, setPasting] = useState(false);

  const here = (candidate: string) => names.includes(candidate);
  const clash = !!name.trim() && here(name.trim());
  const addable = !!name.trim() && !!value && !clash && isVariableName(name.trim());

  const add = () => {
    if (!addable) return;
    onAdd(name.trim(), value);
    setName("");
    setValue("");
  };

  return (
    <Group title={COPY.one.variables} count={names.length} testId="environment-variables">
      {names.map((variable) => (
        <Row
          key={variable}
          name={variable}
          overridden={overriddenBy(repos, repoVariables, variable)}
          mayAdminister={mayAdminister}
          /* `?? null`, not `|| null`. An empty value is a value somebody
             stored, and `""` is falsy — a row that fell back to dots for it
             would say the reveal had not happened. */
          shown={revealed[variable] ?? null}
          editing={editing === variable}
          onEdit={() => setEditing(variable)}
          onReveal={() => onReveal(variable)}
          onHide={() => onHide(variable)}
          onDone={(next) => {
            if (next) onReplace(variable, next);
            setEditing(null);
          }}
          onRemove={() => onRemove(variable)}
        />
      ))}

      {mayAdminister && (
        <>
          {/* **`Paste .env` sits on the same line as `Add`, at equal weight.**
              Nobody types sixteen variables into a form; the file is the shape
              people already have, and putting it behind a disclosure would
              make the rare path the near one. */}
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <input
              value={name}
              onChange={(e) => setName(e.target.value.toUpperCase())}
              onKeyDown={(e) => e.key === "Enter" && add()}
              placeholder={COPY.variables.namePlaceholder}
              autoComplete="off"
              spellCheck={false}
              aria-label={COPY.variables.namePlaceholder}
              className={`h-(--control) w-60 rounded-md border bg-ground px-2.5 font-mono text-code text-bone focus:outline-none ${
                clash ? "border-brick-deep" : "border-line focus:border-dim"
              }`}
            />
            <input
              value={value}
              onChange={(e) => setValue(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && add()}
              type="password"
              placeholder={COPY.variables.valuePlaceholder}
              autoComplete="off"
              aria-label={COPY.variables.valuePlaceholder}
              className="h-(--control) min-w-[150px] flex-1 rounded-md border border-line bg-ground px-2.5 font-mono text-code text-bone focus:border-dim focus:outline-none"
            />
            <button disabled={!addable} onClick={add} className="btn plain control">
              {COPY.variables.add}
            </button>
            <button
              onClick={() => setPasting((v) => !v)}
              aria-expanded={pasting}
              className="btn quiet control"
            >
              <Icon of={FileText} size={14} />
              {COPY.variables.paste}
            </button>
          </div>

          {/* Said while the name is being typed, not after the button. Two
              rows cannot write the same variable, and the way through is the
              row that already has it. */}
          {clash && (
            <p className="mt-2 text-ui text-brick" data-testid="environment-variable-clash">
              {COPY.variables.alreadyHere(name.trim())}
            </p>
          )}

          {pasting && (
            <Paste here={here} onPaste={onPaste} onCancel={() => setPasting(false)} onDone={() => setPasting(false)} />
          )}

          <File
            file={file}
            repos={repos}
            onFile={onFile}
          />
        </>
      )}
    </Group>
  );
}

/**
 * One assignment.
 *
 * The strike is under the name rather than beside it because it is a second
 * line about the same variable, and what it says is a fact about a repository
 * — which is why it names one.
 */
function Row({
  name,
  overridden,
  mayAdminister,
  shown,
  editing,
  onEdit,
  onReveal,
  onHide,
  onDone,
  onRemove,
}: {
  name: string;
  overridden: string[];
  mayAdminister: boolean;
  /** The value, if somebody asked for it. `null` is the dots. */
  shown: string | null;
  editing: boolean;
  onEdit: () => void;
  onReveal: () => void;
  onHide: () => void;
  /** The new value, or nothing if they backed out. */
  onDone: (value: string | null) => void;
  onRemove: () => void;
}) {
  const [value, setValue] = useState("");
  /**
   * **Cleared on the way out, not left in the component.** The field is a
   * password field and the row stays mounted when it closes, so a value typed
   * and then cancelled would still be sitting there the next time somebody
   * pressed *replace* — a secret kept in a form nobody asked to keep it in.
   */
  const done = (next: string | null) => {
    setValue("");
    /* **And the revealed value goes with it.** It was read before this write;
       leaving it up would put the old value beside a name that now holds a
       new one. Cancelling clears it too, rather than leaving somebody to work
       out which of the two they are looking at. */
    onHide();
    onDone(next);
  };

  return (
    <>
    <div className="r">
      <span className="g">
        <Icon of={VariableGlyph} size={16} />
      </span>
      <span className={`flex min-w-0 flex-col gap-1 ${editing ? "flex-none" : "flex-1"}`}>
        <span className="flex min-w-0 items-baseline overflow-hidden font-mono text-code">
          <span className="shrink-0 whitespace-nowrap text-text">{name}</span>
          <span className="shrink-0 px-px text-mute">=</span>
          {/* **Dots at rest.** A value is on screen because somebody asked for
              it, and the line under the row says so. */}
          {!editing &&
            (shown === null ? (
              <span className="shrink-0 tracking-[0.14em] whitespace-nowrap text-mute">{COVERED}</span>
            ) : (
              <code className="shown ml-1" data-testid="environment-variable-shown">
                {shown}
              </code>
            ))}
        </span>
        {/* **No label, no control, nothing clickable.** What a repository sets
            and this overrides, struck through, and that is the whole of
            precedence on this screen. */}
        {overridden.length > 0 && (
          <span
            className="flex flex-wrap items-baseline gap-2.5 font-mono text-micro text-mute"
            data-testid="environment-variable-overrides"
          >
            {overridden.map((repo) => (
              <span key={repo}>
                {repo}{" "}
                <del className="line-through decoration-settling decoration-1">
                  {name}={COVERED}
                </del>
              </span>
            ))}
          </span>
        )}
      </span>

      {editing ? (
        <>
          <input
            autoFocus
            type="password"
            value={value}
            onChange={(e) => setValue(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") done(value || null);
              if (e.key === "Escape") done(null);
            }}
            placeholder={COPY.variables.newValuePlaceholder}
            aria-label={COPY.variables.newValuePlaceholder}
            className="h-(--control) min-w-[150px] flex-1 rounded-md border border-line bg-ground px-2.5 font-mono text-code text-bone focus:border-dim focus:outline-none"
          />
          <button
            disabled={!value}
            onClick={() => done(value || null)}
            className="h-6 shrink-0 rounded-md px-2 text-meta text-dim hover:bg-overlay hover:text-text disabled:opacity-50"
          >
            {COPY.variables.saveValue}
          </button>
          <button
            onClick={() => done(null)}
            className="h-6 shrink-0 rounded-md px-2 text-meta text-dim hover:bg-overlay hover:text-text"
          >
            {COPY.variables.cancelValue}
          </button>
        </>
      ) : (
        mayAdminister && (
          <span className="hov flex shrink-0 items-center gap-0.5">
            {/* **The Vault screen's control, its icons and its words.** Both
                put a held value on screen through the one route that hands one
                back, and the tooltip says what pressing it costs. */}
            <IconButton
              of={shown === null ? Eye : EyeOff}
              onClick={() => (shown === null ? onReveal() : onHide())}
              label={shown === null ? COPY.variables.reveal : COPY.variables.hide}
              hint={shown === null ? COPY.variables.revealHint : COPY.variables.hideHint}
            />
            <button
              onClick={onEdit}
              className="h-6 rounded-md px-2 text-meta text-dim hover:bg-overlay hover:text-text"
            >
              {COPY.variables.replace}
            </button>
            <button
              onClick={onRemove}
              aria-label={COPY.variables.removeLabel(name)}
              className="grid h-6.5 w-6.5 place-items-center rounded-md text-mute hover:bg-overlay hover:text-brick"
            >
              <Icon of={X} size={14} />
            </button>
          </span>
        )
      )}
    </div>
    {/* Said on the screen that revealed it, rather than left in a log somebody
        has to know exists. The read already happened — this is the receipt,
        and it is the Vault screen's own line. */}
    {shown !== null && (
      <p className="logged pl-[52px]" data-testid="environment-variable-logged">
        <Icon of={ScrollText} size={12} />
        {COPY.variables.revealed}
      </p>
    )}
    </>
  );
}

/**
 * A whole `.env`, with what it will do shown before it does it.
 *
 * **A pasted name already here is marked `replaces` on its chip**, which is the
 * one thing somebody needs to know before committing a file they did not write
 * line by line.
 *
 * The chips are names. The text goes up as text — `NewEnv.dotenv` — so the
 * values are read once, on the server, by the parser that also writes the file
 * back out.
 */
function Paste({
  here,
  onPaste,
  onDone,
  onCancel,
}: {
  here: (name: string) => boolean;
  onPaste: (text: string) => Promise<string | null>;
  onDone: () => void;
  onCancel: () => void;
}) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);
  const found = pastedNames(text);

  const add = async () => {
    setBusy(true);
    setRefused(null);
    const said = await onPaste(text);
    setBusy(false);
    /* **Open on a refusal, closed on a write.** The sentence names a line in
       the file, and the file is in this box — closing the panel would take the
       thing somebody has to fix off the screen along with the complaint about
       it. */
    if (said) setRefused(said);
    else onDone();
  };

  return (
    <div className="mt-3 overflow-hidden rounded-xl border border-line bg-ground">
      <textarea
        autoFocus
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          setRefused(null);
        }}
        spellCheck={false}
        aria-label={COPY.variables.paste}
        placeholder={COPY.variables.pastePlaceholder}
        className="scroll-slim block min-h-[118px] w-full resize-y px-3.5 py-3 font-mono text-code text-bone focus:outline-none"
      />
      {found.length > 0 && (
        <div className="border-t border-line-soft px-3.5 py-2.5">
          <div className="flex flex-wrap gap-1.5" data-testid="environment-paste-names">
            {found.map((name) => (
              <span
                key={name}
                className="inline-flex h-6.5 items-center gap-2 rounded-full bg-raise px-2.5 font-mono text-micro text-text"
              >
                {name}
                {here(name) && (
                  <em className="border-l border-line pl-2 font-sans text-micro tracking-normal text-dim not-italic">
                    {COPY.variables.replaces}
                  </em>
                )}
              </span>
            ))}
          </div>
        </div>
      )}
      {/* **The set is refused together**, so the first line says so and the
          server's says which line and why. Two lines because the server's
          begins with its own `line 4:`. */}
      {refused && (
        <div className="border-t border-line-soft px-3.5 py-2.5" data-testid="environment-paste-refused">
          <p className="text-ui text-brick">{COPY.variables.noneAdded}</p>
          <p className="mt-1 font-mono text-code text-brick">{refused}</p>
        </div>
      )}
      <div className="flex flex-wrap items-center gap-2 border-t border-line-soft py-2.5 pr-3 pl-3.5">
        <span className="text-meta text-dim">
          {found.length === 0 && text.trim() ? COPY.variables.nothingToAdd : ""}
        </span>
        <span className="ml-auto flex gap-1.5">
          <button onClick={onCancel} className="btn quiet control">
            {COPY.variables.pasteCancel}
          </button>
          <button
            disabled={found.length === 0 || busy}
            onClick={() => void add()}
            className="btn plain control"
          >
            {COPY.variables.pasteAdd}
          </button>
        </span>
      </div>
    </div>
  );
}

/**
 * Also write a file, and where it lands.
 *
 * **The toggle refuses when there is nowhere to land**, rather than accepting a
 * setting with no effect. It points at a section above it rather than carrying
 * a link, which the prototype's findings record as watched rather than fixed: a
 * line whose job is to stop should not also be a thing to press.
 */
function File({
  file,
  repos,
  onFile,
}: {
  file: string | null;
  repos: string[];
  onFile: (next: string | null) => void;
}) {
  const nowhere = repos.length === 0;
  const on = file !== null && !nowhere;
  /* The same call the editor's Save is disabled by — see `fileFaultFor`. Two
     statements of this would let Save go live over a path the field is
     refusing. */
  const fault = fileFaultFor(file, repos.length);

  return (
    <>
      <div className="mt-4 flex flex-wrap items-center gap-3">
        <button
          type="button"
          role="switch"
          aria-checked={on}
          aria-label={COPY.variables.file}
          disabled={nowhere}
          onClick={() => onFile(on ? null : COPY.variables.fileDefault)}
          className="tog"
          data-testid="environment-file-toggle"
        >
          <i />
        </button>
        <span className={`text-ui ${nowhere ? "text-mute" : "text-bone"}`}>
          {COPY.variables.file}
        </span>
        {on && (
          <span
            className={`inline-flex h-(--control) items-center rounded-md border bg-ground px-2.5 ${
              fault ? "border-brick-deep" : "border-line focus-within:border-dim"
            }`}
          >
            <input
              value={file ?? ""}
              onChange={(e) => onFile(e.target.value)}
              spellCheck={false}
              autoComplete="off"
              aria-label={COPY.variables.file}
              className="w-46 font-mono text-code text-bone focus:outline-none"
            />
          </span>
        )}
      </div>

      {/* **The resolved list is the consequence**, so no sentence has to claim
          it. One path, written into every repository's checkout. */}
      {on && !fault && (
        <div
          className="mt-2.5 ml-10 flex flex-col gap-0.5 font-mono text-code text-dim"
          data-testid="environment-file-lands"
        >
          {landsIn(repos, file ?? "").map((where) => (
            <span key={where}>{where}</span>
          ))}
        </div>
      )}

      {/* Dimmed rather than red: nothing has failed, there is nowhere for the
          file to go yet. A fault in the path somebody typed is red. */}
      {nowhere && (
        <p className="mt-2.5 ml-10 text-ui text-dim" data-testid="environment-file-nowhere">
          {COPY.variables.noRepositories}
        </p>
      )}
      {fault && (
        <p className="mt-2.5 ml-10 text-ui text-brick" data-testid="environment-file-fault">
          {fault}
        </p>
      )}
    </>
  );
}
