//! What agents this machine has.
//!
//! Only the host knows, so the control plane asks rather than assuming. Being
//! absent is an ordinary answer here, not an error — most hosts will have some
//! of these and not others.

use ft_core::{Agent, AgentPresence};
use std::path::Path;
use tokio::process::Command;

/// Ask every kind for its version. Missing binaries simply report absent.
///
/// `state` is where this worker keeps things, because agents it installed live
/// under it — and one of those answering is as good as one the machine came
/// with. Which of them answered is the version reported.
pub async fn probe(state: &Path) -> Vec<AgentPresence> {
    let path = crate::runtime::path_with_agents(state).await;
    probe_on(&path, &crate::runtime::installed(state).await).await
}

/// What each agent says, asked all at once.
///
/// **Concurrently, which it was not.** The probes ran one after another, so a
/// cycle cost the sum of five agents rather than the slowest of them — and the
/// control plane bounds the whole cycle at thirty seconds. One agent that takes
/// twenty of those seconds leaves the other four sharing ten, which is a budget
/// that gets tighter with every harness added. Asking in parallel makes a cycle
/// cost its slowest member instead, and these are five independent questions
/// about five different binaries.
async fn probe_on(
    path: &std::ffi::OsStr,
    on_disk: &[crate::runtime::Installed],
) -> Vec<AgentPresence> {
    futures::future::join_all(Agent::all().into_iter().map(|kind| async move {
        let said = version_of(kind.command(), path, kind.env(), kind.probe_patience()).await;
        // **What Firetower put there, when asking does not answer in time.**
        //
        // A probe that times out used to report the agent absent, which is a
        // statement we know to be false: the install unpacked it, read its
        // version out of the binary itself, and named the directory after what
        // it said. pi is why this matters — a 103 MB binary paging in from a
        // cold cache can take longer than any limit that fits the control
        // plane's own — and the answer it replaces is a host being told it
        // does not have an agent it is running.
        //
        // **Only ever reached on a timeout, and that is why the probe is not
        // weakened by it.** The instinct is that a fallback makes this question
        // answerable without asking. It does not: an agent that is genuinely
        // missing, or whose file is not executable, fails to *spawn* — an
        // error, not a timeout — and still reports absent. So does one that
        // runs and exits non-zero. The property the exec exists for therefore
        // survives: Cursor Agent landing in a directory called `unknown`, and
        // then reading as not installed, was a launcher that **answered** and
        // said the wrong thing, not one that was slow.
        //
        // What this does give up is narrow and worth knowing: an agent
        // Firetower installed whose binary is present but *hung* now reports
        // its recorded version rather than absent. A hung binary and a cold
        // one cannot be told apart from out here, today's answer for both is
        // false, and a launch still fails loudly if the agent cannot run.
        let recorded = || {
            on_disk
                .iter()
                .find(|one| one.kind == kind)
                .map(|one| one.version.clone())
        };
        let version = said.or_else(recorded);
        let installed = version.is_some();

        // Only worth asking if it's there at all.
        let (logged_in, account) = if installed {
            signed_in(kind, path).await
        } else {
            (None, None)
        };

        AgentPresence {
            kind,
            installed,
            version,
            logged_in,
            account,
        }
    }))
    .await
}

/// Whether one agent is on this machine at all.
///
/// The same question [`probe`] answers for every kind, asked about one — for
/// the moment before a launch, where the alternative to knowing is starting a
/// process that isn't there and reporting it as an agent that never woke up.
pub async fn present(state: &Path, kind: Agent) -> bool {
    present_on(&crate::runtime::path_with_agents(state).await, kind).await
}

async fn present_on(path: &std::ffi::OsStr, kind: Agent) -> bool {
    version_of(kind.command(), path, kind.env(), kind.probe_patience())
        .await
        .is_some()
}

