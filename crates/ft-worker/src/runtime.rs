//! The agents this machine can run, and where they came from.
//!
//! Each agent is fetched as the standalone binary its publisher ships — Claude
//! Code and Kimi Code from their own download services, Codex from its GitHub
//! releases — and kept under the worker's state directory, one per version:
//!
//! ```text
//! <state>/agents/claude-code/2.1.0/bin/claude
//! <state>/agents/codex/0.154.0/bin/codex
//! <state>/agents/codex/0.154.0/bin/codex-code-mode-host
//! <state>/agents/kimi/2.1.1/bin/kimi
//! ```
//!
//! Codex is two binaries, and both of them are Codex — see `CODE_MODE_HOST`.
//!
//! Not through npm. All three publish an npm package and all three were
//! installed from it once, which made Node a requirement of every machine a
//! worker ran on — and Node is exactly the thing people install through a
//! version manager, into a directory only their interactive shell knows
//! about. A worker started by sshd or launchd never saw it. A binary in a
//! directory this module chose needs nothing on the machine but `curl` and
//! `tar`, and is found by the `PATH` the worker builds itself.
//!
//! **Nothing here touches a credential.** Installing a binary and signing it
//! in are separate acts, and only the first happens on this machine: what an
//! agent authenticates with is held by the control plane and handed over per
//! session.

use anyhow::{bail, Context, Result};
use ft_core::Agent;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::process::Command;

/// The variable, and the value, that stops an agent replacing itself.
///
/// Claude Code's binary checks for a newer one and swaps itself out unless told
/// not to. The version a session runs is the one this worker installed and the
/// one the Agents screen shows, so it is told not to. Codex has no such switch
/// and ignores the variable, which is the right thing for it to do.
pub const NO_SELF_UPDATE: (&str, &str) = ("DISABLE_AUTOUPDATER", "1");

/// Where installed agents live, under the worker's own state directory.
pub fn root(state: &Path) -> PathBuf {
    state.join("agents")
}

/// One agent this machine has, and which copy answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub kind: Agent,
    pub version: String,
    /// The directory holding its executable.
    pub bin: PathBuf,
}

/// Everything Firetower has installed here.
///
/// Reads the directory rather than remembering: an operator who deleted one by
/// hand is telling us something, and a record that disagreed with the disk
/// would be worse than no record.
pub async fn installed(state: &Path) -> Vec<Installed> {
    let mut out = Vec::new();
    for kind in Agent::all() {
        if let Some(one) = newest(state, kind).await {
            out.push(one);
        }
    }
    out
}

/// The newest version of one agent, if any is here.
pub async fn newest(state: &Path, kind: Agent) -> Option<Installed> {
    let dir = root(state).join(directory(kind));
    let mut entries = tokio::fs::read_dir(&dir).await.ok()?;

    let mut versions: Vec<String> = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name().to_string_lossy().to_string();
        // A fetch that was interrupted leaves its scratch directory behind,
        // and that is not a version.
        if name.starts_with('.') {
            continue;
        }
        if entry.file_type().await.map(|t| t.is_dir()).unwrap_or(false) {
            versions.push(name);
        }
    }

    versions.sort_by_key(|v| version_order(v));
    let version = versions.pop()?;
    let bin = dir.join(&version).join("bin");
    tokio::fs::metadata(&bin).await.ok()?;

    Some(Installed { kind, version, bin })
}

/// Numeric where it can be, so `0.10.0` sorts after `0.9.0`.
fn version_order(version: &str) -> Vec<u64> {
    version
        .split(['.', '-'])
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect()
}

/// The `PATH` a process should have to find these.
///
/// **Appended, never prepended.** A machine that has its own `claude` — a
/// version manager, a build somebody pinned, a package the operator installed
/// — keeps using it, and ours answers only when nothing else does. Prepending
/// would silently override a choice somebody made deliberately.
pub async fn path_with_agents(state: &Path) -> std::ffi::OsString {
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&existing).collect();

    for one in installed(state).await {
        dirs.push(one.bin);
    }

    std::env::join_paths(dirs).unwrap_or(existing)
}

/// Give a command the agents this machine has.
pub async fn with_agents(command: &mut Command, state: &Path) {
    command.env("PATH", path_with_agents(state).await);
}

