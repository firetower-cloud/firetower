//! Sessions and the workspaces they run on.

use crate::{
    Agent, DirectoryId, HostId, ProjectId, RepoId, ResourcePath, SessionId, SessionStatus, UserId,
    WorkspaceId, WorkspaceUsage,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// One repository checked out into a session's workspace.
///
/// A session used to be one of these, spread across three nullable columns on
/// the session itself. It is a list now, because the work is often two
/// repositories — a client and the API it calls — and two sessions that cannot
/// see each other is not an answer to that.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Checkout {
    /// Absent when the repository has since been disconnected. The slug is what
    /// this checkout *is*, and that does not stop being true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_id: Option<RepoId>,
    /// `acme/backend`
    pub slug: String,
    /// The branch it was cut from.
    pub base: String,
    /// The branch git actually made.
    ///
    /// Not always the one asked for: the same prompt twice wants the same
    /// name, and git numbers the second. Per checkout because git may number
    /// differently in each repository.
    pub branch: String,
    /// Where it sits inside the workspace.
    ///
    /// Empty means the checkout *is* the workspace — how every session made
    /// before a session could hold more than one is laid out on disk. Those
    /// directories are not moving.
    #[serde(default)]
    pub path: String,
    /// Why it is not there, when it is not.
    ///
    /// A repository the host could not reach fails its own checkout rather than
    /// the session: two of three is still a session worth having, and saying
    /// which one is missing beats pretending it was never asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
    /// Where this repository's pull request went, once it has one.
    ///
    /// Per repository, because that is what a git host can represent: one
    /// change across two repositories is two pull requests that point at each
    /// other, not one object spanning both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<String>,
    /// What became of it, last time anybody asked.
    ///
    /// `None` is not `Open`: one means nobody has looked, the other means we
    /// looked and it is still waiting for a reviewer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_state: Option<PullState>,
}

/// What became of a pull request.
///
/// Merged and abandoned are the same `state` to a git host — only the moment it
/// was merged tells them apart — so the reading happens once, here, rather than
/// in every screen that shows one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum PullState {
    Open,
    Merged,
    /// Closed without merging. The branch and the work are still there.
    Closed,
}

impl Checkout {
    /// What to call the directory it lives in, for anything showing a path.
    pub fn dir(&self) -> &str {
        if self.path.is_empty() {
            "."
        } else {
            &self.path
        }
    }

    /// Whether it is actually on disk.
    pub fn ready(&self) -> bool {
        self.trouble.is_none()
    }
}

/// The directory name a repository gets inside a workspace.
///
/// The last part of the slug, so `acme/backend` becomes `backend` — that is
/// what somebody would call it, and it is what a path in a message should say.
/// Two repositories with the same last part get the owner as well, which the
/// caller resolves by passing what it has already used.
pub fn checkout_dir(slug: &str, taken: &[String]) -> String {
    let leaf = slug.rsplit('/').next().unwrap_or(slug);
    let safe = |name: &str| -> String {
        name.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect()
    };

    let first = safe(leaf);
    if !taken.contains(&first) {
        return first;
    }

    // `acme-backend`, rather than a number nobody can read.
    let whole = safe(&slug.replace('/', "-"));
    if !taken.contains(&whole) {
        return whole;
    }
    for n in 2..1000 {
        let candidate = format!("{first}-{n}");
        if !taken.contains(&candidate) {
            return candidate;
        }
    }
    first
}

/// The default for [`Session::may_write`]: a function, because
/// `serde(default = "...")` takes a path rather than a literal.
fn yes() -> bool {
    true
}

