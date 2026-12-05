//! The pi bridge, driven against a deterministic fixture process.
//!
//! No model, no credentials and no tool execution. What is under test is the
//! transport: what the bridge sends, what it writes down, and what it does with
//! the answers it gets back — including the ones that are not what the
//! documentation says they will be.
use ft_core::pi::{Input, Record};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines};

struct Peer {
    input: DuplexStream,
    output: Lines<BufReader<DuplexStream>>,
    task: tokio::task::JoinHandle<anyhow::Result<()>>,
    _workspace: tempfile::TempDir,
}

/// A session file on disk for the bridge to reopen.
///
/// Real, because the bridge checks: a path that has gone is a session that was
/// lost rather than a resume that was refused, and the two take different
/// routes.
fn a_session_file(dir: &std::path::Path) -> String {
    let path = dir.join("fixture.jsonl");
    std::fs::write(&path, "{}\n").unwrap();
    path.to_string_lossy().into_owned()
}

impl Peer {
    async fn start(scenario: &str) -> Self {
        Self::start_with(scenario, None, &Default::default()).await
    }

    /// `saved` names a session file this bridge should try to reopen. `None`
    /// is a first connection; a path that does not exist is one whose session
    /// has gone.
    async fn start_with(
        scenario: &str,
        saved: Option<&str>,
        preferred: &ft_core::controls::Preferred,
    ) -> Self {
        let workspace = tempfile::tempdir().unwrap();
        if let Some(saved) = saved {
            std::fs::create_dir_all(workspace.path().join(".firetower")).unwrap();
            std::fs::write(
                workspace.path().join(".firetower/pi-test.json"),
                serde_json::json!({ "session": saved, "carry": null }).to_string(),
            )
            .unwrap();
        }
        let mut command = tokio::process::Command::new("python3");
        command
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pi.py"))
            .arg(scenario);
        let (input, reader) = tokio::io::duplex(65536);
        let (writer, output) = tokio::io::duplex(65536);
        let path = workspace.path().to_owned();
        let preferred = preferred.clone();
        let task = tokio::spawn(async move {
            ft_worker::pi::serve(
                command,
                "test",
                &path,
                &preferred,
                BufReader::new(reader),
                writer,
            )
            .await
        });
        Self {
            input,
            output: BufReader::new(output).lines(),
            task,
            _workspace: workspace,
        }
    }

    async fn record(&mut self) -> Record {
        let line =
            tokio::time::timeout(std::time::Duration::from_secs(10), self.output.next_line())
                .await
                .expect("the bridge said nothing in time")
                .unwrap()
                .expect("bridge output");
        serde_json::from_str(&line).unwrap()
    }

    /// Everything up to and including `Ready`.
    async fn ready(&mut self) -> Vec<Record> {
        let mut seen = Vec::new();
        loop {
            let record = self.record().await;
            let ready = matches!(record, Record::Ready { .. });
            assert!(!matches!(record, Record::Failed { .. }), "{record:?}");
            seen.push(record);
            if ready {
                return seen;
            }
        }
    }

    async fn send(&mut self, input: Input) {
        self.input
            .write_all(format!("{}\n", serde_json::to_string(&input).unwrap()).as_bytes())
            .await
            .unwrap();
    }

    /// Read on until pi's own stream carries a record of this type.
    async fn until(&mut self, kind: &str) -> Value {
        loop {
            if let Record::Received { message } = self.record().await {
                if message["type"] == kind {
                    return message;
                }
            }
        }
    }

    async fn finish(mut self) {
        self.input.shutdown().await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(15), self.task)
            .await
            .expect("the bridge did not stop")
            .unwrap()
            .unwrap();
    }

    /// The error a failed connection ended on.
    async fn failure(mut self) -> String {
        loop {
            match self.record().await {
                Record::Failed { detail } => {
                    let _ =
                        tokio::time::timeout(std::time::Duration::from_secs(15), &mut self.task)
                            .await;
                    return detail;
                }
                _ => continue,
            }
        }
    }
}

fn sent(records: &[Record]) -> Vec<String> {
    records
        .iter()
        .filter_map(|r| match r {
            Record::Sent { message } => message["type"].as_str().map(str::to_string),
            _ => None,
        })
        .collect()
}