/// Fetch one, into a directory named for the version it turned out to be.
///
/// Installed beside whatever is already there rather than over it: a fetch
/// that fails half way leaves the working copy alone, and going back to the
/// previous version is a directory that is still sitting there.
pub async fn install(state: &Path, kind: Agent, version: Option<&str>) -> Result<Installed> {
    if !kind.installable() {
        bail!("{} is not something Firetower installs", kind.label());
    }

    let platform = Platform::here()?;

    let dir = root(state).join(directory(kind));
    tokio::fs::create_dir_all(&dir)
        .await
        .with_context(|| format!("making {}", dir.display()))?;

    // Into a scratch directory first, then renamed once it is whole.
    let staging = dir.join(".installing");
    let _ = tokio::fs::remove_dir_all(&staging).await;
    let bin = staging.join("bin");
    tokio::fs::create_dir_all(&bin)
        .await
        .with_context(|| format!("making {}", bin.display()))?;

    let fetched = match kind {
        Agent::ClaudeCode => fetch_claude(&bin, &platform, version).await,
        Agent::Codex => fetch_codex(&bin, &platform, version).await,
        Agent::KimiCode => fetch_kimi(&bin, &platform, version).await,
        Agent::CursorAgent => fetch_cursor(&bin, &platform, version).await,
        Agent::Pi => fetch_pi(&bin, &platform, version).await,
        Agent::Shell => unreachable!("refused above"),
    };
    if let Err(e) = fetched {
        let _ = tokio::fs::remove_dir_all(&staging).await;
        return Err(e).with_context(|| format!("installing {}", kind.label()));
    }

    // What it says it is, from the binary itself, rather than what was asked
    // for: `latest` does not say what it resolved to, and a directory called
    // `latest` would be a lie the day after.
    let version = version_of(
        &bin.join(kind.command()),
        kind.env(),
        kind.probe_patience().max(INSTALL_PATIENCE),
    )
    .await
    .or_else(|| version.map(str::to_string))
    .unwrap_or_else(|| "unknown".to_string());

    let home = dir.join(&version);
    let _ = tokio::fs::remove_dir_all(&home).await;
    tokio::fs::rename(&staging, &home)
        .await
        .with_context(|| format!("moving {} into place", kind.label()))?;

    Ok(Installed {
        kind,
        version,
        bin: home.join("bin"),
    })
}

/// Remove every copy of one.
pub async fn remove(state: &Path, kind: Agent) -> Result<()> {
    let dir = root(state).join(directory(kind));
    match tokio::fs::remove_dir_all(&dir).await {
        Ok(()) => Ok(()),
        // Already gone is the wanted state.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("removing {}", dir.display())),
    }
}

/// The directory name for an agent. Stable, and never the label.
fn directory(kind: Agent) -> &'static str {
    match kind {
        Agent::ClaudeCode => "claude-code",
        Agent::Codex => "codex",
        Agent::Shell => "shell",
        Agent::KimiCode => "kimi",
        Agent::CursorAgent => "cursor-agent",
        Agent::Pi => "pi",
    }
}

// ── the machine ──────────────────────────────────────────────────────

/// What this machine is, in the two words a publisher's download URL wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Platform {
    os: Os,
    arch: Arch,
    /// Linux with musl rather than glibc. Claude Code ships a separate build
    /// for it; Codex ships musl for every Linux and does not care.
    musl: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Os {
    Darwin,
    Linux,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arch {
    X86_64,
    Aarch64,
}

impl Platform {
    fn here() -> Result<Self> {
        let os = match std::env::consts::OS {
            "macos" => Os::Darwin,
            "linux" => Os::Linux,
            other => bail!("no agent build is published for {other}"),
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => Arch::X86_64,
            "aarch64" => Arch::Aarch64,
            other => bail!("no agent build is published for {other}"),
        };
        let musl = os == Os::Linux
            && (cfg!(target_env = "musl")
                && !Path::new("/lib/x86_64-linux-gnu").exists()
                && !Path::new("/lib/aarch64-linux-gnu").exists()
                && !Path::new("/lib64/ld-linux-x86-64.so.2").exists()
                || Path::new("/lib/libc.musl-x86_64.so.1").exists()
                || Path::new("/lib/libc.musl-aarch64.so.1").exists());
        Ok(Self { os, arch, musl })
    }

    /// How Claude Code's download service names this machine.
    fn claude(&self) -> String {
        let arch = match self.arch {
            Arch::X86_64 => "x64",
            Arch::Aarch64 => "arm64",
        };
        match (self.os, self.musl) {
            (Os::Darwin, _) => format!("darwin-{arch}"),
            (Os::Linux, false) => format!("linux-{arch}"),
            (Os::Linux, true) => format!("linux-{arch}-musl"),
        }
    }

    /// How Kimi Code's download service names this machine.
    ///
    /// A `Result` where the others are infallible, because Kimi ships glibc
    /// only. Its own installer stops on musl rather than handing over a binary
    /// that cannot start, and saying so here is better than an install that
    /// succeeds and an agent that dies on first launch.
    fn kimi(&self) -> Result<String> {
        let arch = match self.arch {
            Arch::X86_64 => "x64",
            Arch::Aarch64 => "arm64",
        };
        match (self.os, self.musl) {
            (Os::Darwin, _) => Ok(format!("darwin-{arch}")),
            (Os::Linux, false) => Ok(format!("linux-{arch}")),
            (Os::Linux, true) => {
                bail!("Kimi Code publishes no musl build, so it cannot run on this machine")
            }
        }
    }

    /// How pi's release names this machine.
    ///
    /// A `Result` for the same reason Kimi's is: there is no musl build and
    /// none planned, so the refusal belongs before the download rather than
    /// after it, when the only evidence would be a binary that will not start.
    ///
    /// pi also publishes `windows-arm64` and `windows-x64`, as `.zip` rather
    /// than `.tar.gz`. Neither is reachable from here — [`Platform::here`]
    /// refuses any OS but macOS and Linux before this is called — so the
    /// archive extension is not a variable.
    fn pi(&self) -> Result<&'static str> {
        match (self.os, self.arch, self.musl) {
            (Os::Darwin, Arch::Aarch64, _) => Ok("darwin-arm64"),
            (Os::Darwin, Arch::X86_64, _) => Ok("darwin-x64"),
            (Os::Linux, Arch::Aarch64, false) => Ok("linux-arm64"),
            (Os::Linux, Arch::X86_64, false) => Ok("linux-x64"),
            (Os::Linux, _, true) => {
                bail!("pi publishes no musl build, so it cannot run on this machine")
            }
        }
    }

    /// How Codex's release names this machine: a Rust target triple.
    fn codex(&self) -> &'static str {
        match (self.os, self.arch) {
            (Os::Darwin, Arch::Aarch64) => "aarch64-apple-darwin",
            (Os::Darwin, Arch::X86_64) => "x86_64-apple-darwin",
            (Os::Linux, Arch::Aarch64) => "aarch64-unknown-linux-musl",
            (Os::Linux, Arch::X86_64) => "x86_64-unknown-linux-musl",
        }
    }
}

