//! From a claimed occurrence to a running agent.
//!
//! Due trigger → claimed `schedule_runs` row → **re-authorization** →
//! `create_session_as`, of which Schedules becomes the third caller, beside
//! `delegate::spawn` rather than inside it. What is genuinely shared is one
//! level down: `delegate::serve`'s twelve tools all start by loading the
//! session that asked, and a timer has no session, so `authoring_session`, the
//! flat no-grandchildren rule and the Manager check are all meaningless to it.
//!
//! ## Why the gate cannot live inside `create_session_as`
//!
//! That function takes an owner and makes every check against it, which is
//! correct and is why `delegate::spawn` can use it. But it is not an
//! authorization boundary: the disabled-user checks all live on a sign-in
//! path — `accounts::password_opens` for a password, `accounts::session_holder`
//! for a token, `auth::admit` for a trusted proxy header — and `set_disabled`
//! deletes `user_sessions` and nothing else. A disabled person's browser is
//! signed out; their schedules would keep firing forever, and nothing in the
//! launch path would notice.
//!
//! So a schedule is a durable authorization, and nothing is trusted from the
//! row except *what was approved*. Every permission is read fresh,
//! immediately before the vault is touched.

use crate::api::sessions::{create_session_as, Launch};
use crate::api::ErrorCode;
use crate::AppState;
use anyhow::Context as _;
use ft_core::{RepoId, ScheduleId, ScheduleRunId, SessionId, UserId};
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};
use tokio::sync::RwLock;

/// Runs this process is launching right now.
///
/// So the orphan reconciler does not adopt a launch that is merely slow: one
/// taking ninety seconds is not an orphan, and the five-minute fence is only
/// the guard for a claim that outlived the process that took it.
fn launching() -> &'static Arc<RwLock<HashSet<String>>> {
    static HELD: OnceLock<Arc<RwLock<HashSet<String>>>> = OnceLock::new();
    HELD.get_or_init(Default::default)
}

/// How many scheduled launches may be cutting a worktree at once.
///
/// **This is what makes the disk floor more than a coarse guard.** The floor
/// is read when a machine is chosen, and a worktree does not appear on that
/// reading until the worker next reports — so twenty launches in one pass cut
/// twenty worktrees against one reading, and forty gigabytes clears a ten
/// gigabyte floor without the floor being consulted a second time.
///
/// The cap used to be applied before a launch, against the machine the
/// schedule had pinned — which a schedule deliberately never does, so it was
/// unreachable for every ordinary one. It is applied here instead, where it
/// does not need to know which machine anything will land on.
///
/// Across passes as well as within one, which is stronger than the scope
/// asked for and free: a process-wide semaphore cannot be defeated by two
/// passes each starting three.
///
/// **It is a throttle, not a bound, and the difference is
/// [`super::CREATION_WAIT`].** A permit is held until the worker says the
/// workspace is made, or until that wait runs out — and a first clone of a
/// large repository can legitimately take longer than the wait, because the
/// worker allows a transfer thirty minutes (`ft-worker/src/git.rs`,
/// `transferring`) and retries once on a transient failure. So three slow
/// creations release three permits while all three worktrees are still
/// filling, and a fourth launch starts against a reading that is stale by as
/// much as the overrun. What it does bound is the ordinary case: a creation
/// that finishes inside the wait holds its permit for all of it, which is
/// what turned twenty worktrees against one disk reading into three.
///
/// It is not a reservation system and does not pretend to be one. Threat-model
/// item 17 asks for atomic capacity reservation; this is the ninety per cent
/// of it that costs nothing.
fn permits() -> &'static tokio::sync::Semaphore {
    static ROOM: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    ROOM.get_or_init(|| tokio::sync::Semaphore::new(super::AT_ONCE_PER_HOST))
}

