//! How the control plane reaches a worker.
//!
//! A transport hands back a reader and a writer. That's the whole contract —
//! the protocol doesn't care whether the bytes travel through an SSH tunnel or
//! over a websocket the worker opened outbound. One daemon throughout.
//!
//! Every machine is another computer, reached over ssh. Firetower used to be
//! able to run a worker as a child of its own process; an agent there had the
//! control plane's filesystem, environment and database credentials, so that
//! transport is gone and nothing can start a worker in this container.

use anyhow::{Context, Result};
use async_trait::async_trait;
use std::collections::VecDeque;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, BufReader};
use tokio::process::{Child, ChildStderr, Command};

/// How many lines of the far end's stderr to keep.
///
/// Enough for a stack of ssh warnings followed by the line that matters, and
/// bounded so a worker logging steadily can't grow it without limit.
const KEEP_LINES: usize = 20;

/// The far end's stderr. A ring: what explains a failure is the last thing said
/// before the stream closed.
type Tail = Arc<Mutex<VecDeque<String>>>;

/// A live bidirectional connection to a worker.
pub struct Connection {
    pub reader: Box<dyn AsyncRead + Send + Unpin>,
    pub writer: Box<dyn AsyncWrite + Send + Unpin>,
    /// Held so the child isn't reaped while we're talking to it.
    child: Option<Child>,
    /// What it wrote to stderr. Empty for a transport with no child.
    tail: Option<Tail>,
}

impl Connection {
    /// The last thing the far end said, oldest first.
    ///
    /// When the frame stream closes without a frame, this is the only evidence
    /// of why.
    pub fn stderr_tail(&self) -> Vec<String> {
        self.tail
            .as_ref()
            .map(|t| t.lock().unwrap().iter().cloned().collect())
            .unwrap_or_default()
    }

    /// What the far end said, once it has finished saying it.
    ///
    /// `stderr_tail` on its own races the task that fills it. The frame stream
    /// closing, the process being reaped, and that task getting scheduled are
    /// three separate events, so reading the ring the instant a read fails
    /// often finds it empty — and an empty ring becomes "That host didn't
    /// answer as a worker", with the line that said why thrown away.
    ///
    /// So: wait for the child, then give the reader a moment to drain. Bounded,
    /// and only ever on the path where something has already gone wrong.
    pub async fn said(&mut self) -> (Vec<String>, Option<std::process::ExitStatus>) {
        let status = self.exit_status().await;

        for _ in 0..20 {
            if !self.stderr_tail().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        (self.stderr_tail(), status)
    }

    /// How the child ended, if it has.
    ///
    /// Waits briefly rather than only polling: stdout closing and the process
    /// being reaped are separate events, and polling in between reports "still
    /// running" for something already gone.
    pub async fn exit_status(&mut self) -> Option<std::process::ExitStatus> {
        let child = self.child.as_mut()?;
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status);
        }
        tokio::time::timeout(std::time::Duration::from_millis(500), child.wait())
            .await
            .ok()?
            .ok()
    }
}

#[cfg(test)]
impl Connection {
    /// A connection with no process behind it, for tests that need a worker
    /// that answers without one existing.
    pub(crate) fn piped(
        reader: Box<dyn AsyncRead + Send + Unpin>,
        writer: Box<dyn AsyncWrite + Send + Unpin>,
    ) -> Self {
        Self {
            reader,
            writer,
            child: None,
            tail: None,
        }
    }
}

/// Read a child's stderr into a ring, and into the log on the way past.
///
/// Both are needed: a worker's own tracing belongs in the log, and an error
/// returned to a caller can only carry what is held here.
fn watch(stderr: ChildStderr, who: String) -> Tail {
    let tail: Tail = Arc::new(Mutex::new(VecDeque::with_capacity(KEEP_LINES)));
    let sink = tail.clone();

    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            tracing::info!(target: "worker", transport = %who, "{line}");
            let mut held = sink.lock().unwrap();
            if held.len() == KEEP_LINES {
                held.pop_front();
            }
            held.push_back(line);
        }
    });

    tail
}

#[async_trait]
pub trait Transport: Send + Sync {
    /// Human-readable, for logs and the Compute view.
    fn describe(&self) -> String;
    async fn connect(&self) -> Result<Connection>;

