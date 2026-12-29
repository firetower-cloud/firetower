//! Who reached what, and when.
//!
//! An SSE endpoint forwarded every organisation's events — session ids,
//! repository and branch names, and the prompts customers typed — to anybody
//! signed in, for four releases. It is fixed (`2dace56a`). Nobody can say
//! whether it was *exploited* or merely *exposed*, because nothing in this
//! control plane recorded that anyone reached it:
//!
//! * `TraceLayer::new_for_http()` in [`crate::build_router`] is taken with all
//!   defaults, and tower-http's defaults emit at `DEBUG`. The shipped filter
//!   is [`ft_core::LOG_FILTER`], which is `info`. **At the level this product
//!   ships at, no per-request line was written at all** — no method, no path,
//!   no principal;
//! * the handler logged nothing and counted nothing, and there is no metrics
//!   surface anywhere in this workspace to have counted it in;
//! * `session_acts` is a *write-side* audit — approved, interrupted,
//!   controlled, spoke. A read creates nothing there, deliberately, and this
//!   module keeps it that way (see **Not `session_acts`** below);
//! * `user_sessions.last_seen_at` is one mutable column the next request
//!   overwrites. It can say an account was active. It can never say through
//!   which door.
//!
//! This is the record. One line per API request, at `info`, naming the
//! principal, the organisation, the route and the outcome; and one line per
//! long-lived subscription, because the doors that stay open onto other
//! people's data are where the leak was and are worth naming on their own.
//!
//! # Why a log line and not a table
//!
//! Both shapes were on the table and a table is the one that looks more
//! serious. It is the wrong answer here, for four reasons in descending
//! order of how much they cost to be wrong about.
//!
//! **The record we most need is the one that has no organisation to file
//! under.** An unauthenticated request, a refused one, a caller probing a
//! route they have no session for — those are the rows an incident is about,
//! and none of them has an `Org`. Every org-bearing table in this database is
//! under the `org_isolation` policy and
//! `isolation::rls::every_org_bearing_table_is_under_a_policy` holds it there.
//! An access table would therefore need either a nullable `org_id` outside
//! that policy, or a second table for the unattributed rows. Both are a
//! tenant-bearing store with a hole in it, added by the facility whose job is
//! to detect tenant-bearing stores with holes in them. A log line has no
//! policy to be outside of.
//!
//! **A write on the request path is a new way for requests to fail.** This
//! runs on every call. An `INSERT` per request is a round trip added to the
//! cheapest endpoints, a connection taken from a pool that is already
//! rationed per organisation (`db::pool::Settings::per_org`), and a decision
//! nobody wants to have to make the day the database is slow: block the
//! request, or drop the record and lose the thing the table was for.
//! Answering "queue it in memory and flush in batches" is answering "build a
//! log", with a buffer that is lost on restart and a durability story that no
//! longer matches the one the table was chosen for. `tracing::info!` cannot
//! fail a request, cannot wait on a lock the database holds, and degrades —
//! under a filter that drops it, under a full disk — by not being written.
//!
//! **Retention.** A table that grows forever is an operational problem and a
//! data-protection one, and the fix is a new sweep, which is new code, a new
//! failure mode and a new thing to notice has stopped. A log line inherits
//! whatever rotation the deployment already has; nothing inside Firetower's
//! own storage grows because of this. See **Cost and retention** below.
//!
//! **Self-hosters.** No migration, no new dependency, no new configuration,
//! and nothing that breaks an existing deployment — the hardest standing
//! constraint on this programme, satisfied by having added nothing to run.
//!
//! **What that gives up, said plainly.** A table is queryable by the people
//! who need it with the SQL they already know, and it survives a container
//! whose logs go nowhere. That is a real loss and it is the strongest case
//! for the other shape. It is outweighed because a deployment with no log
//! sink has already decided not to keep operational records, and because the
//! table does not survive the failure it is being bought for anyway: if the
//! database is the thing lost, compromised or restored from a snapshot, so is
//! the audit that lives in it. An access record should not share a fate with
//! the store it is auditing.
//!
//! **Not through `TraceLayer` either**, which was the other half of the
//! choice. Its defaults can be raised to `info` — but what they carry is a
//! method and a URI. They cannot carry a principal or an organisation,
//! because neither exists until `auth::require` has resolved them *below* the
//! layer, and the URI they would carry is the whole URI, query string and
//! all. See **What is deliberately not recorded**. So the `TraceLayer` stays
//! exactly as it is, at `DEBUG`, for whoever wants timings; this is a
//! separate layer because it is a different record.
//!
//! **Not `session_acts`.** That table answers *what an operator did* — it
//! carries intent, it is written where a decision is made, and it is read as
//! a conversation's history. This answers *what was reached*, which is a
//! different question with a different cardinality by three orders of
//! magnitude. Folding a read log into an actor-intent table would make
//! `session_acts` unreadable and make this unaffordable.
//!
//! # What is recorded
//!
//! One `info` event on the target [`TARGET`], per API request, with:
//!
//! | field       | what it is                                                     |
//! |-------------|----------------------------------------------------------------|
//! | `method`    | `GET`, `POST`, … — from a fixed set.                           |
//! | `route`     | the matched route *template*, `/api/v1/sessions/{id}`.          |
//! | `status`    | the HTTP status the caller got. A refusal is a record.          |
//! | `principal` | `users.id` — the stable opaque id. `-` when nobody was named.  |
//! | `org`       | the organisation the request resolved. `-` when none.           |
//! | `via`       | `session`, `proxy`, `open`, or `none` for unidentified.         |
//! | `from`      | the caller's address, as the gate resolved it.                  |
//!
//! and one on the same target per long-lived subscription — see
//! [`subscribed`] — with `door`, `principal`, `org`, `via`, `session` and
//! `cursor`.
//!
//! **`principal` is `users.id` and not the username**, which is the one field
//! choice here worth arguing. `accounts::User::slug` says of the username
//! that it is "chosen by people and may yet become an email address"; an id
//! is stable across a rename and is not somebody's address sitting in a log
//! that may be shipped to a third-party sink. Incident response joins it back
//! to `users` in one query.
//!
//! **`route` is the template and not the path.** `/api/v1/sessions/{id}`
//! rather than `/api/v1/sessions/s_01J…`. It is the answer to "which route",
//! it aggregates, and — the part that matters — it contains nothing the
//! caller chose, so no reasoning is required about what a caller could put in
//! a path segment to get it written to a log. Where axum matched no template
//! the request's path is used instead, and that case is a route this router
//! does not serve.
//!
//! # What is deliberately not recorded
//!
//! **The query string. Never, on any path.** `auth::offered_token` accepts a
//! session token as `?t=…` for the two browser APIs that cannot set a header
//! — `EventSource` and `WebSocket` — which is to say on exactly the two doors
//! this module was written for. Its own comment says why: "a query string is
//! copied into access logs and browser history, and a credential should not
//! be in either." So the record is built from
//! [`Uri::path`](axum::http::Uri::path) and from a matched template, and
//! never from [`Uri::query`](axum::http::Uri::query) or from the whole URI.
//! `nothing_secret_reaches_the_record` plants a real token and reads the
//! rendered fields back.
//!
//! **Request and response bodies, and any part of them.** Nothing here
//! touches the body. Prompts, transcripts, diffs, file contents, secret
//! values and attachments therefore cannot appear by construction rather than
//! by a redaction list that the next endpoint forgets to join.
//!
//! **Headers.** No `Authorization`, no `Cookie`, no header at all. The
//! address in `from` is the gate's resolved [`auth::Caller`], not a header
//! echoed through.
//!
//! **Path parameters.** A session id, an artifact id, a secret's *name* — all
//! absent, because `route` is the template. This is a genuine loss: the
//! record says somebody read a session, not which one. It is the price of a
//! line that needs no argument about what a caller can write into it, and
//! `session` on a [`subscribed`] record buys back the case that matters most,
//! where the door stays open.
//!
//! # Cost and retention
//!
//! Per request: one `tracing::info!` with seven fields, no database, no
//! network, no allocation beyond cloning the matched template's `Arc<str>`
//! and the principal's id. The work is the subscriber's write.
//!
//! At a plausible rate for the multi-tenant deployment — call it 20 requests
//! a second sustained — that is about 1.7 million lines a day, roughly 400 MB
//! of JSON before compression and well under a tenth of that after it. A
//! self-hosted installation with one organisation on it runs orders of
//! magnitude below that: a few tens of thousands of lines a day, single-digit
//! megabytes.
//!
//! The same volume as a table is about 400 MB of heap and index a day, a
//! daily prune, a vacuum to actually return the pages, and 20 extra
//! transactions a second on the request path.
//!
//! **What prunes it: whatever already prunes the deployment's logs.** This
//! module adds no store, so nothing inside Firetower grows because of it and
//! there is nothing a self-hoster has to remember to run.
//!
//! That is only honest where the deployment prunes something, so it was made
//! true rather than assumed: `deploy/firetower.yml` — the file every
//! self-hosted installation runs — now caps the control plane's container log
//! at three 50 MB files and rotates it. Docker's `json-file` driver has no
//! size limit by default, so before that an installation's log grew until the
//! disk did, and this is the change that stops an access record from being a
//! regression for the people with the smallest machines. 150 MB is weeks of
//! history at the rate a single-organisation installation makes requests, and
//! the comment beside it says how to keep more or ship it elsewhere. The
//! hosted deployment keeps whatever its sink is configured for.
//!
//! **And nothing was added in front of it.** `deploy/Caddyfile` still has no
//! `log` directive, deliberately: a proxy's access log knows no principal and
//! no organisation, and it records the whole URI — which on the two doors
//! below carries a session token. The Caddyfile now says so where somebody
//! would go to add one.
//!
//! # What this does not cover
//!
//! Said here so it is a known gap rather than an assumed one:
//!
//! * **only the API router.** `/healthz`, `/readyz`, the embedded web
//!   application and the poster route are not recorded. The first two are a
//!   load balancer's traffic and would be most of the volume for none of the
//!   value; the others carry no tenant data. The preview and artifact doors
//!   at `crate::preview_first` are reached by hostname rather than by route
//!   and are a separate record;
//! * **a successful sign-in reads `principal=-`,** because the gate never
//!   admits `POST /api/v1/auth/login` — the handler is what checks the
//!   password. The attempt is recorded, with its address and its status; the
//!   name attaches from that session's next request onwards;
//! * **the record is written when the response begins, not when it ends.**
//!   For a stream that is what we want: an SSE connection held open for six
//!   hours is recorded in the first millisecond, and would otherwise be
//!   recorded only if the process lived long enough to see it close.

