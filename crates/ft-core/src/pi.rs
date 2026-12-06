//! pi's RPC records, and their replayable projection into the conversation.
//!
//! pi is driven as a long-lived child in `--mode rpc`: newline-delimited JSON
//! commands on its stdin, responses and session events on its stdout, and
//! diagnostics on stderr which are **never** read as protocol data. The durable
//! worker owns that connection — see `ft_worker::pi` — and journals both
//! directions, because pi does not echo the prompts it is given and names no
//! turn of its own. The process epoch plus an ordinal makes those identities
//! stable when the same journal is read a second time.
//!
//! Two rules decide most of what follows, and both are pi's own:
//!
//! * **A turn is over on `agent_settled`, never on `agent_end`.** `agent_end`
//!   closes one low-level run; retries, overflow recovery, compaction, steering
//!   and follow-up work all continue past it. `agent_settled` is pi saying it
//!   will not continue by itself.
//! * **A `prompt` that was *handled* starts no run**, so no `agent_settled`
//!   ever arrives for it. Waiting unconditionally hangs. See [`Record::Sent`]
//!   and the `disposition` branch in [`PiNormaliser::push`].
use crate::turn::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// What the bridge writes down, in both directions.
///
/// Tagged `pi` so one journal can hold these beside nothing else — a line that
/// does not parse as one is not a pi record and is ignored rather than guessed
/// at.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "pi")]
pub enum Record {
    /// A new bridge process. Everything keyed before this belongs to a
    /// connection that is gone.
    Started { epoch: String },
    /// A command written to pi's stdin.
    Sent { message: Value },
    /// A record read from pi's stdout.
    Received { message: Value },
    /// The session pi is in, once it is known.
    Ready {
        session: String,
        /// Where pi persists it, which is what a later process resumes by.
        /// Absent for an ephemeral session.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
    },
    /// What the session has used, as `get_session_stats` last answered.
    ///
    /// A gauge, not a bill. pi reports the whole bill per assistant message on
    /// the wire, so this is never summed into one — it is here for the context
    /// occupancy, which is the only number the per-message figures cannot give.
    ///
    /// Written by the bridge immediately *before* the `agent_settled` that ends
    /// a turn, so the turn it describes is still open when it arrives. The same
    /// arrangement, and for the same reason, as ACP's `Metered`.
    Stats {
        context_used: Option<u64>,
        context_window: Option<u64>,
        /// pi's own cumulative totals for the session, which is what makes this
        /// a reconciliation rather than a second opinion.
        session_tokens: Option<u64>,
        session_cost_usd: Option<f64>,
    },
    /// A tool call pi's approval gate asked about, and what was answered.
    ///
    /// Written beside the wire response rather than instead of it. pi's
    /// `confirm` carries one bit, so *allow* and *allow always* are the same
    /// three bytes on the stream and a journal read back a second time could
    /// not tell them apart — which is the difference between a session where
    /// somebody approved one command and one where they stopped being asked.
    Decided { req: String, decision: Decision },
    /// A tool call this connection has put to somebody, and is waiting on.
    ///
    /// **Diagnostic, not a decision.** `RequestOpened` is still raised off
    /// the `Received` record, so nothing about routing turns on this — it is
    /// here because routing *successfully* was the one outcome the journal
    /// did not record, which made "the bridge parked it and is waiting" and
    /// "the bridge never looked at it" the same two lines on disk. Those are
    /// opposite bugs and they cost a day to tell apart.
    Asked { req: String },
    /// A blocking dialog this connection could not route, and let go of
    /// rather than leave pi waiting on.
    ///
    /// **A dropped dialog used to look exactly like no dialog at all.** The
    /// journal showed it arriving and then nothing: pi blocks for ever on an
    /// unanswered `confirm`, the gate carries no timeout on purpose, and the
    /// session simply stopped with nothing anywhere saying why. That is a
    /// check that never ran looking identical to a check that passed, and it
    /// is the shape this record exists to make impossible.
    Unrouted { title: String, epoch: String },
    /// The connection ended badly, with whatever it ended on.
    Failed { detail: String },
}

/// The dialog title Firetower's gate uses, and the first half of how one of
/// its requests is told from everything else on the same channel.
///
/// `notify`, `setStatus`, `setWidget`, `setTitle` and `set_editor_text` are
/// fire-and-forget and still arrive as `extension_ui_request` carrying an
/// `id`, and any other extension's dialogs arrive the same way — so answering
/// every request that turns up would mean writing answers to questions nobody
/// asked us. Matched together with the method and the connection token; see
/// [`approval_asked`].
pub const APPROVAL_TITLE: &str = "firetower:approve";

/// The title the gate's proof-of-life dialog carries.
///
/// **An extension that loads but registers no `tool_call` hook leaves
/// execution permitted.** A handler that throws blocks the call; no handler
/// at all means the tool simply runs, and nothing anywhere reports it. So
/// passing `-e` and assuming is not a gate — and neither is asking whether
/// the extension registered a *command*, which proves that a command was
/// registered and nothing about a hook. An exception, a reorder, or a
/// `return` added later breaks that inference silently, which is the class of
/// failure this gate exists to prevent.
///
/// So the gate is made to **show itself**: a second hook, `user_bash`, which
/// the bridge triggers with [`PROBE_COMMAND`] and watches arrive. Registering
/// it is data-dependent on `pi.on("tool_call", …)` having returned, so it
/// cannot exist without the enforcement hook existing first.
///
/// It proves a hook firing rather than a fact an extension asserts about
/// itself. It is not a defence against a hostile extension — an agent running
/// as the same user can defeat any same-user mechanism — and it is not meant
/// to be. What it buys is that **Firetower never prompts a model while its own
/// enforcement point might be absent.**
pub const PROBE_TITLE: &str = "firetower:probe";

