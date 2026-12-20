//! The wire protocol between the control plane and a worker.
//!
//! Frames travel over any bidirectional byte stream. The worker never opens a
//! port and cannot tell whether the far end is a local pipe, an SSH tunnel, or
//! a websocket — that's what lets the same daemon serve a laptop today and a
//! hosted control plane later.
//!
//! Encoding is newline-delimited JSON: debuggable with `tee`, and behind
//! [`Codec`] so a compact binary format is a later swap rather than a rewrite.

use ft_core::{Agent, AgentPresence, EventKind, SessionId, Share, WorkspaceSize};
use serde::{Deserialize, Serialize};

/// Bumped when a frame changes shape incompatibly. Checked during the
/// handshake, and **checked for equality**: `fleet.rs` refuses a worker whose
/// number is not this one, the host goes to *needs setup* with a diagnosis
/// whose remedy is a reinstall, and nothing upgrades a worker by itself.
///
/// **So a bump is a decision about operators, not only about frames.** Moving
/// this number stops every worker in every fleet until somebody reinstalls
/// it. The notes below say what each version added and why a worker without
/// it cannot be trusted with the work — they are not descriptions of what
/// happens on an older worker, because what happens is that it is refused
/// before a frame is exchanged. Several of them were written as though an
/// old worker would carry on with the feature missing; it will not, and
/// believing it does is how somebody plans a merge that takes a fleet
/// offline.
///
/// 6 — `CreateWorkspace` gathered the checkout into an optional `RepoSpec`, so
/// a session can have no repository. An older worker accepts the handshake and
/// then cannot parse the frame, which is a session that hangs in `Starting`
/// with nothing recorded. That is precisely what this number exists to stop,
/// and it only works if it is bumped.
///
/// 8 — an agent that speaks a structured protocol is watched rather than
/// attached to. A worker from before this understands neither the frames that
/// drive one nor the ones that report it, and a session on it would show an
/// empty conversation with no indication why.
///
/// 9 — the agent's own terminal is gone, along with typing at it. `Pty` now
/// names only the shell somebody opens for themselves, and an older worker
/// would read a shell frame as a request to attach to the agent.
///
/// 10 — a session holds any number of repositories. `CreateWorkspace.repo`
/// became `repos`, each carrying the setup, environment file and credential
/// that used to sit beside it; and the git actions name which checkout they
/// mean. An older worker would read a two-repository session as none at all.
///
/// 11 — a workspace can be searched by filename. An older worker has no
/// `FindFiles` and would fail to read the frame asking for one, taking the
/// connection down with it rather than answering "I can't".
///
/// 12 — raw TCP travels over this connection, so a port a session is serving
/// on can be reached without anything listening on the machine it runs on. An
/// older worker cannot read `TunnelOpen`, and a preview against one would take
/// the connection down rather than answering "I can't".
/// 13 — acknowledged agent launches and isolated per-run authentication.
/// 15 — KimiCode and its ACP journal require an ACP-aware worker.
/// 16 — ACP configuration commands require a worker that can apply them.
/// 17 — signing in names its agent, so Kimi can use the device flow too.
/// 18 — `Diff` can ask for the names alone. An older worker ignores the field
/// and answers with a unified diff, which is not what the caller would then
/// try to read — so the version moves rather than the reader guessing.
/// 19 — skills travel with a session, and can be changed while it runs. A
///      worker older than this would start an agent with none of them and
///      silently ignore every later change, which reads as the feature being
///      broken rather than as a worker needing an upgrade.
/// 20 — Cursor Agent and its account/login frames require a Cursor-aware
///      worker. An older one cannot install it, cannot carry the credential a
///      browser login produced, and would answer a Cursor session by failing
///      to launch anything.
/// 21 — a path can leave a workspace as one zip. `ReadArchive` is a frame an
///      older worker cannot read, so "download as zip" against one would fail
///      the connection rather than the request — and the whole point of the
///      feature is work leaving a workspace that has no repository to push
///      from, which is exactly when nobody has a second way to get it out.
/// 22 — a profile's system prompt travels as a field of its own rather than in
///      the session's environment, because tmux takes the whole launch as one
///      command line and a long persona no longer fits in it. A worker older
///      than this reads the field as nothing, and a session started as a
///      profile on one would come up as a plain agent with no indication why.
/// 23 — a scheduled run's two properties, which both need the worker's half.
///      A session can **require** its skills (`CreateWorkspace.skills_required`):
///      the initial agent is not launched unless every approved skill is
///      installed, and a worker that treats the set as best effort cannot
///      give even that. It is the initial launch that is covered, not the
///      run — see the field. And a
///      worker **says when a workspace has been made**
///      (`ToServer::WorkspaceCreated`): the scheduler's launch permit waits
///      for that acknowledgement rather than for resource accounting, which
///      answers before a checkout starts on Linux and never at all on macOS.
///      One number for both because they landed hours apart in one branch and
///      nothing was ever released between them.
/// 24 — a bundle says what it is (`SkillBundle.kind`), so a plugin can be
///      written where that agent reads a *plugin* from rather than where it
///      reads a skill from. An older worker defaults the field to `Skill` and
///      would write a plugin's folder into the skills directory, where the
///      manifest is not read and the connector inside it is never dialled —
///      a plugin that silently delivers nothing, which is the failure mode
///      worth a version rather than a shrug.
/// 25 — a workspace has a setup script of its own
///      (`CreateWorkspace.setup`), which is the one an environment carries and
///      the first that is not a checkout's. An older worker would read the
///      field as nothing and start the session regardless: the script a
///      project's environment says every session begins with would not have
///      run, no step would say so, and the agent would come up in a workspace
///      whose database was never migrated and whose dependencies were never
///      installed. That is the same shape as 24 — silently delivering nothing
///      — and it is worse than the state before this existed, because nobody
///      expected the script to run then and everybody will now. So the number
///      moves, and a worker on 24 is refused at the handshake instead.
pub const PROTOCOL_VERSION: u32 = 25;

mod codec;
pub use codec::{Codec, CodecError, FrameReader, FrameWriter};

mod base64;
pub use base64::{decode, encode};

/// Correlates a request with its reply.
///
/// Most frames are one-way and correlate on `session_id`. Probing a remote has
/// no session yet, so it carries its own id.
pub type ReqId = String;

/// Correlates the two ends of one tunnel.
///
/// A ULID from the same mint as [`ReqId`], and held in the same map: a tunnel
/// is a request whose answer arrives in pieces and does not stop, which is what
/// a file download already was.
pub type TunnelId = String;

/// base64 bytes travelling through a tunnel.
///
/// A newtype for one reason: frames are logged, and what goes through a tunnel
/// is somebody's application — its pages, its cookies, its `Authorization`
/// headers. Deriving `Debug` on the enum would print all of it. This prints how
/// much there was, which is the only part of it a log has any business knowing.
#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Payload(pub String);

impl std::fmt::Debug for Payload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<{} base64 bytes>", self.0.len())
    }
}

impl Payload {
    pub fn of(bytes: &[u8]) -> Self {
        Self(encode(bytes))
    }

    pub fn bytes(&self) -> Option<Vec<u8>> {
        decode(&self.0)
    }
}

/// A git credential, valid for one operation.
///
/// Sent with the command that needs it rather than held by the worker, so a
/// compromised host yields nothing and an expired token is never cached. The
/// worker keeps it in memory for the length of a session and writes it nowhere.
#[derive(Clone, Serialize, Deserialize)]
pub struct Credential {
    pub username: String,
    pub secret: String,
}

/// Redacted, because frames get logged and this one holds a token.
impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credential")
            .field("username", &self.username)
            .field("secret", &"<redacted>")
            .finish()
    }
}