use crate::auth::{Principal, Via};
use crate::org::Org;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

/// Where every record here is published.
///
/// A target of its own, so that an operator who wants the access log and
/// nothing else has `RUST_LOG=warn,reached=info`, and so that a sink can
/// route it without parsing messages. It is **not** what switches the record
/// on: the shipped filter is [`ft_core::LOG_FILTER`], a bare level with no
/// target in it, so these pass under the default configuration. A facility
/// nobody switches on is what this replaces.
pub const TARGET: &str = "reached";

/// What a field with no value reads as.
///
/// A character rather than an empty string or a missing key, so that every
/// record has every field and a query over them never has to ask whether an
/// absent `org` means "no organisation" or "an older build".
const NONE: &str = "-";

/// What `via` reads as when nothing identified the request.
///
/// Distinct from [`Via::Open`], which is `FIRETOWER_AUTH=none` and *is* an
/// answer to who this is. This is the absence of one: a request the gate
/// refused, or one on a path the gate does not guard.
const UNIDENTIFIED: &str = "none";

/// The long-lived doors, named once.
///
/// One constant each rather than a string at each call site, because the
/// whole lesson of `2dace56a` is that two doors onto one bus drift apart when
/// each carries its own copy of something. These are what `door=` reads as,
/// and the set of them is the set of ways to hold a connection open onto
/// somebody's data.
pub mod door {
    /// `GET /api/v1/events/stream` — the SSE feed of session events. The one
    /// that leaked.
    pub const EVENTS: &str = "events/stream";
    /// `GET /api/v1/stream` — the multiplexed socket, opening.
    pub const SOCKET: &str = "stream";
    /// A `sessions` topic subscribed on that socket. Recorded separately from
    /// the socket because one socket carries many of them, started and
    /// stopped independently, and the socket's own record cannot say which.
    pub const SOCKET_SESSIONS: &str = "stream/sessions";
    /// A `conversation` topic subscribed on that socket.
    pub const SOCKET_CONVERSATION: &str = "stream/conversation";
    /// `GET /api/v1/sessions/{id}/conversation/stream` — one transcript, over
    /// SSE.
    pub const CONVERSATION: &str = "conversation/stream";
    /// `GET /api/v1/sessions/{id}/pty` — a shell in somebody's workspace.
    pub const TERMINAL: &str = "pty";
}

