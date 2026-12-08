//! Domain types and the session state machine.
//!
//! This crate performs no I/O and has no async. Everything here is a value or a
//! pure function over values, which is what makes the state machine exhaustively
//! testable and reusable verbatim in a hosted control plane.

pub mod readiness;
pub use readiness::{Readiness, Requirement};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub mod acp;
pub mod codex;
pub mod connections;
pub mod controls;
pub mod dotenv;
pub mod grants;
mod ids;
pub mod normalise;
pub mod path;
pub mod pi;
pub mod quota;
pub mod releases;
pub mod schedule;
pub mod session;
mod status;
pub mod switching;
pub mod turn;

pub use grants::{Level, SubjectKind};
pub use ids::{
    AgentTeamId, ArtifactId, ArtifactVersionId, DeliveryId, DirectoryId, HostId, InvitationId,
    MarketId, OrgId, PositionId, ProjectId, RepoId, RoleId, ScheduleId, ScheduleRunId, SessionId,
    SkillId, SkillVersionId, TeamId, TriggerId, UserId, WorkspaceId,
};
pub use path::{slug, ResourcePath};
pub use session::{
    sanitize_branch, slugify, title_from, workspace_name, NamedBy, NewSession, Session, Share,
    Workspace, WorkspaceSize,
};
pub use status::{SessionStatus, TransitionError};
pub use turn::{ItemId, ItemKind, RequestId, TurnEvent, TurnId};

/// Which session a process is running inside.
///
/// Set on the agent and inherited by everything it starts, so a setup script or
/// a tool can tell. Named here rather than in the worker because both ends read
/// it.
pub const SESSION_ENV: &str = "FIRETOWER_SESSION";
/// Where the worker on this machine keeps its state.
pub const WORKER_ROOT_ENV: &str = "FIRETOWER_WORKER_ROOT";

/// What this person last chose about this agent, as JSON.
///
/// The session's environment rather than a field on the launch frame: both
/// agents are started by the worker, the worker already inherits the session's
/// environment, and a frame that predates the choice is a protocol version
/// every worker in a fleet has to be upgraded past. Absent or unreadable means
/// nobody has chosen anything, which is the ordinary state.
pub const PREFERRED_ENV: &str = "FIRETOWER_AGENT_SETTINGS";

/// The persona a session was started as, composed into the agent's system
/// prompt.
///
/// Read only when a session has no persona file beside it — see
/// `agentd::persona_path`. It was carried here first, and a control plane
/// older than the frame field still carries it here, so a worker that finds
/// it takes it rather than starting a profile session as a plain agent.
///
/// It stopped being the way this travels because a session's environment
/// reaches the agent along a tmux command line, and tmux takes one of those
/// whole: about 16 kB, with the environment in it twice. Every other variable
/// has a shape — a path, a token, a name — and a persona is a person's
/// writing, so it was the one that could pass that on its own and fail the
/// launch with `command too long`.
pub const PERSONA_ENV: &str = "FIRETOWER_PERSONA";

/// Set on a session that should name its own workspace on its first turn.
///
/// Present — at any value — means this session has no parent, so
/// [`NAME_GUIDANCE`] goes into its system prompt and the workspace guide beside
/// it. Absent means a child, and a child is told nothing about naming: it
/// shares its lead's workspace when it was placed `here`, so a child that
/// renamed would retitle the row the person is actually watching. The tool
/// refuses it either way; this is what stops a child burning a turn finding
/// that out.
///
/// The session's environment rather than a field on the launch frame, for the
/// reason written above [`PREFERRED_ENV`]: the worker already inherits a
/// session's environment, it is the worker that builds the agent's command
/// line, and a new frame field is a protocol version every worker in a fleet
/// has to be upgraded past. A worker older than this simply never finds it and
/// appends nothing, which is the same session Firetower shipped yesterday.
pub const NAME_WORKSPACE_ENV: &str = "FIRETOWER_NAME_WORKSPACE";

/// Which agent runs inside a workspace.
///
/// Serialised as the variant name — see the wire conventions in the brief: a
/// field takes the consumer's casing, an enum value stays the symbol it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
pub enum Agent {
    ClaudeCode,
    Codex,
    KimiCode,
    CursorAgent,
    /// `earendil-works/pi`, driven over its JSONL RPC mode.
    ///
    /// Lowercase on screen, because that is its name. The variant is
    /// capitalised because every variant here is, and because the wire
    /// convention is that a variant stays the symbol it is.
    Pi,
    /// A plain shell. Not offered — see [`Agent::all`].
    Shell,
}

impl Agent {
    /// Every kind Firetower offers, for screens that have to list them.
    ///
    /// [`Shell`] is not among them. It was a session that is only a shell,
    /// which the Shell tab on any session now does better — and since agents
    /// became things Firetower drives rather than types at, it has had no
    /// driver, so starting one has been refused for as long as the refusal has
    /// existed. Listing it offered something that could not happen.
    ///
    /// The variant stays: the worker still understands it, which is how the
    /// tests launch a workspace without launching anything that talks to a
    /// network, and a session row that already says `Shell` still decodes.
    ///
    /// [`Shell`]: Agent::Shell
    pub fn all() -> [Agent; 5] {
        [
            Agent::ClaudeCode,
            Agent::Codex,
            Agent::KimiCode,
            Agent::CursorAgent,
            Agent::Pi,
        ]
    }

    /// What it's called in the interface.
    pub fn label(&self) -> &'static str {
        match self {
            Agent::ClaudeCode => "Claude Code",
            Agent::Codex => "Codex",
            Agent::KimiCode => "Kimi Code",
            Agent::CursorAgent => "Cursor Agent",
            Agent::Pi => "pi",
            Agent::Shell => "Shell",
        }
    }

    /// The binary Firetower launches inside tmux.
    ///
    /// A bare name, resolved through `PATH` rather than an absolute path. That
    /// is what lets a machine's own install win over the one Firetower
    /// fetched: the ones we install are *appended* to `PATH`, so they answer
    /// only when nothing else does.
    pub fn command(&self) -> &'static str {
        match self {
            Agent::ClaudeCode => "claude",
            Agent::Codex => "codex",
            Agent::KimiCode => "kimi",
            Agent::CursorAgent => "cursor-agent",
            Agent::Pi => "pi",
            Agent::Shell => "bash",
        }
    }

    /// Whether Firetower fetches this one when the machine does not have it.
    ///
    /// Both agents ship a standalone binary per platform, and the worker
    /// fetches that — see `ft_worker::runtime`. Not a shell: every machine has
    /// one, and fetching it would be absurd.
    pub fn installable(&self) -> bool {
        match self {
            Agent::ClaudeCode | Agent::Codex | Agent::KimiCode | Agent::CursorAgent | Agent::Pi => {
                true
            }
            Agent::Shell => false,
        }
    }

    /// The command line for driving this agent through a structured protocol
    /// rather than a terminal.
    ///
    /// `None` means this agent has no such protocol here yet, and there is no
    /// longer another way: a session is refused before it is created rather
    /// than started as something nobody can watch.
    ///
    /// argv, not a shell line. There is no shell in the way — the daemon holds
    /// the pipes itself — so there is nothing to quote and nothing that could
    /// be made to run.
    ///
    /// Two flags are worth explaining because they are not obvious:
    ///
    /// - `--replay-user-messages` echoes our own turns back out, so the log the
    ///   worker keeps is the whole conversation rather than half of it.
    /// - `--session-id` fixes the identifier up front instead of learning it
    ///   afterwards, which is what makes a session resumable even if the first
    ///   thing that happens is a crash. [`Start::Resume`] is that promise being
    ///   collected: same identifier, `--resume` instead.
    ///
    /// `--bare` is deliberately absent. It skips hooks, skills, MCP servers and
    /// `CLAUDE.md` — everything that makes an agent useful in somebody's actual
    /// repository — and refuses to read a subscription login.
    ///
    /// `name_yourself` is whether this session should name its own workspace on
    /// its first turn: true for a session with no parent, false for a child. A
    /// bool rather than the session, because this is the only thing about
    /// lineage the command line depends on and the worker that builds it has no
    /// session record to read — it is told, through [`NAME_WORKSPACE_ENV`].
    pub fn launch_headless(
        &self,
        session_id: &str,
        asking: &Asking,
        start: Start,
        preferred: &crate::controls::Preferred,
        persona: Option<&str>,
        name_yourself: bool,
    ) -> Option<Vec<String>> {
        let agent_session = agent_session_uuid(session_id);
        match self {
            Agent::ClaudeCode => {
                // The same name either way, and two different things to do with
                // it. `--session-id` means *begin one called this*, which is
                // right once and a refusal every time after — and the times
                // after are ordinary now: upgrading Firetower recreates the
                // container and every agent on it has to come back.
                let naming = match start {
                    Start::Fresh | Start::Carrying(_) => "--session-id",
                    Start::Resume => "--resume",
                };
                let mut argv: Vec<String> = [
                    self.command(),
                    "-p",
                    "--input-format",
                    "stream-json",
                    "--output-format",
                    "stream-json",
                    "--include-partial-messages",
                    "--verbose",
                    "--replay-user-messages",
                    naming,
                    &agent_session,
                ]
                .iter()
                .map(|s| s.to_string())
                .collect();

                // The biggest one, asked for rather than inherited.
                //
                // Left to itself the CLI picks, and what it picks moves — a
                // machine configured for Opus was quietly running Sonnet,
                // because usage-based switching is a thing and nothing said so.
                // A session that takes an hour should not be run by whichever
                // model was cheapest at the moment it started.
                argv.extend([
                    "--model".into(),
                    preferred.model.clone().unwrap_or_else(|| BIGGEST.into()),
                ]);

                // The same argument, and one more: this is the only setting
                // Claude Code never reports back, so a session that was not
                // told what to think with has no way of saying what it is
                // thinking with. See [`EFFORT`].
                argv.extend([
                    "--effort".into(),
                    preferred.effort.clone().unwrap_or_else(|| EFFORT.into()),
                ]);

                // Always appended, with the handover after it when there is
                // one. Two `--append-system-prompt` flags would be the obvious
                // shape and the agent takes only one, so they are joined here
                // rather than discovered to be exclusive later.
                // Artifact guidance is for every session; delegation is not —
                // it rides the persona now, and only a Manager's persona
                // carries it. A plain agent is told how to show you something
                // and nothing about handing work off.
                let mut appended = vec![ARTIFACT_GUIDANCE.to_string()];
                // Only a session with no parent, and only Claude Code reads it
                // from here — the ACP engines have no append-a-prompt flag and
                // get the same words out of `AGENTS.md` instead, which is the
                // same split artifact guidance already lives with.
                if name_yourself {
                    appended.push(NAME_GUIDANCE.to_string());
                }
                if let Some(persona) = persona.map(str::trim).filter(|p| !p.is_empty()) {
                    appended.push(persona.to_string());
                }
                if let Start::Carrying(before) = &start {
                    appended.push(before.clone());
                }
                argv.extend(["--append-system-prompt".into(), appended.join("\n\n")]);

                match asking {
                    // The agent stops and asks, and the question is routed to
                    // whoever is watching. This is the point of the whole
                    // arrangement, so it is the ordinary case.
                    //
                    // `auto` rather than `default`: a session here is unattended
                    // by construction, so an agent that stops to ask *may I run
                    // this* stops for somebody who is not there. A classifier
                    // takes the ordinary ones and everything else still reaches
                    // the person watching, which is the whole arrangement — it
                    // is who answers the easy ones that differs, not whether
                    // anybody is asked.
                    Asking::Ask { tool, config } => argv.extend([
                        "--permission-mode".into(),
                        preferred.mode.clone().unwrap_or_else(|| ASKING_MODE.into()),
                        "--permission-prompt-tool".into(),
                        tool.clone(),
                        "--mcp-config".into(),
                        config.clone(),
                    ]),
                    // Nothing can answer, so nothing may be asked. Narrower
                    // than the interactive default rather than wider: this
                    // approves edits, not commands.
                    Asking::CannotAsk => {
                        argv.extend(["--permission-mode".into(), "acceptEdits".into()])
                    }
                }
                Some(argv)
            }
            // No prompt on the command line, and no flags: an app-server is
            // told what to do over its own protocol rather than argv. What
            // Claude Code takes as switches — the model, how it may ask — is
            // in `thread/start` here, which is why this is so short.
            Agent::Codex => Some(vec![self.command().to_string(), "app-server".to_string()]),
            Agent::KimiCode => Some(vec!["kimi".into(), "acp".into()]),
            Agent::CursorAgent => Some(vec!["cursor-agent".into(), "acp".into()]),
            // The same arrangement as the ACP pair, and for the same reason:
            // this is the statement of *how* pi is driven, and the bridge adds
            // the per-session flags — see `ft_worker::pi::run`. RPC mode reads
            // JSONL commands on stdin and writes records and events on stdout
            // until it is shut down, which is what a long-lived child needs.
            Agent::Pi => Some(vec!["pi".into(), "--mode".into(), "rpc".into()]),
            Agent::Shell => None,
        }
    }

    /// What to say to this agent the moment it is listening, before any work.
    ///
    /// Claude Code is handed the first prompt and starts; there is nothing to
    /// arrange. Codex needs a conversation opened first, and its prompt cannot
    /// go out until that has answered — so the prompt is not here, and the
    /// control plane sends it when the thread exists.
    pub fn opening(
        &self,
        prompt: &str,
        cwd: &str,
        preferred: &crate::controls::Preferred,
    ) -> Vec<serde_json::Value> {
        match self {
            Agent::ClaudeCode => {
                if prompt.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![crate::turn::user_message(prompt)]
                }
            }
            Agent::Codex => crate::codex::opening(cwd, preferred),
            Agent::KimiCode | Agent::CursorAgent => {
                if prompt.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![crate::acp::prompt(prompt)]
                }
            }
            Agent::Pi => {
                if prompt.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![crate::pi::prompt(prompt)]
                }
            }
            Agent::Shell => Vec::new(),
        }
    }

    /// Whether authenticating this one is even a question.
    ///
    /// Written out rather than as `!matches!(self, Shell)`, which is what it
    /// was. The compiler says nothing when a variant is added to a `matches!`,
    /// so a new agent took an answer nobody had decided — and this is the
    /// answer that decides whether the account switcher offers to connect
    /// something the control plane would then refuse.
    pub fn needs_credential(&self) -> bool {
        match self {
            Agent::ClaudeCode | Agent::Codex | Agent::KimiCode | Agent::CursorAgent | Agent::Pi => {
                true
            }
            Agent::Shell => false,
        }
    }

    /// Every variant, including the ones not offered.
    ///
    /// Reading a value back and offering a choice are different questions.
    /// A session started before [`Shell`] stopped being offered still says so
    /// in the database, and it has to keep decoding — dropping it from
    /// [`all`](Agent::all) must not turn an old row into an error.
    ///
    /// [`Shell`]: Agent::Shell
    pub fn every() -> [Agent; 6] {
        [
            Agent::ClaudeCode,
            Agent::Codex,
            Agent::KimiCode,
            Agent::CursorAgent,
            Agent::Pi,
            Agent::Shell,
        ]
    }

    /// Parsed back from how it is stored and sent.
    pub fn from_name(name: &str) -> Option<Agent> {
        Agent::every()
            .into_iter()
            .find(|a| format!("{a:?}") == name)
    }

    /// Whether this agent can be driven through a protocol at all.
    ///
    /// The single question behind every choice that used to be a mode: which
    /// tab a session gets, whether it is watched or attached to, and whether
    /// it is asked to report on itself.
    pub fn speaks_a_protocol(&self) -> bool {
        self.launch_headless(
            "probe",
            &Asking::CannotAsk,
            Start::Fresh,
            &crate::controls::Preferred::default(),
            None,
            false,
        )
        .is_some()
    }
}

