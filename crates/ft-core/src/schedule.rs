//! Work that starts itself.
//!
//! A schedule is a durable authorization to start an agent with nobody
//! present. The row says what was approved; it cannot say whether that is
//! still true, so nothing is trusted from it except what was approved — see
//! `schedules::launch`'s gate, which re-reads every permission immediately
//! before the vault is touched.
//!
//! The types here are what the API hands a client. Three of them are worth
//! reading before changing anything.
//!
//! **A run outlives its workspace.** `reclaim.rs` deletes a workspace within a
//! minute of its last session ending, so [`ScheduleRun::summary`] is a copy
//! and [`ScheduleRun::session_id`] is the link *while there is one*. A history
//! built from sessions would evaporate.
//!
//! **No counter is stored.** [`Schedule::streak`] is computed on every read
//! from the run history, which is append-only and therefore cannot drift from
//! itself. It is what lets the page say the exact shape of a pause without a
//! vocabulary being frozen in a column.
//!
//! **No cap, anywhere.** There is no `keepAtMost` and no per-person
//! equivalent. What bounds the pile of kept workspaces is the disk floor on
//! the launch path; [`Schedule::workspaces_kept`] is what makes it legible.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{HostId, RepoId, ScheduleId, ScheduleRunId, SessionId, TriggerId};

/// How often a schedule runs, as the person expressed it.
///
/// Kept beside the cron expression it compiles to rather than derived back out
/// of it: "every weekday at 08:30" and `30 8 * * 1-5` are the same instruction,
/// and only one of them is a control an edit form can redraw. Reversing a cron
/// expression into a cadence is guesswork that gets it wrong for the
/// expressions a person wrote by hand.
///
/// **No client parses cron.** The server compiles this, computes the next
/// three fire times and writes the plain-English read-back, so there is one
/// cron implementation in the product rather than two that disagree about
/// daylight saving in March.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Cadence {
    /// Every day at `at`, which is `HH:MM` on a 24-hour clock.
    ///
    /// A string rather than two integers because it is what the control sends
    /// and what the row renders, and because "07:00" survives a round trip
    /// through JSON without a leading zero going missing.
    Daily { at: String },
    /// Monday to Friday.
    Weekdays { at: String },
    /// One day a week.
    Weekly { at: String, day: Weekday },
    /// One day a month, by date or by weekday.
    Monthly { at: String, on: MonthlyOn },
    /// A cron expression, written by hand.
    ///
    /// Five fields, the form everybody writes. Validated on write, and refused
    /// when it would fire more often than every fifteen minutes.
    Custom { expr: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    /// Cron's own numbering, where Sunday is 0.
    pub fn cron(self) -> u8 {
        match self {
            Self::Sunday => 0,
            Self::Monday => 1,
            Self::Tuesday => 2,
            Self::Wednesday => 3,
            Self::Thursday => 4,
            Self::Friday => 5,
            Self::Saturday => 6,
        }
    }
}

/// Which day of the month, for a monthly cadence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MonthlyOn {
    /// The 1st, the 15th, the last.
    Day { day: u8 },
    /// The first Monday, the third Friday.
    Nth { nth: u8, day: Weekday },
}

/// What kind of thing starts a run.
///
/// Two now. The rest are the stated future, and they are in this enum rather
/// than in a comment because `schedule_runs.source` records which kind fired
/// a run and the history has to be able to say so about a kind this build
/// does not have yet.
///
/// **A host is a kind, not a parameter inside one.** `Github` rather than a
/// `Webhook` carrying a host name, because GitLab verifies a webhook with a
/// shared-secret header where GitHub signs the body — so verification is a
/// per-kind arm, and one kind would have to hold both models in one config
/// with nothing to say which it meant. GitLab and Gitea join this list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum TriggerKind {
    Cron,
    /// A GitHub event, delivered to a hook Firetower registered.
    Github,
}

/// The repository a GitHub trigger watches, as a client reads it.
///
/// **The id is the identity and the name is not.** A repository can be
/// renamed and GitHub addresses a hook by its numeric id, so delivery
/// survives a rename and the name is the thing the rename updates. A screen
/// draws the name; nothing addresses anything by it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TriggerRepo {
    /// The host's own id for it.
    pub id: i64,
    /// `owner/name`, validated on write.
    pub name: String,
}

/// What Firetower starts a run for.
///
/// One, and short on purpose rather than on schedule: only write-gated
/// transitions are here, because each requires commit access to cause. `push`
/// and `workflow_run` are a later pass, and the events anybody can author are
/// out until there is an authorisation model for untrusted authors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum TriggerEvent {
    /// A pull request closed with its merge gone through.
    PullRequestMerged,
}