/// A line of work with a conversation attached and a branch at the end.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: SessionId,
    /// Whoever started it.
    ///
    /// Everything else about who may do what follows from this: who can open
    /// the session, whose token pushes its branch, whose name goes on its
    /// commits. Carried on the session rather than looked up each time,
    /// because every one of those questions is asked while it is already
    /// loaded.
    pub owner: UserId,
    /// What to call the owner, so a shared list can say whose this is.
    ///
    /// Sent because it cannot be looked up: listing the people in an
    /// organisation is an administrator's request, and a member seeing a
    /// colleague's workspace still has to be told a name rather than an id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_name: Option<String>,
    /// Which directory the workspace is filed in — `u/kevin/…` for somebody's
    /// own, `d/backend/…` once it has been handed to a directory.
    pub path: ResourcePath,
    /// Which project this workspace belongs with, if any.
    ///
    /// Orthogonal to `path`, which is the whole of the claim: joining or
    /// leaving a project leaves the path byte-identical, and being in one
    /// changes nobody's access to anything.
    ///
    /// **The id, never the name.** A client that can read the project names
    /// it; one that cannot has nothing to show. A name here would be a name
    /// somebody was never granted.
    ///
    /// **And the id only to somebody who can reach the project.** A project
    /// shares its workspaces' permission root, so anybody who reaches this
    /// workspace *through its path* reaches the project too — but `extra_perms`
    /// names a person on **one row**, so two workspaces under one root can have
    /// different audiences, and an exception on this workspace carries nothing
    /// on the project it belongs to. An id is not nothing to such a person: it
    /// is a correlation handle, disclosing that a project exists they cannot
    /// read, which of the workspaces they can reach are grouped together, and
    /// when one joins or leaves.
    ///
    /// So the read that answers a request resolves this through the access
    /// predicate at `Viewer` and leaves it **absent** when they may not see it
    /// — the same "absent, not refused" the rest of the product follows.
    /// Project visibility is a subset of workspace visibility because the read
    /// enforces it, not because the path model guarantees it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    /// Whether whoever asked for this may act in it, or only watch.
    ///
    /// **Sent, because it cannot be derived.** The level was deliberately left
    /// off this type once, on the grounds that a client already holds the
    /// directories it can see and can work the answer out from the path. That
    /// stopped being true the moment a single workspace could be shared to one
    /// person by name: an exception lives on the resource, in no directory, so
    /// there is nothing on the client that mentions it.
    ///
    /// Without it, a viewer was shown a composer, typed, pressed send, and the
    /// server answered 404 — which the screen reported as "Working — nothing
    /// heard", because an echo had already been added optimistically. A
    /// control that is drawn and then refused is worse than one that is
    /// absent: it reads as the product being broken.
    ///
    /// `true` by default so that a client talking to a control plane that
    /// predates this field behaves as it did before, rather than deciding
    /// everybody is a spectator.
    #[serde(default = "yes")]
    pub may_write: bool,
    /// Whether whoever asked may speak *in this conversation*.
    ///
    /// Writer on the workspace this session is in — the same answer
    /// `may_write` gives, asked about the conversation rather than the place.
    /// It was once narrower: true only for the person who started the session,
    /// so a colleague with writer could open a terminal in the workspace and
    /// not type into the agent sitting in it. Two people on one conversation
    /// is what that cost, and `docs/multiplayer.md` is why it was paid.
    ///
    /// **Still two fields, because they are still two questions.** A viewer
    /// may read a conversation and may not speak in it, so neither field is
    /// derivable from the other for every reader — and an older client reads
    /// an absent field as `true`, which would put a composer in front of a
    /// viewer the day this one went away.
    ///
    /// `true` by default, for the same reason `may_write` is.
    #[serde(default = "yes")]
    pub may_speak: bool,
    /// Assigned once, never reused, and the same for as long as the session
    /// exists. What `name` is derived from, and what a name that has been
    /// changed can always be traced back to.
    pub number: i64,
    /// What to call it. `Agent 3` until somebody says otherwise.
    ///
    /// Separate from `title`, which is cut from the prompt and describes the
    /// work. This one identifies the session, which is a different job: five
    /// sessions on one repository all called "Ask me…" are impossible to tell
    /// apart, and renaming one of them to "the flaky test" fixes that.
    pub name: String,
    /// The first checkout's slug, or `None` for a bare agent.
    ///
    /// A convenience for the places that want one name — a row in a list, a
    /// caption. [`Session::checkouts`] is what is actually true.
    pub repo: Option<String>,
    /// Short, derived from the prompt — the prompt itself lives in the transcript.
    /// The task this worktree was cut for, if it came from one.
    ///
    /// Source-scoped — `github:acme/web#5138` — so a second tracker cannot
    /// collide with the first. Everything else about the task is read from the
    /// tracker when somebody looks; these two are ours, and they are what lets
    /// the rail show `#5138` and shipping offer to close it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_url: Option<String>,
    pub title: String,
    pub prompt: String,
    /// The first checkout's branch, or `None` for a bare agent.
    ///
    /// Every checkout in a session is cut with the same requested name, so this
    /// is the right thing to show once — but git may have numbered them
    /// differently, so anything acting on a branch reads it from the checkout.
    pub branch: Option<String>,
    pub base: Option<String>,
    /// Every repository checked out into this session's workspace.
    ///
    /// Empty for a bare agent. One for most sessions. The whole point of the
    /// list is the third case.
    #[serde(default)]
    pub checkouts: Vec<Checkout>,
    pub agent: Agent,
    pub size: WorkspaceSize,
    #[serde(default)]
    pub share: Share,
    /// What this session's workspace is taking of its machine, right now.
    ///
    /// Not stored. Filled in from what the host last reported, so it is absent
    /// on a session whose worker cannot measure and on one whose first report
    /// has not landed — which the interface draws the same way, as no meters.
    #[serde(default)]
    pub usage: Option<WorkspaceUsage>,
    pub status: SessionStatus,
    /// Why it is in that status, when whatever set it knew.
    ///
    /// Only ever the agent's own words, and only for the statuses that mean
    /// your move. Cleared when it goes back to working — a question that has
    /// been answered is not worth keeping on screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// When it was removed from here without the machine being told.
    ///
    /// Set only by a forced removal: the host was not answering, so nobody
    /// could tear the workspace down. The session is `Ended` here from that
    /// moment, and the agent may well still be running there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forgotten_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Where the pull request is, once one has been opened.
    ///
    /// Remembered so a screen can tell "pushed" from "already open" without
    /// asking GitHub, which is what lets one control name the next step rather
    /// than offering every verb at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<String>,
    /// What the agent proposed calling this work, when it finished.
    ///
    /// A draft to edit rather than a box to fill. Nothing acts on it: it is
    /// what the review sheet starts with, and whoever is shipping decides what
    /// it actually says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_body: Option<String>,
    /// The session that asked for this one, when a session did.
    ///
    /// Absent for everything a person started, which is every session there
    /// was until a lead could ask for a child. What hangs off this edge is in
    /// the control plane: a child's hand-back goes to its lead rather than
    /// into the inbox, and ending the lead ends the tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<SessionId>,
    /// The profile this session was started as, by id, when it was started as
    /// one. What decides whether it may delegate — a Manager may — and what the
    /// rail reads to say which kind of agent a workspace holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    /// The agent team this session is running inside, when it is running
    /// inside one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_id: Option<String>,
    /// Which position of that team it occupies.
    ///
    /// **This is what decides who it may hand work to.** The children of this
    /// position are the profiles `spawn` will resolve a name against, which
    /// is what replaced a profile carrying its own reach. A child inherits
    /// the position it was spawned into, which is how a team gets depth. The
    /// one session with no position that still hands work out is "Just an
    /// agent" — no profile either, and started by a person — which reaches
    /// every profile its owner can see.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_id: Option<String>,
    /// What the lead said this child was for, in its own words.
    ///
    /// Carried so the child's own screen can say why it exists — the first
    /// question anyone asks about a workspace they did not open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawn_reason: Option<String>,
    /// The plan the agent is keeping, when it set one through `firetower:plan`.
    ///
    /// The cross-engine fallback. Claude Code's todo list and Codex's own plan
    /// already arrive live on the turn stream and are what the rail prefers;
    /// this is for an engine with no plan tool of its own, and is read only
    /// when the live one is empty.
    #[serde(default)]
    pub plan: Vec<crate::turn::PlanStep>,
    pub host_id: HostId,
    pub workspace_id: Option<WorkspaceId>,
    /// What this session is going to do, in order, decided when it was created.
    ///
    /// Here rather than inferred from events so the screen has something to
    /// show before the worker has said a word — the difference between "this
    /// is fetching a repository" and a blank page.
    #[serde(default)]
    pub steps: Vec<crate::Step>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// What the API accepts to launch one.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewSession {
    /// Named connection to use. Omit for the default for this agent.
    #[serde(default)]
    pub account_id: Option<String>,
    /// Omit for a bare agent: a workspace with nothing checked out.
    ///
    /// Kept alongside `repos` so that anything holding one repository still
    /// works; when both are given, this one goes first.
    #[serde(default)]
    pub repo_id: Option<RepoId>,
    /// Every repository to check out, in the order they should appear.
    ///
    /// Each may name its own base branch; the working branch is the session's
    /// and is the same in all of them, which is what makes a change across two
    /// repositories reviewable.
    #[serde(default)]
    pub repos: Vec<NewCheckout>,
    /// What to ask for first. Optional, because a workspace is a place before
    /// it is a task: you may want the branch checked out and an agent waiting
    /// in it, and to say what you want once you are looking at the files.
    ///
    /// Absent means the agent starts and says nothing until you do.
    #[serde(default)]
    pub prompt: Option<String>,
    /// The task this is for, when it was started from one.
    #[serde(default)]
    pub task_key: Option<String>,
    #[serde(default)]
    pub task_url: Option<String>,
    #[serde(default = "default_agent")]
    pub agent: Agent,
    /// Omit to let the scheduler choose.
    #[serde(default)]
    pub host_id: Option<HostId>,
    /// Which directory to file the workspace in, and therefore who will be able
    /// to see it.
    ///
    /// Omit for your own space, which is what a workspace has always been.
    /// Naming one hands it to that directory at the one moment when nobody has
    /// to be told it changed hands.
    #[serde(default)]
    pub directory_id: Option<DirectoryId>,
    /// Which project the workspace belongs with. Omit for none.
    ///
    /// **Beside `directory_id` and not instead of it.** They answer different
    /// questions — one is who can reach this, the other is what it belongs
    /// with — and a workspace can have both. What it cannot have is a project
    /// under a different permission root, so naming a directory here *and* a
    /// project of your own is refused rather than silently resolved.
    #[serde(default)]
    pub project_id: Option<ProjectId>,
    /// The branch to start from. Omit for the repository's default.
    #[serde(default)]
    pub base: Option<String>,
    /// The branch the agent works on. Omit to derive one from the prompt.
    ///
    /// Named by whoever starts the session, because this is what ends up on a
    /// pull request and a machine-written slug is a poor thing to live with.
    #[serde(default)]
    pub branch: Option<String>,
    /// A workspace to start this agent in, instead of making one.
    ///
    /// The place already exists — its host, its repositories, its branch and
    /// its directory — so all of those are read from it and anything sent
    /// alongside is ignored. What is left is the agent and what to ask it.
    ///
    /// This is how a workspace comes to hold two agents: they are two sessions
    /// naming one `workspace_id`, each with its own conversation.
    #[serde(default)]
    pub workspace_id: Option<WorkspaceId>,
    /// What to call the workspace. Omit to derive one from the branch.
    ///
    /// The name a person reads in the rail, not an identifier: it is free text,
    /// it can be changed afterwards, and two workspaces may share one. The
    /// branch is what has to be unique, and git enforces that itself.
    #[serde(default)]
    pub name: Option<String>,
    /// Whether the `name` above was *chosen* rather than derived.
    ///
    /// Omit — which every client but one does — and it was derived, which is
    /// what the desktop and the phone do when they cut the first line of the
    /// prompt to 80 characters. A derived name is not a choice, so it leaves
    /// the workspace claimable and the agent names it on its first turn.
    ///
    /// The web's New Workspace form is the exception: its name field is one a
    /// person types into, so it sends [`NamedBy::Human`] and the agent leaves
    /// that name alone for good. This is the only case where the feature could
    /// otherwise overwrite something somebody wrote.
    #[serde(default)]
    pub name_set_by: Option<NamedBy>,
    #[serde(default)]
    pub size: WorkspaceSize,
    /// How this workspace competes when the machine is busy.
    ///
    /// Defaulted, so a caller that has never heard of it opens a workspace that
    /// takes its turn — which is what every workspace did before there was a
    /// choice.
    #[serde(default)]
    pub share: Share,
    /// The profile to start as, by id. Omit for a plain agent with no persona.
    ///
    /// It shapes the agent's system prompt and pins the engine when it names
    /// one. It no longer decides whether this session may delegate: that is
    /// `team` below, and a profile started on its own cannot hand work to
    /// anybody.
    #[serde(default)]
    pub profile: Option<String>,
    /// The agent team to start, by id.
    ///
    /// **You never talk to a team; you talk to its lead.** Naming one starts
    /// its lead profile with the team behind it — the session stands on the
    /// team's root position, and the positions under that are what it may hand
    /// work to. Naming a team and a profile that is not its lead is refused.
    #[serde(default)]
    pub team: Option<String>,
    /// Model, effort, permissions and sandbox to start with, overriding what
    /// this person last used. What the New page's picker sends; once the
    /// session has run a turn, its own choices are what a restart remembers.
    #[serde(default)]
    pub settings: crate::controls::Preferred,
    /// The skills to start with, by id. Omit (null) to take your defaults for
    /// the repositories; a list — including an empty one — overrides them.
    #[serde(default)]
    pub skills: Option<Vec<String>>,
}