/// One environment variable's value, which nobody should print.
///
/// A credential travelling to a host is a string like any other, and the only
/// thing that keeps it out of a log is the type it arrives in. Serialises as
/// the bare string, so the wire is what it would have been.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(transparent)]
pub struct Secret(pub String);

impl Secret {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for Secret {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for Secret {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// What `git ls-remote` tells us about a repository we can reach.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteInfo {
    /// Read from HEAD's symref rather than assumed to be `main`.
    pub default_branch: String,
    /// Every branch on the remote, so a session can start from one that isn't
    /// the default. Comes free with the same `ls-remote`.
    #[serde(default)]
    pub branches: Vec<String>,
    /// Whether it has any commits. A repository with none has no branch to
    /// work from, which is worth saying plainly rather than failing at clone.
    pub empty: bool,
}

/// Why a remote could not be reached. Each one gets its own message in the
/// interface, because "could not connect" is not actionable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProbeFailure {
    /// Reachable, but it refused us. Almost always a private repository.
    Denied,
    /// No such host, no such path, or nothing listening.
    Unreachable,
    /// It answered, but it is not a git repository.
    NotARepository,
    /// git is not installed on that host.
    GitMissing,
}

/// Control plane to worker.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "frame")]
pub enum ToWorker {
    /// Change what a running workspace competes with.
    ///
    /// Applied to the cgroup as it stands, with nothing restarted: `cpu.weight`
    /// is read by the scheduler at the next contended moment.
    ///
    /// A worker too old to know this frame ignores it and keeps the share the
    /// workspace launched with — which is the stored one, so the change is
    /// never lost, only deferred to the next launch.
    ///
    /// Named by a session and resolved to its workspace on the worker: a place
    /// is what holds the cgroup, and every agent in it shares one.
    SetShare {
        session_id: SessionId,
        share: Share,
    },
    /// Always first.
    Hello {
        protocol: u32,
        client_version: String,
    },
    /// Build a workspace and start an agent in it.
    CreateWorkspace(Box<CreateWorkspace>),
    /// Send everything the agent has said since `since_line`, then keep
    /// sending.
    ///
    /// Line zero means the whole conversation, which is what a browser opening
    /// a session asks for. Anything else is a cursor: a reconnecting client
    /// says where it got to and is not sent the session again.
    WatchAgent {
        session_id: SessionId,
        since_line: u64,
    },
    /// Stop sending. The agent keeps working.
    UnwatchAgent {
        session_id: SessionId,
    },
    /// One message for a structured agent, verbatim.
    ///
    /// Opaque here on purpose: what a turn looks like belongs to whoever is
    /// driving the agent, and a worker forwarding it is not.
    SendTurn {
        session_id: SessionId,
        message: serde_json::Value,
    },
    /// The answer to something the agent is blocked on.
    Answer {
        session_id: SessionId,
        req: String,
        result: serde_json::Value,
    },
    /// End the turn in progress. The session stays.
    Interrupt {
        session_id: SessionId,
    },
    /// Replace the skills a running session reads with exactly this set.
    ///
    /// The **whole selection**, never a delta. A delta that arrives out of
    /// order leaves a worker holding a set nobody chose, and there is no
    /// cheap way for either end to notice.
    ///
    /// The worker writes what is new, removes what is gone, and leaves what is
    /// unchanged alone — so a skill the agent is part-way through reading is
    /// not pulled out from under it for no reason.
    SetSkills {
        session_id: SessionId,
        skills: Vec<SkillBundle>,
    },
    /// Attach a terminal.
    PtyOpen {
        session_id: SessionId,
        #[serde(default)]
        pty: Pty,
        cols: u16,
        rows: u16,
    },
    PtyInput {
        session_id: SessionId,
        #[serde(default)]
        pty: Pty,
        /// base64, because terminal input is bytes and JSON is text
        data: String,
    },
    PtyResize {
        session_id: SessionId,
        #[serde(default)]
        pty: Pty,
        cols: u16,
        rows: u16,
    },
    PtyClose {
        session_id: SessionId,
        #[serde(default)]
        pty: Pty,
    },
    /// What is in a directory of a session's workspace.
    ListFiles {
        req: ReqId,
        session_id: SessionId,
        /// Relative to the workspace. Empty is the workspace itself.
        path: String,
    },
    /// Files in a session's workspace whose path matches a query.
    ///
    /// Separate from [`ToWorker::ListFiles`] because it answers a different
    /// question: not "what is in here" but "where is the thing called this",
    /// which needs the whole workspace rather than one directory of it.
    FindFiles {
        req: ReqId,
        session_id: SessionId,
        /// What somebody typed. Matched loosely against the whole path.
        query: String,
        /// The most paths worth sending back. Nobody reads past the first few.
        limit: usize,
    },
    /// Send a file back, in pieces.
    ReadFile {
        req: ReqId,
        session_id: SessionId,
        path: String,
    },
    /// Send a path back as one zip, in pieces.
    ///
    /// A directory cannot travel down [`ToWorker::ReadFile`] — there is no
    /// single stream of bytes to send — and this is the answer to that: the
    /// worker builds the archive and streams it, so the whole of a workspace
    /// can leave as one file somebody can open.
    ///
    /// A file is allowed too, and makes an archive holding one entry. That is
    /// not pointless: it is how a 90 MB log becomes a 2 MB download.
    ///
    /// Answered with the same [`ToServer::FileOpened`] and
    /// [`ToServer::FileChunk`] a read is, because the shape of "how big, then
    /// the bytes" is the same and the control plane already knows it. The size
    /// is the finished archive's, which is why the worker builds the whole
    /// thing before it answers.
    ReadArchive {
        req: ReqId,
        session_id: SessionId,
        /// Relative to the workspace. Empty means the workspace itself.
        path: String,
    },
    /// Open a TCP connection to a port this session is serving on.
    ///
    /// A port and nothing else. Never a host: the worker connects to
    /// `127.0.0.1` and only ever to `127.0.0.1`, so a mistake in a URL
    /// upstream cannot turn a worker into a gateway into the machine's private
    /// network. That is a one-line property and it is worth keeping unarguable.
    TunnelOpen {
        tunnel: TunnelId,
        session_id: SessionId,
        port: u16,
    },
    /// Bytes for an open tunnel, in order.
    TunnelData {
        tunnel: TunnelId,
        data: Payload,
    },
    /// Done with this tunnel, in one of the two senses.
    ///
    /// `half` is the end of a request body: nothing more is coming from this
    /// end, but the far end still has an answer to finish writing. Without it
    /// a server that reads to end-of-input never replies.
    ///
    /// Not `half` is a hang-up — the browser navigated away — and the worker
    /// drops the socket.
    TunnelClose {
        tunnel: TunnelId,
        half: bool,
    },
    /// The worker may send this many more bytes down this tunnel.
    ///
    /// Without this, a page load of a dev server's unbundled modules arrives
    /// faster than a browser drains it, and the frames pile up in the control
    /// plane's memory — or block the one loop that also carries every terminal
    /// on this host. With it, a worker out of credit stops reading its socket
    /// and the dev server feels the backpressure through TCP, where it belongs.
    TunnelCredit {
        tunnel: TunnelId,
        bytes: u32,
    },
    /// Stop the agent but keep the workspace.
    Stop {
        session_id: SessionId,
    },
    /// Do something with the work a session produced.
    RunAction {
        req: ReqId,
        session_id: SessionId,
        action: Action,
        /// Needed by anything that talks to the remote.
        credential: Option<Credential>,
    },
    /// What is in this workspace that isn't safely elsewhere.
    Summarize {
        req: ReqId,
        session_id: SessionId,
    },
    /// Tear the workspace down.
    Destroy {
        session_id: SessionId,
        force: bool,
    },
    /// Everything that happened since `seq`. Sent on every (re)connect.
    Resume {
        since: i64,
    },
    /// Check launch requirements in this worker environment without installing anything.
    CheckReadiness {
        req: ReqId,
        agent: Option<ft_core::Agent>,
    },
    /// Which agents are installed in this worker environment?
    ProbeAgents {
        req: ReqId,
    },
    /// Fetch an agent onto this host, or replace it with another version.
    ///
    /// Asked of the worker because the install lands on that machine's own
    /// volume — under `agents/<kind>/<version>/` — and only the machine can
    /// say what npm resolved to. Nothing here touches a credential: what an
    /// agent authenticates with stays with the control plane and is handed
    /// over per session.
    InstallAgent {
        req: ReqId,
        kind: Agent,
        /// The newest published one when nobody says.
        version: Option<String>,
    },
    /// Sign Codex in on this host, using a device code.
    ///
    /// Asked of the worker because the machine that will run the agent is the
    /// machine that has to be signed in: OpenAI hands the credential to
    /// whoever asked for the code, and nothing about it travels through a
    /// browser or through us on the way there.
    ///
    /// Answered twice — [`ToServer::AgentLoginPending`] with the code to show,
    /// then [`ToServer::AgentLoginFinished`] whenever somebody gets around to
    /// approving it.
    /// Start another agent in a workspace that is already there.
    ///
    /// Separate from [`CreateWorkspace`] rather than a flag on it: they share a
    /// launch and nothing else, and a worker that received one meaning the
    /// other would clone over a checkout somebody is working in.
    StartAgent(Box<StartAgent>),
    AgentLoginStart {
        req: ReqId,
        /// Which agent is being signed in. Codex and Kimi both hand a device
        /// code to whoever asked for it; they agree on nothing else about how.
        agent: ft_core::Agent,
        /// Which Kimi an account lives on — `global` for kimi.ai,
        /// `mainland-cn` for kimi.com. Ignored by every other agent. They are
        /// separate account namespaces, so the wrong one signs the wrong
        /// person in and says it worked.
        region: Option<String>,
    },
    /// Can this host reach this repository, and what is its default branch?
    ///
    /// Asked of a worker rather than answered locally because the worker is
    /// what holds the credentials and what will do the clone. An answer from
    /// anywhere else would be a guess about someone else's network.
    ProbeRemote {
        req: ReqId,
        remote: String,
        credential: Option<Credential>,
    },
    Ping,
}

/// The verbs that act on a session's work.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action")]
pub enum Action {
    /// Launch in an existing workspace and acknowledge readiness.
    StartAgent { spec: Box<StartAgent> },
    /// Kill the agent. The workspace and its branch stay.
    Stop,
    Commit {
        /// Which checkout, by its path inside the workspace. Empty means the
        /// workspace itself, which is what a single-repo session is.
        #[serde(default)]
        checkout: String,
        message: String,
        /// Which files to include. Empty means all of them.
        ///
        /// Sent rather than assumed, because the review sheet lets somebody
        /// untick one and an agent often touches a file that was never the
        /// point — a lockfile, a scratch note.
        #[serde(default)]
        paths: Vec<String>,
        /// Who to record as the author.
        ///
        /// Sent per commit rather than configured on the machine: a worker is
        /// shared by every session on a host, and the person a commit belongs
        /// to is a fact about the session, not about the container.
        ///
        /// Absent from a control plane too old to send one, which the worker
        /// answers with an identity of its own rather than the failure git
        /// gives a container with no `user.email` anywhere.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        author: Option<Author>,
    },
    Push {
        #[serde(default)]
        checkout: String,
    },
    /// Everything one checkout changed, as a unified diff.
    Diff {
        #[serde(default)]
        checkout: String,
        /// Since the base (the default, and what an older control plane
        /// means) or since the last commit.
        #[serde(default)]
        since: ft_core::DiffSince,
        /// Which files changed and by how much, without the hunks.
        ///
        /// The answer is then a JSON `Vec<FileDiff>` with empty patches rather
        /// than a unified diff, and git is never asked to produce one — which
        /// is most of the cost on both ends. What wants this is the file tree:
        /// it marks each file added or modified and reads nothing else, and
        /// was pulling every byte of every patch on an eight-second poll to
        /// do it.
        #[serde(default)]
        names_only: bool,
    },
    /// Put a file somebody handed over into the workspace, and say where it
    /// landed.
    ///
    /// For everything that is not a picture. A picture goes inside the message,
    /// because the model looks at it; anything else is better as a file the
    /// agent can read, grep, unzip or edit with the tools it already has — and
    /// it costs no context until it actually does.
    Attach {
        /// What it was called. Only the last part is used, and it is scrubbed.
        name: String,
        /// base64
        data: String,
    },
    /// What the agent would call this work: a title and a body, for a commit
    /// message and a pull request.
    ///
    /// Runs on the host, where the code is — the control plane never sees the
    /// diff. What it does send is the credential that run authenticates with,
    /// because it holds the session owner's already and the run has no other
    /// way to get one.
    ///
    /// Both fields are context the *control plane* holds and the worker cannot
    /// look up: what a session was asked to do lives in its transcript there,
    /// and the tracker is somebody else's server that only this end is
    /// authorized against. Defaulted, so a worker built before either existed
    /// still understands the frame and describes what it can see — an
    /// internally tagged unit variant ignores the fields it does not know.
    Describe {
        /// What the session was asked to do, when anybody said.
        ///
        /// The session's prompt, or its first message when it was started with
        /// none — which is every session cut from an issue, because those put
        /// the issue in the composer rather than in a prompt.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asked_for: Option<String>,
        /// The issue this work was started from, if it was.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<Box<Tracked>>,
        /// What the describing run needs in its environment to authenticate.
        ///
        /// The run is a short-lived agent of its own, started by the worker
        /// daemon rather than inside the session — so it inherits none of the
        /// session's environment, and the credential the session was launched
        /// with is not there. It comes from the vault with the request that
        /// needs it, exactly as a git credential does.
        ///
        /// Defaulted, so a worker that predates it still understands the frame;
        /// it will fail to authenticate as it did before, which is no worse.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        env: Vec<(String, Secret)>,
    },
    /// Move this session's branch, in every checkout, to a name derived from
    /// what the workspace is now called.
    ///
    /// The branch is cut at `t=0` from the first line of somebody's prompt,
    /// which is the only thing anybody has said at that point. The agent's
    /// first turn says what the work actually is — that is what
    /// `rename_workspace` is for — and this is how the branch catches up.
    ///
    /// **The worker decides whether it happens.** Whether a branch has been
    /// pushed, whether it carries commits of its own, and whether it is even
    /// still the branch checked out in that worktree are facts about the
    /// machine holding it and nowhere else; the control plane's own refusals
    /// (a child, a pull request) are checked before this is sent.
    ///
    /// **Every checkout or none.** A session's repositories are cut on one
    /// branch name, and that is what makes a change across two of them
    /// reviewable: the same branch in both, and two pull requests that can
    /// point at each other. So the worker surveys every worktree before it
    /// touches any, and one that cannot move keeps the rest where they are —
    /// the reason it gave is reported for all of them. (Git may still number
    /// a name it finds taken, and may number it differently in each
    /// repository, which is the one way the names can end up differing. That
    /// was already true of the branch being cut.)
    ///
    /// **The directory does not move.** It is derived from the branch at
    /// creation and an agent keys its conversation history by working
    /// directory, so renaming it would cost the agent its memory of the
    /// session. See `ft_core::workspace_name`.
    ///
    /// Answered with [`Renamed`] as JSON, because the action channel carries
    /// one string.
    ///
    /// No [`PROTOCOL_VERSION`] bump, which is a deliberate reading of that
    /// doc comment rather than an oversight: a worker too old for this frame
    /// ignores it and leaves the branch as it is, and the workspace is still
    /// renamed. Bumping would take every fleet offline until somebody
    /// reinstalled, to buy a better branch name.
    RenameBranch {
        /// What the workspace is now called, as the person would read it. The
        /// worker derives the branch from it, so that one rule decides the
        /// name rather than two.
        name: String,
    },
    /// Check another repository into a session that is already running.
    ///
    /// The same work as bring-up, done once more: fetch, cut the worktree, and
    /// say where it landed. The agent is told afterwards, because an agent that
    /// is not told has no reason to look.
    AddRepo {
        repo: Box<RepoSpec>,
        /// What its setup script should run with. Resolved by the control
        /// plane, like the environment a session starts with, and not kept
        /// anywhere on the worker.
        #[serde(default)]
        env: Vec<(String, String)>,
    },
}

/// Everything a worker needs to build a workspace. No control-plane concepts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateWorkspace {
    pub session_id: SessionId,
    /// What to check out, in order. Empty for a bare agent: make a directory,
    /// start the agent, clone nothing.
    ///
    /// Everything about a checkout lives inside its own spec, so that adding a
    /// second repository adds an element rather than a parallel set of fields.
    #[serde(default)]
    pub repos: Vec<RepoSpec>,
    /// Directory name for the worktree. Readable, so someone on the host can
    /// tell what they're looking at.
    pub workspace: String,
    pub prompt: String,
    pub agent: Agent,
    pub size: WorkspaceSize,
    /// How this workspace competes when the machine is busy.
    ///
    /// Defaulted, because a control plane that predates the choice sends no
    /// field and every workspace taking its turn is what used to happen.
    #[serde(default)]
    pub share: Share,
    /// Injected into the workspace environment. Secrets are already resolved.
    ///
    /// Everything every checkout brings, plus the agent's own. What belongs in
    /// a *file* is per repository and lives on its spec.
    pub env: Vec<(String, String)>,
    /// Files to write into the agent's own directory, by relative path.
    ///
    /// Some agents authenticate with a file rather than a variable, and a
    /// credential is still a credential: written 0600 into a directory made
    /// for this session alone, and destroyed with the workspace. The control
    /// plane's copy stays the only durable one.
    ///
    /// Defaulted so a worker from before this understands a frame that has it,
    /// and writes nothing.
    #[serde(default)]
    pub agent_home: Vec<(String, String)>,
    /// The skills this session reads, written into a directory of its own.
    ///
    /// The whole selection, never a delta — see [`ToWorker::SetSkills`].
    #[serde(default)]
    pub skills: Vec<SkillBundle>,
    /// **Whether every one of those skills has to be installed for this
    /// session to run at all.**
    ///
    /// Writing them is best effort by default, and that is right for a
    /// session somebody is sitting in front of: a skill shaped in a way one
    /// filesystem refuses should cost that skill rather than the session, and
    /// whoever is there can see what is missing.
    ///
    /// An *approved* session is the other case. A schedule is approved
    /// against a named set of skill versions — a safety skill among them, as
    /// often as not — with nobody present to notice one is absent, so **the
    /// initial agent is not launched unless every approved skill is
    /// installed**. Not "the workspace is not created": the directory and the
    /// workspace record both exist by the time skills are written, and what
    /// this stops is the agent starting in one that is missing them. The
    /// server
    /// already refuses to dispatch unless every approved bundle is in the
    /// frame; this is the other half, because **the server deciding something
    /// is required does not make the worker install it**.
    ///
    /// **It covers this frame and nothing after it, and that is narrower than
    /// it sounds.** Two paths start an agent in a workspace without one:
    /// `RunAction::StartAgent` carries no requirement of its own, so a run
    /// relaunched or joined by a second agent comes up best effort; and an
    /// agent that spawns a child during a run goes through
    /// `create_session_as` with no approved versions, so the child's skills
    /// are best effort too, with nobody present either way. Neither is closed
    /// here. Read this as "the approved workspace is created with its skills
    /// or not at all", not as a property of everything that later runs in it.
    ///
    /// `#[serde(default)]` for the shape of the type, not as a fallback: a
    /// worker old enough to lack this is refused at the handshake, so no
    /// frame carrying it is ever read by one. See [`PROTOCOL_VERSION`], which
    /// moved for this.
    #[serde(default)]
    pub skills_required: bool,
    /// The system prompt this session carries, when it was started as a
    /// profile. Empty for a plain agent, which is the ordinary case.
    ///
    /// A field rather than one more variable in `env`, because the worker
    /// hands a session's environment to tmux on a command line and tmux takes
    /// the whole of one in a single message — about 16 kB, the environment
    /// counted twice. A persona is written by a person and has no ceiling, so
    /// it was the one value that could push a launch past that and fail it
    /// with `command too long`. See `Tmux::start`.
    #[serde(default)]
    pub persona: String,
    /// The workspace's own setup script, from the environment this session's
    /// project starts every session with. Absent when the project points at
    /// none, which is most sessions.
    ///
    /// `#[serde(default)]` for the shape of the type rather than as a
    /// fallback: **a worker old enough to lack this never reads a frame
    /// carrying it**, because it is refused at the handshake and never comes
    /// online. `Fleet::connect` compares the two numbers and bails before a
    /// host is marked online, recording `diagnose::protocol_mismatch` against
    /// it — which names both versions and how to reinstall — and a host that
    /// is not online is not a candidate in `create_session`. So the mixed
    /// version window refuses; it does not skip the step. See
    /// [`PROTOCOL_VERSION`], which moved for this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<WorkspaceSetup>,
}

