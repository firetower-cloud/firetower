//! What an agent said and did, as values rather than as a screen.
//!
//! [`EventKind`](crate::EventKind) describes a *session*: it was created, a step
//! started, the status changed. This describes the *conversation* inside one —
//! the messages, the tool calls, the questions that stopped it. Firetower needs
//! both, and they answer different questions: one is "what is this session
//! doing", the other is "what is the agent saying".
//!
//! Everything here is provider-neutral on purpose. Claude Code, Codex and the
//! rest each speak their own protocol, and exactly one place — the normaliser —
//! knows which. Past that boundary a tool call is a tool call.
//!
//! ## Identifiers are derived, never minted
//!
//! Unlike [`SessionId`](crate::SessionId) and friends, nothing here calls
//! `new()`. Every id is a pure function of the bytes the agent produced: a tool
//! item is keyed by the agent's own tool-use id, a block of prose by its message
//! id and index. That is what makes normalising the same log twice produce the
//! same events twice — which is the whole reason the raw log is what Firetower
//! keeps. Get a mapping wrong, fix it, and re-derive history rather than living
//! with it.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// A newtype over a string that came out of an agent's own output.
///
/// Deliberately without a `new()`: see the note about derived identifiers above.
macro_rules! derived_id {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(
            Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
        )]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// Wrap something the agent said, or something derived from it.
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

derived_id!(
    TurnId,
    "One exchange: a prompt in, and everything that happened before the agent stopped."
);
derived_id!(
    ItemId,
    "One thing in the transcript — a message, a thought, a tool call."
);
derived_id!(
    RequestId,
    "One thing the agent is blocked on and needs an answer to."
);
derived_id!(
    TaskId,
    "One subagent run, from the moment it was spawned to its report."
);

/// What kind of thing an item is, which is what decides how it is drawn.
///
/// The list is short on purpose. It is not a catalogue of every tool an agent
/// might have — that changes weekly and is not knowable — but of the shapes
/// Firetower can draw usefully. Anything that doesn't fit is [`Unknown`], which
/// still renders: name, input, output. A wrong guess costs a nicer card, never
/// the event itself.
///
/// [`Unknown`]: ItemKind::Unknown
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum ItemKind {
    /// Prose from the agent.
    AssistantMessage,
    /// Prose from the agent that it does not consider part of its answer.
    Reasoning,
    /// What somebody typed.
    UserMessage,
    /// A shell command.
    CommandExecution,
    /// Something that writes to the workspace.
    FileChange,
    /// Something that only reads.
    FileRead,
    /// A tool from a connected MCP server.
    McpToolCall,
    /// Searching or fetching the web.
    WebSearch,
    /// Handing work to a subagent.
    SubagentCall,
    /// Asking the person a question with options, and what they answered.
    ///
    /// Its own kind because it is the one tool call whose interesting half is
    /// the *result*: what the agent asked matters far less than what somebody
    /// told it, and a generic card puts that inside a fold.
    Question,
    /// The agent reaching for a skill — loading its instructions, rather than
    /// doing anything to the workspace.
    ///
    /// Its own kind because it is the one call in a turn that is not work: a
    /// Grep or an Edit is something that happened to the repository, and this
    /// is the agent deciding *how* to do the rest. It is also the only
    /// evidence that a skill somebody is paying context for is earning it.
    SkillUse,
    /// A tool we have no shape for. Draws generically, on purpose.
    Unknown,
}

/// How an item ended, when it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum ItemStatus {
    Completed,
    Failed,
    /// The person said no.
    Declined,
}

/// Which stream a piece of text belongs to.
///
/// Separate from [`ItemKind`] because one item can carry more than one: a
/// command has both its own text and its output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum StreamKind {
    AssistantText,
    /// What somebody typed, echoed back by the agent.
    ///
    /// Its own kind rather than sharing the assistant's, which it did until
    /// something read the stream to find the last thing the agent said and got
    /// the prompt as well.
    UserText,
    Reasoning,
    /// What a tool printed.
    ToolOutput,
    /// The arguments to a tool call, which arrive a fragment at a time.
    ToolInput,
}

/// What an agent is asking permission for.
///
/// Coarser than the tool that triggered it, because the question a person is
/// being asked is "may this run", not "which of forty tools is this".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum RequestKind {
    CommandExecution,
    FileRead,
    FileChange,
    /// A tool we have no shape for. The card shows its raw input.
    Tool,
}

/// How a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum TurnStatus {
    Completed,
    Failed,
    /// Somebody stopped it.
    Interrupted,
}