/// What the bridge asks pi to run to make the gate show itself.
///
/// pi's RPC `bash` command fires the `user_bash` event — verified against
/// v1.8.0 — which is the only hook a client can trigger without a model.
/// Nothing executes it: the gate answers with a result, and pi records a
/// finished command without running one. With no gate loaded it falls through
/// to a shell, where it is an unknown command that does nothing, and the
/// session does not start anyway.
pub const PROBE_COMMAND: &str = "firetower-gate-probe";

/// How the gate is told which connection it is gating for.
///
/// Set on pi's environment by the bridge that launches it, and read by
/// `ft-approve.ts` each time its default export runs — which pi does again on
/// a session switch, so nothing the gate reads is carried across one. It
/// cannot change under a running process: the bridge sets it once, at spawn,
/// from the epoch it had just minted.
pub const APPROVAL_ENV: &str = "FIRETOWER_PI_APPROVAL";

/// What the gate is asking about.
pub struct Asked {
    /// pi's own id for the dialog, which its answer has to carry back
    /// unchanged. A string in every release seen, but kept as it arrived: an
    /// id that is reshaped on the way through is an id that matches nothing.
    pub id: Value,
    /// Which tool is being held.
    pub tool: String,
    /// What it was called with.
    pub input: Value,
}

/// The command that makes this connection's gate show itself.
pub fn probe(id: &str) -> Value {
    json!({
        "id": id,
        "type": "bash",
        "command": PROBE_COMMAND,
        // It is bookkeeping, not conversation. Without this the probe would
        // be handed to the model on the next prompt as a command somebody ran.
        "excludeFromContext": true,
    })
}

/// A dialog on the extension UI channel, if it is one of this connection's.
///
/// Returns the title's own prefix — [`APPROVAL_TITLE`] or [`PROBE_TITLE`] —
/// so the two are told apart by the same matcher rather than by two that can
/// drift. The method has to be `confirm`, because the channel also carries
/// five fire-and-forget methods wanting no answer; the title has to be one of
/// ours, because another extension's dialog is not ours to answer; and the
/// epoch has to be this bridge process's, so an answer written for the
/// process before this cannot reach a request id this one reused.
fn ours<'a>(message: &Value, epoch: &str, titles: &[&'a str]) -> Option<&'a str> {
    if message["type"] != "extension_ui_request" || message["method"] != "confirm" {
        return None;
    }
    let title = message["title"].as_str()?;
    titles
        .iter()
        .copied()
        .find(|prefix| title == format!("{prefix}:{epoch}"))
}

/// Whether this record is this connection's gate proving it is there.
///
/// The dialog's own id, which has to be answered like any other — it is a
/// blocking `confirm`, and the gate is inside it. Nobody is asked: the answer
/// is Firetower's own, and the only thing that matters is that it arrived.
pub fn probe_answered(message: &Value, epoch: &str) -> Option<Value> {
    ours(message, epoch, &[PROBE_TITLE])?;
    message.get("id").filter(|id| !id.is_null()).cloned()
}

/// Whether this record is **this connection's** gate asking about a tool call.
///
/// Three things have to agree, and each of them rules out a different mistake:
/// the **method**, because the channel also carries five fire-and-forget
/// methods that want no answer at all; the **title**, because another
/// extension's dialog is not ours to answer; and the **connection token**,
/// which is the bridge's epoch — so an answer written for the process before
/// this one cannot authorise a request id this one happens to have reused.
///
/// A body that does not parse is still one of ours and still has to be
/// answered: the tool is blocked until it is. It is reported with what could
/// be read, never dropped.
pub fn approval_asked(message: &Value, epoch: &str) -> Option<Asked> {
    ours(message, epoch, &[APPROVAL_TITLE])?;
    let id = message.get("id").filter(|id| !id.is_null())?.clone();
    let body: Value = message["message"]
        .as_str()
        .and_then(|body| serde_json::from_str(body).ok())
        .unwrap_or_default();
    Some(Asked {
        id,
        tool: body["tool"].as_str().unwrap_or("a tool").to_string(),
        input: match body["input"].is_null() {
            true => json!({}),
            false => body["input"].clone(),
        },
    })
}

/// pi's dialog methods — the ones that block until somebody answers.
///
/// The other five on this channel (`notify`, `setStatus`, `setWidget`,
/// `setTitle`, `set_editor_text`) are fire-and-forget: they want no answer and
/// nothing waits on them. These four stop the agent until one arrives.
const DIALOGS: [&str; 4] = ["select", "confirm", "input", "editor"];

/// A blocking dialog that is **not** this connection's, and so cannot be put
/// to anybody — its id, and the title it arrived under.
///
/// Ask this only after [`approval_asked`] and [`probe_answered`] have both
/// declined it. What is left is a dialog from a gate this connection does not
/// recognise: a version skew, or an extension Firetower did not load. Either
/// way nothing here can answer it on its behalf, and leaving it is the one
/// outcome that is worse than refusing it — pi waits for ever and the session
/// stops with nothing reporting why.
pub fn unrouted_dialog(message: &Value, epoch: &str) -> Option<(Value, String)> {
    if message["type"] != "extension_ui_request" {
        return None;
    }
    let method = message["method"].as_str()?;
    if !DIALOGS.contains(&method) {
        return None;
    }
    let title = message["title"].as_str().unwrap_or(method).to_string();
    // Ours is handled elsewhere. Anything still here is not.
    if ours(message, epoch, &[APPROVAL_TITLE, PROBE_TITLE]).is_some() {
        return None;
    }
    Some((message.get("id")?.clone(), title))
}

