//! The clock, and what happens when it fires.
//!
//! An eighth `tokio::spawn` beside [`crate::reclaim::watch`]. A 60-second
//! sweep that asks "which are due?", not a timer per schedule and not a system
//! cron.
//!
//! **Why in-process.** A launch needs `AppState`, and `AppState` cannot be had
//! from outside this process: `fleet` is a map of live sockets and `vault`
//! holds the root key, with "one copy of that in memory is enough" written on
//! the field itself. `delegate.rs` already made and won this argument — the
//! fleet's connection loop "has no business starting sessions and nothing to
//! start them with", so the request is handed to something that has
//! `AppState`. A system cron has the same deficit and no channel, and it would
//! need a durable credential for a timer, which is the thing the threat model
//! refuses outright.
//!
//! **No queue.** It needs one row per occurrence, which is the part of a queue
//! that matters, and `unique (schedule_id, fire_at)` with
//! `ON CONFLICT DO NOTHING RETURNING id` *is* the lock. `SKIP LOCKED` buys
//! nothing with a single consumer: a locked row would be retried on the next
//! tick sixty seconds later, which is what the conflict already gives for
//! free.
//!
//! **Nothing is ever run late.** An occurrence whose fire time passed while
//! this process was not running is recorded `missed`, however recently it was
//! due. Taken knowing that the control plane is routinely replaced by its own
//! updater, which `updates::status::watch` calls the ordinary way it ends — so
//! this bites on ordinary upgrades, not only on outages. The defence is that
//! the alternative is work at a time nobody chose: losing a 09:00 run is
//! legible, and starting it at 09:03 on a control plane that is still settling
//! is a surprise. It is never silent — a missed occurrence is a history line
//! that says the control plane was not running.
//!
//! The boundary for "late" is **this process's start time**, captured once —
//! see [`watch`]. Taken literally, "never run an occurrence already in the
//! past" would have the sweep's own start-up settle destroy anything due
//! inside it.

use crate::AppState;
use chrono::{DateTime, Utc};
use ft_core::schedule::{Cadence, PausedReason, RunSource, TriggerKind};
use ft_core::{ScheduleId, ScheduleRunId, TriggerId};
use std::time::Duration;

pub mod cadence;
pub mod launch;
pub mod pause;
pub mod settle;

/// How often to look.
///
/// `reclaim.rs`'s own interval, deliberately: two sweeps, one number to learn
/// and one argument to read. Its comment already wrote the justification — a
/// tighter loop would be "a query per second against a table that changes a
/// few times an hour".
///
/// **This is punctuality, and it is not the number to change if a backlog ever
/// drains slowly.** That is [`AT_ONCE`]. Tightening this would ask the same
/// question twice as often without draining any faster per pass. And nothing
/// downstream can tell the difference: the row renders `HH:MM` and nothing
/// finer, so a run starting at 09:00:58 and one starting at 09:00:28 both read
/// 09:00. If a page ever shows seconds, or a relative string that ticks, that
/// changes and this is worth reopening.
const EVERY: Duration = Duration::from_secs(60);

/// Past this, a pass is reported at `WARN` rather than `INFO`.
///
/// Half of [`EVERY`], derived rather than written out, because the number it
/// is about is the interval and not thirty: a pass taking longer than half
/// the gap between passes has used up its headroom, and one reaching `EVERY`
/// has the next sweep starting as it ends. This is the warning that the
/// second case is coming, with a sweep's worth of notice.
///
/// The loop is one task awaiting each trigger in turn, so there is no slack
/// anywhere else to take it out of.
const SLOW: Duration = Duration::from_secs(EVERY.as_secs() / 2);

/// The target every pass reports itself on.
///
/// A target of its own rather than the module path, for the reason
/// `transport.rs` gives the worker's lines one: this is the handle somebody
/// filters on — `RUST_LOG=warn,scheduler=info` — and a module path moves when a
/// file does.
///
/// **The field names on that event are a contract.** Nothing in this process
/// collects metrics, so one structured event per pass is what stands in for
/// them, and `duration_ms`, `lock_ms`, `triggers`, `started` and `outcome`
/// are what a chart or an alert gets written against. Renaming one breaks
/// every chart drawn on it as silently as renaming a column would. See
/// [`report`] for what each of them means.
const REPORTED_ON: &str = "scheduler";

/// The most occurrences to start in one pass.
///
/// A cap rather than a batch size: a backlog is worked off over several
/// passes. A hundred schedules all due at 09:00 drain in five passes.
const AT_ONCE: i64 = 20;

/// How many scheduled launches may be cutting a worktree at once.
///
/// Three, and the argument for it is on `launch::permits`, which is where it
/// is applied: a pass does not know which machine anything will land on, so a
/// cap keyed on a machine was unreachable for every schedule that names none
/// — which is all of them, by design.
pub(crate) const AT_ONCE_PER_HOST: usize = 3;