/// Where an agent can run.
///
/// Three kinds, and they are not a ladder — each is the right answer sometimes.
/// Poking at a repository by hand wants the first; leaving an agent running for
/// an hour wants the third.
// The wire convention holds here too: an enum value stays the symbol it is,
// and only fields take the consumer's casing.
//
// Casing is asked for per variant rather than once with `rename_all_fields`,
// which reads better but only serde understands. The schema generator ignores
// it and emits the Rust names, so the contract — and every client built from
// it — would disagree with the wire about a field nobody checks by hand. Both
// understand a variant asking for itself. See the test at the bottom of this
// file, which is what keeps that true.
/// Which private key ssh should offer when reaching a server.
///
/// This used to be one field, `identity_file`: a path on the machine running the
/// control plane. That was right while the control plane ran on the operator's
/// own machine, and stopped being right in a container — the path is read
/// inside the container, `~/.ssh/id_ed25519` names a file that exists on their
/// machine and not in this one, and no path they can type would bridge the two.
///
/// So a host now says *which* key rather than *where* it is, and only one of
/// these is still a path.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type")]
pub enum SshKey {
    /// Let ssh choose: the agent first, then the usual names in `~/.ssh`.
    ///
    /// The default, and what an absent `identity_file` used to mean. Still
    /// useful for a control plane running on a machine whose ssh is already
    /// configured — a development install, or a binary on a host.
    #[default]
    Default,
    /// The key Firetower made for itself, sealed in the vault.
    ///
    /// What a server added through the interface uses. Firetower holds this one
    /// because in a container there is no other way for it to hold anything:
    /// it is scoped to this installation, opens nothing else, and is revoked by
    /// deleting one line on one machine.
    Managed,
    /// A private key the operator pasted, sealed in the vault under this name.
    ///
    /// For an existing key they would rather reuse, or one signed by a CA.
    #[serde(rename_all = "camelCase")]
    Held { name: String },
    /// A path on the machine running the control plane.
    ///
    /// Still correct when that machine is not a container. Kept so that every
    /// host added before this existed keeps working and means what it did.
    #[serde(rename_all = "camelCase")]
    File { path: String },
}

impl SshKey {
    /// The path to hand `ssh -i`, when the answer is a path on this filesystem.
    ///
    /// `None` for [`SshKey::Default`], which is ssh's own business, and for the
    /// two the vault holds — those are written somewhere ssh can read them at
    /// the moment of connecting, and that is the transport's job rather than
    /// this type's.
    pub fn path(&self) -> Option<&str> {
        match self {
            SshKey::File { path } => Some(path),
            _ => None,
        }
    }

    /// Whether the key comes out of the vault.
    pub fn is_held(&self) -> bool {
        matches!(self, SshKey::Managed | SshKey::Held { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type")]
pub enum Compute {
    /// **Retired.** A worker as a child process in the control plane's own
    /// container: its filesystem, its environment, its database credentials.
    ///
    /// Nothing creates one, offers one, schedules onto one or connects to one
    /// any more. The variant stays because rows still hold it: `host_by_id` is
    /// what resolves a session's machine, and a `compute` this build cannot
    /// decode is a historical session that errors instead of rendering — the
    /// record of what ran there is the reason it was removed.
    Local,
    /// A worker on another machine. What a real deployment looks like.
    ///
    /// Held as the parts of an ssh destination rather than one string, because
    /// each part is a separate decision: the address is the machine, the user is
    /// the account work runs as, and the key is which of several you keep.
    /// Assembling them is [`Compute::ssh_destination`]'s job.
    #[serde(rename_all = "camelCase")]
    Server {
        /// A hostname, an address, or a name from your ssh config.
        host: String,
        /// Who to connect as.
        ///
        /// Absent leaves it to ssh, which is what keeps a name from your ssh
        /// config working on its own — that file may already say, and repeating
        /// it here badly is worse than not repeating it.
        user: Option<String>,
        /// Absent is whatever ssh would use: 22, or what the config says.
        port: Option<u16>,
        /// Which key to authenticate with. See [`SshKey`].
        #[serde(default)]
        key: SshKey,
        /// Recorded when the host is added. Not yet checked against what the
        /// machine answers with — connecting trusts a key it hasn't seen before
        /// and remembers it, so this is a record rather than a guarantee.
        host_key: Option<String>,
    },
}

impl Compute {
    /// What to call this kind on screen.
    pub fn label(&self) -> &'static str {
        match self {
            // Retired, and only ever read off a row written before it was.
            Compute::Local => "local",
            Compute::Server { .. } => "server",
        }
    }

    /// What to hand ssh as the destination: `user@host`, or the host by itself
    /// when nobody named a user.
    ///
    /// `None` for the kinds that aren't reached over a network at all.
    pub fn ssh_destination(&self) -> Option<String> {
        match self {
            Compute::Server { host, user, .. } => Some(match user {
                Some(user) => format!("{user}@{host}"),
                None => host.clone(),
            }),
            Compute::Local => None,
        }
    }
}

/// An ssh destination, pulled apart.
///
/// Firetower asks for the pieces separately, since it has to pass a port and a
/// key as their own flags anyway. But `root@203.0.113.44` is what fingers type
/// and what every other tool takes, so it is understood in the address field
/// rather than rejected there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
}

/// Read whatever someone typed into an address field.
///
/// Forgiving on purpose, and lossless: whatever isn't recognised stays in the
/// host, where ssh will have its own opinion about it. Nothing here validates
/// — that belongs to whoever is about to dial.
pub fn parse_destination(typed: &str) -> Destination {
    let typed = typed.trim();
    // The same thing written as a URL, which is how a provider's console tends
    // to offer it.
    let typed = typed.strip_prefix("ssh://").unwrap_or(typed);

    let (user, rest) = match typed.split_once('@') {
        Some((user, rest)) if !user.is_empty() && !rest.is_empty() => {
            (Some(user.to_string()), rest)
        }
        _ => (None, typed),
    };

    let (host, port) = split_port(rest);

    Destination {
        user,
        host: host.to_string(),
        port,
    }
}

/// Split a trailing `:port`, leaving an IPv6 address intact.
fn split_port(rest: &str) -> (&str, Option<u16>) {
    // `[::1]:2222` is the one way to write an address and a port together
    // without ambiguity, so it is the one place brackets mean anything.
    if let Some(after) = rest.strip_prefix('[') {
        if let Some((address, tail)) = after.split_once(']') {
            return (address, tail.strip_prefix(':').and_then(|p| p.parse().ok()));
        }
    }

    // Elsewhere a colon is only a port when there is exactly one of them. An
    // IPv6 address written bare has several, and splitting on the first would
    // quietly hand back a truncated address.
    match rest.split_once(':') {
        Some((host, port)) if !port.contains(':') => match port.parse() {
            Ok(port) => (host, Some(port)),
            // Not a port, so it was never a separator. Keep what was typed.
            Err(_) => (rest, None),
        },
        _ => (rest, None),
    }
}

#[cfg(test)]
mod destination_tests {
    use super::*;

    #[test]
    fn a_bare_address_is_just_a_host() {
        assert_eq!(
            parse_destination("203.0.113.44"),
            Destination {
                user: None,
                host: "203.0.113.44".into(),
                port: None
            }
        );
    }

    #[test]
    fn a_pasted_destination_comes_apart() {
        assert_eq!(
            parse_destination("  root@203.0.113.44:2222  "),
            Destination {
                user: Some("root".into()),
                host: "203.0.113.44".into(),
                port: Some(2222)
            }
        );
        assert_eq!(
            parse_destination("ssh://root@fire-01").user.as_deref(),
            Some("root")
        );
    }

    #[test]
    fn a_name_from_the_ssh_config_survives_untouched() {
        // The whole point of leaving the user absent: that file may already say.
        let parsed = parse_destination("fire-01");
        assert_eq!(parsed.host, "fire-01");
        assert!(parsed.user.is_none() && parsed.port.is_none());
    }

    #[test]
    fn an_ipv6_address_is_not_mistaken_for_a_port() {
        // Splitting on the first colon here would store a different machine.
        assert_eq!(parse_destination("fe80::1").host, "fe80::1");
        assert_eq!(parse_destination("::1").host, "::1");

        let bracketed = parse_destination("root@[fe80::1]:2222");
        assert_eq!(bracketed.host, "fe80::1");
        assert_eq!(bracketed.port, Some(2222));
    }

    #[test]
    fn something_that_is_not_a_port_stays_part_of_the_host() {
        // Lossless: ssh gets what was typed and can say what's wrong with it.
        assert_eq!(
            parse_destination("fire-01:production").host,
            "fire-01:production"
        );
    }

    #[test]
    fn a_destination_is_assembled_from_the_parts() {
        let named = Compute::Server {
            host: "203.0.113.44".into(),
            user: Some("deploy".into()),
            port: None,
            key: SshKey::Default,
            host_key: None,
        };
        assert_eq!(
            named.ssh_destination().as_deref(),
            Some("deploy@203.0.113.44")
        );

        let anonymous = Compute::Server {
            host: "fire-01".into(),
            user: None,
            port: None,
            key: SshKey::Default,
            host_key: None,
        };
        assert_eq!(anonymous.ssh_destination().as_deref(), Some("fire-01"));

        // Nothing to dial, so there is nothing to assemble.
        assert!(Compute::Local.ssh_destination().is_none());
    }
}

/// A machine that can run workspaces.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Host {
    /// Machine grouping; "local" means the machine hosting the control plane.
    #[serde(default)]
    pub machine: Option<String>,
    pub id: HostId,
    /// What the user calls it.
    pub name: String,
    pub state: HostState,
    /// Where this machine is filed, and therefore who may run on it.
    ///
    /// `u/kevin/fire-01` for a connection somebody added and kept;
    /// `d/shared/fire-01` once it has been handed to the organisation.
    pub path: ResourcePath,
    pub compute: Compute,
    /// Finishing what it has, taking nothing new. Separate from being
    /// unreachable: a draining host is still online and still working.
    #[serde(default)]
    pub drained: bool,
    pub cpus: Option<u32>,
    pub memory_mb: Option<u64>,
    pub worker_version: Option<String>,
    /// Why it isn't answering, when it isn't. Cleared as soon as it does.
    #[serde(default)]
    pub diagnosis: Option<Diagnosis>,
    /// Whether a session on this machine can run containers.
    ///
    /// Reported by the worker at every handshake rather than inferred from the
    /// kind of host: the answer is a fact about the machine the worker is on,
    /// and a container, a server and a server-with-a-container each arrive at
    /// it differently.
    #[serde(default)]
    pub docker: DockerState,
    /// What this machine has and what is being used of it.
    ///
    /// `None` from a worker too old to report it, which the interface draws as
    /// no capacity block rather than as an empty one.
    #[serde(default)]
    pub capacity: Option<Capacity>,
    /// Whether we are still trying to reach it.
    ///
    /// A fact about the running control plane rather than about the host, so it
    /// is answered per request and never stored. Distinguishes a machine on its
    /// way back from one nobody is looking for.
    #[serde(default)]
    pub reconnecting: bool,
}

/// Whether a session on a host can run containers, and why not when it can't.
///
/// A struct holding a small enum, rather than an enum carrying its own data —
/// the same shape as [`Diagnosis`] and [`Cause`] beside it, and for the same
/// reason. This crosses the API into a generated TypeScript client, and an
/// object with a string discriminant and an optional detail is a shape every
/// step of that pipeline represents the same way. A Rust enum with payloads
/// is the tidier type and the one whose JSON depends on which serde attribute
/// somebody reached for.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
pub struct DockerState {
    pub status: DockerStatus,
    /// The daemon's version where it is running, and why it isn't where it
    /// isn't. Absent when there is nothing to add: a machine with no Docker on
    /// it has said everything there is to say.
    #[serde(default)]
    pub detail: Option<String>,
}

/// What a machine has, and what of it is being used.
///
/// Reported by the worker rather than asked of the host record, for the same
/// reason [`DockerState`] is: these are facts about the machine a worker is
/// running on, and a container, a server and a server-with-a-container arrive
/// at them differently. A worker in a container reports the container's
/// ceiling where it has one, which is what its sessions actually get.
///
/// Megabytes throughout. Bytes would be exact and would also be a `u64` of
/// digits nobody reads; the interface rounds to gigabytes anyway, and a
/// megabyte is under a pixel of any meter drawn from this.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Capacity {
    /// What the machine has, or the ceiling the worker container was given.
    pub memory_mb: u64,
    pub memory_used_mb: u64,
    /// Where the daemon keeps images, which on most workers is also the disk
    /// the worker itself is on.
    pub disk_total_mb: u64,
    pub disk_used_mb: u64,
    /// Of that, what Firetower is using: images its sessions pulled, the cache
    /// their builds left, the containers they started.
    ///
    /// Separate from `disk_used_mb` because the difference is the whole of
    /// whose mess it is. The machine's disk is the operator's business; this
    /// part is ours, and it is the only part anything here offers to clear.
    pub disk_firetower_mb: u64,
    /// What clearing the build cache would give back.
    ///
    /// Rebuildable by definition, so this is the figure safe to offer without
    /// qualification: it costs one slower build and nothing else.
    ///
    /// Deliberately not Docker's own `RECLAIMABLE`, which counts every image no
    /// container happens to be running — on a daemon shared by every session on
    /// a worker, that is every image the next session was about to use, and
    /// offering it as free space would empty the cache the worker's volume
    /// exists to keep.
    pub disk_reclaimable_mb: u64,
    /// Images no container is currently using.
    ///
    /// Docker's own reclaimable figure, kept apart from the safe one because
    /// clearing it is a real choice: nothing is lost, but the next session
    /// wanting postgres waits for the pull again.
    pub disk_cached_images_mb: u64,
}