/// The registration on the host, as a client reads it.
///
/// **No address and no secret, in any state.** Nobody ever sees either — the
/// `repo` scope already grants full administration of repository hooks, so
/// there is nothing for a person to copy anywhere and a field here would be
/// the one honest-looking escape hatch that reintroduces what the design
/// exists to avoid.
///
/// Absent on a trigger that has never been turned on, which is a correct
/// resting state rather than a missing row.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TriggerHook {
    /// When the host last proved it is listening.
    ///
    /// **Proven, not asserted.** GitHub sends a delivery the moment a hook is
    /// created, and with nothing polling behind the webhook it is the only
    /// thing that will ever say a trigger is alive. Null is registered and
    /// never heard from, which is a different state from listening and
    /// waiting — collapsing the two into one grey row is the failure this
    /// exists to prevent.
    pub listening_at: Option<chrono::DateTime<chrono::Utc>>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// One trigger, with everything the row needs to render it.
///
/// **A tagged union, because every field below the kind used to be a fact
/// about a clock.** `cadence`, `timezone`, `expr` and the next three fire
/// times are true of a cron and meaningless for a merge, and a shape that
/// made them non-optional could say nothing truthful about a second kind.
///
/// **The cron arm is frozen.** `api/openapi.json` is additive-only against
/// the merge base — `.github/scripts/additive-only.mjs` fails on a removed
/// response field, with no allowlist and no override — and `fields()` there
/// flattens across `oneOf`, so a union whose cron arm still carries every
/// field at its current path reports every one of those paths as present.
/// That is what makes this survivable: adding to this arm's requirements,
/// renaming one of its fields or taking one away is the change that cannot
/// land, and putting a new field on the GitHub arm is the change that can.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Trigger {
    /// A clock. Every field here is the shape it had before there was a
    /// second kind.
    ///
    /// **`rename_all` on each arm and not only on the enum.** On an enum it
    /// renames the *variants*; the fields inside a struct variant keep their
    /// Rust spelling, which turned `nextFireAt` and `nextFires` into
    /// `next_fire_at` and `next_fires` — a removed response field twice over,
    /// caught by the contract gate rather than by review.
    #[serde(rename_all = "camelCase")]
    Cron {
        id: TriggerId,
        cadence: Cadence,
        /// An IANA name, never an offset: an offset is wrong twice a year.
        timezone: String,
        enabled: bool,
        /// The compiled expression, for somebody who wants to see it.
        expr: String,
        /// What the cadence means, in words. Written by the server — see
        /// [`Cadence`].
        reads: String,
        /// The next three, computed by the server. Empty when the schedule is
        /// off or the trigger is disabled: there is no next run to name.
        #[serde(default)]
        next_fires: Vec<chrono::DateTime<chrono::Utc>>,
        next_fire_at: Option<chrono::DateTime<chrono::Utc>>,
    },
    /// A GitHub event, delivered to a hook Firetower registered.
    ///
    /// No `nextFireAt`, and that is the shape of the whole feature: a merge
    /// is not an occurrence, so there is no next one to name and nothing here
    /// invents one.
    #[serde(rename_all = "camelCase")]
    Github {
        id: TriggerId,
        enabled: bool,
        /// What this trigger watches, in words, as a row says it —
        /// repository first, cause second. **Written by the server**, for
        /// [`Cadence`]'s reason: one string with one author, so a list and a
        /// read-back cannot disagree about what a trigger does.
        reads: String,
        /// The same cause as a sentence, which is what a page and a
        /// read-back show. The other half of one author.
        says: String,
        repo: TriggerRepo,
        event: TriggerEvent,
        /// The branch a merge has to land on. `None` is every branch.
        ///
        /// Absent rather than `"*"`: a wildcard is a pattern language the
        /// moment it appears, with somebody having to learn what escapes it.
        base: Option<String>,
        /// The registration on the host, while there is one.
        hook: Option<TriggerHook>,
    },
}

impl Trigger {
    /// Which kind this is, for a reader that does not care about the rest.
    ///
    /// Kept so that [`TriggerKind`] is still the one vocabulary for "what
    /// starts a run" — `schedule_runs.source` records it, and a second enum
    /// here would be a copy free to disagree.
    pub fn kind(&self) -> TriggerKind {
        match self {
            Self::Cron { .. } => TriggerKind::Cron,
            Self::Github { .. } => TriggerKind::Github,
        }
    }

