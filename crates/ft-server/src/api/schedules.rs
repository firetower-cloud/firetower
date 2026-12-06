//! Work that starts itself, over HTTP.
//!
//! Listed by owner and never filed: a schedule is not shared, so the question
//! is "is it mine" and the predicate is in the query.
//!
//! **Three things the server does rather than the client.** It compiles the
//! cadence and computes the next three fire times, so no client parses cron
//! and there is one implementation in the product. It enforces the
//! fifteen-minute floor on write, so the API refuses it and not only the form.
//! And it counts the streak off the run history on every read, so the words a
//! paused schedule shows are derivable rather than frozen in a column.

use axum::{
    extract::{Path, Query, State},
    Extension, Json,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::{Acting, ApiError, ApiResult, ErrorCode};
use crate::auth::Principal;
use crate::schedules::{cadence, hooks, launch, pause, settle};
use crate::AppState;
use ft_core::schedule::{Cadence, Provenance, Schedule, ScheduleRun, TriggerKind};
use ft_core::{RepoId, ScheduleId, ScheduleRunId, TriggerId, UserId};

/// Whose schedules these are.
///
/// There is no owning one as nobody: a schedule spends a subscription and
/// pushes with a git token, and neither exists without an account.
fn owner(principal: &Principal) -> ApiResult<&str> {
    principal.owner().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unauthorized,
            "a schedule runs as somebody, so this needs signing in",
        )
    })
}

/// What the API accepts to write one down.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewSchedule {
    pub name: String,
    pub prompt: String,
    /// Omit for a bare agent. Several things are different without one — see
    /// `deleteCleanRuns`.
    ///
    /// Kept beside `repoIds` so anything holding one repository still works —
    /// the MCP tool writes this — and when both are given this one goes
    /// first, which is the rule `NewSession` already follows for the same
    /// pair.
    #[serde(default)]
    pub repo_id: Option<RepoId>,
    /// Every repository each run checks out, in order.
    ///
    /// One working branch across all of them, which is what makes a change
    /// spanning two repositories reviewable — the same thing the composer
    /// does when you tick a second one.
    #[serde(default)]
    pub repo_ids: Vec<RepoId>,
    /// The branch each run starts from. Only meaningful with a repository.
    #[serde(default)]
    pub base: Option<String>,
    /// **Which machine each run starts on.**
    ///
    /// A schedule used to pin a policy — any machine that is free — and never
    /// a host, because a pinned machine that is retired is a schedule that
    /// fails every morning. Reversed deliberately: a schedule names one
    /// machine, the same way starting work does, because "it ran somewhere"
    /// is not an answer somebody can act on at 9am.
    ///
    /// Still optional on the wire, so a proposal that names none is a
    /// schedule the scheduler places. The create sheet always names one.
    #[serde(default)]
    pub host_id: Option<ft_core::HostId>,
    /// The clock, for a schedule whose cause is one.
    ///
    /// **Optional now, and exactly one of this and [`Self::github`] is
    /// given.** It was required, which was the whole of "a trigger is a
    /// cron": a request that could only carry a cadence could only write a
    /// clock. Relaxing a required request field is additive — every existing
    /// caller still sends it — and refusing the pair is what keeps "exactly
    /// one cause" a rule rather than a default, in the same shape the schema
    /// holds for the claim (`num_nonnulls(fire_at, dedupe_key) = 1`).
    #[serde(default)]
    pub cadence: Option<Cadence>,
    /// An IANA name, with a cadence. Not defaulted to the server's own zone:
    /// "09:00" means nothing without saying whose nine.
    ///
    /// Absent for a GitHub cause, which has no clock to be in a zone.
    #[serde(default)]
    pub timezone: Option<String>,
    /// The repository and event, for a schedule whose cause is a merge.
    ///
    /// Exactly one of this and [`Self::cadence`].
    #[serde(default)]
    pub github: Option<NewGithubTrigger>,
    #[serde(default)]
    pub profile: Option<String>,
    /// The agent team to start, by id.
    ///
    /// **The whole tree is pinned at approval, not the id.** A team id
    /// resolved at run time would let an edit between approval and 9am change
    /// how many agents start with nobody watching — which is the mistake
    /// pinning a profile's composed persona already exists to prevent, with a
    /// larger blast radius. Editing a pinned team clears the approval, so the
    /// next run is refused until somebody looks.
    #[serde(default)]
    pub team: Option<String>,
    #[serde(default = "default_agent")]
    pub agent: ft_core::Agent,
    #[serde(default)]
    pub account_id: Option<String>,
    /// Model, effort, permissions and sandbox. **Pinned explicitly** — see
    /// [`pins_for`].
    #[serde(default)]
    pub settings: ft_core::controls::Preferred,
    /// The skills each run reads. `null` takes the repository's defaults *at
    /// creation* and pins the result.
    #[serde(default)]
    pub skills: Option<Vec<String>>,
    /// Whether a clean run's workspace is deleted. Ignored without a
    /// repository, where nothing is ever deleted automatically.
    #[serde(default = "yes")]
    pub delete_clean_runs: bool,
    /// The conversation that asked for this, when an agent did.
    #[serde(default)]
    pub from_session_id: Option<String>,
}

fn default_agent() -> ft_core::Agent {
    ft_core::Agent::ClaudeCode
}
fn yes() -> bool {
    true
}

/// What the API accepts to watch a repository.
///
/// **The repository is named and the id is read.** A config stores GitHub's
/// numeric id, because a repository can be renamed and a hook is addressed by
/// id — but a person picks a repository by its name, and an agent proposing
/// one has a name too. So the name is what crosses the wire and
/// `github::repository_identified` is what turns it into an identity, once,
/// at the moment the name is still what was meant.
///
/// Host-neutral in shape, exactly as the stored config is: nothing here names
/// GitHub in a field, because a repository has a name and an id on all three
/// hosts and the event is Firetower's word rather than the host's.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewGithubTrigger {
    /// `owner/name` of the repository Firetower watches.
    ///
    /// **Not the repository each run checks out**, which is `repoIds`. The
    /// two default to the same thing and may legitimately diverge — a release
    /// trigger can watch the product repository and do its work in the docs
    /// one — so they are two fields rather than one.
    pub repo: String,
    /// The branch a merge has to land on. Omit to watch every branch.
    #[serde(default)]
    pub base: Option<String>,
    /// Which event starts a run. One today.
    pub event: ft_core::schedule::TriggerEvent,
}

/// What a cause would do, before anything is written down.
///
/// The create form needs the read-back — and, for a clock, the next three
/// fire times — while somebody is still typing, and **it must not compose
/// either itself**. That was already true of a cadence and is true of a
/// repository for the same reason: the row, the page and this read-back show
/// one sentence, so there is one author for it and a client that wrote its
/// own would be a second, free to disagree.
///
/// Exactly one of the two, as [`NewSchedule`] takes them. Both optional for
/// `NewSchedule::cadence`'s reason — relaxing a required request field is
/// additive, and every caller that sends a cadence still works.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CadenceQuestion {
    #[serde(default)]
    pub cadence: Option<Cadence>,
    #[serde(default)]
    pub timezone: Option<String>,
    /// The repository and event, for a cause that is a merge.
    #[serde(default)]
    pub github: Option<NewGithubTrigger>,
}

/// The answer: what it means, and when it would fire.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CadenceAnswer {
    /// The compiled cron expression. Empty for a cause that is not a clock,
    /// which has nothing to compile.
    pub expr: String,
    /// **The read-back, as the sheet shows it.** For a clock that is what the
    /// cadence means; for a repository it is the sentence form —
    /// `Trigger::Github::says` — rather than the row form, because this is
    /// the sheet and the sheet draws a sentence.
    pub reads: String,
    /// Empty for a cause that is not a clock. A merge is not an occurrence,
    /// so there is no next one to name and nothing here invents one.
    pub next_fires: Vec<chrono::DateTime<chrono::Utc>>,
}

/// One run of one schedule, with the schedule's name beside it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RunOf {
    #[serde(flatten)]
    pub run: ScheduleRun,
    pub schedule_name: String,
}

#[derive(Debug, Deserialize, ToSchema, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    /// How many to return. Twenty is what the page draws.
    #[serde(default)]
    pub limit: Option<i64>,
}

