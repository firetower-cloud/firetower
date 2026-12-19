//! The agent's home on a host.
//!
//! Every session gets a tmux session of its own. That's what lets you close the
//! laptop: the agent's parent is the tmux server, not the worker, so restarting
//! the worker — or losing the network — doesn't touch anything that's running.
//!
//! It also means a worker that comes back can find what's still alive by asking
//! tmux, rather than having to have remembered.
//!
//! ## A server per session, not a server per machine
//!
//! Every tmux session used to live on the **default** server, one per user, so
//! every Firetower session on a host shared one. tmux offers no authorisation
//! inside a server — anything that can reach the socket can address anything on
//! it — so a session needed one documented command to read a sibling's entire
//! environment:
//!
//! ```text
//! tmux show-environment -t =firetower-<another-session-id>
//! ```
//!
//! Same user, no exploit, no privilege escalation, and what came back was every
//! variable that session carries: database URLs, API keys, git tokens, agent
//! credentials. `respawn-pane` against a sibling was worse — it ran code inside
//! the victim's own process tree.
//!
//! So each session now starts a server of its own, named by [`socket_name`].
//! A session's agent and the shell beside it share one server deliberately:
//! the Shell tab is opened with the agent's own environment, read back out of
//! tmux, and that read has to keep working.
//!
//! **This does not isolate anything, and must not be described as if it did.**
//! The socket sits in `/tmp/tmux-<uid>`, a directory the shared account owns,
//! so a sibling lists it and names the socket itself:
//!
//! ```text
//! tmux -L firetower-<victim> show-environment -t =firetower-<victim>
//! ```
//!
//! Measured on 3.7c: that returns the victim's environment, and the same
//! access gives `respawn-pane`. A server per session changes which socket the
//! command has to name and nothing else. No arrangement of file modes or
//! socket names can express "this user but not that process", because there is
//! one user — see `docs/host-execution.md`.
//!
//! What it does buy is narrower and worth stating exactly: the environment in
//! a server's `argv` dies with the session instead of sitting in a server that
//! outlives it by weeks (see [`Tmux::start`]), and one session's tmux state is
//! no longer the whole machine's to lose.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use tokio::process::Command;

/// One agent, running or not.
#[derive(Debug, Clone)]
pub struct Tmux {
    name: String,
    /// Which tmux server this session lives on. Never the default one — see
    /// [`socket_name`], and this module's header for what sharing it cost.
    socket: String,
}

/// A `tmux` invocation aimed at one server.
///
/// `-L` names a socket in the per-user socket directory, and goes before the
/// subcommand because tmux reads it as a client option.
///
/// Nothing in the worker talks to the default server any more, with one
/// deliberate exception — [`kill_on_shared_server`], which is how a session
/// started before this change is ended rather than left running where nobody
/// can see it.
///
/// **A fresh server also fixes a test that could not pass on a worker's own
/// machine**, and the mechanism is worth keeping written down. A tmux server
/// inherits the working directory of whichever client started it, and the
/// long-lived default server on a Firetower machine was started by a `tmux
/// new-session` whose directory has since been deleted. `new-session -c <dir>`
/// then does not take — panes start in the server's own stale directory
/// instead — so a test that writes a file into the directory it asked for
/// writes it somewhere unreadable. Measured on tmux 3.7c: the same command
/// lands in `/tmp/…` on a fresh socket and in a deleted
/// `/private/var/folders/…/.tmpXXXXXX` on the shared one. It cost four
/// engineers in this programme an investigation each to prove it was not their
/// change.
fn tmux_on(socket: &str) -> Command {
    let mut command = Command::new("tmux");
    command.args(["-L", socket]);
    command
}

/// What every one of this worker's sockets is called, before the session id.
///
/// Read back the other way by [`ours`], which is how a socket in the directory
/// says which session it belongs to.
const SOCKET_PREFIX: &str = "firetower-";

/// The tmux server one session gets to itself.
///
/// Named after the session so that a human on the host can reach it —
/// `tmux -L firetower-<id> ls` — and so that [`ours`] can read the id back off
/// a socket without asking anything.
///
/// **Both of a session's tmux sessions land here**: the agent
/// (`firetower-<id>`) and the shell beside it (`firetower-<id>-shell`). They
/// have to share a server, because opening the Shell tab copies the agent's
/// environment out of tmux and that is the only place those values live on the
/// machine.
///
/// A session id is minted as `s_<ulid>` and never chosen by anybody, so the
/// substitution below has nothing to do in practice. It is here because the
/// one character that would matter is `/`: a label containing one is a path,
/// and a path is how a socket name escapes its directory and names somebody
/// else's server — which is the whole of what this change prevents.
pub fn socket_name(session_id: &str) -> String {
    let safe: String = session_id
        .chars()
        .map(
            |c| match c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' {
                true => c,
                false => '_',
            },
        )
        .collect();
    format!("{SOCKET_PREFIX}{safe}")
}