/// One file of a skill, on its way to a worker.
///
/// base64 because a bundle may hold a font — `canvas-design` is 54 of them —
/// and a JSON frame carries text.
#[derive(Clone, Serialize, Deserialize)]
pub struct SkillFile {
    /// Relative, inside the bundle. Never absolute and never climbing out; the
    /// worker checks again before writing, because a path that escaped would
    /// write into a workspace nothing cleans up.
    pub path: String,
    pub contents: String,
    #[serde(default)]
    pub executable: bool,
}

impl std::fmt::Debug for SkillFile {
    /// Without the bytes. A frame holding a megabyte of base64 is not
    /// something anybody wants in a log line.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkillFile")
            .field("path", &self.path)
            .field("bytes", &self.contents.len())
            .finish()
    }
}

/// What a bundle is, which decides where on a worker it is written.
///
/// One frame carries both because they are the same thing to everything in
/// between: a named folder of files, pinned to a session, content-addressed,
/// cached by hash. Only the last hop differs, and only on some agents — so the
/// difference is a field here rather than a second frame, a second pin table
/// and a second cache.
#[derive(Clone, Copy, Serialize, Deserialize, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BundleKind {
    /// A lone skill, written where that agent reads skills from. Every row
    /// that existed before plugins, and the default so an older control plane
    /// talking to a newer worker still means what it used to.
    #[default]
    Skill,
    /// A folder carrying any of skills, connectors, commands, subagents and
    /// hooks, with a manifest at `.claude-plugin/plugin.json`.
    ///
    /// **Measured: a folder without that manifest loads nothing**, and a lone
    /// skill wrapped in a same-named plugin registers as `name:name`. So the
    /// two are kept apart rather than one being expressed as the other.
    Plugin,
}