/// One page of a schedule's history.
///
/// **A cursor, not an offset**, and the reason is the index that already
/// exists: `schedule_runs_history` is `(schedule_id, fire_at desc)`, so
/// "older than this instant" is a range scan from where the last page
/// stopped, while an offset walks and discards every row in front of it. At a
/// year of daily runs that is 365 rows read to draw the last ten.
///
/// The other half is correctness. A page offset shifts under somebody when a
/// run settles between two reads — the row they were looking at moves down
/// and one slides past unseen. A cursor names a fixed point, and `fire_at` is
/// unique within a schedule because the claim's own `ON CONFLICT
/// (schedule_id, fire_at)` makes it so, which is also why it needs no
/// tie-break.
#[derive(Debug, Deserialize, ToSchema, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
pub struct RunPage {
    /// How many to return. Ten is what the page draws; a person can ask for
    /// five or twenty.
    #[serde(default)]
    pub limit: Option<i64>,
    /// Only runs that were due strictly before this. Omit for the newest
    /// page, which is what opening the screen asks for.
    #[serde(default)]
    pub before: Option<chrono::DateTime<chrono::Utc>>,
}

/// Every schedule of yours, newest change first.
#[utoipa::path(
    get, path = "/api/v1/schedules", tag = "schedules",
    responses((status = 200, body = Vec<Schedule>)),
)]
pub(super) async fn list_schedules(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<Vec<Schedule>>> {
    let person = owner(&principal)?;
    let mut out = Vec::new();
    for row in state.db.schedules_of(person).await? {
        out.push(assemble(&state, row).await?);
    }
    Ok(Json(out))
}

/// Write one down. **Inactive and unapproved, whoever asked.**
///
/// This does not take an "and turn it on" argument, and that absence is the
/// rule rather than an omission. A schedule a person creates through the
/// sheet does land on — pressing Create is the act of approval, which is what
/// the pinned consequence summary is for — but the thing that turns it on is
/// [`approve_schedule`], a second explicit call against a path of its own.
///
/// **The distinction is the route, not the caller.** An `activate` flag here
/// would move it to the caller: anything able to reach this endpoint could
/// ask for a running schedule, and "an agent may propose but may not
/// activate" would rest on who was asking rather than on which path was
/// taken — which is a rule that drifts the first time something new calls it.
/// So everything that merely creates gets an inactive schedule: the MCP tool,
/// this endpoint by hand, a copy, a webhook trigger that does not exist yet.
/// One path activates, and it is one an agent has no door to.
#[utoipa::path(
    post, path = "/api/v1/schedules", tag = "schedules",
    request_body = NewSchedule,
    responses(
        (status = 201, body = Schedule),
        (status = 400, body = ApiError, description = "the cadence fires too often, or is not one"),
        (status = 404, body = ApiError, description = "that repository isn't connected"),
    ),
)]
pub(super) async fn create_schedule(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(req): Json<NewSchedule>,
) -> ApiResult<(axum::http::StatusCode, Json<Schedule>)> {
    let person = owner(&principal)?.to_string();
    let id = ScheduleId::new();
    write_one(
        &state,
        super::access::acting_in(&principal)?,
        &person,
        &person,
        &id,
        req,
        true,
    )
    .await?;
    let row = state
        .db
        .schedule_of(&person, &id)
        .await?
        .ok_or_else(|| ApiError::not_found("schedule"))?;
    Ok((
        axum::http::StatusCode::CREATED,
        Json(assemble(&state, row).await?),
    ))
}

/// Shared by the handler and the MCP tool, so a proposal cannot reach a
/// weaker check than a person does.
pub(crate) async fn write_one(
    state: &AppState,
    org: &crate::org::Org,
    owner_id: &str,
    created_by: &str,
    id: &ScheduleId,
    mut req: NewSchedule,
    fresh: bool,
) -> ApiResult<()> {
    // **Before anything reads `req`**, because naming a team settles the
    // profile — and `name` below borrows the request for the rest of this
    // function.
    let standing = standing_for_schedule(state, owner_id, &mut req).await?;
    let req = req;
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "a schedule needs a name",
        ));
    }
    if req.prompt.trim().is_empty() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "a schedule needs something to ask for — nobody is there to say it later",
        ));
    }

    // **Every repository, as the person who named it.** The same predicate
    // every launch re-checks; naming somebody else's here would be the
    // ownership hole with a timer attached.
    for repo in repos_asked(&req) {
        if state.db.repo_of(owner_id, &repo).await?.is_none() {
            return Err(ApiError::new(
                ErrorCode::RepoNotConnected,
                "that repository isn't connected",
            ));
        }
    }

    // **And the machine is one they may start work on.** `create_session_as`
    // narrows to `hosts_for(owner, Writer)` and cannot be reached around, so
    // this is not the fence — it is the difference between finding out now
    // and finding out at 9am from a run that says "no machine is available".
    if let Some(host) = &req.host_id {
        let theirs = state
            .db
            .hosts_for(owner_id, crate::access::Level::Writer)
            .await?;
        if !theirs.iter().any(|h| h.id.as_str() == host.as_str()) {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                "that machine isn't one you can start work on",
            ));
        }
    }

    // **The cause, resolved before anything is written.** One of a clock and
    // a repository, refused if it is neither or both — and refused *here*, so
    // that a sentence ending "Nothing was created." is true when a client
    // shows one. For a GitHub cause this is the one call to the host on the
    // create path, and it is what turns a name into the numeric id a hook
    // survives a rename on.
    let cause = cause_of(state, org, owner_id, &req).await?;

    // **The engine that will actually run, resolved before anything is
    // validated against it.** A profile that pins an engine replaces the
    // requested one inside `create_session_as` — so a schedule asking for
    // `Shell` with a Codex profile was validated against `Shell`'s catalogue,
    // which has no controls at all, and handed a worker Codex with whatever
    // sandbox had been asked for. Everything below reads this, and the spec
    // records it, so the thing that is checked is the thing that runs.
    let profile = profile_for(state, owner_id, &req).await?;
    let agent = effective_agent(&req, profile.as_ref());
    let spec = spec_for(&req, agent);
    let pins = pins_for(
        state,
        owner_id,
        &req,
        agent,
        profile.as_ref(),
        standing.as_ref(),
    )
    .await?;

    let delete_clean_runs = !repos_asked(&req).is_empty() && req.delete_clean_runs;

    if fresh {
        state
            .db
            .insert_schedule(
                id,
                owner_id,
                created_by,
                req.from_session_id.as_deref(),
                name,
                &spec,
                &pins,
                delete_clean_runs,
            )
            .await?;
    } else {
        state
            .db
            .update_schedule(id, name, &spec, &pins, delete_clean_runs)
            .await?;
        state.db.replace_triggers(id).await?;
    }

    // **The trigger the request named, and not always a cron.** This wrote
    // `kind_name(TriggerKind::Cron)` unconditionally, which was invisible
    // while a cron was the only kind and is a defect now: an edit to a GitHub
    // trigger replaced it with a clock compiled from a cadence the request
    // had to carry, so a trigger quietly stopped watching anything and
    // started firing at 08:30. `replace_triggers` above is what makes that
    // silent — the row it replaces is gone before this line runs.
    let (kind, config) = match &cause {
        Cause::Clock(clock) => (
            TriggerKind::Cron,
            crate::schedules::trigger_config(
                req.cadence.as_ref().expect("a clock cause has a cadence"),
                req.timezone.as_deref().unwrap_or_default(),
                clock,
            ),
        ),
        Cause::Repository(watching) => (TriggerKind::Github, watching.config()),
    };
    state
        .db
        .insert_trigger(
            &TriggerId::new(),
            id,
            crate::schedules::kind_name(kind),
            &config,
            // **No clock until it is approved and on.** A trigger with a fire
            // time is one the sweep will act on, and nothing may run before a
            // person turns it on. A GitHub trigger never has one at all —
            // a merge is not an occurrence, which is `num_nonnulls` in the
            // schema and `None` here.
            None,
        )
        .await?;
    Ok(())
}

/// What starts this schedule's runs.
///
/// **Exactly one, and the refusal is a sentence rather than a serde error.**
/// Neither is the case a client hits by sending an incomplete form; both is
/// the case a client hits by sending a stale `cadence` beside a new
/// `github`, which is how an edit would otherwise convert a trigger into a
/// clock without anybody asking for it.
///
/// **The clock is boxed, and `#[allow(clippy::large_enum_variant)]` is the
/// wrong answer here.** A compiled `Clock` is at least 344 bytes against the
/// repository arm's 56, and an unboxed enum is as large as its largest
/// variant — so every `write_one`, of either kind, would carry the cron arm's
/// footprint on the stack to save the cron arm one allocation. That is a cost
/// paid on the common path to save one on the rare one, which is backwards.
/// One allocation per schedule written down is not a number anything here can
/// measure.
enum Cause {
    Clock(Box<cadence::Clock>),
    Repository(crate::schedules::github::Watching),
}