/// What the person decided, when they were asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "decision")]
pub enum Decision {
    Allow,
    /// Allow, and stop asking about calls like this one.
    AllowAlways,
    Deny {
        /// Shown to the agent, which reads it and often tries something else.
        /// That is the point of asking for one.
        reason: Option<String>,
    },
    /// The answers to a question the agent asked.
    ///
    /// Not an allow with extra: a question is answered, not permitted, and
    /// letting it through without the answers gives the agent a tool result
    /// saying nothing. Keyed by the question's own text, valued by the label
    /// of the option chosen — the agent matches on both, so neither may be
    /// paraphrased on the way back.
    Answered {
        answers: serde_json::Value,
    },
}

/// What a turn cost, and how much room is left.
///
/// Not `Eq`, because the cost is a float. Comparing two of these for equality
/// is a test convenience, not something to build on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Absent when the agent does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<u64>,
    /// What was written into the cache on this turn, and billed as such.
    ///
    /// Reported apart from what was read because they cost different amounts
    /// and mean different things: reading is the session being cheap, writing
    /// is it having said something new and large.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_tokens: Option<u64>,
    /// The two kinds of cache write, which are not the same price.
    ///
    /// A one-hour entry costs roughly twice what an input token does and a
    /// five-minute one roughly a quarter more, so the split is most of what
    /// decides whether a turn was expensive. The agent reports it per *turn*
    /// and not per model, so anything stored at a finer grain than that is an
    /// apportionment rather than a measurement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_1h_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_5m_tokens: Option<u64>,
    /// Of the output, how much was reasoning rather than answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_tokens: Option<u64>,
    /// Everything the model had in front of it on the last request.
    ///
    /// Input plus both kinds of cache plus what it wrote. This is the number
    /// that matters to somebody deciding whether a session has room left —
    /// input alone reads as almost nothing once caching is working, which is
    /// exactly when it is least true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_used: Option<u64>,
    /// How much room the model has at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// The agent's own estimate, in dollars. Its arithmetic, not ours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// What each model did, when more than one was involved.
    ///
    /// A turn is rarely one model: something small names things and summarises
    /// alongside the one doing the work, and it is on the bill. Totals hide
    /// that; this does not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<ModelUsage>,
    /// How long the turn took, wall clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// How long before it said anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_token_ms: Option<u64>,
    /// Tools the person refused during the turn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub denied: Vec<String>,
}

/// One model's share of a turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelUsage {
    /// The canonical name where the agent gives one, so `claude-opus-5[1m]`
    /// and `claude-opus-5` are not two rows.
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
}

impl Usage {
    /// How full the context is, 0 to 1.
    ///
    /// `None` when the agent has not said how big the window is, which is
    /// better than guessing from a model name that changes.
    pub fn context_fullness(&self) -> Option<f32> {
        let (used, window) = (self.context_used?, self.context_window?);
        (window > 0).then(|| (used as f32 / window as f32).clamp(0.0, 1.0))
    }
}

/// One line of the agent's plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    pub step: String,
    pub status: PlanStepStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum PlanStepStatus {
    Pending,
    InProgress,
    Completed,
}

/// One choice offered by a question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    /// What the agent expects back. Answers are keyed by this, not by position.
    pub label: String,
    pub description: String,
}

/// Something the agent wants to know before it carries on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    /// The answer is keyed by this text, so it has to survive the round trip
    /// unchanged.
    pub question: String,
    /// A few words, for the top of the card.
    pub header: String,
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub multi_select: bool,
}

/// A slash command this session offers, as the agent reported it at startup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SlashCommand {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Which agent's output a raw frame came from.
///
/// Carried so that a frame kept for later is still interpretable later: the
/// bytes alone do not say whose they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum RawSource {
    ClaudeStreamJson,
    CodexAppServer,
    Acp,
}

/// Something an agent said or did.
///
/// The vocabulary the interface draws, and the only thing that crosses out of
/// the normaliser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
// Fields inside a variant are single words on purpose. Serde would happily
// rename them, but the schema derive does not follow `rename_all_fields`, so a
// two-word field ships as camelCase on the wire and snake_case in the contract
// — and the generated client then looks for something nothing sends. A struct
// is safe (`rename_all` there is honoured by both); a variant is not.
#[serde(tag = "type")]
pub enum TurnEvent {
    /// What this session can do, reported once when the agent starts.
    SessionConfigured {
        model: String,
        /// What the agent may do without asking, as it reported it.
        ///
        /// Read rather than remembered: it is restated at the start of every
        /// turn, so a control showing it is showing what is in force rather
        /// than what was last requested.
        mode: String,
        tools: Vec<String>,
        commands: Vec<SlashCommand>,
    },

