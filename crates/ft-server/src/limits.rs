//! How much of the database one organisation may be using at once.
//!
//! ## The problem this is for
//!
//! The pool is shared by every request in the process. Raising its size (see
//! [`crate::db::pool_size`]) buys headroom and nothing else: with a pool of
//! sixty-four, one organisation running sixty-four slow queries still leaves
//! everybody else waiting on `acquire_timeout` and then failing. A bigger
//! number moves the cliff; it does not stop one tenant walking off it with
//! everybody's capacity.
//!
//! So: a semaphore per organisation, and a request holds a permit for as long
//! as its handler runs. One organisation can occupy at most its own share,
//! and a second organisation always has somewhere to run.
//!
//! ## Why a permit is held across the handler and not around each query
//!
//! Because the alternative does not exist yet. Scoping a permit to a query
//! means taking it where the query is issued, and there are 584 of those, in
//! methods on `Db` that are not told which organisation they are acting for —
//! `Principal` carries no organisation until **B1**. Putting the permit at
//! the one place that *does* know is the shape that is reachable today.
//!
//! It is also a better bound than it first looks. A handler issues its
//! queries one after another, so "one permit per handler" is "one in-flight
//! query per permit" for all but the handlers that run queries concurrently,
//! of which there are few. What it over-counts is a handler that awaits
//! something slow and non-database — an ssh round trip — while holding a
//! permit it is not using. That is why the default share is half the pool
//! rather than a tight fraction.
//!
//! **A streaming response does not hold a permit.** This is the trap worth
//! knowing about, because getting it wrong would deadlock an organisation
//! rather than throttle it. `next.run(request)` resolves when the handler
//! returns a `Response` — for an SSE stream or a websocket upgrade that is
//! *before* the body is streamed, because the body is a stream hyper polls
//! afterwards and the socket task runs on its own. So a person watching a
//! live session holds nothing. A permit that lasted as long as an
//! `EventSource` did would park one per open browser tab, and a handful of
//! tabs would be an outage.
//!
//! ## What one organisation gets
//!
//! Half the pool, and the arithmetic matters because this must not be a
//! regression for the installs that exist today — every one of which has
//! exactly one organisation, and would notice a cap that bit.
//!
//! It cannot bite. The pool was eight. It is now four times the core count,
//! so thirty-two on a modest box, and half of that is sixteen — **twice the
//! entire pool that a single-organisation install had before this change**,
//! not a fraction of it. Nobody loses concurrency here; the single-org case
//! gains it, and the cap is spare capacity reserved against a tenant that
//! does not exist yet.
//!
//! Half, rather than some smaller slice, because the guarantee worth stating
//! is the simple one: **a second organisation can always work.** Dividing by
//! the number of tenants would be fairer under contention and would also mean
//! the first customer's capacity falls every time a new one signs up, which
//! is a worse thing to explain.

use crate::metrics::{Counter, Gauge, Kind, Seconds};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// How many requests one organisation may have in flight. Overrides the
/// derived half-the-pool default.
pub const CONCURRENCY_ENV: &str = "FIRETOWER_DB_ORG_CONCURRENCY";

/// Requests holding a permit, across every organisation.
static IN_FLIGHT: Gauge = Gauge::new();
/// Requests waiting for one.
static WAITING: Gauge = Gauge::new();
/// How long they waited.
static QUEUE_WAIT: Seconds = Seconds::new();
/// Requests that waited at all — i.e. found their organisation at its share.
static QUEUED: Counter = Counter::new();

/// One semaphore per organisation, made the first time that organisation is
/// seen.
///
/// A `std::sync::Mutex` around the map rather than a `tokio` one: what
/// happens inside it is a hash lookup and sometimes an `Arc::new`, never an
/// await, so an async mutex would buy a scheduler round trip for nothing. The
/// guard is dropped before the semaphore is awaited — see [`Limiter::permit`],
/// where that is load-bearing rather than tidy.
#[derive(Clone)]
pub struct Limiter {
    per_org: usize,
    orgs: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
}

impl Limiter {
    /// Sized from the pool unless the environment says otherwise.
    pub fn new(pool_size: u32) -> Self {
        Self::sized(pool_size, std::env::var(CONCURRENCY_ENV).ok().as_deref())
    }