/// Read the cause out of a request, validating it against the host where that
/// is what validating it means.
async fn cause_of(
    state: &AppState,
    org: &crate::org::Org,
    owner_id: &str,
    req: &NewSchedule,
) -> ApiResult<Cause> {
    match (&req.cadence, &req.github) {
        (Some(_), Some(_)) => Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "a schedule runs on a clock or when something happens on a repository, not both",
        )),
        (None, None) => Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "a schedule needs something to start it: a cadence, or a repository to watch",
        )),
        (Some(cadence), None) => {
            let Some(timezone) = req.timezone.as_deref() else {
                return Err(ApiError::new(
                    ErrorCode::InvalidRequest,
                    "a cadence needs a time zone: \"09:00\" means nothing without saying whose \
                     nine",
                ));
            };
            // The floor, on write, with the reason in the refusal.
            cadence::Clock::of(cadence, timezone)
                .map(|clock| Cause::Clock(Box::new(clock)))
                .map_err(|refused| ApiError::new(ErrorCode::InvalidRequest, refused.0))
        }
        (None, Some(watching)) => Ok(Cause::Repository(
            hooks::watching(state, org, owner_id, watching).await?,
        )),
    }
}

/// The `NewSession` a run is started from, as approved.
///
/// Stored as the JSON it will be read back as rather than as a typed struct,
/// because what was approved is a *text* — and a build that adds a field to
/// `NewSession` must not retroactively change what an approved schedule does.
fn spec_for(req: &NewSchedule, agent: ft_core::Agent) -> serde_json::Value {
    let mut spec = serde_json::json!({
        "name": req.name.trim(),
        "prompt": req.prompt.trim(),
        // **The effective engine**, not the requested one. A profile that
        // pins an engine replaces the request inside `create_session_as`, so
        // recording the request meant the stored spec named an engine that
        // would not run — and everything validated against it was validated
        // against the wrong catalogue.
        "agent": agent,
        // Neither is a control on this surface, and both are written rather
        // than left to a default: `Equal` is what a workspace takes when
        // nobody says, and an unattended run should yield to whoever is at
        // their desk.
        //
        // Serialized from the values rather than written as strings, so a
        // rename on either enum is a compile error here instead of a spec
        // that silently fails to read back.
        "size": ft_core::WorkspaceSize::Medium,
        "share": ft_core::Share::Yields,
    });
    let base = req.base.as_deref().map(str::trim).filter(|b| !b.is_empty());
    let checkouts = repos_asked(req);
    if let Some(first) = checkouts.first() {
        // Both shapes, because both are read. `repoId` is what every screen
        // and `repos_in` already look at first, and the array is what makes a
        // second repository a checkout rather than a parallel field.
        spec["repoId"] = serde_json::json!(first.as_str());
        spec["repos"] = serde_json::Value::Array(
            checkouts
                .iter()
                .map(|id| {
                    let mut asked = serde_json::json!({ "repoId": id.as_str() });
                    if let Some(base) = base {
                        asked["base"] = serde_json::json!(base);
                    }
                    asked
                })
                .collect(),
        );
        if let Some(base) = base {
            spec["base"] = serde_json::json!(base);
        }
    }
    // **The machine, where one was named.** See [`NewSchedule::host_id`] for
    // why this is here at all, and what it costs.
    if let Some(host) = &req.host_id {
        spec["hostId"] = serde_json::json!(host.as_str());
    }
    spec
}

/// Every repository this asks for, in order, each named once.
///
/// `repoId` first — the single-repository callers write that one — then the
/// list, which is what a sheet with two ticked sends.
fn repos_asked(req: &NewSchedule) -> Vec<RepoId> {
    let mut out: Vec<RepoId> = Vec::new();
    for id in req.repo_id.iter().chain(req.repo_ids.iter()) {
        if !out.iter().any(|seen| seen.as_str() == id.as_str()) {
            out.push(id.clone());
        }
    }
    out
}

