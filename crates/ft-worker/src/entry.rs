//! The ways a worker is called back into, by something that is not the control
//! plane.
//!
//! Both binaries have to answer these. `firetower-worker` is what a remote host
//! runs; `firetower` is what serves localhost, where the worker is the control
//! plane's own executable with a subcommand. An agent started by one and a
//! session opened through the other must behave identically, so the
//! implementation lives here and each binary only dispatches.

use anyhow::{Context, Result};
use std::path::PathBuf;

/// The system prompt this session runs as, if it has one.
///
/// The file first, the environment second — see `agentd::persona_path` for why
/// there is a file at all. Unreadable is the same as absent: a session that
/// starts as a plain agent is a smaller surprise than one that refuses to
/// start, and the control plane's copy is what the interface shows either way.
fn persona_for(workspace: &std::path::Path, session: &str) -> Option<String> {
    let written = std::fs::read_to_string(crate::agentd::persona_path(workspace, session))
        .ok()
        .filter(|text| !text.trim().is_empty());
    written.or_else(|| {
        std::env::var(ft_core::PERSONA_ENV)
            .ok()
            .filter(|text| !text.trim().is_empty())
    })
}

/// Supervise one session's agent until it exits.
///
/// **Every failure is written down before it is returned.** This runs inside
/// tmux, and a command that exits takes its window and everything it printed
/// with it — so a worker that could not start an agent left nothing behind,
/// and the only thing the control plane could say was that the agent "did not
/// start". See [`crate::agentd::failure_path`].
pub async fn run_agent(session: &str, workspace: PathBuf, agent: &str) -> Result<()> {
    let note = crate::agentd::failure_path(session);
    // Anything from a previous attempt goes first: a stale reason read back
    // for a launch that is merely slow would be worse than no reason at all.
    let _ = tokio::fs::remove_file(&note).await;
    let ran = supervise(session, workspace, agent).await;
    if let Err(e) = &ran {
        // The whole chain, which is where the cause is: "supervising the
        // agent: starting claude: No such file or directory" says what to do;
        // its last line alone does not.
        if let Some(dir) = note.parent() {
            let _ = tokio::fs::create_dir_all(dir).await;
        }
        let _ = tokio::fs::write(&note, format!("{e:#}")).await;
    }
    ran
}

