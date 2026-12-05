//! What Firetower makes of a pi journal.
//!
//! `streams/pi.ndjson` is a real one, recorded by `ft_worker::pi` driving the
//! v1.8.0 release binary against a local OpenAI-compatible endpoint. It holds,
//! in order: a turn with a tool call, a turn stopped half way, and then a
//! second connection that reopens the session and asks a follow-up.
use ft_core::normalise::Reader;
use ft_core::pi::{PiNormaliser, Record};
use ft_core::turn::{ItemKind, ItemStatus, StreamKind, TurnEvent, TurnStatus};
use serde_json::json;

fn recorded() -> Vec<TurnEvent> {
    let journal = include_str!("streams/pi.ndjson");
    let mut reader = Reader::for_agent(ft_core::Agent::Pi);
    journal.lines().flat_map(|line| reader.push(line)).collect()
}

fn push(reader: &mut PiNormaliser, record: Record) -> Vec<TurnEvent> {
    reader.push(&serde_json::to_string(&record).unwrap())
}

/// A pi session is read by pi's reader.
///
/// This was a wildcard onto Claude Code's stream-json parser, which read a pi
/// journal as nothing at all — no turns, no items, no usage, and no error.
#[test]
fn a_pi_session_does_not_get_another_agents_reader() {
    assert!(matches!(
        Reader::for_agent(ft_core::Agent::Pi),
        Reader::Pi(_)
    ));
    assert!(
        !recorded().is_empty(),
        "the reader made nothing of a real pi journal"
    );
}

/// The three turns in the recording, and how each ended.
#[test]
fn a_turn_ends_on_agent_settled_and_says_how() {
    let ends: Vec<_> = recorded()
        .into_iter()
        .filter_map(|event| match event {
            TurnEvent::TurnCompleted { status, usage, .. } => Some((status, usage)),
            _ => None,
        })
        .collect();
    assert_eq!(ends.len(), 3, "a prompt, a stopped prompt, and a follow-up");
    assert_eq!(ends[0].0, TurnStatus::Completed);
    // **Stopped, not broken.** pi reports an abort as `agent_settled` with
    // `aborted: true`, and the assistant message it was in the middle of
    // carries `stopReason: "aborted"` and an `errorMessage`. Reading that
    // message as the turn's verdict is how a cancellation becomes a failure.
    assert_eq!(ends[1].0, TurnStatus::Interrupted);
    assert_eq!(ends[2].0, TurnStatus::Completed);
}

/// The reply arrives as text, a fragment at a time, under one item.
#[test]
fn the_reply_streams_into_the_transcript() {
    let events = recorded();
    let said: String = events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::ContentDelta {
                stream: StreamKind::AssistantText,
                delta,
                ..
            } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        said.contains("hello from Firetower"),
        "the assistant's own words never reached the transcript: {said:?}"
    );
    // And what somebody typed is there too, on its own stream — pi does not
    // echo prompts, so this only exists because the bridge journals them.
    let typed: String = events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::ContentDelta {
                stream: StreamKind::UserText,
                delta,
                ..
            } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert!(typed.contains("Use the read tool on README.md"));
}

/// A tool call is one item, named, with its arguments and its output.
#[test]
fn a_tool_call_is_one_item_from_its_name_to_its_output() {
    let events = recorded();
    let opened = events
        .iter()
        .find_map(|event| match event {
            TurnEvent::ItemStarted {
                item,
                kind: ItemKind::FileRead,
                title,
                ..
            } => Some((item.clone(), title.clone())),
            _ => None,
        })
        .expect("the read tool call opened no item");
    assert_eq!(opened.1.as_deref(), Some("read"));
    let args = events.iter().find_map(|event| match event {
        TurnEvent::ItemUpdated { item, data } if *item == opened.0 => Some(data.clone()),
        _ => None,
    });
    assert_eq!(
        args.expect("the call's arguments never arrived")["input"]["path"],
        json!("README.md")
    );
    let output: String = events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::ContentDelta {
                item,
                stream: StreamKind::ToolOutput,
                delta,
            } if *item == opened.0 => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert!(output.contains("hello from Firetower"));
    assert!(events.iter().any(|event| matches!(
        event,
        TurnEvent::ItemCompleted { item, status: ItemStatus::Completed } if *item == opened.0
    )));
}