/// What one workspace is taking of its machine.
///
/// `WorkspaceUsage` rather than `Usage`: [`turn::Usage`] is what a model turn
/// cost, both cross into one OpenAPI document, and two schemas of one name
/// there means the second quietly becomes the first — which typed a session's
/// memory as a count of tokens.
///
/// `None` on a session whose worker cannot divide its machine up — an old
/// worker, a container created without `--privileged`, a host still on cgroup
/// v1. Absent rather than zero, because "nothing is being measured" and
/// "nothing is being used" are different things and a meter should not draw
/// the first as the second.
// No `Eq`: `cpu` is a rate and a float, and there is no sensible equality on
// one. `PartialEq` is what the tests compare with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceUsage {
    pub memory_mb: u64,
    /// The high-water mark since the workspace started.
    ///
    /// The number worth showing next to a ceiling: what a workspace is using
    /// while its agent thinks says little, and the question behind "how much
    /// does this need" is always about the peak.
    pub memory_peak_mb: u64,
    /// The ceiling, where there is one.
    pub memory_max_mb: Option<u64>,
    /// Cores in use, averaged over the interval between two reports.
    pub cpu: f32,
    /// How many times something in this workspace was killed for going over.
    ///
    /// Carried so a session can say so. Without it, a build that vanishes is a
    /// mystery that reads as a crash in whatever was running.
    pub oom_kills: u64,
}

/// The four answers to "can a session here run a container?".
///
/// Two kinds of no, because they have different fixes and an agent told only
/// "no" keeps trying. The distinction that matters is between a machine where
/// Docker was never meant to be and one where it was and did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
pub enum DockerStatus {
    /// Nobody has asked, or the worker is too old to say.
    ///
    /// The default on purpose: a worker from before this existed omits the
    /// field, and reading its silence as "no Docker" would be a claim with no
    /// evidence behind it.
    #[default]
    Unknown,
    /// A daemon answered.
    Running,
    /// Docker is installed here and the daemon is not answering.
    Stopped,
    /// There is no Docker on this machine. Not a fault — a worker that only
    /// ever serves terminals and git is a working worker.
    Absent,
}

impl DockerState {
    pub fn running(version: impl Into<String>) -> Self {
        Self {
            status: DockerStatus::Running,
            detail: Some(version.into()),
        }
    }

    pub fn stopped(why: impl Into<String>) -> Self {
        Self {
            status: DockerStatus::Stopped,
            detail: Some(why.into()),
        }
    }

    pub fn absent() -> Self {
        Self {
            status: DockerStatus::Absent,
            detail: None,
        }
    }

    /// Whether a session here can run `docker compose up`.
    pub fn usable(&self) -> bool {
        self.status == DockerStatus::Running
    }

    /// One line for a person, in the same voice as a [`Diagnosis`] summary.
    pub fn summary(&self) -> String {
        let detail = self.detail.as_deref().filter(|d| !d.is_empty());
        match (self.status, detail) {
            (DockerStatus::Running, Some(version)) => format!("Docker {version}"),
            (DockerStatus::Running, None) => "Docker is running here.".into(),
            (DockerStatus::Stopped, Some(why)) => {
                format!("Docker is installed here and isn't running: {why}")
            }
            (DockerStatus::Stopped, None) => "Docker is installed here and isn't running.".into(),
            (DockerStatus::Absent, _) => "No Docker on this machine.".into(),
            (DockerStatus::Unknown, _) => {
                "Whether Docker works here hasn't been established.".into()
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum HostState {
    /// Connected and taking work.
    Online,
    /// We can't reach it. Its sessions stay visible, marked unreachable.
    Unreachable,
    /// Finishing what it has, accepting nothing new.
    Draining,
}

/// Why a connection didn't happen, in terms of what to do about it.
///
/// Each cause has a different fix, and the failure they arrive as — a closed
/// stream — distinguishes none of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Diagnosis {
    pub cause: Cause,
    /// One sentence, written for whoever is looking at the screen.
    pub summary: String,
    /// What to run, when there is something to run. Shown with a copy button,
    /// so it must be the whole command and nothing else.
    #[serde(default)]
    pub remedy: Option<String>,
    /// What the far end actually said, verbatim.
    ///
    /// Kept even when the cause is recognised: the summary is an inference
    /// about another machine, and this is what survives it being wrong.
    #[serde(default)]
    pub detail: Option<String>,
    pub at: chrono::DateTime<chrono::Utc>,
}

/// What went wrong, at the granularity of what fixes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum Cause {
    /// We got there, and there is no `firetower-worker` to run.
    WorkerMissing,
    /// The machine is there and refused us.
    AuthRefused,
    /// Nothing answered at that address.
    Unreachable,
    /// Something answered, and it isn't who it was last time.
    HostKeyChanged,
    /// It spoke, and we don't speak the same version.
    ProtocolMismatch,
    /// Unrecognised. `detail` carries the whole answer.
    Unknown,
}

impl Cause {
    /// Whether ssh got onto the machine.
    ///
    /// The line adding a host now has to draw. A machine that answered and has
    /// no worker on it is worth keeping — ssh works, the address and the account
    /// and the key are all right, and what is left is a command to run over
    /// there. A machine that never answered is not: nothing about it has been
    /// confirmed, and saving it means saving a guess.
    ///
    /// `Unknown` counts as not reached. It is the bucket for output nobody
    /// recognised, and the safe reading of "we do not know what happened" is
    /// that it did not.
    pub fn reached_the_machine(&self) -> bool {
        match self {
            // ssh got in, and what it found on the other side was wrong.
            Cause::WorkerMissing | Cause::ProtocolMismatch => true,

            // ssh never got in, or refused to.
            Cause::AuthRefused | Cause::Unreachable | Cause::HostKeyChanged | Cause::Unknown => {
                false
            }
        }
    }
}

impl Diagnosis {
    pub fn new(cause: Cause, summary: impl Into<String>) -> Self {
        Self {
            cause,
            summary: summary.into(),
            remedy: None,
            detail: None,
            at: chrono::Utc::now(),
        }
    }

    pub fn with_remedy(mut self, remedy: impl Into<String>) -> Self {
        self.remedy = Some(remedy.into());
        self
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        let detail = detail.trim();
        if !detail.is_empty() {
            self.detail = Some(detail.to_string());
        }
        self
    }
}

/// How an agent proves who it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum AgentMode {
    /// A plan you already pay for. The CLI holds the login on the host it was
    /// performed on, so Firetower stores no secret — only the intent.
    Subscription,
    /// A key Firetower holds and hands to a workspace.
    ApiKey,
    /// Nothing to authenticate, which is only true of a plain shell.
    ///
    /// Distinct from an absent mode, which means nobody has configured this
    /// agent yet — the response carries `null` for that.
    NotNeeded,
}

/// How an agent is told where this session's skills are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillsHome {
    /// A path inside the directory [`Agent::home_var`] already points at.
    ///
    /// Carries the path rather than assuming `skills/`, because an agent that
    /// reads a home is not thereby an agent that reads the same place in it:
    /// Codex and Kimi take `skills/`, Cursor takes `.cursor/skills/`. One
    /// concept with the path named, rather than a variant per agent.
    AgentHome(&'static str),
    /// A directory of its own, handed over on the command line.
    AddedDirectory,
}

/// Where an agent reads a **plugin** from, which is not where it reads a skill.
///
/// A plugin is a folder carrying any of skills, connectors, commands,
/// subagents and hooks, with a manifest at `.claude-plugin/plugin.json`.
/// Measured: a folder *without* that manifest loads nothing through
/// `--plugin-dir`, so the two homes are genuinely different places and not one
/// expressed as the other.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PluginsHome {
    /// A directory of plugins, handed over on the command line.
    ///
    /// Claude Code's `--plugin-dir`: *a folder of plugins loads each child*.
    /// Measured against 2.1.273 — the `init` frame came back listing the
    /// plugin, its skills, its commands, and with the `.mcp.json` inside it
    /// already dialled. The whole envelope for one flag.
    AddedDirectory,
    /// No plugin concept this worker drives yet, so the bundle is taken apart:
    /// its skills go where that agent reads skills from, its connectors into
    /// that agent's own MCP configuration, and anything left over is named in
    /// the interface rather than dropped quietly.
    ///
    /// **Codex is here by sequencing, not by incapacity.** It has a real
    /// plugin system — `codex plugin marketplace add` against a local path and
    /// `codex plugin add` both work, measured — and moving it onto that is its
    /// own slice. Decomposing gets its skills and its connectors there today
    /// through two mechanisms that are documented and stable, which is the
    /// cheaper half of the same promise.
    Decomposed,
}

/// The model a session runs unless somebody changes it.
///
/// The flagship, with the long context window. Sessions here are unattended and
/// often long, which is exactly the shape of work that a smaller model does
/// worse and that runs out of room.
///
/// Changeable per session — see the composer — so this is a starting point
/// rather than a policy.
pub const BIGGEST: &str = "opus[1m]";

/// How hard a session thinks unless somebody changes it.
///
/// Asked for rather than inherited, for the same reason as [`BIGGEST`]: left to
/// itself the CLI picks, and what it picks is free to move between releases.
///
/// There is a second reason here. Claude Code reports the model and the
/// permission mode it is running on every turn, so a picker showing either can
/// be *told* what is true. It never reports an effort — the `init` line has no
/// such field — so the only thing that can honestly fill that picker is the
/// value this process passed on the command line. Not passing one left it
/// permanently blank.
///
/// `xhigh` because this is unattended work on a repository, which is what the
/// level is for.
pub const EFFORT: &str = "xhigh";

/// The permission mode a session is launched under.
///
/// `Asking::Ask` is the only arrangement a worker makes — see
/// `ft_worker::entry::arrange_asking` — so this is what every driven session
/// starts on. Named here because two places need to agree about it: the argv
/// below, and the picker that has to show something before the agent has said
/// anything.
pub const ASKING_MODE: &str = "auto";

/// Whether this agent is beginning a conversation or picking one back up.
///
/// A session outlives the process running it. The worktree, the branch and
/// everything said so far are on the volume; the agent is a child process with
/// a socket in `/tmp`, and recreating the container to upgrade Firetower ends
/// every one of them. Coming back has to be ordinary, so which of the two this
/// is has to be said rather than assumed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// Nothing has run under this session id before.
    Fresh,
    /// It has, and its conversation is still on disk.
    Resume,
    /// A new conversation that has to know what the last one said.
    ///
    /// Handed over rather than left somewhere to be found: a file the agent is
    /// merely told about is a file it can decide not to read, and the first
    /// thing it then says is that it has no idea what you are talking about.
    Carrying(String),
}

/// What every agent is told about publishing something to look at.
///
/// **In the system prompt, not only in a file.** It lived only in the
/// workspace's `AGENTS.md`, and `Start::Carrying` above already explains why
/// that was not enough: *a file the agent is merely told about is a file it
/// can decide not to read*. A session asked in as many words to "create an
/// artifact" wrote an ordinary `.html` at the workspace root instead, because
/// nothing in its context said there was anywhere else to put it.
///
/// Short on purpose: this is in context on every turn of every session,
/// including the ones that will never publish anything. It is the contract —
/// where the file goes and what the origin cannot do — and deliberately not a
/// recipe, which is taste and belongs in a skill somebody installs.
pub const ARTIFACT_GUIDANCE: &str = "\
## Artifacts

When somebody asks to *see* something — a mock-up, a page, a chart, a report —
publish it as one self-contained HTML file at
`.firetower/artifacts/<name>/index.html`. Firetower serves it from there and
shows it in the conversation, where it opens full screen and can be annotated.
Nothing written anywhere else is shown to anybody.

The `firetower-artifacts` skill has the rest: what the page is rendered inside,
what makes one good, and how to use a richer artifact skill alongside it.
";

/// What a session with no parent is told about naming its own workspace.
///
/// **Beside [`ARTIFACT_GUIDANCE`], and gated.** Every session is told where to
/// put a page somebody can look at; only a session with no parent is told to
/// name itself, because a child placed `here` shares its lead's workspace and
/// renaming would retitle the row the person is watching. See
/// [`NAME_WORKSPACE_ENV`] for how that gate reaches the worker.
///
/// **It gates itself as well, in its first sentence, and that is not
/// belt-and-braces.** The environment gate is per session and reaches the
/// system prompt, which is the only channel Claude Code reads. Codex, Kimi and
/// Cursor have no append-a-prompt flag and read this out of `AGENTS.md`
/// instead — and `AGENTS.md` is one file beside the checkouts, so a child
/// placed `here` reads its lead's copy and there is no per-session version of
/// it to withhold. On that one path the text is the only gate there can be.
/// Without it a child on those engines is instructed, refused by the server,
/// and has spent a turn on nothing — which is the waste the gating exists to
/// prevent, not the overwrite R4 exists to prevent.
///
/// Short, for the reason the artifact block is short: this is in context on
/// every turn of a session that will call it exactly once. Two things in it are
/// doing real work. *Name what the work is, not how the request was phrased* is
/// the whole feature — an agent that restates the opening sentence has
/// reproduced the problem in fewer characters. And *carry on silently* is what
/// keeps a rail label from ever costing somebody a turn: the failure modes here
/// are an agent that apologises for not renaming, and one that tries again on
/// turn two.
pub const NAME_GUIDANCE: &str = "\
## Naming this workspace

**Only if you have no lead.** If another agent started you, skip this section:
you are working in its workspace, and renaming would retitle the row the person
is watching rather than anything of yours.

Call `rename_workspace` as your first action after the person's opening
message, with a short title for the work — around forty characters.

Name what the work *is*, not how the request was phrased: \"Staging deploy
failures\", not \"can you look at why the deploy keeps falling over\". This is
the label in the left rail, which is how somebody finds this conversation
again, and it can only be done once.

If the call fails or says the workspace is already named, carry on with what
you were asked to do. Don't mention it, and don't try again.
";

/// What a Manager is told about handing work off.
///
/// Composed into a Manager profile's persona — only a Manager gets it, because
/// only a Manager delegates. The profiles it may hand to are listed after this,
/// by the control plane, from what its owner can see.
pub const DELEGATION_GUIDANCE: &str = "\
## Delegating