/// How long a launch may hold its permit waiting for the workspace to appear
/// in the worker's own accounting.
///
/// **The permit is only a bound if it outlives the thing it bounds.** It was
/// released when `create_session_as` returned, and that function *queues*
/// `CreateWorkspace` — so three permits admitted three launches, each of
/// which freed its permit a few milliseconds later while the worker had not
/// yet cut a worktree. The reviewer put eight onto one machine that way.
///
/// So the permit is held until the worker says it has finished making the
/// workspace — `ToServer::WorkspaceCreated`, which is an acknowledgement and
/// not a reading. It waited on `Fleet::usage_of` first, and resource
/// accounting is a different fact: on Linux it answers before the checkout
/// starts, and on macOS it never answers at all.
///
/// Three minutes, which is a compromise in one direction only. It is longer
/// than an ordinary clone and container start and short enough that three
/// wedged workers do not park every permit for a whole sweep window. Past it
/// the permit is released and the launch is left alone: the run is still
/// live, the reconciler still has `ORPHAN_AFTER`, and the worst case is the
/// overshoot that used to be the only case.
///
/// **So past this, [`AT_ONCE_PER_HOST`] is a throttle and not a bound.** The
/// bound it gives is over creations that finish inside the wait, which is
/// what turned twenty worktrees against one disk reading into three; past the
/// wait the permit goes back whatever the worker is still doing.
///
/// And three minutes is not a generous allowance, on the worker's own
/// numbers: a single git transfer is given **thirty minutes** before it is
/// called stalled (`ft-worker/src/git.rs`, `transferring`), with one retry on
/// a transient failure. A first clone of a large repository is therefore
/// *expected* to outlast this, and when it does a fourth workspace starts
/// while three are still filling and the disk floor is read against a number
/// that is stale by the overrun.
///
/// Holding instead until every creation completes was considered and not
/// done: with three permits, three creations that never complete would stop
/// every scheduled launch in the process for as long as they lasted, which
/// trades a capacity overshoot for an outage. Ending the wait on anything
/// short of the acknowledgement was tried and is worse — see
/// [`launch::created`] for the two facts that look like evidence that a
/// creation stopped and are not.
pub(crate) const CREATION_WAIT: Duration = Duration::from_secs(180);

/// How long before the first pass.
///
/// Longer than `reclaim`'s own thirty seconds, and for a reason of its own: a
/// host that is coming back is noticed within `RETRY_CAP`, and a run started
/// before then fails as `HostUnreachable` — which joins the streak. A sweep
/// must not move a schedule toward pausing because the control plane had just
/// restarted.
const SETTLE_IN: Duration = Duration::from_secs(90);

/// How long a claim may sit before it is treated as abandoned.
///
/// It has to clear the slowest legitimate launch or the reconciler starts
/// adopting work that is merely slow. The worst honest case is
/// `RECONNECT_GRACE` at 30s, plus `check_readiness` at "a 30-second round trip
/// per host", plus `PROBE_TIMEOUT` at 30s for each repository whose trunk is
/// still unknown, plus the vault reads — a shade over two minutes for a
/// two-repository session.
///
/// Five is roughly double that and well under the shortest interval a schedule
/// may have, which [`cadence::MIN_INTERVAL`] fixes at fifteen minutes. Both
/// numbers want to move together if either moves.
///
/// Derived from how long a launch takes, not from how often the sweep looks:
/// the sweep interval only affects how soon an orphan is noticed after the
/// fence expires.
const ORPHAN_AFTER: chrono::TimeDelta = chrono::TimeDelta::minutes(5);

/// How long to wait for `describe()` before settling a run without a summary.
///
/// A hand-back spawns a short-lived agent on the host to write
/// `sessions.proposed_title`, which takes seconds and may land after the sweep
/// next looks. Rather than settle with an empty summary, a run is left one
/// more pass — and after this, settled with whatever git can see instead.
///
/// `pub(crate)` for one reader: a test that has to run a sweep from *past*
/// it, because what it is about is the decision taken when the wait is over.
pub(crate) const SUMMARY_GRACE: chrono::TimeDelta = chrono::TimeDelta::minutes(2);

/// For as long as the control plane runs.
pub async fn watch(state: AppState) {
    // **Captured before the delay, not after.** This is the boundary between
    // "due while we were not running" and "due since we started": an
    // occurrence due during the settle below still runs, because the process
    // was there for it. Reading the clock after the sleep would make the
    // start-up settle destroy ninety seconds of occurrences on every upgrade,
    // which is the one place the never-catch-up ruling needed interpreting
    // rather than implementing.
    let booted = Utc::now();
    tokio::time::sleep(SETTLE_IN).await;
    loop {
        // Nothing is said here. Every pass reports itself — see [`report`] —
        // with the count this used to print and the failure this used to warn
        // about, beside the duration neither of them carried.
        let _ = sweep(&state, booted).await;
        tokio::time::sleep(EVERY).await;
    }
}

/// What one pass did, counted as it goes.
///
/// A tally rather than a `Pass`, because [`settle::pass`] is called from the
/// middle of the same function and two different passes in one scope is a
/// stumble for nothing.
///
/// Filled in through a `&mut` rather than returned, so a pass that fails
/// half-way still reports what it had reached. Counts that only survive the
/// happy path are missing from exactly the sweeps worth looking at.
#[derive(Default)]
struct Tally {
    /// Whether this process took the scheduler lock at all.
    locked: bool,
    /// How long taking it took: a pool connection, then one
    /// `pg_try_advisory_lock`.
    waited: Duration,
    /// Due triggers this pass looked at, whatever it then decided about each.
    triggers: usize,
    /// Runs it started.
    started: usize,
}