// ── Claude Code ──────────────────────────────────────────────────────

/// Where each of them publishes itself.
///
/// In `ft-core` rather than here because the control plane asks the same
/// services what the newest version is, so it can say when a host is behind
/// one — and two copies of an address is how the two come to disagree about
/// where an agent comes from. The layout each one serves is documented there.
use ft_core::releases::{
    looks_like_a_version, version_in, CLAUDE_RELEASES, KIMI_RELEASES, PI_RELEASES,
};

/// The build shipped with, and the digests checked by hand for it.
///
/// Cursor publishes no checksum manifest — Claude and Kimi both serve one and
/// are verified against it, and this is the reason Cursor cannot be. So these
/// four were computed from the archives this version of Firetower was tested
/// against, and a fetch of *this* build still has to match them.
///
/// **A floor, not a lock.** It used to be a lock: anything but this build was
/// refused outright, which made the one-click update refuse every update and
/// left the fleet on whatever was current the day the branch was written. A
/// newer build that Cursor's own installer names is fetched over TLS and taken
/// on that alone — which is already how Codex arrives, for the same reason and
/// with the same publisher to trust.
const CURSOR_BUILD: &str = "2026.09.28-64d2043";
const CURSOR_DOWNLOADS: &str = "https://downloads.cursor.com/lab";