    /// Who sent the turn this item belongs to, when it was not the session's
    /// owner.
    ///
    /// **Written by the control plane, never by an agent.** Every other
    /// variant here is something the normaliser read out of an agent's log;
    /// this one is Firetower saying something the log cannot, because the log
    /// records what the agent was sent and not who asked for it.
    ///
    /// Emitted beside the user message it describes rather than carried on it.
    /// A field on `ContentDelta` would have been tidier and would have touched
    /// every construction site of the most common event in the system; this is
    /// purely additive, and a client that predates it falls through its
    /// `default` case and draws the conversation exactly as it did before.
    ///
    /// Absent for the session owner. An unmarked turn is theirs, which is what
    /// makes every conversation written before multiplayer read correctly.
    SpokenBy {
        item: ItemId,
        /// The `dennis` in `u/dennis`. Stable; the name is not.
        slug: String,
        /// What to draw, and what initials come from.
        name: String,
    },

    /// Who answered a permission prompt.
    ///
    /// The sibling of [`SpokenBy`](TurnEvent::SpokenBy), and written by the
    /// control plane for the same reason: the agent's log records that its
    /// request was resolved and cannot record who resolved it.
    ///
    /// Keyed by `req`, which is the one identifier both ends hold — the
    /// browser sends it when it answers and the log carries it back on
    /// `RequestResolved`. Absent where nobody is recorded, which is every
    /// prompt answered before this existed.
    AnsweredBy {
        req: RequestId,
        slug: String,
        name: String,
    },

    TurnStarted {
        turn: TurnId,
    },
    TurnCompleted {
        turn: TurnId,
        status: TurnStatus,
        usage: Option<Usage>,
        /// Why it ended that way, when the agent said.
        ///
        /// A turn that failed used to arrive as a status and nothing else, so
        /// "Your workspace is out of credits. Add credits to continue." — a
        /// sentence the agent had already written, and the only one that would
        /// have explained the silence — was dropped on the floor and the
        /// session read as an agent that had stopped answering for no reason.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },

    ItemStarted {
        item: ItemId,
        kind: ItemKind,
        /// What the card is called before there is anything in it.
        title: Option<String>,
        /// Set when a subagent owns this item rather than the main thread.
        ///
        /// Without it a subagent's tool calls interleave into the transcript
        /// and read as though the main agent made them.
        task: Option<TaskId>,
    },
    /// Something about an open item changed — usually a tool's arguments
    /// arriving, which come a fragment at a time and are only worth showing
    /// once they parse.
    ItemUpdated {
        item: ItemId,
        data: serde_json::Value,
    },
    ItemCompleted {
        item: ItemId,
        status: ItemStatus,
    },
    ContentDelta {
        item: ItemId,
        stream: StreamKind,
        delta: String,
    },

    /// The agent is blocked and cannot continue without an answer.
    RequestOpened {
        req: RequestId,
        kind: RequestKind,
        /// The command, the path — whatever a person needs to decide.
        detail: String,
        /// The tool's full input, for a card that wants to show more.
        args: serde_json::Value,
    },
    RequestResolved {
        req: RequestId,
        /// What was decided, when whoever reports it knows.
        ///
        /// Codex says only that its request was answered — `serverRequest/
        /// resolved` carries the id and nothing else — so "answered, and it
        /// did not say how" has to be representable. It is the difference
        /// between a card that clears and one that sits on the screen for ever
        /// while somebody presses Allow again.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decision: Option<Decision>,
    },
    UserInputRequested {
        req: RequestId,
        questions: Vec<Question>,
    },
    UserInputResolved {
        req: RequestId,
        answers: serde_json::Value,
    },

    PlanUpdated {
        steps: Vec<PlanStep>,
    },

    /// What the account's own limits say.
    ///
    /// Arrives on its own schedule rather than with a turn: a window, whether
    /// we are inside it, and when it starts again. A proportion when the agent
    /// sends one, and nothing drawn from it when it does not — Claude Code
    /// says none, which is why this is optional rather than a number somebody
    /// has to trust.
    #[serde(rename_all = "camelCase")]
    Limited {
        /// `five_hour`, and whatever else turns up.
        window: String,
        /// `allowed`, and whatever else turns up.
        status: String,
        /// Unix seconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resets_at: Option<i64>,
        /// How much of the window is gone, when the agent says.
        ///
        /// Claude Code does not, which is why a bar was not worth drawing.
        /// Codex does, and a window is a far more useful thing to see as a
        /// proportion than as a word.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        used_percent: Option<f32>,
    },

    TaskStarted {
        task: TaskId,
        /// The tool call that spawned it, which is how its items find their way
        /// home.
        item: ItemId,
        description: String,
        agent: Option<String>,
        /// A shell the agent put in the background, rather than an agent of
        /// its own.
        ///
        /// Claude Code reports both through the same `task_started` line, and
        /// the difference is the difference between a task that will report
        /// and one that may not. A subagent is a bounded piece of work: it
        /// finishes, and says so. A backgrounded shell is a process — a dev
        /// server, a `tail -f`, a request to something that never answers —
        /// and it may outlive the session that started it.
        ///
        /// So nothing may *wait* on one. Reading a backgrounded shell as a
        /// subagent is what left a child session `Working` for ever with its
        /// work finished and written to disk, because the turn's end was held
        /// back for a `sleep` that nobody was ever going to see end. See
        /// `Progress::running` in `ft-server`.
        #[serde(default)]
        shell: bool,
    },
    TaskProgress {
        task: TaskId,
        detail: String,
    },
    TaskCompleted {
        task: TaskId,
        status: ItemStatus,
        summary: Option<String>,
    },

    /// A line we kept but could not name.
    ///
    /// Only for what nothing else matched — the complete raw log is already
    /// what Firetower stores, so repeating every mapped line here would double
    /// the volume to say nothing new. This is the marker for "an agent said
    /// something in a shape we have never seen", which is how a version that
    /// grew a new message type shows up as a gap to fill rather than as
    /// silence.
    Raw {
        source: RawSource,
        payload: serde_json::Value,
    },
}

/// An image somebody put in the composer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Attached {
    /// `image/png` and friends.
    pub media_type: String,
    /// The bytes, base64, without a data-url prefix.
    pub data: String,
}

