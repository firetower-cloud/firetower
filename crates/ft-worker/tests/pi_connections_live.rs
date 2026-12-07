//! What a pi *connection* really does, against a real pi.
//!
//! #650's live test proves a turn. This one proves what #652 adds: that a
//! session authenticates from a connection rather than from whatever key the
//! machine happens to carry, and that **the key is never in pi's
//! environment** — pi runs a command for it, and that command asks a socket
//! the worker is holding.
//!
//! All three are `#[ignore]`d. Two spend a provider key; the middle one spends
//! nothing and needs only `node`, so somebody with no key can still re-run the
//! half of #652 that is about an endpoint nobody has priced.
//!
//! ```sh
//! cargo build -p ft-cli --bin firetower-worker   # the key command runs this
//!
//! # A real OpenRouter key, a real DeepSeek turn, a real bill.
//! set -a; . ~/.firetower/secrets/pi-phase-0.env; set +a
//! cargo test -p ft-worker --test pi_connections_live -- --ignored --nocapture \
//!     a_key_connection_names_the_model_and_attributes_the_cost
//!
//! # No key, no money: a custom endpoint, its own models, and no price.
//! cargo test -p ft-worker --test pi_connections_live -- --ignored --nocapture \
//!     a_custom_endpoint_lists_its_models_and_reports_no_price
//!
//! # Both at once on one machine.
//! cargo test -p ft-worker --test pi_connections_live -- --ignored --nocapture \
//!     both_connections_run_at_once_on_one_machine
//! ```
//!
//! `FIRETOWER_PI_BIN` points at a pi that is not on `PATH`;
//! `FIRETOWER_WORKER_BIN` at a worker binary that is not beside this test.
use ft_core::connections::{Connection, Model};
use ft_core::pi::Input;
use ft_core::turn::{StreamKind, TurnEvent, TurnStatus};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

/// Cheap, on the key this demo uses, and the model #652's "Done when" names.
const DEEPSEEK: &str = "openrouter/deepseek/deepseek-v4.1-flash-1017";

