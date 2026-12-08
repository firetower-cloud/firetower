//! Handing a credential to a program without writing it anywhere.
//!
//! The obvious approaches all leak. A token in the remote URL is written to
//! `.git/config` in plaintext and stays in the reflog. A token in `argv` is
//! visible to `ps`. A token in an environment variable lives for the whole
//! process and appears in `ps e` on some platforms.
//!
//! So the credential stays in the worker's memory and the program fetches it
//! over a socket that exists only while it is needed. What the environment
//! carries is the socket's path, which is not a secret.
//!
//! [`Served`] is that arrangement with nothing git-shaped in it, because two
//! things want it now: git, through `GIT_ASKPASS` and [`Askpass`]; and pi,
//! whose `models.json` takes `apiKey: "!command"` and reads the command's
//! standard output — see [`crate::keyserver`]. Both are the same three parts:
//! a socket only this user can reach, a generated shell script that reaches
//! it, and a value that never lands on disk.
//!
//! **The modes are set, not inherited.** A 0700 directory holding a 0600
//! socket, both asked for explicitly, because the default for each is
//! `0o777 & !umask` — 0755 under the usual `022`, 0775 under the `002` that
//! CI images carry. Connecting to a unix socket needs only the write bit, so
//! the umask was the single thing standing between the key and every other
//! account on the machine, and nothing enforced it.
//!
//! None of this defends against something already running as you — an agent in
//! a workspace could read our memory. What it does buy is that nothing durable
//! is left behind: no file, no config entry, no history.

use anyhow::{Context, Result};
use ft_proto::Credential;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::task::{JoinHandle, JoinSet};

/// One line of request to one line of reply.
type Answer = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// A value served over a socket that exists only while it is wanted.
///
/// Dropping it stops answering and takes the socket and every script beside it
/// with it.
pub(crate) struct Served {
    dir: tempfile::TempDir,
    socket: PathBuf,
    server: JoinHandle<()>,
    /// The tasks answering connections, so dropping this stops them too.
    connections: Arc<Mutex<JoinSet<()>>>,
}

impl Served {
    /// Start answering, until dropped.
    ///
    /// Every connection is served, not the first: git asks twice and may
    /// retry, and pi's `models.json` key command runs **per provider
    /// request** rather than once — measured against v1.8.0, four times across
    /// four requests in one process. A server that closed after one answer
    /// would work for exactly one turn.
    pub(crate) async fn start<F>(answer: F) -> Result<Self>
    where
        F: Fn(&str) -> String + Send + Sync + 'static,
    {
        // **The mode is set here rather than inherited.** `tempdir()` creates
        // a directory with `0o777 & !umask`, which is 0755 under the usual
        // `022` and 0775 under the `002` that CI images and multi-user setups
        // often carry — and connecting to a unix socket needs only the write
        // bit, so 0775 hands the provider key to the worker's group. Asking
        // for 0700 is exact: a umask can only clear bits, and there are no
        // group or other bits here to clear.
        let mut builder = tempfile::Builder::new();
        builder.prefix("firetower-cred-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let dir = builder
            .tempdir()
            .context("creating the credential socket directory")?;
        let socket = dir.path().join("sock");

        let listener =
            UnixListener::bind(&socket).with_context(|| format!("binding {}", socket.display()))?;
        // `bind` makes the socket `0o777 & !umask` too, and takes no mode. So
        // it is narrowed immediately afterwards, and the gap that leaves is
        // closed by the directory above: nothing can reach this path without
        // the search bit on a directory only this user holds.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))
                .with_context(|| format!("restricting {} to this user", socket.display()))?;
        }

        let answer: Answer = Arc::new(answer);
        // **Every connection is tracked, not just the loop that accepts
        // them.** These were bare `tokio::spawn`s, so a connection accepted
        // before teardown went on answering after it — handing over the key
        // after the directory holding the socket had been removed. The
        // credential's lifetime has to be the session's, and an untracked
        // task is outside it.
        let connections: Arc<Mutex<JoinSet<()>>> = Arc::new(Mutex::new(JoinSet::new()));
        let spawning = connections.clone();
        let server = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let answer = answer.clone();
                let Ok(mut set) = spawning.lock() else { break };
                // Reap what has finished, so a session asking per provider
                // request does not keep a handle for every request it made.
                while set.try_join_next().is_some() {}
                set.spawn(async move {
                    let _ = respond(stream, answer).await;
                });
            }
        });

        Ok(Self {
            dir,
            socket,
            server,
            connections,
        })
    }

    /// Write an executable one-line script beside the socket.
    ///
    /// Beside it on purpose: the directory is 0700 — set in [`Self::start`]
    /// rather than inherited from a umask — and goes away with the server, so
    /// the script is no more reachable than the socket it names and cannot be
    /// left behind once the socket is gone. Its own mode is set below rather
    /// than left at the umask default, 0700 and not the socket's 0600 because
    /// this one has to be executable. It holds a path and never the value.
    pub(crate) async fn script(&self, name: &str, line: &str) -> Result<PathBuf> {
        let path = self.dir.path().join(name);
        tokio::fs::write(&path, format!("#!/bin/sh\n{line}\n"))
            .await
            .with_context(|| format!("writing {}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
                .await
                .with_context(|| format!("making {} executable", path.display()))?;
        }
        Ok(path)
    }

    pub(crate) fn socket(&self) -> &Path {
        &self.socket
    }

    /// Keeps the directory alive for as long as the socket is needed.
    pub(crate) fn path(&self) -> &Path {
        self.dir.path()
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        self.server.abort();
        // Aborting the accept loop does not reach the tasks it spawned, and
        // those are the ones holding a stream the key can still be read from.
        // Done here rather than by letting the loop's own cancellation drop
        // the set, because that is asynchronous: a task marked cancelled is
        // never polled again, so once this returns no answer can be produced.
        if let Ok(mut connections) = self.connections.lock() {
            connections.abort_all();
        }
    }
}