/// One thing somebody typed, in the shape an agent reads.
///
/// Here rather than in the worker because it is a value, and because the
/// control plane builds one too — the worker forwards turns, it does not
/// author them.
/// A decision, in the shape the agent reads.
///
/// Verified against a real run rather than inferred. `updatedInput` is required
/// on an allow — an older agent rejected an allow without one and denied the
/// call with a validation error — and `null` means "unchanged", which is what
/// we always want: Firetower shows a command, it does not rewrite one.
pub fn permission_result(decision: &Decision) -> serde_json::Value {
    match decision {
        Decision::Allow => serde_json::json!({
            "behavior": "allow",
            "updatedInput": serde_json::Value::Null,
        }),
        // The second half of "always" is not something the agent is told. The
        // callback its own SDK offers a host arrives with ready-made rules to
        // hand back; the tool call this arrives through does not carry them, so
        // the far end writes the rule into the workspace instead. This flag is
        // how it knows to, and it is taken back off before the agent sees any
        // of it.
        Decision::AllowAlways => serde_json::json!({
            "behavior": "allow",
            "updatedInput": serde_json::Value::Null,
            "firetowerAlways": true,
        }),
        Decision::Deny { reason } => serde_json::json!({
            "behavior": "deny",
            "message": denial(reason.as_deref()),
        }),
        // An answer is an allow that carries something. The questions it
        // answers are filled in at the far end, which is the only place that
        // reliably still has them.
        Decision::Answered { answers } => serde_json::json!({
            "behavior": "allow",
            "updatedInput": { "answers": answers },
        }),
    }
}

fn denial(reason: Option<&str>) -> String {
    match reason.map(str::trim).filter(|r| !r.is_empty()) {
        Some(reason) => format!("The person watching this session denied this and said: {reason}"),
        None => "The person watching this session denied this.".into(),
    }
}

/// Change the permission mode of the session that is running.
///
/// A control request rather than something typed. Claude Code's stream-json
/// input takes these beside ordinary messages and answers them out of band, so
/// an agent in the middle of a turn takes one immediately rather than when it
/// next reads its input — which is what somebody moving the picker means.
///
/// It is also the only thing that works. `/permissions` is not available
/// headless; `/config permissionMode=…`, which is, answers "Set Default
/// permission mode to …" and sets the default for the *next* session. This one
/// was given its mode as a command-line switch and goes on asking, which is
/// exactly what picking "Never ask" mid-conversation used to do: nothing.
pub fn permission_mode(mode: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "control_request",
        // The agent keeps these in a map and answers with the id it was given.
        // Nothing here waits for the answer — the session says what mode it is
        // in at the start of every turn, and that is what the picker shows —
        // but two requests must not share an id.
        "request_id": format!("firetower-{}", ulid::Ulid::new()),
        "request": { "subtype": "set_permission_mode", "mode": mode },
    })
}