/// **One cap-asserting test at a time, and only once the cap is clear.**
///
/// [`permits`] is process-wide on purpose — a semaphore two passes cannot
/// defeat — which also makes it the one piece of state every test in this
/// process shares. Two tests that each assert "three launches and no more
/// reached *my* worker" are two tests drawing on the same three permits, and
/// each reads the other's launches as its own cap being wrong. Forced to
/// overlap, that is three failures in six runs.
///
/// The lock alone is not enough. A launch holds its permit for seconds after
/// the test that started it has stopped asserting, so this also waits for the
/// cap to come back before handing over. The wait is bounded: a permit parked
/// by something else is a worse thing to hang the suite on than a test that
/// runs anyway and says what it saw.
#[cfg(test)]
pub(crate) async fn one_cap_test_at_a_time() -> tokio::sync::MutexGuard<'static, ()> {
    static TURN: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    let turn = TURN.get_or_init(Default::default).lock().await;
    for _ in 0..200 {
        if permits().available_permits() == super::AT_ONCE_PER_HOST {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    turn
}

/// The run ids currently being launched here.
pub async fn in_flight() -> HashSet<String> {
    launching().read().await.clone()
}

/// Start a claimed occurrence, off the sweep.
///
/// `tokio::spawn` per occurrence, which is the shape `delegate::serve` already
/// argued for: "starting a workspace waits on a host, and a second lead asking
/// meanwhile should not queue behind the first". Twenty due schedules in one
/// pass want the same treatment.
pub fn spawn(state: AppState, schedule: crate::db::ScheduleRow, run: ScheduleRunId, why: Why) {
    tokio::spawn(async move {
        // **The permit is held until the workspace exists**, which is the
        // whole of the bound: see [`permits`]. The run stays claimed while it
        // waits, and `launching()` is what stops the reconciler adopting a
        // launch that is merely queued — the five-minute fence only covers a
        // claim that outlived the process that took it.
        launching().write().await.insert(run.as_str().to_string());
        let room = permits().acquire().await;
        match start(&state, &schedule, &run, why).await {
            Err(e) => tracing::warn!(run = %run, "starting a scheduled run: {e:#}"),
            // **And this is what makes the permit mean anything at all.**
            // `create_session_as` returns when `CreateWorkspace` has been
            // *queued*, so releasing here released it before the worktree
            // existed — three permits admitted three launches that each freed
            // their permit milliseconds later, and eight workspaces landed on
            // one machine. How far it holds, and where it stops holding, is
            // on [`super::CREATION_WAIT`].
            Ok(Some(session)) => created(&state, &session).await,
            // Nothing was started, so there is nothing to wait for: a gate
            // refused it, and the next launch may have the permit now.
            Ok(None) => {}
        }
        drop(room);
        launching().write().await.remove(run.as_str());
    });
}

/// Start a run a delivery claimed.
///
/// **Fills `api::hooks::Start`, and reaches the path a cron occurrence
/// takes.** A triggered run is a session exactly as a scheduled one is
/// (D21) — the whole approved `NewSession` in `spec`, the same `pins`,
/// approval, `revision`, streak, `max_runtime` and teardown — so there is no
/// parallel launch here and nothing job-specific. What a delivery adds is
/// [`Why::Delivery`] and the references inside it.
///
/// **It returns when the work is handed off.** [`spawn`] is a `tokio::spawn`
/// and is not awaited, because GitHub's timeout is ten seconds and it never
/// retries: a delivery that waited for a session to start would be lost for
/// ever on a slow machine. What happens here instead is the part that cannot
/// be deferred — reading the schedule and composing the references — because
/// an `Err` from this is what gives the claim back, and a claim that is not
/// given back is a merge nothing will ever pick up again.
///
/// **The state is already the hook's organisation**, scoped and guarded by
/// `api::hooks::acting_for`, so the gate's vault reads and
/// `create_session_as` all happen inside it rather than inside whichever one
/// the installation happens to hold.
///
/// **A correction to what this ticket first claimed**, because the stronger
/// version is in a commit message and should not also be in the code: a cron
/// launch is *not* unguarded. `Pool::over` starts guarded and `gated`
/// constrains both installation-keyed and explicitly scoped handles; only the
/// due-list statement opts out, deliberately, and the schedule lookup and the
/// launch that follow it do not inherit that. The real asymmetry is narrower
/// and is the one worth keeping: the receiver *fixes* the schedule's own
/// organisation, where cron resolves the installation's — which is the owed
/// work [`org_for`] gives somewhere to land.
pub async fn from_a_delivery(starting: crate::api::hooks::Starting) -> anyhow::Result<()> {
    let crate::api::hooks::Starting {
        state,
        schedule,
        trigger,
        run,
        revision,
        owner: _,
        connection_id,
        watching,
        merged,
    } = starting;

    // Read rather than carried: the receiver holds a `HookBinding`, which is
    // what a delivery is judged against, and a launch wants the schedule as
    // every other launch reads it — one shape, so the gate cannot be handed
    // something assembled differently.
    let mut row = state
        .db
        .schedule(&schedule)
        .await?
        .context("the schedule a delivery claimed a run on is gone")?;

    // **The authorization is the one the claim was admitted under, not the
    // one this read happened to find.**
    //
    // A delivery is authorised against a particular text. The read above is
    // fresh, so handing its revision to the gate would have the gate compare
    // a read against itself — and an edit plus a reapproval landing between
    // the claim and here would start the *new* revision while carrying the
    // old one's references, including a new revision watching a different
    // repository or a different branch. A session against a configuration its
    // delivery was never approved for, with nothing saying so.
    //
    // So the claimed revision is pinned onto the row, and gate 0's existing
    // comparison becomes the claim's comparison: a mismatch is
    // `Stalled::Superseded`, which is the sentence the copy sheet already
    // wrote for exactly this window. Nothing reads `row.revision` for
    // anything else, and the spec is only reached *after* that gate passes.
    row.revision = revision;

    // The same organisation the launch itself will act in — read once here
    // rather than twice, through the one helper.
    let org = org_of_schedule(&state, &row).await?;

    // **The host the link is built on**, which is the connection the hook was
    // created through rather than a fixed `https://github.com`: an Enterprise
    // Server trigger's pull request is not on github.com, and sending an
    // agent to a public address that is not its repository is a worse answer
    // than any risk the literal avoided. It is the deployment's own
    // configuration, so it is neither payload-derived nor a person's.
    //
    // **The fall back is github.com, and it is a gap rather than a choice.** A
    // trigger's config records which repository and not which host, so a
    // deployment holding two GitHubs has no way to say which one a trigger
    // watches — this resolves the one the owner is signed in to, which is the
    // one registration used. An owner who has since signed out of GitHub
    // leaves nothing to resolve, and github.com is the right guess for every
    // installation but one.
    let host = match &connection_id {
        // The host the registration recorded, which is the one the pull
        // request is on.
        Some(id) => state.connections.get(id).await.map(|c| c.base_url.clone()),
        None => None,
    };
    let host = match host {
        Some(host) => host,
        // A registration from before the host was recorded, or one whose
        // connection has since been removed. Re-derived, and github.com if
        // there is nothing to derive from — which is right for every
        // installation but one, and is named in
        // `20261216120000_a_hook_remembers_its_host.sql` as a gap rather than
        // a choice.
        None => crate::schedules::hooks::signed_in_github(&state, &org, &row.owner_id)
            .await
            .map(|conn| conn.base_url.clone())
            .unwrap_or_else(|| "https://github.com".to_string()),
    };

    // **Composed before anything is spawned**, so a reference that is not the
    // shape a fact block may carry gives the claim back rather than starting
    // a run with a block missing a line.
    let facts = crate::schedules::facts::Facts::of(&watching, &merged, &host)
        .context("a delivery's references are not a shape a fact block may carry")?;

    tracing::info!(trigger = %trigger, run = %run, "a delivery is starting a run");
    spawn(state, row, run, Why::Delivery(Arc::new(facts)));
    Ok(())
}

/// Wait until the worker says it has finished making this workspace.
///
/// **Completion, asked for as completion.** This waited on `Fleet::usage_of`
/// — the worker's resource accounting — and that is a different fact wearing
/// the same clothes. On Linux the workspace is recorded and its cgroup made
/// *before* the checkout, so usage answers while the disk is still filling
/// and three more launches start against a reading that is already stale. On
/// macOS per-workspace usage is omitted entirely, because it is built on
/// cgroups, so it never answered: every successful launch held a
/// process-wide permit until the cap, and three due schedules became one
/// launch every three minutes.
///
/// `ToServer::WorkspaceCreated` is the worker saying it is done, on both the
/// success and the failure path — a creation that failed holds nothing.
///
/// The acknowledgement is sent on **both** paths — a creation that failed
/// holds nothing and says so — so this one fact covers completion and
/// acknowledged cancellation together, which is the whole of what can end
/// this wait early.
///
/// **Two things that look like evidence and are not, and both were tried
/// here.** A disconnected worker has not stopped: it waits for its
/// outstanding tasks (`ft-worker/src/lib.rs`, the shutdown path) and
/// acknowledges completion after the connection has gone, so releasing on
/// disconnection releases against a worktree still being cut. And a session
/// going `Failed` is not this creation failing: a turn sent during a blocked
/// setup answers `AgentUnavailable` and fails the *session* at
/// `fleet.rs:3071` while the creation carries on underneath it. Both are
/// uncertainty, and uncertainty is what the cap is for.
///
/// Still capped, for the cases where no acknowledgement ever arrives: a
/// worker too old to send one, a control plane that restarted while this was
/// waiting — and **a creation that is simply slower than the cap**, which is
/// the honest one and is why [`super::CREATION_WAIT`] says the cap is a
/// throttle past it. Past the cap it gives up and says so; the run is live,
/// the reconciler still has its fence, and the consequence is the overshoot
/// that used to happen every time.
async fn created(state: &AppState, session: &SessionId) {
    let until = tokio::time::Instant::now() + super::CREATION_WAIT;
    while tokio::time::Instant::now() < until {
        if state.fleet.workspace_created(session).await {
            return;
        }
        // A quarter of a second: the acknowledgement arrives when the work is
        // done rather than on a timer, so this is about how promptly the next
        // launch may start rather than about a reporting interval.
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    tracing::warn!(
        session = %session,
        "no worker acknowledgement that this workspace was made within {:?}; releasing the \
         launch permit, so the cap is a throttle for this launch rather than a bound",
        super::CREATION_WAIT
    );
}

/// The reason, as a sentence this feature will put its name to.
///
/// **A history row is `"Refused. "` and then this**, so whatever is here is
/// read as something Firetower said about somebody's work. What arrives is an
/// `ApiError` from the launch path, and those messages are written for
/// several different readers: somebody standing at the New page, a fleet
/// diagnosis, and — until this was found — a developer's note. The row read
/// *"Refused. no host is available to take this"*, lowercase and unfinished,
/// beside a line of this feature's own that read correctly.
///
/// Two rules, and they are deliberately mechanical rather than clever:
///
/// - **A missing reason is replaced, not printed.** The fallback is a closed
///   set keyed on the code — this feature's own words for each thing that can
///   refuse a launch — so an empty message can never reach a row as a
///   dangling full stop.
/// - **A reason that is there keeps its words and gains its punctuation.**
///   The sentences that arrive now are written for a person and several of
///   them are this feature's own (the disk floor's name the machine and its
///   size, which no closed set here could). Capitalising is deliberately not
///   done: half of them open with a machine's name, and `wren` is not `Wren`.
fn said(code: ErrorCode, message: &str) -> String {
    let message = message.trim();
    if message.is_empty() {
        return match code {
            ErrorCode::NoCapacity => "No machine was available to take it.",
            ErrorCode::HostUnreachable => "The machine it runs on was not responding.",
            ErrorCode::RepoNotConnected => "A repository it checks out is not connected.",
            ErrorCode::RepoAccessDenied => {
                "Firetower holds no authorization for a repository it checks out."
            }
            ErrorCode::Forbidden => "The account it runs as may no longer do this.",
            ErrorCode::InvalidRequest => "Something it was approved with is no longer valid.",
            _ => "It could not be started.",
        }
        .to_string();
    }
    match message.ends_with('.') || message.ends_with('!') || message.ends_with('?') {
        true => message.to_string(),
        false => format!("{message}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The row read "Refused. no host is available to take this".**
    ///
    /// Lowercase after a full stop, nothing at the end, and the words of a
    /// generic capacity error rather than anything this feature would say.
    /// Fixed where it was written as well as here; this is the guard that
    /// stops the next one arriving the same way.
    #[test]
    fn a_reason_is_a_finished_sentence() {
        // Punctuation is added; words are not touched.
        assert_eq!(
            said(ErrorCode::NoCapacity, "wren was low on disk"),
            "wren was low on disk."
        );
        assert_eq!(
            said(ErrorCode::NoCapacity, "wren was low on disk."),
            "wren was low on disk."
        );
        // **Not capitalised**, because half of these open with a machine's
        // name and `wren` is not `Wren`.
        assert!(said(ErrorCode::NoCapacity, "wren was low").starts_with('w'));
    }

    /// Nothing carried means this feature says it in its own words, rather
    /// than a row ending in a dangling full stop.
    #[test]
    fn a_missing_reason_is_replaced_rather_than_printed() {
        assert_eq!(
            said(ErrorCode::NoCapacity, "   "),
            "No machine was available to take it."
        );
        assert_eq!(
            said(ErrorCode::HostUnreachable, ""),
            "The machine it runs on was not responding."
        );
        assert_eq!(said(ErrorCode::Internal, ""), "It could not be started.");
    }
}

/// Why this run is starting — which decides one gate, and nothing else.
///
/// **Authorization and the clock are two questions.** Gate 0 re-reads the
/// schedule because a pause can land between the claim and the launch, and it
/// was written to require `active` whatever was starting — which broke *Run
/// now* on a paused schedule, the one way there is to try a schedule without
/// turning its clock back on. `claim_run` already made that distinction (it
/// takes `require_live: false` for a press) and this is the other half of it.
///
/// An enum rather than a `bool`, because a literal at a call site is exactly
/// how `inherit_settings` went wrong.
///
/// **No longer `Copy`, because one arm carries something.** A delivery brings
/// facts that exist nowhere else — the payload is never stored, so the only
/// copy of them is the one the receiver's request is holding — and they have
/// to travel with the launch rather than be looked up again.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Why {
    /// The clock reached an occurrence. The schedule has to still be on: a
    /// run claimed a moment before somebody pressed pause is not the one more
    /// run that starts anyway.
    Clock,
    /// Somebody pressed Run now, and is there. **Approval and the revision
    /// are still checked** — pressing a button is not approving, and an
    /// agent's proposal that nobody has read must not run because somebody
    /// pressed the wrong thing — but being switched off is not a refusal.
    ByHand,
    /// GitHub delivered a merged pull request and it claimed a run.
    ///
    /// **The same gate as the clock**, including being switched off: a
    /// trigger somebody turned off is not one more run that starts anyway,
    /// and `claim_delivery` already conditioned the claim on it. What this
    /// arm carries is the references the run is told about, which are the one
    /// thing a trigger adds to a schedule — see [`crate::schedules::facts`].
    Delivery(Arc<crate::schedules::facts::Facts>),
}

/// Why a launch did not happen.
struct Stopped {
    /// `refused` — nothing was started and nothing is broken — or `failed`.
    state: &'static str,
    detail: String,
    code: ErrorCode,
    /// Whether the schedule itself should stop. Only gate 1 sets this: a
    /// disabled owner is not a streak, it is a stop.
    and_stop: Option<ft_core::schedule::PausedReason>,
}

/// Re-authorize, then launch.
///
/// The gates are in this order, and nothing a worker could use leaves this
/// process until the last of them has passed: a failure is recorded and the
/// run ends there, having put no repository secret and no agent token into a
/// workspace.
///
/// **Which is not the same as "no credential is read", and the difference is
/// worth keeping straight.** Gate 2 asks the vault whether the owner still
/// holds git authorization for each remote, because the only honest way to
/// ask is to try to resolve it — so the gate itself reads, and it reads
/// before there is a session to attribute it to. `secret_access` records
/// every read against its owner and the reason given for it, which here
/// names the repository; no row in that log says "a session". What the gates
/// protect is what *reaches a machine*.
///
/// `pub(crate)` for the tests rather than for any caller: [`spawn`] is how the
/// sweep reaches this, and a test awaiting the spawned task would be racing it
/// rather than asserting on it.
pub(crate) async fn start(
    state: &AppState,
    schedule: &crate::db::ScheduleRow,
    run: &ScheduleRunId,
    why: Why,
) -> anyhow::Result<Option<SessionId>> {
    match gate(state, schedule, &why).await {
        Err(stopped) => {
            let settled = state
                .db
                .settle_run(
                    run,
                    stopped.state,
                    None,
                    Some(&format!("Refused. {}", said(stopped.code, &stopped.detail))),
                    None,
                    Some(&super::error_code(stopped.code)),
                    false,
                )
                .await?;
            if let Some(reason) = stopped.and_stop {
                // Not a streak — a stop. And it pauses so that re-enabling the
                // person does not silently re-arm six months of automation.
                state
                    .db
                    .pause_schedule(&schedule.id, super::reason_name(reason))
                    .await?;
            } else if settled {
                super::settle::after_terminal(state, &schedule.id).await?;
            }
            // Nothing was started, so there is no workspace to wait for.
            Ok(None)
        }
        Ok(spec) => {
            // **The one thing a trigger adds to a schedule.** The whole
            // approved `NewSession` is what runs (D21); what a delivery
            // contributes is a fixed labelled block of references in front of
            // the prompt a person approved, and nothing else. See
            // [`crate::schedules::facts`] for what is in it and what is
            // deliberately not.
            let spec = match &why {
                Why::Delivery(facts) => ft_core::NewSession {
                    prompt: Some(facts.before(spec.prompt.as_deref().unwrap_or_default())),
                    ..spec
                },
                Why::Clock | Why::ByHand => spec,
            };

            // **Minted here, not inside.** Written onto the run before the
            // launch is attempted, so a crash mid-launch leaves a claim that
            // can be reconciled instead of an orphan nothing can ask about.
            let session = SessionId::new();
            state.db.set_run_session(run, &session).await?;

            let launched = create_session_as(
                state.clone(),
                org_for(state, schedule, &why).await?,
                schedule.owner_id.clone(),
                whose(state, &schedule.owner_id).await,
                spec,
                Launch {
                    lineage: None,
                    id: Some(session.clone()),
                    // What was approved, rather than what the profile and the
                    // library say now. See `Launch::persona`.
                    persona: schedule
                        .pins
                        .get("persona")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    skill_versions: schedule
                        .pins
                        .get("skillVersionIds")
                        .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok()),
                    // **Nothing is inherited.** `carry_preferences` fills an
                    // unset control from whatever this person was last
                    // working with, so a schedule approved with an unset
                    // sandbox would start on a choice made in an unrelated
                    // session afterwards — for Codex, that includes no
                    // filesystem fence at all. An unset field falls to the
                    // agent's own default instead, which is fixed.
                    inherit_settings: false,
                },
            )
            .await;

            match launched {
                Ok(started) => {
                    let host = state
                        .db
                        .host_by_id(&started.host_id)
                        .await?
                        .map(|h| h.name)
                        .unwrap_or_default();
                    state.db.run_launched(run, &started.id, &host).await?;
                    // **The id of the workspace that is being made**, so the
                    // caller can hold its permit until the worker says it
                    // exists. `create_session_as` returning is not that: it
                    // has queued a frame.
                    Ok(Some(started.id))
                }
                Err(e) => {
                    // The whole of the mapping. `HostUnreachable` is a
                    // failure that says nothing about the schedule, so it
                    // joins the streak without counting toward the three;
                    // `NoCapacity` is a refusal, because nothing was started
                    // and nothing is broken.
                    let refusal = matches!(e.code, ErrorCode::NoCapacity);
                    let word = match refusal {
                        true => "refused",
                        false => "failed",
                    };
                    let settled = state
                        .db
                        .settle_run(
                            run,
                            word,
                            None,
                            Some(&format!(
                                "{}. {}",
                                match refusal {
                                    true => "Refused",
                                    false => "Failed",
                                },
                                said(e.code, &e.message)
                            )),
                            None,
                            Some(&super::error_code(e.code)),
                            false,
                        )
                        .await?;
                    if settled {
                        super::settle::after_terminal(state, &schedule.id).await?;
                    }
                    // The launch was refused or failed: no workspace is being
                    // made, so nothing holds the permit.
                    Ok(None)
                }
            }
        }
    }
}

/// The organisation a run's work happens in.
///
/// **The trigger path goes through [`org_of_schedule`] and the two cron call
/// sites do not, and that is the whole of this function.** Resolving the
/// *installation's* organisation rather than the owner's is wrong in a way
/// that works perfectly in a single-organisation test, and it is already
/// written up as owed work in `isolation::inventory`'s entry for
/// `schedules` — the table carries an `org_id` and nothing in the crate
/// filters on it.
///
/// Fixing the clock is not this ticket's: a launch that has been resolving
/// one organisation since the feature shipped is a change with its own
/// evidence to produce, and bundling it into the trigger wiring would mean a
/// bisect over the triggers pass answering for it. What this does is make
/// the seam exist — one helper, one call site each — so the fix is a
/// one-line change to the arms below rather than an argument about where it
/// should live.
async fn org_for(
    state: &AppState,
    schedule: &crate::db::ScheduleRow,
    why: &Why,
) -> anyhow::Result<crate::org::Org> {
    match why {
        Why::Delivery(_) => org_of_schedule(state, schedule).await,
        // Owed, and deliberately untouched. See above.
        Why::Clock | Why::ByHand => state.installation_org().await,
    }
}

/// The organisation one schedule belongs to.
///
/// From the row rather than from the installation, which is the distinction:
/// `schedules.org_id` is written once by the insert and is the owner's, and
/// an installation that holds two organisations has two answers where
/// `AppState::installation_org` has one.
///
/// A schedule whose organisation cannot be resolved is an error rather than
/// a fall back to the installation's. Falling back is what makes a
/// cross-organisation launch look like a working one.
pub async fn org_of_schedule(
    state: &AppState,
    schedule: &crate::db::ScheduleRow,
) -> anyhow::Result<crate::org::Org> {
    let org = state
        .db
        .org_of_schedule(&schedule.id)
        .await?
        .context("this schedule names no organisation that could be resolved")?;
    Ok(crate::org::Org::resolved(org))
}

/// The sentence a stalled schedule's run is refused with.
///
/// **The copy sheet's words for a delivery and this feature's own for a
/// clock.** `api::hooks::stalled_as` is the one mapping, reached from both
/// places the distinction is determined, so the delivery row and the run row
/// cannot say different things about one merge. A cron occurrence keeps the
/// sentence it has always had, because the two trigger strings are written
/// about a trigger and the destination is not renamed in pass one.
fn said_about(why: &Why, stalled: crate::db::Stalled, clock: impl Fn() -> String) -> String {
    match why {
        Why::Delivery(_) => crate::api::hooks::stalled_as(stalled).1.to_string(),
        Why::Clock | Why::ByHand => clock(),
    }
}

/// Every permission, read fresh.
async fn gate(
    state: &AppState,
    schedule: &crate::db::ScheduleRow,
    why: &Why,
) -> Result<ft_core::NewSession, Stopped> {
    // 0 · The schedule is still approved, still the revision that was
    // claimed — and, for a run the clock started, still on.
    //
    // The claim itself is conditioned on all three, which is where the race
    // is actually closed — an `INSERT … SELECT … WHERE` cannot be raced. This
    // is the second half of that: a pause can also land between the claim and
    // here, and a run that was claimed a moment before somebody pressed pause
    // should not be the one more run that starts anyway.
    //
    // **`active` only for the clock.** Requiring it of every launch broke
    // *Run now* on a paused schedule, which is the one way to try a schedule
    // without turning its clock back on — and `claim_run` had already been
    // written not to require it for a press. Two halves of one distinction,
    // which is [`Why`].
    //
    // `refused` rather than `failed`: nothing was started and nothing is
    // broken, and it is transparent to the pause rule — a schedule somebody
    // turned off must not also look like it was failing.
    match state.db.schedule(&schedule.id).await.ok().flatten() {
        Some(now)
            if now.approved_at.is_some()
                && now.revision == schedule.revision
                && (now.active || *why == Why::ByHand) => {}
        // **Which of the three, for a delivery.** `trg-run-superseded`'s own
        // note names this exact window — "an edit landed between the delivery
        // being claimed and the run starting" — so the distinction is
        // determined here as well as in the claim, and flattening it is what
        // leaves a person told they paused something an edit left waiting.
        //
        // A clock keeps its own sentence, because these two are written about
        // a trigger and the destination is not renamed in pass one: a cron
        // row saying "This trigger was edited" would be copy about a thing
        // that screen does not call a trigger.
        Some(now) if now.approved_at.is_none() || now.revision != schedule.revision => {
            let stalled = match now.approved_at.is_none() {
                true => crate::db::Stalled::NotApproved,
                false => crate::db::Stalled::Superseded,
            };
            return Err(Stopped {
                state: "refused",
                detail: said_about(why, stalled, || {
                    "The schedule changed before this run started, so it was not run on what \
                     nobody has approved."
                        .into()
                }),
                code: ErrorCode::InvalidRequest,
                and_stop: None,
            });
        }
        Some(_) => {
            return Err(Stopped {
                state: "refused",
                detail: said_about(why, crate::db::Stalled::SwitchedOff, || {
                    "The schedule was turned off before this run started.".into()
                }),
                code: ErrorCode::InvalidRequest,
                and_stop: None,
            })
        }
        None => {
            return Err(Stopped {
                state: "refused",
                detail: "The schedule was deleted before this run started.".into(),
                code: ErrorCode::NotFound,
                and_stop: None,
            })
        }
    }

    // 1 · The person still exists and is enabled.
    let owner = state
        .accounts
        .user_by_id(&UserId::from_stored(schedule.owner_id.clone()))
        .await
        .ok()
        .flatten();
    match owner {
        None => {
            return Err(Stopped {
                state: "refused",
                detail: "The account this schedule runs as no longer exists.".into(),
                code: ErrorCode::Forbidden,
                and_stop: Some(ft_core::schedule::PausedReason::OwnerDisabled),
            })
        }
        Some(who) if who.disabled => {
            return Err(Stopped {
                state: "refused",
                detail: "The account this schedule runs as is disabled.".into(),
                code: ErrorCode::Forbidden,
                and_stop: Some(ft_core::schedule::PausedReason::OwnerDisabled),
            })
        }
        Some(_) => {}
    }

    // 2 · Every repository is theirs. Not `Db::repo` — the predicate, every
    // launch, however long ago the schedule was approved.
    for repo in repos_in(&schedule.spec) {
        let theirs = state
            .db
            .repo_of(&schedule.owner_id, &RepoId::from_stored(repo.clone()))
            .await
            .ok()
            .flatten();
        let Some(theirs) = theirs else {
            return Err(Stopped {
                state: "failed",
                detail: "A repository this schedule checks out is no longer connected.".into(),
                code: ErrorCode::RepoNotConnected,
                and_stop: None,
            });
        };

        // **And the owner still has authority over the remote, not just over
        // the row.**
        //
        // Owning the local `repos` row says somebody connected it once. It
        // says nothing about whether their authorization on the git host is
        // still good — and `credential_for` answers `None` for "we hold
        // nothing for this person on this host", which the launch path treats
        // as "work off whatever credentials the worker already has". That is
        // deliberate and right for an interactive session: a local path, or a
        // host nobody authorized, on a machine whose ssh key opens it.
        //
        // For an unattended run it is the wrong default twice over. Disconnect
        // the owner's provider and the schedule keeps reaching private code —
        // under the *worker's* identity, which is shared by every session on
        // that machine, after the owner's own authorization is gone. Nothing
        // would say so, because falling back is not an error.
        //
        // So this path fails closed, and the question it asks first is **how
        // git will reach this remote**, because that decides whose identity
        // goes on the wire. `host_of` was standing in for that and is not it:
        // it answers `None` for `ssh://git@gitbox/acme.git` — a bare hostname
        // it cannot match a connection against — which waved a remote nobody
        // had authorized straight through, and `Some("github.com")` for
        // `git@github.com:acme/backend.git`, which is ssh and would never
        // present the https token that satisfied the check.
        //
        // See [`crate::providers::Transport`]. Three answers, three outcomes.
        match crate::providers::transport_of(&theirs.remote) {
            // A path on the machine. Nothing leaves it and nothing
            // authenticates, so there is no identity to get wrong.
            crate::providers::Transport::Local => {}

            // The owner's credential, now — and this is the transport that
            // actually carries it: git asks our helper, and the identity on
            // the wire is the one this gate chose.
            crate::providers::Transport::Web => {
                let org = org_for(state, schedule, why).await.map_err(|e| Stopped {
                    state: "failed",
                    detail: format!("Firetower could not tell which organisation this schedule belongs to: {e:#}"),
                    code: ErrorCode::Internal,
                    and_stop: None,
                })?;
                if crate::api::credential_for_repo(
                    state,
                    &org,
                    &theirs,
                    &schedule.owner_id,
                    &format!("checking authorization for {}", theirs.slug),
                )
                .await
                .is_none()
                {
                    return Err(Stopped {
                        state: "failed",
                        detail: format!(
                            "Firetower holds no git authorization for {} any more, and an \
                             unattended run is not given the machine's own. Reconnect the git \
                             host on the Repositories screen.",
                            theirs.slug
                        ),
                        code: ErrorCode::RepoAccessDenied,
                        and_stop: None,
                    });
                }
            }

            // **A transport that cannot carry the owner's identity at all.**
            // Over ssh the credential we hold is never presented: the
            // machine's key decides, and that key is shared by every session
            // on it and outlives the owner's own authorization. Holding a
            // token made the old check pass while changing nothing about what
            // went on the wire.
            //
            // Refused rather than downgraded. The remedy is a person
            // connecting the repository over https, and saying so is more use
            // than a run that works until somebody rotates a key nobody here
            // knows about.
            crate::providers::Transport::Machine(how) => {
                return Err(Stopped {
                    state: "failed",
                    detail: format!(
                        "{} is reached over {how}, which authenticates as the machine rather \
                         than as you — and an unattended run is not given the machine's \
                         identity. Connect it over https to run it on a schedule.",
                        theirs.slug
                    ),
                    code: ErrorCode::RepoAccessDenied,
                    and_stop: None,
                });
            }
        }
    }

    // 3 · The machine is theirs, at Writer.
    //
    // Left to `create_session_as`, which narrows candidates to
    // `hosts_for(owner, Writer)` and cannot be reached around — a machine
    // somebody was not given is "no host is available" there rather than a
    // refusal that confirms it exists. Asserting it again here would be a
    // second copy of one predicate, free to disagree with the first.

    // 4 · The subscription is spendable.
    //
    // **A missing pin is a refusal, not a skip.** These checks used to sit
    // behind "is there an account pinned", so a schedule approved while none
    // was connected skipped both of them — and `pin_agent_account`, a
    // `before insert` trigger, then selected whatever default had turned up
    // since. The schedule spent an account nothing had authorized, against a
    // limit nothing had read; and with no portable credential the launch
    // falls through to host-local authentication, which is the worker's
    // identity rather than the owner's.
    //
    // **Asked of the engine, not of a stored flag.** It read
    // `pins.accountNeeded`, which was written at creation from the *requested*
    // engine — so a schedule that asked for a plain shell with a Codex
    // profile stored `false`, and a stored `false` skipped both of the checks
    // below and left `pin_agent_account` to fill the column from whatever
    // default had turned up. Engines that authenticate nothing are the ones
    // nothing offers, so deriving this fails closed by construction.
    let account = schedule
        .pins
        .get("accountId")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let needs_account = crate::api::schedules::engine_of(&schedule.spec).needs_credential();
    if needs_account && account.is_none() {
        return Err(Stopped {
            state: "failed",
            detail: "This schedule does not say which subscription it spends, so it will not be \
                     left to pick one. Edit it to choose, and approve it again."
                .into(),
            code: ErrorCode::InvalidRequest,
            and_stop: None,
        });
    }
    if let Some(account) = &account {
        match state
            .db
            .account_spendable(&schedule.owner_id, account)
            .await
            .ok()
            .flatten()
        {
            None => {
                return Err(Stopped {
                    state: "failed",
                    detail: "The subscription this schedule was approved to spend is gone.".into(),
                    code: ErrorCode::InvalidRequest,
                    and_stop: None,
                })
            }
            Some((name, false)) => {
                return Err(Stopped {
                    state: "failed",
                    detail: format!("The {name} subscription is not connected."),
                    code: ErrorCode::InvalidRequest,
                    and_stop: None,
                })
            }
            Some((_, true)) => {}
        }

        // 5 · It is not at its usage limit. **Refused, not failed**, and no
        // strike: nothing was started and nothing was spent.
        if state
            .db
            .account_at_its_limit(account)
            .await
            .unwrap_or(false)
        {
            let name = state
                .db
                .account_spendable(&schedule.owner_id, account)
                .await
                .ok()
                .flatten()
                .map(|(n, _)| n)
                .unwrap_or_else(|| "that".into());
            return Err(Stopped {
                state: "refused",
                detail: format!("The {name} subscription was at its limit."),
                code: ErrorCode::NoCapacity,
                and_stop: None,
            });
        }
    }

    // 6 · The pins can still be **delivered**. Fail closed — never
    // substitute a default, which is the substitution pinning exists to
    // prevent.
    //
    // **Existence was the wrong question.** This asked whether every
    // `skill_versions` row was still there, and that row survives the skill
    // moving out of the owner's reach: the gate passed, `pin_versions`
    // matched nothing because its insert carries the visibility predicate,
    // and the run came up with one fewer skill — or with none at all, which
    // is how a safety skill disappeared from a run that then reported
    // success. Authorization and existence are one question here, asked of
    // one predicate.
    let versions: Vec<String> = schedule
        .pins
        .get("skillVersionIds")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    match state
        .skills
        .undeliverable(&schedule.owner_id, &versions)
        .await
    {
        Ok(gone) if !gone.is_empty() => {
            return Err(Stopped {
                state: "failed",
                detail: format!(
                    "{} of the skills this schedule was approved with can no longer be read — \
                     either the version is gone or it is no longer shared with you. Open the \
                     schedule, check what it would read now, and approve it again.",
                    gone.len()
                ),
                code: ErrorCode::InvalidRequest,
                and_stop: None,
            });
        }
        // **An error is a refusal too.** Not knowing whether the approved set
        // can be delivered is not the same as knowing it can, and the whole
        // point of this gate is that nothing silently reads less than what
        // was approved.
        Err(e) => {
            return Err(Stopped {
                state: "failed",
                detail: format!("Firetower could not check this schedule's skills: {e:#}"),
                code: ErrorCode::ActionFailed,
                and_stop: None,
            });
        }
        Ok(_) => {}
    }

    // **And the profile is still the one that was approved.**
    //
    // A writer of a shared profile — or an agent with Writer on it calling
    // `update_profile` — can change its instructions, its engine, its account
    // or whether it may delegate, after somebody approved a schedule that
    // uses it. The live profile used to be resolved at every launch, so later
    // runs executed the changed behaviour on the owner's credentials.
    //
    // The persona is carried from the pins, so changed *instructions* do not
    // reach a run at all. This catches the rest of it, and refuses rather
    // than running: the remedy is a person looking at what changed, which is
    // what re-approving is.
    if let Some(approved) = schedule
        .pins
        .get("profileFingerprint")
        .and_then(|v| v.as_str())
    {
        let id = schedule
            .pins
            .get("profile")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let live = state
            .roles
            .one(&schedule.owner_id, &id, crate::access::Level::Viewer)
            .await
            .ok()
            .flatten();
        let Some(live) = live else {
            return Err(Stopped {
                state: "failed",
                detail: "The agent profile this schedule was approved with is gone.".into(),
                code: ErrorCode::InvalidRequest,
                and_stop: None,
            });
        };
        // And the team it was approved with, read the same way. A team that
        // was edited since fails the comparison and the run is refused, which
        // is the whole of "editing a team pauses every schedule that pins it".
        let team = match schedule.pins.get("team").and_then(|v| v.as_str()) {
            Some(id) => state.agent_teams.unscoped(id).await.ok().flatten(),
            None => None,
        };
        if crate::api::schedules::profile_fingerprint(&live, team.as_ref()) != approved {
            return Err(Stopped {
                state: "failed",
                detail: format!(
                    "The “{}” profile has changed since this schedule was approved, so it will \
                     not run on it. Open the schedule, read what it would do now, and approve \
                     it again.",
                    live.name
                ),
                code: ErrorCode::InvalidRequest,
                and_stop: None,
            });
        }
    }

    // 7 · Only now: the repository's own secrets and the agent's token,
    // inside `create_session_as`. Every one is resolved fresh at its current
    // value, which is the point — a rotated secret takes effect without
    // re-approval — and this is the first point at which anything a worker
    // could use leaves this process. Gate 2 read a git credential to check
    // it; nothing was sent anywhere.
    spec_of(schedule).map_err(|detail| Stopped {
        state: "failed",
        detail,
        code: ErrorCode::InvalidRequest,
        and_stop: None,
    })
}

/// The approved spec, with everything the schedule pinned put back explicitly.
///
/// **`settings: {}` is not "the defaults".** `carry_preferences` fills any
/// unset control field from whatever that person was last working with, so an
/// absent field means "whatever they were doing at 5pm yesterday" — which
/// would change what the 9am unattended run does. All four are written in
/// explicitly or the pinning is a fiction.
pub fn spec_of(schedule: &crate::db::ScheduleRow) -> Result<ft_core::NewSession, String> {
    let mut spec = schedule.spec.clone();
    let obj = spec
        .as_object_mut()
        .ok_or_else(|| "this schedule's approved settings cannot be read".to_string())?;

    for field in ["settings", "skills", "accountId", "profile"] {
        if let Some(pinned) = schedule.pins.get(field) {
            obj.insert(field.to_string(), pinned.clone());
        }
    }

    // Neither is a control, and both are pinned rather than defaulted —
    // `Equal` is what a workspace takes when nobody says, and an unattended
    // run should yield to whoever is at their desk. From the values rather
    // than from their names, so a rename cannot leave this writing a word
    // nothing reads back.
    obj.insert(
        "size".into(),
        serde_json::to_value(ft_core::WorkspaceSize::Medium).unwrap_or_default(),
    );
    obj.insert(
        "share".into(),
        serde_json::to_value(ft_core::Share::Yields).unwrap_or_default(),
    );
    // **Never reused.** Each run starts a new workspace, so naming one here
    // would be the one thing this feature does not do.
    obj.remove("workspaceId");

    serde_json::from_value(spec).map_err(|e| format!("this schedule cannot be started: {e}"))
}

/// Which repositories a spec checks out.
pub fn repos_in(spec: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(one) = spec.get("repoId").and_then(|v| v.as_str()) {
        out.push(one.to_string());
    }
    if let Some(list) = spec.get("repos").and_then(|v| v.as_array()) {
        for asked in list {
            if let Some(id) = asked.get("repoId").and_then(|v| v.as_str()) {
                if !out.iter().any(|seen| seen == id) {
                    out.push(id.to_string());
                }
            }
        }
    }
    out
}

/// The owner in words, for the vault's log.
async fn whose(state: &AppState, owner: &str) -> String {
    state
        .accounts
        .user_by_id(&UserId::from_stored(owner.to_string()))
        .await
        .ok()
        .flatten()
        .map(|u| u.username)
        .unwrap_or_else(|| owner.to_string())
}

/// Start one now, by hand.
///
/// **Marked `manual`, and the clock is not moved.** The pause rule reads only
/// scheduled runs: you pressed this and you are there, so three manual presses
/// that each asked something must not pause a schedule that has never failed
/// on its own clock.
///
/// It also never times out waiting for an answer, for the same reason — see
/// `settle::pass`.
pub async fn run_now(
    state: &AppState,
    schedule: &crate::db::ScheduleRow,
) -> anyhow::Result<ScheduleRunId> {
    let id = ScheduleRunId::new();
    // `fire_at` is now rather than an occurrence, so it cannot collide with a
    // scheduled one — and the unique index still holds, because two presses in
    // the same microsecond are not a thing a person does.
    let claimed = state
        .db
        .claim_run(
            &id,
            &schedule.id,
            None,
            chrono::Utc::now(),
            schedule.revision,
            "manual",
            "claimed",
            None,
            // Not conditioned on the schedule being on: this is somebody
            // pressing a button, and pressing it on a paused schedule is the
            // ordinary way to try one without turning the clock back on.
            false,
        )
        .await?
        .ok_or_else(|| anyhow::anyhow!("a run is already claimed for this moment"))?;

    spawn(
        state.clone(),
        schedule.clone(),
        claimed.clone(),
        Why::ByHand,
    );
    Ok(claimed)
}

/// Whether a schedule has a run in flight, for a page that has to offer Stop
/// the run rather than Run now.
pub async fn live_run_of(
    state: &AppState,
    schedule: &ScheduleId,
) -> anyhow::Result<Option<SessionId>> {
    for run in state.db.live_runs().await? {
        if &run.schedule_id == schedule {
            if let Some(session) = run.session_id {
                return Ok(Some(session));
            }
        }
    }
    Ok(None)
}
