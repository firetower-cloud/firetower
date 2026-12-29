//! Live connections to workers.
//!
//! One task per host owns that host's stream and is the only thing that touches
//! it. Everything else asks the fleet to send a frame and reads the results out
//! of the database, which keeps the concurrency story to a single rule: frames
//! in and out of a worker are serialised by its own task.

use crate::db::Db;
use anyhow::{Context, Result};
use ft_core::SessionStatus;
use ft_core::{AgentPresence, CheckoutSummary, Event, EventKind, HostId, SessionId};
use ft_proto::{
    decode, encode, Codec, CodecError, Credential, ProbeFailure, Pty, RemoteInfo, ReqId, ToServer,
    ToWorker, PROTOCOL_VERSION,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, oneshot, Mutex, Notify, RwLock};

/// Long enough for a cold network, short enough that nobody watches a spinner
/// forever. The worker gives up before this, so hitting it means the worker
/// itself stopped answering.
///
/// That last sentence is a constraint on the worker, not a description of it:
/// anything the worker bounds per-request — `kimi::TO_CODE`, and whatever the
/// next agent needs — has to be bounded *below* this, or its reason is
/// swallowed by the timeout here and the person is told the host went quiet
/// when it was busy telling us exactly what went wrong.
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// How long an agent install may take before we stop waiting.
///
/// Its own number rather than [`PROBE_TIMEOUT`] because it is not a probe: the
/// worker is fetching a binary of a few hundred megabytes over whatever line
/// that host has, and thirty seconds is an ordinary amount of time for that to
/// still be going.
const INSTALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

/// How often to provoke an answer when nothing else is being said.
const HEARTBEAT: std::time::Duration = std::time::Duration::from_secs(20);

/// How long a worker may say nothing at all before the connection is treated as
/// dead. Comfortably more than two heartbeats, so one lost frame is not enough.
const SILENCE: std::time::Duration = std::time::Duration::from_secs(50);

/// The longest gap between attempts to reach a host.
///
/// The cap matters more than the growth: a machine that comes back should be
/// noticed within a minute, and one that is genuinely gone shouldn't be
/// hammered.
const RETRY_CAP: std::time::Duration = std::time::Duration::from_secs(60);

/// The shortest gap when the last failure was something a human has to fix.
///
/// A refused key or a changed host key will not resolve itself, so there is
/// nothing to gain by asking every second — but we keep asking, because the
/// human may well be fixing it right now.
const RETRY_FLOOR_HUMAN: std::time::Duration = std::time::Duration::from_secs(30);

use crate::transport::Transport;

/// Something somebody typed that the agent has not said back yet.
#[derive(Clone, Debug)]
pub struct Typed {
    pub text: String,
    pub at: chrono::DateTime<chrono::Utc>,
}

/// A session's terminal, as it reaches a viewer.
#[derive(Clone, Debug)]
pub enum Terminal {
    /// Raw bytes. Not text: escape sequences and partial UTF-8 both travel here.
    Data(Vec<u8>),
    /// The agent's terminal went away.
    Closed,
}

/// What a structured agent is saying, live.
///
/// Lines are unread here on purpose — the same bytes the agent wrote. Each
/// subscriber makes its own sense of them, because arriving in the middle of a
/// conversation means replaying what came before to get there.
#[derive(Clone, Debug)]
pub enum AgentSpeech {
    Line {
        line_no: u64,
        line: String,
    },
    /// The agent is blocked and will not continue until somebody answers.
    Asks {
        req: String,
        tool_name: String,
        input: serde_json::Value,
    },
    /// Nothing more is coming.
    Closed,
}

/// What stopping this session takes.
///
/// Every agent here is *asked*. Signalling one is not an option that was left
/// out: `SIGINT` ends the turn and then the process, so the session somebody
/// wanted to keep is the thing it costs. The worker still answers the old
/// `Interrupt` frame, for a control plane older than this, but nothing here
/// sends it any more.
enum Stop {
    /// It is asked, in the conversation.
    Ask(serde_json::Value),
    /// Nothing is running.
    Nothing,
}

/// What reading a line meant.
#[derive(Default)]
struct Read {
    /// Where the session has got to, when the line moved it.
    moved: Option<(SessionStatus, Option<String>)>,
    /// What to say back to the agent because of it.
    ///
    /// Empty for Claude Code, which is told things only when somebody types.
    /// Codex needs a conversation opened before it can be given any work, and
    /// the step after each answer is decided here.
    send: Vec<serde_json::Value>,
    /// What the agent has stopped for.
    ///
    /// Claude Code's *permissions* arrive as their own frame rather than
    /// here: it asks through a tool it starts itself. Its questions reach
    /// both ways — that same frame, and the tool call in its transcript —
    /// under one request id, so whichever lands first is the one that counts.
    /// Codex asks down the same pipe it says everything else on, which makes
    /// a line the only thing that can report it.
    asks: Vec<AgentSpeech>,
    /// What stopped being asked, by the same ids. A permission answered, and
    /// a question whose call has ended however it ended.
    resolved: Vec<String>,
    /// What the turn that just ended cost, when the agent said.
    ///
    /// Read here and written by the caller, because `read` is synchronous and
    /// holds a lock over every session's reader — a database round trip taken
    /// inside it would stall the whole fleet's line handling behind one slow
    /// query. `None` where a turn reported no tokens — which is every ACP one
    /// until an agent ships `unstable_end_turn_token_usage`.
    spent: Option<Spent>,
}

/// One finished turn's bill, on its way to `consumption_events`.
struct Spent {
    turn: String,
    usage: ft_core::turn::Usage,
    /// What to bill the turn to when the agent gave no per-model breakdown.
    ///
    /// Claude Code reports `modelUsage` and this goes unused. Codex reports one
    /// set of totals and no breakdown at all, so the only statement of what ran
    /// is what the session was last told to use.
    fallback_model: Option<String>,
}

/// One session's lines, read for what they say about the session.
struct Progress {
    reader: ft_core::normalise::Reader,
    /// Which agent this session runs. Kept because the pickers it has and the
    /// way a choice is put into force are both facts about it.
    agent: ft_core::Agent,
    /// Somebody pressed stop, and the turn that ends next is theirs.
    ///
    /// The agent reports an interrupted turn as `error_during_execution`,
    /// which is indistinguishable from a crash by reading it — so this is
    /// remembered from the side that asked for it. Without it, stopping a
    /// session marked it `Failed`, and a failed session used to be one nobody
    /// could say anything else to.
    stopped: bool,
    /// The last thing the agent said, kept for the moment it stops.
    ///
    /// A session that handed work back is worth a sentence in the inbox, and
    /// this is the accurate version of what the old `Stop` hook was scraping
    /// out of a transcript file.
    said: String,
    /// What this session was first asked to do, until it has been asked.
    ///
    /// Only Codex has one: its first prompt cannot go out until a thread
    /// exists, and the answer that creates one arrives here. Taken rather than
    /// copied, so it is sent once.
    opening_prompt: Option<String>,
    /// What somebody has chosen for this session, for the agent that takes
    /// them as parameters rather than as commands.
    settings: ft_core::codex::Settings,
    /// The next request id to send under.
    ///
    /// Ours to choose and ours to keep distinct: an answer is matched by the
    /// id its request went out with, so reusing one would attribute an answer
    /// to the wrong question.
    next_id: u64,
    /// Subagents that have been started and have not reported.
    ///
    /// A backgrounded subagent outlives the turn that spawned it: the turn
    /// ends, and the agent is woken again when the subagent is done. So a
    /// `result` line is not proof the session stopped, and treating it as one
    /// put the resting tick on a session that was still producing transcript
    /// — and took away the stop button while work nobody could reach carried
    /// on running.
    ///
    /// **Subagents only, and the word is load-bearing.** A subagent is
    /// bounded: it finishes and reports. A shell the agent backgrounded is
    /// not, and Claude Code announces both with the same line — see
    /// [`ft_core::turn::TurnEvent::TaskStarted`]. Holding a hand-back for a
    /// shell holds it for ever, which is a child whose work is done and whose
    /// lead will never be told.
    running: HashSet<String>,
    /// How the turn ended, held back until the last subagent reports.
    ///
    /// The note belongs to the turn — it is the last thing the agent said —
    /// but the *moment* it is delivered is when the session actually comes to
    /// rest, which is later. Kept rather than recomputed because `said` is
    /// cleared by the next turn.
    resting: Option<Option<String>>,
    /// Whether a turn is open, so a subagent reporting knows whether the
    /// session is coming to rest or the agent is already off again.
    in_turn: bool,
    /// The provider refused this turn, and this is what it said.
    ///
    /// **Held across the rest of the turn, which is the point.** The refusal
    /// arrives as its own line and the turn then ends with an ordinary
    /// `result`, so the status the refusal set used to be overwritten a
    /// moment later by the one every finished turn sets — and a session that
    /// ran out of allowance came to rest indistinguishable from one that
    /// finished its work. Held here, the turn's own ending reads it and
    /// rests the session as [`SessionStatus::Limited`] with this note
    /// intact.
    ///
    /// Cleared by the next `TurnStarted`: a new turn is a new question, and
    /// if the plan is still spent the provider says so again.
    limited: Option<String>,
    /// What the person who started this chose last time, for the pickers to
    /// fall back to before the agent has said anything of its own.
    ///
    /// Claude Code says nothing until its first turn and never says anything
    /// about effort at all, so without this a session launched on somebody's
    /// settings would still draw the house defaults over them.
    preferred: ft_core::controls::Preferred,
}

impl Progress {
    /// A reader for whichever agent this session runs.
    fn for_agent(agent: ft_core::Agent, prompt: String) -> Self {
        Self {
            agent,
            reader: ft_core::normalise::Reader::for_agent(agent),
            stopped: false,
            said: String::new(),
            running: HashSet::new(),
            resting: None,
            in_turn: false,
            limited: None,
            // Codex cannot be given work until a thread exists, so its first
            // prompt waits here for the answer that creates one. Claude Code
            // was handed its prompt with the first message and has none.
            //
            // Only when there is one to wait for. A workspace can be made
            // without a task, and an agent started from the `+` menu never has
            // one — sending the empty string anyway opened every Codex session
            // with a turn, so it drew a blank message bubble from the person
            // who had not typed anything and then answered it with "what would
            // you like me to work on?".
            //
            // `Agent::opening` makes the same decision for Claude Code, one
            // layer down, and has since it was written.
            opening_prompt: match agent {
                ft_core::Agent::Codex if !prompt.trim().is_empty() => Some(prompt),
                _ => None,
            },
            settings: ft_core::codex::Settings::default(),
            preferred: ft_core::controls::Preferred::default(),
            next_id: ft_core::codex::FIRST_TURN_ID,
        }
    }

    /// The pickers this session has, and what is in each.
    fn controls(&self) -> Vec<ft_core::controls::Control> {
        if let ft_core::normalise::Reader::Acp(reader) = &self.reader {
            return reader.controls();
        }
        let (models, efforts, reported) = match &self.reader {
            ft_core::normalise::Reader::Codex(reader) => {
                let mut reported = reader.reported().clone();
                // What it starts on, when the opening did not say. Codex's
                // `thread/started` carries no settings, so the effort picker
                // had nothing in it until somebody chose — see
                // `CodexNormaliser::default_effort`.
                if reported.effort.is_none() {
                    reported.effort = reader.default_effort().map(str::to_string);
                }
                // Below the agent's own answer and below anything chosen on
                // this session, which `settings` holds — this is only the
                // starting point for a session nobody has touched yet.
                if reported.model.is_none() {
                    reported.model = self.preferred.model.clone();
                }
                if reported.approval.is_none() {
                    reported.approval = self
                        .preferred
                        .mode
                        .clone()
                        .or_else(|| Some(ft_core::codex::DEFAULT_MODE.to_string()));
                }
                (
                    reader.models().to_vec(),
                    reader.efforts().to_vec(),
                    reported,
                )
            }
            // Claude Code lists nothing — it is told which model to use rather
            // than asked what it has — so the only thing there is to report is
            // what it said it was running, mapped back onto the choice it
            // answers to. It reports a resolved name and the picker offers
            // aliases, and until that was bridged the picker matched nothing
            // and drew the word "Model" over every Claude session.
            //
            // What it has not said yet is what it was *launched* with, which
            // this process chose and passed on the command line. Claude Code
            // writes nothing at all until its first turn, so without this a
            // session sat behind three empty pickers until somebody typed —
            // where Codex, asked as its thread opens, has all of its filled in
            // before anybody looks. The agent's own answer replaces these the
            // moment there is one.
            //
            // Effort never gets that answer: no line Claude Code writes carries
            // one. The flag is the only honest source, which is why there is
            // now a flag — see [`ft_core::EFFORT`].
            ft_core::normalise::Reader::Claude(reader) => (
                Vec::new(),
                Vec::new(),
                ft_core::codex::Settings {
                    model: reader
                        .model()
                        .and_then(ft_core::controls::claude_choice_for)
                        .or_else(|| self.preferred.model.clone())
                        .or_else(|| Some(ft_core::BIGGEST.to_string())),
                    approval: reader
                        .mode()
                        .map(str::to_string)
                        .or_else(|| self.preferred.mode.clone())
                        .or_else(|| Some(ft_core::ASKING_MODE.to_string())),
                    effort: self
                        .preferred
                        .effort
                        .clone()
                        .or_else(|| Some(ft_core::EFFORT.to_string())),
                    ..Default::default()
                },
            ),
            ft_core::normalise::Reader::Acp(_) => {
                (Vec::new(), Vec::new(), ft_core::codex::Settings::default())
            }
        };

        let mut controls = ft_core::controls::for_agent(self.agent, models, efforts);

        // What somebody chose, so a picker shows it rather than the default it
        // was drawn with.
        for control in &mut controls {
            // What somebody chose, or failing that what the session said it
            // was running. A picker showing neither looks broken.
            control.current = match control.kind {
                ft_core::controls::ControlKind::Model => self
                    .settings
                    .model
                    .clone()
                    .or_else(|| reported.model.clone()),
                ft_core::controls::ControlKind::Effort => self
                    .settings
                    .effort
                    .clone()
                    .or_else(|| reported.effort.clone()),
                ft_core::controls::ControlKind::Mode => self
                    .settings
                    .approval
                    .clone()
                    .or_else(|| reported.approval.clone()),
                ft_core::controls::ControlKind::Sandbox => {
                    Some(self.settings.fence.unwrap_or_default().name().to_string())
                }
            };
        }

        // Never a value the picker cannot show. A model somebody preferred and
        // the agent has since retired would otherwise sit here matching
        // nothing, which draws the empty picker this all started with — and it
        // would be worse than the original, because it would look chosen.
        //
        // An empty list is not evidence: Codex answers `model/list` a moment
        // after the session opens, and clearing a value in that window would
        // lose it on every reconnect.
        for control in &mut controls {
            if control.choices.is_empty() {
                continue;
            }
            let shown = control.current.as_deref();
            if shown.is_some_and(|v| !control.choices.iter().any(|c| c.value == v)) {
                control.current = None;
            }
        }
        controls
    }

    /// Put a choice into force, and say how.
    ///
    /// `None` means there was nothing to send and it was remembered instead —
    /// which is also the signal to write it down, because this object does not
    /// outlive the agent process it is reading.
    fn choose(
        &mut self,
        kind: ft_core::controls::ControlKind,
        value: &str,
    ) -> Result<Option<serde_json::Value>> {
        if let ft_core::normalise::Reader::Acp(reader) = &self.reader {
            return reader
                .configure(kind, value)
                .context("Kimi has not offered this setting or value")
                .map(Some);
        }
        // The agent that is told. Nothing to remember: it says what it is
        // running at the start of every turn, and that is what the picker then
        // shows.
        if let Some(message) = ft_core::controls::put(self.agent, kind, value) {
            return Ok(Some(message));
        }

        self.remember(kind, value)?;

        // Nothing to send. It rides on the next turn, because there is no
        // request that changes a thread's settings on its own.
        Ok(None)
    }

    /// Hold a choice for the turns to come, without deciding anything about it.
    ///
    /// Both the moment somebody makes one and the moment a reader is rebuilt
    /// and reads back what they chose before — the second is why the first
    /// stopped being enough. A reader is thrown away when the agent process
    /// ends, and a session whose agent is restarted — by an upgrade, by
    /// somebody typing into one that had gone, by an account switch — used to
    /// come back on the defaults with the picker still showing the choice.
    fn remember(&mut self, kind: ft_core::controls::ControlKind, value: &str) -> Result<()> {
        use ft_core::controls::ControlKind as K;

        // The only agent with anything to hold. For the other, what is in force
        // is what it last said it was running.
        if self.agent != ft_core::Agent::Codex {
            anyhow::bail!("{} cannot be asked to change that", self.agent.label());
        }

        match kind {
            K::Model => self.settings.model = Some(value.to_string()),
            K::Effort => self.settings.effort = Some(value.to_string()),
            K::Mode => self.settings.approval = Some(value.to_string()),
            K::Sandbox => {
                self.settings.fence = Some(
                    ft_core::codex::Fence::named(value)
                        .with_context(|| format!("{value} is not a sandbox"))?,
                )
            }
        }
        Ok(())
    }

    /// What this line means for the session, if anything.
    fn read(&mut self, line: &str) -> Read {
        use ft_core::turn::{StreamKind, TurnEvent as E, TurnStatus};

        let mut moved = None;
        let mut asks = Vec::new();
        let mut resolved = Vec::new();
        let mut spent = None;
        for event in self.reader.push(line) {
            match event {
                // Assistant text only. A tool's output is not the agent
                // speaking, and reasoning is not what it chose to say.
                E::ContentDelta {
                    stream: StreamKind::AssistantText,
                    delta,
                    ..
                } => self.said.push_str(&delta),

                // **Only an explicit refusal**, which is `quota::blocked` and
                // nothing wider. A meter at 100% is `reached` and keeps
                // running; widening this predicate is the one change that
                // would make the feature stop work it should not.
                E::Limited { status, .. } if ft_core::quota::blocked(&status) => {
                    let note = LIMIT_NOTE.to_string();
                    // Remembered as well as acted on. The turn is about to end
                    // with a line of its own, and without this the status and
                    // the note that line writes would bury the reason.
                    self.limited = Some(note.clone());
                    moved = Some((SessionStatus::Limited, Some(note)));
                }
                E::TurnStarted { .. } => {
                    self.said.clear();
                    self.in_turn = true;
                    // A new turn supersedes the rest the last one was owed,
                    // and asks the provider again.
                    self.resting = None;
                    self.limited = None;
                    moved = Some((SessionStatus::Working, None));
                }
                E::RequestResolved { req, .. } => resolved.push(req.to_string()),
                // A question ends with the tool result for the call that
                // asked it, and that is the only record of it when nobody
                // answered through `answer` — the agent cancels the call when
                // somebody types instead of choosing, and settles it itself.
                // Without this, what the session is blocked on keeps a
                // question that is over and hands it to the next browser that
                // attaches, as a card that cannot be answered or dismissed.
                E::UserInputResolved { req, .. } => resolved.push(req.to_string()),
                // Only a subagent. A shell the agent put in the background
                // is work it asked for and then stopped waiting on — and it
                // may never end at all, so nothing may be held for it. This
                // is the bug: a child that backgrounded a process and handed
                // back sat `Working` until somebody killed that process by
                // hand, hours later, with its deliverable long since written.
                E::TaskStarted { task, shell, .. } => {
                    if !shell {
                        self.running.insert(task.to_string());
                    }
                }
                E::TaskCompleted { task, .. } => {
                    self.running.remove(task.as_str());
                    // The turn already ended and was not allowed to rest the
                    // session because this was still going. Now it has
                    // reported, and nothing else is coming: this is the moment
                    // the session stopped, so it is the moment to say so.
                    if self.running.is_empty() && !self.in_turn {
                        if let Some(note) = self.resting.take() {
                            moved = Some((SessionStatus::HandedBack, note));
                        }
                    }
                }
                E::TurnCompleted {
                    turn,
                    status,
                    detail,
                    usage,
                } => {
                    self.in_turn = false;
                    // The only moment the whole turn's bill exists. Before this
                    // it is partial, and a moment later the line is forwarded
                    // on and nothing keeps it.
                    //
                    // Recorded whether or not the agent said what it cost. A
                    // turn that reported nothing is still a turn that happened,
                    // and dropping it made Kimi sessions invisible rather than
                    // unknown — see `tokens_known`, which is how the row says
                    // which of the two it is.
                    if let Some(usage) = usage {
                        spent = Some(Spent {
                            turn: turn.to_string(),
                            usage,
                            fallback_model: self.model_now(),
                        });
                    }
                    let note = detail.or_else(|| summarise(&self.said));
                    // A turn we stopped is not a turn that broke, whatever the
                    // agent calls it on the way out.
                    let asked_for = std::mem::take(&mut self.stopped);
                    let ended = match (&self.limited, status) {
                        /* **The refusal outranks how the turn ended, and its
                        note survives whatever else was said.** A provider
                        that refuses still closes the turn, usually as a
                        failure and sometimes as a perfectly ordinary
                        success with an apology in it — so reading only the
                        turn's own ending reported a session that ran out of
                        allowance as one that broke, or as one that finished.
                        Neither is something anything downstream can act on.

                        **The note is the limit's alone**, and the turn's own
                        summary is dropped rather than appended to it. The
                        summary is the first part of what the agent said, and
                        the whole of what it said travels beside the note
                        anyway — `hand_back_body` puts the reason first and
                        the agent's words after it, so keeping the summary
                        here would print the same sentence twice, once
                        truncated. What the inbox row wants from a session
                        that ran out is the one fact it can act on. */
                        (Some(limit), _) => (SessionStatus::Limited, Some(limit.clone())),
                        (None, TurnStatus::Failed) if !asked_for => (SessionStatus::Failed, note),
                        // Handed back rather than finished: it did a turn and
                        // is waiting for the next thing, which is a resting
                        // state and not an end.
                        _ => (SessionStatus::HandedBack, note),
                    };
                    // Unless a subagent is still going, in which case the turn
                    // ending is not the session stopping — more transcript is
                    // coming without anybody asking for it. A turn that
                    // *failed* rests anyway: something went wrong here, and
                    // that is worth reporting whatever is still running. So
                    // does one that ran out of allowance, for a sharper
                    // reason: the switcher is waiting on that status, and a
                    // backgrounded subagent is no reason to leave a spent
                    // session sitting on a plan that will refuse its next
                    // turn too.
                    if ended.0 == SessionStatus::HandedBack && !self.running.is_empty() {
                        self.resting = Some(ended.1);
                    } else {
                        moved = Some(ended);
                    }
                }
                // Not `moved`: what a blocked session does — record it,
                // announce it, tell somebody — is one thing done in one place,
                // and doing half of it here would write the status twice.
                E::RequestOpened {
                    req, detail, args, ..
                } => {
                    asks.push(AgentSpeech::Asks {
                        req: req.to_string(),
                        tool_name: detail,
                        input: args,
                    });
                }
                E::UserInputRequested { req, questions } => {
                    let input = serde_json::json!({ "questions": questions });
                    asks.push(AgentSpeech::Asks {
                        req: req.to_string(),
                        tool_name: "AskUserQuestion".into(),
                        input,
                    });
                }
                _ => {}
            }
        }

        // The answer that created a thread is what unblocks the first prompt.
        // Checked after the events rather than inside them because it is not
        // an event: it is a fact the reader learned on the way past.
        let mut send = Vec::new();
        if let (Some(thread), Some(prompt)) = (self.reader.thread(), self.opening_prompt.as_ref()) {
            send.push(ft_core::codex::turn_start(
                self.next_id,
                thread,
                prompt,
                &self.settings,
            ));
        }
        if !send.is_empty() {
            self.next_id += 1;
            self.opening_prompt = None;
        }

        Read {
            moved,
            send,
            asks,
            resolved,
            spent,
        }
    }

    /// What this session is running, as the agent or its settings last said.
    ///
    /// Only consulted when a turn reports no per-model breakdown, which in
    /// practice means Codex. The resolved name where there is one, so
    /// `claude-haiku-4-5-20251001` and `haiku` do not become two rows on a page
    /// that groups by model.
    ///
    /// The same order of precedence `controls` draws the pickers from, and for
    /// the same reason: what somebody chose on this session, then what the
    /// agent answered when its thread opened, then the account's preference.
    /// Asking only the first used to bill a session's opening turns to the word
    /// "Codex" — nobody picks a model to accept the default, and Codex says
    /// which one it took before any turn runs, so the answer was there to be
    /// read and we were not reading it.
    fn model_now(&self) -> Option<String> {
        match &self.reader {
            ft_core::normalise::Reader::Claude(reader) => reader.model().map(str::to_string),
            ft_core::normalise::Reader::Codex(reader) => self
                .settings
                .model
                .clone()
                .or_else(|| reader.reported().model.clone())
                .or_else(|| self.preferred.model.clone()),
            // ACP has no per-model breakdown either, and the name it does have
            // is the `configOptions` entry the pickers are already built from.
            // Only the agent's answer: `remember` refuses anything that is not
            // Codex, so `settings` is empty on these and asking it would be
            // asking a question with one possible answer.
            ft_core::normalise::Reader::Acp(reader) => reader.model().map(str::to_string),
        }
    }

    /// How this agent is stopped.
    fn stop(&mut self) -> Stop {
        match &self.reader {
            ft_core::normalise::Reader::Acp(reader) => {
                if reader.working() {
                    Stop::Ask(serde_json::json!(ft_core::acp::Input::Cancel))
                } else {
                    Stop::Nothing
                }
            }
            // Asked, down the same pipe it takes turns on. It used to be
            // signalled instead, and `SIGINT` ended the turn and then the
            // process with it — see [`ft_core::turn::interrupt`].
            ft_core::normalise::Reader::Claude(reader) => match reader.working() {
                true => Stop::Ask(ft_core::turn::interrupt()),
                false => Stop::Nothing,
            },
            ft_core::normalise::Reader::Codex(reader) => {
                let (Some(thread), Some(turn)) = (reader.thread(), reader.active_turn()) else {
                    // Between turns there is nothing running to stop, and a
                    // request naming no turn would be refused.
                    return Stop::Nothing;
                };
                let (thread, turn) = (thread.to_string(), turn.to_string());
                let id = self.next_id;
                self.next_id += 1;
                Stop::Ask(ft_core::codex::turn_interrupt(id, &thread, &turn))
            }
        }
    }

    /// One message for this agent, carrying what somebody typed.
    ///
    /// Here rather than at the call site because the shape is the agent's and
    /// this is the only object that knows which agent a session runs — and,
    /// for Codex, the thread it is talking in.
    fn turn(
        &mut self,
        text: &str,
        images: &[ft_core::turn::Attached],
    ) -> Result<serde_json::Value> {
        match &self.reader {
            ft_core::normalise::Reader::Acp(_) => {
                anyhow::ensure!(
                    images.is_empty(),
                    "This ACP integration currently accepts text only"
                );
                Ok(ft_core::acp::prompt(text))
            }
            ft_core::normalise::Reader::Claude(_) => {
                Ok(ft_core::turn::user_message_with(text, images))
            }
            ft_core::normalise::Reader::Codex(reader) => {
                let thread = reader.thread().context(
                    "this session is still opening its conversation — try again in a moment",
                )?;
                let id = self.next_id;
                self.next_id += 1;
                Ok(ft_core::codex::turn_start(id, thread, text, &self.settings))
            }
        }
    }
}

/// The last thing said, short enough for a card.
///
/// The end rather than the beginning: an agent that worked for ten minutes
/// opens with what it set out to do and closes with what happened, and the
/// second is the one worth reading in a list.
fn summarise(said: &str) -> Option<String> {
    let said = said.trim();
    if said.is_empty() {
        return None;
    }
    // A paragraph is a better unit than a character count — it ends where the
    // agent decided it ended.
    let tail = said.rsplit("\n\n").next().unwrap_or(said).trim();
    let tail = if tail.is_empty() { said } else { tail };

    const ROOM: usize = 200;
    if tail.chars().count() <= ROOM {
        return Some(tail.to_string());
    }
    Some(format!(
        "{}…",
        tail.chars().take(ROOM).collect::<String>().trim_end()
    ))
}

/// Ask the host what this session's work should be called.
///
/// Off the connection loop, because it starts a short-lived agent on that
/// machine and takes seconds — and nothing is waiting for the answer. It lands
/// in the session, where the review sheet finds it already written.
///
/// Quiet about failing. A session that finished is finished whether or not
/// anybody could think of a name for it, and the sheet works with an empty box.
async fn describe(fleet: &Fleet, db: &Db, host_id: &HostId, session_id: &SessionId) {
    let Ok(scoped) = db.scoped().await else {
        return;
    };
    if sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM agent_account_switches WHERE session_id=$1 AND org_id=$2 AND state='switching')")
        .bind(session_id.as_str()).bind(scoped.org_id()).fetch_one(scoped.pool()).await.unwrap_or(true) { return; }

    // Nothing to describe without a checkout, and nothing to open either.
    let session = match db.session(session_id).await {
        Ok(Some(session)) if session.repo.is_some() => session,
        _ => return,
    };

    // What was asked for, and not the issue behind it. Reading the tracker
    // needs a token per provider and a request to somebody else's server, which
    // is work this speculative run — made because a session happened to hand
    // back — should not do. The one somebody is waiting for goes through
    // `sessions::propose`, which fetches the issue there.
    //
    // The credential is not optional in the same way. Without it the run on the
    // host cannot authenticate at all, and every session would hand back with
    // nothing written in the sheet.
    let env = match &fleet.vault {
        Some(vault) => crate::api::agents::agent_credential(
            db,
            vault.vault(),
            vault.org(),
            session.agent,
            session.owner.as_str(),
            &session.id,
            &format!("describing the work in {session_id}"),
        )
        .await
        .unwrap_or_else(|e| {
            tracing::debug!(session = %session_id, "no credential to describe with: {e:#}");
            Vec::new()
        }),
        None => Vec::new(),
    };

    let action = ft_proto::Action::Describe {
        asked_for: Some(session.prompt.trim().to_string()).filter(|p| !p.is_empty()),
        task: None,
        env,
    };

    let answer = match fleet.run_action(host_id, session_id, action, None).await {
        Ok(Ok(answer)) => answer,
        Ok(Err(why)) => {
            tracing::debug!(session = %session_id, "nothing to describe: {why}");
            return;
        }
        Err(e) => {
            tracing::debug!(session = %session_id, "could not describe: {e:#}");
            return;
        }
    };

    let described = ft_proto::Described::read(&answer);
    if described.title.is_empty() {
        return;
    }
    if let Err(e) = db
        .record_proposal(session_id, &described.title, &described.body)
        .await
    {
        tracing::warn!(session = %session_id, "could not keep the proposal: {e:#}");
    }
}