/// What must not be resolved again at launch.
///
/// **`settings: {}` is not "the defaults".** `carry_preferences` fills any
/// unset control field from whatever that person was last working with, so an
/// absent field means "whatever they were doing at 5pm yesterday" and would
/// change what the 9am unattended run does. All four are written in
/// explicitly, from the shipped defaults where the request left them unset.
#[allow(clippy::type_complexity)]
async fn pins_for(
    state: &AppState,
    owner_id: &str,
    req: &NewSchedule,
    agent: ft_core::Agent,
    profile: Option<&crate::roles::Role>,
    standing: Option<&(crate::agent_teams::AgentTeam, crate::agent_teams::Position)>,
) -> ApiResult<serde_json::Value> {
    let mut settings = req.settings.clone();

    // **The permission mode, per engine.** It refuses anything not already
    // allowed rather than asking, because an unattended run has nobody to
    // ask — and the *word* for that differs: Claude Code spells it `dontAsk`
    // and Codex spells it `never`. This defaulted to `dontAsk` whatever the
    // engine, which for Codex is a value it has never heard of, so the
    // control silently did nothing.
    if settings.mode.is_none() {
        settings.mode = ft_core::controls::never_asks_as(agent).map(str::to_string);
    }

    // **The sandbox, where the engine has one.** Left unset it used to be
    // filled at launch from whatever that person last picked in an unrelated
    // session, which for Codex includes *Everything* — no filesystem fence,
    // unattended, on their credentials. Inheritance is off for a scheduled
    // launch now, and this pins the fence rather than leaving it to the
    // agent's own default.
    if settings.sandbox.is_none() {
        settings.sandbox = ft_core::controls::unattended_sandbox(agent).map(str::to_string);
    }

    // **And nothing that grants more than the agent otherwise had**, asked of
    // the control catalogue rather than of a list of dangerous words kept
    // here. A choice marked `.grants()` is one a person is warned about
    // before picking; there is nobody to warn when a schedule fires, so it is
    // refused on write and named in the refusal.
    //
    // `bypassPermissions` is refused by the same rule — it is not in the
    // menu at all, so it is not a value this engine takes.
    for (kind, value) in [
        (
            ft_core::controls::ControlKind::Mode,
            settings.mode.as_deref(),
        ),
        (
            ft_core::controls::ControlKind::Sandbox,
            settings.sandbox.as_deref(),
        ),
        (
            ft_core::controls::ControlKind::Model,
            settings.model.as_deref(),
        ),
        (
            ft_core::controls::ControlKind::Effort,
            settings.effort.as_deref(),
        ),
    ] {
        let Some(value) = value else { continue };
        // **Unknown is refused, not assumed safe.** `grants_more` answers
        // `false` for a value it has never heard of, so a sandbox value no
        // catalogue lists passed the check meant to stop exactly that. And a
        // control this engine does not have is not a harmless extra field —
        // it is one that will be ignored while somebody believes it is in
        // force.
        if !ft_core::controls::has_control(agent, kind) {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                format!(
                    "{} has no such setting, and a schedule cannot be approved on one it would \
                     ignore.",
                    agent.label()
                ),
            ));
        }
        // **A fence has to be one the catalogue names; a model does not.**
        //
        // `grants_more` answers `false` for a value it has never heard of, so
        // a sandbox value nothing lists passed the check meant to stop
        // exactly that — an unknown fence is one nobody here can evaluate,
        // and the only safe reading of it is a refusal.
        //
        // Model and effort are deliberately not held to that. The picker
        // offers aliases (`opus[1m]`) and an engine reports whatever they
        // resolved to (`claude-opus-5[1m]`), which is a real value the rest
        // of this product already accepts — see `controls::matched`. Neither
        // can widen what an agent may do, so an unrecognised one goes to the
        // engine rather than being refused on its behalf.
        //
        // And where the server cannot enumerate at all — Codex lists its
        // models and efforts over its own protocol — an empty list means
        // "unknown to me" rather than "no such value".
        //
        // That split is `controls::can_widen` now rather than a `matches!`
        // here, because `roles::import` reads the same ruling and had re-derived
        // it the other way round (#426). One question, asked in one place.
        let known = ft_core::controls::choices_for(agent, kind);
        if ft_core::controls::can_widen(kind)
            && !known.is_empty()
            && !known.iter().any(|k| k == value)
        {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                format!(
                    "“{value}” is not something {} offers for that setting, so a run started on \
                     it would not do what it says.",
                    agent.label()
                ),
            ));
        }
        if ft_core::controls::grants_more(agent, kind, value) {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                format!(
                    "“{value}” lets the agent do more than it otherwise could, and a schedule \
                     runs with nobody there to be asked about it. Pick something a run can be \
                     left alone with."
                ),
            ));
        }
    }
    if settings.mode.as_deref() == Some("bypassPermissions") {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "bypassPermissions is not a mode a schedule may run in. An unattended run refuses \
             what it is not allowed to do rather than being allowed more.",
        ));
    }

    // The skills each run reads, resolved **now** and pinned. An absent list
    // is resolved at creation, because leaving it absent would resolve it
    // afresh at every launch — which is the thing approval is supposed to
    // fix.
    //
    // **And resolved the way the launch resolves it**, which this did not do:
    // it took the request or the repository's defaults, while
    // `create_session_as` gives a profile's own set precedence over both — "a
    // profile replaces that selection rather than narrowing it". So a
    // schedule running as a scoped profile pinned one set and would have run
    // a different one, and what was approved on screen was never what would
    // be read. Same function, same three sources, same union.
    let repos: Vec<ft_core::RepoId> = repos_asked(req);
    let skills: Vec<String> = match (profile, &req.skills) {
        (Some(role), _) => crate::roles::skills_at_spawn(&state.skills, role, owner_id, &repos)
            .await
            .map_err(|e| {
                ApiError::new(
                    ErrorCode::ActionFailed,
                    format!("could not read what that profile would read: {e:#}"),
                )
            })?,
        (None, Some(chosen)) => chosen.clone(),
        // **Not swallowed into an empty set.** An error reading the defaults
        // is not the answer "there are none", and pinning "none" here is
        // approving a run that reads nothing.
        (None, None) => state
            .skills
            .defaults_for(owner_id, &repos)
            .await
            .map_err(|e| {
                ApiError::new(
                    ErrorCode::ActionFailed,
                    format!("could not read which skills this would read: {e:#}"),
                )
            })?,
    };

    // **The subscription this will spend, resolved now and required.**
    //
    // Pinned because "the default" is a preference somebody can change, and a
    // schedule approved against one subscription must not quietly start
    // spending another. A null pin was worse than that: `pin_agent_account`
    // is a `before insert` trigger that selects the owner's current default
    // when the column is null, so a schedule approved while no account was
    // connected would later spend whichever one turned up — one the gate
    // never authorized and never checked against its usage limit, because
    // both of those checks sit behind "is there an account pinned". And with
    // no portable credential the launch path falls through to host-local
    // authentication, which is the worker's identity rather than the
    // owner's.
    //
    // So resolution failure is a refusal rather than a null. There is no
    // ambient fallback for something that runs with nobody present.
    let account = match &req.account_id {
        Some(id) => Some(id.clone()),
        None => super::accounts::default_account(&state.db, owner_id, agent)
            .await
            .map_err(|e| {
                // **Not swallowed into a null.** An error reading the account
                // is not the same answer as there being none.
                ApiError::new(
                    ErrorCode::ActionFailed,
                    format!("could not read which subscription this would spend: {e:#}"),
                )
            })?
            .map(|a| a.id),
    };
    // **Whether an account is needed is not recorded.** It was, as
    // `accountNeeded`, and both the gate and `pin_a_spendable_account` read
    // it instead of asking the engine — so a schedule written while the
    // engine was resolved wrongly carried `false`, and a stored `false` skips
    // the account checks entirely. `pin_agent_account`, a `before insert`
    // trigger, then fills the column from whatever default has turned up.
    //
    // It is derivable from the spec's engine at any moment, by
    // [`engine_of`], and one derivation cannot disagree with itself.
    //
    // **An account is still not required here — it is required at approval.**
    // Writing a draft down is inert for everybody, and refusing to let
    // somebody draft a schedule because they have not connected a
    // subscription yet would make the inert row unobtainable.

    // The versions those skills resolve to **now**, and what a run is pinned
    // to. Recording the ids was not enough on its own: the launch pinned
    // whatever was current and the recorded version still passed an existence
    // check, so adding a version to a selected skill substituted it silently.
    //
    // **Every selected skill has to resolve, and a failure is not an empty
    // set.** This was `unwrap_or_default()`, so a query that failed — or a
    // selection naming a skill that has since been deleted — pinned *no*
    // versions, approval succeeded, and the gate's "every approved version
    // can still be delivered" was vacuously true of nothing. The worker
    // received zero skills and nothing said so.
    //
    // One count against the other, because the query silently drops a skill
    // with no `current_version_id` — a skill whose only version is held for
    // review is real, selectable, and has nothing to pin.
    let versions = state.skills.current_versions(&skills).await.map_err(|e| {
        ApiError::new(
            ErrorCode::ActionFailed,
            format!("could not read which version of each skill this would read: {e:#}"),
        )
    })?;
    if versions.len() != skills.len() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            format!(
                "{} of the skills this would read cannot be pinned to a version, so a run would \
                 not read what this says. Open the skills and check they are still there.",
                skills.len() - versions.len()
            ),
        ));
    }

    // **The effective profile, snapshotted.** A writer of a shared profile —
    // or an agent with Writer calling `update_profile` — can change its
    // instructions, its engine, its account or its delegation after somebody
    // has approved a schedule that uses it, and the live profile was resolved
    // at every launch. So the composed system prompt is stored, and a
    // fingerprint of everything else about it that decides behaviour.
    //
    // A fingerprint rather than a revision because `roles` has no revision
    // column to read — there was nothing to check against at all, which is
    // why this was worse than "a revision check somebody could sidestep".
    // The gate recomputes it and refuses rather than running something
    // nobody approved; refusing is right, because the remedy is a person
    // looking at what changed.
    let (persona, fingerprint) = match profile {
        None => (None, None),
        Some(role) => (
            Some(super::sessions::persona_for(state, owner_id, role, standing).await?),
            // **The team's shape is in the fingerprint**, so editing a team
            // clears the approval exactly as editing the profile does. The
            // gate recomputes it and refuses rather than running a shape
            // nobody approved — an unattended run cannot answer "is eight
            // agents still what you meant".
            Some(profile_fingerprint(role, standing.map(|(t, _)| t))),
        ),
    };

    // **What the pins say about a control nobody can resolve here.** Codex
    // lists its own models over its protocol, so the server cannot name one
    // at approval — and an unset field is no longer a hole, because a
    // scheduled launch inherits nothing: it falls to the agent's own default,
    // which is fixed and documented. Recorded so a reader can tell "the
    // agent decides this" from "nobody thought about it".
    let decides_itself: Vec<&str> = ["model", "effort"]
        .into_iter()
        .filter(|f| match *f {
            "model" => settings.model.is_none(),
            _ => settings.effort.is_none(),
        })
        .collect();

    Ok(serde_json::json!({
        "settings": settings,
        "agentDecides": decides_itself,
        "skills": skills,
        "accountId": account,
        "profile": req.profile,
        // The team, and how many agents a run of this can start. The number
        // is pinned rather than counted later because it is what the
        // schedule's own screen says out loud before Save — "up to 8 agents a
        // run, with nobody watching" — and the only thing standing between a
        // team schedule and a surprise.
        "team": standing.map(|(t, _)| t.id.clone()),
        "teamSize": standing.map(|(t, _)| t.size()),
        "skillVersionIds": versions,
        "persona": persona,
        "profileFingerprint": fingerprint,
    }))
}

/// One schedule of yours.
#[utoipa::path(
    get, path = "/api/v1/schedules/{id}", tag = "schedules",
    params(("id" = String, Path, description = "Schedule id")),
    responses((status = 200, body = Schedule), (status = 404, body = ApiError)),
)]
pub(super) async fn one_schedule(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Schedule>> {
    let row = mine(&state, &principal, &id).await?;
    Ok(Json(assemble(&state, row).await?))
}

/// Change what it runs.
///
/// **An edit clears the approval and bumps the revision**, so the next
/// occurrence is refused until a person approves again — a schedule an agent
/// proposed and somebody approved is an authorization over a particular text.
/// A run already in flight carries the revision it started on and is
/// untouched.
#[utoipa::path(
    patch, path = "/api/v1/schedules/{id}", tag = "schedules",
    params(("id" = String, Path, description = "Schedule id")),
    request_body = NewSchedule,
    responses((status = 200, body = Schedule), (status = 404, body = ApiError)),
)]
pub(super) async fn update_schedule(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<NewSchedule>,
) -> ApiResult<Json<Schedule>> {
    let row = mine(&state, &principal, &id).await?;
    let person = owner(&principal)?.to_string();
    // **Before `write_one`, because `replace_triggers` cascades the
    // registration away.** An edit clears the approval and turns the schedule
    // off, so it is a turn-off for the hook too — and after the triggers have
    // gone there is no row left to address the hook on github.com with, which
    // is the shape of the offboarding problem in miniature.
    hooks::remove_for_schedule(&state, super::access::acting_in(&principal)?, &row.id).await?;
    write_one(
        &state,
        super::access::acting_in(&principal)?,
        &row.owner_id,
        &person,
        &row.id,
        req,
        false,
    )
    .await?;
    // Off until somebody approves it again, and its clock stopped with it.
    state.db.set_schedule_active(&row.id, false, None).await?;
    let row = state
        .db
        .schedule_of(&person, &row.id)
        .await?
        .ok_or_else(|| ApiError::not_found("schedule"))?;
    Ok(Json(assemble(&state, row).await?))
}