    /// Forget what this address answered with last time.
    ///
    /// **Only ever correct for a machine with a lease**, and the caller is
    /// responsible for that — see `fleet::connect` and `machines::provision`,
    /// which are the two places that call it and both check. For a machine
    /// somebody owns, a changed host key is the warning it is meant to be.
    ///
    /// A no-op by default, because most transports have nothing remembered.
    async fn forget_host_key(&self) -> Result<()> {
        Ok(())
    }
}

/// What a host is asked to run.
///
/// Not `firetower`. That is a person's command — `@firetower/cli` installs its
/// own `bin` under that name — so asking a machine for `firetower worker
/// --stdio` got whichever PATH offered first, and on a host somebody had
/// installed the CLI on, that was the CLI. It knows nothing about `--stdio` and
/// said so, naming neither program.
pub const WORKER_BINARY: &str = "firetower-worker";

/// Where a worker keeps its state on a machine, and where the installer puts
/// the binary: under the account's home, which is the one directory it is
/// certain to be able to write. A fragment of a remote command — the shell on
/// that machine expands `$HOME`.
pub const INSTALLED_ROOT: &str = "$HOME/.firetower/worker";

/// Where Firetower puts a worker it installed itself.
///
/// Under the worker's own state directory rather than `/usr/local/bin`, because
/// that needs no sudo and is a directory the account already has to be able to
/// write — it is where the worker keeps everything else. The shell expands
/// `$HOME`, so this is a fragment of a remote command rather than a path this
/// machine can resolve.
pub const INSTALLED_BIN: &str = "$HOME/.firetower/worker/bin";

/// A worker command run through a POSIX shell, with the installed directory
/// last on PATH.
///
/// Two things about this are deliberate.
///
/// **`sh -c` rather than a bare `VAR=value` prefix.** ssh joins its arguments
/// and hands the string to the *account's login shell*, whatever that is. csh,
/// tcsh and fish all reject `VAR=value cmd` outright and exit without running
/// anything — which arrives back here as an exit status this cannot tell apart
/// from a worker that was never installed. Naming `sh` makes the syntax
/// somebody else's shell has to accept a syntax we chose.
///
/// **The installed directory goes last.** A worker the operator put on the
/// machine — a package, a binary in `/usr/local/bin` — is the one they meant,
/// and Firetower's copy is only there because nothing else answered. This is
/// what `install.rs` and `docs/host-execution.md` have always said; the code
/// prepended, so an install that had gone wrong shadowed a worker that worked.
///
/// The script is single-quoted, so `$PATH` and `$HOME` reach the inner `sh`
/// unexpanded and are that machine's rather than anything resolved here. `$0`
/// takes the word after the script, hence the repeated binary name — without
/// it `sh` would swallow `--stdio` as its own name.
fn through_sh(args: &str) -> String {
    format!(
        "sh -c 'PATH=\"$PATH:{INSTALLED_BIN}\" exec {WORKER_BINARY} \"$@\"' {WORKER_BINARY} {args}"
    )
}

/// The command that starts a worker on the far end.
pub fn worker_command() -> String {
    through_sh("--stdio")
}

/// What to ask a freshly installed worker, so a probe and a session resolve to
/// the same binary.
pub fn worker_probe() -> String {
    through_sh("--version")
}

pub struct SshTransport {
    /// `user@host`, or the host by itself. Assembled from the parts a host
    /// holds — see `Compute::ssh_destination`.
    pub destination: String,
    /// `None` takes ssh's own default, which may be set in its config.
    pub port: Option<u16>,
    /// Which key to offer.
    ///
    /// A path is expanded and checked on the way to the command line, so a key
    /// that moved is an error when it is needed rather than a stale value
    /// nobody rechecked. A key the vault holds is written where ssh can read it
    /// at that same moment — see [`crate::sshkey::materialise`].
    pub key: ft_core::SshKey,
    /// Where the control plane keeps its state, on this machine.
    ///
    /// Two things live under it: the file ssh records host keys in, and — when
    /// there is no `/dev/shm` — the key it authenticates with.
    pub home: std::path::PathBuf,
    /// Where a held key is read from, when the key is one — and whose.
    ///
    /// The organisation travels with the vault rather than beside it: this is
    /// off any request, so there is no principal to read it off when the key
    /// is actually wanted. See [`crate::vault::OrgVault`].
    pub vault: Option<crate::vault::OrgVault>,
}