async fn fetch_cursor(bin: &Path, platform: &Platform, version: Option<&str>) -> Result<()> {
    // Newest when nobody says, which is what every other agent here does. The
    // pin is the fallback rather than the default: installing the build this
    // was written against would make a fresh host behind on the day it was
    // added, and the Agents screen would be right to say so.
    let newest = match version {
        Some(_) => None,
        None => text(ft_core::releases::CURSOR_INSTALLER)
            .await
            .ok()
            .as_deref()
            .and_then(ft_core::releases::cursor_build_in),
    };
    let build = version.or(newest.as_deref()).unwrap_or(CURSOR_BUILD);
    let pinned = build == CURSOR_BUILD;
    let (os, arch, expected) = match (platform.os, platform.arch, platform.musl) {
        (Os::Darwin, Arch::Aarch64, _) => (
            "darwin",
            "arm64",
            "c0d7e9cd2e62438610b886d3439907dc1f98c2923b07b3a41416cc919aaf53c7",
        ),
        (Os::Darwin, Arch::X86_64, _) => (
            "darwin",
            "x64",
            "3efe0dff2f3d92a1e8139e33fef182801556b57ed50a6afd7bac19c4fad09549",
        ),
        (Os::Linux, Arch::X86_64, false) => (
            "linux",
            "x64",
            "6e4cd936a4866b8a77c50ff51a564460d715772fabc477a01aa0f0455d9559f0",
        ),
        (Os::Linux, Arch::Aarch64, false) => (
            "linux",
            "arm64",
            "c737599b27d3d8d6743c72b487204e335f3a8ea2fdbaf18302ee207a646ffd8d",
        ),
        _ => bail!("Cursor Agent has no verified archive for this platform"),
    };
    let archive = bin.join(".cursor-agent-package.tar.gz");
    let url = format!("{CURSOR_DOWNLOADS}/{build}/{os}/{arch}/agent-cli-package.tar.gz");
    download(&url, &archive).await?;
    // Only the shipped build has a digest to be checked against; see
    // `CURSOR_BUILD`. A newer one is as verified as the connection that
    // carried it, and saying so here is better than a constant that implies
    // more than it does.
    if pinned {
        anyhow::ensure!(
            sha256_of(&archive).await? == expected,
            "Cursor Agent archive checksum mismatch"
        );
    }
    let output = Command::new("tar")
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(bin)
        .args(["--strip-components=1"])
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .context("unpacking Cursor Agent")?;
    anyhow::ensure!(
        output.status.success(),
        "Cursor Agent archive could not be unpacked: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    tokio::fs::remove_file(&archive).await?;
    let agent = bin.join("cursor-agent");
    anyhow::ensure!(
        tokio::fs::metadata(&agent).await?.is_file(),
        "Cursor Agent archive has no launcher"
    );
    executable(&agent).await
}

/// pi, from its GitHub release.
///
/// **Pinned, not tracked.** Every other agent here installs whatever is newest
/// when nobody names a version. pi does not: it ships breaking changes in minor
/// releases, and a harness that moves under a running fleet changes what every
/// session does. The control plane still asks what the newest release is, so
/// the Agents screen can say a host is behind — which it will, on purpose, the
/// day after pi publishes one.
///
/// **A directory, not a binary.** The archive holds `pi` beside `native/`,
/// `assets/`, `theme/`, `export-html/` and `photon_rs_bg.wasm`, and the binary
/// will not start without them. All of it goes into `bin/`, which is the
/// directory appended to a session's `PATH` — the same shape Cursor Agent's
/// vendor package already installs in, and the staging rename moves a tree.
///
/// The published `SHA256SUMS` covers the archives themselves, so this verifies
/// before unpacking rather than after — the opposite of Kimi, whose manifest
/// names the bare binary.
async fn fetch_pi(bin: &Path, platform: &Platform, version: Option<&str>) -> Result<()> {
    let target = platform.pi()?;
    let version = version.unwrap_or(ft_core::releases::PI_VERSION);
    anyhow::ensure!(
        looks_like_a_version(version),
        "{version} is not a pi version"
    );
    let asset = format!("pi-{target}.tar.gz");
    let at = format!("{PI_RELEASES}/download/v{version}/");

    // The whole file, so a line for another platform cannot be mistaken for
    // ours and an error page cannot be mistaken for a digest.
    let sums = text(&format!("{at}SHA256SUMS"))
        .await
        .with_context(|| format!("asking pi {version} for its checksums"))?;
    let expected = sha256_in(&sums, &asset)
        .with_context(|| format!("pi {version} publishes no checksum for {asset}"))?;

    let archive = bin.join(".pi.tar.gz");
    download(&format!("{at}{asset}"), &archive).await?;
    anyhow::ensure!(
        sha256_of(&archive).await? == expected,
        "the pi download did not match its published checksum"
    );

    let output = Command::new("tar")
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(bin)
        // The archive holds one top-level `pi/` directory. Stripped, so its
        // contents land in `bin` itself and `bin/pi` is the binary rather than
        // `bin/pi/pi` — which is on nobody's `PATH`.
        .args(["--strip-components=1"])
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .context("unpacking pi")?;
    anyhow::ensure!(
        output.status.success(),
        "the pi download could not be unpacked: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    tokio::fs::remove_file(&archive).await?;

    let agent = bin.join("pi");
    anyhow::ensure!(
        tokio::fs::metadata(&agent).await.is_ok_and(|m| m.is_file()),
        "the pi download has no pi binary in it"
    );

    // Beside the binary, and so inside the directory named for the version —
    // which is what pins the gate to the pi it was written against. The hook
    // it registers and the dialog it opens are pi's API, not ours, and a
    // worker that installs a second pi version installs a second gate with it
    // rather than sharing one.
    tokio::fs::write(bin.join(APPROVAL_EXTENSION), APPROVAL_GATE)
        .await
        .context("writing pi's approval gate beside it")?;

    executable(&agent).await
}

/// The extension every pi is launched with, and the only thing that stops pi
/// running a tool without asking.
///
/// pi has no host-approval protocol: nothing in its RPC layer asks a client
/// whether a tool may run, and its own SECURITY.md says it has no sandbox on
/// purpose. The gate is an extension registering pi's blocking `tool_call`
/// hook — see `ft_worker::pi` for the half that answers it.
///
/// Installed beside the binary the way Codex's code-mode host is, and for the
/// same reason: it is the copy that belongs to *this* version of the agent.
pub const APPROVAL_EXTENSION: &str = "ft-approve.ts";

/// The gate itself, built into this worker.
///
/// Shipped rather than fetched. It is Firetower's half of the arrangement, it
/// has to match the code in `ft_worker::pi` that answers it, and the two go
/// out of date together or not at all.
pub const APPROVAL_GATE: &str = include_str!("../assets/ft-approve.ts");

/// One file's digest out of a `SHA256SUMS`.
///
/// `<digest>  <name>` per line, the GNU coreutils shape. Strict about both
/// halves: a digest read out of an HTML error page, or taken from the wrong
/// line, is a verification that passes while verifying nothing.
fn sha256_in(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (digest, file) = line.split_once("  ")?;
        let digest = digest.trim();
        (file.trim() == name && digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| digest.to_ascii_lowercase())
    })
}

