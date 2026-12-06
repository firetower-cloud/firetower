//! The things about a running session somebody can change.
//!
//! Which knobs a session has is a fact about the agent it runs, not about the
//! screen. It lived in the browser as three constants for as long as there was
//! one agent to be right about; a second one made every list wrong, and the
//! mechanism wrong with it — Claude Code reads slash commands out of ordinary
//! input, and Codex takes the same settings as parameters on every turn.
//!
//! So this says what the choices *are*. How one is put into force belongs to
//! whatever is driving the agent.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// One option in a picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    /// What the picker shows when this is in force.
    pub label: String,
    /// What gets sent.
    pub value: String,
    /// Why somebody would pick it, when that is not obvious.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Why this one is drawn apart from the rest, when it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caution: Option<Caution>,
}

/// Why a choice is drawn apart, and they are not the same why.
///
/// This was one flag called `grave`, documented as "changes what the agent may
/// do unsupervised" and then used for two unrelated things. Both "never ask"
/// options were marked with it, and neither widens anything: Claude Code's
/// *refuses* what it is not already allowed to do, and Codex's *fails* — the
/// notes beside them have always said so. They were painted the colour of a
/// sandbox being taken down.
///
/// Two axes, which the Codex modes above already describe in prose: when it
/// comes to you, and what it can do without needing to. Colouring a point on
/// the first with the alarm reserved for the second spends the alarm in the
/// wrong place, and an alarm spent in the wrong place is one people stop
/// reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Caution {
    /// It may do more than it otherwise could — the fence comes down, or
    /// something that needed a person stops needing one. The real one.
    Grants,
    /// It will not stop to ask. Nothing new becomes permitted: what it is not
    /// allowed to do fails instead of reaching somebody. Worth saying, because
    /// an unattended session that cannot ask stops instead — but that is a
    /// session that stalls, not one that does damage.
    NeverAsks,
}

impl Choice {
    /// One the agent told us about, rather than one written down here.
    pub fn of(label: &str, value: &str, note: &str) -> Self {
        Self::new(label, value, note)
    }

    fn new(label: &str, value: &str, note: &str) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            note: (!note.is_empty()).then(|| note.to_string()),
            caution: None,
        }
    }

    /// It lets the agent do more than it could before.
    fn grants(mut self) -> Self {
        self.caution = Some(Caution::Grants);
        self
    }

    /// It stops the agent coming to anybody, without letting it do more.
    fn never_asks(mut self) -> Self {
        self.caution = Some(Caution::NeverAsks);
        self
    }
}

/// What somebody last chose about an agent, to open their next session on.
///
/// The rule, in one place: **a session starts on the settings you were last
/// working with.** A default you have already corrected once should not come
/// back on the next session, and before this one did — every session opened on
/// the flagship model at the house effort, whatever you had switched to.
///
/// Every field optional, because "never chosen" is the ordinary state and the
/// agent's own default is the right answer then. A value that is no longer
/// offered is dropped rather than sent: see [`Preferred::keeping_only`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Preferred {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<String>,
}

impl Preferred {
    /// Read a stored set of choices, ignoring any this build has no field for.
    pub fn from_pairs(pairs: impl IntoIterator<Item = (ControlKind, String)>) -> Self {
        let mut out = Self::default();
        for (kind, value) in pairs {
            match kind {
                ControlKind::Model => out.model = Some(value),
                ControlKind::Effort => out.effort = Some(value),
                ControlKind::Mode => out.mode = Some(value),
                ControlKind::Sandbox => out.sandbox = Some(value),
            }
        }
        out
    }

    /// What this person chose, minus anything the agent no longer offers.
    ///
    /// The second half of the rule: **a remembered value that has gone away
    /// falls back to the default rather than being asked for.** Models are
    /// renamed and retired, and an effort belongs to a model — so a preference
    /// outlives the thing it named often enough that sending it blind would
    /// turn "open where I left off" into a session that refuses to start.
    ///
    /// `offered` is what the picker is showing for that kind. A kind with no
    /// list to check against — Claude's model list is ours and always there,
    /// Codex's arrives with `model/list` — is left alone rather than dropped,
    /// because "nothing offered yet" is not the same as "no longer offered".
    pub fn keeping_only(mut self, controls: &[Control]) -> Self {
        for control in controls {
            if control.choices.is_empty() {
                continue;
            }
            let held = match control.kind {
                ControlKind::Model => &mut self.model,
                ControlKind::Effort => &mut self.effort,
                ControlKind::Mode => &mut self.mode,
                ControlKind::Sandbox => &mut self.sandbox,
            };
            if held
                .as_deref()
                .is_some_and(|v| !control.choices.iter().any(|c| c.value == v))
            {
                *held = None;
            }
        }
        self
    }