impl SshTransport {
    /// The file ssh records host keys in, created if it is not there.
    ///
    /// One file for every host rather than one each: that is what ssh expects,
    /// and it is what makes a machine answering on an address it did not answer
    /// on before something ssh can notice.
    fn known_hosts(&self) -> Result<std::path::PathBuf> {
        let dir = self.home.join("ssh");
        std::fs::create_dir_all(&dir).with_context(|| format!("making {}", dir.display()))?;

        let path = dir.join("known_hosts");
        if !path.exists() {
            std::fs::write(&path, "").with_context(|| format!("creating {}", path.display()))?;
        }

        Ok(path)
    }

    /// Where ssh writes this address's entry: the bare host, without the
    /// account.
    ///
    /// `known_hosts` is keyed by **address**, which is the whole of this
    /// bug: it has no idea that two machines answered there.
    fn remembered_as(&self) -> &str {
        self.destination
            .rsplit_once('@')
            .map(|(_, host)| host)
            .unwrap_or(&self.destination)
    }

    /// The file to hand `ssh -i`, if any.
    ///
    /// `None` means ssh decides for itself, which is what an unset key has
    /// always meant.
    async fn key_file(&self) -> Result<Option<std::path::PathBuf>> {
        match &self.key {
            ft_core::SshKey::Default => Ok(None),
            ft_core::SshKey::File { path } => Ok(Some(identity_path(path)?)),
            ft_core::SshKey::Managed | ft_core::SshKey::Held { .. } => {
                let vault = self.vault.as_ref().context(
                    "this host authenticates with a key Firetower holds, and there is no vault to read it from",
                )?;

                let path = crate::sshkey::materialise(
                    vault.vault(),
                    vault.org(),
                    &self.home,
                    &format!("connecting to {}", self.destination),
                )
                .await?;

                Ok(Some(path))
            }
        }
    }

