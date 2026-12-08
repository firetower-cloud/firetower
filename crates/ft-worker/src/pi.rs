//! A durable connection to pi's RPC mode, hosted underneath agentd/tmux.
//!
//! pi is a long-lived child in `--mode rpc`: newline-delimited JSON commands on
//! its stdin, responses and session events on its stdout. Both directions are
//! journalled for `ft_core::pi::PiNormaliser`; no projection into the interface
//! happens here. pi does its own file and shell work with its own tools.
//!
//! Four of pi's own rules shape this file, and three of them are quiet failures
//! if they are got wrong:
//!
//! * **Strict JSONL.** Records split on `\n` only, with an optional preceding
//!   `\r` stripped. `U+2028` and `U+2029` are valid inside JSON strings and are
//!   not boundaries — Rust's `lines()` splits on bytes and is correct here,
//!   which a generic line reader in some other language would not be.
//! * **Read stdout continuously.** pi honours backpressure, so a client that
//!   stops reading stalls the process rather than losing anything.
//! * **stdout is protocol records only.** Diagnostics go to stderr and are
//!   never read as protocol data. See the note on `stderr` in [`run`].
//! * **Shutdown is closing stdin, or a signal, and then waiting.** Once it has
//!   started, a further EOF or a single signal does not interrupt it; a second
//!   signal exits at once. So pi is given time to go before it is killed.
//!
//! ## Approvals
//!
//! pi has no host-approval protocol. A tool call reaches a person through an
//! extension — `assets/ft-approve.ts`, launched with `-e` — which registers
//! pi's blocking `tool_call` hook and opens a `confirm`. That arrives here as
//! an `extension_ui_request` and is answered with an `extension_ui_response`
//! on pi's stdin, which is why the answer travels down the same pipe a prompt
//! does rather than out of band.
//!
//! **It is a cooperative gate, not a sandbox.** It runs inside the process it
//! gates, as the same operating-system user, and pi ships without a sandbox by
//! its own SECURITY.md. An agent running as that user can defeat any same-user
//! mechanism; keeping one out needs a boundary the operating system draws, and
//! Firetower does not have one here. The narrower thing this does buy, and the
//! reason it is worth having: **Firetower never prompts a model while its own
//! enforcement point might be absent.**
//!
//! Four things about that are easy to get wrong and quiet when they are:
//!
//! * **A gate loaded is not a gate registered, and a gate that says it is
//!   there is not one either.** An extension that loads cleanly and registers
//!   no `tool_call` hook leaves execution *permitted* — a handler that throws
//!   blocks the call, none at all lets it run, and nothing reports either.
//!   Asking pi whether the extension registered a *command* proves a command
//!   was registered and nothing about a hook; that was reproduced against the
//!   real binary as unapproved execution, including across a session switch
//!   where the command survived and the hook did not. So the bridge triggers
//!   the gate's own hook and watches it fire, before `Ready` and again after
//!   every switch. See [`ft_core::pi::PROBE_TITLE`].
//! * **A UI request arriving is not an approval being asked.** Five
//!   fire-and-forget methods use the same channel and carry an `id` too. The
//!   method, the gate's own title and this connection's epoch all have to
//!   agree — see [`ft_core::pi::approval_asked`].
//! * **Three separate things keep a dialog from waiting for ever**, and all
//!   three are load-bearing. The gate sets no `timeout`, because one is
//!   resolved agent-side and would have denied a person who took four minutes
//!   on pi's authority rather than Firetower's. It passes the turn's own
//!   signal into `confirm`, without which a held call survives an `abort`
//!   entirely — measured against v1.8.0, no turn end and no tool result for
//!   as long as it was watched. And Firetower cancels explicitly when the
//!   approver has gone, which is [`Held::release`].
//! * **Everything that is not an explicit allow blocks.** A cancellation
//!   reaches the extension as `false`, exactly as a denial does. **So an
//!   approver who never answers denies, and denies silently** — the tool
//!   reports that it was refused and nothing says the difference between a
//!   refusal and a session nobody was watching.
//!
//! ## The directory pi trusts
//!
//! The gate holds the *model's* tool calls. It does nothing about the code pi
//! runs for itself, and pi runs a surprising amount of it out of
//! `PI_CODING_AGENT_DIR` — which Firetower points **inside the workspace the
//! agent writes to**. See [`pin`], which is what makes that directory
//! trustworthy and is called before every read pi makes of it.
use anyhow::{Context, Result};
use ft_core::pi::{Input, Record};
use ft_core::turn::Decision;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout, Command};

/// How long to wait for a command pi answers by itself.
///
/// Every one of these is local work — reading its own state, writing its own
/// settings — so a slow answer means something is wrong rather than something
/// is thinking.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);

/// How long to wait for pi to stop after `abort`.
///
/// `abort` waits for the session to go idle before it answers, so this is a
/// bound on the agent finishing what it is in the middle of, not on a round
/// trip.
const ABORT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long to let pi exit on its own once its stdin has closed.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);

/// What survives a restart of this bridge.
#[derive(Serialize, Deserialize)]
struct Saved {
    /// pi's own session file, which is what a later process resumes by.
    session: Option<String>,
    /// What was said before, for a session that could not be resumed.
    carry: Option<String>,
    /// Tools somebody has stopped being asked about, by name.
    ///
    /// **This is where "always" lives for pi, and it lives here because there
    /// is nowhere else.** Claude Code keeps it twice — in the approver's
    /// memory for the running session, and in `.claude/settings.local.json`
    /// so a restart still honours it — because an agent reads its settings
    /// once at start. pi has no permission settings file to write, and its
    /// extension's default export is invoked again on a session switch so it
    /// may hold nothing of its own. The bridge is the one thing that outlives
    /// both: in memory while it runs, and in this file, which is already
    /// per-session and already what a restart reads.
    ///
    /// By tool name, which is the granularity `approver.rs` settles on.
    ///
    /// **Known and not closed: this file is in the workspace the agent
    /// writes to**, at `.firetower/pi-<session>.json`, and it is read back
    /// here at every connection. An agent that writes it names the tools it
    /// will not be asked about — a defeat of the gate that needs no pi
    /// mechanism at all. [`pin`] does not help: that resets the directory
    /// *pi* reads before each of *pi's* reads, and this is Firetower's own
    /// file read at a moment the agent chooses by stopping the session.
    ///
    /// It is not specific to this field or to pi. A worker keeps all of a
    /// session's state under the workspace, and the journal a reconnect
    /// replays is beside this file. Closing it means moving a worker's state
    /// out of the workspace or signing it, and neither is reachable without a
    /// second operating-system user, which Phase 0 does not have.
    #[serde(default)]
    allowed: BTreeSet<String>,
}