/// Kimi Code, from its download service.
///
/// Kimi also publishes an npm package, and this used to install that. It
/// should not have: Node is the requirement this module exists to avoid, and
/// a worker started by launchd or sshd sees none of the version manager a
/// person installed Node into — so the install failed on exactly the machines
/// that most needed it to work. Kimi ships a single-file binary per platform,
/// which is what its own installer fetches and what this fetches now.
///
/// The published checksum is of the *bare* binary rather than the tarball, so
/// the order here is unpack first and verify second. The tarball is worth the
/// extra step: 62MB compressed against 188MB unpacked.
async fn fetch_kimi(bin: &Path, platform: &Platform, version: Option<&str>) -> Result<()> {
    let target = platform.kimi()?;

    let version = match version {
        Some(v) => v.to_string(),
        None => {
            let said = text(&format!("{KIMI_RELEASES}/latest"))
                .await
                .context("asking which Kimi Code is newest")?;
            let said = said.trim().to_string();
            if !looks_like_a_version(&said) {
                bail!("the download service did not answer with a version: {said:.60}");
            }
            said
        }
    };
    let base = format!("{KIMI_RELEASES}/binaries/{version}");

    let manifest = text(&format!("{base}/manifest.json"))
        .await
        .with_context(|| format!("reading the manifest for Kimi Code {version}"))?;
    let manifest: serde_json::Value =
        serde_json::from_str(&manifest).context("the manifest is not JSON")?;
    let expected = manifest
        .get("platforms")
        .and_then(|p| p.get(&target))
        .and_then(|p| p.get("checksum"))
        .and_then(|c| c.as_str())
        .with_context(|| format!("Kimi Code {version} is not published for {target}"))?
        .to_string();

    let scratch = bin.join(".unpack");
    tokio::fs::create_dir_all(&scratch).await?;
    let asset = format!("kimi-code-{target}.tar.gz");
    let archive = scratch.join(&asset);
    let unpacked = async {
        download(&format!("{base}/{asset}"), &archive).await?;
        untar(&archive, &scratch).await?;
        let _ = tokio::fs::remove_file(&archive).await;
        find_binary(&scratch, "kimi", &target)
            .await
            .context("the tarball had no binary in it")
    }
    .await
    .with_context(|| format!("downloading Kimi Code {version}"));

    let unpacked = match unpacked {
        Ok(found) => found,
        Err(e) => {
            let _ = tokio::fs::remove_dir_all(&scratch).await;
            return Err(e);
        }
    };

    let actual = sha256_of(&unpacked).await?;
    if actual != expected {
        let _ = tokio::fs::remove_dir_all(&scratch).await;
        bail!("Kimi Code {version} did not match its published checksum");
    }

    let installed = bin.join(ft_core::Agent::KimiCode.command());
    tokio::fs::rename(&unpacked, &installed)
        .await
        .with_context(|| format!("moving {} into place", unpacked.display()))?;
    let _ = tokio::fs::remove_dir_all(&scratch).await;

    executable(&installed).await
}

async fn fetch_claude(bin: &Path, platform: &Platform, version: Option<&str>) -> Result<()> {
    let version = match version {
        Some(v) => v.to_string(),
        None => {
            let said = text(&format!("{CLAUDE_RELEASES}/latest"))
                .await
                .context("asking which Claude Code is newest")?;
            let said = said.trim().to_string();
            if !looks_like_a_version(&said) {
                bail!("the download service did not answer with a version: {said:.60}");
            }
            said
        }
    };

    let manifest = text(&format!("{CLAUDE_RELEASES}/{version}/manifest.json"))
        .await
        .with_context(|| format!("reading the manifest for Claude Code {version}"))?;
    let manifest: serde_json::Value =
        serde_json::from_str(&manifest).context("the manifest is not JSON")?;
    let name = platform.claude();
    let expected = manifest
        .get("platforms")
        .and_then(|p| p.get(&name))
        .and_then(|p| p.get("checksum"))
        .and_then(|c| c.as_str())
        .with_context(|| format!("Claude Code {version} is not published for {name}"))?
        .to_string();

    let target = bin.join("claude");
    download(
        &format!("{CLAUDE_RELEASES}/{version}/{name}/claude"),
        &target,
    )
    .await
    .with_context(|| format!("downloading Claude Code {version}"))?;

    let actual = sha256_of(&target).await?;
    if actual != expected {
        bail!("Claude Code {version} did not match its published checksum");
    }

    executable(&target).await
}

// ── Codex ────────────────────────────────────────────────────────────

use ft_core::releases::CODEX_RELEASES;

/// The sidecar Codex runs its tools through, and the second half of Codex.
///
/// What Codex calls Code Mode: every file it reads, every edit it makes and
/// every command it runs goes through this process, which `codex` spawns from
/// beside its own executable. Where it is missing Code Mode **fails closed** —
/// the session starts, signs in and answers, and cannot touch the repository —
/// which is harder to recognise than an agent that refuses to start, because
/// everything about it looks like it is working.
///
/// The release publishes it as its own asset rather than inside the CLI's, so
/// installing `codex` alone installs a Codex that can talk and not work.
pub const CODE_MODE_HOST: &str = "codex-code-mode-host";

async fn fetch_codex(bin: &Path, platform: &Platform, version: Option<&str>) -> Result<()> {
    let target = platform.codex();
    fetch_codex_binary(bin, target, version, "codex").await?;

    // The host pinned to the CLI that will spawn it rather than asked for by
    // `latest` a second time: the two speak a handshake to each other, and two
    // `latest` requests either side of a release would fetch halves of
    // different ones. Only where the CLI would not say its version does this
    // fall back to asking for the newest.
    let installed = version_of(
        &bin.join("codex"),
        Agent::Codex.env(),
        Agent::Codex.probe_patience().max(INSTALL_PATIENCE),
    )
    .await;
    fetch_codex_binary(
        bin,
        target,
        version.or(installed.as_deref()),
        CODE_MODE_HOST,
    )
    .await
}