    /// Whether anything was chosen at all.
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    /// What the session was started with, off its own environment.
    ///
    /// Unreadable is the same as absent: a value written by a build that spelled
    /// this differently should open a session on the defaults, never refuse to
    /// open one. See [`crate::PREFERRED_ENV`].
    pub fn from_env() -> Self {
        std::env::var(crate::PREFERRED_ENV)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }
}

/// Which setting a picker changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ControlKind {
    Model,
    /// When the agent stops to ask.
    Mode,
    /// How hard it thinks.
    Effort,
    /// What it may do at all, enforced by the operating system rather than by
    /// the agent deciding to behave. Only the agents that have such a thing.
    Sandbox,
}

/// One picker: what it changes, what it offers, and what is in force.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Control {
    pub kind: ControlKind,
    /// Shown when nothing is in force yet.
    pub fallback: String,
    pub choices: Vec<Choice>,
    /// What is in force, when the agent has said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
}

/// What Claude Code offers.
///
/// The long-context variants where they exist, because a session here is
/// unattended and often long — which is exactly the shape of work that runs out
/// of room.
fn claude_models() -> Vec<Choice> {
    vec![
        Choice::new("Opus", "opus[1m]", "The flagship, long context"),
        Choice::new("Fable", "fable[1m]", "More capable, more expensive"),
        Choice::new("Sonnet", "sonnet[1m]", "Quicker, cheaper"),
        Choice::new("Haiku", "haiku", "Fastest, for small things"),
        Choice::new(
            "Opus plan",
            "opusplan",
            "Plans with Opus, works with Sonnet",
        ),
    ]
}

/// Which of the choices above a model Claude Code named is.
///
/// The picker offers aliases — `opus[1m]` — and Claude Code reports whatever
/// that resolved to: `claude-opus-5[1m]` one week, `claude-haiku-4-5-20251001`
/// the next. Neither is any of the values above, so the picker matched nothing
/// and drew the word "Model" over a session that was plainly running something.
///
/// Matched on the family alone, which is the part that does not move. The
/// alternative is a table of resolved names, and that is the thing this avoids
/// having: a model released on a Tuesday would be absent from it, which is
/// exactly the case the picker was already getting wrong.
///
/// Long context is deliberately not part of the comparison. `claude-opus-5` and
/// `claude-opus-5[1m]` are both Opus and the label says "Opus" either way; it
/// is the note underneath, seen only when the menu is open, that mentions the
/// window. A right family beats a blank picker.
pub fn claude_choice_for(reported: &str) -> Option<String> {
    let family = family_of(reported)?;
    claude_models()
        .into_iter()
        .find(|choice| family_of(&choice.value) == Some(family))
        .map(|choice| choice.value)
}

/// The family a model name belongs to — the word before any version.
///
/// Reads an alias and a resolved name the same way, which is the point:
/// `opus[1m]`, `claude-opus-5` and `claude-opus-5[1m]` are all `opus`.
fn family_of(name: &str) -> Option<&str> {
    // The window suffix first, because it is the only part that is not
    // hyphen-separated and would otherwise ride along on the last segment.
    let name = name.split('[').next()?;
    let name = name.strip_prefix("claude-").unwrap_or(name);
    let family = name.split('-').next()?;
    (!family.is_empty()).then_some(family)
}

/// `bypassPermissions` is deliberately absent. It is a flag for a sandbox
/// somebody built on purpose rather than an item in a menu — and Claude Code
/// refuses it as root anyway, which is what the worker container runs as.
fn claude_modes() -> Vec<Choice> {
    vec![
        Choice::new("Auto", "auto", "Approves the ordinary, asks about the rest"),
        Choice::new("Ask everything", "default", "Nothing runs unasked"),
        Choice::new("Plan", "plan", "Explores and proposes, changes nothing"),
        Choice::new(
            "Accept edits",
            "acceptEdits",
            "Writes files without asking. Commands still ask",
        )
        .grants(),
        Choice::new(
            "Never ask",
            "dontAsk",
            "Refuses anything not already allowed, rather than asking",
        )
        .never_asks(),
    ]
}

/// All five the CLI takes, which is one more than this used to offer.
///
/// `xhigh` was missing, and it is the one a session here actually runs: nothing
/// passes `--effort` at launch, so Claude Code's own default applies, and its
/// default for coding is `xhigh`. So the menu both left out the level most of
/// this work wants and called the one below it "the usual" — a picker
/// describing a session that was never running.
fn claude_efforts() -> Vec<Choice> {
    vec![
        Choice::new("Low", "low", "Quick, for small things"),
        Choice::new("Medium", "medium", ""),
        Choice::new("High", "high", ""),
        Choice::new("Extra high", "xhigh", "The usual, for work like this"),
        Choice::new("Max", "max", "Slow, and as good as it gets"),
    ]
}