/// One bundle, as a folder the worker writes out.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct SkillBundle {
    /// The folder's name, which is also the name the agent answers to.
    pub name: String,
    pub files: Vec<SkillFile>,
    /// Where this one goes. Absent on the wire means [`BundleKind::Skill`],
    /// which is what every frame written before this field meant.
    #[serde(default)]
    pub kind: BundleKind,
}

impl SkillBundle {
    /// A file inside this bundle, by its path.
    pub fn file(&self, path: &str) -> Option<&SkillFile> {
        self.files.iter().find(|f| f.path == path)
    }
}

/// Another agent, in a workspace that already exists.
///
/// A workspace is a place and a session is the work done in it, so a second
/// agent is a second session sharing one directory. Everything that made the
/// place — the clone, the worktree, the setup script — has already happened and
/// must not happen again; this is the launch on its own.
///
/// It carries its own `session_id`, which is what keeps the two apart on the
/// host: the agent's socket and its tmux session are both named from it, so two
/// runs get two of each without anything being invented for them.
#[derive(Clone, Serialize, Deserialize)]
pub struct StartAgent {
    /// The new run. Not the workspace's first session.
    pub session_id: SessionId,
    /// The directory the workspace already occupies, by name.
    ///
    /// Sent rather than looked up from a sibling session: the control plane
    /// knows which workspace this is, and a worker that had to search its own
    /// records for "some other session in the same place" could find one that
    /// has since been torn down.
    pub workspace: String,
    /// The session the workspace was made for, whose recorded path is where
    /// the directory actually is.
    ///
    /// `workspace` is derived from the branch, and git may have numbered the
    /// branch after the directory was named — `agent/hello` became
    /// `agent/hello-8`, the directory stayed `agent-hello-…` — so a name
    /// derived again later can point at nothing. The worker wrote down where
    /// it put the workspace; this says which record to read. Absent from a
    /// control plane older than this, which means the name is all there is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_session: Option<SessionId>,
    /// What to ask for first. Empty means the agent comes up idle.
    #[serde(default)]
    pub prompt: String,
    pub agent: Agent,
    /// The workspace's own facts, repeated for this run's record of them.
    ///
    /// A worker keeps a row per session and every event it stores points at
    /// one, so a second agent needs its own — and what it says about the branch
    /// and the repository is what the workspace says, because it is working in
    /// the workspace.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub size: WorkspaceSize,
    /// The workspace's share, repeated for the same reason its size is: this
    /// agent is joining a place that already has one.
    #[serde(default)]
    pub share: Share,
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub agent_home: Vec<(String, String)>,
    /// This run's own skills. A second agent in one workspace is a second
    /// session, so it gets its own directory and its own selection.
    #[serde(default)]
    pub skills: Vec<SkillBundle>,
    /// The system prompt this run carries — see [`CreateWorkspace::persona`].
    #[serde(default)]
    pub persona: String,
}