/// One binary out of a Codex release, installed under its plain name.
async fn fetch_codex_binary(
    bin: &Path,
    target: &str,
    version: Option<&str>,
    name: &str,
) -> Result<()> {
    let asset = format!("{name}-{target}.tar.gz");
    let url = match version {
        // Codex tags its releases `rust-v<version>`.
        Some(v) => format!("{CODEX_RELEASES}/download/rust-v{v}/{asset}"),
        None => format!("{CODEX_RELEASES}/latest/download/{asset}"),
    };

    // One scratch directory per asset, so the only thing the search below can
    // find is the thing this download unpacked. Shared, `codex` and
    // `codex-code-mode-host` are each other's near misses.
    let scratch = bin.join(format!(".unpack-{name}"));
    let _ = tokio::fs::remove_dir_all(&scratch).await;
    tokio::fs::create_dir_all(&scratch).await?;
    let archive = scratch.join(&asset);
    download(&url, &archive)
        .await
        .with_context(|| format!("downloading {name}"))?;
    untar(&archive, &scratch)
        .await
        .with_context(|| format!("unpacking {name}"))?;
    let _ = tokio::fs::remove_file(&archive).await;

    let found = find_binary(&scratch, name, target).await;
    let Some(found) = found else {
        let _ = tokio::fs::remove_dir_all(&scratch).await;
        bail!("the Codex release for {target} had no {name} in it");
    };

    let installed = bin.join(name);
    tokio::fs::rename(&found, &installed)
        .await
        .with_context(|| format!("moving {} into place", found.display()))?;
    let _ = tokio::fs::remove_dir_all(&scratch).await;

    executable(&installed).await
}

/// The executable in an unpacked release.
///
/// Each Codex asset holds one file, named for its target. Looked for by name
/// first and by being the only file second, so a release that renames it
/// still installs.
async fn find_binary(dir: &Path, name: &str, target: &str) -> Option<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(here) = pending.pop() {
        let Ok(mut entries) = tokio::fs::read_dir(&here).await else {
            continue;
        };
        while let Ok(Some(entry)) = entries.next_entry().await {
            let path = entry.path();
            match entry.file_type().await {
                Ok(t) if t.is_dir() => pending.push(path),
                Ok(t) if t.is_file() => files.push(path),
                _ => {}
            }
        }
    }
    pick_binary(&files, name, target)
}

fn pick_binary(files: &[PathBuf], name: &str, target: &str) -> Option<PathBuf> {
    let named = |wanted: &str| {
        files
            .iter()
            .find(|f| f.file_name().is_some_and(|n| n == wanted))
            .cloned()
    };
    named(&format!("{name}-{target}"))
        .or_else(|| named(name))
        .or_else(|| {
            files
                .iter()
                .find(|f| {
                    f.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(name) && !n.ends_with(".sigstore"))
                })
                .cloned()
        })
        .or_else(|| (files.len() == 1).then(|| files[0].clone()))
}

// ── the tools this uses ──────────────────────────────────────────────

/// Fetch a URL to a file.
///
/// `curl` rather than an HTTP client compiled in: it is on the list of things
/// a machine needs anyway, it knows the machine's proxies and certificates
/// without being told, and it keeps a TLS stack out of a binary whose job is
/// tmux and git.
///
/// **`stdin` is nulled deliberately.** `tokio`'s `output()` leaves stdin
/// inherited, and when the caller is the worker daemon that is the frame pipe
/// from the control plane. Nothing here has a use for it.
async fn download(url: &str, to: &Path) -> Result<()> {
    let output = Command::new("curl")
        .args(["-fsSL", "--retry", "3", "-o"])
        .arg(to)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .context("running curl — is it installed on this machine?")?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        bail!(
            "{url}: {}",
            said.lines().last().unwrap_or("curl said nothing").trim()
        );
    }
    Ok(())
}

/// Fetch a URL as text.
async fn text(url: &str) -> Result<String> {
    let output = Command::new("curl")
        .args(["-fsSL", "--retry", "3", url])
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .context("running curl — is it installed on this machine?")?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        bail!(
            "{url}: {}",
            said.lines().last().unwrap_or("curl said nothing").trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

async fn untar(archive: &Path, into: &Path) -> Result<()> {
    let output = Command::new("tar")
        .arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(into)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .context("running tar — is it installed on this machine?")?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        bail!(
            "{}",
            said.lines().last().unwrap_or("tar said nothing").trim()
        );
    }
    Ok(())
}

async fn sha256_of(path: &Path) -> Result<String> {
    let bytes = tokio::fs::read(path)
        .await
        .with_context(|| format!("reading {}", path.display()))?;
    Ok(format!("{:x}", Sha256::digest(&bytes)))
}

async fn executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .await
            .with_context(|| format!("marking {} executable", path.display()))?;
    }
    Ok(())
}