/// Who last deliberately named a workspace.
///
/// The whole of what makes the agent's self-rename safe. `None` on a workspace
/// — which is every workspace that exists today, and every one whose name was
/// derived from a prompt — means nobody has chosen a name and the agent may
/// claim it once. Anything else means it may not, ever again: a second agent
/// write is refused because naming is once, and a human write is refused
/// because a person always wins.
///
/// Spelled in lower case on the wire because that is how it is spelled in the
/// column, and the value crosses between the two often enough that two
/// spellings would be two things to keep in step. The wire convention — an
/// enum value stays the symbol it is — exists so a *client* reads the same
/// word the code does, and here the client, the code and the database all read
/// the same word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum NamedBy {
    /// The agent, on its first turn, through `rename_workspace`.
    Agent,
    /// A person, through the rename endpoint or the create form.
    Human,
}

impl NamedBy {
    /// What the column holds, and what a refusal calls them.
    pub fn as_str(&self) -> &'static str {
        match self {
            NamedBy::Agent => "agent",
            NamedBy::Human => "human",
        }
    }

    /// Parsed back out of the column.
    ///
    /// `from_stored` rather than `from_str`, following the ids: this reads one
    /// specific thing — what the `name_set_by` column holds — and a
    /// `FromStr` impl would advertise a general parse of arbitrary text that
    /// nothing wants.
    pub fn from_stored(value: &str) -> Option<NamedBy> {
        match value {
            "agent" => Some(NamedBy::Agent),
            "human" => Some(NamedBy::Human),
            _ => None,
        }
    }
}