    pub fn id(&self) -> &TriggerId {
        match self {
            Self::Cron { id, .. } | Self::Github { id, .. } => id,
        }
    }

    pub fn enabled(&self) -> bool {
        match self {
            Self::Cron { enabled, .. } | Self::Github { enabled, .. } => *enabled,
        }
    }

    /// What this trigger watches, in words, whichever kind it is.
    pub fn reads(&self) -> &str {
        match self {
            Self::Cron { reads, .. } | Self::Github { reads, .. } => reads,
        }
    }
}

/// Which rule stopped a schedule.
///
/// **The rule, and nothing else.** Not a composed sentence and not a tally:
/// the streak is the leading part of the history the page already draws, so it
/// counts the failures and the questions itself and says the exact shape —
/// including the mixed case, which no single rule name covers. A sentence
/// stored here would be a second copy of that, free to disagree with it.
///
/// Null — `None` — is a person. "You paused this" and "this gave up" have to
/// read differently, and the absence is the cheapest way to tell them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PausedReason {
    /// The streak held three failures.
    ThreeFailures,
    /// The streak held five counted runs of any kind.
    FiveRuns,
    /// A second observation of one run that would not finish.
    Overran,
    /// The owner's account was disabled. Not really a pause — the schedule has
    /// nobody to run as.
    OwnerDisabled,
}

/// The streak, counted off the run history at read time.
///
/// **Derived, never stored.** A column would have had three writers and would
/// have needed a backfill, all to cache an answer an append-only table already
/// holds. This is what lets one rule read three ways: `five_runs` is neither
/// *kept failing* nor *kept needing you*, and the page says which by counting.
///
/// Zero everywhere is a schedule with nothing against it, which is the
/// ordinary case and is what a healthy schedule reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Streak {
    /// Runs that joined the streak, of any kind.
    pub counted: u32,
    /// Of those, the ones that count as a failure — `failed`, for a reason
    /// other than a machine that could not be reached.
    pub failures: u32,
    /// Of those, the ones that stopped to ask.
    pub questions: u32,
    /// Runs that joined without being either: a machine that could not be
    /// reached says nothing about the schedule's health, so it contributes to
    /// the five and not to the three.
    pub unreachable: u32,
}

/// What a run is, and how it ended.
///
/// Eight states rather than three, because "nothing was started" is several
/// different sentences and a person reads the sentence rather than the word.
///
/// **Not `RunState`.** `updates::RunState` already owns that name in the
/// contract, and two schemas of one name there means the second quietly
/// becomes the first — the generated clients would have typed a schedule's
/// run with an upgrade's states and nothing would have said so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleRunState {
    /// Taken, not yet launched.
    Claimed,
    /// A session exists.
    Running,
    /// It ended; see [`ScheduleRun::outcome`].
    Finished,
    /// The previous run was still going.
    Skipped,
    /// A gate said no. Nothing was started and no secret was read.
    Refused,
    /// The launch or the run broke.
    Failed,
    /// The control plane was not running when this was due, and nothing is
    /// ever run late.
    Missed,
    /// The control plane died mid-launch.
    Lost,
}

impl ScheduleRunState {
    /// Whether nothing follows this.
    pub fn is_terminal(self) -> bool {
        !matches!(self, Self::Claimed | Self::Running)
    }
}

/// How a finished run ended.
///
/// **Four, not three.** `Unknown` is "could not tell": classifying a run needs
/// a live round trip to the machine, and one that went away after the run
/// finished cannot be asked. The workspace is kept either way — that is the
/// right action — but the history line must not claim it was kept *because*
/// something was uncommitted, which would be a guess stated as a fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Every checkout committed and pushed, and there was at least one.
    Clean,
    /// Something was left behind, so the workspace stands.
    Kept,
    /// It stopped to ask and nobody answered inside the window.
    NeedsYou,
    /// It was still working at `max_runtime`. Never stopped — recorded.
    Overran,
    /// The machine could not be asked what the run left.
    Unknown,
}

/// What started a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RunSource {
    /// A trigger fired. Only these are considered by the pause rule.
    Cron,
    /// A GitHub delivery arrived and was claimed. Counted by the pause rule
    /// exactly as a clock is: nobody is present either way, which is the
    /// whole of what that rule is about.
    Github,
    /// Somebody pressed Run now. **Ignored by the pause rule entirely**,
    /// whatever its outcome: you pressed it and you are there.
    Manual,
}

