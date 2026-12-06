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
    // Both calls' prices, added. A tolerance rather than an equality: what is
    // being pinned is that the turn's price is the sum of its calls, not the
    // associativity of two floats.
    let priced = spent.cost_usd.expect("the turn carried no price");
    assert!(
        (priced - 0.0070950).abs() < 1e-9,
        "the turn's price is not the sum of its two calls: {priced}"
    );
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

/// Every turn's bill, added up, is what pi says the session has spent.
///
/// This is what `get_session_stats` is for. The per-call figures on
/// `message_end` are the bill — they are per turn without any differencing,
/// unlike ACP's totals — and pi's own cumulative number is the independent
/// statement to check them against. A reader that took the last message's usage
/// for the turn's, or differenced totals that were never cumulative, disagrees
/// with pi here and nowhere else.
#[test]
fn the_turns_add_up_to_what_pi_says_the_session_spent() {
    let journal = include_str!("streams/pi.ndjson");
    let mut reader = Reader::for_agent(ft_core::Agent::Pi);

    let mut billed = 0.0;
    let mut tokens = 0u64;
    for line in journal.lines() {
        for event in reader.push(line) {
            if let TurnEvent::TurnCompleted {
                usage: Some(usage), ..
            } = event
            {
                billed += usage.cost_usd.unwrap_or(0.0);
                tokens += usage.input_tokens
                    + usage.output_tokens
                    + usage.cache_read_tokens.unwrap_or(0)
                    + usage.cache_write_tokens.unwrap_or(0);
            }
        }
    }

    // What pi last reported for the whole session, out of the final `Stats`.
    let last: serde_json::Value = journal
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|record| record["pi"] == "Stats")
        .expect("the journal has no reading in it");
    let said_cost = last["session_cost_usd"].as_f64().unwrap();
    let said_tokens = last["session_tokens"].as_u64().unwrap();

    assert!(
        (billed - said_cost).abs() < 1e-9,
        "the turns add up to {billed} and pi says {said_cost}"
    );
    assert_eq!(
        tokens, said_tokens,
        "the turns add up to {tokens} tokens and pi says {said_tokens}"
    );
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