/// Move a session's status *here*, and tell everyone watching.
///
/// The replacement for calling `Db::set_session_state` directly, which wrote
/// the row and stopped there — no row in `events`, nothing on the bus. Every
/// client is fed by that bus and polls for nothing, so a status decided by the
/// control plane rather than reported by a worker reached no screen at all: an
/// agent blocked on a permission stayed green in the rail until something
/// happened to refetch the list. The phone was told, because `blocked` called
/// `tell` by hand; the interface was not.
///
/// So the event is the only way to say it, and saying it is one call. Statuses
/// a worker reports already arrive this way — this puts the local ones on the
/// same path rather than beside it.
/// What a session that ran out of allowance says it is.
///
/// **Written once, here, and read in three places** — the inbox row, the
/// composer, and the body a lead is handed when its child stops. The surfaces
/// that draw structure rather than prose (the plan control, the notice above
/// the composer) take the policy and the readings and compose their own
/// sentences; this is the one line for the places that have only a line.
///
/// It names the condition and stops. What happens next is the workspace's
/// policy — Smart moves it, Ask me waits for a person, a stopped switch waits
/// for the notice to be cleared — and a note that promised any one of those
/// would be wrong in the other two. The string this replaced said "Switch
/// accounts or wait for the reset", which was advice for a product where
/// nothing switched by itself.
const LIMIT_NOTE: &str = "Ran out of allowance on this plan.";

async fn announce_status(
    db: &Db,
    events: &broadcast::Sender<Event>,
    session_id: &SessionId,
    status: SessionStatus,
    note: Option<&str>,
) {
    // Writing the event *is* writing the status: `write_event` applies a
    // `StatusChanged` to the session row in the same transaction. There is no
    // second call, and so no window where the two disagree.
    record_and_announce(
        db,
        events,
        session_id,
        EventKind::StatusChanged {
            status,
            note: note.map(str::to_string),
        },
    )
    .await;
}

/// Say that something went wrong for a session, without saying the session is
/// over.
///
/// The other half of [`announce_status`], and the two are not interchangeable.
/// A status is a verdict on the whole session; a `Failed` event is one thing
/// that happened to it, and `write_event` applies only the first to the
/// session row. A message the worker could not hand over is the second kind —
/// the agent, the workspace and the branch are all still there — and reporting
/// it as the first is what put "The agent is not running", with a button
/// offering to restart it, over agents that were running perfectly.
async fn trouble(
    db: &Db,
    events: &broadcast::Sender<Event>,
    session_id: &SessionId,
    code: &str,
    message: &str,
) {
    record_and_announce(
        db,
        events,
        session_id,
        EventKind::Failed {
            code: code.to_string(),
            message: message.to_string(),
        },
    )
    .await;
}

/// Write one local event down and tell everyone watching, in that order.
///
/// Durable first: a subscriber that arrives a moment later replays from the
/// table, so an event announced and not yet written is one nobody ever sees
/// again.
async fn record_and_announce(
    db: &Db,
    events: &broadcast::Sender<Event>,
    session_id: &SessionId,
    kind: EventKind,
) {
    let at = chrono::Utc::now();
    match db.record_local_event(session_id, &kind, at).await {
        Ok(Some(seq)) => {
            // a send failure only means nobody is watching
            let _ = events.send(Event {
                seq,
                session_id: session_id.clone(),
                kind,
                at,
            });
        }
        // Local events have no host pair to collide on, so this is
        // unreachable rather than ordinary. Said out loud in case that ever
        // stops being true.
        Ok(None) => tracing::warn!(session = %session_id, "a local event was treated as a replay"),
        Err(e) => tracing::warn!(session = %session_id, "recording {}: {e:#}", kind.label()),
    }
}

/// Record that a session has stopped for somebody, and say so.
///
/// Two things arrive at this: an agent that asks through a tool of its own —
/// its own frame — and one that asks down the pipe it says everything else on,
/// which reaches us as a line. Same question either way, and a browser opening
/// afterwards has to find it whichever way it came.
async fn blocked(
    db: &Db,
    events: &broadcast::Sender<Event>,
    notify: &crate::notify::Notifier,
    asked: &Arc<RwLock<HashMap<String, Vec<AgentSpeech>>>>,
    conversations: &Arc<RwLock<HashMap<String, broadcast::Sender<AgentSpeech>>>>,
    session_id: &SessionId,
    question: AgentSpeech,
) {
    let AgentSpeech::Asks {
        req,
        tool_name,
        input,
    } = &question
    else {
        return;
    };

    // Kept before it is announced, so a browser that opens a moment later
    // still finds it.
    let news = {
        let mut held = asked.write().await;
        let waiting = held.entry(session_id.to_string()).or_default();
        let known = waiting
            .iter()
            .any(|q| matches!(q, AgentSpeech::Asks { req: seen, .. } if seen == req));
        if !known {
            waiting.push(question.clone());
        }
        !known
    };

    // A permission prompt is never in a transcript — the agent is blocked, not
    // talking — so this is the only thing that can say the session stopped.
    let note = asking_about(tool_name, input);
    announce_status(db, events, session_id, SessionStatus::NeedsYou, Some(&note)).await;

    // `news` alone, and deliberately. A watcher attaching re-announces
    // everything the agent is blocked on, which is right for drawing it and
    // wrong for telling somebody — but a re-announced question carries a
    // request id we have already seen, so `news` is false and it stays quiet.
    //
    // This used to also require that the session was not already resting,
    // which swallowed a second question asked while the first was unanswered:
    // the card changed and the phone did not.
    tracing::debug!(session = %session_id, news, "deciding whether to notify");
    if news {
        tell(db, notify, session_id, Some(&note)).await;
    }

    if let Some(tx) = conversations.read().await.get(session_id.as_str()) {
        let _ = tx.send(question);
    }
}

/// Tell whoever asked to be told.
///
/// Named by the session rather than by its id, because a notification arriving
/// on a phone has to say which of four agents wants something before anybody
/// will open it.
async fn tell(
    db: &Db,
    notify: &crate::notify::Notifier,
    session_id: &SessionId,
    note: Option<&str>,
) {
    if !notify.configured() {
        return;
    }
    let name = match db.session(session_id).await {
        Ok(Some(session)) => session.name,
        // Worth telling somebody even when we cannot name it nicely.
        _ => session_id.to_string(),
    };
    notify.stopped(
        session_id,
        &name,
        note.unwrap_or("It stopped and is waiting for you."),
        std::env::var("FIRETOWER_PUBLIC_URL").ok().as_deref(),
    );
}

/// What went wrong, in words somebody can act on.
///
/// `AgentUnavailable` is the ordinary one and reads as gibberish: it means the
/// process is gone, which after an upgrade is every session on the machine at
/// once. Saying so — and that the work is still there — is the difference
/// between a page that looks broken and one with a button on it.
fn note_for(code: &str, message: &str) -> String {
    match code {
        AGENT_GONE => "The agent is not running. Its workspace is still here.".to_string(),
        // [`UNDELIVERED`] is deliberately not here. This function writes the
        // note on a *status*, and that code is the one the session's status is
        // not moved for — the worker's own sentence goes into the timeline
        // instead, where it names which frame did not go and what tmux said
        // about the agent afterwards.
        _ => message.to_string(),
    }
}

/// The agent is gone: the worker asked tmux and there is no session for it.
///
/// Spelled out rather than written inline because it is now read as well as
/// matched — it and [`UNDELIVERED`] are the two codes that mean *a frame did
/// not reach an agent*, and the delivery queue keys off exactly that pair.
const AGENT_GONE: &str = "AgentUnavailable";

/// A frame the worker could not hand to an agent that is still running.
///
/// Distinct from `AgentUnavailable`, which the worker now says only once it
/// has established the agent is gone — and which takes the session to
/// `Failed`. This one must not: a lead with children sends a `ToWorker::Answer`
/// for every delegation call it makes, those are the messages most often in
/// flight when a socket is briefly unavailable, and one of them missing used
/// to condemn the whole session.
///
/// A free string on the frame, so nothing about the protocol changes and
/// `PROTOCOL_VERSION` stays where it is. Spelled the same in
/// `ft_worker::deliver_to_agent`, which is the only thing that sends it.
const UNDELIVERED: &str = "MessageUndelivered";

/// Whether this fault means a frame did not reach an agent.
///
/// What the delivery queue keys off, and the only thing it keys off. A
/// `ToServer::Error` that names a session is not necessarily about a message
/// to that session: `TerminalUnavailable` is a shell that would not open, and
/// `Internal` is anything a frame's own handler returned. Treating one of
/// those as an undelivered message hands a lead a child's report it has
/// already read.
///
/// Its own function so that a worker growing a third session-scoped code is a
/// decision somebody makes here rather than one they make by accident.
fn is_about_a_delivery(code: &str) -> bool {
    code == UNDELIVERED || code == AGENT_GONE
}

/// A question, short enough for a card in the inbox.
fn asking_about(tool: &str, args: &serde_json::Value) -> String {
    // A lead asking leave to start a child: say what for, not which tool.
    // The agent spells the permission name `mcp__firetower__spawn`, which
    // tells somebody on a phone nothing about what is being asked.
    if tool.ends_with("__spawn") {
        return match args.get("goal").and_then(|v| v.as_str()) {
            Some(goal) => format!("start a child agent: {goal}"),
            None => "start a child agent".to_string(),
        };
    }
    for key in ["command", "file_path", "path", "url"] {
        if let Some(value) = args.get(key).and_then(|v| v.as_str()) {
            return format!("{tool}: {value}");
        }
    }
    tool.to_string()
}

/// One terminal of one session.
///
/// One kind is left, and the key still names it: a session that grows a second
/// terminal should not need every map in two files rewritten again.
fn terminal_key(session_id: &SessionId, pty: Pty) -> String {
    match pty {
        Pty::Shell => format!("{session_id}:shell"),
    }
}

/// One map for everything waiting on an answer, so the timeout and the
/// clean-up-on-disconnect logic exist once rather than once per request type.
enum Waiting {
    Remote(oneshot::Sender<Result<RemoteInfo, ProbeFailure>>),
    /// What is in a directory.
    Listing(oneshot::Sender<Result<Vec<ft_core::FileEntry>, String>>),
    /// Which paths in a workspace match a query.
    Finding(oneshot::Sender<Result<Vec<String>, String>>),
    /// A file: whether it is coming, and then the pieces of it.
    ///
    /// Two channels for one request because a browser needs an answer before a
    /// body — the first says whether there will be one, the second carries it.
    File {
        opened: Option<oneshot::Sender<Result<u64, String>>>,
        chunks: mpsc::Sender<Vec<u8>>,
    },
    Agents(oneshot::Sender<Vec<AgentPresence>>),
    Readiness(oneshot::Sender<ft_core::Readiness>),
    /// A Codex sign-in: the code to show, and then the credential.
    ///
    /// Two channels for one request, like a file, and for the same reason —
    /// the first answer is due in seconds and the second waits on a person.
    AgentLogin {
        started: Option<oneshot::Sender<Result<ft_proto::LoginPending, String>>>,
        finished: Option<oneshot::Sender<Result<String, String>>>,
    },
    Action(oneshot::Sender<Result<String, String>>),
    Summary(oneshot::Sender<Vec<CheckoutSummary>>),
    /// A tunnel: whether it connected, and then the bytes coming back.
    ///
    /// Shaped like a file for the same reason — an answer is due before a body
    /// — and held in the same map so that a timeout and a host disconnecting
    /// are handled in the one place they are handled for everything else.
    Tunnel {
        opened: Option<oneshot::Sender<Result<(), String>>>,
        bytes: mpsc::Sender<Vec<u8>>,
        /// How much this end may still send. Granted by the worker as it puts
        /// bytes into the far socket.
        credit: Arc<Credit>,
    },
}

/// How much may still be sent down a tunnel before the far end says it has
/// written some.
///
/// Deliberately not shared with the worker's copy. They are separate processes
/// protecting separate things: the worker's window keeps a dev server from
/// outrunning a browser, this one keeps a request body from outrunning a dev
/// server. Making them one type would couple two decisions that should be free
/// to differ.
pub struct Credit {
    left: Mutex<u32>,
    granted: Notify,
}

impl Credit {
    fn new() -> Self {
        Self {
            left: Mutex::new(TUNNEL_WINDOW),
            granted: Notify::new(),
        }
    }

    /// Wait until there is room, then claim up to `most` bytes of it.
    async fn claim(&self, most: usize) -> usize {
        loop {
            {
                let mut left = self.left.lock().await;
                if *left > 0 {
                    let take = (*left as usize).min(most);
                    *left -= take as u32;
                    return take;
                }
            }
            self.granted.notified().await;
        }
    }

    async fn give_back(&self, bytes: u32) {
        if bytes == 0 {
            return;
        }
        *self.left.lock().await += bytes;
        self.granted.notify_waiters();
    }
}

/// How much may be in flight down one tunnel, each way.
///
/// Matches the worker's window. The number that matters is not this one but
/// its ratio to [`TUNNEL_CHUNK`]: eight frames outstanding is enough that a
/// fast answer is not one round trip per frame, and few enough that the
/// channel holding them cannot fill and stall the loop that also carries every
/// terminal on this host.
const TUNNEL_WINDOW: u32 = 256 * 1024;

/// How much goes in one frame, going down.
const TUNNEL_CHUNK: usize = 32 * 1024;

/// How many pieces may wait to be read out of a tunnel.
///
/// Twice what the window allows in flight, so that the fleet loop never blocks
/// handing a piece over. That is the whole point of the window: without it,
/// this channel filling would stop every session on the host.
const TUNNEL_PIECES: usize = (TUNNEL_WINDOW as usize / TUNNEL_CHUNK) * 2;

/// One end of a TCP connection inside a session's workspace.
///
/// Reads and writes bytes and knows nothing about what they mean. What sits on
/// top is an ordinary port on this machine — see [`crate::forward`].
///
/// Split into halves before use. A response can begin before a request has
/// finished arriving — that is what a websocket is, permanently — so both
/// directions have to be driven at once, and one object borrowed two ways
/// cannot be.
pub struct Tunnel {
    shared: Arc<Open>,
    incoming: mpsc::Receiver<Vec<u8>>,
}

/// What both halves need, and what closes the tunnel when the last one goes.
struct Open {
    id: ft_proto::TunnelId,
    host: HostId,
    fleet: Fleet,
    credit: Arc<Credit>,
    /// Set once the far end is known to be gone, so `Drop` does not send a
    /// close for a tunnel that has already closed itself.
    ended: std::sync::atomic::AtomicBool,
}

/// The half that reads.
pub struct TunnelIn {
    shared: Arc<Open>,
    incoming: mpsc::Receiver<Vec<u8>>,
}

/// The half that writes. Cloneable, because nothing about it is exclusive.
#[derive(Clone)]
pub struct TunnelOut {
    shared: Arc<Open>,
}

impl Tunnel {
    pub fn split(self) -> (TunnelIn, TunnelOut) {
        (
            TunnelIn {
                shared: self.shared.clone(),
                incoming: self.incoming,
            },
            TunnelOut {
                shared: self.shared,
            },
        )
    }
}

impl TunnelIn {
    /// The next bytes from the far end, for a caller that cannot await.
    ///
    /// Exists for [`crate::preview::TunnelStream`], which has to answer
    /// `poll_read`. The credit for what it hands over is granted on its own
    /// task rather than inline: a grant is additive, so the order they arrive
    /// in does not matter, and there is nowhere here to wait for one.
    pub fn poll_recv(
        &mut self,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Vec<u8>>> {
        let polled = self.incoming.poll_recv(cx);

        if let std::task::Poll::Ready(ref bytes) = polled {
            match bytes {
                Some(got) => self.grant(got.len() as u32),
                None => self
                    .shared
                    .ended
                    .store(true, std::sync::atomic::Ordering::Relaxed),
            }
        }

        polled
    }

    /// Tell the far end it may send this much more.
    fn grant(&self, bytes: u32) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }

        let (fleet, host, id) = (
            self.shared.fleet.clone(),
            self.shared.host.clone(),
            self.shared.id.clone(),
        );
        tokio::spawn(async move {
            let _ = fleet
                .send(&host, ToWorker::TunnelCredit { tunnel: id, bytes })
                .await;
        });
    }

    /// The next bytes from the far end, or `None` when it is done.
    pub async fn recv(&mut self) -> Option<Vec<u8>> {
        let bytes = self.incoming.recv().await;

        match &bytes {
            Some(got) => {
                // Granted on the way out, not on arrival: the window is meant
                // to track what has actually been consumed, and telling the
                // worker to send more the instant something lands would make it
                // track nothing at all.
                let _ = self
                    .shared
                    .fleet
                    .send(
                        &self.shared.host,
                        ToWorker::TunnelCredit {
                            tunnel: self.shared.id.clone(),
                            bytes: got.len() as u32,
                        },
                    )
                    .await;
            }
            None => self
                .shared
                .ended
                .store(true, std::sync::atomic::Ordering::Relaxed),
        }

        bytes
    }
}

impl TunnelOut {
    /// Send bytes to the far end, waiting when it is not keeping up.
    pub async fn send(&self, mut bytes: &[u8]) -> Result<()> {
        while !bytes.is_empty() {
            let budget = self
                .shared
                .credit
                .claim(TUNNEL_CHUNK.min(bytes.len()))
                .await;
            let (now, rest) = bytes.split_at(budget);

            self.shared
                .fleet
                .send(
                    &self.shared.host,
                    ToWorker::TunnelData {
                        tunnel: self.shared.id.clone(),
                        data: ft_proto::Payload::of(now),
                    },
                )
                .await?;

            bytes = rest;
        }

        Ok(())
    }

    /// Nothing more is coming from this end; the far end may still answer.
    pub async fn half_close(&self) -> Result<()> {
        self.shared
            .fleet
            .send(
                &self.shared.host,
                ToWorker::TunnelClose {
                    tunnel: self.shared.id.clone(),
                    half: true,
                },
            )
            .await
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        if self.ended.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }

        // Nothing to spawn onto, which happens while the runtime is shutting
        // down — and a control plane going away closes every connection anyway,
        // so there is nothing this would have achieved.
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }

        // Somebody hung up mid-request. Telling the worker is what stops a dev
        // server writing a response into a socket nobody will ever read.
        let (fleet, host, id) = (self.fleet.clone(), self.host.clone(), self.id.clone());
        tokio::spawn(async move {
            fleet.probes.write().await.remove(&id);
            let _ = fleet
                .send(
                    &host,
                    ToWorker::TunnelClose {
                        tunnel: id,
                        half: false,
                    },
                )
                .await;
        });
    }
}

/// A request waiting on an answer, and which host owes it.
///
/// The host matters when a connection ends: only the requests that were sent
/// down *that* connection are lost. Failing the rest would mean one host
/// dropping takes down work happening on every other one.
struct Asked {
    host: String,
    waiting: Waiting,
}

#[derive(Clone)]
pub struct Fleet {
    db: Db,
    workers: Arc<RwLock<HashMap<String, mpsc::Sender<ToWorker>>>>,
    /// Fan-out to whoever is watching — the event stream, ultimately the browser.
    events: broadcast::Sender<Event>,
    /// Requests waiting for their answer. Most frames are one-way and correlate
    /// on a session; a probe has no session, so it correlates on its own id.
    probes: Arc<RwLock<HashMap<ReqId, Asked>>>,
    /// Live terminals, one broadcast per session. The worker holds a single
    /// attachment; this is where it fans out to however many are watching.
    terminals: Arc<RwLock<HashMap<String, broadcast::Sender<Terminal>>>>,
    /// One reader per session, folding its lines into what the session is
    /// doing.
    ///
    /// Separate from the readers each browser builds: those describe a
    /// transcript to somebody looking at it, this decides what the inbox says.
    /// The same events, read for a different purpose, and neither can stall
    /// the other.
    progress: Arc<RwLock<HashMap<String, Progress>>>,
    /// What each host last said it has, and what each workspace is taking.
    ///
    /// In memory rather than in the database, for the reason `reconnecting` is
    /// answered per request: these are facts about a machine right now, they
    /// arrive every five seconds from every host, and writing them down would
    /// be a row rewritten per host per tick forever to hold something that is
    /// wrong the moment the process restarts. A control plane that has just
    /// come up reports no usage until each worker's next tick, which is the
    /// truth — it has not been told yet.
    capacity: Arc<RwLock<HashMap<String, ft_core::Capacity>>>,
    /// Keyed by session, spread from the workspace reading that covers it.
    usage: Arc<RwLock<HashMap<String, ft_core::WorkspaceUsage>>>,
    /// Workspaces a worker has said it has finished making.
    ///
    /// **Completion, which is not the same fact as resource accounting.** The
    /// scheduler's launch permit used to wait on `usage`, and that answers
    /// before a checkout has started on Linux and never at all on macOS. This
    /// is the worker saying it is done — see
    /// `ft_proto::ToServer::WorkspaceCreated`.
    ///
    /// In memory, like everything else here: a control plane that restarts
    /// has not been told, and the only caller — a launch holding a permit —
    /// died with it.
    created: Arc<RwLock<HashSet<String>>>,
    /// How somebody is told a session stopped, when they asked to be.
    notify: crate::notify::Notifier,
    /// Questions each session is blocked on, until they are answered.
    ///
    /// Held here because nothing else can hold them for a browser: a question
    /// is not in the agent's log — it is blocked, not talking — and the live
    /// broadcast has no history. Without this, opening a session that is
    /// already waiting shows an agent doing nothing, with no way to find out
    /// why.
    asked: Arc<RwLock<HashMap<String, Vec<AgentSpeech>>>>,
    /// What somebody typed that the agent has not echoed back yet.
    ///
    /// A transcript is rebuilt from the agent's own output, and a message
    /// becomes part of it when the agent repeats it back. An agent in the
    /// middle of a ten-minute command does not get to that for ten minutes —
    /// and until it does, the only copy of what somebody typed is in the tab
    /// they typed it into. Reloading lost it, which reads as the session
    /// having swallowed the message.
    ///
    /// In memory, like `asked` above and for the same reason: it is a thing in
    /// flight rather than a thing to keep, and the agent's echo retires it.
    typed: Arc<RwLock<HashMap<String, Vec<Typed>>>>,
    /// Live conversations, one broadcast per session.
    ///
    /// Carries lines as the agent wrote them. Turning them into something an
    /// interface can draw happens per subscriber, because a subscriber that
    /// joined late has to replay the stored lines through a normaliser of its
    /// own to arrive in the right state.
    conversations: Arc<RwLock<HashMap<String, broadcast::Sender<AgentSpeech>>>>,
    /// Every credential Firetower holds, for the few things this side of the
    /// connection loop has to open it for.
    ///
    /// Optional because a fleet is startable without one — the tests build one,
    /// and so does the preview proxy. What it costs when it is `None` is the
    /// description written when a session hands back: that run authenticates
    /// with the session owner's own credential, and there is nowhere else to
    /// get it.
    vault: Option<crate::vault::OrgVault>,
    /// One per host we are keeping connected, whether or not it is answering.
    ///
    /// A host is in here from the moment it is added until it is removed, which
    /// is what tells "we are trying and it isn't answering yet" apart from "we
    /// stopped trying". Dropping the sender ends its supervisor.
    supervised: Arc<RwLock<HashMap<String, mpsc::Sender<Nudge>>>>,
    /// Where a session's own requests go: a lead asking for a child, or for
    /// news of one.
    ///
    /// Set once the rest of the control plane exists, because answering one
    /// takes everything starting a session takes, and none of that is here.
    /// `None` — a fleet built for a test, or before start-up finishes —
    /// refuses the call in words rather than leaving the agent waiting.
    delegate: Arc<RwLock<Option<mpsc::Sender<crate::delegate::AgentRequest>>>>,
    /// What a child handed back that has gone to its lead and not yet visibly
    /// arrived there.
    ///
    /// `take_deliveries` claims a row as it reads it, so from that moment the
    /// only copy of a child's work is the message on its way to the lead —
    /// and `send_turn` answers `Ok` for a frame merely *queued* to a host.
    /// Whether it reached the agent arrives later and separately, as a
    /// `ToServer::Error`, and when it did not the row was already gone. The
    /// child's work was dropped and the lead was marked `Failed` for it.
    ///
    /// Held here so that later failure has something to restore. One per
    /// lead, never a list, and [`Fleet::drain_deliveries`] is what keeps that
    /// true by refusing to send a second while one is outstanding. That bound
    /// is what makes the two ends of this correct rather than approximately
    /// correct: a `ToServer::Error` says a frame did not arrive and *which*
    /// frame is not in it, so with two bodies outstanding there is no way to
    /// tell which one to put back. With one there is nothing to tell apart.
    ///
    /// An entry lives from the send until something accounts for it — the
    /// lead's next line, a worker reporting it undelivered, the agent exiting,
    /// the host dropping, or the lead ending. Every one of those puts it back
    /// on the queue or retires it; none of them drops it.
    ///
    /// In memory, like `typed` above and for the same reason — a thing in
    /// flight rather than a thing to keep.
    delivering: Arc<RwLock<HashMap<String, Held>>>,
}

/// One child's result, on its way to a lead and not yet accounted for.
struct Held {
    /// The lead's host at the moment it went. A worker's connection dropping
    /// takes every frame queued to it with no word about any of them, so that
    /// is one of the five things that has to put a body back — and it can only
    /// put back the bodies that were going *there*. Without this, a host
    /// dropping would either leave another host's delivery held forever or
    /// re-queue one that had already arrived.
    host: HostId,
    body: String,
}

/// A word to a supervisor between attempts.
enum Nudge {
    /// Stop waiting out the backoff and try now.
    TryNow,
}

/// How long to wait before the next attempt.
///
/// Doubles to a cap, with a little noise on top. The noise is what stops a
/// laptop waking up from putting every host on the same schedule for the rest
/// of the day — they all fail together, so without it they all retry together,
/// forever.
fn backoff(attempt: u32, cause: Option<ft_core::Cause>) -> std::time::Duration {
    if attempt == 0 {
        return std::time::Duration::ZERO;
    }

    let doubled = std::time::Duration::from_secs(1) * 2u32.saturating_pow(attempt.min(6) - 1);
    let mut wait = doubled.min(RETRY_CAP);

    if matches!(
        cause,
        Some(ft_core::Cause::AuthRefused)
            | Some(ft_core::Cause::HostKeyChanged)
            | Some(ft_core::Cause::ProtocolMismatch)
    ) {
        wait = wait.max(RETRY_FLOOR_HUMAN);
    }

    // Up to a fifth longer. Cheap, and enough to break a lockstep.
    //
    // The modulus is prime on purpose. The clock reports nanoseconds but only
    // moves in microseconds, so every reading is a multiple of 1000 — take it
    // modulo anything that divides 1000 and the answer is always the same
    // number, which is jitter that does nothing at all.
    let spread = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() % 199)
        .unwrap_or(0);
    wait + (wait / 1000) * spread
}