async fn supervise(session: &str, workspace: PathBuf, agent: &str) -> Result<()> {
    let kind =
        ft_core::Agent::from_name(agent).with_context(|| format!("no agent called {agent}"))?;

    // Written before the agent starts, because it is what tells the agent how
    // to ask us anything. Losing it does not make the session unsafe — it makes
    // it silent, which is worse — so a failure here is fatal rather than best
    // effort.
    let asking = arrange_asking(session, &workspace)
        .await
        .context("setting up how the agent asks for permission")?;

    // The log is per session and outlives the container that wrote it, so
    // anything in it means this conversation is being continued.
    let resuming = crate::agentd::has_spoken(&workspace, session).await;
    let start = match resuming {
        true => ft_core::Start::Resume,
        false => ft_core::Start::Fresh,
    };

    // Which agents are driven through a bridge of our own rather than spawned
    // raw under agentd, and what that bridge needs telling beyond the session
    // and the workspace. The ACP one drives two agents and has to be told
    // which; pi's drives only pi, and a flag with one legal value is not a
    // flag.
    //
    // **A match, not an `if`.** This was `if matches!(kind, KimiCode |
    // CursorAgent)`, which meant a new agent fell silently through to
    // `launch_headless` and was spawned with nothing holding its connection —
    // no handshake, no journal of what was sent, no turn boundary. Nothing
    // warns you. Written out so adding a harness is a decision here rather
    // than an omission.
    let bridge: Option<(&str, Vec<String>)> = match kind {
        ft_core::Agent::KimiCode | ft_core::Agent::CursorAgent => {
            Some(("acp-run", vec!["--agent".into(), format!("{kind:?}")]))
        }
        ft_core::Agent::Pi => Some(("pi-run", Vec::new())),
        ft_core::Agent::ClaudeCode | ft_core::Agent::Codex | ft_core::Agent::Shell => None,
    };

    let launch = |start| {
        if let Some((subcommand, extra)) = &bridge {
            let mut argv = vec![
                std::env::current_exe()?.to_string_lossy().into_owned(),
                (*subcommand).to_string(),
                "--session".into(),
                session.into(),
                "--workspace".into(),
                workspace.to_string_lossy().into_owned(),
            ];
            argv.extend(extra.iter().cloned());
            return Ok(crate::agentd::Launch {
                session_id: session.to_string(),
                workspace: workspace.clone(),
                env: vec![],
                argv,
            });
        }
        // What this person last chose, off the session's own environment —
        // see `ft_core::PREFERRED_ENV`.
        let preferred = ft_core::controls::Preferred::from_env();
        // The profile this session was started as, if any, composed by the
        // control plane and left in the workspace for us — see
        // `agentd::persona_path`.
        //
        // The variable is still read, and only when there is no file: a
        // session started by a control plane older than the field is carrying
        // its persona the way that one knows how, and coming up as a plain
        // agent would be the profile quietly going missing.
        let persona = persona_for(&workspace, session);
        // Whether this session is told to name its own workspace. Off unless
        // the control plane said so, which it does for a session with no
        // parent — see `ft_core::NAME_WORKSPACE_ENV`. Absent is a child, or a
        // control plane from before this existed, and both want silence.
        let name_yourself = std::env::var_os(ft_core::NAME_WORKSPACE_ENV).is_some();
        kind.launch_headless(
            session,
            &asking,
            start,
            &preferred,
            persona.as_deref(),
            name_yourself,
        )
        .map(|mut argv| {
            // Claude Code has no home of its own here, so the directory
            // holding this session's skills is named on the command line.
            // Per launch, which is what makes it per *session*: a second
            // agent in the same workspace gets its own.
            if kind.skills_home() == Some(ft_core::SkillsHome::AddedDirectory) {
                let id = ft_core::SessionId::from_stored(session);
                argv.push("--add-dir".into());
                argv.push(
                    crate::skills::added_dir(&workspace, &id)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            // And its plugins, which are a different directory read a
            // different way: `--plugin-dir` takes a folder and loads *each
            // child* of it as a plugin — manifest, skills, commands, hooks
            // and the `.mcp.json` that makes a connector a connector.
            // Measured against 2.1.273; `--add-dir` carries none of it, which
            // is why this is a second flag and not a second path under the
            // first one.
            if kind.plugins_home() == Some(ft_core::PluginsHome::AddedDirectory) {
                let id = ft_core::SessionId::from_stored(session);
                argv.push("--plugin-dir".into());
                argv.push(
                    crate::plugins::root(&workspace, &id)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            argv
        })
        .map(|argv| crate::agentd::Launch {
            session_id: session.to_string(),
            workspace: workspace.clone(),
            argv,
            // Inherited from tmux, which was handed the session's
            // environment when it started this. Nothing to add.
            env: vec![],
        })
        .with_context(|| format!("{} cannot be driven this way yet", kind.label()))
    };

    let ran = crate::agentd::run(launch(start)?)
        .await
        .context("supervising the agent")?;

    // Our record of a session is not the agent's. One from before its directory
    // was kept on the volume has none of its own, and Claude Code treats being
    // asked to resume what it cannot find as fatal.
    if resuming && ran.said_nothing {
        tracing::warn!(
            session,
            "it would not pick the conversation up; starting one instead"
        );
        let carrying = match crate::history::carry(&workspace, session, kind).await {
            Ok(Some(text)) => {
                tracing::info!(
                    session,
                    bytes = text.len(),
                    "handing it what was said before"
                );
                ft_core::Start::Carrying(text)
            }
            Ok(None) => ft_core::Start::Fresh,
            Err(e) => {
                tracing::warn!(session, "reading what was said before: {e:#}");
                ft_core::Start::Fresh
            }
        };
        crate::agentd::run(launch(carrying)?)
            .await
            .context("supervising the agent")?;
    }

    Ok(())
}

/// Write the permission tool's configuration, and say how to reach it.
///
/// This binary is both the agent's supervisor and the server it will call to
/// ask a question — the agent starts the second one itself, from what is
/// written here.
async fn arrange_asking(session: &str, workspace: &std::path::Path) -> Result<ft_core::Asking> {
    let exe = std::env::current_exe().context("finding this binary's own path")?;
    let dir = crate::agentd::dir_for(workspace);
    tokio::fs::create_dir_all(&dir).await?;

    // Per session, because what is written into it names one: the approval
    // tool it configures carries the session id back, so two agents sharing a
    // file would both answer as whichever wrote it last.
    let config = dir.join(format!("mcp-{session}.json"));
    let contents =
        serde_json::to_vec_pretty(&crate::approver::mcp_config(&exe, session, workspace))?;
    tokio::fs::write(&config, contents).await?;

    Ok(ft_core::Asking::Ask {
        tool: crate::approver::tool_name(),
        config: config.display().to_string(),
    })
}

/// Print what a running agent is saying, one event per line.
pub async fn tail_agent(session: &str, from_line: u64, raw: bool, agent: &str) -> Result<()> {
    use tokio::io::AsyncBufReadExt;

    let mut client = crate::agentd::AgentClient::connect(session)
        .await
        .with_context(|| format!("no agent is listening for session {session}"))?;
    client
        .send(&crate::agentd::ToAgent::Watch { from_line })
        .await?;

    // Which agent wrote these lines is not knowable from the lines, and this
    // is a person at a terminal who does know. `--raw` needs no reader at all.
    let kind = ft_core::Agent::from_name(agent).unwrap_or(ft_core::Agent::ClaudeCode);
    let mut normaliser = ft_core::normalise::Reader::for_agent(kind);
    let mut frames = tokio::io::BufReader::new(client.into_stream()).lines();

    while let Some(frame) = frames.next_line().await? {
        let Ok(frame) = serde_json::from_str::<crate::agentd::FromAgent>(&frame) else {
            continue;
        };
        match frame {
            crate::agentd::FromAgent::Line { line_no, line } => {
                if raw {
                    println!("{line_no:>5}  {line}");
                    continue;
                }
                for event in normaliser.push(&line) {
                    println!("{line_no:>5}  {}", summarise(&event));
                }
            }
            crate::agentd::FromAgent::Exited { .. } => {
                println!("      the agent exited");
                break;
            }
            other => println!("      {other:?}"),
        }
    }
    Ok(())
}

/// One event, short enough to read a session by.
fn summarise(event: &ft_core::TurnEvent) -> String {
    use ft_core::turn::TurnEvent as E;
    match event {
        E::SessionConfigured { model, tools, .. } => {
            format!("session   {model}, {} tools", tools.len())
        }
        E::TurnStarted { turn } => format!("turn      {turn} started"),
        E::TurnCompleted { turn, status, .. } => format!("turn      {turn} {status:?}"),
        E::ItemStarted { kind, title, .. } => {
            format!("item      {kind:?} {}", title.as_deref().unwrap_or(""))
        }
        E::ItemUpdated { item, .. } => format!("item      {item} input"),
        E::ItemCompleted { item, status } => format!("item      {item} {status:?}"),
        E::ContentDelta { stream, delta, .. } => {
            format!("text      {stream:?} {:?}", trim(delta))
        }
        E::RequestOpened { kind, detail, .. } => format!("asks      {kind:?} {detail}"),
        E::RequestResolved { decision, .. } => format!("answered  {decision:?}"),
        E::UserInputRequested { questions, .. } => {
            format!("asks      {} question(s)", questions.len())
        }
        E::UserInputResolved { .. } => "answered  questions".into(),
        E::PlanUpdated { steps } => format!("plan      {} step(s)", steps.len()),
        E::Limited { window, status, .. } => format!("limit     {window} {status}"),
        E::TaskStarted {
            description, shell, ..
        } => match shell {
            true => format!("shell     {description}"),
            false => format!("subagent  {description}"),
        },
        E::TaskProgress { detail, .. } => format!("subagent  {detail}"),
        E::TaskCompleted { status, .. } => format!("subagent  {status:?}"),
        E::Raw { payload, .. } => format!(
            "unnamed   {}",
            payload.get("type").and_then(|t| t.as_str()).unwrap_or("?")
        ),
    }
}

fn trim(text: &str) -> String {
    let flat = text.replace('\n', " ");
    if flat.chars().count() > 60 {
        format!("{}…", flat.chars().take(60).collect::<String>())
    } else {
        flat
    }
}