fn pi_binary() -> PathBuf {
    std::env::var_os("FIRETOWER_PI_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("pi"))
}

/// The provider key, out of the environment of whoever is running this.
///
/// **This test is the only thing that reads it from there.** What is under
/// test is that it then goes nowhere near pi: it is handed to
/// `keyserver::Keys`, and the session is started with every provider variable
/// stripped.
fn key() -> Option<String> {
    std::env::var("OPENROUTER_API_KEY")
        .ok()
        .filter(|k| !k.is_empty())
}

fn openrouter() -> Connection {
    Connection {
        provider: "openrouter".into(),
        name: "Personal OpenRouter".into(),
        base_url: None,
        models: Vec::new(),
    }
}

/// Connect a key for a provider pi ships with, pick DeepSeek, run two turns.
///
/// Two, and the second is the point: pi runs the key command **per provider
/// request**, so a bridge that answered once and closed would pass a one-turn
/// demo and fail the moment somebody said anything else.
#[tokio::test]
#[ignore = "spends a provider key"]
async fn a_key_connection_names_the_model_and_attributes_the_cost() {
    let Some(secret) = key() else {
        panic!("set OPENROUTER_API_KEY — this one spends it");
    };
    let workspace = tempfile::tempdir().unwrap();
    std::fs::write(
        workspace.path().join("README.md"),
        "# marmalade-slipway\n\nA tiny service that adds up what each agent turn cost.\n",
    )
    .unwrap();

    let model = std::env::var("FIRETOWER_PI_MODEL").unwrap_or_else(|_| DEEPSEEK.into());
    let mut session = Connected::start(&openrouter(), Some(secret), workspace.path(), &model).await;

    session
        .turn("Read README.md and say in one short sentence what it is.")
        .await;
    let first = session.report("first turn, on a connected key");
    assert_eq!(first.status, Some(TurnStatus::Completed));
    assert!(
        first.said.contains("marmalade-slipway"),
        "it did not read the file it was pointed at: {}",
        first.said
    );

    let spent = first.usage.clone().expect("the turn carried no usage");
    // **The model is named**, on the turn itself, and it is the one chosen.
    let named = spent
        .models
        .first()
        .map(|m| m.model.clone())
        .expect("the turn named no model");
    assert!(
        named.contains("deepseek"),
        "the turn ran on {named}, not the model it was told to ({model})"
    );
    // **And the cost is attributed.** A provider pi ships with is priced, so
    // there is a figure and it is more than nothing.
    assert!(
        spent.input_tokens > 0 && spent.output_tokens > 0,
        "{spent:?}"
    );
    assert!(
        spent.cost_usd.is_some_and(|c| c > 0.0),
        "a priced connection reported no cost: {spent:?}"
    );

    // The second request, which is the one a bridge that closes fails.
    session.turn("In one word, what colour is a lemon?").await;
    let second = session.report("second turn, same session, same socket");
    assert_eq!(second.status, Some(TurnStatus::Completed));
    assert!(
        second
            .usage
            .as_ref()
            .and_then(|u| u.cost_usd)
            .is_some_and(|c| c > 0.0),
        "the second request did not resolve the key: {:?}",
        second.usage
    );
    session.finish().await;
}

/// Connect an endpoint by URL, see its models, and see no price.
///
/// A stub rather than Venice, because there is no Venice key — and pi cannot
/// tell the difference: a provider it has never heard of, reached at an
/// address it was given, serving a catalogue it was told about.
#[tokio::test]
#[ignore = "needs node, spends nothing"]
async fn a_custom_endpoint_lists_its_models_and_reports_no_price() {
    let stub = Stub::start(8947).await;
    let connection = stub.connection().await;
    assert_eq!(connection.models.len(), 3, "the endpoint listed nothing");

    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("models.json"),
        serde_json::to_string_pretty(&connection.models_json()).unwrap(),
    )
    .unwrap();

    // **Its models are listed**, by pi, in answer to the question the picker
    // is drawn from. Asked of the real binary against the real file.
    let offered = models_pi_offers(home.path()).await;
    for id in ["venice-uncensored", "qwen3-4b", "llama-3.3-70b"] {
        assert!(
            offered.iter().any(|m| m == id),
            "{id} is not in what pi offers: {offered:?}"
        );
    }
    println!("\n── pi offers {} models from the endpoint", offered.len());

    let workspace = tempfile::tempdir().unwrap();
    let mut session = Connected::start(
        &connection,
        Some("sk-stub-not-a-real-key".into()),
        workspace.path(),
        // A second model from the list, so the list is doing work rather than
        // the first entry happening to be right.
        "venice/qwen3-4b",
    )
    .await;

    session.turn("Say hello.").await;
    let turn = session.report("a turn on an unpriced endpoint");
    assert_eq!(turn.status, Some(TurnStatus::Completed));
    let spent = turn.usage.clone().expect("the turn carried no usage");
    assert_eq!(
        spent.models.first().map(|m| m.model.as_str()),
        Some("qwen3-4b"),
        "it did not run on the model from the endpoint's own list"
    );
    // **Tokens, and no cost — never a zero.** pi reports 0 for a model nobody
    // priced, and that is carried as nothing reported.
    assert!(spent.input_tokens > 0, "{spent:?}");
    assert!(
        spent.cost_usd.is_none(),
        "an unpriced endpoint reported a price, which every total would sum: {spent:?}"
    );
    session.finish().await;
    stub.finish().await;
}

/// Both of them, at the same time, on this machine.
///
/// Two sessions, two connections, two key sockets, two agent directories —
/// and neither one's configuration or price reaches the other.
#[tokio::test]
#[ignore = "spends a provider key"]
async fn both_connections_run_at_once_on_one_machine() {
    let Some(secret) = key() else {
        panic!("set OPENROUTER_API_KEY — this one spends it");
    };
    let stub = Stub::start(8948).await;
    let priced = tempfile::tempdir().unwrap();
    let unpriced = tempfile::tempdir().unwrap();

    let model = std::env::var("FIRETOWER_PI_MODEL").unwrap_or_else(|_| DEEPSEEK.into());
    let mut a = Connected::start(&openrouter(), Some(secret), priced.path(), &model).await;
    let mut b = Connected::start(
        &stub.connection().await,
        Some("sk-stub-not-a-real-key".into()),
        unpriced.path(),
        "venice/venice-uncensored",
    )
    .await;

    // Started together, so they are genuinely open at the same time.
    tokio::join!(
        a.turn("In one word, what colour is the sky on a clear day?"),
        b.turn("Say hello."),
    );

    let one = a.report("the priced connection");
    let two = b.report("the unpriced connection");
    assert_eq!(one.status, Some(TurnStatus::Completed));
    assert_eq!(two.status, Some(TurnStatus::Completed));
    assert!(
        one.usage
            .as_ref()
            .and_then(|u| u.cost_usd)
            .is_some_and(|c| c > 0.0),
        "the priced connection lost its price while another ran: {:?}",
        one.usage
    );
    assert!(
        two.usage.as_ref().and_then(|u| u.cost_usd).is_none(),
        "the unpriced connection gained a price while another ran: {:?}",
        two.usage
    );
    // And each spoke to its own endpoint.
    assert_eq!(
        one.usage
            .and_then(|u| u.models.first().map(|m| m.model.clone()))
            .as_deref(),
        Some("deepseek/deepseek-v4.1-flash-1017")
    );
    assert_eq!(
        two.usage
            .and_then(|u| u.models.first().map(|m| m.model.clone()))
            .as_deref(),
        Some("venice-uncensored")
    );
    a.finish().await;
    b.finish().await;
    stub.finish().await;
}