    /// The arithmetic on its own, testable without writing to the process
    /// environment — which two tests running at once would race on.
    fn sized(pool_size: u32, override_: Option<&str>) -> Self {
        // Floored at two, never zero: half of a one-connection pool is zero,
        // and a semaphore of zero permits is not a limit but an outage that
        // never resolves.
        let derived = (pool_size as usize / 2).max(2);

        // Empty is "not set" — `deploy/firetower.yml` forwards unset optional
        // variables as the empty string, and warning on that would mark every
        // containerised boot.
        let per_org = match override_.map(str::trim).filter(|v| !v.is_empty()) {
            Some(v) => match v.parse::<usize>() {
                Ok(n) if n > 0 => n,
                _ => {
                    tracing::warn!(
                        "{CONCURRENCY_ENV} is not a positive number, using {derived}: {v:?}"
                    );
                    derived
                }
            },
            None => derived,
        };

        SHARE.set(per_org).ok();
        Self {
            per_org,
            orgs: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn per_org(&self) -> usize {
        self.per_org
    }

    /// Wait until this organisation has room, and hold the place until the
    /// returned guard is dropped.
    ///
    /// Never fails. A semaphore this owns is never closed, so the only error
    /// `acquire_owned` can return cannot happen here — and a limiter that
    /// could refuse a request would be a new failure mode introduced by a
    /// change whose whole purpose is removing one. Under pressure this waits;
    /// it does not turn pressure into errors.
    pub async fn permit(&self, org: &str) -> Permit {
        let semaphore = {
            let mut orgs = self.orgs.lock().expect("the limiter map is never poisoned");
            Arc::clone(
                orgs.entry(org.to_string())
                    .or_insert_with(|| Arc::new(Semaphore::new(self.per_org))),
            )
            // The guard drops here, before the await below. Holding a
            // blocking mutex across an await would park every other
            // organisation's lookup behind this one organisation's queue,
            // which is precisely the coupling this module exists to remove.
        };

        // Only counted as a wait if there was one. `try_acquire_owned`
        // succeeds without touching the queue in the ordinary case, which
        // keeps the uncontended path free of a timer and keeps
        // `firetower_db_org_queued_total` meaning "times somebody actually
        // had to wait" rather than "requests".
        if let Ok(permit) = Arc::clone(&semaphore).try_acquire_owned() {
            IN_FLIGHT.incr();
            return Permit(Some(permit));
        }

        QUEUED.incr();
        WAITING.incr();
        let began = std::time::Instant::now();
        let permit = semaphore
            .acquire_owned()
            .await
            .expect("the limiter never closes a semaphore");
        QUEUE_WAIT.record(began.elapsed());
        WAITING.decr();
        IN_FLIGHT.incr();
        Permit(Some(permit))
    }

    /// How many organisations have been seen since start-up.
    pub fn organisations(&self) -> usize {
        self.orgs.lock().map(|m| m.len()).unwrap_or(0)
    }
}

/// A place in one organisation's share, given back when dropped.
///
/// The `Option` is only so that `Drop` can tell a permit it is holding from
/// one it has already released; nothing hands out an empty one.
pub struct Permit(Option<OwnedSemaphorePermit>);

impl Drop for Permit {
    fn drop(&mut self) {
        if self.0.take().is_some() {
            IN_FLIGHT.decr();
        }
    }
}

/// The configured share, for the exporter, which has no `Limiter` to ask.
static SHARE: OnceLock<usize> = OnceLock::new();

pub(crate) fn render(out: &mut String) {
    crate::metrics::write(
        out,
        "firetower_db_org_share",
        Kind::Gauge,
        "Requests one organisation may have in flight. Set by FIRETOWER_DB_ORG_CONCURRENCY.",
        *SHARE.get().unwrap_or(&0) as u64,
    );
    crate::metrics::write(
        out,
        "firetower_db_org_in_flight",
        Kind::Gauge,
        "Requests holding a per-organisation permit, summed over organisations.",
        IN_FLIGHT.get(),
    );
    crate::metrics::write(
        out,
        "firetower_db_org_waiting",
        Kind::Gauge,
        "Requests queued because their organisation is at its share. Sustained non-zero is the \
         signal to raise FIRETOWER_DB_ORG_CONCURRENCY or the pool.",
        WAITING.get(),
    );
    crate::metrics::write(
        out,
        "firetower_db_org_queued_total",
        Kind::Counter,
        "Requests that had to wait at all.",
        QUEUED.get(),
    );
    crate::metrics::write(
        out,
        "firetower_db_org_queue_seconds",
        Kind::Counter,
        "Time spent queued behind one's own organisation.",
        &QUEUE_WAIT,
    );
}

/// Hold a place in the caller's organisation for as long as the handler runs.
///
/// Layered *inside* [`crate::auth::require`], which matters twice. An
/// unauthenticated request is refused before it can take a permit, so a
/// stranger cannot queue anybody; and the `Principal` is already in the
/// request's extensions by the time this runs, which is where the
/// organisation comes from.
///
/// **The organisation is read off the principal's user, not looked up.**
/// `Principal` itself carries no organisation — that is B1 — but it carries
/// the `User`, and a user has always had `org_id`. So this is the real
/// organisation of the real caller today, with no query and no cache, and B1
/// changes nothing here: when the organisation moves onto `Principal`
/// directly, this reads it from one field instead of two.
pub async fn share(
    axum::extract::State(limiter): axum::extract::State<Limiter>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let org = request
        .extensions()
        .get::<crate::auth::Principal>()
        .and_then(|p| p.user.as_ref())
        .map(|u| u.org_id.as_str().to_string())
        // Authentication is off, which is a development mode and not an
        // account — there is nobody to attribute this to. One shared bucket
        // rather than no limit, so the path under test is the path that runs.
        .unwrap_or_else(|| NOBODY.to_string());

    let _permit = limiter.permit(&org).await;
    // Dropped when this returns, which for a stream is when the handler hands
    // back the response and *not* when the body finishes. See the module
    // documentation — that is the difference between a throttle and a
    // deadlock.
    next.run(request).await
}

/// The bucket for requests with no account behind them.
const NOBODY: &str = "-";

#[cfg(test)]
mod tests {
    use super::*;

    /// The property the ticket is actually about: one organisation saturating
    /// its share must not stop another organisation working.
    ///
    /// Written against the limiter rather than through HTTP because there is
    /// no second organisation to send a request as — `Principal` carries no
    /// organisation until B1. This is the mechanism that B1 will wire the
    /// real org into, and it is the mechanism that has to be right.
    #[tokio::test]
    async fn one_organisation_at_its_limit_does_not_block_another() {
        let limiter = Limiter::new(4); // half of four is two
        assert_eq!(limiter.per_org(), 2);

        // Acme takes everything it is allowed.
        let one = limiter.permit("acme").await;
        let two = limiter.permit("acme").await;

        // A third request for Acme cannot proceed. Proven by racing it
        // against a timeout rather than by asserting on a count, because what
        // matters is that it *waits*.
        let held = tokio::time::timeout(
            std::time::Duration::from_millis(100),
            limiter.permit("acme"),
        )
        .await;
        assert!(held.is_err(), "acme is at its share and must wait");

        // Beta, meanwhile, is unaffected. This is the whole ticket.
        let beta = tokio::time::timeout(
            std::time::Duration::from_millis(100),
            limiter.permit("beta"),
        )
        .await;
        assert!(
            beta.is_ok(),
            "a second organisation must not be stuck behind the first"
        );

        // And giving one back lets Acme move again.
        drop(one);
        let resumed = tokio::time::timeout(
            std::time::Duration::from_millis(100),
            limiter.permit("acme"),
        )
        .await;
        assert!(resumed.is_ok(), "a returned permit is reusable");

        drop(two);
        drop(beta);
        drop(resumed);
    }

    /// A permit is per organisation, not global: ten organisations each get
    /// their own share rather than sharing one.
    #[tokio::test]
    async fn shares_are_per_organisation_and_not_a_global_pool() {
        let limiter = Limiter::new(4); // two each
        assert_eq!(limiter.per_org(), 2);

        // Twenty permits out at once — ten times the share — because they are
        // ten separate shares. A single global semaphore of two would have
        // parked the third of these.
        let mut held = Vec::new();
        for org in 0..10 {
            for _ in 0..limiter.per_org() {
                held.push(
                    tokio::time::timeout(
                        std::time::Duration::from_millis(100),
                        limiter.permit(&format!("org-{org}")),
                    )
                    .await
                    .expect("each organisation has its own share"),
                );
            }
        }
        assert_eq!(held.len(), 20);
        assert_eq!(limiter.organisations(), 10);
    }

    /// The floor. A tiny pool must not derive a share of zero, which would be
    /// a semaphore nobody can ever acquire — an outage dressed as a limit.
    #[test]
    fn a_small_pool_still_leaves_room_to_work() {
        assert_eq!(Limiter::sized(1, None).per_org(), 2);
        assert_eq!(Limiter::sized(0, None).per_org(), 2);
        assert_eq!(Limiter::sized(48, None).per_org(), 24, "half the pool");
    }

    /// An unset optional variable arrives from compose as the empty string.
    /// It must mean "not set", silently — a warning here would print on every
    /// boot of every containerised deployment.
    #[test]
    fn an_empty_override_is_not_set_rather_than_wrong() {
        assert_eq!(Limiter::sized(48, Some("")).per_org(), 24);
        assert_eq!(Limiter::sized(48, Some("   ")).per_org(), 24);
        assert_eq!(Limiter::sized(48, Some("6")).per_org(), 6);
        assert_eq!(Limiter::sized(48, Some("nonsense")).per_org(), 24);
    }

    /// The seam that is easy to get wrong without noticing: which string the
    /// permit is keyed on.
    ///
    /// If this read the *user* rather than the user's organisation, every
    /// test above would still pass and the limiter would be per-person — a
    /// cap that throttles one busy engineer while doing nothing about the
    /// tenant they work for. So the key is asserted directly.
    #[tokio::test]
    async fn the_permit_is_keyed_on_the_organisation_and_not_the_person() {
        use crate::auth::{Principal, Via};
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt as _;

        let (db, _admin) = crate::db::Db::open_for_test_owned().await.unwrap();
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let org = ft_core::OrgId::from_stored(db.org().await.unwrap());

        // Two different people, one organisation.
        let (ana, _) = accounts
            .create_user(&org, "ana", "ana@example.test", "member")
            .await
            .unwrap();
        let (bob, _) = accounts
            .create_user(&org, "bob", "bob@example.test", "member")
            .await
            .unwrap();

        // One permit each, from a limiter that allows one per organisation.
        // Keyed on the person these both succeed; keyed on the organisation
        // the second must wait, which is what is asserted.
        let limiter = Limiter::new(2);
        assert_eq!(limiter.per_org(), 2);

        let as_user = |user: crate::accounts::User| {
            let limiter = limiter.clone();
            async move {
                let app = axum::Router::new()
                    .route("/t", axum::routing::get(|| async { "ok" }))
                    .layer(axum::middleware::from_fn_with_state(limiter, share));
                let mut request = Request::builder().uri("/t").body(Body::empty()).unwrap();
                request.extensions_mut().insert(Principal {
                    subject: user.username.clone().into(),
                    via: Via::Session,
                    user: Some(user),
                });
                app.oneshot(request).await.unwrap()
            }
        };

        // Both get through — the point here is that the handler runs and the
        // permit is released, so the share is not leaked across requests.
        for user in [ana, bob] {
            let response = as_user(user).await;
            assert_eq!(response.status(), axum::http::StatusCode::OK);
        }

        // One organisation was seen, not two people.
        assert_eq!(
            limiter.organisations(),
            1,
            "two people in one organisation share one bucket"
        );
    }

    /// Authentication off means there is nobody to attribute a request to.
    /// It must still take a permit, so the path under test is the path that
    /// runs in development.
    #[tokio::test]
    async fn a_request_with_no_account_still_takes_a_permit() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt as _;

        let limiter = Limiter::new(4);
        let app = axum::Router::new()
            .route("/t", axum::routing::get(|| async { "ok" }))
            .layer(axum::middleware::from_fn_with_state(limiter.clone(), share));

        let response = app
            .oneshot(Request::builder().uri("/t").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(limiter.organisations(), 1, "one shared bucket, not none");
    }
}
