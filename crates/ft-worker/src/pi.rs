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
use anyhow::{Context, Result};
use ft_core::pi::{Input, Record};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::VecDeque, path::Path, process::Stdio, time::Duration};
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
}

pub async fn run(session: &str, workspace: &Path) -> Result<()> {
    let agent = ft_core::Agent::Pi;
    let mut command = Command::new(agent.command());
    command.args(["--mode", "rpc"]);
    command.envs(agent.env().iter().copied());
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
    record(&mut output, Record::Started { epoch }).await?;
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
            session,
            workspace,
            preferred,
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
            journal(out, &message).await?;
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
    id: &str,
) -> Option<Record> {
    let answer = ask(
        stdin,
        stdout,
        out,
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

async fn connection<R, W>(
    session: &str,
    workspace: &Path,
    preferred: &ft_core::controls::Preferred,
    stdin: &mut ChildStdin,
    stdout: &mut Lines<BufReader<ChildStdout>>,
    input: R,
    out: &mut W,
) -> Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let dir = crate::agentd::dir_for(workspace);
    tokio::fs::create_dir_all(&dir).await?;
    let state_path = dir.join(format!("pi-{session}.json"));
    let previous: Option<Saved> = match tokio::fs::read(&state_path).await {
        Ok(bytes) => Some(serde_json::from_slice(&bytes).context("reading the saved pi session")?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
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
            let id = command_id();
            let answer = ask(
                stdin,
                stdout,
                out,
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
    apply(stdin, stdout, out, preferred, &mut command_id).await;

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

    let mut saved = Saved {
        session: session_file.clone(),
        carry: match resumed {
            true => previous.and_then(|s| s.carry),
            // A fresh session has nothing of its own to remember, so whatever
            // was said before this process has to be handed over as context.
            false => crate::history::carry(workspace, session, ft_core::Agent::Pi).await?,
        },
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
                    // Journalled by the loop below like any other answer,
                    // which is how the side that asked hears whether pi took
                    // it. Sent rather than asked: a `set_model` while a turn
                    // is running must not block this loop from reading pi's
                    // stdout, which is what stalls the process.
                    Input::SetModel { id, value } => {
                        send(stdin, out, set_model(&id, &value)).await?;
                    }
                    Input::Cancel => {
                        if running && aborting.is_none() {
                            let id = command_id();
                            send(stdin, out, json!({"id": id, "type": "abort"})).await?;
                            aborting = Some(tokio::time::Instant::now() + ABORT_TIMEOUT);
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
                    let id = command_id();
                    if let Some(spent) = stats(stdin, stdout, out, &id).await {
                        record(out, spent).await?;
                    }
                    running = false;
                    aborting = None;
                }
                journal(out, &message).await?;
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
    preferred: &ft_core::controls::Preferred,
    command_id: &mut impl FnMut() -> String,
) {
    if let Some(model) = preferred.model.as_deref() {
        let id = command_id();
        let command = set_model(&id, model);
        let _ = ask(stdin, stdout, out, &id, command, COMMAND_TIMEOUT).await;
    }
    if let Some(effort) = preferred.effort.as_deref() {
        let id = command_id();
        let _ = ask(
            stdin,
            stdout,
            out,
            &id,
            json!({"id": id, "type": "set_thinking_level", "level": effort}),
            COMMAND_TIMEOUT,
        )
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::set_model;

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