    /// Remove this address's line from `known_hosts`.
    ///
    /// `ssh-keygen -R`, rather than filtering the file here, because entries
    /// may be hashed — `HashKnownHosts` is on by default on several
    /// distributions — and a hashed line cannot be matched without redoing
    /// the HMAC. `ssh-keygen` ships in the same package as `ssh`, which this
    /// already cannot work without.
    ///
    /// Not an error when there is nothing to remove: the ordinary case is a
    /// brand-new machine at an address nothing has ever answered on, and
    /// `ssh-keygen -R` is happy either way.
    async fn forget(&self) -> Result<()> {
        let path = self.known_hosts()?;
        let host = self.remembered_as().to_string();
        // ssh keys a non-default port as `[host]:port`, and `-R` wants the
        // same spelling back.
        let key = match self.port {
            Some(port) if port != 22 => format!("[{host}]:{port}"),
            _ => host,
        };

        let out = Command::new("ssh-keygen")
            .arg("-f")
            .arg(&path)
            .arg("-R")
            .arg(&key)
            .stdin(std::process::Stdio::null())
            .output()
            .await
            .context("running ssh-keygen to forget a host key")?;

        anyhow::ensure!(
            out.status.success(),
            "ssh-keygen could not forget {key}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        tracing::info!(host = %key, "forgot the host key remembered for this address");
        Ok(())
    }

    /// `ssh`, with every option a connection uses, up to and including the
    /// destination. What follows is the caller's: a worker to run, or a
    /// command to run on the machine.
    ///
    /// One place for the options, so a command run for an upgrade reaches the
    /// machine exactly the way a connection does — same key, same
    /// known_hosts, same refusal to wait on a prompt nobody can answer.
    pub async fn command(&self) -> Result<Command> {
        let mut ssh = Command::new("ssh");

        // Without these, adding a host that isn't there hangs instead of
        // failing: ssh waits on a password prompt nobody can answer, or on
        // a TCP connection that will never be refused.
        ssh.arg("-o")
            .arg("BatchMode=yes")
            .arg("-o")
            .arg("ConnectTimeout=10")
            // A host that answers with a different key is not the one we
            // trusted. Accepting it silently is how credentials reach the
            // wrong machine.
            .arg("-o")
            .arg("StrictHostKeyChecking=accept-new");

        // Where ssh remembers what each machine answered with.
        //
        // Not its default. That is `$HOME/.ssh/known_hosts`, which in the image
        // is `/root/.ssh/known_hosts` — the container's writable layer, thrown
        // away every time the container is recreated. So every upgrade emptied
        // it, and `accept-new` above then re-trusted whatever answered next:
        // the exact substitution StrictHostKeyChecking exists to catch, made
        // invisible by the upgrade that caused it.
        //
        // Under the state directory it is on the volume, and outlives both.
        match self.known_hosts() {
            Ok(path) => {
                ssh.arg("-o")
                    .arg(format!("UserKnownHostsFile={}", path.display()));
            }
            // Not fatal. A connection with ssh's own default is worth more than
            // no connection, and the log says which we got.
            Err(e) => tracing::warn!(
                "could not prepare a known_hosts file, falling back to ssh's default: {e:#}"
            ),
        }

        if let Some(port) = self.port {
            ssh.arg("-p").arg(port.to_string());
        }

        if let Some(path) = self.key_file().await? {
            ssh.arg("-i").arg(path);
            // Naming a key does not stop ssh offering the others first: the
            // agent's keys and the usual names in `~/.ssh` are still tried, and
            // a server with a low `MaxAuthTries` can close the connection
            // before reaching the one that was asked for. That arrives as a
            // rejected key, which sends you looking at the wrong end.
            ssh.arg("-o").arg("IdentitiesOnly=yes");
        }

        // `--` first, always. Without it a destination beginning with `-`
        // reaches ssh as an *option* rather than a machine, and
        // `-oProxyCommand=…` is a command this container runs. `settled()`
        // refuses one on the way in; this is the half that does not depend on
        // where the value came from.
        ssh.arg("--").arg(&self.destination);
        Ok(ssh)
    }

    /// Run one command on the machine and collect what it said.
    ///
    /// For the short questions that are not a worker session: what architecture
    /// this is, whether a directory can be written. Bounded, because a machine
    /// that accepts the connection and then never answers is a machine this
    /// would otherwise wait on forever.
    pub async fn ask(&self, command: &str) -> Result<String> {
        let mut ssh = self.command().await?;
        ssh.arg(command);
        let output = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            ssh.stdin(Stdio::null()).output(),
        )
        .await
        .with_context(|| format!("{} did not answer within 20 seconds", self.destination))?
        .with_context(|| format!("asking {} for `{command}`", self.destination))?;

        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr);
            let said = said.trim();
            anyhow::bail!(
                "{} could not run `{command}`{}",
                self.destination,
                if said.is_empty() {
                    String::new()
                } else {
                    format!(": {said}")
                }
            );
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    /// Send a file to a command's standard input on the machine, and hand back
    /// what the command printed.
    ///
    /// This is how a worker binary gets there: down the connection that is
    /// already trusted, rather than through a second channel the operator would
    /// have to open — and with no scp, which is a separate program that may not
    /// be installed and a second dialect of the same options.
    ///
    /// Streamed rather than read first: a worker binary is a hundred megabytes
    /// and holding one in the control plane's memory to hand it to a pipe is
    /// a hundred megabytes spent on nothing. The far end prints nothing until
    /// it is done, so writing before reading cannot fill a pipe nobody is
    /// draining.
    pub async fn send(&self, command: &str, file: &std::path::Path) -> Result<String> {
        let source = tokio::fs::File::open(file)
            .await
            .with_context(|| format!("reading {}", file.display()))?;
        self.send_from(command, source, &file.display().to_string())
            .await
    }

    /// The same, for something already in memory — the installer script.
    pub async fn send_text(&self, command: &str, text: &str) -> Result<String> {
        self.send_from(
            command,
            std::io::Cursor::new(text.as_bytes().to_vec()),
            "text",
        )
        .await
    }

    async fn send_from(
        &self,
        command: &str,
        mut source: impl tokio::io::AsyncRead + Unpin,
        what: &str,
    ) -> Result<String> {
        let mut ssh = self.command().await?;
        ssh.arg(command);
        let mut child = ssh
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("connecting to {}", self.destination))?;

        let mut stdin = child.stdin.take().context("ssh stdin was not piped")?;
        tokio::io::copy(&mut source, &mut stdin)
            .await
            .with_context(|| format!("sending {what} to {}", self.destination))?;
        drop(stdin);

