//! What a pi session really does, against a real pi and a real provider.
//!
//! Both of these are `#[ignore]`d: they fetch from the internet, one of them
//! spends somebody's money, and neither belongs in CI. They are here because
//! fixtures prove the shape and not the agent — see `docs/adding-an-agent.md`
//! — and because the one thing a stub cannot tell you is whether a provider
//! reports a cost it actually billed.
//!
//! ```sh
//! # The install, into a worker root with nothing in it.
//! cargo test -p ft-worker --test pi_live -- --ignored --nocapture \
//!     installs_into_an_empty_worker_root
//!
//! # A turn, end to end. Needs a provider key in the environment and nothing
//! # else: pi reads each provider's own variable, so swapping providers is one
//! # variable and no code change.
//! export OPENROUTER_API_KEY=…
//! cargo test -p ft-worker --test pi_live -- --ignored --nocapture \
//!     a_turn_streams_back_is_metered_can_be_stopped_and_is_remembered
//! ```
//!
//! `FIRETOWER_PI_BIN` points at a pi to drive, if it is not on `PATH`.
//! `FIRETOWER_PI_MODEL` chooses the model, as `<provider>/<id>`.
use ft_core::normalise::Reader;
use ft_core::pi::Input;
use ft_core::turn::{ItemKind, StreamKind, TurnEvent, TurnStatus};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

/// Cheap, lists its own prices, and calls tools reliably enough to read a file.
const MODEL: &str = "openrouter/~z-ai/glm-flash-latest";

fn pi_binary() -> PathBuf {
    std::env::var_os("FIRETOWER_PI_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("pi"))
}

/// The provider variables pi reads for itself. One of them has to be set.
fn a_key_is_present() -> bool {
    [
        "OPENROUTER_API_KEY",
        "ANTHROPIC_API_KEY",
        "OPENAI_API_KEY",
        "GEMINI_API_KEY",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()))
}

/// Fetch pi onto a root with nothing in it, and prove the copy that answers is
/// the copy that was installed.
///
/// Against an empty root rather than this machine, which already has one and is
/// exactly why it would lie.
#[tokio::test]
#[ignore = "downloads 48MB from GitHub"]
async fn installs_into_an_empty_worker_root() {
    let root = tempfile::tempdir().unwrap();
    let began = std::time::Instant::now();
    // **No version requested, deliberately.** `install` names the directory
    // from what the binary says it is, and the fallback behind that reads
    // whatever was *asked for*. `None` leaves the fallback nothing to cover a
    // failure with: if the version read times out, the directory is called
    // `unknown`, and the assertion below says so instead of passing.
    //
    // That is not hypothetical. pi is ad-hoc signed with 25,107 page hashes
    // over 103 MB, and the kernel validates all of them the first time an
    // inode runs — 5.6 s on an idle machine and 21.5 s on a busy one, against
    // a third of a second of our own CPU. A ten-second budget fit the first
    // and not the second.
    let installed = ft_worker::runtime::install(root.path(), ft_core::Agent::Pi, None)
        .await
        .expect("installing pi");
    println!(
        "installed pi {} into {} in {:.1}s",
        installed.version,
        installed.bin.display(),
        began.elapsed().as_secs_f32()
    );
    assert_eq!(
        installed.version,
        ft_core::releases::PI_VERSION,
        "the directory was not named from what the binary said"
    );
    assert_ne!(
        installed.version, "unknown",
        "the version read timed out and the fallback had nothing to offer"
    );

    // `agents/<name>/<version>/bin/`, because that is the directory appended
    // to a session's PATH.
    assert!(installed.bin.ends_with("bin"));
    assert!(installed
        .bin
        .to_string_lossy()
        .contains(&format!("pi/{}/bin", installed.version)));

    // A directory, not a binary. All of it has to survive the staging rename
    // or the binary starts and cannot find its own runtime.
    for part in [
        "pi",
        "native",
        "assets",
        "theme",
        "export-html",
        "photon_rs_bg.wasm",
    ] {
        assert!(
            installed.bin.join(part).exists(),
            "{part} did not survive the install"
        );
    }

    // And the copy on the session's PATH is this one. Appended rather than
    // prepended, so a machine with its own pi keeps using it — which is why
    // this asserts the directory is *on* the PATH rather than first on it.
    let path = ft_worker::runtime::path_with_agents(root.path()).await;
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    assert!(
        dirs.contains(&installed.bin),
        "the installed copy is not on the session PATH: {path:?}"
    );
    // And it answers `--version`, which is what every probe in the worker
    // reads to decide whether the agent is there at all.
    let said = tokio::process::Command::new(installed.bin.join("pi"))
        .arg("--version")
        .envs(ft_core::Agent::Pi.env().iter().copied())
        .output()
        .await
        .expect("asking the installed pi its version");
    let said = String::from_utf8_lossy(&said.stdout).trim().to_string();
    println!("installed copy says: {said}");
    assert_eq!(
        ft_core::releases::version_in(&said).as_deref(),
        Some(ft_core::releases::PI_VERSION)
    );
}

