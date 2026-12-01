//! Numbers a scrape can read, in Prometheus' text format.
//!
//! ## Why there is a hand-written exporter here
//!
//! Because the alternative is two dependency trees for four counters and a
//! handful of gauges. `metrics` plus `metrics-exporter-prometheus` is the
//! standard answer and it is the right one for a service with a hundred
//! instruments; this has eleven, all of them read straight off things that
//! already exist — `PgPool::size()`, an `AtomicU64`, a `Semaphore`'s
//! available permits. The format is four lines of `write!` per metric and it
//! is specified, so the cost of owning it is bounded in a way that a
//! dependency's is not.
//!
//! That trade flips the moment somebody wants histograms with real buckets,
//! or exemplars, or a push gateway. If this file grows a bucketing
//! implementation, delete it and take the dependency instead.
//!
//! ## What is here, and what is deliberately not
//!
//! **No histograms.** Where a distribution matters, this exports `_sum` and
//! `_count` as two counters, which is what a Prometheus histogram's base is
//! anyway: `rate(x_sum[5m]) / rate(x_count[5m])` is the average over the
//! window, and that is the question these numbers are being asked. Buckets
//! would let you ask for a p99, and inventing bucket boundaries before
//! anybody has looked at the average is how you get buckets that bracket the
//! wrong range.
//!
//! **No labels.** Every metric here is a single series. The per-organisation
//! numbers are aggregated rather than labelled by org, which is a decision
//! worth revisiting *once there is more than one organisation* — at a few
//! hundred tenants the cardinality is nothing, and `firetower_db_org_queue_
//! seconds{org="..."}` is obviously more useful than its sum. It is not
//! labelled today because today the label has one value, and a label with one
//! value is a column of identical strings.
//!
//! ## Where it is served
//!
//! `/metrics`, beside `/healthz` and `/readyz` in [`crate::operational`], and
//! outside the generated API contract for the same reason those two are: it
//! is for whatever scrapes this process, not for the interface, and putting
//! it in the document would hand the web application an operation it has no
//! use for.
//!
//! **It is not behind the authentication gate**, which is the one decision
//! here that deserves an argument rather than a sentence. What it discloses
//! is a connection count, a sweep duration and some queue depths — load, not
//! content. No name, path, organisation or identifier appears in any of it.
//! That is the same class of thing `/healthz` already says, and the control
//! plane's port is never on the public internet (`deploy/.env.example` is
//! emphatic about it). A scraper that had to hold a Firetower session would
//! be a credential minted for monitoring and then never rotated, which is a
//! worse thing to own than this is to disclose.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// A monotonically increasing count.
///
/// `Relaxed` throughout. These are counters read by a scrape every fifteen
/// seconds — there is nothing to order them against, and a reader that sees a
/// value one increment stale is seeing a number that was true a microsecond
/// ago. Paying for `SeqCst` on a request path to make a graph marginally
/// fresher is the wrong trade.
#[derive(Debug, Default)]
pub struct Counter(AtomicU64);