/// When Codex stops and asks.
///
/// Its own axis, separate from the fence below: this is when it comes to you,
/// and the fence is what it can do without needing to.
fn codex_modes() -> Vec<Choice> {
    vec![
        Choice::new(
            "Auto",
            "auto",
            "Codex reviews the ordinary escalations itself. The risky ones still reach you",
        ),
        Choice::new(
            "Ask when needed",
            "on-request",
            "Asks you about anything it is not allowed to do",
        ),
        Choice::new(
            "Ask everything",
            "untrusted",
            "Asks before anything it was not already told it could do",
        ),
        Choice::new(
            "Never ask",
            "never",
            "Never asks. What it is not allowed to do simply fails",
        )
        .never_asks(),
    ]
}

/// What Codex may do at all.
///
/// Network is a switch rather than part of the fence, which is the row most
/// people actually want: a session that cannot install a dependency stops for
/// a reason nobody expects, and that costs nothing in write confinement.
fn codex_fences() -> Vec<Choice> {
    vec![
        Choice::new(
            "Workspace + network",
            SANDBOX_WORKSPACE_NETWORK,
            "Writes only where it is working, and can reach the internet",
        ),
        Choice::new(
            "Workspace",
            SANDBOX_WORKSPACE,
            "Writes only where it is working. No network",
        ),
        Choice::new(
            "Everything",
            SANDBOX_EVERYTHING,
            "No filesystem sandbox. Uses the worker’s available access",
        )
        .grants(),
    ]
}

pub const SANDBOX_WORKSPACE: &str = "workspace";
pub const SANDBOX_WORKSPACE_NETWORK: &str = "workspace+network";
pub const SANDBOX_EVERYTHING: &str = "everything";

/// The permission mode that refuses rather than asks, per engine.
///
/// `None` for an agent with no permission control at all. **Per engine,
/// because the word differs**: Claude Code spells it `dontAsk` and Codex
/// spells it `never`, and handing one engine the other's word is a control
/// that silently does nothing — which for a session with nobody present
/// means it stops to ask somebody who is not there, or does not stop at all.
pub fn never_asks_as(agent: crate::Agent) -> Option<&'static str> {
    match agent {
        crate::Agent::ClaudeCode => Some("dontAsk"),
        crate::Agent::Codex => Some("never"),
        // The ACP pair are told over their own protocol, and pi has no
        // permission modes at all. Exhaustive rather than a wildcard: a
        // harness whose refusing mode went unanswered would be one that
        // quietly stops to ask somebody who is not there.
        crate::Agent::KimiCode
        | crate::Agent::CursorAgent
        | crate::Agent::Pi
        | crate::Agent::Shell => None,
    }
}

/// Whether a value for this control can widen what an agent may do.
///
/// **The organising question behind every check on a settings value**, and the
/// one place it is answered. `api::schedules::settled` ruled on it and
/// `roles::import` reads the same ruling: *"a fence has to be one the
/// catalogue names; a model does not"*.
///
/// `true` for the two that can: a permission mode decides what runs without
/// anybody being asked, and a sandbox is the filesystem fence itself. A value
/// outside [`choices_for`] is refused for those, because the list is the set
/// somebody has reasoned about — [`claude_modes`] leaves `bypassPermissions`
/// out *on purpose*, which is only a safe omission if being outside the list
/// is a refusal.
///
/// `false` for the two that cannot. The picker offers aliases (`opus[1m]`) and
/// an engine reports whatever they resolved to (`claude-opus-5[1m]`); the CLI
/// also takes `opus`, `sonnet` and a full model name, none of which any list
/// here names — see [`claude_choice_for`]. So the list is **presentation** for
/// a model and an effort, and a value outside it goes to the engine rather
/// than being refused on its behalf.
///
/// Asked here rather than restated at each call site, because two halves
/// spelling one question twice is how they come to disagree — which is exactly
/// what #426 was.
pub fn can_widen(kind: ControlKind) -> bool {
    match kind {
        ControlKind::Mode | ControlKind::Sandbox => true,
        ControlKind::Model | ControlKind::Effort => false,
    }
}

/// The values this engine's picker would offer for a control.
///
/// Empty means the server cannot enumerate it — which is a third answer and
/// not the same as the control being absent. Codex lists its models and
/// efforts over its own protocol, so a caller validating a model against an
/// empty list must not read that as "no such model".
pub fn choices_for(agent: crate::Agent, kind: ControlKind) -> Vec<String> {
    for_agent(agent, Vec::new(), Vec::new())
        .into_iter()
        .filter(|c| c.kind == kind)
        .flat_map(|c| c.choices)
        .map(|c| c.value)
        .collect()
}