You are a Manager: you may hand work to other profiles rather than doing all of
it yourself. `spawn` starts one — in this workspace, sharing its directory and
branch, or in a workspace of its own on its own branch — and `children` lists,
steers or stops the ones you started. A child knows nothing of this
conversation: give it everything in `goal` and `context`. Its result arrives
here as a message when it hands back, between your turns, so dispatch, do what
does not depend on it, then end your turn.

To start one of your profiles, pass `role: \"<name>\"` to `spawn` — it supplies
the instructions, and it says where its children run. For a one-off, omit
`role` and describe the work in `goal`. If you name a profile that does not
exist, the refusal lists the ones that do.

A profile may **commit** to an engine, a machine and a placement, or leave any
of the three **open**. What it commits to is binding: your argument does not
override it, and the list above marks which fields each profile leaves open so
you can tell before you are refused. What it leaves open is yours to answer —
`agent`, `machine` and `placement` on `spawn` — and `list_compute` says what is
installed on which machine and what allowance each subscription has left.

**Most of the time none of that is needed.** Say nothing and a child runs your
own engine, on a machine Firetower picks that the engine is installed on, on
the owner's default subscription. Answer an open field only when the person
asked for something particular, or when a refusal told you to.

### A child that runs out of allowance

A child can stop because its subscription hit a usage limit. You are a
different session on a different allowance, so you are still running and can
do something about it — `children` with `switch` moves it onto another
subscription and carries it on from where it stopped. **Only once a limit has
actually stopped it.** A child still working on a subscription that looks close
to its limit is a child to leave alone.

Whether you may is the child's profile's decision, and the list above says
which of them allow it. A profile that says to wait for a person refuses the
switch; one that allows a subscription change refuses an account on another
engine; one that allows both takes either. The refusal names what is wrong, so
you need not guess.

Whether you *should* is this profile's own decision, and it is in your
instructions: either re-route a spent child yourself, or stop and put the
choice to the person. **If you are to ask, compose the question properly.**
`list_compute` gives each subscription's limits, when each resets, and how old
each reading is — put all three in the description of the option it belongs to,
and say so when a reading is old enough to doubt. A question offering three
bare account names gives somebody no way to choose between them, and they are
being asked precisely because the choice spends real money.";

/// Whether there is anybody to answer a permission prompt.
///
/// An agent that asks a question nobody can hear is worse than one that was
/// never allowed to ask: it waits, and the session looks hung. So the two are
/// one decision, made once, rather than a flag that can be set without the
/// machinery behind it.
#[derive(Debug, Clone)]
pub enum Asking {
    /// Route questions through this tool, configured by this file.
    Ask { tool: String, config: String },
    /// Approve what can be approved without asking, and refuse the rest.
    CannotAsk,
}

/// The identifier an agent is told to call its own session.
///
/// Firetower names sessions with a ULID, so `s_01k…` — and Claude Code will not
/// accept that: it wants a UUID and refuses to start otherwise, which is the
/// kind of thing only a real session tells you.
///
/// Derived from the Firetower id rather than generated, so it is the same every
/// time. That is what lets a session be resumed without having stored anything:
/// the name is recomputed, not remembered.
///
/// Not a UUIDv5 — that is defined over SHA-1 and this is SHA-256 — so it is
/// stamped as version 8, which is the one reserved for exactly this.
pub fn agent_session_uuid(session_id: &str) -> String {
    use sha2::{Digest, Sha256};

    let digest = Sha256::new()
        .chain_update(b"firetower/agent-session/")
        .chain_update(session_id.as_bytes())
        .finalize();

    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    // Version 8, custom.
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    // Variant 1, the usual one.
    bytes[8] = (bytes[8] & 0x3f) | 0x80;

    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// What a host reported about an agent, last time we asked.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentPresence {
    pub kind: Agent,
    pub installed: bool,
    /// Whatever the binary printed, when it's there.
    pub version: Option<String>,
    /// `None` when the agent offers no way to ask without starting it.
    pub logged_in: Option<bool>,
    /// Who it's logged in as, when it will say. Shown so you can tell which
    /// account a host is using before it starts spending against it.
    pub account: Option<String>,
}