/// Where a subscription is resuming from.
///
/// A type rather than an `Option<i64>` so the record reads `cursor=live`
/// instead of `cursor=None` or a sentinel number, and so the two meanings
/// cannot be confused by whoever reads the line at two in the morning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursor {
    /// Live only, with no replay: the client asked for nothing it missed.
    Live,
    /// Everything after this sequence number or line number.
    After(i64),
}

impl std::fmt::Display for Cursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Live => f.write_str("live"),
            Self::After(n) => write!(f, "{n}"),
        }
    }
}

impl Cursor {
    /// A cursor a client supplied as an unsigned count.
    ///
    /// Saturating rather than wrapping: a client is free to send
    /// `from=18446744073709551615`, and a record that reported it as `-1`
    /// would be a record that lies about what was asked for.
    pub fn from_client(from: Option<u64>) -> Self {
        match from {
            None => Self::Live,
            Some(n) => Self::After(i64::try_from(n).unwrap_or(i64::MAX)),
        }
    }
}

/// What the gate learned about a request, left where [`record`] can read it.
///
/// **A shared cell rather than a request extension**, and the reason is
/// mechanical: the record is written *after* the response, by which time the
/// request — extensions and all — has been moved into the stack below.
/// [`record`] puts an empty one in on the way down and reads the handle it
/// kept on the way back up.
///
/// **Filled by `auth::require` and by nothing else.** One writer means there
/// is one place where "who is this" is decided and one place where it is
/// written down, which is the arrangement in which the two cannot disagree.
#[derive(Clone, Default)]
pub struct Noted(Arc<Mutex<Note>>);

#[derive(Default)]
struct Note {
    from: Option<IpAddr>,
    principal: Option<Arc<str>>,
    org: Option<Arc<str>>,
    via: Option<Via>,
}

impl Noted {
    /// Where the gate decided this request came from.
    ///
    /// Called at the top of `auth::require`, **before** any of its early
    /// returns, so a refused request carries an address as surely as an
    /// admitted one. It is the gate's resolved [`crate::auth::Caller`] —
    /// proxy-aware where a deployment configured that — rather than a second
    /// reading of the same headers here.
    pub(crate) fn came_from(request: &axum::extract::Request, address: IpAddr) {
        Self::on(request, |note| note.from = Some(address));
    }

    /// Who the gate decided this is.
    ///
    /// Called the moment `admit` answers, which is deliberately *before* the
    /// password and paywall doors: a 402 that cannot say who was refused is
    /// most of the way to no record at all.
    pub(crate) fn admitted(request: &axum::extract::Request, who: &Principal) {
        Self::on(request, |note| {
            note.principal = who.user.as_ref().map(|u| Arc::from(u.id.as_str()));
            note.org = who.org.as_ref().map(|o| Arc::from(o.as_str()));
            note.via = Some(who.via);
        });
    }

    /// Do something to the note on this request, if there is one.
    ///
    /// **Absent is not an error.** A handler driven directly by a test, or a
    /// tower stack assembled without [`record`], has no note; writing an
    /// access record is not a thing that may refuse a request, so the only
    /// correct behaviour is to do nothing. The lock is taken through
    /// `into_inner` for the same reason — a poisoned mutex must not turn a
    /// logging path into a panicking one.
    fn on(request: &axum::extract::Request, f: impl FnOnce(&mut Note)) {
        if let Some(noted) = request.extensions().get::<Noted>() {
            f(&mut noted.0.lock().unwrap_or_else(|e| e.into_inner()));
        }
    }