/// Whether this engine offers this control at all, and this value for it.
///
/// **Unknown is refused, not assumed safe.** [`grants_more`] answers `false`
/// for a value it has never heard of, which read as "this does not grant
/// anything" — so a sandbox value no catalogue lists passed a check meant to
/// stop exactly that. Anything an unattended run is started on has to be a
/// value the picker would have offered, because that is the set somebody has
/// reasoned about.
///
/// `false` also for a control this engine does not have: a sandbox on Claude
/// Code is not a safe no-op, it is a field that will be ignored while
/// somebody believes it is in force.
pub fn offers(agent: crate::Agent, kind: ControlKind, value: &str) -> bool {
    for_agent(agent, Vec::new(), Vec::new())
        .into_iter()
        .filter(|c| c.kind == kind)
        .flat_map(|c| c.choices)
        .any(|choice| choice.value == value)
}

/// Whether this engine has such a control at all.
///
/// Told apart from "offers this value" because one engine lists its models
/// at runtime: the control exists and the server cannot enumerate it, which
/// is a third answer and not the same as the control being absent.
pub fn has_control(agent: crate::Agent, kind: ControlKind) -> bool {
    match (agent, kind) {
        // Codex and pi list models and thinking levels over their own
        // protocols, so `for_agent` leaves them out when the agent has not
        // spoken yet. The control is still that engine's, and answering
        // `false` here would refuse a remembered model for a harness that
        // offers one.
        (crate::Agent::Codex | crate::Agent::Pi, ControlKind::Model | ControlKind::Effort) => true,
        _ => for_agent(agent, Vec::new(), Vec::new())
            .into_iter()
            .any(|c| c.kind == kind),
    }
}

/// Whether a value for this control grants the agent more than it otherwise
/// had — the `caution: Grants` the pickers draw a warning against.
///
/// Asked of the catalogue rather than of a list written down somewhere else,
/// so a choice added with `.grants()` is covered by whatever reads this
/// without that code being revisited. **Which is the point**: an unattended
/// run must not be startable on a value a person would have been warned
/// about, and "the list of dangerous values" is not a thing to maintain
/// twice.
pub fn grants_more(agent: crate::Agent, kind: ControlKind, value: &str) -> bool {
    for_agent(agent, Vec::new(), Vec::new())
        .into_iter()
        .filter(|c| c.kind == kind)
        .flat_map(|c| c.choices)
        .any(|choice| choice.value == value && choice.caution == Some(Caution::Grants))
}

/// Whether a run of this harness can carry on with nobody there to answer it.
///
/// **A harness that cannot is marked as unable, not left to fail silently** —
/// the same honest degradation Kimi Code and Cursor Agent already get for the
/// limits they cannot report.
///
/// pi is the one that cannot. It has no permission modes at all: every tool
/// call stops at Firetower's approval gate, the gate carries no timeout
/// because waiting indefinitely is the house rule, and so a scheduled pi run
/// would block at its first tool call for ever — holding a workspace, looking
/// alive, and reporting nothing. That is the worst outcome available, and
/// worse than any deadline that could be picked for it, so the run is refused
/// where somebody can still do something about it.
///
/// Kimi Code and Cursor Agent answer `true` despite having no catalogue here:
/// their permission options arrive from the agent over ACP, so this file
/// cannot enumerate them and must not refuse on their behalf.
///
/// **Exhaustive on purpose.** A wildcard would let the next harness through
/// unexamined, and the answer this question wants from a new one is a
/// decision rather than a default.
pub fn can_run_unattended(agent: crate::Agent) -> bool {
    match agent {
        crate::Agent::ClaudeCode
        | crate::Agent::Codex
        | crate::Agent::KimiCode
        | crate::Agent::CursorAgent
        | crate::Agent::Shell => true,
        crate::Agent::Pi => false,
    }
}

/// What an unattended run's sandbox may be, where the engine has one.
///
/// `workspace+network` rather than `workspace`: a scheduled run clones,
/// installs what a setup script asks for and pushes a branch, and all three
/// need the network. What it may not have is `everything`, which is no
/// filesystem fence at all — see [`grants_more`].
pub fn unattended_sandbox(agent: crate::Agent) -> Option<&'static str> {
    match agent {
        crate::Agent::Codex => Some(SANDBOX_WORKSPACE_NETWORK),
        // None of the others has a sandbox control to set. Exhaustive,
        // because a harness that gained one and was not answered here would
        // run unattended work with no fence and nothing saying so.
        crate::Agent::ClaudeCode
        | crate::Agent::KimiCode
        | crate::Agent::CursorAgent
        | crate::Agent::Pi
        | crate::Agent::Shell => None,
    }
}