/// One occurrence, and what became of it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleRun {
    pub id: ScheduleRunId,
    pub schedule_id: ScheduleId,
    /// Which occurrence this is.
    pub fire_at: chrono::DateTime<chrono::Utc>,
    /// Which approved revision ran. "Why did it do that" is asked after the
    /// schedule has been changed, so the answer has to be on the run.
    pub revision: i32,
    pub state: ScheduleRunState,
    pub outcome: Option<Outcome>,
    pub source: RunSource,
    /// The sentence a person reads. Written once.
    pub detail: Option<String>,
    /// The agent's own summary, copied before the workspace was torn down.
    pub summary: Option<String>,
    /// The workspace, while there is one to open.
    pub session_id: Option<SessionId>,
    /// Whether this run is still holding a workspace.
    ///
    /// A real field rather than `session_id.is_some()`: that goes null the
    /// moment `reclaim` purges a deleted run, so a count reading it would
    /// quietly fall to zero exactly as the real number climbed.
    pub workspace_kept: bool,
    /// Where it ran. Copied, so the history can still say so after the machine
    /// has been retired.
    pub host_name: Option<String>,
    /// The `ErrorCode`, verbatim, when a launch failed or was refused.
    pub error_code: Option<String>,
    pub launched_at: Option<chrono::DateTime<chrono::Utc>>,
    pub ended_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// One delivery a git host made, and what became of it.
///
/// **The record of what arrived, and not the run history.** A redelivery
/// carries the same derived key as the delivery that already ran, so it could
/// not be written as a run row at all — the claim's unique index would refuse
/// it — and a duplicate that cannot be recorded is a duplicate the screen
/// cannot explain. One host counts hundreds of these against a handful of
/// runs.
///
/// **There is no payload here, and there is none in the column either.** Not
/// even for debugging: a webhook payload carries branch names, pull request
/// titles, author logins and repository metadata, and discarding plaintext
/// after receiving it is retention rather than confidentiality.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TriggerDelivery {
    pub id: crate::TriggerDeliveryId,
    /// The host's own id for the transmission. **Evidence, never the key** — a
    /// redelivery reuses it, which is how a catch-up tells itself apart from
    /// a duplicate, and it is attacker-mutable, which is why a receiver keyed
    /// on it launched twice.
    pub delivery_id: String,
    /// The event, read from inside the signed body. Never from a header.
    pub event: String,
    /// What became of it, in one word.
    ///
    /// **An open vocabulary, deliberately.** The column carries no check
    /// constraint for the same reason: the words belong to the receiver that
    /// writes them and the screen that reads them, and a client must tolerate
    /// one it does not know rather than render `undefined`.
    pub outcome: String,
    /// The sentence a person reads. Written once, by the server.
    pub detail: Option<String>,
    /// The request this delivery was about, by number.
    ///
    /// **The only identifier a declined delivery has, and the row is built on
    /// it.** The record of what arrived holds the derived key, the host's own
    /// delivery id, the outcome and a timestamp, and nothing else — no
    /// payload, and no sentence composed out of one. So there is no author
    /// login, no branch and **no title** on a row that never launched, and
    /// none on one that did either: rendering a title would mean storing one,
    /// and storing it is what was decided against. Anyone who wants the prose
    /// follows [`Self::url`] to the host, where it arrives as something they
    /// went and got — which is the same discipline the prompt applies to an
    /// agent, applied to a person.
    ///
    /// `None` for a delivery whose event has no request number, which today
    /// is the one that proves a hook is listening.
    pub number: Option<i64>,
    /// Where that request lives, for somebody to follow.
    ///
    /// **Constructed from the configured repository and the number**, exactly
    /// as the block of identifiers a run is told builds its own. Never a
    /// payload field.
    pub url: Option<String>,
    /// When Firetower had it. **Not when the host says it sent it**: that
    /// timestamp is unsigned, so a withheld delivery can be released much
    /// later and still verify.
    pub received_at: chrono::DateTime<chrono::Utc>,
    /// The run this delivery started, when it started one.
    ///
    /// **Read the outcome through here, not off [`Self::outcome`].** A
    /// delivery that was admitted says `started` whatever became of the run,
    /// so a run the capacity gate refused — or one that failed — has a
    /// delivery row claiming it started. The run is the only honest answer to
    /// "and what did it do".
    pub run: Option<ScheduleRun>,
}

/// One page of what arrived, with the total under the same filter.
///
/// A wrapper rather than a bare list, because the screen says *10 of 214* and
/// a page cannot count what is behind it. The total is counted under the
/// filter the page was read with, so the two halves of that sentence are
/// about the same set.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TriggerDeliveries {
    pub deliveries: Vec<TriggerDelivery>,
    pub total: u32,
}