/// A turn pays for what it spent, including the parts that are not the model
/// answering.
///
/// pi counts compaction and a tool's nested model work in the session's own
/// totals, so a reader that skipped them would report a turn cheaper than the
/// session it is part of — which is exactly the disagreement
/// `get_session_stats` is there to expose.
#[test]
fn a_turn_pays_for_its_compaction_and_its_tools_own_model_calls() {
    fn usage(total: f64, input: u64) -> serde_json::Value {
        json!({"input": input, "output": 1, "cacheRead": 0, "cacheWrite": 0,
               "totalTokens": input + 1,
               "cost": {"input": total, "output": 0.0, "cacheRead": 0, "cacheWrite": 0,
                        "total": total, "totalFromProvider": true}})
    }

    let mut reader = PiNormaliser::default();
    push(&mut reader, Record::Started { epoch: "e".into() });
    push(
        &mut reader,
        Record::Sent {
            message: json!({"id":"ft-1","type":"prompt","message":"go"}),
        },
    );
    // The context overflowed and pi summarised its way out of it.
    push(
        &mut reader,
        Record::Received {
            message: json!({"type":"compaction_end","reason":"overflow","aborted":false,
                            "willRetry":true,"result":{"usage": usage(0.25, 30_000)}}),
        },
    );
    // A tool that called a model of its own.
    push(
        &mut reader,
        Record::Received {
            message: json!({"type":"message_end","message":{
                "role":"toolResult","toolName":"codemode","isError":false,
                "content":[],"usage": usage(0.5, 200)}}),
        },
    );
    // And the answer itself.
    push(
        &mut reader,
        Record::Received {
            message: json!({"type":"message_end","message":{
                "role":"assistant","model":"m","content":[],
                "stopReason":"stop","usage": usage(1.0, 100)}}),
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
    assert_eq!(spent.input_tokens, 30_000 + 200 + 100);
    assert_eq!(spent.output_tokens, 3);
    assert_eq!(spent.cost_usd, Some(1.75));
    assert_eq!(spent.cost_from_provider, Some(true));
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

// ── the model picker ─────────────────────────────────────────────────────

/// What pi answered `get_available_models` with is what the picker offers.
///
/// A pi session reported no controls at all until this was read, so nothing
/// ever said which model was running and the picker was drawn empty over a
/// session that had run turns.
#[test]
fn the_models_pi_lists_are_the_ones_the_picker_offers() {
    let mut reader = PiNormaliser::default();
    push(&mut reader, Record::Started { epoch: "e".into() });
    push(&mut reader, available());

    let choices = reader.models();
    assert_eq!(choices.len(), 2, "{choices:?}");
    assert_eq!(choices[0].value, "openrouter/qwen/qwen3-30b-a3b");
    assert_eq!(choices[0].label, "Qwen: Qwen3 30B A3B");
    // A classifier is not something a session can be switched to, and pi
    // lists both under the one command.
    assert!(
        !choices.iter().any(|c| c.value.contains("clef")),
        "{choices:?}"
    );
}

/// **The exact exchange from Kevin's session.**
///
/// He picked a Qwen model, pi answered `success: false`, and the bridge
/// carried on into a whole conversation on `moonshotai/kimi-k2.7-code` with
/// nobody told. Two things have to be true of that answer: the model showing
/// is the one that is running, and the refusal is said in words somebody can
/// act on.
#[test]
fn a_model_pi_refused_is_not_the_model_the_picker_shows() {
    let mut reader = PiNormaliser::default();
    push(&mut reader, Record::Started { epoch: "e".into() });
    push(&mut reader, available());
    push(
        &mut reader,
        Record::Received {
            message: json!({"id":"ft-2","type":"response","command":"get_state","success":true,
                            "data":{"model":{"id":"moonshotai/kimi-k2.7-code",
                                             "provider":"openrouter"}}}),
        },
    );
    push(
        &mut reader,
        Record::Received {
            message: json!({"id":"ft-2","type":"response","command":"set_model","success":false,
                            "error":"Model not found: openrouter/qwen/qwen4-35b-a3b"}),
        },
    );

    assert_eq!(
        reader.model_choice().as_deref(),
        Some("openrouter/moonshotai/kimi-k2.7-code"),
        "a refusal must leave the last accepted value showing"
    );
    let said = reader.take_refusals();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("Model not found: openrouter/qwen/qwen4-35b-a3b"),
        "pi's own reason is the useful half: {}",
        said[0]
    );
    assert!(
        reader.take_refusals().is_empty(),
        "one refusal is reported once"
    );
}

/// And a model pi took is the model it then reports.
#[test]
fn a_model_pi_accepted_becomes_the_one_in_force() {
    let mut reader = PiNormaliser::default();
    push(&mut reader, Record::Started { epoch: "e".into() });
    push(
        &mut reader,
        Record::Received {
            message: json!({"id":"ft-pick-2","type":"response","command":"set_model",
                            "success":true,
                            "data":{"id":"qwen/qwen3-30b-a3b","provider":"openrouter",
                                    "contextWindow":262144}}),
        },
    );
    assert_eq!(
        reader.model_choice().as_deref(),
        Some("openrouter/qwen/qwen3-30b-a3b")
    );
    assert!(reader.take_refusals().is_empty());
}

/// A `message_end` names the model and not its provider, so the provider is
/// looked up in what pi said it has.
///
/// Without that the picker has `qwen/qwen3-30b-a3b` and offers
/// `openrouter/qwen/qwen3-30b-a3b`, which matches nothing and draws the empty
/// picker this all started with.
#[test]
fn a_model_named_without_its_provider_is_still_found() {
    let mut reader = PiNormaliser::default();
    push(&mut reader, Record::Started { epoch: "e".into() });
    push(&mut reader, available());
    push(
        &mut reader,
        Record::Received {
            message: json!({"type":"message_end",
                            "message":{"role":"assistant","model":"qwen/qwen3-30b-a3b"}}),
        },
    );
    assert_eq!(
        reader.model_choice().as_deref(),
        Some("openrouter/qwen/qwen3-30b-a3b")
    );
}

/// pi's answer to `get_available_models`, abridged the way the bridge
/// journals it — see `ft_worker::pi::journal`.
fn available() -> Record {
    Record::Received {
        message: json!({"id":"ft-3","type":"response","command":"get_available_models",
                        "success":true,
                        "data":{"models":[
                            {"type":"chat","id":"qwen/qwen3-30b-a3b",
                             "name":"Qwen: Qwen3 30B A3B","provider":"openrouter"},
                            {"type":"chat","id":"moonshotai/kimi-k2.7-code",
                             "name":"MoonshotAI: Kimi K2.7 Code","provider":"openrouter"},
                            {"type":"classifier","id":"cloudflare/clef",
                             "name":"Cloudflare: Clef","provider":"openrouter"}]}}),
    }
}
// ── approvals ────────────────────────────────────────────────────────────

/// One tool call held at Firetower's gate, in the shape pi carries it.
fn a_dialog(id: &str, title: &str) -> Record {
    Record::Received {
        message: json!({
            "type": "extension_ui_request", "id": id, "method": "confirm", "title": title,
            "message": serde_json::to_string(&json!({
                "tool": "bash", "input": {"command": "rm /tmp/scratch"}
            })).unwrap(),
        }),
    }
}

fn opened(events: &[TurnEvent]) -> Vec<(String, String, serde_json::Value)> {
    events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::RequestOpened {
                req, detail, args, ..
            } => Some((req.to_string(), detail.clone(), args.clone())),
            _ => None,
        })
        .collect()
}