/// One pass. Returns how many runs were started.
///
/// Three phases, in this order, because each wants the one before it to have
/// finished: a reconciled claim is one the overlap check no longer counts as
/// busy, and a settled run is one the next occurrence is no longer skipped
/// behind.
///
/// The clock starts here, outside everything — before the lock and before the
/// first phase — because what a reader of the event needs is the wall clock
/// against [`EVERY`], not the part of it this code finds interesting.
pub async fn sweep(state: &AppState, booted: DateTime<Utc>) -> anyhow::Result<usize> {
    swept(state, booted, std::time::Instant::now()).await
}

/// A pass that began at `began`.
///
/// `Instant::now()` everywhere but a test, which needs a pass that *started*
/// long enough ago to be a slow one without taking that long to run.
pub(crate) async fn swept(
    state: &AppState,
    booted: DateTime<Utc>,
    began: std::time::Instant,
) -> anyhow::Result<usize> {
    let mut tally = Tally::default();
    let outcome = phases(state, booted, &mut tally).await;
    // Before the `?` that the caller will apply, and on every path out of
    // `phases`. This is the whole point: an early return and a failure are
    // the two sweeps a duration must not be missing from.
    report(began.elapsed(), &tally, &outcome);
    outcome.map(|()| tally.started)
}

/// One event per pass, whatever the pass did.
///
/// The field names, which are the part that converts to a real metric later:
///
/// * `duration_ms` — the whole pass, wall clock, from before the advisory
///   lock to after it is released. The number to compare against [`EVERY`].
/// * `lock_ms` — how much of that went on taking the lock, which is mostly
///   waiting for one of the process's pool connections. A pass slow *here* is
///   a busy pool rather than a scheduler with too much to do, and the two
///   want different fixes.
/// * `triggers` — due triggers the pass looked at, capped by [`AT_ONCE`].
///   Zero when the pass was idle or failed before the due phase.
/// * `started` — runs it launched. What [`sweep`] returns.
/// * `outcome` — `ok`, `idle` when another control plane holds the lock, or
///   `error`.
/// * `error` — the failure, and empty unless `outcome` is `error`. Always
///   present, so a consumer never has to tell "no error" from "no field".
///
/// **Levels.** `WARN` when the pass failed or ran past [`SLOW`]; `INFO`
/// ordinarily; `DEBUG` when it was `idle` and nothing was wrong. The last of
/// those is not a detail: a standby control plane idles every sixty seconds
/// for as long as it runs, and at `INFO` that is **1,440 lines a day saying
/// "not me"** in the log this event exists to make readable. A standby that
/// is *slow* still warns, because that is the pool making it wait and is
/// worth hearing about.
fn report(took: Duration, tally: &Tally, ran: &anyhow::Result<()>) {
    let error = match ran {
        Ok(()) => String::new(),
        Err(e) => format!("{e:#}"),
    };
    let outcome = match (ran.is_ok(), tally.locked) {
        (false, _) => "error",
        // Reported rather than passed over: a standby control plane and a
        // scheduler that has stopped looking are the same shape in a log, and
        // this is what tells them apart.
        (true, false) => "idle",
        (true, true) => "ok",
    };

    // One field list used three times, written once so the three cannot drift:
    // the level and the sentence differ between them and the fields must not.
    macro_rules! say {
        ($level:ident, $said:literal) => {
            tracing::$level!(
                target: REPORTED_ON,
                duration_ms = took.as_millis() as u64,
                lock_ms = tally.waited.as_millis() as u64,
                triggers = tally.triggers,
                started = tally.started,
                outcome,
                error = error.as_str(),
                $said
            )
        };
    }

    match (ran.is_err(), took >= SLOW, tally.locked) {
        (true, _, _) => say!(warn, "a scheduler sweep failed"),
        (false, true, _) => say!(
            warn,
            "a scheduler sweep took longer than half the interval between sweeps"
        ),
        // Idle and unremarkable: another control plane has the scheduler and
        // this one did nothing. Still emitted — it is how a standby tells
        // itself apart from a scheduler that has stopped looking — but at a
        // level somebody opts into, because it is otherwise a line a minute
        // forever.
        (false, false, false) => say!(debug, "scheduler sweep"),
        (false, false, true) => say!(info, "scheduler sweep"),
    }
}