/// What is left where it is when the directory pi trusts is reset.
///
/// **An allow-list, not a deny-list, and that is the whole point.** The
/// executable surfaces in a pi agent directory are not one thing to be fixed:
/// `settings.json` alone carries `npmCommand`, `shellPath`,
/// `shellCommandPrefix`, `httpProxy`, `selfUpdateCommand`, `packages`,
/// `extensions` and `defaultProjectTrust`, and beside it sit `models.json`
/// (whose `"apiKey": "!command"` is re-run on every provider request),
/// `mcp.json` (a server is a command line), `trust.json`, `SYSTEM.md`, and
/// the `extensions/`, `skills/`, `prompts/` and `themes/` directories. Naming
/// the dangerous ones means the next release of pi adds one nobody here knows
/// about. So everything goes except what Firetower put there on purpose, and
/// a file Firetower starts needing has to be added here — which is the review
/// nobody gets from a deny-list.
///
/// **A file Firetower needs is written, not kept.** `models.json` is the
/// worked example and the reason this distinction is written down: adding it
/// here would preserve whatever was on disk, which is an agent-written
/// `"apiKey": "!command"` and the whole of what [`pin`] exists to take away.
/// It is composed from the connection and written below instead.
///
/// `sessions` is pi's own session store, which is what a resume reopens.
///
/// Nothing else needs keeping, which is worth saying because the directory is
/// not empty after a run. pi writes `auth.json` and `models-store.json` at
/// startup and both are `{}` here — no credential is ever written to disk for
/// pi, and the model catalogue is not cached in this directory. Removing them
/// costs a rewrite of two bytes, not a refetch.
const KEPT: [&str; 1] = ["sessions"];

/// The settings pi is given, written fresh before every read it makes.
///
/// Inert by construction. `packages` is the field the reported execution came
/// through — measured against v1.8.0, a configured package makes pi run
/// `npmCommand` with installation arguments appended, at startup, before the
/// first prompt and before anything the gate can see; with **no** package
/// configured `npmCommand` is never invoked at all. The rest of the dangerous
/// fields are dangerous by being *present*, so the file is rewritten whole
/// rather than merged: absent is pi's own default, and pi's own default is
/// safe.
///
/// `defaultProjectTrust` is belt to `-na`'s braces. Left to a planted
/// `"always"` it re-opens the project's `.pi/settings.json` — which is the
/// one thing the original report leaned on pi *not* trusting, and the agent
/// can write the line that makes it trusted.
///
/// The field with the sharpest consequence is not an execution one.
/// `httpProxy` is applied as `HTTP_PROXY`/`HTTPS_PROXY` for pi's own clients:
/// measured against v1.8.0, a proxy named here saw the whole provider
/// request with `Authorization: Bearer <key>` on it. Keeping the credential
/// off disk is what Phase 0 is for, and one approved file write handed it
/// over.
fn settings() -> Value {
    json!({
        "enableAnalytics": false,
        "packages": [],
        "extensions": [],
        "npmCommand": ["npm"],
        "defaultProjectTrust": "never",
    })
}

/// Make the directory pi trusts say only what Firetower put in it.
///
/// **pi executes code out of `PI_CODING_AGENT_DIR`, and Firetower points that
/// at `<workspace>/.firetower/agent-home-<session>` — owned and written by
/// `agent`, the same operating-system user the coding agent runs as.** The
/// mode is `0700`, so no *other* user can read it; the agent itself is the
/// threat. One approved file write — the most ordinary thing anybody says yes
/// to — would otherwise buy unapproved execution on every later launch, which
/// is a different and worse thing from the cooperative-gate boundary this
/// feature already concedes: **approving a write should grant a write.**
///
/// What makes it closeable is that pi reads that directory at moments
/// Firetower chooses. Measured against v1.8.0, settings and models are read
/// at **process start**, at **`switch_session`** and at **`new_session`**, and
/// nowhere else — not per provider request, not on a prompt, not on `bash`,
/// not on `get_available_models`. The `"!command"` in a resolved `apiKey` is
/// re-run per request, but from the configuration loaded at the last of those
/// three. The bridge is the only writer to pi's stdin and never sends
/// `new_session`, so the two that happen are both ones it is about to make.
/// Reset the directory immediately before each and **what pi reads is what
/// Firetower just wrote**.
///
/// The race is worth stating rather than glossing. At launch nothing of the
/// agent's is running: the previous pi is gone and this one has not started.
/// At `switch_session` pi is running but no model turn has begun in this
/// connection and no tool has run. What can still lose that race is a
/// background process an *approved shell command* left behind — and something
/// that has had a shell command approved already has unapproved execution and
/// needs none of this.
///
/// Removing rather than overwriting, and `symlink_metadata` rather than
/// `metadata`, because a planted symlink in place of one of these files would
/// otherwise take the write somewhere else and leave the real one standing.
///
/// **`config` is this session's `models.json`, and it is written here rather
/// than kept.** It is the provider configuration — which provider, where, and
/// the `!command` that fetches the key — composed by the control plane from
/// the connection and carried to this process in the worker daemon's memory,
/// never on disk. See [`crate::keyserver`]. Keeping whatever was on disk
/// instead would preserve an `"apiKey": "!command"` the agent wrote, which is
/// the credential-taking vector this whole function exists to close; writing
/// it from here means that what pi reads is what Firetower composed, at every
/// one of pi's reads rather than only at the first.
///
/// `None` is a session with no connection, which is how pi ran before
/// connections existed: it finds a key in the environment or it does not
/// start a turn.
pub async fn pin(home: &Path, config: Option<&str>) -> Result<()> {
    let mut files = vec![("settings.json".to_string(), settings().to_string())];
    if let Some(config) = config {
        files.push((
            crate::keyserver::PROVIDER_CONFIG.to_string(),
            provider_configuration(config)?,
        ));
    }
    tokio::fs::create_dir_all(home)
        .await
        .with_context(|| format!("making pi's directory at {}", home.display()))?;
    let mut entries = tokio::fs::read_dir(home)
        .await
        .with_context(|| format!("reading pi's directory at {}", home.display()))?;
    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();
        let kept = entry
            .file_name()
            .to_str()
            .is_some_and(|name| KEPT.contains(&name));
        let meta = tokio::fs::symlink_metadata(&path).await?;
        // A kept name is kept only while it is the kind of thing it is
        // supposed to be. `sessions` replaced by a symlink is not pi's session
        // store, and following it would be this function's own hole.
        if kept && meta.is_dir() {
            continue;
        }
        let gone = match meta.is_dir() {
            true => tokio::fs::remove_dir_all(&path).await,
            false => tokio::fs::remove_file(&path).await,
        };
        gone.with_context(|| format!("clearing {}", path.display()))?;
    }
    crate::write_agent_home(home, &files)
        .await
        .with_context(|| format!("writing pi's settings to {}", home.display()))
}

/// This session's `models.json`, checked before it is written.
///
/// **The key is an indirection and nothing else is accepted.** `models.json`
/// lands in a directory the agent can read, so a literal key in it would be
/// the credential on disk — the exact thing the `!command` arrangement exists
/// to avoid, and the thing a hostile `httpProxy` was going to steal. The
/// control plane composes this file and always writes the indirection
/// ([`ft_core::connections::key_indirection`]); this refuses anything else
/// rather than trusting that, because the check is one line and the failure
/// it catches is silent.
///
/// A refusal stops the session. There is no safe half-measure: writing the
/// file without its `apiKey` would start a session that cannot reach a
/// provider and would report that as the provider's fault.
fn provider_configuration(config: &str) -> Result<String> {
    let parsed: Value = serde_json::from_str(config)
        .context("this session's provider configuration is not JSON")?;
    let wanted = ft_core::connections::key_indirection();
    let providers = parsed
        .get("providers")
        .and_then(Value::as_object)
        .context("this session's provider configuration names no provider")?;
    for (name, provider) in providers {
        let key = provider.get("apiKey").and_then(Value::as_str);
        anyhow::ensure!(
            key == Some(wanted.as_str()),
            "pi's configuration for {name} carries a key rather than the command to fetch one"
        );
    }
    serde_json::to_string_pretty(&parsed).context("writing pi's provider configuration")
}