impl Fleet {
    pub fn new(db: Db) -> Self {
        let (events, _) = broadcast::channel(1024);
        Self {
            db,
            workers: Arc::new(RwLock::new(HashMap::new())),
            events,
            probes: Arc::new(RwLock::new(HashMap::new())),
            terminals: Arc::new(RwLock::new(HashMap::new())),
            conversations: Arc::new(RwLock::new(HashMap::new())),
            asked: Arc::new(RwLock::new(HashMap::new())),
            typed: Arc::new(RwLock::new(HashMap::new())),
            progress: Arc::new(RwLock::new(HashMap::new())),
            capacity: Arc::new(RwLock::new(HashMap::new())),
            usage: Arc::new(RwLock::new(HashMap::new())),
            created: Default::default(),
            notify: crate::notify::Notifier::from_env(),
            supervised: Arc::new(RwLock::new(HashMap::new())),
            vault: None,
            delegate: Arc::new(RwLock::new(None)),
            delivering: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// The same live fleet, with its database keyed to an organisation
    /// somebody has resolved.
    ///
    /// **Everything live is shared, and only the handle moves.** The workers,
    /// the terminals, the readers and the capacity map are all behind `Arc`,
    /// so this is the same fleet seen through a different database handle
    /// rather than a second one — two fleets would mean a request talking to
    /// a worker nothing else knows about.
    ///
    /// It is here because the fleet is reached from request handlers and
    /// several of those paths write: `watch` starts a reader that reads the
    /// session, `send_input` parks a turn against its lead, `controls` asks
    /// what the agent last said. Left on the installation's handle those run
    /// for somebody acting elsewhere and are held to the wrong organisation.
    ///
    /// **The vault moves with it**, and it did not used to.
    ///
    /// This read "the vault does not move, deliberately", on the grounds that
    /// an [`crate::vault::OrgVault`] is set at start-up for the long-lived
    /// things that hold it and that moving it was somebody else's ticket. A
    /// security review agreed and filed it as fail-closed. It is not
    /// somebody else's ticket: a fleet keyed to another organisation carried
    /// the **installation's** vault into every credential read the
    /// connection makes, so `describe` read the agent credential out of the
    /// wrong organisation and `crate::api::accounts::rotated` — on the frame
    /// loop, re-sealing a credential an agent rotated mid-session — wrote
    /// into it. Both failed closed, which is why neither was noticed, and
    /// "failed closed" for the second one means a rotated credential going
    /// nowhere.
    ///
    /// A handle keyed to an organisation whose vault is another's is two
    /// answers to one question, which is the defect family this whole
    /// programme is about. There is one organisation here now, and both
    /// halves take it.
    ///
    /// `None` stays `None`: a fleet that was never given a vault has nothing
    /// to re-key, and start-up gives it one through [`Fleet::holding`].
    pub fn as_org(&self, org: &crate::org::Org) -> Self {
        Self {
            db: self.db.as_org(org.clone()),
            vault: self.vault.as_ref().map(|held| held.in_org(org.clone())),
            ..self.clone()
        }
    }

    /// The database handle, for the one test that asks what a careless
    /// statement reached through here would see. See
    /// `crate::access::Access::pool`.
    #[cfg(test)]
    pub(crate) fn db(&self) -> &Db {
        &self.db
    }

    /// Hand delegation calls to whoever can answer them, from now on.
    pub async fn serve_delegations(&self, to: mpsc::Sender<crate::delegate::AgentRequest>) {
        *self.delegate.write().await = Some(to);
    }

    /// A session's agent asked Firetower for something — a child, or news of
    /// one — down the road a permission question takes.
    ///
    /// Handed over rather than done here: the connection loop that received
    /// it holds a database and a channel to one worker, and starting a
    /// session takes a good deal more. When nobody is serving these, the
    /// agent is told so in words, which it reads; a call left unanswered would
    /// sit in its transcript as a tool that did nothing.
    pub async fn delegated(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        req: String,
        tool: String,
        input: serde_json::Value,
    ) {
        let handed = match self.delegate.read().await.clone() {
            Some(to) => to
                .send(crate::delegate::AgentRequest {
                    host_id: host_id.clone(),
                    session_id: session_id.clone(),
                    req: req.clone(),
                    tool,
                    input,
                })
                .await
                .is_ok(),
            None => false,
        };
        if !handed {
            let result = serde_json::json!({
                "text": "Firetower is not serving delegation on this control plane.",
            });
            if let Err(e) = self
                .send(
                    host_id,
                    ToWorker::Answer {
                        session_id: session_id.clone(),
                        req,
                        result,
                    },
                )
                .await
            {
                tracing::warn!(session = %session_id, "refusing a delegation call: {e:#}");
            }
        }
    }

    /// A child handed back: tell its lead, between the lead's turns.
    ///
    /// Held first and sent second, always, so that a result arriving while an
    /// earlier one is still waiting goes out after it rather than around it.
    pub async fn hand_back_to_lead(
        &self,
        lead: &SessionId,
        child: &SessionId,
        said: Option<String>,
        note: Option<String>,
    ) {
        let Ok(Some(child_row)) = self.db.session(child).await else {
            return;
        };
        let body = crate::delegate::hand_back_body(&child_row, said.as_deref(), note.as_deref());
        if let Err(e) = self.db.queue_delivery(lead, Some(child), &body).await {
            tracing::warn!(session = %lead, "holding a child's result: {e:#}");
            return;
        }
        self.drain_deliveries(lead).await;
    }

    /// Send a lead everything waiting for it, if it is between turns.
    ///
    /// Mid-turn, it waits: the status change that ends the turn calls this
    /// again. Everything waiting goes as one message, because each message
    /// starts a turn and the second would otherwise land inside the first.
    /// A lead that has ended keeps its rows until the cascade takes them,
    /// which is the record of what it was never told.
    pub async fn drain_deliveries(&self, lead: &SessionId) {
        let Ok(Some(lead_row)) = self.db.session(lead).await else {
            return;
        };
        if lead_row.status == SessionStatus::Ended {
            // Anything still in flight to it goes back on the way past. The
            // queue is the record of what a lead was never told; a body held
            // in memory is not, and this is the last code that will look at
            // it.
            self.put_back_delivery(lead, "the lead ending").await;
            return;
        }

        // One message in flight at a time, and this is what makes that true.
        //
        // `in_turn` below cannot see a message that has been sent and not yet
        // read: it is set from the agent's own output, so for the whole window
        // between the send and the agent's first line a lead looks idle. A
        // second child handing back in that window had its row claimed and a
        // second message sent — which is the thing the paragraph above this
        // function has always warned about, a message landing inside the turn
        // the last one started.
        //
        // Worse, it left two bodies held. A `ToServer::Error` says that a
        // frame did not arrive and does not say which, so with two of them
        // outstanding one child's work was put back in place of another's, or
        // the arrival of the first retired both and the second was dropped
        // with nothing recording it. Refusing to send the second is what makes
        // that unanswerable question never get asked. Nothing is lost by
        // waiting: the rows are still in the database, unclaimed, and the next
        // call to this takes them.
        if self.delivering.read().await.contains_key(lead.as_str()) {
            return;
        }

        // Mid-turn is the *agent's* turn, not the session's status. A lead
        // waiting on its children is `Working` with an idle agent, and that is
        // exactly the moment a result should go in; a lead whose agent is
        // actually mid-turn gets it when that turn ends.
        let mid_turn = self
            .progress
            .read()
            .await
            .get(lead.as_str())
            .is_some_and(|p| p.in_turn);
        if mid_turn {
            return;
        }
        let waiting = match self.db.take_deliveries(lead).await {
            Ok(waiting) => waiting,
            Err(e) => {
                tracing::warn!(session = %lead, "reading what is waiting for it: {e:#}");
                return;
            }
        };
        if waiting.is_empty() {
            return;
        }
        let body = crate::delegate::joined(waiting);
        if let Err(e) = self.send_turn(&lead_row.host_id, lead, &body, &[]).await {
            tracing::warn!(session = %lead, "delivering to a lead: {e:#}");
            // Back in the queue for the next moment it stops, rather than
            // lost: the child did the work and said so.
            if let Err(e) = self.db.queue_delivery(lead, None, &body).await {
                tracing::warn!(session = %lead, "re-holding a result: {e:#}");
            }
            return;
        }

        // And held, because `Ok` above is not arrival. `send_turn` queues a
        // frame to a host and answers; whether the agent took it is a separate
        // sentence that arrives later. Until it does, this is the only copy —
        // `take_deliveries` claimed the row on the way out. See `delivering`.
        let displaced = self.delivering.write().await.insert(
            lead.to_string(),
            Held {
                host: lead_row.host_id.clone(),
                body,
            },
        );

        // Which there should not be, and the check above is why. Two drains
        // racing for one lead are ordinarily settled by `take_deliveries`
        // claiming atomically — the loser finds nothing waiting and stops —
        // but a row landing between the two claims gives them one each, and
        // both get here. Putting the displaced body back is not the right
        // answer, it is only the answer that cannot lose it: it may already
        // have arrived, and a lead reading a child's report twice is a cost
        // worth paying to never read it never.
        if let Some(displaced) = displaced {
            tracing::warn!(session = %lead, "two deliveries went to one lead at once; putting the first back");
            if let Err(e) = self.db.queue_delivery(lead, None, &displaced.body).await {
                tracing::error!(session = %lead, "a displaced result could not be re-held: {e:#}");
            }
        }
    }

    /// The lead's agent spoke, so what was sent to it arrived.
    ///
    /// Called for every line any agent writes, which is why it reads before it
    /// writes: almost none of those lines are the first after a delivery, and
    /// taking the write lock for each of them would put every agent's output
    /// through one queue.
    ///
    /// A line is proof because of when a delivery is allowed to go: only while
    /// the lead is between turns, and only ever one at a time. An idle agent
    /// says nothing until it is given something, so the next line out of it is
    /// this message being read — and there is only one message it could be.
    /// That second half is load-bearing. This used to drop every hold a lead
    /// had, which was right while there could only be one and wrong the moment
    /// there could be two: a lead's first line retired a delivery that was
    /// still in flight, so the failure that came for it half a minute later
    /// found nothing to put back and that child's work went nowhere, with
    /// nothing written down about it.
    pub async fn delivery_arrived(&self, lead: &SessionId) {
        if !self.delivering.read().await.contains_key(lead.as_str()) {
            return;
        }
        self.delivering.write().await.remove(lead.as_str());
    }

    /// A message to this session could not be handed over: put a child's
    /// result back.
    ///
    /// The failure the queue was always waiting for. `drain_deliveries` has
    /// re-queued on `Err` from `send_turn` since it was written, and
    /// `send_turn` does not fail for an undeliverable message — it fails for a
    /// host that is not connected. An agent that would not take the frame is
    /// reported minutes later and from the other end, as `ToServer::Error`,
    /// and by then the row had been claimed and the body was only in memory.
    ///
    /// Takes the code and judges it here, rather than being called only for
    /// the right ones. A `ToServer::Error` naming a session is not necessarily
    /// about a delivery — `TerminalUnavailable` is a shell that would not
    /// open, and a session whose environment will not fit a tmux command line
    /// fails *every* shell it is asked for — and running on one of those put a
    /// report the lead had already read back on its queue, for the relaunch
    /// that error prompts to hand it over a second time.
    ///
    /// The gate is in here and not at the arm that calls it because the arm is
    /// where the mistake was: it is a long match over every frame a worker
    /// sends, and "remember to only call this for two of the codes" is an
    /// instruction a third code will not be given. [`is_about_a_delivery`] is
    /// the whole of the rule and this is the only door to it.
    pub async fn delivery_failed(&self, lead: &SessionId, code: &str) {
        if !is_about_a_delivery(code) {
            return;
        }
        self.put_back_delivery(lead, "a message that did not reach it")
            .await;
    }

    /// Put back whatever was being carried to this lead, if anything was.
    ///
    /// One place, because five things have to account for a hold and only one
    /// of them is the failure it was written for: the lead's own next line
    /// retires it, a worker reporting it undelivered puts it back, so does the
    /// agent exiting underneath it, so does the host dropping, and so does the
    /// lead ending. Every one of those either puts the body on the queue or is
    /// proof it arrived. None of them may drop it, and none of them may leave
    /// it held — a hold that nothing owns is both a byte of memory nothing
    /// frees and, now that one in flight stops the next from going, a lead
    /// that quietly stops being told anything.
    ///
    /// Nothing is re-sent from here. A row back on the queue goes out at the
    /// next moment the lead stops, which is what `drain_deliveries` is called
    /// on every status change for — and sending again into the agent that has
    /// just refused one would be a failure every retry window, for as long as
    /// it stayed unreachable.
    async fn put_back_delivery(&self, lead: &SessionId, after: &str) {
        let Some(held) = self.delivering.write().await.remove(lead.as_str()) else {
            return;
        };
        if let Err(e) = self.db.queue_delivery(lead, None, &held.body).await {
            // Nowhere left to put it. Said at `error` rather than `warn`
            // because this is the line that explains a child's work
            // vanishing, and there will be nothing else about it.
            tracing::error!(session = %lead, "a child's result could not be re-held after {after}: {e:#}");
        }
    }

    /// Put back everything that was in flight to a host that has dropped.
    ///
    /// A worker's connection going takes every frame queued to it and says
    /// nothing about any of them, so no `ToServer::Error` is coming for the
    /// deliveries that were on it. Only that host's: a session on a machine
    /// that is still up is still going to hear about its own.
    async fn host_dropped(&self, host_id: &HostId) {
        let theirs: Vec<SessionId> = self
            .delivering
            .read()
            .await
            .iter()
            .filter(|(_, held)| held.host == *host_id)
            .map(|(lead, _)| SessionId::from_stored(lead.clone()))
            .collect();
        for lead in theirs {
            self.put_back_delivery(&lead, "its host dropping").await;
        }
    }

    /// Hand it the vault, before any host is supervised.
    ///
    /// Separate from `new` because the vault is opened after the fleet exists —
    /// and a fleet without one still works, minus the credential it would have
    /// sent with a describing run.
    pub fn holding(mut self, vault: Arc<crate::vault::Vault>, org: crate::org::Org) -> Self {
        self.vault = Some(crate::vault::OrgVault::new(vault, org));
        self
    }

    /// What a host last said it has, if it has said.
    pub async fn capacity_of(&self, host_id: &ft_core::HostId) -> Option<ft_core::Capacity> {
        self.capacity.read().await.get(host_id.as_str()).copied()
    }

    /// What a session's workspace was last seen taking, if anything is
    /// measuring it.
    ///
    /// `None` covers three cases that look the same from here and read the same
    /// in the interface: a worker too old to report, a machine that cannot be
    /// divided up, and a session whose first report has not arrived yet.
    pub async fn usage_of(&self, session_id: &SessionId) -> Option<ft_core::WorkspaceUsage> {
        self.usage.read().await.get(session_id.as_str()).copied()
    }

    /// Whether a worker has said it has finished making this workspace.
    ///
    /// The one question a launch holding a permit asks. `false` for a
    /// workspace still being made, for one whose worker is too old to say,
    /// and for a control plane that has restarted since — the first is worth
    /// waiting for and the other two are what the wait's own cap is for.
    pub async fn workspace_created(&self, session_id: &SessionId) -> bool {
        self.created.read().await.contains(session_id.as_str())
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Move a session's status and tell everyone watching.
    ///
    /// What the API handlers call instead of `Db::set_session_state`. See
    /// [`announce_status`] for why a bare write is not enough.
    pub async fn set_status(
        &self,
        session_id: &SessionId,
        status: SessionStatus,
        note: Option<&str>,
    ) {
        announce_status(&self.db, &self.events, session_id, status, note).await;
    }

    /// Connect once and say what happened, writing nothing down.
    ///
    /// The same handshake `supervise` runs, without a host to attach it to.
    /// Adding a machine can then find out whether it works *before* the row
    /// exists, so a name that was mistyped leaves nothing behind and a retry is
    /// a button rather than a form to fill in again.
    ///
    /// `None` means it answered as a worker. Anything else is why it did not.
    pub async fn probe_host(
        transport: Arc<dyn Transport>,
        compute: &ft_core::Compute,
    ) -> Option<ft_core::Diagnosis> {
        let mut conn = match transport.connect().await {
            Ok(conn) => conn,
            Err(e) => {
                // Nothing started, so there is no stderr to read; the error is
                // already in the right words.
                return Some(ft_core::Diagnosis::new(
                    ft_core::Cause::Unknown,
                    format!("{e:#}"),
                ));
            }
        };

        let mut codec = Codec::new(&mut conn.reader, &mut conn.writer);

        let greeting = codec
            .write(&ToWorker::Hello {
                protocol: PROTOCOL_VERSION,
                client_version: env!("CARGO_PKG_VERSION").to_string(),
            })
            .await;

        let handshake = match greeting {
            Ok(()) => codec.read::<ToServer>().await,
            Err(e) => Err(e),
        };

        match handshake {
            Ok(ToServer::Hello { protocol, .. }) if protocol == PROTOCOL_VERSION => None,
            Ok(ToServer::Hello { protocol, .. }) => Some(crate::diagnose::protocol_mismatch(
                protocol,
                PROTOCOL_VERSION,
                compute,
            )),
            Ok(_) => Some(ft_core::Diagnosis::new(
                ft_core::Cause::Unknown,
                "That host replied with something other than a worker's greeting.",
            )),
            Err(_) => {
                // The codec borrows both halves; reading the child's stderr
                // needs them back.
                drop(codec);

                let (said, status) = conn.said().await;
                Some(crate::diagnose::from_output(&said, status, compute))
            }
        }
    }

    /// The transport a host's kind implies.
    ///
    /// One kind, one transport: every machine is another computer reached over
    /// ssh. A retired host has none — it was the control plane's own process,
    /// and nothing starts a worker in here any more — so this refuses rather
    /// than inventing one, and start-up logs it and carries on past the row.
    pub fn transport_for(
        host: &ft_core::Host,
        home: &std::path::Path,
        vault: Option<&crate::vault::OrgVault>,
    ) -> Result<Arc<dyn Transport>> {
        match &host.compute {
            ft_core::Compute::Server { .. } => Ok(Arc::new(
                Self::ssh_transport_for(host, home, vault)?
                    .context("a server host is reached over ssh")?,
            )),
            ft_core::Compute::Local => anyhow::bail!(
                "{} ran agents inside Firetower's own container, which it no longer does. \
                 Add the machine over ssh instead.",
                host.name
            ),
        }
    }

    /// The ssh half of [`Self::transport_for`], for a server host — also what
    /// an upgrade runs its commands through. `None` for any other kind.
    pub fn ssh_transport_for(
        host: &ft_core::Host,
        home: &std::path::Path,
        vault: Option<&crate::vault::OrgVault>,
    ) -> Result<Option<crate::transport::SshTransport>> {
        let ft_core::Compute::Server { port, key, .. } = &host.compute else {
            return Ok(None);
        };
        Ok(Some(crate::transport::SshTransport {
            // Assembled by the type that holds the parts, so there is one
            // answer to what `user@host` means.
            destination: host
                .compute
                .ssh_destination()
                .context("a server host has somewhere to dial")?,
            port: *port,
            key: key.clone(),
            // Always: ssh records host keys under here whichever key it
            // authenticates with.
            home: home.to_path_buf(),
            // Only when the key is one the vault holds. A path, or ssh's
            // own choice, needs nothing from us.
            vault: key.is_held().then(|| vault.cloned()).flatten(),
        }))
    }

    /// What kind of machine a host is, for wording an error about it.
    ///
    /// A host that has vanished is not worth failing a diagnosis over: the
    /// wording degrades to "that machine" — see [`crate::diagnose`] — and the
    /// message still arrives.
    async fn compute_of(&self, host_id: &HostId) -> ft_core::Compute {
        match self.db.host_by_id(host_id).await {
            Ok(Some(host)) => host.compute,
            _ => ft_core::Compute::Server {
                host: String::new(),
                user: None,
                port: None,
                key: ft_core::SshKey::Default,
                host_key: None,
            },
        }
    }

    /// Keep a host connected for as long as it exists.
    ///
    /// One task per host, holding the statement "this should be connected".
    /// It connects, serves until the connection ends, waits, and tries again —
    /// so a laptop that slept, a wifi that changed and a server that rebooted
    /// all heal on their own instead of needing the control plane restarted.
    ///
    /// Returns once the first attempt has been made, so a host added by hand
    /// can report what happened while someone is still looking at the form.
    /// Retrying carries on in the background either way.
    ///
    /// **It runs in the machine's own organisation**, resolved here from the
    /// machine's own row and held for the life of the supervisor. That is one
    /// decision covering the whole connection path rather than a `WHERE`
    /// added to each of its eighteen database calls, because the failure is
    /// an absence and the next call added would not have one.
    ///
    /// **What it was before.** The supervisor ran on whatever handle the
    /// caller's fleet had, which at start-up is the installation's. Every
    /// write the connection makes then ran against the wrong organisation,
    /// and the writes are `UPDATE … WHERE id = $1`: the `org_isolation`
    /// policy hid the row, the statement matched nothing and reported
    /// success. A machine next door completed its handshake, `worker online`
    /// went in the log, `mark_host_online` silently did nothing, and the next
    /// read — `last_seq`, a `fetch_one` against the same hidden row — errored
    /// and tore the connection down. The row stayed `Unreachable` with no
    /// diagnosis, because `record_diagnosis` is the same shape and was
    /// swallowed too. The machine was dialled, answered, and was thrown away,
    /// for as long as anyone cared to watch.
    ///
    /// **Resolved from the row, not taken from the caller.** Every caller has
    /// *an* organisation in hand and for every one of them it is the right
    /// one today — which is exactly the coincidence this programme keeps
    /// finding. The machine's row is what the question is about, and
    /// [`crate::org::of_host`] is the one function that answers it, the same
    /// one a tool call arriving off this machine's socket goes through.
    ///
    /// A machine with no row is not supervised: there is nothing to dial and
    /// nothing a write about it could land on.
    pub async fn supervise(&self, host_id: HostId, transport: Arc<dyn Transport>) {
        // Already ours. Two supervisors on one host would be two connections
        // racing to register in the same slot.
        if self
            .supervised
            .read()
            .await
            .contains_key(&host_id.to_string())
        {
            return;
        }

        let fleet = match crate::org::of_host(self.db.pool(), host_id.as_str()).await {
            Ok(Some(org)) => self.as_org(&org),
            // Removed between whatever listed it and here. Nothing to
            // supervise, and nothing to say: whoever removed it is not
            // waiting to be told.
            Ok(None) => return,
            // The database is unreachable, which the supervisor cannot work
            // around: carrying on would mean running every write of this
            // connection against whichever organisation this handle happens
            // to carry, which is the defect this resolution exists to end.
            // Loud, because a machine that is never dialled again until the
            // next restart is worth a line.
            Err(e) => {
                tracing::error!(
                    host = %host_id,
                    "not supervising: cannot resolve which organisation this machine is in: {e:#}"
                );
                return;
            }
        };

        let (nudge, mut nudged) = mpsc::channel::<Nudge>(1);
        self.supervised
            .write()
            .await
            .insert(host_id.to_string(), nudge);

        let (first, waited) = oneshot::channel::<()>();

        tokio::spawn(async move {
            let mut first = Some(first);
            let mut attempt: u32 = 0;

            loop {
                // The supervisor outlives any one connection, so a host removed
                // while we were sleeping has to be noticed here.
                if !fleet
                    .supervised
                    .read()
                    .await
                    .contains_key(&host_id.to_string())
                {
                    break;
                }

                let outcome = fleet
                    .connect(host_id.clone(), transport.clone(), &mut first)
                    .await;

                // Fires here only when the attempt failed before the handshake;
                // a connection that came up already reported itself.
                if let Some(tell) = first.take() {
                    let _ = tell.send(());
                }

                match outcome {
                    // Served and ended. Whatever went wrong is over, so the
                    // next failure starts counting from the beginning again.
                    Ok(()) => attempt = 0,
                    Err(e) => {
                        attempt = attempt.saturating_add(1);
                        tracing::debug!(host = %host_id, attempt, "not reachable: {e:#}");
                    }
                }

                let cause = fleet
                    .db
                    .host_by_id(&host_id)
                    .await
                    .ok()
                    .flatten()
                    .and_then(|h| h.diagnosis)
                    .map(|d| d.cause);

                let wait = backoff(attempt, cause);
                tracing::debug!(host = %host_id, "next attempt in {:?}", wait);

                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    // Someone pressed reconnect, or the supervisor was dropped.
                    got = nudged.recv() => match got {
                        Some(Nudge::TryNow) => {}
                        None => break,
                    },
                }
            }

            tracing::debug!(host = %host_id, "no longer supervised");
        });

        // The first attempt, and no more than that: a host that is down should
        // not hold up start-up or a form.
        let _ = waited.await;
    }

    /// Stop keeping a host connected, and drop the connection it has.
    ///
    /// Without this a removed host keeps a supervisor reconnecting to something
    /// that no longer exists, and adding it again would make a second one.
    pub async fn stop_supervising(&self, host_id: &HostId) {
        self.supervised.write().await.remove(&host_id.to_string());
        self.disconnect(host_id).await;
    }

    /// Try again now rather than waiting out the backoff.
    ///
    /// Returns whether there was a supervisor to tell.
    pub async fn try_now(&self, host_id: &HostId) -> bool {
        let supervised = self.supervised.read().await;
        match supervised.get(&host_id.to_string()) {
            Some(tx) => {
                // A full channel already has an attempt queued, which is the
                // same outcome as adding another.
                let _ = tx.try_send(Nudge::TryNow);
                true
            }
            None => false,
        }
    }

    /// Whether we are still trying to reach this host.
    ///
    /// True from being added until being removed, including while it is down.
    /// This is what tells "on its way back" apart from "nobody is looking".
    pub async fn is_supervised(&self, host_id: &HostId) -> bool {
        self.supervised
            .read()
            .await
            .contains_key(&host_id.to_string())
    }

    /// Wait for a host to answer, up to `limit`.
    ///
    /// For work that arrives in the gap between a connection dropping and the
    /// supervisor rebuilding it — usually seconds, and worth waiting out rather
    /// than refusing.
    pub async fn wait_until_connected(&self, host_id: &HostId, limit: std::time::Duration) -> bool {
        let until = std::time::Instant::now() + limit;
        loop {
            if self.is_connected(host_id).await {
                return true;
            }
            if std::time::Instant::now() >= until || !self.is_supervised(host_id).await {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }

    /// Connect to a host, handshake, and start serving its frames.
    ///
    /// The first thing sent after the handshake is a resume request, so anything
    /// that happened while we were away arrives before anything new.
    /// `ready` is fired as soon as the handshake resolves, because this call
    /// then goes on to serve the connection and does not return until it ends.
    /// Waiting for the return value to learn whether a host answered would mean
    /// waiting for it to stop answering.
    /// Whether this machine is one Firetower Cloud made for us.
    ///
    /// Read from the row rather than carried on the transport: a transport
    /// is dialling instructions and a lease is where the machine came from,
    /// which is the separation `ft_core::lease` exists to keep.
    ///
    /// **Fails closed.** A row that cannot be read answers `false`, so a
    /// database hiccup can never turn into "trust whatever answered".
    async fn is_rented(&self, host_id: &HostId) -> bool {
        self.db
            .host_by_id(host_id)
            .await
            .ok()
            .flatten()
            .is_some_and(|host| crate::machines::may_forget_host_key(host.lease.as_ref()))
    }

    async fn connect(
        &self,
        host_id: HostId,
        transport: Arc<dyn Transport>,
        ready: &mut Option<oneshot::Sender<()>>,
    ) -> Result<()> {
        let compute = self.compute_of(&host_id).await;

        let mut conn = match transport.connect().await {
            Ok(conn) => conn,
            Err(e) => {
                // Nothing started, so there is no stderr to read; the error is
                // already in the right words.
                let told = ft_core::Diagnosis::new(ft_core::Cause::Unknown, format!("{e:#}"));
                self.db.record_diagnosis(&host_id, &told).await?;
                return Err(e).with_context(|| format!("connecting via {}", transport.describe()));
            }
        };

        let mut codec = Codec::new(&mut conn.reader, &mut conn.writer);

        // A command that was never going to run is often gone before this
        // write lands, making it a broken pipe rather than a closed stream.
        // Both mean the same thing and both need the same explanation.
        let greeting = codec
            .write(&ToWorker::Hello {
                protocol: PROTOCOL_VERSION,
                client_version: env!("CARGO_PKG_VERSION").to_string(),
            })
            .await;

        let handshake = match greeting {
            Ok(()) => codec.read::<ToServer>().await,
            Err(e) => Err(e),
        };

        match handshake {
            Ok(ToServer::Hello {
                protocol,
                worker_version,
                cpus,
                memory_mb,
                docker,
                ..
            }) => {
                if protocol != PROTOCOL_VERSION {
                    // Recoverable: the worker needs upgrading, so the message
                    // names both versions and what to run.
                    let told =
                        crate::diagnose::protocol_mismatch(protocol, PROTOCOL_VERSION, &compute);
                    self.db.record_diagnosis(&host_id, &told).await?;
                    anyhow::bail!("{}", told.summary);
                }
                // Online, so the last failure no longer applies.
                self.db
                    .mark_host_online(&host_id, &worker_version, cpus, memory_mb, &docker)
                    .await?;
                tracing::info!(
                    host = %host_id,
                    version = %worker_version,
                    docker = %docker.summary(),
                    "worker online"
                );
            }
            Ok(_) => anyhow::bail!("worker replied with something other than Hello"),
            Err(e) => {
                // The codec borrows both halves; reading the child's stderr
                // needs them back, and only this arm is done with them.
                drop(codec);

                // A closed frame stream says nothing about why. The stderr the
                // far end wrote before it went does.
                let (said, status) = conn.said().await;
                let told = crate::diagnose::from_output(&said, status, &compute);

                tracing::warn!(
                    host = %host_id,
                    cause = ?told.cause,
                    status = ?status,
                    "handshake failed: {}",
                    told.summary,
                );

                // **A rented machine at a recycled address.** Providers reuse
                // addresses constantly, and the image regenerates its host
                // keys on first boot — deliberately, because otherwise every
                // machine we sell would present the same key and any customer
                // could impersonate any other. So a *new* machine on an
                // address a *destroyed* one used legitimately answers with a
                // different key, and `known_hosts`, which is keyed by
                // address, calls that a substitution.
                //
                // There is no "last time" for a machine this control plane
                // asked for and watched being made: the thing that answered
                // before was a different machine that happened to share an
                // address. So the memory is dropped and the next attempt
                // learns the key fresh, which is the trust-on-first-use
                // window renting already has — no provider hands the key over
                // in advance.
                //
                // **`lease.is_some()` is the whole of the narrowing, and it
                // has to stay narrow.** On a machine somebody owns, a changed
                // host key is exactly the warning it is meant to be and the
                // reason the file exists. This is not "ignore host key
                // changes"; it is "a machine we just created has no past".
                if told.cause == ft_core::Cause::HostKeyChanged && self.is_rented(&host_id).await {
                    if let Err(e) = transport.forget_host_key().await {
                        tracing::warn!(host = %host_id, "could not forget the stale host key: {e:#}");
                    }
                }

                self.db.record_diagnosis(&host_id, &told).await?;
                return Err(e).context(told.summary);
            }
        }

        let since = self.db.last_seq(&host_id).await?;
        codec.write(&ToWorker::Resume { since }).await?;

        // Start mirroring every conversation this host is still holding.
        //
        // Not left until somebody opens one in a browser: the control plane is
        // what turns "the agent asked a question" into a session that needs
        // you, and it cannot do that from lines it never asked for. Each
        // session resumes from what is already stored, so a reconnection costs
        // the difference rather than the history.
        for session in self
            .db
            .live_session_ids_on(&host_id)
            .await
            .unwrap_or_default()
        {
            let since_line = self.db.last_agent_line(&session).await.unwrap_or(0).max(0) as u64;
            // A session running in a terminal has no conversation, and its
            // worker answers this by finding no agent to watch.
            codec
                .write(&ToWorker::WatchAgent {
                    session_id: session,
                    since_line,
                })
                .await?;
        }

        let (tx, mut rx) = mpsc::channel::<ToWorker>(64);
        self.workers.write().await.insert(host_id.to_string(), tx);

        // Reachable from here on, so whoever was waiting to hear can stop.
        if let Some(tell) = ready.take() {
            let _ = tell.send(());
        }

        // Sessions removed here while this machine was away were removed on the
        // promise that they would be cleaned up if it ever came back. It just
        // did. The agent has been running unattended since, and its workspace
        // and tmux session are still there.
        {
            let fleet = self.clone();
            let host = host_id.clone();
            tokio::spawn(async move {
                let owed = match fleet.db.owed_cleanup_on(&host).await {
                    Ok(owed) => owed,
                    Err(e) => {
                        tracing::warn!(host = %host, "looking for sessions to tear down: {e:#}");
                        return;
                    }
                };

                for session_id in owed {
                    match fleet
                        .send(
                            &host,
                            ToWorker::Destroy {
                                session_id: session_id.clone(),
                                force: true,
                            },
                        )
                        .await
                    {
                        // Recorded as told, not as done: the worker tears it
                        // down and says so in its own time, and asking twice
                        // would kill a session someone started since.
                        Ok(()) => {
                            tracing::info!(host = %host, session = %session_id,
                                "tearing down a session removed while this host was away");
                            if let Err(e) = fleet.db.mark_cleaned(&session_id).await {
                                tracing::warn!(session = %session_id, "recording a teardown: {e:#}");
                            }
                        }
                        // It went away again. The debt stands, and the next
                        // connection tries again.
                        Err(e) => {
                            tracing::warn!(host = %host, session = %session_id,
                                "tearing down after a reconnect: {e:#}");
                            break;
                        }
                    }
                }
            });
        }

        // Ask what this host has as soon as it turns up. Waiting for someone to
        // press a button means a fresh install reports no agents at all, which
        // reads as "nothing works" rather than "nobody has looked yet".
        {
            let fleet = self.clone();
            let host = host_id.clone();
            tokio::spawn(async move {
                match fleet.probe_agents(&host).await {
                    Ok(found) => {
                        if let Err(e) = fleet.db.record_presence(&host, &found).await {
                            tracing::warn!(host = %host, "recording agents: {e:#}");
                        }
                    }
                    Err(e) => tracing::warn!(host = %host, "asking about agents: {e:#}"),
                }
            });
        }

        let db = self.db.clone();
        // Held for re-vaulting a credential an agent rotated mid-session.
        let vault = self.vault.clone();
        let events = self.events.clone();
        let workers = self.workers.clone();
        let probes = self.probes.clone();
        let terminals = self.terminals.clone();
        let conversations = self.conversations.clone();
        let asked = self.asked.clone();
        let progress = self.progress.clone();
        let capacity = self.capacity.clone();
        let usage = self.usage.clone();
        let created = self.created.clone();
        let notify = self.notify.clone();
        let describing = self.clone();
        // For the frames a line makes us want to send back — an agent that has
        // to be answered to carry on, rather than one that only ever reports.
        let replying = self.clone();

        {
            // conn is moved in so the child process outlives this scope
            let mut conn = conn;
            let mut codec = Codec::new(&mut conn.reader, &mut conn.writer);

            // A connection can die without ever failing a read. A laptop that
            // slept, a network that changed underneath us: the socket goes
            // quiet rather than closed, and a loop waiting for a frame waits
            // for one that is never coming while the host still looks healthy.
            //
            // So the silence is timed. Anything inbound counts as proof of
            // life; a Ping is only there to provoke one when nothing else is
            // happening.
            let mut beat = tokio::time::interval(HEARTBEAT);
            beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut last_heard = std::time::Instant::now();

            loop {
                if last_heard.elapsed() > SILENCE {
                    tracing::warn!(
                        host = %host_id,
                        "no answer for {}s; treating the connection as dead",
                        SILENCE.as_secs(),
                    );
                    break;
                }

                tokio::select! {
                    _ = beat.tick() => {
                        if let Err(e) = codec.write(&ToWorker::Ping).await {
                            tracing::warn!(host = %host_id, "heartbeat: {e}");
                            break;
                        }
                    }

                    outbound = rx.recv() => match outbound {
                        Some(frame) => {
                            if let Err(e) = codec.write(&frame).await {
                                tracing::error!(host = %host_id, "sending to worker: {e}");
                                break;
                            }
                        }
                        None => break,
                    },

                    inbound = codec.read::<ToServer>() => {
                        // Any frame is proof of life, whatever it says.
                        if inbound.is_ok() {
                            last_heard = std::time::Instant::now();
                        }
                        match inbound {
                        // **A workspace is finished being made.** The only
                        // reader is a launch holding a permit; see
                        // `Fleet::workspace_created`.
                        Ok(ToServer::WorkspaceCreated { session_id, ok }) => {
                            tracing::debug!(
                                session = %session_id,
                                ok,
                                "the worker has finished making this workspace"
                            );
                            created.write().await.insert(session_id.to_string());
                        }

                        Ok(ToServer::Usage { capacity: said, workspaces }) => {
                            capacity.write().await.insert(host_id.to_string(), said);

                            // One reading covers a workspace, and a workspace
                            // holds any number of agents — so it is spread
                            // across the sessions in it rather than held
                            // against the one that happened to be named. Two
                            // agents in one directory each show what the place
                            // is using, which is the truth: they share it.
                            let mut writing = usage.write().await;
                            for (named, reading) in workspaces {
                                let siblings = db
                                    .sessions_in_workspace_of(&named)
                                    .await
                                    .unwrap_or_else(|_| vec![named.clone()]);
                                for id in siblings {
                                    writing.insert(id.to_string(), reading);
                                }
                            }
                        }

                        Ok(ToServer::Event { seq, session_id, kind, at }) => {
                            // The id of the row, not the worker's `seq`. The
                            // two are different number spaces, and the replay
                            // endpoint reads the row id — so forwarding the
                            // worker's number handed every client a cursor
                            // that pointed somewhere else in the log, and a
                            // reconnect replayed a stretch of history it had
                            // already applied. A re-applied `StatusChanged`
                            // walks a session's status backwards.
                            //
                            // `None` is a replay we already had, which is
                            // ordinary and must not be announced again.
                            let written = match db.record_event(&host_id, seq, &session_id, &kind, at).await {
                                Ok(written) => written,
                                Err(e) => {
                                    tracing::error!("recording event: {e:#}");
                                    continue;
                                }
                            };
                            let Some(seq) = written else { continue };
                            // a send failure only means nobody is watching
                            let _ = events.send(Event { seq, session_id, kind, at });
                        }
                        Ok(ToServer::RemoteProbed { req, result }) => {
                            // The receiver is gone when the request timed out
                            // or the browser navigated away.
                            //
                            // The guard is bound to a local, here and in every
                            // arm below that answers a probe. Written the
                            // obvious way — `match probes.write().await.remove(..)`
                            // with a re-insert in the fallback arm — the
                            // scrutinee's guard lives until the end of the
                            // match, so taking it again inside an arm waits on
                            // a lock this task already holds. That wedges the
                            // reader for this host permanently: no frames, no
                            // heartbeat, every session on the machine dark.
                            let mut held = probes.write().await;
                            match held.remove(&req) {
                                Some(Asked { waiting: Waiting::Remote(reply), .. }) => { let _ = reply.send(result); }
                                Some(other) => { held.insert(req, other); }
                                None => tracing::debug!("a probe answer arrived after its request gave up"),
                            }
                        }
                        Ok(ToServer::PtyOutput { session_id, pty, data }) => {
                            if let Some(bytes) = decode(&data) {
                                if let Some(tx) = terminals.read().await.get(&terminal_key(&session_id, pty)) {
                                    // An error only means nobody is watching.
                                    let _ = tx.send(Terminal::Data(bytes));
                                }
                            }
                        }
                        Ok(ToServer::AgentLine { session_id, line_no, line }) => {
                            // Stored before it is broadcast. A subscriber that
                            // arrives a moment later replays from the table, so
                            // a line that was announced but not yet written
                            // would be one nobody ever sees again.
                            match db.record_agent_line(&session_id, line_no as i64, &line).await {
                                Err(e) => {
                                    tracing::error!(session = %session_id, "recording a line: {e:#}");
                                    continue;
                                }
                                // We already had it. Reading it again would
                                // move the session on a turn that already
                                // happened, and announcing it again reaches a
                                // browser as every word written twice.
                                Ok(false) => {
                                    tracing::debug!(session = %session_id, line_no, "a line arrived twice");
                                    continue;
                                }
                                Ok(true) => {}
                            }

                            // A line is a lead confirming it was given what a
                            // child handed back. Deliveries only go out while
                            // a lead is between turns, so an idle agent that
                            // has started speaking is one that has read its
                            // message — and from here it is safe to stop
                            // holding a copy against a failure that is no
                            // longer coming. See `Fleet::delivering`.
                            replying.delivery_arrived(&session_id).await;
                            if let Err(e) = crate::api::accounts::record_limits(&db, &session_id, &line).await {
                                tracing::warn!(session = %session_id, "recording account limits: {e:#}");
                            }
                            // What this line means for the session, before it
                            // means anything to a screen. This is the only
                            // thing that moves a structured session off
                            // `Working`, now that hooks do not.
                            // A reader has to be built for the agent that
                            // wrote the line. Once per session — the entry
                            // existing afterwards is the cache.
                            replying.ensure_reader(&session_id).await;
                            let read = {
                                let mut readers = progress.write().await;
                                match readers.get_mut(session_id.as_str()) {
                                    Some(reader) => reader.read(&line),
                                    None => continue,
                                }
                            };

                            // What the turn cost, written down while the
                            // session it belongs to still exists. Minutes
                            // later the workspace may be reclaimed and every
                            // name on the row with it.
                            //
                            // A warning rather than a `?`: a page missing one
                            // turn is a smaller problem than a session that
                            // stops reading its own transcript because a write
                            // failed.
                            if let Some(spent) = read.spent {
                                match db
                                    .record_consumption(
                                        &session_id,
                                        &spent.turn,
                                        &spent.usage,
                                        spent.fallback_model.as_deref(),
                                    )
                                    .await
                                {
                                    // Nothing written, no error: the session is
                                    // gone, so the workspace was reclaimed
                                    // between the turn ending and this landing
                                    // and there is nothing left to attribute it
                                    // to. Said out loud because the alternative
                                    // is a bill quietly short by a turn and no
                                    // way to find out — and if this is ever
                                    // more than rare, the reclaim is too eager.
                                    Ok(0) => tracing::warn!(
                                        session = %session_id, turn = %spent.turn,
                                        "a turn finished after its workspace was reclaimed; \
                                         its usage is lost"
                                    ),
                                    Ok(_) => {}
                                    Err(e) => tracing::warn!(session = %session_id,
                                        "recording what a turn cost: {e:#}"),
                                }
                            }

                            // What the agent has to be told before it will go
                            // on. Codex opens a conversation and then waits to
                            // be given work; Claude Code never sends anything
                            // here.
                            for message in read.send {
                                if let Err(e) = replying
                                    .send(&host_id, ToWorker::SendTurn {
                                        session_id: session_id.clone(),
                                        message,
                                    })
                                    .await
                                {
                                    tracing::warn!(session = %session_id,
                                        "carrying on the conversation: {e:#}");
                                }
                            }

                            // A question Codex asked reaches us as a line and
                            // has to land where one asked through a tool of
                            // its own does, or the browser shows a session
                            // that stopped for no visible reason.
                            if !read.resolved.is_empty() {
                                if let Some(waiting) = asked.write().await.get_mut(session_id.as_str()) {
                                    waiting.retain(|q| !matches!(q, AgentSpeech::Asks { req, .. } if read.resolved.contains(req)));
                                }
                            }
                            for question in read.asks {
                                blocked(
                                    &db, &events, &notify, &asked, &conversations,
                                    &session_id, question,
                                ).await;
                            }

                            if let Some((status, note)) = read.moved {
                                // A lead whose own turn ended while the agents
                                // it started are still at work is waiting,
                                // not resting: nothing is for the person yet,
                                // and the next thing to happen is a child
                                // handing back into this conversation. The
                                // breathing dot already means exactly this.
                                let (status, note) = if status == SessionStatus::HandedBack
                                    && db.children_in_flight(&session_id).await.unwrap_or(0) > 0
                                {
                                    (
                                        SessionStatus::Working,
                                        Some("Waiting on the agents it started.".to_string()),
                                    )
                                } else {
                                    (status, note)
                                };

                                let was_waiting = db
                                    .session_status(&session_id)
                                    .await
                                    .ok()
                                    .flatten()
                                    .is_some_and(|s| s.needs_you());
                                announce_status(&db, &events, &session_id, status, note.as_deref()).await;

                                // A child's hand-back is its lead's to hear,
                                // not the person's: that is what delegating
                                // meant. So is a child breaking — a lead
                                // waiting on it has to be told why nothing is
                                // coming. So is a child running out of
                                // allowance, which is the same fact with a
                                // cause the lead can act on: it has its own
                                // subscription and a tool for moving a child
                                // onto another. A child blocked on a
                                // permission still reaches the person: a lead
                                // may not approve on anybody's behalf.
                                let lead = if matches!(
                                    status,
                                    SessionStatus::HandedBack
                                        | SessionStatus::Limited
                                        | SessionStatus::Failed
                                ) {
                                    db.parent_of(&session_id).await.ok().flatten()
                                } else {
                                    None
                                };

                                // On the change into needing somebody, not
                                // every time we are told it still does.
                                if status.needs_you() && !was_waiting && lead.is_none() {
                                    tell(&db, &notify, &session_id, note.as_deref()).await;
                                }

                                // The moment it stops is the moment something
                                // on that host knows most about what changed,
                                // so it is asked then rather than when somebody
                                // eventually opens the review sheet — by which
                                // time they are waiting on it.
                                if status == SessionStatus::HandedBack {
                                    let describing = describing.clone();
                                    let db = db.clone();
                                    let session_id = session_id.clone();
                                    let host_id = host_id.clone();
                                    tokio::spawn(async move {
                                        describe(&describing, &db, &host_id, &session_id).await;
                                        // Now the agent is done, capture anything it
                                        // published — with its finished bytes, from
                                        // the control plane, whoever is watching.
                                        crate::api::artifacts::capture_session_artifacts(
                                            &describing,
                                            &db,
                                            &host_id,
                                            &session_id,
                                        )
                                        .await;
                                    });
                                }

                                if let Some(lead) = lead {
                                    // What it said this turn, read now: the
                                    // next turn clears it, and a lead's reply
                                    // is what starts the next turn.
                                    let said = progress
                                        .read()
                                        .await
                                        .get(session_id.as_str())
                                        .map(|p| p.said.clone());
                                    let fleet = replying.clone();
                                    let child = session_id.clone();
                                    tokio::spawn(async move {
                                        fleet.hand_back_to_lead(&lead, &child, said, note).await;
                                    });
                                } else {
                                    // Its status moved, which is as often as
                                    // not a turn ending — so anything its own
                                    // children handed back meanwhile can go.
                                    // Harmless when the turn has only just
                                    // started: the drain checks for itself.
                                    let fleet = replying.clone();
                                    let this = session_id.clone();
                                    tokio::spawn(async move {
                                        fleet.drain_deliveries(&this).await;
                                    });
                                }
                            }

                            if let Some(tx) = conversations.read().await.get(session_id.as_str()) {
                                // An error only means nobody is watching.
                                let _ = tx.send(AgentSpeech::Line { line_no, line });
                            }
                        }
                        Ok(ToServer::AgentAsks { session_id, req, tool_name, input }) => {
                            // A call to act on, not a question to put to a
                            // person: a lead asking for a child, or for news
                            // of one. Same road, different far end.
                            if let Some(tool) = tool_name.strip_prefix(crate::delegate::PREFIX) {
                                replying.delegated(&host_id, &session_id, req, tool.to_string(), input).await;
                            } else {
                                blocked(
                                    &db, &events, &notify, &asked, &conversations, &session_id,
                                    AgentSpeech::Asks { req, tool_name, input },
                                ).await;
                            }
                        }
                        Ok(ToServer::AgentClosed { session_id }) => {
                            replying.agent_closed(&session_id).await;
                        }
                        Ok(ToServer::AgentUnwatched { session_id }) => {
                            // The agent is still there. So what it is blocked
                            // on and what it has told us about itself both
                            // still stand — clearing those, as an exit does,
                            // dropped the very question somebody was being
                            // asked to answer.
                            //
                            // The broadcast does go, because its readers have
                            // to find out: each one resubscribes from its own
                            // cursor, and that is what starts the watching
                            // again.
                            tracing::debug!(session = %session_id, "the watcher stopped; the agent has not");
                            conversations.write().await.remove(session_id.as_str());
                        }
                        Ok(ToServer::PtyClosed { session_id, pty }) => {
                            if let Some(tx) = terminals.write().await.remove(&terminal_key(&session_id, pty)) {
                                let _ = tx.send(Terminal::Closed);
                            }
                        }
                        Ok(ToServer::Listed { req, result }) => {
                            let mut held = probes.write().await;
                            match held.remove(&req) {
                                Some(Asked { waiting: Waiting::Listing(reply), .. }) => { let _ = reply.send(result); }
                                Some(other) => { held.insert(req, other); }
                                None => tracing::debug!("a listing arrived after its request gave up"),
                            }
                        }
                        Ok(ToServer::Found { req, result }) => {
                            let mut held = probes.write().await;
                            match held.remove(&req) {
                                Some(Asked { waiting: Waiting::Finding(reply), .. }) => { let _ = reply.send(result); }
                                Some(other) => { held.insert(req, other); }
                                None => tracing::debug!("a search arrived after its request gave up"),
                            }
                        }
                        Ok(ToServer::FileOpened { req, result }) => {
                            // The entry stays: the chunks that follow are
                            // routed by the same id, and it is removed when the
                            // last one arrives or the reader goes away.
                            let mut held = probes.write().await;
                            if let Some(Asked { waiting: Waiting::File { opened, .. }, .. }) = held.get_mut(&req) {
                                if let Some(tell) = opened.take() {
                                    let _ = tell.send(result);
                                    continue;
                                }
                            }
                            tracing::debug!("a file answer arrived after its request gave up");
                        }
                        Ok(ToServer::FileChunk { req, data, last }) => {
                            let sender = {
                                let held = probes.read().await;
                                match held.get(&req) {
                                    Some(Asked { waiting: Waiting::File { chunks, .. }, .. }) => Some(chunks.clone()),
                                    _ => None,
                                }
                            };

                            if let Some(chunks) = sender {
                                if let Some(bytes) = decode(&data) {
                                    // Blocks when the browser is slower than the
                                    // machine, which is the point: it is what
                                    // stops a download filling memory here.
                                    if chunks.send(bytes).await.is_err() {
                                        probes.write().await.remove(&req);
                                        continue;
                                    }
                                }
                            }

                            if last {
                                probes.write().await.remove(&req);
                            }
                        }
                        Ok(ToServer::TunnelOpened { tunnel, result }) => {
                            // Whether the worker actually has a socket open,
                            // read before the result is handed on and consumed.
                            let carries_a_socket = result.is_ok();

                            // The entry stays: the bytes that follow are routed
                            // by the same id, and it is removed when the far end
                            // closes or the reader goes away.
                            let handed_on = {
                                let mut held = probes.write().await;
                                match held.get_mut(&tunnel) {
                                    Some(Asked { waiting: Waiting::Tunnel { opened, .. }, .. }) => {
                                        match opened.take() {
                                            Some(tell) => tell.send(result).is_ok(),
                                            // Already answered once. A second
                                            // `TunnelOpened` for the same id is
                                            // not something a worker sends.
                                            None => true,
                                        }
                                    }
                                    _ => false,
                                }
                            };

                            if !handed_on {
                                // Nobody is waiting for it any more: the request
                                // timed out, or the browser navigated away while
                                // the worker was still connecting. A worker that
                                // went on to open the socket is now holding one
                                // nothing will ever read — with a reader task, a
                                // writer task and a window to go with it — and
                                // only this end knows that. Left untold, every
                                // preview that timed out leaked one for the life
                                // of the connection, and a page full of assets
                                // times out in bulk.
                                probes.write().await.remove(&tunnel);
                                if carries_a_socket {
                                    let closing = replying.clone();
                                    let host = host_id.clone();
                                    tokio::spawn(async move {
                                        let _ = closing
                                            .send(&host, ToWorker::TunnelClose { tunnel, half: false })
                                            .await;
                                    });
                                } else {
                                    tracing::debug!("a tunnel answered after its request gave up");
                                }
                            }
                        }
                        Ok(ToServer::TunnelData { tunnel, data }) => {
                            let sender = {
                                let held = probes.read().await;
                                match held.get(&tunnel) {
                                    Some(Asked { waiting: Waiting::Tunnel { bytes, .. }, .. }) => Some(bytes.clone()),
                                    _ => None,
                                }
                            };

                            if let Some(sender) = sender {
                                if let Some(got) = data.bytes() {
                                    // Never blocks in practice: the worker holds
                                    // a window and this channel is twice it. If
                                    // it ever did, it would stall every session
                                    // on this host, which is why the window is
                                    // not optional.
                                    if sender.send(got).await.is_err() {
                                        probes.write().await.remove(&tunnel);
                                    }
                                }
                            }
                        }
                        Ok(ToServer::TunnelClosed { tunnel, reason }) => {
                            if let Some(reason) = &reason {
                                tracing::debug!(tunnel = %tunnel, "the far end ended it: {reason}");
                            }
                            // Dropping the sender is what tells the reader the
                            // bytes are over. There is no other end marker.
                            probes.write().await.remove(&tunnel);
                        }
                        Ok(ToServer::TunnelCredit { tunnel, bytes }) => {
                            let credit = {
                                let held = probes.read().await;
                                match held.get(&tunnel) {
                                    Some(Asked { waiting: Waiting::Tunnel { credit, .. }, .. }) => Some(credit.clone()),
                                    _ => None,
                                }
                            };
                            if let Some(credit) = credit {
                                credit.give_back(bytes).await;
                            }
                        }
                        Ok(ToServer::ActionDone { req, result }) => {
                            let mut held = probes.write().await;
                            match held.remove(&req) {
                                Some(Asked { waiting: Waiting::Action(reply), .. }) => { let _ = reply.send(result); }
                                // A summary that failed comes back as an action
                                // error, since there is no summary to send.
                                Some(Asked { waiting: Waiting::Summary(_), .. }) => {}
                                Some(other) => { held.insert(req, other); }
                                None => tracing::debug!("an action finished after its request gave up"),
                            }
                        }
                        Ok(ToServer::Summarized { req, summaries }) => {
                            let mut held = probes.write().await;
                            match held.remove(&req) {
                                Some(Asked { waiting: Waiting::Summary(reply), .. }) => { let _ = reply.send(summaries); }
                                Some(other) => { held.insert(req, other); }
                                None => tracing::debug!("a summary arrived after its request gave up"),
                            }
                        }
                        Ok(ToServer::ReadinessChecked { req, readiness }) => {
                            let mut held = probes.write().await;
                            match held.remove(&req) {
                                Some(Asked { waiting: Waiting::Readiness(reply), .. }) => { let _ = reply.send(readiness); }
                                Some(other) => { held.insert(req, other); }
                                None => tracing::debug!("a readiness check arrived after its request gave up"),
                            }
                        }
                        Ok(ToServer::AgentsProbed { req, agents }) => {
                            let mut held = probes.write().await;
                            match held.remove(&req) {
                                Some(Asked { waiting: Waiting::Agents(reply), .. }) => { let _ = reply.send(agents); }
                                Some(other) => { held.insert(req, other); }
                                None => tracing::debug!("an agent probe answered after its request gave up"),
                            }
                        }
                        Ok(ToServer::AgentInstalled { req, result }) => {
                            let mut held = probes.write().await;
                            match held.remove(&req) {
                                Some(Asked { waiting: Waiting::Action(reply), .. }) => { let _ = reply.send(result); }
                                Some(other) => { held.insert(req, other); }
                                None => tracing::debug!("an install answered after its request gave up"),
                            }
                        }
                        Ok(ToServer::AgentLoginPending { req, result }) => {
                            // The entry stays: the credential arrives under
                            // the same id, minutes later.
                            let mut held = probes.write().await;
                            if let Some(Asked { waiting: Waiting::AgentLogin { started, .. }, .. }) = held.get_mut(&req) {
                                if let Some(tell) = started.take() {
                                    let _ = tell.send(result);
                                    continue;
                                }
                            }
                            tracing::debug!("a Codex sign-in answered after its request gave up");
                        }
                        Ok(ToServer::AgentLoginFinished { req, result }) => {
                            let mut held = probes.write().await;
                            match held.remove(&req) {
                                Some(Asked { waiting: Waiting::AgentLogin { finished, .. }, .. }) => {
                                    if let Some(tell) = finished { let _ = tell.send(result); }
                                }
                                Some(other) => { held.insert(req, other); }
                                None => tracing::debug!("a Codex sign-in finished after its request gave up"),
                            }
                        }
                        Ok(ToServer::AgentLimits { session_id, windows }) => {
                            // Asked for rather than overheard, and from here on
                            // indistinguishable from a limit an agent offered.
                            if let Err(e) = crate::api::accounts::note_limits(&db, &session_id, &windows).await {
                                tracing::debug!(session = %session_id, "noting what a plan has left: {e:#}");
                            }
                        }
                        Ok(ToServer::AgentCredentialRotated { session_id, bundle }) => {
                            // The agent spent the token we lent it and was
                            // given another. Keep it, or the next session is
                            // handed one that has already been used — which is
                            // how a Kimi account came to work exactly once.
                            match &vault {
                                // No vault is a control plane that keeps no
                                // credentials, which has none to replace.
                                None => tracing::debug!("a credential rotated with no vault to keep it in"),
                                Some(vault) => {
                                    if let Err(e) = crate::api::accounts::rotated(&db, vault.vault(), &session_id, &bundle).await {
                                        tracing::warn!(session = %session_id, "keeping a rotated credential: {e:#}");
                                    }
                                }
                            }
                        }
                        Ok(ToServer::Error { session_id, code, message }) => {
                            tracing::warn!(host = %host_id, "worker error {code}: {message}");
                            // A fault the worker took the trouble to name a
                            // session for is that session's news, not the log's.
                            // Dropping it is what left somebody typing into a
                            // page that would never answer: the agent had gone,
                            // the worker said so, and the only place it was
                            // written down was inside a container.
                            //
                            // A host-level fault names nothing, and must not be
                            // pinned on whichever session went last.
                            if let Some(session_id) = session_id {
                                // A frame to this session did not arrive, and
                                // it may have been a child's hand-back — whose
                                // row was claimed out of the queue to send it.
                                // Putting it back is the whole reason that copy
                                // is kept.
                                //
                                // Which this judges for itself from the code,
                                // because not every fault a worker names a
                                // session for is about a message and this arm
                                // is where that was got wrong.
                                replying.delivery_failed(&session_id, &code).await;

                                // And then: has the session ended, or did one
                                // message merely not arrive? The worker asks
                                // tmux before it says `AgentUnavailable`, so
                                // that code now means the agent is genuinely
                                // gone and `Failed` is the honest answer.
                                //
                                // `UNDELIVERED` is the other case, and it is
                                // the common one since delegation: every tool
                                // result a lead produces travels as a
                                // `ToWorker::Answer`, so these are the messages
                                // in flight when a socket is briefly away. One
                                // of them missing used to take the whole
                                // session to `Failed` and show "The agent is
                                // not running" over an agent that was running —
                                // which is the fault this split exists to stop.
                                // It is recorded against the session as
                                // something that happened to it, and the
                                // session is left exactly as it was.
                                if code == UNDELIVERED {
                                    trouble(&db, &events, &session_id, &code, &message).await;
                                    continue;
                                }

                                let note = note_for(&code, &message);
                                announce_status(&db, &events, &session_id, SessionStatus::Failed, Some(&note)).await;
                                // So an open browser stops waiting without
                                // being reloaded.
                                if let Some(tx) = conversations.read().await.get(session_id.as_str()) {
                                    let _ = tx.send(AgentSpeech::Closed);
                                }
                                tell(&db, &notify, &session_id, Some(&note)).await;
                            }
                        }
                        Ok(_) => {}
                        Err(CodecError::Closed) => {
                            tracing::warn!(host = %host_id, "worker connection closed");
                            break;
                        }
                        Err(e) => {
                            tracing::error!(host = %host_id, "reading from worker: {e}");
                            break;
                        }
                        }
                    },
                }
            }

            // Sessions on this host keep running; we just can't see them.
            workers.write().await.remove(&host_id.to_string());
            // But anything that was on its way to one of them is not going to
            // arrive and is not going to be reported either: the frames queued
            // to this worker go with the connection. Back on the queue, for
            // whichever control plane and whichever worker next has the lead.
            replying.host_dropped(&host_id).await;
            // Anything still waiting on *this* worker will never hear back, so
            // fail it now rather than leaving the interface spinning. Requests
            // sent to other hosts are untouched: they are still on connections
            // that are still up, and failing them here would make one machine
            // dropping look like every machine dropping.
            let mine: Vec<ReqId> = {
                let held = probes.read().await;
                held.iter()
                    .filter(|(_, asked)| asked.host == host_id.to_string())
                    .map(|(req, _)| req.clone())
                    .collect()
            };
            for req in mine {
                let Some(asked) = probes.write().await.remove(&req) else {
                    continue;
                };
                match asked.waiting {
                    Waiting::Remote(reply) => {
                        let _ = reply.send(Err(ProbeFailure::Unreachable));
                    }
                    // Dropping the sender is the signal; there is no "we asked
                    // and the answer was none" for these.
                    Waiting::Agents(_) | Waiting::Summary(_) | Waiting::Readiness(_) => {}
                    Waiting::Action(reply) => {
                        let _ = reply.send(Err("the host stopped answering".into()));
                    }
                    Waiting::Listing(reply) => {
                        let _ = reply.send(Err("the host stopped answering".into()));
                    }
                    Waiting::Finding(reply) => {
                        let _ = reply.send(Err("the host stopped answering".into()));
                    }
                    // A download in flight ends where it got to. Dropping the
                    // sender is what tells the browser the body is over; a
                    // half-file is what a dropped connection means.
                    Waiting::File { opened, .. } => {
                        if let Some(tell) = opened {
                            let _ = tell.send(Err("the host stopped answering".into()));
                        }
                    }
                    // Same shape as a file, and the same reasoning: a request
                    // still waiting to be told whether it connected is told;
                    // one already carrying bytes ends where it got to, because
                    // dropping the sender is what a hung-up connection is.
                    Waiting::Tunnel { opened, .. } => {
                        if let Some(tell) = opened {
                            let _ = tell.send(Err("the host stopped answering".into()));
                        }
                    }
                    // A sign-in belongs to the host that asked for the code:
                    // OpenAI is delivering the credential *there*, and no
                    // other host can be told to collect it. Losing the
                    // connection loses the attempt, and saying so beats a
                    // browser waiting out the full fifteen minutes.
                    Waiting::AgentLogin { started, finished } => {
                        if let Some(tell) = started {
                            let _ = tell.send(Err("the host stopped answering".into()));
                        }
                        if let Some(tell) = finished {
                            let _ = tell
                                .send(Err("the host went away before the sign-in finished".into()));
                        }
                    }
                }
            }
            // Not fatal — the connection is already over — but no longer
            // silent. A write here that lands nowhere leaves the row claiming
            // `Online` for a machine nothing is talking to, and it landing
            // nowhere is the same organisation question as everything else on
            // this path.
            if let Err(e) = db.mark_host_unreachable(&host_id).await {
                tracing::warn!(host = %host_id, "recording that a host stopped answering: {e:#}");
            }
        }

        Ok(())
    }

    /// Open a TCP connection to a port inside a session's workspace.
    ///
    /// The outer error means we could not ask — the host is unreachable, or it
    /// stopped answering. The inner one means we asked and the answer was no,
    /// which is almost always "nothing is listening on 3000 yet". They read
    /// very differently to somebody looking at a screen, so they stay apart.
    ///
    /// Shaped like [`Self::read_file`]: an answer before a body, because a
    /// browser needs to be told what happened before it can be shown anything.
    pub async fn open_tunnel(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        port: u16,
    ) -> Result<Result<Tunnel, String>> {
        let id = ulid::Ulid::new().to_string();
        let (opened, wait) = oneshot::channel();
        let (bytes, incoming) = mpsc::channel(TUNNEL_PIECES);
        let credit = Arc::new(Credit::new());

        self.probes.write().await.insert(
            id.clone(),
            Asked {
                host: host_id.to_string(),
                waiting: Waiting::Tunnel {
                    opened: Some(opened),
                    bytes,
                    credit: credit.clone(),
                },
            },
        );

        let sent = self
            .send(
                host_id,
                ToWorker::TunnelOpen {
                    tunnel: id.clone(),
                    session_id: session_id.clone(),
                    port,
                },
            )
            .await;

        if let Err(e) = sent {
            self.probes.write().await.remove(&id);
            return Err(e);
        }

        // Connecting to loopback is immediate or refused. A wait this long is
        // for the round trip through ssh, not for the connection.
        match tokio::time::timeout(std::time::Duration::from_secs(20), wait).await {
            Ok(Ok(Ok(()))) => Ok(Ok(Tunnel {
                shared: Arc::new(Open {
                    id,
                    host: host_id.clone(),
                    fleet: self.clone(),
                    credit,
                    ended: std::sync::atomic::AtomicBool::new(false),
                }),
                incoming,
            })),
            Ok(Ok(Err(refused))) => {
                self.probes.write().await.remove(&id);
                Ok(Err(refused))
            }
            Ok(Err(_)) => {
                self.probes.write().await.remove(&id);
                Err(anyhow::anyhow!("the host stopped answering"))
            }
            Err(_) => {
                self.probes.write().await.remove(&id);
                // Giving up here says nothing to the worker, which may be
                // connecting still and about to succeed. Its answer lands on a
                // request that no longer exists, and the reader closes it —
                // but only if it arrives. Saying so now covers the worker that
                // is simply slow rather than gone, and costs one frame.
                let _ = self
                    .send(
                        host_id,
                        ToWorker::TunnelClose {
                            tunnel: id,
                            half: false,
                        },
                    )
                    .await;
                Err(anyhow::anyhow!("the host did not answer in time"))
            }
        }
    }

    /// Send a frame to a host, if we can currently reach it.
    pub async fn send(&self, host_id: &HostId, frame: ToWorker) -> Result<()> {
        let workers = self.workers.read().await;
        let tx = workers
            .get(&host_id.to_string())
            .with_context(|| format!("host {host_id} is unreachable"))?;
        tx.send(frame)
            .await
            .context("the worker connection went away mid-send")?;
        Ok(())
    }

    /// Ask a host whether it can reach a repository.
    ///
    /// The outer error means we couldn't ask; the inner one means we asked and
    /// the answer was no. They lead to different messages, so they stay apart.
    pub async fn probe(
        &self,
        host_id: &HostId,
        remote: &str,
        credential: Option<Credential>,
    ) -> Result<Result<RemoteInfo, ProbeFailure>> {
        let req = ulid::Ulid::new().to_string();
        let (tx, rx) = oneshot::channel();
        self.probes.write().await.insert(
            req.clone(),
            Asked {
                host: host_id.to_string(),
                waiting: Waiting::Remote(tx),
            },
        );

        let sent = self
            .send(
                host_id,
                ToWorker::ProbeRemote {
                    req: req.clone(),
                    remote: remote.to_string(),
                    credential,
                },
            )
            .await;

        if let Err(e) = sent {
            self.probes.write().await.remove(&req);
            return Err(e);
        }

        match tokio::time::timeout(PROBE_TIMEOUT, rx).await {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(_)) => {
                anyhow::bail!("the worker connection dropped while checking the repository")
            }
            Err(_) => {
                self.probes.write().await.remove(&req);
                anyhow::bail!("{host_id} did not answer within {PROBE_TIMEOUT:?}")
            }
        }
    }

    /// Ask a host which agents it has.
    /// Start signing Codex in on a host, and hand back the code to show.
    ///
    /// The second half — the credential — arrives on the returned channel
    /// whenever somebody approves the code, which may be a quarter of an hour.
    /// Waiting on it is the caller's business; this returns as soon as there is
    /// something to put on a screen.
    pub async fn agent_login(
        &self,
        host_id: &HostId,
        agent: ft_core::Agent,
        region: Option<String>,
    ) -> Result<(
        ft_proto::LoginPending,
        oneshot::Receiver<Result<String, String>>,
    )> {
        let req = ulid::Ulid::new().to_string();
        let (started, wait_started) = oneshot::channel();
        let (finished, wait_finished) = oneshot::channel();

        self.probes.write().await.insert(
            req.clone(),
            Asked {
                host: host_id.to_string(),
                waiting: Waiting::AgentLogin {
                    started: Some(started),
                    finished: Some(finished),
                },
            },
        );

        if let Err(e) = self
            .send(
                host_id,
                ToWorker::AgentLoginStart {
                    req: req.clone(),
                    agent,
                    region,
                },
            )
            .await
        {
            self.probes.write().await.remove(&req);
            return Err(e);
        }

        // Only as far as the code. Spawning the process and two round trips to
        // OpenAI is a probe's worth of waiting; the person is not part of it.
        let pending = match tokio::time::timeout(PROBE_TIMEOUT, wait_started).await {
            Ok(Ok(Ok(pending))) => pending,
            Ok(Ok(Err(why))) => {
                self.probes.write().await.remove(&req);
                anyhow::bail!("{why}")
            }
            Ok(Err(_)) => anyhow::bail!("the worker connection dropped while signing Codex in"),
            Err(_) => {
                self.probes.write().await.remove(&req);
                anyhow::bail!("{host_id} did not answer within {PROBE_TIMEOUT:?}")
            }
        };

        Ok((pending, wait_finished))
    }

    pub async fn check_readiness(
        &self,
        host_id: &HostId,
        agent: Option<ft_core::Agent>,
    ) -> Result<ft_core::Readiness> {
        let req = ulid::Ulid::new().to_string();
        let (tx, rx) = oneshot::channel();
        self.probes.write().await.insert(
            req.clone(),
            Asked {
                host: host_id.to_string(),
                waiting: Waiting::Readiness(tx),
            },
        );

        if let Err(e) = self
            .send(
                host_id,
                ToWorker::CheckReadiness {
                    req: req.clone(),
                    agent,
                },
            )
            .await
        {
            self.probes.write().await.remove(&req);
            return Err(e);
        }

        match tokio::time::timeout(PROBE_TIMEOUT, rx).await {
            Ok(Ok(agents)) => Ok(agents),
            Ok(Err(_)) => {
                anyhow::bail!("the worker connection dropped while checking requirements")
            }
            Err(_) => {
                self.probes.write().await.remove(&req);
                anyhow::bail!("{host_id} did not answer within {PROBE_TIMEOUT:?}")
            }
        }
    }

    pub async fn probe_agents(&self, host_id: &HostId) -> Result<Vec<AgentPresence>> {
        let req = ulid::Ulid::new().to_string();
        let (tx, rx) = oneshot::channel();
        self.probes.write().await.insert(
            req.clone(),
            Asked {
                host: host_id.to_string(),
                waiting: Waiting::Agents(tx),
            },
        );

        if let Err(e) = self
            .send(host_id, ToWorker::ProbeAgents { req: req.clone() })
            .await
        {
            self.probes.write().await.remove(&req);
            return Err(e);
        }

        match tokio::time::timeout(PROBE_TIMEOUT, rx).await {
            Ok(Ok(agents)) => Ok(agents),
            Ok(Err(_)) => anyhow::bail!("the worker connection dropped while checking agents"),
            Err(_) => {
                self.probes.write().await.remove(&req);
                anyhow::bail!("{host_id} did not answer within {PROBE_TIMEOUT:?}")
            }
        }
    }

    /// Fetch an agent onto a host, and say which version landed.
    ///
    /// Waits for the install rather than returning once it has started: the
    /// caller is a person watching a button, and "it is happening somewhere"
    /// is not an answer they can do anything with.
    pub async fn install_agent(
        &self,
        host_id: &HostId,
        kind: ft_core::Agent,
        version: Option<&str>,
    ) -> Result<String> {
        let req = ulid::Ulid::new().to_string();
        let (tx, rx) = oneshot::channel();
        self.probes.write().await.insert(
            req.clone(),
            Asked {
                host: host_id.to_string(),
                waiting: Waiting::Action(tx),
            },
        );

        if let Err(e) = self
            .send(
                host_id,
                ToWorker::InstallAgent {
                    req: req.clone(),
                    kind,
                    version: version.map(str::to_string),
                },
            )
            .await
        {
            self.probes.write().await.remove(&req);
            return Err(e);
        }

        match tokio::time::timeout(INSTALL_TIMEOUT, rx).await {
            Ok(Ok(Ok(version))) => Ok(version),
            Ok(Ok(Err(why))) => anyhow::bail!("{why}"),
            Ok(Err(_)) => {
                anyhow::bail!(
                    "the worker connection dropped while installing {}",
                    kind.label()
                )
            }
            Err(_) => {
                self.probes.write().await.remove(&req);
                anyhow::bail!(
                    "{host_id} was still installing {} after {INSTALL_TIMEOUT:?}",
                    kind.label()
                )
            }
        }
    }

    /// Start watching a session's terminal.
    ///
    /// Every viewer gets its own receiver off one broadcast, and the worker is
    /// only asked to attach when the first one arrives.
    pub async fn watch(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        pty: Pty,
        cols: u16,
        rows: u16,
    ) -> Result<broadcast::Receiver<Terminal>> {
        let key = terminal_key(session_id, pty);
        let mut terminals = self.terminals.write().await;

        let receiver = match terminals.get(&key) {
            Some(existing) => existing.subscribe(),
            None => {
                // Deep enough that a burst of output during a slow render
                // doesn't drop frames and corrupt the screen.
                let (tx, rx) = broadcast::channel(1024);
                terminals.insert(key.clone(), tx);
                rx
            }
        };
        drop(terminals);

        self.send(
            host_id,
            ToWorker::PtyOpen {
                session_id: session_id.clone(),
                pty,
                cols,
                rows,
            },
        )
        .await?;

        Ok(receiver)
    }

    /// Follow a session's conversation, and ask its worker to start sending.
    ///
    /// The cursor is what this control plane already has, so a worker that has
    /// been talking to nobody sends only the difference.
    pub async fn watch_agent(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        since_line: u64,
    ) -> Result<broadcast::Receiver<AgentSpeech>> {
        let mut conversations = self.conversations.write().await;
        let receiver = match conversations.get(session_id.as_str()) {
            Some(existing) => existing.subscribe(),
            None => {
                // Deep enough to absorb replaying a long session into a
                // subscriber that is still setting itself up.
                let (tx, rx) = broadcast::channel(4096);
                conversations.insert(session_id.to_string(), tx);
                rx
            }
        };
        drop(conversations);

        self.send(
            host_id,
            ToWorker::WatchAgent {
                session_id: session_id.clone(),
                since_line,
            },
        )
        .await?;

        Ok(receiver)
    }

    /// The pickers this session has, and what is in each.
    ///
    /// Asked of the reader rather than assembled here, because the answer
    /// depends on what the agent has said about itself — Codex lists its own
    /// models, and a session that has not heard back yet has no model picker.
    pub async fn controls(&self, session_id: &SessionId) -> Vec<ft_core::controls::Control> {
        self.ensure_reader(session_id).await;
        self.progress
            .read()
            .await
            .get(session_id.as_str())
            .map(|progress| progress.controls())
            .unwrap_or_default()
    }

    /// Change one of them.
    ///
    /// What that means is the agent's business: something sent down the pipe
    /// for the one that is told, and a parameter on the next turn for the one
    /// that is not. The browser knows neither.
    pub async fn choose(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        kind: ft_core::controls::ControlKind,
        value: &str,
    ) -> Result<()> {
        self.ensure_reader(session_id).await;

        let message = {
            let mut readers = self.progress.write().await;
            let progress = readers
                .get_mut(session_id.as_str())
                .context("this session has no reader")?;
            progress.choose(kind, value)?
        };

        // Nothing to send is an ordinary outcome, not a failure: it has been
        // remembered and rides on the next turn. Written down as well as held,
        // because what is holding it is a reader for one agent process and the
        // choice has to outlive that — see `Db::remember_control`.
        let Some(message) = message else {
            return self
                .db
                .remember_control(session_id, kind, value)
                .await
                .with_context(|| format!("writing down {kind:?} for {session_id}"));
        };

        // Unlike Codex's next-turn settings, ACP applies a change by RPC.
        // Subscribe before sending so even an immediate refusal is observed.
        let confirmation = if message["acp"] == "Configure" {
            Some((
                message["id"].clone(),
                self.watch_agent(
                    host_id,
                    session_id,
                    self.db.last_agent_line(session_id).await?.max(0) as u64,
                )
                .await?,
            ))
        } else {
            None
        };

        self.send(
            host_id,
            ToWorker::SendTurn {
                session_id: session_id.clone(),
                message,
            },
        )
        .await?;

        if let Some((id, mut speech)) = confirmation {
            tokio::time::timeout(std::time::Duration::from_secs(30), async {
                loop {
                    match speech.recv().await? {
                        AgentSpeech::Line { line, .. } => {
                            match serde_json::from_str(&line) {
                                Ok(ft_core::acp::Record::ConfigurationRejected { id: rejected, detail }) if id == rejected => anyhow::bail!("{detail}"),
                                Ok(ft_core::acp::Record::Received { message, .. }) if message.get("method").is_none() && message["id"] == id => {
                                    if let Some(error) = message.get("error") {
                                        anyhow::bail!("ACP agent refused the setting: {error}");
                                    }
                                    anyhow::ensure!(message["result"]["configOptions"].is_array(), "ACP agent did not confirm its configuration");
                                    return Ok(());
                                }
                                _ => {}
                            }
                        }
                        AgentSpeech::Closed => anyhow::bail!("ACP agent stopped before confirming the setting"),
                        _ => {}
                    }
                }
            }).await.context("ACP agent did not confirm the setting in time; refresh its current configuration before retrying")??;
        }
        Ok(())
    }

    /// One message for the agent, in whatever shape that agent takes.
    ///
    /// Takes what somebody typed rather than a finished frame: which protocol
    /// a session speaks is this object's business, and a caller that built the
    /// message itself would have to know too.
    pub async fn start_agent(&self, host: &HostId, spec: ft_proto::StartAgent) -> Result<()> {
        let id = spec.session_id.clone();
        self.run_action(
            host,
            &id,
            ft_proto::Action::StartAgent {
                spec: Box::new(spec),
            },
            None,
        )
        .await?
        .map_err(anyhow::Error::msg)?;
        Ok(())
    }

    /// Whether this session's agent is in the middle of a turn.
    ///
    /// Read from the agent's own output, so it is false for the window between
    /// a message being sent and the agent's first line about it. The delivery
    /// path lives with that by also refusing while one is in flight; a person's
    /// turn lives with it because the cost is the same message the composer
    /// would have sent anyway, a moment earlier.
    pub async fn mid_turn(&self, session_id: &SessionId) -> bool {
        self.progress
            .read()
            .await
            .get(session_id.as_str())
            .is_some_and(|p| p.in_turn)
    }

    /// Say something to the agent, or hold it until the turn it is in ends.
    ///
    /// **The queue two people in one conversation need.** Without it a turn
    /// sent while the agent is working lands inside the turn somebody else
    /// started, and the two read as one request.
    ///
    /// It is the same queue a child's hand-back waits in, rather than a second
    /// one beside it. That queue is already durable, already refuses to send
    /// mid-turn, already re-holds what a host would not take, and is already
    /// drained by the status change that ends a turn — four properties a
    /// person's message wants for exactly the reasons a child's result does.
    /// `from_session` is null, which is what says a person sent this.
    ///
    /// Returns whether it was held rather than sent.
    ///
    /// **Pictures go immediately.** The queue carries text, so a message with
    /// an image in it takes the old path rather than losing the image on the
    /// way through. Rare — a picture is something somebody attaches to a fresh
    /// question, not to a line thrown in mid-turn — and the alternative is
    /// dropping bytes somebody chose to send.
    pub async fn send_or_queue_turn(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        text: &str,
        images: &[ft_core::turn::Attached],
    ) -> Result<bool> {
        if images.is_empty() && self.mid_turn(session_id).await {
            self.db.queue_delivery(session_id, None, text).await?;
            // No-ops while the turn is still running; the status change that
            // ends it calls this again. Here so that a turn which ended
            // between the check above and this line is not waited on.
            self.drain_deliveries(session_id).await;
            return Ok(true);
        }
        self.send_turn(host_id, session_id, text, images).await?;
        Ok(false)
    }

    pub async fn send_turn(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        text: &str,
        images: &[ft_core::turn::Attached],
    ) -> Result<()> {
        self.ensure_reader(session_id).await;
        let message = {
            let mut readers = self.progress.write().await;
            let progress = readers
                .get_mut(session_id.as_str())
                .context("this session has no reader")?;
            progress.turn(text, images)?
        };

        // Held from here rather than from the answer, because the answer *is*
        // the agent repeating it, and that is exactly what may be minutes away.
        if !text.trim().is_empty() {
            self.typed
                .write()
                .await
                .entry(session_id.to_string())
                .or_default()
                .push(Typed {
                    text: text.to_string(),
                    at: chrono::Utc::now(),
                });
        }

        self.send(
            host_id,
            ToWorker::SendTurn {
                session_id: session_id.clone(),
                message,
            },
        )
        .await
    }

    /// What has been typed at this session and not yet come back.
    pub async fn typed(&self, session_id: &SessionId) -> Vec<Typed> {
        self.typed
            .read()
            .await
            .get(session_id.as_str())
            .cloned()
            .unwrap_or_default()
    }

    /// Forget the messages the agent has now echoed.
    ///
    /// Matched on the text, because that is all the echo carries that this end
    /// also has: the agent gives the item an id of its own making and nothing
    /// ties it back to the send.
    pub async fn echoed(&self, session_id: &SessionId, said: &[String]) {
        if said.is_empty() {
            return;
        }
        let mut held = self.typed.write().await;
        if let Some(waiting) = held.get_mut(session_id.as_str()) {
            waiting.retain(|t| !said.iter().any(|s| s == &t.text));
            if waiting.is_empty() {
                held.remove(session_id.as_str());
            }
        }
    }

    /// A real process exit is different from losing its watcher. Persist a
    /// terminal status so historical permissions cannot survive this boundary.
    async fn agent_closed(&self, session_id: &SessionId) {
        // Share the replay publication lock until the terminal status is durable.
        let mut readers = self.progress.write().await;
        self.asked.write().await.remove(session_id.as_str());
        let held = readers.remove(session_id.as_str());
        let parked = held.and_then(|progress| {
            let note = progress.resting?;
            Some((note, progress.said))
        });
        if let Some((note, _)) = &parked {
            announce_status(
                &self.db,
                &self.events,
                session_id,
                SessionStatus::HandedBack,
                note.as_deref(),
            )
            .await;
        } else if self
            .db
            .session_status(session_id)
            .await
            .ok()
            .flatten()
            .is_some_and(|status| {
                matches!(
                    status,
                    SessionStatus::Starting | SessionStatus::Working | SessionStatus::NeedsYou
                )
            })
        {
            announce_status(&self.db, &self.events, session_id, SessionStatus::Failed, Some("The agent process exited. Restart it to continue; pending permissions were cancelled.")).await;
        }
        drop(readers);
        // A rest this agent died holding is still a child's report, and a lead
        // is waiting on the message, not on the status. Announcing the one and
        // not sending the other left the child reading `HandedBack` with its
        // lead blocked for ever — the same silence, one row further on.
        if let Some((note, said)) = parked {
            self.deliver_rest(session_id, said, note).await;
        }
        // Whatever a child handed back and this agent was given on the way out
        // did not get read: its process is gone. After the lock, because
        // putting it back touches the database and nothing should wait on the
        // readers for that.
        self.put_back_delivery(session_id, "its agent exiting")
            .await;
        if let Some(tx) = self.conversations.write().await.remove(session_id.as_str()) {
            let _ = tx.send(AgentSpeech::Closed);
        }
    }

    /// What this session is blocked on, if anything.
    pub async fn asked(&self, session_id: &SessionId) -> Vec<AgentSpeech> {
        self.ensure_reader(session_id).await;
        self.asked
            .read()
            .await
            .get(session_id.as_str())
            .cloned()
            .unwrap_or_default()
    }

    /// Forget what a session was blocked on, because what asked is gone.
    ///
    /// Stopping an agent voids its questions: the process they were addressed
    /// to no longer exists, and nothing it was waiting for can be delivered.
    /// `agent_closed` does this when the worker reports the exit; this is the
    /// same thing said from the side that asked for the stop, because that
    /// news can arrive late — or not at all, when the worker goes with it.
    pub async fn forget_questions(&self, session_id: &SessionId) {
        self.asked.write().await.remove(session_id.as_str());
    }

    /// Answer something the agent is blocked on.
    pub async fn answer(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        req: String,
        decision: &ft_core::turn::Decision,
    ) -> Result<()> {
        self.ensure_reader(session_id).await;
        let acp = {
            let readers = self.progress.read().await;
            matches!(
                readers.get(session_id.as_str()).map(|p| &p.reader),
                Some(ft_core::normalise::Reader::Acp(_))
            )
        };
        if acp {
            let held = self.asked.read().await;
            anyhow::ensure!(
                held.get(session_id.as_str())
                    .is_some_and(|questions| questions
                        .iter()
                        .any(|q| matches!(q, AgentSpeech::Asks { req: seen, .. } if *seen == req))),
                "This ACP permission request is no longer pending"
            );
        }
        // Forgotten here rather than when the agent acknowledges, because it
        // does not acknowledge — it simply carries on, and the next thing it
        // says is the proof.
        let still_waiting = {
            let mut held = self.asked.write().await;
            let waiting = held.entry(session_id.to_string()).or_default();
            waiting.retain(|q| !matches!(q, AgentSpeech::Asks { req: seen, .. } if *seen == req));
            !waiting.is_empty()
        };

        // Back to working, unless something else is still blocked. Nothing in
        // the stream says this: the agent does not announce that it has been
        // unblocked, it simply carries on.
        if !still_waiting {
            self.set_status(session_id, SessionStatus::Working, None)
                .await;
        }

        // Which shape an answer takes is the agent's, and which agent this is
        // is the reader's to know. Claude Code is answering a tool it started
        // itself, over a socket of its own; Codex is answering a request that
        // came down the same pipe everything else does.
        self.ensure_reader(session_id).await;
        let codex = {
            let readers = self.progress.read().await;
            matches!(
                readers.get(session_id.as_str()).map(|p| &p.reader),
                Some(ft_core::normalise::Reader::Codex(_))
            )
        };

        let frame = if acp {
            ToWorker::SendTurn {
                session_id: session_id.clone(),
                message: serde_json::json!(ft_core::acp::Input::Decide {
                    req,
                    decision: decision.clone()
                }),
            }
        } else if codex {
            let message = ft_core::codex::reply(&req, decision)
                .with_context(|| format!("{req} is not a request Codex is waiting on"))?;
            ToWorker::SendTurn {
                session_id: session_id.clone(),
                message,
            }
        } else {
            ToWorker::Answer {
                session_id: session_id.clone(),
                req,
                result: ft_core::turn::permission_result(decision),
            }
        };

        self.send(host_id, frame).await
    }

    /// Make sure this session has a reader, built for the agent it runs.
    ///
    /// Not `or_default`: a reader is agent-specific, and one built for the
    /// wrong agent would read every line as something it is not. Asked of the
    /// database once per session rather than once per line — the entry
    /// existing is the cache.
    async fn ensure_reader(&self, session_id: &SessionId) {
        if self.progress.read().await.contains_key(session_id.as_str()) {
            return;
        }

        let (agent, prompt) = match self.db.session_agent(session_id).await {
            Ok(Some(found)) => found,
            // A session we cannot look up still has to be readable. Claude
            // Code is the older shape and the safer guess: it reads a Codex
            // line as nothing rather than as the wrong thing.
            _ => (ft_core::Agent::ClaudeCode, String::new()),
        };

        let mut progress = Progress::for_agent(agent, prompt);

        // Everything this session has already said, so a control plane that
        // restarted knows where the conversation got to.
        //
        // Never send frames while replaying. Rebuild only the reader and
        // unanswered protocol questions: `asked` is lost on server restart,
        // while the provider can still be waiting in its tmux supervisor.
        // This also restores Codex's thread, needed by later turns but
        // announced only once in an earlier line.
        let mut opened = false;
        let mut pending = Vec::new();
        for (_, line) in self
            .db
            .agent_lines_since(session_id, 0)
            .await
            .unwrap_or_default()
        {
            let read = progress.read(&line);
            // A turn that already started is the proof the first prompt went
            // out. Without this, reconnecting would send it a second time.
            opened |= matches!(read.moved, Some((SessionStatus::Working, _)));
            pending.retain(
                |q| !matches!(q, AgentSpeech::Asks { req, .. } if read.resolved.contains(req)),
            );
            pending.extend(read.asks);
        }
        if opened {
            progress.opening_prompt = None;
        }

        // What this person last chose about this agent, which is where a new
        // session starts from. Before the per-session choices below, so that
        // anything chosen *on this session* still wins — a preference is the
        // starting point, not an override.
        //
        // The session was launched on these too (`carry_preferences`), so this
        // is the pickers agreeing with the agent rather than a second opinion.
        if let Ok(Some(session)) = self.db.session(session_id).await {
            let pairs = self
                .db
                .preferred_controls(session.owner.as_str(), agent)
                .await
                .unwrap_or_default();
            // Dropped here if this build no longer offers it. Claude Code's
            // lists are ours and always present, so a retired model falls away
            // at once; Codex's arrive with `model/list`, so nothing of its is
            // dropped yet and the guard at the end of `controls` catches it
            // once there is a list to check against.
            progress.preferred = ft_core::controls::Preferred::from_pairs(pairs)
                .keeping_only(&ft_core::controls::for_agent(agent, Vec::new(), Vec::new()));
            // Codex takes these as parameters on every turn, so a preference
            // only reaches it by being put in `settings`. Claude Code was told
            // at launch and needs nothing here.
            if agent == ft_core::Agent::Codex {
                let it = progress.preferred.clone();
                for (kind, value) in [
                    (ft_core::controls::ControlKind::Model, it.model),
                    (ft_core::controls::ControlKind::Effort, it.effort),
                    (ft_core::controls::ControlKind::Mode, it.mode),
                    (ft_core::controls::ControlKind::Sandbox, it.sandbox),
                ] {
                    if let Some(value) = value {
                        let _ = progress.remember(kind, &value);
                    }
                }
            }
        }

        // And what somebody chose, which is not in the lines: it was never said
        // to the agent, because this is the agent that takes it as a parameter
        // on the next turn. Applied after the replay so that a choice wins over
        // whatever the conversation was opened with.
        for (kind, value) in self
            .db
            .chosen_controls(session_id)
            .await
            .unwrap_or_else(|e| {
                tracing::warn!(session = %session_id, "reading back what was chosen: {e:#}");
                Vec::new()
            })
        {
            if let Err(e) = progress.remember(kind, &value) {
                tracing::warn!(session = %session_id, "{value} is no longer a choice: {e:#}");
            }
        }

        let mut readers = self.progress.write().await;
        // Only a blocked session can have answerable questions, and NeedsYou
        // is what blocked means here: `blocked` puts every question into that
        // status, and `answer` only leaves it once nothing is still waiting.
        // Working was restored from too, which brought back the questions a
        // stopped agent never answered — an account switch relaunches and goes
        // straight to Working, so the dead process's approval reappeared and
        // blocked the next switch. AgentClosed persists a terminal status even
        // when stdout ended before the provider journal could record a response
        // or failure.
        if !self
            .db
            .session_status(session_id)
            .await
            .ok()
            .flatten()
            .is_some_and(|status| status == SessionStatus::NeedsYou)
        {
            pending.clear();
        }
        if let std::collections::hash_map::Entry::Vacant(entry) =
            readers.entry(session_id.to_string())
        {
            // Publish the restored questions with their reader. A concurrent
            // rebuild must not resurrect a question the live reader resolved.
            let mut held = self.asked.write().await;
            let waiting = held.entry(session_id.to_string()).or_default();
            for question in pending {
                if let AgentSpeech::Asks { req, .. } = &question {
                    if !waiting
                        .iter()
                        .any(|q| matches!(q, AgentSpeech::Asks { req: seen, .. } if seen == req))
                    {
                        waiting.push(question);
                    }
                }
            }
            entry.insert(progress);
        }
    }

    /// End the turn in progress, leaving the session alive.
    pub async fn interrupt(&self, host_id: &HostId, session_id: &SessionId) -> Result<()> {
        // Noted before it is sent, because the turn can end before this
        // returns. What comes back says `error_during_execution`, and only
        // this side knows it was asked for.
        self.ensure_reader(session_id).await;

        // Both agents are asked, in the conversation — Claude Code with a
        // control request, Codex with one that has to name the turn.
        let stop = {
            let mut readers = self.progress.write().await;
            match readers.get_mut(session_id.as_str()) {
                Some(progress) => {
                    let stop = progress.stop();
                    // Only when there was something to stop. Remembering it
                    // otherwise would spend the flag on whatever turn ends
                    // next, and excuse a failure nobody asked for.
                    if !matches!(stop, Stop::Nothing) {
                        progress.stopped = true;
                    }
                    stop
                }
                // `ensure_reader` just put one there, so this is unreachable.
                // Nothing rather than a signal even so: a signal ends the agent
                // along with the turn, and guessing that badly costs a session.
                None => Stop::Nothing,
            }
        };

        let frame = match stop {
            Stop::Ask(message) => ToWorker::SendTurn {
                session_id: session_id.clone(),
                message,
            },
            // Nothing to stop is not a failure. Somebody pressed stop on a
            // session that was already resting, and there is no turn to end.
            //
            // Unless its rest is parked on a subagent that has not reported.
            // Then there is no turn to end *and* the session is still drawn
            // as working, so stop is the only button there is — and pressing
            // it has to do something. It delivers the rest the subagent never
            // did. Without this, a lead that noticed its child was stuck and
            // stopped it was no better off: the stop was a no-op, and the
            // child's result stayed in memory on the control plane.
            Stop::Nothing => {
                self.rest_parked(session_id, "a stop").await;
                return Ok(());
            }
        };

        self.send(host_id, frame).await
    }

    /// Deliver a rest that was parked on a subagent, because nothing else is
    /// going to.
    ///
    /// A turn that ends with a subagent still running leaves its note in
    /// [`Progress::resting`], and the subagent reporting is what delivers it.
    /// When that report never comes the note is the only copy of what the
    /// agent said, and it is held in memory on the control plane: not written
    /// down, not sent, not visible. This is the way out.
    async fn rest_parked(&self, session_id: &SessionId, after: &str) {
        // Taken under the lock and used outside it: `deliver_rest` reaches the
        // database and the readers again, and holding this across that would
        // deadlock against the drain.
        let parked = {
            let mut readers = self.progress.write().await;
            readers.get_mut(session_id.as_str()).and_then(|progress| {
                let note = progress.resting.take()?;
                Some((note, progress.said.clone()))
            })
        };
        let Some((note, said)) = parked else {
            return;
        };
        tracing::info!(
            session = %session_id,
            "delivering a rest that was waiting on a subagent, after {after}"
        );
        announce_status(
            &self.db,
            &self.events,
            session_id,
            SessionStatus::HandedBack,
            note.as_deref(),
        )
        .await;
        self.deliver_rest(session_id, said, note).await;
    }

    /// Give a lead the result its child has come to rest on.
    ///
    /// The tail of the ordinary path — the `read.moved` arm of
    /// [`Fleet::connection`] — for the two places that reach a rest without a
    /// line of transcript to carry it: somebody pressing stop, and the agent
    /// process going away. Announcing the status was never enough on its own.
    /// A status is what a *person* reads; a lead is an agent, and the only
    /// thing it reads is a message.
    async fn deliver_rest(&self, session_id: &SessionId, said: String, note: Option<String>) {
        match self.db.parent_of(session_id).await.ok().flatten() {
            Some(lead) => {
                self.hand_back_to_lead(&lead, session_id, Some(said), note)
                    .await
            }
            // Not a child. Its status moving is still as good a moment as any
            // for anything its own children handed back meanwhile.
            None => self.drain_deliveries(session_id).await,
        }
    }

    pub async fn send_input(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        pty: Pty,
        bytes: &[u8],
    ) -> Result<()> {
        self.send(
            host_id,
            ToWorker::PtyInput {
                session_id: session_id.clone(),
                pty,
                data: encode(bytes),
            },
        )
        .await
    }

    pub async fn resize(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        pty: Pty,
        cols: u16,
        rows: u16,
    ) -> Result<()> {
        self.send(
            host_id,
            ToWorker::PtyResize {
                session_id: session_id.clone(),
                pty,
                cols,
                rows,
            },
        )
        .await
    }

    /// What is in a directory of a session's workspace.
    pub async fn list_files(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        path: &str,
    ) -> Result<Result<Vec<ft_core::FileEntry>, String>> {
        let req = ulid::Ulid::new().to_string();
        let (tx, rx) = oneshot::channel();
        self.probes.write().await.insert(
            req.clone(),
            Asked {
                host: host_id.to_string(),
                waiting: Waiting::Listing(tx),
            },
        );

        let sent = self
            .send(
                host_id,
                ToWorker::ListFiles {
                    req: req.clone(),
                    session_id: session_id.clone(),
                    path: path.to_string(),
                },
            )
            .await;

        if let Err(e) = sent {
            self.probes.write().await.remove(&req);
            return Err(e);
        }

        match tokio::time::timeout(std::time::Duration::from_secs(20), rx).await {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(_)) => Err(anyhow::anyhow!("the host stopped answering")),
            Err(_) => {
                self.probes.write().await.remove(&req);
                Err(anyhow::anyhow!("the host didn't answer in time"))
            }
        }
    }

    /// Which paths in a session's workspace match a query.
    pub async fn find_files(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        query: &str,
        limit: usize,
    ) -> Result<Result<Vec<String>, String>> {
        let req = ulid::Ulid::new().to_string();
        let (tx, rx) = oneshot::channel();
        self.probes.write().await.insert(
            req.clone(),
            Asked {
                host: host_id.to_string(),
                waiting: Waiting::Finding(tx),
            },
        );

        let sent = self
            .send(
                host_id,
                ToWorker::FindFiles {
                    req: req.clone(),
                    session_id: session_id.clone(),
                    query: query.to_string(),
                    limit,
                },
            )
            .await;

        if let Err(e) = sent {
            self.probes.write().await.remove(&req);
            return Err(e);
        }

        match tokio::time::timeout(std::time::Duration::from_secs(20), rx).await {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(_)) => Err(anyhow::anyhow!("the host stopped answering")),
            Err(_) => {
                self.probes.write().await.remove(&req);
                Err(anyhow::anyhow!("the host didn't answer in time"))
            }
        }
    }

    /// A file, as a stream of pieces.
    ///
    /// The size comes back before the first piece so a browser can be given a
    /// length and a name with its headers. The receiver is where the body comes
    /// from; dropping it stops the download at the next chunk.
    pub async fn read_file(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        path: &str,
    ) -> Result<Result<(u64, mpsc::Receiver<Vec<u8>>), String>> {
        // A worker opens a file and measures it in one syscall, so anything
        // past this is the machine being unreachable rather than busy.
        let patience = std::time::Duration::from_secs(20);
        self.read_stream(host_id, patience, |req| ToWorker::ReadFile {
            req,
            session_id: session_id.clone(),
            path: path.to_string(),
        })
        .await
    }

    /// A path as one zip, as a stream of pieces.
    ///
    /// The same shape as [`Fleet::read_file`] and deliberately so — the control
    /// plane's side of "how big, then the bytes" does not care which of the two
    /// it asked for.
    pub async fn read_archive(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        path: &str,
    ) -> Result<Result<(u64, mpsc::Receiver<Vec<u8>>), String>> {
        // **Half an hour, not seconds.** A zip's size is not known until the
        // last entry is deflated, so the worker has to build the whole archive
        // before it can answer at all, and this waits out the whole of that.
        //
        // Sized against what is now allowed rather than against what feels
        // long: `MAX_ARCHIVE` is twenty gigabytes of input, and deflating that
        // on a machine that is also running agents is not a five-minute job.
        // Erring short is the worse mistake — it reports a working host as one
        // that "didn't answer in time" and abandons an archive it is still
        // building, so the next attempt starts from nothing and fails the same
        // way. Erring long costs one idle entry in `probes`.
        let patience = std::time::Duration::from_secs(1800);
        self.read_stream(host_id, patience, |req| ToWorker::ReadArchive {
            req,
            session_id: session_id.clone(),
            path: path.to_string(),
        })
        .await
    }

    /// The half the two reads share: ask, wait for a size, hand back the body.
    ///
    /// One function because the bookkeeping is the delicate part — a probe
    /// registered before the send, removed again on every path that will never
    /// see a chunk — and two copies of it is how one of them comes to leak a
    /// probe per failed download.
    async fn read_stream(
        &self,
        host_id: &HostId,
        patience: std::time::Duration,
        frame: impl FnOnce(String) -> ToWorker,
    ) -> Result<Result<(u64, mpsc::Receiver<Vec<u8>>), String>> {
        let req = ulid::Ulid::new().to_string();
        let (opened, wait) = oneshot::channel();
        // Shallow on purpose: this is what makes the worker wait for a slow
        // browser instead of the control plane holding a whole file in memory.
        let (chunks, body) = mpsc::channel(4);

        self.probes.write().await.insert(
            req.clone(),
            Asked {
                host: host_id.to_string(),
                waiting: Waiting::File {
                    opened: Some(opened),
                    chunks,
                },
            },
        );

        let sent = self.send(host_id, frame(req.clone())).await;

        if let Err(e) = sent {
            self.probes.write().await.remove(&req);
            return Err(e);
        }

        match tokio::time::timeout(patience, wait).await {
            Ok(Ok(Ok(size))) => Ok(Ok((size, body))),
            Ok(Ok(Err(refused))) => {
                self.probes.write().await.remove(&req);
                Ok(Err(refused))
            }
            Ok(Err(_)) => Err(anyhow::anyhow!("the host stopped answering")),
            Err(_) => {
                self.probes.write().await.remove(&req);
                Err(anyhow::anyhow!("the host didn't answer in time"))
            }
        }
    }

    /// Stop watching. Only tells the worker to let go when nobody is left.
    pub async fn unwatch(&self, host_id: &HostId, session_id: &SessionId, pty: Pty) {
        let key = terminal_key(session_id, pty);
        let mut terminals = self.terminals.write().await;
        let alone = terminals
            .get(&key)
            .map(|tx| tx.receiver_count() <= 1)
            .unwrap_or(true);

        if alone {
            terminals.remove(&key);
            drop(terminals);
            let _ = self
                .send(
                    host_id,
                    ToWorker::PtyClose {
                        session_id: session_id.clone(),
                        pty,
                    },
                )
                .await;
        }
    }

    /// Do something with a session's work, and wait for it to finish.
    pub async fn run_action(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
        action: ft_proto::Action,
        credential: Option<Credential>,
    ) -> Result<Result<String, String>> {
        let req = ulid::Ulid::new().to_string();
        let (tx, rx) = oneshot::channel();
        self.probes.write().await.insert(
            req.clone(),
            Asked {
                host: host_id.to_string(),
                waiting: Waiting::Action(tx),
            },
        );

        if let Err(e) = self
            .send(
                host_id,
                ToWorker::RunAction {
                    req: req.clone(),
                    session_id: session_id.clone(),
                    action,
                    credential,
                },
            )
            .await
        {
            self.probes.write().await.remove(&req);
            return Err(e);
        }

        // Pushing reaches across a network, so this is generous.
        match tokio::time::timeout(std::time::Duration::from_secs(120), rx).await {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(_)) => anyhow::bail!("the worker connection dropped"),
            Err(_) => {
                self.probes.write().await.remove(&req);
                anyhow::bail!("that didn't finish in time")
            }
        }
    }