/// The pass itself, with [`swept`] holding the clock around it.
async fn phases(state: &AppState, booted: DateTime<Utc>, tally: &mut Tally) -> anyhow::Result<()> {
    // Not needed for correctness — the unique index stops a double launch and
    // every settle step is a compare-and-set. What it buys is that two control
    // planes degrade to one scheduler and one idle loop, which is a sentence
    // somebody can write down.
    //
    // Timed as well as awaited, and recorded *before* the `?`, so a pass that
    // could not take the lock still says how long it spent trying.
    let waiting = std::time::Instant::now();
    let taken = state.db.take_scheduler_lock().await;
    tally.waited = waiting.elapsed();
    let Some(lock) = taken? else {
        return Ok(());
    };
    tally.locked = true;

    let now = Utc::now();
    let outcome = async {
        // What the foreign key on `session_id` used to do. It is a copy now —
        // it has to be, because it is written before the session exists — so
        // a workspace `reclaim` purged out from under a kept run is forgotten
        // here rather than by a cascade.
        if let Ok(n) = state.db.forget_purged_workspaces().await {
            if n > 0 {
                tracing::debug!("{n} scheduled run(s) stopped holding a workspace");
            }
        }
        reconcile(state, now).await?;
        settle::pass(state, now).await?;
        // After `pass`, because `pass` is what settles a run and this is what
        // a settled run still owes — the agent's own summary, and the
        // teardown a clean one waits for. Both used to hold the *state* up;
        // neither does now. See [`settle::owed`].
        settle::owed(state, now).await?;
        due(state, now, booted, tally).await
    }
    .await;

    lock.release().await;
    outcome
}

/// Claims nobody is working on.
///
/// The run is claimed before the session exists and `create_session_as` is not
/// idempotent, so a crash between the two leaves an occurrence claimed with
/// nothing running — and no second process will ever re-claim it, because the
/// index says it is taken.
///
/// Two guards, one for each kind of stale claim. Within this process, the
/// launches in flight are skipped: one taking ninety seconds is not an orphan.
/// Across a restart that set is empty, so the fence is time.
///
/// What the id minted in the scheduler buys is the one question that separates
/// the windows: **does a session with this id exist?** `insert_session` is the
/// first thing in a launch that *commits a row*, so a claim naming no session
/// means nothing was recorded and no workspace was made.
///
/// **It does not mean no credential was read**, and the backend scope and an
/// earlier version of this comment both said it did. Choosing a host probes a
/// repository whose trunk is still unknown, and that probe is handed a git
/// credential — so a crash before `insert_session` can still have read one
/// out of the vault. The vault's own log is the record of that, which is why
/// every read names the session it was for. Nothing here changes; what
/// changes is the claim, because the next person to reason about this window
/// would otherwise build on a guarantee that does not exist.
///
/// A claim naming a session that exists is
/// either a session no worker ever heard of or a real agent nobody is
/// recording — and those two are *not* distinguishable here, because
/// `fleet.send` writes to a socket and nothing in the database records that it
/// arrived. Both are adopted, which is right for the second and harmless for
/// the first: it then sits at `Starting` until `max_runtime`, when the overrun
/// rule says so.
async fn reconcile(state: &AppState, now: DateTime<Utc>) -> anyhow::Result<()> {
    let in_flight = launch::in_flight().await;
    for run in state.db.live_runs_everywhere().await? {
        if run.state != "claimed" || in_flight.contains(run.id.as_str()) {
            continue;
        }
        if now - run.claimed_at < ORPHAN_AFTER {
            continue;
        }

        // **The run's own organisation**, for [`due`]'s reason and with a
        // sharper edge: `session_exists` and `session` are both filtered, so
        // on the installation's handle a tenant's live session reads as
        // absent and the reconciler settles a perfectly good run `lost`. See
        // `db::Db::live_runs_everywhere`.
        let state = &state.acting_in(&run.org);

        let started = match &run.session_id {
            Some(session) => state.db.session_exists(session).await?,
            None => false,
        };

        if let (true, Some(session)) = (started, run.session_id.as_ref()) {
            // Adopted, and the two cases that reach here are not
            // distinguishable: a session row no worker ever heard of, and a
            // real agent whose run row does not know about it. Adopting is
            // right for the second and harmless for the first — within one
            // sweep the run is `running` with the right session, and nothing
            // was lost but a minute of the history being wrong.
            //
            // The honest cost of not telling them apart: a ghost then sits at
            // `Starting` until `max_runtime`, when the overrun rule says so.
            // That composition is the backstop, and it is why the overrun
            // deadline earns its place even though it never stops anything.
            let host = match state.db.session(session).await? {
                Some(s) => state
                    .db
                    .host_by_id(&s.host_id)
                    .await?
                    .map(|h| h.name)
                    .unwrap_or_default(),
                None => String::new(),
            };
            let _ = state.db.run_launched(&run.id, session, &host).await;
            continue;
        }

        // A sentence rather than a state. `lost` on its own is a word that
        // invites a support ticket. It says nothing was *started*, which is
        // true, and does not claim nothing was read — see above.
        let settled = state
            .db
            .settle_run(
                &run.id,
                "lost",
                None,
                Some("Did not start. The control plane restarted while this run was starting."),
                None,
                None,
                false,
            )
            .await?;
        if settled {
            // **Never retried.** Nothing is ever run late, so this needs no
            // judgement — the catch-up decision removed the only hard question
            // the reconciler would have had.
            tracing::info!(run = %run.id, "a claim from before a restart was recorded lost");
            settle::after_terminal(state, &run.schedule_id).await?;
        }
    }
    Ok(())
}