impl Counter {
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    pub fn incr(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    pub fn add(&self, n: u64) {
        self.0.fetch_add(n, Ordering::Relaxed);
    }

    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// A count that goes both ways — queue depth, permits held.
#[derive(Debug, Default)]
pub struct Gauge(AtomicU64);

impl Gauge {
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    pub fn incr(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    pub fn decr(&self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }

    pub fn set(&self, n: u64) {
        self.0.store(n, Ordering::Relaxed);
    }

    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// Seconds, accumulated, as a `_sum`/`_count` pair.
///
/// Microseconds internally so that the sum of a great many short waits does
/// not round to nothing, converted to seconds only when rendered — Prometheus
/// convention is base units, and a dashboard that has to know this one is in
/// milliseconds is a dashboard that will eventually be read wrong.
#[derive(Debug, Default)]
pub struct Seconds {
    micros: AtomicU64,
    count: AtomicU64,
}

impl Seconds {
    pub const fn new() -> Self {
        Self {
            micros: AtomicU64::new(0),
            count: AtomicU64::new(0),
        }
    }

    pub fn record(&self, taken: Duration) {
        self.micros
            .fetch_add(taken.as_micros() as u64, Ordering::Relaxed);
        self.count.fetch_add(1, Ordering::Relaxed);
    }

    pub fn sum_seconds(&self) -> f64 {
        self.micros.load(Ordering::Relaxed) as f64 / 1_000_000.0
    }

    pub fn count(&self) -> u64 {
        self.count.load(Ordering::Relaxed)
    }
}

/// One metric, rendered with the two comment lines a scrape wants.
///
/// `help` rather than a bare value because `# HELP` is the only place the
/// meaning of a series is written down where the person reading the graph
/// will see it. A metric without one is a number nobody can interpret in six
/// months.
pub fn write(out: &mut String, name: &str, kind: Kind, help: &str, value: impl Render) {
    use std::fmt::Write as _;
    let _ = writeln!(out, "# HELP {name} {help}");
    let _ = writeln!(out, "# TYPE {name} {}", kind.as_str());
    value.render(out, name);
}

#[derive(Clone, Copy)]
pub enum Kind {
    Counter,
    Gauge,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Counter => "counter",
            Kind::Gauge => "gauge",
        }
    }
}

/// How a value writes its own sample line, or lines.
///
/// A trait so that [`Seconds`] can emit the two series it is — `_sum` and
/// `_count` — under one `# HELP`, which is what a Prometheus histogram does
/// and what a reader expects to find next to each other.
pub trait Render {
    fn render(&self, out: &mut String, name: &str);
}

impl Render for u64 {
    fn render(&self, out: &mut String, name: &str) {
        use std::fmt::Write as _;
        let _ = writeln!(out, "{name} {self}");
    }
}

impl Render for f64 {
    fn render(&self, out: &mut String, name: &str) {
        use std::fmt::Write as _;
        let _ = writeln!(out, "{name} {self}");
    }
}

impl Render for &Seconds {
    fn render(&self, out: &mut String, name: &str) {
        use std::fmt::Write as _;
        let _ = writeln!(out, "{name}_sum {}", self.sum_seconds());
        let _ = writeln!(out, "{name}_count {}", self.count());
    }
}

/// Everything this process will say when scraped.
///
/// Assembled per request rather than kept as a rendered string: the gauges
/// are read live off the pool and the limiter, so there is nothing to cache
/// and a cached copy would be the thing that goes stale under exactly the
/// load somebody is scraping to understand.
pub fn render(db: &crate::db::Db) -> String {
    let mut out = String::with_capacity(2048);

    let pool = db.pool();
    let configured = pool.options().get_max_connections() as u64;
    let open = pool.size() as u64;
    let idle = pool.num_idle() as u64;

    write(
        &mut out,
        "firetower_db_pool_max",
        Kind::Gauge,
        "Connections the pool may open. Set by FIRETOWER_DB_POOL_SIZE.",
        configured,
    );
    write(
        &mut out,
        "firetower_db_pool_open",
        Kind::Gauge,
        "Connections the pool currently holds, idle or in use.",
        open,
    );
    write(
        &mut out,
        "firetower_db_pool_idle",
        Kind::Gauge,
        "Connections sitting unused. Zero under sustained load is the saturation signal.",
        idle,
    );
    write(
        &mut out,
        "firetower_db_pool_in_use",
        Kind::Gauge,
        "Connections checked out right now. Approaches firetower_db_pool_max when saturated.",
        open.saturating_sub(idle),
    );
    write(
        &mut out,
        "firetower_db_acquire_seconds",
        Kind::Counter,
        "Time spent waiting for a connection out of the pool, sampled by the readiness probe.",
        &crate::db::ACQUIRE_WAIT,
    );
    write(
        &mut out,
        "firetower_db_acquire_timeouts_total",
        Kind::Counter,
        "Readiness probes that gave up waiting for a connection.",
        crate::db::ACQUIRE_TIMEOUTS.get(),
    );

    crate::limits::render(&mut out);
    scheduler(&mut out);

    out
}

/// What the clock is doing, and how long it is taking to do it.
fn scheduler(out: &mut String) {
    use crate::schedules;

    write(
        out,
        "firetower_scheduler_sweep_seconds",
        Kind::Counter,
        "Time spent in scheduler passes that actually ran. Idle passes on a second control \
         plane are counted separately and not timed.",
        &schedules::SWEEP_SECONDS,
    );
    write(
        out,
        "firetower_scheduler_sweep_last_seconds",
        Kind::Gauge,
        "How long the most recent pass took.",
        schedules::SWEEP_LAST.get() as f64 / 1000.0,
    );
    write(
        out,
        "firetower_scheduler_sweep_slow_total",
        Kind::Counter,
        "Passes that took longer than half the 60s interval. Past the whole interval the next \
         pass starts late and schedules stop being punctual.",
        schedules::SWEEP_SLOW.get(),
    );
    write(
        out,
        "firetower_scheduler_sweep_idled_total",
        Kind::Counter,
        "Passes that did nothing because another control plane holds the scheduler lock.",
        schedules::SWEEP_IDLED.get(),
    );
    write(
        out,
        "firetower_scheduler_triggers_total",
        Kind::Counter,
        "Due triggers looked at. Capped at 20 per pass, so read it with the backlog below.",
        schedules::TRIGGERS.get(),
    );
    write(
        out,
        "firetower_scheduler_runs_started_total",
        Kind::Counter,
        "Scheduled runs started.",
        schedules::STARTED.get(),
    );
    write(
        out,
        "firetower_scheduler_live_runs",
        Kind::Gauge,
        "Live runs walked by the last pass. The uncapped loop, and so what decides how long a \
         pass takes.",
        schedules::LIVE_RUNS.get(),
    );
    write(
        out,
        "firetower_scheduler_backlog",
        Kind::Gauge,
        "Triggers due and not yet taken. Rising without bound is the scheduler falling behind, \
         which the trigger count alone cannot show.",
        schedules::BACKLOG.get(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The format is the contract. A scrape that cannot parse this gets
    /// nothing, and the failure shows up as a blank dashboard rather than as
    /// an error anybody sees — so it is asserted rather than eyeballed.
    #[tokio::test]
    async fn the_exposition_parses_as_prometheus_text() {
        let db = crate::db::Db::open_for_test().await.unwrap();
        let out = render(&db);

        let mut named = std::collections::BTreeSet::new();
        let mut declared = std::collections::BTreeSet::new();
        for line in out.lines() {
            if let Some(rest) = line.strip_prefix("# HELP ") {
                let (name, help) = rest.split_once(' ').expect("# HELP names a metric");
                assert!(!help.trim().is_empty(), "{name} has an empty HELP");
                declared.insert(name.to_string());
            } else if let Some(rest) = line.strip_prefix("# TYPE ") {
                let (_, kind) = rest.split_once(' ').expect("# TYPE names a metric");
                assert!(
                    matches!(kind, "counter" | "gauge"),
                    "unexpected metric type {kind:?}"
                );
            } else {
                let (name, value) = line.rsplit_once(' ').expect("a sample is `name value`");
                value
                    .parse::<f64>()
                    .unwrap_or_else(|_| panic!("{name} has an unparseable value {value:?}"));
                // `_sum`/`_count` are samples of the metric declared above
                // them, so trim the suffix before checking it was declared.
                let base = name
                    .strip_suffix("_sum")
                    .or_else(|| name.strip_suffix("_count"))
                    .unwrap_or(name);
                named.insert(base.to_string());
            }
        }

        assert_eq!(
            named, declared,
            "every sample needs its HELP and TYPE, and vice versa"
        );
        // The two numbers A1 exists to make visible.
        assert!(declared.contains("firetower_db_pool_max"));
        assert!(declared.contains("firetower_db_pool_in_use"));
        assert!(declared.contains("firetower_db_org_share"));
    }

    #[test]
    fn seconds_render_as_seconds_however_they_are_counted() {
        let s = Seconds::new();
        s.record(Duration::from_millis(1500));
        s.record(Duration::from_millis(500));

        let mut out = String::new();
        write(&mut out, "x_seconds", Kind::Counter, "help", &s);
        assert!(out.contains("x_seconds_sum 2"), "{out}");
        assert!(out.contains("x_seconds_count 2"), "{out}");
    }

    /// Microseconds internally, so a great many short waits do not round away.
    #[test]
    fn many_short_waits_still_add_up() {
        let s = Seconds::new();
        for _ in 0..10_000 {
            s.record(Duration::from_micros(100));
        }
        assert_eq!(s.count(), 10_000);
        assert!(
            (s.sum_seconds() - 1.0).abs() < 1e-9,
            "ten thousand 100µs waits is one second, got {}",
            s.sum_seconds()
        );
    }
}
