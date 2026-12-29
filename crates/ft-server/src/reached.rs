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
//! | `via`       | `session`, `proxy`, `open`, `signing-in`, or `none`.             |
//! | `from`      | the caller's address, as the gate resolved it.                  |
//!
//! and one on the same target per long-lived subscription — see
//! [`subscribed`] — with `door`, `principal`, `org`, `via`, `session` and
//! `cursor`.
//!
//! **`via=signing-in` is its own answer**, and it is there because sixteen
//! paths return out of `auth::require` before it decides who anybody is —
//! signing in cannot require being signed in. Five of them *are* the
//! sign-in, and on a `code+password` or Google installation they are every
//! way in, so without something they would record every successful sign-in
//! as `principal=-`. The five handlers that mint a session name the person
//! themselves through [`Noted::signed_in`]; `signing-in` rather than
//! `session` because no session was presented on that request, one was
//! produced by it.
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
//! caller chose. Where axum matched no template it is [`NO_ROUTE`], a
//! constant, and never the path.
//!
//! # Every field is bounded, and most carry nothing a caller wrote
//!
//! **This is the rule, and it is the one to read before adding a field.**
//! Two defects came out of not having written it down, and both were found
//! by driving the product rather than by reading it:
//!
//! * a **session token sent as a path parameter** was written to the record
//!   verbatim, as `session=`. The argument for logging the matched route
//!   rather than the URI was to keep secrets out, and a path parameter
//!   walked straight past it — because the rule had been applied to one
//!   field instead of to the class;
//! * a `sub` frame carrying a **200 KB `id`** wrote 200 KB. Fifty of them
//!   wrote 4.9 MiB in 0.54 seconds, which rolls a 150 MB log away in about
//!   seventeen seconds. Any ordinary user could have done it. **The facility
//!   built to preserve evidence of an incident could be used to destroy
//!   evidence of an incident**, faster than anybody could notice, at the
//!   moment it mattered most — which is worse than the gap this module was
//!   written to close, because that gap could not be opened on purpose.
//!
//! So, for every field in every record here, one of three things is true,
//! and **a new field has to be one of them**:
//!
//! 1. **The control plane minted it.** `principal`, `org`, `status`, `from`,
//!    `cursor`, `budget`. Bounded by what minted it.
//! 2. **It comes from a fixed set named in this module.** `method` through
//!    [`method_of`], `via` through [`named`], `route` from the router's own
//!    templates, `door` from [`door`]. A value outside the set is
//!    [`UNRECOGNISED`], not the value.
//! 3. **It is checked against the format of something the control plane
//!    mints, and written only if it matches.** This is `session`, the only
//!    field in any record carrying a value a caller chose.
//!    [`ft_core::SessionId::well_formed`] is the question — asked where ids
//!    are minted, not restated here — and [`Minted`] is the only place it is
//!    consulted, inside [`subscribed`], so no call site can route around it.
//!    An identifier longer than its own format allows is not a long
//!    identifier; it is not an identifier.
//!
//! **There is no truncation rule, deliberately.** Truncating would mean a
//! largest-allowed-length to argue about, an ellipsis to get wrong, and a
//! prefix of a caller's bytes still written. A value that is not one of ours
//! is replaced by a constant, so the size of a record never depends on what
//! anybody sent.
//!
//! **What that makes true, measured rather than asserted.** The longest
//! record the product writes is 286 bytes, and
//! `an_ordinary_request_costs_what_the_header_says` holds the figure the
//! retention arithmetic below is built on rather than leaving it in prose. `no_record_is_longer_than_its
//! _ceiling` drives every door with 200 KB in every position a caller
//! controls — path parameter, query, header, body, frame id, resume cursor —
//! and holds every record under 1 KB; it is the standing guard, and a field
//! fed from any of those sources reddens it without anybody remembering this
//! section. The flood above now writes 14,544 bytes rather than 4.9 MiB.
//!
//! **And a bound on size is not a bound on rate.** A request costs a round
//! trip and one record; a frame on an open socket costs nothing, so a `sub`
//! in a loop is a different shape and needs its own answer. [`Allowance`] is
//! it: [`SUBSCRIPTIONS`] subscription records per connection per [`WINDOW`],
//! with the number that went unrecorded reported when the window turns over
//! and when the connection closes, so the count is never lost. The request
//! path needs no equivalent — one request is one record of fixed size, which
//! is the shape of every access log there has ever been, and what bounds it
//! is the request rate rather than this module.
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
//! rendered line back.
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
//! where the door stays open — through rule 3 above, which is what makes it
//! safe to buy back.
//!
//! **A path parameter that is not a well-formed session id.** On the
//! subscription doors the `{id}` position is written only when it is shaped
//! like an id this control plane minted. A session *token* in that position
//! — 32 characters, mixed case, no prefix — reads [`UNRECOGNISED`], and so
//! does 200 KB of anything. The record still names the person, the
//! organisation and the door, so an attempt on a guessed or pasted id is
//! visible; what it was is not.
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
//! * **only the API namespace.** `/healthz`, `/readyz`, the embedded web
//!   application and the poster route are not recorded. The first two are a
//!   load balancer's traffic and would be most of the volume for none of the
//!   value; the others carry no tenant data. The preview and artifact doors
//!   at `crate::preview_first` are reached by hostname rather than by route
//!   and are a separate record;
//! * **a probe is identified by address and not by principal.** [`probe`]
//!   runs on the fallback, where the gate does not and must not — naming
//!   the caller would mean a database lookup on an unmatched path. See
//!   [`NO_ROUTE`], which also says why the record does not carry the path
//!   that was probed for;
//! * **a subscription on the socket records no outcome.** The four HTTP
//!   doors carry theirs on the paired `reached` record, as its status; a
//!   `sub` frame is not a request and has none, so a refused subscription
//!   and a served one read the same. What was *asked for* is recorded,
//!   which is what this was reached for;
//! * **`signup` and `organizations` name nobody.** Both create an account
//!   without opening a session, so neither has a principal at the moment it
//!   is recorded. They are two of the sixteen unguarded paths; the five
//!   that sign somebody in are covered;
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

/// What `via` reads as on the request that signs somebody in.
///
/// Distinct from `session`, which means a session was *presented*. Here one
/// was produced: the request arrived with no credential the gate could read,
/// a handler checked a password or a code, and the person is known only
/// because of what that handler did.
const SIGNING_IN: &str = "signing-in";

/// What `via` reads as when nothing identified the request.
///
/// Distinct from [`Via::Open`], which is `FIRETOWER_AUTH=none` and *is* an
/// answer to who this is. This is the absence of one: a request the gate
/// refused, or one on a path the gate does not guard.
const UNIDENTIFIED: &str = "none";

/// What a caller-supplied value reads as when it is not what it claims to be.
///
/// **Fixed text, so the size of a record never depends on what anybody
/// sent.** That is the whole of the bound in the **Length** section of the
/// module header: there is no truncation rule to get wrong, no ellipsis, and
/// no largest-allowed-value to argue about, because a value that is not one
/// of ours is not written at all.
const UNRECOGNISED: &str = "(unrecognised)";

/// What `route` reads as when nothing matched.
///
/// **A constant and not the path the caller sent**, and the reasoning is
/// worth having in full because it costs something real.
///
/// Probing for routes a deployment does not have is exactly what an access
/// record is for, and [`probe`] exists so that it leaves one — this used to
/// be dead code, because `Router::layer` wraps only the routes the API
/// router registered and everything else fell through to `web::serve`
/// outside the layer. So `/api/v1/admin/secrets` produced **no record at
/// all**, which is the one request an incident most wants to count.
///
/// It now produces one. What that record does *not* say is which
/// non-existent path was asked for, and that is deliberate:
///
/// * a path is a string a caller writes, and [`Uri`](axum::http::Uri) will
///   carry 64 KiB of it. Recording it is the same amplification
///   [`Allowance`] exists to stop, reached over plain HTTP instead of a
///   socket — bounding it would mean a truncation rule, a character class,
///   and an argument about whether 32 characters of somebody's credential
///   is better than 64;
/// * **nothing was reached.** A 404 returned no data, so the record's own
///   question — who reached what — is answered by *nothing*, and the part
///   that remains is who and from where, which is recorded;
/// * the scan is still visible and still countable: a hundred `(no route)`
///   records from one address in a minute is the signal, and it is the
///   signal whether or not the paths are in it.
///
/// What is given up: an incident can see that somebody swept the API
/// namespace, and cannot see what they swept it for.
const NO_ROUTE: &str = "(no route)";