    /// What is in a session's workspace that isn't safely elsewhere.
    pub async fn summarize(
        &self,
        host_id: &HostId,
        session_id: &SessionId,
    ) -> Result<Vec<CheckoutSummary>> {
        let req = ulid::Ulid::new().to_string();
        let (tx, rx) = oneshot::channel();
        self.probes.write().await.insert(
            req.clone(),
            Asked {
                host: host_id.to_string(),
                waiting: Waiting::Summary(tx),
            },
        );

        if let Err(e) = self
            .send(
                host_id,
                ToWorker::Summarize {
                    req: req.clone(),
                    session_id: session_id.clone(),
                },
            )
            .await
        {
            self.probes.write().await.remove(&req);
            return Err(e);
        }

        match tokio::time::timeout(PROBE_TIMEOUT, rx).await {
            Ok(Ok(summary)) => Ok(summary),
            Ok(Err(_)) => anyhow::bail!("the worker connection dropped"),
            Err(_) => {
                self.probes.write().await.remove(&req);
                anyhow::bail!("the host didn't answer in time")
            }
        }
    }

    pub async fn is_connected(&self, host_id: &HostId) -> bool {
        self.workers.read().await.contains_key(&host_id.to_string())
    }

    /// Stop talking to a host, deliberately.
    ///
    /// Dropping the sender closes the channel, which ends the task pumping
    /// frames to it. Without this, removing a host leaves that task to discover
    /// the far end has gone by failing — which works, but logs an error for
    /// something we did on purpose.
    pub async fn disconnect(&self, host_id: &HostId) {
        self.workers.write().await.remove(&host_id.to_string());
    }
}