/// What a binary says its version is, from `--version`.
///
/// Claude Code says `2.1.0 (Claude Code)`; Codex says `codex-cli 0.154.0`. The
/// first word that looks like a version is the answer for both, and for
/// whatever either prints next year.
/// How long an install may wait for the binary it just unpacked to answer.
///
/// **The first execution of a newly written binary is not a cheap thing on
/// macOS, and it is not the page cache.** pi's release is an ad-hoc signed
/// Mach-O — `Signature=adhoc`, `linker-signed`, no Developer ID, and
/// `spctl --assess` rejects it — whose code directory carries **25,107 page
/// hashes over 103 MB**. The kernel validates all of them the first time that
/// inode is executed, and caches the result against the vnode afterwards. An
/// install writes a fresh inode every time, so it pays that cost every time —
/// on a host seeing pi for the first time and on one that has had it for
/// months.
///
/// Four readings, and the ratio between them is what settles the mechanism:
///
/// | machine | wall | our CPU |
/// |---|---|---|
/// | worker, loaded | 21.5 s | 0.3 s |
/// | laptop at load 115 | 22.4 s | 0.49 s |
/// | the same laptop at load 2.7 | 5.6 s | 0.21 s |
/// | second run of the same inode | 0.38 s | — |
///
/// Twenty seconds of wall clock against half a second of our own CPU is not
/// this process reading a file; it is `syspolicyd` and the kernel doing it
/// elsewhere, and what that work competes with is everything else on the host.
/// So the cost is **per inode** — a fresh copy of content this machine has run
/// before still pays it — and its *size* is set by how busy the machine is.
///
/// An earlier version of this comment said "nothing is in the page cache".
/// That was the natural guess, and it is wrong: a wrong reason is worse than
/// none, because the next person sizes against it. It also nearly went wrong a
/// second way — an install on an idle machine completes in eight seconds end
/// to end, so ten seconds was enough here right up until somebody ran it on a
/// busy host.
///
/// **Sixty seconds, which is about 2.7× the worst reading.** Sized for a busy
/// host, because a worker installing agents usually is one. The ceiling is the
/// control plane's `fleet::INSTALL_TIMEOUT` — **300 s**, not the thirty
/// `fleet::PROBE_TIMEOUT` gives a probe, because installing is not probing —
/// so this takes a fifth of that budget and leaves the rest for the fetch,
/// which is the part that varies with the host's line.
///
/// Why it has to fit rather than fall through: `install` reads the version
/// **out of the binary** to name the directory it lands in, and at ten seconds
/// that read timed out on every macOS install. The fallback chain then named
/// the directory from whatever was *asked for*, or `unknown` when nothing
/// was — which is the comment four lines above the call being false, and
/// Cursor Agent's `unknown` directory arriving by another road. The chain
/// stays; it should just not be load-bearing.
///
/// An agent that needs longer still says so — see
/// [`ft_core::Agent::probe_patience`] — and the greater of the two applies, so
/// no agent's install gets *less* patience than it had.
const INSTALL_PATIENCE: std::time::Duration = std::time::Duration::from_secs(60);