impl std::fmt::Debug for StartAgent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartAgent")
            .field("session_id", &self.session_id)
            .field("agent", &self.agent)
            .finish_non_exhaustive()
    }
}

/// The issue a session was cut for, as much of it as could be read.
///
/// Carried rather than fetched: the worker has no tracker credentials and no
/// reason to gain any. `title` and `body` are optional because the tracker may
/// be down or the token may have expired, and a description written without
/// them is better than no description at all.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tracked {
    /// What a person calls it. `#32`.
    pub key: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

/// Where each of a session's branches ended up after [`Action::RenameBranch`].
///
/// One entry per checkout the worker looked at, whether or not it moved — so
/// the control plane writes back exactly what git did rather than inferring it
/// from what was asked for. Either every entry moved or none did; see
/// [`Action::RenameBranch`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Renamed {
    pub checkouts: Vec<RenamedBranch>,
}

/// One checkout's answer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RenamedBranch {
    /// Relative to the workspace. Empty means the checkout is the workspace.
    #[serde(default)]
    pub path: String,
    pub slug: String,
    /// What it is on now — the new name, or the old one when it did not move.
    pub branch: String,
    /// Why it did not move, when it did not.
    ///
    /// Present *is* the refusal: a caller never has to ask whether `branch`
    /// changed, which is the comparison that gets written one way in one
    /// place and the other way somewhere else.
    ///
    /// One clause, stating a fact about the checkout. It is read after a
    /// colon — *the branch stays as it is: it has been pushed* — in the line
    /// the control plane logs at `debug`.
    ///
    /// **It does not reach the agent.** Nothing about the branch does: the
    /// move is spawned off the turn and the agent is not waiting on it, so
    /// there is no answer for this to go in. See
    /// `delegate::move_branch_later`, where the shape and the reason for it
    /// are written down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
}

/// What a describing run came back with.
///
/// The action channel carries one string, so this rides through it as JSON. A
/// control plane reading a worker too old to send it finds no JSON and falls
/// back to the shape that came before: a title, a blank line, and a body.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Described {
    pub title: String,
    pub body: String,
    /// Issues the run noticed being talked about. Offered, never applied.
    #[serde(default)]
    pub issues: Vec<String>,
}

impl Described {
    /// Read a worker's answer, whichever shape it sent.
    ///
    /// JSON from a worker that knows about issues; a title, a blank line and a
    /// body from one that does not. Worth keeping both: a control plane is
    /// upgraded before the machines it talks to, and the older shape is what
    /// every worker already in the field sends.
    pub fn read(answer: &str) -> Self {
        if let Ok(described) = serde_json::from_str::<Self>(answer) {
            return described;
        }

        let (title, body) = answer.split_once("\n\n").unwrap_or((answer, ""));
        Self {
            title: title.trim().to_string(),
            body: body.trim().to_string(),
            issues: Vec::new(),
        }
    }
}

/// Who a commit belongs to.
///
/// Not a credential: this is what goes in the log for everyone to read, and it
/// is public the moment the branch is pushed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Author {
    pub name: String,
    pub email: String,
}

/// Which terminal in a session.
///
/// Every terminal frame carries one. Without it a second terminal's output
/// lands in the first one's screen: the maps on both sides key on the session,
/// and until there was more than one terminal that was the same thing.
///
/// Defaulted so that a worker from before this existed still understands a
/// frame from a control plane that has it, and means the agent by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Pty {
    /// A shell of your own, in the same directory with the same environment.
    ///
    /// The only kind left. An agent used to have one too — you attached to its
    /// terminal and typed at it — and it does not any more: it speaks a
    /// protocol, and what it is doing is a conversation rather than a screen.
    /// This one is untouched by that, and is still how you go and look at a
    /// workspace yourself.
    #[default]
    Shell,
}

impl Pty {
    /// The tmux session it lives in.
    ///
    /// The agent's own tmux session is `firetower-<session>`, so **this name
    /// has that one as a strict prefix** — and tmux matches a `-t` target
    /// loosely: exact, then fnmatch, then prefix. A shell opened here was
    /// therefore the answer to every loose question asked about the agent
    /// beside it: whether it was still running, and which session to kill.
    /// Anything addressing either of these two names has to ask tmux exactly,
    /// with the `=` prefix — see `tmux::Tmux::target` in the worker.
    pub fn tmux_name(&self, session: &str) -> String {
        format!("firetower-{session}-shell")
    }
}

/// What to write, and where, when a repository asks for a file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvFile {
    /// Relative to the workspace. `.env` for most.
    pub path: String,
    pub variables: Vec<(String, String)>,
}