/// Whether an agent is signed in, and as whom.
///
/// `(None, None)` means it offers no way to ask — the honest answer then is
/// that nobody knows until a session runs.
async fn signed_in(kind: Agent, path: &std::ffi::OsStr) -> (Option<bool>, Option<String>) {
    let Some(args) = kind.auth_status_command() else {
        return (None, None);
    };

    let Ok(Ok(output)) = tokio::time::timeout(
        // The same binary and the same kind of question as `version_of`, so
        // the same answer about how long it may take.
        kind.probe_patience(),
        Command::new(kind.command())
            .args(args)
            .env("PATH", path)
            .envs(kind.env().iter().copied())
            // Tokio output inherits stdin: here it is the control-plane pipe.
            // A probe must neither read frames nor change its shared fd flags.
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    else {
        return (None, None);
    };

    let text = String::from_utf8_lossy(&output.stdout);
    let Ok(status) = serde_json::from_str::<serde_json::Value>(&text) else {
        // It answered in a shape we don't recognise, which is not the same as
        // answering "no". Saying we can't tell is the truthful reading.
        return (None, None);
    };

    let logged_in = status.get("loggedIn").and_then(|v| v.as_bool());

    // Enough to tell which account a host will spend against, without copying
    // the whole payload into our own model.
    let account = match (
        status.get("email").and_then(|v| v.as_str()),
        status.get("subscriptionType").and_then(|v| v.as_str()),
    ) {
        (Some(email), Some(plan)) => Some(format!("{email} · {plan}")),
        (Some(email), None) => Some(email.to_string()),
        _ => None,
    };

    (logged_in, account.filter(|_| logged_in == Some(true)))
}

/// `claude --version` and friends. `None` means it isn't on the path.
///
/// Deliberately does not say whether the agent is *authenticated*: none of
/// these offer a non-interactive way to ask, and inferring it from their
/// credential files means depending on a format that is theirs to change.
async fn version_of(
    program: &str,
    path: &std::ffi::OsStr,
    env: &[(&str, &str)],
    patience: std::time::Duration,
) -> Option<String> {
    let output = tokio::time::timeout(
        patience,
        Command::new(program)
            .arg("--version")
            .env("PATH", path)
            // What the agent needs to answer at all — see `Agent::env`.
            // Without it Cursor asks a locked keychain and says nothing.
            .envs(env.iter().copied())
            // Tokio output inherits stdin: here it is the control-plane pipe.
            // A probe must neither read frames nor change its shared fd flags.
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() {
        return None;
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Probe children must not read the daemon's control-plane pipe. Run the
    /// probe in a separate test process so its real stdin is safely disposable.
    #[cfg(unix)]
    #[tokio::test]
    async fn probe_children_cannot_read_the_control_plane() {
        use std::io::{BufRead, Write};
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Command as Process, Stdio};

        const CHILD: &str = "FIRETOWER_PROBE_STDIN_TEST";
        const FRAME: &str = "control-plane-frame\n";
        if let Some(mode) = std::env::var_os(CHILD) {
            let path = std::env::var_os("FIRETOWER_PROBE_TEST_PATH").unwrap();
            if mode == "version" {
                assert_eq!(
                    version_of("claude", &path, &[], Agent::ClaudeCode.probe_patience())
                        .await
                        .as_deref(),
                    Some("1.0.0")
                );
            } else if mode == "readiness" {
                let root = tempfile::tempdir().unwrap();
                let result = crate::readiness::check(root.path(), Some(Agent::ClaudeCode)).await;
                assert!(result
                    .checks
                    .iter()
                    .any(|c| c.name == "Claude Code" && c.available));
            } else {
                assert_eq!(signed_in(Agent::ClaudeCode, &path).await.0, Some(true));
            }
            let mut untouched = String::new();
            std::io::stdin().lock().read_line(&mut untouched).unwrap();
            assert_eq!(untouched, FRAME, "the probe consumed a control-plane frame");
            return;
        }

        let bin = tempfile::tempdir().unwrap();
        let exe = bin.path().join("claude");
        std::fs::write(&exe, "#!/bin/sh\nread -r ignored\nif [ \"$1\" = --version ]; then echo 1.0.0; else echo '{\"loggedIn\":true}'; fi\n").unwrap();
        std::fs::set_permissions(exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        for mode in ["version", "auth", "readiness"] {
            let mut child = Process::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "agents::tests::probe_children_cannot_read_the_control_plane",
                    "--nocapture",
                ])
                .env(CHILD, mode)
                .env("FIRETOWER_PROBE_TEST_PATH", bin.path())
                .env("PATH", bin.path())
                .env("SHELL", "")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(FRAME.as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "{mode} probe: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[tokio::test]
    async fn a_missing_binary_is_an_answer_not_a_failure() {
        let path = std::env::var_os("PATH").unwrap_or_default();
        assert!(version_of(
            "firetower-definitely-not-installed",
            &path,
            &[],
            Agent::ClaudeCode.probe_patience()
        )
        .await
        .is_none());
    }

    /// A PATH holding exactly one agent, which answers at once.
    ///
    /// The real ones are not asked: whether a machine has them is not the
    /// question, and a cold `claude --version` on a busy runner can take
    /// longer than the probe waits, which made the two answers disagree.
    #[cfg(unix)]
    fn one_fake_agent(kind: Agent) -> (tempfile::TempDir, std::ffi::OsString) {
        use std::os::unix::fs::PermissionsExt;
        let bin = tempfile::tempdir().unwrap();
        let exe = bin.path().join(kind.command());
        std::fs::write(&exe, "#!/bin/sh\necho 1.0.0\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = bin.path().as_os_str().to_os_string();
        (bin, path)
    }

    /// Several agents on one PATH, each with its own version.
    fn several_fake_agents(kinds: &[(Agent, &str)]) -> (tempfile::TempDir, std::ffi::OsString) {
        use std::os::unix::fs::PermissionsExt;
        let bin = tempfile::tempdir().unwrap();
        for (kind, version) in kinds {
            let exe = bin.path().join(kind.command());
            std::fs::write(&exe, format!("#!/bin/sh\necho {version}\n")).unwrap();
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = bin.path().as_os_str().to_os_string();
        (bin, path)
    }

    /// **Every agent gets exactly one answer, and it is its own.**
    ///
    /// The probes used to run one after another; they run at once now, because
    /// a cycle that cost the sum of five agents was measured against the
    /// control plane's thirty-second ceiling. That is a change to the probe
    /// path for every harness, and the failure it could introduce would be
    /// invisible: a crossed result reports which harness a host has
    /// *incorrectly*, and nothing downstream could tell.
    ///
    /// So this asserts the shape rather than the timing — one answer each, no
    /// duplicates, no omissions, and each version belonging to the agent it is
    /// reported for. Distinct versions per agent are what make a crossed
    /// result visible at all.
    #[cfg(unix)]
    #[tokio::test]
    async fn each_agent_gets_its_own_answer_when_they_are_asked_at_once() {
        let versions = [
            (Agent::ClaudeCode, "1.1.1"),
            (Agent::Codex, "2.2.2"),
            (Agent::KimiCode, "3.3.3"),
            // Cursor Agent and pi are deliberately absent from the PATH: one
            // slow or missing probe must not suppress or corrupt another's.
        ];
        let (_bin, path) = several_fake_agents(&versions);
        let found = probe_on(&path, &[]).await;

        assert_eq!(
            found.len(),
            Agent::all().len(),
            "one answer per agent, however they were asked"
        );
        for kind in Agent::all() {
            let answers: Vec<_> = found.iter().filter(|a| a.kind == kind).collect();
            assert_eq!(answers.len(), 1, "{kind:?} got {} answers", answers.len());
            let mine = versions.iter().find(|(k, _)| *k == kind).map(|(_, v)| *v);
            assert_eq!(
                answers[0].version.as_deref(),
                mine,
                "{kind:?} was reported with somebody else's version"
            );
            assert_eq!(answers[0].installed, mine.is_some(), "{kind:?}");
        }
    }

    /// The recorded version answers for an agent whose probe could not.
    ///
    /// Not a timeout here — nothing in a test should wait twenty seconds — but
    /// the same branch: a probe that produced no answer takes what the install
    /// wrote down, and only then. An agent with neither is still absent.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_agent_firetower_installed_is_not_reported_missing_for_want_of_an_answer() {
        let (_bin, path) = several_fake_agents(&[]);
        let recorded = vec![crate::runtime::Installed {
            kind: Agent::Pi,
            version: "1.8.0".into(),
            bin: std::path::PathBuf::from("/agents/pi/1.8.0/bin"),
        }];
        let found = probe_on(&path, &recorded).await;

        let pi = found.iter().find(|a| a.kind == Agent::Pi).unwrap();
        assert!(pi.installed, "Firetower installed it, so it is not missing");
        assert_eq!(pi.version.as_deref(), Some("1.8.0"));

        // And nothing is invented for the ones it did not install.
        for kind in Agent::all().into_iter().filter(|k| *k != Agent::Pi) {
            let other = found.iter().find(|a| a.kind == kind).unwrap();
            assert!(!other.installed, "{kind:?} was neither found nor recorded");
            assert_eq!(other.version, None);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn present_agrees_with_what_probing_found() {
        // The launch guard and the agents screen must never disagree — one
        // saying a host has an agent while the other refuses to start it is
        // the confusing failure this check exists to remove.
        let (_bin, path) = one_fake_agent(Agent::ClaudeCode);
        // Nothing recorded on disk, so every answer here comes from asking —
        // which is what makes this a check on the probe and not on the
        // fallback beside it.
        let found = probe_on(&path, &[]).await;

        for kind in Agent::all() {
            let probed = found.iter().find(|a| a.kind == kind).unwrap().installed;
            assert_eq!(
                probed,
                kind == Agent::ClaudeCode,
                "{kind:?} on the fake PATH"
            );
            assert_eq!(
                present_on(&path, kind).await,
                probed,
                "{kind:?} answered differently to the two questions"
            );
        }
    }

    #[tokio::test]
    async fn probing_reports_every_kind_whether_present_or_not() {
        // Absent is an ordinary answer: a row for every kind, whether or not
        // this machine has it. That is what lets the agents page say "not
        // installed here" rather than leaving a gap somebody has to interpret.
        // A state directory with nothing installed: the answer is still a row
        // per kind, from whatever the machine itself has.
        let empty = tempfile::tempdir().unwrap();
        let found = probe(empty.path()).await;
        assert_eq!(found.len(), Agent::all().len());
        for kind in Agent::all() {
            let seen = found.iter().find(|a| a.kind == kind).unwrap();
            assert_eq!(
                seen.installed,
                seen.version.is_some(),
                "{kind:?} should report a version exactly when it is installed"
            );
        }
    }
}