/// **Before anything else, automatic retry goes off.**
///
/// Left on, pi turns a provider's refusal into a silent retry loop that can run
/// for hours: the session looks busy, nothing reaches Firetower, and nobody is
/// told. It is the first command on the wire so a turn can never start under
/// the wrong setting.
#[tokio::test]
async fn a_connection_turns_automatic_retry_off_before_it_does_anything_else() {
    let mut peer = Peer::start("plain").await;
    let records = peer.ready().await;
    assert_eq!(
        sent(&records).first().map(String::as_str),
        Some("set_auto_retry")
    );
    let first = records
        .iter()
        .find_map(|r| match r {
            Record::Sent { message } => Some(message.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(first["enabled"], false);
    peer.finish().await;
}

/// And a refusal stops the session rather than being noted and ignored.
#[tokio::test]
async fn a_session_does_not_start_with_automatic_retry_still_on() {
    let peer = Peer::start("retry-refused").await;
    let detail = peer.failure().await;
    assert!(
        detail.contains("automatic retry"),
        "the refusal was not reported: {detail}"
    );
}

/// A turn, end to end, with both directions written down.
#[tokio::test]
async fn a_prompt_is_journalled_and_its_turn_ends_on_agent_settled() {
    let mut peer = Peer::start("plain").await;
    peer.ready().await;
    peer.send(Input::Prompt {
        text: "what is in this repository".into(),
    })
    .await;
    // The prompt itself is journalled: pi never echoes one back, so this is the
    // only record that somebody typed anything.
    let mut saw_prompt = false;
    loop {
        match peer.record().await {
            Record::Sent { message } if message["type"] == "prompt" => {
                assert_eq!(message["message"], "what is in this repository");
                saw_prompt = true;
            }
            Record::Received { message } if message["type"] == "agent_settled" => break,
            _ => continue,
        }
    }
    assert!(saw_prompt);
    peer.finish().await;
}

/// The gauge is asked for and written down before the record that ends the
/// turn, so the turn it belongs to is still open when a reader sees it.
#[tokio::test]
async fn what_the_session_has_used_arrives_before_the_turn_closes() {
    let mut peer = Peer::start("plain").await;
    peer.ready().await;
    peer.send(Input::Prompt { text: "go".into() }).await;
    let mut stats_first = false;
    loop {
        match peer.record().await {
            Record::Stats {
                context_used,
                context_window,
                session_cost_usd,
                ..
            } => {
                assert_eq!(context_used, Some(120));
                assert_eq!(context_window, Some(128_000));
                assert_eq!(session_cost_usd, Some(0.5));
                stats_first = true;
            }
            Record::Received { message } if message["type"] == "agent_settled" => break,
            _ => continue,
        }
    }
    assert!(stats_first, "the turn closed with no reading beside it");
    peer.finish().await;
}

/// `agent_end` repeats every message the run produced, which this log already
/// has. The event is kept and its payload is not.
#[tokio::test]
async fn the_run_summary_is_kept_without_repeating_the_whole_conversation() {
    let mut peer = Peer::start("plain").await;
    peer.ready().await;
    peer.send(Input::Prompt { text: "go".into() }).await;
    let ended = peer.until("agent_end").await;
    assert_eq!(
        ended["messages"], 2,
        "the messages should be counted, not repeated"
    );
    peer.finish().await;
}

/// **The hang.** A prompt an extension handled starts no run, so no
/// `agent_settled` arrives for it — and a bridge that waits for one accepts no
/// further prompt for the life of the session.
#[tokio::test]
async fn a_handled_prompt_does_not_leave_the_connection_waiting() {
    let mut peer = Peer::start("handled").await;
    peer.ready().await;
    peer.send(Input::Prompt {
        text: "/somecommand".into(),
    })
    .await;
    loop {
        if let Record::Received { message } = peer.record().await {
            if message["command"] == "prompt" {
                assert_eq!(message["data"]["disposition"], "handled");
                break;
            }
        }
    }
    // The proof is that a second prompt is still taken.
    peer.send(Input::Prompt {
        text: "/another".into(),
    })
    .await;
    loop {
        if let Record::Sent { message } = peer.record().await {
            if message["type"] == "prompt" && message["message"] == "/another" {
                break;
            }
        }
    }
    peer.finish().await;
}

/// Stopping a turn reaches pi as `abort`, and comes back as *stopped*.
#[tokio::test]
async fn stopping_a_turn_aborts_it_and_reports_it_as_stopped() {
    let mut peer = Peer::start("abortable").await;
    peer.ready().await;
    peer.send(Input::Prompt {
        text: "something long".into(),
    })
    .await;
    peer.until("message_update").await;
    peer.send(Input::Cancel).await;
    let settled = peer.until("agent_settled").await;
    assert_eq!(settled["aborted"], true);
    peer.finish().await;
}

/// Nothing to stop, nothing sent. A cancel between turns is not a command pi
/// should have to refuse.
#[tokio::test]
async fn stopping_a_resting_session_sends_nothing() {
    let mut peer = Peer::start("plain").await;
    peer.ready().await;
    peer.send(Input::Cancel).await;
    peer.send(Input::Prompt { text: "go".into() }).await;
    // The next thing written is the prompt, not an abort.
    loop {
        if let Record::Sent { message } = peer.record().await {
            assert_ne!(message["type"], "abort");
            if message["type"] == "prompt" {
                break;
            }
        }
    }
    peer.finish().await;
}

/// A session that was open before is reopened by its file.
#[tokio::test]
async fn a_restart_reopens_the_session_it_was_in() {
    let held = tempfile::tempdir().unwrap();
    let saved = a_session_file(held.path());
    let mut peer = Peer::start_with("plain", Some(&saved), &Default::default()).await;
    let records = peer.ready().await;
    assert_eq!(
        sent(&records),
        ["set_auto_retry", "switch_session", "get_state"],
        "a resume should be one switch and one check"
    );
    peer.finish().await;
}

/// **pi does not report a refused resume.**
///
/// Asked for a session it cannot open, it answers `success: true,
/// cancelled: false` and quietly opens a fresh empty one with a new id —
/// verified against v1.8.0. So a bridge that reads the response alone believes
/// a resume that did not happen, and the conversation silently restarts from
/// nothing. The check is what state is open afterwards.
#[tokio::test]
async fn a_resume_that_silently_opened_a_different_session_is_a_failure() {
    let held = tempfile::tempdir().unwrap();
    let saved = a_session_file(held.path());
    let peer = Peer::start_with("resume-silently-new", Some(&saved), &Default::default()).await;
    let detail = peer.failure().await;
    assert!(
        detail.contains("did not reopen this session"),
        "a silently new session was accepted as a resume: {detail}"
    );
    assert!(
        detail.contains("still on disk"),
        "the failure should say the conversation is intact: {detail}"
    );
}

/// An extension can cancel a switch, and that is a refusal pi *does* report.
#[tokio::test]
async fn a_cancelled_resume_is_a_failure_rather_than_a_fresh_session() {
    let held = tempfile::tempdir().unwrap();
    let saved = a_session_file(held.path());
    let peer = Peer::start_with("resume-cancelled", Some(&saved), &Default::default()).await;
    let detail = peer.failure().await;
    assert!(detail.contains("cancelled"), "{detail}");
}

/// A session file that has gone is a session that was lost, not a resume that
/// was refused — the volume was wiped, or the host was replaced. Failing on it
/// would strand a workspace over something nobody did.
#[tokio::test]
async fn a_session_file_that_no_longer_exists_starts_a_fresh_one() {
    let mut peer = Peer::start_with(
        "plain",
        Some("/sessions/gone-forever.jsonl"),
        &Default::default(),
    )
    .await;
    let records = peer.ready().await;
    assert_eq!(
        sent(&records),
        ["set_auto_retry", "get_state"],
        "nothing should have been asked to reopen"
    );
    peer.finish().await;
}

/// A line that is not JSON on the protocol stream ends the connection, rather
/// than being guessed at.
#[tokio::test]
async fn a_line_that_is_not_a_record_stops_the_connection() {
    let peer = Peer::start("noise").await;
    let detail = peer.failure().await;
    assert!(
        detail.contains("could not read"),
        "a bare line on the protocol stream was guessed at: {detail}"
    );
}

/// A prompt pi rejected does not leave the connection believing a run started.
#[tokio::test]
async fn a_refused_prompt_leaves_the_connection_able_to_take_another() {
    let mut peer = Peer::start("refused").await;
    peer.ready().await;
    peer.send(Input::Prompt { text: "one".into() }).await;
    loop {
        if let Record::Received { message } = peer.record().await {
            if message["command"] == "prompt" {
                assert_eq!(message["success"], false);
                break;
            }
        }
    }
    peer.send(Input::Prompt { text: "two".into() }).await;
    loop {
        if let Record::Sent { message } = peer.record().await {
            if message["type"] == "prompt" && message["message"] == "two" {
                break;
            }
        }
    }
    peer.finish().await;
}

/// A remembered model that pi will not take leaves the session running on
/// whatever pi already had, rather than refusing to start.
#[tokio::test]
async fn a_setting_pi_refuses_does_not_stop_the_session() {
    let preferred = ft_core::controls::Preferred {
        model: Some("retired/model-9".into()),
        effort: Some("max".into()),
        ..Default::default()
    };
    let mut peer = Peer::start_with("plain", None, &preferred).await;
    let records = peer.ready().await;
    let names = sent(&records);
    assert!(names.contains(&"set_model".to_string()), "{names:?}");
    assert!(
        names.contains(&"set_thinking_level".to_string()),
        "{names:?}"
    );
    // Both were refused by the fixture, and the connection came up anyway.
    assert!(records.iter().any(|r| matches!(r, Record::Ready { .. })));
    peer.finish().await;
}