impl Agent {
    /// How to ask whether this agent is signed in, without starting it.
    ///
    /// `None` means it offers no such command, and the honest answer is that
    /// we don't know until a session runs.
    pub fn auth_status_command(&self) -> Option<&'static [&'static str]> {
        match self {
            Agent::ClaudeCode => Some(&["auth", "status"]),
            // pi has one — `pi auth check` — and it is unusable here, because
            // it requires `--provider` or `--model` and neither is known until
            // a connection names one. A command that cannot be run without an
            // answer we do not have is the same as no command.
            Agent::Codex | Agent::KimiCode | Agent::CursorAgent | Agent::Pi | Agent::Shell => None,
        }
    }

    /// The command you run on your own machine to get a token, and the
    /// variable the agent reads it from.
    ///
    /// Signing in needs a browser, so it happens where you are rather than on
    /// a server. What crosses the gap is the token — obtained once, used by
    /// every host, instead of a separate sign-in on each one.
    pub fn token_setup(&self) -> Option<(&'static str, &'static str)> {
        match self {
            Agent::ClaudeCode => Some(("claude setup-token", "CLAUDE_CODE_OAUTH_TOKEN")),
            Agent::Codex | Agent::KimiCode | Agent::CursorAgent | Agent::Pi | Agent::Shell => None,
        }
    }

    /// Whether this one signs a machine in rather than handing you a token.
    ///
    /// The other half of [`token_setup`](Agent::token_setup), and deliberately
    /// not its negation: an agent could offer both, or neither. Codex has no
    /// command that prints a credential, so the only way to get one is to let a
    /// machine ask for it and approve that from a browser.
    ///
    /// Cursor's browser link has no short code; this predicate also covers
    /// that worker-mediated login flow. Separate from
    /// [`speaks_a_protocol`](Agent::speaks_a_protocol) because
    /// they answer different questions. Signing in is worth offering before
    /// there is a driver to use it — it is the longer half of the setup, and
    /// nothing about it depends on being able to start a session yet.
    ///
    /// Exhaustive rather than a `matches!` for the reason given on
    /// [`needs_credential`](Agent::needs_credential): a new variant must be
    /// made to answer this rather than inherit an answer.
    pub fn signs_in_with_a_code(&self) -> bool {
        match self {
            Agent::Codex | Agent::KimiCode | Agent::CursorAgent => true,
            // **False because Firetower does not offer pi's own sign-in yet,
            // not because it has none.** pi ships eight device-code logins,
            // and all of them except GitHub Copilot are meant to be offered.
            // This answer is what makes a connection require a pasted key, so
            // flipping it before there is somewhere to put what a login
            // returns would refuse every key connection.
            //
            // It flips when Phase 1 lands the vault round trip of pi's
            // `auth.json`.
            Agent::Pi => false,
            Agent::ClaudeCode | Agent::Shell => false,
        }
    }

    /// Environment this agent needs *every* time it is run, probes included.
    ///
    /// Not the session's environment — that carries the home, the skills and
    /// the person's settings. This is the fixed part without which the CLI
    /// does not behave, and it belongs here because the places that run an
    /// agent are not one place: a session launch, a login, a `--version`, an
    /// auth-status question and a readiness check.
    ///
    /// Cursor is why this exists. Its launcher reaches for the macOS Keychain
    /// unless told to use a file, and a worker's keychain is locked — one
    /// started by launchd or sshd has no unlocked login keychain at all. So
    /// `cursor-agent --version` exits 1 with "Your macOS login keychain is
    /// locked" and prints nothing on stdout, which read as "not on the path":
    /// the binary installed into a directory named `unknown`, and the Agents
    /// screen reported it missing from the host it had just been put on.
    ///
    /// `NO_OPEN_BROWSER` belongs to the same set. Nothing Firetower runs is
    /// sitting in front of a browser, and a CLI that opens one on a worker is
    /// opening it on somebody else's machine.
    pub fn env(&self) -> &'static [(&'static str, &'static str)] {
        match self {
            Agent::CursorAgent => &[
                ("AGENT_CLI_CREDENTIAL_STORE", "file"),
                ("NO_OPEN_BROWSER", "1"),
            ],
            // pi asks pi.dev whether a newer release exists when it starts.
            // Firetower decides which version a host runs — see
            // `ft_worker::runtime` — so the question has no answer anybody
            // here can act on, and asking it puts a network call in front of
            // every `--version` probe on a machine that may have no egress.
            Agent::Pi => &[("PI_SKIP_VERSION_CHECK", "1")],
            Agent::ClaudeCode | Agent::Codex | Agent::KimiCode | Agent::Shell => &[],
        }
    }

    /// Whether `/usage` is this agent's own bookkeeping command.
    ///
    /// Gates the metering probe in `ft_worker::acp`. The advertised command
    /// list is not enough on its own, because not every agent's list is only
    /// its own built-ins: Kimi advertises what it answers itself, while Cursor
    /// advertises `copy-request-id` plus **every slash command and skill it
    /// found in the project and the home**. So a skill somebody named `usage`
    /// would look exactly like Kimi's built-in, and the probe would stop being
    /// bookkeeping and become a real prompt — Cursor passes an unrecognised
    /// slash command to the model — billed, unjournalled, after every reply.
    ///
    /// Verified against `cursor-agent 2026.09.28-64d2043`: its ACP adapter
    /// reports no usage of any kind. `/usage` there is a terminal screen drawn
    /// from the dashboard service, and the protocol never sees it.
    ///
    /// So this answers "is `/usage` a question we may ask silently", and only
    /// an agent that documents one says yes.
    pub fn answers_usage_command(&self) -> bool {
        match self {
            Agent::KimiCode => true,
            // pi needs no probe: it reports the whole bill on the wire, on
            // every `message_end`, including a price in dollars. Asking would
            // be a second, worse source for a number already in hand.
            Agent::ClaudeCode | Agent::Codex | Agent::CursorAgent | Agent::Pi | Agent::Shell => {
                false
            }
        }
    }

    /// The file this agent keeps its credential in, for the ones that use a
    /// file rather than a variable.
    ///
    /// Relative to the agent's own directory — see
    /// [`home_var`](Agent::home_var), which is how it is told where that is.
    /// A file rather than a variable is not a worse arrangement, only a
    /// different one: it still travels from the vault per session and is still
    /// gone when the workspace is.
    /// Whether the stored credential is a set of files rather than one.
    ///
    /// Codex keeps everything in `auth.json`, so one file round-trips it. Kimi
    /// splits the same thing in two — `config.toml` names the provider and
    /// `credentials/<hash>.json` holds the tokens — and the hash is not a name
    /// anything can predict. So it travels as a JSON object of path to
    /// contents, written back out under the agent's home exactly as found.
    ///
    /// Exhaustive for the reason given on
    /// [`needs_credential`](Agent::needs_credential).
    pub fn credential_bundle(&self) -> bool {
        match self {
            Agent::KimiCode => true,
            Agent::ClaudeCode | Agent::Codex | Agent::CursorAgent | Agent::Pi | Agent::Shell => {
                false
            }
        }
    }

    pub fn credential_file(&self) -> Option<&'static str> {
        match self {
            Agent::Codex => Some("auth.json"),
            Agent::CursorAgent => Some(".cursor/auth.json"),
            // pi keeps one in `auth.json` under its agent directory, and
            // Firetower deliberately never writes it: a key reaches pi through
            // the environment instead, so nothing durable is left on the host.
            Agent::ClaudeCode | Agent::KimiCode | Agent::Pi | Agent::Shell => None,
        }
    }

    /// The variable that points this agent at a directory of its own.
    ///
    /// Given one per session, so that what an agent writes about one session —
    /// its credential above all — cannot be read by the next.
    pub fn home_var(&self) -> Option<&'static str> {
        match self {
            Agent::Codex => Some("CODEX_HOME"),
            Agent::KimiCode => Some("KIMI_CODE_HOME"),
            Agent::CursorAgent => Some("HOME"),
            // Settings, credentials, project-trust decisions and — unless it
            // is told otherwise — the session store, all under one directory.
            // `--agent-dir` beats it, and nothing passes that flag.
            Agent::Pi => Some("PI_CODING_AGENT_DIR"),
            Agent::ClaudeCode | Agent::Shell => None,
        }
    }

    /// Where a session's own skills go, and how this agent is pointed at them.
    ///
    /// One shape for all three — *a directory of skill bundles belonging to one
    /// session* — because a workspace holds several sessions, each with its own
    /// agent and its own selection. Project scope was the obvious first answer
    /// and is wrong for exactly that reason: `.claude/skills` beside the
    /// checkouts is shared by every agent in the place.
    ///
    /// Verified against the real CLIs rather than their documentation:
    ///
    /// * **Claude Code** has no home of its own here, so the directory is named
    ///   on the command line with `--add-dir`. A skill under
    ///   `<root>/.claude/skills/<name>/` is loaded for that session and no
    ///   other. `CLAUDE_CONFIG_DIR` would also work and is not used: it hides
    ///   the host's own `~/.claude`, which is a bigger change than this needs.
    /// * **Codex** and **Kimi** already get a home per session, so `skills/`
    ///   inside it is per session for free.
    /// * **Cursor Agent** scans a fixed table of `<config>/skills` directories
    ///   — `.cursor`, `.claude`, `.codex`, `.grok`, `.agents` — under both the
    ///   project root and the home directory. The project root is somebody's
    ///   checkout and is shared by every session in the workspace, so the home
    ///   is the one that is per session; `.cursor/skills` is its own name among
    ///   those five rather than a borrowed one.
    pub fn skills_home(&self) -> Option<SkillsHome> {
        match self {
            Agent::ClaudeCode => Some(SkillsHome::AddedDirectory),
            Agent::Codex | Agent::KimiCode => Some(SkillsHome::AgentHome("skills")),
            Agent::CursorAgent => Some(SkillsHome::AgentHome(".cursor/skills")),
            // pi discovers skills from a user directory, a project one, the
            // `.agents/skills` locations and a repeatable `--skill`, so more
            // than one shape here would fit — and its own reference does not
            // name the user directory's path.
            //
            // **And answering it alone would land them half.** The directory
            // would reach the model, and a skill it then opened would show in
            // the transcript as an ordinary file read: the item's kind is
            // decided from the tool's name when the call opens — `read`, so
            // `ItemKind::FileRead` — and the `skill` key only arrives later,
            // once the arguments have streamed. `PiNormaliser` already passes
            // those through `normalise::skill_reached_for`, so the *name*
            // would be there under a card that says somebody read a file.
            // That is the shape `AcpNormaliser::is_a_skill` exists to fix, and
            // it is worse than not offering skills at all, because it looks
            // like it works.
            //
            // Both reasons point the same way, and the second is the one that
            // makes deferring right rather than merely careful.
            Agent::Pi | Agent::Shell => None,
        }
    }

    /// Where a plugin goes for this agent. See [`PluginsHome`].
    ///
    /// `None` is the shell, which reads nothing — the same answer
    /// [`Agent::skills_home`] gives it, and for the same reason.
    pub fn plugins_home(&self) -> Option<PluginsHome> {
        match self {
            Agent::ClaudeCode => Some(PluginsHome::AddedDirectory),
            // pi has no plugin concept of its own, so a bundle is taken
            // apart the way it is for the other three. Answered because
            // **every engine that runs an agent has to name somewhere** —
            // `every_engine_has_an_answer_for_where_a_plugin_goes` allows
            // exactly one `None`, and it is the shell, which reads nothing.
            // A location is not a feature, and declining to give one would
            // weaken that guard for the next harness rather than keep this
            // change small.
            Agent::Codex | Agent::KimiCode | Agent::CursorAgent | Agent::Pi => {
                Some(PluginsHome::Decomposed)
            }
            Agent::Shell => None,
        }
    }

    /// The variable that carries a metered key, for the other mode.
    pub fn api_key_var(&self) -> Option<&'static str> {
        match self {
            Agent::ClaudeCode => Some("ANTHROPIC_API_KEY"),
            Agent::Codex => Some("OPENAI_API_KEY"),
            // **One name, and deliberately not a provider's own.** pi is the
            // harness whose models span providers rather than one plan, and it
            // reads each provider's key from that provider's own variable —
            // `OPENROUTER_API_KEY`, `ANTHROPIC_API_KEY`, and thirty more. A
            // connection now carries *which* provider it is for
            // ([`crate::connections::Connection`]), so this name no longer has
            // to encode one, and naming a provider's variable here would be
            // worse than neutral: pi would read the key straight out of the
            // environment and the connection's own configuration would never
            // be consulted.
            //
            // It stays a single fixed name on purpose. Two other places refuse
            // a repository variable that would shadow this one, and a name
            // that varied per connection would have to be threaded through
            // both.
            Agent::Pi => Some("PI_PROVIDER_KEY"),
            Agent::KimiCode | Agent::CursorAgent | Agent::Shell => None,
        }
    }

    /// What a home directory this agent has never run in needs, so that it
    /// starts working instead of asking questions.
    ///
    /// A CLI written for a person at a keyboard has a first run: pick a theme,
    /// pick how you sign in, confirm you trust this folder. Every one of those
    /// is reasonable in a terminal and useless here — nobody is watching the
    /// pane when a session starts, and the first screen offers to sign you in
    /// even though the token was handed over and works. It reads as broken
    /// authentication and isn't.
    ///
    /// A fresh home is not a container thing. A server added over ssh has one
    /// too, which is why this is answered by the worker on whatever host it is
    /// about to launch on rather than baked into an image.
    ///
    /// Returns where the answers go, relative to the home directory, and what
    /// they are. See [`FirstRun`] for how they are applied — additively, and
    /// never over something already there.
    pub fn first_run(&self, workspace: &str) -> Option<FirstRun> {
        match self {
            Agent::ClaudeCode => Some(FirstRun {
                file: ".claude.json",
                within: Settles::InTheAccountsHome,
                answers: vec![
                    // Skips the theme picker and the "select login method"
                    // screen — the one that reads as a rejected token.
                    (vec!["hasCompletedOnboarding".into()], true),
                    // And the folder it is about to work in is one Firetower
                    // just checked out, so the trust prompt has one answer.
                    (
                        vec![
                            "projects".into(),
                            workspace.to_string(),
                            "hasTrustDialogAccepted".into(),
                        ],
                        true,
                    ),
                ],
            }),
            // pi's experimental first-run setup is the one thing it would stop
            // and ask, and its only question is whether to share analytics.
            // v1.8.0 already defaults `enableAnalytics` to false, so this is
            // belt and braces rather than a fix — written down so that a
            // release which changes the default cannot change what a Firetower
            // session shares, and so the setup never appears at all.
            //
            // `InTheAgentsHome` is load-bearing: pi reads `settings.json`
            // under `PI_CODING_AGENT_DIR`, and the same file in `$HOME` is
            // somebody's dotfiles.
            //
            // **And `ft_worker::pi::pin` writes that file again, whole, after
            // this does.** The two agree today — both say `enableAnalytics:
            // false` — and if they ever stop agreeing, `pin` is the one pi
            // reads: it runs immediately before each of pi's three reads of
            // that directory, and it rewrites rather than merges. An answer
            // added here and not there would be written and then silently
            // dropped.
            Agent::Pi => Some(FirstRun {
                file: "settings.json",
                within: Settles::InTheAgentsHome,
                answers: vec![(vec!["enableAnalytics".into()], false)],
            }),
            // Not because they don't have one, but because nobody has worked
            // out what it wants. An unanswered first run costs a keypress.
            Agent::Codex | Agent::KimiCode | Agent::CursorAgent | Agent::Shell => None,
        }
    }

    /// Which of this agent's hooks Firetower wants to hear about.
    ///
    /// Empty for an agent with no hooks, and that is the honest answer rather
    /// than a gap: a session running Codex cannot be known to have stopped, so
    /// it should say so instead of showing a status that is a guess.
    pub fn hooks(&self) -> &'static [&'static str] {
        match self {
            Agent::ClaudeCode => &[
                // Blocked on a person: a permission prompt, an idle prompt, an
                // MCP server asking something.
                "Notification",
                "Elicitation",
                // The same block as a notification, with the detail attached:
                // which tool, and its arguments.
                "PermissionRequest",
                // Finished a turn, and what it finished with.
                "Stop",
                // The turn ended on an API error — a rate limit, an expired
                // credential. The case this product exists to route to you.
                "StopFailure",
                // Working again, without anybody having to guess. Both are
                // needed: answering a permission prompt is not submitting a
                // prompt, so only the tool call that follows says the agent
                // resumed.
                "UserPromptSubmit",
                "PreToolUse",
                // It exited. Currently invisible, which leaves a session
                // claiming to be working forever.
                "SessionEnd",
            ],
            // No hooks. See `status_for` — nothing will move these off
            // `Working` and the interface should admit that.
            //
            // pi has no hook mechanism of this shape at all. What it has is an
            // extension, which is a different arrangement and arrives with
            // approvals rather than here.
            Agent::Codex | Agent::KimiCode | Agent::CursorAgent | Agent::Pi | Agent::Shell => &[],
        }
    }

    /// The file, under the agent's home, that its hooks are configured in.
    pub fn hooks_file(&self) -> Option<&'static str> {
        match self {
            Agent::ClaudeCode => Some(".claude/settings.json"),
            Agent::Codex | Agent::KimiCode | Agent::CursorAgent | Agent::Pi | Agent::Shell => None,
        }
    }

    /// How long this agent may take to answer `--version`.
    ///
    /// **Every probe that asks whether an agent is there asks it this way**,
    /// and until now they all allowed three seconds, which was generous:
    /// `claude`, `codex` and `kimi` answer in hundredths. pi does not. It is a
    /// 103 MB bun-compiled binary, ad-hoc signed, with **25,107 page hashes**
    /// in its code directory — and the first execution of a given inode has
    /// all of them validated before it runs. Measured at **22.4 s against
    /// 0.49 s of CPU** on a machine at load 115, and **5.6 s against 0.21 s**
    /// on the same machine idle: the wait is the kernel and `syspolicyd`
    /// rather than this process, so its size is set by what else the host is
    /// doing. Warm, once validated, it is 0.3–3.5 s. `git --version` on the
    /// same machine in the same seconds was 0.02 s.
    ///
    /// Three seconds is therefore a limit pi fails at *warm* under load, and
    /// fails outright whenever the validation has not been done: a host that
    /// has just installed it, or any host since its last reboot, because that
    /// cache does not survive one.
    ///
    /// What that cost, before this existed: the Agents screen reporting pi
    /// missing from the host it had just been put on, and a session refusing
    /// to relaunch with "this environment is not ready". Which is Cursor
    /// Agent's failure again — see `docs/adding-an-agent.md` — reached by a
    /// different road.
    ///
    /// **Per agent rather than raised for everybody.** A longer limit
    /// everywhere would make every host pay pi's cost on every probe of every
    /// agent. And it is close to free where it is not needed: an agent that is
    /// *missing* fails to spawn at once rather than waiting this out, so the
    /// only thing a generous limit delays is a binary that is present and
    /// hung — which no shorter limit tells apart from a cold start anyway.
    ///
    /// **Sized against the worst measured figure, not the median**, because the
    /// median was never the problem: at three seconds, relaunching a pi session
    /// on a real worker took *seven attempts* to get through. A roughly
    /// one-in-seven success rate is worse than a hard failure — it cannot be
    /// reproduced on demand, so it gets closed as flaky.
    ///
    /// The numbers it is sized against, so a later reader can tell a
    /// regression from a slower host:
    ///
    /// * a real worker, 15 runs of `pi --version`: **0.7 s – 38 s**, seven over
    ///   3 s, three over 10 s, cold start ≈ 19 s;
    /// * a macOS laptop at load ≈ 115, 12 warm runs: 0.34 – 3.50 s, median
    ///   ≈ 1.9 s; and **22.4 s on a first execution**, of which 0.5 s was user
    ///   and system time — 5.6 s for the same first execution with the machine
    ///   idle. An earlier reading of that figure called it 103 MB being read
    ///   off disk; the CPU ratio says otherwise, and the signature validation
    ///   above is what it actually is.
    ///
    /// **It cannot simply be sized past the worst case, and that is the point
    /// worth carrying.** The control plane bounds both of these probes at
    /// `fleet::PROBE_TIMEOUT`, thirty seconds, and that constant's comment
    /// states the invariant as a requirement on this side: *"anything the
    /// worker bounds per-request … has to be bounded below this, or its reason
    /// is swallowed by the timeout here and the person is told the host went
    /// quiet when it was busy telling us exactly what went wrong."* A
    /// ninety-second answer here would be read on the screen as the whole
    /// machine having gone silent, which is a worse lie than the one it
    /// replaced.
    ///
    /// Twenty seconds is therefore what fits: inside the invariant, with room
    /// for the round trip and for the other four agents. It is **not** enough
    /// for a first execution, and no number under thirty could be — the
    /// validation alone is 21.5–22.4 s. That case is closed by not needing the
    /// answer: `agents::probe` and `readiness::check` fall back to the version
    /// recorded when Firetower installed the agent, which cannot time out. A
    /// timeout here stopped being a verdict and became a slow path, which is
    /// what makes the first probe after a reboot a slow success rather than a
    /// host reported as missing an agent it is running.
    ///
    /// The **install** has no such ceiling and must not fall back, because it
    /// reads the version to name the directory — see
    /// `ft_worker::runtime::INSTALL_PATIENCE`.
    pub fn probe_patience(&self) -> std::time::Duration {
        let seconds = match self {
            Agent::Pi => 20,
            Agent::ClaudeCode
            | Agent::Codex
            | Agent::KimiCode
            | Agent::CursorAgent
            | Agent::Shell => 3,
        };
        std::time::Duration::from_secs(seconds)
    }

    /// Whether this one will *run a command* to get its key rather than read
    /// one out of its environment.
    ///
    /// **The environment is a command line.** A session's variables reach its
    /// pane as `tmux new-session … -e K=V … env 'K=V' …`, so a key handed over
    /// that way is in `argv` twice and in `ps` for the life of the session,
    /// readable by anything on the machine — including whatever the agent in
    /// that workspace decides to run. Every harness here but one reads its key
    /// from a variable and there is nowhere else to put it.
    ///
    /// pi is the exception: `models.json` takes `apiKey: "!command"` and reads
    /// the command's standard output. So its key stops at the worker daemon
    /// and what travels is the path of a script — see `ft_worker::keyserver`.
    ///
    /// Exhaustive, because the wrong answer here is a key in `ps` and nothing
    /// that says so.
    pub fn key_through_a_command(&self) -> bool {
        match self {
            Agent::Pi => true,
            Agent::ClaudeCode
            | Agent::Codex
            | Agent::KimiCode
            | Agent::CursorAgent
            | Agent::Shell => false,
        }
    }

    /// Whether this one answers a setting change, rather than taking it on the
    /// next turn.
    ///
    /// Named by what it does with a pick and not by its protocol: these are
    /// told over an RPC, answer with what is now in force or with a reason,
    /// and the request fails when they refuse — so the picker must wait for
    /// the answer and show what the harness confirmed. The others are told as
    /// part of the next turn, there is nothing to wait for, and a picker that
    /// waited would sit on the old value until somebody sent a message.
    ///
    /// **Read by the clients through `AgentView`, never restated there.** This
    /// was three names in an `if` inside the desktop composer. pi was missing
    /// from it, so a pi session took the optimistic path: a model pi had
    /// *rejected* sat in the picker over a session running something else, and
    /// nothing failed — not the compiler, not a test, not a grep for three
    /// names. A client that keeps its own list of which harnesses do what is
    /// the third class of silent omission, after the wildcard and the
    /// plausible default, and the worst of the three because the server
    /// already knows the answer. See `docs/adding-an-agent.md`.
    ///
    /// Exhaustive, because the wrong answer here is a picker claiming a value
    /// the harness refused.
    pub fn confirms_a_change(&self) -> bool {
        match self {
            Agent::KimiCode | Agent::CursorAgent | Agent::Pi => true,
            // Claude Code is told on its command line, once, and Codex carries
            // its settings on the turn — neither has an answer to wait for.
            // Shell has no settings at all.
            Agent::ClaudeCode | Agent::Codex | Agent::Shell => false,
        }
    }

    /// Whether this one needs a directory of its own even when there is no
    /// credential to put in it.
    ///
    /// For the others the question never comes up: the home is made because a
    /// credential has to be written into it, so an agent with no account
    /// selected has nothing to isolate and gets nothing. pi keeps more than a
    /// credential there — project-trust decisions, its settings, its session
    /// store, and the provider configuration a connection will write — so a
    /// session that is not given one silently falls back to `~/.pi/agent`,
    /// shared with every other session on the host and with whoever owns the
    /// machine. Shared state is the thing [`home_var`](Agent::home_var)
    /// exists to prevent, so it cannot be contingent on having a secret.
    pub fn needs_a_home_of_its_own(&self) -> bool {
        match self {
            Agent::Pi => true,
            Agent::ClaudeCode
            | Agent::Codex
            | Agent::KimiCode
            | Agent::CursorAgent
            | Agent::Shell => false,
        }
    }
}