/// Where tmux keeps the sockets `-L` names.
///
/// tmux builds this itself as `$TMUX_TMPDIR/tmux-<uid>`, falling back to
/// `/tmp`, and offers no way to ask for it without a server already running.
/// So it is rebuilt here, and `ours_finds_a_live_session` is what says the
/// rebuild still matches: it starts a real server and then looks for it here,
/// so a tmux that puts its sockets somewhere else turns that test red rather
/// than quietly making every answer empty.
fn socket_dir() -> PathBuf {
    let base = match std::env::var("TMUX_TMPDIR") {
        Ok(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from("/tmp"),
    };
    // SAFETY: `getuid` takes nothing, touches no memory of ours and cannot
    // fail. It is the only way to ask, and tmux asks the same way.
    base.join(format!("tmux-{}", unsafe { libc::getuid() }))
}

/// The socket file behind one `-L` name.
fn socket_path(socket: &str) -> PathBuf {
    socket_dir().join(socket)
}

impl Tmux {
    /// Named after the session, so `tmux ls` on a host is readable by a human
    /// wondering what Firetower has running.
    ///
    /// What runs in here is the supervisor holding an agent's pipes, not a
    /// terminal anybody attaches to. tmux is here for what it was always here
    /// for — being the parent that outlives a worker — and no longer for being
    /// a screen.
    ///
    /// **This name is a strict prefix of [`Pty::tmux_name`]'s**, which is
    /// `firetower-<id>-shell` for the same session, and tmux matches a `-t`
    /// target loosely: exact, then fnmatch, then prefix. So every question
    /// asked about an agent by name was answered by the shell beside it the
    /// moment somebody opened one. See `Tmux::target` for what that cost and
    /// for the one character that turns it off.
    ///
    /// [`Pty::tmux_name`]: ft_proto::Pty::tmux_name
    pub fn for_session(session_id: &str) -> Self {
        Self {
            name: format!("{SOCKET_PREFIX}{session_id}"),
            socket: socket_name(session_id),
        }
    }

    /// The terminal a session opens alongside its agent, on that session's own
    /// server.
    ///
    /// The session id is taken rather than the finished name because the
    /// socket is built from it too, and a shell that landed on a server of its
    /// own could not be given the environment it exists to carry — see
    /// [`socket_name`].
    pub fn pty(session_id: &str, pty: ft_proto::Pty) -> Self {
        Self {
            name: pty.tmux_name(session_id),
            socket: socket_name(session_id),
        }
    }

    /// This session's server.
    fn tmux(&self) -> Command {
        tmux_on(&self.socket)
    }

    /// The arguments that attach a pty to this session.
    ///
    /// Here rather than in `attach`, because the socket is half of a tmux
    /// address and a caller holding only the name would attach to the default
    /// server — which is where nothing is. The program is always `tmux`.
    pub fn attach_args(&self) -> Vec<String> {
        vec![
            "-L".into(),
            self.socket.clone(),
            "attach-session".into(),
            "-t".into(),
            self.target(),
        ]
    }

    /// This session and no other, as tmux takes a target.
    ///
    /// `-t NAME` does not mean the session called `NAME`. tmux tries an exact
    /// match, then fnmatch, then a **prefix**, and takes the first thing that
    /// answers — so with `firetower-<id>-shell` alive, every one of these
    /// commands aimed at `firetower-<id>` hit the shell instead:
    ///
    /// - `has-session` answered true for an agent that had exited, so a
    ///   watcher's EOF was read as "only the watching stopped" and the control
    ///   plane was never told the agent had gone. The session sat in the inbox
    ///   looking alive until somebody typed at it.
    /// - `kill-session` on a session's agent killed that session's shell.
    /// - `show-environment` read the shell back to a shell that was being
    ///   opened to copy the *agent's* environment.
    ///
    /// A leading `=` asks for the name itself and nothing else. Verified on
    /// tmux 3.7c, where `-t =firetower-x` refuses while `-t firetower-x`
    /// cheerfully finds `firetower-x-shell`.
    fn target(&self) -> String {
        format!("={}", self.name)
    }

    /// The same session, where tmux wants a pane rather than a session.
    ///
    /// `capture-pane` and `set-option` take `session:window.pane`, and `=NAME`
    /// read as a pane target is not a session at all — tmux answers `can't
    /// find pane: =NAME` and the call fails against a session that is right
    /// there. The trailing colon is what makes it the session's current pane,
    /// and the `=` then applies to the session half, where it belongs.
    fn pane_target(&self) -> String {
        format!("={}:", self.name)
    }

    /// The environment the session was started with.
    ///
    /// Asked of tmux rather than remembered, because it is the one place these
    /// values already are: they were handed over with `-e` when the agent
    /// started, and a worker deliberately writes them nowhere. Lines that are
    /// not `KEY=value` — tmux prints `-KEY` for one it was told to unset — are
    /// skipped.
    pub async fn environment(&self) -> Result<Vec<(String, String)>> {
        let output = self
            .tmux()
            .args(["show-environment", "-t", &self.target()])
            .output()
            .await
            .context("reading the session environment")?;

        if !output.status.success() {
            bail!(
                "reading the environment of {}: {}",
                self.name,
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }

        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| line.split_once('='))
            .filter(|(name, _)| !name.starts_with('-'))
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect())
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Start the agent, detached, in the worktree.
    ///
    /// Environment goes through `-e`, which sets it per session. Setting it on
    /// our own process instead does not work: tmux takes a new session's
    /// environment from the *server*, so whatever the first client happened to
    /// export would be frozen in and a rotated token would never reach a new
    /// session.
    ///
    /// **The cost is that these values pass through `argv`, and the window is
    /// the life of the session rather than the length of this call.** Both
    /// halves of that sentence were wrong here before, and both were measured
    /// on tmux 3.7c before being written down again:
    ///
    /// - *Not Linux-only.* macOS does not hand another process's **environment**
    ///   to a non-root reader — `KERN_PROCARGS2` withholds it, which is the
    ///   hole `strays` works around — but it hands over `argv` quite happily.
    ///   `ps -ww -o args=` prints every `-e` above to any process running as
    ///   the same user, on every platform the worker supports.
    /// - *Not transient.* A tmux server is forked from the client that starts
    ///   it and keeps that client's `argv` for as long as it lives. So the
    ///   **first** launch on a socket pins its environment in the server's
    ///   `argv`; a later launch on a server that is already up is the only
    ///   case that is over when the call is. Observed on a worker's own
    ///   machine: the default server had been up 33 days carrying a live
    ///   `CLAUDE_CODE_OAUTH_TOKEN` and `GH_TOKEN` from the first session ever
    ///   started on it — a session that had long since ended.
    ///
    /// A server per session does not change this, and is not meant to: every
    /// launch is now the first on its socket, so every session's environment
    /// sits in its own server's `argv` for that session's life. What it does
    /// change is that the exposure ends with the session, instead of outliving
    /// it by weeks on a shared server.
    ///
    /// Closing it means putting a small wrapper between tmux and the agent to
    /// hand the environment over a socket — the same trick used for git
    /// credentials. That is its own piece of work, and the unit of isolation
    /// on a host is the machine either way: see `docs/host-execution.md`.
    pub async fn start(&self, cwd: &Path, command: &str, env: &[(String, String)]) -> Result<()> {
        if self.exists().await {
            bail!("{} is already running", self.name);
        }

        let mut args: Vec<String> = ["new-session", "-d", "-s"]
            .iter()
            .map(|a| a.to_string())
            .collect();
        args.push(self.name.clone());
        args.push("-c".into());
        args.push(cwd.to_str().unwrap_or(".").to_string());

        for (key, value) in env {
            args.push("-e".into());
            args.push(format!("{key}={value}"));
        }

        // And again, in front of the command itself.
        //
        // `-e` is not enough on its own: **tmux does not give the first pane
        // the `PATH` it was handed here.** Every other variable arrives — this
        // was found with one that did and one that didn't, on tmux 3.3a — but
        // `PATH` is taken from the server's own environment instead, so the
        // pane gets whatever started the tmux server and never ours.
        //
        // That matters because the agents are on the volume now rather than in
        // the image, and the only thing that says where they are *is* `PATH`.
        // Without this the agent is not on it, and the session fails at
        // `starting codex: No such file or directory` — which reads as a
        // missing install rather than a dropped variable.
        //
        // `-e` stays as well: it is what a window opened later inherits, and
        // somebody attaching to poke around should find the same agent the
        // session ran.
        //
        // The cgroup join goes first of all, ahead of the environment and the
        // command, because it has to happen while this pane is still a shell
        // and before it becomes the agent. Every call into here starts a pane
        // in a workspace's directory, which is the one thing that says which
        // workspace it belongs to — see `cgroup::join_command` for why the
        // pane has to move itself rather than be moved.
        args.push(format!(
            "{} {} {}",
            crate::cgroup::join_command(cwd),
            env_prefix(env),
            command
        ));

        // Before tmux is asked, because what tmux says when this is too big is
        // `command too long` — four words that name neither the session, nor
        // the environment, nor the variable that did it. This says all three.
        if let Some(why) = too_long(&args, env) {
            bail!("{} cannot be started: {why}", self.name);
        }

        let output = self
            .tmux()
            .args(&args)
            .output()
            .await
            .context("starting tmux")?;
        if !output.status.success() {
            bail!(
                "tmux couldn't start {}: {}",
                self.name,
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }

        // No status bar. It's tmux telling you about tmux, and here the frame
        // around the terminal already says which session you're looking at.
        let _ = self
            .tmux()
            .args(["set-option", "-t", &self.pane_target(), "status", "off"])
            .output()
            .await;

        Ok(())
    }

    pub async fn exists(&self) -> bool {
        self.tmux()
            .args(["has-session", "-t", &self.target()])
            .output()
            .await
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    /// Check existence without treating a failed tmux probe as proof of
    /// absence. Watcher EOF may indicate an agent exit, but only a known
    /// `has-session` miss is enough evidence to close its conversation.
    pub(crate) async fn checked_exists(&self) -> Result<bool> {
        let output = self
            .tmux()
            .args(["has-session", "-t", &self.target()])
            .output()
            .await
            .context("checking the tmux session")?;

        checked_exists_output(
            &self.name,
            output.status.success(),
            output.status.code(),
            &String::from_utf8_lossy(&output.stderr),
        )
    }

    /// Everything on screen and above it.
    ///
    /// Sent when you open a session, so a long-running agent shows its history
    /// rather than whatever it happens to print next.
    pub async fn scrollback(&self) -> Result<String> {
        let output = self
            .tmux()
            .args([
                "capture-pane",
                "-p",
                "-e",
                "-S",
                "-",
                "-t",
                &self.pane_target(),
            ])
            .output()
            .await
            .context("capturing the pane")?;

        if !output.status.success() {
            bail!(
                "capturing {}: {}",
                self.name,
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    /// Tear it down. Absent is success — the desired state is "not running".
    pub async fn kill(&self) -> Result<()> {
        if !self.exists().await {
            return Ok(());
        }
        let output = self
            .tmux()
            .args(["kill-session", "-t", &self.target()])
            .output()
            .await
            .context("killing the tmux session")?;

        if !output.status.success() {
            bail!(
                "killing {}: {}",
                self.name,
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(())
    }

    /// Which sessions are ours, for a worker picking up where it left off.
    ///
    /// **This stopped being a question for one server.** It used to be
    /// `list-sessions` on the default socket, filtered by name — one server
    /// that knew about everything. With a server per session there is no such
    /// server to ask, and the question moved to the socket directory: a socket
    /// called `firetower-<id>` *is* the statement that `<id>` has a server, so
    /// the name carries the answer and tmux is asked only whether that server
    /// is still alive.
    ///
    /// Two things fall out of the move, both improvements. A socket file
    /// outlives the server that made it — tmux does not unlink it on exit, so
    /// the directory is full of dead ones — which is why each is probed rather
    /// than counted. And the shell beside an agent no longer appears: it
    /// shares its session's socket, so it is the same answer rather than a
    /// second one called `<id>-shell`.
    pub async fn ours() -> Result<Vec<String>> {
        let dir = socket_dir();
        let mut reading = match tokio::fs::read_dir(&dir).await {
            Ok(reading) => reading,
            // tmux has never run as this user. No sessions, not a failure.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e).with_context(|| format!("listing {}", dir.display())),
        };

        let mut found = Vec::new();
        while let Some(entry) = reading
            .next_entry()
            .await
            .with_context(|| format!("reading {}", dir.display()))?
        {
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(id) = name.strip_prefix(SOCKET_PREFIX) else {
                continue;
            };
            if answers(&name).await {
                found.push(id.to_string());
            }
        }

        // The directory hands them over in whatever order it likes, and a
        // caller comparing two answers wants the same one twice.
        found.sort();
        Ok(found)
    }
}

/// Whether a socket has a server behind it that still has something on it.
///
/// A dead socket is the ordinary case rather than the exception, so this is
/// not an error: tmux leaves the file behind when the server exits, and on a
/// worker that has run for a while most of what is in the directory is that.
async fn answers(socket: &str) -> bool {
    tmux_on(socket)
        .args(["list-sessions", "-F", "#{session_name}"])
        .output()
        .await
        .is_ok_and(|out| out.status.success() && !out.stdout.is_empty())
}

/// End a session's tmux server, and take its socket with it.
///
/// **A server per session is a server to reap per session.** Killing both of a
/// session's tmux sessions already brings the server down — tmux exits when it
/// has nothing left — but only if both were found and both went. This says it
/// outright, so a kill that failed, or a window somebody opened by hand inside
/// the shell, cannot leave a process behind holding a worktree that is about
/// to be deleted.
///
/// Absent is success, in both of the ways tmux words it: `kill-server` against
/// a socket that was never made says it cannot connect, and against one whose
/// server has gone says there is no server running. Neither is a problem, and
/// a teardown that returned an error for either would be reporting the state
/// it was asked to produce.
///
/// The socket file is unlinked afterwards because tmux does not — measured on
/// 3.7c, where the file survives both `kill-session` of the last session and
/// an explicit `kill-server`. Left alone it is one dead entry per session, for
/// as long as the machine keeps `/tmp`.
pub async fn reap(session_id: &str) -> Result<()> {
    let socket = socket_name(session_id);
    let output = tmux_on(&socket)
        .arg("kill-server")
        .output()
        .await
        .context("killing the tmux server")?;

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    let already_gone = stderr.starts_with("no server running on ")
        || stderr.starts_with("error connecting to ")
        || stderr.contains("No such file or directory");
    if !output.status.success() && !already_gone {
        bail!("killing the tmux server for {session_id}: {stderr}");
    }

    if let Err(e) = tokio::fs::remove_file(socket_path(&socket)).await {
        if e.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!(session = %session_id, "removing the tmux socket: {e:#}");
        }
    }
    Ok(())
}

/// End what a session left on the **shared** server, from before each got one
/// of its own.
///
/// A worker that updates across this change cannot see those sessions any
/// more: it looks on `firetower-<id>` and they are on the default socket. They
/// are not carried over, and that is a decision rather than an oversight —
/// adopting them would mean keeping the shared server addressable, which is
/// the thing being removed.
///
/// So they are ended instead of left running where nothing can reach them. The
/// alternative is worse than losing a run: a relaunch would start a second
/// agent in a worktree the first one is still writing to, and a teardown would
/// delete the directory out from under it.
///
/// Exact targets, and only this session's two names — it can reach nothing
/// else on that server, and it reads nothing at all. Remove this once no
/// worker in the fleet predates the change.
pub async fn kill_on_shared_server(session_id: &str) {
    for name in [
        format!("{SOCKET_PREFIX}{session_id}"),
        ft_proto::Pty::Shell.tmux_name(session_id),
    ] {
        let killed = Command::new("tmux")
            .args(["kill-session", "-t", &format!("={name}")])
            .output()
            .await;
        if killed.is_ok_and(|out| out.status.success()) {
            tracing::warn!(
                session = %session_id,
                "ended {name}, which was running on the shared tmux server from before this \
                 worker was updated"
            );
        }
    }
}

/// What one tmux command line holds, in bytes.
///
/// A tmux client packs the whole of `argv` into a single message to its
/// server, and that message is capped: `MAX_IMSGSIZE` (16384) less the header
/// (16) less the argument count (4). Measured against tmux 3.3a, which takes
/// 16364 bytes of packed arguments and refuses 16365 with `command too long`.
///
/// Nothing here can raise it. What a session can do is stay under it, which is
/// why the one value with no ceiling — a profile's system prompt — travels as
/// a file now rather than as a variable. See `agentd::persona_path`.
const COMMAND_LIMIT: usize = 16_364;

/// Why this launch will not fit, if it will not.
///
/// The environment is counted twice on purpose: it is in `argv` twice, once
/// as `-e` arguments and once inlined in front of the command, and somebody
/// reading "9 kB of environment, 16 kB of room" would otherwise be right to
/// think there was space. Naming the largest variable is the whole point —
/// it is almost always one value rather than a hundred small ones.
fn too_long(args: &[String], env: &[(String, String)]) -> Option<String> {
    // A packed argument is its bytes and a terminator, which is what tmux
    // measures.
    let packed: usize = args.iter().map(|arg| arg.len() + 1).sum();
    if packed <= COMMAND_LIMIT {
        return None;
    }

    let biggest = env
        .iter()
        .max_by_key(|(key, value)| key.len() + value.len())
        .map(|(key, value)| {
            format!(
                ", the largest being {key} at {}",
                size(key.len() + value.len() + 1)
            )
        });

    Some(format!(
        "its environment does not fit in a tmux command line. tmux takes {} and this launch is \
         {}, because a session's environment travels in it twice — {} of variables{}. Shorten \
         what this session carries: a profile's instructions, or a repository variable holding a \
         key or a file.",
        size(COMMAND_LIMIT),
        size(packed),
        size(env.iter().map(|(k, v)| k.len() + v.len() + 1).sum()),
        biggest.unwrap_or_default(),
    ))
}

/// Bytes, as somebody reading an error wants them.
fn size(bytes: usize) -> String {
    match bytes < 1024 {
        true => format!("{bytes} B"),
        false => format!("{:.1} kB", bytes as f64 / 1024.0),
    }
}

/// `env 'K=V' 'K=V'` — the environment, set by the shell tmux runs the command
/// with rather than by tmux itself.
///
/// Quoted the same way `structured::tmux_command` quotes its arguments, because
/// this is prepended to exactly that string and goes to the same shell. A value
/// holding a quote is a token, not an attack, but it would break the command
/// just as effectively.
fn env_prefix(env: &[(String, String)]) -> String {
    let mut out = String::from("env");
    for (key, value) in env {
        out.push(' ');
        out.push_str(&quote(&format!("{key}={value}")));
    }
    out
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn checked_exists_output(
    name: &str,
    success: bool,
    exit_code: Option<i32>,
    stderr: &str,
) -> Result<bool> {
    if success {
        return Ok(true);
    }

    let stderr = stderr.trim();
    if exit_code == Some(1)
        && (said_absent(name, stderr) || stderr.starts_with("no server running on "))
    {
        return Ok(false);
    }

    anyhow::bail!(
        "checking {}: {}",
        name,
        if stderr.is_empty() {
            "tmux has-session failed without a diagnostic"
        } else {
            stderr
        }
    )
}

/// Whether tmux said this session is not there, rather than refusing to say.
///
/// The distinction is the whole reason [`Tmux::checked_exists`] exists: a
/// known miss closes a conversation, and anything else must not. So the
/// wording matters, and there is more than one of it. Asking loosely —
/// `-t NAME` — gets `can't find session: NAME`; asking exactly, which is the
/// only way to ask about a session whose name is a prefix of another's, gets
/// that same sentence on tmux 3.7c with the `=` trimmed back off, and
/// `NAME not found` on builds that word it the other way.
///
/// All four are read, because a worker is not upgraded in step with the tmux
/// on its host. One unrecognised wording turns "the agent is gone" into "the
/// probe could not be read", and an unreadable probe is exactly what stops a
/// dead agent from ever being reported dead.
fn said_absent(name: &str, stderr: &str) -> bool {
    [
        format!("can't find session: {name}"),
        format!("can't find session: ={name}"),
        format!("{name} not found"),
        format!("={name} not found"),
    ]
    .iter()
    .any(|wording| stderr == wording)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// Unique per test, so a failure never leaves a name that breaks the next
    /// run — and so a server of this test's own comes with it.
    ///
    /// There is no `on_socket` any more, and that is the change: a session id
    /// is what names a socket now, so a test that invents an id gets a fresh
    /// server for free, the same way every session does. See [`socket_name`].
    fn unique(tag: &str) -> Tmux {
        Tmux::for_session(&unique_id(tag))
    }

    /// The session id behind it, for a test that needs both an agent's name
    /// and the name of the shell that sits beside it.
    ///
    /// Per process as well as per test, so two `cargo test` runs on one
    /// machine cannot meet on a socket.
    fn unique_id(tag: &str) -> String {
        format!("test-{tag}-{}", std::process::id())
    }

    /// Everything the test started, server included — named by the same tag
    /// its session was, so `unique("x")` and `reaped("x")` are a pair.
    ///
    /// Tests are where a leaked tmux server would otherwise pile up fastest —
    /// one per test per run — and the socket directory on the machine this was
    /// written on already held 797 entries from before each test had one.
    async fn reaped(tag: &str) {
        reap(&unique_id(tag))
            .await
            .expect("the server goes with the test that started it");
    }

    /// An ordinary session is nowhere near the ceiling, and must not be told
    /// it is.
    #[test]
    fn an_ordinary_launch_fits() {
        let env = vec![
            ("PATH".to_string(), "/usr/bin:/bin".repeat(10)),
            (
                "CLAUDE_CODE_OAUTH_TOKEN".to_string(),
                "sk-ant-oat".repeat(8),
            ),
            (
                "FIRETOWER_SESSION".to_string(),
                "s_01m6pbz9p4bn16xpj8".into(),
            ),
        ];
        let args = vec![
            "new-session".to_string(),
            "-d".into(),
            "-s".into(),
            "firetower-s_01m6pbz9p4bn16xpj8".into(),
        ];
        assert!(too_long(&args, &env).is_none());
    }

    /// And when it does not fit, the sentence has to be the one that saves the
    /// next hour: which variable, and how big.
    #[test]
    fn an_oversized_environment_names_what_filled_it() {
        let persona = "You are the Orchestrator. ".repeat(400);
        let env = vec![
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
            ("FIRETOWER_PERSONA".to_string(), persona),
        ];
        // What `start` builds: the variables as `-e` arguments, then the same
        // variables again inlined in front of the command.
        let mut args = vec!["new-session".to_string()];
        for (key, value) in &env {
            args.push("-e".into());
            args.push(format!("{key}={value}"));
        }
        args.push(env_prefix(&env));

        let why = too_long(&args, &env).expect("this does not fit");
        assert!(why.contains("FIRETOWER_PERSONA"), "{why}");
        assert!(why.contains("twice"), "{why}");
    }

    /// Exactly at the ceiling still goes — the limit tmux enforces is the one
    /// measured against it, not one rounded down for comfort.
    #[test]
    fn the_last_byte_that_fits_is_allowed() {
        let args = vec!["x".repeat(COMMAND_LIMIT - 1)];
        assert!(too_long(&args, &[]).is_none());
        let args = vec!["x".repeat(COMMAND_LIMIT)];
        assert!(too_long(&args, &[]).is_some());
    }

    #[test]
    fn checked_presence_only_treats_known_tmux_misses_as_absent() {
        assert!(checked_exists_output("firetower-s_test", true, Some(0), "").unwrap());
        assert!(!checked_exists_output(
            "firetower-s_test",
            false,
            Some(1),
            "can't find session: firetower-s_test\n"
        )
        .unwrap());
        assert!(!checked_exists_output(
            "firetower-s_test",
            false,
            Some(1),
            "no server running on /tmp/tmux-501/default\n"
        )
        .unwrap());
        assert!(checked_exists_output(
            "firetower-s_test",
            false,
            Some(1),
            "failed to connect to server: resource temporarily unavailable\n"
        )
        .is_err());
        assert!(checked_exists_output("firetower-s_test", false, Some(1), "").is_err());
        assert!(checked_exists_output(
            "firetower-s_test",
            false,
            Some(2),
            "can't find session: firetower-s_test"
        )
        .is_err());
        assert!(checked_exists_output(
            "firetower-s_test",
            false,
            None,
            "can't find session: firetower-s_test"
        )
        .is_err());
    }

    /// Asking exactly changes the sentence, and the sentence is parsed.
    ///
    /// `has-session` is asked with `-t =NAME` now, because that is the only
    /// form that will not answer about the shell beside the agent. tmux 3.7c
    /// replies to a miss with the familiar `can't find session:` and trims the
    /// `=` back off; other builds keep the `=` or word it `NAME not found`.
    /// Every one of those means absent, and reading one of them as "the probe
    /// failed" is what would stop a dead agent from ever being reported dead —
    /// the fault this whole path exists to report.
    #[test]
    fn an_exact_probe_is_still_read_as_absent_whichever_way_tmux_words_it() {
        for wording in [
            "can't find session: firetower-s_test",
            "can't find session: =firetower-s_test",
            "firetower-s_test not found",
            "=firetower-s_test not found",
        ] {
            assert!(
                !checked_exists_output("firetower-s_test", false, Some(1), wording).unwrap(),
                "{wording:?} says the session is not there"
            );
        }

        // And a sentence about another session is still not an answer about
        // this one.
        assert!(checked_exists_output(
            "firetower-s_test",
            false,
            Some(1),
            "can't find session: firetower-s_other"
        )
        .is_err());
    }

    /// The shell beside an agent must not answer for the agent.
    ///
    /// `Tmux::for_session` is `firetower-<id>` and `Pty::tmux_name` is
    /// `firetower-<id>-shell`, so an agent's name is a strict prefix of its
    /// own shell's, and tmux will take a prefix match when nothing matches
    /// exactly. With a shell open, `has-session` therefore said yes about an
    /// agent that had exited — which is how the control plane was told the
    /// watching had stopped rather than that the agent had gone, and how a
    /// session sat in the inbox looking alive until somebody typed at it. The
    /// same slip pointed `kill-session` at the person's shell.
    #[tokio::test]
    async fn a_sessions_shell_is_not_its_agent() {
        let dir = TempDir::new().unwrap();
        let id = unique_id("prefix");
        // One server for both, which is no longer something the test arranges:
        // a session's shell shares its session's socket by construction. The
        // trap is two sessions on one server, so putting them on two would
        // test nothing.
        let agent = Tmux::for_session(&id);
        let shell = Tmux::pty(&id, ft_proto::Pty::Shell);
        assert_eq!(
            agent.socket, shell.socket,
            "the trap this is about needs both of them on one server"
        );
        assert!(
            shell.name().starts_with(agent.name()),
            "the trap this is about is that one name is a prefix of the other"
        );

        // Only the shell, which is the state a session is in whenever somebody
        // has opened a terminal and the agent has since gone.
        shell.start(dir.path(), "sleep 30", &[]).await.unwrap();

        let loosely_there = agent.exists().await;
        let checked = agent.checked_exists().await;
        // Tearing down an agent that is not there has to be a no-op, not a
        // kill of the shell standing next to it.
        let killing = agent.kill().await;
        let shell_survived = shell.exists().await;
        reaped("prefix").await;

        assert!(!loosely_there, "the shell is not the agent");
        assert!(
            !checked.expect("tmux answered, so this is not an unreadable probe"),
            "the shell is not the agent"
        );
        assert!(killing.is_ok(), "{killing:?}");
        assert!(
            shell_survived,
            "killing a session's agent must not take that session's shell with it"
        );
    }

    /// The one tmux drops.
    ///
    /// `-e PATH=…` sets the session environment and the first pane never sees
    /// it — tmux uses the server's own `PATH` instead. Everything else passes,
    /// which is what made this hard to see: the agent's `CODEX_HOME` arrived
    /// and the agent itself could not be found.
    #[tokio::test]
    async fn the_first_pane_gets_the_path_it_was_given() {
        let dir = TempDir::new().unwrap();
        let tmux = unique("path");
        let marker = dir.path().join("seen");

        // A directory holding one program, which is only findable through the
        // PATH we pass — exactly the shape of an agent on the volume.
        let bin = dir.path().join("bin");
        tokio::fs::create_dir_all(&bin).await.unwrap();
        let program = bin.join("firetower-test-agent");
        tokio::fs::write(
            &program,
            format!("#!/bin/sh\necho found > {}\n", marker.display()),
        )
        .await
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
                .await
                .unwrap();
        }

        let path = format!(
            "{}:{}",
            std::env::var("PATH").unwrap_or_default(),
            bin.display()
        );
        tmux.start(
            dir.path(),
            "firetower-test-agent",
            &[("PATH".to_string(), path)],
        )
        .await
        .unwrap();

        for _ in 0..50 {
            if marker.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        reaped("path").await;

        assert!(
            marker.exists(),
            "the pane could not run a program that was on the PATH it was given"
        );
    }

    #[tokio::test]
    async fn an_agent_outlives_the_command_that_started_it() {
        let dir = TempDir::new().unwrap();
        let tmux = unique("detach");

        tmux.start(dir.path(), "sleep 30", &[]).await.unwrap();
        assert!(
            tmux.exists().await,
            "the session should be running detached"
        );

        tmux.kill().await.unwrap();
        assert!(!tmux.exists().await);
        reaped("detach").await;
    }

    #[tokio::test]
    async fn killing_something_already_gone_is_fine() {
        // Tearing down twice happens whenever a retry meets a success.
        unique("absent").kill().await.unwrap();
    }

    /// How long to wait for a pane to write a file, and in what steps.
    ///
    /// Four seconds. Named rather than inlined because the number is in the
    /// failure message: "nothing after 4s" and "nothing after 40ms" are
    /// different findings, and the old assertion said neither.
    const WAIT_STEP: std::time::Duration = std::time::Duration::from_millis(100);
    const WAIT_STEPS: u32 = 40;

    /// What tells apart the ways this can fail, gathered at the moment it
    /// does.
    ///
    /// `assert_eq!` on its own reads `left: ""`, which is identical whether
    /// the pane never started, the shell did not understand the command, or
    /// the write simply had not landed inside the window. Those are three
    /// different hours of investigation and tmux has already said which it
    /// was — this asks.
    ///
    /// **The working directory is in here because it is the one that
    /// actually bit.** A pane that starts somewhere other than the directory
    /// it was given writes the file perfectly, somewhere nobody is looking,
    /// and every other signal reads as healthy: the session is alive, the
    /// pane is clean, the command ran. See [`tmux_on`].
    async fn why_nothing_arrived(tmux: &Tmux, expected_at: &Path, waited: u32) -> String {
        let file = match tokio::fs::metadata(expected_at).await {
            Ok(meta) => format!("{} bytes", meta.len()),
            Err(e) => format!("not there ({})", e.kind()),
        };
        let pane_cwd = tmux
            .tmux()
            .args([
                "display-message",
                "-p",
                "-t",
                &tmux.pane_target(),
                "#{pane_current_path}",
            ])
            .output()
            .await
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .unwrap_or_else(|| "<tmux would not say>".into());
        let printed = tmux
            .scrollback()
            .await
            .map(|seen| seen.trim().to_string())
            .unwrap_or_else(|e| format!("<could not capture: {e:#}>"));

        format!(
            "waited {waited:?} ({}ms) and the file never had anything in it.\n  \
             the session is {}\n  \
             {} is {file}\n  \
             the pane is in {pane_cwd:?} — it was asked for {:?}\n  \
             the pane printed {printed:?}",
            waited as u128 * WAIT_STEP.as_millis(),
            match tmux.exists().await {
                true => "still running",
                false => "gone",
            },
            expected_at.display(),
            expected_at.parent().unwrap_or(expected_at),
        )
    }

    #[tokio::test]
    async fn the_environment_reaches_the_agent() {
        let dir = TempDir::new().unwrap();
        let tmux = unique("env");
        let expected_at = dir.path().join("seen.txt");

        // The command writes the variable out, proving it arrived.
        tmux.start(
            dir.path(),
            "printenv FIRETOWER_TEST_SECRET > seen.txt; sleep 5",
            &[("FIRETOWER_TEST_SECRET".into(), "s3cret-value".into())],
        )
        .await
        .unwrap();

        // Wait for content, not for the file: the redirect creates it before
        // the command writes, so existence alone is a race the test loses.
        let mut seen = String::new();
        let mut waited = 0;
        for step in 0..WAIT_STEPS {
            waited = step;
            seen = tokio::fs::read_to_string(&expected_at)
                .await
                .unwrap_or_default();
            if !seen.trim().is_empty() {
                break;
            }
            tokio::time::sleep(WAIT_STEP).await;
        }

        // Asked while the session is still up, because every one of these
        // answers disappears with it.
        let why = match seen.trim() == "s3cret-value" {
            true => String::new(),
            false => why_nothing_arrived(&tmux, &expected_at, waited).await,
        };
        tmux.kill().await.unwrap();
        reaped("env").await;

        assert_eq!(
            seen.trim(),
            "s3cret-value",
            "the agent did not see FIRETOWER_TEST_SECRET. {why}"
        );
    }

    #[tokio::test]
    async fn scrollback_returns_what_the_agent_printed() {
        let dir = TempDir::new().unwrap();
        let tmux = unique("scroll");

        tmux.start(dir.path(), "echo hello-from-the-agent; sleep 10", &[])
            .await
            .unwrap();

        let mut seen = String::new();
        for _ in 0..40 {
            seen = tmux.scrollback().await.unwrap_or_default();
            if seen.contains("hello-from-the-agent") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        tmux.kill().await.unwrap();
        reaped("scroll").await;

        assert!(seen.contains("hello-from-the-agent"), "{seen:?}");
    }

    /// A worker picking up where it left off finds a live session, and does
    /// not find one that has ended.
    ///
    /// Both halves, because this is a question about a **directory** now
    /// rather than about a server, and the directory keeps the socket of a
    /// server that has gone. An answer built from the names alone would list
    /// every session the machine has ever run; one that probes lists the ones
    /// still up. The ended session is the bait that tells those apart.
    ///
    /// It is also what says [`socket_dir`] still points where tmux puts its
    /// sockets: the live session was started by tmux itself, and if this
    /// looked anywhere else it would be reported missing.
    #[tokio::test]
    async fn ours_finds_a_live_session() {
        let dir = TempDir::new().unwrap();
        let living = unique_id("adopt-live");
        let ended = unique_id("adopt-ended");

        Tmux::for_session(&living)
            .start(dir.path(), "sleep 30", &[])
            .await
            .unwrap();
        Tmux::for_session(&ended)
            .start(dir.path(), "sleep 30", &[])
            .await
            .unwrap();
        reap(&ended).await.unwrap();

        let found = Tmux::ours().await.unwrap();
        reaped("adopt-live").await;

        assert!(
            found.contains(&living),
            "a worker asks what it left running and this is running: {found:?}"
        );
        assert!(
            !found.contains(&ended),
            "and this one ended, so its socket is not an answer: {found:?}"
        );
    }

    /// **Sessions on one machine are not isolated from each other.** This
    /// records that, rather than claiming to have fixed it.
    ///
    /// The version of this test that shipped in the first draft of this
    /// change drove the thief through `thief.tmux()`, which pastes the
    /// *thief's* `-L`. So it asked the thief's own server about a session
    /// that was never on it, and passed for a reason unrelated to the
    /// attack. It survived a mutation check for the same reason: it
    /// faithfully tested the wrong thing. A green test asserting a security
    /// property nobody has is worse than no test.
    ///
    /// The real read names the victim's socket. `/tmp/tmux-<uid>` belongs to
    /// the shared account and every session runs as that account, so a
    /// sibling lists the directory and asks the victim's own server. A
    /// server per session changes which socket has to be named and nothing
    /// else.
    ///
    /// Asserted in the positive deliberately: if someone ever does close
    /// this, the test goes red, and that is news worth being told.
    #[tokio::test]
    async fn a_sibling_reads_the_victims_environment_by_naming_its_socket() {
        let dir = TempDir::new().unwrap();
        let victim_id = unique_id("victim");
        let victim = Tmux::for_session(&victim_id);

        victim
            .start(
                dir.path(),
                "sleep 30",
                &[("FIRETOWER_TEST_SECRET".into(), "s3cret-value".into())],
            )
            .await
            .unwrap();

        // The sibling finds the socket the same way anything else would.
        let listable = std::fs::read_dir(socket_dir())
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy() == socket_name(&victim_id));

        // -L is the victim's, not the caller's. That is the whole attack.
        let stolen = Command::new("tmux")
            .args([
                "-L",
                &socket_name(&victim_id),
                "show-environment",
                "-t",
                &victim.target(),
            ])
            .output()
            .await
            .unwrap();

        reaped("victim").await;

        assert!(
            listable,
            "the socket directory is the shared account's, so the name is there to be found"
        );
        let said = String::from_utf8_lossy(&stolen.stdout);
        assert!(
            stolen.status.success() && said.contains("s3cret-value"),
            "a per-session socket is not a boundary; if this failed, something changed: {said}"
        );
    }

    /// The Shell tab, which is the one thing a server per session could have
    /// quietly broken.
    ///
    /// Opening a shell copies the agent's environment out of the agent's own
    /// tmux session, because that is the only place those values live on the
    /// machine. Put the shell on a server of its own and the copy returns
    /// nothing — no error, no crash, just a terminal with no credentials in it
    /// and a person wondering why `git push` stopped working.
    #[tokio::test]
    async fn a_sessions_shell_still_reads_its_agents_environment() {
        let dir = TempDir::new().unwrap();
        let id = unique_id("shell-env");
        let agent = Tmux::for_session(&id);
        let shell = Tmux::pty(&id, ft_proto::Pty::Shell);

        agent
            .start(
                dir.path(),
                "sleep 30",
                &[("FIRETOWER_TEST_SECRET".into(), "s3cret-value".into())],
            )
            .await
            .unwrap();

        // Exactly what `Worker::open_terminal` does.
        let copied = agent.environment().await;
        reaped("shell-env").await;

        let copied = copied.expect("the shell is opened with whatever this returns");
        assert!(
            copied
                .iter()
                .any(|(key, value)| key == "FIRETOWER_TEST_SECRET" && value == "s3cret-value"),
            "a shell opened beside this agent would carry none of its environment: {copied:?}"
        );
        assert_eq!(
            agent.socket, shell.socket,
            "which it can only do while the two share a server"
        );
    }

    /// Nothing is left running, and nothing is left in the socket directory.
    #[tokio::test]
    async fn ending_a_session_leaves_no_tmux_server_behind() {
        let dir = TempDir::new().unwrap();
        let id = unique_id("reap");
        let agent = Tmux::for_session(&id);
        let shell = Tmux::pty(&id, ft_proto::Pty::Shell);

        agent.start(dir.path(), "sleep 30", &[]).await.unwrap();
        shell.start(dir.path(), "sleep 30", &[]).await.unwrap();
        let socket = socket_path(&socket_name(&id));
        assert!(socket.exists(), "the bait: this session has a server");

        reap(&id).await.unwrap();

        assert!(!agent.exists().await, "the agent is gone");
        assert!(!shell.exists().await, "and so is the shell beside it");
        assert!(
            !socket.exists(),
            "tmux does not unlink its own socket, so teardown has to: {}",
            socket.display()
        );
        // Teardown runs twice whenever a retry meets a success.
        reap(&id)
            .await
            .expect("reaping what is already gone is fine");
    }

    /// A socket name is a path component and nothing more.
    ///
    /// `-L` is pasted into `<dir>/<name>`, so a session id holding a `/` would
    /// name a socket somewhere else — including, with enough of them, the
    /// default server this change exists to get off. Ids are minted `s_<ulid>`
    /// and this cannot happen; it is checked because the failure would be
    /// silent and would undo the whole point.
    #[test]
    fn a_socket_name_cannot_leave_its_directory() {
        for id in [
            "../default",
            "s_01/../../default",
            "s_ok/../other",
            "s_with space",
            "s_$(whoami)",
        ] {
            let name = socket_name(id);
            assert!(
                !name.contains('/'),
                "{id:?} named a socket outside the directory: {name}"
            );
            assert_eq!(
                socket_path(&name).parent(),
                Some(socket_dir().as_path()),
                "{id:?} named a socket outside the directory: {name}"
            );
        }

        // And an ordinary id is left exactly as it is, or a worker that
        // restarts looks for a socket it never made.
        assert_eq!(
            socket_name("s_01m6pbz9p4bn16xpj8"),
            "firetower-s_01m6pbz9p4bn16xpj8"
        );
    }
}