    fn read(&self) -> std::sync::MutexGuard<'_, Note> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// One line per API request: who reached which route, and what they got.
///
/// **Outside `auth::require` and inside nothing else.** Outside it, because a
/// request the gate *refuses* is the one an incident is most interested in,
/// and the gate returns those without calling the stack below — a layer
/// underneath would record only the requests that got through, which is the
/// half nobody needs to go looking for. Inside the router, because
/// [`axum::extract::MatchedPath`] is only in the extensions once routing has
/// happened.
///
/// The record goes out when the response begins rather than when its body
/// ends; see the module header for why that is what a stream needs.
pub async fn record(
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    // Cloned, not borrowed: the request is moved into the stack below and
    // these are read afterwards. `MatchedPath` is an `Arc<str>` inside and
    // `Method` is an enum for every method anybody sends, so neither of
    // these allocates on the ordinary path.
    let method = request.method().clone();
    let matched = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .cloned();
    // Only where nothing matched, which is a route this router does not
    // serve. The path and never the whole URI — see the module header.
    let unmatched = matched.is_none().then(|| request.uri().path().to_owned());

    let noted = Noted::default();
    request.extensions_mut().insert(noted.clone());

    let response = next.run(request).await;

    let note = noted.read();
    tracing::info!(
        target: TARGET,
        %method,
        route = matched
            .as_ref()
            .map(axum::extract::MatchedPath::as_str)
            .or(unmatched.as_deref())
            .unwrap_or(NONE),
        status = response.status().as_u16(),
        principal = note.principal.as_deref().unwrap_or(NONE),
        org = note.org.as_deref().unwrap_or(NONE),
        via = note.via.map_or(UNIDENTIFIED, named),
        from = %note.from.unwrap_or(crate::auth::Caller::UNKNOWN),
        "reached"
    );

    response
}

/// A long-lived door opened onto somebody's events.
///
/// **The cheap half with the highest value.** A request record says a stream
/// was opened; this says what was subscribed to and from which cursor, which
/// is the difference between "they connected" and "they asked for everything
/// since Tuesday". There are six of these doors — see [`door`] — and they are
/// the only places in the product where one call yields an unbounded amount
/// of somebody's data over an unbounded time.
///
/// One function rather than a `tracing::info!` at each site, for the reason
/// `api::stream::owns` is one function rather than two: the defect this whole
/// programme keeps finding is a thing present on one door and absent on its
/// twin, and six copies of a format string is six chances to write the fifth
/// one differently.
pub fn subscribed(who: &Principal, door: &'static str, session: Option<&str>, cursor: Cursor) {
    tracing::info!(
        target: TARGET,
        door,
        principal = who.user.as_ref().map_or(NONE, |u| u.id.as_str()),
        org = who.org.as_ref().map_or(NONE, Org::as_str),
        via = named(who.via),
        session = session.unwrap_or(NONE),
        %cursor,
        "subscribed"
    );
}

/// What a `via` reads as in a record.
///
/// A `match` rather than `Debug`, so the strings a log query is written
/// against are decided here and do not change when somebody renames a
/// variant.
fn named(via: Via) -> &'static str {
    match via {
        Via::Session => "session",
        Via::Proxy => "proxy",
        Via::Open => "open",
    }
}

/// **What this process recorded, read back under the filter that ships.**
///
/// Deliberately *not* `schedules::testing::Logged`, which is the nearest
/// thing and would be the obvious reuse. That one installs a bare registry
/// with no filter on it, so it collects a `DEBUG` event as happily as an
/// `INFO` one — and a test of this module built on it would stay green on a
/// build where the access record had been moved back to `debug`, which is
/// precisely the state this module exists to end. A guard must not share a
/// premise with the thing it guards, so this one carries a filter and
/// [`tests::the_filter_is_doing_something`] proves the filter is live.
#[cfg(test)]
pub(crate) mod testing {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::layer::SubscriberExt as _;

    /// One record, flattened to the parts a test asks about.
    #[derive(Clone, Debug)]
    pub(crate) struct Line {
        pub(crate) level: tracing::Level,
        pub(crate) target: String,
        pub(crate) message: String,
        pub(crate) fields: HashMap<String, String>,
    }

    impl Line {
        /// One field, or a failure naming what was there instead.
        pub(crate) fn field(&self, name: &str) -> &str {
            self.fields
                .get(name)
                .unwrap_or_else(|| panic!("no `{name}` on this record: {self:?}"))
        }
    }

    #[derive(Clone, Default)]
    pub(crate) struct Logged(Arc<Mutex<Vec<Line>>>);

    impl Logged {
        /// Every record emitted while `during` runs, **under
        /// [`ft_core::LOG_FILTER`]** — the string `ft-cli`'s `init_tracing`
        /// installs when nothing sets `RUST_LOG`.
        ///
        /// Built from that constant rather than from a copy of its value, so
        /// a change that lowered the shipped default to `warn` reddens every
        /// test here instead of leaving them green over a facility that no
        /// longer emits.
        ///
        /// Thread-scoped through `set_default` rather than installed
        /// globally: a `#[tokio::test]` polls its future on the thread that
        /// called it, and a global subscriber can be set once per process
        /// while this suite has thousands of tests.
        pub(crate) async fn shipped<F: std::future::Future>(during: F) -> (F::Output, Vec<Line>) {
            Self::under(ft_core::LOG_FILTER, during).await
        }

        /// The same, under a filter a test names. For the control.
        pub(crate) async fn under<F: std::future::Future>(
            filter: &str,
            during: F,
        ) -> (F::Output, Vec<Line>) {
            let (said, held) = Self::installed_under(filter);
            let out = during.await;
            drop(held);
            let lines = said.so_far();
            (out, lines)
        }

        /// The collector and the guard that installs it, for a test that has
        /// to **watch** records arrive rather than read them at the end.
        ///
        /// A websocket cannot be driven through `oneshot` — there is no
        /// connection for hyper to upgrade — so those tests run a real
        /// server and poll for what it recorded. Same filter, so they are
        /// the same claim as the rest.
        pub(crate) fn installed() -> (Self, tracing::subscriber::DefaultGuard) {
            Self::installed_under(ft_core::LOG_FILTER)
        }

        fn installed_under(filter: &str) -> (Self, tracing::subscriber::DefaultGuard) {
            let said = Self::default();
            let subscriber = tracing_subscriber::registry()
                .with(tracing_subscriber::EnvFilter::new(filter))
                .with(said.clone());
            (said, tracing::subscriber::set_default(subscriber))
        }

        /// What has been collected so far.
        pub(crate) fn so_far(&self) -> Vec<Line> {
            self.0.lock().unwrap().clone()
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

    struct Fields<'a> {
        message: &'a mut String,
        fields: &'a mut HashMap<String, String>,
    }

    impl tracing::field::Visit for Fields<'_> {
        /// Everything arrives here: the typed `record_*` methods all default
        /// to this one, so a single implementation reads a field whatever
        /// its type.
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
}

/// The access record, through the shipped router and the shipped gate.
///
/// **Driven through `crate::build_router` rather than by calling [`record`]
/// directly**, which is the whole of what makes these tests about the
/// product. The record depends on three things being wired together — the
/// layer being on the API router, the gate filling the note, and the layer
/// being *outside* the gate so a refusal is seen — and a test that called
/// the middleware with a hand-built `Principal` would pass identically on a
/// build where none of that had been done.
#[cfg(test)]
mod tests {
    use super::testing::{Line, Logged};
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use std::net::SocketAddr;
    use tower::ServiceExt as _;

