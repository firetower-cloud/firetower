//! Everything that changes on its own, down one socket.
//!
//! A browser allows six connections per origin on HTTP/1.1, and the API is
//! served over plain HTTP, so that is what we get — there is no HTTP/2 here to
//! multiplex for us. Every held-open stream spent one of the six, and the
//! conversation stream was one *per open agent tab*:
//!
//! ```text
//!   1  /events/stream          always open
//! + 4  /conversation/stream    one per open agent tab
//! + 1  whatever poll is in flight
//! ───
//!   6  ← the seventh request never runs
//! ```
//!
//! Which looked like a limit on agents. It was not: starting a fifth agent
//! failed because `POST /sessions` could not get a connection, and the new-tab
//! menu said "no agents configured" because `GET /agents` could not either.
//!
//! One socket carries all of it, and does not grow with tabs, agents or
//! workspaces. Subscriptions are cheap; connections are not.
//!
//! ## The layer below already worked this way
//!
//! The control plane talks to a worker over **one** connection carrying every
//! session, each frame tagged with a session id. This is that shape, one layer
//! up.
//!
//! ## What it does not carry
//!
//! Anything you *ask* for — a file's contents, a diff, the agent list — stays an
//! ordinary request. Once the streams are out of the pool those six connections
//! are free, and request/response is what they are for. This socket carries
//! streams with a cursor, and invalidations.

use super::Acting;
use crate::api::conversation::conversation_events;
use crate::auth::Principal;
use crate::AppState;
use axum::{
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    response::Response,
    Extension,
};
use ft_core::{SessionId, SessionStatus};
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tokio::sync::mpsc;
use tokio_stream::wrappers::BroadcastStream;
use utoipa::ToSchema;

/// How many frames may be waiting for a slow client before its subscription is
/// declared behind.
///
/// Per subscription, not per socket: one tab that cannot keep up must not stall
/// every other session sharing the connection. On overflow the subscription is
/// reset rather than the socket dropped, which is strictly better than the SSE
/// endpoints, where falling behind costs the whole connection.
const BACKLOG: usize = 256;

/// What a client can subscribe to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Topic {
    /// Every session of yours, as it changes: the rail, the inbox count, each
    /// tab's status dot, the bring-up steps and the "doing" line all read this.
    /// One subscription for the page.
    Sessions,
    /// One session's transcript. One subscription per open agent tab.
    Conversation,
}

/// What changed in a workspace, when the socket says something did.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ChangedWhat {
    Diff,
    Files,
}