/// A tool call the gate is holding becomes a question, named by the tool and
/// carrying what it was called with — which is where whatever draws the card
/// and whatever writes the notification both look.
#[test]
fn a_held_tool_call_opens_a_question() {
    let mut reader = PiNormaliser::default();
    push(&mut reader, Record::Started { epoch: "e".into() });
    push(
        &mut reader,
        Record::Sent {
            message: json!({"id":"ft-1","type":"prompt","message":"delete it"}),
        },
    );
    let events = push(&mut reader, a_dialog("abc", "firetower:approve:e"));
    let asked = opened(&events);
    assert_eq!(asked.len(), 1, "{events:?}");
    assert_eq!(asked[0].0, "e:\"abc\"");
    assert_eq!(asked[0].1, "bash");
    assert_eq!(asked[0].2["command"], "rm /tmp/scratch");
}

/// **A UI request arriving is not an approval being asked.**
///
/// `notify`, `setStatus`, `setWidget`, `setTitle` and `set_editor_text` are
/// fire-and-forget and still carry an `id`; another extension's dialog carries
/// one too, and so does one of ours written for a connection that has gone.
/// None of them is a question anybody has to answer, and each is kept where
/// somebody debugging a session can see it.
#[test]
fn nothing_else_on_the_channel_becomes_a_question() {
    let mut reader = PiNormaliser::default();
    push(&mut reader, Record::Started { epoch: "e".into() });
    push(
        &mut reader,
        Record::Sent {
            message: json!({"id":"ft-1","type":"prompt","message":"go"}),
        },
    );
    let mut events = Vec::new();
    // The right title on a method that wants no answer.
    events.extend(push(
        &mut reader,
        Record::Received {
            message: json!({"type":"extension_ui_request","id":"n1","method":"setTitle",
                            "title":"firetower:approve:e"}),
        },
    ));
    events.extend(push(
        &mut reader,
        Record::Received {
            message: json!({"type":"extension_ui_request","id":"n2","method":"notify",
                            "message":"hello","notifyType":"info"}),
        },
    ));
    // The right method under somebody else's title.
    events.extend(push(&mut reader, a_dialog("n3", "some other extension")));
    // And ours, from the connection before this one.
    events.extend(push(&mut reader, a_dialog("n4", "firetower:approve:older")));

    assert!(opened(&events).is_empty(), "{events:?}");
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, TurnEvent::Raw { .. }))
            .count(),
        4,
        "records were dropped rather than kept: {events:?}"
    );
}

/// What was decided is read off the record that says so, not off the wire.
///
/// pi's `confirm` carries one bit back, so *allow* and *allow always* are the
/// same three bytes on the stream — and the difference between them is the
/// difference between a session where somebody approved one command and one
/// where they stopped being asked.
#[test]
fn a_decision_resolves_the_question_and_says_which_it_was() {
    for decision in [
        ft_core::turn::Decision::Allow,
        ft_core::turn::Decision::AllowAlways,
        ft_core::turn::Decision::Deny {
            reason: Some("not that one".into()),
        },
    ] {
        let mut reader = PiNormaliser::default();
        push(&mut reader, Record::Started { epoch: "e".into() });
        push(
            &mut reader,
            Record::Sent {
                message: json!({"id":"ft-1","type":"prompt","message":"go"}),
            },
        );
        push(&mut reader, a_dialog("abc", "firetower:approve:e"));
        let events = push(
            &mut reader,
            Record::Decided {
                req: "e:\"abc\"".into(),
                decision: decision.clone(),
            },
        );
        let resolved: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                TurnEvent::RequestResolved { req, decision } => {
                    Some((req.to_string(), decision.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(resolved, vec![("e:\"abc\"".to_string(), Some(decision))]);
        // And a second answer to the same question resolves nothing, so a
        // reconnect cannot make the card come back and go again.
        let again = push(
            &mut reader,
            Record::Decided {
                req: "e:\"abc\"".into(),
                decision: ft_core::turn::Decision::Allow,
            },
        );
        assert!(again.is_empty(), "{again:?}");
    }
}

/// A turn that ends leaves nothing waiting on it. Without this the card sits
/// on the screen for ever, over a tool call nothing is going to run.
#[test]
fn a_turn_that_ends_resolves_what_was_still_being_asked() {
    let mut reader = PiNormaliser::default();
    push(&mut reader, Record::Started { epoch: "e".into() });
    push(
        &mut reader,
        Record::Sent {
            message: json!({"id":"ft-1","type":"prompt","message":"go"}),
        },
    );
    push(&mut reader, a_dialog("abc", "firetower:approve:e"));
    let events = push(
        &mut reader,
        Record::Received {
            message: json!({"type":"agent_settled","aborted":false}),
        },
    );
    assert!(
        events.iter().any(|e| matches!(
            e,
            TurnEvent::RequestResolved { req, decision: None } if req.to_string() == "e:\"abc\""
        )),
        "{events:?}"
    );
}