    /// The two messages, which are the contract a log query is written
    /// against. Asserted by name so that rewording the prose cannot silently
    /// change them.
    const REACHED: &str = "reached";
    const SUBSCRIBED: &str = "subscribed";

    /// The address every request below arrives from. A documentation range,
    /// so it cannot be mistaken for a real one.
    const FROM: [u8; 4] = [203, 0, 113, 9];

    struct Fixture {
        app: axum::Router,
        accounts: crate::accounts::Accounts,
        /// The first administrator — the person these requests are made as.
        admin: ft_core::UserId,
        org: String,
    }

    /// An installation with one administrator on it, behind the real router.
    async fn fixture() -> Fixture {
        let (db, admin) = crate::db::Db::open_for_test_owned()
            .await
            .expect("a test database");
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let here = db.org().await.expect("the installation's organisation");
        let org = crate::org::Org::resolved(here.clone());

        let vault = Arc::new(crate::vault::Vault::new(
            db.pool().clone(),
            crate::vault::crypto::RootKey::generate(),
        ));
        let policy = crate::auth::Policy::signing_in();
        let sign_in = crate::auth::SignIn::opened(policy.clone(), db.pool().clone())
            .await
            .expect("the policy row the migration seeds");
        let state = crate::AppState {
            google: None,
            // A self-hoster: nothing sold, so the paywall refuses nobody.
            paywall: Default::default(),
            seats: Default::default(),
            names: crate::preview::Names::from_vault(&vault, &org),
            invitations: crate::invitations::Invitations::new(db.pool().clone()),
            access: crate::access::Access::new(db.pool().clone()),
            skills: crate::skills::Skills::new(db.pool().clone()),
            roles: crate::roles::Roles::new(db.pool().clone()),
            agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
            projects: crate::projects::Projects::new(db.pool().clone()),
            environments: crate::environments::Environments::new(db.pool().clone()),
            limits: crate::limits::Limits::new(db.pool().clone()),
            updates: crate::updates::Updates::new(db.pool().clone()),
            connections: crate::providers::Connections::opened(db.pool().clone())
                .await
                .expect("the git hosts"),
            policy: policy.clone(),
            sign_in,
            provisioning: Default::default(),
            billing: Default::default(),
            accounts: accounts.clone(),
            fleet: crate::fleet::Fleet::new(db.clone()),
            db: db.clone(),
            vault,
            key_source: "test".into(),
            home: std::env::temp_dir(),
            pending: Default::default(),
            renewals: Default::default(),
            forwards: Default::default(),
            previews: Default::default(),
            mail: Default::default(),
            public_url: "http://localhost:3000".into(),
            api_url: "http://localhost:4400".into(),
            machines: None,
            selling: None,
        };

        // **The first administrator's password came out of a file, so until
        // it is replaced the gate refuses them everything but four paths.**
        // A fixture that skipped this would get a 403 on every route below
        // and would be testing `permitted_while_locked` rather than the
        // record — which is how the first run of these tests failed, and is
        // worth leaving written down.
        let admin = ft_core::UserId::from_stored(admin);
        accounts
            .set_password(&org, &admin, "a password they chose")
            .await
            .expect("the administrator replaces the password from the file");

        Fixture {
            app: crate::build_router(state, true, policy, accounts.clone()),
            accounts,
            admin,
            org: here,
        }
    }

    impl Fixture {
        /// A session token for the administrator.
        async fn token(&self) -> String {
            self.accounts
                .open_session_for_test(&self.admin)
                .await
                .expect("a session")
        }

        /// One request through the shipped application.
        ///
        /// The body is dropped rather than read: one of these routes answers
        /// with an endless `text/event-stream`, and reading it to the end
        /// never returns.
        async fn call(&self, request: Request<Body>) -> StatusCode {
            let mut request = request;
            request
                .extensions_mut()
                .insert(axum::extract::ConnectInfo(SocketAddr::from((FROM, 44000))));
            self.app
                .clone()
                .oneshot(request)
                .await
                .expect("the application answered")
                .status()
        }
    }

    fn get(path: &str) -> axum::http::request::Builder {
        Request::builder().method("GET").uri(path)
    }

    /// Only this module's records, out of everything the process logged.
    fn records(said: &[Line]) -> Vec<&Line> {
        said.iter().filter(|l| l.target == TARGET).collect()
    }

    fn one_of(said: &[Line], message: &str) -> Line {
        let mut found = records(said).into_iter().filter(|l| l.message == message);
        let one = found
            .next()
            .unwrap_or_else(|| panic!("no `{message}` record at all. All of them: {said:?}"))
            .clone();
        assert!(
            found.next().is_none(),
            "more than one `{message}` record for one request: {said:?}"
        );
        one
    }

    // ── the record itself ──────────────────────────────────────────────────