/// The due phase: one occurrence per trigger that wants one.
///
/// **Every step below this line happens in the schedule's own organisation**,
/// and the two paragraphs that follow are the whole of why.
///
/// The list is the deployment's: [`crate::db::Db::schedules_due`] is
/// unguarded and has to be, because a clock narrowed to one organisation
/// stops every other organisation's schedules firing. What came out of it was
/// a trigger and nothing saying whose it was, so the next line read the
/// schedule back through `state.db` — the **installation's** handle —
/// `org_isolation` answered a tenant's row with nothing, and the trigger was
/// skipped *before* `set_next_fire_at`, so the clock did not even move. No
/// cloud customer's schedule had ever fired.
///
/// **The repair is not `installation_org()`.** Resolving it that way makes
/// the read succeed and files the tenant's session, its workspace and every
/// write the launched agent makes in **our** organisation — the defect family
/// that produced `03773a04`, `8ce929c7` and `2dace56a`, and a schedule that
/// fires into the wrong organisation is worse than one that never fires. The
/// organisation comes off the schedule's own row, through
/// [`crate::org::of_schedule_row`], and `AppState::acting_in` carries it
/// through the read, the claim, the launch and everything the launch starts.
async fn due(
    state: &AppState,
    now: DateTime<Utc>,
    booted: DateTime<Utc>,
    tally: &mut Tally,
) -> anyhow::Result<()> {
    let wanted = state.db.schedules_due(now, AT_ONCE).await?;
    if wanted.is_empty() {
        return Ok(());
    }

    for trigger in wanted {
        // Counted on the way in, ahead of every `continue` below, because what
        // this number is for is how much work the pass had — not how much of
        // it came to a run.
        tally.triggers += 1;

        // **Whose schedule this is, before anything is read or written about
        // it.** Shadowed rather than given a second name on purpose: every
        // `state.` below is this one, so there is no line where the wrong
        // handle is still in scope and could be reached for by habit. This is
        // `delegate::acting_for`'s shape, with the organisation coming off the
        // row the sweep already read instead of off the socket a frame
        // arrived on.
        let state = &state.acting_in(&trigger.org);

        let Some(schedule) = state.db.schedule(&trigger.schedule_id).await? else {
            continue;
        };
        let Some(clock) = clock_of(&trigger.config) else {
            // A trigger this build cannot read is left alone rather than
            // nulled: a kind added by a later build must not be quietly
            // disarmed by an older one that happens to run next.
            tracing::warn!(trigger = %trigger.trigger_id, "a trigger this build cannot read");
            continue;
        };

        let Some(was_due) = trigger.due_at else {
            continue;
        };

        // Every occurrence between where the clock stood and now, and where it
        // lands next. `capped` means the gap was longer than the cap and one
        // row names the period instead of one row per occurrence.
        let (passed, next, capped) = clock.between(was_due - chrono::TimeDelta::seconds(1), now);
        state.db.set_next_fire_at(&trigger.trigger_id, next).await?;

        // **Somebody has to be paying for this organisation.**
        //
        // The third door onto one gate. `auth::require` holds the browser and
        // `delegate::acting_for` holds a session's agent; the clock had
        // nothing, so an organisation whose subscription lapsed went on
        // spending compute nobody was paying for — and the customer could not
        // turn it off, because no schedule route was reachable from behind
        // the paywall either. Gating the proposal and not the tick was the
        // incoherent half, and it only became reachable at all once the
        // organisation above was resolved, which is why both halves are one
        // change.
        //
        // **After `set_next_fire_at` and not before, which is the whole of
        // the ordering argument.** A trigger left standing at a due time is
        // one the sweep re-examines every pass for ever, and [`AT_ONCE`] is
        // twenty — so twenty lapsed triggers would fill the due list and
        // starve every paying organisation's schedules. The clock moves
        // first; the occurrence is then refused rather than lost.
        //
        // **Self-hosters reach none of it.** `Paywall::default` is
        // `nothing_is_sold`, which answers `Allowed` before it reads a
        // column — no query, no network, nothing in the log. The
        // installation's own organisation is exempt inside `admits` on top of
        // that.
        match state.paywall.admits(&trigger.org).await {
            Ok(crate::billing::paywall::Admission::Allowed) => {}
            Ok(crate::billing::paywall::Admission::Unpaid) => {
                tracing::debug!(
                    organization = %trigger.org,
                    schedule = %trigger.schedule_id,
                    "refused: this organisation has no subscription"
                );
                // Recorded rather than silently omitted, for the reason the
                // overlap skip below is: the history has to say a run was due
                // and why it did not happen. `refused` is transparent to the
                // pause rule (`pause::does`), so a shut gate never moves a
                // schedule toward pausing and everything resumes on the pass
                // after somebody subscribes.
                let taken = state
                    .db
                    .claim_run(
                        &ScheduleRunId::new(),
                        &trigger.schedule_id,
                        Some(&trigger.trigger_id),
                        was_due,
                        trigger.revision,
                        source_of(&trigger.kind),
                        "refused",
                        Some(crate::billing::paywall::copy::NO_SCHEDULE_WHILE_UNPAID),
                        false,
                    )
                    .await?;
                if taken.is_some() {
                    settle::after_terminal(state, &trigger.schedule_id).await?;
                }
                continue;
            }
            // **Not a payment refusal**, which is the line `auth::require`
            // and `delegate::acting_for` both draw at this seam: this is our
            // own database failing, and recording "you have not paid" because
            // a disk filled up sends a customer to a payment page to fix a
            // server fault.
            //
            // Logged and stepped over rather than `?`, which would end the
            // pass: one organisation this process cannot ask about must not
            // stop every other organisation's schedules firing. The
            // occurrence is lost, loudly, which is what happens to any
            // occurrence a pass could not process.
            Err(e) => {
                tracing::error!(
                    organization = %trigger.org,
                    schedule = %trigger.schedule_id,
                    "could not check whether this organisation is subscribed: {e:#}"
                );
                continue;
            }
        }

        if capped {
            // One row, naming the period. A fifteen-minute schedule left alone
            // for a year is thirty-five thousand occurrences, and thirty-five
            // thousand history lines say nothing a single one does not.
            let first = passed.first().copied().unwrap_or(was_due);
            let last = passed.last().copied().unwrap_or(now);
            let _ = state
                .db
                .claim_run(
                    &ScheduleRunId::new(),
                    &trigger.schedule_id,
                    Some(&trigger.trigger_id),
                    first,
                    trigger.revision,
                    source_of(&trigger.kind),
                    "missed",
                    Some(&format!(
                        "Missed. Firetower was not running between {} and {}, so {} runs did not \
                         happen. A missed run is never made up.",
                        first.format("%-d %B %H:%M"),
                        last.format("%-d %B %H:%M"),
                        passed.len(),
                    )),
                    false,
                )
                .await?;
            continue;
        }

        // Oldest first, so the one that actually runs is the newest.
        let mut occurrences = passed;
        occurrences.sort();
        let youngest = occurrences.pop();

        // Everything before the newest is behind the clock by more than one
        // interval, and nothing is ever run late.
        for missed in &occurrences {
            record_missed(state, &trigger, *missed, booted).await?;
        }

        let Some(fire_at) = youngest else {
            continue;
        };

        // **Due while the control plane was not running.** The boundary is the
        // process's start time, captured once at boot — not "in the past",
        // which would make the sweep's own settle destroy runs.
        if fire_at < booted {
            record_missed(state, &trigger, fire_at, booted).await?;
            continue;
        }

        // A run still launching or working blocks the next occurrence; one
        // parked at a question does not. Claimed and recorded rather than
        // silently omitted, so the history says a run was due and why it did
        // not happen.
        if trigger.busy {
            let _ = state
                .db
                .claim_run(
                    &ScheduleRunId::new(),
                    &trigger.schedule_id,
                    Some(&trigger.trigger_id),
                    fire_at,
                    trigger.revision,
                    source_of(&trigger.kind),
                    "skipped",
                    Some("Skipped. The previous run was still going."),
                    false,
                )
                .await?;
            settle::after_terminal(state, &trigger.schedule_id).await?;
            continue;
        }

        let Some(claim) = state
            .db
            .claim_run(
                &ScheduleRunId::new(),
                &trigger.schedule_id,
                Some(&trigger.trigger_id),
                fire_at,
                trigger.revision,
                source_of(&trigger.kind),
                "claimed",
                None,
                true,
            )
            .await?
        else {
            // Somebody else has this occurrence, which is fine and is not
            // worth counting — `reclaim::sweep`'s words for the same case.
            continue;
        };

        // Bounded inside the launch rather than here — a pass does not know
        // which machine anything will land on, and that is what made the
        // per-host cap unreachable for an ordinary schedule. See
        // `launch::permits`.
        launch::spawn(state.clone(), schedule, claim, launch::Why::Clock);
        tally.started += 1;
    }

    Ok(())
}