#[cfg(test)]
mod progress_tests {
    use super::*;

    /// A permission card about starting a child says what the child is for.
    /// The agent's own name for the tool tells a phone nothing.
    #[test]
    fn a_card_about_spawning_names_the_goal() {
        assert_eq!(
            asking_about(
                "mcp__firetower__spawn",
                &serde_json::json!({ "goal": "review the diff" })
            ),
            "start a child agent: review the diff"
        );
        assert_eq!(
            asking_about("mcp__firetower__spawn", &serde_json::json!({})),
            "start a child agent"
        );
        // Everything else is as it was.
        assert_eq!(
            asking_about("Bash", &serde_json::json!({ "command": "ls" })),
            "Bash: ls"
        );
    }

    /// Stopping a session is not the same as a session breaking.
    ///
    /// The agent reports both as `error_during_execution`, so the difference is
    /// only knowable from the side that asked. Getting it wrong marked the
    /// session `Failed`, which used to be a state nobody could talk it out of.
    #[test]
    fn a_turn_we_stopped_is_handed_back_rather_than_failed() {
        let broke = concat!(
            r#"{"type":"user","message":{"role":"user","content":[{"text":"go","type":"text"}]}}"#,
            "\n",
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":2}"#
        );

        // Nobody asked: a failure is a failure.
        let mut on_its_own = Progress::for_agent(ft_core::Agent::ClaudeCode, String::new());
        let mut last = None;
        for line in broke.lines() {
            if let Some(moved) = on_its_own.read(line).moved {
                last = Some(moved.0);
            }
        }
        assert_eq!(last, Some(SessionStatus::Failed));

        // Somebody pressed stop: the same bytes mean something else.
        let mut asked = Progress {
            stopped: true,
            ..Progress::for_agent(ft_core::Agent::ClaudeCode, String::new())
        };
        let mut last = None;
        for line in broke.lines() {
            if let Some(moved) = asked.read(line).moved {
                last = Some(moved.0);
            }
        }
        assert_eq!(last, Some(SessionStatus::HandedBack));
    }