    /// **One record, naming the right person and the right organisation.**
    ///
    /// Exactly one, which is half of what is being asserted: two records per
    /// request would double every count anybody draws from this and would
    /// mean the layer had been applied twice.
    #[tokio::test]
    async fn a_request_produces_one_record_naming_the_principal_and_the_organisation() {
        let fixture = fixture().await;
        let token = fixture.token().await;

        let (status, said) = Logged::shipped(
            fixture.call(
                get("/api/v1/auth/me")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "the request itself failed");

        let line = one_of(&said, REACHED);
        assert_eq!(line.level, tracing::Level::INFO);
        assert_eq!(line.field("method"), "GET");
        assert_eq!(line.field("route"), "/api/v1/auth/me");
        assert_eq!(line.field("status"), "200");
        assert_eq!(line.field("principal"), fixture.admin.as_str());
        assert_eq!(line.field("org"), fixture.org);
        assert_eq!(line.field("via"), "session");
        assert_eq!(line.field("from"), "203.0.113.9");
    }

    /// **A request nobody is behind is recorded, and recorded as such.**
    ///
    /// Silently is the state this replaces: the gate refused, wrote a
    /// `debug!` nothing at the shipped level ever sees, and the request left
    /// no trace. `via=none` is the field that distinguishes it from
    /// `via=open`, which is `FIRETOWER_AUTH=none` and *is* an answer.
    #[tokio::test]
    async fn an_unauthenticated_request_is_recorded_as_unidentified() {
        let fixture = fixture().await;

        let (status, said) =
            Logged::shipped(fixture.call(get("/api/v1/auth/me").body(Body::empty()).unwrap()))
                .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let line = one_of(&said, REACHED);
        assert_eq!(line.field("status"), "401");
        assert_eq!(line.field("principal"), NONE);
        assert_eq!(line.field("org"), NONE);
        assert_eq!(line.field("via"), UNIDENTIFIED);
        // The half that makes the record worth anything when nobody was
        // named: an address is all there is to go on.
        assert_eq!(line.field("from"), "203.0.113.9");
        assert_eq!(line.field("route"), "/api/v1/auth/me");
    }

    /// A request on a path the gate does not guard is recorded too.
    ///
    /// `POST /api/v1/auth/login` returns out of `auth::require` before it
    /// decides who anybody is, so this is the case the note has to survive
    /// an early return to cover. A failed sign-in attempt is exactly the
    /// thing an incident goes looking for.
    #[tokio::test]
    async fn a_sign_in_attempt_is_recorded_with_its_address() {
        let fixture = fixture().await;

        let (_, said) = Logged::shipped(
            fixture.call(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({"username": "admin", "password": "not-it"}).to_string(),
                    ))
                    .unwrap(),
            ),
        )
        .await;

        let line = one_of(&said, REACHED);
        assert_eq!(line.field("method"), "POST");
        assert_eq!(line.field("route"), "/api/v1/auth/login");
        assert_eq!(line.field("from"), "203.0.113.9");
        assert_eq!(line.field("via"), UNIDENTIFIED);
    }

    /// The route is the template, so a caller's own id is never in it.
    ///
    /// The bait is the id: `s_01nothing` is in the request and must not be
    /// in the record. A `route` built from `uri().path()` would carry it,
    /// and would carry whatever else a caller chose to put in a path.
    #[tokio::test]
    async fn the_route_is_the_template_and_not_the_path_the_caller_sent() {
        let fixture = fixture().await;
        let token = fixture.token().await;

        let (_, said) = Logged::shipped(
            fixture.call(
                get("/api/v1/sessions/s_01nothing")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            ),
        )
        .await;

        let line = one_of(&said, REACHED);
        assert_eq!(line.field("route"), "/api/v1/sessions/{id}");
        assert!(
            !format!("{line:?}").contains("s_01nothing"),
            "the caller's own path segment reached the record: {line:?}"
        );
    }

    // ── what must never be in it ───────────────────────────────────────────

    /// **Nothing secret reaches the record, asserted on the rendered line.**
    ///
    /// The bait is a real session token in the query string, which is where
    /// `auth::offered_token` accepts one for `EventSource` and `WebSocket` —
    /// which is to say on exactly the doors this module was written for. Its
    /// own comment is the requirement: "a query string is copied into access
    /// logs and browser history, and a credential should not be in either."
    ///
    /// **The attribution assertion is what stops this passing for the wrong
    /// reason.** Without it the test is green over a build that refused the
    /// request at the door and never had the token anywhere near a log. The
    /// record naming the administrator proves the `?t=` token was read,
    /// accepted, and still kept out of the line.
    #[tokio::test]
    async fn nothing_secret_reaches_the_record() {
        let fixture = fixture().await;
        let token = fixture.token().await;

        let (status, said) = Logged::shipped(
            fixture.call(
                get(&format!("/api/v1/events/stream?t={token}"))
                    // What makes `offered_token` read the query at all.
                    .header("accept", "text/event-stream")
                    .body(Body::empty())
                    .unwrap(),
            ),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "the token in the query string was not accepted, so this test \
             never had a secret to leak"
        );

        let line = one_of(&said, REACHED);
        assert_eq!(
            line.field("principal"),
            fixture.admin.as_str(),
            "the query token did not identify anybody, so nothing proves it \
             was ever read"
        );

        for record in records(&said) {
            let rendered = format!("{record:?}");
            assert!(
                !rendered.contains(&token),
                "a session token reached the access record: {rendered}"
            );
            assert!(
                !rendered.contains("t="),
                "the query string reached the access record: {rendered}"
            );
        }
    }

    /// An `Authorization` header is not echoed into the record either.
    ///
    /// **The first assertion is bait and the rest is the test.** Written
    /// with only the two negatives, this was green against a build that
    /// recorded nothing at all — a mutation run that moved both records to
    /// `debug` reddened twelve of its neighbours and left this one passing,
    /// because there was no line for a token to be in. A negative assertion
    /// passes against an empty fixture; naming the person first is what
    /// makes the absence mean something.
    #[tokio::test]
    async fn the_authorization_header_reaches_no_record() {
        let fixture = fixture().await;
        let token = fixture.token().await;

        let (_, said) = Logged::shipped(
            fixture.call(
                get("/api/v1/auth/me")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            ),
        )
        .await;

        assert_eq!(
            one_of(&said, REACHED).field("principal"),
            fixture.admin.as_str(),
            "no record named this person, so there is nothing here for a \
             bearer token to have stayed out of"
        );

        let rendered = format!("{:?}", records(&said));
        assert!(
            !rendered.contains(&token) && !rendered.contains("Bearer"),
            "a bearer token reached the access record: {rendered}"
        );
    }

    // ── it is on at the level that ships ───────────────────────────────────