async fn version_of(
    binary: &Path,
    env: &[(&str, &str)],
    patience: std::time::Duration,
) -> Option<String> {
    let output = tokio::time::timeout(
        patience,
        Command::new(binary)
            .arg("--version")
            .env(NO_SELF_UPDATE.0, NO_SELF_UPDATE.1)
            // What the agent needs to answer at all — see `Agent::env`. Asked
            // here as well as in `agents::probe`, because this answer names
            // the directory the install lands in: without it Cursor went into
            // one called `unknown` and then read as not installed.
            .envs(env.iter().copied())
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
    version_in(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn nothing_installed_is_an_empty_answer_rather_than_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(installed(dir.path()).await.is_empty());
        assert!(newest(dir.path(), Agent::ClaudeCode).await.is_none());
    }

    /// A machine's own copy wins. Ours is the fallback, which is why it goes on
    /// the end.
    #[tokio::test]
    async fn our_copies_are_appended_so_the_machines_own_still_wins() {
        let dir = tempfile::tempdir().unwrap();
        let bin = root(dir.path())
            .join("claude-code")
            .join("2.1.0")
            .join("bin");
        tokio::fs::create_dir_all(&bin).await.unwrap();

        let path = path_with_agents(dir.path()).await;
        let dirs: Vec<_> = std::env::split_paths(&path).collect();

        assert_eq!(
            dirs.last().map(|p| p.as_path()),
            Some(bin.as_path()),
            "ours must be last, or it overrides a binary somebody chose"
        );
        assert!(dirs.len() > 1, "the existing PATH has to survive");
    }

    /// `0.10.0` is newer than `0.9.0`, whatever the alphabet says.
    #[tokio::test]
    async fn the_newest_version_is_the_numerically_largest() {
        let dir = tempfile::tempdir().unwrap();
        for v in ["0.9.0", "0.10.0", "0.2.0"] {
            tokio::fs::create_dir_all(root(dir.path()).join("codex").join(v).join("bin"))
                .await
                .unwrap();
        }
        // And a fetch that never finished is not a version.
        tokio::fs::create_dir_all(root(dir.path()).join("codex").join(".installing"))
            .await
            .unwrap();

        let newest = newest(dir.path(), Agent::Codex).await.unwrap();
        assert_eq!(newest.version, "0.10.0");
    }

    /// Removing what is not there is success: the wanted state is "absent".
    #[tokio::test]
    async fn removing_something_absent_is_fine() {
        let dir = tempfile::tempdir().unwrap();
        remove(dir.path(), Agent::Codex).await.unwrap();
    }

    #[tokio::test]
    async fn a_shell_is_not_something_we_fetch() {
        let dir = tempfile::tempdir().unwrap();
        let refused = install(dir.path(), Agent::Shell, None).await;
        assert!(refused.is_err(), "there is nothing to fetch for a shell");
    }

    #[test]
    fn the_version_is_read_out_of_whatever_the_binary_prints() {
        assert_eq!(version_in("2.1.0 (Claude Code)").as_deref(), Some("2.1.0"));
        assert_eq!(version_in("codex-cli 0.154.0").as_deref(), Some("0.154.0"));
        assert_eq!(
            version_in("v1.2.3-beta.1\n").as_deref(),
            Some("1.2.3-beta.1")
        );
        assert_eq!(version_in("no version here"), None);
    }

    #[test]
    fn each_publisher_is_asked_in_its_own_words() {
        let mac = Platform {
            os: Os::Darwin,
            arch: Arch::Aarch64,
            musl: false,
        };
        assert_eq!(mac.claude(), "darwin-arm64");
        assert_eq!(mac.codex(), "aarch64-apple-darwin");
        assert_eq!(mac.kimi().unwrap(), "darwin-arm64");
        assert_eq!(mac.pi().unwrap(), "darwin-arm64");

        let debian = Platform {
            os: Os::Linux,
            arch: Arch::X86_64,
            musl: false,
        };
        assert_eq!(debian.claude(), "linux-x64");
        assert_eq!(debian.codex(), "x86_64-unknown-linux-musl");
        assert_eq!(debian.kimi().unwrap(), "linux-x64");
        assert_eq!(debian.pi().unwrap(), "linux-x64");

        let alpine = Platform {
            os: Os::Linux,
            arch: Arch::Aarch64,
            musl: true,
        };
        assert_eq!(alpine.claude(), "linux-arm64-musl");
        // Kimi ships glibc only, and an install that succeeded here would be
        // a binary that cannot start.
        assert!(alpine.kimi().is_err());
        // pi publishes no musl build either, and refuses before the download
        // rather than after it.
        let refused = alpine.pi().unwrap_err().to_string();
        assert!(refused.contains("musl"), "{refused}");
    }

    /// The digest for one asset, out of a published `SHA256SUMS`.
    ///
    /// Strict about both halves on purpose: a digest taken off the wrong line,
    /// or read out of an HTML error page, is a verification that passes while
    /// verifying nothing.
    #[test]
    fn a_checksum_is_read_for_the_asset_it_names_and_no_other() {
        let sums = "\
ab0e8903c835ef4631e341049cefb4fd713cd1aaf6a5a3bb783a4b0d7f637d6e  pi-1.8.0-source.tar.gz
d5e34f47eea56ec0aad6ef1a3bebb7256dc33392cae5b642f51a35a8443604c4  pi-darwin-arm64.tar.gz
acb943e33e71fe6f4db786f869724d3f43fa20dccac5d6b6b7e0d7461831a2f0  pi-linux-x64.tar.gz
";
        assert_eq!(
            sha256_in(sums, "pi-darwin-arm64.tar.gz").as_deref(),
            Some("d5e34f47eea56ec0aad6ef1a3bebb7256dc33392cae5b642f51a35a8443604c4")
        );
        assert_eq!(sha256_in(sums, "pi-windows-x64.zip"), None);
        assert_eq!(
            sha256_in("<!DOCTYPE html><html>no</html>", "pi-linux-x64.tar.gz"),
            None
        );
        // Something the right length that is not hex is not a digest either.
        let bogus = format!("{}  pi-linux-x64.tar.gz", "z".repeat(64));
        assert_eq!(sha256_in(&bogus, "pi-linux-x64.tar.gz"), None);
    }

    #[test]
    fn the_binary_in_a_release_is_found_by_name_then_by_being_alone() {
        let named = vec![
            PathBuf::from("/x/README"),
            PathBuf::from("/x/codex-aarch64-apple-darwin"),
        ];
        assert_eq!(
            pick_binary(&named, "codex", "aarch64-apple-darwin"),
            Some(PathBuf::from("/x/codex-aarch64-apple-darwin"))
        );

        let alone = vec![PathBuf::from("/x/whatever")];
        assert_eq!(
            pick_binary(&alone, "codex", "aarch64-apple-darwin"),
            Some(PathBuf::from("/x/whatever"))
        );

        let nothing: Vec<PathBuf> = vec![];
        assert_eq!(pick_binary(&nothing, "codex", "aarch64-apple-darwin"), None);
    }
}