/// One repository to check out, as the API accepts it.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewCheckout {
    pub repo_id: RepoId,
    /// The branch to start from. Omit for the repository's own default.
    #[serde(default)]
    pub base: Option<String>,
}

fn default_agent() -> Agent {
    Agent::ClaudeCode
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
pub enum WorkspaceSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl WorkspaceSize {
    /// (cpus, memory in MB)
    pub fn resources(&self) -> (u32, u64) {
        match self {
            Self::Small => (1, 2048),
            Self::Medium => (2, 4096),
            Self::Large => (4, 8192),
        }
    }
}

/// How a workspace competes for a machine that two of them want at once.
///
/// The other half of [`WorkspaceSize`], and a different question. A size is how
/// much a workspace may have at most; a share is who yields when both want the
/// same core in the same moment. Which means a size can be promised in
/// gigabytes and a share cannot be promised in anything — on a quiet machine
/// every share gets everything, and this only starts to decide between them
/// once somebody else is working too.
///
/// Here rather than in the worker because both ends read it: the control plane
/// offers the choice and stores it, and the worker turns it into a number the
/// kernel understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Share {
    /// Waits for the others. Still works, just slower.
    Yields,
    /// Takes its turn.
    #[default]
    Equal,
    /// Goes first, and the others slow down to allow it.
    TakesMore,
}