/// Everything #650 says done looks like, in one session.
///
/// A turn that streams back with a token-and-cost row on it; a turn stopped
/// half way, which must be **stopped** and not **failed**; and then a second
/// connection — the worker restarting — whose follow-up remembers the first
/// answer.
#[tokio::test]
#[ignore = "spends a provider key"]
async fn a_turn_streams_back_is_metered_can_be_stopped_and_is_remembered() {
    assert!(
        a_key_is_present(),
        "set a provider key pi reads, for example OPENROUTER_API_KEY"
    );
    let workspace = tempfile::tempdir().unwrap();
    let agent_home = tempfile::tempdir().unwrap();
    // The name is the evidence. A follow-up can only say it if the first
    // answer really came back with the conversation — a model asked what a
    // ledger service does will write a convincing paragraph from nothing.
    std::fs::write(
        workspace.path().join("README.md"),
        "# marmalade-slipway\n\nA tiny service that adds up what each agent turn \
         cost and writes one row per turn. Nothing else.\n",
    )
    .unwrap();

    let model = std::env::var("FIRETOWER_PI_MODEL").unwrap_or_else(|_| MODEL.into());
    println!("\n── model: {model}\n");

    // ── one turn, and then one stopped half way ──────────────────────────
    let journal = Arc::new(Mutex::new(Vec::new()));
    let mut session =
        Session::start(workspace.path(), agent_home.path(), &model, journal.clone()).await;
    session
        .turn("Read README.md and summarise it in one short sentence.")
        .await;
    let first = session.report("a turn that streams back and is metered");
    assert_eq!(first.status, Some(TurnStatus::Completed));
    assert!(
        !first.said.trim().is_empty(),
        "nothing streamed into the transcript"
    );
    let spent = first
        .usage
        .clone()
        .expect("the turn carried no usage at all");
    assert!(
        spent.input_tokens > 0 && spent.output_tokens > 0,
        "a real turn reported no tokens: {spent:?}"
    );
    assert!(
        spent.cost_usd.is_some_and(|cost| cost > 0.0),
        "a priced model reported no cost: {spent:?}"
    );
    println!(
        "   cost_usd {:?}  cost_from_provider {:?}",
        spent.cost_usd, spent.cost_from_provider
    );
    // Which session pi is in, so the restart can be held to reopening it.
    let opened = session
        .opened()
        .expect("the connection never said which session it was in");

    session
        .stop_midway("Write a 400 word description of what a ledger service does. Take your time.")
        .await;
    let stopped = session.report("a turn stopped half way");
    assert_eq!(
        stopped.status,
        Some(TurnStatus::Interrupted),
        "stopping a turn must report it stopped, never failed"
    );
    session.finish().await;

    // ── the worker restarts, and the conversation is still there ─────────
    //
    // The same journal, because that is what agentd keeps: one log per
    // session, appended to by every connection. A client reconnecting reads
    // the whole thing.
    let mut session =
        Session::start(workspace.path(), agent_home.path(), &model, journal.clone()).await;

    // **The resume, asserted on what this code did rather than on what a model
    // chose to say.** Whether it echoes a project name back is the model's
    // business and belongs in the output below, where a person reads it — a
    // model is not a deterministic oracle and must not decide whether CI is
    // green. What is this change's responsibility is that the second
    // connection reopened the conversation rather than starting a new one, and
    // pi's own answers say so.
    assert_eq!(
        session.asked_to_reopen().as_deref(),
        Some(opened.as_str()),
        "the restart did not ask pi to reopen the session the first one saved"
    );
    assert_eq!(
        session.opened().as_deref(),
        Some(opened.as_str()),
        "it came up on a different session than the one it asked for"
    );
    // pi's own count of what it loaded. A resume that silently opened a fresh
    // session reports zero here — which is exactly what it does for a path it
    // cannot open, and the whole reason the bridge asks.
    let carried = session
        .messages_loaded()
        .expect("pi did not report its state");
    assert!(
        carried > 0,
        "pi reopened the session and found no conversation in it"
    );
    println!("── pi loaded {carried} messages from the session it reopened\n");

    session
        .turn(
            "Earlier in this conversation you read a file for me. Reply with only the name of \
             the project in it. Do not use any tools.",
        )
        .await;
    let after = session.report("a follow-up after the worker restarted");
    assert_eq!(after.status, Some(TurnStatus::Completed));
    assert!(
        !after.said.trim().is_empty(),
        "the follow-up said nothing at all"
    );
    let spent = after.usage.expect("the follow-up carried no usage");
    assert!(
        spent.input_tokens > 0,
        "the follow-up was never sent to a model: {spent:?}"
    );
    session.finish().await;
}