/// What a session running this agent can be asked to change.
///
/// `models` is passed in because one agent knows its own and the other does
/// not: Codex lists them over its protocol, and a list written down here would
/// be out of date the week after.
pub fn for_agent(agent: crate::Agent, models: Vec<Choice>, efforts: Vec<Choice>) -> Vec<Control> {
    match agent {
        crate::Agent::ClaudeCode => vec![
            Control {
                kind: ControlKind::Model,
                fallback: "Model".into(),
                choices: claude_models(),
                current: None,
            },
            Control {
                kind: ControlKind::Mode,
                fallback: "Permissions".into(),
                choices: claude_modes(),
                current: None,
            },
            Control {
                kind: ControlKind::Effort,
                fallback: "Effort".into(),
                choices: claude_efforts(),
                current: None,
            },
        ],
        crate::Agent::Codex => {
            let mut controls = Vec::new();
            // Only once it has said. A picker with nothing in it is worse than
            // no picker, and the answer arrives a moment after the session
            // starts rather than with it.
            if !models.is_empty() {
                controls.push(Control {
                    kind: ControlKind::Model,
                    fallback: "Model".into(),
                    choices: models,
                    current: None,
                });
            }
            controls.push(Control {
                kind: ControlKind::Mode,
                fallback: "Permissions".into(),
                choices: codex_modes(),
                current: None,
            });
            if !efforts.is_empty() {
                controls.push(Control {
                    kind: ControlKind::Effort,
                    fallback: "Effort".into(),
                    choices: efforts,
                    current: None,
                });
            }
            controls.push(Control {
                kind: ControlKind::Sandbox,
                fallback: "Sandbox".into(),
                choices: codex_fences(),
                current: None,
            });
            controls
        }
        // Nothing to change about a shell.
        //
        // Nothing *here* for the agents that list their own: Kimi, Cursor and
        // pi all answer with their own options over their own protocol, and
        // `Progress::controls` reads those off the session's reader instead of
        // coming through this function at all. A list written down here would
        // be a second, staler statement of the same thing.
        crate::Agent::KimiCode
        | crate::Agent::CursorAgent
        | crate::Agent::Pi
        | crate::Agent::Shell => Vec::new(),
    }
}

/// What a control starts on when nothing has been chosen — the same default
/// `launch_headless` and the agents' own launchers apply.
///
/// So a picker with no remembered choice shows what will actually run rather
/// than a blank. `None` where the answer is not fixed: Codex's model is the one
/// it lists once running, not something known here.
pub fn default_value(agent: crate::Agent, kind: ControlKind) -> Option<&'static str> {
    use crate::Agent;
    // Exhaustive on the agent, so a new harness is a decision here rather
    // than a picker that silently starts blank.
    match agent {
        Agent::ClaudeCode => match kind {
            ControlKind::Model => Some(crate::BIGGEST),
            ControlKind::Effort => Some(crate::EFFORT),
            ControlKind::Mode => Some(crate::ASKING_MODE),
            ControlKind::Sandbox => None,
        },
        Agent::Codex => match kind {
            ControlKind::Mode => Some(crate::codex::DEFAULT_MODE),
            ControlKind::Sandbox => Some(SANDBOX_WORKSPACE_NETWORK),
            // Listed by Codex itself once it is running.
            ControlKind::Model | ControlKind::Effort => None,
        },
        // Everything these three run on is their own answer, asked over their
        // own protocols. pi has no permission modes and no sandbox control at
        // all, so there is nothing here even in principle.
        Agent::KimiCode | Agent::CursorAgent | Agent::Pi | Agent::Shell => None,
    }
}