/// What a turn cost, out of the usage on each assistant message.
///
/// **This is the shape that is pinned.** pi's `cost` object is documented as
/// five numbers; `totalFromProvider` appears nowhere in its v1.8.0 reference
/// and was observed on the wire against that release. There is no version on
/// pi's protocol, so an undocumented field is exactly the one that gets renamed
/// without notice — and the only thing that distinguishes a billed figure from
/// an estimate. If this test fails after a pi upgrade, read the wire before
/// changing the assertion.
#[test]
fn a_turn_carries_tokens_and_a_price() {
    let spent = recorded()
        .into_iter()
        .find_map(|event| match event {
            TurnEvent::TurnCompleted {
                status: TurnStatus::Completed,
                usage,
                ..
            } => usage,
            _ => None,
        })
        .expect("the first completed turn reported no usage at all");
    // Two model calls in that turn — the one that asked for the tool and the
    // one that answered afterwards — so a reader that took the last message's
    // figures rather than adding them up would under-report it.
    assert_eq!(spent.input_tokens, 900 + 1200);
    assert_eq!(spent.output_tokens, 11 + 42);
    assert_eq!(spent.cost_usd, Some(0.0028650000000000004 + 0.00423));
    assert_eq!(
        spent.cost_from_provider,
        Some(false),
        "pi priced this itself; saying nothing would read as billed"
    );
    // The gauge, which comes from `get_session_stats` rather than from the
    // messages — it is the one figure the per-call usage cannot give.
    assert_eq!(spent.context_window, Some(128_000));
    assert_eq!(spent.context_used, Some(1242));
    // One model ran it, named by pi itself on every message.
    assert_eq!(spent.models.len(), 1);
    assert_eq!(spent.models[0].model, "stub-1");
}