/// A method this control plane serves, or a constant.
///
/// **HTTP's method is a token, and a token is whatever the caller typed.**
/// An extension method reaches a registered path, gets 405 from axum's
/// method router, and is recorded — so without this it is one more field a
/// caller fills in, bounded only by how much of a request line hyper will
/// buffer. The standard set is `http`'s, which is the set this API
/// registers; anything else is not a method we serve and is not worth its
/// own bytes.
fn method_of(method: &axum::http::Method) -> &'static str {
    use axum::http::Method;
    match *method {
        Method::GET => "GET",
        Method::POST => "POST",
        Method::PUT => "PUT",
        Method::PATCH => "PATCH",
        Method::DELETE => "DELETE",
        Method::HEAD => "HEAD",
        Method::OPTIONS => "OPTIONS",
        Method::CONNECT => "CONNECT",
        Method::TRACE => "TRACE",
        _ => UNRECOGNISED,
    }
}

/// A session id on its way into a record, written only if it is one.
///
/// **The one field in any record that carries a value a caller chose**, and
/// therefore the one that needs a rule. Three things arrive in this position
/// and only the first is an identifier:
///
/// * `s_01jq…` — a session id, 28 characters, which is what a client sends;
/// * `aB3dEfGh…` — a **session token**, which is what a client sends when
///   somebody has pasted a credential into a path segment or is probing to
///   see where one lands. 32 characters of mixed case, no underscore. This
///   reached a log verbatim through `GET /sessions/{id}/pty` and is the
///   reason this type exists;
/// * 200 KB of anything, from a `sub` frame on the socket, which is not an
///   identifier and is not a long identifier either — it is an attempt to
///   roll the log away. See [`Allowance`].
///
/// [`ft_core::SessionId::well_formed`] is the question, asked where ids are
/// minted rather than restated here, and this is the only place it is
/// consulted — so no call site can hand [`subscribed`] an unchecked string
/// by passing it a different way.
///
/// Public because the module header names it as the whole of rule 3 and a
/// reader following that rule should be able to reach it, not because
/// anything outside this module constructs one — [`subscribed`] is the only
/// caller, deliberately.
pub struct Minted<'a>(pub Option<&'a str>);