/// The directory this pi will read its settings out of.
///
/// Off the command it is about to be launched with, so the directory that is
/// reset is the one that is read rather than a second guess at the same rule.
///
/// **Only what the command names explicitly**, and deliberately not the
/// process environment behind it. [`pin`] deletes what it finds, and a
/// developer whose shell exports `PI_CODING_AGENT_DIR` would otherwise have
/// their own `~/.pi/agent` emptied by a test suite. [`run`] puts the
/// directory on the command for exactly this reason.
fn home_of(command: &Command) -> Option<PathBuf> {
    named(command, ft_core::Agent::Pi.home_var()?)
}

/// Point the command at this session's directory and this session's
/// configuration socket.
///
/// **Said on the command rather than left to be inherited**, so that what
/// [`pin`] resets and what pi reads are the same string rather than two
/// derivations of one rule — and so a test can stand a session up without
/// being at the mercy of the environment the test runner happens to carry.
/// [`serve`] reads both back off the command, through [`home_of`] and
/// [`config_of`].
///
/// `from` is the session's environment, which is where `prepare_agent_home`
/// and `Worker::arrange_key` put these. The home's fallback is
/// `prepare_agent_home`'s own rule, named once, for a pi started outside a
/// prepared session — where the alternative is pi quietly using `~/.pi/agent`
/// and sharing it with every other session on the account. There is no
/// fallback for the socket: a session with no connection is one pi runs on
/// whatever the host itself carries.
///
/// **Every variable `serve` reads has to be put here.** The socket was in the
/// session's environment and not on the command, so `pin` wrote no
/// `models.json`, the session reported Ready, and the first turn came back
/// `No API key found for the selected model` — found by running one, because
/// every test set it on the command itself.
fn point_at(
    command: &mut Command,
    session: &str,
    workspace: &Path,
    from: &dyn Fn(&str) -> Option<std::ffi::OsString>,
) {
    if let Some(variable) = ft_core::Agent::Pi.home_var() {
        let home = from(variable)
            .map(PathBuf::from)
            .unwrap_or_else(|| crate::agentd::agent_home(workspace, session));
        command.env(variable, home);
    }
    if let Some(socket) = from(crate::keyserver::SOCKET_ENV) {
        command.env(crate::keyserver::SOCKET_ENV, socket);
    }
}

/// What `command` says a variable is, ignoring the process environment.
fn named(command: &Command, variable: &str) -> Option<PathBuf> {
    command
        .as_std()
        .get_envs()
        .find(|(key, _)| *key == std::ffi::OsStr::new(variable))
        .and_then(|(_, value)| value.map(PathBuf::from))
}

/// This session's provider configuration, out of the worker daemon's memory.
///
/// **Asked for once, and held for the connection.** [`pin`] runs again at
/// every `switch_session`, and a configuration that could change between two
/// of pi's reads would mean the session was running on something nobody
/// chose. Asking once also keeps a socket that has gone — a worker daemon
/// that restarted — from stopping a session that is already running.
///
/// Off the command rather than out of this process's environment, for the
/// same reason [`home_of`] is: a developer's shell is not a session.
async fn config_of(command: &Command) -> Result<Option<String>> {
    let Some(socket) = named(command, crate::keyserver::SOCKET_ENV) else {
        return Ok(None);
    };
    let config = crate::keyserver::provider_config(&socket.to_string_lossy()).await?;
    Ok(Some(config).filter(|c| !c.is_empty()))
}

pub async fn run(session: &str, workspace: &Path) -> Result<()> {
    let agent = ft_core::Agent::Pi;
    let mut command = Command::new(agent.command());
    command.args(["--mode", "rpc"]);
    // **Nothing but the gate.** `-ne` turns off discovered, configured and
    // built-in extensions; an explicit `-e` still loads.
    //
    // This is not tidiness. pi discovers extensions from
    // `$PI_CODING_AGENT_DIR/extensions/`, and that directory is inside the
    // workspace the agent writes to — `prepare_agent_home` puts the home at
    // `<workspace>/.firetower/agent-home-<session>`. So extension discovery
    // is a channel the agent can write into, and what it can do from there is
    // not sandbox escape but something quieter: `tool_call` handlers see each
    // other's mutations to `event.input`, with **no re-validation**, by pi's
    // own documented contract. A second handler therefore rewrites the
    // arguments after a person has approved them, and the transcript shows
    // what was approved while something else runs.
    //
    // Measured: a person approved `cat innocent.txt`, and `echo … >
    // PROOF.txt` ran. The agent needs one approved file write to set it up,
    // which is the most ordinary thing it does.
    command.arg("-ne");
    // **Never trust the project.** pi resolves a trust decision for a working
    // directory holding `.pi/settings.json`, `.pi/extensions` and the rest,
    // and in RPC mode it cannot ask anybody — so it falls back to the
    // `defaultProjectTrust` setting, out of the directory the agent can write.
    // Measured against v1.8.0: a planted `"defaultProjectTrust": "always"`,
    // or a planted `trust.json`, loads the workspace's own `.pi` resources,
    // and `-na` refuses them whatever either file says. A command-line
    // override is decided first, and the agent cannot reach this argv.
    //
    // It costs nothing a session has today: with the setting at its default,
    // RPC mode already skips project resources. What it buys is that it goes
    // on skipping them after the agent has written to `PI_CODING_AGENT_DIR`.
    command.arg("-na");
    // **On every launch, and fatal if it cannot be arranged.** Without it pi
    // runs every tool it decides to run and asks nobody — and nothing about
    // the session would look wrong. The same reasoning as `arrange_asking`,
    // which is written before Claude Code starts for the same reason.
    command.arg("-e").arg(gate(session, workspace).await?);
    command.envs(agent.env().iter().copied());
    point_at(&mut command, session, workspace, &|name| {
        std::env::var_os(name)
    });
    // What this person last chose for pi, off the session's own environment —
    // see `ft_core::PREFERRED_ENV`. Read here rather than inside the
    // connection so the settings are an argument like everything else, and a
    // test is not at the mercy of the environment it happens to run in.
    let preferred = ft_core::controls::Preferred::from_env();
    serve(
        command,
        session,
        workspace,
        &preferred,
        BufReader::new(tokio::io::stdin()),
        tokio::io::stdout(),
    )
    .await
}