impl Share {
    /// What this is worth against the others, on the kernel's own scale where
    /// 100 is the default weight.
    ///
    /// Measured rather than assumed: two cgroups at 100 and 400, each burning
    /// two cores for ten seconds, split them 3.92 to 15.67 core-seconds. That
    /// is 1:4.00, at 98% of the machine used — which is the property a weight
    /// has and a cap does not.
    pub fn weight(self) -> u32 {
        match self {
            Self::Yields => 50,
            Self::Equal => 100,
            Self::TakesMore => 400,
        }
    }

    /// How much of its ceiling this workspace keeps when the machine runs
    /// short, as a fraction.
    ///
    /// Memory is where the share stops being a share. A core nobody is using is
    /// handed over and taken back in the same millisecond; a gigabyte already
    /// written to is gone until something dies. So this cannot divide memory
    /// continuously — it can only set the order the kernel reclaims in, which
    /// is what "first to be squeezed" and "holds on to it" mean.
    pub fn protection(self) -> f64 {
        match self {
            Self::Yields => 0.2,
            Self::Equal => 0.4,
            Self::TakesMore => 0.7,
        }
    }
}

/// Where a session's work physically happens.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub id: WorkspaceId,
    pub session_id: SessionId,
    pub host_id: HostId,
    /// Absolute path to the worktree on the host.
    pub path: String,
    pub tmux_session: String,
    pub size: WorkspaceSize,
}

/// The words a derived name is never built out of.
///
/// Articles, prepositions, conjunctions, the copula and its auxiliaries,
/// pronouns and the intensifiers that pad spoken English. What is left is the
/// nouns and the verbs, which is the part that says what the work is.
///
/// **Not negations.** `no` and `not` are short and look like filler and are
/// nothing of the kind: dropping them from *do not retry the webhook* leaves a
/// name that says the opposite of the work.
///
/// **Not phrasal particles** either — `out`, `up`, `down`, `over`, `into`.
/// *Roll out the meter* is not *roll the meter*, and a list that cannot tell a
/// preposition from a particle should keep both.
const SKIP: &[&str] = &[
    "a", "about", "am", "an", "and", "any", "are", "as", "at", "be", "because", "been", "being",
    "but", "by", "can", "could", "did", "do", "does", "for", "from", "had", "has", "have", "he",
    "her", "hers", "him", "his", "how", "i", "if", "in", "is", "it", "its", "just", "may", "me",
    "might", "mine", "must", "my", "of", "on", "or", "our", "ours", "really", "she", "should",
    "so", "some", "than", "that", "the", "their", "theirs", "them", "then", "there", "these",
    "they", "this", "those", "to", "too", "us", "very", "was", "we", "were", "what", "when",
    "where", "which", "while", "who", "why", "will", "with", "would", "you", "your", "yours",
];

/// How many significant words a derived name is worth.
///
/// Five is enough to tell two branches apart in `git branch` and few enough
/// that the list is still readable down its left-hand side.
const WORDS: usize = 5;

/// And how long, in characters, whatever those five words came to.
///
/// A word count is not a length: five long compound words make a name nobody
/// reads at a glance. The count is the ceiling and this is the cap.
///
/// **A branch's constraint, not a name's.** It exists because a branch is read
/// in a column of `git branch` output and on a pull request, where a long one
/// pushes everything beside it off the line. A title has the width of the rail
/// to sit in, so [`title_from`] does not apply this — the word count is the
/// whole of its budget.
const WIDTH: usize = 32;

/// The significant words of a prompt, in order, at most [`WORDS`] of them.
///
/// Where the branch and the title agree, and the only place either of them
/// decides what the work is called. What they do with the answer differs by
/// exactly one thing: the branch is then cut to [`WIDTH`].
fn significant(prompt: &str) -> Vec<String> {
    prompt
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .filter(|w| !SKIP.contains(w))
        .take(WORDS)
        .map(|w| w.to_string())
        .collect()
}