/// End the turn that is running, without ending the session.
///
/// A control request, for the same reason the permission mode is one: it is
/// answered out of band, so an agent halfway through a turn takes it now rather
/// than when it next reads its input — and an agent that only read its input
/// between turns could never be stopped during one.
///
/// A signal is the other way to do this and it is the wrong one. `SIGINT` does
/// end the turn, reported as `error_during_execution` like this is, and then
/// the process exits: the session is gone, the next message reaches a socket
/// nobody holds, and stopping an agent meant losing it. This leaves it running
/// and ready for the next thing, which is what somebody pressing stop means.
pub fn interrupt() -> serde_json::Value {
    serde_json::json!({
        "type": "control_request",
        // As in `permission_mode`: the agent answers with the id it was given,
        // and two requests must not share one. Nothing waits for the answer —
        // the turn ending is what is being watched for.
        "request_id": format!("firetower-{}", ulid::Ulid::new()),
        "request": { "subtype": "interrupt" },
    })
}

pub fn user_message(text: &str) -> serde_json::Value {
    user_message_with(text, &[])
}

/// The same, with pictures.
///
/// Images travel inside the message rather than being written to the workspace
/// and mentioned by path. Nothing to clean up, no directory to grant the agent
/// access to, and no approval prompt for reading a file somebody just handed
/// over. Anything that is not an image does need the filesystem, and does not
/// belong here.
///
/// Images come first. A picture followed by "what is wrong with this" reads the
/// way somebody meant it; the other order asks a question about nothing.
pub fn user_message_with(text: &str, images: &[Attached]) -> serde_json::Value {
    let mut content: Vec<serde_json::Value> = images
        .iter()
        .map(|image| {
            serde_json::json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": image.media_type,
                    "data": image.data,
                },
            })
        })
        .collect();

    if !text.trim().is_empty() || content.is_empty() {
        content.push(serde_json::json!({ "type": "text", "text": text }));
    }

    serde_json::json!({
        "type": "user",
        "message": { "role": "user", "content": content },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_is_the_shape_the_agent_reads() {
        let message = user_message("hello");
        assert_eq!(message["type"], "user");
        assert_eq!(message["message"]["role"], "user");
        assert_eq!(message["message"]["content"][0]["text"], "hello");
    }

    #[test]
    fn a_picture_comes_before_the_question_about_it() {
        // The other order asks a question about nothing.
        let message = user_message_with(
            "what is wrong with this?",
            &[Attached {
                media_type: "image/png".into(),
                data: "AAAA".into(),
            }],
        );
        let content = message["message"]["content"].as_array().unwrap();
        assert_eq!(content[0]["type"], "image");
        assert_eq!(content[0]["source"]["media_type"], "image/png");
        assert_eq!(content[1]["type"], "text");
    }

    #[test]
    fn an_image_on_its_own_still_makes_a_message() {
        let message = user_message_with(
            "",
            &[Attached {
                media_type: "image/png".into(),
                data: "AAAA".into(),
            }],
        );
        let content = message["message"]["content"].as_array().unwrap();
        assert_eq!(content.len(), 1, "no empty text block tacked on the end");
        assert_eq!(content[0]["type"], "image");
    }

    #[test]
    fn identifiers_are_what_the_agent_called_them() {
        // Not minted: normalising the same log twice has to name the same
        // things the same way, or re-deriving history changes it.
        let id = ItemId::new("toolu_01Cg6dWJEN5UkuNfvxyEYoGb");
        assert_eq!(id.as_str(), "toolu_01Cg6dWJEN5UkuNfvxyEYoGb");
        assert_eq!(id, ItemId::new("toolu_01Cg6dWJEN5UkuNfvxyEYoGb"));
    }

    #[test]
    fn an_event_is_tagged_by_its_name_on_the_wire() {
        let event = TurnEvent::ItemCompleted {
            item: ItemId::new("toolu_1"),
            status: ItemStatus::Completed,
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "ItemCompleted");
        assert_eq!(json["item"], "toolu_1");
    }

    #[test]
    fn a_denial_carries_its_reason_because_the_agent_reads_it() {
        let decision = Decision::Deny {
            reason: Some("not on production".into()),
        };
        let json = serde_json::to_value(&decision).unwrap();
        assert_eq!(json["decision"], "Deny");
        assert_eq!(json["reason"], "not on production");
    }
}