/// A price of zero is not a price.
///
/// pi computes cost from the table in its model configuration, so an endpoint
/// nobody has priced reports `0` — the same number a free turn reports. Carried
/// as nothing rather than as zero, because every total on the usage page sums
/// this column and a zero there claims the turn cost nothing.
#[test]
fn an_unpriced_endpoint_reports_tokens_and_no_price() {
    let mut reader = PiNormaliser::default();
    push(&mut reader, Record::Started { epoch: "e".into() });
    push(
        &mut reader,
        Record::Sent {
            message: json!({"id":"ft-1","type":"prompt","message":"hello"}),
        },
    );
    push(
        &mut reader,
        Record::Received {
            message: json!({"type":"message_end","message":{
                "role":"assistant","model":"free-1","content":[],
                "usage":{"input":10,"output":5,"cacheRead":0,"cacheWrite":0,"totalTokens":15,
                         "cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},
                "stopReason":"stop"}}),
        },
    );
    let events = push(
        &mut reader,
        Record::Received {
            message: json!({"type":"agent_settled","aborted":false}),
        },
    );
    let spent = events
        .into_iter()
        .find_map(|event| match event {
            TurnEvent::TurnCompleted { usage, .. } => usage,
            _ => None,
        })
        .expect("no usage on the turn");
    assert_eq!(spent.input_tokens, 10);
    assert_eq!(spent.output_tokens, 5);
    assert_eq!(spent.cost_usd, None, "a zero would read as a free turn");
    assert_eq!(
        spent.cost_from_provider, None,
        "there is no amount for this to be about"
    );
}

/// A prompt an extension handled starts no run, so none of pi's run events ever
/// arrive for it.
///
/// A reader that waits for `agent_settled` leaves the turn open for ever, and
/// the session shows as working with nothing running.
#[test]
fn a_handled_prompt_ends_its_turn_without_a_run() {
    let mut reader = PiNormaliser::default();
    push(&mut reader, Record::Started { epoch: "e".into() });
    push(
        &mut reader,
        Record::Sent {
            message: json!({"id":"ft-1","type":"prompt","message":"/mycommand"}),
        },
    );
    assert!(reader.working());
    let events = push(
        &mut reader,
        Record::Received {
            message: json!({"id":"ft-1","type":"response","command":"prompt",
                            "success":true,"data":{"disposition":"handled"}}),
        },
    );
    assert!(
        events.iter().any(|e| matches!(
            e,
            TurnEvent::TurnCompleted {
                status: TurnStatus::Completed,
                ..
            }
        )),
        "a handled prompt left the turn open: {events:?}"
    );
    assert!(!reader.working());
}

/// A prompt pi refused never ran, and says why.
#[test]
fn a_refused_prompt_fails_its_turn_with_pis_own_words() {
    let mut reader = PiNormaliser::default();
    push(&mut reader, Record::Started { epoch: "e".into() });
    push(
        &mut reader,
        Record::Sent {
            message: json!({"id":"ft-1","type":"prompt","message":"hello"}),
        },
    );
    let events = push(
        &mut reader,
        Record::Received {
            message: json!({"id":"ft-1","type":"response","command":"prompt",
                            "success":false,"error":"No model selected"}),
        },
    );
    let detail = events.iter().find_map(|event| match event {
        TurnEvent::TurnCompleted {
            status: TurnStatus::Failed,
            detail,
            ..
        } => detail.clone(),
        _ => None,
    });
    assert_eq!(detail.as_deref(), Some("No model selected"));
}

/// A turn whose model call errored is a failed turn, not a finished one.
#[test]
fn a_provider_error_fails_the_turn_rather_than_completing_it() {
    let mut reader = PiNormaliser::default();
    push(&mut reader, Record::Started { epoch: "e".into() });
    push(
        &mut reader,
        Record::Sent {
            message: json!({"id":"ft-1","type":"prompt","message":"hello"}),
        },
    );
    push(
        &mut reader,
        Record::Received {
            message: json!({"type":"message_end","message":{
                "role":"assistant","content":[],"stopReason":"error",
                "errorMessage":"429 rate limit exceeded"}}),
        },
    );
    let events = push(
        &mut reader,
        Record::Received {
            message: json!({"type":"agent_settled","aborted":false}),
        },
    );
    let detail = events.iter().find_map(|event| match event {
        TurnEvent::TurnCompleted {
            status: TurnStatus::Failed,
            detail,
            ..
        } => detail.clone(),
        _ => None,
    });
    assert_eq!(detail.as_deref(), Some("429 rate limit exceeded"));
}

/// A new connection ends whatever the last one was in the middle of.
///
/// pi does not replay a run it was interrupted during, so a turn left open by a
/// process that is gone would sit in the transcript as work that never came
/// back.
#[test]
fn a_restart_closes_the_turn_the_last_connection_was_in() {
    let mut reader = PiNormaliser::default();
    push(
        &mut reader,
        Record::Started {
            epoch: "one".into(),
        },
    );
    push(
        &mut reader,
        Record::Sent {
            message: json!({"id":"ft-1","type":"prompt","message":"hello"}),
        },
    );
    let events = push(
        &mut reader,
        Record::Started {
            epoch: "two".into(),
        },
    );
    assert!(events.iter().any(|event| matches!(
        event,
        TurnEvent::TurnCompleted {
            status: TurnStatus::Interrupted,
            ..
        }
    )));
    assert!(!reader.working());
}

/// Turn and item ids belong to the connection that made them.
///
/// Otherwise a reconnect numbers its first turn `turn-1` again and a client
/// reading the whole journal sees one turn where there were two.
#[test]
fn ids_from_two_connections_do_not_collide() {
    let turns: Vec<_> = recorded()
        .into_iter()
        .filter_map(|event| match event {
            TurnEvent::TurnStarted { turn } => Some(turn.as_str().to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(turns.len(), 3);
    let unique: std::collections::BTreeSet<_> = turns.iter().collect();
    assert_eq!(
        unique.len(),
        3,
        "two connections reused a turn id: {turns:?}"
    );
}