/// Record an occurrence that will never be run.
async fn record_missed(
    state: &AppState,
    trigger: &crate::db::DueTrigger,
    fire_at: DateTime<Utc>,
    _booted: DateTime<Utc>,
) -> anyhow::Result<()> {
    let taken = state
        .db
        .claim_run(
            &ScheduleRunId::new(),
            &trigger.schedule_id,
            Some(&trigger.trigger_id),
            fire_at,
            trigger.revision,
            source_of(&trigger.kind),
            "missed",
            Some(&format!(
                "Missed. Firetower was not running at {}. A missed run is never made up.",
                fire_at.format("%H:%M")
            )),
            false,
        )
        .await?;
    if taken.is_some() {
        // `missed` is transparent to the pause rule, so this can never move a
        // schedule toward pausing — but the streak is recomputed anyway,
        // because the rule is "after every run that reaches a terminal state"
        // and carving out exceptions is how a rule acquires a second one.
        settle::after_terminal(state, &trigger.schedule_id).await?;
    }
    Ok(())
}

/// Which trigger kind fired a run, for the history.
///
/// Copied at claim time rather than joined through `trigger_id`, which is
/// `on delete set null` — a deleted trigger would otherwise make a historical
/// scheduled run look hand-started, and the pause rule reads this column.
fn source_of(kind: &str) -> &'static str {
    match kind {
        "cron" => "cron",
        // A kind this build does not know still has to be recorded as *not*
        // manual, because the alternative is laundering it past the pause
        // rule.
        _ => "trigger",
    }
}

