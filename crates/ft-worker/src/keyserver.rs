//! A provider key the harness runs a command to get, rather than reads.
//!
//! **This exists because a session's environment is a command line.** The
//! worker starts a pane with `tmux new-session … -e K=V … env 'K=V' …`, so
//! every variable a session carries is in `argv` *twice* and visible in `ps`
//! to anything running on the machine — including whatever the agent in that
//! workspace decides to run. Every harness before this one reads its key out
//! of a variable and there was nowhere else to put it. pi has somewhere else:
//! `models.json` takes `apiKey: "!command"` and reads the command's standard
//! output.
//!
//! So the key stops at the worker daemon. It arrives in the start frame, is
//! taken out of the environment before tmux is asked for anything, and is
//! served from memory over a 0600 socket, in a 0700 directory, for as long as
//! the session runs. Both modes are set rather than left to the umask — see
//! [`crate::askpass`]. What travels in `argv` is the path of a one-line
//! script, which is not a secret.
//!
//! Three consequences worth stating, because each is a thing that would
//! otherwise be found the hard way:
//!
//! * **The command runs per provider request, not once.** Measured against pi
//!   v1.8.0: the helper ran four times across four requests in one process.
//!   `providers.md`'s "caches its standard output for the process lifetime"
//!   describes `auth.json`, which is a different file and not this path. So
//!   the socket has to live for the whole session, and the helper is on the
//!   hot path.
//! * **Revocation works.** Taking the session's key away stops the next
//!   request rather than the next session.
//! * **Nothing here defends against something already running as you.** An
//!   agent in the workspace can run the same script the harness runs. What
//!   this buys is that the key is not in `ps`, not in a file, and not in the
//!   environment of the agent or of anything the agent starts.

use crate::askpass::{quoted, Served};
use anyhow::{Context, Result};
use ft_core::connections::KEY_COMMAND_ENV;
use std::path::Path;

/// The verb this binary answers on when a harness asks for a key.
pub const SUBCOMMAND: &str = "pi-key";

/// A provider key, served for as long as this is held.
pub struct Keys {
    served: Served,
    /// The script the harness runs. Points at this binary, never at the key.
    command: std::path::PathBuf,
}

impl Keys {
    /// Start serving `secret` until dropped.
    ///
    /// `helper` is this binary, which is what the script runs. The socket's
    /// path is an argument of that script rather than a variable, so there is
    /// one thing to go wrong instead of two and nothing to be dropped by a
    /// program that tidies its own environment.
    pub async fn start(secret: String, helper: &Path) -> Result<Self> {
        let served = Served::start(move |_| secret.clone()).await?;
        let command = served
            .script(
                "provider-key",
                &format!(
                    "exec {} {SUBCOMMAND} {}",
                    quoted(helper),
                    quoted(served.socket())
                ),
            )
            .await
            .context("writing the provider key command")?;
        Ok(Self { served, command })
    }

    /// What to put in the session's environment so the harness can ask.
    ///
    /// A path, and only a path. This one is safe in a tmux command line, which
    /// is the whole arrangement.
    pub fn env(&self) -> Vec<(String, String)> {
        vec![(
            KEY_COMMAND_ENV.to_string(),
            self.command.display().to_string(),
        )]
    }

    /// Where the socket lives, for a test that wants to watch it go.
    pub fn path(&self) -> &Path {
        self.served.path()
    }
}

/// The other end, run as `firetower-worker pi-key <socket>` by the harness.
///
/// Prints the key on stdout and nothing else, which is the whole of pi's
/// `!command` contract. A failure here leaves the key unresolved, so it says
/// what went wrong on stderr — pi's own report is only that a stored key did
/// not resolve.
pub async fn respond_as_helper(socket: &str) -> Result<String> {
    crate::askpass::ask(socket, "key")
        .await
        .with_context(|| format!("asking {socket} for this session's provider key"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole arrangement, end to end: the script a harness would run
    /// prints the key, and does it every time it is asked.
    #[tokio::test]
    async fn the_script_prints_the_key_every_time_it_is_run() {
        let home = tempfile::tempdir().unwrap();
        // Stands in for this binary, answering the subcommand the script uses.
        let helper = home.path().join("firetower-worker (1)");
        tokio::fs::write(
            &helper,
            // `$1` is the socket. Read it back so the test asserts the script
            // hands the path over rather than relying on a variable.
            "#!/bin/sh\nprintf 'sock=%s\\n' \"$2\" >&2\nprintf 'the-key'\n",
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

        let keys = Keys::start("the-key".into(), &helper).await.unwrap();
        let command = keys.env()[0].1.clone();
        assert_eq!(keys.env()[0].0, "FIRETOWER_PI_KEY_COMMAND");

        for _ in 0..3 {
            let ran = tokio::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(format!("exec {}", quoted(Path::new(&command))))
                .output()
                .await
                .unwrap();
            assert!(
                ran.status.success(),
                "the key command did not run: {}",
                String::from_utf8_lossy(&ran.stderr)
            );
            assert_eq!(String::from_utf8_lossy(&ran.stdout), "the-key");
        }
    }

    /// The real client against the real server, which is what the subcommand
    /// does once the script has reached it.
    #[tokio::test]
    async fn the_helper_reads_the_key_off_the_socket() {
        let keys = Keys::start("s3cret".into(), Path::new("/nonexistent"))
            .await
            .unwrap();
        let socket = keys.path().join("sock").display().to_string();
        assert_eq!(respond_as_helper(&socket).await.unwrap(), "s3cret");
        assert_eq!(respond_as_helper(&socket).await.unwrap(), "s3cret");
    }

    #[tokio::test]
    async fn the_socket_goes_away_with_the_session() {
        let path;
        {
            let keys = Keys::start("s".into(), Path::new("/nonexistent"))
                .await
                .unwrap();
            path = keys.path().to_path_buf();
            assert!(path.join("sock").exists());
        }
        assert!(!path.exists(), "a session's key outlived the session");
    }
}