/// A path as one shell word, whatever is in it.
///
/// **This was interpolated bare, and a path is not a shell word.** The script
/// is generated from `current_exe()`, which is wherever this binary happens
/// to live — and on a machine where that path contained a parenthesis, the
/// bridge came out as `exec /tmp/x/firetower-worker (1) askpass "$@"`. Under
/// dash that is a syntax error at line 2, so git got no credential and every
/// fetch failed with `unable to read askpass response`. Nothing said the
/// script was the problem.
///
/// Single quotes, because inside them a POSIX shell takes every character
/// literally — spaces, brackets, `$`, backslashes, newlines. The one
/// character that cannot appear is a single quote itself, so each one is
/// closed, escaped and reopened: `'it'\''s'`. That is the whole of it, and it
/// is exact rather than a list of characters somebody remembered.
pub(crate) fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "'\\''"))
}

/// A live credential server for git. Dropping it stops answering.
pub struct Askpass {
    served: Served,
    /// What `GIT_ASKPASS` points at — a script, not the binary.
    bridge: PathBuf,
}

impl Askpass {
    /// Start serving `credential` to whatever connects, until dropped.
    ///
    /// `helper` is the program that knows how to reach the socket — our own
    /// binary. It is not what `GIT_ASKPASS` points at: see below.
    pub async fn start(credential: Credential, helper: &Path) -> Result<Self> {
        let served = Served::start(move |prompt| {
            // "Username for 'https://host': " or "Password for 'https://u@host': "
            match prompt
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("username")
            {
                true => credential.username.clone(),
                false => credential.secret.clone(),
            }
        })
        .await?;

        // git runs `$GIT_ASKPASS "<prompt>"` — no subcommand, ever. Pointing it
        // straight at our binary means the prompt arrives where a subcommand
        // name is expected, and the program exits with a usage error rather
        // than answering. This one-line script bridges git's contract to ours.
        let bridge = served
            .script(
                "askpass",
                &format!("exec {} askpass \"$@\"", quoted(helper)),
            )
            .await
            .context("writing the askpass bridge")?;

        Ok(Self { served, bridge })
    }

    /// What to put in git's environment so it asks us.
    pub fn env(&self) -> Vec<(String, String)> {
        vec![
            ("GIT_ASKPASS".into(), self.bridge.display().to_string()),
            (
                SOCKET_VAR.into(),
                self.served.socket().display().to_string(),
            ),
            // Without this, a repository we can't read makes git block on a
            // terminal that isn't there. A probe that hangs is worse than one
            // that fails.
            ("GIT_TERMINAL_PROMPT".into(), "0".into()),
        ]
    }

    /// Keeps the directory alive for as long as the socket is needed.
    pub fn path(&self) -> &Path {
        self.served.path()
    }
}

/// Where the helper looks for the socket. The path is not a secret.
pub const SOCKET_VAR: &str = "FIRETOWER_ASKPASS_SOCK";

/// One exchange: a prompt in, the matching value out.
async fn respond(stream: UnixStream, answer: Answer) -> Result<()> {
    let mut reader = BufReader::new(stream);
    let mut prompt = String::new();
    reader.read_line(&mut prompt).await?;

    // **The newline is framing, not part of what was asked.** `read_line`
    // keeps it, and an answerer that matches a name exactly — rather than git's
    // `starts_with` — otherwise never matches anything and answers with
    // nothing. Stripped here, symmetrically with [`ask`], which strips it from
    // the reply.
    let value = answer(prompt.trim_end_matches(['\n', '\r']));
    let stream = reader.get_mut();
    stream.write_all(value.as_bytes()).await?;
    stream.write_all(b"\n").await?;
    stream.flush().await?;
    Ok(())
}