/// The clock a trigger's stored config describes.
pub fn clock_of(config: &serde_json::Value) -> Option<cadence::Clock> {
    let cadence: Cadence = serde_json::from_value(config.get("cadence")?.clone()).ok()?;
    let tz = config.get("tz")?.as_str()?;
    cadence::Clock::of(&cadence, tz).ok()
}

/// What a trigger's config holds, for one cadence in one zone.
///
/// The cadence is stored beside the expression it compiles to rather than
/// derived back out of it: reversing a cron expression into "every weekday at
/// 08:30" is guesswork, and it gets it wrong for exactly the expressions
/// somebody wrote by hand.
pub fn trigger_config(
    cadence: &Cadence,
    timezone: &str,
    clock: &cadence::Clock,
) -> serde_json::Value {
    serde_json::json!({
        "cadence": cadence,
        "tz": timezone,
        "expr": clock.expr(),
    })
}

/// The one kind there is.
pub fn kind_name(kind: TriggerKind) -> &'static str {
    match kind {
        TriggerKind::Cron => "cron",
    }
}

/// An `ErrorCode` as the column stores it.
///
/// The variant name verbatim, which is what the enum serializes to and what
/// `pause::does` matches against. Through serde rather than a second `match`,
/// so a renamed variant cannot leave the two disagreeing.
pub fn error_code(code: crate::api::ErrorCode) -> String {
    serde_json::to_value(code)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "Internal".to_string())
}

/// How a run was started, for a client.
pub fn run_source(stored: &str) -> RunSource {
    match stored {
        "manual" => RunSource::Manual,
        _ => RunSource::Cron,
    }
}

/// Which rule a stored `paused_reason` names.
pub fn paused_reason(stored: Option<&str>) -> Option<PausedReason> {
    match stored? {
        "three_failures" => Some(PausedReason::ThreeFailures),
        "five_runs" => Some(PausedReason::FiveRuns),
        "overran" => Some(PausedReason::Overran),
        "owner_disabled" => Some(PausedReason::OwnerDisabled),
        // A value a later build wrote. Reading it as "a person paused this"
        // would be wrong, and reading it as any particular rule would be a
        // guess, so it is dropped — the page then says the plainest true
        // thing, which is that it is off.
        _ => None,
    }
}

/// What a `PausedReason` is stored as.
pub fn reason_name(reason: PausedReason) -> &'static str {
    match reason {
        PausedReason::ThreeFailures => "three_failures",
        PausedReason::FiveRuns => "five_runs",
        PausedReason::Overran => "overran",
        PausedReason::OwnerDisabled => "owner_disabled",
    }
}

/// The trigger a schedule's row has, as a client reads it.
pub fn trigger_of(row: &crate::db::TriggerRow, active: bool) -> Option<ft_core::schedule::Trigger> {
    let cadence: Cadence = serde_json::from_value(row.config.get("cadence")?.clone()).ok()?;
    let timezone = row.config.get("tz")?.as_str()?.to_string();
    let clock = cadence::Clock::of(&cadence, &timezone).ok()?;
    Some(ft_core::schedule::Trigger {
        id: TriggerId::from_stored(row.id.as_str()),
        kind: TriggerKind::Cron,
        cadence,
        timezone,
        enabled: row.enabled,
        expr: clock.expr().to_string(),
        reads: clock.reads(),
        // **Empty while it is off.** A schedule that is not running has no
        // next run to name, and three future times beside the word Stopped
        // would be three promises nothing is going to keep.
        next_fires: match active && row.enabled {
            true => clock.next_fires(Utc::now(), 3),
            false => Vec::new(),
        },
        next_fire_at: row.next_fire_at,
    })
}

/// Where to point somebody at a schedule.
pub fn schedule_url(state: &AppState, id: &ScheduleId) -> Option<String> {
    let base = state.public_url.trim_end_matches('/');
    (!base.is_empty()).then(|| format!("{base}/schedules/{id}"))
}

/// **What this process logged, for a test to read back.**
///
/// The scheduler reports every pass through `tracing` and nothing else —
/// there is no metrics system in this binary — so collecting the events is
/// the only way to assert that a slow pass warns, or that the duration and
/// the counts are on the event at all.
///
/// Thread-scoped through `set_default` rather than installed globally, which
/// is both correct and necessary: a `#[tokio::test]` polls its future on the
/// thread that called it, and a global subscriber can only be set once per
/// process while this suite has thousands of tests.
///
/// Here rather than beside the tests that use it, because it is used from
/// two places: the unit tests below and the end-to-end sweeps in
/// `api::execution_tests`.
#[cfg(test)]
pub(crate) mod testing {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::layer::SubscriberExt;

    /// One event, flattened to the parts a test asks about.
    #[derive(Clone, Debug)]
    pub(crate) struct Line {
        pub(crate) level: tracing::Level,
        pub(crate) target: String,
        pub(crate) message: String,
        pub(crate) fields: HashMap<String, String>,
    }

    #[derive(Clone, Default)]
    pub(crate) struct Logged(Arc<Mutex<Vec<Line>>>);