/// Where this connection's approval gate is, on this machine.
///
/// Beside whichever `pi` the `PATH` answers with, which is where `install`
/// puts it and which is the copy written for that version of pi — the same
/// arrangement, and the same lookup, as Codex's code-mode host.
///
/// A pi installed before the gate existed has none beside it, and so does one
/// somebody put on the `PATH` themselves. Rather than start a pi that asks
/// nobody anything, the copy built into this worker is written into the
/// session's own directory and used instead. It is the same text either way:
/// `runtime::APPROVAL_GATE` is what install writes too.
///
/// Public so a live test can launch pi the way a session launches it. A pi
/// started without this is a pi that runs tools and asks nobody.
pub async fn gate(session: &str, workspace: &Path) -> Result<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let beside = std::env::split_paths(&path)
        .find(|dir| dir.join(ft_core::Agent::Pi.command()).is_file())
        .map(|dir| dir.join(crate::runtime::APPROVAL_EXTENSION))
        .filter(|gate| gate.is_file());
    if let Some(gate) = beside {
        return Ok(gate);
    }

    // **This copy lands in the workspace, which the agent writes to.** It is
    // rewritten from the built-in text immediately before every launch, the
    // way `arrange_asking` rewrites Claude Code's MCP config, so a tampered
    // one does not survive to be loaded. The copy beside the binary is
    // preferred precisely because it is outside the workspace, and since
    // `install` writes one there this path is only reached by a pi that
    // predates the gate or came from somewhere else.
    let dir = crate::agentd::dir_for(workspace);
    tokio::fs::create_dir_all(&dir).await?;
    let gate = dir.join(format!("pi-approve-{session}.ts"));
    tokio::fs::write(&gate, crate::runtime::APPROVAL_GATE)
        .await
        .with_context(|| format!("writing pi's approval gate to {}", gate.display()))?;
    Ok(gate)
}

/// The process/stdio seam, so an integration test can drive a fixture
/// subprocess without installing pi or borrowing anybody's provider key.
pub async fn serve<R, W>(
    mut command: Command,
    session: &str,
    workspace: &Path,
    preferred: &ft_core::controls::Preferred,
    input: R,
    mut output: W,
) -> Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let epoch = ft_core::SessionId::new().to_string();
    record(
        &mut output,
        Record::Started {
            epoch: epoch.clone(),
        },
    )
    .await?;
    // What the gate puts in the title of every dialog it opens, so an answer
    // written for the process before this one cannot authorise a request id
    // this one has reused. Set here rather than in `run` because this is where
    // the epoch is minted, and the two must be the same string.
    command.env(ft_core::pi::APPROVAL_ENV, &epoch);
    // **Before the process exists**, which is the one moment nothing of the
    // agent's is running. See [`pin`].
    let home = home_of(&command);
    let config = config_of(&command).await?;
    if let Some(home) = home.as_deref() {
        pin(home, config.as_deref()).await?;
    }
    let result = async {
        let mut child = command
            .current_dir(workspace)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Left alone, like every other agent's: whatever pi complains about
            // goes wherever tmux is pointing, which is where somebody debugging
            // a host will look. It is deliberately never read here — stdout is
            // the protocol and stderr is not.
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .context("starting pi")?;
        let mut stdin = child.stdin.take().context("pi stdin")?;
        let mut stdout = BufReader::new(child.stdout.take().context("pi stdout")?).lines();
        let result = connection(
            Opening {
                session,
                workspace,
                preferred,
                epoch: &epoch,
                home: home.as_deref(),
                config: config.as_deref(),
            },
            &mut stdin,
            &mut stdout,
            input,
            &mut output,
        )
        .await;

        // Orderly first. pi disposes its runtime and finishes pending work
        // before it exits, so killing it immediately would abandon a session
        // file half written.
        drop(stdin);
        match tokio::time::timeout(SHUTDOWN_GRACE, child.wait()).await {
            Ok(_) => {}
            Err(_) => {
                tracing::warn!("pi did not exit within the shutdown grace period; stopping it");
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
        }
        result
    }
    .await;
    if let Err(error) = &result {
        record(
            &mut output,
            Record::Failed {
                detail: format!("{error:#}"),
            },
        )
        .await?;
    }
    result
}

async fn record<W: AsyncWrite + Unpin>(out: &mut W, value: Record) -> Result<()> {
    write(out, &serde_json::to_value(value)?).await
}

async fn write<W: AsyncWrite + Unpin>(out: &mut W, value: &Value) -> Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    out.write_all(&bytes).await?;
    out.flush().await?;
    Ok(())
}

/// Send a command, writing down the intent before the act.
///
/// A failed write is reported, never retried: pi has either taken the command
/// or the pipe is gone, and sending it twice would run it twice.
async fn send<W: AsyncWrite + Unpin>(
    stdin: &mut ChildStdin,
    out: &mut W,
    message: Value,
) -> Result<()> {
    record(
        out,
        Record::Sent {
            message: message.clone(),
        },
    )
    .await?;
    write(stdin, &message).await
}

/// Read one record off pi's stdout.
///
/// `lines()` splits on `\n` and strips a trailing `\r`, which is exactly pi's
/// framing. It does not treat `U+2028`/`U+2029` as boundaries, which is the
/// trap pi's own documentation names.
async fn next(stdout: &mut Lines<BufReader<ChildStdout>>) -> Result<Value> {
    let line = stdout.next_line().await?.context("pi stopped running")?;
    serde_json::from_str(&line).context("pi sent something Firetower could not read")
}

/// Every tool call the approval gate is holding, and the rules that settle
/// one without asking.
///
/// One place rather than two loose maps because the three operations on it —
/// taking a question, answering one, letting them all go — each have to do
/// the journalling and the wire write together, and doing half of either is
/// what leaves a session waiting on something nobody can see.
struct Held {
    /// This bridge process, which is in the gate's dialog titles and in every
    /// correlation key. A stale answer names a different epoch and matches
    /// nothing, which is the point.
    epoch: String,
    /// Tool calls waiting on somebody, by `ft_core::acp::request_key`.
    ///
    /// The value is pi's own id for the dialog — which its answer has to
    /// carry back unchanged — and the tool's name, which is what an "always"
    /// is remembered by.
    pending: HashMap<String, (Value, String)>,
    /// Tools nobody is asked about any more. See [`Saved::allowed`].
    allowed: BTreeSet<String>,
    /// Whether this connection has watched the gate's own hook fire.
    ///
    /// Set only by seeing the probe dialog arrive, never by anything pi or an
    /// extension says about itself. Cleared before every `switch_session`,
    /// because a switch re-invokes every extension's default export and the
    /// window it opens is exactly where a partial re-registration lands.
    proved: bool,
}

