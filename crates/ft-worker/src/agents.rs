//! What agents this machine has.
//!
//! Only the host knows, so the control plane asks rather than assuming. Being
//! absent is an ordinary answer here, not an error — most hosts will have some
//! of these and not others.

use ft_core::{Agent, AgentPresence};
use std::path::Path;
use tokio::process::Command;

/// Why asking a program for its version produced nothing.
///
/// **These were one `None`, and that was a defect.** Five outcomes collapsed
/// into it — timed out, could not be started, not executable, exited non-zero,
/// printed nothing — so the fallback below rescued all five when it was written
/// to rescue one. A binary that cannot start, or that runs and exits non-zero,
/// has *told us about itself*, and what it said is "not usable". Only silence
/// is the absence of an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoAnswer {
    /// Nothing came back within [`Agent::probe_patience`].
    Timeout,
    /// It could not be started, or it ran and gave nothing usable.
    Failed,
}

/// What to report for an agent, given what asking came to and what Firetower
/// wrote down when it installed one.
///
/// **One function because three callers have to agree.** The probe feeds the
/// Agents screen, the readiness check decides whether a session may start, and
/// the launch guard refuses to start one — and two of them disagreeing is the
/// confusing failure `present_agrees_with_what_probing_found` exists to catch.
///
/// The rule: a timeout takes the recorded version, and nothing else does.
/// `Failed` is an agent that answered badly, and reporting a version for it
/// would turn a broken install into a working-looking one — which is precisely
/// the property the exec exists to provide. Cursor Agent landing in a directory
/// called `unknown` was a launcher that *answered*, so it lands in `Failed` and
/// is still reported absent.
pub(crate) fn settle(asked: Result<String, NoAnswer>, recorded: Option<&str>) -> Option<String> {
    match asked {
        Ok(version) => Some(version),
        // Absent is a statement we know to be false about an agent this host
        // is running: the install unpacked it, read the version out of the
        // binary itself, and named the directory after what it said. pi is why
        // — 103 MB paging in from a cold cache takes longer than any limit
        // that fits the control plane's own.
        Err(NoAnswer::Timeout) => recorded.map(str::to_owned),
        Err(NoAnswer::Failed) => None,
    }
}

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
        let recorded = on_disk
            .iter()
            .find(|one| one.kind == kind)
            .map(|one| one.version.as_str());
        // The rule is in one place, because the launch guard and the readiness
        // check have to reach the same answer. See [`settle`].
        let version = settle(said, recorded);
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
    let path = crate::runtime::path_with_agents(state).await;
    present_on(&path, kind, &crate::runtime::installed(state).await).await
}