        // Generous, and bounded all the same: this is a large file over
        // somebody's uplink, and the alternative to a limit is a request that
        // never answers.
        let output = tokio::time::timeout(
            std::time::Duration::from_secs(900),
            child.wait_with_output(),
        )
        .await
        .with_context(|| format!("{} did not finish within fifteen minutes", self.destination))?
        .with_context(|| format!("running `{command}` on {}", self.destination))?;

        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr);
            let said = said.trim();
            let last = said.lines().last().unwrap_or("").trim();
            anyhow::bail!(
                "{} refused it: {}",
                self.destination,
                if last.is_empty() {
                    "no reason given"
                } else {
                    last
                }
            );
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }
}

#[async_trait]
impl Transport for SshTransport {
    async fn forget_host_key(&self) -> Result<()> {
        self.forget().await
    }

    fn describe(&self) -> String {
        let mut described = String::from("ssh");
        if let Some(port) = self.port {
            described.push_str(&format!(" -p {port}"));
        }
        match &self.key {
            ft_core::SshKey::File { path } => described.push_str(&format!(" -i {path}")),
            ft_core::SshKey::Managed => described.push_str(" -i <firetower's key>"),
            ft_core::SshKey::Held { name } => described.push_str(&format!(" -i <{name}>")),
            ft_core::SshKey::Default => {}
        }
        described.push(' ');
        described.push_str(&self.destination);
        described
    }

    async fn connect(&self) -> Result<Connection> {
        let mut ssh = self.command().await?;

        // One argument, because ssh joins them with spaces and hands the
        // result to a shell anyway — and the quoting inside only survives if
        // this side does not add its own.
        ssh.arg(worker_command());

        let mut child = ssh
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Where ssh reports a refused key, a changed host key, or the
            // remote shell's "command not found". Nothing reaches stdout.
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("connecting to {}", self.destination))?;

        let stdout = child.stdout.take().context("ssh stdout was not piped")?;
        let stdin = child.stdin.take().context("ssh stdin was not piped")?;
        let tail = child.stderr.take().map(|e| watch(e, self.describe()));

        Ok(Connection {
            reader: Box::new(stdout),
            writer: Box::new(stdin),
            child: Some(child),
            tail,
        })
    }
}

/// Whether we are the image rather than a binary on somebody's machine.
///
/// Set in the Dockerfile, so this is a fact about how we were built rather than
/// a guess from `/.dockerenv` about where we are running.
pub fn in_a_container() -> bool {
    std::env::var_os("FIRETOWER_CONTAINER").is_some()
}

/// What to say when the key is not there.
///
/// In a container the plain answer is worse than unhelpful: the path names a
/// file that exists on the operator's machine, so "no such file" reads as a
/// mistake in what they typed and sends them to check the wrong filesystem.
/// Nothing they can type would work — the two filesystems are not the same one.
fn missing_key(path: &std::path::Path) -> String {
    if in_a_container() {
        format!(
            "no key at {}\n\nFiretower is running in a container, so that path is read inside \
             it rather than on your machine — which is why a key you can see is not one it can. \
             Use Firetower's own key instead: Compute → Add compute shows it.",
            path.display()
        )
    } else {
        format!("no key at {}", path.display())
    }
}