/// Everything pi says it can run, which is what the picker is drawn from.
///
/// Asked of pi directly rather than through the bridge, because the bridge
/// carries prompts and nothing else — `get_available_models` is the command
/// `Progress::controls` reads, and this is that question.
async fn models_pi_offers(home: &Path) -> Vec<String> {
    use std::process::Stdio;
    let mut child = tokio::process::Command::new(pi_binary())
        .args(["--mode", "rpc"])
        .envs(ft_core::Agent::Pi.env().iter().copied())
        .env(ft_core::Agent::Pi.home_var().unwrap(), home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("starting pi");
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    stdin
        .write_all(b"{\"id\":\"m1\",\"type\":\"get_available_models\"}\n")
        .await
        .unwrap();
    stdin.flush().await.unwrap();
    let found = tokio::time::timeout(std::time::Duration::from_secs(60), async {
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if value["type"] == "response" && value["command"] == "get_available_models" {
                let data = &value["data"];
                let list = data
                    .as_array()
                    .cloned()
                    .or_else(|| data["models"].as_array().cloned());
                return list
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|m| m["id"].as_str().map(str::to_string))
                    .collect::<Vec<_>>();
            }
        }
        Vec::new()
    })
    .await
    .unwrap_or_default();
    drop(stdin);
    let _ = child.kill().await;
    found
}

/// The endpoint nobody has a key for, standing in for Venice.
struct Stub {
    child: tokio::process::Child,
    port: u16,
}