/// Firetower's answer, in the shape pi's extension UI subprotocol takes.
///
/// The boolean analogue of ACP's `permission_outcome`, and it follows the same
/// instinct: anything this does not map **cancels rather than allows**. pi
/// delivers a cancellation to the extension as `false`, so the unmapped case
/// fails closed.
pub fn answer(id: &Value, decision: &Decision) -> Value {
    match decision {
        Decision::Allow | Decision::AllowAlways => {
            json!({"type": "extension_ui_response", "id": id, "confirmed": true})
        }
        Decision::Deny { .. } => {
            json!({"type": "extension_ui_response", "id": id, "confirmed": false})
        }
        Decision::Answered { .. } => cancel(id),
    }
}

/// Dismiss a dialog nobody is going to answer.
///
/// The host's half of having set no `timeout`: pi auto-resolves a dialog that
/// carries one, which would mean a person taking too long was denied by pi
/// rather than by Firetower. With no timeout, something still has to resolve
/// it when the approver has gone — and only Firetower knows whether anybody is
/// there. `cancelled` delivers `false`, so this fails closed.
pub fn cancel(id: &Value) -> Value {
    json!({"type": "extension_ui_response", "id": id, "cancelled": true})
}

/// Commands from Firetower to the pi connection. Not pi's own wire commands.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "pi")]
pub enum Input {
    Prompt {
        text: String,
    },
    Cancel,
    /// Switch model, mid-session.
    ///
    /// `value` is `<provider>/<id>`, which is what both pickers offer — see
    /// [`choice_for`]. The id is the caller's, so the side that asked can
    /// find pi's answer in the journal and say what happened; pi correlates
    /// by id rather than by order.
    SetModel {
        id: String,
        value: String,
    },
    /// What somebody said about a tool call the gate is holding.
    ///
    /// Down the same pipe a prompt takes, because pi's answer is a wire record
    /// written to its stdin rather than something said out of band — the same
    /// shape ACP's and Codex's answers already have, and not the shape Claude
    /// Code's has.
    Decide {
        req: String,
        decision: Decision,
    },
}

/// One thing somebody typed, in the shape the bridge reads.
pub fn prompt(text: &str) -> Value {
    json!(Input::Prompt { text: text.into() })
}

/// pi's `Usage`, as far as a bill is concerned.
///
/// `reasoning` is already inside `output` and is deliberately not added again;
/// `totalTokens` is ignored for the same reason the ACP reader ignores it —
/// it is a sum of figures already here, and a disagreement between them is not
/// a thing to average.
#[derive(Debug, Clone, Default, PartialEq)]
struct Reported {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
    cache_write_1h: u64,
    reasoning: u64,
    /// pi's own arithmetic, in dollars, for this one model call.
    cost: f64,
    /// Whether that figure is what the provider billed rather than what pi
    /// worked out from its price table.
    ///
    /// **Undocumented.** It appears nowhere in pi's v1.8.0 reference and was
    /// observed on the wire against that release. So it is read as optional and
    /// an absent flag means *estimated*: reporting an estimate as billed is the
    /// error that matters, and the other direction is merely cautious.
    from_provider: bool,
    /// Whether a cost was reported at all.
    costed: bool,
}

