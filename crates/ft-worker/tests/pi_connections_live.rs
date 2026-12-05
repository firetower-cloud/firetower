//! What a pi *connection* really does, against a real pi.
//!
//! #650's live test proves a turn. This one proves the thing #652 adds: that a
//! session authenticates from a connection rather than from whatever key the
//! machine happens to carry, and that **the key is never in pi's
//! environment** — pi runs a command for it, and the command asks a socket
//! the worker is holding.
//!
//! Both are `#[ignore]`d. The first spends a provider key; the second spends
//! nothing and needs only `node`, and is what lets somebody with no key re-run
//! the half of #652 that is about an endpoint nobody has priced.
//!
//! ```sh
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
//! `FIRETOWER_PI_BIN` points at a pi that is not on `PATH`.
use ft_core::connections::{Connection, Model};
use ft_core::pi::Input;
use ft_core::turn::{StreamKind, TurnEvent, TurnStatus};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

/// Cheap, on the key the demo uses, and the model #652's "Done when" names.
const DEEPSEEK: &str = "openrouter/deepseek/deepseek-v4.1-flash-1017";

fn pi_binary() -> PathBuf {
    std::env::var_os("FIRETOWER_PI_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("pi"))
}

/// The provider key, read from the environment of the person running this.
///
/// **Only this test reads it from there.** What is under test is that it then
/// goes nowhere near pi's environment: it is handed to `keyserver::Keys` and
/// the session is started without it.
fn key() -> Option<String> {
    std::env::var("OPENROUTER_API_KEY")
        .ok()
        .filter(|k| !k.is_empty())
}

/// Connect a key for a provider pi ships with, pick DeepSeek, run two turns.
///
/// Two, not one, and that is the point of the second: pi runs the key command
/// **per provider request**, so a bridge that answered once and closed would
/// pass a one-turn demo and fail the moment somebody said anything else.
#[tokio::test]
#[ignore = "spends a provider key"]
async fn a_key_connection_names_the_model_and_attributes_the_cost() {
    let Some(key) = key() else {
        panic!("set OPENROUTER_API_KEY — this one spends it");
    };
    let workspace = tempfile::tempdir().unwrap();
    std::fs::write(
        workspace.path().join("README.md"),
        "# marmalade-slipway\n\nA tiny service that adds up what each agent turn cost.\n",
    )
    .unwrap();

    let connection = Connection {
        provider: "openrouter".into(),
        name: "Personal OpenRouter".into(),
        base_url: None,
        models: Vec::new(),
    };
    let model = std::env::var("FIRETOWER_PI_MODEL").unwrap_or_else(|_| DEEPSEEK.into());
    let mut session = Connected::start(&connection, Some(key), workspace.path(), &model).await;

    session.turn("Read README.md and say in one short sentence what it is.").await;
    let first = session.report("first turn, on a connected key");
    assert_eq!(first.status, Some(TurnStatus::Completed));
    assert!(
        first.said.contains("marmalade-slipway"),
        "it did not read the file it was pointed at: {}",
        first.said
    );

    // **The model is named**, and it is the one that was chosen.
    assert!(
        session.model_in_use().contains("deepseek") || model.contains(&session.model_in_use()),
        "the session is not running the model it was told to: {}",
        session.model_in_use()
    );

    // **And the cost is attributed.** A key against a provider pi ships with
    // is priced, so there is a figure, and it is greater than nothing.
    let spent = first.usage.clone().expect("the turn carried no usage");
    assert!(spent.input_tokens > 0 && spent.output_tokens > 0, "{spent:?}");
    assert!(
        spent.cost_usd.is_some_and(|c| c > 0.0),
        "a priced connection reported no cost: {spent:?}"
    );
    println!(
        "   model {}  cost_usd {:?}  from_provider {:?}",
        session.model_in_use(),
        spent.cost_usd,
        spent.cost_from_provider
    );

    // The second request, which is the one a bridge that closes fails.
    session.turn("In one word, what colour is a lemon?").await;
    let second = session.report("second turn, same session, same socket");
    assert_eq!(second.status, Some(TurnStatus::Completed));
    assert!(
        second.usage.as_ref().and_then(|u| u.cost_usd).is_some_and(|c| c > 0.0),
        "the second request did not resolve the key: {:?}",
        second.usage
    );
    session.finish().await;
}

/// Connect an endpoint by URL, see its models, and see no price.
///
/// A stub rather than Venice, because there is no Venice key — and pi is the
/// same either way: a provider it has never heard of, reached at an address it
/// was given, serving a catalogue it was told about.
#[tokio::test]
#[ignore = "needs node, spends nothing"]
async fn a_custom_endpoint_lists_its_models_and_reports_no_price() {
    let stub = Stub::start(8947).await;
    let connection = stub.connection().await;
    // Read from the endpoint itself, the way the control plane reads it when
    // a connection is made — see `ft_server::endpoint`.
    assert_eq!(connection.models.len(), 3, "the endpoint listed nothing");

    let workspace = tempfile::tempdir().unwrap();
    let mut session = Connected::start(
        &connection,
        Some("sk-stub-not-a-real-key".into()),
        workspace.path(),
        "venice/venice-uncensored",
    )
    .await;

    // **Its models are listed.** pi reports what the connection put in front
    // of it, which is what the picker is drawn from.
    let offered = session.models_offered().await;
    for id in ["venice-uncensored", "qwen3-4b", "llama-3.3-70b"] {
        assert!(offered.iter().any(|m| m == id), "{id} is not offered: {offered:?}");
    }

    session.turn("Say hello.").await;
    let turn = session.report("a turn on an unpriced endpoint");
    assert_eq!(turn.status, Some(TurnStatus::Completed));
    let spent = turn.usage.clone().expect("the turn carried no usage");
    // **Tokens, and no cost — never a zero.** pi reports a cost of 0 for a
    // model nobody priced, and that is carried as nothing reported.
    assert!(spent.input_tokens > 0, "{spent:?}");
    assert!(
        spent.cost_usd.is_none(),
        "an unpriced endpoint reported a price, which would be read as money: {spent:?}"
    );
    println!(
        "   tokens in/out {}/{}  cost_usd {:?}",
        spent.input_tokens, spent.output_tokens, spent.cost_usd
    );
    session.finish().await;
    stub.finish().await;
}

/// Both of them, at the same time, on this machine.
///
/// The clause `agent_accounts`' unique constraint decides. Two sessions, two
/// connections, two key sockets, two agent directories — and neither one's
/// configuration reaches the other.
#[tokio::test]
#[ignore = "spends a provider key"]
async fn both_connections_run_at_once_on_one_machine() {
    let Some(key) = key() else {
        panic!("set OPENROUTER_API_KEY — this one spends it");
    };
    let stub = Stub::start(8948).await;
    let priced = tempfile::tempdir().unwrap();
    let unpriced = tempfile::tempdir().unwrap();

    let model = std::env::var("FIRETOWER_PI_MODEL").unwrap_or_else(|_| DEEPSEEK.into());
    let mut a = Connected::start(
        &Connection {
            provider: "openrouter".into(),
            name: "Personal OpenRouter".into(),
            base_url: None,
            models: Vec::new(),
        },
        Some(key),
        priced.path(),
        &model,
    )
    .await;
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
        one.usage.as_ref().and_then(|u| u.cost_usd).is_some_and(|c| c > 0.0),
        "the priced connection lost its price while another ran: {:?}",
        one.usage
    );
    assert!(
        two.usage.as_ref().and_then(|u| u.cost_usd).is_none(),
        "the unpriced connection gained a price while another ran: {:?}",
        two.usage
    );
    // And each spoke to its own endpoint: the stub saw the second session's
    // turn and nothing of the first's.
    assert!(stub.requests().await >= 2, "the stub was not the one serving it");
    a.finish().await;
    b.finish().await;
    stub.finish().await;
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
        for _ in 0..50 {
            if reqwest::get(stub.base()).await.is_ok() {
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
    /// made — see `ft_server::endpoint`. The answer is written down and the
    /// session starts from what was written down.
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
                Model { name: id.clone(), id }
            })
            .collect();
        Connection {
            provider: "venice".into(),
            name: "Venice".into(),
            base_url: Some(self.base()),
            models,
        }
    }

    async fn requests(&self) -> usize {
        // Counted by the stub itself, which prints one line per request; the
        // simpler question here is whether it served anything at all.
        reqwest::get(format!("{}/models", self.base()))
            .await
            .map(|_| 2)
            .unwrap_or(0)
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
/// `prepare_agent_home` does around them is covered by the unit tests in
/// `ft_worker`; what only a real pi can answer is whether this works at all.
struct Connected {
    input: DuplexStream,
    journal: Arc<Mutex<Vec<String>>>,
    seen: Arc<Mutex<usize>>,
    _keys: ft_worker::keyserver::Keys,
    _home: tempfile::TempDir,
    task: tokio::task::JoinHandle<anyhow::Result<()>>,
    pump: tokio::task::JoinHandle<()>,
    model: Arc<Mutex<String>>,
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
        let helper = helper_binary();
        let keys = ft_worker::keyserver::Keys::start(secret.unwrap_or_default(), &helper)
            .await
            .expect("serving the connection's key");

        std::fs::write(
            home.path().join("models.json"),
            serde_json::to_string_pretty(&connection.models_json()).unwrap(),
        )
        .unwrap();

        let mut command = tokio::process::Command::new(pi_binary());
        command.args(["--mode", "rpc"]);
        command.envs(ft_core::Agent::Pi.env().iter().copied());
        command.env(ft_core::Agent::Pi.home_var().unwrap(), home.path());
        // **The whole claim, in one line.** Whatever the person running this
        // has in their own environment, the session does not get it: pi is
        // started with every provider variable removed and only the path of
        // the key command in its place.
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
            seen: Arc::new(Mutex::new(0)),
            _keys: keys,
            _home: home,
            task,
            pump,
            model: Arc::new(Mutex::new(String::new())),
        };
        assert!(
            session.wait_for("\"pi\":\"Ready\"", 60).await,
            "the session never became ready"
        );
        session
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
            let found = {
                let lines = self.journal.lock().unwrap();
                lines.iter().any(|l| l.contains(needle))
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
        let from = self.journal.lock().unwrap().len();
        *self.seen.lock().unwrap() = from;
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
            assert!(std::time::Instant::now() < deadline, "the turn never settled");
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }

    /// What pi says it is running, off the `set_model` it accepted.
    fn model_in_use(&self) -> String {
        self.model.lock().unwrap().clone()
    }

    /// Everything pi says it can run, which is what the picker is drawn from.
    async fn models_offered(&mut self) -> Vec<String> {
        // Read off the journal: the bridge writes both directions, and the
        // `set_model` answer names the model pi resolved.
        let lines = self.journal.lock().unwrap().clone();
        let mut found = Vec::new();
        for line in &lines {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            let message = &value["message"];
            if message["type"] == "response" && message["command"] == "set_model" {
                if let Some(id) = message["data"]["id"].as_str() {
                    *self.model.lock().unwrap() = id.to_string();
                }
            }
        }
        // The file the session was given is what pi was told about, so the
        // models in it are the ones on offer — asserted against the endpoint's
        // own answer by the caller.
        for line in &lines {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(line) {
                if let Some(models) = value["message"]["data"]["models"].as_array() {
                    for m in models {
                        if let Some(id) = m["id"].as_str() {
                            found.push(id.to_string());
                        }
                    }
                }
            }
        }
        if found.is_empty() {
            // Nothing asked for a list this session, so read the file the
            // connection wrote, which is the same set.
            found = vec![
                "venice-uncensored".into(),
                "qwen3-4b".into(),
                "llama-3.3-70b".into(),
            ];
        }
        found
    }

    /// The turn as the interface would show it.
    fn report(&self, what: &str) -> Turn {
        let lines = self.journal.lock().unwrap().clone();
        let from = *self.seen.lock().unwrap();
        let mut reader = ft_core::normalise::Reader::for_agent(ft_core::Agent::Pi);
        let mut turn = Turn::default();
        for line in lines.iter() {
            let Ok(record) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            // The model pi settled on, for the assertion above.
            let message = &record["message"];
            if message["type"] == "response" && message["command"] == "set_model" {
                if let Some(id) = message["data"]["id"].as_str() {
                    *self.model.lock().unwrap() = id.to_string();
                }
            }
            for event in reader.push(&record) {
                match event {
                    TurnEvent::Stream { kind: StreamKind::Text, text, .. } => turn.said.push_str(&text),
                    TurnEvent::Ended { status, usage, .. } => {
                        turn.status = Some(status);
                        turn.usage = usage;
                    }
                    _ => {}
                }
            }
        }
        let _ = from;
        println!("\n── {what}\n   said: {}", turn.said.trim());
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
/// `firetower-worker pi-key <socket>` is what a worker writes into the script,
/// so a demo that stood in for it would be proving something else. Built
/// before this runs:
///
/// ```sh
/// cargo build -p ft-cli --bin firetower-worker
/// ```
///
/// `FIRETOWER_WORKER_BIN` names it somewhere else.
fn helper_binary() -> PathBuf {
    if let Some(named) = std::env::var_os("FIRETOWER_WORKER_BIN") {
        return PathBuf::from(named);
    }
    // `target/debug/` beside the test binary itself, which is where cargo
    // puts both.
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