/// Make sense of a key path before anything depends on it.
///
/// Every failure here is one ssh would also refuse, but it refuses at
/// authentication time and in ssh's vocabulary — which reads as a server that
/// rejected you and sends you to look at the wrong machine. Said plainly, while
/// someone is still looking at the form, each of these is a ten-second fix.
pub fn identity_path(raw: &str) -> Result<std::path::PathBuf> {
    let raw = raw.trim();
    anyhow::ensure!(!raw.is_empty(), "no key was given");

    let path = match raw.strip_prefix("~/") {
        Some(rest) => match std::env::var_os("HOME") {
            Some(home) => std::path::PathBuf::from(home).join(rest),
            None => anyhow::bail!("{raw} starts at your home directory, and HOME isn't set"),
        },
        None => std::path::PathBuf::from(raw),
    };

    // A relative path resolves against whatever directory the control plane was
    // started in, which nobody can predict and which changes between running it
    // by hand and running it as a service.
    anyhow::ensure!(
        path.is_absolute(),
        "{raw} is a relative path. Give the whole path, or start it with ~/"
    );

    // The most common mistake by a distance, and worth catching before the
    // permission check below has something confusing to say about it: a public
    // key is meant to be readable by everyone.
    anyhow::ensure!(
        path.extension().is_none_or(|e| e != "pub"),
        "{} is the public half of the pair. Firetower needs the private key — \
         the same path without .pub",
        path.display()
    );

    let found = std::fs::metadata(&path).with_context(|| missing_key(&path))?;

    anyhow::ensure!(found.is_file(), "{} is not a file", path.display());

    // ssh refuses a private key other accounts can read, and it is right to:
    // on a shared machine that is the key already gone. Firetower says so
    // rather than tightening it, because this file is yours and it may be
    // deliberately shared with something else.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mode = found.permissions().mode() & 0o777;
        anyhow::ensure!(
            mode & 0o077 == 0,
            "{} can be read by other accounts on this machine (mode {mode:o}), \
             and ssh will refuse it. Run: chmod 600 {}",
            path.display(),
            path.display()
        );
    }

    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compute(host: &str) -> ft_core::Compute {
        ft_core::Compute::Server {
            host: host.into(),
            user: Some("deploy".into()),
            port: None,
            key: ft_core::SshKey::Default,
            host_key: None,
        }
    }

    fn ssh(destination: &str) -> SshTransport {
        SshTransport {
            destination: destination.into(),
            port: None,
            key: ft_core::SshKey::Default,
            home: std::path::PathBuf::from("/var/lib/firetower"),
            // These describe themselves without connecting, and a key ssh
            // chooses for itself never reaches the vault.
            vault: None,
        }
    }

    #[test]
    fn a_transport_describes_itself_for_the_log() {
        assert_eq!(ssh("root@203.0.113.44").describe(), "ssh root@203.0.113.44");
    }

    #[test]
    fn what_it_took_to_reach_a_host_is_in_the_description() {
        // A connection that failed is read about in a log rather than watched,
        // so the line has to say which key and which port were actually used.
        let described = SshTransport {
            port: Some(2222),
            key: ft_core::SshKey::File {
                path: "~/.ssh/fire".into(),
            },
            ..ssh("deploy@fire-01")
        }
        .describe();

        assert_eq!(described, "ssh -p 2222 -i ~/.ssh/fire deploy@fire-01");
    }

    /// A remote command that writes one line to stderr and exits 127, leaving
    /// stdout empty. Without the tail, that failure reads only as a closed
    /// stream.
    #[tokio::test]
    async fn what_a_dying_child_said_survives_it() {
        let mut child = Command::new("sh")
            .arg("-c")
            .arg("echo 'bash: firetower-worker: command not found' >&2; exit 127")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("sh is on every machine this runs on");

        let stdout = child.stdout.take().unwrap();
        let stdin = child.stdin.take().unwrap();
        let tail = child.stderr.take().map(|e| watch(e, "test".into()));

        let mut conn = Connection {
            reader: Box::new(stdout),
            writer: Box::new(stdin),
            child: Some(child),
            tail,
        };

        // Through `said`, which waits for the child and then for the reader
        // task to drain: the pipe outlives the process, but on a busy machine
        // the line is not in the ring the instant the exit is.
        let (said, status) = conn.said().await;
        let status = status.expect("it exits immediately");
        assert_eq!(status.code(), Some(127));

        assert!(
            said.iter().any(|l| l.contains("command not found")),
            "the reason should have survived: {said:?}"
        );

        let told = crate::diagnose::from_output(&said, Some(status), &compute("fire-01"));
        assert_eq!(told.cause, ft_core::Cause::WorkerMissing);
    }

    /// Only the last lines are kept, so a healthy worker logging steadily
    /// can't grow this without bound.
    #[tokio::test]
    async fn the_tail_is_a_ring_and_not_a_log() {
        let child = Command::new("sh")
            .arg("-c")
            .arg("for i in $(seq 1 100); do echo line $i >&2; done")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("sh is on every machine this runs on");

        let mut child = child;
        let tail = watch(child.stderr.take().unwrap(), "test".into());
        let _ = child.wait().await;

        // The reader is a task of its own; give it a moment to finish draining.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;

        let held = tail.lock().unwrap();
        assert_eq!(held.len(), KEEP_LINES);
        assert_eq!(
            held.back().map(String::as_str),
            Some("line 100"),
            "the end is what explains a failure"
        );
    }

    /// A worker Firetower installed is found without being on anybody's PATH,
    /// and a worker the operator installed still wins.
    #[test]
    fn the_remote_command_looks_where_firetower_installs_last() {
        let command = worker_command();
        assert!(
            command.contains(&format!("PATH=\"$PATH:{INSTALLED_BIN}\"")),
            "appended, so an operator's own copy is the one that answers: {command}"
        );
        assert!(
            !command.contains(&format!("PATH=\"{INSTALLED_BIN}")),
            "never prepended — that shadows a worker somebody installed themselves: {command}"
        );
        // Expanded by the shell on that machine, not by this process — a path
        // resolved here would be a path inside the control plane's container.
        assert!(command.contains("$HOME"), "{command}");
    }

    /// The account's login shell may be csh or fish, which reject
    /// `VAR=value cmd` and exit without running anything.
    #[test]
    fn a_direct_host_is_asked_through_a_posix_shell() {
        let command = worker_command();
        assert!(command.starts_with("sh -c '"), "{command}");
        // `$0` eats the word after the script, so the name has to be repeated
        // or `--stdio` is swallowed as the shell's own name.
        assert!(
            command.ends_with(&format!("' {WORKER_BINARY} --stdio")),
            "{command}"
        );
    }

    /// Whatever answers a probe is what will answer a session.
    #[test]
    fn the_probe_resolves_the_same_binary_a_session_would() {
        let probe = worker_probe();
        let session = worker_command();
        let script = |s: &str| s[s.find('\'').unwrap()..s.rfind('\'').unwrap()].to_string();
        assert_eq!(script(&probe), script(&session));
        assert!(probe.ends_with("--version"), "{probe}");
    }

    /// Every one of these is a mistake someone makes once, and each has to
    /// arrive as its own sentence — "permission denied (publickey)" is the same
    /// message for all of them and points at the server.
    #[test]
    fn a_key_path_is_read_before_anything_depends_on_it() {
        let said = |raw: &str| identity_path(raw).unwrap_err().to_string();

        assert!(said("").contains("no key"));
        assert!(said(".ssh/id_ed25519").contains("relative path"));
        assert!(said("/no/such/directory/id_ed25519").contains("no key at"));
    }

    /// A destination that starts with `-` is an option to ssh, and
    /// `-oProxyCommand=…` is a command it runs here. `--` is what makes the
    /// last argument a machine whatever it says.
    #[tokio::test]
    async fn the_destination_is_never_read_as_an_option() {
        let dir = tempfile::tempdir().unwrap();
        let transport = SshTransport {
            home: dir.path().to_path_buf(),
            ..ssh("-oProxyCommand=touch /tmp/pwned")
        };

        let command = transport.command().await.unwrap();
        let argv: Vec<String> = command
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();

        let destination = argv
            .iter()
            .position(|a| a == "-oProxyCommand=touch /tmp/pwned")
            .expect("the destination is still passed");
        assert_eq!(
            argv[destination - 1],
            "--",
            "`--` has to be the argument before it: {argv:?}"
        );
        assert_eq!(
            destination,
            argv.len() - 1,
            "and the destination is last, so nothing can be read as an option after it: {argv:?}"
        );
    }

    #[test]
    fn known_hosts_lives_under_the_state_directory_not_the_container() {
        // ssh's default is $HOME/.ssh/known_hosts, which in the image is the
        // container's writable layer — emptied by every upgrade, after which
        // `accept-new` re-trusts whatever answers. Under the state directory it
        // is on the volume and outlives the container.
        let dir = tempfile::tempdir().unwrap();

        let transport = SshTransport {
            home: dir.path().to_path_buf(),
            ..ssh("deploy@fire-01")
        };

        let path = transport.known_hosts().unwrap();
        assert_eq!(path, dir.path().join("ssh").join("known_hosts"));
        assert!(path.exists(), "ssh is given a file that is already there");

        // Asked for twice, because every connection asks.
        assert_eq!(transport.known_hosts().unwrap(), path);
    }

    /// **A machine we just made has no past at this address.**
    ///
    /// Providers recycle addresses constantly and the snapshot regenerates
    /// its host keys on first boot, so a new machine at a destroyed one's
    /// address answers with a different key — and `known_hosts` is keyed by
    /// address, so ssh calls that a substitution and refuses. This is the
    /// line being dropped so the next attempt learns the key fresh.
    #[tokio::test]
    async fn a_recycled_address_forgets_what_the_last_machine_answered() {
        let dir = tempfile::tempdir().unwrap();
        let transport = SshTransport {
            home: dir.path().to_path_buf(),
            ..ssh("firetower@157.180.94.191")
        };

        let path = transport.known_hosts().unwrap();
        std::fs::write(
            &path,
            "157.180.94.191 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITheMachineThatIsGone
             198.51.100.4 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAISomebodyElsesMachine
",
        )
        .unwrap();

        transport.forget().await.expect("the line is dropped");

        let left = std::fs::read_to_string(&path).unwrap();
        assert!(
            !left.contains("157.180.94.191"),
            "the destroyed machine's key is still remembered, so the new one is refused"
        );
        // **And nothing else is touched.** This drops one address, not the
        // file: every other machine in the fleet keeps the memory that is
        // the whole reason the file exists.
        assert!(
            left.contains("198.51.100.4"),
            "forgetting one address emptied the memory of another machine"
        );
    }

    /// An address nothing has answered on is the ordinary case — a brand-new
    /// machine — and must not be an error.
    #[tokio::test]
    async fn forgetting_an_address_with_nothing_remembered_is_fine() {
        let dir = tempfile::tempdir().unwrap();
        let transport = SshTransport {
            home: dir.path().to_path_buf(),
            ..ssh("firetower@203.0.113.9")
        };
        transport
            .forget()
            .await
            .expect("nothing to forget is not a failure");
    }

    /// The entry is keyed by the address, without the account on the front —
    /// which is how ssh writes it, and `-R` has to be given the same string.
    #[test]
    fn the_remembered_key_is_the_address_and_not_the_account() {
        assert_eq!(ssh("deploy@fire-01").remembered_as(), "fire-01");
        assert_eq!(ssh("fire-01").remembered_as(), "fire-01");
    }

    #[test]
    fn a_missing_key_in_a_container_says_which_filesystem_was_read() {
        // The path exists on the operator's machine. Saying only "no such file"
        // reads as a typo and sends them to check the wrong one.
        let path = std::path::Path::new("/root/.ssh/id_ed25519");

        let plain = {
            std::env::remove_var("FIRETOWER_CONTAINER");
            missing_key(path)
        };
        assert_eq!(plain, "no key at /root/.ssh/id_ed25519");

        let contained = {
            std::env::set_var("FIRETOWER_CONTAINER", "1");
            let said = missing_key(path);
            std::env::remove_var("FIRETOWER_CONTAINER");
            said
        };
        assert!(contained.contains("running in a container"));
        assert!(contained.contains("Add compute"));
    }

    #[test]
    fn the_public_half_is_named_as_such() {
        // The pair sits in one directory and differs by three characters, so
        // this is the likeliest wrong answer of all.
        let dir = tempfile::tempdir().unwrap();
        let public = dir.path().join("id_ed25519.pub");
        std::fs::write(&public, "ssh-ed25519 AAAA…").unwrap();

        let said = identity_path(public.to_str().unwrap())
            .unwrap_err()
            .to_string();
        assert!(said.contains("public half"), "{said}");
    }

    #[test]
    fn a_tilde_is_expanded_rather_than_passed_along() {
        // Read-only: it is the message about a key that isn't there which shows
        // where the path was taken to mean.
        let home = std::env::var("HOME").expect("HOME");
        let said = identity_path("~/no-such-key-lives-here")
            .unwrap_err()
            .to_string();

        assert!(said.contains(&home), "~ should have been expanded: {said}");
    }

    #[cfg(unix)]
    #[test]
    fn a_key_others_can_read_is_refused_rather_than_tightened() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("id_ed25519");
        std::fs::write(&key, "-----BEGIN OPENSSH PRIVATE KEY-----").unwrap();

        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();
        let said = identity_path(key.to_str().unwrap())
            .unwrap_err()
            .to_string();
        assert!(said.contains("chmod 600"), "{said}");

        // The file is left exactly as it was found: it belongs to whoever put
        // it there, and something else may be relying on how it is shared.
        let mode = std::fs::metadata(&key).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o644, "someone else's key is not ours to change");

        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(identity_path(key.to_str().unwrap()).unwrap(), key);
    }
}