impl std::fmt::Display for Minted<'_> {
    /// **Three answers, not two.** *This door has no session* and *this is
    /// not a session id* are different facts and must not render the same:
    /// `/events/stream` and the `sessions` topic carry no session at all,
    /// and reporting them as `(unrecognised)` would say a caller sent
    /// something unusable when they sent nothing. The first version did
    /// exactly that, by wrapping the no-value marker and letting it fail the
    /// check — a value standing in for a question it only happened to
    /// agree with.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            None => f.write_str(NONE),
            Some(id) if ft_core::SessionId::well_formed(id) => f.write_str(id),
            Some(_) => f.write_str(UNRECOGNISED),
        }
    }
}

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
    /// Already rendered, because two things fill it and they are not both a
    /// [`Via`]: the gate admitting somebody, and a handler that has just
    /// *created* the session the gate could not find. See [`SIGNING_IN`].
    via: Option<&'static str>,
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
            note.via = Some(named(who.via));
        });
    }

    /// Who this request turned out to be, where the gate could not say.
    ///
    /// **Sixteen paths return out of `auth::require` before it decides who
    /// anybody is**, because signing in cannot require being signed in —
    /// and five of them *are* the sign-in. On a deployment using
    /// `code+password` or Google that is not an edge case, it is the main
    /// way in, so without this every successful sign-in on it is recorded
    /// as `principal=-`: an account was created or entered and the record
    /// cannot say whose.
    ///
    /// Called by the five handlers in `api::auth` that mint a session,
    /// after the credential has been checked and the session opened. Not a
    /// shared helper on the way to `Accounts::open_session`, deliberately:
    /// `api::auth` has two standing tests warning that such a helper is
    /// where policy accretes and starts deciding things for ways it was
    /// never written for. The guard against the five drifting apart is
    /// `tests::every_sign_in_says_who_signed_in`, which reads the call
    /// sites.
    ///
    /// `via` is `signing-in` rather than `session`: no session was
    /// presented on this request, one was produced by it, and a record that
    /// said otherwise would be a value standing in for a question it only
    /// happens to agree with.
    pub fn signed_in(&self, user: &crate::accounts::User, org: Option<&Org>) {
        let mut note = self.read();
        note.principal = Some(Arc::from(user.id.as_str()));
        note.org = org.map(|o| Arc::from(o.as_str()));
        note.via = Some(SIGNING_IN);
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

/// Picked up by the five handlers that sign somebody in.
///
/// **Infallible, and a default when the layer is absent.** A handler driven
/// directly by a test, or a tower stack assembled without [`record`], has no
/// note — and writing an access record is not a thing that may refuse a
/// request, so the only correct behaviour is a note nothing reads. A
/// rejecting extractor here would turn the absence of a log into a 500.
impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Noted {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _: &S,
    ) -> Result<Self, Self::Rejection> {
        Ok(parts.extensions.get::<Noted>().cloned().unwrap_or_default())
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
    // **Nothing read off the request here is a string the caller wrote.**
    // The method is matched down to a fixed set, and the route is the
    // template the router matched — ours either way, and the whole reason a
    // request record has a size that does not depend on what was sent. The
    // path, the query, the headers and the body are all read by nothing.
    //
    // Cloned, not borrowed: the request is moved into the stack below and
    // the template is read afterwards. `MatchedPath` is an `Arc<str>`
    // inside, so this does not allocate.
    let method = method_of(request.method());
    let matched = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .cloned();

    let noted = Noted::default();
    request.extensions_mut().insert(noted.clone());

    let response = next.run(request).await;

    let note = noted.read();
    tracing::info!(
        target: TARGET,
        method,
        route = matched
            .as_ref()
            .map(axum::extract::MatchedPath::as_str)
            .unwrap_or(NO_ROUTE),
        status = response.status().as_u16(),
        principal = note.principal.as_deref().unwrap_or(NONE),
        org = note.org.as_deref().unwrap_or(NONE),
        via = note.via.unwrap_or(UNIDENTIFIED),
        from = %note.from.unwrap_or(crate::auth::Caller::UNKNOWN),
        "reached"
    );

    response
}

/// One line for a request that matched no route at all.
///
/// **The fallback is outside [`record`]**, and has to be: the layer that
/// records is on the API router, so it wraps the routes that router
/// registered and nothing else. Everything unmatched goes to the shipped
/// fallback, `web::serve`, which is where a probe of `/api/v1/admin/secrets`
/// landed — unrecorded, which is the one request an incident most wants to
/// count. This wraps that fallback instead.
///
/// **Only `/api/`.** Below it is the web application: every page load drags
/// a dozen asset requests behind it, none of them tenant data and all of
/// them volume. The API namespace is the surface worth watching.
///
/// **`principal` is always `-` here, and is not a gap to be closed later.**
/// The gate does not run on the fallback and must not: it would answer 401
/// to the browser fetching the application. Naming the caller would mean a
/// database lookup on an unmatched, unauthenticated path — handing anybody
/// who can open a socket a way to make this control plane do work, which is
/// a worse trade than the name is worth. A probe of a route that *does*
/// exist is matched, gated, and named.
///
/// **So the address is the whole of what identifies a probe, and it has to
/// be the caller's.** This read the peer at first, because the objection
/// above — that resolving who somebody is needs a lookup below this layer —
/// is true of a *principal* and not of an *address*:
/// [`Policy::client_address`](crate::auth::Policy) is synchronous header
/// arithmetic that refuses the header unless the peer is inside a trusted
/// block. Reading the peer instead meant that behind a load balancer — on
/// Firetower Cloud, and on every `tls`-profile installation — every scanner
/// on the internet collapsed to one address, in the records that exist to
/// count them. With the path deliberately absent from a probe record (see
/// `NO_ROUTE`, below), that left a counter and nothing else.
///
/// `Caller::resolved` is the same function the gate uses, which is what
/// stops the two reading it differently again.
pub async fn probe(
    axum::extract::State(policy): axum::extract::State<crate::auth::Policy>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    if !request.uri().path().starts_with("/api/") {
        return next.run(request).await;
    }

    let method = method_of(request.method());
    let from = crate::auth::Caller::resolved(&policy, &request);
    let response = next.run(request).await;

    tracing::info!(
        target: TARGET,
        method,
        route = NO_ROUTE,
        status = response.status().as_u16(),
        principal = NONE,
        org = NONE,
        via = UNIDENTIFIED,
        from = %from.0,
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
/// **`session` is the one caller-supplied field in any record**, and it goes
/// through [`Minted`] here rather than at the call sites — so a door added
/// next spring cannot hand this an unchecked string by reaching for a
/// different function.
pub fn subscribed(who: &Principal, door: &'static str, session: Option<&str>, cursor: Cursor) {
    tracing::info!(
        target: TARGET,
        door,
        principal = who.user.as_ref().map_or(NONE, |u| u.id.as_str()),
        org = who.org.as_ref().map_or(NONE, Org::as_str),
        via = named(who.via),
        session = %Minted(session),
        %cursor,
        "subscribed"
    );
}

/// How many subscription records one connection may write inside a
/// [`WINDOW`].
///
/// Generous against what a client does and strict against what a loop does.
/// A browser subscribes once for the page and once per open agent tab, and
/// resubscribes after a `reset`; a few a minute is heavy use. Sixty-four
/// absorbs a reconnect storm without the record going quiet on the people
/// who use Firetower hardest, which is the failure mode a budget that is too
/// tight has.
pub const SUBSCRIPTIONS: usize = 64;

/// The window [`SUBSCRIPTIONS`] is counted in.
pub const WINDOW: std::time::Duration = std::time::Duration::from_secs(60);

/// What one connection may write to the record.
///
/// # The attack this exists to stop
///
/// **The facility built to preserve evidence of an incident could be used to
/// destroy evidence of an incident.** A websocket is opened once and then
/// takes frames as fast as a client can send them, so a `sub` in a loop was
/// an unbounded number of records from one authenticated act — nothing like
/// a request, which costs a round trip and is bounded by the request rate.
/// Measured: fifty `sub` frames carrying a 200 KB `id` wrote 4.9 MiB in
/// 0.54 seconds, which rolls a 150 MB log away in about seventeen seconds.
/// Any ordinary user could have done it, at the moment it mattered most.
///
/// Two things fix it and both are needed. [`Minted`] takes the size of a
/// record off the caller, which is the 200 KB; this takes the *rate* off
/// them, which is the loop. Without the second, a client sending small
/// frames as fast as a socket allows still rolls the log away — slower, and
/// still deliberately.
///
/// # Not [`crate::auth::budget::Budget`]
///
/// That one is keyed on a network address and holds a map, because the
/// callers it bounds have no session and no connection to hang a counter on.
/// This one does: the allowance lives on the socket, lasts exactly as long
/// as it does, and goes when it goes. No map, so nothing to sweep and
/// nothing for a caller to grow by varying a key.
///
/// # What is given up, and what is not
///
/// Over budget, this stops recording each subscription **individually**. It
/// does not stop counting them: [`Allowance::report`] writes the number that
/// went unrecorded when the window turns over and again when the connection
/// closes, so the total is never lost and going over budget is itself a loud
/// event in the log. What an attacker buys is the detail of their own
/// subsequent subscriptions on one socket. What they can no longer do is
/// erase anybody else's records, which is the difference that matters.
pub struct Allowance {
    spent: usize,
    since: std::time::Instant,
    /// Subscriptions on this connection that were not recorded one by one.
    unrecorded: u64,
}

impl Default for Allowance {
    fn default() -> Self {
        Self {
            spent: 0,
            since: std::time::Instant::now(),
            unrecorded: 0,
        }
    }
}

impl Allowance {
    /// Record one subscription, or count it against what was not recorded.
    pub fn subscribed(
        &mut self,
        who: &Principal,
        door: &'static str,
        session: Option<&str>,
        cursor: Cursor,
    ) {
        if self.since.elapsed() >= WINDOW {
            // The window turning over is the moment to say what the last one
            // swallowed, before the count is reset and the number is gone.
            self.report(who);
            self.spent = 0;
            self.since = std::time::Instant::now();
        }

        if self.spent < SUBSCRIPTIONS {
            self.spent += 1;
            subscribed(who, door, session, cursor);
            return;
        }

        // Counted, and said once — by [`Allowance::report`], when the
        // window turns over or the connection closes.
        //
        // **There used to be a second record here**, on the frame that
        // crossed the line, bought for promptness. It carried the same
        // `unrecorded` field as the summary and meant something different
        // by it — *one so far* against *this many in total* — so a reader
        // summing the two got six for five suppressed subscriptions. That
        // is the defect this module exists to stop, in the module that
        // stops it: one field answering two questions it only happened to
        // agree with on the first frame.
        //
        // Dropped rather than told apart by a third field, because what it
        // bought is no longer worth having. Promptness mattered while a
        // connection could write megabytes a second; [`Minted`] caps a
        // record at under 300 bytes and this caps a connection at
        // [`SUBSCRIPTIONS`] of them a [`WINDOW`], so there is no fast
        // damage left to be prompt about. One message, one meaning.
        self.unrecorded += 1;
    }

    /// Say how many went unrecorded, if any did, and start the count again.
    ///
    /// Called when the window turns over and when the connection closes.
    /// Both, deliberately: a socket held open for an hour would otherwise
    /// report nothing for an hour, and one closed inside the minute would
    /// report nothing at all.
    ///
    /// **`unrecorded` is a total for the window and this is the only record
    /// that carries it**, so nothing has to be summed and nothing can be
    /// summed wrongly.
    pub fn report(&mut self, who: &Principal) {
        if self.unrecorded > 0 {
            self.over(who, self.unrecorded);
        }
        self.unrecorded = 0;
    }

    /// The record that says this connection went over.
    ///
    /// Its own message, because it is its own event: a query for `reached`
    /// or `subscribed` is unaffected, and anybody counting subscriptions has
    /// to be told that a number is missing rather than left to infer it from
    /// a gap.
    fn over(&self, who: &Principal, unrecorded: u64) {
        tracing::info!(
            target: TARGET,
            principal = who.user.as_ref().map_or(NONE, |u| u.id.as_str()),
            org = who.org.as_ref().map_or(NONE, Org::as_str),
            via = named(who.via),
            budget = SUBSCRIPTIONS,
            seconds = WINDOW.as_secs(),
            unrecorded,
            "over budget"
        );
    }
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
/// # If you are mutation-testing this module
///
/// Two things have to be true before a mutation run is evidence, and both
/// were learned by getting them wrong on the change that added this file.
///
/// **The run must prove it ran.** The first harness here reported fifteen
/// of fifteen mutations green. `cargo` had rejected its command outright —
/// two package flags and two filters — and the detector only looked for
/// `error[`, so every row scored *no failures* when it had executed no
/// tests. A harness needs a no-mutation baseline row and a check that the
/// expected number of tests actually ran, for the same reason
/// [`tests::the_filter_is_doing_something`] exists: a healthy tree and a
/// broken instrument report the same thing.
///
/// **The tree has to be yours for the whole run.** A mutation harness
/// rewrites a specific checkout, so one left in a world-writable path under
/// a generic name is one somebody else's shell can pick up — which happened:
/// a second session on the same machine ran this module's harness against
/// this worktree for thirteen minutes, and two suites that passed inside
/// that window were passing against a tree carrying somebody else's
/// mutation. **A green from a window you did not own is worth nothing.**
/// Keep the script out of shared paths, and have a run report the state of
/// the tree before and after so a pass attests to its own conditions.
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

    /// **The bytes the shipped subscriber would have written.**
    ///
    /// [`Logged`] above collects this module's idea of a record — a level, a
    /// target and a map of fields — which is the right thing to assert
    /// *shape* against and the wrong thing to assert *size* or *absence*
    /// against. A field dropped by the collector is a field a test cannot
    /// see leaking; a `Line` has no length in bytes.
    ///
    /// So this is the other half: `fmt().json()` under the shipped filter,
    /// into a buffer. The same two layers `ft-cli`'s `init_tracing` installs
    /// for a server that is not in development, so what a test reads here is
    /// what would have reached the disk — which is what "assert on the
    /// rendered line" means and what makes a byte ceiling a measurement
    /// rather than an estimate.
    #[derive(Clone, Default)]
    pub(crate) struct Written(Arc<Mutex<Vec<u8>>>);

    impl Written {
        /// The shipped subscriber, writing here, for as long as the guard
        /// lives.
        pub(crate) fn rendering() -> (Self, tracing::subscriber::DefaultGuard) {
            let written = Self::default();
            let subscriber = tracing_subscriber::registry()
                .with(tracing_subscriber::EnvFilter::new(ft_core::LOG_FILTER))
                .with(
                    tracing_subscriber::fmt::layer()
                        .json()
                        .with_writer(written.clone()),
                );
            (written, tracing::subscriber::set_default(subscriber))
        }

        /// Everything written, as text.
        pub(crate) fn all(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
        }

        /// Only this module's records, one string each.
        pub(crate) fn records(&self) -> Vec<String> {
            self.all()
                .lines()
                .filter(|l| l.contains(r#""target":"reached""#))
                .map(str::to_owned)
                .collect()
        }

        /// How many bytes this module's records took.
        pub(crate) fn bytes(&self) -> usize {
            self.records().iter().map(|l| l.len() + 1).sum()
        }

        /// The one record whose rendering contains `what`, or a failure.
        pub(crate) fn one_with(&self, what: &str) -> String {
            let found: Vec<String> = self
                .records()
                .into_iter()
                .filter(|l| l.contains(what))
                .collect();
            assert_eq!(
                found.len(),
                1,
                "wanted exactly one record containing {what:?}, got {}: {:#?}",
                found.len(),
                self.records()
            );
            found.into_iter().next().expect("the one")
        }
    }

    impl std::io::Write for Written {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Written {
        type Writer = Self;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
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
    use super::testing::{Line, Logged, Written};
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
    /// How this installation is set up, for the tests that need it
    /// otherwise.
    #[derive(Clone, Copy)]
    struct As {
        /// `false` builds the shipped router, which has the web fallback —
        /// and therefore the only configuration in which a probe of a route
        /// that does not exist reaches anything.
        dev: bool,
        /// Behind a load balancer that says where callers came from.
        proxied: bool,
        /// Leave the first administrator's password as it came out of the
        /// file, so the gate refuses them everything but four paths.
        locked: bool,
    }

    impl Default for As {
        fn default() -> Self {
            Self {
                dev: true,
                proxied: false,
                locked: false,
            }
        }
    }

    async fn fixture() -> Fixture {
        fixture_as(As::default()).await
    }

    async fn fixture_as(how: As) -> Fixture {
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
        let policy = if how.proxied {
            // The shape production runs: a balancer inside the trusted
            // block, `X-Forwarded-For`, one hop.
            crate::auth::Policy::behind_an_address_proxy(&["203.0.113.0/24"], 1)
        } else {
            crate::auth::Policy::signing_in()
        };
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
        if !how.locked {
            accounts
                .set_password(&org, &admin, "a password they chose")
                .await
                .expect("the administrator replaces the password from the file");
        }

        Fixture {
            app: crate::build_router(state, how.dev, policy, accounts.clone()),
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
        // This door carries no session, and that is `-` rather than
        // `(unrecognised)`: nobody sent an unusable id, there is no id to
        // send. The two were one answer until `a_sessions_subscription
        // _records_no_session` separated them.
        assert_eq!(line.field("session"), NONE);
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

    /// A text frame, client to server, of any length.
    ///
    /// Masked with a key of zeroes, which is legal — RFC 6455 requires the
    /// mask bit and a four-byte key, and says nothing about the key being
    /// unpredictable in a direction nobody is reading.
    ///
    /// All three length forms, because the flood below needs the third: a
    /// 200 KB `id` does not fit the seven-bit length and would be silently
    /// truncated by an encoder that only did short frames — a test that
    /// could not send the payload it is about.
    fn text_frame(payload: &str) -> Vec<u8> {
        let bytes = payload.as_bytes();
        let mut frame = vec![0x81];
        match bytes.len() {
            n if n < 126 => frame.push(0x80 | n as u8),
            n if n <= u16::MAX as usize => {
                frame.push(0x80 | 126);
                frame.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                frame.push(0x80 | 127);
                frame.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        frame.extend_from_slice(&[0, 0, 0, 0]);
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

    /// The same, over the rendered bytes: wait for a record containing
    /// `needle`, and hand it back.
    async fn awaited_in(said: &Written, what: &str, needle: &str) -> String {
        for _ in 0..200 {
            if let Some(found) = said.records().into_iter().find(|l| l.contains(needle)) {
                return found;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!(
            "no {what} was recorded — nothing contained {needle:?}. All of \
             them: {:#?}",
            said.records()
        );
    }

    /// Wait until `wanted` records contain `needle`.
    ///
    /// For the flood, where the assertion is about how much was written and
    /// a measurement taken before the last frame landed would be a ceiling
    /// that passes by arriving early.
    async fn awaited_count(said: &Written, wanted: usize, needle: &str) {
        for _ in 0..400 {
            let seen = said.records().iter().filter(|l| l.contains(needle)).count();
            if seen >= wanted {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!(
            "only {} of {wanted} records containing {needle:?} arrived",
            said.records().iter().filter(|l| l.contains(needle)).count()
        );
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
        // One this control plane minted. A made-up id reads
        // `(unrecognised)` and would make this a test of the wrong thing —
        // which it was, until `Minted` arrived and reddened it.
        let session = ft_core::SessionId::new();

        let (said, _held) = Logged::installed();
        let mut socket = upgraded(address, &format!("/api/v1/stream?t={token}")).await;
        socket
            .write_all(&text_frame(&format!(
                r#"{{"t":"sub","topic":"conversation","id":"{session}"}}"#
            )))
            .await
            .expect("the frame went out");

        let line = awaited(&said, "conversation subscription", |l| {
            l.fields.get("door").map(String::as_str) == Some(door::SOCKET_CONVERSATION)
        })
        .await;
        assert_eq!(line.field("session"), session.as_str());
        assert_eq!(line.field("principal"), fixture.admin.as_str());
        // No `from` was sent, and a subscription that replays nothing says
        // so rather than reporting a cursor of zero.
        assert_eq!(line.field("cursor"), "live");
    }

    /// The terminal — a shell in somebody's workspace — records its door.
    ///
    /// The session does not exist, and that is the point: the record is
    /// written before the upgrade is driven, so an attempt on an id somebody
    /// guessed is recorded rather than only the ones that work. A *guessed*
    /// id, which is well-formed — the id that is not is
    /// `a_token_in_a_path_parameter_is_not_written` next door.
    #[tokio::test]
    async fn the_terminal_records_the_door_it_is() {
        let fixture = fixture().await;
        let token = fixture.token().await;
        let address = served(fixture.app.clone()).await;
        let guessed = ft_core::SessionId::new();

        let (said, _held) = Logged::installed();
        let _socket = upgraded(
            address,
            &format!("/api/v1/sessions/{guessed}/pty?t={token}"),
        )
        .await;

        let line = awaited(&said, "terminal", |l| {
            l.fields.get("door").map(String::as_str) == Some(door::TERMINAL)
        })
        .await;
        assert_eq!(line.field("session"), guessed.as_str());
        assert_eq!(line.field("principal"), fixture.admin.as_str());
        assert_eq!(line.field("org"), fixture.org);
    }

    // ── nothing a caller wrote reaches a record ───────────────────────────
    //
    // Two findings, one class. A session token sent as a **path parameter**
    // was written to the record verbatim as `session=`, and a `sub` frame
    // carrying a 200 KB `id` wrote 200 KB — fifty of them wrote 4.9 MiB in
    // half a second, which rolls a 150 MB log away in about seventeen
    // seconds. The first is a disclosure by the thing built to stop one; the
    // second is evidence destruction by the thing built to preserve it.
    //
    // Everything below asserts on the **rendered JSON** — `Written`, which
    // is `fmt().json()` under the shipped filter, the bytes that would have
    // reached the disk — rather than on this module's own `Line`. A field
    // the collector dropped is a field a test cannot watch leak.

    /// The length of a value a caller sends when the log is the target.
    const FLOOD: usize = 200 * 1024;

    /// What the attack sends: a value long enough to be the whole record.
    fn flood() -> String {
        "F".repeat(FLOOD)
    }

    /// The same, cut to what a URI will hold.
    ///
    /// `http::Uri` refuses anything over 64 KiB with `InvalidUri(TooLong)`,
    /// which this test discovered by being unable to build its own request.
    /// Worth saying out loud: it is a real bound and it is **not** the one
    /// being relied on — 64 KiB written per request is still an
    /// amplification, which is why `route` is the matched template and
    /// never the path. This is only so the test can send something.
    fn in_a_uri() -> String {
        "F".repeat(30_000)
    }

    /// **A session token in a path parameter is not written.** The pty door,
    /// which is where QA found it.
    ///
    /// The bait is a real session token — the one opening this very request
    /// — in the `{id}` position. The first assertion is what stops this
    /// passing for the wrong reason: a record for this door must exist and
    /// must name the person, or there is nothing here for a token to have
    /// stayed out of.
    #[tokio::test]
    async fn a_token_in_a_path_parameter_is_not_written() {
        let fixture = fixture().await;
        let token = fixture.token().await;
        let address = served(fixture.app.clone()).await;

        let (said, _held) = Written::rendering();
        let _socket = upgraded(address, &format!("/api/v1/sessions/{token}/pty?t={token}")).await;
        awaited_in(
            &said,
            "the terminal door",
            &format!(r#""door":"{}""#, door::TERMINAL),
        )
        .await;

        let line = said.one_with(r#""door":"pty""#);
        assert!(
            line.contains(&format!(r#""principal":"{}""#, fixture.admin.as_str())),
            "no record named this person, so nothing here is about a token \
             staying out of one: {line}"
        );
        assert!(
            line.contains(&format!(r#""session":"{UNRECOGNISED}""#)),
            "a value that is not a session id was written as if it were: {line}"
        );
        assert!(
            !said.all().contains(&token),
            "a session token reached the rendered record: {}",
            said.all()
        );
    }

    /// And its twin: the conversation stream takes the same `{id}`.
    ///
    /// Its own test rather than an assumption that the fix travelled. The
    /// defect this whole programme keeps finding is a thing present on one
    /// door and absent on its twin.
    #[tokio::test]
    async fn a_token_in_the_conversation_path_is_not_written() {
        let fixture = fixture().await;
        let token = fixture.token().await;

        let (said, _held) = Written::rendering();
        let _ = fixture
            .call(
                get(&format!("/api/v1/sessions/{token}/conversation/stream"))
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;

        // **The anchor, and it was missing.** Written with only the
        // absence below, this passed against a build where the door
        // recorded nothing at all — which is what QA proved by deleting the
        // call and watching every test stay green.
        let line = said.one_with(&format!(r#""door":"{}""#, door::CONVERSATION));
        assert!(
            line.contains(&format!(r#""principal":"{}""#, fixture.admin.as_str())),
            "no record named this person: {line}"
        );
        assert!(
            line.contains(&format!(r#""session":"{UNRECOGNISED}""#)),
            "a token in the `{{id}}` position was written as a session id: {line}"
        );
        assert!(
            !said.all().contains(&token),
            "a session token reached the rendered record: {}",
            said.all()
        );
    }

    /// **The sixth door records a subscription at all**, which nothing held.
    ///
    /// QA deleted `door::CONVERSATION`'s call outright and 15 tests and 313
    /// neighbours stayed green, because the only test touching it asserted
    /// an absence. The door records before the ownership check now — as the
    /// other five do — which is both the more useful record and the reason
    /// this test can exist without standing up a worker to own a session.
    #[tokio::test]
    async fn the_conversation_stream_records_who_subscribed_and_to_what() {
        let fixture = fixture().await;
        let token = fixture.token().await;
        let session = ft_core::SessionId::new();

        let (said, _held) = Written::rendering();
        let _ = fixture
            .call(
                get(&format!("/api/v1/sessions/{session}/conversation/stream"))
                    .header("authorization", format!("Bearer {token}"))
                    .header("last-event-id", "312")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;

        let line = said.one_with(&format!(r#""door":"{}""#, door::CONVERSATION));
        assert!(
            line.contains(&format!(r#""principal":"{}""#, fixture.admin.as_str())),
            "{line}"
        );
        assert!(
            line.contains(&format!(r#""org":"{}""#, fixture.org)),
            "{line}"
        );
        assert!(
            line.contains(&format!(r#""session":"{session}""#)),
            "{line}"
        );
        assert!(line.contains(r#""cursor":"312""#), "{line}");
    }

    /// With no `Last-Event-ID`, this door resumes from the beginning — and
    /// says `0`, not `live`.
    ///
    /// Its twin at `/events/stream` means the opposite by the same absence:
    /// no header there is live with no replay. One reader
    /// (`conversation::resume_from_header`) feeds both the record and the
    /// stream, so the record cannot claim a cursor the stream did not use.
    #[tokio::test]
    async fn the_conversation_stream_resumes_from_the_beginning_and_says_so() {
        let fixture = fixture().await;
        let token = fixture.token().await;
        let session = ft_core::SessionId::new();

        let (said, _held) = Written::rendering();
        let _ = fixture
            .call(
                get(&format!("/api/v1/sessions/{session}/conversation/stream"))
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;

        let line = said.one_with(&format!(r#""door":"{}""#, door::CONVERSATION));
        assert!(
            line.contains(r#""cursor":"0""#),
            "the whole transcript was asked for and the record says \
             otherwise: {line}"
        );
    }

    /// **A token in a subscription frame is not written either.**
    ///
    /// The same field, reached the other way: `id` on a `sub` frame is a
    /// JSON string of any length and any content, which is the position the
    /// flood uses. One rule covers both because the check is inside
    /// `subscribed`, not at the call sites.
    #[tokio::test]
    async fn a_token_in_a_subscription_frame_is_not_written() {
        use tokio::io::AsyncWriteExt as _;

        let fixture = fixture().await;
        let token = fixture.token().await;
        let address = served(fixture.app.clone()).await;

        let (said, _held) = Written::rendering();
        let mut socket = upgraded(address, &format!("/api/v1/stream?t={token}")).await;
        socket
            .write_all(&text_frame(&format!(
                r#"{{"t":"sub","topic":"conversation","id":"{token}"}}"#
            )))
            .await
            .expect("the frame went out");

        let line = awaited_in(
            &said,
            "a conversation subscription",
            &format!(r#""door":"{}""#, door::SOCKET_CONVERSATION),
        )
        .await;
        assert!(
            line.contains(&format!(r#""session":"{UNRECOGNISED}""#)),
            "a token in a `sub` frame was written as a session id: {line}"
        );
        assert!(
            !said.all().contains(&token),
            "a session token reached the rendered record: {}",
            said.all()
        );
    }

    /// A well-formed session id still reaches the record.
    ///
    /// The control for the three above. Without it they all pass against
    /// `fn well_formed(_) -> bool { false }` — a `session` field that is
    /// always `(unrecognised)` discloses nothing and answers nothing, which
    /// is the fix that quietly removes the feature.
    #[tokio::test]
    async fn a_real_session_id_is_still_written() {
        use tokio::io::AsyncWriteExt as _;

        let fixture = fixture().await;
        let token = fixture.token().await;
        let address = served(fixture.app.clone()).await;
        let session = ft_core::SessionId::new();

        let (said, _held) = Written::rendering();
        let mut socket = upgraded(address, &format!("/api/v1/stream?t={token}")).await;
        socket
            .write_all(&text_frame(&format!(
                r#"{{"t":"sub","topic":"conversation","id":"{session}"}}"#
            )))
            .await
            .expect("the frame went out");

        let line = awaited_in(
            &said,
            "a conversation subscription",
            &format!(r#""door":"{}""#, door::SOCKET_CONVERSATION),
        )
        .await;
        assert!(
            line.contains(&format!(r#""session":"{session}""#)),
            "a session id this control plane minted was not written: {line}"
        );
    }

    // ── probing for routes that do not exist ─────────────────────────────

    /// **Probing the API namespace leaves a record**, which it did not.
    ///
    /// `/api/v1/admin/secrets` is a 404 from `web::serve`, which is the
    /// shipped fallback and sits *outside* the layer that records — so
    /// sweeping for routes a deployment does not have produced nothing at
    /// all, and the unmatched branch of `record` was dead in production.
    /// `reached::probe` wraps that fallback.
    ///
    /// **Driven on the shipped router**, `dev: false`. A fixture built the
    /// development way has no fallback at all, so this test would pass over
    /// the defect by never reaching the code it is about — which is how the
    /// branch came to be dead and unnoticed.
    #[tokio::test]
    async fn probing_for_a_route_that_does_not_exist_is_recorded() {
        let fixture = fixture_as(As {
            dev: false,
            ..As::default()
        })
        .await;

        let (said, _held) = Written::rendering();
        let status = fixture
            .call(get("/api/v1/admin/secrets").body(Body::empty()).unwrap())
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "the probe was not a 404");

        let line = said.one_with(r#""route":"(no route)""#);
        assert!(line.contains(r#""status":404"#), "{line}");
        assert!(line.contains(r#""method":"GET""#), "{line}");
        // The address is what identifies a probe: the gate does not run on
        // the fallback, so there is no principal and deliberately no
        // database lookup to find one.
        assert!(line.contains(r#""from":"203.0.113.9""#), "{line}");
        assert!(line.contains(r#""principal":"-""#), "{line}");
    }

    /// And the web application below it is not recorded.
    ///
    /// The other half, and the one that keeps this affordable: every page
    /// load drags a dozen asset requests behind it, none of them tenant
    /// data. Without this assertion `probe` could be recording all of them
    /// and every other test here would still pass.
    #[tokio::test]
    async fn the_web_application_is_not_recorded() {
        let fixture = fixture_as(As {
            dev: false,
            ..As::default()
        })
        .await;

        let (said, _held) = Written::rendering();
        for path in ["/", "/assets/index.js", "/sessions/whatever"] {
            let _ = fixture.call(get(path).body(Body::empty()).unwrap()).await;
        }
        assert!(
            said.records().is_empty(),
            "the interface is being recorded as well as the API: {:#?}",
            said.records()
        );
    }

    /// A token on a path that matches no route is not written down.
    ///
    /// `route` is the matched template or a constant, never the path — so
    /// the probe above is counted and what was probed for is not. The
    /// anchor is the record existing: written with only the absence, this
    /// passed against the build where probes reached nothing at all.
    #[tokio::test]
    async fn a_token_on_an_unmatched_path_is_not_written() {
        let fixture = fixture_as(As {
            dev: false,
            ..As::default()
        })
        .await;
        let token = fixture.token().await;

        let (said, _held) = Written::rendering();
        let _ = fixture
            .call(
                get(&format!("/api/v1/{token}"))
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;

        let line = said.one_with(r#""route":"(no route)""#);
        assert!(line.contains(r#""status":404"#), "{line}");
        assert!(
            !said.all().contains(&token),
            "an unmatched path reached the rendered record: {}",
            said.all()
        );
    }

    /// An extension method is not written either.
    ///
    /// HTTP's method is a token and a token is whatever the caller typed.
    /// It reaches a registered path, gets 405 from axum's method router, and
    /// is recorded — so it is one more field a caller could fill in. The
    /// bait is a 200 KB one.
    #[tokio::test]
    async fn a_method_nobody_serves_is_not_written() {
        let fixture = fixture().await;
        let shouted = flood();

        let (said, _held) = Written::rendering();
        let _ = fixture
            .call(
                Request::builder()
                    .method(shouted.as_str())
                    .uri("/api/v1/auth/me")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;

        let line = said.one_with(r#""message":"reached""#);
        assert!(
            line.contains(&format!(r#""method":"{UNRECOGNISED}""#)),
            "a method this API does not serve was written verbatim: {}",
            &line[..line.len().min(300)]
        );
        assert!(
            !said.all().contains(&shouted),
            "the method reached the record"
        );
    }

    // ── a flood cannot roll the log away ──────────────────────────────────

    /// **The measurement QA made, made again against the bound.**
    ///
    /// Fifty `sub` frames carrying a 200 KB `id` wrote 4.9 MiB. Each frame
    /// now writes one record of a size the caller has no say in, so fifty of
    /// them write about eleven kilobytes — and `assert` on the bytes rather
    /// than on the shape, because "it is bounded" is a claim about size.
    ///
    /// The ceiling is 32 KiB: two and a half times what this actually
    /// writes, so an added field does not make it flake, and more than two
    /// orders of magnitude below what it wrote before, so it cannot pass
    /// over a regression.
    #[tokio::test]
    async fn a_flood_of_subscriptions_cannot_roll_the_log_away() {
        use tokio::io::AsyncWriteExt as _;

        const FRAMES: usize = 50;
        /// What fifty frames may write between them.
        const CEILING: usize = 32 * 1024;

        let fixture = fixture().await;
        let token = fixture.token().await;
        let address = served(fixture.app.clone()).await;
        let shouted = flood();

        let (said, _held) = Written::rendering();
        let mut socket = upgraded(address, &format!("/api/v1/stream?t={token}")).await;
        for _ in 0..FRAMES {
            socket
                .write_all(&text_frame(&format!(
                    r#"{{"t":"sub","topic":"conversation","id":"{shouted}"}}"#
                )))
                .await
                .expect("the frame went out");
        }

        // Every frame has been answered when the budget is spent — 64 is
        // above FRAMES, so all fifty are recorded individually and the count
        // is the thing to wait on.
        awaited_count(
            &said,
            FRAMES,
            &format!(r#""door":"{}""#, door::SOCKET_CONVERSATION),
        )
        .await;
        // And a moment more, so anything still coming is counted against the
        // ceiling rather than missed by it.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;

        let bytes = said.bytes();
        assert!(
            bytes < CEILING,
            "{FRAMES} frames carrying {FLOOD} bytes each wrote {bytes} bytes \
             of access record. That is {} bytes a frame, and a client that \
             can send frames in a loop can roll the whole log away with it",
            bytes / FRAMES
        );
        assert!(
            !said.all().contains(&shouted),
            "the flood's own payload is in the record"
        );
    }

    /// **Past its budget, a connection stops writing a record per frame and
    /// says how many it did not write.**
    ///
    /// The second half of the bound. Bounding the size of a record leaves a
    /// client that sends small frames as fast as a socket allows, which is
    /// slower evidence destruction and still deliberate. A request costs a
    /// round trip; a frame on an open socket costs nothing, so the two are
    /// only the same shape if the socket has an allowance.
    ///
    /// The count is the part that must not be lost: `over budget` carries
    /// it, so a flood leaves a number behind rather than a silence.
    #[tokio::test]
    async fn a_connection_past_its_budget_stops_recording_and_says_so() {
        use tokio::io::AsyncWriteExt as _;

        /// Enough past the budget that the overflow is unmistakable.
        const PAST: usize = 10;
        let frames = SUBSCRIPTIONS + PAST;

        let fixture = fixture().await;
        let token = fixture.token().await;
        let address = served(fixture.app.clone()).await;

        let (said, _held) = Written::rendering();
        let mut socket = upgraded(address, &format!("/api/v1/stream?t={token}")).await;
        for _ in 0..frames {
            socket
                .write_all(&text_frame(r#"{"t":"sub","topic":"sessions"}"#))
                .await
                .expect("the frame went out");
        }

        // Every record the budget allows, and not one more.
        let over = r#""message":"over budget""#;
        let door = format!(r#""door":"{}""#, door::SOCKET_SESSIONS);
        awaited_count(&said, SUBSCRIPTIONS, &door).await;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let recorded = said.records().iter().filter(|l| l.contains(&door)).count();
        assert_eq!(
            recorded, SUBSCRIPTIONS,
            "{frames} frames produced {recorded} records; the budget is \
             {SUBSCRIPTIONS}"
        );

        // **Closing the socket is what reports the total**, so the number
        // of subscriptions is never lost — only the detail of each one.
        drop(socket);
        let total = awaited_in(&said, "the total on close", over).await;
        assert!(
            total.contains(&format!(r#""unrecorded":{PAST}"#)),
            "the record does not carry the number that went unrecorded: \
             {total}"
        );

        // **One `over budget` record, not two.** There used to be a second
        // at the moment the budget ran out, carrying the same `unrecorded`
        // field with a running count rather than a total — so a reader
        // summing them got {PAST} + 1. One field, one question.
        assert_eq!(
            said.records().iter().filter(|l| l.contains(over)).count(),
            1,
            "two records carry `unrecorded`, and a reader cannot tell a \
             running count from a total: {:#?}",
            said.records()
        );
    }

    /// **The standing guard, and the one a new field has to pass.**
    ///
    /// Every position a caller can put bytes into, on every door that
    /// records, all carrying 200 KB — and every record still under a fixed
    /// ceiling. A field added next spring that is fed from a path, a query,
    /// a header, a body or a frame reddens this without anybody having to
    /// remember the rule, which is the point of it being a test and not a
    /// paragraph.
    #[tokio::test]
    async fn no_record_is_longer_than_its_ceiling() {
        use tokio::io::AsyncWriteExt as _;

        /// What one record may be. Generous — the longest today is around
        /// 300 — and still three orders of magnitude under a single
        /// unbounded field.
        const CEILING: usize = 1024;

        let fixture = fixture().await;
        let token = fixture.token().await;
        let address = served(fixture.app.clone()).await;
        let shouted = flood();
        let in_uri = in_a_uri();

        let (said, _held) = Written::rendering();

        // A path parameter, a query string, a header and a body, on an
        // ordinary request.
        let _ = fixture
            .call(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/v1/sessions/{in_uri}"))
                    .header("authorization", format!("Bearer {token}"))
                    .header("x-shouted", &shouted)
                    .header("content-type", "application/json")
                    .body(Body::from(format!(r#"{{"p":"{shouted}"}}"#)))
                    .unwrap(),
            )
            .await;

        // The two SSE doors, with a path parameter and a resume cursor.
        let _ = fixture
            .call(
                get(&format!("/api/v1/sessions/{in_uri}/conversation/stream"))
                    .header("authorization", format!("Bearer {token}"))
                    .header("last-event-id", "18446744073709551615")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        let _ = fixture
            .call(
                get("/api/v1/events/stream")
                    .header("authorization", format!("Bearer {token}"))
                    .header("last-event-id", &shouted)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;

        // The terminal, over a real socket, with a path parameter.
        let _pty = upgraded(address, &format!("/api/v1/sessions/{in_uri}/pty?t={token}")).await;

        // And a `sub` frame with everything in it a client controls.
        let mut socket = upgraded(address, &format!("/api/v1/stream?t={token}")).await;
        socket
            .write_all(&text_frame(&format!(
                r#"{{"t":"sub","topic":"conversation","id":"{shouted}","from":18446744073709551615}}"#
            )))
            .await
            .expect("the frame went out");
        awaited_in(
            &said,
            "the socket subscription",
            &format!(r#""door":"{}""#, door::SOCKET_CONVERSATION),
        )
        .await;

        let records = said.records();
        assert!(
            records.len() >= 7,
            "the ceiling was measured over {} records, which is fewer than \
             the doors this drives — it is passing because it reached \
             nothing: {records:#?}",
            records.len()
        );
        for record in &records {
            assert!(
                record.len() <= CEILING,
                "a record is {} bytes, over the {CEILING} ceiling. Some \
                 field is carrying what a caller sent: {}",
                record.len(),
                &record[..record.len().min(400)]
            );
        }
        for sent in [&shouted, &in_uri] {
            assert!(
                !said.all().contains(sent),
                "a caller's own bytes reached the record"
            );
        }
    }

    // ── the gate's placement, and the sixteen paths it returns out of ────

    /// **A request the password door refuses still names who was refused.**
    ///
    /// `Noted::admitted` is argued to sit *above* the 403 and 402 doors in
    /// `auth::require`, on the grounds that a refusal which cannot say who
    /// was refused is most of the way to no record at all. Nothing held
    /// that: QA moved the call below both doors and nothing went red. The
    /// ordering is load-bearing, so this is what bears it.
    ///
    /// The bait is the first administrator with the password still as it
    /// came out of the file — `must_change_password`, which refuses them
    /// everything but four paths.
    #[tokio::test]
    async fn a_request_the_gate_refuses_still_names_who_was_refused() {
        let fixture = fixture_as(As {
            locked: true,
            ..As::default()
        })
        .await;
        let token = fixture.token().await;

        let (said, _held) = Written::rendering();
        let status = fixture
            .call(
                get("/api/v1/sessions")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "the password door did not refuse, so this test never reached \
             the ordering it is about"
        );

        let line = said.one_with(r#""message":"reached""#);
        assert!(
            line.contains(&format!(r#""principal":"{}""#, fixture.admin.as_str())),
            "a refusal that cannot say who was refused: {line}"
        );
        assert!(
            line.contains(&format!(r#""org":"{}""#, fixture.org)),
            "a refusal that cannot say which organisation: {line}"
        );
        assert!(line.contains(r#""via":"session""#), "{line}");
    }

    /// **A successful sign-in names who signed in.**
    ///
    /// Sixteen paths return out of `auth::require` before it decides who
    /// anybody is, and five of them *are* the sign-in. On a `code+password`
    /// or Google installation that is not an edge case, it is every way in
    /// — so a sign-in recorded as `principal=-` means the record cannot say
    /// who entered the installation.
    ///
    /// `via` is `signing-in` rather than `session`: this request presented
    /// no session, it produced one.
    #[tokio::test]
    async fn a_successful_sign_in_names_who_signed_in() {
        let fixture = fixture().await;

        let (said, _held) = Written::rendering();
        let status = fixture
            .call(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "username": "admin",
                            "password": "a password they chose",
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "the sign-in itself failed");

        let line = said.one_with(r#""route":"/api/v1/auth/login""#);
        assert!(
            line.contains(&format!(r#""principal":"{}""#, fixture.admin.as_str())),
            "a successful sign-in was recorded as nobody: {line}"
        );
        assert!(
            line.contains(&format!(r#""org":"{}""#, fixture.org)),
            "{line}"
        );
        assert!(line.contains(r#""via":"signing-in""#), "{line}");
        assert!(
            !said.all().contains("a password they chose"),
            "the password reached the record"
        );
    }

    /// And a sign-in that **failed** names nobody, which is the other half.
    ///
    /// Without this, `a_successful_sign_in_names_who_signed_in` passes
    /// against a handler that names whoever the request claimed to be
    /// before checking the password — which would let anybody write any
    /// name into the access record by getting it wrong.
    #[tokio::test]
    async fn a_failed_sign_in_names_nobody() {
        let fixture = fixture().await;

        let (said, _held) = Written::rendering();
        let _ = fixture
            .call(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({"username": "admin", "password": "not-it"}).to_string(),
                    ))
                    .unwrap(),
            )
            .await;

        let line = said.one_with(r#""route":"/api/v1/auth/login""#);
        assert!(line.contains(r#""principal":"-""#), "{line}");
        assert!(line.contains(r#""via":"none""#), "{line}");
        assert!(line.contains(r#""from":"203.0.113.9""#), "{line}");
    }

    /// **Every handler that mints a session says who signed in.**
    ///
    /// Five of them, and five one-line calls is five chances to write the
    /// fourth one differently — which is this programme's standing defect
    /// and what produced QA's finding about the sixth door. A shared helper
    /// on the way to `Accounts::open_session` is not the answer either:
    /// `api::auth` carries two tests warning that such a helper is where
    /// policy accretes and starts deciding things for ways it was never
    /// written for.
    ///
    /// So this reads the call sites, the way
    /// `api::auth::tests::the_domain_list_gates_google_and_nothing_else`
    /// does. A test cannot show the absence of a line; a rule over the
    /// source can.
    #[test]
    fn every_sign_in_says_who_signed_in() {
        let source = include_str!("api/auth.rs");
        let lines: Vec<&str> = source.lines().collect();

        let mints: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.contains("state.accounts.open_session("))
            .map(|(n, _)| n)
            .collect();

        // The rule is worthless if it is looking at nothing — and five is
        // what there are today, so a sixth door is a deliberate update to
        // this number rather than something that slips past.
        assert_eq!(
            mints.len(),
            5,
            "`api::auth` mints a session in {} places, not 5. A door was \
             added or removed; check it records a sign-in and update this \
             count.",
            mints.len()
        );

        /// How far after the mint the record may be. Long enough for the
        /// comment that belongs with it, short enough that it has to be
        /// the same block.
        const WITHIN: usize = 12;

        for at in mints {
            let after = &lines[at..(at + WITHIN).min(lines.len())];
            assert!(
                after.iter().any(|l| l.contains("noted.signed_in(")),
                "the session minted at api/auth.rs:{} is not recorded. \
                 Every successful sign-in on this path would read \
                 `principal=-`:\n{}",
                at + 1,
                after.join("\n")
            );
        }
    }

    // ── fields that answer the question they are named for ───────────────

    /// A `sessions` subscription records **no** session.
    ///
    /// `ClientFrame::Sub::id` "names the session for a per-session topic
    /// and is ignored otherwise", so on this topic it is a string the
    /// client may put anything in and the server never reads. Recording it
    /// would be a field answering a question nobody asked, filled in by
    /// whoever is asking — a value standing in for a question it only
    /// happens to agree with, which is the shape of every defect here.
    ///
    /// The bait is an id sent on a topic that has none.
    #[tokio::test]
    async fn a_sessions_subscription_records_no_session() {
        use tokio::io::AsyncWriteExt as _;

        let fixture = fixture().await;
        let token = fixture.token().await;
        let address = served(fixture.app.clone()).await;
        let planted = ft_core::SessionId::new();

        let (said, _held) = Written::rendering();
        let mut socket = upgraded(address, &format!("/api/v1/stream?t={token}")).await;
        socket
            .write_all(&text_frame(&format!(
                r#"{{"t":"sub","topic":"sessions","id":"{planted}"}}"#
            )))
            .await
            .expect("the frame went out");

        let line = awaited_in(
            &said,
            "a sessions subscription",
            &format!(r#""door":"{}""#, door::SOCKET_SESSIONS),
        )
        .await;
        assert!(
            line.contains(r#""session":"-""#),
            "an id the server ignores was written as if it meant \
             something: {line}"
        );
        assert!(
            !said.all().contains(planted.as_str()),
            "a value nothing reads reached the record"
        );
    }

    /// **`from` is the caller behind a proxy, not the proxy.**
    ///
    /// The gate resolves it through `Policy::client_address` and the record
    /// takes that rather than reading the headers a second time. On a
    /// deployment behind a load balancer, a record naming the balancer
    /// names one address for every customer on it — which is an access log
    /// that cannot tell one caller from another, the whole failure this
    /// replaces, in a different field.
    ///
    /// The bait is two addresses: the peer, which is the balancer, and the
    /// caller in front of it.
    ///
    /// **Driven on a matched route and on an unmatched one**, because those
    /// are two different layers resolving the same thing and the absence of
    /// the second assertion is what let them disagree. `record` runs below
    /// the gate, which had already resolved the address; `probe` runs on the
    /// fallback, where the gate does not run at all, and read the peer on
    /// its own — so behind a load balancer every matched route named the
    /// caller and every probe named the proxy. On a multi-tenant deployment
    /// that collapses every scanner on the internet into one address, in the
    /// records that exist to count them.
    ///
    /// One test over both doors rather than two tests, so a third door
    /// cannot be added with only one of them in mind.
    #[tokio::test]
    async fn from_is_the_caller_and_not_the_proxy() {
        let fixture = fixture_as(As {
            proxied: true,
            // The shipped router, so the fallback — and therefore `probe` —
            // exists at all. Built the development way this test cannot
            // reach the layer it is about.
            dev: false,
            ..As::default()
        })
        .await;
        let token = fixture.token().await;

        // The caller, then our own balancer — one hop, which is what
        // `Policy::behind_an_address_proxy` is built with.
        const FORWARDED: &str = "198.51.100.23, 203.0.113.9";
        const CALLER: &str = r#""from":"198.51.100.23""#;

        for (what, request) in [
            (
                "a matched route",
                get("/api/v1/auth/me")
                    .header("authorization", format!("Bearer {token}"))
                    .header("x-forwarded-for", FORWARDED)
                    .body(Body::empty())
                    .unwrap(),
            ),
            (
                "a route that does not exist",
                get("/api/v1/admin/secrets")
                    .header("authorization", format!("Bearer {token}"))
                    .header("x-forwarded-for", FORWARDED)
                    .body(Body::empty())
                    .unwrap(),
            ),
        ] {
            let (said, _held) = Written::rendering();
            let _ = fixture.call(request).await;

            let line = said.one_with(r#""message":"reached""#);
            assert!(
                line.contains(CALLER),
                "on {what}, the record names the proxy rather than the \
                 caller behind it: {line}"
            );
            assert!(
                !line.contains("203.0.113.9"),
                "on {what}, the peer is in the record as well as the \
                 caller: {line}"
            );
        }
    }

    /// **The volume arithmetic in the module header, measured.**
    ///
    /// The retention argument rests on a per-record size: ~400 MB a day at
    /// 20 requests a second. A number in a comment is held by nothing, so
    /// this drives a hundred ordinary requests and divides.
    ///
    /// The bound is per record rather than a total, so the assertion does
    /// not change when the test runs more or fewer.
    #[tokio::test]
    async fn an_ordinary_request_costs_what_the_header_says() {
        /// What the header's arithmetic assumes a record costs.
        const CLAIMED: usize = 300;
        const REQUESTS: usize = 100;

        let fixture = fixture().await;
        let token = fixture.token().await;

        let (said, _held) = Written::rendering();
        for _ in 0..REQUESTS {
            let _ = fixture
                .call(
                    get("/api/v1/auth/me")
                        .header("authorization", format!("Bearer {token}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await;
        }

        let records = said.records();
        assert_eq!(
            records.len(),
            REQUESTS,
            "one record per request, which is what every volume figure in \
             the header is per"
        );
        let each = said.bytes() / records.len();
        assert!(
            each <= CLAIMED,
            "a record is {each} bytes, over the {CLAIMED} the retention \
             arithmetic assumes. 20 requests a second is {} MB a day, not \
             the ~400 the header claims",
            each * 20 * 86_400 / 1_000_000
        );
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