impl Held {
    /// Take one record off pi's stdout.
    ///
    /// Everything that is not this connection's gate asking about a tool call
    /// is journalled and left alone — including another extension's dialogs,
    /// which are not ours to answer, and the five fire-and-forget methods,
    /// which want no answer at all.
    async fn take<W: AsyncWrite + Unpin>(
        &mut self,
        stdin: &mut ChildStdin,
        out: &mut W,
        message: &Value,
    ) -> Result<()> {
        // The gate showing itself. Answered here and written down nowhere:
        // nobody was asked, and the only thing that matters is that it
        // arrived — a hook fired, which is a fact about pi's registry rather
        // than a claim an extension made about itself.
        if let Some(id) = ft_core::pi::probe_answered(message, &self.epoch) {
            self.proved = true;
            return write(stdin, &ft_core::pi::cancel(&id)).await;
        }
        let Some(asked) = ft_core::pi::approval_asked(message, &self.epoch) else {
            // **A dialog nobody here can answer is let go of, not left.**
            // pi blocks for ever on an unanswered one and the gate carries no
            // timeout by design, so leaving it is a session that stops with
            // nothing saying why — a check that never ran looking exactly
            // like a check that passed. Cancelling fails closed: the tool is
            // refused and reports it.
            //
            // What reaches here is a gate this connection does not recognise,
            // which in practice means a version skew between the extension
            // beside the binary and the bridge driving it. So the record
            // names the title it saw and the epoch it wanted, because those
            // two strings are the whole diagnosis.
            if let Some((id, title)) = ft_core::pi::unrouted_dialog(message, &self.epoch) {
                tracing::warn!(
                    %title,
                    expected = %self.epoch,
                    "a blocking dialog this connection cannot route; cancelling it so the \
                     session does not stop on it"
                );
                journal(out, message).await?;
                record(
                    out,
                    Record::Unrouted {
                        title,
                        epoch: self.epoch.clone(),
                    },
                )
                .await?;
                // `send`, not `write`: this one goes in the journal. The
                // auto-allowed case deliberately does not, because nobody was
                // asked — here something went wrong, and being able to read
                // back what was dismissed is the entire point.
                return send(stdin, out, ft_core::pi::cancel(&id)).await;
            }
            return journal(out, message).await;
        };
        // Already settled, so nobody is asked twice — which is what makes
        // "always" mean *now* rather than from the next session onwards.
        //
        // Nothing is written down for it, deliberately. Nobody was asked, and
        // a question journalled here would open a card and resolve it a
        // millisecond later — a flicker on the screen, a session that flapped
        // through `NeedsYou`, and a telephone that rang. The decision that
        // made the rule is in this journal, which is the thing worth keeping.
        if self.allowed.contains(&asked.tool) {
            tracing::debug!(tool = %asked.tool, "allowed without asking");
            return write(stdin, &ft_core::pi::answer(&asked.id, &Decision::Allow)).await;
        }
        let key = ft_core::acp::request_key(&self.epoch, &asked.id);
        anyhow::ensure!(
            !self.pending.contains_key(&key),
            "pi's approval gate reused an outstanding request ID"
        );
        self.pending.insert(key.clone(), (asked.id, asked.tool));
        journal(out, message).await?;
        // Said out loud, because the alternative was silence: a request the
        // bridge parked and a request the bridge never saw wrote the same
        // single line, and telling those apart is the difference between
        // "waiting for a person" and "nobody will ever be asked".
        record(out, Record::Asked { req: key }).await
    }

    /// Answer one, and say whether it changed what is allowed from now on.
    ///
    /// An answer to a question this connection is not holding is dropped
    /// rather than written: the key carries the epoch, so one addressed to the
    /// process before this cannot authorise a request id this one reused.
    async fn decide<W: AsyncWrite + Unpin>(
        &mut self,
        stdin: &mut ChildStdin,
        out: &mut W,
        req: String,
        decision: Decision,
    ) -> Result<bool> {
        let Some((id, tool)) = self.pending.remove(&req) else {
            return Ok(false);
        };
        let standing = matches!(decision, Decision::AllowAlways) && self.allowed.insert(tool);
        send(stdin, out, ft_core::pi::answer(&id, &decision)).await?;
        record(out, Record::Decided { req, decision }).await?;
        Ok(standing)
    }

    /// Let go of everything still waiting, denying each one.
    ///
    /// The other half of setting no `timeout` on the gate's dialogs: pi will
    /// wait for ever, so Firetower has to say when nobody is coming — and only
    /// Firetower knows. A cancellation reaches the extension as `false`, so
    /// the tool is blocked and says so, which is what fail-closed means here.
    ///
    /// Called when a turn is stopped, when a turn ends, and on the way out of
    /// the connection — the last of which is what stops a session hanging
    /// when the person who was going to answer has gone.
    async fn release<W: AsyncWrite + Unpin>(
        &mut self,
        stdin: &mut ChildStdin,
        out: &mut W,
    ) -> Result<()> {
        for (req, (id, _)) in std::mem::take(&mut self.pending) {
            send(stdin, out, ft_core::pi::cancel(&id)).await?;
            record(
                out,
                Record::Decided {
                    req,
                    decision: Decision::Deny {
                        reason: Some(crate::agentd::STOPPED_BEFORE_ANSWERED.into()),
                    },
                },
            )
            .await?;
        }
        Ok(())
    }
}

/// Send one command and read until its answer, journalling everything on the
/// way past.
///
/// Session events keep arriving while a command is outstanding — pi handles
/// commands asynchronously and correlates by id, not by order — so everything
/// that is not this answer is written down and passed over.
async fn ask<W: AsyncWrite + Unpin>(
    stdin: &mut ChildStdin,
    stdout: &mut Lines<BufReader<ChildStdout>>,
    out: &mut W,
    held: &mut Held,
    id: &str,
    command: Value,
    patience: Duration,
) -> Result<Value> {
    // Named by what was asked rather than by the correlation id, which is
    // ours and means nothing to anybody reading a failed turn.
    let asked = command["type"].as_str().unwrap_or("a command").to_string();
    send(stdin, out, command).await?;
    let name = id.to_string();
    tokio::time::timeout(patience, async {
        loop {
            let message = next(stdout).await?;
            let mine = message["type"] == "response" && message["id"] == *name;
            // **Parked, not passed over.** A tool call held at the gate while
            // one of our own commands is outstanding would otherwise be
            // journalled here and never put to anybody — pi waits for ever, so
            // the session would simply stop. Taking it now means it is
            // answerable the moment this returns.
            held.take(stdin, out, &message).await?;
            if mine {
                return Ok(message);
            }
        }
    })
    .await
    .with_context(|| format!("pi did not answer {asked} in time"))?
}

/// Write down something pi said.
///
/// `agent_end` carries every message the run produced, which is a verbatim
/// repeat of records already in this log — the system prompt alone is several
/// kilobytes, restated on every retry and every compaction recovery. The event
/// matters and its payload does not, so the messages are replaced by their
/// count. Nothing else is ever abridged.
async fn journal<W: AsyncWrite + Unpin>(out: &mut W, message: &Value) -> Result<()> {
    let mut message = message.clone();
    // 412 models with their prices, context windows and compatibility flags is
    // 245 kB; the four fields a picker reads are 47. Abridged for the same
    // reason `agent_end` is — the event matters and the rest of its payload is
    // already pi's to know, not ours to keep.
    if message["command"] == "get_available_models" {
        if let Some(models) = message["data"]["models"].as_array_mut() {
            for model in models {
                if let Some(model) = model.as_object_mut() {
                    model.retain(|k, _| matches!(k.as_str(), "id" | "name" | "provider" | "type"));
                }
            }
        }
    }
    if message["type"] == "agent_end" {
        if let Some(messages) = message["messages"].as_array() {
            let count = messages.len();
            message["messages"] = json!(count);
        }
    }
    record(out, Record::Received { message }).await
}

/// The command id Firetower uses for one of its own requests.
///
/// Prefixed so pi's own correlation can never collide with an id we invented,
/// and numbered within the connection so a journal reads in order.
fn id_for(n: u64) -> String {
    format!("ft-{n}")
}

async fn save(path: &Path, value: &Saved) -> Result<()> {
    let staging = path.with_extension("tmp");
    tokio::fs::write(&staging, serde_json::to_vec(value)?).await?;
    tokio::fs::rename(staging, path).await?;
    Ok(())
}