/// Approve it and turn it on.
///
/// **The one act an agent may not do, and the only thing that activates a
/// schedule.** A person doing it is what makes a proposal an ordinary
/// schedule — the row afterwards is identical to one somebody wrote.
///
/// It is also what the create sheet calls the moment it has written one down,
/// because pressing Create is the approval. That is the whole of ruling 18:
/// creating is inert for everybody and this is the explicit act, so there is
/// one rule about the route instead of two about the caller.
#[utoipa::path(
    post, path = "/api/v1/schedules/{id}/approve", tag = "schedules",
    params(
        ("id" = String, Path, description = "Schedule id"),
        ("revision" = Option<i32>, Query, description = "The revision being approved"),
    ),
    responses(
        (status = 200, body = Schedule),
        (status = 404, body = ApiError),
        (status = 409, body = ApiError, description = "it changed since you read it"),
    ),
)]
pub(super) async fn approve_schedule(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Query(at): Query<Reviewed>,
) -> ApiResult<Json<Schedule>> {
    let row = mine(&state, &principal, &id).await?;
    // Resolved and checked, and **nothing written**: this used to write the
    // pin before the comparison below, so an approval that was then rejected
    // as stale had already changed the row.
    let account = the_subscription_to_record(&state, &row).await?;

    // **The revision that was read, not whatever the row says now.** Open a
    // proposal in one tab, edit it in another, approve the stale tab, and
    // taking only the id authorized changes nobody had seen. The client sends
    // what it drew; omitting it approves what is current, which is what a
    // caller with no screen means.
    //
    // One statement does all of it — the condition, the approval and the
    // subscription — so there is no order for them to be in. See
    // [`crate::db::Db::approve_schedule`].
    let approving = at.revision.unwrap_or(row.revision);
    if !state
        .db
        .approve_schedule(&row.id, owner(&principal)?, approving, account.as_deref())
        .await?
    {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "This schedule changed since you opened it, so it was not turned on. Read it again \
             and approve what it says now.",
        ));
    }
    turn_on(&state, super::access::acting_in(&principal)?, &row).await?;
    reread(&state, &principal, &row.id).await
}

/// Which revision a caller is approving.
#[derive(Debug, Default, Deserialize, ToSchema, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
pub struct Reviewed {
    /// What the screen was showing. Omitted means "whatever is current",
    /// which is the honest answer for a caller that has not drawn anything.
    #[serde(default)]
    pub revision: Option<i32>,
}

/// The subscription this schedule will spend, fixed at the moment it is
/// authorized.
///
/// **A null pin cannot be allowed to survive activation.**
/// `pin_agent_account` is a `before insert` trigger that fills the column
/// from the owner's current default when it is null — so a schedule approved
/// with no account would later spend whichever one happened to be connected
/// by then, against a usage limit nothing had read, and with no portable
/// credential the launch falls through to host-local authentication, which is
/// the worker's identity rather than the owner's.
///
/// So the account is resolved here if the draft had none, and recorded by the
/// statement that records the approval — which is what makes "approved
/// against this subscription" a fact rather than a hope. Approval is the
/// right moment for it: it is when somebody is present and deciding.
///
/// **This writes nothing.** It answers which subscription to record, or
/// `None` for nothing to record — already pinned, or an engine with nothing
/// to authenticate — and refuses if there is no spendable one. It used to
/// write, before the revision was compared, so a stale approval that was
/// then refused had already changed the row.
async fn the_subscription_to_record(
    state: &AppState,
    row: &crate::db::ScheduleRow,
) -> ApiResult<Option<String>> {
    // An engine that authenticates nothing has nothing to pin and nothing to
    // fall back to — a plain shell. Asked of the engine the spec names, which
    // is the engine that will run.
    let agent = engine_of(&row.spec);
    if !agent.needs_credential() {
        return Ok(None);
    }

    let pinned = row.pins.get("accountId").and_then(|v| v.as_str());
    let account = match pinned {
        Some(id) => id.to_string(),
        None => super::accounts::default_account(&state.db, &row.owner_id, agent)
            .await
            .map_err(|e| {
                ApiError::new(
                    ErrorCode::ActionFailed,
                    format!("could not read which subscription this would spend: {e:#}"),
                )
            })?
            .map(|a| a.id)
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::InvalidRequest,
                    format!(
                        "There is no connected {} subscription for this to spend, so it cannot \
                         be turned on. Connect one and turn it on then — a schedule is not left \
                         to pick whichever account turns up later, because nobody is there to \
                         notice which it chose.",
                        agent.label()
                    ),
                )
            })?,
    };

    // Usable, now, and theirs. The gate re-reads this at every launch; what
    // this adds is that it was true at the moment somebody said yes.
    match state.db.account_spendable(&row.owner_id, &account).await? {
        None => {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                "That subscription is not one of yours any more, so this cannot be turned on.",
            ))
        }
        Some((name, false)) => {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                format!("The {name} subscription is not connected, so this cannot be turned on."),
            ))
        }
        Some((_, true)) => {}
    }

    // Already pinned is nothing to record: the pin is what was approved
    // before, and re-writing it would be a write for no reason.
    Ok(match pinned {
        Some(_) => None,
        None => Some(account),
    })
}

/// Stop future runs. **Never touches a run in flight** — that is a separate
/// control, and the two are different questions.
#[utoipa::path(
    post, path = "/api/v1/schedules/{id}/pause", tag = "schedules",
    params(("id" = String, Path, description = "Schedule id")),
    responses((status = 200, body = Schedule), (status = 404, body = ApiError)),
)]
pub(super) async fn pause_schedule(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Schedule>> {
    let row = mine(&state, &principal, &id).await?;
    // **The hook stays registered, and that is the whole of what makes this
    // a write a phone may do.** Pausing is Firetower-side: GitHub keeps
    // delivering and the receiver is what ignores it, which is what
    // `trg-facts-paused-v` tells somebody in advance and what keeps
    // `Last heard` ticking rather than reading as dead. D18 lets mobile pause
    // precisely because pausing writes no access of any kind; removing a hook
    // here would make it a write to github.com on somebody's token and take
    // that away. `schedules::hooks`'s header carries the argument in full.
    //
    // **`paused_reason` stays null**, which is how "you paused this" is told
    // apart from "this gave up". The two have to read differently.
    state.db.set_schedule_active(&row.id, false, None).await?;
    for trigger in state.db.triggers_of(&row.id).await? {
        state.db.set_next_fire_at(&trigger.id, None).await?;
    }
    reread(&state, &principal, &row.id).await
}

/// Turn it back on.
///
/// Only ever a person. **Answering a question after a schedule has paused does
/// not resume it**, and nothing else does either: Firetower never turns a
/// schedule back on.
#[utoipa::path(
    post, path = "/api/v1/schedules/{id}/resume", tag = "schedules",
    params(("id" = String, Path, description = "Schedule id")),
    responses(
        (status = 200, body = Schedule),
        (status = 409, body = ApiError, description = "it has not been approved"),
    ),
)]
pub(super) async fn resume_schedule(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Schedule>> {
    let row = mine(&state, &principal, &id).await?;
    if row.approved_at.is_none() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "this schedule has not been approved yet, so there is nothing to turn back on",
        ));
    }
    // Turning one back on is an activation too, so it answers the same
    // question: the subscription it was approved against has to still be
    // there and still be spendable. It refuses rather than recording one,
    // because resuming is not approving — a schedule with no pin is one a
    // person has to look at, which is what the gate says too.
    if the_subscription_to_record(&state, &row).await?.is_some() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "This schedule does not say which subscription it spends, so it cannot be turned \
             back on. Open it, choose one, and approve it again.",
        ));
    }
    turn_on(&state, super::access::acting_in(&principal)?, &row).await?;
    reread(&state, &principal, &row.id).await
}

/// Mark it on and give its triggers a clock.
///
/// **The hook is registered first, and a refusal leaves everything as it
/// was.** A GitHub trigger has no hook until somebody turns it on, and
/// registering before the switch moves is what makes "GitHub refused to
/// create the hook" and "GitHub created it and never used it" two different
/// states rather than one grey row — see [`hooks::register_for`].
async fn turn_on(
    state: &AppState,
    org: &crate::org::Org,
    row: &crate::db::ScheduleRow,
) -> ApiResult<()> {
    hooks::register_for(state, org, row).await?;
    state.db.set_schedule_active(&row.id, true, None).await?;
    let now = chrono::Utc::now();
    for trigger in state.db.triggers_of(&row.id).await? {
        let next = crate::schedules::clock_of(&trigger.config).and_then(|c| c.next_after(now));
        state.db.set_next_fire_at(&trigger.id, next).await?;
    }
    Ok(())
}

