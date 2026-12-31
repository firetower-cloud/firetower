/**
 * Saying something to the agent — for real.
 *
 * A message is not keystrokes: pictures go inside it, because the model looks
 * at them; every other file goes into the workspace with `attach_file` and is
 * only *named* in the message, because the agent has its own tools for reading
 * one and sending the bytes twice is waste. Both rules are the web build's.
 *
 * The settings behind the one control (`AgentPicker`) are drawn from what the
 * agent reports it can change (`session_controls`), not from a list kept here —
 * a Codex session must not be offered Opus. Choosing shows as chosen straight
 * away (`remember`) because Claude Code restates the model only at the start of
 * the next turn, and the server's answer overwrites it, so a refused request
 * corrects itself.
 *
 * The meter is the agent's own report of its context window, off the last
 * finished turn. Adding up deltas here would drift.
 */
import { useEffect, useRef, useState } from "react";
import { useMe } from "~/api/generated/auth/auth";
import type { RefObject } from "react";
import { ArrowUp, Diamond, Loader2, Paperclip, Plus, Square, X } from "lucide-react";
import { interruptible, type Conversation } from "~/api/conversation";
import type { Artifact, Attached, Control, ControlKind, Session } from "~/api/generated/model";
import { mentionArtifact, useListArtifacts } from "~/api/generated/artifacts/artifacts";
import { base64, chipFor, Chips, sift, type Chip, type Hand } from "~/ui/attach";
import { directoryOf, MentionRows, Option, rows, useTrigger, type Suggestion } from "~/ui/mention";
import { handleFor, mentionBlock, MOST_ROWS, rankArtifacts, withoutHandle, type Mention } from "~/mentions";
import { useAttachFile, useInterruptSession, useListFiles, useSendTurn } from "~/api/generated/sessions/sessions";
import { useChooseControl, useSessionControls } from "~/api/generated/conversation/conversation";
import { takeDraft } from "~/workspace/draft";
import { delivering, forget as forgetUndelivered, useUndelivered } from "~/workspace/outbox";
import { AccountNotice } from "~/ui/AccountSwitcher";
import { PlanControl, PlanSelectionSheet, usePlanState } from "~/ui/limits/PlanControl";
import { ContextStrip } from "~/ui/limits/ContextStrip";
import { useCompact } from "~/ui/limits/width";
import { useWorkBlocked } from "~/ui/limits/blocked";
import { PersonaLine } from "~/ui/Persona";
import { AgentPicker } from "~/ui/AgentPicker";
import { Mic } from "~/ui/voice/Mic";
import { VoiceDialog } from "~/ui/voice/Dialogs";
import { useVoice } from "~/ui/voice/useVoice";
import { SkillPicker } from "~/ui/SkillPicker";
import { Pop } from "~/ui/Pop";
import { useAgents, useSessionSkillIds, why } from "~/data";
import { fromDefaults } from "~/skills";

/**
 * The limits, the chips and the refusal lines live in `~/ui/attach`.
 *
 * They were here until the New page had to take a dropped file too, and a
 * second copy of the file cap is a second copy of a number the worker also
 * enforces. Re-exported for the screens and the test that already read them
 * off this module.
 */
export { TAKES, type Hand } from "~/ui/attach";

/* The trigger, the list and what a pick writes into the draft live in
   `~/ui/mention`, for the same reason and the same two screens: the home
   composer offers the same `@`, and two copies of one picker is two pickers
   that disagree within a release. */

/** Send's height and corners, which stop and the mic beside it share. */
const SEND = "h-8 rounded-full";

