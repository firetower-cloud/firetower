//! The receiver: one route, and the whole of the trust boundary.
//!
//! Everything on the internet can post here. Nothing that does is signed in,
//! nothing carries a session, and the organisation the work happens in is read
//! off a row addressed by a path segment the caller chose. That is three of
//! the four things every other handler in this crate has, absent — so the
//! order the steps happen in below is the design rather than an
//! implementation detail.
//!
//! ## The one fact everything turns on
//!
//! **GitHub's HMAC covers the request body and nothing else.** Not
//! `X-GitHub-Event`, not `X-GitHub-Delivery`, not the delivery time, not any
//! routing header. [`crate::schedules::github`] is where that is implemented
//! and argued; what it means here is that the event kind, the idempotency key
//! and the freshness bound all come from inside the verified body, and that
//! taking any of them from a header is a defect which reads as working code.
//! Each of the three was measured against a running stack rather than
//! reasoned about.
//!
//! ## Why this file is under `src/api/` when it is not part of the API
//!
//! It is deliberately **not** in [`crate::api::router`], so it is absent from
//! `api/openapi.json` and neither generated client gains an operation for it.
//! Nothing calls this route but GitHub. It is mounted by `lib.rs::hooks`,
//! merged beside `operational` and therefore outside `auth::require` without
//! the five-path allowlist in that function being touched — and above all
//! without that exact-path allowlist becoming a prefix match.
//!
//! The file lives here anyway for one reason: the ratchet at
//! `isolation/resolution.rs` scans `src/api.rs` and `src/api/**`, and this
//! handler has to be scanned by it. Filing it somewhere the scan cannot reach
//! would dodge the ratchet by file layout, which is the same evasion as
//! editing the test and quieter.
//!
//! ## Two refusals that must stay indistinguishable
//!
//! The hook lookup precedes verification and has to, because the secret
//! needed to verify is filed against the row being looked up. That makes this
//! route an enumeration oracle unless the refusals are one refusal, so
//! [`refused`] is the only way any of them is produced and every one of them
//! comes back byte for byte the same: an unexpected `Content-Encoding`, an
//! unknown hook id, a hook whose organisation cannot be resolved, a
//! registration with no secret, a missing signature, a malformed one, a
//! signature valid for a different hook's secret, a body that is not JSON,
//! and a payload describing a repository this hook does not watch.
//!
//! **Only the first eight of those are what the oracle argument is about.**
//! The last one is reachable only *after* a signature has verified, so
//! whoever reaches it already holds the secret and can learn nothing from the
//! answer. It is refused rather than accepted for a different reason: nothing
//! is recorded about it either — there is no truthful `detail` for it that is
//! not payload — so a 2xx would make it the one case invisible on both sides
//! of the wire.
//!
//! **And constant-time comparison of the HMAC does not make this route
//! timing-safe.** A database read and a vault read for a hook id that exists
//! take longer than for one that does not, and no comparison at the end
//! equalises that. The security of this route rests on the secret, never on a
//! hook id being hard to guess. Nothing here logs the secret, and nothing
//! logs the hook id — in a span, an error or a metric label.

use std::sync::Arc;