/// Questions to answer in an agent's own configuration before it runs.
///
/// This reaches into another program's private file, which is worth being
/// honest about: the shape is undocumented and can change under us. What that
/// costs if it does is the first-run prompt coming back — visible, and harmless
/// next to the alternative, which is every new host greeting you with a login
/// screen you can't act on.
///
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstRun {
    /// Relative to [`FirstRun::within`].
    pub file: &'static str,
    /// Each answer is the path of keys to walk and the value at the end of it.
    /// Everything asked so far is a yes or a no, hence `bool`; widen it when
    /// something needs otherwise.
    pub answers: Vec<(Vec<String>, bool)>,
    /// Which directory [`FirstRun::file`] is inside.
    pub within: Settles,
}

/// Where an agent's first-run answers go.
///
/// **This used to be assumed and the assumption was `$HOME`.** It is right for
/// Claude Code, which has no directory of its own here, and wrong for every
/// agent that does: a file named for pi would have landed beside somebody's
/// dotfiles instead of under `PI_CODING_AGENT_DIR`, where pi reads it — and
/// nothing would have said so, because an answered question that was never
/// asked looks exactly like one that was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settles {
    /// The home directory of whoever runs the agent.
    InTheAccountsHome,
    /// The per-session directory [`Agent::home_var`] points at.
    InTheAgentsHome,
}

/// A repository Firetower can cut worktrees from.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub id: RepoId,
    /// Whose it is. Always `u/<slug>`, and never anything else.
    ///
    /// Unlike a machine or a workspace, this one does not move. What opens a
    /// repository is the token of whoever connected it, so the row is theirs
    /// in the strong sense: `may_share` refuses to file a personal path
    /// anywhere, for administrators as much as anybody, and removing somebody
    /// destroys these rather than handing them on.
    ///
    /// Two people working on one codebase is two rows, each with its own setup
    /// script and its own variables. That is what the unique constraint on
    /// `(org_id, remote, path)` is for.
    pub path: ResourcePath,
    /// `acme/backend`
    pub slug: String,
    /// Where the worker clones from.
    pub remote: String,
    /// Which git host it was connected from.
    ///
    /// Absent for a remote somebody pasted, and absent for every row that
    /// predates there being more than one host — in both cases the host is
    /// worked out from the remote's hostname when it is needed. It earns its
    /// keep the moment two hosts share a hostname: with a personal and a work
    /// account both on github.com, the remote alone cannot say which token
    /// opens this repository, and this can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    /// The trunk, once something has read the remote.
    ///
    /// Absent until then: a repository can be connected while no worker is
    /// reachable, and the first session to clone it fills this in.
    #[serde(default)]
    pub default_branch: Option<String>,
    /// Runs once per session before the agent starts.
    pub setup: Option<String>,
    /// Where to write this repository's variables in the workspace.
    ///
    /// Absent for most: the environment is enough for anything that reads
    /// `process.env`. Present — usually `.env` — for tooling that only reads
    /// files, and then it is written before setup runs and excluded from git.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_file: Option<String>,
    /// The names of the variables held for it, never the values.
    ///
    /// Derived per request from the vault rather than stored, so that a screen
    /// can say what a session will bring without opening anything.
    #[serde(default)]
    pub env: Vec<String>,
}

/// One thing in a workspace directory.
///
/// Enough to draw a row and decide what to do with it, and nothing about where
/// it is: paths are the caller's, resolved against the workspace on the machine
/// that holds it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    pub directory: bool,
    /// Zero for a directory — counting what is inside would mean walking it.
    pub size: u64,
    pub modified: Option<chrono::DateTime<chrono::Utc>>,
    /// Shown, never followed. A repository can contain a link to `/`, and a
    /// listing that followed one would be a file browser for the whole machine.
    pub link: bool,
}

/// What is in a workspace that isn't safely elsewhere yet.
///
/// The thing that makes ending a session a decision rather than a gamble.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkSummary {
    pub branch: String,
    /// Files changed but not committed.
    pub uncommitted: u32,
    /// Commits the remote hasn't got.
    pub ahead: u32,
    /// Whether this branch exists on the remote at all.
    pub pushed: bool,
    /// Commits on this branch that its base does not have.
    ///
    /// Not the same question as `ahead`, which switches to measuring against
    /// the upstream the moment a branch is pushed — so a pushed branch holding
    /// nothing reports `ahead: 0` and looks ready to open a pull request from.
    /// This is what says there is something to open one *for*.
    ///
    /// `None` from a worker too old to answer, which is not the same as zero
    /// and must not be drawn as it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commits: Option<u32>,
    /// Whether the base branch does not exist yet.
    ///
    /// True for a session cut from a repository with no commits in it: there
    /// was no trunk to branch from, so this branch is a root of its own and
    /// the counts above are measured from nothing rather than from a base.
    ///
    /// Asked of the refs every time, so it stops being true the moment the
    /// trunk exists — which is what pushing one of these sessions does. The
    /// alternative, remembering it, left whoever read it unable to tell a
    /// trunk that had been created from one whose creation had failed.
    ///
    /// Note this is not the same question as "did the base resolve": a branch
    /// deleted upstream and a mistyped base do not resolve either, and the
    /// worker only reads them as a root when the repository it cut from had no
    /// refs at all. Everything else still fails loudly.
    #[serde(default)]
    pub unborn: bool,
}

/// One checkout's summary, and which checkout it is.
///
/// A session holds any number of them, so a summary on its own no longer says
/// what it is a summary *of*.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CheckoutSummary {
    /// Relative to the workspace. Empty means the checkout is the workspace.
    #[serde(default)]
    pub path: String,
    pub slug: String,
    #[serde(flatten)]
    pub summary: WorkSummary,
    /// Why the numbers above are not to be believed, when they are not.
    ///
    /// A checkout git refused to read — a worktree that is gone, a directory
    /// that was never a repository — used to be left out of the answer
    /// entirely, with only a line in the worker's log. The control plane then
    /// had nothing for that row and filled it with zeros, and zero is what a
    /// finished session looks like. Sent instead, so the sentence git gave
    /// reaches whoever is looking at the workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
}

/// A checkout, what is unsaved in it, and where its pull request went.
///
/// What the interface reads to say the next honest thing — per repository, and
/// aggregated across them for the one button in the header.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CheckoutWork {
    #[serde(default)]
    pub path: String,
    pub slug: String,
    pub branch: String,
    pub base: String,
    /// What is edited and not committed, or `None` when nobody could find out.
    ///
    /// **Absent is not zero, and the difference is the whole point of this
    /// type.** A host that had stopped answering used to arrive here as zeros,
    /// and zero is exactly what a finished session looks like — so a worker
    /// nobody could reach was drawn as a workspace with nothing left to do,
    /// and the agent's afternoon of uncommitted work was reported as "Nothing
    /// has changed." An option makes that particular lie unrepresentable:
    /// every reader has to say what it does when the answer is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncommitted: Option<u32>,
    /// Commits this branch has that its upstream does not. `None` as above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u32>,
    /// Whether the branch has an upstream at all. `None` as above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pushed: Option<bool>,
    /// Commits on this branch that its base does not have. See
    /// [`WorkSummary::commits`]; `None` means the worker did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commits: Option<u32>,
    /// Whether the base branch does not exist yet. See
    /// [`WorkSummary::unborn`].
    ///
    /// What makes the one control say "push `main`" instead of "open a pull
    /// request" — there is nothing on the far end to open one against, and a
    /// button that could only be refused is worse than one that names the step
    /// it will actually take. False again once the trunk is there, which puts
    /// the session back on the ordinary sequence with nothing to unwind.
    #[serde(default)]
    pub unborn: bool,
    /// Where its pull request is, once it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<String>,
    /// What became of that request, last time anybody asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_state: Option<crate::session::PullState>,
    /// Why this repository is not checked out, when it is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
}

/// Something that happened, recorded by the worker that it happened on.
///
/// Sessions are a projection of these, never the other way round.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    /// Monotonic per worker. This is the resume cursor.
    pub seq: i64,
    pub session_id: SessionId,
    pub kind: EventKind,
    pub at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type")]
pub enum EventKind {
    SessionCreated {
        repo: String,
        prompt: String,
    },
    HostSelected {
        host: String,
        detail: String,
    },
    /// A step is under way. Every other event here is a *completion*, which is
    /// why a session that spent eight minutes fetching a repository looked
    /// frozen: nothing had happened yet, so nothing had been said.
    StepStarted {
        step: Step,
    },
    /// How a step is getting on, while it is still going. Sent sparingly — one
    /// line replacing the last, not a log.
    StepProgress {
        step: Step,
        detail: String,
    },
    RepoFetched {
        detail: String,
    },
    WorktreeAdded {
        branch: String,
        /// Which repository, when a session has more than one.
        ///
        /// Absent from a worker that predates a session holding more than one,
        /// and from a session that holds exactly one — in both cases there is
        /// nothing to disambiguate.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<String>,
        /// The name asked for, when it is not the name granted.
        ///
        /// Two sessions started from the same prompt want the same branch, so
        /// the second is numbered. That is worth saying: the branch is what a
        /// pull request is opened from, and finding out it was renamed by
        /// reading the pull request is finding out too late.
        ///
        /// Renamed explicitly: this enum carries no `rename_all`, and every
        /// other field in it happens to be one word, so it is the first that
        /// would otherwise have reached the API as snake_case.
        #[serde(rename = "askedFor", default, skip_serializing_if = "Option::is_none")]
        asked_for: Option<String>,
    },
    WorkspaceStarted {
        detail: String,
    },
    SetupFinished {
        detail: String,
    },
    TmuxOpened {
        name: String,
    },
    AgentLaunched {
        agent: Agent,
    },
    StatusChanged {
        status: SessionStatus,
        /// Why, when whatever changed it knows.
        ///
        /// The agent's own words: the permission it is asking for, the last
        /// thing it said before finishing, the error that stopped it. Without
        /// this a blocked session is a red dot you have to open a terminal to
        /// understand, which is most of the cost of being interrupted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    Failed {
        code: String,
        message: String,
    },
}

/// One stage of bringing a session up.
///
/// The point of naming them is that the whole list is knowable *before* any of
/// it runs — so a session can show what it is going to do the moment it is
/// created, rather than assembling a shape out of events as they arrive. A step
/// nobody has reached yet is still worth showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum Step {
    /// Clone or refresh the mirror. The long one, and the one that fails.
    Fetch,
    /// Cut this session's own branch and worktree from it.
    Worktree,
    /// A plain directory, for an agent running without a repository.
    Workspace,
    /// The repository's own setup command, if it has one.
    Setup,
    /// Start the agent under tmux.
    Launch,
}

impl Step {
    /// What the screen calls it, in the present tense — these are read while
    /// they are happening.
    pub fn label(&self) -> &'static str {
        match self {
            Step::Fetch => "Fetching the repository",
            Step::Worktree => "Creating the worktree",
            Step::Workspace => "Making the workspace",
            Step::Setup => "Running setup",
            Step::Launch => "Starting the agent",
        }
    }

    /// Everything this session will do, in order.
    ///
    /// Decided once, when the session is created, from what it was asked for.
    /// A bare agent has no repository to fetch and nothing to branch from; a
    /// repository without a setup command skips that too. Showing a step that
    /// will never run is its own kind of lie.
    pub fn plan(has_repo: bool, has_setup: bool) -> Vec<Step> {
        let mut steps = if has_repo {
            vec![Step::Fetch, Step::Worktree]
        } else {
            vec![Step::Workspace]
        };
        if has_setup {
            steps.push(Step::Setup);
        }
        steps.push(Step::Launch);
        steps
    }

    /// The step an event finishes, for a screen matching one to the other.
    ///
    /// Here rather than in the interface so that adding an event and forgetting
    /// to tick a step off is a change in one place.
    pub fn completed_by(event: &EventKind) -> Option<Step> {
        match event {
            EventKind::RepoFetched { .. } => Some(Step::Fetch),
            EventKind::WorktreeAdded { .. } => Some(Step::Worktree),
            EventKind::WorkspaceStarted { .. } => Some(Step::Workspace),
            EventKind::SetupFinished { .. } => Some(Step::Setup),
            EventKind::AgentLaunched { .. } => Some(Step::Launch),
            _ => None,
        }
    }
}

impl EventKind {
    /// Human-readable, for the activity view and logs.
    pub fn label(&self) -> &'static str {
        match self {
            EventKind::SessionCreated { .. } => "Session created",
            EventKind::HostSelected { .. } => "Picked a host",
            // Its own name, so the activity log reads as a sequence of things
            // starting rather than a column of the word "started".
            EventKind::StepStarted { step } => step.label(),
            EventKind::StepProgress { step, .. } => step.label(),
            EventKind::RepoFetched { .. } => "Fetched the repository",
            EventKind::WorktreeAdded { .. } => "Added a worktree",
            EventKind::WorkspaceStarted { .. } => "Started the workspace",
            EventKind::SetupFinished { .. } => "Ran the setup script",
            EventKind::TmuxOpened { .. } => "Opened tmux",
            EventKind::AgentLaunched { .. } => "Launched the agent",
            EventKind::StatusChanged { .. } => "Status",
            EventKind::Failed { .. } => "Failed",
        }
    }
}

#[cfg(test)]
mod step_tests {
    use super::*;

    #[test]
    fn the_plan_matches_what_the_session_will_actually_do() {
        assert_eq!(
            Step::plan(true, true),
            vec![Step::Fetch, Step::Worktree, Step::Setup, Step::Launch]
        );
        assert_eq!(
            Step::plan(true, false),
            vec![Step::Fetch, Step::Worktree, Step::Launch]
        );
        // No repository: nothing to fetch, nothing to branch from.
        assert_eq!(
            Step::plan(false, false),
            vec![Step::Workspace, Step::Launch]
        );
        assert_eq!(
            Step::plan(false, true),
            vec![Step::Workspace, Step::Setup, Step::Launch]
        );
    }

    #[test]
    fn every_plan_ends_by_starting_the_agent() {
        for (repo, setup) in [(true, true), (true, false), (false, true), (false, false)] {
            assert_eq!(Step::plan(repo, setup).last(), Some(&Step::Launch));
        }
    }