/// Derive a branch-safe slug from what the user typed.
///
/// Firetower names the branch; naming branches is a chore and the prompt already
/// says what the work is.
///
/// **Must agree with `branchFor` in `desktop/src/ui/StartComposer.tsx`.** The
/// composer draws the branch in its footer before anybody commits to it and
/// then sends that name, so this is only reached by a client that sent none —
/// but a footer previewing one answer while this produces another is worse
/// than a footer previewing nothing. The cases both are written for are in
/// `a_slug_is_the_rule_the_composer_draws` below and in
/// `desktop/src/ui/seeded.test.ts`: the same list, on both sides.
///
/// *Okay so there is a team that is working security design* is the shape this
/// exists for — filler dropped, five significant words at most, cut on a word
/// boundary, and `okay-team-working-security` at the end of it.
pub fn slugify(prompt: &str) -> String {
    let kept = significant(prompt);
    if kept.is_empty() {
        return "work".to_string();
    }
    few_words(&kept.join("-"), WIDTH)
}

/// A slug cut to a length, on a word boundary.
///
/// The twin of `fewWords` in the composer, and the rules are its rules: cut
/// between words rather than mid-word, because a branch ending in `…-ea` reads
/// as a typo; and when the cut lands on a word of three letters or fewer, drop
/// it, because `quota-meter-rounds-the` reads as a sentence that was
/// interrupted while `quota-meter-rounds` reads as a name.
///
/// Only when it had to cut. A name that already fits keeps its last word
/// whatever its length — `add-retry-queue-job` ends on three letters that are
/// the whole point of it.
///
/// Byte indexing is safe: everything that reaches here has been through the
/// mapping above, so it holds nothing but `a-z`, `0-9` and `-`.
fn few_words(full: &str, within: usize) -> String {
    if full.len() <= within {
        return full.to_string();
    }
    let cut = &full[..=within];
    let kept = match cut.rfind('-') {
        Some(at) if at > 0 => &cut[..at],
        _ => &full[..within],
    };
    match kept.rsplit_once('-') {
        Some((head, last)) if last.len() <= 3 => head.to_string(),
        _ => kept.to_string(),
    }
}