    /// **The control for every test above.**
    ///
    /// Each of them collects under [`ft_core::LOG_FILTER`] and asserts a
    /// record arrived — which proves nothing unless the filter is actually
    /// being applied. A collector with no filter would pass them all with
    /// the record emitted at `debug`, which is the state this module exists
    /// to end and exactly the shape of defect `AGENTS.md` names: a check
    /// that passes while checking nothing.
    ///
    /// So: the same target, one event at `info` and one at `debug`, under
    /// the shipped filter. One arrives and one does not.
    #[tokio::test]
    async fn the_filter_is_doing_something() {
        let (_, said) = Logged::shipped(async {
            tracing::info!(target: TARGET, "at info");
            tracing::debug!(target: TARGET, "at debug");
        })
        .await;

        let seen: Vec<&str> = records(&said).iter().map(|l| l.message.as_str()).collect();
        assert_eq!(
            seen,
            vec!["at info"],
            "the shipped filter let a `debug` event through, so every \
             assertion that a record arrives under it is worthless"
        );
    }

    /// And the level this module emits at is the one that survives it.
    ///
    /// Stated separately from the tests above because they would also pass
    /// with the record at `warn` or `error`, and a `warn` per request is a
    /// different product decision that should have to be made on purpose.
    #[tokio::test]
    async fn the_record_is_info_and_not_louder() {
        let fixture = fixture().await;
        let (_, said) =
            Logged::shipped(fixture.call(get("/api/v1/auth/me").body(Body::empty()).unwrap()))
                .await;
        assert_eq!(one_of(&said, REACHED).level, tracing::Level::INFO);
    }

    // ── the long-lived doors ───────────────────────────────────────────────