impl Stub {
    async fn start(port: u16) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let child = tokio::process::Command::new("node")
            .arg(root.join("tools/venice-stub.mjs"))
            .arg(port.to_string())
            .stdout(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("starting the stub endpoint — this test needs node");
        let stub = Self { child, port };
        for _ in 0..60 {
            if reqwest::get(format!("{}/models", stub.base()))
                .await
                .is_ok()
            {
                return stub;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        panic!("the stub never came up on {}", stub.port);
    }

    fn base(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    /// The connection, with the models read off the endpoint itself.
    ///
    /// Asked once, which is what the control plane does when a connection is
    /// made — see `ft_server::endpoint`, which fences the same request. The
    /// answer is written down, and a session starts from what was written
    /// down rather than from asking again.
    async fn connection(&self) -> Connection {
        let answer: serde_json::Value = reqwest::get(format!("{}/models", self.base()))
            .await
            .expect("asking the stub what it serves")
            .json()
            .await
            .unwrap();
        let models = answer["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                let id = m["id"].as_str().unwrap().to_string();
                Model {
                    name: id.clone(),
                    id,
                }
            })
            .collect();
        Connection {
            provider: "venice".into(),
            name: "Venice".into(),
            base_url: Some(self.base()),
            models,
        }
    }

    async fn finish(mut self) {
        let _ = self.child.kill().await;
    }
}

/// One pi session, started the way a worker starts one for a connection.
///
/// The two calls the worker makes, in the order it makes them:
/// `keyserver::Keys::start` to hold the credential, and
/// `Connection::models_json` to write the file that names the command. What
/// `prepare_agent_home` does around them has its own tests in `ft_worker`;
/// what only a real pi can answer is whether any of it works.
struct Connected {
    input: DuplexStream,
    journal: Arc<Mutex<Vec<String>>>,
    _keys: ft_worker::keyserver::Keys,
    _home: tempfile::TempDir,
    task: tokio::task::JoinHandle<anyhow::Result<()>>,
    pump: tokio::task::JoinHandle<()>,
}

#[derive(Debug, Default, Clone)]
struct Turn {
    said: String,
    status: Option<TurnStatus>,
    usage: Option<ft_core::turn::Usage>,
}

impl Connected {
    async fn start(
        connection: &Connection,
        secret: Option<String>,
        workspace: &Path,
        model: &str,
    ) -> Self {
        let home = tempfile::tempdir().unwrap();
        let keys = ft_worker::keyserver::Keys::start(secret.unwrap_or_default(), &helper_binary())
            .await
            .expect("serving the connection's key");

        std::fs::write(
            home.path().join("models.json"),
            serde_json::to_string_pretty(&connection.models_json()).unwrap(),
        )
        .unwrap();

        let mut command = tokio::process::Command::new(pi_binary());
        command.args(["--mode", "rpc"]);
        // **Launched the way a session launches it**, which since #651 means
        // with the approval gate and nothing else: the bridge proves the gate
        // fired before it reports `Ready`, so a pi started without it does not
        // start at all. A connection test that skipped this would be testing a
        // session shape that cannot exist.
        command.arg("-ne");
        command.arg("-e").arg(
            ft_worker::pi::gate("connected", workspace)
                .await
                .expect("writing pi's approval gate"),
        );
        command.envs(ft_core::Agent::Pi.env().iter().copied());
        command.env(ft_core::Agent::Pi.home_var().unwrap(), home.path());
        // **The whole claim, in four lines.** Whatever the person running
        // this has in their own environment, the session does not get it: pi
        // is started with every provider variable removed, and only the path
        // of the key command in their place.
        for (name, _) in std::env::vars() {
            if name.ends_with("_API_KEY") || name.ends_with("_TOKEN") {
                command.env_remove(name);
            }
        }
        for (name, value) in keys.env() {
            command.env(name, value);
        }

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
                "connected",
                &path,
                &preferred,
                BufReader::new(reader),
                writer,
            )
            .await
        });
        let journal: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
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
            _keys: keys,
            _home: home,
            task,
            pump,
        };
        assert!(
            session.wait_for("\"pi\":\"Ready\"", 90).await,
            "the session never became ready"
        );
        session
    }

    /// What the control plane makes of this session's journal.
    ///
    /// The same reader `Progress` holds, over the same lines — so what this
    /// says about the model in force and what the picker says are one answer
    /// rather than two.
    fn reader(&self) -> ft_core::pi::PiNormaliser {
        let mut reader = ft_core::pi::PiNormaliser::default();
        for line in self.journal.lock().unwrap().iter() {
            reader.push(line);
        }
        reader
    }

    async fn send(&mut self, input: Input) {
        self.input
            .write_all(format!("{}\n", serde_json::to_string(&input).unwrap()).as_bytes())
            .await
            .unwrap();
    }

    async fn wait_for(&self, needle: &str, seconds: u64) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
        loop {
            if self
                .journal
                .lock()
                .unwrap()
                .iter()
                .any(|l| l.contains(needle))
            {
                return true;
            }
            if std::time::Instant::now() > deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    async fn turn(&mut self, text: &str) {
        let from = self.journal.lock().unwrap().len();
        self.send(Input::Prompt { text: text.into() }).await;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
        loop {
            let settled = {
                let lines = self.journal.lock().unwrap();
                lines
                    .iter()
                    .skip(from)
                    .any(|l| l.contains("\"type\":\"agent_settled\""))
            };
            if settled {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the turn never settled"
            );
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }

    /// The turn as the interface would show it.
    ///
    /// The whole journal through pi's own normaliser, which is what a client
    /// reconnecting does; only the last turn's events are kept.
    fn report(&self, what: &str) -> Turn {
        let lines = self.journal.lock().unwrap().clone();
        let mut reader = ft_core::normalise::Reader::for_agent(ft_core::Agent::Pi);
        let events: Vec<TurnEvent> = lines.iter().flat_map(|line| reader.push(line)).collect();
        let mut turn = Turn::default();
        for event in &events {
            match event {
                TurnEvent::TurnStarted { .. } => turn = Turn::default(),
                TurnEvent::ContentDelta { stream, delta, .. } => {
                    if matches!(stream, StreamKind::AssistantText) {
                        turn.said.push_str(delta);
                    }
                }
                TurnEvent::TurnCompleted { status, usage, .. } => {
                    turn.status = Some(*status);
                    turn.usage = usage.clone();
                }
                _ => {}
            }
        }
        println!("\n── {what}");
        println!("   said   {}", turn.said.trim());
        println!("   status {:?}", turn.status);
        if let Some(usage) = &turn.usage {
            println!(
                "   model  {:?}",
                usage.models.first().map(|m| m.model.as_str())
            );
            println!(
                "   usage  in {} out {}  cost_usd {:?}  from_provider {:?}",
                usage.input_tokens, usage.output_tokens, usage.cost_usd, usage.cost_from_provider
            );
        }
        turn
    }

    async fn finish(mut self) {
        self.input.shutdown().await.ok();
        drop(self.input);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(20), self.task).await;
        self.pump.abort();
    }
}