use axum::{
    body::Bytes,
    extract::{FromRef, Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};

use crate::{
    db::{self, Admitted},
    schedules::github::{self, Delivered, Merged, Watching},
    AppState,
};

/// Where GitHub posts, with the registration's own id in the path.
///
/// **Firetower's id for the hook, not the host's.** An address GitHub posts
/// to has to be unguessable, and a host's own small integer is neither
/// unguessable nor ours — `schedule_trigger_hooks.id` is the column, and that
/// table's comment says so in its own words.
pub const PATH: &str = "/hooks/github/{hook}";

/// The most a delivery may be.
///
/// Tighter than the app-wide `BIGGEST_BODY`, which is 128 MiB because an
/// attachment travels as base64 inside a request body. Inheriting that on the
/// one route anybody on the internet can post to would be five times GitHub's
/// own 25 MB ceiling for no reason: a `pull_request` payload is a few
/// kilobytes, and the largest shape GitHub sends — a `push` with its commit
/// list already truncated at twenty — is a few hundred.
///
/// **The route-local layer wins over the outer one**, and that is read out of
/// the pinned axum source rather than assumed. `DefaultBodyLimitService::call`
/// is `req.extensions_mut().insert(self.kind)` — axum-core 0.5.6,
/// `extract/default_body_limit.rs:183` — and `Extensions::insert` replaces any
/// value already there. The outer layer runs first and the inner one runs
/// closer to the handler, so the inner value is the one an extractor reads.
///
/// **What this does not do**, stated because it is easy to believe it does.
/// It bounds the bytes a supported extractor will collect. It does not reject
/// before any bytes arrive, and it does not bound a slow upload. With no rate
/// limiter in front of this route, a trickled body and a flood of
/// genuine-looking requests are both unmitigated in pass one. That is
/// acceptable only because pass one is for dogfooding on Firetower itself,
/// and it is the first thing to fix if that stops being true.
pub const BIGGEST_DELIVERY: usize = 1024 * 1024;

/// What a claimed delivery is handed to.
///
/// **A seam rather than a call, and it stays one now that it is filled.**
/// `lib.rs` hands over [`launches_the_run`]; a test hands over something that
/// starts nothing, or something that fails, so that what this file asserts
/// about is the claim and the delivery row rather than a machine. What it
/// carries is everything a launch cannot get for itself — the payload is
/// never stored, so the facts below exist only inside this request.
///
/// **It must return when the work is handed off, not when it is done.**
/// GitHub's timeout is ten seconds and it never retries, so a delivery that
/// waits for a session to start is a delivery that is lost for ever when the
/// machine is slow. `schedules::sweep` is the shape to copy: it calls
/// `launch::spawn` without awaiting anything. What this future is for is the
/// part that cannot be deferred — deciding that the launch *can* be
/// attempted — because its `Err` is what gives the claim back.
pub type Start = Arc<dyn Fn(Starting) -> Started + Send + Sync>;

/// A launch in progress.
pub type Started = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>>;

/// What a launch is told about a delivery that claimed a run.
pub struct Starting {
    /// **Already acting in the hook's organisation**, and guarded. See
    /// [`acting_for`].
    pub state: AppState,
    pub schedule: ft_core::ScheduleId,
    pub trigger: ft_core::TriggerId,
    pub run: ft_core::ScheduleRunId,
    /// **The revision the claim was admitted under**, which the launch has to
    /// be held to rather than to whatever the row says by the time it loads
    /// it.
    ///
    /// A delivery is authorised against a particular text. If an edit and a
    /// reapproval land between the claim and the launch, a launch that read
    /// the schedule fresh would start the *new* revision while carrying the
    /// old one's references — including a new revision watching a different
    /// repository or a different branch. The run would be a session against a
    /// configuration its delivery was never approved for, and nothing would
    /// say so.
    pub revision: i32,
    /// Whose trigger this is, for the authority and plan selection a launch
    /// re-reads at the gate.
    pub owner: String,
    /// **Which git host the hook was registered on**, read off the
    /// registration rather than resolved again. `None` for a row written
    /// before `20261216120000_a_hook_remembers_its_host.sql` — see that
    /// file's header for the three things re-deriving it gets wrong.
    pub connection_id: Option<String>,
    /// **The trigger's config**, which a person wrote — the repository, the
    /// event and the base branch. Never from the payload, and above all never
    /// `head.repo.full_name`, which on a fork-origin request names the
    /// contributor's own fork.
    ///
    /// The whole of it rather than the repository alone, because the fact
    /// block carries the base branch too and that branch is admissible for
    /// exactly one reason: it came from here.
    pub watching: Watching,
    /// The identifiers, validated. No title, no body, no head branch name.
    pub merged: Merged,
}

/// What a claimed run is handed to in the shipped control plane.
///
/// **A triggered run is a session exactly as a scheduled one is** (D21): a
/// profile or a team, a machine, a fresh workspace, the whole approved
/// `NewSession` in `spec`, the same `pins`, approval, `revision`, streak,
/// `max_runtime` and teardown. So this reaches
/// [`crate::schedules::launch::spawn`] — the path a cron occurrence takes —
/// rather than a launch of its own, and what a delivery contributes is the
/// fact block and nothing else.
///
/// **It returns when the work is handed off, not when it is done.** GitHub's
/// timeout is ten seconds and it never retries. What is done here is the part
/// that cannot be deferred: deciding that the launch *can* be attempted,
/// because the `Err` of this future is what gives the claim back.
pub fn launches_the_run() -> Start {
    Arc::new(|starting: Starting| Box::pin(crate::schedules::launch::from_a_delivery(starting)))
}

/// What pass one did with a claimed run before there was a launch, kept for
/// the receiver's own tests.
///
/// **A substitute for the seam rather than a stand-in for the launch.** Every
/// assertion in `execution_tests` about what the receiver *records* wants a
/// hand-off that cannot fail and starts nothing, so that what is being tested
/// is the claim and the delivery row rather than a machine.
#[cfg(test)]
pub fn nothing_launches_yet() -> Start {
    Arc::new(|starting: Starting| {
        Box::pin(async move {
            tracing::info!(
                run = %starting.run,
                schedule = %starting.schedule,
                "a delivery claimed a run, and this receiver was given no launch"
            );
            Ok(())
        })
    })
}

/// The receiver, and what it needs.
///
/// Two things rather than one so that the launch is a seam a test can
/// substitute. The handler still takes `State<AppState>` — axum resolves it
/// through [`FromRef`] — which is both what it wants and what keeps it
/// visible to the ratchet in `isolation/resolution.rs`.
#[derive(Clone)]
pub struct Receiver {
    pub state: AppState,
    pub start: Start,
}

impl FromRef<Receiver> for AppState {
    fn from_ref(it: &Receiver) -> Self {
        it.state.clone()
    }
}

impl FromRef<Receiver> for Start {
    fn from_ref(it: &Receiver) -> Self {
        it.start.clone()
    }
}

/// The router `lib.rs` merges beside `operational`.
pub fn router(receiver: Receiver) -> axum::Router {
    axum::Router::new()
        .route(PATH, axum::routing::post(github_delivery))
        // **Before the body is read**, which is the only place it can be:
        // an extractor that collects the body has already collected it.
        .layer(axum::middleware::from_fn(plain_bodies_only))
        .layer(axum::extract::DefaultBodyLimit::max(BIGGEST_DELIVERY))
        .with_state(receiver)
}

/// One refusal, for every reason this route has to refuse.
///
/// **Nothing distinguishes them**, and that is the whole of the function. An
/// unknown hook id and a known hook id with a bad signature are one status
/// and one body, because the lookup has to precede the verification and a
/// refusal that told them apart would make this route an enumeration oracle.
/// An empty body says least, and a caller reading it in GitHub's delivery log
/// learns nothing an attacker could use.
fn refused() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

/// Accepted. **Never "done"** — nothing works inside this request.
///
/// GitHub's timeout is ten seconds and it never retries, so the answer is
/// about having taken the delivery rather than about what came of it.
fn accepted() -> Response {
    StatusCode::ACCEPTED.into_response()
}

/// Refuse a body we did not ask to be compressed.
///
/// **Refused rather than inflated.** A `Content-Encoding` the receiver never
/// asked for is a body of unknown size behind a small one, and the signature
/// is over what arrives either way. GitHub does not compress a delivery, so
/// nothing legitimate is turned away.
///
/// `identity` is let through because it is the explicit spelling of "not
/// encoded", and a proxy may add it.
async fn plain_bodies_only(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let encoded = request
        .headers()
        .get(axum::http::header::CONTENT_ENCODING)
        .is_some_and(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"));
    match encoded {
        true => refused(),
        false => next.run(request).await,
    }
}

/// One delivery, in the order the steps have to happen in.
async fn github_delivery(
    State(state): State<AppState>,
    State(start): State<Start>,
    Path(hook): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // **2. Find the hook id in the path and look up the trigger.** A hook id
    // the receiver does not recognise is refused: GitHub never auto-disables
    // a hook for failing, so an orphan posts forever, and this refusal is
    // what makes a best-effort delete safe rather than merely tidy.
    let binding = match state.db.hook_binding(&hook).await {
        Ok(Some(binding)) => binding,
        Ok(None) => return refused(),
        Err(e) => {
            // **The same refusal, and it costs something.** A database that
            // is not answering makes every delivery look like an unknown
            // hook id, and since GitHub never retries the event is gone
            // either way — so what is lost is a line in somebody's delivery
            // log, not a run. A second status here would be a second thing a
            // caller can tell apart, which is how "one generic refusal"
            // stops being true.
            //
            // No hook id in the line, here or anywhere.
            tracing::error!("could not read a hook registration: {e:#}");
            return refused();
        }
    };

    // **2b. The organisation, explicitly, before anything else is reached
    // for.** Refusing here rather than relying on what `acting_in` does
    // underneath — see [`acting_for`].
    let Some((org, state)) = acting_for(&state, &binding) else {
        return refused();
    };

    // The secret, named completely: this organisation, this scope, this
    // registration's own id, this owner. Nothing broad, and nothing inferred.
    let secret = state
        .vault
        .get(
            crate::vault::Key::of(&org, crate::vault::HOOK, &binding.hook, &binding.owner_id),
            "verifying a delivery",
        )
        .await;
    let Ok(Some(secret)) = secret else {
        // A registration with no secret cannot verify anything, which is the
        // same answer as a registration that does not exist.
        return refused();
    };

    // **3. Verify the HMAC over the raw bytes, before parsing.** The bytes
    // that were signed, not a re-serialisation of a parsed value.
    let signature = headers
        .get(github::SIGNATURE_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !github::signed_with(&secret, signature, &body) {
        return refused();
    }
    drop(secret);

    // **4. Parse the verified body.** Every decision below is read from
    // inside it.
    let Ok(payload) = serde_json::from_slice::<serde_json::Value>(&body) else {
        return refused();
    };
    // The whole of what this request keeps of the payload. Nothing below sees
    // the bytes, and nothing writes them anywhere.
    let delivered = Delivered::of(&payload);
    drop(body);
    drop(payload);

    // **Evidence, never the key.** A redelivery reuses this, which is how a
    // catch-up tells itself apart from a duplicate.
    let delivery_id = headers
        .get(github::DELIVERY_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|id| id.len() <= 128 && !id.chars().any(char::is_control))
        .unwrap_or("unknown")
        .to_string();

    match take(&state, &binding, &delivered, &delivery_id, start).await {
        Ok(Answer::Recorded) => accepted(),
        Ok(Answer::Refused) => refused(),
        // The delivery verified and Firetower could not write down what
        // happened to it. Not a refusal: refusing would be telling a sender
        // who holds the secret that it does not.
        Err(e) => {
            tracing::error!(
                trigger = %binding.trigger_id,
                "a verified delivery could not be recorded: {e:#}"
            );
            accepted()
        }
    }
}

/// The organisation a hook is bound to, and a state scoped to it.
///
/// **This refuses, in its own code, rather than relying on what `acting_in`
/// does underneath.** `AppState::acting_in` is not an organisation-existence
/// validator: it fixes the organisation on every component and hands back a
/// state. Whether the organisation is real is [`db::Db::hook_binding`]'s job,
/// which joins `organizations` so that a schedule naming one that no longer
/// exists produces no binding at all; what is left for here is the blank,
/// which is the one value the `org_isolation` policies compare specially
/// (`nullif(…, '')`) and the one a column could hold without a join noticing.
///
/// **And the guarded state is the one that goes forward.** The lookup above
/// it is unguarded by necessity — the row is what answers which organisation
/// this is — and `Pool::as_org` *inherits* the guard rather than turning it
/// back on. So an unguarded handle that escaped into the rest of the request
/// would leave every row-level-security policy in the schema off for the
/// remainder of an unauthenticated request. That is why `hook_binding`
/// returns rows and never a handle, and why this scopes the state it was
/// given rather than anything derived from the lookup.
pub(crate) fn acting_for(
    state: &AppState,
    binding: &db::HookBinding,
) -> Option<(crate::org::Org, AppState)> {
    if binding.org_id.trim().is_empty() {
        return None;
    }
    let org = crate::org::Org::resolved(binding.org_id.as_str());
    let acting = state.acting_in(&org);
    Some((org, acting))
}

/// Whether a verified delivery was taken or turned away.
///
/// Two words rather than a `Response`, so that [`take`] cannot reach for a
/// status: what GitHub is told is [`github_delivery`]'s to decide, and
/// keeping the two apart is what stops a new outcome accidentally becoming a
/// new refusal.
enum Answer {
    /// Written down, whatever became of it.
    Recorded,
    /// Turned away, with nothing written down. One case only — see the
    /// module header.
    Refused,
}

/// What happens to a verified delivery, and in what order.
async fn take(
    state: &AppState,
    binding: &db::HookBinding,
    delivered: &Delivered,
    delivery_id: &str,
    start: Start,
) -> anyhow::Result<Answer> {
    let merged = match delivered {
        // **The listening proof, and the only place it can ever be written.**
        // GitHub sends this the moment a hook is created and nothing polls
        // behind the webhook, so a receiver that dropped it would leave
        // "registered and never heard from" indistinguishable from
        // "listening and waiting" for ever. It claims nothing and has no key.
        Delivered::Listening => {
            state.db.heard_from_hook(&binding.hook).await?;
            return wrote(
                state,
                binding,
                delivered,
                delivery_id,
                outcome::LISTENING,
                None,
                None,
                Some(words::LISTENING),
            )
            .await;
        }
        // Verified, and about something this build starts nothing for.
        // Recorded so the screen can say a delivery arrived.
        Delivered::Nothing { .. } => {
            return wrote(
                state,
                binding,
                delivered,
                delivery_id,
                outcome::NOTHING,
                None,
                None,
                None,
            )
            .await
        }
        Delivered::Merged(merged) => merged,
    };
    let key = merged.key();

    // The trigger's own configuration, which is the only thing here a person
    // wrote. An unreadable config is a trigger this build cannot act on —
    // stepped over rather than refused, for `providers.rs`'s reason.
    let Some(watching) = Watching::of(&binding.config) else {
        return wrote(
            state,
            binding,
            delivered,
            delivery_id,
            outcome::NOTHING,
            Some(&key),
            None,
            None,
        )
        .await;
    };

    // **A signature proves the sender holds this hook's secret. It does not
    // prove the payload describes this hook's repository**, which is a
    // different claim.
    //
    // Nothing is written down about it: a row here would be a row about
    // somebody else's repository in this trigger's history, and there is no
    // truthful `detail` for it that is not payload. So the refusal is the
    // only place it is visible at all, which is why it is a refusal rather
    // than a 2xx — and the refusal is the same generic one, because a second
    // shape of answer is a second thing a caller can tell apart.
    if merged.repo_id() != watching.repo.id {
        tracing::warn!(
            trigger = %binding.trigger_id,
            "a delivery verified for a repository this trigger does not watch"
        );
        return Ok(Answer::Refused);
    }

    // **Freshness, from inside the signed body.** The delivery timestamp is
    // unsigned, so a withheld delivery released much later still verifies —
    // in the spike that is how a control plane launched at the wrong commit.
    if !merged.fresh_at(chrono::Utc::now()) {
        return wrote(
            state,
            binding,
            delivered,
            delivery_id,
            outcome::STALE,
            Some(&key),
            None,
            None,
        )
        .await;
    }

    // The base branch is the one filter pass one has, and it is the trigger's
    // own choice rather than a payload field: absent is every branch.
    if let Some(base) = watching.base.as_deref().filter(|b| *b != merged.base) {
        // **Only the configured branch crosses into the row.** `merged.base`
        // decided this, and is then dropped: a payload-derived branch name in
        // `detail` is the retention the table's own comment forbids.
        let said = words::other_branch(base);
        return wrote(
            state,
            binding,
            delivered,
            delivery_id,
            outcome::OTHER_BRANCH,
            Some(&key),
            None,
            Some(&said),
        )
        .await;
    }

    // Off, unapproved, or at a revision nobody approved. Asked before the
    // claim so the history says why rather than saying nothing — and asked
    // again *inside* the claim, where it cannot be raced.
    //
    // **Which of them, not that it was one of them.** A trigger whose
    // approval an edit cleared is still registered and GitHub is still
    // delivering to it, so every merge is declined — and telling somebody
    // they paused it sends them looking for a switch they did not touch. The
    // two are different sentences in the copy sheet for that reason.
    if !binding.enabled || !binding.live {
        let (outcome, said) = match binding.approved {
            false => (outcome::NOT_APPROVED, words::NOT_APPROVED),
            true => (outcome::PAUSED, words::PAUSED),
        };
        return wrote(
            state,
            binding,
            delivered,
            delivery_id,
            outcome,
            Some(&key),
            None,
            Some(said),
        )
        .await;
    }

    // **5. Admit atomically.** One conditional statement that writes the run
    // row and proves no live run of this schedule exists — see
    // [`db::Db::claim_delivery`], which carries both halves of why that takes
    // a unique index as well as a `NOT EXISTS`.
    let taking = ft_core::ScheduleRunId::new();
    let admitted = state
        .db
        .claim_delivery(
            &taking,
            &binding.schedule_id,
            Some(&binding.trigger_id),
            &key,
            binding.revision,
            crate::schedules::source_of(&binding.kind),
        )
        .await?;

    let run = match admitted {
        Admitted::Claimed(run) => run,
        // **The key check comes before the busy check inside the claim**, so
        // a replay arriving while the run it duplicates is still going is
        // reported as the duplicate it is rather than as congestion.
        Admitted::AlreadyHandled { at, .. } => {
            let said = words::already_handled(at);
            return wrote(
                state,
                binding,
                delivered,
                delivery_id,
                outcome::DUPLICATE,
                Some(&key),
                None,
                Some(&said),
            )
            .await;
        }
        Admitted::Busy => {
            return wrote(
                state,
                binding,
                delivered,
                delivery_id,
                outcome::BUSY,
                Some(&key),
                None,
                Some(words::BUSY),
            )
            .await
        }
        // **The race, and it carries which of the three it lost to.** The
        // binding was read live and at this revision, so arriving here means
        // somebody switched it off, cleared its approval or edited it in the
        // moment between the read and the claim.
        Admitted::NotLive(stalled) => {
            let (outcome, said) = stalled_as(stalled);
            return wrote(
                state,
                binding,
                delivered,
                delivery_id,
                outcome,
                Some(&key),
                None,
                Some(said),
            )
            .await;
        }
    };

    // **6. Work, and only then record the delivery as seen.** The claim is
    // what makes a replay a no-op, so releasing it is the whole of what "not
    // seen" means: marking first would turn a transient failure into
    // permanent loss that logs as successful deduplication, which is the
    // worst available failure because it is invisible and reads as correct.
    let starting = Starting {
        state: state.clone(),
        schedule: binding.schedule_id.clone(),
        trigger: binding.trigger_id.clone(),
        run: run.clone(),
        revision: binding.revision,
        owner: binding.owner_id.clone(),
        connection_id: binding.connection_id.clone(),
        watching: watching.clone(),
        merged: merged.clone(),
    };
    if let Err(e) = start(starting).await {
        // The claim goes back first and the record second, which is the
        // ordering that fails safe: a crash between them loses a history row,
        // where the other order would leave a key claimed for ever by a run
        // that never happened.
        state.db.release_delivery(&run).await?;
        tracing::error!(trigger = %binding.trigger_id, "a claimed delivery could not start: {e:#}");
        return wrote(
            state,
            binding,
            delivered,
            delivery_id,
            outcome::FAILED,
            Some(&key),
            None,
            None,
        )
        .await;
    }

    wrote(
        state,
        binding,
        delivered,
        delivery_id,
        outcome::STARTED,
        Some(&key),
        Some(&run),
        None,
    )
    .await
}

/// Which outcome and which sentence a stalled schedule is.
///
/// **One mapping, reached from both places the distinction is determined** —
/// here, where the claim loses a race, and `schedules::launch`'s gate 0,
/// where an edit lands between the claim and the launch. Two copies of it is
/// how the row and the run come to say different things about one merge.
pub(crate) fn stalled_as(stalled: db::Stalled) -> (&'static str, &'static str) {
    match stalled {
        db::Stalled::SwitchedOff => (outcome::PAUSED, words::PAUSED),
        db::Stalled::NotApproved => (outcome::NOT_APPROVED, words::NOT_APPROVED),
        db::Stalled::Superseded => (outcome::SUPERSEDED, words::SUPERSEDED),
    }
}

/// One delivery, written down.
///
/// Every outcome goes through here so that the columns cannot disagree
/// between two call sites — and so that the `event` written is always
/// [`Delivered::event`], which is read from inside the signed body. Never
/// `X-GitHub-Event`: a header is attacker-mutable, so it cannot authorise a
/// dispatch and it must not be able to mislabel the history either.
#[allow(clippy::too_many_arguments)]
async fn wrote(
    state: &AppState,
    binding: &db::HookBinding,
    delivered: &Delivered,
    delivery_id: &str,
    outcome: &str,
    key: Option<&str>,
    run: Option<&ft_core::ScheduleRunId>,
    detail: Option<&str>,
) -> anyhow::Result<Answer> {
    state
        .db
        .record_delivery(
            &ft_core::TriggerDeliveryId::new(),
            &binding.trigger_id,
            &binding.hook,
            delivery_id,
            delivered.event(),
            key,
            run,
            outcome,
            detail,
        )
        .await?;
    Ok(Answer::Recorded)
}

/// What became of a delivery, in one word.
///
/// `trigger_deliveries.outcome` carries no check constraint, deliberately:
/// the vocabulary belongs to the receiver that writes it and the screen that
/// reads it. This is that vocabulary, in one place, so the screen has one
/// list to read and a reviewer has one list to check.
///
/// `STARTED` is the only one of these the screen's `Started` filter matches.
/// Every other is `Nothing started`.
pub mod outcome {
    /// A run was claimed for this delivery.
    pub const STARTED: &str = "started";
    /// This event had already been claimed. A redelivery is the ordinary way
    /// here; a replay under a fresh `X-GitHub-Delivery` is the other.
    pub const DUPLICATE: &str = "duplicate";
    /// A run of this schedule was still going.
    pub const BUSY: &str = "busy";
    /// It merged into a branch this trigger does not watch.
    pub const OTHER_BRANCH: &str = "other_branch";
    /// Somebody switched the trigger off.
    ///
    /// **No longer "off, unapproved, or at an unapproved revision".** The
    /// three were one outcome and one sentence, which told somebody they had
    /// paused a trigger an edit had left waiting for them.
    pub const PAUSED: &str = "paused";
    /// Nobody has approved what the trigger says now — an agent proposed it
    /// and no person has turned it on, or an edit cleared the approval.
    pub const NOT_APPROVED: &str = "not_approved";
    /// An edit landed between the delivery being claimed and the run
    /// starting, so the revision it would have run is no longer current.
    pub const SUPERSEDED: &str = "superseded";
    /// GitHub proved the hook is listening.
    pub const LISTENING: &str = "listening";
    /// Verified and too old to act on. See `github::FRESH_WITHIN`.
    pub const STALE: &str = "stale";
    /// Verified, and about something this build starts nothing for.
    pub const NOTHING: &str = "nothing";
    /// Claimed, and the run could not be started. The claim was released, so
    /// the same delivery arriving again is processed rather than deduplicated
    /// away.
    pub const FAILED: &str = "failed";
}

/// Every sentence a person reads about a delivery.
///
/// **All of them are from `docs/triggers/pass-one-copy.tsv`, verbatim**, with
/// that sheet's own id beside each. One module rather than one per call site,
/// so the set can be reviewed and replaced together — and so that a string
/// that is not in the sheet is visible as the one line that has no id.
///
/// `pub(crate)` because the launch path writes two of them as well: the
/// distinction between a trigger nobody has approved and one edited while a
/// merge was waiting is determined in two places — the claim here, and gate 0
/// in `schedules::launch`, which is the window between the claim and the
/// launch — and one module is what stops the two saying different things
/// about one merge.
///
/// **And this is the back door the no-payload rule has to cover.** A sentence
/// here is composed by Firetower, not stored from the delivery, so
/// interpolating attacker-authored text into one — a pull request title, a
/// branch an attacker named — would retain the payload one column over from
/// the column that refuses to. Only two values are ever substituted: a
/// moment, and a branch name validated as a git ref, which cannot carry
/// whitespace or prose.
pub(crate) mod words {
    /// `trg-run-ping`. The word `ping` appears nowhere a customer can read.
    pub const LISTENING: &str = "Listening.";

    /// `trg-run-skipped`. The second clause is there because pass one
    /// inherits `skipped`, and inheriting it silently is the exact failure
    /// the vocabulary exists to make legible.
    pub const BUSY: &str =
        "Nothing started. The previous run was still going, and this merge will not be picked \
         up later.";

    /// `trg-run-paused`. **Somebody switched it off**, and nothing else:
    /// the two sentences below are what the other two states say.
    pub const PAUSED: &str = "Nothing started. This trigger was paused.";

    /// `trg-run-notapproved`. Present tense and no agent named, which is
    /// what tells it apart from paused — nobody switched anything off. A
    /// hook exists and GitHub is delivering, so the row being here at all is
    /// the evidence.
    pub const NOT_APPROVED: &str =
        "Nothing started. This trigger is waiting for you to turn it on.";

    /// `trg-run-superseded`. Naming the edit is what sends somebody to look
    /// at what changed.
    pub const SUPERSEDED: &str =
        "Nothing started. This trigger was edited while this merge was waiting to run.";

    /// `trg-run-dupe`. Reachable by two deliveries describing one event, or
    /// by a replay.
    pub fn already_handled(at: chrono::DateTime<chrono::Utc>) -> String {
        format!(
            "Nothing started. Already handled at {}.",
            at.format("%H:%M")
        )
    }

    /// `trg-run-otherbranch`. **The watched branch only, and the branch that
    /// was merged into is deliberately absent.**
    ///
    /// It used to name both — `It merged into develop, not main.` — and the
    /// branch it merged into is payload text.
    /// `20261214120000_the_claim_becomes_two_claims.sql` names `detail` as
    /// "the back door the no-payload rule has to cover too", and that is
    /// exactly what the two-branch form was: a branch name retained in a
    /// `text` column one over from the column that refuses to hold a payload.
    /// Validating it as a git ref answered *injection* and said nothing about
    /// *retention*, which are two different rules and only one of them was
    /// being kept.
    ///
    /// What is left is the trigger's own configured branch, which a person
    /// typed. The copy pass cut the two-branch version with retention as the
    /// reason.
    pub fn other_branch(watched: &str) -> String {
        format!("Nothing started. It did not merge into {watched}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Every sentence a person reads about a delivery is in the copy
    /// sheet**, asserted against the file rather than reviewed against it.
    ///
    /// The ticket that wrote these verified each with `grep -F` by hand. This
    /// is the same check, and it cannot be forgotten by the next ticket to
    /// add an outcome.
    #[test]
    fn every_sentence_is_in_the_copy_sheet() {
        use crate::schedules::github::copy_sheet;
        for said in [
            words::LISTENING.to_string(),
            words::BUSY.to_string(),
            words::PAUSED.to_string(),
            words::NOT_APPROVED.to_string(),
            words::SUPERSEDED.to_string(),
        ] {
            assert!(
                copy_sheet::ships(&said),
                "{said:?} is not in the live table of \
                 docs/triggers/pass-one-copy.tsv, so it is invented copy"
            );
            assert!(
                !copy_sheet::was_cut(&said),
                "{said:?} is recorded as cut, so the product may not show it"
            );
        }
        // The one with a clock reading in it, which cannot be matched whole.
        assert!(copy_sheet::ships_something_starting(
            "Nothing started. Already handled at "
        ));
    }

    /// **The watched-branch decline ships, and the two-branch one is cut.**
    ///
    /// This was a tripwire while the sheet on disk was behind the copy pass,
    /// and it has fired and been resolved: the sheet now carries
    /// `Nothing started. It did not merge into main.` in the live table and
    /// the two-branch form in the cut table, with retention named as the
    /// reason it went.
    ///
    /// It stays as an assertion rather than being deleted, because the thing
    /// worth pinning is not "the string is in the file" — it is that these
    /// two strings are on **opposite sides** of the cut marker. The one that
    /// went took a payload-derived branch name with it, and a regeneration
    /// that moved it back would be a regeneration that undid a security
    /// finding.
    #[test]
    fn the_other_branch_decline_is_the_watched_branch_only() {
        use crate::schedules::github::copy_sheet;

        assert_eq!(
            words::other_branch("main"),
            "Nothing started. It did not merge into main."
        );
        assert!(copy_sheet::ships(&words::other_branch("main")));

        let two = "Nothing started. It merged into develop, not main.";
        assert!(
            copy_sheet::was_cut(two),
            "the two-branch form is recorded as cut, with retention as the reason"
        );
        assert!(
            !copy_sheet::ships(two),
            "the two-branch form retained the branch a merge landed on, which \
             is payload text in `trigger_deliveries.detail` — it may be \
             readable in the cut table and must not be shippable"
        );
    }

    /// **Three states, three outcomes, three sentences.**
    ///
    /// They were one of each. A trigger whose approval an edit cleared is
    /// still registered and GitHub is still delivering to it, so every merge
    /// is declined — and a row saying somebody paused it sends them looking
    /// for a switch they did not touch.
    #[test]
    fn a_schedule_that_will_not_take_a_run_says_which_of_the_three_it_is() {
        let said: Vec<(&str, &str)> = [
            db::Stalled::SwitchedOff,
            db::Stalled::NotApproved,
            db::Stalled::Superseded,
        ]
        .into_iter()
        .map(stalled_as)
        .collect();

        let outcomes: std::collections::BTreeSet<&str> =
            said.iter().map(|(outcome, _)| *outcome).collect();
        assert_eq!(outcomes.len(), 3, "{said:?}");
        let sentences: std::collections::BTreeSet<&str> =
            said.iter().map(|(_, sentence)| *sentence).collect();
        assert_eq!(sentences.len(), 3, "{said:?}");

        // And none of them is the `Started` filter's word, because none of
        // them started anything.
        assert!(outcomes.iter().all(|o| *o != outcome::STARTED));
    }
}