    /// And it is spent once, so the turn *after* a stop reports honestly.
    #[test]
    fn stopping_once_does_not_excuse_the_next_failure() {
        let broke = concat!(
            r#"{"type":"user","message":{"role":"user","content":[{"text":"go","type":"text"}]}}"#,
            "\n",
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":2}"#
        );

        let mut progress = Progress {
            stopped: true,
            ..Progress::for_agent(ft_core::Agent::ClaudeCode, String::new())
        };
        for line in broke.lines() {
            progress.read(line);
        }
        assert!(
            !progress.stopped,
            "the flag is spent by the turn it explains"
        );

        let mut last = None;
        for line in broke.lines() {
            if let Some(moved) = progress.read(line).moved {
                last = Some(moved.0);
            }
        }
        assert_eq!(last, Some(SessionStatus::Failed));
    }

    /// A turn that ends while a subagent is still going has not handed back.
    ///
    /// `HandedBack` means "your move, and nothing happens until you make it".
    /// A backgrounded subagent outlives the turn that spawned it and will
    /// produce more of the transcript on its own, so a session showing the
    /// resting tick is lying about what it is doing — and the composer drops
    /// its stop button, leaving work running that nobody can interrupt.
    #[test]
    fn a_turn_that_leaves_a_subagent_running_does_not_hand_back() {
        let lines = [
            r#"{"type":"user","message":{"role":"user","content":[{"text":"go","type":"text"}]}}"#,
            r#"{"type":"system","subtype":"task_started","task_id":"task_1","tool_use_id":"toolu_1","description":"look around","subagent_type":"Explore","is_backgrounded":true}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"num_turns":2,"stop_reason":"end_turn"}"#,
        ];

        let mut progress = Progress::for_agent(ft_core::Agent::ClaudeCode, String::new());
        let mut last = None;
        for line in lines {
            if let Some(moved) = progress.read(line).moved {
                last = Some(moved.0);
            }
        }
        assert_eq!(
            last,
            Some(SessionStatus::Working),
            "the subagent is still running, so the session is still working"
        );

        // And when it reports, that is the moment the session really stopped.
        // Nothing else will say so: the turn already ended.
        let done = progress.read(
            r#"{"type":"system","subtype":"task_notification","task_id":"task_1","tool_use_id":"toolu_1","status":"completed","summary":"had a look"}"#,
        );
        assert_eq!(
            done.moved.map(|m| m.0),
            Some(SessionStatus::HandedBack),
            "the last subagent reporting is what hands the session back"
        );
    }

    /// The ordinary case must not regress: a subagent that finishes inside its
    /// turn leaves nothing in flight, so the turn ends the session as before.
    #[test]
    fn a_subagent_that_finishes_inside_its_turn_hands_back_as_usual() {
        let lines = [
            r#"{"type":"user","message":{"role":"user","content":[{"text":"go","type":"text"}]}}"#,
            r#"{"type":"system","subtype":"task_started","task_id":"task_1","tool_use_id":"toolu_1","description":"look around","subagent_type":"Explore","is_backgrounded":false}"#,
            r#"{"type":"system","subtype":"task_notification","task_id":"task_1","tool_use_id":"toolu_1","status":"completed","summary":"had a look"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"num_turns":2,"stop_reason":"end_turn"}"#,
        ];

        let mut progress = Progress::for_agent(ft_core::Agent::ClaudeCode, String::new());
        let mut last = None;
        for line in lines {
            if let Some(moved) = progress.read(line).moved {
                last = Some(moved.0);
            }
        }
        assert_eq!(last, Some(SessionStatus::HandedBack));
    }

    /// A turn that backgrounded a *shell* hands back, with the shell running.
    ///
    /// The incident: a child researched something for half an hour, wrote an
    /// 822-line deliverable to disk, and went silent. Its lead saw `Working`
    /// for two hours and in the end read the file off the disk by hand.
    /// Nothing had failed. A Bash command had run past its timeout, Claude
    /// Code had moved it to the background, and the process it was waiting on
    /// — a request to a server the child had itself already torn down — never
    /// answered. Claude Code announces a backgrounded shell with the same
    /// `task_started` line as a subagent, so the turn's end was parked for it,
    /// and only the task reporting takes a parked rest. It never reported.
    /// Killing that process by hand, two hours later, released the hand-back.
    ///
    /// This asserts the *outcome* rather than the bookkeeping: the session
    /// hands back on its own turn's completion, with the shell still running
    /// and no `task_notification` ever arriving. Any rewiring that put the
    /// wait back fails here, however it is spelled.
    #[test]
    fn a_turn_that_backgrounded_a_shell_still_hands_back() {
        // Claude Code 2.1.273, verbatim — see
        // `ft-core/tests/streams/bash_background.ndjson` for the whole
        // recording. `task_type` is the only thing that tells this from a
        // subagent's line.
        let lines = [
            r#"{"type":"user","message":{"role":"user","content":[{"text":"go","type":"text"}]}}"#,
            r#"{"type":"system","subtype":"task_started","task_id":"bkmjv1n0v","tool_use_id":"toolu_01TunF2BaGRcVhbCGKrGoJuw","description":"Sleep for 900 seconds","is_backgrounded":true,"task_type":"local_bash"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"num_turns":2,"stop_reason":"end_turn"}"#,
        ];

        let mut progress = Progress::for_agent(ft_core::Agent::ClaudeCode, String::new());
        let mut last = None;
        for line in lines {
            if let Some(moved) = progress.read(line).moved {
                last = Some(moved.0);
            }
        }

        assert_eq!(
            last,
            Some(SessionStatus::HandedBack),
            "the work is done: a `sleep` nobody is waiting for is not a reason to withhold it"
        );
        assert!(
            progress.running.is_empty(),
            "a backgrounded shell is not a subagent, and is not waited on"
        );
        assert!(
            progress.resting.is_none(),
            "so nothing is parked for a report that may never come"
        );
    }

    /// The deferred rest is reachable from outside the reader, because the
    /// agent going away is what has to deliver it when the subagent cannot.
    ///
    /// See the `AgentClosed` arm: a turn that ended with work still in flight
    /// hands the note to `resting`, and only a subagent reporting takes it. If
    /// the agent dies first nothing else will, so the session would sit under
    /// a breathing "Working" light for ever.
    #[test]
    fn a_turn_held_back_by_a_subagent_leaves_its_note_where_a_dying_agent_finds_it() {
        let lines = [
            r#"{"type":"user","message":{"role":"user","content":[{"text":"go","type":"text"}]}}"#,
            r#"{"type":"system","subtype":"task_started","task_id":"task_1","tool_use_id":"toolu_1","description":"look","subagent_type":"Explore","is_backgrounded":true}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"num_turns":1,"stop_reason":"end_turn"}"#,
        ];
        let mut progress = Progress::for_agent(ft_core::Agent::ClaudeCode, String::new());
        for line in lines {
            progress.read(line);
        }

        assert!(
            progress.resting.is_some(),
            "the turn's note is owed to somebody"
        );
        assert!(
            !progress.running.is_empty(),
            "and the subagent is why it has not been paid"
        );
    }

    /// The handshake is what makes a Codex session usable, and it finishes on
    /// an answer rather than on a notification — so this is the one line in
    /// the protocol that must not be read as "nothing happened".
    #[test]
    fn a_codex_session_sends_its_first_prompt_once_it_has_a_thread() {
        let mut progress = Progress::for_agent(ft_core::Agent::Codex, "fix the tests".into());

        // Until the thread exists there is nowhere to say it.
        let before =
            progress.read(r#"{"id":1,"result":{"userAgent":"firetower/0.1","codexHome":"/tmp"}}"#);
        assert!(before.send.is_empty(), "no thread yet, so nothing to send");

        let after =
            progress.read(r#"{"id":2,"result":{"thread":{"id":"th_9"},"model":"gpt-5.6-sol"}}"#);
        assert_eq!(after.send.len(), 1, "the prompt goes out on the answer");

        let sent = &after.send[0];
        assert_eq!(sent["method"], "turn/start");
        assert_eq!(sent["params"]["threadId"], "th_9");
        assert_eq!(sent["params"]["input"][0]["text"], "fix the tests");

        // And exactly once: a second line must not re-send it.
        let again = progress.read(r#"{"method":"turn/started","params":{"turn":{"id":"t1","items":[],"status":"inProgress"}}}"#);
        assert!(again.send.is_empty(), "the opening prompt is spent");
    }

    /// A workspace made without a task, and every agent started from the `+`
    /// menu, has no opening prompt. Sending the empty string anyway opened the
    /// conversation with a turn — which drew a blank message bubble from
    /// somebody who had typed nothing, and Codex then answered it.
    #[test]
    fn a_codex_session_with_nothing_to_do_says_nothing() {
        for nothing in ["", "   ", "\n"] {
            let mut progress = Progress::for_agent(ft_core::Agent::Codex, nothing.into());

            progress.read(r#"{"id":1,"result":{"userAgent":"firetower/0.1","codexHome":"/tmp"}}"#);
            let after = progress
                .read(r#"{"id":2,"result":{"thread":{"id":"th_9"},"model":"gpt-5.6-sol"}}"#);

            assert!(
                after.send.is_empty(),
                "a thread is not a reason to say something: {nothing:?}"
            );
        }
    }

    /// The whole point of the controls work: a Codex session offers what Codex
    /// said it can run, and never Claude Code's list.
    ///
    /// The payloads are trimmed copies of what a real app-server answered
    /// with — the shapes have been wrong three times now, always because I
    /// wrote the test from the same guess as the code.
    #[test]
    fn a_codex_session_offers_the_models_it_was_told_about() {
        let log = [
            r#"{"id":1,"result":{"userAgent":"firetower/0.149.1","codexHome":"/tmp"}}"#,
            r#"{"id":3,"result":{"data":[
                {"id":"gpt-5.6-sol","displayName":"GPT-5.6-Sol","description":"Latest frontier agentic coding model.","isDefault":true,"hidden":false,
                 "supportedReasoningEfforts":[{"reasoningEffort":"low","description":"Fast responses with lighter reasoning"},
                                              {"reasoningEffort":"high","description":"Greater reasoning depth for complex problems"}]},
                {"id":"gpt-5.6-terra","displayName":"GPT-5.6-Terra","description":"Balanced agentic coding model.","isDefault":false,"hidden":false}
            ],"nextCursor":null}}"#,
            r#"{"id":2,"result":{"thread":{"id":"th_abc"},"model":"gpt-5.6-sol","approvalPolicy":"on-request","reasoningEffort":"high"}}"#,
        ];

        let mut progress = Progress::for_agent(ft_core::Agent::Codex, "go".into());
        for line in log {
            progress.read(line);
        }

        let controls = progress.controls();
        let picker = |kind: ft_core::controls::ControlKind| {
            controls
                .iter()
                .find(|c| c.kind == kind)
                .unwrap_or_else(|| panic!("no {kind:?} picker"))
        };

        use ft_core::controls::ControlKind as K;
        let models: Vec<_> = picker(K::Model)
            .choices
            .iter()
            .map(|c| c.value.as_str())
            .collect();
        assert_eq!(models, ["gpt-5.6-sol", "gpt-5.6-terra"]);
        assert!(
            !models.iter().any(|m| m.contains("opus")),
            "this is the bug: Claude Code's models on a Codex session"
        );

        // What is in force, which the session reported rather than anybody
        // choosing. A picker showing nothing looks broken.
        assert_eq!(picker(K::Model).current.as_deref(), Some("gpt-5.6-sol"));
        assert_eq!(picker(K::Mode).current.as_deref(), Some("on-request"));
        assert_eq!(picker(K::Effort).current.as_deref(), Some("high"));

        // Effort belongs to the default model, not to everything.
        let efforts: Vec<_> = picker(K::Effort)
            .choices
            .iter()
            .map(|c| c.value.as_str())
            .collect();
        assert_eq!(efforts, ["low", "high"]);

        // And the fence, which only this agent has.
        assert_eq!(
            picker(K::Sandbox).current.as_deref(),
            Some(ft_core::controls::SANDBOX_WORKSPACE_NETWORK)
        );
    }

    /// The shape a real Codex sends: an opening that settles nothing.
    ///
    /// `thread/started` arrives as a notification with no settings in it at
    /// all, so `reported` stays empty and the effort picker had nothing to
    /// show — a session sat on the word "Effort" until somebody chose one.
    /// The model list is where the answer is: the default model names both the
    /// efforts it supports and the one it starts on.
    #[test]
    fn a_codex_session_starts_on_the_effort_its_model_names() {
        let log = [
            r#"{"id":1,"result":{"userAgent":"firetower/0.42.0","codexHome":"/tmp"}}"#,
            r#"{"id":3,"result":{"data":[
                {"id":"gpt-6.1-sol","displayName":"GPT-6.1-Sol","description":"Latest.","isDefault":true,"hidden":false,
                 "defaultReasoningEffort":"medium",
                 "supportedReasoningEfforts":[{"reasoningEffort":"low","description":"Fast"},
                                              {"reasoningEffort":"medium","description":"Balanced"},
                                              {"reasoningEffort":"high","description":"Deeper"}]}
            ],"nextCursor":null}}"#,
            // What it really answers the opening with: a notification, and no
            // settings anywhere in it.
            r#"{"method":"thread/started","params":{"thread":{"id":"th_1","environments":[]}}}"#,
        ];
        let mut progress = Progress::for_agent(ft_core::Agent::Codex, "go".into());
        for line in log {
            progress.read(line);
        }