/// The binary the key command runs — the real one.
///
/// `firetower-worker pi-key <socket>` is what a worker writes into the
/// script, so standing in for it would be proving something else. Build it
/// first:
///
/// ```sh
/// cargo build -p ft-cli --bin firetower-worker
/// ```
fn helper_binary() -> PathBuf {
    if let Some(named) = std::env::var_os("FIRETOWER_WORKER_BIN") {
        return PathBuf::from(named);
    }
    // `target/debug/`, beside the test binary itself — where cargo puts both.
    let mut here = std::env::current_exe().expect("this test's own path");
    here.pop();
    if here.ends_with("deps") {
        here.pop();
    }
    let built = here.join("firetower-worker");
    assert!(
        built.exists(),
        "build the worker first: cargo build -p ft-cli --bin firetower-worker \
         (looked in {})",
        built.display()
    );
    built
}

/// **A model pi cannot resolve is refused out loud, and is not what runs.**
///
/// Kevin picked `qwen/qwen4-35b-a3b`, pi answered
/// `success: false, "Model not found: openrouter/qwen/qwen4-35b-a3b"`, and
/// the session ran a whole conversation on `moonshotai/kimi-k2.7-code` with
/// nothing saying so. His words were "either a lie, or the model picker is
/// bugged"; the agent was telling the truth.
///
/// The pair on the wire was right all along — `{"provider":"openrouter",
/// "modelId":"qwen/qwen4-35b-a3b"}` is what pi's own reference asks for, and
/// its error message joins the two back together with a slash, which reads
/// like a doubled prefix and is not one. What was wrong is that the model is
/// not in the catalogue pi v1.8.0 ships: measured at 2 of the 369 an
/// OpenRouter key offers, a gap that grows every week the harness stays
/// pinned.
///
/// Starts a session and never prompts, so it spends nothing.
#[tokio::test]
#[ignore = "needs a provider key, spends nothing"]
async fn a_model_pi_cannot_resolve_is_refused_out_loud() {
    let Some(secret) = key() else {
        panic!("set OPENROUTER_API_KEY — pi lists no models without one");
    };
    let workspace = tempfile::tempdir().unwrap();
    let asked = "openrouter/qwen/qwen4-35b-a3b";
    let session = Connected::start(&openrouter(), Some(secret), workspace.path(), asked).await;

    let mut reader = session.reader();

    // **Said, in words somebody who picked a model can act on**, with pi's
    // own reason kept verbatim.
    let refused = reader.take_refusals();
    assert_eq!(
        refused.len(),
        1,
        "the refusal was swallowed again: {refused:?}"
    );
    assert!(
        refused[0].contains("Model not found: openrouter/qwen/qwen4-35b-a3b"),
        "{}",
        refused[0]
    );
    println!("\n── refused: {}", refused[0]);

    // **And not presented as applied.** What the picker shows is what pi
    // reported it was running, which is not what was asked for.
    let running = reader.model_choice().expect("no model in force");
    assert_ne!(
        running, asked,
        "a refused model is showing as the one running"
    );
    println!("── running instead: {running}");

    // **And the picker it shows is pi's own list**, every entry of which
    // resolves — which is the half of this the start picker cannot do.
    let offered = reader.models();
    assert!(offered.len() > 100, "pi listed {} models", offered.len());
    assert!(
        offered.iter().any(|c| c.value == running),
        "the model in force is not one of the choices"
    );
    assert!(
        !offered.iter().any(|c| c.value == asked),
        "pi listed the model it said it could not find"
    );
    println!("── {} models offered, all of them pi's own", offered.len());
    session.finish().await;
}