    /// **The door that leaked, recording a subscription.**
    ///
    /// Who, in which organisation, at what cursor — and `cursor=live`
    /// rather than a sentinel, because a client that asked for no history is
    /// a different event from one that asked for everything since a
    /// sequence number.
    #[tokio::test]
    async fn the_event_stream_records_who_subscribed_and_from_where() {
        let fixture = fixture().await;
        let token = fixture.token().await;

        let (status, said) = Logged::shipped(
            fixture.call(
                get("/api/v1/events/stream")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let line = one_of(&said, SUBSCRIBED);
        assert_eq!(line.level, tracing::Level::INFO);
        assert_eq!(line.field("door"), door::EVENTS);
        assert_eq!(line.field("principal"), fixture.admin.as_str());
        assert_eq!(line.field("org"), fixture.org);
        assert_eq!(line.field("via"), "session");
        assert_eq!(line.field("cursor"), "live");
    }

    /// A client resuming says where from, and the record says so.
    ///
    /// The bait is `Last-Event-ID: 4712`. "Connected" and "asked for
    /// everything since sequence 4712" are different incidents and the
    /// record has to be able to tell them apart.
    #[tokio::test]
    async fn a_resuming_subscription_records_its_cursor() {
        let fixture = fixture().await;
        let token = fixture.token().await;

        let (_, said) = Logged::shipped(
            fixture.call(
                get("/api/v1/events/stream")
                    .header("authorization", format!("Bearer {token}"))
                    .header("last-event-id", "4712")
                    .body(Body::empty())
                    .unwrap(),
            ),
        )
        .await;

        assert_eq!(one_of(&said, SUBSCRIBED).field("cursor"), "4712");
    }

    // ── the two websocket doors, over a real socket ───────────────────────
    //
    // `oneshot` cannot drive these. `WebSocketUpgrade` needs hyper's
    // `OnUpgrade` in the extensions and there is no connection to put one
    // there, so the extractor answers 426 and the handler is never reached —
    // which the first version of these tests discovered by asserting on the
    // status rather than only on the record. So: a real listener, a real
    // handshake, and frames written by hand. No new dependency for a client
    // that sends two frames.

    /// A text frame, client to server.
    ///
    /// Masked with a key of zeroes, which is legal — RFC 6455 requires the
    /// mask bit and a four-byte key, and says nothing about the key being
    /// unpredictable in a direction nobody is reading. The payloads here are
    /// under 126 bytes, so the one-byte length is the whole of it.
    fn text_frame(payload: &str) -> Vec<u8> {
        let bytes = payload.as_bytes();
        assert!(bytes.len() < 126, "this encoder only does short frames");
        let mut frame = vec![0x81, 0x80 | bytes.len() as u8, 0, 0, 0, 0];
        frame.extend_from_slice(bytes);
        frame
    }

    /// The shipped application on a real port, with connection information,
    /// as `crate::serve` starts it.
    async fn served(app: axum::Router) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("a port");
        let address = listener.local_addr().expect("the port it took");
        tokio::spawn(async move {
            let _ = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        });
        address
    }

    /// Open a websocket to `path` and return the connected stream.
    ///
    /// Panics unless the server answered `101`, so a test cannot pass over a
    /// handshake that was refused.
    async fn upgraded(address: SocketAddr, path: &str) -> tokio::net::TcpStream {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let mut socket = tokio::net::TcpStream::connect(address)
            .await
            .expect("the server is listening");
        let handshake = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {address}\r\n\
             Connection: Upgrade\r\n\
             Upgrade: websocket\r\n\
             Sec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        );
        socket
            .write_all(handshake.as_bytes())
            .await
            .expect("the handshake went out");

        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            let read = socket.read(&mut byte).await.expect("an answer");
            assert_ne!(read, 0, "the server hung up during the handshake");
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head).to_string();
        assert!(
            head.starts_with("HTTP/1.1 101"),
            "the upgrade was refused, so this test never reached the \
             handler: {head}"
        );
        socket
    }

    /// Wait for a record `wanted` accepts, or give up loudly.
    ///
    /// A poll rather than a fixed sleep: the server is a task on this same
    /// thread and the record arrives when it next runs, which is promptly
    /// but not synchronously. The budget is generous because a timeout here
    /// should mean "it was never recorded", not "the machine was busy".
    async fn awaited(said: &Logged, what: &str, wanted: impl Fn(&Line) -> bool) -> Line {
        for _ in 0..200 {
            if let Some(found) = said
                .so_far()
                .into_iter()
                .find(|l| l.target == TARGET && wanted(l))
            {
                return found;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("no {what} was recorded. All of them: {:?}", said.so_far());
    }

    /// The websocket records the socket opening, as its twin records the
    /// stream opening.
    ///
    /// One door checked and its twin not is the shape of defect this whole
    /// programme keeps finding — `2dace56a` was exactly that — so the twin
    /// has its own test rather than being assumed to follow.
    #[tokio::test]
    async fn the_websocket_records_the_socket_opening() {
        let fixture = fixture().await;
        let token = fixture.token().await;
        let address = served(fixture.app.clone()).await;

        let (said, _held) = Logged::installed();
        let _socket = upgraded(address, &format!("/api/v1/stream?t={token}")).await;

        let line = awaited(&said, "socket", |l| l.message == SUBSCRIBED).await;
        assert_eq!(line.field("door"), door::SOCKET);
        assert_eq!(line.field("principal"), fixture.admin.as_str());
        assert_eq!(line.field("org"), fixture.org);
        assert_eq!(line.field("via"), "session");

        // And the token that opened it is in none of the records, on the one
        // door where a token legitimately travels in the query string.
        let rendered = format!("{:?}", said.so_far());
        assert!(
            !rendered.contains(&token),
            "a session token reached the access record: {rendered}"
        );
    }

    /// **A subscription on that socket is its own record, with its cursor.**
    ///
    /// The highest-value half of this ticket. One socket now carries many
    /// subscriptions, started and stopped independently, so the connection
    /// record says "they opened a socket" and nothing about what came down
    /// it. The bait is `from: 99` — a client asking for everything since
    /// sequence 99 is a different event from a tab reconnecting, and only
    /// this record can tell them apart.
    #[tokio::test]
    async fn a_topic_subscribed_on_the_socket_records_its_own_cursor() {
        use tokio::io::AsyncWriteExt as _;

        let fixture = fixture().await;
        let token = fixture.token().await;
        let address = served(fixture.app.clone()).await;

        let (said, _held) = Logged::installed();
        let mut socket = upgraded(address, &format!("/api/v1/stream?t={token}")).await;
        socket
            .write_all(&text_frame(r#"{"t":"sub","topic":"sessions","from":99}"#))
            .await
            .expect("the frame went out");

        let line = awaited(&said, "topic subscription", |l| {
            l.fields.get("door").map(String::as_str) == Some(door::SOCKET_SESSIONS)
        })
        .await;
        assert_eq!(line.message, SUBSCRIBED);
        assert_eq!(line.level, tracing::Level::INFO);
        assert_eq!(line.field("principal"), fixture.admin.as_str());
        assert_eq!(line.field("org"), fixture.org);
        assert_eq!(line.field("cursor"), "99");
    }

    /// A conversation subscription names the session it is for.
    ///
    /// Its twin above subscribes to a topic with no session; this one has
    /// the id, and the id is the whole of what makes the record useful —
    /// "somebody opened a transcript" is not an answer to whose.
    #[tokio::test]
    async fn a_conversation_subscribed_on_the_socket_names_the_session() {
        use tokio::io::AsyncWriteExt as _;

        let fixture = fixture().await;
        let token = fixture.token().await;
        let address = served(fixture.app.clone()).await;

        let (said, _held) = Logged::installed();
        let mut socket = upgraded(address, &format!("/api/v1/stream?t={token}")).await;
        socket
            .write_all(&text_frame(
                r#"{"t":"sub","topic":"conversation","id":"s_01nothing"}"#,
            ))
            .await
            .expect("the frame went out");

        let line = awaited(&said, "conversation subscription", |l| {
            l.fields.get("door").map(String::as_str) == Some(door::SOCKET_CONVERSATION)
        })
        .await;
        assert_eq!(line.field("session"), "s_01nothing");
        assert_eq!(line.field("principal"), fixture.admin.as_str());
        // No `from` was sent, and a subscription that replays nothing says
        // so rather than reporting a cursor of zero.
        assert_eq!(line.field("cursor"), "live");
    }

    /// The terminal — a shell in somebody's workspace — records its door.
    ///
    /// The session does not exist, and that is the point: the record is
    /// written before the upgrade is driven, so an attempt on an id somebody
    /// guessed is recorded rather than only the ones that work.
    #[tokio::test]
    async fn the_terminal_records_the_door_it_is() {
        let fixture = fixture().await;
        let token = fixture.token().await;
        let address = served(fixture.app.clone()).await;

        let (said, _held) = Logged::installed();
        let _socket = upgraded(
            address,
            &format!("/api/v1/sessions/s_01nothing/pty?t={token}"),
        )
        .await;

        let line = awaited(&said, "terminal", |l| {
            l.fields.get("door").map(String::as_str) == Some(door::TERMINAL)
        })
        .await;
        assert_eq!(line.field("session"), "s_01nothing");
        assert_eq!(line.field("principal"), fixture.admin.as_str());
        assert_eq!(line.field("org"), fixture.org);
    }

    // ── the pure parts ─────────────────────────────────────────────────────

    /// A cursor too large for the record's own type saturates rather than
    /// wrapping. `u64::MAX as i64` is `-1`, and a record reporting a resume
    /// from `-1` would be describing a request nobody made.
    #[test]
    fn an_absurd_client_cursor_is_reported_as_the_largest_one() {
        assert_eq!(Cursor::from_client(None), Cursor::Live);
        assert_eq!(Cursor::from_client(Some(7)), Cursor::After(7));
        assert_eq!(
            Cursor::from_client(Some(u64::MAX)),
            Cursor::After(i64::MAX),
            "wrapped instead of saturating"
        );
        assert_eq!(Cursor::Live.to_string(), "live");
        assert_eq!(Cursor::After(7).to_string(), "7");
    }
}