        use ft_core::controls::ControlKind as K;
        let controls = progress.controls();
        let current = |kind: K| {
            controls
                .iter()
                .find(|c| c.kind == kind)
                .and_then(|c| c.current.clone())
        };
        assert_eq!(current(K::Effort).as_deref(), Some("medium"));
        // The list still arrived, so the picker has something to offer even
        // though the opening settled nothing.
        assert_eq!(
            controls
                .iter()
                .find(|c| c.kind == K::Model)
                .map(|c| c.choices.len()),
            Some(1)
        );
    }

    /// Claude Code keeps exactly what it had, including having no fence.
    #[test]
    fn a_claude_session_is_unchanged_by_any_of_this() {
        let progress = Progress::for_agent(ft_core::Agent::ClaudeCode, "go".into());
        let controls = progress.controls();

        let kinds: Vec<_> = controls.iter().map(|c| c.kind).collect();
        use ft_core::controls::ControlKind as K;
        assert_eq!(kinds, [K::Model, K::Mode, K::Effort]);

        let models: Vec<_> = controls[0]
            .choices
            .iter()
            .map(|c| c.value.as_str())
            .collect();
        assert!(models.contains(&"opus[1m]"));
    }

    /// The bug: the picker said "Model" over a session plainly running one.
    ///
    /// Claude Code offers no list, so its choices are ours and its *current*
    /// value is the only thing it reports — as a resolved name, against a
    /// picker built from aliases. Nothing bridged the two, so nothing matched.
    #[test]
    fn a_claude_session_reports_the_model_it_said_it_was_running() {
        use ft_core::controls::ControlKind as K;
        let mut progress = Progress::for_agent(ft_core::Agent::ClaudeCode, "go".into());
        let picker = |controls: &[ft_core::controls::Control], kind: K| {
            controls
                .iter()
                .find(|c| c.kind == kind)
                .expect("the picker is offered")
                .current
                .clone()
        };

        // Before it has said anything, the pickers show what the session was
        // launched with. Claude Code writes nothing until its first turn, and
        // three empty pickers over a session that is plainly configured is the
        // thing this replaced — see `Progress::controls`.
        let fresh = progress.controls();
        assert_eq!(picker(&fresh, K::Model).as_deref(), Some(ft_core::BIGGEST));
        assert_eq!(
            picker(&fresh, K::Mode).as_deref(),
            Some(ft_core::ASKING_MODE)
        );
        assert_eq!(picker(&fresh, K::Effort).as_deref(), Some(ft_core::EFFORT));

        progress.read(r#"{"type":"system","subtype":"init","model":"claude-haiku-4-5-20251001","permissionMode":"auto"}"#);
        assert_eq!(
            picker(&progress.controls(), K::Model).as_deref(),
            Some("haiku"),
            "a dated name is still Haiku"
        );

        // A later turn on another model moves it.
        progress.read(
            r#"{"type":"system","subtype":"init","model":"claude-opus-5[1m]","permissionMode":"auto"}"#,
        );
        assert_eq!(
            picker(&progress.controls(), K::Model).as_deref(),
            Some("opus[1m]")
        );

        // The mode is reported too, and a change mid-turn restates it alone.
        progress
            .read(r#"{"type":"system","subtype":"status","status":null,"permissionMode":"plan"}"#);
        assert_eq!(
            picker(&progress.controls(), K::Mode).as_deref(),
            Some("plan")
        );
        assert_eq!(
            picker(&progress.controls(), K::Model).as_deref(),
            Some("opus[1m]"),
            "a restatement about the mode must not disturb the model"
        );

        // Effort is the one it never answers about, so it stays on what the
        // launch asked for rather than going blank.
        assert_eq!(
            picker(&progress.controls(), K::Effort).as_deref(),
            Some(ft_core::EFFORT)
        );
    }

    /// Stopping names the turn, and a session between turns has nothing to
    /// stop — a request naming no turn would be refused.
    #[test]
    fn stopping_a_codex_session_names_the_turn_it_is_stopping() {
        let mut progress = Progress::for_agent(ft_core::Agent::Codex, String::new());
        progress.read(r#"{"id":2,"result":{"thread":{"id":"th_9"},"model":"gpt-5.6-sol"}}"#);
        assert!(
            matches!(progress.stop(), Stop::Nothing),
            "nothing is running yet"
        );

        progress.read(r#"{"method":"turn/started","params":{"turn":{"id":"turn_7","items":[],"status":"inProgress"}}}"#);
        match progress.stop() {
            Stop::Ask(message) => {
                assert_eq!(message["method"], "turn/interrupt");
                assert_eq!(message["params"]["threadId"], "th_9");
                assert_eq!(message["params"]["turnId"], "turn_7");
            }
            Stop::Nothing => panic!("expected a request, got nothing to stop"),
        }

        // And once it has ended there is nothing to stop again.
        progress.read(r#"{"method":"turn/completed","params":{"turn":{"id":"turn_7","items":[],"status":"completed"}}}"#);
        assert!(matches!(progress.stop(), Stop::Nothing));
    }

    /// Claude Code is asked too, with a control request rather than a signal.
    ///
    /// The signal is what this replaced: it ended the turn and the agent with
    /// it, and the next message had nothing left to reach.
    #[test]
    fn stopping_claude_code_asks_rather_than_signalling() {
        let mut progress = Progress::for_agent(ft_core::Agent::ClaudeCode, String::new());
        assert!(
            matches!(progress.stop(), Stop::Nothing),
            "nothing is running yet"
        );

        // The echoed user message is what opens a Claude Code turn.
        progress.read(
            r#"{"type":"user","uuid":"u1","message":{"role":"user","content":[{"type":"text","text":"go"}]}}"#,
        );
        match progress.stop() {
            Stop::Ask(message) => {
                assert_eq!(message["type"], "control_request");
                assert_eq!(message["request"]["subtype"], "interrupt");
                assert!(
                    message["request_id"]
                        .as_str()
                        .is_some_and(|id| !id.is_empty()),
                    "the agent answers with the id it was given"
                );
            }
            Stop::Nothing => panic!("expected a request, got nothing to stop"),
        }

        // And once the turn has ended there is nothing to stop again.
        progress.read(r#"{"type":"result","subtype":"success","is_error":false}"#);
        assert!(matches!(progress.stop(), Stop::Nothing));
    }

    /// Typing at a Codex session has to reach the thread it is talking in.
    #[test]
    fn a_typed_turn_carries_the_thread_and_a_fresh_id() {
        let mut progress = Progress::for_agent(ft_core::Agent::Codex, String::new());
        // Nothing can be said before the conversation exists, and saying so is
        // better than sending a turn into a thread that is not there.
        assert!(progress.turn("hello", &[]).is_err());

        progress.read(r#"{"id":2,"result":{"thread":{"id":"th_9"},"model":"gpt-5.6-sol"}}"#);

        let first = progress.turn("hello", &[]).unwrap();
        let second = progress.turn("again", &[]).unwrap();
        assert_eq!(first["params"]["threadId"], "th_9");
        assert_ne!(
            first["id"], second["id"],
            "two questions cannot share one id, or an answer names both"
        );
    }

    /// The issue: changing when the agent asks, mid-conversation, did nothing.
    ///
    /// Both halves of it, because the two agents are told in different ways and
    /// only one of them was wrong. Claude Code is sent a control request, which
    /// it takes in the middle of a turn — it used to be typed at, and what was
    /// typed set a default the running session never read. Codex is sent
    /// nothing, and carries the choice on the next turn instead.
    #[test]
    fn changing_when_the_agent_asks_reaches_the_session_that_is_running() {
        use ft_core::controls::ControlKind as K;

        let mut claude = Progress::for_agent(ft_core::Agent::ClaudeCode, String::new());
        let told = claude
            .choose(K::Mode, "dontAsk")
            .unwrap()
            .expect("Claude Code is told, and told now");
        assert_eq!(told["type"], "control_request");
        assert_eq!(told["request"]["mode"], "dontAsk");

        let mut codex = Progress::for_agent(ft_core::Agent::Codex, String::new());
        codex.read(r#"{"id":2,"result":{"thread":{"id":"th_9"},"model":"gpt-5.6-sol","approvalPolicy":"on-request"}}"#);
        assert!(
            codex.choose(K::Mode, "never").unwrap().is_none(),
            "nothing to send: it rides on the next turn"
        );
        assert_eq!(
            codex
                .controls()
                .iter()
                .find(|c| c.kind == K::Mode)
                .and_then(|c| c.current.as_deref()),
            Some("never"),
            "and the picker shows what was chosen, not what the thread opened with"
        );

        let next = codex.turn("ok, you can continue", &[]).unwrap();
        assert_eq!(next["params"]["approvalPolicy"], "never");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::transport::Connection;

    /// A real Claude Code session, read for what it cost.
    ///
    /// Against a recording rather than a line we wrote, for the reason
    /// `ft-core`'s own fixtures give: a stream we invented would only prove we
    /// agree with ourselves, and every interesting thing here is a fact about
    /// somebody else's output format.
    ///
    /// This is the half of the write path that has no database in it — does a
    /// finished turn hand back the bill, with the models separated. The other
    /// half is `records_what_a_turn_cost` in `db`.
    fn replay_into_progress(name: &str) -> Vec<Spent> {
        let path = format!(
            "{}/../ft-core/tests/streams/{name}.ndjson",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {path}: {e}"));
        let mut progress = Progress::for_agent(ft_core::Agent::ClaudeCode, String::new());
        text.lines()
            .filter_map(|line| progress.read(line).spent)
            .collect()
    }

    #[test]
    fn a_finished_turn_hands_back_what_it_cost() {
        let spent = replay_into_progress("plain");
        assert_eq!(spent.len(), 1, "one turn, one bill");
        let bill = &spent[0];
        assert!(
            !bill.turn.is_empty(),
            "a turn without an id cannot be billed"
        );

        // Two models ran, and the small one is on the bill as much as the
        // large one. Totals would have hidden that.
        //
        // Named canonically, which is the point of the assertion: this stream
        // says `claude-haiku-4-5-20251001` and the page must not end up with
        // that beside a `claude-haiku-4-5` as two different models. The
        // normaliser folds the date away and this is what holds it there.
        let mut named: Vec<_> = bill.usage.models.iter().map(|m| m.model.as_str()).collect();
        named.sort_unstable();
        assert_eq!(named, ["claude-haiku-4-5", "claude-sonnet-5"]);

        let sonnet = bill
            .usage
            .models
            .iter()
            .find(|m| m.model == "claude-sonnet-5")
            .expect("sonnet ran");
        assert_eq!(sonnet.cache_read_tokens, 26_176);
        assert!(sonnet.cost_usd.is_some_and(|c| c > 0.06));

        // What the whole turn came to, as the agent itself reported it.
        assert!(bill
            .usage
            .cost_usd
            .is_some_and(|c| (c - 0.061_320_2).abs() < 1e-6));
    }

    /// Codex reports no per-model breakdown, so the name on its rows is
    /// whatever `model_now` says — and that used to be only what somebody had
    /// picked. Nobody picks a model to accept the default, so an untouched
    /// session billed its turns to the word "Codex" while a session where
    /// somebody had opened the picker billed to `gpt-5.6-sol`. Same agent, same
    /// model, two rows on a page that groups by model.
    #[test]
    fn codex_bills_the_model_it_said_it_was_running() {
        let mut progress = Progress::for_agent(ft_core::Agent::Codex, String::new());

        // Codex answers `thread/start` with what it took, before any turn runs.
        // Nobody has touched the picker: `settings.model` is still None.
        progress.read(&format!(
            r#"{{"id":{},"result":{{"thread":{{"id":"th_1"}},"model":"gpt-5.6-sol",
                "approvalPolicy":"on-request","reasoningEffort":"medium"}}}}"#,
            ft_core::codex::THREAD_START_ID
        ));
        assert_eq!(progress.settings.model, None, "nobody chose anything");

        progress.read(
            r#"{"method":"turn/started","params":{"threadId":"th_1",
               "turn":{"id":"turn_1","items":[],"status":"inProgress"}}}"#,
        );
        progress.read(
            r#"{"method":"thread/tokenUsage/updated","params":{"threadId":"th_1","turnId":"turn_1",
               "tokenUsage":{"modelContextWindow":200000,
               "last":{"inputTokens":120,"outputTokens":45,"cachedInputTokens":900,"totalTokens":1065},
               "total":{"inputTokens":120,"outputTokens":45,"cachedInputTokens":900,"totalTokens":1065}}}}"#,
        );
        let spent = progress
            .read(
                r#"{"method":"turn/completed","params":{"threadId":"th_1",
                   "turn":{"id":"turn_1","items":[],"status":"completed"}}}"#,
            )
            .spent
            .expect("a finished turn is billed");

        assert_eq!(
            spent.fallback_model.as_deref(),
            Some("gpt-5.6-sol"),
            "the model it told us about, not the agent's own name",
        );

        // And what somebody chooses still wins over what it opened on, because
        // choosing is the later statement of the two.
        progress
            .remember(ft_core::controls::ControlKind::Model, "gpt-5.6-mini")
            .unwrap();
        assert_eq!(progress.model_now().as_deref(), Some("gpt-5.6-mini"));
    }

    #[test]
    fn a_turn_that_failed_is_still_billed() {
        // Work that went wrong was still work. A bill only on success would
        // under-report exactly the sessions somebody is investigating.
        let spent = replay_into_progress("failure");
        assert_eq!(spent.len(), 1);
        assert!(spent[0].usage.models.iter().any(|m| m.input_tokens > 0));
    }

    /// A machine that is never there.
    struct Never;

    #[async_trait::async_trait]
    impl Transport for Never {
        fn describe(&self) -> String {
            "a host that isn't there".to_string()
        }
        async fn connect(&self) -> Result<Connection> {
            anyhow::bail!("ssh: connect to host fire-01 port 22: Connection timed out")
        }
    }

    async fn fleet() -> (Fleet, HostId) {
        let (db, _owner) = Db::open_for_test_owned().await.unwrap();
        let host = db
            .ensure_test_host("fire-01", _owner.as_str())
            .await
            .unwrap();
        (Fleet::new(db), host.id)
    }

    /// A lead, its host, and a worker on the far end of a channel.
    ///
    /// The worker is a channel rather than a connection because the fault
    /// under test is exactly that handing a frame to one is not the same as an
    /// agent receiving it: `send_turn` answers `Ok` for a frame queued here,
    /// and whether the agent took it comes back later and separately.
    struct LeadUnderTest {
        fleet: Fleet,
        lead: SessionId,
        host: HostId,
        owner: String,
        /// What the worker on the far end was handed.
        frames: mpsc::Receiver<ToWorker>,
    }

    impl LeadUnderTest {
        /// What is still waiting for this lead, claiming it as it reads — the
        /// same statement `drain_deliveries` uses, so what this returns is
        /// what a real drain would have found.
        async fn waiting(&self) -> Vec<String> {
            self.fleet
                .db
                .take_deliveries(&self.lead)
                .await
                .unwrap()
                .into_iter()
                .map(|(_, body)| body)
                .collect()
        }

        /// Every turn the worker has been handed so far, as the text in it.
        fn turns_sent(&mut self) -> Vec<String> {
            let mut sent = Vec::new();
            while let Ok(frame) = self.frames.try_recv() {
                if let ToWorker::SendTurn { message, .. } = frame {
                    sent.push(message.to_string());
                }
            }
            sent
        }

        /// A second lead, on a machine of its own, for the cases that have to
        /// stay off one another.
        async fn and_another_host(&self) -> (SessionId, HostId) {
            let host = self
                .fleet
                .db
                .ensure_host("fire-02", ft_core::Compute::Local, &self.owner)
                .await
                .unwrap();
            let lead = SessionId::new();
            self.fleet
                .db
                .insert_session(
                    &lead,
                    &host.id,
                    &self.owner,
                    None,
                    "Other lead",
                    "delegate something else",
                    None,
                    None,
                    "ClaudeCode",
                    ft_core::WorkspaceSize::Medium,
                    ft_core::Share::Equal,
                    &[],
                    None,
                )
                .await
                .unwrap();
            (lead, host.id)
        }
    }

    async fn lead_with_a_worker() -> LeadUnderTest {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let host = db
            .ensure_host("fire-01", ft_core::Compute::Local, owner.as_str())
            .await
            .unwrap();
        let lead = SessionId::new();
        db.insert_session(
            &lead,
            &host.id,
            owner.as_str(),
            None,
            "Lead",
            "delegate something",
            None,
            None,
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        let fleet = Fleet::new(db);
        let (to_worker, frames) = mpsc::channel(8);
        fleet
            .workers
            .write()
            .await
            .insert(host.id.to_string(), to_worker);
        LeadUnderTest {
            fleet,
            lead,
            host: host.id,
            owner,
            frames,
        }
    }

    /// A lead and a child of its own, on one host, with the real connection
    /// loop running between them.
    ///
    /// [`lead_with_a_worker`] registers a channel and no loop, which is right
    /// for testing what a host is handed. This needs the loop: the fault is in
    /// what the control plane makes of a line of the *child's* output, and
    /// that only happens on the way through [`Fleet::connection`].
    struct ChildUnderTest {
        fleet: Fleet,
        lead: SessionId,
        child: SessionId,
        host: HostId,
        worker: Arc<crate::forward::testing::Worker>,
    }

    impl ChildUnderTest {
        async fn new() -> Self {
            let (db, owner) = Db::open_for_test_owned().await.unwrap();
            let host = db
                .ensure_test_host("fire-01", owner.as_str())
                .await
                .unwrap();
            let (lead, child) = (SessionId::new(), SessionId::new());
            for (id, title) in [(&lead, "Lead"), (&child, "Child")] {
                db.insert_session(
                    id,
                    &host.id,
                    owner.as_str(),
                    None,
                    title,
                    "go",
                    None,
                    None,
                    "ClaudeCode",
                    ft_core::WorkspaceSize::Medium,
                    ft_core::Share::Equal,
                    &[],
                    None,
                )
                .await
                .unwrap();
            }
            db.set_lineage(
                &child,
                &lead,
                Some("research something"),
                Some("toolu_spawn"),
            )
            .await
            .unwrap();

            // Both at work, which is where a lead and a running child are: the
            // worker announces `Working` when it launches an agent, long
            // before that agent's first line. Without this the rows would sit
            // in `Starting` and every status below would be reading a session
            // that had never been started.
            for id in [&lead, &child] {
                db.record_local_event(
                    id,
                    &ft_core::EventKind::StatusChanged {
                        status: SessionStatus::Working,
                        note: None,
                    },
                    chrono::Utc::now(),
                )
                .await
                .unwrap();
            }

            let fleet = Fleet::new(db);
            let worker = crate::forward::testing::worker();
            fleet.supervise(host.id.clone(), worker.clone()).await;
            Self {
                fleet,
                lead,
                child,
                host: host.id,
                worker,
            }
        }

        /// The child's agent, saying its lines in order, as a worker relays
        /// them.
        async fn child_says(&self, lines: &[&str]) {
            for (n, line) in lines.iter().enumerate() {
                self.worker.says(&self.child, n as u64 + 1, line).await;
            }
        }

        /// What the lead's agent has been handed, once it arrives.
        ///
        /// Polled because a hand-back crosses two tasks and the database on
        /// the way, and the frame it ends as is the only proof it went.
        async fn handed_to_the_lead(&self) -> Vec<String> {
            for _ in 0..100 {
                let seen: Vec<String> = self
                    .worker
                    .turns
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|turn| turn.to_string())
                    .collect();
                if !seen.is_empty() {
                    return seen;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            Vec::new()
        }

        /// Whether the lead is still pinned `Working` by this child.
        ///
        /// Not incidental: a lead's own turn ending while a child is in flight
        /// is rewritten to `Working`, so a child that never comes to rest
        /// takes its lead's hand-back with it — and the lead above that, all
        /// the way up.
        async fn lead_still_waiting(&self) -> bool {
            self.fleet.db.children_in_flight(&self.lead).await.unwrap() > 0
        }

        /// What the child's row says, which is what a `children list` reads.
        async fn child_status(&self) -> SessionStatus {
            self.fleet
                .db
                .session_status(&self.child)
                .await
                .unwrap()
                .unwrap()
        }
    }

    /// The whole fault, end to end: a child that backgrounded a process and
    /// finished hands its work to its lead.
    ///
    /// Every link, because the links are what broke. Lines of the child's
    /// agent output go in at the worker, the control plane's own reader makes
    /// sense of them, and what comes out is a message on the lead's host.
    /// Before the fix this test hangs at `handed_to_the_lead` with the child
    /// `Working` — which is exactly what a person watching a stuck child sees.
    #[tokio::test]
    async fn a_child_that_backgrounded_a_shell_hands_back_to_its_lead() {
        let it = ChildUnderTest::new().await;
        assert!(it.lead_still_waiting().await, "the child is at work");

        it.child_says(&[
            r#"{"type":"user","message":{"role":"user","content":[{"text":"research something","type":"text"}]}}"#,
            r#"{"type":"system","subtype":"task_started","task_id":"bkmjv1n0v","tool_use_id":"toolu_01TunF2BaGRcVhbCGKrGoJuw","description":"Sleep for 900 seconds","is_backgrounded":true,"task_type":"local_bash"}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Here is what I found."}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_stop","index":0}}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"num_turns":2,"stop_reason":"end_turn"}"#,
        ])
        .await;

        let handed = it.handed_to_the_lead().await;
        let handback = handed
            .iter()
            .find(|turn| turn.contains("ft:handback"))
            .unwrap_or_else(|| {
                panic!("the lead should have been handed the child's work, got {handed:?}")
            });
        assert!(
            handback.contains(it.child.as_str()),
            "and it says which child, so a lead with several can tell them apart: {handback}"
        );
        assert!(
            handback.contains("Here is what I found."),
            "carrying what the child actually said: {handback}"
        );
        assert_eq!(
            it.child_status().await,
            SessionStatus::HandedBack,
            "and the row agrees, so `children list` stops saying it is working"
        );
        assert!(
            !it.lead_still_waiting().await,
            "and the lead is free to come to rest itself"
        );
    }

    /// Stop releases a hand-back parked on a subagent that has not reported.
    ///
    /// The escape hatch, and it was not one. `Progress::stop` answers
    /// `Stop::Nothing` when no turn is open — which is the case for a session
    /// whose turn ended and whose rest is parked — so stopping a child that
    /// had gone quiet did nothing at all. The lead that noticed, stopped it,
    /// and waited was no better off than the lead that did not notice.
    ///
    /// A genuine subagent here, not a shell: after the fix above a shell never
    /// parks anything, and this is about what happens when something that
    /// *may* legitimately park one goes wrong anyway.
    #[tokio::test]
    async fn stopping_a_child_whose_rest_is_parked_hands_it_back() {
        let it = ChildUnderTest::new().await;

        it.child_says(&[
            r#"{"type":"user","message":{"role":"user","content":[{"text":"research something","type":"text"}]}}"#,
            r#"{"type":"system","subtype":"task_started","task_id":"aee2f7eaa4cbfabae","tool_use_id":"toolu_1","description":"Look around","subagent_type":"Explore","is_backgrounded":true,"task_type":"local_agent"}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Done, with a helper still going."}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_stop","index":0}}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"num_turns":2,"stop_reason":"end_turn"}"#,
        ])
        .await;

        // Settle, then check the premise: parked, and drawn as working.
        for _ in 0..100 {
            if it.child_status().await == SessionStatus::Working
                && it
                    .fleet
                    .progress
                    .read()
                    .await
                    .get(it.child.as_str())
                    .is_some_and(|p| p.resting.is_some())
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(
            it.child_status().await,
            SessionStatus::Working,
            "a subagent is still going, so the turn ending is not the session stopping"
        );

        it.fleet.interrupt(&it.host, &it.child).await.unwrap();

        let handed = it.handed_to_the_lead().await;
        assert!(
            handed.iter().any(|turn| turn.contains("ft:handback")
                && turn.contains("Done, with a helper still going.")),
            "stopping it should give the lead what it was holding, got {handed:?}"
        );
        assert_eq!(it.child_status().await, SessionStatus::HandedBack);
    }

    /// And an agent that dies holding a parked rest hands it over too.
    ///
    /// `agent_closed` already announced `HandedBack` for this case — but a
    /// status is what a *person* reads. A lead is an agent, and the only thing
    /// it reads is a message. So the child's row said it had handed back while
    /// its lead went on waiting for ever: the same silence, one row further
    /// on.
    #[tokio::test]
    async fn an_agent_that_exits_holding_a_rest_hands_it_to_the_lead() {
        let it = ChildUnderTest::new().await;

        it.child_says(&[
            r#"{"type":"user","message":{"role":"user","content":[{"text":"research something","type":"text"}]}}"#,
            r#"{"type":"system","subtype":"task_started","task_id":"aee2f7eaa4cbfabae","tool_use_id":"toolu_1","description":"Look around","subagent_type":"Explore","is_backgrounded":true,"task_type":"local_agent"}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"All done."}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_stop","index":0}}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"num_turns":2,"stop_reason":"end_turn"}"#,
        ])
        .await;

        for _ in 0..100 {
            if it
                .fleet
                .progress
                .read()
                .await
                .get(it.child.as_str())
                .is_some_and(|p| p.resting.is_some())
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }

        it.fleet.agent_closed(&it.child).await;

        let handed = it.handed_to_the_lead().await;
        assert!(
            handed
                .iter()
                .any(|turn| turn.contains("ft:handback") && turn.contains("All done.")),
            "the lead should be told what the child came to rest on, got {handed:?}"
        );
    }

    /// A second person typing while the agent works does not land inside the
    /// turn the first one started.
    ///
    /// The whole reason the queue is part of multiplayer rather than a
    /// refinement on top of it: widening `may_speak` without this puts two
    /// people's requests into one turn, where the agent reads them as one.
    #[tokio::test]
    async fn a_turn_sent_while_the_agent_works_is_held_until_it_stops() {
        let mut it = lead_with_a_worker().await;
        it.fleet.ensure_reader(&it.lead).await;
        // Mid-turn, as the agent's own output would say it.
        it.fleet
            .progress
            .write()
            .await
            .get_mut(it.lead.as_str())
            .expect("a reader for this session")
            .in_turn = true;

        let host = it.host.clone();
        let queued = it
            .fleet
            .send_or_queue_turn(
                &host,
                &it.lead,
                "⟦ft:from:u/dennis:Dennis Hu⟧\nlook at tax.rs",
                &[],
            )
            .await
            .unwrap();

        assert!(queued, "mid-turn, it should be held rather than sent");
        assert!(
            it.turns_sent().is_empty(),
            "nothing should have reached the host while the agent was working"
        );
        // **`waiting()` is destructive** — it calls `take_deliveries`, which
        // claims the rows as it reads them. Asserting the queue is non-empty
        // with it here consumed the very message the drain below is meant to
        // send, and the test failed against an implementation that was right.
        // So durability is asserted by the message surviving to the far side
        // of the drain, which is the thing that actually matters.

        // The turn ends; the status change that ends it is what drains.
        it.fleet
            .progress
            .write()
            .await
            .get_mut(it.lead.as_str())
            .expect("a reader for this session")
            .in_turn = false;
        it.fleet.drain_deliveries(&it.lead).await;

        let sent = it.turns_sent();
        assert_eq!(
            sent.len(),
            1,
            "it should go once the agent stops, got {sent:?}"
        );
        assert!(
            sent[0].contains("look at tax.rs") && sent[0].contains("ft:from:u/dennis"),
            "and arrive whole, with its attribution intact: {sent:?}"
        );
    }

    /// The common case must not pay for the queue.
    ///
    /// A guard for "held when working" that never checks the other branch goes
    /// green against an implementation that holds *everything* — which would
    /// make every message in every single-person session wait for a drain.
    #[tokio::test]
    async fn a_turn_sent_to_an_idle_agent_goes_straight_out() {
        let mut it = lead_with_a_worker().await;
        it.fleet.ensure_reader(&it.lead).await;

        let host = it.host.clone();
        let queued = it
            .fleet
            .send_or_queue_turn(&host, &it.lead, "find where it goes", &[])
            .await
            .unwrap();

        assert!(!queued, "an idle agent should be spoken to directly");
        assert_eq!(it.turns_sent().len(), 1, "and the message should have gone");
        assert!(
            it.waiting().await.is_empty(),
            "with nothing left in the queue behind it"
        );
    }

    /// A child's hand-back that never reached its lead is held again.
    ///
    /// `drain_deliveries` has always re-queued on `Err` from `send_turn`, and
    /// `send_turn` does not fail for a message an agent would not take — it
    /// fails for a host that is not connected. `take_deliveries` claims the row
    /// as it reads it, so from the send onwards the only copy of the child's
    /// work was the message in flight, and the refusal arrived minutes later
    /// as a `ToServer::Error` with nothing left to restore. The child's work
    /// was dropped, and the lead was marked `Failed` for it.
    #[tokio::test]
    async fn a_hand_back_that_never_reached_its_lead_is_held_again() {
        let mut it = lead_with_a_worker().await;

        it.fleet
            .db
            .queue_delivery(&it.lead, None, "the child's report")
            .await
            .unwrap();
        it.fleet.drain_deliveries(&it.lead).await;

        assert_eq!(it.turns_sent().len(), 1, "it should have gone to the host");
        assert!(
            it.waiting().await.is_empty(),
            "and the row went with it, which is the problem this is about"
        );

        // A fault that is not about a message leaves the queue alone. This
        // one is `open_terminal` failing, which for a session whose
        // environment does not fit a tmux command line happens on every shell
        // it is ever asked for.
        it.fleet
            .delivery_failed(&it.lead, "TerminalUnavailable")
            .await;
        assert!(
            it.waiting().await.is_empty(),
            "a shell that would not open says nothing about a delivery"
        );

        // And what the worker says when the agent would not take it.
        it.fleet.delivery_failed(&it.lead, UNDELIVERED).await;

        assert_eq!(
            it.waiting().await,
            ["the child's report"],
            "a child did the work and said so; it waits for the lead rather than going"
        );
    }

    /// A second child's result waits in the database rather than racing the
    /// first out of it.
    ///
    /// `in_turn` is set from the agent's own output, so for the whole window
    /// between a delivery being sent and the lead's first line the lead looks
    /// idle. A second child handing back in that window used to have its row
    /// claimed and a second message sent — and then two bodies were held with
    /// no way to tell which one a failure was about. The lead's first line
    /// retired both, so the second child's failure half a minute later found
    /// nothing to put back and its work went nowhere with nothing recording
    /// it: scope item (e) alive again in the fan-in case, which is the one
    /// delegation makes ordinary.
    #[tokio::test]
    async fn a_second_childs_result_waits_rather_than_racing_the_first() {
        let mut it = lead_with_a_worker().await;

        it.fleet
            .db
            .queue_delivery(&it.lead, None, "what A found")
            .await
            .unwrap();
        it.fleet.drain_deliveries(&it.lead).await;
        let first = it.turns_sent();
        assert_eq!(first.len(), 1);
        assert!(first[0].contains("what A found"), "{first:?}");

        // B finishes seconds later, while A's message is still in flight.
        it.fleet
            .db
            .queue_delivery(&it.lead, None, "what B found")
            .await
            .unwrap();
        it.fleet.drain_deliveries(&it.lead).await;
        assert!(
            it.turns_sent().is_empty(),
            "one message in flight at a time, or a failure cannot be attributed"
        );

        // And B is still on the queue, unclaimed, rather than held in memory
        // behind A.
        assert_eq!(it.waiting().await, ["what B found"]);
        it.fleet
            .db
            .queue_delivery(&it.lead, None, "what B found")
            .await
            .unwrap();

        // The lead speaks: A arrived. Only A.
        it.fleet.delivery_arrived(&it.lead).await;
        it.fleet.drain_deliveries(&it.lead).await;
        let second = it.turns_sent();
        assert_eq!(second.len(), 1, "B goes the moment the way is clear");
        assert!(second[0].contains("what B found"), "{second:?}");
        assert!(
            !second[0].contains("what A found"),
            "A arrived; it must not be sent twice: {second:?}"
        );
    }

    /// And if the first never arrives, both are still accounted for.
    #[tokio::test]
    async fn a_failure_while_a_second_result_waits_loses_neither() {
        let mut it = lead_with_a_worker().await;

        for found in ["what A found", "what B found"] {
            it.fleet
                .db
                .queue_delivery(&it.lead, None, found)
                .await
                .unwrap();
            it.fleet.drain_deliveries(&it.lead).await;
        }
        assert_eq!(it.turns_sent().len(), 1, "only A went");

        // A's frame is reported undelivered half a minute later.
        it.fleet.delivery_failed(&it.lead, UNDELIVERED).await;

        let mut waiting = it.waiting().await;
        waiting.sort();
        assert_eq!(
            waiting,
            ["what A found", "what B found"],
            "both children did the work; neither may be dropped"
        );
    }

    /// Never two results in flight to one lead, whatever order things happen
    /// in — and no child's work lost or sent twice getting there.
    ///
    /// The invariant both ends of the hold depend on, asserted on its own
    /// rather than inferred from the two scenarios above. A `ToServer::Error`
    /// says a frame did not arrive and does not say which frame, so a second
    /// body outstanding is a question with no answer: put back the wrong one
    /// and a child's work is replaced by another's, retire both on the lead's
    /// first line and the second is dropped with nothing recording it. One at
    /// a time is what makes the question unaskable, so it is the thing to hold
    /// a test against.
    #[tokio::test]
    async fn a_lead_never_has_two_results_in_flight_at_once() {
        let mut it = lead_with_a_worker().await;
        let mut delivered: Vec<String> = Vec::new();

        // Never more than one message ahead of what the lead has accounted
        // for. Counted rather than read off `delivering`, which is keyed by
        // lead and so cannot represent two holds whatever the code does —
        // the state to catch is a message *sent* while an earlier one is
        // still unaccounted for, and that is a number only the caller has.
        let mut acknowledged = 0usize;

        // Three children finishing one after another, none of them waiting for
        // the lead to say anything — which is the window, because `in_turn` is
        // set from the lead's own output and there has been none.
        for found in ["what A found", "what B found", "what C found"] {
            it.fleet
                .db
                .queue_delivery(&it.lead, None, found)
                .await
                .unwrap();
            it.fleet.drain_deliveries(&it.lead).await;
            delivered.extend(it.turns_sent());
            assert!(
                delivered.len() <= acknowledged + 1,
                "{} sent against {acknowledged} accounted for — a second body in flight is a \
                 failure nothing can attribute",
                delivered.len()
            );
        }

        // Then the lead reads them, one message per turn, until it is caught
        // up.
        for _ in 0..3 {
            it.fleet.delivery_arrived(&it.lead).await;
            acknowledged = delivered.len();
            it.fleet.drain_deliveries(&it.lead).await;
            delivered.extend(it.turns_sent());
            assert!(delivered.len() <= acknowledged + 1, "{delivered:?}");
        }
        it.fleet.delivery_arrived(&it.lead).await;

        let all = delivered.join("\n");
        for found in ["what A found", "what B found", "what C found"] {
            assert_eq!(
                all.matches(found).count(),
                1,
                "{found} should have been delivered exactly once: {delivered:?}"
            );
        }
        assert!(
            it.waiting().await.is_empty(),
            "and nothing should still be queued once every one of them has gone"
        );
        assert!(it.fleet.delivering.read().await.is_empty(), "nor held");
    }

    /// A fault that is not about a message must not replay one.
    ///
    /// `delivery_failed` used to run for any `ToServer::Error` carrying a
    /// session id, and the other emitter of one is `TerminalUnavailable` — a
    /// shell that would not open, which for a session whose environment does
    /// not fit a tmux command line is *every* shell it is asked for. That put
    /// a report the lead had already read back on its queue, and the relaunch
    /// the same error prompts drains the queue: the lead read the same child's
    /// work twice, replayed by something with nothing to do with delivery.
    #[tokio::test]
    async fn only_a_fault_about_a_message_touches_the_delivery_queue() {
        assert!(is_about_a_delivery(UNDELIVERED));
        assert!(is_about_a_delivery(AGENT_GONE));

        let mut it = lead_with_a_worker().await;
        it.fleet
            .db
            .queue_delivery(&it.lead, None, "the child's report")
            .await
            .unwrap();
        it.fleet.drain_deliveries(&it.lead).await;
        assert_eq!(it.turns_sent().len(), 1);

        // Every other code a worker names a session for. None of them says
        // anything about a message, and none may put one back: the lead is
        // still reading the one it was given, and a row back on the queue is a
        // row it will be handed a second time.
        for code in [
            "TerminalUnavailable",
            "Internal",
            "MalformedFrame",
            "SetupFailed",
        ] {
            assert!(
                !is_about_a_delivery(code),
                "{code} is not a message that failed to arrive"
            );
            it.fleet.delivery_failed(&it.lead, code).await;
            assert!(
                it.waiting().await.is_empty(),
                "{code} replayed a child's report the lead had already read"
            );
        }

        // And the hold is still there, waiting for something that is about it.
        it.fleet.delivery_failed(&it.lead, UNDELIVERED).await;
        assert_eq!(it.waiting().await, ["the child's report"]);
    }

    /// A host dropping puts back what was on its way there, and only that.
    ///
    /// The connection going takes every frame queued to it and says nothing
    /// about any of them, so no `ToServer::Error` is coming for a delivery
    /// that was on it. A lead on a machine that is still up is untouched: it
    /// is still going to hear about its own.
    #[tokio::test]
    async fn a_host_dropping_puts_back_what_was_on_its_way_to_it() {
        let mut it = lead_with_a_worker().await;
        let (elsewhere, other_host) = it.and_another_host().await;

        for (lead, body) in [
            (&it.lead, "on the host that drops"),
            (&elsewhere, "on the other one"),
        ] {
            it.fleet.db.queue_delivery(lead, None, body).await.unwrap();
        }
        it.fleet.drain_deliveries(&it.lead).await;
        // The second lead's host has no worker channel, so its own send fails
        // and `drain_deliveries` re-queues it the old way. Held by hand
        // instead, which is the state this is about.
        it.fleet.delivering.write().await.insert(
            elsewhere.to_string(),
            Held {
                host: other_host,
                body: "on the other one".to_string(),
            },
        );
        assert_eq!(it.turns_sent().len(), 1);

        it.fleet.host_dropped(&it.host).await;

        assert_eq!(
            it.waiting().await,
            ["on the host that drops"],
            "what was in flight to the host that went has to come back"
        );
        assert!(
            it.fleet
                .delivering
                .read()
                .await
                .contains_key(elsewhere.as_str()),
            "and a lead on a machine that is still up keeps waiting for its own"
        );
    }

    /// An agent exiting puts back what it was handed on the way out.
    #[tokio::test]
    async fn an_agent_exiting_puts_back_what_it_was_never_going_to_read() {
        let mut it = lead_with_a_worker().await;

        it.fleet
            .db
            .queue_delivery(&it.lead, None, "the child's report")
            .await
            .unwrap();
        it.fleet.drain_deliveries(&it.lead).await;
        assert_eq!(it.turns_sent().len(), 1);

        it.fleet.agent_closed(&it.lead).await;

        assert_eq!(
            it.waiting().await,
            ["the child's report"],
            "a process that has gone did not read it"
        );
        assert!(
            it.fleet.delivering.read().await.is_empty(),
            "and nothing is left held for a session that has stopped"
        );
    }

    /// And one the lead has read is not sent to it twice.
    ///
    /// A line out of the lead is the proof. A delivery only goes out while a
    /// lead is between turns, so an idle agent that has started talking is one
    /// that has read what it was given — and a later failure, about some other
    /// message, must not put this one back.
    #[tokio::test]
    async fn a_hand_back_the_lead_has_read_is_not_held_again() {
        let mut it = lead_with_a_worker().await;

        it.fleet
            .db
            .queue_delivery(&it.lead, None, "the child's report")
            .await
            .unwrap();
        it.fleet.drain_deliveries(&it.lead).await;
        assert_eq!(it.turns_sent().len(), 1);

        it.fleet.delivery_arrived(&it.lead).await;
        it.fleet.delivery_failed(&it.lead, UNDELIVERED).await;

        assert!(
            it.waiting().await.is_empty(),
            "a result the lead has already read must not be delivered a second time"
        );
    }

    /// A message that did not arrive is said, not held against the session.
    ///
    /// The whole of the complaint: one undelivered frame took a session to
    /// `Failed` and drew "The agent is not running" over an agent that was
    /// running, with a button offering to restart something that never
    /// stopped. It is recorded as a thing that happened to the session now —
    /// `write_event` applies only a `StatusChanged` to the session row — and
    /// the session is left exactly as it was.
    #[tokio::test]
    async fn a_message_that_did_not_arrive_does_not_fail_the_session() {
        let it = lead_with_a_worker().await;
        let before = it.fleet.db.session_status(&it.lead).await.unwrap();

        trouble(
            &it.fleet.db,
            &it.fleet.events,
            &it.lead,
            UNDELIVERED,
            "a turn did not reach the agent within 30s. Its tmux session is still running on \
             this host, so the agent has not gone — this message did not land",
        )
        .await;

        assert_eq!(
            it.fleet.db.session_status(&it.lead).await.unwrap(),
            before,
            "an undelivered message is not a verdict on the session"
        );

        let told = it.fleet.db.events_since(0).await.unwrap();
        let said = told
            .iter()
            .find_map(|e| match &e.kind {
                EventKind::Failed { code, message } if code == UNDELIVERED => Some(message.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("it has to be written down somewhere: {told:?}"));
        assert!(said.contains("still running"), "{said}");
        assert!(
            !said.contains('/'),
            "a kept row must not carry the host's filesystem: {said}"
        );

        // The other code is still a verdict, because by the time the worker
        // sends it, it has asked tmux and the agent is gone.
        announce_status(
            &it.fleet.db,
            &it.fleet.events,
            &it.lead,
            SessionStatus::Failed,
            Some(&note_for(AGENT_GONE, "no agent is listening")),
        )
        .await;
        assert_eq!(
            it.fleet.db.session_status(&it.lead).await.unwrap(),
            Some(SessionStatus::Failed)
        );
    }

    /// An install that can't even be sent must not leave the request behind.
    ///
    /// Every one of these holds a `oneshot` and a host id until something
    /// removes it, and nothing else would: the answer that would have cleared
    /// it is never coming. A button somebody presses while a host is down is
    /// exactly the case that would leak, and it is the case they press twice.
    #[tokio::test]
    async fn an_install_that_cannot_be_sent_is_not_left_waiting() {
        let (fleet, host) = fleet().await;

        let failed = fleet
            .install_agent(&host, ft_core::Agent::Codex, None)
            .await;

        assert!(failed.is_err(), "a host with no worker cannot install");
        assert!(
            fleet.probes.read().await.is_empty(),
            "the request outlived the send that failed"
        );
    }

    #[test]
    fn waiting_grows_and_then_stops_growing() {
        let plain = |n| backoff(n, None);

        assert_eq!(plain(0), std::time::Duration::ZERO, "the first try is now");
        assert!(
            plain(1) < plain(3),
            "a host that keeps failing is asked less"
        );
        assert!(
            plain(20) <= RETRY_CAP + RETRY_CAP / 5,
            "a machine that comes back should be noticed within about a minute"
        );
    }

    /// A key nobody accepted is not going to start being accepted a second
    /// later, and each attempt is a process.
    #[test]
    fn a_failure_needing_a_human_is_asked_about_less_often() {
        let soon = backoff(1, None);
        let later = backoff(1, Some(ft_core::Cause::AuthRefused));
        assert!(later > soon, "{later:?} should be longer than {soon:?}");
        assert!(later >= RETRY_FLOOR_HUMAN);
    }

    /// Every host fails at the same moment when a laptop sleeps. Without a
    /// spread they then retry in lockstep for as long as they are down.
    #[test]
    fn waiting_is_not_identical_every_time() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..50 {
            seen.insert(backoff(6, None).as_nanos());
            std::thread::sleep(std::time::Duration::from_micros(50));
        }
        assert!(seen.len() > 1, "every wait was exactly the same length");
    }

    /// The point of the supervisor: a host that didn't answer is still ours,
    /// and something is still trying. That is what the interface reads to tell
    /// "on its way back" from "nobody is looking".
    #[tokio::test]
    async fn a_host_that_never_answers_is_still_being_tried() {
        let (fleet, host) = fleet().await;

        fleet.supervise(host.clone(), Arc::new(Never)).await;

        assert!(fleet.is_supervised(&host).await);
        assert!(!fleet.is_connected(&host).await);

        let said = fleet.db.host_by_id(&host).await.unwrap().unwrap();
        assert_eq!(said.state, ft_core::HostState::Unreachable);
        assert!(said.diagnosis.is_some(), "it should have said why");

        fleet.stop_supervising(&host).await;
        assert!(!fleet.is_supervised(&host).await);
    }

    /// Two supervisors on one host would be two connections racing to register
    /// in the same slot, and only one of them would be reachable.
    #[tokio::test]
    async fn supervising_twice_is_supervising_once() {
        let (fleet, host) = fleet().await;

        fleet.supervise(host.clone(), Arc::new(Never)).await;
        fleet.supervise(host.clone(), Arc::new(Never)).await;

        assert_eq!(fleet.supervised.read().await.len(), 1);
        fleet.stop_supervising(&host).await;
    }

    /// Waiting for a host nobody is trying to reach would be waiting forever
    /// for a promise that was never made.
    #[tokio::test]
    async fn nothing_waits_on_a_host_that_is_not_being_tried() {
        let (fleet, host) = fleet().await;

        let began = std::time::Instant::now();
        let came_back = fleet
            .wait_until_connected(&host, std::time::Duration::from_secs(30))
            .await;

        assert!(!came_back);
        assert!(
            began.elapsed() < std::time::Duration::from_secs(1),
            "it should not have waited out the whole grace period"
        );
    }

    /// **A fleet keyed to an organisation takes its vault with it.**
    ///
    /// `as_org` used to move only `db` (`..self.clone()`), and the comment
    /// above it said so deliberately. It is not a tidiness point: the fleet's
    /// vault is what `describe` reads a session's agent credential through
    /// and what `api::accounts::rotated` re-seals a rotated one into, both on
    /// the supervised connection path. A handle keyed to one organisation
    /// holding a vault scoped to another is two answers to one question.
    ///
    /// Asserted on both halves at once, because either alone passes over the
    /// bug: the database handle always moved.
    #[tokio::test]
    async fn a_fleet_keyed_to_an_organisation_takes_its_vault_with_it() {
        let (db, _owner) = Db::open_for_test_owned().await.unwrap();
        let vault = Arc::new(crate::vault::Vault::new(
            db.pool().clone(),
            crate::vault::crypto::RootKey::generate(),
        ));
        let here = crate::org::Org::resolved(db.org().await.unwrap());
        let fleet = Fleet::new(db).holding(vault, here.clone());

        let next_door = crate::org::Org::resolved("o_next_door");
        let theirs = fleet.as_org(&next_door);

        assert_eq!(
            theirs.db().org().await.unwrap(),
            next_door.as_str(),
            "the database handle did not move, which was never the broken half"
        );
        assert_eq!(
            theirs.vault.as_ref().expect("a fleet given a vault").org(),
            &next_door,
            "the fleet is keyed next door and still reads credentials out of \
             the installation's vault"
        );

        // And the one it came from is untouched, so this is a view and not a
        // mutation of the fleet every other organisation is using.
        assert_eq!(fleet.vault.as_ref().unwrap().org(), &here);
    }

    /// A fleet that was never given a vault has none to re-key.
    ///
    /// The `None` arm of the above, which is every `Fleet::new` in this file
    /// and a control plane still being built.
    #[tokio::test]
    async fn a_fleet_with_no_vault_keys_without_one() {
        let (fleet, _host) = fleet().await;
        assert!(fleet
            .as_org(&crate::org::Org::resolved("o_next_door"))
            .vault
            .is_none());
    }

    /// **A machine with no row is not supervised.**
    ///
    /// `supervise` resolves which organisation to act in from the machine's
    /// own row, so a machine that has none has no organisation its writes
    /// could land in. Supervising it anyway would mean a connection whose
    /// every write is swallowed — which is the defect this resolution was
    /// added to end, arrived at from the other direction.
    ///
    /// Asserted rather than left implicit because it is a behaviour change:
    /// before, any `HostId` could be supervised.
    #[tokio::test]
    async fn a_machine_with_no_row_is_not_supervised() {
        let (fleet, _host) = fleet().await;
        let ghost = HostId::from_stored("h_never_existed".to_string());

        fleet.supervise(ghost.clone(), Arc::new(Never)).await;

        assert!(
            !fleet.is_supervised(&ghost).await,
            "a machine with no row is being dialled, and every write that \
             connection makes has nothing to land on"
        );
    }

    #[tokio::test]
    async fn a_host_nobody_supervises_cannot_be_asked_to_try_now() {
        let (fleet, host) = fleet().await;
        assert!(!fleet.try_now(&host).await);

        fleet.supervise(host.clone(), Arc::new(Never)).await;
        assert!(fleet.try_now(&host).await);
        fleet.stop_supervising(&host).await;
    }

    #[tokio::test]
    async fn an_acp_permission_survives_a_control_plane_restart() {
        use serde_json::json;
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let host = db.ensure_test_host("fire-01", &owner).await.unwrap();
        let session = SessionId::new();
        db.insert_session(
            &session,
            &host.id,
            &owner,
            None,
            "Cursor permission",
            "",
            None,
            None,
            "CursorAgent",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(false, false),
            None,
        )
        .await
        .unwrap();
        let records = [
            json!({"acp":"Started", "epoch":"original"}),
            json!({"acp":"Ready", "session":"provider-session"}),
            json!({"acp":"Sent", "message":{"jsonrpc":"2.0", "id":4, "method":"session/prompt", "params":{"prompt":[{"type":"text","text":"write a test file"}]}}}),
            json!({"acp":"Received", "replay":false, "message":{"jsonrpc":"2.0", "id":0, "method":"session/request_permission", "params":{"sessionId":"provider-session","toolCall":{"title":"printf proof"},"options":[{"kind":"allow_once","optionId":"allow-once"}]}}}),
        ];
        for (i, record) in records.iter().enumerate() {
            db.record_agent_line(&session, (i + 1) as i64, &record.to_string())
                .await
                .unwrap();
        }
        db.record_local_event(
            &session,
            &EventKind::StatusChanged {
                status: SessionStatus::NeedsYou,
                note: None,
            },
            chrono::Utc::now(),
        )
        .await
        .unwrap();
        let restarted = Fleet::new(db.clone());
        assert!(
            restarted
                .asked(&session)
                .await
                .iter()
                .any(|q| matches!(q, AgentSpeech::Asks { req, .. } if req == "original:0")),
            "the original permission must remain answerable after restart"
        );

        restarted.agent_closed(&session).await;
        let after_exit = Fleet::new(db.clone());
        assert!(after_exit.asked(&session).await.is_empty(), "a real process exit must invalidate historical permissions across another server restart");
        db.record_local_event(
            &session,
            &EventKind::StatusChanged {
                status: SessionStatus::NeedsYou,
                note: None,
            },
            chrono::Utc::now(),
        )
        .await
        .unwrap();

        db.record_agent_line(&session, 5, &json!({"acp":"Sent", "message":{"jsonrpc":"2.0","id":0,"result":{"outcome":{"outcome":"selected","optionId":"allow-once"}}}}).to_string()).await.unwrap();
        let after_decision = Fleet::new(db);
        assert!(
            after_decision.asked(&session).await.is_empty(),
            "replay must not resurrect an answered permission"
        );
    }

    /// The same rule for a question, which arrives the other way round.
    ///
    /// A permission is answered through `answer`, which forgets it. A question
    /// can also be settled without anybody here being told: the agent cancels
    /// the call when somebody types instead of choosing, and the only record
    /// is the `tool_result` in its own transcript. So the line reader has to
    /// read that result as a resolution, exactly as it reads an ACP response —
    /// otherwise a question that was settled an hour ago is handed to the next
    /// browser that attaches as one still waiting, and the card it draws
    /// cannot be answered or dismissed.
    #[tokio::test]
    async fn a_settled_question_is_never_handed_back_as_one_still_waiting() {
        use serde_json::json;
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let host = db.ensure_test_host("fire-01", &owner).await.unwrap();
        let session = SessionId::new();
        db.insert_session(
            &session,
            &host.id,
            &owner,
            None,
            "A question and an answer",
            "",
            None,
            None,
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(false, false),
            None,
        )
        .await
        .unwrap();

        let ask = |id: &str, text: &str| {
            json!({"type":"assistant","uuid":id,"message":{"id":id,"content":[
                {"type":"tool_use","id":id,"name":"AskUserQuestion","input":{"questions":[
                    {"question":text,"header":"Pick","options":[
                        {"label":"yes","description":""},{"label":"no","description":""}]}]}}]}})
            .to_string()
        };
        let lines = [
            json!({"type":"user","uuid":"u1","message":{"role":"user","content":[{"type":"text","text":"go"}]}}).to_string(),
            ask("toolu_first", "Which environment?"),
            json!({"type":"user","uuid":"u2","message":{"content":[
                {"tool_use_id":"toolu_first","type":"tool_result","content":"staging","is_error":false}]}}).to_string(),
            ask("toolu_second", "Which region?"),
        ];
        for (at, line) in lines.iter().enumerate() {
            db.record_agent_line(&session, at as i64 + 1, line)
                .await
                .unwrap();
        }
        db.record_local_event(
            &session,
            &EventKind::StatusChanged {
                status: SessionStatus::NeedsYou,
                note: None,
            },
            chrono::Utc::now(),
        )
        .await
        .unwrap();

        // The rebuild a restarted control plane does, which is also what the
        // first browser to attach after one triggers.
        let restarted = Fleet::new(db.clone());
        let waiting = restarted.asked(&session).await;
        assert!(
            waiting
                .iter()
                .any(|q| matches!(q, AgentSpeech::Asks { req, .. } if req == "toolu_second")),
            "the question nobody has answered is still waiting"
        );
        assert!(
            !waiting
                .iter()
                .any(|q| matches!(q, AgentSpeech::Asks { req, .. } if req == "toolu_first")),
            "a question its own transcript shows as settled must not come back"
        );

        // And live: the result line is what retires it, without anybody
        // having gone through `answer`.
        let live = Fleet::new(db.clone());
        live.ensure_reader(&session).await;
        let resolved = {
            let mut readers = live.progress.write().await;
            let progress = readers.get_mut(session.as_str()).unwrap();
            progress
                .read(
                    &json!({"type":"user","uuid":"u3","message":{"content":[
                        {"tool_use_id":"toolu_second","type":"tool_result","content":"eu","is_error":false}]}})
                    .to_string(),
                )
                .resolved
        };
        assert_eq!(
            resolved,
            vec!["toolu_second".to_string()],
            "the tool result for a question is what says it is over"
        );
    }

    /// The other half of the issue: a choice that only the reader knew about.
    ///
    /// Codex is not told when to ask — it is given the answer as a parameter on
    /// every turn, and Firetower holds it in the object reading that session's
    /// lines. That object is thrown away when the agent process ends, and an
    /// agent ends often: an upgrade recreates every container, typing into a
    /// session whose agent has gone restarts it, an account switch relaunches
    /// it. What came back opened a new conversation on `on-request` and asked
    /// about everything again, while the picker still said "Never ask".
    #[tokio::test]
    async fn what_somebody_chose_outlives_the_agent_they_chose_it_for() {
        use ft_core::controls::ControlKind as K;

        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();
        let session = SessionId::new();
        db.insert_session(
            &session,
            &host.id,
            &owner,
            None,
            "A Codex session",
            "go",
            None,
            None,
            "Codex",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(false, false),
            None,
        )
        .await
        .unwrap();
        let fleet = Fleet::new(db);

        // Nothing goes to the host: there is no request that changes a thread's
        // settings, so this is remembered for the next turn.
        fleet
            .choose(&host.id, &session, K::Mode, "never")
            .await
            .unwrap();
        fleet
            .choose(&host.id, &session, K::Sandbox, "workspace")
            .await
            .unwrap();

        // The agent ends. Its reader goes with it — see `AgentClosed`.
        fleet.progress.write().await.remove(session.as_str());

        // And the next line from whatever replaced it builds a new one.
        fleet.ensure_reader(&session).await;
        let current = |controls: &[ft_core::controls::Control], kind| {
            controls
                .iter()
                .find(|c| c.kind == kind)
                .and_then(|c| c.current.clone())
        };
        let controls = fleet.controls(&session).await;
        assert_eq!(current(&controls, K::Mode).as_deref(), Some("never"));
        assert_eq!(current(&controls, K::Sandbox).as_deref(), Some("workspace"));

        // Not just shown — carried. The new conversation opened on whatever
        // `thread/start` says, and this is what puts it right.
        let mut readers = fleet.progress.write().await;
        let progress = readers.get_mut(session.as_str()).unwrap();
        progress.read(
            r#"{"id":2,"result":{"thread":{"id":"th_new"},"model":"gpt-5.6-sol","approvalPolicy":"on-request"}}"#,
        );
        let turn = progress.turn("ok, you can continue", &[]).unwrap();
        assert_eq!(turn["params"]["approvalPolicy"], "never");
        assert_eq!(turn["params"]["sandboxPolicy"]["networkAccess"], false);
    }
}

#[cfg(test)]
mod supervisor_tests {
    use super::*;
    use crate::db::Db;
    use crate::transport::Connection;

    /// A worker that answers, and keeps the connection open afterwards.
    struct Alive {
        once: std::sync::Mutex<Option<Connection>>,
    }

    impl Alive {
        fn new() -> Arc<Self> {
            let (ours, theirs) = tokio::io::duplex(4096);

            tokio::spawn(async move {
                let (r, w) = tokio::io::split(theirs);
                let mut codec = Codec::new(r, w);
                while let Ok(frame) = codec.read::<ToWorker>().await {
                    let answer = match frame {
                        ToWorker::Hello { .. } => Some(ToServer::Hello {
                            protocol: PROTOCOL_VERSION,
                            worker_version: "0.1.0".to_string(),
                            arch: "test".to_string(),
                            cpus: 1,
                            memory_mb: 0,
                            docker: ft_core::DockerState::default(),
                        }),
                        ToWorker::Ping => Some(ToServer::Pong),
                        _ => None,
                    };
                    if let Some(answer) = answer {
                        if codec.write(&answer).await.is_err() {
                            break;
                        }
                    }
                }
            });

            let (r, w) = tokio::io::split(ours);
            Arc::new(Self {
                once: std::sync::Mutex::new(Some(Connection::piped(Box::new(r), Box::new(w)))),
            })
        }
    }

    #[async_trait::async_trait]
    impl Transport for Alive {
        fn describe(&self) -> String {
            "a worker that answers".to_string()
        }
        async fn connect(&self) -> Result<Connection> {
            self.once
                .lock()
                .unwrap()
                .take()
                .context("this fake worker can only be connected to once")
        }
    }

    /// A worker that opens tunnels late, and says what it was told afterwards.
    ///
    /// The lateness is the point: the control plane gives up at twenty seconds
    /// and the answer arrives after that, which is exactly the race a page
    /// full of assets loses in bulk.
    struct SlowToOpen {
        once: std::sync::Mutex<Option<Connection>>,
        heard: mpsc::UnboundedSender<ToWorker>,
    }

    impl SlowToOpen {
        fn new(after: std::time::Duration) -> (Arc<Self>, mpsc::UnboundedReceiver<ToWorker>) {
            let (ours, theirs) = tokio::io::duplex(4096);
            let (heard, said) = mpsc::unbounded_channel();

            let telling = heard.clone();
            tokio::spawn(async move {
                let (r, w) = tokio::io::split(theirs);
                let (mut reader, writer) = Codec::new(r, w).split();
                let writer = Arc::new(tokio::sync::Mutex::new(writer));
                while let Ok(frame) = reader.read::<ToWorker>().await {
                    let _ = telling.send(frame.clone());
                    match frame {
                        ToWorker::Hello { .. } => {
                            let _ = writer
                                .lock()
                                .await
                                .write(&ToServer::Hello {
                                    protocol: PROTOCOL_VERSION,
                                    worker_version: "0.1.0".to_string(),
                                    arch: "test".to_string(),
                                    cpus: 1,
                                    memory_mb: 0,
                                    docker: ft_core::DockerState::default(),
                                })
                                .await;
                        }
                        ToWorker::Ping => {
                            let _ = writer.lock().await.write(&ToServer::Pong).await;
                        }
                        // Answered late, and successfully: as far as this
                        // worker is concerned it now holds an open socket.
                        ToWorker::TunnelOpen { tunnel, .. } => {
                            let writer = writer.clone();
                            tokio::spawn(async move {
                                tokio::time::sleep(after).await;
                                let _ = writer
                                    .lock()
                                    .await
                                    .write(&ToServer::TunnelOpened {
                                        tunnel,
                                        result: Ok(()),
                                    })
                                    .await;
                            });
                        }
                        _ => {}
                    }
                }
            });

            let (r, w) = tokio::io::split(ours);
            (
                Arc::new(Self {
                    once: std::sync::Mutex::new(Some(Connection::piped(Box::new(r), Box::new(w)))),
                    heard,
                }),
                said,
            )
        }
    }

    #[async_trait::async_trait]
    impl Transport for SlowToOpen {
        fn describe(&self) -> String {
            "a worker that opens tunnels late".to_string()
        }
        async fn connect(&self) -> Result<Connection> {
            let _ = &self.heard;
            self.once
                .lock()
                .unwrap()
                .take()
                .context("this fake worker can only be connected to once")
        }
    }

    /// A tunnel nobody is waiting for any more has to be closed on the worker.
    ///
    /// Only this end knows the request went away. The worker went on to open a
    /// socket to the dev server and to start a reader task, a writer task and a
    /// window for it — and would hold all of that for the life of the
    /// connection. One preview page load times out in bulk, so these
    /// accumulated in the dozens.
    #[tokio::test]
    async fn a_tunnel_nobody_waited_for_is_closed_on_the_worker() {
        let (db, _owner) = Db::open_for_test_owned().await.unwrap();
        let host = db
            .ensure_test_host("fire-01", _owner.as_str())
            .await
            .unwrap();
        let fleet = Fleet::new(db);

        let (worker, mut said) = SlowToOpen::new(std::time::Duration::from_millis(300));
        fleet.supervise(host.id.clone(), worker).await;
        assert!(
            fleet
                .wait_until_connected(&host.id, std::time::Duration::from_secs(5))
                .await
        );

        // Ask, then stop waiting — which is what a browser navigating away
        // does, and what the twenty-second timeout does more slowly.
        let session = SessionId::new();
        let asking = {
            let fleet = fleet.clone();
            let host = host.id.clone();
            let session = session.clone();
            tokio::spawn(async move { fleet.open_tunnel(&host, &session, 3000).await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        asking.abort();

        let closed = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while let Some(frame) = said.recv().await {
                if matches!(frame, ToWorker::TunnelClose { .. }) {
                    return true;
                }
            }
            false
        })
        .await;

        fleet.stop_supervising(&host.id).await;

        assert_eq!(
            closed.ok(),
            Some(true),
            "a tunnel the control plane stopped waiting for must be closed on the worker"
        );
    }

    /// A worker that answers one probe with the wrong kind of frame.
    ///
    /// `ProbeAgents` comes back as an `ActionDone`, which is registered as
    /// `Waiting::Agents` and answered by the arm for `Waiting::Action` — so it
    /// falls to the arm that puts the entry back. Everything else it answers
    /// normally, which is what lets a test see whether the reader survived.
    struct Muddled {
        once: std::sync::Mutex<Option<Connection>>,
    }

    impl Muddled {
        fn new() -> Arc<Self> {
            let (ours, theirs) = tokio::io::duplex(4096);

            tokio::spawn(async move {
                let (r, w) = tokio::io::split(theirs);
                let mut codec = Codec::new(r, w);
                while let Ok(frame) = codec.read::<ToWorker>().await {
                    let answer = match frame {
                        ToWorker::Hello { .. } => Some(ToServer::Hello {
                            protocol: PROTOCOL_VERSION,
                            worker_version: "0.1.0".to_string(),
                            arch: "test".to_string(),
                            cpus: 1,
                            memory_mb: 0,
                            docker: ft_core::DockerState::default(),
                        }),
                        ToWorker::Ping => Some(ToServer::Pong),
                        // The wrong shape, on purpose.
                        ToWorker::ProbeAgents { req } => Some(ToServer::ActionDone {
                            req,
                            result: Ok("not what was asked for".to_string()),
                        }),
                        ToWorker::Summarize { req, .. } => Some(ToServer::Summarized {
                            req,
                            summaries: Vec::new(),
                        }),
                        _ => None,
                    };
                    if let Some(answer) = answer {
                        if codec.write(&answer).await.is_err() {
                            break;
                        }
                    }
                }
            });

            let (r, w) = tokio::io::split(ours);
            Arc::new(Self {
                once: std::sync::Mutex::new(Some(Connection::piped(Box::new(r), Box::new(w)))),
            })
        }
    }

    #[async_trait::async_trait]
    impl Transport for Muddled {
        fn describe(&self) -> String {
            "a worker that answers the wrong way round".to_string()
        }
        async fn connect(&self) -> Result<Connection> {
            self.once
                .lock()
                .unwrap()
                .take()
                .context("this fake worker can only be connected to once")
        }
    }

    /// One misdirected answer must not take the host down with it.
    ///
    /// The arms that answer a probe used to re-take the lock they were already
    /// holding, so an answer arriving for a probe of another kind wedged the
    /// reader for that host: no frames, no heartbeat, every session on the
    /// machine dark until the connection was torn down. Nothing reaches that
    /// branch in normal operation, which is exactly why it sat there.
    #[tokio::test]
    async fn an_answer_of_the_wrong_kind_does_not_wedge_the_reader() {
        let (db, _owner) = Db::open_for_test_owned().await.unwrap();
        let host = db
            .ensure_test_host("fire-01", _owner.as_str())
            .await
            .unwrap();
        let fleet = Fleet::new(db);

        fleet.supervise(host.id.clone(), Muddled::new()).await;
        assert!(
            fleet
                .wait_until_connected(&host.id, std::time::Duration::from_secs(5))
                .await
        );

        // Waits out its own timeout either way, so it is left running rather
        // than awaited — what matters is what happens to everything after it.
        let asking = {
            let fleet = fleet.clone();
            let host = host.id.clone();
            tokio::spawn(async move { fleet.probe_agents(&host).await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;

        let after = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            fleet.summarize(&host.id, &SessionId::new()),
        )
        .await;

        asking.abort();
        fleet.stop_supervising(&host.id).await;

        assert!(
            after.is_ok(),
            "the reader must still be answering after a misdirected frame"
        );
    }

    /// Serving a connection happens inside `connect`, so it only returns when
    /// the connection *ends*. Waiting for that to learn whether a host answered
    /// means waiting for it to stop answering — which held up start-up at the
    /// first host that worked, and left everything after it unsupervised.
    #[tokio::test]
    async fn supervising_returns_while_the_host_is_still_connected() {
        let (db, _owner) = Db::open_for_test_owned().await.unwrap();
        let host = db
            .ensure_test_host("fire-01", _owner.as_str())
            .await
            .unwrap();
        let fleet = Fleet::new(db);

        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            fleet.supervise(host.id.clone(), Alive::new()),
        )
        .await
        .expect("it must not wait for the connection to end");

        assert!(
            fleet.is_connected(&host.id).await,
            "it should have come back with the host connected, not disconnected"
        );

        fleet.stop_supervising(&host.id).await;
    }
}