/// One connection to pi, read the way the control plane reads it.
struct Session {
    input: DuplexStream,
    journal: Arc<Mutex<Vec<String>>>,
    seen: Arc<Mutex<usize>>,
    /// Where this connection's own lines begin in the shared journal. agentd
    /// appends every connection to one log, so "what did *this* one do" is a
    /// question that needs an answer.
    began: usize,
    task: tokio::task::JoinHandle<anyhow::Result<()>>,
    pump: tokio::task::JoinHandle<()>,
}

/// What one turn amounted to, as the interface would have it.
#[derive(Debug, Default, Clone)]
struct Turn {
    said: String,
    typed: String,
    tools: Vec<String>,
    status: Option<TurnStatus>,
    usage: Option<ft_core::turn::Usage>,
    detail: Option<String>,
}

impl Session {
    async fn start(
        workspace: &Path,
        agent_home: &Path,
        model: &str,
        journal: Arc<Mutex<Vec<String>>>,
    ) -> Self {
        let mut command = tokio::process::Command::new(pi_binary());
        command.args(["--mode", "rpc"]);
        command.envs(ft_core::Agent::Pi.env().iter().copied());
        // The session's own directory, as `prepare_agent_home` gives it.
        command.env(ft_core::Agent::Pi.home_var().unwrap(), agent_home);

        let preferred = ft_core::controls::Preferred {
            model: Some(model.to_string()),
            ..Default::default()
        };
        let (input, reader) = tokio::io::duplex(1 << 20);
        let (writer, output) = tokio::io::duplex(1 << 20);
        let path = workspace.to_owned();
        let task = tokio::spawn(async move {
            ft_worker::pi::serve(
                command,
                "live",
                &path,
                &preferred,
                BufReader::new(reader),
                writer,
            )
            .await
        });
        // Appended to the journal, exactly as agentd would have written it.
        let from = journal.lock().unwrap().len();
        let kept = journal.clone();
        let pump = tokio::spawn(async move {
            let mut lines = BufReader::new(output).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                kept.lock().unwrap().push(line);
            }
        });
        let session = Self {
            input,
            journal,
            seen: Arc::new(Mutex::new(from)),
            began: from,
            task,
            pump,
        };
        session.wait_for("\"pi\":\"Ready\"", 60).await;
        session
    }

    async fn send(&mut self, input: Input) {
        self.input
            .write_all(format!("{}\n", serde_json::to_string(&input).unwrap()).as_bytes())
            .await
            .unwrap();
    }

    /// Wait for a journal line containing this, from where we last looked.
    async fn wait_for(&self, needle: &str, seconds: u64) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
        loop {
            let found = {
                let lines = self.journal.lock().unwrap();
                let from = *self.seen.lock().unwrap();
                lines.iter().skip(from).any(|l| l.contains(needle))
            };
            if found {
                return true;
            }
            if std::time::Instant::now() > deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    async fn turn(&mut self, text: &str) {
        self.send(Input::Prompt { text: text.into() }).await;
        assert!(
            self.wait_for("\"type\":\"agent_settled\"", 180).await,
            "the turn never settled"
        );
    }

    /// Start a turn and stop it once it has started speaking.
    async fn stop_midway(&mut self, text: &str) {
        self.send(Input::Prompt { text: text.into() }).await;
        assert!(
            self.wait_for("\"type\":\"message_update\"", 120).await,
            "it never began streaming, so there was nothing to stop"
        );
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        self.send(Input::Cancel).await;
        assert!(
            self.wait_for("\"type\":\"agent_settled\"", 120).await,
            "it never settled after being stopped"
        );
    }

    /// Every journal line this connection wrote.
    fn mine(&self) -> Vec<serde_json::Value> {
        let lines = self.journal.lock().unwrap();
        lines
            .iter()
            .skip(self.began)
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// The session pi says it is in, out of this connection's `Ready`.
    fn opened(&self) -> Option<String> {
        self.mine()
            .iter()
            .filter(|r| r["pi"] == "Ready")
            .filter_map(|r| r["file"].as_str().map(str::to_owned))
            .next_back()
    }

    /// The session this connection asked pi to reopen, if it asked.
    fn asked_to_reopen(&self) -> Option<String> {
        self.mine()
            .iter()
            .filter(|r| r["pi"] == "Sent" && r["message"]["type"] == "switch_session")
            .filter_map(|r| r["message"]["sessionPath"].as_str().map(str::to_owned))
            .next_back()
    }

    /// How many messages pi says the session it opened holds.
    ///
    /// Its own count, off the `get_state` the bridge asks after a resume —
    /// which is the question that tells a reopened conversation from a fresh
    /// empty one, because pi reports a success either way.
    fn messages_loaded(&self) -> Option<u64> {
        self.mine()
            .iter()
            .filter(|r| r["pi"] == "Received" && r["message"]["command"] == "get_state")
            .filter_map(|r| r["message"]["data"]["messageCount"].as_u64())
            .next_back()
    }

    /// Everything since the last report, read by pi's normaliser.
    fn report(&self, what: &str) -> Turn {
        let lines = self.journal.lock().unwrap().clone();
        let mut reader = Reader::for_agent(ft_core::Agent::Pi);
        let events: Vec<TurnEvent> = lines.iter().flat_map(|line| reader.push(line)).collect();
        let from = {
            let mut seen = self.seen.lock().unwrap();
            let was = *seen;
            *seen = lines.len();
            was
        };
        // Only the last turn's events matter to a report; the normaliser has
        // to be fed the whole journal to get there, which is also what a
        // reconnecting client does.
        let mut turn = Turn::default();
        for event in &events {
            match event {
                // Each one starts afresh, so what is left at the end is the
                // last turn in the journal — which is the one just run.
                TurnEvent::TurnStarted { .. } => turn = Turn::default(),
                TurnEvent::ContentDelta { stream, delta, .. } => match stream {
                    StreamKind::AssistantText => turn.said.push_str(delta),
                    StreamKind::UserText => turn.typed.push_str(delta),
                    _ => {}
                },
                TurnEvent::ItemStarted { kind, title, .. }
                    if !matches!(
                        kind,
                        ItemKind::AssistantMessage | ItemKind::UserMessage | ItemKind::Reasoning
                    ) =>
                {
                    turn.tools
                        .push(title.clone().unwrap_or_else(|| format!("{kind:?}")));
                }
                TurnEvent::TurnCompleted {
                    status,
                    usage,
                    detail,
                    ..
                } => {
                    turn.status = Some(*status);
                    turn.usage = usage.clone();
                    turn.detail = detail.clone();
                }
                _ => {}
            }
        }
        println!("── {what}");
        println!("   journal lines {from}..{}", lines.len());
        println!("   typed    {}", one_line(&turn.typed));
        println!("   tools    {:?}", turn.tools);
        println!("   said     {}", one_line(&turn.said));
        println!("   status   {:?}", turn.status);
        if let Some(detail) = &turn.detail {
            println!("   detail   {detail}");
        }
        if let Some(usage) = &turn.usage {
            println!(
                "   usage    in {} out {} cacheRead {:?} context {:?}/{:?}",
                usage.input_tokens,
                usage.output_tokens,
                usage.cache_read_tokens,
                usage.context_used,
                usage.context_window
            );
            println!(
                "   billed   cost_usd {:?}  cost_from_provider {:?}  model {:?}",
                usage.cost_usd,
                usage.cost_from_provider,
                usage.models.first().map(|m| m.model.as_str())
            );
        }
        println!();
        turn
    }

    async fn finish(mut self) {
        self.input.shutdown().await.unwrap();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(30), self.task).await;
        self.pump.abort();
    }
}

fn one_line(text: &str) -> String {
    let flat = text.replace('\n', " ");
    match flat.chars().count() > 160 {
        true => format!("{}…", flat.chars().take(160).collect::<String>()),
        false => flat,
    }
}