/// Start one now.
///
/// **The clock is not moved**, and the run is marked `manual` — the pause rule
/// reads only scheduled runs, so three presses that each asked something must
/// not pause a schedule that has never failed on its own clock.
#[utoipa::path(
    post, path = "/api/v1/schedules/{id}/run", tag = "schedules",
    params(("id" = String, Path, description = "Schedule id")),
    responses((status = 202, body = StartedRun), (status = 404, body = ApiError)),
)]
pub(super) async fn run_schedule_now(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<(axum::http::StatusCode, Json<StartedRun>)> {
    let row = mine(&state, &principal, &id).await?;
    if row.approved_at.is_none() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "this schedule has not been approved yet",
        ));
    }
    let run = launch::run_now(&state, &row)
        .await
        .map_err(|e| ApiError::new(ErrorCode::ActionFailed, format!("{e:#}")))?;
    Ok((
        axum::http::StatusCode::ACCEPTED,
        Json(StartedRun {
            run_id: run.as_str().to_string(),
        }),
    ))
}

/// Which run a press of Run now started.
///
/// **Not `Done`.** `sessions::Done` already owns that name in the contract,
/// and two schemas of one name there means the second quietly becomes the
/// first — the generated client would have typed this as `{ detail }` and
/// nothing would have said so until a field read `undefined`.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StartedRun {
    pub run_id: String,
}

/// Delete it.
///
/// **Never stops a run.** One in flight finishes and its workspace stays. The
/// history goes, because the summary table is the only record of it.
#[utoipa::path(
    delete, path = "/api/v1/schedules/{id}", tag = "schedules",
    params(("id" = String, Path, description = "Schedule id")),
    responses((status = 204), (status = 404, body = ApiError)),
)]
pub(super) async fn delete_schedule(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<axum::http::StatusCode> {
    let row = mine(&state, &principal, &id).await?;
    // **Ahead of the delete, because the delete cascades the registration
    // away.** Best effort and outside any transaction (D9): a call to a third
    // party cannot be inside one, and what makes that safe rather than untidy
    // is the receiver refusing hook ids it does not recognise. Anything
    // GitHub would not take leaves an `orphaned_hooks` row naming what a
    // person must remove by hand.
    hooks::remove_for_schedule(&state, super::access::acting_in(&principal)?, &row.id).await?;
    state.db.delete_schedule(&row.id).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// This schedule's runs, newest first.
#[utoipa::path(
    get, path = "/api/v1/schedules/{id}/runs", tag = "schedules",
    params(("id" = String, Path, description = "Schedule id"), RunPage),
    responses((status = 200, body = Vec<ScheduleRun>), (status = 404, body = ApiError)),
)]
pub(super) async fn schedule_runs(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Query(page): Query<RunPage>,
) -> ApiResult<Json<Vec<ScheduleRun>>> {
    let row = mine(&state, &principal, &id).await?;
    let rows = state
        .db
        // Ten by default, which is the page. The ceiling is what a client may
        // ask for rather than what it draws: nothing reads a year of history
        // into a browser, and the screen's own control offers 5, 10 and 20.
        .runs_of(&row.id, page.limit.unwrap_or(10).clamp(1, 200), page.before)
        .await?;
    Ok(Json(rows.iter().map(as_run).collect()))
}

/// One page of what arrived.
#[derive(Debug, Deserialize, ToSchema, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryPage {
    /// How many to return. Ten is what the page draws.
    #[serde(default)]
    pub limit: Option<i64>,
    /// Only deliveries older than this moment. Omit for the newest page.
    ///
    /// **Carried with [`Self::beforeId`] and useless without it.**
    /// `received_at` is not unique within a trigger — two deliveries
    /// describing one event arrive together — so a cursor on the moment alone
    /// would skip or repeat whatever fell across the seam.
    #[serde(default)]
    pub before: Option<chrono::DateTime<chrono::Utc>>,
    /// The id of the last row on the previous page, as the cursor's
    /// tie-break.
    #[serde(default)]
    pub before_id: Option<String>,
    /// Which of the screen's three filters. Omit for all of them.
    #[serde(default)]
    pub only: Option<String>,
}

/// What arrived at this schedule's trigger, newest first.
///
/// **One trigger, which is what a schedule has.** The path is the schedule's
/// because that is what a client holds and what the screen is about; a
/// schedule with no GitHub trigger answers an empty page rather than a 404,
/// because "nothing arrived" is the true answer and a missing resource is
/// not.
#[utoipa::path(
    get, path = "/api/v1/schedules/{id}/deliveries", tag = "schedules",
    params(("id" = String, Path, description = "Schedule id"), DeliveryPage),
    responses(
        (status = 200, body = ft_core::schedule::TriggerDeliveries),
        (status = 404, body = ApiError),
    ),
)]
pub(super) async fn schedule_deliveries(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Query(page): Query<DeliveryPage>,
) -> ApiResult<Json<ft_core::schedule::TriggerDeliveries>> {
    let row = mine(&state, &principal, &id).await?;
    let only = match page.only.as_deref() {
        Some("started") => crate::db::DeliveryFilter::Started,
        Some("nothing") => crate::db::DeliveryFilter::Nothing,
        // A filter word this build does not have is read as no filter rather
        // than refused: it is a screen's control, and the honest degradation
        // is everything.
        _ => crate::db::DeliveryFilter::All,
    };

    let Some(trigger) = state
        .db
        .triggers_of(&row.id)
        .await?
        .into_iter()
        .find(|t| crate::schedules::kind_of(&t.kind) == Some(TriggerKind::Github))
    else {
        return Ok(Json(ft_core::schedule::TriggerDeliveries {
            deliveries: Vec::new(),
            total: 0,
        }));
    };

    let before = page.before.zip(page.before_id);
    let (rows, total) = state
        .db
        .deliveries_page(
            &trigger.id,
            only,
            page.limit.unwrap_or(10).clamp(1, 200),
            before,
        )
        .await?;

    // **The runs for this page, in one read.** The screen reads a decline
    // through the run and not off the delivery: a delivery that was admitted
    // says `started` whatever became of the run, so a run the capacity gate
    // refused has a delivery row claiming it started.
    let wanted: Vec<String> = rows
        .iter()
        .filter_map(|d| d.run_id.as_ref().map(|r| r.as_str().to_string()))
        .collect();
    let runs = state.db.runs_by_id(&wanted).await?;

    // **The reference a declined row stands on.** The record of what arrived
    // holds no payload, so a row that never launched has the number out of
    // its own derived key and a link built from the *configured* repository —
    // and nothing else. No author login, no branch, no title.
    //
    // The host is resolved the way the launch path resolves it, which is a
    // gap rather than a design: a config says which repository and not which
    // GitHub, so a deployment holding two has no way to say which one a
    // trigger watches. Resolved once for the page rather than once per row.
    let watching = crate::schedules::github::Watching::of(&trigger.config);
    let host = match &watching {
        Some(_) => crate::schedules::hooks::signed_in_github(
            &state,
            super::access::acting_in(&principal)?,
            &row.owner_id,
        )
        .await
        .map(|conn| conn.base_url.clone()),
        None => None,
    };
    let reference =
        |key: Option<&String>| {
            let number = key.and_then(|k| crate::schedules::github::request_number(k));
            let url = number.zip(host.as_deref()).zip(watching.as_ref()).map(
                |((number, host), watching)| {
                    crate::schedules::github::request_url(host, &watching.repo, number)
                },
            );
            (number, url)
        };

    Ok(Json(ft_core::schedule::TriggerDeliveries {
        deliveries: rows
            .iter()
            .map(|d| ft_core::schedule::TriggerDelivery {
                id: d.id.clone(),
                delivery_id: d.delivery_id.clone(),
                event: d.event.clone(),
                outcome: d.outcome.clone(),
                detail: d.detail.clone(),
                received_at: d.received_at,
                number: reference(d.dedupe_key.as_ref()).0,
                url: reference(d.dedupe_key.as_ref()).1,
                run: d
                    .run_id
                    .as_ref()
                    .and_then(|id| runs.iter().find(|r| r.id.as_str() == id.as_str()))
                    .map(as_run),
            })
            .collect(),
        total,
    }))
}