/// What a client says.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(tag = "t", rename_all = "camelCase")]
pub enum ClientFrame {
    /// Start receiving a topic, optionally from where you got to.
    ///
    /// `id` names the session for a per-session topic and is ignored otherwise.
    /// `from` is a resume cursor — a sequence number for `sessions`, a line
    /// number for `conversation`. Absent means live only, with no replay.
    Sub {
        topic: Topic,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u64>,
    },
    /// Stop receiving it. A closed tab should stop costing anything.
    Unsub {
        topic: Topic,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    Ping,
}

/// What the server says.
///
/// The two payloads that matter are the ones the SSE endpoints already send,
/// unchanged: `ft_core::Event` and `ConversationEvent`. This is not a second
/// event system — it is the same events with a topic on the front, sharing one
/// connection.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "t", rename_all = "camelCase")]
pub enum ServerFrame {
    /// The socket is live. Everything after this is a subscription of yours.
    Ready,
    /// A session of yours changed.
    Event {
        #[schema(inline)]
        event: ft_core::Event,
    },
    /// One line of a session's transcript, whole.
    ///
    /// Every event a single log line normalised into, together in one frame.
    /// A line is the only place a client's cursor can be — several events come
    /// from one line, and `ContentDelta` appends rather than replaces, so a
    /// boundary inside a line can neither be resumed from (the rest is lost)
    /// nor re-sent (the text arrives twice). Delivered whole, it is always
    /// exactly one or the other.
    Line {
        id: String,
        #[schema(inline)]
        events: Vec<crate::api::conversation::ConversationEvent>,
    },
    /// Frames were dropped because this subscription fell behind. Resubscribe
    /// from your cursor; nothing else on the socket is affected.
    Reset {
        topic: Topic,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// This subscription cannot be served, and why.
    Error {
        topic: Topic,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        message: String,
    },
    Pong,
}

/// The live feed: session events and conversations, multiplexed.
///
/// Documented as an operation carrying both frame types so the generator emits
/// TypeScript **and** zod validators for them — orval builds validators from
/// operations, not from loose components. The HTTP shape below is therefore a
/// polite fiction: this is a websocket upgrade, the "request body" is what the
/// client sends as frames and the "response body" is what it receives. The cost
/// is one generated hook nobody imports, which is cheaper than a second
/// specification and a second generator to describe eleven messages.
#[utoipa::path(
    get, path = "/api/v1/stream", tag = "stream",
    request_body(content = ClientFrame, description = "Frames the client sends"),
    // 200 rather than 101, deliberately: orval emits no validator for a body on
    // a 101, and a validator for what arrives on the socket is the whole point
    // of documenting this at all.
    responses((status = 200, body = ServerFrame, description = "Frames the server sends")),
)]
pub(super) async fn stream(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    upgrade: WebSocketUpgrade,
) -> Response {
    // Checked before the upgrade, as the terminal does: a socket that opens and
    // then refuses has already answered a question.
    let owner = principal.owner().unwrap_or_default().to_string();

    // **The socket opening is one record; each topic subscribed on it is
    // another.** One connection now carries many subscriptions, started and
    // stopped independently, so a record of the connection alone answers
    // "they opened a socket" and nothing about what came down it. Recorded
    // before the upgrade for the reason the line above reads the owner here:
    // after it, there is no response left to be part of and nothing to
    // record if the handshake never completes. No cursor — the socket itself
    // resumes nothing; its subscriptions do.
    crate::reached::subscribed(
        &principal,
        crate::reached::door::SOCKET,
        None,
        crate::reached::Cursor::Live,
    );

    upgrade.on_upgrade(move |socket| drive(socket, state, principal, owner))
}

/// Which door a topic on this socket is, and whether its `id` means
/// anything.
///
/// **Both answers in one `match`, because they are one decision.**
/// `ClientFrame::Sub::id` "names the session for a per-session topic and is
/// ignored otherwise" — so on `sessions` it is a string the client may put
/// anything in and the server never reads. Recording it would be a field
/// answering a question nobody asked, filled in by whoever is asking, which
/// is the shape of defect this module keeps finding. `follow_sessions`
/// takes no id; neither does its record.
///
/// Exhaustive on purpose — no wildcard arm — so a third [`Topic`] does not
/// quietly inherit one of these two names or one of these two decisions
/// about its id. The compiler is the guard; nothing else could be.
fn door_of(topic: Topic, id: Option<&str>) -> (&'static str, Option<&str>) {
    match topic {
        Topic::Sessions => (crate::reached::door::SOCKET_SESSIONS, None),
        Topic::Conversation => (crate::reached::door::SOCKET_CONVERSATION, id),
    }
}

