//! The event feed: a live stream, and the replay that backfills it.
//!
//! Both answer the same question from different distances, which is why they
//! share a cursor. A browser that lost the stream asks for everything since
//! the last sequence it saw and carries on.

use super::{Acting, ApiResult};
use crate::auth::Principal;
use crate::AppState;
use axum::{
    extract::Query,
    response::sse::{self, Sse},
    Extension, Json,
};
use ft_core::{Event, SessionId};
use futures::{Stream, StreamExt};
use serde::Deserialize;
use tokio_stream::wrappers::BroadcastStream;
use utoipa::ToSchema;

/// Replay, optionally for a single session.
#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Replay {
    #[serde(default)]
    pub since: i64,
    #[serde(default)]
    pub session_id: Option<String>,
}

/// Replay. The live feed is the event stream; this is the backfill after a hard
/// refresh, and the fallback when a stream can't be held open.
#[utoipa::path(
    get, path = "/api/v1/events", tag = "events",
    params(
        ("since" = i64, Query, description = "Last sequence number seen"),
        ("sessionId" = Option<String>, Query, description = "Only this session's events"),
    ),
    responses((status = 200, body = Vec<Event>)),
)]
pub(super) async fn list_events(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Query(q): Query<Replay>,
) -> ApiResult<Json<Vec<Event>>> {
    let session = q.session_id.map(SessionId::from_stored);
    Ok(Json(
        state
            .db
            .events_since_for(
                principal.owner().unwrap_or_default(),
                q.since,
                session.as_ref(),
            )
            .await?,
    ))
}

/// The live feed.
///
/// Server-sent events rather than a socket: the data only ever flows down, and
/// the browser then supplies reconnection and replay for free. Each event
/// carries its sequence number as the SSE id, so a client that drops picks up
/// exactly where it left off via `Last-Event-ID` — the resume cursor is the
/// platform's problem, not ours.
///
/// Carries the sessions you can see in the organisation you are acting in:
/// your own, and any filed where you hold at least a viewer grant. The same
/// set `GET /api/v1/events` replays, so a client resuming from
/// `Last-Event-ID` is shown the feed it dropped.
#[utoipa::path(
    get, path = "/api/v1/events/stream", tag = "events",
    responses((status = 200, description = "text/event-stream of SessionEvent")),
)]
pub(super) async fn stream_events(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    headers: axum::http::HeaderMap,
) -> Sse<impl Stream<Item = Result<sse::Event, std::convert::Infallible>>> {
    // **Whose events, and why it is asked here rather than at the bus.**
    //
    // `Fleet::subscribe` hands back every frame from every supervised machine
    // whatever organisation it belongs to. That is the right shape for a bus
    // and the wrong thing to put on a wire: for four releases this endpoint
    // forwarded all of it to any signed-in caller, so every organisation on a
    // multi-tenant deployment received every other one's session ids,
    // repository and branch names, machine names, setup output, and
    // `SessionCreated { repo, prompt }` — the prompt the customer typed.
    //
    // `Acting` keys this handler's `AppState` to the organisation the request
    // resolved, and that is not enough on its own: a broadcast receiver is not
    // a database handle, and nothing about keying the state narrows it. The
    // filter has to be on the frames.
    //
    // So every frame goes through `stream::owns` — the same function, not a
    // second copy, as the websocket at `/api/v1/stream`, which has filtered
    // this bus since it was written and whose comment says why in one line:
    // authorising the connection is not authorising what it receives. Two
    // doors onto one bus with a predicate each is how the second one ends up
    // without it, which is what happened here.
    //
    // Doc comments on this handler reach `api/openapi.json` and the generated
    // clients, which is why the argument is down here and not up there.

    // Read before the stream is built, as the socket does, so the filter below
    // closes over a person rather than over a request.
    let owner = principal.owner().unwrap_or_default().to_string();

    let resume_from = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(i64::MAX); // no header: start live, no history replay

    // **The door this whole facility was written for.** A per-request record
    // already says somebody reached this route; this says what they asked
    // for — which organisation's feed, and from which cursor, because
    // "connected at 09:14" and "asked for everything since Tuesday" are
    // different incidents. Recorded here, before the stream is built, so it
    // is written when the connection opens rather than whenever it closes:
    // a stream held open for six hours would otherwise be recorded six hours
    // late, or never, if the process did not outlive it.
    crate::reached::subscribed(
        &principal,
        crate::reached::door::EVENTS,
        None,
        if resume_from == i64::MAX {
            crate::reached::Cursor::Live
        } else {
            crate::reached::Cursor::After(resume_from)
        },
    );

    // Anything the client missed, before anything new — so ordering holds
    // across a reconnect.
    let backlog = if resume_from == i64::MAX {
        Vec::new()
    } else {
        state.db.events_since(resume_from).await.unwrap_or_default()
    };

    // A lagging subscriber drops frames rather than blocking the fleet; the
    // client recovers by reconnecting with its last id.
    let live = BroadcastStream::new(state.fleet.subscribe()).filter_map(|r| async move { r.ok() });

    // **One filter over the backlog and the live feed both**, rather than one
    // each: they are the same frames reached two ways, and a replay a client
    // is not allowed to receive live is one it is not allowed to receive at
    // all.
    //
    // The backlog needs it for a different reason than the live feed does.
    // `Db::events_since` is the control plane's own read — "every event since
    // a cursor, whoever they belong to" — but `events` carries `org_id` and
    // the `org_isolation` policy, and this handle is keyed to the caller's
    // organisation, so the database already holds it to one tenant. What it
    // was missing is the question `Db::events_since_for` answers with
    // `access::filed_where` and this one did not: may this person see it.
    // Both halves of the response now answer it the same way, which is what
    // lets the sequence number they share mean the same thing on both.
    //
    // Filtered lazily, as each frame is pulled, so a resume does not hold the
    // response open for one database round trip per missed event before the
    // first byte goes out.
    let frames = futures::stream::iter(backlog)
        .chain(live)
        .filter_map(move |event| {
            let state = state.clone();
            let owner = owner.clone();
            async move {
                crate::api::stream::owns(&state, &owner, &event.session_id)
                    .await
                    .then_some(event)
            }
        });

    let stream = frames.map(|event| {
        Ok(sse::Event::default()
            .id(event.seq.to_string())
            .event("session")
            .json_data(&event)
            .unwrap_or_else(|_| sse::Event::default().comment("unserialisable event")))
    });

    Sse::new(stream).keep_alive(
        sse::KeepAlive::new()
            .interval(std::time::Duration::from_secs(15))
            .text("keep-alive"),
    )
}