/// Whether a git host could post to this Firetower.
///
/// **Read before anything is configured, which is the whole point.** A
/// trigger needs a Firetower the host can reach, and where there is not one
/// the screen says so and names what would change it — at the way in, not at
/// Create, because by Create somebody has written a prompt and picked a
/// machine. It is a dead end and it is drawn as one: a trigger created there
/// would be a row that never fires.
///
/// **It carries the address and not a payload URL.** Nobody ever sees a
/// webhook address, in any state, including this one: showing it with a Copy
/// button is the one honest-looking escape hatch, and if the address is not
/// reachable then pasting it somewhere does not make it reachable.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Reachability {
    /// Where this process answers, as configured. The dead end names it,
    /// because a dead end that does not say what it looked at is one nobody
    /// can act on.
    pub address: String,
    /// Whether a host could post to it, **as far as this process can tell**.
    ///
    /// `false` only for an address a host refuses outright — `localhost` and
    /// `127.0.0.1`. Whether a name resolves from the internet and whether a
    /// certificate is signed by an authority GitHub trusts cannot be answered
    /// from here, and GitHub is the authority on both, so `true` is "nothing
    /// locally knowable is wrong" rather than a promise.
    pub reachable: bool,
}

/// Whether a git host could post to this Firetower.
#[utoipa::path(
    get, path = "/api/v1/triggers/reachability", tag = "schedules",
    responses((status = 200, body = Reachability)),
)]
pub(super) async fn trigger_reachability(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<Reachability>> {
    owner(&principal)?;
    Ok(Json(Reachability {
        address: state.api_url.to_string(),
        reachable: hooks::Reachable::of(&state.api_url).is_some(),
    }))
}

/// What asking the host about a trigger's hook found.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HookCheck {
    /// Whether the host still has this trigger's hook.
    ///
    /// `false` for a trigger that has never been turned on, which has no hook
    /// for a host to have.
    pub found: bool,
}

/// Ask the host whether it still has this trigger's hook.
///
/// **The whole of pass one's health story, and somebody has to press it.**
/// There is nothing periodic behind it — that is a later pass — so this is
/// the only path by which a hook an organisation disabled, or a repository
/// administrator removed by hand, ever becomes visible. Anyone deciding
/// whether to leave a trigger switched on unattended should know that.
///
/// **It reads and writes nothing.** A hook the host does not have is not
/// forgotten here: the row is what makes the hook addressable, and the way
/// out of that state is `Delete trigger`, which is beside the sentence. It
/// also does not touch `listening_at`, which is proven by a delivery and by
/// nothing else.
#[utoipa::path(
    post, path = "/api/v1/schedules/{id}/check-hook", tag = "schedules",
    params(("id" = String, Path, description = "Schedule id")),
    responses(
        (status = 200, body = HookCheck),
        (status = 404, body = ApiError),
        (status = 409, body = ApiError, description = "the sign-in no longer works, or admin was lost"),
    ),
)]
pub(super) async fn check_hook(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<HookCheck>> {
    let row = mine(&state, &principal, &id).await?;
    let found =
        hooks::still_registered(&state, super::access::acting_in(&principal)?, &row).await?;
    Ok(Json(HookCheck { found }))
}

/// Every run from every schedule of yours, newest first.
#[utoipa::path(
    get, path = "/api/v1/schedule-runs", tag = "schedules",
    params(Limit),
    responses((status = 200, body = Vec<RunOf>)),
)]
pub(super) async fn all_runs(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Query(limit): Query<Limit>,
) -> ApiResult<Json<Vec<RunOf>>> {
    let person = owner(&principal)?;
    let rows = state
        .db
        .runs_for(person, limit.limit.unwrap_or(50).clamp(1, 500))
        .await?;
    Ok(Json(
        rows.iter()
            .map(|(name, row)| RunOf {
                run: as_run(row),
                schedule_name: name.clone(),
            })
            .collect(),
    ))
}

/// What a cadence would do.
///
/// Here rather than in the client, which is the whole of criterion 10: there
/// is one cron implementation in the product, and the row renders what it is
/// told.
#[utoipa::path(
    post, path = "/api/v1/schedules/cadence", tag = "schedules",
    request_body = CadenceQuestion,
    responses(
        (status = 200, body = CadenceAnswer),
        (status = 400, body = ApiError, description = "it fires too often, or is not a cadence"),
    ),
)]
pub(super) async fn read_cadence(
    State(_state): State<AppState>,
    Extension(_principal): Extension<Principal>,
    Json(req): Json<CadenceQuestion>,
) -> ApiResult<Json<CadenceAnswer>> {
    // **A repository's read-back asks GitHub nothing**, which is why this
    // handler is still a pure function: the sentence is composed from the
    // name somebody typed and the branch they picked, and the numeric id a
    // config needs is resolved once, on the write.
    if let Some(watching) = &req.github {
        if req.cadence.is_some() {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                "a schedule runs on a clock or when something happens on a repository, not both",
            ));
        }
        let says = crate::schedules::github::Watching::read(&serde_json::json!({
            "repo": {
                // **One, because a preview is not an identity.** Nothing is
                // written and nothing is addressed, so the sentence needs
                // only a validated name — and the validator refuses a config
                // with no id, which is the discipline this goes through
                // rather than around.
                "id": 1,
                "name": watching.repo.trim(),
            },
            "event": match watching.event {
                ft_core::schedule::TriggerEvent::PullRequestMerged =>
                    crate::schedules::github::Event::PullRequestMerged.stored(),
            },
            "base": watching.base.as_deref().map(str::trim).filter(|b| !b.is_empty()),
        }))
        .map_err(|refused| ApiError::new(ErrorCode::InvalidRequest, refused.0))?
        .says();
        return Ok(Json(CadenceAnswer {
            expr: String::new(),
            reads: says,
            next_fires: Vec::new(),
        }));
    }

    let Some((cadence, timezone)) = req.cadence.as_ref().zip(req.timezone.as_deref()) else {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "a cadence needs a time zone: \"09:00\" means nothing without saying whose nine",
        ));
    };
    let clock = cadence::Clock::of(cadence, timezone)
        .map_err(|refused| ApiError::new(ErrorCode::InvalidRequest, refused.0))?;
    Ok(Json(CadenceAnswer {
        expr: clock.expr().to_string(),
        reads: clock.reads(),
        next_fires: clock.next_fires(chrono::Utc::now(), 3),
    }))
}

/// The engine that will actually run.
///
/// **A profile that pins one replaces whatever was requested**, and that
/// happens inside `create_session_as` — so anything validated against the
/// requested engine is validated against an engine that may never run. A
/// schedule asking for `Shell` with a Codex profile was checked against
/// `Shell`'s catalogue, which has no controls at all, and handed a worker
/// Codex with whatever sandbox had been asked for.
///
/// Resolved here, recorded in the spec, and used for every per-engine
/// question: the permission mode's word, the sandbox, whether a subscription
/// is needed, and which account is the default.
/// The engine an approved spec says will run.
///
/// **The one source for anything per-engine after approval**, so that nothing
/// downstream decides on a flag that was written by a build that got the
/// engine wrong. `spec["agent"]` is the effective engine — see
/// [`effective_agent`] — and gate 5 refuses the run outright if the profile
/// that pinned it has changed since, because the fingerprint covers it.
///
/// `ClaudeCode` for a spec that cannot be read, which fails closed: it is an
/// engine that needs a credential, so every check keyed on this runs.
pub(crate) fn engine_of(spec: &serde_json::Value) -> ft_core::Agent {
    spec.get("agent")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or(ft_core::Agent::ClaudeCode)
}

/// Pure, and resolved from the same field `create_session_as` reads, so the
/// two cannot disagree about which engine this is.
fn effective_agent(req: &NewSchedule, profile: Option<&crate::roles::Role>) -> ft_core::Agent {
    profile
        .and_then(|p| p.agent.as_deref())
        .and_then(ft_core::Agent::from_name)
        .unwrap_or(req.agent)
}

/// The profile this schedule runs as, read once as the person who named it.
///
/// Once, because the engine, the persona and the fingerprint all come off it
/// and two reads could see two different profiles.
async fn profile_for(
    state: &AppState,
    owner_id: &str,
    req: &NewSchedule,
) -> ApiResult<Option<crate::roles::Role>> {
    let Some(id) = &req.profile else {
        return Ok(None);
    };
    Ok(Some(
        state
            .roles
            .one(owner_id, id, crate::access::Level::Viewer)
            .await?
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::InvalidRequest,
                    "that profile isn't one you can start a workspace as",
                )
            })?,
    ))
}