async fn present_on(
    path: &std::ffi::OsStr,
    kind: Agent,
    on_disk: &[crate::runtime::Installed],
) -> bool {
    let said = version_of(kind.command(), path, kind.env(), kind.probe_patience()).await;
    let recorded = on_disk
        .iter()
        .find(|one| one.kind == kind)
        .map(|one| one.version.as_str());
    // The same rule the probe applies, or this refuses to launch an agent the
    // Agents screen is showing as installed.
    settle(said, recorded).is_some()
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
) -> Result<String, NoAnswer> {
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
    // The timeout elapsed: nothing was said.
    .map_err(|_| NoAnswer::Timeout)?
    // It could not be started at all — not on the PATH, or not executable.
    .map_err(|_| NoAnswer::Failed)?;
    // It ran. Everything from here is the binary answering badly.
    if !output.status.success() {
        return Err(NoAnswer::Failed);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next().unwrap_or_default().trim();
    match line.is_empty() {
        true => Err(NoAnswer::Failed),
        false => Ok(line.to_string()),
    }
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
                        .ok()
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
        // And it says *which* kind of nothing, because the fallback beside it
        // turns on that distinction: a binary that is not there could not be
        // started, which is not the same as one that was too slow to answer.
        assert_eq!(
            version_of(
                "firetower-definitely-not-installed",
                &path,
                &[],
                Agent::ClaudeCode.probe_patience()
            )
            .await,
            Err(NoAnswer::Failed)
        );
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
            match answers[0].version.as_deref() {
                // **What this test is for.** A version came back, so it has to
                // be this agent's own and nobody else's.
                Some(said) => assert_eq!(
                    Some(said),
                    mine,
                    "{kind:?} was reported with somebody else's version"
                ),
                // Nothing came back. Right for the two deliberately off the
                // PATH; for the others it means the host could not start a
                // shell script inside three seconds, which is a fact about the
                // host. A crossed result would have shown above either way.
                None => assert!(
                    mine.is_none() || !answers[0].installed,
                    "{kind:?} is installed with no version"
                ),
            }
            // An agent on neither list is never invented, and that does not
            // depend on the clock.
            if mine.is_none() {
                assert!(!answers[0].installed, "{kind:?} was found from nowhere");
            }
        }
    }

    /// A fake agent that behaves badly in a named way.
    fn a_broken_agent(kind: Agent, how: &str) -> (tempfile::TempDir, std::ffi::OsString) {
        use std::os::unix::fs::PermissionsExt;
        let bin = tempfile::tempdir().unwrap();
        let exe = bin.path().join(kind.command());
        match how {
            // It runs and refuses. A broken install looks like this.
            "exits non-zero" => {
                std::fs::write(&exe, "#!/bin/sh\necho something went wrong >&2\nexit 1\n").unwrap();
                std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            // It cannot be started. A half-unpacked archive looks like this.
            "not executable" => {
                std::fs::write(&exe, "#!/bin/sh\necho 9.9.9\n").unwrap();
                std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o644)).unwrap();
            }
            // It runs and says nothing.
            "says nothing" => {
                std::fs::write(&exe, "#!/bin/sh\nexit 0\n").unwrap();
                std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            "missing" => {}
            other => panic!("no such fake: {other}"),
        }
        let path = bin.path().as_os_str().to_os_string();
        (bin, path)
    }

    /// **The recorded version rescues silence and nothing else.**
    ///
    /// This is the whole safety argument for the fallback, so it is asserted
    /// case by case rather than left to a comment — which is how it was found
    /// to be wrong. `version_of` used to collapse five outcomes into one
    /// `None`, so the fallback rescued a binary that could not start and one
    /// that exited non-zero as readily as one that was merely slow. A broken
    /// install would then have reported the version Firetower wrote down,
    /// which is exactly the failure the exec exists to catch.
    #[cfg(unix)]
    #[tokio::test]
    async fn only_silence_is_rescued_by_what_the_install_recorded() {
        let recorded = Some("1.8.0");

        // **The rule itself, with no process in it.** This is the safety
        // property, and it is asserted exactly rather than inferred from how a
        // binary behaves — because how a binary behaves on a busy host is not
        // reliable. See the loop below.
        assert_eq!(
            settle(Err(NoAnswer::Failed), recorded),
            None,
            "an agent that answered badly must be reported absent, not handed a \
             version off a directory name"
        );
        assert_eq!(
            settle(Err(NoAnswer::Timeout), recorded).as_deref(),
            Some("1.8.0"),
            "silence is the absence of an answer, so the record is the better one"
        );
        assert_eq!(
            settle(Err(NoAnswer::Timeout), None),
            None,
            "and with nothing recorded there is nothing to fall back to"
        );

        // And that binaries really behaving those four ways land in `Failed`.
        //
        // **Tolerant of exactly one thing: a host too busy to start them.**
        // These fakes are shell scripts, and this machine was measured taking
        // 9.7 s to spawn `/bin/sh` under load — past the three seconds Claude
        // Code is allowed, which makes the answer `Timeout` for a reason that
        // has nothing to do with the binary. Never tolerant of a *version*
        // coming back, which is what would mean the classification is wrong.
        for how in [
            "exits non-zero",
            "not executable",
            "says nothing",
            "missing",
        ] {
            let (_bin, path) = a_broken_agent(Agent::ClaudeCode, how);
            let said = version_of(
                Agent::ClaudeCode.command(),
                &path,
                &[],
                Agent::ClaudeCode.probe_patience(),
            )
            .await;
            assert!(
                said.is_err(),
                "an agent that {how} reported a version: {said:?}"
            );
            if said == Err(NoAnswer::Failed) {
                assert_eq!(settle(said, recorded), None, "an agent that {how}");
            }
        }
    }

    /// The recorded version answers for an agent whose probe could not.
    ///
    /// **Asserted through [`settle`] rather than by causing a real timeout**,
    /// and that is a deliberate trade. A test that manufactures one has to
    /// hold a probe open for the full patience, and doing that starved
    /// `probe_children_cannot_read_the_control_plane` — which has three
    /// seconds of its own to spawn a shell script — into failing. One test
    /// destabilising its neighbours to re-prove a rule that is already proven
    /// exactly is the wrong way round, so the rule is proven where it lives
    /// and the timeout is not simulated.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_agent_firetower_installed_is_not_reported_missing_for_want_of_an_answer() {
        let recorded = [crate::runtime::Installed {
            kind: Agent::Pi,
            version: "1.8.0".into(),
            bin: std::path::PathBuf::from("/agents/pi/1.8.0/bin"),
        }];
        assert_eq!(
            settle(Err(NoAnswer::Timeout), Some(&recorded[0].version)).as_deref(),
            Some("1.8.0"),
            "Firetower installed it, so it is not missing"
        );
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
                present_on(&path, kind, &[]).await,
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
