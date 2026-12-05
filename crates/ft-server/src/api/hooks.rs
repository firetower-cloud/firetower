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
    schedules::github::{self, Delivered, Merged, Repository, Watching},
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
/// **The seam T5 fills, and the whole of why it is a seam.** The launch is
/// not this ticket: this one ends at a claimed run row and a recorded
/// delivery, so nothing here reaches `launch::spawn` or `create_session_as`.
/// What it does instead is hand over everything a launch cannot get for
/// itself — the payload is never stored, so the facts below exist only inside
/// this request.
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
    /// Whose trigger this is, for the authority and plan selection a launch
    /// re-reads at the gate.
    pub owner: String,
    /// **From the trigger's config**, which a person wrote. Never from the
    /// payload, and above all never from `head.repo.full_name`, which on a
    /// fork-origin request names the contributor's own fork.
    pub repo: Repository,
    /// The identifiers, validated. No title, no body, no head branch name.
    pub merged: Merged,
}

/// What pass one does with a claimed run, until T5.
///
/// Says so rather than pretending: the row is claimed and nothing launches
/// it, so it sits in `claimed` until the settle sweep reaches it. That is the
/// one thing about this ticket a reader should not have to infer.
pub fn nothing_launches_yet() -> Start {
    Arc::new(|starting: Starting| {
        Box::pin(async move {
            tracing::info!(
                run = %starting.run,
                schedule = %starting.schedule,
                "a delivery claimed a run; launching it is the next ticket"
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
        let said = words::other_branch(&merged.base, base);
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
    // claim so the history says paused rather than saying nothing — and
    // asked again *inside* the claim, where it cannot be raced.
    if !binding.enabled || !binding.live {
        return wrote(
            state,
            binding,
            delivered,
            delivery_id,
            outcome::PAUSED,
            Some(&key),
            None,
            Some(words::PAUSED),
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
        Admitted::NotLive => {
            return wrote(
                state,
                binding,
                delivered,
                delivery_id,
                outcome::PAUSED,
                Some(&key),
                None,
                Some(words::PAUSED),
            )
            .await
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
        owner: binding.owner_id.clone(),
        repo: watching.repo.clone(),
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
    /// The trigger was off, unapproved, or at an unapproved revision.
    pub const PAUSED: &str = "paused";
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
/// **And this is the back door the no-payload rule has to cover.** A sentence
/// here is composed by Firetower, not stored from the delivery, so
/// interpolating attacker-authored text into one — a pull request title, a
/// branch an attacker named — would retain the payload one column over from
/// the column that refuses to. Only two values are ever substituted: a
/// moment, and a branch name validated as a git ref, which cannot carry
/// whitespace or prose.
mod words {
    /// `trg-run-ping`. The word `ping` appears nowhere a customer can read.
    pub const LISTENING: &str = "Listening.";

    /// `trg-run-skipped`. The second clause is there because pass one
    /// inherits `skipped`, and inheriting it silently is the exact failure
    /// the vocabulary exists to make legible.
    pub const BUSY: &str =
        "Nothing started. The previous run was still going, and this merge will not be picked \
         up later.";

    /// `trg-run-paused`.
    pub const PAUSED: &str = "Nothing started. This trigger was paused.";

    /// `trg-run-dupe`. Reachable by two deliveries describing one event, or
    /// by a replay.
    pub fn already_handled(at: chrono::DateTime<chrono::Utc>) -> String {
        format!(
            "Nothing started. Already handled at {}.",
            at.format("%H:%M")
        )
    }

    /// `trg-run-otherbranch`. Names both branches, the way the prototype's
    /// filter decline named the filter rather than saying filtered.
    pub fn other_branch(landed: &str, watched: &str) -> String {
        format!("Nothing started. It merged into {landed}, not {watched}.")
    }
}