    impl Logged {
        /// Every event emitted while `during` runs, beside what it returned.
        pub(crate) async fn around<F: std::future::Future>(during: F) -> (F::Output, Vec<Line>) {
            let said = Logged::default();
            let collected = said.clone();
            let out = {
                let _held =
                    tracing::subscriber::set_default(tracing_subscriber::registry().with(said));
                during.await
            };
            let lines = collected.0.lock().unwrap().clone();
            (out, lines)
        }

        /// The same, for something that is not a future.
        pub(crate) fn around_sync(during: impl FnOnce()) -> Vec<Line> {
            let said = Logged::default();
            let collected = said.clone();
            tracing::subscriber::with_default(tracing_subscriber::registry().with(said), during);
            let lines = collected.0.lock().unwrap().clone();
            lines
        }
    }

    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Logged {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            let mut message = String::new();
            let mut fields = HashMap::new();
            event.record(&mut Fields {
                message: &mut message,
                fields: &mut fields,
            });
            self.0.lock().unwrap().push(Line {
                level: *event.metadata().level(),
                target: event.metadata().target().to_string(),
                message,
                fields,
            });
        }
    }

    /// An event's fields as strings.
    struct Fields<'a> {
        message: &'a mut String,
        fields: &'a mut HashMap<String, String>,
    }

    impl tracing::field::Visit for Fields<'_> {
        /// Everything arrives here: the typed `record_*` methods all default
        /// to this one, so a single implementation reads a field whatever its
        /// type.
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            let shown = format!("{value:?}");
            // `Debug` for `str` quotes, and a test comparing against `"ok"`
            // with the quotes still on is a test that reads wrong.
            let shown = shown
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .unwrap_or(shown.as_str())
                .to_string();
            match field.name() {
                "message" => *self.message = shown,
                name => {
                    self.fields.insert(name.to_string(), shown);
                }
            }
        }
    }

    /// The one event a pass reports itself with.
    ///
    /// Asserting there is exactly one is half the point: the contract is one
    /// event per sweep, and two would double every count drawn from it.
    pub(crate) fn sweep_event(said: &[Line]) -> &Line {
        let mut found = said.iter().filter(|l| l.target == super::REPORTED_ON);
        let one = found.next().expect("every pass reports itself");
        assert!(found.next().is_none(), "one event per pass, not two");
        one
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{sweep_event, Logged};
    use super::{report, Tally, EVERY, SLOW};
    use std::time::Duration;

    /// **The threshold is half the interval, and that is asserted rather than
    /// assumed.**
    ///
    /// The two sweep tests in `api::execution_tests` bracket `SLOW` from
    /// outside — one pass under it, one at thirty-one seconds over — which
    /// pins it to a range and not to a number. Nothing there fails if
    /// somebody changes [`EVERY`] or the divisor, and the whole point of
    /// deriving one from the other is that they move together.
    #[test]
    fn the_warning_threshold_is_half_the_interval_between_sweeps() {
        assert_eq!(
            SLOW * 2,
            EVERY,
            "the threshold is half the interval, derived and not written out"
        );
        assert_eq!(SLOW, Duration::from_secs(30), "half of sixty");
        assert_eq!(
            EVERY,
            Duration::from_secs(60),
            "and the interval itself is unchanged by this ticket"
        );
    }

    /// **A pass that failed is a warning, and the event says what failed.**
    ///
    /// Driven through `report` directly rather than by breaking a real
    /// database. Forcing a genuine failure means reaching into the pool, and
    /// the pool's surface belongs to another ticket in this slice — a test
    /// that reached for it would compile on one branch and not the other.
    /// What has to be true here is about the event, and the event is this
    /// function's whole output. That `report` is reached at all on a failing
    /// pass is structural: `swept` calls it before the caller's `?`, and
    /// `a_pass_that_could_not_take_the_lock_still_reports_itself` covers the
    /// other early exit end to end.
    #[test]
    fn a_pass_that_failed_is_a_warning_naming_the_failure() {
        let tally = Tally {
            locked: true,
            waited: Duration::from_millis(7),
            triggers: 3,
            started: 1,
        };
        let said = Logged::around_sync(|| {
            report(
                Duration::from_millis(120),
                &tally,
                &Err(anyhow::anyhow!("the database went away")),
            )
        });

        let line = sweep_event(&said);
        assert_eq!(line.level, tracing::Level::WARN, "{line:?}");
        assert_eq!(line.fields["outcome"], "error");
        assert!(
            line.fields["error"].contains("the database went away"),
            "it carries the failure rather than only the fact of one: {line:?}"
        );
        // And the counts it had reached survive the failure, which is the
        // reason `Tally` is filled through a `&mut` instead of returned.
        assert_eq!(line.fields["duration_ms"], "120");
        assert_eq!(line.fields["lock_ms"], "7");
        assert_eq!(line.fields["triggers"], "3");
        assert_eq!(line.fields["started"], "1");
    }

    /// **A failure outranks the clock.** A pass that failed quickly is still
    /// a warning, and one that failed slowly says it failed rather than that
    /// it was slow.
    #[test]
    fn a_quick_failure_is_still_a_warning() {
        let said = Logged::around_sync(|| {
            report(
                Duration::from_millis(1),
                &Tally::default(),
                &Err(anyhow::anyhow!("gone")),
            )
        });
        assert_eq!(sweep_event(&said).level, tracing::Level::WARN);
    }
}