/// What to send to put one into force, for the agent that is told rather than
/// asked.
///
/// `None` for a setting this agent has no way of being told about — Codex takes
/// all of these as parameters on its next turn instead.
///
/// Not all one shape. `/model` and `/effort` say "for this session only" and
/// mean it, so they are sent as input like anything else. The permission mode
/// is not a slash command at all: see [`crate::turn::permission_mode`] for what
/// happened to the session that was sent one.
pub fn put(agent: crate::Agent, kind: ControlKind, value: &str) -> Option<serde_json::Value> {
    match agent {
        crate::Agent::ClaudeCode => match kind {
            ControlKind::Model => Some(crate::turn::user_message(&format!("/model {value}"))),
            ControlKind::Mode => Some(crate::turn::permission_mode(value)),
            ControlKind::Effort => Some(crate::turn::user_message(&format!("/effort {value}"))),
            // It has no such thing.
            ControlKind::Sandbox => None,
        },
        // Codex takes these as parameters on its next turn. The ACP pair and
        // pi are told over their own protocols, by their own bridges.
        crate::Agent::Codex
        | crate::Agent::KimiCode
        | crate::Agent::CursorAgent
        | crate::Agent::Pi
        | crate::Agent::Shell => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every [`ControlKind`], so a fifth one cannot be added without the
    /// tests below being short of it. Exhaustive by the match, not by the
    /// list.
    fn every_kind() -> Vec<ControlKind> {
        let next = |kind: ControlKind| match kind {
            ControlKind::Model => Some(ControlKind::Mode),
            ControlKind::Mode => Some(ControlKind::Effort),
            ControlKind::Effort => Some(ControlKind::Sandbox),
            ControlKind::Sandbox => None,
        };
        let mut out = vec![ControlKind::Model];
        while let Some(kind) = next(out[out.len() - 1]) {
            out.push(kind);
        }
        out
    }

    /// **[`can_widen`] answers exactly what `api::schedules` asked before it
    /// existed** — every engine against every control, Shell included.
    ///
    /// This is here because #426 is a *profiles* fix that moved a line of
    /// *schedules* validation. `settled` used to decide the same thing with a
    /// local `matches!(kind, Mode | Sandbox)`; it now asks this, so a schedule
    /// accepts and refuses exactly what it did only if the two agree on every
    /// pair. The old expression is written out below rather than referred to,
    /// because a test that re-derives the thing it is checking proves nothing
    /// — which is the mistake that produced #426 in the first place.
    ///
    /// The engine is in the loop even though [`can_widen`] does not take one.
    /// That is the claim: *whether a value can widen what an agent may do is a
    /// fact about the control, not about the engine*, which is what makes the
    /// answer well defined for a profile that pins no engine at all — the case
    /// `roles::import` has and `settled` does not.
    #[test]
    fn can_widen_is_what_schedules_asked_before_it_was_shared() {
        let mut pairs = 0;
        for agent in [
            crate::Agent::ClaudeCode,
            crate::Agent::Codex,
            crate::Agent::KimiCode,
            crate::Agent::CursorAgent,
            crate::Agent::Shell,
        ] {
            for kind in every_kind() {
                // `api/schedules.rs`, verbatim, as it read before this.
                let was = matches!(kind, ControlKind::Mode | ControlKind::Sandbox);
                assert_eq!(
                    can_widen(kind),
                    was,
                    "{} × {kind:?}: a schedule's validation moved",
                    agent.label()
                );
                pairs += 1;
            }
        }
        assert_eq!(pairs, 20, "every engine against every control");

        // And the answer a profile with no engine pinned gets, which is the
        // same one, because there is no engine in the question.
        for kind in every_kind() {
            assert_eq!(
                can_widen(kind),
                matches!(kind, ControlKind::Mode | ControlKind::Sandbox)
            );
        }
    }

    /// The two halves of the split, named rather than derived.
    ///
    /// `can_widen` is read by `api::schedules::settled` and by
    /// `roles::import::resolve`, and both are refusals — so this is the one
    /// assertion that says which way round it goes without computing it.
    #[test]
    fn a_mode_and_a_sandbox_can_widen_and_a_model_and_an_effort_cannot() {
        assert!(can_widen(ControlKind::Mode));
        assert!(can_widen(ControlKind::Sandbox));
        assert!(!can_widen(ControlKind::Model));
        assert!(!can_widen(ControlKind::Effort));
    }

    /// **The picker's mode list is narrower than the CLI's on purpose**, which
    /// is the whole argument for holding a mode to it.
    ///
    /// `claude --help` gives `--permission-mode` the choices `acceptEdits`,
    /// `auto`, `bypassPermissions`, `manual`, `dontAsk` and `plan`, and
    /// rejects anything else at parse — so the CLI validates modes itself and
    /// a refusal here is not about validity. It is about which of the values
    /// it takes a shared `PROFILE.md` may hand somebody, and
    /// [`claude_modes`]'s own comment records the omission as deliberate.
    ///
    /// So this asserts the gap exists. If a build ever offered
    /// `bypassPermissions` in the picker, the reason `can_widen` returns
    /// `true` for a mode would have gone with it, and somebody should have to
    /// come back here.
    #[test]
    fn the_mode_picker_leaves_out_a_mode_the_cli_takes() {
        let offered = choices_for(crate::Agent::ClaudeCode, ControlKind::Mode);
        assert!(
            !offered.iter().any(|v| v == "bypassPermissions"),
            "it is a flag for a sandbox somebody built on purpose, not a menu item: {offered:?}"
        );
        assert!(offered.iter().any(|v| v == "plan"));
    }

    /// The bug this file exists for: a Codex session was offering Opus.
    #[test]
    fn one_agents_models_are_never_offered_for_another() {
        let claude = for_agent(crate::Agent::ClaudeCode, Vec::new(), Vec::new());
        let claude_models: Vec<_> = claude
            .iter()
            .filter(|c| c.kind == ControlKind::Model)
            .flat_map(|c| c.choices.iter().map(|ch| ch.value.as_str()))
            .collect();
        assert!(claude_models.contains(&"opus[1m]"));

        let codex = for_agent(crate::Agent::Codex, Vec::new(), Vec::new());
        assert!(
            !codex.iter().any(|c| c.kind == ControlKind::Model),
            "with no list from the agent, there is no model picker at all"
        );
        for control in &codex {
            for choice in &control.choices {
                assert!(!choice.value.contains("opus"), "{:?}", choice.value);
            }
        }
    }

    /// The bug this half exists for: the picker showed the word "Model" over a
    /// session that was visibly running one.
    #[test]
    fn a_model_claude_code_reported_is_matched_to_the_choice_it_answers_to() {
        // What it actually says: a resolved name, sometimes dated, sometimes
        // carrying the window.
        for (reported, expected) in [
            ("claude-opus-5[1m]", "opus[1m]"),
            ("claude-opus-5", "opus[1m]"),
            ("claude-sonnet-5", "sonnet[1m]"),
            ("claude-haiku-4-5-20251001", "haiku"),
            ("claude-fable-5-1", "fable[1m]"),
            // A value straight off the picker reads as itself, which is what
            // makes this safe to run over either.
            ("opus[1m]", "opus[1m]"),
        ] {
            assert_eq!(
                claude_choice_for(reported).as_deref(),
                Some(expected),
                "{reported}"
            );
        }
    }

    /// A family nothing here offers has no answer, rather than the nearest one.
    ///
    /// Codex's names go through the same function on a session that has both
    /// agents' history behind it, and quietly reading `gpt-5.6-sol` as Opus is
    /// the bug this file was written to end.
    #[test]
    fn a_model_from_somewhere_else_matches_nothing() {
        for reported in ["gpt-5.6-sol", "kimi-k2", "definitely-not-a-model", ""] {
            assert_eq!(claude_choice_for(reported), None, "{reported}");
        }
    }

    /// Every level the CLI takes, and no level it does not.
    ///
    /// `xhigh` is the one that was missing, and the one a session runs by
    /// default — see [`claude_efforts`].
    #[test]
    fn the_effort_levels_are_the_ones_the_cli_accepts() {
        let claude = for_agent(crate::Agent::ClaudeCode, Vec::new(), Vec::new());
        let efforts: Vec<_> = claude
            .iter()
            .filter(|c| c.kind == ControlKind::Effort)
            .flat_map(|c| c.choices.iter().map(|ch| ch.value.as_str()))
            .collect();
        assert_eq!(efforts, ["low", "medium", "high", "xhigh", "max"]);
    }

    /// Two kinds of warning, and the one that was wrong.
    ///
    /// "Never ask" takes nothing down. Claude Code's refuses what it is not
    /// already allowed to do and Codex's fails — so neither belongs in the
    /// colour that says a sandbox has been removed. Marking them the same way
    /// as "Everything" is what this pins against coming back.
    #[test]
    fn only_what_widens_the_agent_is_marked_as_widening_it() {
        let marked = |controls: Vec<Control>, kind: ControlKind| {
            controls
                .into_iter()
                .find(|c| c.kind == kind)
                .expect("the picker is offered")
                .choices
                .into_iter()
                .map(|c| (c.value, c.caution))
                .collect::<Vec<_>>()
        };

        let claude = marked(
            for_agent(crate::Agent::ClaudeCode, Vec::new(), Vec::new()),
            ControlKind::Mode,
        );
        let of = |values: &[(String, Option<Caution>)], want: &str| {
            values
                .iter()
                .find(|(v, _)| v == want)
                .unwrap_or_else(|| panic!("no {want}"))
                .1
        };
        assert_eq!(of(&claude, "acceptEdits"), Some(Caution::Grants));
        assert_eq!(
            of(&claude, "dontAsk"),
            Some(Caution::NeverAsks),
            "refusing what it may not do is not the same as being allowed more"
        );
        assert_eq!(of(&claude, "auto"), None);
        assert_eq!(of(&claude, "plan"), None);

        let codex = for_agent(crate::Agent::Codex, Vec::new(), Vec::new());
        let modes = marked(codex.clone(), ControlKind::Mode);
        assert_eq!(of(&modes, "never"), Some(Caution::NeverAsks));
        assert_eq!(of(&modes, "on-request"), None);

        let fences = marked(codex, ControlKind::Sandbox);
        assert_eq!(
            of(&fences, SANDBOX_EVERYTHING),
            Some(Caution::Grants),
            "the one that really does take the fence down"
        );
        assert_eq!(of(&fences, SANDBOX_WORKSPACE), None);
    }

    /// The rule, both halves: last time's choice, unless it has gone away.
    #[test]
    fn a_remembered_choice_survives_only_while_it_is_still_offered() {
        let claude = for_agent(crate::Agent::ClaudeCode, Vec::new(), Vec::new());
        let codex = for_agent(
            crate::Agent::Codex,
            vec![Choice::new("GPT-6", "gpt-6-sol", "")],
            vec![Choice::new("High", "high", "")],
        );

        // What is still on the menu is kept.
        let kept = Preferred {
            model: Some("sonnet[1m]".into()),
            effort: Some("max".into()),
            mode: Some("plan".into()),
            sandbox: None,
        }
        .keeping_only(&claude);
        assert_eq!(kept.model.as_deref(), Some("sonnet[1m]"));
        assert_eq!(kept.effort.as_deref(), Some("max"));
        assert_eq!(kept.mode.as_deref(), Some("plan"));

        // A model that has been retired, and an effort that belonged to it,
        // fall away rather than being asked for — the caller then uses the
        // agent's own default, which is the whole point of dropping them.
        let gone = Preferred {
            model: Some("gpt-5.6-sol".into()),
            effort: Some("ultra".into()),
            mode: Some("on-request".into()),
            sandbox: None,
        }
        .keeping_only(&codex);
        assert_eq!(gone.model, None, "a model Codex no longer lists");
        assert_eq!(gone.effort, None, "an effort that model carried");
        assert_eq!(
            gone.mode.as_deref(),
            Some("on-request"),
            "the fence and the asking policy are ours and did not move"
        );

        // A picker with nothing in it yet is not evidence that a value is
        // gone: Codex lists its models a moment after the session opens, and
        // dropping a preference in that window would lose it every time.
        let silent = for_agent(crate::Agent::Codex, Vec::new(), Vec::new());
        let held = Preferred {
            model: Some("gpt-6-sol".into()),
            ..Default::default()
        }
        .keeping_only(&silent);
        assert_eq!(held.model.as_deref(), Some("gpt-6-sol"));
    }

    /// Nothing chosen is not a choice of nothing.
    #[test]
    fn no_preference_leaves_every_default_alone() {
        assert!(Preferred::default().is_empty());
        assert!(!Preferred {
            effort: Some("low".into()),
            ..Default::default()
        }
        .is_empty());
    }

    /// Codex has a fence and Claude Code does not, so the picker exists for
    /// exactly one of them.
    #[test]
    fn only_the_agent_with_a_fence_is_asked_about_one() {
        let codex = for_agent(crate::Agent::Codex, Vec::new(), Vec::new());
        assert!(codex.iter().any(|c| c.kind == ControlKind::Sandbox));

        let claude = for_agent(crate::Agent::ClaudeCode, Vec::new(), Vec::new());
        assert!(!claude.iter().any(|c| c.kind == ControlKind::Sandbox));
    }

    /// A model list arriving is what makes the picker appear.
    #[test]
    fn codex_offers_what_it_said_it_had() {
        let models = vec![Choice::new("GPT-5.6", "gpt-5.6-sol", "The default")];
        let codex = for_agent(crate::Agent::Codex, models, Vec::new());

        let picker = codex
            .iter()
            .find(|c| c.kind == ControlKind::Model)
            .expect("a list means a picker");
        assert_eq!(picker.choices[0].value, "gpt-5.6-sol");
    }

    /// Sending Codex a slash command spends a turn and changes nothing, which
    /// is what it did before this existed.
    #[test]
    fn a_slash_command_is_only_ever_built_for_the_agent_that_reads_them() {
        let chosen = put(crate::Agent::ClaudeCode, ControlKind::Model, "opus[1m]")
            .expect("Claude Code is told which model to use");
        assert_eq!(chosen["message"]["content"][0]["text"], "/model opus[1m]");

        assert!(put(crate::Agent::Codex, ControlKind::Model, "gpt-5.6-sol").is_none());
        assert!(put(crate::Agent::ClaudeCode, ControlKind::Sandbox, "workspace").is_none());
    }

    /// The bug this half exists for: picking "Never ask" mid-conversation
    /// changed nothing at all.
    ///
    /// It was sent as `/config permissionMode=dontAsk`, which the agent answers
    /// with "Set Default permission mode to dontAsk" — a default for the next
    /// session. This one was given its mode as a command-line switch when
    /// Firetower started it, kept it, and went on asking.
    #[test]
    fn the_permission_mode_is_changed_in_the_session_that_is_running() {
        let chosen = put(crate::Agent::ClaudeCode, ControlKind::Mode, "dontAsk")
            .expect("Claude Code is told when to ask");

        assert_eq!(chosen["type"], "control_request");
        assert_eq!(chosen["request"]["subtype"], "set_permission_mode");
        assert_eq!(chosen["request"]["mode"], "dontAsk");

        // Two of them must not collide: the agent matches its answers by id.
        let again = put(crate::Agent::ClaudeCode, ControlKind::Mode, "dontAsk").unwrap();
        assert_ne!(chosen["request_id"], again["request_id"]);

        // And nothing about it is typed at the agent, which is what left the
        // running session alone.
        assert!(!chosen.to_string().contains("/config"));
    }

    /// Every mode offered is one the agent will take.
    ///
    /// Checked against the list it refuses an unknown one with: `acceptEdits,
    /// auto, bypassPermissions, default, dontAsk, plan`. A picker that offers a
    /// word the agent has never heard of is a control that silently does
    /// nothing, which is the fault this whole file is about.
    #[test]
    fn every_mode_offered_is_one_the_agent_knows() {
        const KNOWN: [&str; 6] = [
            "acceptEdits",
            "auto",
            "bypassPermissions",
            "default",
            "dontAsk",
            "plan",
        ];
        for choice in claude_modes() {
            assert!(
                KNOWN.contains(&choice.value.as_str()),
                "{} is not a permission mode Claude Code takes",
                choice.value
            );
        }
    }
}
