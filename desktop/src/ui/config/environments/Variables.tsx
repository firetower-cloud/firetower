/**
 * One Variables list, the values covered, `replace` the only write.
 *
 * **There is no flow for reading a value back**, so nothing here expects one: a
 * read returns names, the row draws dots where the value would be, and the one
 * thing a value gets is being written over. That is the whole of the model and
 * it is why there is no *Reveal*, no copy button and no resolution screen.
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
import { FileText, Variable as VariableGlyph, X } from "lucide-react";
import { Icon } from "~/components/ui";
import { Group } from "~/ui/config/bits";
import { COPY } from "~/ui/config/environments/copy";
import {
  fileFaultFor,
  isVariableName,
  landsIn,
  overriddenBy,
  parseDotenv,
} from "~/ui/config/environments/rules";

/** The dots a covered value is drawn as. */
const COVERED = "••••••••";

export function Variables({
  names,
  repos,
  repoVariables,
  mayAdminister,
  file,
  onFile,
  onAdd,
  onPaste,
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
  /** The path the file is written at, or `null` for no file at all. */
  file: string | null;
  onFile: (next: string | null) => void;
  onAdd: (name: string, value: string) => void;
  /**
   * The variables a pasted file holds, parsed.
   *
   * **Not the text.** A repository's paste goes up whole and the server reads
   * it; an environment's route takes one value at a time, so the file is read
   * here and written one at a time. `parseDotenv` is the parser and
   * `rules.test.ts` holds it to `ft_core::dotenv`'s own answers.
   */
  onPaste: (variables: { name: string; value: string }[]) => void;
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
          editing={editing === variable}
          onEdit={() => setEditing(variable)}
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
            <Paste
              here={here}
              onCancel={() => setPasting(false)}
              onAdd={(variables) => {
                onPaste(variables);
                setPasting(false);
              }}
            />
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
  editing,
  onEdit,
  onDone,
  onRemove,
}: {
  name: string;
  overridden: string[];
  mayAdminister: boolean;
  editing: boolean;
  onEdit: () => void;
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
    onDone(next);
  };

  return (
    <div className="r">
      <span className="g">
        <Icon of={VariableGlyph} size={16} />
      </span>
      <span className={`flex min-w-0 flex-col gap-1 ${editing ? "flex-none" : "flex-1"}`}>
        <span className="flex min-w-0 items-baseline overflow-hidden font-mono text-code">
          <span className="shrink-0 whitespace-nowrap text-text">{name}</span>
          <span className="shrink-0 px-px text-mute">=</span>
          {!editing && (
            <span className="shrink-0 tracking-[0.14em] whitespace-nowrap text-mute">{COVERED}</span>
          )}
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
  onAdd,
  onCancel,
}: {
  here: (name: string) => boolean;
  onAdd: (variables: { name: string; value: string }[]) => void;
  onCancel: () => void;
}) {
  const [text, setText] = useState("");
  /* The same parse the write uses, so the chips cannot promise a name the
     write does not send. */
  const found = parseDotenv(text);

  return (
    <div className="mt-3 overflow-hidden rounded-xl border border-line bg-ground">
      <textarea
        autoFocus
        value={text}
        onChange={(e) => setText(e.target.value)}
        spellCheck={false}
        aria-label={COPY.variables.paste}
        placeholder={COPY.variables.pastePlaceholder}
        className="scroll-slim block min-h-[118px] w-full resize-y px-3.5 py-3 font-mono text-code text-bone focus:outline-none"
      />
      {found.length > 0 && (
        <div className="border-t border-line-soft px-3.5 py-2.5">
          <div className="flex flex-wrap gap-1.5" data-testid="environment-paste-names">
            {found.map(({ name }) => (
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
      <div className="flex flex-wrap items-center gap-2 border-t border-line-soft py-2.5 pr-3 pl-3.5">
        <span className="text-meta text-dim">
          {found.length === 0 && text.trim() ? COPY.variables.nothingToAdd : ""}
        </span>
        <span className="ml-auto flex gap-1.5">
          <button onClick={onCancel} className="btn quiet control">
            {COPY.variables.pasteCancel}
          </button>
          <button
            disabled={found.length === 0}
            onClick={() => onAdd(found)}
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