/// A short human title, from the same words as the branch.
///
/// The same [`significant`] words, and **not** the branch's character cap.
/// That cap is there because a branch sits in a column of `git branch` output;
/// a title sits in the rail with the width of a row, and cutting it to 32
/// characters loses a word for a constraint that is not its own —
/// *Regenerate authorization* where the work was *regenerate authorization
/// middleware configuration fixtures*. The word count is the whole budget
/// here.
///
/// So the two can differ, and `slugify` is not called: a title that went
/// through it would inherit the cut. What they share is the list above and
/// [`significant`], which is the part that decides what the work is called.
pub fn title_from(prompt: &str) -> String {
    let kept = significant(prompt);
    let words = if kept.is_empty() {
        "work".to_string()
    } else {
        kept.join(" ")
    };
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => words,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checkout_is_called_what_somebody_would_call_it() {
        // The last part of the slug: that is the name in conversation, and it
        // is what a path in a message should say.
        assert_eq!(checkout_dir("acme/backend", &[]), "backend");
        assert_eq!(
            checkout_dir("kevinpiac/sandbox-firetower", &[]),
            "sandbox-firetower"
        );
    }

    #[test]
    fn two_repositories_with_the_same_name_are_told_apart() {
        // `acme/api` and `globex/api` are both "api". The owner disambiguates,
        // rather than a number nobody can read.
        let taken = vec!["api".to_string()];
        assert_eq!(checkout_dir("globex/api", &taken), "globex-api");

        let taken = vec!["api".to_string(), "globex-api".to_string()];
        assert_eq!(checkout_dir("globex/api", &taken), "api-2");
    }

    #[test]
    fn a_slug_cannot_become_a_path() {
        // It comes from a git host, so it is treated as text rather than as a
        // path: this is the one place a bad one would write outside the
        // workspace it was meant for.
        assert!(!checkout_dir("acme/../../etc", &[]).contains("..'"));
        assert!(!checkout_dir("acme/../../etc", &[]).contains('/'));
    }

    #[test]
    fn a_checkout_that_is_the_workspace_still_has_a_directory_to_name() {
        let c = Checkout {
            repo_id: None,
            slug: "acme/backend".into(),
            base: "main".into(),
            branch: "agent/fix".into(),
            path: String::new(),
            trouble: None,
            pull_request: None,
            pull_state: None,
        };
        // Every session made before a session could hold more than one is laid
        // out this way, and something still has to draw it.
        assert_eq!(c.dir(), ".");
        assert!(c.ready());
    }

    #[test]
    fn slug_drops_filler_and_punctuation() {
        assert_eq!(
            slugify("Fix retry handling for the Stripe webhooks!"),
            "fix-retry-handling-stripe"
        );
    }

    /// The same list of cases as `the branch, shown before it is cut` in
    /// `desktop/src/ui/seeded.test.ts`. If either rule changes, one of the two
    /// fails, which is the point: the composer previews a branch and the
    /// server derives one, and they have to be the same name.
    #[test]
    fn a_slug_is_the_rule_the_composer_draws() {
        // The sentence this was written for. A whole first message, slugged
        // verbatim, is what put `agent/okay-so-there-is-a-team-that-is-working
        // -security-design` on a branch list.
        assert_eq!(
            slugify("okay so there is a team that is working security design"),
            "okay-team-working-security"
        );
        // Long enough to be cut, and cut between words.
        assert_eq!(
            slugify("Quota meter goes amber too early on the free plan"),
            "quota-meter-goes-amber-early"
        );
        assert_eq!(
            slugify("Reconcile the webhook retries against the ledger-sync mirror"),
            "reconcile-webhook-retries"
        );
        assert_eq!(
            slugify("Fix retry handling for the Stripe webhooks!"),
            "fix-retry-handling-stripe"
        );
        // Already short enough: nothing to drop and nothing to cut.
        assert_eq!(slugify("auth refactor"), "auth-refactor");
        // A name that fits keeps its last word however short it is — the cut
        // is what drops one, and there was no cut here.
        assert_eq!(
            slugify("Add a retry to the queue job"),
            "add-retry-queue-job"
        );
        // Negation is not filler.
        assert_eq!(slugify("The webhook does not retry"), "webhook-not-retry");
        assert_eq!(slugify("the a an of"), "work");
        assert_eq!(slugify("···"), "work");
        assert_eq!(slugify(""), "work");
    }

    #[test]
    fn slug_never_cuts_mid_word() {
        // The defect `few_words` exists to prevent: a bare cut at the width
        // leaves `…-free-pla`, which reads as a typo rather than as a name.
        for prompt in [
            "Quota meter goes amber too early on the free plan",
            "Reconcile the webhook retries against the ledger-sync mirror",
            "regenerate the authorization middleware configuration fixtures",
        ] {
            let s = slugify(prompt);
            assert!(s.len() <= 32, "{s} is {} characters", s.len());
            assert!(!s.ends_with('-'), "{s}");
            assert!(
                prompt
                    .to_lowercase()
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|w| w == s.rsplit('-').next().unwrap()),
                "{s} ends mid-word"
            );
        }
    }

    #[test]
    fn slug_survives_a_prompt_with_nothing_usable() {
        // `work`, which is what `sanitize_branch` already answers with when
        // there is nothing left of a name — one fallback rather than two.
        assert_eq!(slugify("!!!"), "work");
        assert_eq!(slugify(""), "work");
        assert_eq!(slugify("the a an of"), "work");
    }

    #[test]
    fn slug_is_branch_safe() {
        let s = slugify("Add `retry` support — with 5 attempts (max)");
        assert!(
            s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
            "{s}"
        );
    }

    /// What the rail shows, on its own cases.
    ///
    /// This had one assertion, and it passed by coincidence: five words then a
    /// 32-character cut landed on the same answer the old four-word take did,
    /// so nothing here was actually pinned. A title is a second consumer of
    /// the word list and it deserves its own.
    #[test]
    fn a_title_is_the_words_without_the_branch_s_cap() {
        // The prompt this whole change exists for. The rail used to say
        // "Okay so there is a team that is working se…" — the first line of
        // the prompt, cut at 80.
        assert_eq!(
            title_from("okay so there is a team that is working security design"),
            "Okay team working security design"
        );
        assert_eq!(
            title_from("fix retry handling for stripe webhooks"),
            "Fix retry handling stripe webhooks"
        );
        // Already short enough that nothing is dropped.
        assert_eq!(title_from("auth refactor"), "Auth refactor");
        // Only the first letter is raised: this is a title, not a heading.
        assert_eq!(
            title_from("Reconcile the webhook retries"),
            "Reconcile webhook retries"
        );
    }

    /// **The one place a title and a branch deliberately differ.**
    ///
    /// `WIDTH` is a branch's constraint — it sits in a column of `git branch`
    /// output and on a pull request. A title has the width of a row, and
    /// cutting it to 32 characters spends a word on somebody else's problem.
    #[test]
    fn a_title_keeps_words_the_branch_has_no_room_for() {
        let prompt = "regenerate the authorization middleware configuration fixtures";
        assert_eq!(
            title_from(prompt),
            "Regenerate authorization middleware configuration fixtures"
        );
        assert_eq!(slugify(prompt), "regenerate-authorization");
        // Same words underneath, which is the half that is shared.
        assert!(title_from(prompt)
            .to_lowercase()
            .starts_with("regenerate authorization"));
    }

    #[test]
    fn a_title_survives_a_prompt_with_nothing_usable() {
        // `Work`, from the same fallback the branch uses, rather than an empty
        // row in the rail.
        assert_eq!(title_from(""), "Work");
        assert_eq!(title_from("!!!"), "Work");
        assert_eq!(title_from("the a an of"), "Work");
    }

    /// Two warts, pinned as they are rather than quietly fixed.
    ///
    /// Both predate this and both belong to the word list, which the branch
    /// shares — so changing either means changing `branchFor` in the composer
    /// in the same breath and adding cases to the parity test on both sides.
    /// Worth doing; not worth doing inside a change about branch names.
    ///
    /// `API` lowercases to `Api`, because every word goes through
    /// `to_lowercase` and nothing knows an initialism from a word. And an
    /// apostrophe is punctuation like any other, so `webhook's` becomes two
    /// words and the second is a bare `s`.
    #[test]
    fn a_title_inherits_the_word_list_s_rough_edges() {
        assert_eq!(title_from("API gateway times out"), "Api gateway times out");
        assert_eq!(
            title_from("Fix the webhook's retry count"),
            "Fix webhook s retry count"
        );
        // And the branch has them too, which is why they are one fix and not
        // two.
        assert_eq!(slugify("API gateway times out"), "api-gateway-times-out");
    }

    #[test]
    fn sizes_map_to_resources() {
        assert_eq!(WorkspaceSize::Medium.resources(), (2, 4096));
        assert_eq!(WorkspaceSize::default(), WorkspaceSize::Medium);
    }
}