/// **What a session starts on is a model pi can actually resolve.**
///
/// The default exists so a session nobody chose for does not land on pi's own
/// pick — which is how one ran `moonshotai/kimi-k2.7-code` with nobody asking.
/// Its one hard requirement is that `set_model` takes it: a default that pi
/// refuses would reinstate the original bug and add a refusal notice to it.
///
/// Read off `PROVIDERS` rather than written out here, so adding a provider
/// without checking its default fails this rather than a person's first
/// session. Only the providers there is a key for can be reached; OpenRouter
/// is the one Kevin runs on.
///
/// Starts a session and never prompts, so it spends nothing.
#[tokio::test]
#[ignore = "needs a provider key, spends nothing"]
async fn what_a_session_starts_on_is_a_model_pi_can_resolve() {
    let Some(secret) = key() else {
        panic!("set OPENROUTER_API_KEY — pi lists no models without one");
    };
    let connection = openrouter();
    let start_on = connection
        .start_on()
        .expect("a provider Firetower ships with names one");
    println!("\n── {} starts on {start_on}", connection.provider);

    let workspace = tempfile::tempdir().unwrap();
    let session = Connected::start(&connection, Some(secret), workspace.path(), &start_on).await;
    let mut reader = session.reader();

    let refused = reader.take_refusals();
    assert!(
        refused.is_empty(),
        "pi would not start on the default: {refused:?}"
    );
    assert_eq!(
        reader.model_choice().as_deref(),
        Some(start_on.as_str()),
        "the session is not on the model it was started on"
    );
    // And it is one of the choices, so the picker can show what is running
    // rather than drawing a value that matches nothing.
    assert!(
        reader.models().iter().any(|c| c.value == start_on),
        "the default is not in the list pi offers"
    );
    println!(
        "── pi resolved it, and offers it among {} models",
        reader.models().len()
    );
    session.finish().await;
}

/// **Pick a model, run a turn, and the agent reports the model you picked.**
///
/// The verification bar, end to end: the picker's value goes down pi's own
/// pipe as `set_model`, pi answers, and the turn after it is billed to what
/// was chosen. Mid-session, which a pi session could not do at all — it had
/// no controls, so nothing could be picked and nothing was ever recorded.
#[tokio::test]
#[ignore = "spends a provider key"]
async fn the_model_the_picker_offers_is_the_model_that_runs() {
    let Some(secret) = key() else {
        panic!("set OPENROUTER_API_KEY — this one spends it");
    };
    let workspace = tempfile::tempdir().unwrap();
    let mut session =
        Connected::start(&openrouter(), Some(secret), workspace.path(), DEEPSEEK).await;

    // Cheap, and in the catalogue pi ships — which is the list the picker is
    // drawn from, so picking from it is picking something that resolves.
    let picked = "openrouter/openai/gpt-oss-20b";
    let offered = session.reader().models().to_vec();
    assert!(
        offered.iter().any(|c| c.value == picked),
        "{picked} is not one of the {} models pi offers",
        offered.len()
    );

    session
        .send(Input::SetModel {
            id: "ft-pick-1".into(),
            value: picked.into(),
        })
        .await;
    // Waited for by the answer rather than by the asking: `set_model` is on
    // the wire twice in this session — once at startup for DeepSeek — so the
    // thing to wait for is the picker showing the new one.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut reader = loop {
        let mut reader = session.reader();
        assert!(
            reader.take_refusals().is_empty(),
            "pi refused a model from its own list"
        );
        if reader.model_choice().as_deref() == Some(picked) {
            break session.reader();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "pi never answered the pick; it still shows {:?}",
            reader.model_choice()
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    assert!(reader.take_refusals().is_empty());

    session.turn("In one word, what colour is a lemon?").await;
    let turn = session.report("a turn on the model that was picked");
    assert_eq!(turn.status, Some(TurnStatus::Completed));
    let named = turn
        .usage
        .as_ref()
        .and_then(|u| u.models.first().map(|m| m.model.clone()))
        .expect("the turn named no model");
    assert_eq!(
        named, "openai/gpt-oss-20b",
        "picked {picked} and the turn ran on {named}"
    );
    println!("\n── picked {picked}, the turn ran on {named}");
    session.finish().await;
}