/// Who wrote a schedule.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Provenance {
    /// `false` for a person.
    pub by_agent: bool,
    /// The person, or the profile the agent was running as.
    pub who: String,
    /// The conversation that asked for it, when an agent did. Copied text, not
    /// a link that `reclaim` will empty.
    pub from_session_id: Option<String>,
    pub from_workspace_name: Option<String>,
    pub at: chrono::DateTime<chrono::Utc>,
}

/// One repository a schedule checks out.
///
/// The slug beside the id because every screen that draws a repository draws
/// its name, and a client holding only ids would have to join against the
/// repository list to say anything at all.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleCheckout {
    pub id: RepoId,
    pub slug: String,
}

/// What an approved run will do, beyond its prompt and its clock.
///
/// **The pins, as a client reads them.** Every one of these is fixed when
/// somebody approves the schedule and resolved nowhere else afterwards — see
/// `api::schedules::pins_for`. Nothing exposed them, so no screen could say
/// what it was approving, and the edit sheet had nothing to fill itself in
/// from: it could offer the prompt and the clock and would have silently
/// reset the engine, the subscription, the profile, the controls and the
/// skills to whatever a fresh form defaults to.
///
/// Ids rather than names: this is what a form sends back. A screen that wants
/// to *draw* them joins against the lists it already has.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleChoices {
    /// **The engine that will actually run** — the profile's, where one pins
    /// an engine, rather than the one the request named.
    pub agent: crate::Agent,
    /// The subscription it spends. Null only on a draft nobody has approved,
    /// or an engine that authenticates nothing.
    pub account_id: Option<String>,
    pub profile: Option<String>,
    /// The agent team each run starts, when the schedule names one. The
    /// profile beside it is that team's lead, which is what actually runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
    /// How many agents a run of this can start: every position of the team,
    /// the lead included. Pinned at approval rather than counted later,
    /// because it is what the screen says out loud before Save and it is the
    /// only thing standing between a team schedule and a surprise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_size: Option<i64>,
    /// Model, effort, permissions and sandbox, as approved. An absent field
    /// is one the agent decides for itself; see `agentDecides` in the pins.
    pub settings: crate::controls::Preferred,
    /// The skills each run reads, by id, resolved at approval.
    #[serde(default)]
    pub skills: Vec<String>,
}

/// A schedule, as a client reads it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub id: ScheduleId,
    pub name: String,
    /// What it asks for.
    pub prompt: String,
    /// Which repository, if any. A schedule with none is a bare agent, and
    /// several things about it are different — see `deleteCleanRuns`.
    ///
    /// The **first** of `repos`, kept as its own field because every screen
    /// that draws one repository reads this and most schedules have one.
    pub repo_id: Option<RepoId>,
    pub repo_slug: Option<String>,
    /// Every repository each run checks out, in order.
    pub repos: Vec<ScheduleCheckout>,
    pub base: Option<String>,
    /// The machine each run starts on, when the schedule names one.
    ///
    /// `null` means the scheduler places it — which is what a proposal that
    /// named no machine leaves behind. The create sheet always names one.
    pub host_id: Option<HostId>,
    pub host_name: Option<String>,
    /// Whether it is on. Off and `pausedReason: null` is a person's doing.
    pub active: bool,
    pub paused_reason: Option<PausedReason>,
    /// Null until a person turns it on. The whole of "an agent may propose but
    /// not activate".
    pub approved_at: Option<chrono::DateTime<chrono::Utc>>,
    pub revision: i32,
    pub triggers: Vec<Trigger>,
    /// Whether a clean run's workspace is deleted.
    ///
    /// Always false, and not offered as a control, when there is no
    /// repository: `session_work` answers an empty list for a workspace with
    /// nothing checked out, so "nothing uncommitted" is vacuously true and a
    /// clean-run rule would read a bare workspace as the safe case and delete
    /// every file the agent made.
    pub delete_clean_runs: bool,
    /// What it will run, as approved. See [`ScheduleChoices`].
    pub choices: ScheduleChoices,
    /// How many of this schedule's runs are still holding a workspace.
    ///
    /// Drawn in both switch states. With no cap this is the only thing that
    /// says whether somebody's machines are filling.
    pub workspaces_kept: u32,
    pub streak: Streak,
    pub runs_total: u32,
    pub last_run: Option<ScheduleRun>,
    pub made: Provenance,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}