/// A setup script that belongs to the **workspace** rather than to a checkout.
///
/// A session has one of these at most — the environment its project starts
/// every session with. A repository's own script is [`RepoSpec::setup`], and
/// the two are different things: a repository's is about making that checkout
/// usable, and this is about the workspace all of them sit in. So it runs in
/// the workspace directory, after every checkout is in it, and before the
/// agent starts. See `Worker::create_workspace`, which is where the order is
/// argued.
///
/// **Not just a string**, because the event saying which script ran has to
/// name it: a failure that says only *setup script exited 1* in a session with
/// two repositories and an environment sends somebody to the host with ssh.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSetup {
    /// What to run, under `sh -lc`, exactly as a repository's is.
    pub script: String,
    /// What it belongs to, as the events name it — the environment's name.
    ///
    /// A label and nothing else: nothing on the worker looks it up, resolves
    /// it or stores it anywhere but the two events. The worker has no
    /// environments, which is why this travels rather than being asked for.
    pub name: String,
}

/// What to check out, when there is something to check out.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoSpec {
    /// Where to clone from, if the mirror is cold.
    pub remote: String,
    /// `acme/backend` — used for the mirror directory name.
    pub slug: String,
    pub base: String,
    pub branch: String,
    /// Where it goes inside the workspace.
    ///
    /// Empty means the checkout *is* the workspace, which is how a session made
    /// before a session could hold more than one is laid out — a worker asked
    /// to rebuild one of those must not move it.
    #[serde(default)]
    pub path: String,
    /// This repository's own setup command, run inside this checkout.
    ///
    /// Here rather than beside the workspace because setup belongs to a
    /// repository: two of them have two, and each wants to run where its own
    /// package file is.
    #[serde(default)]
    pub setup: Option<String>,
    /// A file to write inside this checkout before its setup runs.
    ///
    /// Inside the checkout, not the workspace: `.env` is read by the tooling of
    /// the repository it belongs to, and two repositories both wanting `.env`
    /// at the workspace root would be one file with the wrong contents.
    #[serde(default)]
    pub env_file: Option<EnvFile>,
    /// For the clone, and held in memory for this checkout's later pushes.
    #[serde(default)]
    pub credential: Option<Credential>,
}

/// Worker to control plane.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "frame")]
pub enum ToServer {
    Hello {
        protocol: u32,
        worker_version: String,
        arch: String,
        cpus: u32,
        memory_mb: u64,
        /// Whether a session on this machine can run containers.
        ///
        /// **No protocol bump.** `#[serde(default)]` and a `DockerState` whose
        /// default is `Unknown`, so a worker from before this omits the field
        /// and the control plane reads it as "not established" — which is what
        /// it is. Reading the silence of an old worker as "no Docker" would be
        /// a claim with no evidence behind it, and bumping the version would
        /// take every worker in a fleet offline until it was upgraded, for a
        /// field nothing depends on to work.
        #[serde(default)]
        docker: ft_core::DockerState,
    },
    /// What this machine has, and what each workspace on it is taking.
    ///
    /// Pushed on a timer rather than answered on request. The control plane has
    /// no way to ask a worker a question and wait for it inside an HTTP
    /// handler, and a `/sessions` that blocked on a round trip to a machine
    /// over a possibly-slow link would be a list that hangs when one host is
    /// unwell.
    ///
    /// **No protocol bump.** A worker too old to send this simply never does,
    /// and the control plane holds `None` for it — which the interface draws as
    /// no meters rather than as empty ones. An old worker keeps working.
    Usage {
        capacity: ft_core::Capacity,
        /// One entry per workspace, named by any one session in it.
        ///
        /// The control plane spreads it back across that workspace's sessions;
        /// see `live_workspaces` for why it is not sent per session.
        workspaces: Vec<(SessionId, ft_core::WorkspaceUsage)>,
    },
    /// Something happened. The worker recorded it before sending it.
    Event {
        seq: i64,
        session_id: SessionId,
        kind: EventKind,
        at: chrono::DateTime<chrono::Utc>,
    },
    PtyOutput {
        session_id: SessionId,
        #[serde(default)]
        pty: Pty,
        /// base64
        data: String,
    },
    PtyClosed {
        session_id: SessionId,
        #[serde(default)]
        pty: Pty,
    },
    /// One line a structured agent printed, and where it sits in the log.
    ///
    /// Forwarded exactly as it arrived. Making sense of it happens in the
    /// control plane, so that a mapping which turns out to be wrong is a deploy
    /// rather than a fleet upgrade — and so that the stored lines can be read
    /// again afterwards to derive a corrected history.
    AgentLine {
        session_id: SessionId,
        line_no: u64,
        line: String,
    },
    /// The agent is blocked and will not continue until somebody answers.
    AgentAsks {
        session_id: SessionId,
        req: String,
        tool_name: String,
        input: serde_json::Value,
    },
    /// Nothing more is coming from this agent. It has exited.
    AgentClosed {
        session_id: SessionId,
    },
    /// The worker stopped following this agent, but the agent is still there.
    ///
    /// Distinct from `AgentClosed`, which used to carry both meanings — and
    /// the second one is a lie that costs a conversation. A watcher can die on
    /// its own (its socket read fails, its stream ends) while the agent carries
    /// on writing to its log; reporting that as the agent closing tore down the
    /// broadcast, and every reader of that conversation stopped mid-word while
    /// the answer went on being written.
    AgentUnwatched {
        session_id: SessionId,
    },
    /// The answer to [`ToWorker::ListFiles`].
    Listed {
        req: ReqId,
        result: Result<Vec<ft_core::FileEntry>, String>,
    },
    /// The answer to [`ToWorker::FindFiles`], best match first.
    Found {
        req: ReqId,
        result: Result<Vec<String>, String>,
    },
    /// Whether a [`ToWorker::ReadFile`] is coming, and how much of it.
    ///
    /// Separate from the pieces because the control plane has to answer a
    /// browser with headers before it can send a body: it needs to know this
    /// worked before the first byte, not after the last.
    FileOpened {
        req: ReqId,
        result: Result<u64, String>,
    },
    /// A piece of a file, in order.
    FileChunk {
        req: ReqId,
        /// base64
        data: String,
        /// The last one. There is no other end-of-file marker.
        last: bool,
    },
    /// Whether a [`ToWorker::TunnelOpen`] connected, and if not, why not.
    ///
    /// Separate from the bytes for the same reason [`ToServer::FileOpened`] is:
    /// the control plane has to answer a browser before it has a body, and
    /// "nothing is listening on 3000" is a sentence somebody can act on rather
    /// than a page that never loads.
    TunnelOpened {
        tunnel: TunnelId,
        result: Result<(), String>,
    },
    /// Bytes from an open tunnel, in order.
    TunnelData {
        tunnel: TunnelId,
        data: Payload,
    },
    /// The far end is done, or gone. No more bytes under this id.
    TunnelClosed {
        tunnel: TunnelId,
        reason: Option<String>,
    },
    /// The control plane may send this many more bytes down this tunnel.
    ///
    /// The mirror of [`ToWorker::TunnelCredit`], and load-bearing for a
    /// different reason: without it a request body the far end is slow to read
    /// would either pile up in the worker's memory or stop the one loop that
    /// serves every session on the machine.
    TunnelCredit {
        tunnel: TunnelId,
        bytes: u32,
    },
    /// How a [`ToWorker::RunAction`] ended.
    ActionDone {
        req: ReqId,
        result: Result<String, String>,
    },
    /// **This workspace has been made, or has failed to be.**
    ///
    /// Not an answer to a request — `CreateWorkspace` is one-way, and the
    /// events it emits are what a person watches. This is for the one caller
    /// that has to know *when it is over*: the scheduler holds a launch
    /// permit, capped at three per pass, and releasing it any earlier than
    /// this means the next three launches start while the last three are
    /// still cutting worktrees.
    ///
    /// It replaces reading `Usage`, which is resource accounting and not
    /// completion. On Linux the workspace is recorded and its cgroup made
    /// *before* checkout, so usage answers while the disk is still filling;
    /// on macOS per-workspace usage is omitted entirely, so it never answers
    /// and every permit was held to the timeout. Neither is a fact about
    /// whether the work is done.
    ///
    /// `ok` is false for a creation that failed, and it is still an
    /// acknowledgement: a failed creation holds nothing and the permit should
    /// go back at once.
    ///
    /// A worker old enough not to send this is refused at the handshake
    /// rather than quietly holding permits — see [`PROTOCOL_VERSION`], which
    /// moved for this and for `CreateWorkspace::skills_required` together.
    WorkspaceCreated {
        session_id: SessionId,
        ok: bool,
    },
    /// The answer to [`ToWorker::Summarize`].
    Summarized {
        req: ReqId,
        /// One per checkout. A session holds any number of them.
        summaries: Vec<ft_core::CheckoutSummary>,
    },
    /// The answer to [`ToWorker::CheckReadiness`].
    ReadinessChecked {
        req: ReqId,
        readiness: ft_core::Readiness,
    },
    /// The answer to [`ToWorker::ProbeAgents`].
    AgentsProbed {
        req: ReqId,
        agents: Vec<AgentPresence>,
    },
    /// The answer to [`ToWorker::InstallAgent`]: the version that landed, or
    /// why none did.
    ///
    /// The version comes back rather than being assumed, because `@latest`
    /// does not say what it resolved to and the directory is named for the
    /// answer.
    AgentInstalled {
        req: ReqId,
        result: Result<String, String>,
    },
    /// The code to show for a [`ToWorker::AgentLoginStart`], or why there is
    /// none.
    AgentLoginPending {
        req: ReqId,
        result: Result<LoginPending, String>,
    },
    /// How that sign-in ended: the credential Codex was given, or why not.
    ///
    /// Minutes after the code, because that is how long a person takes.
    AgentLoginFinished {
        req: ReqId,
        /// What the agent wrote: `auth.json` for Codex, and for an agent
        /// whose credential is a bundle, the JSON object of path to contents
        /// described on [`ft_core::Agent::credential_bundle`].
        result: Result<String, String>,
    },
    /// The agent rotated its own credential, and the vault's copy is now dead.
    ///
    /// Kimi issues a new refresh token every time it spends one, and writes it
    /// into the home it was given — a directory inside a worktree that is
    /// deleted when the workspace is reclaimed. So the vault kept the token
    /// from sign-in, that token was spent by the first session to run, and
    /// every session after it was handed something already used. The account
    /// worked exactly once and then reported itself unauthorised.
    ///
    /// Keyed by session rather than account because the worker is never told
    /// which account it is running; the control plane resolves it, the same way
    /// it resolves a limit.
    ///
    /// **Not an `AgentLine`.** Those are journalled to `agent_lines` verbatim,
    /// which for a credential would mean writing it to the database in the
    /// clear — the thing the vault exists to prevent, and the reason the login
    /// flow deletes its temporary home rather than leaving one on a host.
    AgentCredentialRotated {
        session_id: String,
        /// The same bundle shape a sign-in produces.
        bundle: String,
    },
    /// What an account's plan has left, as the provider last answered.
    ///
    /// ACP carries no quota, so the worker asks the provider on its own timer
    /// and reports what it hears. Off the turn's path deliberately: this is a
    /// standing fact about an account, and a turn that waited on somebody
    /// else's API to finish would be our bookkeeping making an agent look slow.
    ///
    /// Keyed by session because the worker is never told which account it runs.
    AgentLimits {
        session_id: String,
        windows: Vec<LimitWindow>,
    },
    /// The answer to [`ToWorker::ProbeRemote`].
    RemoteProbed {
        req: ReqId,
        result: Result<RemoteInfo, ProbeFailure>,
    },
    /// A command failed. Distinct from a session failing.
    Error {
        session_id: Option<SessionId>,
        code: String,
        message: String,
    },
    Pong,
}