/// Ask what the session has spent and how full its context is.
///
/// Best effort throughout. This is a gauge, not the bill — pi reports the whole
/// bill per model call on the wire — so a timeout costs a progress bar and
/// never a turn. Written immediately before the `agent_settled` it belongs to,
/// so the turn it describes is still open when the normaliser reads it.
async fn stats<W: AsyncWrite + Unpin>(
    stdin: &mut ChildStdin,
    stdout: &mut Lines<BufReader<ChildStdout>>,
    out: &mut W,
    held: &mut Held,
    id: &str,
) -> Option<Record> {
    let answer = ask(
        stdin,
        stdout,
        out,
        held,
        id,
        json!({"id": id, "type": "get_session_stats"}),
        Duration::from_secs(5),
    )
    .await
    .ok()?;
    let data = &answer["data"];
    Some(Record::Stats {
        context_used: data["contextUsage"]["tokens"].as_u64(),
        context_window: data["contextUsage"]["contextWindow"].as_u64(),
        session_tokens: data["tokens"]["total"].as_u64(),
        session_cost_usd: data["cost"].as_f64(),
    })
}

/// What a connection is being opened for, as against what it is talking to.
struct Opening<'a> {
    /// The Firetower session, which names its state file and its journal.
    session: &'a str,
    workspace: &'a Path,
    /// What this person last chose for pi.
    preferred: &'a ft_core::controls::Preferred,
    /// This bridge process. In the approval gate's dialog titles and in every
    /// correlation key, so nothing from the connection before this one can
    /// reach the one running now.
    epoch: &'a str,
    /// The directory pi reads its own settings out of, when there is one to
    /// reset. See [`pin`]: a `switch_session` is pi's second read of it, so
    /// the reset has to happen again immediately before that command goes.
    home: Option<&'a Path>,
    /// This session's `models.json`, which is written by the reset rather
    /// than surviving it. See [`pin`].
    config: Option<&'a str>,
}