/// Ask the server on `socket` for the value `prompt` names.
pub(crate) async fn ask(socket: &str, prompt: &str) -> Result<String> {
    let mut stream = UnixStream::connect(socket)
        .await
        .with_context(|| format!("connecting to {socket}"))?;

    stream.write_all(prompt.as_bytes()).await?;
    stream.write_all(b"\n").await?;
    stream.flush().await?;
    stream.shutdown().await.ok();

    let mut reader = BufReader::new(stream);
    let mut value = String::new();
    reader.read_line(&mut value).await?;
    Ok(value.trim_end_matches('\n').to_string())
}

/// The other end, run as `firetower askpass <prompt>` by git itself.
///
/// Prints the value on stdout, which is the entire `GIT_ASKPASS` contract.
pub async fn respond_as_helper(prompt: &str) -> Result<String> {
    let socket = std::env::var(SOCKET_VAR)
        .with_context(|| format!("{SOCKET_VAR} is not set — git called us unexpectedly"))?;
    ask(&socket, prompt).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn it_answers_the_username_and_the_password_differently() {
        let credential = Credential {
            username: "x-access-token".into(),
            secret: "s3cret".into(),
        };
        let helper = PathBuf::from("/nonexistent");
        let server = Askpass::start(credential, &helper).await.unwrap();

        // stand in for git, which sets this before calling the helper
        std::env::set_var(SOCKET_VAR, server.env()[1].1.clone());

        let user = respond_as_helper("Username for 'https://example.com': ")
            .await
            .unwrap();
        let pass = respond_as_helper("Password for 'https://x@example.com': ")
            .await
            .unwrap();

        assert_eq!(user, "x-access-token");
        assert_eq!(pass, "s3cret");
    }

    /// **The value is served for as long as it is wanted, not once.**
    ///
    /// git asks twice and retries; pi's `models.json` key command runs per
    /// provider request. A server that stopped after the first answer would
    /// work for one turn and then fail with the key unresolved and nothing
    /// saying why.
    #[tokio::test]
    async fn it_keeps_answering() {
        let served = Served::start(|_| "again".to_string()).await.unwrap();
        let socket = served.socket().display().to_string();
        for _ in 0..4 {
            assert_eq!(ask(&socket, "?").await.unwrap(), "again");
        }
    }

    /// **The bridge has to survive the path it is generated from.**
    ///
    /// A parenthesis in `current_exe()` produced `exec …/worker (1) askpass
    /// "$@"`, which dash rejects at line 2 — so git got no credential and
    /// every fetch failed saying it could not read the askpass response.
    /// Nothing in that message mentions the script.
    ///
    /// Checked two ways, because a syntax check passes things that do not
    /// run: `sh -n` is the failure that was reported, and executing it is the
    /// thing that actually has to work. The helper here is a script of its
    /// own that writes down what it was called with, so this asserts the
    /// arguments arrive as well.
    #[tokio::test]
    async fn the_bridge_survives_a_path_a_shell_would_choke_on() {
        let home = tempfile::tempdir().unwrap();
        let awkward = home.path().join("Firetower (dev) 2.0");
        tokio::fs::create_dir_all(&awkward).await.unwrap();
        let helper = awkward.join("firetower-worker (1)");
        let said = awkward.join("said");
        tokio::fs::write(
            &helper,
            format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > {}\n", quoted(&said)),
        )
        .await
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700))
                .await
                .unwrap();
        }

        let server = Askpass::start(
            Credential {
                username: "u".into(),
                secret: "s".into(),
            },
            &helper,
        )
        .await
        .unwrap();
        let bridge = server.env()[0].1.clone();

        let checked = tokio::process::Command::new("/bin/sh")
            .arg("-n")
            .arg(&bridge)
            .output()
            .await
            .unwrap();
        assert!(
            checked.status.success(),
            "the bridge is not a script this shell can read: {}",
            String::from_utf8_lossy(&checked.stderr)
        );

        let ran = tokio::process::Command::new(&bridge)
            .arg("Password for 'https://x@example.com': ")
            .output()
            .await
            .unwrap();
        assert!(
            ran.status.success(),
            "the bridge did not run: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
        let args = tokio::fs::read_to_string(&said).await.unwrap();
        assert_eq!(
            args.lines().next(),
            Some("askpass"),
            "git's prompt has to arrive after our own subcommand: {args:?}"
        );
    }

    /// **The modes are set here, not inherited from whatever umask is in
    /// force.**
    ///
    /// `tempfile`'s `tempdir()` creates a directory with `0o777 & !umask` —
    /// documented upstream, and measured at **0755** against 3.27.0 under the
    /// usual `022`. `bind` makes the socket the same way. Two comments in this
    /// file used to claim 0700 by construction and both were wrong: the only
    /// thing between the provider key and every other account on the machine
    /// was a umask nobody sets deliberately. Under `002`, common in CI images,
    /// the socket is group-writable — and connecting to a unix socket needs
    /// only the write bit. Demonstrated at `0777`: a second local account read
    /// the key straight off the socket.
    ///
    /// **Asserted as exact bits, which is what makes this test an
    /// instrument.** A test that connected and got the key would pass on a
    /// 0777 socket too. And exact equality cannot be satisfied by a narrow
    /// ambient umask the way `& 0o077 == 0` could: the old code produced
    /// `0o777 & !umask` for both, which is never `0o600` for the socket at any
    /// umask a machine could actually run under. So this fails on the old
    /// construction wherever it is run, rather than only where the umask is
    /// wide.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_directory_and_the_socket_are_shut_to_everybody_else() {
        use std::os::unix::fs::PermissionsExt;

        let mode = |path: &Path| {
            std::fs::symlink_metadata(path)
                .unwrap()
                .permissions()
                .mode()
                & 0o7777
        };

        // What the replaced construction yields in this process's umask,
        // reported alongside any failure so the bits can be read against the
        // environment that produced them rather than guessed at.
        let inherited = tempfile::Builder::new()
            .prefix("firetower-cred-canary-")
            .tempdir()
            .unwrap();
        let inherited = mode(inherited.path());

        let served = Served::start(|_| "s3cret".to_string()).await.unwrap();
        let script = served.script("provider-key", "echo hi").await.unwrap();

        assert_eq!(
            mode(served.path()),
            0o700,
            "the credential directory is reachable by somebody else (a plain tempdir here is {inherited:o})"
        );
        // Not merely "nothing for other" — nothing for the group either. The
        // worker's group is not a trust boundary.
        assert_eq!(
            mode(served.socket()),
            0o600,
            "the credential socket is connectable by somebody else (a plain tempdir here is {inherited:o})"
        );
        assert_eq!(
            mode(&script),
            0o700,
            "the key command is readable by somebody else"
        );
    }

    /// **A connection accepted before teardown cannot answer after it.**
    ///
    /// The accept loop was tracked and the task serving each connection was
    /// not, so a connection already accepted when the server was dropped went
    /// on to hand over the credential — after the directory had been removed.
    /// The lifetime of the key has to be the session's, which is the whole
    /// claim this arrangement makes.
    #[tokio::test]
    async fn a_connection_accepted_before_teardown_cannot_answer_after_it() {
        let served = Served::start(|_| "s3cret".to_string()).await.unwrap();
        let socket = served.socket().to_path_buf();

        // Accepted, and deliberately not asked anything yet.
        let mut early = UnixStream::connect(&socket).await.unwrap();

        // **The canary.** A second connection, opened after `early` and
        // answered, is proof the loop has already taken `early` off the
        // backlog and handed it to a task — the accept order is the connect
        // order. Without this the assertion below would pass on a server that
        // had never accepted anything at all.
        assert_eq!(
            ask(&socket.display().to_string(), "key").await.unwrap(),
            "s3cret",
            "the server never answered, so this test proves nothing"
        );

        drop(served);

        // The peer is gone, so the write may fail outright or succeed into a
        // socket nobody is reading. Either is fine; what must not happen is
        // a key coming back.
        early.write_all(b"key\n").await.ok();
        early.flush().await.ok();
        let mut got = String::new();
        BufReader::new(early).read_line(&mut got).await.ok();
        assert!(
            !got.contains("s3cret"),
            "the credential outlived the server that was holding it: {got:?}"
        );
    }

    /// Every character a path can hold and a shell can misread.
    #[test]
    fn a_path_becomes_one_shell_word() {
        assert_eq!(quoted(Path::new("/tmp/plain")), "'/tmp/plain'");
        assert_eq!(
            quoted(Path::new("/tmp/with (1)/and a space")),
            "'/tmp/with (1)/and a space'"
        );
        assert_eq!(
            quoted(Path::new("/tmp/$HOME;rm -rf /")),
            "'/tmp/$HOME;rm -rf /'"
        );
        // The one character single quotes cannot hold: closed, escaped,
        // reopened.
        assert_eq!(quoted(Path::new("/tmp/it's")), "'/tmp/it'\\''s'");
    }

    #[tokio::test]
    async fn the_socket_goes_away_with_the_server() {
        let credential = Credential {
            username: "u".into(),
            secret: "s".into(),
        };
        let path;
        {
            let server = Askpass::start(credential, Path::new("/nonexistent"))
                .await
                .unwrap();
            path = server.path().to_path_buf();
            assert!(path.join("sock").exists());
        }
        assert!(!path.exists(), "the credential socket outlived its command");
    }
}