/// Make a branch name git will accept, keeping it recognisable.
///
/// Named by a person, so it arrives with spaces, capitals and the occasional
/// stray slash. This keeps the shape they typed and removes what git refuses.
pub fn sanitize_branch(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut last_dash = false;

    for c in name.trim().chars() {
        let keep = match c {
            'a'..='z' | '0'..='9' | '/' | '_' | '.' => c,
            'A'..='Z' => c.to_ascii_lowercase(),
            _ => '-',
        };
        // git rejects a doubled slash and a run of dashes reads badly
        if keep == '-' || keep == '/' {
            if last_dash {
                continue;
            }
            last_dash = true;
        } else {
            last_dash = false;
        }
        out.push(keep);
    }

    let out = out.trim_matches(['-', '/', '.'].as_slice()).to_string();
    if out.is_empty() {
        "work".to_string()
    } else {
        out
    }
}

/// A directory name for a workspace, from its branch and its session.
///
/// Flat, because worktrees all live side by side and a slash would nest them.
///
/// The session's own tail is on the end because **a branch name is not
/// unique**. Two sessions started from the same prompt want the same branch,
/// and naming the directory after the branch alone gave them one workspace
/// between them: the same directory on disk, the same checkout piling up
/// numbered copies inside it, and an agent that resumed the *other* session's
/// conversation, because an agent keys its history by working directory.
pub fn workspace_name(branch: &str, session: &str) -> String {
    let base = sanitize_branch(branch).replace('/', "-");
    match tail(session) {
        Some(tail) => format!("{base}-{tail}"),
        None => base,
    }
}

/// The distinguishing end of a session id, short enough to still read the
/// branch in front of it.
///
/// The front of an id is a timestamp two sessions started a minute apart
/// mostly share, so it is the end that tells them apart.
fn tail(session: &str) -> Option<&str> {
    let id = session.strip_prefix("s_").unwrap_or(session);
    (id.len() >= 8).then(|| &id[id.len() - 8..])
}

#[cfg(test)]
mod naming_tests {
    use super::*;

    #[test]
    fn a_typed_branch_name_keeps_its_shape() {
        assert_eq!(sanitize_branch("Fix retry handling"), "fix-retry-handling");
        assert_eq!(sanitize_branch("feature/payments"), "feature/payments");
        assert_eq!(sanitize_branch("  spaced  out  "), "spaced-out");
    }

    #[test]
    fn what_git_would_refuse_is_removed() {
        // Doubled slashes, leading and trailing punctuation, and characters
        // that are not allowed in a ref at all.
        assert_eq!(sanitize_branch("a//b"), "a/b");
        assert_eq!(sanitize_branch("/leading/"), "leading");
        assert_eq!(sanitize_branch("what?! now"), "what-now");
        assert_eq!(sanitize_branch("   "), "work", "never empty");
    }

    #[test]
    fn a_workspace_is_a_flat_directory() {
        let name = workspace_name("feature/payments", "s_01m0rz00rh9e45swfrsxhtqbwb");
        assert!(name.starts_with("feature-payments"), "{name}");
        assert!(
            !workspace_name("a/b/c", "s_01").contains('/'),
            "must not nest"
        );
    }

    /// The bug this exists to prevent: two sessions on one branch shared a
    /// directory, so the second agent opened the first one's conversation.
    #[test]
    fn two_sessions_on_the_same_branch_get_different_workspaces() {
        let a = workspace_name("agent/hello", "s_01m0ryydwt3nyy3hxcwv741an1");
        let b = workspace_name("agent/hello", "s_01m0rz00rh9e45swfrsxhtqbwb");

        assert_ne!(a, b, "a shared workspace is a shared conversation");
        // Still readable: the branch is what somebody on the host is looking
        // for, so it stays on the front.
        assert!(a.starts_with("agent-hello"), "{a}");
        assert!(b.starts_with("agent-hello"), "{b}");
    }

    /// The same session asked twice must land in the same place, or a worker
    /// that reconnects builds a second workspace beside the first.
    #[test]
    fn a_workspace_name_is_stable_for_one_session() {
        assert_eq!(
            workspace_name("agent/hello", "s_01m0rz00rh9e45swfrsxhtqbwb"),
            workspace_name("agent/hello", "s_01m0rz00rh9e45swfrsxhtqbwb"),
        );
    }
}