    /// Every step has to be tickable by something, or the checklist waits on it
    /// forever.
    #[test]
    fn each_step_has_an_event_that_finishes_it() {
        let finishers = [
            EventKind::RepoFetched {
                detail: String::new(),
            },
            EventKind::WorktreeAdded {
                branch: String::new(),
                repo: None,
                asked_for: None,
            },
            EventKind::WorkspaceStarted {
                detail: String::new(),
            },
            EventKind::SetupFinished {
                detail: String::new(),
            },
            EventKind::AgentLaunched {
                agent: Agent::Shell,
            },
        ];

        for step in [
            Step::Fetch,
            Step::Worktree,
            Step::Workspace,
            Step::Setup,
            Step::Launch,
        ] {
            assert!(
                finishers
                    .iter()
                    .any(|e| Step::completed_by(e) == Some(step)),
                "nothing finishes {step:?}"
            );
        }
    }

    #[test]
    fn an_event_that_is_not_a_completion_ticks_nothing_off() {
        assert_eq!(
            Step::completed_by(&EventKind::StepStarted { step: Step::Fetch }),
            None,
            "starting a step is not finishing it"
        );
        assert_eq!(
            Step::completed_by(&EventKind::Failed {
                code: "SetupFailed".into(),
                message: "no".into()
            }),
            None
        );
    }
}

#[cfg(test)]
mod launch_tests {
    use super::*;

    #[test]
    fn a_session_started_on_a_shell_still_decodes() {
        // Shell is no longer offered, and rows that already say so must keep
        // reading. Dropping it from the list of choices is not the same as
        // dropping it from the vocabulary.
        assert_eq!(Agent::from_name("Shell"), Some(Agent::Shell));
        assert!(!Agent::all().contains(&Agent::Shell));
        assert!(Agent::every().contains(&Agent::Shell));
    }

    /// Both of the agents on offer can be driven. Nothing else can be started
    /// at all now, so this is the whole of what "supported" means.
    #[test]
    fn everything_offered_speaks_a_protocol() {
        for agent in Agent::all() {
            assert!(agent.speaks_a_protocol(), "{agent:?} cannot be driven");
        }
        assert!(!Agent::Shell.speaks_a_protocol());
    }

    /// Only an agent whose `/usage` is its own may be asked one silently.
    ///
    /// Cursor is the case this exists for. It advertises the slash commands
    /// and skills it found on disk next to its single built-in, so "the list
    /// mentions `usage`" is not evidence that asking is free there — a skill
    /// of that name would make the probe a real prompt after every reply.
    #[test]
    fn only_an_agent_whose_usage_command_is_its_own_is_metered() {
        assert!(Agent::KimiCode.answers_usage_command());
        for agent in [
            Agent::ClaudeCode,
            Agent::Codex,
            Agent::CursorAgent,
            Agent::Shell,
        ] {
            assert!(
                !agent.answers_usage_command(),
                "{agent:?} would be asked `/usage` without documenting one"
            );
        }
    }

    /// Which harnesses answer a setting change, stated once so the clients do
    /// not each keep a list.
    ///
    /// The compiler is what stops a sixth harness being omitted —
    /// [`Agent::confirms_a_change`] is exhaustive, so a new variant does not
    /// build without an answer. This is here for the other half of that
    /// failure: somebody clearing the build error by dropping the new variant
    /// into whichever arm is nearest. If you are reading this because it
    /// failed, the question is not which arm is convenient — it is whether
    /// the harness **reports back what is now in force**. If it does, the
    /// picker must show that and nothing sooner.
    #[test]
    fn a_picker_waits_only_for_a_harness_that_answers() {
        for agent in [Agent::KimiCode, Agent::CursorAgent, Agent::Pi] {
            assert!(
                agent.confirms_a_change(),
                "{agent:?} answers a setting change, so a picker must not show a pick it may refuse"
            );
        }
        for agent in [Agent::ClaudeCode, Agent::Codex, Agent::Shell] {
            assert!(
                !agent.confirms_a_change(),
                "{agent:?} has no answer coming, so a picker that waited would sit on the old value"
            );
        }
    }
}

/// Where a session's diff is measured from.
///
/// `Base` is the branch: everything since it left the base, committed or not
/// — what a pull request would carry. `Head` is the working tree: only what
/// is not committed yet — what an editor marks in its file tree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum DiffSince {
    #[default]
    Base,
    Head,
}

/// One file's worth of a unified diff.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    /// The hunks, as git printed them. Empty when only the names were asked
    /// for, and cut short when [`FileDiff::truncated`] is set.
    pub patch: String,
    /// Whether the file was created rather than changed.
    ///
    /// Said here rather than left to be read back out of the patch, because a
    /// names-only answer has no patch to read it out of — and because every
    /// client was running the same regex over a megabyte of text to learn one
    /// bit that the header already knew.
    #[serde(default)]
    pub fresh: bool,
    /// Set when the patch was cut for being too long — never merely because
    /// the caller asked for names and got no patch at all.
    ///
    /// `added` and `removed` still count the whole file, because they are what
    /// the sheet totals and a total that quietly stopped at a cut is a wrong
    /// number rather than a missing one.
    #[serde(default)]
    pub truncated: bool,
}

/// The most of one file's patch worth sending.
///
/// A generated file, a lockfile or a vendored drop is a single patch that runs
/// to megabytes, and every client that receives one has to hold it, parse it
/// and decide not to draw most of it — on a poll, repeatedly. A quarter of a
/// megabyte is far more than anybody reads in a side panel and still enough
/// that an ordinary file is never cut.
pub const MOST_OF_A_PATCH: usize = 256 * 1024;

/// Split a unified diff into files, cutting any one patch that runs too long.
///
/// Done here rather than in the browser: it is a pure function over text, it is
/// the sort of thing that gets subtly wrong, and a test is cheap.
///
/// `cap` is the most of any one file's patch to keep — [`MOST_OF_A_PATCH`] in
/// production, `usize::MAX` where the whole thing is wanted. Cutting happens on
/// a line boundary, so what arrives is always a patch that reads, and the file
/// says so with [`FileDiff::truncated`].
pub fn split_diff(diff: &str, cap: usize) -> Vec<FileDiff> {
    let mut files = Vec::new();

    for chunk in diff.split("\ndiff --git ") {
        let chunk = chunk.trim_start_matches("diff --git ").trim_end();
        if chunk.is_empty() {
            continue;
        }

        let path = path_in(chunk);

        let mut added = 0;
        let mut removed = 0;
        for line in chunk.lines() {
            // `+++` and `---` are the header, not content.
            if line.starts_with("+++") || line.starts_with("---") {
                continue;
            }
            match line.as_bytes().first() {
                Some(b'+') => added += 1,
                Some(b'-') => removed += 1,
                _ => {}
            }
        }

        // Above the first hunk, which is the only place git says so.
        let fresh = chunk
            .split("\n@@")
            .next()
            .unwrap_or(chunk)
            .lines()
            .any(|l| l.starts_with("new file mode"));

        let whole = format!("diff --git {chunk}");
        let (patch, truncated) = cut_to(whole, cap);
        files.push(FileDiff {
            path,
            added,
            removed,
            patch,
            fresh,
            truncated,
        });
    }

    files
}

/// A patch no longer than `cap`, ending where a line ends.
///
/// Cut mid-line and the last row drawn is half a line of code presented as
/// whole, which is worse than saying nothing: a reader cannot tell a cut from
/// the file. So the cut walks back to the last newline inside the budget.
fn cut_to(patch: String, cap: usize) -> (String, bool) {
    if patch.len() <= cap {
        return (patch, false);
    }
    // `cap` is a byte count and patches are text, so the boundary has to be a
    // real one — a multi-byte character straddling it would not be a `str`.
    let mut end = cap.min(patch.len());
    while end > 0 && !patch.is_char_boundary(end) {
        end -= 1;
    }
    let end = patch[..end].rfind('\n').map_or(end, |at| at + 1);
    (patch[..end].to_string(), true)
}

/// The file a chunk is about, as a path the repository can act on.
///
/// Not decoration: the review sheet sends these back as the paths to `git add`,
/// so a name carrying a prefix or a stray tab is a commit that fails with "did
/// not match any files". The `+++`/`---` pair is the dependable answer and most
/// chunks have one — but a binary file, a rename that changed nothing and a
/// mode-only change have no hunks at all, and those are the ones that used to
/// come back as `a/demo.mp4 b/demo.mp4` and could not be committed.
///
/// Everything is read above the first `@@`, because a diff that itself removes
/// a line beginning `--- ` would otherwise look like it had a second header.
fn path_in(chunk: &str) -> String {
    let head = chunk.split("\n@@").next().unwrap_or(chunk);

    // `+++ b/path` is the name after the change, which is the one to show.
    // A deleted file has `+++ /dev/null`, so fall back to the old name.
    let named = |prefix: &str| {
        head.lines()
            .filter_map(|l| l.strip_prefix(prefix))
            .find_map(one_side)
    };
    if let Some(path) = named("+++ ").or_else(|| named("--- ")) {
        return path;
    }

    // A rename or a copy carrying no change has nothing else naming the file.
    if let Some(to) = head.lines().find_map(|l| {
        l.strip_prefix("rename to ")
            .or_else(|| l.strip_prefix("copy to "))
    }) {
        return unquote(to.trim_end());
    }

    // `Binary files a/x and b/x differ`, which is the whole of what git prints
    // for a binary file — the shape every image and video arrives in. Read from
    // the right, so the name after the change wins and a name that contains
    // " and " does not split in the wrong place.
    if let Some(body) = head.lines().find_map(|l| {
        l.strip_prefix("Binary files ")
            .and_then(|b| b.strip_suffix(" differ"))
    }) {
        if let Some((before, after)) = body.rsplit_once(" and ") {
            // A new file is `/dev/null and b/x`, a deleted one `a/x and
            // /dev/null`, so whichever side is a name is the name.
            if let Some(path) = one_side(after).or_else(|| one_side(before)) {
                return path;
            }
        }
    }

    // Nothing left but the header itself.
    if let Some(path) = header_path(head.lines().next().unwrap_or_default()) {
        return path;
    }

    "unknown".to_string()
}

/// One side of a header line: `b/path`, `"a/path"` quoted, or `/dev/null` for a
/// side that is not there — which is `None`, so the caller tries the other one.
///
/// The trailing whitespace goes because git writes a tab after a name with a
/// space in it, and a pathspec ending in a tab matches nothing.
fn one_side(text: &str) -> Option<String> {
    let text = unquote(text.trim_end());
    let path = text
        .strip_prefix("a/")
        .or_else(|| text.strip_prefix("b/"))?;
    Some(path.to_string())
}

/// The path out of a `diff --git a/x b/x` header, which is all that is left
/// when a chunk has no hunks and no `Binary files` line.
fn header_path(header: &str) -> Option<String> {
    let header = header.trim_end();

    // Git quotes both sides together when either name needs it, so a quoted
    // header splits at the one place the sides meet.
    if header.starts_with('"') {
        let (_, right) = header.rsplit_once("\" \"")?;
        return one_side(&format!("\"{right}"));
    }

    let rest = header.strip_prefix("a/")?;
    // A name with a space in it leaves more than one place this could split.
    // Both sides are the same name except in a rename, so the split that makes
    // them equal is the one git wrote; failing that the first is the guess.
    let mut first = None;
    for (at, _) in rest.match_indices(" b/") {
        let (before, after) = (&rest[..at], &rest[at + 3..]);
        if before == after {
            return Some(after.to_string());
        }
        first.get_or_insert_with(|| after.to_string());
    }
    first
}