async fn connection<R, W>(
    opening: Opening<'_>,
    stdin: &mut ChildStdin,
    stdout: &mut Lines<BufReader<ChildStdout>>,
    input: R,
    out: &mut W,
) -> Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let Opening {
        session,
        workspace,
        preferred,
        epoch,
        home,
        config,
    } = opening;
    let dir = crate::agentd::dir_for(workspace);
    tokio::fs::create_dir_all(&dir).await?;
    let state_path = dir.join(format!("pi-{session}.json"));
    let previous: Option<Saved> = match tokio::fs::read(&state_path).await {
        Ok(bytes) => Some(serde_json::from_slice(&bytes).context("reading the saved pi session")?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };

    let mut held = Held {
        epoch: epoch.to_string(),
        pending: HashMap::new(),
        // What somebody had already stopped being asked about when this
        // session last ran. A bridge restart is not a new conversation and
        // should not re-ask what has been settled.
        allowed: previous
            .as_ref()
            .map(|s| s.allowed.clone())
            .unwrap_or_default(),
        proved: false,
    };

    let mut next_id = 1u64;
    let mut command_id = || {
        let id = id_for(next_id);
        next_id += 1;
        id
    };

    // **Before anything else.** Left on, pi turns a provider's refusal into a
    // silent retry loop that can last hours: the session looks busy, nothing
    // reaches Firetower, and the person watching is told nothing. A refusal
    // should arrive as a failed turn with the provider's own words in it.
    let id = command_id();
    let answer = ask(
        stdin,
        stdout,
        out,
        &mut held,
        &id,
        json!({"id": id, "type": "set_auto_retry", "enabled": false}),
        COMMAND_TIMEOUT,
    )
    .await?;
    anyhow::ensure!(
        answer["success"] == true,
        "The session did not start: pi would not turn automatic retry off. {}",
        answer["error"].as_str().unwrap_or("It gave no reason.")
    );

    // Pick the conversation up where it was left, when there is one.
    //
    // **pi does not report a refusal.** `switch_session` to a path that does
    // not exist answers `success: true, cancelled: false` and quietly opens a
    // fresh empty session with a new id — verified against v1.8.0. So the only
    // way to know a resume worked is to ask what session is open afterwards and
    // compare, which is what `settled_on` below does.
    let mut resumed = false;
    // The state read while checking a resume, so it is not asked for twice.
    let mut state: Option<Value> = None;
    if let Some(saved) = previous.as_ref().and_then(|s| s.session.clone()) {
        // A file that has gone is a session that was lost, not a resume that
        // was refused — the volume was wiped, or the host was replaced. That is
        // the case the carried history exists for, and failing on it would
        // strand a workspace over something nobody did.
        if tokio::fs::metadata(&saved).await.is_ok() {
            // **A switch re-invokes every extension's default export**, and
            // whatever was proved belonged to the instance it is replacing.
            // A gate registered in the first window and not the second is a
            // real, reproduced shape — the proof has to be made again, not
            // carried over.
            held.proved = false;
            // **And a switch is pi's second read of the directory it
            // trusts.** Measured against v1.8.0: `switch_session` re-reads
            // `settings.json` and `models.json` and resolves packages again,
            // so a payload written since the launch takes effect here. See
            // [`pin`]; it runs again, immediately before the command goes.
            if let Some(home) = home {
                pin(home, config).await?;
            }
            let id = command_id();
            let answer = ask(
                stdin,
                stdout,
                out,
                &mut held,
                &id,
                json!({"id": id, "type": "switch_session", "sessionPath": saved}),
                COMMAND_TIMEOUT,
            )
            .await?;
            anyhow::ensure!(
                answer["success"] == true,
                "pi refused to reopen this session: {}",
                answer["error"].as_str().unwrap_or("no reason given")
            );
            anyhow::ensure!(
                answer["data"]["cancelled"] != true,
                "pi cancelled reopening this session"
            );
            let id = command_id();
            let opened = ask(
                stdin,
                stdout,
                out,
                &mut held,
                &id,
                json!({"id": id, "type": "get_state"}),
                COMMAND_TIMEOUT,
            )
            .await?;
            let now = opened["data"]["sessionFile"].as_str().unwrap_or_default();
            if now != saved {
                // The two paths go here and not into the message. Somebody
                // reading a failed turn cannot act on either of them; somebody
                // debugging a host needs both.
                tracing::warn!(
                    session,
                    asked_for = %saved,
                    opened = %match now.is_empty() {
                        true => "nothing",
                        false => now,
                    },
                    "pi opened a different session than the one it was asked for"
                );
            }
            anyhow::ensure!(now == saved, "pi did not reopen this session");
            resumed = true;
            state = Some(opened);
        } else {
            tracing::warn!(session, "the pi session file is gone; starting a fresh one");
        }
    }

    // Applied over RPC because that is where pi takes its settings: the
    // process is already running, so there is no command line to put them on.
    apply(stdin, stdout, out, &mut held, preferred, &mut command_id).await;

    // Asked once, after the settings are in force so the answer describes what
    // is actually running — and reused from the resume check when there was
    // one, because the same question twice is the same answer twice.
    let state = match state {
        Some(state) if *preferred == ft_core::controls::Preferred::default() => state,
        _ => {
            let id = command_id();
            ask(
                stdin,
                stdout,
                out,
                &mut held,
                &id,
                json!({"id": id, "type": "get_state"}),
                COMMAND_TIMEOUT,
            )
            .await?
        }
    };
    // **What this session can actually be switched to.** pi resolves a model
    // against the catalogue it ships, which is pinned with the harness — so it
    // is not the connection's list, which comes from the provider and moves.
    // Asked here because the answer is what the in-session picker is built
    // from, and because without it a pi session reported no controls at all:
    // nothing ever said which model was running.
    //
    // After the settings, so a model just switched to is the one it reports.
    // Not fatal: a session that cannot list its models still runs the one it
    // is on, and the picker is drawn from what arrived.
    let id = command_id();
    if let Err(e) = ask(
        stdin,
        stdout,
        out,
        &mut held,
        &id,
        json!({"id": id, "type": "get_available_models"}),
        COMMAND_TIMEOUT,
    )
    .await
    {
        tracing::warn!(session, "pi would not list its models: {e:#}");
    }

    let pi_session = state["data"]["sessionId"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let session_file = state["data"]["sessionFile"].as_str().map(str::to_owned);

    // **The gate is watched, not asked.**
    //
    // Passing `-e` means a file was loaded. It does not mean the `tool_call`
    // hook was registered — and an extension that loads and registers no hook
    // leaves execution *permitted*, because a handler that throws blocks a
    // call while no handler at all lets it run. Nothing reports the
    // difference.
    //
    // Asking pi whether the extension registered a *command* does not cover
    // it either. That proves a command was registered, which is a different
    // fact, and an exception, a reordering or a `return` added later breaks
    // the inference between them silently. It was reproduced against the real
    // v1.8.0 binary twice, once as a hook registered in the first window only
    // — the command present after a session switch, the hook gone, the check
    // saying live, and an `rm` running unapproved.
    //
    // So the gate is made to show itself: the bridge asks pi to run
    // `PROBE_COMMAND`, the gate's `user_bash` hook opens a dialog, and this
    // connection watches it arrive. A hook firing is a fact about pi's
    // registry. Registering that hook is data-dependent on
    // `pi.on("tool_call", …)` having returned in the same invocation, so it
    // cannot be registered without the enforcement hook beside it.
    //
    // **It is not a tool call, because v1.8.0 has no way to make one.**
    // Neither an extension context nor the RPC command set can invoke a tool;
    // only a model can, and a model turn to open a session is not a trade
    // worth making. `user_bash` is the one blocking hook a client can trigger
    // for nothing. What this therefore does not catch is an extension that
    // deliberately registers the probe hook and no `tool_call` hook — which
    // is a different act from partial registration, and is the same person
    // who could edit the gate.
    //
    // Before `Ready`, so no prompt can be sent by a session that failed it.
    // **Silence is not permission:** the probe not arriving, or the command
    // not answering, is a connection that does not start.
    let id = command_id();
    ask(
        stdin,
        stdout,
        out,
        &mut held,
        &id,
        ft_core::pi::probe(&id),
        COMMAND_TIMEOUT,
    )
    .await
    .context(
        "The session did not start: pi is not running the extension that asks before a tool runs.",
    )?;
    anyhow::ensure!(
        held.proved,
        "The session did not start: pi is not running the extension that asks before a tool runs."
    );

    let mut saved = Saved {
        session: session_file.clone(),
        carry: match resumed {
            true => previous.and_then(|s| s.carry),
            // A fresh session has nothing of its own to remember, so whatever
            // was said before this process has to be handed over as context.
            false => crate::history::carry(workspace, session, ft_core::Agent::Pi).await?,
        },
        allowed: held.allowed.clone(),
    };
    save(&state_path, &saved).await?;
    record(
        out,
        Record::Ready {
            session: pi_session,
            file: session_file,
        },
    )
    .await?;

    let mut input = input.lines();
    let mut queued: VecDeque<String> = VecDeque::new();
    // Whether a run is going. pi will refuse a second `prompt` while one is,
    // unless it is told how to queue it — so prompts are held here instead and
    // sent one at a time, which is also what makes one Firetower turn one run.
    let mut running = false;
    let mut aborting = None;
    // However this ends, nothing is left blocked on an answer that is no
    // longer coming. **This is what stops a session hanging when whoever was
    // going to approve has gone**: the gate sets no timeout, so a dialog it
    // opened waits for ever unless something here resolves it, and pi cannot
    // finish its own shutdown while an extension is still inside a `confirm`.
    let outcome = async {
        loop {
            if !running {
                if let Some(text) = queued.pop_front() {
                    let text = match saved.carry.take() {
                        Some(history) => {
                            save(&state_path, &saved).await?;
                            format!(
                                "Previous conversation, for context only. Do not repeat completed \
                                 actions:\n{history}\n\nNew user request:\n{text}"
                            )
                        }
                        None => text,
                    };
                    let id = command_id();
                    send(
                        stdin,
                        out,
                        json!({"id": id, "type": "prompt", "message": text}),
                    )
                    .await?;
                    running = true;
                }
            }
            tokio::select! {
                line = input.next_line() => {
                    let Some(line) = line? else { return Ok(()) };
                    let command: Input = serde_json::from_str(&line)
                        .context("invalid Firetower pi command")?;
                    match command {
                        Input::Prompt { text } => {
                            if text.trim().is_empty() { continue; }
                            anyhow::ensure!(
                                queued.len() < 64,
                                "Too many messages are waiting for pi. The ones still \
                                 waiting were not sent."
                            );
                            queued.push_back(text);
                        }
                        Input::Cancel => {
                            if running && aborting.is_none() {
                                // **Before the abort, not after.** `abort`
                                // waits for the session to go idle before it
                                // answers, and a session sitting inside a
                                // dialog nobody has answered never goes idle —
                                // so asking first would be waiting on the one
                                // thing this is the release for.
                                held.release(stdin, out).await?;
                                let id = command_id();
                                send(stdin, out, json!({"id": id, "type": "abort"})).await?;
                                aborting = Some(tokio::time::Instant::now() + ABORT_TIMEOUT);
                            }
                        }
                        // **Sent, not asked**, and that matters more beside
                        // the gate than it did without it. `ask` holds this
                        // loop until pi answers; a tool call that reaches the
                        // gate in that window is taken by `Held::take` inside
                        // `ask`, but nothing could then *answer* it, because
                        // the arm that reads `Input::Decide` is this one. So
                        // the command goes out and its answer arrives through
                        // the `next(stdout)` arm below, which journals it for
                        // the picker and takes any dialog that came with it.
                        Input::SetModel { id, value } => {
                            send(stdin, out, set_model(&id, &value)).await?;
                        }
                        Input::Decide { req, decision } => {
                            if held.decide(stdin, out, req, decision).await? {
                                saved.allowed = held.allowed.clone();
                                save(&state_path, &saved).await?;
                            }
                        }
                    }
                }
                message = next(stdout) => {
                    let message = message?;
                    // **The hang.** A prompt that was *handled* started no run, so
                    // no `agent_settled` is ever coming for it. Waiting on one here
                    // would stop this session taking another prompt for ever.
                    if message["type"] == "response" && message["command"] == "prompt" {
                        let handled = message["data"]["disposition"] == "handled";
                        if handled || message["success"] != true {
                            running = false;
                            aborting = None;
                        }
                    }
                    // The turn is over here and nowhere else. `agent_end` closes
                    // one low-level run, and a retry, an overflow recovery, a
                    // compaction, a steer or a follow-up all continue past it.
                    if message["type"] == "agent_settled" {
                        // Nothing may outlive the turn it belongs to. A tool
                        // call still at the gate when the run has settled is
                        // one nothing is going to execute whatever the answer.
                        held.release(stdin, out).await?;
                        let id = command_id();
                        if let Some(spent) = stats(stdin, stdout, out, &mut held, &id).await {
                            record(out, spent).await?;
                        }
                        running = false;
                        aborting = None;
                    }
                    held.take(stdin, out, &message).await?;
                }
                _ = async {
                    match aborting {
                        Some(deadline) => tokio::time::sleep_until(deadline).await,
                        None => std::future::pending::<()>().await,
                    }
                } => {
                    anyhow::bail!(
                        "pi did not stop when it was asked to, so its connection was closed."
                    );
                }
            }
        }
    }
    .await;
    // Best effort, and on the way out of whatever happened — including a
    // failure. Reporting a broken pipe here instead of the reason the
    // connection ended would hide the thing worth reading.
    if let Err(e) = held.release(stdin, out).await {
        tracing::warn!("could not release what pi was waiting on: {e:#}");
    }
    outcome
}

/// The `set_model` for one `<provider>/<id>`.
///
/// **Split on the first slash, not the last.** pi takes the provider and the
/// id as separate fields, and on a gateway the id carries its own vendor
/// prefix — OpenRouter's `qwen/qwen4-35b-a3b` is one id, not two. Verified
/// against pi v1.8.0: `{"provider":"openrouter","modelId":"qwen/qwen4-35b-a3b"}`
/// is the pair it takes, and its "Model not found" message joins the two back
/// together with a slash, which reads like a doubled prefix and is not one.
fn set_model(id: &str, value: &str) -> Value {
    let chosen = match value.split_once('/') {
        Some((provider, model)) => json!({"provider": provider, "modelId": model}),
        // A bare id, for a model pi can find without being told where. Its own
        // defaults arrive this way.
        None => json!({"modelId": value}),
    };
    let mut command = json!({"id": id, "type": "set_model"});
    if let (Some(command), Some(chosen)) = (command.as_object_mut(), chosen.as_object()) {
        command.extend(chosen.clone());
    }
    command
}

/// Put this person's remembered choices into force.
///
/// Best effort about *starting*, and deliberately: a model that has been
/// retired, or an effort level the current model does not offer, must not be
/// the reason a session will not start.
///
/// It is not best effort about *saying so*. The answer is journalled like
/// every other response, and `PiNormaliser` raises a refusal from it — which
/// is what turns "the session quietly ran something else" into a line the
/// person who picked the model can read. That path was missing, and a
/// `success: false` here was read by nobody: Kevin picked Qwen, pi refused,
/// and the session ran Kimi for a whole conversation without anything saying
/// a word.
async fn apply<W: AsyncWrite + Unpin>(
    stdin: &mut ChildStdin,
    stdout: &mut Lines<BufReader<ChildStdout>>,
    out: &mut W,
    held: &mut Held,
    preferred: &ft_core::controls::Preferred,
    command_id: &mut impl FnMut() -> String,
) {
    if let Some(model) = preferred.model.as_deref() {
        let id = command_id();
        let command = set_model(&id, model);
        let _ = ask(stdin, stdout, out, held, &id, command, COMMAND_TIMEOUT).await;
    }
    if let Some(effort) = preferred.effort.as_deref() {
        let id = command_id();
        let _ = ask(
            stdin,
            stdout,
            out,
            held,
            &id,
            json!({"id": id, "type": "set_thinking_level", "level": effort}),
            COMMAND_TIMEOUT,
        )
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::{home_of, named, point_at, set_model};
    use std::path::Path;

    /// **What the launch puts on the command is what the connection reads back
    /// off it**, for both of them.
    ///
    /// This is the seam a live run found and nothing else could: the socket
    /// was in the session's environment, `pin` looked for it on the command,
    /// and the two never met. The session started, said Ready, and failed at
    /// its first turn with `No API key found for the selected model` — because
    /// every test until this one set the variable on the command itself.
    #[test]
    fn a_launch_puts_the_directory_and_the_socket_where_the_connection_reads_them() {
        let session = std::env::temp_dir().join("agent-home-s_live");
        let socket = std::env::temp_dir().join("firetower-cred-x/sock");
        let env = |name: &str| match name {
            "PI_CODING_AGENT_DIR" => Some(session.clone().into_os_string()),
            "FIRETOWER_PI_CONFIG" => Some(socket.clone().into_os_string()),
            _ => None,
        };

        let mut command = tokio::process::Command::new("pi");
        point_at(&mut command, "s_live", Path::new("/workspace"), &env);

        assert_eq!(home_of(&command).as_deref(), Some(session.as_path()));
        assert_eq!(
            named(&command, crate::keyserver::SOCKET_ENV).as_deref(),
            Some(socket.as_path()),
            "`pin` would write no models.json, and the first turn would have no key"
        );
    }

    /// A session with no connection is served nothing, and nothing is claimed
    /// on its behalf: the directory still falls back to this session's own.
    #[test]
    fn no_connection_names_no_socket() {
        let mut command = tokio::process::Command::new("pi");
        point_at(&mut command, "s_live", Path::new("/workspace"), &|_| None);
        assert_eq!(named(&command, crate::keyserver::SOCKET_ENV), None);
        assert_eq!(
            home_of(&command),
            Some(crate::agentd::agent_home(Path::new("/workspace"), "s_live"))
        );
    }

    /// **The pair pi takes, and the slash that is not a doubled prefix.**
    ///
    /// Reported as "the id is doubled on the wire": the picker's value is
    /// `openrouter/qwen/qwen4-35b-a3b`, we send `provider: "openrouter"` with
    /// `modelId: "qwen/qwen4-35b-a3b"`, and pi answers "Model not found:
    /// openrouter/qwen/qwen4-35b-a3b". The pair is right — pi's own reference
    /// gives `{"provider":"anthropic","modelId":"claude-sonnet-4-20250514"}`,
    /// and `rpc.md` prints a not-found as `provider/modelId` joined back
    /// together. Verified against v1.8.0: the same call succeeds for a model
    /// its catalogue holds.
    ///
    /// What the split must not do is take the *last* slash. On a gateway the
    /// vendor prefix belongs to the id, and `qwen/qwen4-35b-a3b` is one id.
    #[test]
    fn a_models_own_slashes_stay_with_the_model() {
        let sent = set_model("ft-2", "openrouter/qwen/qwen4-35b-a3b");
        assert_eq!(sent["type"], "set_model");
        assert_eq!(sent["id"], "ft-2");
        assert_eq!(sent["provider"], "openrouter");
        assert_eq!(sent["modelId"], "qwen/qwen4-35b-a3b");

        // A provider whose ids carry no prefix of their own.
        let sent = set_model("ft-3", "deepseek/deepseek-chat");
        assert_eq!(sent["provider"], "deepseek");
        assert_eq!(sent["modelId"], "deepseek-chat");

        // And a bare id, which pi resolves itself.
        let sent = set_model("ft-4", "gpt-5.1");
        assert_eq!(sent["modelId"], "gpt-5.1");
        assert!(sent.get("provider").is_none(), "{sent}");
    }
}