export function Composer({
  session,
  conversation,
  onEcho,
  onRemember,
  onStopping,
  disabled,
  whyNot,
  asking,
  hand,
}: {
  session: Session;
  conversation: Conversation;
  onEcho: (text: string, images: Attached[], by?: { slug: string; name: string }) => void;
  onRemember: (of: "model" | "mode" | "effort", value: string) => void;
  /** Stop was pressed, or the request to stop came back refused. */
  onStopping: (asked: boolean) => void;
  disabled: boolean;
  /**
   * Why it is disabled, when "this session has ended" is not the reason.
   *
   * A workspace whose machine was removed is not `Ended` — nothing ended it —
   * so the placeholder has to say the true thing rather than the usual one.
   */
  whyNot?: string;
  asking: boolean;
  /** Filled in with `take`, for the pane's drop surface to call. */
  hand?: RefObject<Hand | null>;
}) {
  const send = useSendTurn();
  const attach = useAttachFile();
  const interrupt = useInterruptSession();
  const choose = useChooseControl();
  const acp = session.agent === "KimiCode" || session.agent === "CursorAgent";
  /* Only for this agent's name. `ClaudeCode` is how it is stored and sent;
     `Claude Code` is what this install calls it, and the menu is a place a
     person reads. */
  const agents = useAgents();
  const controls = useSessionControls(session.id, { query: { refetchInterval: acp ? 2000 : false } });

  // What a session can be asked to change is not known when it opens: an
  // agent that lists its own models answers a moment later. Saying which model
  // it is running is that moment, so it is the signal to ask again.
  const model = conversation.model;
  const askAgain = controls.refetch;
  useEffect(() => {
    askAgain();
  }, [model, askAgain]);

  /* The draft is taken once, at mount — unless the New page's first message is
     still on its way here, in which case the draft is a copy of *that* message
     and putting it in the box would invite giving the agent the same first
     words twice. `~/workspace/outbox` takes it out of storage when the attempt
     ends; if it never arrived the words come back below as a handback instead. */
  const [text, setText] = useState(() => (delivering(session.id) ? "" : (takeDraft(session.id) ?? "")));
  /* Which skills this session is reading. The chip is an indicator and the
     modal is the control; the count is read from the server rather than kept
     here, so two windows on one session agree. */
  const [picking, setPicking] = useState(false);
  /* The "+" and its menu. Focus goes back to the "+" when the menu closes
     from inside it — Escape, or a row — and is left alone when a click
     elsewhere has already put it somewhere. */
  const [adding, setAdding] = useState<HTMLElement | null>(null);
  const plus = useRef<HTMLButtonElement>(null);
  const file = useRef<HTMLInputElement>(null);
  const addFile = useRef<HTMLButtonElement>(null);
  /* Opening it puts the keyboard on its first row, after the frame in which
     the menu measures and places itself. */
  useEffect(() => {
    if (!adding) return;
    const frame = requestAnimationFrame(() => addFile.current?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [adding]);
  const doneAdding = () => {
    const inside = !!document.activeElement?.closest('[role="menu"]');
    setAdding(null);
    if (inside) plus.current?.focus();
  };
  const skills = useSessionSkillIds(session.id);
  const [chips, setChips] = useState<Chip[]>([]);
  const [refused, setRefused] = useState<string | null>(null);
  const nextId = useRef(0);
  /* How many are on the message, read synchronously: two drops in the same
     tick both have to see the slots the other took, and state would not have
     landed yet. Reconciled from the real list after every render. */
  const held = useRef(0);
  /** Clicked, and not yet confirmed by the server or by the agent. */
  const [chosen, setChosen] = useState<Partial<Record<ControlKind, string>>>({});
  const box = useRef<HTMLTextAreaElement>(null);
  /* The bar gives things up in a fixed order as it narrows — the effort
     qualifier, then the context figure, then the plan qualifier — and the
     width it has is not the window's. See `useCompact`. */
  const bar = useRef<HTMLDivElement>(null);
  const compact = useCompact(bar);
  /* **Nothing ticked means work cannot start, and the composer is where
     that has to bite.** The sheet says so where it can be undone; a bar that
     stayed live under it would be announcing a constraint it does not keep. */
  const blocked = useWorkBlocked(session);
  const { pool } = usePlanState(session);
  const off = disabled || !!blocked;
  /* Which plans this can use. One sheet for the composer: the plan menu, the
     account pane and the notice that says there is nothing left all open it,
     because there is one boundary and one place it is set. */
  const [choosing, setChoosing] = useState(false);
  /* Dictation writes into `text` like a second pair of hands. It is given the
     box because stopping puts the caret back where the words ended, and the
     setter because everything it hears is an ordinary edit to the draft —
     there is no second field, and nothing it produces is sent on its own. */
  const voice = useVoice({ text, setText, box });
  const listening = voice.state.at !== "idle" && voice.state.at !== "asking";

  /* `/` offers the commands this install actually has, as the agent reported
     them at startup; `@` offers the artifacts this person can reach and then
     files off the worker, one directory at a time, relative to the workspace
     root. Commands and files are the web build's affordances; artifacts are
     `~/mentions`. The list is read at the caret, and Escape closes it until
     the next trigger — `useTrigger` remembers which one was waved away. */
  const { token, open, pick, setPick, moved, dismiss, replace } = useTrigger(text, setText, box);

  /* What `Posters` keeps warm for every screen; no interval of its own. */
  const library = useListArtifacts();
  const wantFiles = open && token?.kind === "@";
  const listing = useListFiles(session.id, { path: directoryOf(token?.query ?? "") }, { query: { enabled: !!wantFiles, staleTime: 30_000 } });

  const commands: Suggestion[] =
    open && token?.kind === "/"
      ? conversation.commands
          .filter((c) => c.name.toLowerCase().startsWith(token.query.toLowerCase()))
          .slice(0, MOST_ROWS)
          .map((c) => ({ kind: "command", value: `/${c.name}`, hint: c.description ?? undefined }))
      : [];
  const artifacts = open && token?.kind === "@" ? rankArtifacts(library.data ?? [], token.query, session.id) : [];
  const files: Suggestion[] =
    open && token?.kind === "@"
      ? ((listing.data ?? []) as { name: string; directory: boolean }[])
          .filter((f) => f.name.toLowerCase().startsWith((token.query.split("/").pop() ?? "").toLowerCase()))
          .map((f) => {
            const dir = directoryOf(token.query);
            const full = (dir ? `${dir}/` : "") + f.name + (f.directory ? "/" : "");
            return { kind: "file", value: `@${full}`, hint: f.directory ? "directory" : undefined };
          })
      : [];
  /* Eight rows in all, as the `/` list has always had: up to five artifacts,
     and the files fill what is left. */
  const suggestions: Suggestion[] = token?.kind === "/" ? commands : rows(artifacts, files).suggestions;
  /* An empty library is said once, so the feature can be found at all; the
     line goes as soon as a query is typed. */
  const libraryEmpty = library.isSuccess && (library.data?.length ?? 0) === 0;
  const panel = open && token !== undefined && (token.kind === "/" ? suggestions.length > 0 : suggestions.length > 0 || token.query !== "" || libraryEmpty);

  /* Who is about to speak. Read here rather than guessed downstream: an
     optimistic bubble with no author is read as the owner's. */
  const me = useMe();
  const mySelf =
    me.data?.user?.slug && me.data.user.username
      ? { slug: me.data.user.slug, name: me.data.user.username }
      : undefined;

  const mentioned = () => chips.flatMap((c) => (c.artifact && c.handle ? [{ artifact: c.artifact, handle: c.handle }] : []));

  /* A pick rewrites the token in place. A file or a command becomes its own
     text, as before. An artifact becomes a handle in the sentence and a chip
     in the row above it, and its page starts its way into the workspace. */
  const accept = (chosen: Suggestion) => {
    if (!token) return;
    const inserted =
      chosen.kind === "artifact"
        ? `@${handleFor(chosen.artifact, mentioned())} `
        : `${chosen.value}${chosen.value.endsWith("/") ? "" : " "}`;
    replace(inserted);
    if (chosen.kind === "artifact") void mention(chosen.artifact, inserted.trim().slice(1));
  };

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    el.style.height = "0px";
    el.style.height = `${Math.min(el.scrollHeight, 220)}px`;
  }, [text]);

  const settle = (id: number, done: Partial<Chip>) =>
    setChips((all) => all.map((c) => (c.id === id ? { ...c, ...done, pending: false } : c)));
  const forget = (id: number) => {
    setChips((all) => all.filter((c) => c.id !== id));
    held.current = Math.max(0, held.current - 1);
  };

  /* The chip appears before the page has landed, like a dropped file's, and
     settles with where it went. A refusal — the host unreachable, the artifact
     gone since the list was drawn — takes the chip and its handle back and
     says so on the line the composer already has for that. */
  const mention = async (artifact: Artifact, handle: string) => {
    if (chips.some((c) => c.artifact?.id === artifact.id)) return;
    const chip: Chip = { id: nextId.current++, name: artifact.title, kind: "artifact", size: `v${artifact.version}`, pending: true, artifact, handle };
    held.current += 1;
    setChips((all) => [...all, chip]);
    try {
      const placed = await mentionArtifact(session.id, { artifactId: artifact.id });
      settle(chip.id, { path: placed.path });
    } catch (e) {
      forget(chip.id);
      setText((was) => withoutHandle(was, handle));
      setRefused(`${artifact.title} could not be put in the workspace. ${why(e)}`.trim());
    }
  };

  /* Removing the chip removes the handle: the chip is the attachment, and a
     handle left behind would read as a reference the agent cannot follow. */
  const drop = (c: Chip) => {
    forget(c.id);
    const handle = c.handle;
    if (handle) setText((was) => withoutHandle(was, handle));
  };

  /* Whatever the real list says, that is how many are held. Cheap, and it
     undoes any drift the synchronous reservation above may have introduced. */
  useEffect(() => {
    held.current = chips.length;
  }, [chips]);

  /* The first message the New page could not deliver.

     Starting a workspace with a file attached cannot send anything until the
     bring-up is over, so `~/workspace/outbox` waits for it off-screen. This is
     where the waiting is answered for when it did not work: the sentence goes
     on the line the composer already has for a refusal, and the message —
     including any paths that did land — goes back in the box, so one press
     sends all of it without putting a file in the workspace twice.

     The workspace is asked about as well as the run: the New page starts one
     run, and `Workbench` draws whichever of the workspace's runs it judges you
     came to read — which, once a second agent has been added or this run has
     ended, is not the same one. Keyed on the run alone, this is a sentence
     nobody is ever shown. */
  const undelivered = useUndelivered(session.id, session.workspaceId);
  useEffect(() => {
    if (!undelivered) return;
    setRefused(undelivered.why);
    /* Above anything typed since rather than instead of it: both are the same
       person's words, and dropping either because the other exists would be
       the silent loss this whole path is here to avoid. */
    const back = undelivered.text;
    if (back) setText((was) => (was.trim() ? `${back}\n\n${was}` : back));
    forgetUndelivered(session.id, session.workspaceId);
  }, [undelivered, session.id, session.workspaceId]);

  const take = async (list: FileList | File[] | null, refusals: string[] = []) => {
    const offered = [...(list ?? [])];
    if (offered.length === 0 && refusals.length === 0) return;
    setRefused(null);

    /* Too big and too many are both decided before anything is shown, so an
       oversize file never appears as a chip that then vanishes. */
    const { taken: files, refusals: refused } = sift(held.current, offered, refusals);
    const complaints = [...refused];

    /* Said now, not at the end. Everything refused so far — too big, too many,
       a folder — was decided before a single byte moved, and hearing about it
       after ten uploads have finished is hearing about it too late to do
       anything. Failures found during the loop are added to this line as they
       happen. */
    if (complaints.length) setRefused(complaints.join(" "));

    /* Every chip at once, before the first byte moves: the slots are reserved
       in the same breath they are counted, and the row fills in place. */
    const taken = files.map((file) => ({ file, chip: chipFor(nextId.current++, file, true) }));
    if (taken.length) {
      held.current += taken.length;
      setChips((all) => [...all, ...taken.map((t) => t.chip)]);
    }

    /* One at a time on purpose. Ten parallel uploads of twenty-five megabytes
       is ten bodies in flight through every hop at once; the spinner is what
       makes waiting legible, not concurrency. */
    for (const { file, chip } of taken) {
      try {
        const data = await base64(file);
        if (chip.kind === "image") {
          settle(chip.id, { image: { mediaType: file.type, data } });
          continue;
        }
        const { path } = await attach.mutateAsync({ id: session.id, data: { name: file.name, data } });
        settle(chip.id, { path });
      } catch {
        forget(chip.id);
        complaints.push(
          chip.kind === "image"
            ? `${file.name} could not be read.`
            : `${file.name} could not be put in the workspace.`,
        );
        setRefused(complaints.join(" "));
      }
    }
  };

  useEffect(() => {
    if (!hand) return;
    hand.current = (files, refusals) => void take(files, refusals);
    return () => {
      hand.current = null;
    };
  });

  /** Something is still being read or uploaded, so the message is incomplete. */
  const busy = chips.some((c) => c.pending);

  const submit = (said: string = text) => {
    /* Sending mid-upload would send the message without the file it was about
       — the path does not exist until the upload answers. */
    if (send.isPending || off || busy) return;
    const images = chips.flatMap((c) => (c.image ? [c.image] : []));
    const named = chips.filter((c) => c.kind === "file" && c.path).map((c) => c.path).join("\n");
    /* A mention is an attachment too, named under the message — with the
       title, the version and where it came from, which a bare path would not
       say. The handle in the sentence is what each line resolves. */
    const mentions: Mention[] = chips.flatMap((c) =>
      c.kind === "artifact" && c.artifact && c.handle && c.path ? [{ handle: c.handle, artifact: c.artifact, path: c.path }] : [],
    );
    const message = [said.trim(), named, mentionBlock(mentions, session.id)].filter(Boolean).join("\n\n");
    if (!message && images.length === 0) return;

    /* Named here, where it is known. The optimistic bubble is drawn before
       anything has been anywhere, so a turn with no author on it falls back to
       the owner — and a colleague watched their own message appear under
       somebody else's name until the round trip finished. */
    onEcho(message, images, mySelf);
    send.mutate({ id: session.id, data: { text: message, images } });
    setText("");
    setChips([]);
    held.current = 0;
  };

  /* Send, pressed while still talking. Not a refusal and not a race: the last
     words are still arriving, so dictation is asked to settle and hands back
     the finished text. Sending `text` here instead would send the sentence
     minus whatever was in flight, which is the failure nobody would report as
     a bug — they would just re-type the end of the sentence and think nothing
     of it. */
  const say = () => (listening ? voice.stop((said) => submit(said)) : submit());

  /* Pressing stop asks the agent to end the turn; the turn ending is what says
     it worked, so the button waits on that rather than on the request it sent.
     A refusal is said out loud: a click that did nothing and reported nothing
     is indistinguishable from an agent that ignored it, and that is exactly
     what this button was before. */
  const stopping = conversation.stopping ?? false;
  const stop = () => {
    if (stopping) return;
    onStopping(true);
    interrupt.mutate(
      { id: session.id },
      {
        onError: (e) => {
          onStopping(false);
          setRefused(`The agent could not be stopped. ${e instanceof Error ? e.message : ""}`.trim());
        },
      },
    );
  };

  const set = (kind: ControlKind, value: string) => {
    if (acp) {
      if (choose.isPending) return;
      setRefused(null);
      choose.mutate({ id: session.id, data: { kind, value } }, {
        onError: (e) => setRefused(`The setting could not be confirmed. ${e instanceof Error ? e.message : ""}`.trim()),
        onSettled: () => controls.refetch(),
      });
      return;
    }
    if (kind === "model" || kind === "mode" || kind === "effort") onRemember(kind, value);
    setChosen((was) => ({ ...was, [kind]: value }));
    choose.mutate({ id: session.id, data: { kind, value } }, { onSuccess: () => controls.refetch() });
  };

  const offered: Control[] = controls.data ?? [];
  /* What a picker shows. `chosen` is the optimistic note of what was just
     clicked and an ACP session ignores it — `current` is what the agent has
     actually confirmed, and until that arrives the label must not claim a
     value that may yet be refused. The conversation's own model and mode are
     the last resort, for a control the agent has not reported on yet. */
  const shown = (c: Control) =>
    (acp ? c.current : chosen[c.kind] ?? c.current) ??
    (c.kind === "model" ? conversation.model : c.kind === "mode" ? conversation.mode : undefined) ??
    undefined;
  const usage = conversation.usage;

  return (
    <div className="shrink-0 px-8 pb-6">
      <div className="mx-auto w-full max-w-[46rem]">
        <AccountNotice onChoosePlans={() => setChoosing(true)} />
        {choosing && <PlanSelectionSheet session={session} onClose={() => setChoosing(false)} />}
        {voice.blocked && (
          <VoiceDialog blocked={voice.blocked} onDismiss={voice.dismiss} onConfigure={voice.configure} local={voice.local} />
        )}
        {adding && (
          <Pop anchor={adding} onClose={doneAdding} width={248} align="left">
            <div className="py-1">
              <button
                ref={addFile}
                type="button"
                className="prow tight"
                onClick={() => {
                  file.current?.click();
                  doneAdding();
                }}
              >
                <span className="grid h-5 w-5 shrink-0 place-items-center text-mute">
                  <Paperclip className="h-4 w-4" strokeWidth={1.6} />
                </span>
                <span className="lbl flex-1">Add a file</span>
              </button>
              {/* Beside the model and the mode, because all three decide how
                  the next turn is answered — and so it opens the picker that
                  confirms a change, as the chip it replaces did. */}
              <button
                type="button"
                className="prow tight mt-1 border-t border-line pt-2"
                title={
                  fromDefaults(skills.data, skills.repos, skills.alwaysOn)
                    ? `Which skills this agent is reading: your ${fromDefaults(skills.data, skills.repos, skills.alwaysOn)}`
                    : "Which skills this agent is reading"
                }
                onClick={() => {
                  setAdding(null);
                  setPicking(true);
                }}
              >
                <span className="grid h-5 w-5 shrink-0 place-items-center text-mute">
                  <Diamond className="h-4 w-4" strokeWidth={1.6} />
                </span>
                <span className="lbl flex-1">Skills</span>
                <span className="text-meta tabular-nums text-mute">{skills.data.length}</span>
              </button>
            </div>
          </Pop>
        )}
        {picking && (
          <SkillPicker
            session={session}
            onClose={() => {
              setPicking(false);
              plus.current?.focus();
            }}
          />
        )}
        {refused && (
          <div className="mb-2 flex items-center gap-2 text-meta text-brick">
            <X className="h-3.5 w-3.5" strokeWidth={2} />
            {refused}
          </div>
        )}

        {/* **`composer-edge`, which is the home composer's edge and nothing
            else.** This card wore `--shadow-float` and a Tailwind border
            while the home's moved to a hairline and a contact shadow, so the
            two disagreed — and a sweep of `styles.css` could not find it,
            because the treatment was written here in utilities rather than
            there in a rule.

            The edge only, not `.composer` itself: that class pads the card,
            and this one's textarea already carries `px-4 py-3.5`. Wearing it
            whole would pad twice. */}
        <div
          className={`composer-edge relative rounded-2xl bg-panel ${
            off ? "opacity-60" : ""
          }`}
        >
          <Chips chips={chips} onDrop={drop} />

          {/* Docked above the box rather than floated at the caret: the card
              grows upward, the way the model menu opens upward, and there is
              nothing to clip or to position. Two sections for `@`, each gone
              when empty, so a workspace with no artifacts sees the list it
              always had. */}
          {panel && token && (
            <div id="composer-suggestions" role="listbox" aria-label={token.kind === "@" ? "Artifacts and files to mention" : "Commands"} className="mx-3 mt-3 overflow-hidden rounded-lg border border-line bg-overlay">
              {token.kind === "/" ? (
                suggestions.map(
                  (sug, n) =>
                    sug.kind !== "artifact" && (
                      <Option key={sug.value} n={n} on={n === pick} onHover={() => setPick(n)} onPick={() => accept(sug)}>
                        <span className={`font-mono text-ui ${n === pick ? "text-bone" : "text-text"}`}>{sug.value}</span>
                        {sug.hint && <span className="truncate text-meta text-mute">{sug.hint}</span>}
                      </Option>
                    ),
                )
              ) : (
                <MentionRows
                  artifacts={artifacts}
                  files={files}
                  sessionId={session.id}
                  query={token.query}
                  libraryEmpty={libraryEmpty}
                  offersFiles
                  pick={pick}
                  onHover={setPick}
                  onPick={accept}
                />
              )}
            </div>
          )}

          <textarea
            ref={box}
            rows={1}
            value={text}
            disabled={off}
            aria-autocomplete="list"
            aria-expanded={panel}
            aria-controls={panel ? "composer-suggestions" : undefined}
            aria-activedescendant={panel && suggestions.length > 0 ? `composer-option-${pick}` : undefined}
            onSelect={(e) => moved(e.currentTarget.selectionStart ?? e.currentTarget.value.length)}
            onChange={(e) => {
              moved(e.target.selectionStart ?? e.target.value.length);
              voice.typed(e.target.value);
            }}
            onPaste={(e) => e.clipboardData.files.length && take(e.clipboardData.files)}
            onKeyDown={(e) => {
              if (panel && suggestions.length > 0) {
                if (e.key === "ArrowDown") { e.preventDefault(); setPick((n) => Math.min(n + 1, suggestions.length - 1)); return; }
                if (e.key === "ArrowUp") { e.preventDefault(); setPick((n) => Math.max(n - 1, 0)); return; }
                if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) { e.preventDefault(); accept(suggestions[pick]); return; }
              }
              /* Leaves the sentence exactly as typed and stays away until the
                 next trigger — not the trailing space this used to add, which
                 was a visible edit to somebody's words. */
              if (panel && e.key === "Escape") { e.preventDefault(); dismiss(); return; }
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                say();
              }
            }}
            placeholder={
              blocked ?? (disabled ? (whyNot ?? "This session has ended.") : asking ? "Answer above, or say something else" : "Say something to the agent")
            }
            className="in scroll-slim block resize-none bg-transparent px-4 py-3.5 placeholder:text-mute focus:outline-none"
          />

          {/* The controls wrap; send does not.
              Labels come from whichever agent this is and some are long —
              `Workspace + network`, `gpt-6.1-sol`. They used to wrap *inside* a
              fixed-height control, which put two lines of text in a 28px box
              and read as overlapping junk. Each control is one line now
              (`.control` says so), and when they no longer fit they move onto
              a second line whole, which is the one way this degrades without
              anything becoming unreadable.

              Squeezing them instead was tried and is worse: four controls
              sharing a narrow column shrink to `G…`, `Ask …` and an Effort
              button with no word in it at all. */}
          <div ref={bar} className="flex items-start gap-1.5 px-2.5 pb-2.5">
            <div className="flex min-w-0 flex-1 flex-wrap items-center gap-1.5">
            {/* **One "+" for what goes in with the message**: a file, and the
                skills the agent is reading. It used to be a paperclip and a
                "3 skills" chip side by side. The skills keep their own
                picker: changing the set changes the system prompt and the
                next turn re-bills the conversation, so it stays a choice
                that is confirmed (`SkillPicker`), opened from the menu,
                rather than switches that act on the spot.

                The file input is out here, not in the menu, so it outlives
                the menu while the system's file dialog is open. Same input
                as the paperclip had. */}
            <button
              ref={plus}
              type="button"
              onClick={(e) => {
                const at = e.currentTarget;
                setAdding((o) => (o ? null : at));
              }}
              aria-haspopup="menu"
              aria-expanded={!!adding}
              aria-label="Add files and skills"
              title="Add files and skills"
              className={`grid aspect-square shrink-0 place-items-center text-mute transition-colors hover:bg-raise hover:text-bone ${SEND} ${
                adding ? "bg-raise text-bone" : ""
              }`}
            >
              <Plus className="h-4 w-4" strokeWidth={1.75} />
            </button>
            <input ref={file} type="file" multiple className="hidden" onChange={(e) => take(e.target.files)} />

            <AgentPicker
              agent={session.agent}
              agentLabel={agents.data.find((a) => a.kind === session.agent)?.label}
              controls={offered}
              valueOf={shown}
              disabled={acp && choose.isPending}
              onPick={set}
              compact={compact}
              /* The plans this conversation may run on, so the model pane
                 can say what choosing one will cost. Ticked only: a figure
                 drawn from a plan outside the selection would be headroom
                 nothing is allowed to spend. */
              accounts={pool}
            />

            {/* How much allowance is left and what happens when it is gone,
                on one control, said where the account is chosen rather than
                in a hint row underneath. It carries the policy as its
                qualifier, which is what let the second chip go. */}
            <PlanControl session={session} compact={compact} onChoosePlans={() => setChoosing(true)} />

            {/* A different quantity entirely, and drawn so it cannot be read
                as the same one: the plan drains on the provider's clock and
                is shared; this fills inside one conversation and resets when
                it ends. Upright segments against the plan's lying-down bars. */}
            {usage?.contextWindow ? (
              <ContextStrip
                used={usage.contextUsed ?? 0}
                window={usage.contextWindow}
                compact={compact}
              />
            ) : null}

            </div>

            {/* **Beside send, and outside the group that wraps**, so it stays
                on the first line next to it however the controls fold. It is
                a way of typing, and it belongs beside the thing that sends
                what was typed — the new-workspace composer draws it in the
                same place. */}
            {voice.possible && <Mic state={voice.state} onStart={voice.start} onStop={voice.stop} pair={SEND} />}

            {/* `interruptible`, not `working`: a subagent the turn left
                running keeps the session working, but an interrupt cannot
                reach it — so the button would report success and do nothing. */}
            {interruptible(conversation) ? (
              <button
                onClick={stop}
                disabled={stopping}
                title={stopping ? "Stopping" : "Interrupt the agent"}
                className={`${SEND} ml-auto grid w-8 place-items-center border border-line bg-raise text-bone transition-colors hover:bg-overlay disabled:text-mute disabled:hover:bg-raise`}
              >
                {stopping ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" strokeWidth={2.5} />
                ) : (
                  <Square className="h-3.5 w-3.5" strokeWidth={2.5} />
                )}
              </button>
            ) : (
              <button
                onClick={say}
                disabled={off || busy || (!text.trim() && chips.length === 0)}
                title={blocked ?? (busy ? (chips.some((c) => c.pending && c.kind === "artifact") ? "Waiting for the artifact" : "Waiting for the files") : "Send")}
                className={`${SEND} ml-auto grid w-8 place-items-center bg-bone text-ground transition-opacity duration-150 hover:opacity-90 disabled:bg-raise disabled:text-mute`}
              >
                <ArrowUp className="h-4 w-4" strokeWidth={2.5} />
              </button>
            )}
          </div>
        </div>

        {/* **No key-hint row.** `⏎ send` and `⇧⏎ new line` are learned on the
            first message and then read on every screen for the rest of the
            product's life — the drawing has no such row, and what used to sit
            beside them is in the bar above now. This is only what is actually
            happening: a microphone that is listening, and a limit that has
            been hit. */}
        {(listening || (conversation.limits && conversation.limits.status !== "allowed")) && (
          <div className="mt-2 flex items-center gap-3 px-1 text-meta text-mute">
            {listening && (
              <span className="text-dim">
                {voice.state.at === "connecting"
                  ? "Connecting…"
                  : voice.state.at === "settling"
                    ? "Finishing what you said…"
                    : "Listening — click to stop"}
              </span>
            )}
            {conversation.limits && conversation.limits.status !== "allowed" && (
              <span className="ml-auto text-ember-ink">{conversation.limits.window}: {conversation.limits.status}</span>
            )}
            {/* What this session is. Whose allowance it spends is on the
                plan control in the bar above, with how much of it is left and
                what happens when it runs out — three things that were spread
                across this row and two chips. */}
            <PersonaLine sessionId={session.id} profileId={session.profileId} />
          </div>
        )}
      </div>
    </div>
  );
}