/// One quota window of a plan, on its way to `agent_account_limits`.
///
/// Per cent to a tenth, and unix seconds: a provider that reports a ratio and
/// an ISO timestamp is converted before it gets here rather than after, so
/// every reader downstream sees one shape whoever it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimitWindow {
    pub window: String,
    pub used_percent: f32,
    pub resets_at: Option<i64>,
}

/// Browser sign-in details, with a code for providers that use device codes.
///
/// The code is empty for a provider whose flow is link-only — Cursor opens a
/// browser and approves there — so a client shows the link alone rather than
/// an empty box somebody is meant to read a code out of.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginPending {
    /// The short code to type, or empty for Cursor's link-only flow.
    pub user_code: String,
    /// The verification link to open.
    pub verification_url: String,
}

/// Why a handshake was refused.
#[derive(Debug, thiserror::Error)]
pub enum HandshakeError {
    #[error("worker speaks protocol {theirs}, we speak {ours}")]
    VersionMismatch { ours: u32, theirs: u32 },
    #[error("expected a Hello frame, got something else")]
    NotHello,
    #[error("the worker closed the connection before saying hello")]
    Closed,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second agent survives the wire.
    ///
    /// `ToWorker` is internally tagged, and an internally-tagged newtype
    /// variant only works when what it wraps serialises as a map. That is true
    /// of a struct and quietly false of most other things, so it is worth
    /// asserting rather than assuming.
    #[test]
    fn starting_another_agent_round_trips() {
        let frame = ToWorker::StartAgent(Box::new(StartAgent {
            session_id: SessionId::from_stored("s_second".to_string()),
            workspace: "agent-auth-refactor-wheped1g".into(),
            prompt: String::new(),
            agent: Agent::Codex,
            title: "Auth refactor".into(),
            repo: Some("acme/backend".into()),
            branch: Some("agent/auth-refactor".into()),
            base: Some("main".into()),
            size: WorkspaceSize::Medium,
            share: Default::default(),
            env: vec![("KEY".into(), "value".into())],
            agent_home: Vec::new(),
            workspace_session: None,
            skills: Vec::new(),
            persona: String::new(),
        }));

        let wire = serde_json::to_string(&frame).expect("encoding");
        assert!(wire.contains("\"frame\":\"StartAgent\""), "{wire}");

        let back: ToWorker = serde_json::from_str(&wire).expect("decoding");
        match back {
            ToWorker::StartAgent(spec) => {
                assert_eq!(spec.workspace, "agent-auth-refactor-wheped1g");
                assert_eq!(spec.agent, Agent::Codex);
                assert!(spec.prompt.is_empty());
            }
            other => panic!("came back as {other:?}"),
        }
    }

    /// A control plane that knows about the issue, and a worker that does not.
    ///
    /// `Describe` used to be a unit variant, and every worker in the field
    /// still decodes it as one. Serde's internally-tagged unit visitor drains
    /// the map and ignores what it does not recognise, so the fields added
    /// here cost an old worker nothing — it describes the diff, as it always
    /// did. This asserts the shape that relies on: a map, tagged `Describe`.
    #[test]
    fn describing_stays_a_tagged_map_whatever_it_carries() {
        let wire = serde_json::to_string(&Action::Describe {
            asked_for: Some("make the thing faster".into()),
            task: Some(Box::new(Tracked {
                key: "#32".into(),
                url: "https://github.com/acme/web/issues/32".into(),
                title: Some("the thing is slow".into()),
                body: None,
            })),
            env: vec![("CLAUDE_CODE_OAUTH_TOKEN".into(), "sk-ant-oat".into())],
        })
        .expect("encoding");

        assert!(wire.contains("\"action\":\"Describe\""), "{wire}");
        assert!(wire.contains("asked_for"), "{wire}");
        // Absent rather than null, so nothing has to distinguish the two.
        assert!(!wire.contains("\"body\""), "{wire}");
        // A secret is still a plain string on the wire; only printing it
        // differs. The worker sets it as a variable, so anything else would
        // arrive as the wrong value.
        assert!(wire.contains("\"sk-ant-oat\""), "{wire}");
    }