fn number(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

/// Read one assistant message's `usage`.
///
/// `None` when there is no usage object, which is what a non-assistant message
/// carries. A message that reports zeros is not the same thing and is kept: a
/// turn aborted before the provider answered reports exactly that.
fn parse_usage(usage: &Value) -> Option<Reported> {
    if !usage.is_object() {
        return None;
    }
    let cost = &usage["cost"];
    Some(Reported {
        input: number(&usage["input"]),
        output: number(&usage["output"]),
        cache_read: number(&usage["cacheRead"]),
        cache_write: number(&usage["cacheWrite"]),
        cache_write_1h: number(&usage["cacheWrite1h"]),
        reasoning: number(&usage["reasoning"]),
        cost: cost["total"].as_f64().unwrap_or(0.0),
        from_provider: cost["totalFromProvider"].as_bool().unwrap_or(false),
        costed: cost["total"].is_number(),
    })
}

/// One open content block of the assistant message now streaming.
struct OpenBlock {
    item: ItemId,
    stream: StreamKind,
}

/// Reads a pi journal and reports what happened.
///
/// Feed it lines in the order they were written. One per session: it holds only
/// what correlation needs, and it is cheap to construct.
#[derive(Default)]
pub struct PiNormaliser {
    /// This bridge process. Part of every id, so a reconnect cannot reuse the
    /// ids of the connection before it.
    epoch: String,
    /// pi's own session id, once it has said.
    session: Option<String>,
    /// Where pi keeps it, which is what a restart resumes by.
    session_file: Option<String>,
    /// The Firetower turn now open. One prompt in, everything up to
    /// `agent_settled` out — which is several of pi's own turns when there are
    /// tool calls, and several of its agent runs when there is a retry.
    active: Option<TurnId>,
    /// Turns are numbered rather than named: pi's `agent_start` carries no
    /// identifier, and an ordinal is reproducible on a re-read.
    turns_seen: u32,
    /// Assistant messages are numbered for the same reason, and the number is
    /// part of a block's id — `contentIndex` restarts at zero with every
    /// message, so on its own it names nothing.
    messages_seen: u32,
    blocks: BTreeMap<u64, OpenBlock>,
    /// Tool calls by pi's own `toolCallId`, which correlates the streamed call
    /// with the execution events that follow it.
    tools: BTreeMap<String, ItemId>,
    /// Everything still open, so a turn that ends can close all of it.
    items: Vec<ItemId>,
    /// Tool calls the gate is holding, by the key that correlates them.
    ///
    /// Kept so a second read of the same journal does not open a question
    /// twice, and so a turn that ends with one still outstanding can close it
    /// — a card nothing resolves sits on the screen for ever.
    requests: BTreeSet<String>,
    /// What this turn has cost so far. pi reports per model call, and a turn
    /// with tool use is several, so they add up rather than replace.
    spent: Reported,
    /// Whether anything in this turn carried a price at all.
    costed: bool,
    /// Whether every priced call in it was billed rather than estimated.
    all_from_provider: bool,
    /// Set by an `abort`, which pi reports on `agent_settled` and nowhere else.
    aborted: bool,
    /// The first thing that went wrong in this turn, if anything did.
    failure: Option<String>,
    /// The model pi says it is running.
    model: Option<String>,
    /// Which provider serves it.
    ///
    /// Kept beside the id because the id alone does not name a model to pi:
    /// the same `deepseek/deepseek-v3` is sold by several providers at
    /// different prices, and `set_model` takes the pair. A `message_end`
    /// carries only the id, so this is held from the answers that carry both
    /// — `get_state` and `set_model` — and failing that looked up in
    /// [`Self::available`].
    provider: Option<String>,
    /// What pi answered `get_available_models` with: every model this
    /// connection can actually be switched to.
    ///
    /// **Not the same list as the connection's**, and that is the whole point
    /// of asking. A connection's models come from the provider's own
    /// catalogue at the moment the key was connected; pi resolves a model
    /// against the catalogue *it* ships, which is pinned with the harness. A
    /// provider that has published since is in the first list and not the
    /// second, and picking one of those is what put a session on a model
    /// nobody chose.
    available: Vec<crate::controls::Choice>,
    /// Settings pi was asked for and would not take, in its own words.
    ///
    /// Drained by the reader rather than turned into a turn event: a refusal
    /// at session start happens before any turn exists, and the person who
    /// needs to hear it is the one who picked the model.
    refused: Vec<String>,
    /// How much room it has, off the model pi reported.
    context_window: Option<u64>,
    /// How full that is, as `get_session_stats` last said.
    context_used: Option<u64>,
}

/// One model pi listed, as a picker's choice.
///
/// The value is `<provider>/<id>`, which is the pair `set_model` takes and
/// the same shape `ft_core::connections::Connection::model_choices` builds —
/// so a model chosen before the session existed and one chosen inside it are
/// the same string. pi's ids carry their own vendor prefix on a gateway
/// (`qwen/qwen4-35b-a3b` on OpenRouter), which is why the split in the bridge
/// is on the *first* slash and not the last.
fn choice_for(model: &Value) -> Option<crate::controls::Choice> {
    // A classifier is not something a session can be switched to. pi lists
    // both under one command and reports the kind, so this is read rather
    // than guessed at.
    if model["type"].as_str().is_some_and(|t| t != "chat") {
        return None;
    }
    let id = model["id"].as_str()?;
    let provider = model["provider"].as_str()?;
    Some(crate::controls::Choice {
        label: model["name"].as_str().unwrap_or(id).to_string(),
        value: format!("{provider}/{id}"),
        note: None,
        // pi's own list, and Firetower does not classify a list it did not
        // write — the same rule as `Connection::model_choices`.
        caution: None,
    })
}

/// A refusal, in words somebody who picked a model can act on.
///
/// Three things, in the order they are wanted: the change did not happen, the
/// session is still running, and here is the agent's own reason. pi's reason
/// is kept **verbatim and quoted** — "Model not found:
/// openrouter/qwen/qwen4-35b-a3b" names the model and says why, nothing
/// written here could say it better, and the quotes make it pi's sentence
/// rather than ours.
///
/// What it does not do is point at the picker. That the picker shows the
/// truth is the system working, not news.
fn refusal(command: &str, message: &Value) -> String {
    let said = match message["error"].as_str().map(str::trim) {
        Some(why) if !why.is_empty() => {
            format!(" It said \u{201c}{}\u{201d}.", why.trim_end_matches('.'))
        }
        // Not "it gave no reason, so this is fine": the change still did not
        // happen, and that is the whole sentence.
        _ => String::new(),
    };
    match command {
        "set_model" => {
            format!("pi would not switch model and is still running the one it had.{said}")
        }
        _ => {
            format!("pi would not change the thinking level and is still on the one it had.{said}")
        }
    }
}

impl PiNormaliser {
    /// pi's session, for a client that wants to name it.
    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    /// Where pi persists this session, which is what a restart resumes by.
    pub fn session_file(&self) -> Option<&str> {
        self.session_file.as_deref()
    }

    /// Which model pi says it is running.
    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    /// The same model as the picker names it — `<provider>/<id>`.
    ///
    /// The provider from whichever answer carried one, else looked up by id in
    /// what pi says it has. `None` rather than a bare id: a value the picker
    /// has no choice for is cleared anyway, and half an answer that happens to
    /// match nothing is harder to read than no answer.
    pub fn model_choice(&self) -> Option<String> {
        let id = self.model.as_deref()?;
        let provider = self.provider.as_deref().or_else(|| {
            self.available
                .iter()
                .find(|c| c.value.ends_with(&format!("/{id}")))
                .and_then(|c| c.value.strip_suffix(&format!("/{id}")))
        })?;
        Some(format!("{provider}/{id}"))
    }

    /// Every model this session can be switched to, as a picker's choices.
    ///
    /// pi's own answer, which is the only list that is certain to resolve —
    /// see [`Self::available`].
    pub fn models(&self) -> &[crate::controls::Choice] {
        &self.available
    }

    /// Settings pi refused, taken once.
    ///
    /// **Taken, not read**, so one refusal is reported once however many lines
    /// arrive after it. A reader rebuilt by replaying the journal raises them
    /// again and the replay discards them, which is the same arrangement the
    /// rest of `Read` already has — nothing is sent while replaying.
    pub fn take_refusals(&mut self) -> Vec<String> {
        std::mem::take(&mut self.refused)
    }

    /// Whether a turn is running at all.
    pub fn working(&self) -> bool {
        self.active.is_some()
    }

    /// Read one journal line and report everything it means.
    pub fn push(&mut self, line: &str) -> Vec<TurnEvent> {
        let Ok(record) = serde_json::from_str::<Record>(line) else {
            return Vec::new();
        };
        let mut events = Vec::new();
        match record {
            Record::Started { epoch } => {
                // Whatever was running belonged to a process that is gone, and
                // pi does not replay a run it was interrupted in the middle of.
                self.finish(
                    TurnStatus::Interrupted,
                    Some("Agent connection restarted; previous work was not replayed.".into()),
                    &mut events,
                );
                self.epoch = epoch;
                self.session = None;
                self.session_file = None;
                self.blocks.clear();
                self.tools.clear();
                self.requests.clear();
            }
            Record::Ready { session, file } => {
                self.session = Some(session);
                self.session_file = file;
            }
            Record::Stats {
                context_used,
                context_window,
                ..
            } => {
                if context_used.is_some() {
                    self.context_used = context_used;
                }
                if context_window.is_some() {
                    self.context_window = context_window;
                }
            }
            Record::Decided { req, decision } => {
                // Only a question this reader opened. A `Decided` for anything
                // else belongs to a connection that is gone, and resolving a
                // card nobody can see would be a no-op at best.
                if self.requests.remove(&req) {
                    events.push(TurnEvent::RequestResolved {
                        req: RequestId::new(req),
                        decision: Some(decision),
                    });
                }
            }
            // Kept where a journal read a second time still shows it. The
            // tool it was holding reports refused, which is what somebody
            // watching sees; this is what tells whoever reads the record
            // *why* — the title that arrived and the connection it named.
            // Deliberately nothing. The question was already raised off the
            // record that carried it, and raising it twice would open a
            // second card for one tool call.
            Record::Asked { .. } => {}
            Record::Unrouted { title, epoch } => events.push(TurnEvent::Raw {
                source: RawSource::PiRpc,
                payload: json!({
                    "unrouted": title,
                    "epoch": epoch,
                    "expected": self.epoch,
                }),
            }),
            Record::Failed { detail } => {
                if self.active.is_none() {
                    self.begin_turn(&mut events);
                }
                self.finish(TurnStatus::Failed, Some(detail), &mut events);
            }
            Record::Sent { message } => self.sent(&message, &mut events),
            Record::Received { message } => self.received(&message, &mut events),
        }
        events
    }

    /// Something Firetower wrote to pi.
    ///
    /// Only a prompt means anything to the transcript. pi echoes a user message
    /// back as `message_start`/`message_end`, but it does so *after* the run
    /// has begun, and the person's own words belong at the top of their turn
    /// rather than wherever the agent got round to repeating them.
    fn sent(&mut self, message: &Value, events: &mut Vec<TurnEvent>) {
        if message["type"] != "prompt" {
            return;
        }
        let turn = self.begin_turn(events);
        let item = ItemId::new(format!("{turn}:user"));
        events.push(TurnEvent::ItemStarted {
            item: item.clone(),
            kind: ItemKind::UserMessage,
            title: None,
            task: None,
        });
        if let Some(text) = message["message"].as_str() {
            events.push(TurnEvent::ContentDelta {
                item: item.clone(),
                stream: StreamKind::UserText,
                delta: text.into(),
            });
        }
        events.push(TurnEvent::ItemCompleted {
            item,
            status: ItemStatus::Completed,
        });
    }

    /// Something pi said.
    fn received(&mut self, message: &Value, events: &mut Vec<TurnEvent>) {
        match message["type"].as_str().unwrap_or("") {
            "response" => self.response(message, events),
            // One low-level run began. The Firetower turn is already open — the
            // prompt opened it — and a retry or an overflow recovery starts
            // another of these inside the same turn, so this opens nothing.
            "agent_start" | "agent_end" | "turn_start" | "turn_end" => {}
            "agent_settled" => {
                let aborted = message["aborted"] == true || self.aborted;
                let (status, detail) = match (aborted, self.failure.take()) {
                    // Somebody stopped it. Reported as stopped, never as
                    // failed: a turn that was interrupted did what it was told.
                    (true, _) => (TurnStatus::Interrupted, None),
                    (false, Some(why)) => (TurnStatus::Failed, Some(why)),
                    (false, None) => (TurnStatus::Completed, None),
                };
                self.finish(status, detail, events);
            }
            "message_start" => self.message_start(&message["message"], events),
            "message_update" => self.message_update(message, events),
            "message_end" => self.message_end(&message["message"], events),
            // Compaction calls a model to write the summary, and pi counts
            // what that cost in the session's own totals. A turn whose context
            // overflowed paid for the recovery, so it is billed for it —
            // otherwise the turn is cheaper than the session, which is the one
            // disagreement `get_session_stats` exists to show up.
            "compaction_end" => {
                if let Some(usage) = parse_usage(&message["result"]["usage"]) {
                    self.add(usage);
                }
            }
            "extension_ui_request" => self.ui_request(message, events),
            "tool_execution_start" => self.tool_start(message, events),
            "tool_execution_update" => {}
            "tool_execution_end" => self.tool_end(message, events),
            // An extension handler threw. Not fatal to the run — pi carries on
            // — so it is kept where somebody can see it rather than turned into
            // a failed turn.
            _ => events.push(TurnEvent::Raw {
                source: RawSource::PiRpc,
                payload: message.clone(),
            }),
        }
    }

    /// A reply to one of our own commands.
    fn response(&mut self, message: &Value, events: &mut Vec<TurnEvent>) {
        let command = message["command"].as_str().unwrap_or("");
        let failed = message["success"] != true;
        if command == "prompt" {
            if failed {
                let why = message["error"]
                    .as_str()
                    .unwrap_or("pi refused the prompt and did not say why.")
                    .to_string();
                self.finish(TurnStatus::Failed, Some(why), events);
                return;
            }
            // **The hang nobody expects.** `handled` means an extension command
            // or an input handler consumed the prompt and no run started, so no
            // `agent_settled` is coming for it. The turn is over the moment this
            // response arrives, and anything waiting for more waits for ever.
            if message["data"]["disposition"] == "handled" {
                self.finish(TurnStatus::Completed, None, events);
            }
            return;
        }
        // **What pi will actually take.** Asked once at startup by the
        // bridge. Until this existed a pi session reported no controls at
        // all, so nothing ever said which model was running and the picker
        // was drawn empty over a session that had run turns.
        if command == "get_available_models" {
            if let Some(models) = message["data"]["models"].as_array() {
                self.available = models.iter().filter_map(choice_for).collect();
            }
            return;
        }
        // **A setting pi would not take must never read as one it took.**
        // `set_model` answers `success: false` with its own reason — "Model
        // not found: openrouter/qwen/qwen4-35b-a3b" — and that answer was
        // being thrown away, so a session carried on at whatever pi was
        // already running while the picker showed the model nobody got. The
        // rule is in `docs/adding-an-agent.md`: a change is confirmed by the
        // agent, never assumed, and a refusal leaves the last accepted value
        // showing.
        if command == "set_model" || command == "set_thinking_level" {
            if failed {
                self.refused.push(refusal(command, message));
                return;
            }
            let model = &message["data"];
            if let Some(id) = model["id"].as_str() {
                self.model = Some(id.to_string());
            }
            if let Some(provider) = model["provider"].as_str() {
                self.provider = Some(provider.to_string());
            }
            if let Some(window) = model["contextWindow"].as_u64() {
                self.context_window = Some(window);
            }
            return;
        }
        if command == "get_state" {
            let model = &message["data"]["model"];
            if let Some(id) = model["id"].as_str() {
                self.model = Some(id.to_string());
            }
            if let Some(provider) = model["provider"].as_str() {
                self.provider = Some(provider.to_string());
            }
            if let Some(window) = model["contextWindow"].as_u64() {
                self.context_window = Some(window);
            }
            if let Some(id) = message["data"]["sessionId"].as_str() {
                self.session = Some(id.to_string());
            }
            if let Some(file) = message["data"]["sessionFile"].as_str() {
                self.session_file = Some(file.to_string());
            }
            events.push(TurnEvent::SessionConfigured {
                model: self.model.clone().unwrap_or_default(),
                // pi has no permission modes. Empty rather than invented: the
                // interface reads an empty mode as nothing to show, and a word
                // made up here would be a control that does not exist.
                mode: String::new(),
                tools: Vec::new(),
                commands: Vec::new(),
            });
        }
    }

    fn message_start(&mut self, message: &Value, events: &mut Vec<TurnEvent>) {
        if message["role"] != "assistant" {
            return;
        }
        // Block indices restart with every message, so the old ones name
        // nothing now. Any still open is closed rather than left hanging.
        for (_, block) in std::mem::take(&mut self.blocks) {
            self.close_item(&block.item, ItemStatus::Completed, events);
        }
        self.messages_seen += 1;
    }

    fn message_update(&mut self, message: &Value, events: &mut Vec<TurnEvent>) {
        let Some(turn) = self.active.clone() else {
            return;
        };
        let update = &message["assistantMessageEvent"];
        let index = update["contentIndex"].as_u64().unwrap_or(0);
        let kind = update["type"].as_str().unwrap_or("");
        match kind {
            "text_start" | "thinking_start" => {
                let thinking = kind == "thinking_start";
                let item = ItemId::new(format!("{turn}:m{}:{index}", self.messages_seen));
                events.push(TurnEvent::ItemStarted {
                    item: item.clone(),
                    kind: match thinking {
                        true => ItemKind::Reasoning,
                        false => ItemKind::AssistantMessage,
                    },
                    title: match thinking {
                        true => Some("Thinking".into()),
                        false => None,
                    },
                    task: None,
                });
                self.items.push(item.clone());
                self.blocks.insert(
                    index,
                    OpenBlock {
                        item,
                        stream: match thinking {
                            true => StreamKind::Reasoning,
                            false => StreamKind::AssistantText,
                        },
                    },
                );
            }
            "text_delta" | "thinking_delta" => {
                // Which stream it belongs to is the block's business, not the
                // delta's — thinking and text arrive in the same shape and are
                // told apart by which block opened.
                let delta = update["delta"].as_str();
                if let (Some(block), Some(delta)) = (self.blocks.get(&index), delta) {
                    events.push(TurnEvent::ContentDelta {
                        item: block.item.clone(),
                        stream: block.stream,
                        delta: delta.to_string(),
                    });
                }
            }
            "text_end" | "thinking_end" => {
                if let Some(block) = self.blocks.remove(&index) {
                    self.close_item(&block.item, ItemStatus::Completed, events);
                }
            }
            "toolcall_start" => {
                let name = update["toolName"].as_str().unwrap_or("tool");
                let call = update["id"].as_str().unwrap_or_default().to_string();
                let item = ItemId::new(format!("{turn}:call:{call}"));
                events.push(TurnEvent::ItemStarted {
                    item: item.clone(),
                    kind: crate::normalise::classify(name),
                    title: crate::normalise::title_for(crate::normalise::classify(name), name),
                    task: None,
                });
                self.items.push(item.clone());
                if !call.is_empty() {
                    self.tools.insert(call, item);
                }
            }
            // The arguments arrive a fragment at a time and are only worth
            // showing once they parse, which is what `toolcall_end` carries.
            "toolcall_delta" => {}
            "toolcall_end" => {
                let call = update["toolCall"]["id"].as_str().unwrap_or_default();
                if let Some(item) = self.tools.get(call).cloned() {
                    let args = update["toolCall"]["arguments"].clone();
                    self.item_input(&item, update["toolCall"]["name"].as_str(), &args, events);
                }
            }
            _ => {}
        }
    }

    fn message_end(&mut self, message: &Value, events: &mut Vec<TurnEvent>) {
        // A tool that did model work of its own reports it here, and pi counts
        // it in the session's totals. Rare — it takes a codemode script or a
        // nested agent — and real money when it happens.
        if message["role"] == "toolResult" {
            if let Some(usage) = parse_usage(&message["usage"]) {
                self.add(usage);
            }
            return;
        }
        if message["role"] != "assistant" {
            return;
        }
        // The authoritative final message. Any block still streaming is closed
        // here rather than left for the turn to sweep up, so the transcript
        // settles as each message lands.
        for (_, block) in std::mem::take(&mut self.blocks) {
            self.close_item(&block.item, ItemStatus::Completed, events);
        }
        if let Some(usage) = parse_usage(&message["usage"]) {
            self.add(usage);
        }
        // What pi was actually running, which can differ from what it was
        // asked for when a router chose.
        if let Some(model) = message["model"].as_str() {
            self.model = Some(model.to_string());
        }
        match message["stopReason"].as_str() {
            // Reported on the turn, not on this message: a run that was
            // aborted still emits `agent_settled`, and that is where a turn
            // ends.
            Some("aborted") => self.aborted = true,
            Some("error") => {
                let why = message["errorMessage"]
                    .as_str()
                    .unwrap_or("pi reported an error without saying what it was.");
                self.failure.get_or_insert_with(|| why.to_string());
            }
            _ => {}
        }
    }

    /// A dialog on the extension UI channel.
    ///
    /// **A UI request arriving is not an approval being asked.** The same
    /// channel carries five fire-and-forget methods and every other
    /// extension's dialogs, all of them with an `id`. Only this connection's
    /// gate opens a question; everything else is kept as it arrived, where
    /// somebody debugging a session can see it.
    fn ui_request(&mut self, message: &Value, events: &mut Vec<TurnEvent>) {
        let Some(asked) = crate::pi::approval_asked(message, &self.epoch) else {
            events.push(TurnEvent::Raw {
                source: RawSource::PiRpc,
                payload: message.clone(),
            });
            return;
        };
        let key = crate::acp::request_key(&self.epoch, &asked.id);
        if !self.requests.insert(key.clone()) {
            return;
        }
        events.push(TurnEvent::RequestOpened {
            req: RequestId::new(key),
            kind: RequestKind::Tool,
            detail: asked.tool,
            // The tool's own arguments, flat, because that is what the thing
            // reading this looks in for a command or a path to put on the
            // card and in the notification.
            args: asked.input,
        });
    }

    fn tool_start(&mut self, message: &Value, events: &mut Vec<TurnEvent>) {
        let Some(turn) = self.active.clone() else {
            return;
        };
        let call = message["toolCallId"].as_str().unwrap_or_default();
        let name = message["toolName"].as_str().unwrap_or("tool");
        // Usually already open, from the call streaming. Not always: a tool pi
        // runs for itself has no streamed call to have opened one.
        let item = match self.tools.get(call) {
            Some(item) => item.clone(),
            None => {
                let item = ItemId::new(format!("{turn}:call:{call}"));
                events.push(TurnEvent::ItemStarted {
                    item: item.clone(),
                    kind: crate::normalise::classify(name),
                    title: crate::normalise::title_for(crate::normalise::classify(name), name),
                    task: None,
                });
                self.items.push(item.clone());
                if !call.is_empty() {
                    self.tools.insert(call.to_string(), item.clone());
                }
                item
            }
        };
        self.item_input(&item, Some(name), &message["args"], events);
    }

    fn tool_end(&mut self, message: &Value, events: &mut Vec<TurnEvent>) {
        let call = message["toolCallId"].as_str().unwrap_or_default();
        let Some(item) = self.tools.remove(call) else {
            return;
        };
        if let Some(text) = tool_text(&message["result"]) {
            events.push(TurnEvent::ContentDelta {
                item: item.clone(),
                stream: StreamKind::ToolOutput,
                delta: text,
            });
        }
        let status = match message["isError"] == true {
            true => ItemStatus::Failed,
            false => ItemStatus::Completed,
        };
        self.close_item(&item, status, events);
    }

    /// A tool call's arguments, and which skill they turned out to reach for.
    fn item_input(
        &self,
        item: &ItemId,
        name: Option<&str>,
        args: &Value,
        events: &mut Vec<TurnEvent>,
    ) {
        let mut data = json!({ "input": args });
        if let Some(skill) = name.and_then(|name| crate::normalise::skill_reached_for(name, args)) {
            data["skill"] = json!(skill);
        }
        events.push(TurnEvent::ItemUpdated {
            item: item.clone(),
            data,
        });
    }

    fn close_item(&mut self, item: &ItemId, status: ItemStatus, events: &mut Vec<TurnEvent>) {
        self.items.retain(|open| open != item);
        events.push(TurnEvent::ItemCompleted {
            item: item.clone(),
            status,
        });
    }

    fn add(&mut self, one: Reported) {
        self.spent.input += one.input;
        self.spent.output += one.output;
        self.spent.cache_read += one.cache_read;
        self.spent.cache_write += one.cache_write;
        self.spent.cache_write_1h += one.cache_write_1h;
        self.spent.reasoning += one.reasoning;
        self.spent.cost += one.cost;
        if one.costed {
            // The first priced call sets the flag; every one after it can only
            // take it away. A turn is billed only if all of it was.
            self.all_from_provider = match self.costed {
                false => one.from_provider,
                true => self.all_from_provider && one.from_provider,
            };
            self.costed = true;
        }
    }

    fn begin_turn(&mut self, events: &mut Vec<TurnEvent>) -> TurnId {
        if let Some(turn) = &self.active {
            return turn.clone();
        }
        self.turns_seen += 1;
        let turn = TurnId::new(format!("{}:turn-{}", self.epoch, self.turns_seen));
        self.active = Some(turn.clone());
        self.spent = Reported::default();
        self.costed = false;
        self.all_from_provider = false;
        self.aborted = false;
        self.failure = None;
        self.messages_seen = 0;
        events.push(TurnEvent::TurnStarted { turn: turn.clone() });
        turn
    }

    /// What this turn cost.
    ///
    /// **A price of zero is not a price.** pi computes cost from the table in
    /// its model configuration, so an endpoint nobody has priced reports
    /// `0` — which is the same number a free turn would report and reads, in
    /// every total on the usage page, as *this cost nothing*. So it is carried
    /// as nothing reported, exactly as the column already documents: *"NULL
    /// means not reported, not zero."* The tokens are still there, which is
    /// what an unpriced connection has to show.
    fn bill(&self) -> Usage {
        let priced = self.costed && self.spent.cost > 0.0;
        Usage {
            input_tokens: self.spent.input,
            output_tokens: self.spent.output,
            cache_read_tokens: Some(self.spent.cache_read),
            cache_write_tokens: Some(self.spent.cache_write),
            cache_write_1h_tokens: Some(self.spent.cache_write_1h),
            // pi reports `reasoning` as a subset of `output`, already counted.
            thinking_tokens: Some(self.spent.reasoning),
            context_used: self.context_used,
            context_window: self.context_window,
            cost_usd: priced.then_some(self.spent.cost),
            cost_from_provider: priced.then_some(self.all_from_provider),
            models: match &self.model {
                Some(model) => vec![ModelUsage {
                    model: model.clone(),
                    input_tokens: self.spent.input,
                    output_tokens: self.spent.output,
                    cache_read_tokens: self.spent.cache_read,
                    cache_write_tokens: self.spent.cache_write,
                    context_window: self.context_window,
                    cost_usd: priced.then_some(self.spent.cost),
                }],
                None => Vec::new(),
            },
            ..Default::default()
        }
    }

    fn finish(&mut self, status: TurnStatus, detail: Option<String>, events: &mut Vec<TurnEvent>) {
        let Some(turn) = self.active.take() else {
            return;
        };
        self.blocks.clear();
        self.tools.clear();
        // Nothing is left waiting on a turn that is over. The gate's dialogs
        // are cancelled on the wire by the bridge for the same reason; this is
        // the reader saying so to whatever is drawing them.
        for req in std::mem::take(&mut self.requests) {
            events.push(TurnEvent::RequestResolved {
                req: RequestId::new(req),
                decision: None,
            });
        }
        let closing = match status {
            TurnStatus::Failed => ItemStatus::Failed,
            _ => ItemStatus::Completed,
        };
        for item in std::mem::take(&mut self.items) {
            events.push(TurnEvent::ItemCompleted {
                item,
                status: closing,
            });
        }
        events.push(TurnEvent::TurnCompleted {
            turn,
            status,
            usage: Some(self.bill()),
            detail,
        });
    }
}

/// Whatever a tool printed, out of pi's result shape.
fn tool_text(result: &Value) -> Option<String> {
    let blocks = result["content"].as_array()?;
    let text: String = blocks
        .iter()
        .filter_map(|block| block["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    (!text.is_empty()).then_some(text)
}