/// One subscription's pump, and the handle that stops it.
struct Running(tokio::task::JoinHandle<()>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// `who` is carried alongside `owner` rather than instead of it: `owner` is
/// the id every read below is filtered by, and `who` is what a subscription
/// record needs — the same person, plus the organisation they are acting in.
async fn drive(socket: WebSocket, state: AppState, who: Principal, owner: String) {
    let (mut sink, mut source) = socket.split();

    // One writer. Every subscription's pump sends here rather than holding the
    // socket, which is what lets them be started and stopped independently.
    let (out, mut outbox) = mpsc::channel::<ServerFrame>(BACKLOG);
    let writing = tokio::spawn(async move {
        while let Some(frame) = outbox.recv().await {
            let Ok(text) = serde_json::to_string(&frame) else {
                tracing::error!("unserialisable frame");
                continue;
            };
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    let _ = out.send(ServerFrame::Ready).await;

    // **What this connection may write to the access record.** On the socket
    // rather than global, and the argument is in `reached::Allowance`: a
    // `sub` in a loop was an unbounded number of records from one
    // authenticated act, which made the facility that preserves evidence of
    // an incident a way to destroy it.
    let mut allowance = crate::reached::Allowance::default();

    // Keyed by topic and session, so `unsub` can stop exactly one and dropping
    // the map at the end stops them all.
    let mut running: HashMap<(Topic, Option<String>), Running> = HashMap::new();

    while let Some(Ok(message)) = source.next().await {
        let Message::Text(text) = message else {
            // Binary and ping/pong are not part of this protocol; axum answers
            // protocol-level pings itself.
            continue;
        };

        let frame: ClientFrame = match serde_json::from_str(&text) {
            Ok(frame) => frame,
            Err(e) => {
                tracing::debug!("unparseable frame: {e}");
                continue;
            }
        };

        match frame {
            ClientFrame::Ping => {
                let _ = out.send(ServerFrame::Pong).await;
            }

            ClientFrame::Unsub { topic, id } => {
                running.remove(&(topic, id));
            }

            ClientFrame::Sub { topic, id, from } => {
                // **Before the pump starts, and before anything can refuse
                // it.** A subscription that was asked for and declined is
                // still somebody asking, and an incident wants both. This is
                // the record that carries the cursor: `from` is how far back
                // a client asked us to go, and the difference between a tab
                // reconnecting and somebody sweeping a session's history is
                // nowhere else.
                let (door, names) = door_of(topic, id.as_deref());
                allowance.subscribed(&who, door, names, crate::reached::Cursor::from_client(from));

                let key = (topic, id.clone());
                // Resubscribing replaces rather than doubles: a reconnect
                // resends the whole map, and two pumps for one topic would
                // deliver everything twice.
                running.remove(&key);

                let started = match topic {
                    Topic::Sessions => Some(follow_sessions(&state, &owner, from, out.clone())),
                    Topic::Conversation => {
                        match follow_conversation(&state, &owner, id.clone(), from, out.clone())
                            .await
                        {
                            Ok(task) => Some(task),
                            Err(message) => {
                                let _ = out
                                    .send(ServerFrame::Error {
                                        topic,
                                        id: id.clone(),
                                        message,
                                    })
                                    .await;
                                None
                            }
                        }
                    }
                };

                if let Some(task) = started {
                    running.insert(key, Running(task));
                }
            }
        }
    }

    // The socket is gone: every pump goes with it.
    drop(running);
    writing.abort();

    // And anything this connection subscribed to past its budget is counted
    // here, so a flood leaves a number behind rather than a silence.
    allowance.report(&who);
}

/// Every session event of this person's, from `from` if they said where.
fn follow_sessions(
    state: &AppState,
    owner: &str,
    from: Option<u64>,
    out: mpsc::Sender<ServerFrame>,
) -> tokio::task::JoinHandle<()> {
    let state = state.clone();
    let owner = owner.to_string();

    tokio::spawn(async move {
        // Anything missed first, so ordering holds across a reconnect.
        if let Some(from) = from {
            for event in state.db.events_since(from as i64).await.unwrap_or_default() {
                if !owns(&state, &owner, &event.session_id).await {
                    continue;
                }
                if out.send(ServerFrame::Event { event }).await.is_err() {
                    return;
                }
            }
        }

        let mut live = BroadcastStream::new(state.fleet.subscribe());
        while let Some(next) = live.next().await {
            match next {
                Ok(event) => {
                    // Filtered here rather than at the bus: one socket now
                    // carries many sessions, so authorising the connection is
                    // not authorising what it receives.
                    if !owns(&state, &owner, &event.session_id).await {
                        continue;
                    }
                    if out.send(ServerFrame::Event { event }).await.is_err() {
                        return;
                    }
                }
                // Behind. Say so for this topic and let the client resume from
                // its own cursor, rather than dropping the whole socket.
                Err(_) => {
                    let _ = out
                        .send(ServerFrame::Reset {
                            topic: Topic::Sessions,
                            id: None,
                        })
                        .await;
                    return;
                }
            }
        }
    })
}

/// One session's transcript, once it is established that it is theirs.
async fn follow_conversation(
    state: &AppState,
    owner: &str,
    id: Option<String>,
    from: Option<u64>,
    out: mpsc::Sender<ServerFrame>,
) -> Result<tokio::task::JoinHandle<()>, String> {
    let raw = id.ok_or_else(|| "a conversation subscription needs a session id".to_string())?;
    let session_id = SessionId::from_stored(raw.clone());

    // Somebody else's conversation is "no such session". This carries
    // everything an agent said and everything it was told, so it is the last
    // thing that should answer to an id somebody guessed.
    let session = state
        .db
        .session_of(owner, &session_id)
        .await
        .map_err(|e| format!("{e:#}"))?
        .ok_or_else(|| "no such session".to_string())?;

    let state = state.clone();
    let owner = owner.to_string();
    Ok(tokio::spawn(async move {
        let mut events =
            conversation_events(&state, &session.host_id, &session_id, from.unwrap_or(0))
                .await
                .boxed();

        while let Some(batch) = events.next().await {
            let frame = ServerFrame::Line {
                id: raw.clone(),
                events: batch,
            };
            if out.send(frame).await.is_err() {
                return;
            }
        }

        // The stream ending does not mean the conversation ended.
        //
        // It ends when the fleet drops this session's broadcast, which happens
        // when the worker reports the agent closed — and the worker reports
        // that when its *watcher* dies, not only when the agent exits. The
        // agent carries on writing to its log and this task quietly stops
        // reading it, so the tab freezes mid-word and never moves again while
        // the answer completes on disk.
        //
        // Saying `reset` hands the problem to the one place that knows where it
        // got to. The client resubscribes from its own cursor, which
        // re-establishes the watch, and nothing is missed or replayed.
        //
        // The endpoint this replaced had this by accident: it reopened the
        // stream every two seconds, and reopening restarted the watcher.
        if state
            .db
            .session_of(&owner, &session_id)
            .await
            .ok()
            .flatten()
            .is_some_and(|s| s.status != SessionStatus::Ended)
        {
            let _ = out
                .send(ServerFrame::Reset {
                    topic: Topic::Conversation,
                    id: Some(raw),
                })
                .await;
        }
    }))
}

/// Whether this session is this person's.
///
/// One lookup per event is more than it needs to be; the bus does not carry an
/// owner, and inventing a cache here would be a second place for "whose is
/// this" to be wrong. Worth revisiting when the bus does carry it.
///
/// **Both subscribers to the bus come here**, and that is the whole of why
/// this is `pub(super)` rather than private. `api::events::stream_events` is
/// the other one, and for four releases it was the same subscription with no
/// filter at all — one door checked, its twin not, which is the shape of
/// defect this programme keeps finding. A second copy of the predicate next
/// door would be the same bug waiting to be reintroduced by whichever of the
/// two somebody edits.
///
/// **It asks two questions at once, and both are load-bearing.**
/// `Db::session_of` runs through the request's own handle, so the statement
/// is held to the organisation `Acting` resolved — that is the half that
/// stops one customer reading another's. The `access::filed_where` predicate
/// inside it is the other half: theirs, or filed somewhere they hold at least
/// a look in. `Db::events_since_for` — the replay behind `GET /api/v1/events`,
/// which is this stream's own backfill and shares its cursor — asks exactly
/// the same two, so a client reconnecting through either door is shown the
/// same set. It is the same predicate deliberately: a live feed wider than
/// its own replay is a cursor that lies.
pub(super) async fn owns(state: &AppState, owner: &str, id: &SessionId) -> bool {
    matches!(state.db.session_of(owner, id).await, Ok(Some(_)))
}