/// Undo the quoting git puts on a name it will not print raw.
///
/// `core.quotePath` wraps such a name in quotes and writes every byte outside
/// ASCII as an octal escape — `"b/caf\303\251.txt"`. Those are bytes of UTF-8
/// rather than characters, so they are collected as bytes and decoded at the
/// end. A name that is not quoted is its own answer.
fn unquote(text: &str) -> String {
    let Some(inner) = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) else {
        return text.to_string();
    };

    let mut out: Vec<u8> = Vec::with_capacity(inner.len());
    let mut rest = inner.chars();
    while let Some(c) = rest.next() {
        if c != '\\' {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match rest.next() {
            Some('a') => out.push(0x07),
            Some('b') => out.push(0x08),
            Some('f') => out.push(0x0c),
            Some('n') => out.push(b'\n'),
            Some('r') => out.push(b'\r'),
            Some('t') => out.push(b'\t'),
            Some('v') => out.push(0x0b),
            // Up to three octal digits, one byte of the name as it is on disk.
            Some(d) if d.is_digit(8) => {
                let mut byte = d.to_digit(8).unwrap_or(0);
                for _ in 0..2 {
                    let mut ahead = rest.clone();
                    match ahead.next().and_then(|c| c.to_digit(8)) {
                        Some(next) => {
                            byte = byte * 8 + next;
                            rest = ahead;
                        }
                        None => break,
                    }
                }
                out.push(byte as u8);
            }
            // `\"` and `\\`, and anything git adds later: itself.
            Some(other) => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(other.encode_utf8(&mut buf).as_bytes());
            }
            None => out.push(b'\\'),
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod diff_tests {
    use super::*;

    const SAMPLE: &str = "diff --git a/README.md b/README.md\n\
index 1..2 100644\n\
--- a/README.md\n\
+++ b/README.md\n\
@@ -1,2 +1,3 @@\n\
 # fixture\n\
+a new line\n\
-an old line\n\
diff --git a/src/main.rs b/src/main.rs\n\
index 3..4 100644\n\
--- a/src/main.rs\n\
+++ b/src/main.rs\n\
@@ -1 +1,2 @@\n\
+fn extra() {}\n";

    #[test]
    fn a_diff_splits_into_its_files() {
        let files = split_diff(SAMPLE, usize::MAX);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "README.md");
        assert_eq!(files[1].path, "src/main.rs");
    }

    #[test]
    fn the_counts_ignore_the_header_lines() {
        // `---` and `+++` name the file; counting them would add one to every
        // file in every diff.
        let files = split_diff(SAMPLE, usize::MAX);
        assert_eq!((files[0].added, files[0].removed), (1, 1));
        assert_eq!((files[1].added, files[1].removed), (1, 0));
    }

    #[test]
    fn each_file_keeps_a_patch_that_still_reads_as_a_diff() {
        let files = split_diff(SAMPLE, usize::MAX);
        assert!(files[1].patch.starts_with("diff --git a/src/main.rs"));
        assert!(files[1].patch.contains("+fn extra() {}"));
    }

    /// A file git will not print the contents of. No `---`, no `+++`, no hunk —
    /// the name is in the header and in one sentence, and nowhere else.
    ///
    /// This is what a commit could not be made from: the path came back as
    /// `a/public/demo/demo.avif b/public/demo/demo.avif`, which `git add` has
    /// no file for.
    const NEW_BINARY: &str = "diff --git a/public/demo/demo.avif b/public/demo/demo.avif\n\
new file mode 100644\n\
index 0000000..510b42e\n\
Binary files /dev/null and b/public/demo/demo.avif differ\n";

    #[test]
    fn a_new_binary_file_is_named_by_the_path_it_has_on_disk() {
        let files = split_diff(NEW_BINARY, usize::MAX);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "public/demo/demo.avif");
        assert_eq!((files[0].added, files[0].removed), (0, 0));
    }

    #[test]
    fn a_changed_binary_file_is_named_by_the_side_after_the_change() {
        let diff = "diff --git a/img/logo.png b/img/logo.png\n\
index 510b42e..dce0f60 100644\n\
Binary files a/img/logo.png and b/img/logo.png differ\n";
        assert_eq!(split_diff(diff, usize::MAX)[0].path, "img/logo.png");
    }

    #[test]
    fn a_deleted_binary_file_falls_back_to_the_side_it_had() {
        let diff = "diff --git a/img/old.png b/img/old.png\n\
deleted file mode 100644\n\
index bdc955b..0000000\n\
Binary files a/img/old.png and /dev/null differ\n";
        assert_eq!(split_diff(diff, usize::MAX)[0].path, "img/old.png");
    }

    #[test]
    fn a_rename_that_changed_nothing_is_named_by_where_it_went() {
        let diff = "diff --git a/docs/old.md b/docs/new.md\n\
similarity index 100%\n\
rename from docs/old.md\n\
rename to docs/new.md\n";
        assert_eq!(split_diff(diff, usize::MAX)[0].path, "docs/new.md");
    }

    #[test]
    fn a_mode_only_change_still_names_its_file() {
        // Nothing here but the header — no hunk, no rename, no binary line.
        let diff = "diff --git a/scripts/run.sh b/scripts/run.sh\n\
old mode 100644\n\
new mode 100755\n";
        assert_eq!(split_diff(diff, usize::MAX)[0].path, "scripts/run.sh");
    }

    #[test]
    fn a_name_with_a_space_keeps_the_space_and_loses_the_tab() {
        // Git writes a tab after a name with a space in it. A pathspec ending
        // in a tab matches no file, so a commit of this used to fail too.
        let diff = "diff --git a/my docs/read me.md b/my docs/read me.md\n\
index 587be6b..b77b4eb 100644\n\
--- a/my docs/read me.md\t\n\
+++ b/my docs/read me.md\t\n\
@@ -1 +1,2 @@\n\
+added\n";
        assert_eq!(split_diff(diff, usize::MAX)[0].path, "my docs/read me.md");
    }

    #[test]
    fn a_binary_name_with_a_space_comes_out_of_the_header() {
        let diff = "diff --git a/demo files/clip one.mp4 b/demo files/clip one.mp4\n\
new file mode 100644\n\
index 0000000..ba01f6b\n\
Binary files /dev/null and b/demo files/clip one.mp4 differ\n";
        assert_eq!(
            split_diff(diff, usize::MAX)[0].path,
            "demo files/clip one.mp4"
        );
    }

    #[test]
    fn an_accented_name_is_unquoted_back_into_its_own_letters() {
        // `core.quotePath` writes every byte outside ASCII as an octal escape
        // and wraps the side in quotes. Decoded as bytes, those are UTF-8.
        let diff = "diff --git \"a/docs/caf\\303\\251.md\" \"b/docs/caf\\303\\251.md\"\n\
index 587be6b..b77b4eb 100644\n\
--- \"a/docs/caf\\303\\251.md\"\t\n\
+++ \"b/docs/caf\\303\\251.md\"\t\n\
@@ -1 +1,2 @@\n\
+added\n";
        assert_eq!(split_diff(diff, usize::MAX)[0].path, "docs/café.md");
    }

    #[test]
    fn an_accented_binary_name_is_read_from_the_quoted_header() {
        let diff = "diff --git \"a/m\\303\\251dia/clip.mp4\" \"b/m\\303\\251dia/clip.mp4\"\n\
new file mode 100644\n\
index 0000000..ba01f6b\n\
Binary files /dev/null and \"b/m\\303\\251dia/clip.mp4\" differ\n";
        assert_eq!(split_diff(diff, usize::MAX)[0].path, "média/clip.mp4");
    }

    #[test]
    fn a_removed_line_that_looks_like_a_header_does_not_rename_the_file() {
        // A diff of a diff: the content below `@@` is content, whatever it
        // starts with.
        let diff = "diff --git a/notes/patch.txt b/notes/patch.txt\n\
index 587be6b..b77b4eb 100644\n\
--- a/notes/patch.txt\n\
+++ b/notes/patch.txt\n\
@@ -1,2 +1,2 @@\n\
--- a/somewhere/else.rs\n\
+++ b/another/place.rs\n";
        assert_eq!(split_diff(diff, usize::MAX)[0].path, "notes/patch.txt");
    }

    #[test]
    fn a_binary_file_sits_beside_text_in_one_diff() {
        // The shape that started this: four media files added at once, next to
        // the source change that uses them.
        let whole = format!("{SAMPLE}{NEW_BINARY}");
        let files = split_diff(&whole, usize::MAX);
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["README.md", "src/main.rs", "public/demo/demo.avif"]);
    }

    #[test]
    fn nothing_changed_is_no_files_rather_than_one_empty_one() {
        assert!(split_diff("", usize::MAX).is_empty());
        assert!(split_diff("\n", usize::MAX).is_empty());
    }

    #[test]
    fn a_new_file_says_so_without_the_reader_having_to_look() {
        let files = split_diff(NEW_BINARY, usize::MAX);
        assert!(files[0].fresh);
        let files = split_diff(SAMPLE, usize::MAX);
        assert!(files.iter().all(|f| !f.fresh));
    }

    #[test]
    fn a_hunk_that_talks_about_git_is_not_a_new_file() {
        // The words below the first `@@` are somebody's content, not git's
        // header — which is why `fresh` is read above it and nowhere else.
        let diff = "diff --git a/notes.md b/notes.md\n\
                    index 111..222 100644\n\
                    --- a/notes.md\n\
                    +++ b/notes.md\n\
                    @@ -1 +1,2 @@\n \
                    notes\n\
                    +new file mode 100644\n";
        assert!(!split_diff(diff, usize::MAX)[0].fresh);
    }

    #[test]
    fn a_long_patch_is_cut_and_says_it_was() {
        // Forty thousand lines of one file, which is what a generated file or
        // a lockfile arrives as.
        let body: String = (0..40_000).map(|n| format!("+line {n}\n")).collect();
        let diff = format!(
            "diff --git a/big.lock b/big.lock\nindex 111..222 100644\n--- a/big.lock\n+++ b/big.lock\n@@ -0,0 +1,40000 @@\n{body}"
        );

        let cut = &split_diff(&diff, 4096)[0];
        assert!(cut.truncated);
        assert!(cut.patch.len() <= 4096);
        // Cut where a line ends, so the last row drawn is a whole one.
        assert!(cut.patch.ends_with('\n'));
        // The counts are the file's, not the fragment's: they are what the
        // sheet totals, and a total that stopped at the cut would be wrong
        // rather than missing.
        assert_eq!(cut.added, 40_000);

        let whole = &split_diff(&diff, usize::MAX)[0];
        assert!(!whole.truncated);
        assert_eq!(whole.added, 40_000);
    }

    #[test]
    fn a_cut_lands_between_characters_rather_than_inside_one() {
        // A budget that falls in the middle of a multi-byte character, which
        // is a panic rather than a wrong answer if it is taken literally.
        let diff = format!(
            "diff --git a/café.md b/café.md\n--- a/café.md\n+++ b/café.md\n@@ -1 +1 @@\n{}",
            "+café is a five byte line\n".repeat(200)
        );
        for cap in 60..200 {
            let cut = &split_diff(&diff, cap)[0];
            assert!(cut.patch.len() <= cap);
        }
    }

    /// A names-only answer crosses the worker-to-server hop as JSON of this
    /// type, written by `changed_since` and read back by `session_diff`. There
    /// is no stub fleet to test that hop against, so what is pinned here is the
    /// shape it depends on — including that a field added later without a
    /// default would break a worker and a control plane of different ages.
    #[test]
    fn a_file_survives_the_trip_the_worker_sends_it_on() {
        let sent = vec![FileDiff {
            path: "src/café.rs".to_string(),
            added: 12,
            removed: 3,
            patch: String::new(),
            fresh: true,
            truncated: false,
        }];
        let wire = serde_json::to_string(&sent).unwrap();
        let back: Vec<FileDiff> = serde_json::from_str(&wire).unwrap();

        assert_eq!(back[0].path, "src/café.rs");
        assert_eq!((back[0].added, back[0].removed), (12, 3));
        assert!(back[0].fresh);
        assert!(!back[0].truncated);
        // camelCase on the wire, which is what every client is generated from.
        assert!(wire.contains("\"fresh\":true"), "{wire}");
        assert!(wire.contains("\"truncated\":false"), "{wire}");

        // And an answer from something that predates the two newer fields
        // still reads, rather than failing the whole sheet.
        let older = r#"[{"path":"a.rs","added":1,"removed":0,"patch":""}]"#;
        let read: Vec<FileDiff> = serde_json::from_str(older).unwrap();
        assert!(!read[0].fresh);
        assert!(!read[0].truncated);
    }

    #[test]
    fn a_patch_exactly_the_size_of_the_budget_is_left_alone() {
        // The trailing newline is not in the patch — chunks are trimmed as
        // they are split — so the budget to test against is what comes out.
        let whole = split_diff("diff --git a/a b/a\n@@ -1 +1 @@\n+x\n", usize::MAX)[0]
            .patch
            .clone();
        let files = split_diff("diff --git a/a b/a\n@@ -1 +1 @@\n+x\n", whole.len());
        assert!(!files[0].truncated);
        assert_eq!(files[0].patch, whole);
    }
}

#[cfg(test)]
mod contract_tests {
    use super::*;
    use utoipa::PartialSchema;

    /// The contract has to name a field the way serde writes it.
    ///
    /// Nothing else checks this. The document is generated from these types, the
    /// client is generated from the document, and both steps succeed on a name
    /// that is simply wrong — so the first thing to notice is a value arriving
    /// as `undefined` in a browser, a long way from the cause.
    ///
    /// Worth having for tagged enums in particular, where the casing has to be
    /// asked for per variant: it is easy to add a fourth kind, give it a
    /// two-word field, and not know that only half the toolchain heard you.
    #[test]
    fn the_contract_names_fields_the_way_serde_writes_them() {
        let schema = serde_json::to_value(Compute::schema()).expect("the schema serialises");

        for kind in [
            Compute::Local,
            Compute::Server {
                host: "203.0.113.44".into(),
                user: Some("root".into()),
                port: None,
                key: SshKey::Default,
                host_key: None,
            },
        ] {
            let written = serde_json::to_value(&kind).expect("a kind serialises");
            let tag = written["type"].as_str().expect("every kind is tagged");

            let mut on_the_wire: Vec<&str> = written
                .as_object()
                .expect("a kind is an object")
                .keys()
                .map(String::as_str)
                .collect();
            on_the_wire.sort_unstable();

            let mut described = described_fields(&schema, tag);
            described.sort_unstable();

            assert_eq!(
                on_the_wire, described,
                "the contract and the wire disagree about {tag}"
            );
        }
    }

    /// The fields the schema gives one variant of a tagged enum.
    fn described_fields<'a>(schema: &'a serde_json::Value, tag: &str) -> Vec<&'a str> {
        let variants = schema["oneOf"]
            .as_array()
            .expect("a tagged enum is described as a choice of objects");

        let variant = variants
            .iter()
            .find(|variant| {
                variant["properties"]["type"]["enum"]
                    .as_array()
                    .is_some_and(|tags| tags.iter().any(|t| t == tag))
            })
            .unwrap_or_else(|| panic!("nothing in the schema is tagged {tag}"));

        variant["properties"]
            .as_object()
            .expect("a variant describes its fields")
            .keys()
            .map(String::as_str)
            .collect()
    }
}

#[cfg(test)]
mod ssh_key_tests {
    use super::*;

    /// What the migration writes has to be what this reads. They are two
    /// different pieces of code agreeing about a shape, which is exactly the
    /// kind of agreement that rots quietly.
    #[test]
    fn the_shapes_the_migration_writes_are_the_ones_we_read() {
        let file: Compute = serde_json::from_str(
            r#"{"type":"Server","host":"fire-01","user":"deploy",
                "key":{"type":"File","path":"~/.ssh/fire"}}"#,
        )
        .unwrap();

        let Compute::Server { key, .. } = &file else {
            panic!("not a server")
        };
        assert_eq!(key.path(), Some("~/.ssh/fire"));
        assert!(!key.is_held());

        let default: Compute =
            serde_json::from_str(r#"{"type":"Server","host":"fire-02","key":{"type":"Default"}}"#)
                .unwrap();
        let Compute::Server { key, .. } = &default else {
            panic!("not a server")
        };
        assert_eq!(*key, SshKey::Default);
    }

    /// A row written before the `key` field existed, in case one survives the
    /// migration — a host added by a replica mid-upgrade, say. Absent has always
    /// meant "ssh decides", and it still does.
    #[test]
    fn a_row_with_no_key_at_all_still_reads() {
        let old: Compute = serde_json::from_str(r#"{"type":"Server","host":"fire-03"}"#).unwrap();
        let Compute::Server { key, .. } = &old else {
            panic!("not a server")
        };
        assert_eq!(*key, SshKey::Default);
    }

    /// Only the vault-held kinds ask the vault for anything.
    #[test]
    fn which_kinds_need_the_vault() {
        assert!(SshKey::Managed.is_held());
        assert!(SshKey::Held { name: "ci".into() }.is_held());
        assert!(!SshKey::Default.is_held());
        assert!(!SshKey::File { path: "/k".into() }.is_held());
    }
}

#[cfg(test)]
mod reachability_tests {
    use super::*;

    /// Adding a host turns on this distinction, so it is worth stating
    /// case by case rather than trusting a match arm to stay right.
    #[test]
    fn what_counts_as_having_reached_the_machine() {
        // ssh worked; the far side is missing something.
        assert!(Cause::WorkerMissing.reached_the_machine());
        assert!(Cause::ProtocolMismatch.reached_the_machine());

        // ssh did not.
        assert!(!Cause::AuthRefused.reached_the_machine());
        assert!(!Cause::Unreachable.reached_the_machine());
        assert!(!Cause::HostKeyChanged.reached_the_machine());

        // And the bucket for output nobody recognised, which is not evidence
        // of anything.
        assert!(!Cause::Unknown.reached_the_machine());
    }
}