    /// And the other direction: a control plane too old to send either.
    #[test]
    fn describing_with_no_context_is_still_understood() {
        let back: Action = serde_json::from_str(r#"{"action":"Describe"}"#).expect("decoding");
        match back {
            Action::Describe {
                asked_for,
                task,
                env,
            } => {
                assert!(asked_for.is_none());
                assert!(task.is_none());
                assert!(env.is_empty());
            }
            other => panic!("came back as {other:?}"),
        }
    }

    #[test]
    fn an_answer_is_read_from_either_worker() {
        let new = Described::read(r##"{"title":"feat: x","body":"Because.","issues":["#18"]}"##);
        assert_eq!(new.title, "feat: x");
        assert_eq!(new.issues, vec!["#18"]);

        // A worker that predates issues, and the shape it has always sent.
        let old = Described::read("feat: x\n\nBecause.");
        assert_eq!(old.title, "feat: x");
        assert_eq!(old.body, "Because.");
        assert!(old.issues.is_empty());

        // A title on its own is still an answer.
        assert_eq!(Described::read("docs: typo").title, "docs: typo");
    }

    #[test]
    fn a_credential_never_prints_itself() {
        // Frames are logged. A token that shows up in a log has escaped.
        let c = Credential {
            username: "x-access-token".into(),
            secret: "ghp_averyrealsecret".into(),
        };
        let shown = format!("{c:?}");
        assert!(!shown.contains("averyrealsecret"), "{shown}");
        assert!(shown.contains("redacted"), "{shown}");
    }

    /// The same for the variable an agent authenticates with. A describing
    /// action carries one, and `{action:?}` is written into the vault's own
    /// access log.
    #[test]
    fn a_secret_variable_never_prints_itself() {
        let action = Action::Describe {
            asked_for: None,
            task: None,
            env: vec![("CLAUDE_CODE_OAUTH_TOKEN".into(), "sk-ant-oat-real".into())],
        };
        let shown = format!("{action:?}");
        assert!(!shown.contains("sk-ant-oat-real"), "{shown}");
        assert!(shown.contains("CLAUDE_CODE_OAUTH_TOKEN"), "{shown}");
        assert!(shown.contains("redacted"), "{shown}");
    }

    #[test]
    fn a_probe_result_round_trips_both_ways() {
        for result in [
            Ok(RemoteInfo {
                default_branch: "trunk".into(),
                branches: vec!["trunk".into()],
                empty: false,
            }),
            Err(ProbeFailure::Denied),
        ] {
            let frame = ToServer::RemoteProbed {
                req: "r_1".into(),
                result,
            };
            let json = serde_json::to_string(&frame).unwrap();
            let back: ToServer = serde_json::from_str(&json).unwrap();
            assert!(matches!(back, ToServer::RemoteProbed { .. }), "{json}");
        }
    }

    #[test]
    fn a_tunnel_round_trips_in_both_directions() {
        let out = ToWorker::TunnelOpen {
            tunnel: "t_1".into(),
            session_id: SessionId::from_stored("s_abc"),
            port: 3000,
        };
        let back: ToWorker = serde_json::from_str(&serde_json::to_string(&out).unwrap()).unwrap();
        assert!(matches!(back, ToWorker::TunnelOpen { port: 3000, .. }));

        let out = ToWorker::TunnelData {
            tunnel: "t_1".into(),
            data: Payload::of(b"GET / HTTP/1.1\r\n"),
        };
        let back: ToWorker = serde_json::from_str(&serde_json::to_string(&out).unwrap()).unwrap();
        match back {
            ToWorker::TunnelData { data, .. } => {
                assert_eq!(data.bytes().unwrap(), b"GET / HTTP/1.1\r\n")
            }
            other => panic!("{other:?}"),
        }

        for frame in [
            ToWorker::TunnelClose {
                tunnel: "t_1".into(),
                half: true,
            },
            ToWorker::TunnelCredit {
                tunnel: "t_1".into(),
                bytes: 65536,
            },
        ] {
            let json = serde_json::to_string(&frame).unwrap();
            serde_json::from_str::<ToWorker>(&json).unwrap();
        }

        for frame in [
            ToServer::TunnelOpened {
                tunnel: "t_1".into(),
                result: Ok(()),
            },
            ToServer::TunnelOpened {
                tunnel: "t_1".into(),
                result: Err("nothing is listening on 3000".into()),
            },
            ToServer::TunnelData {
                tunnel: "t_1".into(),
                data: Payload::of(b"HTTP/1.1 200 OK"),
            },
            ToServer::TunnelClosed {
                tunnel: "t_1".into(),
                reason: None,
            },
            ToServer::TunnelCredit {
                tunnel: "t_1".into(),
                bytes: 65536,
            },
        ] {
            let json = serde_json::to_string(&frame).unwrap();
            serde_json::from_str::<ToServer>(&json).unwrap();
        }
    }

    /// What goes through a tunnel is somebody's application, headers and all.
    #[test]
    fn a_tunnels_bytes_are_not_in_the_log() {
        let frame = ToWorker::TunnelData {
            tunnel: "t_1".into(),
            data: Payload::of(b"Cookie: session=averyrealsecret"),
        };
        let shown = format!("{frame:?}");
        assert!(!shown.contains("averyrealsecret"), "{shown}");
        // base64 of the same string, in case it is printed undecoded.
        assert!(!shown.contains(&encode(b"averyrealsecret")), "{shown}");
        assert!(shown.contains("base64 bytes"), "{shown}");
    }

    #[test]
    fn frames_round_trip() {
        let frame = ToWorker::PtyResize {
            session_id: SessionId::from_stored("s_abc"),
            pty: Pty::Shell,
            cols: 120,
            rows: 40,
        };
        let json = serde_json::to_string(&frame).unwrap();
        let back: ToWorker = serde_json::from_str(&json).unwrap();
        assert!(matches!(
            back,
            ToWorker::PtyResize {
                cols: 120,
                pty: Pty::Shell,
                ..
            }
        ));
    }

    /// Which terminal a frame is about was added after workers were already
    /// running on machines somebody else has to upgrade. A frame without it is
    /// about the agent's terminal, which is what every frame meant before.
    #[test]
    fn a_terminal_frame_without_a_target_is_the_agents() {
        let older = r#"{"frame":"PtyOpen","session_id":"s_abc","cols":80,"rows":24}"#;
        let back: ToWorker = serde_json::from_str(older).unwrap();
        assert!(matches!(
            back,
            ToWorker::PtyOpen {
                pty: Pty::Shell,
                ..
            }
        ));

        let older = r#"{"frame":"PtyOutput","session_id":"s_abc","data":"aGk="}"#;
        let back: ToServer = serde_json::from_str(older).unwrap();
        assert!(matches!(
            back,
            ToServer::PtyOutput {
                pty: Pty::Shell,
                ..
            }
        ));
    }

    #[test]
    fn the_tag_is_a_readable_discriminator() {
        // Frames get read by humans in logs. The tag should say what it is.
        let json = serde_json::to_string(&ToWorker::Ping).unwrap();
        assert!(json.contains("\"frame\":\"Ping\""), "{json}");
    }
}