/// Everything about a profile that decides what a run does.
///
/// Hashed rather than stored field by field, because the question the gate
/// asks is "is this still the profile somebody approved" and a hash answers
/// exactly that — including for a field added later, which is the part a
/// hand-written comparison gets wrong the first time somebody extends
/// `Role`.
///
/// `name` is in it deliberately: it is in the composed persona, so a rename
/// changes what the agent is told it is.
pub(crate) fn profile_fingerprint(
    role: &crate::roles::Role,
    team: Option<&crate::agent_teams::AgentTeam>,
) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for part in [
        role.name.as_str(),
        role.does.as_str(),
        role.instructions.as_str(),
        role.placement.as_str(),
        role.agent.as_deref().unwrap_or(""),
        role.machine.as_deref().unwrap_or(""),
        role.account.as_deref().unwrap_or(""),
    ] {
        hasher.update(part.as_bytes());
        hasher.update([0u8]);
    }
    hasher.update([u8::from(role.can_delegate)]);
    for scope in &role.delegate_scope {
        hasher.update(scope.as_bytes());
        hasher.update([0u8]);
    }
    hasher.update(
        serde_json::to_vec(&role.settings)
            .unwrap_or_default()
            .as_slice(),
    );
    // The whole tree, in the order the map draws it: every position's profile,
    // where it sits and what it is told there. A team that gained a position,
    // lost one, was re-parented or had one line of extra instructions changed
    // is a different team, and the run it would produce is a different run.
    if let Some(team) = team {
        hasher.update(team.name.as_bytes());
        hasher.update([0u8]);
        for p in &team.positions {
            for part in [
                p.id.as_str(),
                p.parent.as_deref().unwrap_or(""),
                p.profile.as_str(),
                p.extra_instructions.as_str(),
            ] {
                hasher.update(part.as_bytes());
                hasher.update([0u8]);
            }
            hasher.update(p.ordinal.to_le_bytes());
        }
    }
    format!("{:x}", hasher.finalize())
}

/// The team a schedule names, and the lead it therefore starts.
///
/// `sessions::standing_for` with a `NewSchedule` in place of a `NewSession`:
/// the same two refusals, and the same rule that naming a team settles the
/// profile.
#[allow(clippy::type_complexity)]
async fn standing_for_schedule(
    state: &AppState,
    owner_id: &str,
    req: &mut NewSchedule,
) -> ApiResult<Option<(crate::agent_teams::AgentTeam, crate::agent_teams::Position)>> {
    let Some(id) = req.team.clone() else {
        return Ok(None);
    };
    let team = state
        .agent_teams
        .one(owner_id, &id, crate::access::Level::Viewer)
        .await?
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::InvalidRequest,
                "that team isn't one you can start",
            )
        })?;
    let lead = team.lead().cloned().ok_or_else(|| {
        ApiError::new(
            ErrorCode::InvalidRequest,
            "that team has no lead, so there is nobody to start it as",
        )
    })?;
    if req.profile.as_deref().is_some_and(|p| p != lead.profile) {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            format!(
                "a schedule that names the {} team starts {}, its lead — it cannot be scheduled \
                 as another profile.",
                team.name, lead.name
            ),
        ));
    }
    req.profile = Some(lead.profile.clone());
    Ok(Some((team, lead)))
}

/// Mine, or not found.
async fn mine(
    state: &AppState,
    principal: &Principal,
    id: &str,
) -> ApiResult<crate::db::ScheduleRow> {
    state
        .db
        .schedule_of(owner(principal)?, &ScheduleId::from_stored(id.to_string()))
        .await?
        .ok_or_else(|| ApiError::not_found("schedule"))
}

async fn reread(
    state: &AppState,
    principal: &Principal,
    id: &ScheduleId,
) -> ApiResult<Json<Schedule>> {
    let row = state
        .db
        .schedule_of(owner(principal)?, id)
        .await?
        .ok_or_else(|| ApiError::not_found("schedule"))?;
    Ok(Json(assemble(state, row).await?))
}

/// A row, plus everything a page draws beside it.
async fn assemble(state: &AppState, row: crate::db::ScheduleRow) -> ApiResult<Schedule> {
    // **The registrations beside the triggers, in one read.** A GitHub row's
    // whole health story is when the host last proved it is listening, and
    // `hooks_of_schedule` is one statement for the schedule rather than one
    // per trigger — `assemble` runs for every row of the library.
    let registered = state.db.hooks_of_schedule(&row.id).await?;
    let triggers: Vec<_> = state
        .db
        .triggers_of(&row.id)
        .await?
        .iter()
        .filter_map(|t| {
            let hook = registered.iter().find(|h| h.trigger_id == t.id);
            crate::schedules::trigger_of(t, row.active, hook)
        })
        .collect();

    let (runs_total, workspaces_kept) = state.db.run_counts(&row.id).await?;

    // **Counted off the history, every read.** Nothing is stored, which is
    // what lets one rule read three ways — the page says which by counting
    // the same rows it is already drawing.
    let window = state.db.runs_for_streak(&row.id, pause::WINDOW).await?;
    let counted: Vec<_> = window.iter().map(settle::as_counted).collect();
    let streak = pause::streak(&counted);

    let last_run = state
        .db
        .runs_of(&row.id, 1, None)
        .await?
        .first()
        .map(as_run);

    // **Read out of the spec the way the launch reads it**, so the screen and
    // the run cannot disagree about which repositories these are.
    let mut repos: Vec<ft_core::schedule::ScheduleCheckout> = Vec::new();
    for id in crate::schedules::launch::repos_in(&row.spec) {
        let id = RepoId::from_stored(id);
        // A repository disconnected since is dropped rather than drawn as a
        // bare id: the gate refuses the run for that reason and says so, and
        // a list is not where that belongs.
        if let Some(repo) = state.db.repo_of(&row.owner_id, &id).await? {
            repos.push(ft_core::schedule::ScheduleCheckout {
                id,
                slug: repo.slug,
            });
        }
    }
    let repo_id = repos.first().map(|r| r.id.clone());
    let repo_slug = repos.first().map(|r| r.slug.clone());

    let host_id = row
        .spec
        .get("hostId")
        .and_then(|v| v.as_str())
        .map(|s| ft_core::HostId::from_stored(s.to_string()));
    let host_name = match &host_id {
        Some(id) => state.db.host_by_id(id).await?.map(|h| h.name),
        None => None,
    };

    // **Straight off the pins and the spec**, with no query of its own:
    // `assemble` runs for every row of the library and a name lookup per
    // schedule would be a list that costs a join per row. A screen that wants
    // names has the profiles and the accounts already.
    let choices = ft_core::schedule::ScheduleChoices {
        agent: engine_of(&row.spec),
        account_id: row
            .pins
            .get("accountId")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        profile: row
            .pins
            .get("profile")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        team: row
            .pins
            .get("team")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        team_size: row.pins.get("teamSize").and_then(|v| v.as_i64()),
        settings: row
            .pins
            .get("settings")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default(),
        skills: row
            .pins
            .get("skills")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default(),
    };

    let by_agent = row.from_session_id.is_some();
    let who = match by_agent {
        true => row
            .pins
            .get("proposedBy")
            .and_then(|v| v.as_str())
            .unwrap_or("An agent")
            .to_string(),
        false => state
            .accounts
            .user_by_id(&UserId::from_stored(row.created_by.clone()))
            .await
            .ok()
            .flatten()
            .map(|u| u.username)
            .unwrap_or_else(|| "You".to_string()),
    };

    Ok(Schedule {
        id: row.id.clone(),
        name: row.name.clone(),
        prompt: row
            .spec
            .get("prompt")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        repo_id,
        repo_slug,
        repos,
        host_id,
        host_name,
        choices,
        base: row
            .spec
            .get("base")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        active: row.active,
        paused_reason: crate::schedules::paused_reason(row.paused_reason.as_deref()),
        approved_at: row.approved_at,
        revision: row.revision,
        triggers,
        delete_clean_runs: row.delete_clean_runs,
        workspaces_kept,
        streak,
        runs_total,
        last_run,
        made: Provenance {
            by_agent,
            who,
            from_session_id: row.from_session_id.clone(),
            from_workspace_name: row
                .pins
                .get("fromWorkspaceName")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            at: row.created_at,
        },
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

/// One stored run, as a client reads it.
pub(crate) fn as_run(row: &crate::db::RunRow) -> ScheduleRun {
    let counted = settle::as_counted(row);
    ScheduleRun {
        id: ScheduleRunId::from_stored(row.id.as_str()),
        schedule_id: row.schedule_id.clone(),
        // **The seam, and it is named rather than hidden.** The column is
        // nullable now; `ScheduleRun.fire_at` is not, because making a
        // required field optional is a breaking change to both generated
        // clients and that change belongs with the one that turns `Trigger`
        // into a tagged union. Until then a run with no fire time reports
        // when it was taken, which is the closest true moment — and nothing
        // in this release writes one, so this arm has no caller yet.
        fire_at: row.fire_at.unwrap_or(row.claimed_at),
        revision: row.revision,
        state: counted.state,
        outcome: counted.outcome,
        source: crate::schedules::run_source(&row.source),
        detail: row.detail.clone(),
        summary: row.summary.clone(),
        session_id: row.session_id.clone(),
        workspace_kept: row.workspace_kept,
        host_name: row.host_name.clone(),
        error_code: row.error_code.clone(),
        launched_at: row.launched_at,
        ended_at: row.ended_at,
    }
}
