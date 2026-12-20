//! The Firetower worker daemon.
//!
//! Reads frames from a stream, does the work, records what happened, and sends
//! it back. It has no idea whether the far end is a local pipe, an SSH tunnel or
//! a websocket — that indifference is the whole reason a laptop today and a
//! hosted control plane later can drive the identical binary.

use anyhow::{Context, Result};
use ft_core::{EventKind, SessionId, SessionStatus, Step};
use ft_proto::{Codec, CodecError, CreateWorkspace, Pty, ToServer, ToWorker, PROTOCOL_VERSION};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// How much of a directory is worth sending. A worktree with `node_modules` in
/// it has hundreds of thousands of entries and nobody reads past the first few.
const LISTING_LIMIT: usize = 500;

/// The most paths a search walks before it stops looking. A monorepo's index
/// is tens of thousands; past this the ranking is decided long before the walk
/// would finish.
const SEARCH_LIMIT: usize = 20_000;

/// Directories a filename search never descends into. Every one of them is
/// generated, and finding `index.js` four thousand times inside `node_modules`
/// is the same as finding it nowhere.
const UNSEARCHED: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    ".next",
    ".venv",
    "venv",
    "__pycache__",
    ".mypy_cache",
    ".pytest_cache",
    "vendor",
];

/// How much of a file goes in one frame.
///
/// Matched to the tunnels' chunk, and for the same reason: a frame that has
/// started writing cannot be overtaken, so the control lane's head start is
/// only ever as good as the largest bulk frame in front of it. At 256KB a
/// heartbeat could still wait out a quarter-megabyte on a slow line, which is
/// most of what the lane was meant to prevent.
const CHUNK: usize = 32 * 1024;

/// The most that comes down this pipe. Above it, the answer is a message
/// naming a better tool rather than a minute of stuttering terminals.
///
/// **Ten gigabytes, because the work people do here is not all source code.**
/// It was a hundred megabytes, which is a reasonable ceiling for a file out of
/// a repository and an absurd one for what a workspace with no repository in
/// it usually holds — a render, a capture, a dataset. One take of video goes
/// past the old limit, so the download that mattered most was the one that
/// could not happen.
///
/// What it costs is time rather than memory. Every hop is bounded: the worker
/// reads [`CHUNK`] at a time into a frame, the lanes out of here are bounded
/// channels, and the control plane holds four chunks. Nothing on the path
/// grows with the size of the file, so the honest reason for a limit at all is
/// that base64 over an SSH tunnel is a third slower than the wire, and
/// somebody should be told that before they wait twenty minutes rather than
/// after.
const MAX_DOWNLOAD: u64 = 10 * 1024 * 1_048_576;

/// The most an archive may hold, measured before compression.
///
/// Larger than [`MAX_DOWNLOAD`] on purpose, and it has to stay that way: this
/// counts what went *in*, and what comes out is the only thing that travels. A
/// directory of logs deflates by ten to one, so capping the input at the
/// output's limit would refuse downloads that would have been comfortable.
/// Video does not deflate and is refused by the size of the result instead.
///
/// It is also the guard on the *walk*. Checked as the walk goes rather than
/// afterwards, so a request for something absurd stops early instead of being
/// discovered once the worker has written the lot to its temporary file —
/// which is the difference between a refusal and filling somebody's disk.
const MAX_ARCHIVE: u64 = 20 * 1024 * 1_048_576;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, Mutex};

pub mod acp;
pub mod agentd;
pub mod agents;
pub mod approver;
pub mod askpass;
pub mod attach;
pub mod attachments;
pub mod capacity;
pub mod cgroup;
pub mod codex;
pub mod cursor;
pub mod describe;
pub mod docker;
pub mod entry;
pub mod first_run;
pub mod git;
pub mod history;
pub mod hooks;
pub mod kimi;
pub mod path;
pub mod plugins;
pub mod readiness;
pub mod redact;
pub mod runtime;
pub mod skills;
pub mod store;
pub mod strays;
pub mod structured;
pub mod tmux;
pub mod tunnel;

use git::GitRoot;
use store::Store;
use tmux::Tmux;

/// Everything a worker needs to do its job on one machine.
/// A checkout with its place on disk resolved.
struct Located {
    dest: PathBuf,
    slug: String,
    base: git::Base,
}

pub struct Worker {
    store: Store,
    git: GitRoot,
    /// Where this worker keeps everything, including the log a hook appends to.
    ///
    /// **One per machine, with no organisation in it, and that is correct
    /// rather than an oversight.** Nothing in this crate knows what an
    /// organisation is: a worker is told a session id and a workspace, every
    /// session on the machine shares this directory, this store and this
    /// tmux server, and an agent in one of them can reach another's
    /// checkouts.
    ///
    /// That is safe for exactly one reason — **a machine belongs to exactly
    /// one organisation**, so everything under here already belongs to the
    /// same tenant. It is enforced where a machine is added, in
    /// `ft_server::db::Db::machine_held_elsewhere`; if that check ever goes,
    /// this directory is the leak, and no `WHERE org_id` in the control plane
    /// is on the right side of the connection to stop it.
    root: PathBuf,
    /// The highest sequence number already sent to a control plane.
    ///
    /// A hook is a separate process appending to the same log, so events now
    /// arrive from two directions: this worker, and whatever the agent just
    /// did. One cursor, held across both, is what stops an event being sent
    /// twice or not at all.
    forwarded: Mutex<i64>,
    /// One terminal attachment per session, however many people are watching.
    attached: Mutex<HashMap<String, attach::Attachment>>,
    /// Sessions whose structured agent is being forwarded upward.
    ///
    /// Held so a second watcher does not double every line, and so closing a
    /// session stops the forwarding rather than leaving it talking to nobody.
    watching: Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
    /// Ports of this machine's sessions, reached over the pipe rather than the
    /// network. Still nothing listening here — see [`tunnel`].
    tunnels: std::sync::Arc<tunnel::Tunnels>,
    /// One queue per session for everything that goes *down* to its agent.
    ///
    /// Reaching an agent can take the full retry window — thirty seconds, see
    /// [`structured::tell_when_listening`] — and handled on the read loop that
    /// is thirty seconds in which this worker reads nothing for any session on
    /// the machine. With one agent per host nobody saw it. With a lead and its
    /// children sharing one, one wedged agent stalled its neighbours.
    ///
    /// A task per frame would get it off the loop and lose the other half:
    /// frames for one session have to arrive in the order they were sent,
    /// because that order is somebody typing. So it is a queue per session —
    /// the loop never waits, and within a session nothing overtakes anything.
    sending: Mutex<HashMap<String, mpsc::Sender<Sending>>>,
}

/// One frame on its way to a session's agent.
///
/// Carries the lane to complain on rather than borrowing one, so a queue
/// parked on an empty channel holds nothing: the outbound senders are what
/// `writing` waits on to know the worker has finished speaking.
struct Sending {
    frame: agentd::ToAgent,
    /// What this is, for the sentence a failure produces — "a turn", "an
    /// answer". Read by somebody looking at a log, so it reads as English.
    what: &'static str,
    out: Out,
}

/// How many frames may be queued for the control plane at once.
///
/// Anything that can produce more than this in one go has to run off the serve
/// loop — see [`takes_a_while`].
/// How often a worker says what its machine is doing.
///
/// Slow enough that `df` and `docker system df` cost nothing measurable, and
/// fast enough that a meter follows a build starting.
///
/// **One of these numbers is now a decision something waits on.** It used to
/// say here that none of them were — that they were drawn as meters that move
/// and nothing else — and that stopped being true when the control plane
/// began refusing a launch on a machine that is low on disk: `disk_total_mb`
/// and `disk_used_mb` are read in `create_session_as`, against a floor, and a
/// run is refused rather than started. So this cadence is load-bearing, and
/// making the reporting lazier would make that refusal decide on a reading
/// older than it looks. The rest of `Capacity` is still only ever drawn.
///
/// **Both numbers, not just the free space.** `disk_total_mb` decides which
/// of two refusals a person is given: a machine under the floor is one to
/// clear space on, and a machine whose *whole disk* is under the floor can
/// never pass it, which is a different sentence and a different remedy.
/// Reporting a total of zero — which `capacity.rs` does when it cannot read
/// the disk at all — is read as "unknown" and refuses nothing.
const REPORT_EVERY: std::time::Duration = std::time::Duration::from_secs(5);
/// How often to look for an agent that has rotated its own credential.
///
/// Kimi refreshes about every fifteen minutes, so a minute is plenty to catch
/// it well before the worktree can be reclaimed, and it is a hash of a small
/// file rather than anything that costs.
const CREDENTIALS_EVERY: std::time::Duration = std::time::Duration::from_secs(60);
/// How often to ask a provider what an account's plan has left.
///
/// Somebody else's API on a timer of our choosing, so the timer is slow: a
/// five-hour window does not move enough in ten minutes to be worth a request.
const LIMITS_EVERY: std::time::Duration = std::time::Duration::from_secs(600);

const OUTBOUND: usize = 1024;

/// How many frames may wait for one session's agent.
///
/// Each one is held for as long as its retry window, so a queue this deep is
/// a session nobody can have been typing at: thirty seconds a frame is two
/// hours of backlog. Bounded all the same, because the alternative is a
/// control plane that can grow this worker's memory by sending into a session
/// whose agent will never answer. Full is backpressure — the read loop waits,
/// which is the one case where waiting is the honest answer.
const SENDING: usize = 256;

/// How many control frames may wait. Small on purpose: they are tens of bytes
/// and a few a second, so a backlog here would mean something else is wrong.
const EXPRESS: usize = 256;

/// Everything the worker says, in two lanes.
///
/// One pipe carries every terminal, every event, every preview and every
/// download on this machine, and it is strictly ordered — so a heartbeat sent
/// behind thirty megabytes of a preview page arrives thirty megabytes later.
/// The control plane judges a host by whether it has heard from it in fifty
/// seconds, which makes "busy" and "dead" the same observation.
///
/// So the frames that answer for the connection's life, and the ones somebody
/// is actively waiting on — a summary, a commit, a pull request — go in a lane
/// of their own that the writer drains first. They are tiny and rare, so
/// nothing else is starved by letting them past.
///
/// Which lane a frame takes is decided here rather than at the call sites,
/// because every one of those already says what it is sending.
#[derive(Clone)]
pub struct Out {
    control: mpsc::Sender<ToServer>,
    bulk: mpsc::Sender<ToServer>,
}

impl Out {
    fn lane(&self, frame: &ToServer) -> &mpsc::Sender<ToServer> {
        if is_bulk(frame) {
            &self.bulk
        } else {
            &self.control
        }
    }

    pub async fn send(&self, frame: ToServer) -> Result<(), mpsc::error::SendError<ToServer>> {
        self.lane(&frame).send(frame).await
    }

    /// Two lanes, drained in that order by whoever holds the far ends.
    pub fn new(control: mpsc::Sender<ToServer>, bulk: mpsc::Sender<ToServer>) -> Self {
        Self { control, bulk }
    }

    /// Both lanes into one channel.
    ///
    /// For somewhere that only wants to see what came out — a test, or a fake
    /// worker standing in for a real one — where the ordering the lanes exist
    /// to produce is not what is being examined.
    pub fn merged(sender: mpsc::Sender<ToServer>) -> Self {
        Self {
            control: sender.clone(),
            bulk: sender,
        }
    }

    /// From a thread that is not the runtime's — a pty reader, which is
    /// blocking by nature.
    pub fn blocking_send(&self, frame: ToServer) -> Result<(), mpsc::error::SendError<ToServer>> {
        self.lane(&frame).blocking_send(frame)
    }
}

/// Whether this frame is somebody's bytes rather than the worker's answer.
///
/// Bulk is anything whose size is set by what a session is doing: a page being
/// served, a file being fetched, a terminal printing. Everything else is a
/// sentence about the machine and belongs in front of it.
fn is_bulk(frame: &ToServer) -> bool {
    matches!(
        frame,
        ToServer::TunnelData { .. }
            | ToServer::TunnelCredit { .. }
            | ToServer::FileChunk { .. }
            | ToServer::PtyOutput { .. }
    )
}

/// One agent, and where to put it.
///
/// A struct because these travel together and mean one thing: this agent, in
/// this directory, under this tmux session, with this environment. As
/// arguments they were an unlabelled row that two callers had to get in the
/// same order — and clippy was right that eight of them is too many.
struct Launch<'a> {
    id: &'a SessionId,
    path: &'a std::path::Path,
    tmux: &'a Tmux,
    env: &'a [(String, String)],
    agent: ft_core::Agent,
    prompt: &'a str,
    /// The profile's system prompt, or empty for a plain agent. Written to the
    /// workspace rather than carried in `env` — see [`agentd::persona_path`].
    persona: &'a str,
}

/// One setup script, and where it runs.
///
/// A struct for [`Launch`]'s reason: a session has two kinds of setup script
/// and one way of running them, so what differs between them travels together
/// and is labelled. See [`Worker::run_setup`].
struct Setup<'a> {
    /// What to run, under `sh -lc`.
    script: &'a str,
    /// The working directory. A repository's own checkout, or the workspace
    /// that holds all of them.
    at: &'a std::path::Path,
    /// Which script this is, as the step and any failure name it: a
    /// repository's slug, or `<name> environment`.
    ///
    /// A session can run three of these — two repositories and its project's
    /// environment — and they all tick off one step, so a failure that did not
    /// say which sends somebody to the host with ssh.
    whose: &'a str,
}

impl Worker {
    /// Open (or create) the worker's state under `root`.
    pub async fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        let store = Store::open(&root.join("worker.db")).await?;
        let latest = store.latest_seq().await.unwrap_or(0);

        // A sign-in that nobody finished leaves the directory it was going to
        // land in. The task that would have removed it dies with the worker,
        // so restarting is the only moment anything can.
        //
        // Safe to do wholesale: one of these is only interesting while the
        // process waiting on it is alive, and none of them is.
        let _ = tokio::fs::remove_dir_all(root.join("codex-login")).await;

        Ok(Self {
            store,
            git: GitRoot::new(&root),
            attached: Mutex::new(HashMap::new()),
            watching: Mutex::new(HashMap::new()),
            sending: Mutex::new(HashMap::new()),
            tunnels: std::sync::Arc::new(tunnel::Tunnels::new()),
            root,
            // Everything already in the log predates this connection. A
            // control plane that wants it asks, with `Resume`.
            forwarded: Mutex::new(latest),
        })
    }

    /// Serve frames until the stream closes.
    ///
    /// The handshake happens first and refuses a version mismatch loudly, since
    /// a silently incompatible worker is far worse than one that won't start.
    /// Speak frames until the control plane goes away.
    ///
    /// Takes `Arc<Self>` because the work a frame asks for does not happen on
    /// this loop — see below.
    pub async fn serve<R, W>(self: std::sync::Arc<Self>, reader: R, writer: W) -> Result<()>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let (mut inbound, mut outbound) = Codec::new(reader, writer).split();

        match inbound.read::<ToWorker>().await {
            Ok(ToWorker::Hello { protocol, .. }) if protocol == PROTOCOL_VERSION => {}
            Ok(ToWorker::Hello { protocol, .. }) => {
                anyhow::bail!(
                    "control plane speaks protocol {protocol}, this worker speaks {PROTOCOL_VERSION}"
                );
            }
            Ok(_) => anyhow::bail!("expected a Hello frame first"),
            Err(CodecError::Closed) => return Ok(()),
            Err(e) => return Err(e.into()),
        }

        // Asked here, on every handshake, rather than once at start-up: this
        // process is short-lived — one per control-plane connection — and the
        // answer can change under a long-lived container when a daemon is
        // restarted or an operator installs Docker on a host that had none.
        // Every reconnect is therefore a fresh answer rather than a cached one.
        let docker = crate::docker::state().await;
        tracing::info!(docker = %docker.summary(), "reporting what this machine can run");

        outbound
            .write(&ToServer::Hello {
                protocol: PROTOCOL_VERSION,
                worker_version: env!("CARGO_PKG_VERSION").to_string(),
                arch: std::env::consts::ARCH.to_string(),
                cpus: num_cpus(),
                // Zero when this machine cannot be measured, as the capacity report does.
                memory_mb: crate::capacity::memory().map_or(0, |(total, _)| total),
                docker,
            })
            .await?;

        // Everything the worker says goes through here. A terminal streams
        // output while we're still waiting on the next command, which a single
        // read-then-write loop can't express.
        let (control, mut express) = mpsc::channel::<ToServer>(EXPRESS);
        let (bulk, mut pending) = mpsc::channel::<ToServer>(OUTBOUND);
        let out = Out::new(control, bulk);

        // Draining is its own future, and that is not a tidiness point.
        //
        // It used to be a branch of the loop below, which made the loop both
        // the only thing that fills this channel and the only thing that
        // empties it. Any send from the loop — a `Pong`, a `Usage`, the
        // `TunnelOpened` for a preview — was therefore waiting on a drain that
        // could not happen until the send it was waiting on returned. Once the
        // channel filled, the worker went silent for good with the connection
        // still open and healthy-looking, and the control plane gave the host
        // up as dead fifty seconds later. A preview page load, which opens one
        // tunnel per request, filled it reliably.
        //
        // Joined rather than spawned so the bounds stay `Unpin` instead of
        // `Send + 'static`: two futures in one task are polled independently,
        // which is all this needs. A full channel is now backpressure — the
        // loop pauses, this drains, the loop resumes.
        let writing = async move {
            loop {
                // Control first, always. A `Pong` or a finished commit is tens
                // of bytes and comes a few times a second at most, so nothing
                // is starved by letting it past a preview that is mid-page.
                let frame = tokio::select! {
                    biased;
                    Some(frame) = express.recv() => frame,
                    Some(frame) = pending.recv() => frame,
                    else => break,
                };
                outbound
                    .write(&frame)
                    .await
                    .context("writing control-plane frame")?;
            }
            Ok::<(), anyhow::Error>(())
        };

        let serving = async move {
            // Owned here rather than outside, so that returning from this drops
            // the last sender and lets `writing` finish what is still queued.
            let out = out;

            // Work that is happening off this loop. Held so that a disconnect can
            // wait for it rather than dropping a half-built workspace on the floor.
            let mut running = tokio::task::JoinSet::new();

            // The last CPU reading for each workspace, so the next one can be a
            // rate. A cgroup counts CPU as a total since it was made, and a total
            // is not what anybody wants to see: two readings and the time between
            // them are what turn it into cores in use.
            //
            // Here rather than on `self` because it belongs to this connection. A
            // control plane that reconnects starts again from no history, and the
            // first report after that carries no rate rather than a wrong one.
            let mut cpu_seen: std::collections::HashMap<String, (u64, std::time::Instant)> =
                std::collections::HashMap::new();

            // Far enough in the past that the first tick reports rather than
            // waiting five seconds to say anything at all.
            let mut last_reported = std::time::Instant::now() - REPORT_EVERY;
            // The credential each live session last had, so a refresh is
            // noticed without collecting the same bytes every minute.
            let mut creds: std::collections::HashMap<String, String> =
                std::collections::HashMap::new();
            let mut last_creds = std::time::Instant::now() - CREDENTIALS_EVERY;
            let mut last_limits = std::time::Instant::now() - LIMITS_EVERY;

            loop {
                tokio::select! {
                    // Bias towards the timer: what the agent said about itself
                    // should reach the control plane before we go looking for more
                    // work. Draining is no longer a branch here — see `writing`.
                    biased;

                    // What the agent said about itself, through a hook, since we
                    // last looked.
                    _ = tokio::time::sleep(std::time::Duration::from_secs(1)) => {
                        if let Err(e) = self.forward_new_events(&out).await {
                            tracing::debug!("forwarding hook events: {e:#}");
                        }

                        // And what this machine is doing, rather less often.
                        //
                        // On the same tick because a second timer in this select
                        // would be a second thing to keep in step with it, and this
                        // is one comparison. Every five seconds is slow enough that
                        // `df` and `docker system df` cost nothing measurable and
                        // fast enough that a meter follows a build starting.
                        if last_reported.elapsed() >= REPORT_EVERY {
                            last_reported = std::time::Instant::now();
                            self.report_usage(&out, &mut cpu_seen).await;
                        }

                        // And whether any agent has rotated the credential it
                        // was lent. Checked while the session is alive because
                        // the home goes when the worktree does, and a reclaim
                        // does not wait to be asked.
                        if last_creds.elapsed() >= CREDENTIALS_EVERY {
                            last_creds = std::time::Instant::now();
                            self.return_rotated_credentials(&out, &mut creds).await;
                        }

                        // What each plan has left. Nothing waits on this — not
                        // a turn, and not this loop either.
                        if last_limits.elapsed() >= LIMITS_EVERY {
                            last_limits = std::time::Instant::now();
                            self.ask_about_limits(&out).await;
                        }
                    }

                    incoming = inbound.read::<ToWorker>() => {
                        let frame = match incoming {
                            Ok(f) => f,
                            Err(CodecError::Closed) => {
                                // Finish what is already under way before going
                                // quiet. Returning here instead would drop the
                                // tasks — and a workspace abandoned halfway through
                                // its clone is worse than one that finishes with
                                // nobody listening. What it says is written out as
                                // it says it, so a control plane that reconnects
                                // has it waiting in the log.
                                //
                                // Nothing is drained here any more: `writing` is
                                // running alongside this and carries on until the
                                // last sender is dropped, which is what returning
                                // does.
                                while running.join_next().await.is_some() {}
                                tracing::info!("control plane disconnected; sessions keep running");
                                return Ok(());
                            }
                            Err(CodecError::Malformed(e)) => {
                                // One bad frame shouldn't take down a worker that
                                // has live sessions on it — but swallowing it in a
                                // log nobody reads is how a session sits in
                                // `Starting` forever. Say it upward too.
                                tracing::warn!("ignoring malformed frame: {e}");
                                let _ = out
                                    .send(ToServer::Error {
                                        session_id: None,
                                        code: "MalformedFrame".into(),
                                        message: format!(
                                            "this worker couldn't read a frame — it is probably \
                                             older than the control plane: {e}"
                                        ),
                                    })
                                    .await;
                                continue;
                            }
                            Err(e) => return Err(anyhow::Error::from(e).context("reading control-plane frame")),
                        };

                        // Anything that takes real time runs on its own task.
                        //
                        // Handling it here instead means this loop stops: for as
                        // long as a workspace is being built, nothing is written
                        // out and nothing is read in. A repository that takes eight
                        // minutes to clone therefore made the worker mute and deaf
                        // for eight minutes — every event it recorded sat in the
                        // channel, the session looked frozen, and it could not even
                        // be told to stop. The connection stays perfectly healthy
                        // throughout, which is what makes it so hard to see.
                        if takes_a_while(&frame) {
                            let worker = self.clone();
                            let out = out.clone();
                            running.spawn(async move {
                                if let Err(e) = worker.handle(frame, &out).await {
                                    tracing::error!("{e:#}");
                                    let _ = out.send(ToServer::Error {
                                        session_id: None,
                                        code: "Internal".into(),
                                        message: format!("{e:#}"),
                                    }).await;
                                }
                            });
                            continue;
                        }

                        match self.handle(frame, &out).await {
                            Ok(true) => {}
                            Ok(false) => return Ok(()),
                            Err(e) => {
                                tracing::error!("{e:#}");
                                let _ = out.send(ToServer::Error {
                                    session_id: None,
                                    code: "Internal".into(),
                                    message: format!("{e:#}"),
                                }).await;
                            }
                        }
                    }
                }
            }
        };

        // Both, together, in this task. `writing` only ends once `serving` has
        // returned and dropped the last sender, so nothing queued is lost.
        tokio::try_join!(serving, writing)?;
        Ok(())
    }

    /// Returns `false` when the worker should stop serving.
    async fn handle(&self, frame: ToWorker, out: &Out) -> Result<bool> {
        match frame {
            ToWorker::Ping => out.send(ToServer::Pong).await?,

            ToWorker::Hello { .. } => {
                tracing::warn!("a second Hello arrived; ignoring it");
            }

            // Everything that happened since the control plane last looked.
            // This is what makes closing the laptop safe.
            ToWorker::Resume { since } => {
                let missed = self.store.events_since(since).await?;
                tracing::info!("replaying {} events after {since}", missed.len());
                for e in missed {
                    out.send(ToServer::Event {
                        seq: e.seq,
                        session_id: e.session_id,
                        kind: e.kind,
                        at: e.at,
                    })
                    .await?;
                }
            }

            ToWorker::CheckReadiness { req, agent } => {
                let readiness = readiness::check(&self.root, agent).await;
                out.send(ToServer::ReadinessChecked { req, readiness })
                    .await?;
            }

            ToWorker::ProbeAgents { req } => {
                let agents = agents::probe(&self.root).await;
                out.send(ToServer::AgentsProbed { req, agents }).await?;
            }

            // Slow — a few hundred megabytes over the wire — so this arm runs
            // because `takes_a_while` keeps it off the message loop. On the
            // loop it would hold up the heartbeats and the control plane would
            // give the connection up as dead half way through.
            ToWorker::InstallAgent { req, kind, version } => {
                let result = runtime::install(&self.root, kind, version.as_deref())
                    .await
                    .map(|installed| installed.version)
                    .map_err(|e| format!("{e:#}"));
                out.send(ToServer::AgentInstalled { req, result }).await?;
            }

            // Signing in happens on the machine that will run the agent,
            // because that is the machine OpenAI hands the credential to.
            //
            // Two answers, minutes apart: the code to show, and then whatever
            // came of somebody approving it. The waiting is a task rather than
            // this function, which has a whole worker's other frames to carry.
            ToWorker::AgentLoginStart { req, agent, region } => {
                /// Two agents, one shape: a code to show now and a credential
                /// later. They share nothing else, so the waiting stays typed.
                enum Signing {
                    Codex(codex::Waiting),
                    Kimi(kimi::Waiting),
                    Cursor(cursor::Waiting),
                }

                let home = self.root.join("agent-login").join(&req);
                let started = match agent {
                    ft_core::Agent::Codex => codex::start(&self.root, &home)
                        .await
                        .map(|(p, w)| (p.user_code, p.verification_url, Signing::Codex(w))),
                    ft_core::Agent::KimiCode => {
                        kimi::start(&self.root, &home, region.as_deref().unwrap_or("global"))
                            .await
                            .map(|(p, w)| (p.user_code, p.verification_url, Signing::Kimi(w)))
                    }
                    ft_core::Agent::CursorAgent => cursor::start(&self.root, &home)
                        .await
                        .map(|(p, w)| (p.user_code, p.verification_url, Signing::Cursor(w))),
                    other => Err(anyhow::anyhow!(
                        "{} does not sign in with a code",
                        other.label()
                    )),
                };

                match started {
                    Err(e) => {
                        out.send(ToServer::AgentLoginPending {
                            req,
                            result: Err(format!("{e:#}")),
                        })
                        .await?;
                    }
                    Ok((user_code, verification_url, waiting)) => {
                        out.send(ToServer::AgentLoginPending {
                            req: req.clone(),
                            result: Ok(ft_proto::LoginPending {
                                user_code,
                                verification_url,
                            }),
                        })
                        .await?;

                        let out = out.clone();
                        tokio::spawn(async move {
                            let finished = match waiting {
                                Signing::Codex(w) => w.finish().await,
                                Signing::Kimi(w) => w.finish().await,
                                Signing::Cursor(w) => w.finish().await,
                            };
                            let result = finished
                                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                                .map_err(|e| format!("{e:#}"));

                            // The credential is the control plane's to keep.
                            // Ours was a place for it to land, and leaving a
                            // copy on a host is the thing this whole design
                            // exists to avoid.
                            let _ = tokio::fs::remove_dir_all(&home).await;

                            let _ = out.send(ToServer::AgentLoginFinished { req, result }).await;
                        });
                    }
                }
            }

            // Answering this needs the credentials and the network of the
            // machine that will do the cloning, which is why it is asked here
            // rather than worked out by the control plane.
            ToWorker::ProbeRemote {
                req,
                remote,
                credential,
            } => {
                let result = self.git.probe(&remote, credential).await;
                out.send(ToServer::RemoteProbed { req, result }).await?;
            }

            ToWorker::SetShare { session_id, share } => {
                // Cheap and inline: two small writes to a cgroup file, with no
                // process to start and nothing to wait for.
                //
                // Silent about a workspace it cannot find. The row is gone if
                // the session ended between the control plane sending this and
                // it arriving, and a session that has ended has no share left
                // to change.
                match self.store.workspace_path(&session_id).await {
                    Ok(Some(path)) => {
                        let path = std::path::PathBuf::from(path);
                        let size = self
                            .store
                            .session_size(&session_id)
                            .await
                            .unwrap_or_default();
                        crate::cgroup::apply(&path, crate::cgroup::Limits { share, size }).await;
                        tracing::info!(session = %session_id, ?share, "workspace re-weighted");
                    }
                    Ok(None) => {
                        tracing::debug!(session = %session_id, "no workspace to re-weight")
                    }
                    Err(e) => tracing::warn!(session = %session_id, "re-weighting: {e:#}"),
                }
            }

            ToWorker::StartAgent(spec) => {
                let session_id = spec.session_id.clone();
                if let Err(e) = self.start_agent(*spec, out).await {
                    // The same shape as a failed build, because it is the same
                    // thing to whoever is watching: an agent that was asked for
                    // and is not there. The workspace itself is untouched —
                    // this never made it, so it cannot have broken it.
                    let kind = EventKind::Failed {
                        code: "SetupFailed".into(),
                        message: format!("{e:#}"),
                    };
                    self.emit(&session_id, kind, out).await?;
                    self.store
                        .set_status(&session_id, SessionStatus::Failed)
                        .await?;
                    self.emit(
                        &session_id,
                        EventKind::StatusChanged {
                            status: SessionStatus::Failed,
                            note: None,
                        },
                        out,
                    )
                    .await?;
                }
            }
            ToWorker::CreateWorkspace(spec) => {
                let session_id = spec.session_id.clone();
                let made = self.create_workspace(*spec, out).await;
                // **Said when it is over, either way.** The scheduler holds a
                // launch permit until this arrives — see
                // `ToServer::WorkspaceCreated` — and a creation that failed
                // holds no disk, so the permit goes back on both paths.
                let _ = out
                    .send(ToServer::WorkspaceCreated {
                        session_id: session_id.clone(),
                        ok: made.is_ok(),
                    })
                    .await;
                if let Err(e) = made {
                    let kind = EventKind::Failed {
                        code: "SetupFailed".into(),
                        message: format!("{e:#}"),
                    };
                    self.emit(&session_id, kind, out).await?;
                    self.store
                        .set_status(&session_id, SessionStatus::Failed)
                        .await?;
                    self.emit(
                        &session_id,
                        EventKind::StatusChanged {
                            status: SessionStatus::Failed,
                            note: None,
                        },
                        out,
                    )
                    .await?;
                }
            }

            ToWorker::Destroy { session_id, .. } => {
                // Everything goes: the agent, its terminal, its ports, and the
                // worktree.
                self.tunnels.close_session(&session_id).await;
                self.attached.lock().await.remove(session_id.as_str());
                self.attached
                    .lock()
                    .await
                    .remove(&terminal_key(&session_id, Pty::Shell));
                // Nothing is going to this agent again. Dropping the sender
                // ends the task behind it once it has handed over whatever was
                // already queued — a session is not told less because it is
                // being torn down — and without this a worker holding a long
                // connection keeps one parked task per session it ever carried
                // a message for. Not removed on `Stop`: a stopped session is
                // one that may be started again, and the next message would
                // only build the same queue back.
                self.sending.lock().await.remove(session_id.as_str());
                // Whatever was worth keeping should already have been pushed.
                Tmux::for_session(session_id.as_str()).kill().await?;
                // And the shell, which would otherwise sit in a directory that
                // is about to stop existing.
                Tmux::named(Pty::Shell.tmux_name(session_id.as_str()))
                    .kill()
                    .await?;

                // And whatever it started in Docker.
                //
                // **Before the worktree goes, not after.** A compose service
                // almost always bind-mounts the checkout, and removing the
                // directory under a running container leaves it writing into
                // a path that no longer exists — and the removal itself
                // fighting a container still holding files open in it.
                //
                // This is the whole of teardown for Docker: the daemon is
                // shared by every session on this worker, so there is no
                // container of its own to throw away. See `docker::sweep`.
                crate::docker::sweep(&session_id).await;

                // Ended before the count is taken, so that the last agent out
                // is decided the same way however many are ending at once. Two
                // concurrent teardowns each see the other already finished and
                // both reclaim; the directory is removed once and the second
                // gets NotFound, which is handled below. The alternative —
                // counting first — has both see a live sibling and neither
                // reclaim, which leaks the worktree.
                self.store
                    .set_status(&session_id, SessionStatus::Ended)
                    .await?;

                // The worktree belongs to the workspace, not to this agent.
                // With a sibling still running in it, removing it would delete
                // the directory out from under a live process; the last agent
                // out reclaims it instead.
                let alone = self
                    .store
                    .others_in_workspace(&session_id)
                    .await?
                    .is_empty();
                if !alone {
                    tracing::info!(
                        session = %session_id,
                        "ending this agent; its workspace stays for the others in it"
                    );
                }

                // Each worktree is registered against its own mirror, so
                // removing one means finding the mirror it was cut from. A
                // session holds any number of them.
                let workspace = if alone {
                    self.store.workspace_path(&session_id).await?
                } else {
                    None
                };
                if let Some(workspace) = workspace.as_deref().map(std::path::Path::new) {
                    // Whatever the workspace still has running, before the
                    // directory it is running in goes.
                    //
                    // The two `kill-session` calls above reached the panes and
                    // the foreground of them. They do not reach a dev server
                    // the agent left in the background, or the `workerd` a
                    // `wrangler dev` spawned: those are in process groups of
                    // their own, they outlive the pane, and they hold their
                    // memory until somebody finds them by hand. What is left
                    // that can name them is the cgroup on Linux and the
                    // session tag in their environment on macOS — see
                    // `strays::kill` for both.
                    //
                    // Every session that ever worked here, not only the one
                    // ending: the tag a process carries is the session that
                    // started it, and a sibling that ended last week may have
                    // left a dev server of its own. The cgroup covers that for
                    // free, and this is what makes the two the same job.
                    //
                    // Before the worktree for the same reason the Docker sweep
                    // is before it: something still writing into a checkout
                    // that `remove_dir_all` is taking apart is the next bug
                    // along. And inside this branch because `alone` is what
                    // put us in it — both handles belong to the workspace, so
                    // a sibling agent would be killed by this too.
                    let sessions = self
                        .store
                        .sessions_in_workspace(&session_id)
                        .await
                        .unwrap_or_else(|_| vec![session_id.clone()]);
                    crate::strays::kill(workspace, &sessions, &session_id).await;

                    // The accounting goes with the workspace it accounted for.
                    //
                    // Here rather than beside the Docker sweep because this is
                    // the workspace's, not this agent's: `alone` is what put us
                    // in this branch, so the last agent out is the one that
                    // takes it away. A sibling still working keeps its cgroup
                    // and the limits on it.
                    crate::cgroup::remove(workspace, &session_id).await;

                    for c in self
                        .store
                        .checkouts_of(&session_id)
                        .await
                        .unwrap_or_default()
                    {
                        let mirror = self.git.mirror_path(&c.slug);
                        let dest = if c.path.is_empty() {
                            workspace.to_path_buf()
                        } else {
                            workspace.join(&c.path)
                        };
                        if let Err(e) = self.git.remove_worktree_at(&mirror, &dest).await {
                            // Worth saying out loud: a worktree left behind is
                            // disk that never comes back on its own.
                            tracing::error!(session = %session_id, repo = %c.slug, "removing the worktree: {e:#}");
                        }
                    }

                    // Recorded before checkouts were: the workspace *is* the
                    // worktree, and the old shape is what has to be reclaimed.
                    if self
                        .store
                        .checkouts_of(&session_id)
                        .await
                        .unwrap_or_default()
                        .is_empty()
                    {
                        if let Some(slug) = self.store.repo_of(&session_id).await? {
                            let mirror = self.git.mirror_path(&slug);
                            if let Err(e) = self.git.remove_worktree_at(&mirror, workspace).await {
                                tracing::error!(session = %session_id, "removing the worktree: {e:#}");
                            }
                        }
                    }

                    // And the directory that held them, which git knows
                    // nothing about.
                    if let Err(e) = tokio::fs::remove_dir_all(workspace).await {
                        if e.kind() != std::io::ErrorKind::NotFound {
                            tracing::warn!(session = %session_id, "removing the workspace: {e:#}");
                        }
                    }
                }

                self.store
                    .set_status(&session_id, SessionStatus::Ended)
                    .await?;
                self.emit(
                    &session_id,
                    EventKind::StatusChanged {
                        status: SessionStatus::Ended,
                        note: None,
                    },
                    out,
                )
                .await?;
            }

            ToWorker::PtyOpen {
                session_id,
                pty,
                cols,
                rows,
            } => {
                if let Err(e) = self.open_terminal(&session_id, pty, cols, rows, out).await {
                    tracing::warn!(session = %session_id, ?pty, "attaching: {e:#}");
                    out.send(ToServer::Error {
                        session_id: Some(session_id.clone()),
                        code: "TerminalUnavailable".into(),
                        message: format!("{e:#}"),
                    })
                    .await?;
                    out.send(ToServer::PtyClosed { session_id, pty }).await?;
                }
            }

            ToWorker::PtyInput {
                session_id,
                pty,
                data,
            } => {
                // Typed characters, verbatim — including the ones that mean
                // "stop", which is half the reason a terminal is the interface.
                if let Some(bytes) = ft_proto::decode(&data) {
                    if let Some(a) = self
                        .attached
                        .lock()
                        .await
                        .get(&terminal_key(&session_id, pty))
                    {
                        if let Err(e) = a.write(&bytes) {
                            tracing::warn!(session = %session_id, "sending input: {e:#}");
                        }
                    }
                }
            }

            ToWorker::PtyResize {
                session_id,
                pty,
                cols,
                rows,
            } => {
                if let Some(a) = self
                    .attached
                    .lock()
                    .await
                    .get(&terminal_key(&session_id, pty))
                {
                    if let Err(e) = a.resize(cols, rows) {
                        tracing::warn!(session = %session_id, "resizing: {e:#}");
                    }
                }
            }

            ToWorker::PtyClose { session_id, pty } => {
                // Dropping the attachment detaches. The agent is tmux's child,
                // so nobody watching it is what it needs to keep working.
                self.attached
                    .lock()
                    .await
                    .remove(&terminal_key(&session_id, pty));

                // A shell is yours for as long as you are looking at it. Nobody
                // is looking now, so it goes — along with whatever it was
                // running, which is the shape of "a shell per visit".
                if pty == Pty::Shell {
                    if let Err(e) = Tmux::named(pty.tmux_name(session_id.as_str())).kill().await {
                        tracing::warn!(session = %session_id, "closing the shell: {e:#}");
                    }
                }
            }

            ToWorker::WatchAgent {
                session_id,
                since_line,
            } => {
                self.watch_agent(&session_id, since_line, out).await;
            }

            ToWorker::UnwatchAgent { session_id } => {
                if let Some(watcher) = self.watching.lock().await.remove(&session_id.to_string()) {
                    // The agent carries on. Nobody watching is its ordinary
                    // state — the log is still being written.
                    watcher.abort();
                }
            }

            // Queued rather than sent, here and for `Answer` below, because
            // the sending can take thirty seconds and this is the loop every
            // other session on this machine is read from. See [`Worker::hand_to_agent`].
            ToWorker::SendTurn {
                session_id,
                message,
            } => {
                self.hand_to_agent(
                    &session_id,
                    "a turn",
                    agentd::ToAgent::Send { message },
                    out,
                )
                .await;
            }

            ToWorker::Answer {
                session_id,
                req,
                result,
            } => {
                self.hand_to_agent(
                    &session_id,
                    "an answer",
                    agentd::ToAgent::Decide { req, result },
                    out,
                )
                .await;
            }

            ToWorker::Interrupt { session_id } => {
                if let Err(e) = structured::tell(&session_id, &agentd::ToAgent::Interrupt).await {
                    tracing::warn!(session = %session_id, "interrupting: {e:#}");
                }
            }

            // The whole selection, not a change to it — see the frame. What is
            // already on disk under the same name is left where it is, so a
            // skill the agent is part-way through reading is not pulled out
            // from under it.
            //
            // Nothing is sent back and nothing restarts. Every agent here
            // watches its own skills directory: Codex answers the next
            // `skills/list` with the new set and pushes `skills/changed`, and
            // Claude Code picks up a change inside a directory it is already
            // watching. The person was told it takes effect from their next
            // message, which is the honest promise either way.
            ToWorker::SetSkills { session_id, skills } => {
                match self.skills_for(&session_id, &skills).await {
                    Ok(()) => tracing::info!(
                        session = %session_id,
                        count = skills.len(),
                        "this session's skills were changed"
                    ),
                    Err(e) => tracing::warn!(session = %session_id, "changing its skills: {e:#}"),
                }
            }

            ToWorker::ListFiles {
                req,
                session_id,
                path,
            } => {
                let result = self
                    .list_files(&session_id, &path)
                    .await
                    .map_err(|e| format!("{e:#}"));
                out.send(ToServer::Listed { req, result }).await?;
            }

            ToWorker::FindFiles {
                req,
                session_id,
                query,
                limit,
            } => {
                let result = self
                    .find_files(&session_id, &query, limit)
                    .await
                    .map_err(|e| format!("{e:#}"));
                out.send(ToServer::Found { req, result }).await?;
            }

            ToWorker::ReadFile {
                req,
                session_id,
                path,
            } => {
                self.read_file(&req, &session_id, &path, out).await?;
            }

            ToWorker::ReadArchive {
                req,
                session_id,
                path,
            } => {
                self.read_archive(&req, &session_id, &path, out).await?;
            }

            ToWorker::RunAction {
                req,
                session_id,
                action,
                credential,
            } => {
                let result = self
                    .run_action(&session_id, action, credential, out)
                    .await
                    .map_err(|e| format!("{e:#}"));
                out.send(ToServer::ActionDone { req, result }).await?;
            }

            ToWorker::Summarize { req, session_id } => match self.summarize(&session_id).await {
                Ok(summaries) => out.send(ToServer::Summarized { req, summaries }).await?,
                Err(e) => {
                    tracing::warn!(session = %session_id, "summarising: {e:#}");
                    out.send(ToServer::ActionDone {
                        req,
                        result: Err(format!("{e:#}")),
                    })
                    .await?;
                }
            },

            ToWorker::TunnelOpen {
                tunnel,
                session_id,
                port,
            } => {
                // Refused here rather than at the socket, so an id that names
                // nothing says so instead of connecting to a port that some
                // other session on this machine happens to be serving.
                if let Err(e) = self.workspace_of(&session_id).await {
                    out.send(ToServer::TunnelOpened {
                        tunnel,
                        result: Err(format!("{e:#}")),
                    })
                    .await?;
                    return Ok(true);
                }

                self.tunnels.open(tunnel, session_id, port, out).await;
            }

            ToWorker::TunnelData { tunnel, data } => {
                if let Some(bytes) = data.bytes() {
                    self.tunnels.write(&tunnel, bytes).await;
                }
            }

            ToWorker::TunnelCredit { tunnel, bytes } => {
                self.tunnels.grant(&tunnel, bytes).await;
            }

            ToWorker::TunnelClose { tunnel, half } => {
                if half {
                    self.tunnels.half_close(&tunnel).await;
                } else {
                    self.tunnels.close(&tunnel).await;
                }
            }

            ToWorker::Stop { session_id } => {
                tracing::debug!("superseded by RunAction ({session_id})");
            }
        }
        Ok(true)
    }

    /// What is in a directory of this session's workspace.
    ///
    /// Directories first, then files, each alphabetically — the order somebody
    /// scanning for a name expects, rather than whatever the filesystem hands
    /// back.
    async fn list_files(
        &self,
        session_id: &SessionId,
        path: &str,
    ) -> Result<Vec<ft_core::FileEntry>> {
        let workspace = self.workspace_of(session_id).await?;
        let dir = inside(&workspace, path)?;

        let mut reading = tokio::fs::read_dir(&dir)
            .await
            .with_context(|| format!("reading {}", showable(&workspace, &dir)))?;

        let mut entries = Vec::new();
        while let Some(entry) = reading.next_entry().await? {
            // `symlink_metadata`, so a link is described rather than followed.
            // Following one would answer questions about whatever it points
            // at, which can be anywhere on the machine.
            let Ok(meta) = entry.metadata().await.or(entry.path().symlink_metadata()) else {
                continue;
            };
            let link = entry
                .path()
                .symlink_metadata()
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false);

            entries.push(ft_core::FileEntry {
                name: entry.file_name().to_string_lossy().to_string(),
                directory: meta.is_dir(),
                size: if meta.is_dir() { 0 } else { meta.len() },
                modified: meta
                    .modified()
                    .ok()
                    .map(chrono::DateTime::<chrono::Utc>::from),
                link,
            });

            // A worktree with `node_modules` in it has hundreds of thousands of
            // entries, and nobody is reading past the first few hundred.
            if entries.len() >= LISTING_LIMIT {
                break;
            }
        }

        entries.sort_by(|a, b| {
            b.directory
                .cmp(&a.directory)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        Ok(entries)
    }

    /// Files in this session's workspace whose path matches a query.
    ///
    /// The index comes from git where there is one: `ls-files` knows what is
    /// tracked and what is untracked-but-not-ignored, which is exactly the set
    /// somebody means by "the files in this repository", and it answers in
    /// milliseconds because git already has it. A workspace that is not a
    /// checkout — or a git that says no — falls back to walking it.
    async fn find_files(
        &self,
        session_id: &SessionId,
        query: &str,
        limit: usize,
    ) -> Result<Vec<String>> {
        let workspace = self.workspace_of(session_id).await?;

        let paths = match git_index(&workspace).await {
            Some(paths) if !paths.is_empty() => paths,
            _ => walk(&workspace).await,
        };

        Ok(rank(&paths, query, limit))
    }

    /// Send a file back in pieces.
    ///
    /// Pieces because everything on this connection shares one pipe: terminal
    /// output for every session on this machine queues behind whatever is being
    /// sent. A file arrives as chunks with the other traffic interleaved
    /// between them, rather than as one frame that stops the world.
    async fn read_file(
        &self,
        req: &str,
        session_id: &SessionId,
        path: &str,
        out: &Out,
    ) -> Result<()> {
        let opened = self.open_for_reading(session_id, path).await;

        let mut file = match opened {
            Ok((file, size)) => {
                out.send(ToServer::FileOpened {
                    req: req.to_string(),
                    result: Ok(size),
                })
                .await?;
                file
            }
            Err(e) => {
                out.send(ToServer::FileOpened {
                    req: req.to_string(),
                    result: Err(format!("{e:#}")),
                })
                .await?;
                return Ok(());
            }
        };

        use tokio::io::AsyncReadExt;
        let mut buffer = vec![0u8; CHUNK];
        loop {
            let read = file.read(&mut buffer).await.context("reading the file")?;
            if read == 0 {
                out.send(ToServer::FileChunk {
                    req: req.to_string(),
                    data: String::new(),
                    last: true,
                })
                .await?;
                return Ok(());
            }

            out.send(ToServer::FileChunk {
                req: req.to_string(),
                data: ft_proto::encode(&buffer[..read]),
                last: false,
            })
            .await?;
        }
    }

    /// Send a path back as one zip.
    ///
    /// The archive is built to a temporary file first, and only then answered
    /// for. That costs a write of whatever is being downloaded, and it buys the
    /// one thing the control plane cannot do without: a size. It has to put
    /// `content-length` on a response before it has a body, and a zip's size is
    /// not knowable until the last entry is deflated — so either this is staged
    /// or every download becomes chunked, untracked by a progress bar and
    /// unresumable. The temporary file is deleted when `staged` drops, whether
    /// this returned or failed.
    async fn read_archive(
        &self,
        req: &str,
        session_id: &SessionId,
        path: &str,
        out: &Out,
    ) -> Result<()> {
        let built = self.build_archive(session_id, path).await;

        let (staged, size) = match built {
            Ok(pair) => pair,
            Err(e) => {
                out.send(ToServer::FileOpened {
                    req: req.to_string(),
                    result: Err(format!("{e:#}")),
                })
                .await?;
                return Ok(());
            }
        };

        out.send(ToServer::FileOpened {
            req: req.to_string(),
            result: Ok(size),
        })
        .await?;

        let mut file = tokio::fs::File::open(staged.path())
            .await
            .context("reading the archive back")?;

        use tokio::io::AsyncReadExt;
        let mut buffer = vec![0u8; CHUNK];
        loop {
            let read = file
                .read(&mut buffer)
                .await
                .context("reading the archive")?;
            if read == 0 {
                out.send(ToServer::FileChunk {
                    req: req.to_string(),
                    data: String::new(),
                    last: true,
                })
                .await?;
                return Ok(());
            }

            out.send(ToServer::FileChunk {
                req: req.to_string(),
                data: ft_proto::encode(&buffer[..read]),
                last: false,
            })
            .await?;
        }
    }

    /// Zip a path into a temporary file, and say how big it came out.
    ///
    /// Blocking, on a blocking thread: `zip` is synchronous, and deflating a
    /// directory is the kind of work that must not sit on the runtime that is
    /// also carrying every terminal on this machine.
    async fn build_archive(
        &self,
        session_id: &SessionId,
        path: &str,
    ) -> Result<(tempfile::NamedTempFile, u64)> {
        let workspace = self.workspace_of(session_id).await?;
        let target = inside(&workspace, path)?;

        let meta = tokio::fs::symlink_metadata(&target)
            .await
            .with_context(|| format!("looking at {path}"))?;

        // Shown, never followed — the same rule the listing goes by. A link to
        // `/` would otherwise make this an archive of the whole machine.
        if meta.file_type().is_symlink() {
            anyhow::bail!("{path} is a link. Archive what it points at instead");
        }

        // What the entries are named relative to. For a directory it is the
        // directory, so the zip opens as a folder rather than as a pile; for a
        // single file it is the file's parent, so the archive holds the file
        // and not a chain of empty directories.
        let root = if meta.is_dir() {
            target.clone()
        } else {
            target.parent().unwrap_or(&workspace).to_path_buf()
        };

        tokio::task::spawn_blocking(move || Self::zip_into(&target, &root))
            .await
            .context("building the archive")?
    }

    /// The synchronous half: walk, deflate, and stop if it gets absurd.
    ///
    /// Nothing recursive. A workspace can hold a symlink loop and `node_modules`
    /// nested deeper than anybody means, and the limit below is what keeps a
    /// download request from becoming the machine's whole afternoon.
    fn zip_into(target: &Path, root: &Path) -> Result<(tempfile::NamedTempFile, u64)> {
        use std::io::Write;
        use zip::write::SimpleFileOptions;

        let staged = tempfile::NamedTempFile::new().context("making room for the archive")?;
        let mut zipped = zip::ZipWriter::new(std::io::BufWriter::new(
            staged.reopen().context("opening the archive")?,
        ));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        // Breadth-first, so a cap falls on the deepest corners rather than on
        // the second half of the alphabet — the same reason `walk` does it.
        let mut queue = std::collections::VecDeque::new();
        let mut raw: u64 = 0;

        if target.is_dir() {
            queue.push_back(target.to_path_buf());
        } else {
            raw += Self::zip_one(&mut zipped, target, root, &options)?;
        }

        while let Some(dir) = queue.pop_front() {
            let mut entries: Vec<_> = std::fs::read_dir(&dir)
                .with_context(|| format!("reading {}", dir.display()))?
                .filter_map(std::result::Result::ok)
                .collect();
            // The order a person scanning the archive expects, rather than
            // whatever the filesystem hands back.
            entries.sort_by_key(std::fs::DirEntry::file_name);

            for entry in entries {
                let kind = entry.file_type().context("looking at an entry")?;
                // Skipped, not followed. One link pointing upwards is how an
                // archive of a directory becomes an archive of the disk.
                if kind.is_symlink() {
                    continue;
                }
                if kind.is_dir() {
                    queue.push_back(entry.path());
                    continue;
                }
                raw += Self::zip_one(&mut zipped, &entry.path(), root, &options)?;
                if raw > MAX_ARCHIVE {
                    anyhow::bail!(
                        "that is over {} of files. Narrow it to a sub-directory, or \
                         take it off the machine with `scp` or a command in the shell tab",
                        readable(MAX_ARCHIVE),
                    );
                }
            }
        }

        let mut done = zipped.finish().context("finishing the archive")?;
        done.flush().context("flushing the archive")?;
        drop(done);

        let size = staged
            .path()
            .metadata()
            .context("measuring the archive")?
            .len();

        // What actually has to travel, against the same ceiling a plain
        // download has. A directory of logs deflates to nothing and is fine at
        // any size `MAX_ARCHIVE` allows; a directory of video does not deflate
        // and is refused here, which is the only place the true answer is
        // known. Refused *after* the write, because there was no way to know
        // before it — and a refusal that names the size beats a download that
        // takes an hour.
        if size > MAX_DOWNLOAD {
            anyhow::bail!(
                "that comes to {} zipped, and the limit is {}. Narrow it to a \
                 sub-directory, or take it off the machine with `scp` or a command in \
                 the shell tab",
                readable(size),
                readable(MAX_DOWNLOAD),
            );
        }

        Ok((staged, size))
    }

    /// One file into the archive, named relative to `root`. Returns its size.
    fn zip_one(
        zipped: &mut zip::ZipWriter<std::io::BufWriter<std::fs::File>>,
        file: &Path,
        root: &Path,
        options: &zip::write::SimpleFileOptions,
    ) -> Result<u64> {
        let name = file
            .strip_prefix(root)
            .unwrap_or(file)
            .to_string_lossy()
            // Zip paths are `/` separated whatever made them, so an archive
            // built on Windows still opens as folders everywhere else.
            .replace('\\', "/");

        let mut source = std::fs::File::open(file).with_context(|| format!("reading {name}"))?;
        zipped
            .start_file(name.clone(), *options)
            .with_context(|| format!("adding {name}"))?;
        let copied =
            std::io::copy(&mut source, zipped).with_context(|| format!("adding {name}"))?;
        Ok(copied)
    }

    /// Everything that can refuse a download, before a byte is sent.
    async fn open_for_reading(
        &self,
        session_id: &SessionId,
        path: &str,
    ) -> Result<(tokio::fs::File, u64)> {
        let workspace = self.workspace_of(session_id).await?;
        let file = inside(&workspace, path)?;

        let meta = tokio::fs::symlink_metadata(&file)
            .await
            .with_context(|| format!("looking at {path}"))?;

        if meta.file_type().is_symlink() {
            anyhow::bail!("{path} is a link. Open it where it points, or use the shell");
        }
        if meta.is_dir() {
            anyhow::bail!("{path} is a directory. Download it as a zip instead");
        }
        if meta.len() > MAX_DOWNLOAD {
            anyhow::bail!(
                "{path} is {}. Anything over {} has to come off the machine another \
                 way — `scp`, `docker cp`, or a command in the shell tab",
                readable(meta.len()),
                readable(MAX_DOWNLOAD),
            );
        }

        Ok((tokio::fs::File::open(&file).await?, meta.len()))
    }

    /// Write a repository's variables into the workspace.
    ///
    /// And tell git to ignore the file. In `.git/info/exclude` rather than
    /// `.gitignore`: the latter is the repository's own file, and editing it
    /// would show up as a change the agent didn't make and might well commit.
    /// Exclude is local to this worktree and belongs to whoever checked it out,
    /// which is us.
    async fn write_env_file(workspace: &Path, file: &ft_proto::EnvFile) -> Result<()> {
        // The server checks this too. Checked again here because this is the
        // side holding the filesystem, and a frame is not a promise.
        //
        // On the components rather than on the joined path: `workspace/../x`
        // *does* start with `workspace` as far as `Path::starts_with` is
        // concerned, which is a check that passes everything it should refuse.
        let relative = Path::new(&file.path);
        if relative.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        }) {
            anyhow::bail!("{} is outside the workspace", file.path);
        }

        let path = workspace.join(relative);

        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await.ok();
        }

        let variables: Vec<ft_core::dotenv::Variable> = file
            .variables
            .iter()
            .map(|(name, value)| ft_core::dotenv::Variable {
                name: name.clone(),
                value: value.clone(),
            })
            .collect();

        tokio::fs::write(&path, ft_core::dotenv::render(&variables)).await?;

        // Readable by its owner and nobody else. The default would be whatever
        // the umask says, and on a shared machine that is often everybody.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                .await
                .ok();
        }

        Self::exclude_from_git(workspace, &file.path).await;
        Ok(())
    }

    /// Add a path to this worktree's local excludes, once.
    ///
    /// Best effort: a workspace with nothing checked out has no `.git` at all,
    /// and a file that git can see is a smaller problem than a session that
    /// refuses to start.
    async fn exclude_from_git(workspace: &Path, path: &str) {
        // The *common* directory, not `--git-dir`. A session runs in a linked
        // worktree, whose own git directory has an `info/exclude` that git
        // never reads — excludes are shared, and live with the mirror. Writing
        // to the worktree's copy looks right and does nothing, which is how
        // this was found: the file was still listed as untracked.
        let Ok(output) = tokio::process::Command::new("git")
            .args(["rev-parse", "--git-common-dir"])
            .current_dir(workspace)
            .output()
            .await
        else {
            return;
        };

        if !output.status.success() {
            return;
        }

        let git_dir = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim().to_string());
        let git_dir = if git_dir.is_absolute() {
            git_dir
        } else {
            workspace.join(git_dir)
        };

        let exclude = git_dir.join("info").join("exclude");
        tracing::debug!(exclude = %exclude.display(), "excluding {path} from git");
        if let Some(parent) = exclude.parent() {
            tokio::fs::create_dir_all(parent).await.ok();
        }

        let existing = tokio::fs::read_to_string(&exclude)
            .await
            .unwrap_or_default();
        if existing.lines().any(|line| line.trim() == path) {
            return;
        }

        let mut next = existing;
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(&format!("# written by Firetower\n{path}\n"));

        if let Err(e) = tokio::fs::write(&exclude, next).await {
            tracing::warn!("could not exclude {path} from git: {e:#}");
        }
    }

    /// Check one repository into a workspace, narrating each step.
    ///
    /// The same work at launch and afterwards: a session that gains a
    /// repository mid-conversation runs exactly this, which is why it is a
    /// function rather than a branch inside bring-up.
    ///
    /// Failure belongs to this checkout, not to the session — the caller
    /// decides what to say about it and carries on with the rest.
    #[allow(clippy::too_many_arguments)]
    async fn prepare_checkout(
        &self,
        id: &SessionId,
        workspace: &Path,
        position: i64,
        repo: &ft_proto::RepoSpec,
        env: &[(String, String)],
        // The variables in `env` whose values this worker put there and knows
        // to be filesystem paths. Named by whoever pushed them; see
        // `redact::Secrets::carried_by` for why it is by name and not by shape.
        paths: &[&str],
        // **Every value this session was handed in a file**, across all of its
        // checkouts rather than only this one. A setup script runs in a
        // workspace it can read the whole of, and three configurations put a
        // value in a `.env` that is in no process environment at all — see the
        // header of `redact`. Separate from `env` because the `paths`
        // exemption must not reach it.
        written: &[(String, String)],
        out: &Out,
    ) -> Result<PathBuf> {
        self.emit(id, EventKind::StepStarted { step: Step::Fetch }, out)
            .await?;
        let started = std::time::Instant::now();

        // git's progress goes into a slot rather than down a channel: the
        // callback is synchronous and emitting is not, so the loop below does
        // the emitting, on this task, where `out` lives.
        let latest = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let report = {
            let latest = latest.clone();
            move |line: String| *latest.lock().unwrap() = line
        };

        let mirroring = self.git.ensure_mirror(
            &repo.remote,
            &repo.slug,
            repo.credential.clone(),
            Some(&report),
        );
        tokio::pin!(mirroring);

        // Often enough to look alive, rarely enough that a fetch isn't also a
        // way to fill the event log.
        let mut said = String::new();
        let (mirror, cloned) = loop {
            tokio::select! {
                done = &mut mirroring => break done.context("preparing the repository mirror")?,
                _ = tokio::time::sleep(std::time::Duration::from_millis(900)) => {
                    let line = latest.lock().unwrap().clone();
                    if !line.is_empty() && line != said {
                        said = line.clone();
                        self.emit(
                            id,
                            EventKind::StepProgress { step: Step::Fetch, detail: format!("{} · {line}", repo.slug) },
                            out,
                        )
                        .await?;
                    }
                }
            }
        };

        self.emit(
            id,
            EventKind::RepoFetched {
                detail: format!(
                    "{} · {}",
                    repo.slug,
                    if cloned {
                        format!("cloned · {:.1}s", started.elapsed().as_secs_f32())
                    } else {
                        format!("from the mirror · {:.1}s", started.elapsed().as_secs_f32())
                    }
                ),
            },
            out,
        )
        .await?;

        self.emit(
            id,
            EventKind::StepStarted {
                step: Step::Worktree,
            },
            out,
        )
        .await?;

        // An empty path means the checkout *is* the workspace, which is how a
        // session made before a session could hold more than one is laid out.
        // Those directories are not moving.
        let name = if repo.path.is_empty() {
            workspace.to_path_buf()
        } else {
            workspace.join(&repo.path)
        };

        let cut = self
            .git
            .add_worktree_at(&mirror, &repo.branch, &repo.base, &name)
            .await
            .context("cutting the worktree")?;
        let (path, branch) = (cut.path, cut.branch);

        // Where it actually landed, which is not always where it was asked to
        // go: a directory already in use is numbered rather than fatal, and the
        // server prefixes every diff path with this, so recording the requested
        // one would describe files that are not there.
        let at = path
            .strip_prefix(workspace)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| repo.path.clone());

        // Two sessions from one prompt want the same name, so git may have
        // numbered it — and it may have numbered it differently in each
        // repository, which is why the branch is recorded per checkout. What is
        // on disk is the authority: pushing the name we asked for would push
        // somebody else's branch.
        self.store
            .record_checkout(
                id,
                position,
                &repo.slug,
                &repo.remote,
                &repo.base,
                &branch,
                &at,
                cut.unborn,
            )
            .await?;
        if position == 0 {
            self.store.set_branch(id, &branch).await?;
        }

        self.emit(
            id,
            EventKind::WorktreeAdded {
                branch: branch.clone(),
                repo: Some(repo.slug.clone()),
                // Only when it differs, so the ordinary case says nothing.
                asked_for: (branch != repo.branch).then(|| repo.branch.clone()),
            },
            out,
        )
        .await?;

        // Inside the checkout, not the workspace: `.env` is read by the tooling
        // of the repository it belongs to, and two repositories both asking for
        // one at the workspace root would be a single file with the wrong
        // contents in it.
        //
        // Before setup, because a setup script is the first thing that wants to
        // read it — `npm run db:migrate` against a URL that is only in a file.
        if let Some(file) = &repo.env_file {
            Self::write_env_file(&path, file)
                .await
                .with_context(|| format!("writing {} in {}", file.path, repo.slug))?;
            // It holds this repository's secrets and it is inside a checkout,
            // so git can see it. Excluded locally rather than added to the
            // repository's own ignore file, which belongs to whoever wrote it.
            Self::exclude_from_git(&path, &file.path).await;
        }

        if let Some(script) = repo.setup.as_deref().filter(|s| !s.trim().is_empty()) {
            self.run_setup(
                id,
                Setup {
                    script,
                    // In its own checkout, which is where its package file is.
                    at: &path,
                    whose: &repo.slug,
                },
                env,
                paths,
                written,
                out,
            )
            .await?;
        }

        Ok(path)
    }

    /// Run one setup script, and say that it ran.
    ///
    /// **Two kinds of script, one way of running them.** A repository's runs in
    /// its own checkout; an environment's runs in the workspace, once every
    /// checkout is in it. Everything else about them is the same thing — the
    /// shell, the environment handed to it, which end of a failure's output is
    /// kept, and the rule that none of it reaches the database unredacted — so
    /// it is one function rather than two that have to be kept in step. A
    /// second copy of the redaction below is a second copy somebody fixes one
    /// of.
    async fn run_setup(
        &self,
        id: &SessionId,
        setup: Setup<'_>,
        env: &[(String, String)],
        // As `prepare_checkout` takes them, and for the same reasons: the
        // worker's own path variables, and every value this session was handed
        // in a file rather than in its environment.
        paths: &[&str],
        written: &[(String, String)],
        out: &Out,
    ) -> Result<()> {
        self.emit(id, EventKind::StepStarted { step: Step::Setup }, out)
            .await?;
        let started = std::time::Instant::now();
        let output = tokio::process::Command::new("sh")
            .arg("-lc")
            .arg(setup.script)
            .current_dir(setup.at)
            // The same environment the agent gets. A setup script that installs
            // dependencies and migrates a database needs the session's
            // variables as much as the agent does.
            .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .output()
            .await
            .context("running the setup script")?;

        if !output.status.success() {
            // This becomes a stored `Failed` event, and the script ran with
            // every variable the session carries — so a connection string
            // inside a database error, a tool echoing its configuration on a
            // bad credential, or `set -x` puts one in `worker.db`, which is
            // append-only and never pruned.
            //
            // Kept rather than dropped, because this is the one thing anybody
            // reads when setup breaks: the interface draws a failed step's
            // detail `whitespace-pre-wrap`, in full. See `Steps.tsx`.
            let printed = String::from_utf8_lossy(&output.stderr);
            let said = redact::Secrets::carried_by(env, paths, written).scrub(printed.trim());
            anyhow::bail!(
                "setup script exited {}: {}",
                output.status.code().unwrap_or(-1),
                redact::tail(&said, redact::KEEP)
            );
        }

        // **Not the script.** Its text used to be in here, which wrote a
        // literal `export STRIPE_KEY=sk_live_…` — exactly what people paste
        // into a setup script — into an event on every successful run. It is
        // already stored on the repository, so this was a second copy in the
        // one place that keeps everything forever.
        //
        // Nothing on a screen loses by it: the interface draws a finished
        // step's detail `truncate`, one clipped line, so a script body was
        // never readable there anyway. Which script and how long it took are
        // what fit, and they are what the other steps say.
        self.emit(
            id,
            EventKind::SetupFinished {
                detail: format!("{} · {:.1}s", setup.whose, started.elapsed().as_secs_f32()),
            },
            out,
        )
        .await?;

        Ok(())
    }

    /// What the workspace guide says about Docker.
    ///
    /// Here rather than only on a screen somebody might look at, because the
    /// question "can I run this?" is asked by the agent and answered by the
    /// machine — and the guide is the one place it reads before deciding. An
    /// agent told nothing runs `docker compose up`, gets `command not found`,
    /// and concludes something is broken; an agent told plainly there is no
    /// Docker here runs the tests it *can* run and says which it couldn't.
    ///
    /// The caveats are stated for the same reason. A shared daemon and a
    /// shared port space are surprising, and finding them out by colliding
    /// with another session is a bad way to learn.
    fn docker_guidance(state: &ft_core::DockerState, id: &SessionId) -> String {
        match state.status {
            ft_core::DockerStatus::Running => format!(
                "
## Docker

Docker and `docker compose` work here — bring the stack up and check your work against it rather than reasoning about whether it would run.

This daemon is shared with the other sessions on this machine, so:

- Published ports are shared. If a port is taken, another session has it; pick another rather than assuming something is broken.
- `docker ps` lists their containers too. Yours are the ones in the `{project}` project.
- Anything you start with `docker compose` is removed when this session ends. For a bare `docker run`, add `--label {label}={id}` and it will be cleared up too — without it, it is left behind.
",
                project = crate::docker::project(id),
                label = crate::docker::SESSION_LABEL,
                id = id.as_str(),
            ),
            ft_core::DockerStatus::Absent => "
## Docker

There is no Docker on this machine. `docker` and `docker compose` will not run, so don't reach for them — run what you can without them, and say which checks you could not do rather than leaving it implied.
"
            .to_string(),
            ft_core::DockerStatus::Stopped => format!(
                "
## Docker

Docker is installed here and the daemon is not answering, so `docker` commands will fail. This is a fault on the machine rather than something to work around: report it rather than trying to start the daemon yourself.

  {why}
",
                why = state
                    .detail
                    .as_deref()
                    .filter(|d| !d.is_empty())
                    .unwrap_or("it did not say why"),
            ),
            // Nothing established, so nothing claimed. A guess in either
            // direction costs more than the silence does.
            ft_core::DockerStatus::Unknown => String::new(),
        }
    }

    /// The same words the system prompt carries.
    ///
    /// Still written into `AGENTS.md` as well, because Codex reads that file
    /// as its own convention and has no append-a-prompt flag to be given
    /// instead. For Claude Code the file is now belt and braces: the prompt is
    /// what it actually reads.
    fn artifact_guidance() -> String {
        // Artifact guidance only. Delegation is no longer told to every
        // session — it rides a Manager profile's persona, which reaches the
        // agent through its system prompt rather than this shared file.
        format!("\n{}", ft_core::ARTIFACT_GUIDANCE)
    }

    /// What the guide says about naming this workspace, when it names itself.
    ///
    /// The same words the system prompt carries, here for the same reason the
    /// artifact block is: Codex, Kimi and Cursor are driven over a protocol
    /// with no append-a-prompt flag, so this file is the only place they can
    /// be told anything before their first turn. For Claude Code it is belt
    /// and braces.
    ///
    /// Empty for a workspace that does not name itself — see
    /// [`agentd::names_itself_path`] for what writes the marker and why it is
    /// per workspace.
    fn name_guidance(workspace: &Path) -> String {
        match crate::agentd::names_itself_path(workspace).exists() {
            true => format!("\n{}", ft_core::NAME_GUIDANCE),
            false => String::new(),
        }
    }

    /// Write down what is checked out and where.
    ///
    /// The agent starts at the workspace rather than inside a repository, so
    /// the first thing it needs is a map. A file rather than a sentence in the
    /// prompt, because it has to still be true on the tenth turn — and because
    /// it sits beside the checkouts rather than inside one, so it never appears
    /// in anybody's diff.
    ///
    /// Best effort. A workspace without it is a worse first turn, not a broken
    /// session.
    async fn write_workspace_guide(&self, id: &SessionId, workspace: &Path) {
        // Not `return` on an empty list. A session can have no repository at
        // all, and that is precisely the session most in need of being told
        // what this directory is — it is the one somebody opened to be made
        // something rather than to change something.
        let checkouts = self.store.checkouts_of(id).await.unwrap_or_default();

        let mut text = String::from(if checkouts.is_empty() {
            "# This workspace

             Nothing is checked out here: this session has no repository. The              directory is yours to work in.

"
        } else {
            "# This workspace

             Firetower checked these out for this session. Each is a git worktree on              its own branch, and each is a separate repository — a change in one is              committed and pushed on its own.

"
        });
        for c in &checkouts {
            text.push_str(&format!(
                "- `{}/` — {} · on `{}`, from `{}`
",
                if c.path.is_empty() { "." } else { &c.path },
                c.slug,
                c.branch,
                c.base
            ));
        }
        if !checkouts.is_empty() {
            text.push_str(
                "
You are in the directory that holds them, not inside one of them.              Paths in what you say should be relative to here.
",
            );
        }
        text.push_str(&Self::artifact_guidance());
        text.push_str(&Self::name_guidance(workspace));
        text.push_str(&Self::docker_guidance(&crate::docker::state().await, id));

        let at = workspace.join("AGENTS.md");
        if let Err(e) = tokio::fs::write(&at, text).await {
            tracing::warn!("could not write {}: {e:#}", at.display());
        }
    }

    /// Build a workspace, narrating each step as it completes.
    ///
    /// The narration is the point: it's what the interface shows while you wait,
    /// and what tells you *where* it broke when it breaks.
    /// Start forwarding what a session's agent says, if nothing already is.
    ///
    /// One place, because there are two reasons to start: a session that has
    /// just been built, and a control plane reconnecting and asking about
    /// everything still running. Both can happen at once — building one now
    /// waits for the agent to answer its handshake, which is a wide enough
    /// window for a reconnect to land in the middle of it.
    ///
    /// A second watcher would forward every line twice. The control plane
    /// stores a line once whatever happens, so the duplicate is invisible
    /// there and arrives in a browser as every word written twice.
    async fn watch_agent(&self, session_id: &SessionId, since_line: u64, out: &Out) {
        let mut watching = self.watching.lock().await;

        // Already forwarding, and the one that exists is at or ahead of this
        // cursor. `insert` here would drop a handle without stopping the task
        // behind it, which is how two of them end up running.
        //
        // *Running*, not merely present. A watcher started before the agent
        // was listening fails at once and leaves its entry behind; treating
        // that as "something is watching" means nothing ever does, and the
        // control plane hears not one word of a session that ran perfectly.
        if let Some(existing) = watching.get(session_id.as_str()) {
            if !existing.is_finished() {
                return;
            }
            watching.remove(session_id.as_str());
        }

        let out = out.clone();
        let id = session_id.clone();
        watching.insert(
            session_id.to_string(),
            tokio::spawn(async move {
                // Which of the two ended is the whole point. Saying the agent
                // closed when only the watching stopped tears down the
                // conversation on the far side, and it does not come back —
                // the agent goes on writing into a log nobody is reading.
                match structured::watch(id.clone(), since_line, out.clone()).await {
                    Ok(structured::Ended::AgentExited) => {}
                    Ok(structured::Ended::WatcherStopped) => {
                        let _ = out.send(ToServer::AgentUnwatched { session_id: id }).await;
                    }
                    Ok(structured::Ended::SocketClosed) => {
                        // EOF is ambiguous: a watcher can lose its socket while
                        // the agent keeps writing. Only an explicit negative
                        // tmux probe proves that the supervised agent is gone.
                        //
                        // And the probe has to be about this agent. Asked
                        // loosely it was answered by the session's shell, so a
                        // dead agent came back `true` and the control plane was
                        // told the watching had stopped — which it does not act
                        // on. The session sat in the inbox looking alive, and
                        // the first message sent to it produced the banner this
                        // change is about.
                        match tmux::Tmux::for_session(id.as_str()).checked_exists().await {
                            Ok(false) => {
                                let _ = out.send(ToServer::AgentClosed { session_id: id }).await;
                            }
                            Ok(true) => {
                                let _ = out.send(ToServer::AgentUnwatched { session_id: id }).await;
                            }
                            Err(error) => {
                                tracing::warn!(session = %id, "agent watcher ended but tmux liveness is unknown: {error:#}");
                                let _ = out.send(ToServer::AgentUnwatched { session_id: id }).await;
                            }
                        }
                    }
                    Err(e) => {
                        // Ordinary rather than exceptional: a session running
                        // in a terminal has no agent to watch, and the control
                        // plane asks about all of them rather than remembering
                        // which is which.
                        tracing::debug!(session = %id, "no conversation to follow: {e:#}");
                        let _ = out.send(ToServer::AgentUnwatched { session_id: id }).await;
                    }
                }
            }),
        );
    }

    /// Put a frame on its session's queue, and carry on reading.
    ///
    /// The other direction from [`Worker::watch_agent`]: everything the
    /// control plane says *to* an agent — a turn, an answer to a permission
    /// question, a delegation tool's result — goes through here.
    ///
    /// Nothing is sent on the read loop, because a send can take the whole
    /// retry window and that window used to be served from this loop: while
    /// one session's agent was unreachable, no other session on the machine
    /// was answered either. Nothing is spawned per frame either, because that
    /// loses the order, and the order is the message — two turns typed in
    /// quick succession have to arrive as they were typed. One queue per
    /// session gives both, and the only waiting left here is a queue deep
    /// enough that waiting is the right answer.
    ///
    /// A queue outlives the frame that made it and is reused. Its task parks
    /// on an empty channel holding nothing of this connection, and ends when
    /// the worker that owns the map goes.
    async fn hand_to_agent(
        &self,
        session_id: &SessionId,
        what: &'static str,
        frame: agentd::ToAgent,
        out: &Out,
    ) {
        let queue = {
            let mut queues = self.sending.lock().await;
            // Closed means the task behind it is gone, which a reused `Worker`
            // in a test can produce. Sending into it would drop the frame
            // silently, so it is replaced rather than trusted.
            match queues.get(session_id.as_str()) {
                Some(queue) if !queue.is_closed() => queue.clone(),
                _ => {
                    let (tx, mut rx) = mpsc::channel::<Sending>(SENDING);
                    let id = session_id.clone();
                    tokio::spawn(async move {
                        while let Some(next) = rx.recv().await {
                            deliver_to_agent(&id, next).await;
                        }
                    });
                    queues.insert(session_id.to_string(), tx.clone());
                    tx
                }
            }
        };

        // Outside the lock, so a full queue for one session is not a stall for
        // every other session's sends as well.
        if queue
            .send(Sending {
                frame,
                what,
                out: out.clone(),
            })
            .await
            .is_err()
        {
            tracing::warn!(session = %session_id, "nothing is left to carry {what}");
        }
    }

    /// Start one agent in a workspace that is already on disk.
    ///
    /// The tail of building a workspace, and the whole of adding a second agent
    /// to one. Shared rather than copied: the two paths differ in everything
    /// before this point and in nothing after it, and a second copy is how the
    /// two come to disagree about which status a session ends up in.
    async fn launch_agent(&self, into: Launch<'_>, out: &Out) -> Result<()> {
        let Launch {
            id,
            path,
            tmux,
            env,
            agent,
            prompt,
            persona,
        } = into;
        // Take out anything a previous version installed. The agent reports its
        // own lifecycle now, so a hook doing the same job is a second writer of
        // one field, and one left behind keeps firing for sessions that have
        // long moved on.
        if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
            if let Err(e) = hooks::remove(&home, agent).await {
                tracing::warn!("could not remove {} hooks: {e:#}", agent.label());
            }
        }

        self.emit(id, EventKind::StepStarted { step: Step::Launch }, out)
            .await?;

        // The control plane asks this too, from what this host last reported.
        // Asked again here because that answer has an age: an agent removed by
        // hand since the last probe would otherwise be launched, and a missing
        // binary under tmux is a pane that dies quietly and an agent that
        // never becomes ready. This says which of the two it is.
        anyhow::ensure!(
            agents::present(&self.root, agent).await,
            "{} is not installed on this machine",
            agent.label()
        );

        // Whether an agent can be driven at all is the control plane's
        // question, asked before a session is created — a worker does what it
        // is told. What it decides here is only how: a supervisor holding the
        // agent's pipes, or a bare shell in a pane.
        //
        // Everything Firetower offers takes the first path now. The second is
        // what a shell is — a workspace to poke around in by hand, with no
        // prompt to take and nothing to configure.
        let structured = agent.speaks_a_protocol();

        // Either way it runs under tmux, so it outlives this worker, this
        // connection, and the laptop that started it. For a driven session
        // tmux supervises the supervisor, which changes nothing about that:
        // the process tree still has tmux at the top.
        let command = if structured {
            let exe = std::env::current_exe().context("finding this worker's own path")?;
            structured::tmux_command(&exe, id, path, agent)
        } else {
            agent.command().to_string()
        };

        let previous_log = tokio::fs::read_to_string(agentd::log_path(path, id.as_str()))
            .await
            .unwrap_or_default();
        let after_line = previous_log.lines().count();
        let mut opening = agent.opening(
            prompt,
            &path.to_string_lossy(),
            &ft_core::controls::Preferred::from_env(),
        );
        if agent == ft_core::Agent::Codex {
            let mut reader = ft_core::codex::CodexNormaliser::default();
            for line in previous_log.lines() {
                reader.push(line);
            }
            if let Some(thread) = reader.thread() {
                for message in &mut opening {
                    if message.get("method").and_then(|v| v.as_str()) == Some("thread/start") {
                        message["method"] = serde_json::json!("thread/resume");
                        message["params"]["threadId"] = serde_json::json!(thread);
                    }
                }
            }
        }

        // The persona goes to the workspace, and whatever an older control
        // plane put in the environment comes back out of it.
        //
        // Both halves matter. A control plane that knows about the field sends
        // the persona beside the environment and nothing here has to be
        // undone; one that does not still sends it as `FIRETOWER_PERSONA`, and
        // leaving it there is the launch failing on a command line too long to
        // pass to tmux. Taking it out is not a loss: `agent-run` reads the
        // file first and the variable only if there is no file, so either way
        // the agent is handed the same text.
        let mut env = env.to_vec();
        let carried = env
            .iter()
            .find(|(key, _)| key == ft_core::PERSONA_ENV)
            .map(|(_, value)| value.clone());
        env.retain(|(key, _)| key != ft_core::PERSONA_ENV);
        let persona = match persona.trim().is_empty() {
            false => persona,
            true => carried.as_deref().unwrap_or_default(),
        };
        write_persona(path, id, persona).await?;

        tmux.start(path, &command, &env)
            .await
            .with_context(|| format!("starting {}", agent.label()))?;

        self.emit(
            id,
            EventKind::TmuxOpened {
                name: tmux.name().to_string(),
            },
            out,
        )
        .await?;
        self.emit(id, EventKind::AgentLaunched { agent }, out)
            .await?;

        // An agent driven this way reads messages, so the first one has to be
        // sent — after waiting for it to be listening, because a turn written
        // into a socket nobody has bound yet is simply lost.
        if structured {
            // **Named, and leading with the engine.** This said "waiting for
            // the agent to start", and what followed was the session id and a
            // timeout — a sentence whose first half is machinery and whose
            // second half is an identifier. The reason now comes from the
            // supervisor itself; this puts something a person recognises in
            // front of it.
            if let Err(waited) = structured::wait_until_listening(id).await {
                // **And whether its terminal is still there**, which is the
                // one fact this side has and the supervisor does not: a pane
                // that has already closed means the command exited, so
                // "look at its terminal" would be advice about something
                // that is gone.
                let gone = !tmux.exists().await;
                anyhow::bail!(
                    "{} did not start: {waited:#}{}",
                    agent.label(),
                    match gone {
                        true => " Its terminal has closed, so whatever ran exited immediately.",
                        false => "",
                    }
                );
            }
            // Whatever this agent needs said first — for one that is a prompt,
            // for another it is a handshake with the prompt still to come. The
            // shapes belong to the control plane; this only puts them on the
            // wire, in order, before anybody watches.
            // One at a time, and a request is answered before the next goes
            // out. An app-server refuses everything with "Not initialized"
            // until it has finished starting, and a burst loses that race on a
            // machine that is busy — which is every machine, sometimes.
            for message in opening {
                let awaiting = message.get("id").and_then(serde_json::Value::as_u64);
                structured::tell(id, &agentd::ToAgent::Send { message })
                    .await
                    .context("opening the conversation")?;

                if let Some(req) = awaiting {
                    structured::wait_for_answer_since(path, id.as_str(), req, after_line)
                        .await
                        .context("opening the conversation")?;
                }
            }

            // Start forwarding now rather than when somebody opens the session.
            // What the agent says is how the control plane learns that it
            // finished, or stopped to ask something — and a session nobody is
            // watching is exactly the one that most needs to be able to say so.
            self.watch_agent(id, 0, out).await;
        }

        // Whether anything was actually asked for. A workspace can be made
        // without a task, and an agent that was sent nothing is not working: it
        // is up and waiting, and nothing will ever arrive to correct a status
        // that claimed otherwise.
        //
        // The prompt itself, not what `opening` produced: for one agent that is
        // the prompt, and for another it is a handshake sent whether or not
        // there is anything to ask.
        let status = if !prompt.trim().is_empty() {
            SessionStatus::Working
        } else {
            SessionStatus::Ready
        };

        self.store.set_status(id, status).await?;
        self.emit(id, EventKind::StatusChanged { status, note: None }, out)
            .await?;

        Ok(())
    }

    /// Another agent, in a workspace that is already on disk.
    ///
    /// Everything that made the place has already happened. This records where
    /// the new run lives — the same directory, under its own session id, so the
    /// agent's socket and tmux session are its own — and launches into it.
    ///
    /// The one step it reports is the launch. A second agent does not fetch,
    /// does not cut a worktree and does not run setup, and drawing those as
    /// skipped would say something happened that did not.
    async fn start_agent(&self, spec: ft_proto::StartAgent, out: &Out) -> Result<()> {
        let id = spec.session_id.clone();
        // Where the workspace was recorded when it was made, when the control
        // plane says which record; the derived name otherwise.
        let recorded = match &spec.workspace_session {
            Some(first) => self.store.workspace_path(first).await?.map(PathBuf::from),
            None => None,
        };
        let path = workspace_for(recorded, self.git.worktree_path(&spec.workspace)).await;

        anyhow::ensure!(
            tokio::fs::metadata(&path).await.is_ok(),
            "the workspace at {} is not there any more",
            path.display()
        );

        // Its own row first. Every event this worker records points at a
        // session, and the store enforces that — so without this the very first
        // thing the launch tried to say came back as a foreign key violation
        // and the run sat in `Starting` with nothing to explain it.
        //
        // The workspace's facts, because they are the workspace's: this agent
        // works on the same branch, cut from the same base, in the same place.
        self.store
            .create_session(
                &id,
                spec.repo.as_deref(),
                &spec.title,
                &spec.prompt,
                spec.branch.as_deref(),
                spec.base.as_deref(),
                &format!("{:?}", spec.agent),
                spec.size,
            )
            .await?;

        // Its own tmux session, named from its own id — which is what keeps two
        // agents in one directory from being one agent.
        let tmux = Tmux::for_session(id.as_str());
        self.store
            .record_workspace(&id, path.to_str().unwrap_or_default(), tmux.name())
            .await?;

        // And its own checkout rows, copied from the session that made the
        // place.
        //
        // The facts above are the workspace's, repeated because this store
        // keeps a row per session. These are the workspace's too, and were the
        // one kind left out — `record_checkout` is only ever called while
        // *cutting* a workspace, so every agent added to one afterwards had
        // none.
        //
        // What that cost: `summarize` reads them to know where each repository
        // sits, and with none it falls back to "the workspace is the checkout"
        // and runs git at the root. A workspace whose repository is in a named
        // subdirectory — which is all of them with a slug — then answered
        // `fatal: not a git repository`, and the screen reported the machine as
        // unreachable while that same machine was streaming this log.
        if let Some(first) = &spec.workspace_session {
            for (position, c) in self.store.checkouts_of(first).await?.iter().enumerate() {
                self.store
                    .record_checkout(
                        &id,
                        position as i64,
                        &c.slug,
                        &c.remote,
                        &c.base,
                        &c.branch,
                        &c.path,
                        c.unborn,
                    )
                    .await?;
            }
        }

        // A tmux session already under this name is one of two quite different
        // things, and refusing both was the bug.
        //
        // If the agent inside it is still listening, this is a relaunch of
        // something that never stopped — somebody typing at a session the
        // control plane had given up on. Nothing needs starting; saying that it
        // is ready is the entire answer.
        //
        // If nothing is listening, the pane outlived the process: the agent
        // exited, or refused to go on — an account out of credit does exactly
        // this — and tmux kept the session. Starting was then refused with "is
        // already running" *about a corpse*, so the one route back was the one
        // route that could never be taken, and every attempt marked the run
        // failed again. Three sessions sat like that, each looking crashed.
        match standing(&tmux, &id).await {
            Standing::Fresh => {}
            Standing::Running => {
                tracing::info!(session = %id, "the agent is already running; nothing to start");
                self.store.set_status(&id, SessionStatus::Ready).await?;
                self.emit(
                    &id,
                    EventKind::StatusChanged {
                        status: SessionStatus::Ready,
                        note: None,
                    },
                    out,
                )
                .await?;
                return Ok(());
            }
            Standing::Abandoned => {
                tracing::warn!(
                    session = %id,
                    "a tmux session with no agent listening in it; replacing it"
                );
                if let Err(e) = tmux.kill().await {
                    // Said, not fatal: the start below fails on its own if this
                    // really did leave something in the way, and with a better
                    // sentence than this one could give.
                    tracing::warn!(session = %id, "could not clear the old tmux session: {e:#}");
                }
            }
        }

        let mut env = spec.env.clone();
        env.push((ft_core::SESSION_ENV.to_string(), id.to_string()));
        env.push((
            ft_core::WORKER_ROOT_ENV.to_string(),
            self.root.display().to_string(),
        ));
        env.push((
            "PATH".to_string(),
            crate::runtime::path_with_agents(&self.root)
                .await
                .to_string_lossy()
                .to_string(),
        ));
        // The version an agent runs is the one this worker installed. An agent
        // that replaces itself mid-session is one nothing here chose.
        env.push((
            crate::runtime::NO_SELF_UPDATE.0.to_string(),
            crate::runtime::NO_SELF_UPDATE.1.to_string(),
        ));

        // Compose scopes a stack by project name, and every session on this
        // worker shares one daemon — so without this, two sessions running the
        // same `compose.yaml` are one stack: the second `up` adopts and
        // restarts the first session's containers, in the first session's
        // directories. Naming it per session also gives teardown the label it
        // sweeps by. See `docker::project`.
        env.push((
            "COMPOSE_PROJECT_NAME".to_string(),
            crate::docker::project(&id),
        ));

        // What this workspace may take, and what it competes with when the
        // machine is busy. The size is the one the control plane asked for,
        // which a worker has always reported in `WorkspaceStarted` and never
        // applied to anything.
        //
        // Before the pane starts, because the pane's first instruction is to
        // put itself in this — see `cgroup::join_command`. A machine that
        // cannot divide itself up says so once and runs the session anyway.
        let limits = crate::cgroup::Limits {
            share: spec.share,
            size: spec.size,
        };
        if crate::cgroup::create(&path, limits).await {
            // Read by the Docker shim, which passes it to the daemon as
            // `--cgroup-parent`. Without it a container a session starts is a
            // child of the daemon rather than of the workspace, and inherits
            // none of this.
            env.push((
                crate::cgroup::CGROUP_PARENT_ENV.to_string(),
                crate::cgroup::parent_arg(&path),
            ));
        }

        prepare_agent_home(
            &path,
            &id,
            spec.agent,
            &spec.agent_home,
            &mut env,
            !spec.skills.is_empty(),
        )
        .await?;

        // Always, even with nothing selected: the directory has to exist
        // before the agent starts, or the first skill turned on mid-session
        // lands somewhere nothing is watching.
        // Best effort. `StartAgent` carries no requirement of its own —
        // starting a second agent in a workspace, or restarting one, is a
        // path where the set has already been delivered once and where
        // nothing here knows whether it was approved. A scheduled run
        // *relaunched* on this path can therefore come up without a skill it
        // was approved with, which is a gap rather than a decision.
        if let Err(e) = crate::skills::apply(&path, &id, spec.agent, &spec.skills, false).await {
            tracing::warn!(
                "{}: writing this session's skills: {e:#}",
                spec.agent.label()
            );
        }

        self.launch_agent(
            Launch {
                id: &id,
                path: &path,
                tmux: &tmux,
                env: &env,
                agent: spec.agent,
                prompt: &spec.prompt,
                persona: &spec.persona,
            },
            out,
        )
        .await
    }

    async fn create_workspace(&self, spec: CreateWorkspace, out: &Out) -> Result<()> {
        let id = spec.session_id.clone();
        let title = ft_core::session::title_from(&spec.prompt);
        let first = spec.repos.first();

        self.store
            .create_session(
                &id,
                first.map(|r| r.slug.as_str()),
                &title,
                &spec.prompt,
                first.map(|r| r.branch.as_str()),
                first.map(|r| r.base.as_str()),
                &format!("{:?}", spec.agent),
                spec.size,
            )
            .await?;

        self.emit(
            &id,
            EventKind::SessionCreated {
                repo: if spec.repos.is_empty() {
                    "no repository".to_string()
                } else {
                    spec.repos
                        .iter()
                        .map(|r| r.slug.clone())
                        .collect::<Vec<_>>()
                        .join(", ")
                },
                prompt: spec.prompt.clone(),
            },
            out,
        )
        .await?;

        // The workspace is a directory that holds checkouts, and it exists
        // whether or not there are any. A bare agent gets it and nothing else;
        // a session with two repositories gets both inside it; a session with
        // one gets it too, which is the only shape that changed — the checkout
        // used to *be* the workspace.
        //
        // Worth what it costs: Firetower's own files stop living inside
        // somebody's repository, so the supervisor log is not in every diff and
        // an attachment is not a file the agent might commit.
        self.emit(
            &id,
            EventKind::StepStarted {
                step: Step::Workspace,
            },
            out,
        )
        .await?;
        let path = self.git.worktree_path(&spec.workspace);
        tokio::fs::create_dir_all(&path)
            .await
            .with_context(|| format!("creating {}", path.display()))?;

        let (cpus, mem) = spec.size.resources();
        self.emit(
            &id,
            EventKind::WorkspaceStarted {
                detail: format!("{cpus} CPU / {} GB", mem / 1024),
            },
            out,
        )
        .await?;

        let tmux = Tmux::for_session(id.as_str());
        self.store
            .record_workspace(&id, path.to_str().unwrap_or_default(), tmux.name())
            .await?;

        // Which session this is, and where this worker keeps its state.
        // Inherited by the agent, by every setup script, and by everything
        // either of them runs — a script that wants to know which session it is
        // running inside has nowhere else to look.
        let mut env = spec.env.clone();
        env.push((ft_core::SESSION_ENV.to_string(), id.to_string()));
        env.push((
            ft_core::WORKER_ROOT_ENV.to_string(),
            self.root.display().to_string(),
        ));

        // So the session can find an agent Firetower installed. Appended
        // rather than prepended — see `runtime::path_with_agents` — so a
        // machine that has its own copy keeps using it.
        env.push((
            "PATH".to_string(),
            crate::runtime::path_with_agents(&self.root)
                .await
                .to_string_lossy()
                .to_string(),
        ));
        env.push((
            crate::runtime::NO_SELF_UPDATE.0.to_string(),
            crate::runtime::NO_SELF_UPDATE.1.to_string(),
        ));

        // Compose scopes a stack by project name, and every session on this
        // worker shares one daemon — so without this, two sessions running the
        // same `compose.yaml` are one stack: the second `up` adopts and
        // restarts the first session's containers, in the first session's
        // directories. Naming it per session also gives teardown the label it
        // sweeps by. See `docker::project`.
        env.push((
            "COMPOSE_PROJECT_NAME".to_string(),
            crate::docker::project(&id),
        ));

        // What this workspace may take, and what it competes with when the
        // machine is busy. The size is the one the control plane asked for,
        // which a worker has always reported in `WorkspaceStarted` and never
        // applied to anything.
        //
        // Before the pane starts, because the pane's first instruction is to
        // put itself in this — see `cgroup::join_command`. A machine that
        // cannot divide itself up says so once and runs the session anyway.
        let limits = crate::cgroup::Limits {
            share: spec.share,
            size: spec.size,
        };
        if crate::cgroup::create(&path, limits).await {
            // Read by the Docker shim, which passes it to the daemon as
            // `--cgroup-parent`. Without it a container a session starts is a
            // child of the daemon rather than of the workspace, and inherits
            // none of this.
            env.push((
                crate::cgroup::CGROUP_PARENT_ENV.to_string(),
                crate::cgroup::parent_arg(&path),
            ));
        }

        // **Which of the above are filesystem paths, declared where they are
        // pushed.** `redact` exempts these from replacement by name: the worker
        // root is a prefix of every path a setup script prints, so replacing it
        // would rewrite every line of every failing build. By name and not by
        // shape — a secret can begin with `/` too, and one in sixty-four does.
        //
        // A path variable pushed above and not named here is replaced in build
        // output, which is noise rather than a leak. The declaration sits here,
        // in the middle of the pushes, so that the two cannot drift apart.
        let mut paths = vec![
            "PATH",
            ft_core::WORKER_ROOT_ENV,
            crate::cgroup::CGROUP_PARENT_ENV,
        ];

        paths.extend(
            prepare_agent_home(
                &path,
                &id,
                spec.agent,
                &spec.agent_home,
                &mut env,
                !spec.skills.is_empty(),
            )
            .await?,
        );

        // **A run approved to read a set of skills does not start without
        // them.** Best effort otherwise, which is right for a session
        // somebody is in front of: the one skill nobody can write is worth
        // less than the session, and whoever is there can see it is missing.
        // With nobody there, a safety skill that silently failed to install
        // is a run nobody would know was unguarded — so this fails the launch
        // before the agent is started rather than after.
        if let Err(e) =
            crate::skills::apply(&path, &id, spec.agent, &spec.skills, spec.skills_required).await
        {
            if spec.skills_required {
                return Err(e).with_context(|| {
                    format!(
                        "{} was approved to read {} skill(s) and they could not all be installed",
                        spec.agent.label(),
                        spec.skills.len()
                    )
                });
            }
            tracing::warn!(
                "{}: writing this session's skills: {e:#}",
                spec.agent.label()
            );
        }

        // **Everything that will be written into a `.env`, before the first
        // one is.** The redactor's secret set is built from this as well as
        // from the environment, and a value that reaches a file without
        // reaching a process is in no environment to be found in — see
        // `redact`'s header. All of them rather than each checkout's own,
        // because a setup script runs in a workspace whose other checkouts it
        // can read.
        let written: Vec<(String, String)> = spec
            .repos
            .iter()
            .filter_map(|r| r.env_file.as_ref())
            .flat_map(|f| f.variables.iter().cloned())
            .collect();

        // In order, and each one is allowed to fail on its own: a session that
        // came up with two repositories out of three is still a session worth
        // having, and saying which one is missing beats pretending it was never
        // asked for.
        let mut ready = 0usize;
        for (position, repo) in spec.repos.iter().enumerate() {
            match self
                .prepare_checkout(
                    &id,
                    &path,
                    position as i64,
                    repo,
                    &env,
                    &paths,
                    &written,
                    out,
                )
                .await
            {
                Ok(_) => ready += 1,
                Err(e) => {
                    tracing::warn!(session = %id, repo = %repo.slug, "checking out: {e:#}");
                    self.emit(
                        &id,
                        EventKind::Failed {
                            code: "checkout".into(),
                            message: format!("{}: {e:#}", repo.slug),
                        },
                        out,
                    )
                    .await?;
                }
            }
        }

        // Asked for repositories and got none of them. There is nothing here to
        // work on, so this is a failed session rather than a bare agent —
        // which is what a session with one repository and a broken setup script
        // has always been.
        if ready == 0 && !spec.repos.is_empty() {
            anyhow::bail!("none of this session's repositories could be checked out");
        }

        /* ── the workspace's own setup script ───────────────────────────
        The one an environment carries, as against each checkout's own. Four
        decisions, and each of them is visible from here.

        **Here, which is after every checkout and before the agent.** That is
        what the field has promised since it became editable — *Runs after
        checkout, before the agent* — and it is the only order that gives a
        workspace script the thing a repository's cannot have: the whole
        workspace. A session's checkouts are what distinguishes it from a
        repository, so a script that brings up a stack spanning two of them, or
        seeds the database the second one's tests read, needs both of them
        already on disk. The cost is stated rather than hidden: a toolchain
        that each repository's *own* script needs cannot come from here, and
        belongs in the image or in those scripts.

        **In the workspace directory.** There is no checkout to choose — a
        session has several — and choosing the first would silently change
        which one when a run names a different repository first. The workspace
        is also where the agent starts, so `./backend` means the same thing in
        this script as it does in the conversation.

        **A failure stops the session.** The same answer the checkout loop
        above gives when nothing came up: a session whose environment did not
        apply is not a smaller version of the one somebody asked for, and
        starting it quietly is the failure this is here to prevent. The error
        goes up to `CreateWorkspace`'s handler, which stores it as `Failed` and
        marks the session failed — so nothing new decides what happens, and the
        agent is never launched.

        **Once per workspace, which is what this frame is.** A second agent
        joined to this workspace and a relaunched one both arrive over
        `StartAgent`, which creates no workspace and runs no script; a
        repository added later runs its own and not this one. All three are
        already true of a repository's setup, and this does not make a fourth
        rule.

        The redaction set is `prepare_checkout`'s, unchanged, because the reach
        is: the same environment, the same workspace, and the same `.env` files
        — every one of them, which is why `written` is collected across all the
        checkouts rather than per checkout. This script runs after the last of
        those files is written, so it is the one that can read all of them. */
        //
        // **Blank is nothing, asked here as well as at the resolver.** Most
        // environments set no script, and a worker that took `Some("")`
        // literally would fork a login shell to run no command and tick off a
        // step for it on every session in the project. The resolver filters
        // too, and this is not the duplicate it looks like: that one keeps the
        // step out of the plan, and this one is what makes it true of any
        // caller. `RepoSpec::setup` is asked the same question in the same way.
        if let Some(setup) = spec.setup.as_ref().filter(|s| !s.script.trim().is_empty()) {
            let whose = format!("{} environment", setup.name);
            self.run_setup(
                &id,
                Setup {
                    script: &setup.script,
                    at: &path,
                    whose: &whose,
                },
                &env,
                &paths,
                &written,
                out,
            )
            .await
            // Named here rather than inside, so that the checkout loop above
            // keeps naming its own repository once and this names itself once.
            .with_context(|| whose.clone())?;
        }

        // Whether this workspace's agent is the one that names it. Dropped
        // before the guide is written, because the guide reads it — see
        // `agentd::names_itself_path`. Best effort: a marker that does not
        // land costs the paragraph in `AGENTS.md`, and for Claude Code the
        // system prompt carries the same words anyway.
        if spec
            .env
            .iter()
            .any(|(key, _)| key == ft_core::NAME_WORKSPACE_ENV)
        {
            let marker = crate::agentd::names_itself_path(&path);
            if let Some(dir) = marker.parent() {
                let _ = tokio::fs::create_dir_all(dir).await;
            }
            if let Err(e) = tokio::fs::write(&marker, "").await {
                tracing::warn!("could not write {}: {e:#}", marker.display());
            }
        }

        // What is checked out and where, written where the agent will find it.
        //
        // The agent starts at the workspace rather than inside a repository
        // now, so the first thing it needs is a map. Written here rather than
        // said in the prompt because it has to still be true on the tenth turn,
        // and because it is one more file in a workspace Firetower already
        // writes files into.
        self.write_workspace_guide(&id, &path).await;

        // Nothing to exclude from git here any more. The supervisor's log used
        // to be the largest change in every diff because the workspace *was*
        // the checkout; it sits beside the checkouts now, where git cannot see
        // it at all.

        // Answer what the agent would otherwise stop and ask. Best effort: a
        // question in the pane is a worse first session, but it is one someone
        // can answer — refusing to launch over it would not be.
        if let Some(first_run) = spec.agent.first_run(&path.to_string_lossy()) {
            if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
                if let Err(e) = first_run::settle(&home, &first_run).await {
                    tracing::warn!("{}: {e:#}", spec.agent.label());
                }
            }
        }

        self.launch_agent(
            Launch {
                id: &id,
                path: &path,
                tmux: &tmux,
                env: &env,
                agent: spec.agent,
                prompt: &spec.prompt,
                persona: &spec.persona,
            },
            out,
        )
        .await?;

        Ok(())
    }

    /// Where a session's workspace is, as recorded when it was built.
    ///
    /// Read rather than recomputed: the directory is named by whoever started
    /// the session, so there is nothing to derive it from.
    /// Put exactly this set of skills where this session's agent reads them.
    async fn skills_for(
        &self,
        session_id: &SessionId,
        skills: &[ft_proto::SkillBundle],
    ) -> Result<()> {
        let workspace = self.workspace_of(session_id).await?;
        let (agent, _) = self.store.session_brief(session_id).await?;
        // `SetSkills`, which is somebody changing the set on a running
        // session: best effort, and they are looking at the screen that shows
        // what landed.
        crate::skills::apply(&workspace, session_id, agent, skills, false).await
    }

    async fn workspace_of(&self, session_id: &SessionId) -> Result<PathBuf> {
        self.store
            .workspace_path(session_id)
            .await?
            .map(PathBuf::from)
            .context("this session has no workspace")
    }

    /// One checkout, by the path it sits at inside the workspace.
    ///
    /// An empty path is the workspace itself, which is what a session made
    /// before a session could hold more than one is — and what a caller that
    /// does not care which repository it means gets.
    async fn checkout_at(&self, session_id: &SessionId, at: &str) -> Result<PathBuf> {
        let workspace = self.workspace_of(session_id).await?;
        Ok(if at.is_empty() {
            workspace
        } else {
            workspace.join(at)
        })
    }

    /// A checkout and the branch it is on.
    ///
    /// Read from the checkout rather than from the session, because git may
    /// have had to number the branch and may have numbered it differently in
    /// each repository. Falls back to the session's own branch for a session
    /// recorded before checkouts were.
    async fn checkout_refs(
        &self,
        session_id: &SessionId,
        at: &str,
    ) -> Result<(PathBuf, String, git::Base)> {
        let dest = self.checkout_at(session_id, at).await?;
        let recorded = self
            .store
            .checkouts_of(session_id)
            .await?
            .into_iter()
            .find(|c| c.path == at);

        let base = match &recorded {
            Some(c) => git::Base {
                name: c.base.clone(),
                unborn: c.unborn,
            },
            // Recorded before checkouts were, and so before a repository with
            // no commits could be worked on at all.
            None => git::Base::named(
                self.store
                    .refs_of(session_id)
                    .await?
                    .map(|(_, base)| base)
                    .unwrap_or_else(|| "HEAD".to_string()),
            ),
        };

        let branch = match recorded.map(|c| c.branch) {
            Some(branch) => branch,
            None => self
                .store
                .branch_of(session_id)
                .await?
                .context("this session has no branch")?,
        };
        Ok((dest, branch, base))
    }

    /// A checkout and what to diff it against.
    async fn checkout_diff_refs(
        &self,
        session_id: &SessionId,
        at: &str,
    ) -> Result<(PathBuf, git::Base)> {
        let dest = self.checkout_at(session_id, at).await?;
        let base = match self
            .store
            .checkouts_of(session_id)
            .await?
            .into_iter()
            .find(|c| c.path == at)
        {
            Some(c) => git::Base {
                name: c.base,
                unborn: c.unborn,
            },
            None => git::Base::named(
                self.store
                    .refs_of(session_id)
                    .await?
                    .map(|(_, base)| base)
                    .unwrap_or_else(|| "HEAD".to_string()),
            ),
        };
        Ok((dest, base))
    }

    /// Every checkout with the path it lives at, or the workspace itself when
    /// there are none recorded.
    async fn checkouts_or_workspace(
        &self,
        session_id: &SessionId,
        workspace: &Path,
    ) -> Result<Vec<Located>> {
        let recorded = self.store.checkouts_of(session_id).await?;
        if !recorded.is_empty() {
            return Ok(recorded
                .into_iter()
                .map(|c| Located {
                    dest: if c.path.is_empty() {
                        workspace.to_path_buf()
                    } else {
                        workspace.join(&c.path)
                    },
                    slug: c.slug,
                    base: git::Base {
                        name: c.base,
                        unborn: c.unborn,
                    },
                })
                .collect());
        }

        // Recorded before checkouts were. The workspace is the checkout.
        let Some((_, base)) = self.store.refs_of(session_id).await? else {
            return Ok(Vec::new());
        };
        Ok(vec![Located {
            dest: workspace.to_path_buf(),
            slug: self.store.repo_of(session_id).await?.unwrap_or_default(),
            base: git::Base::named(base),
        }])
    }

    /// Move this session's branch to a name derived from what the workspace is
    /// now called, in every checkout it holds.
    ///
    /// **The directory does not move.** It is derived from the branch at
    /// creation (`ft_core::workspace_name`) and an agent keys its conversation
    /// history by working directory, so renaming it would cost the agent its
    /// memory of the session it is in the middle of. The branch moves and the
    /// directory keeps the name it was born with.
    ///
    /// **Every checkout or none.** A session's repositories are cut on one
    /// branch name, and that is what makes a change across two of them
    /// reviewable — the same branch in both, and two pull requests that can
    /// point at each other. So every worktree is surveyed before any of them
    /// is touched, and one that cannot move keeps the rest where they are. The
    /// reason it gave is the reason reported for all of them, which is the
    /// honest answer: they stayed because of it.
    async fn rename_branch(&self, session_id: &SessionId, name: &str) -> Result<ft_proto::Renamed> {
        let workspace = self.workspace_of(session_id).await?;
        let to = ft_core::sanitize_branch(&format!("agent/{}", ft_core::slugify(name)));

        struct Moving {
            path: String,
            slug: String,
            branch: String,
            dest: PathBuf,
            mirror: PathBuf,
            base: git::Base,
        }

        let moving: Vec<Moving> = self
            .store
            .checkouts_of(session_id)
            .await?
            .into_iter()
            .map(|c| Moving {
                dest: if c.path.is_empty() {
                    workspace.clone()
                } else {
                    workspace.join(&c.path)
                },
                mirror: self.git.mirror_path(&c.slug),
                base: git::Base {
                    name: c.base,
                    unborn: c.unborn,
                },
                path: c.path,
                slug: c.slug,
                branch: c.branch,
            })
            .collect();

        // Already there, which is what a second rename to the same name is.
        // Not a refusal: nothing needs doing and nothing stayed behind.
        let kept = if moving.iter().all(|m| m.branch == to) {
            None
        } else {
            let mut kept = None;
            for m in &moving {
                // A checkout git could not read at all is a refusal like any
                // other. Said rather than thrown: the workspace has been
                // renamed either way, and the branch is a detail of that.
                let why = match self.git.branch_can_move(&m.dest, &m.branch, &m.base).await {
                    Ok(why) => why,
                    Err(e) => {
                        tracing::warn!(session = %session_id, slug = %m.slug, "reading a branch: {e:#}");
                        Some("git could not read the checkout")
                    }
                };
                if let Some(why) = why {
                    kept = Some(why);
                    break;
                }
            }
            kept
        };

        let mut checkouts = Vec::with_capacity(moving.len());
        for (position, m) in moving.iter().enumerate() {
            if kept.is_some() || m.branch == to {
                checkouts.push(ft_proto::RenamedBranch {
                    path: m.path.clone(),
                    slug: m.slug.clone(),
                    branch: m.branch.clone(),
                    kept: kept.map(str::to_string),
                });
                continue;
            }

            // Git may still number it, and may number it differently in each
            // repository. What is on disk is the authority, so it is written
            // down before it is reported.
            //
            // A move that fails here is reported as a refusal rather than
            // thrown. The survey passed, so this is a race — somebody taking
            // the last of twenty numbered names between the two — and by now
            // an earlier checkout may already have moved. Failing the whole
            // action would have the control plane say every branch stayed,
            // which would be untrue of that one.
            let branch = match self.git.move_branch(&m.mirror, &m.dest, &to).await {
                Ok(branch) => branch,
                Err(e) => {
                    tracing::warn!(session = %session_id, slug = %m.slug, "moving a branch: {e:#}");
                    checkouts.push(ft_proto::RenamedBranch {
                        path: m.path.clone(),
                        slug: m.slug.clone(),
                        branch: m.branch.clone(),
                        kept: Some("git would not move it".into()),
                    });
                    continue;
                }
            };
            self.store
                .set_checkout_branch(session_id, &m.path, &branch)
                .await?;
            if position == 0 {
                // The session's own branch is the first checkout's, which is
                // the rule `prepare_checkout` applies when one is cut.
                self.store.set_branch(session_id, &branch).await?;
            }

            checkouts.push(ft_proto::RenamedBranch {
                path: m.path.clone(),
                slug: m.slug.clone(),
                branch,
                kept: None,
            });
        }

        Ok(ft_proto::Renamed { checkouts })
    }

    /// Do something with the work a session produced.
    async fn run_action(
        &self,
        session_id: &SessionId,
        action: ft_proto::Action,
        credential: Option<ft_proto::Credential>,
        out: &Out,
    ) -> Result<String> {
        match action {
            ft_proto::Action::StartAgent { spec } => {
                anyhow::ensure!(
                    &spec.session_id == session_id,
                    "launch must name the requested session"
                );
                self.start_agent(*spec, out).await?;
                Ok("agent is ready".to_string())
            }
            ft_proto::Action::Stop => {
                // The workspace and the branch stay; only the agent goes. What
                // it produced is still there to look at, commit, or push.
                self.attached.lock().await.remove(session_id.as_str());
                Tmux::for_session(session_id.as_str()).kill().await?;
                let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
                while agentd::AgentClient::connect(session_id.as_str())
                    .await
                    .is_ok()
                {
                    anyhow::ensure!(
                        tokio::time::Instant::now() < deadline,
                        "the previous agent has not stopped; refusing to replace its credentials"
                    );
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }

                self.store
                    .set_status(session_id, SessionStatus::HandedBack)
                    .await?;
                self.emit(
                    session_id,
                    EventKind::StatusChanged {
                        status: SessionStatus::HandedBack,
                        note: None,
                    },
                    out,
                )
                .await?;

                Ok("stopped".to_string())
            }

            ft_proto::Action::Commit {
                checkout,
                message,
                paths,
                author,
            } => {
                let dest = self.checkout_at(session_id, &checkout).await?;
                self.git
                    .commit(&dest, &message, &paths, author.as_ref())
                    .await
            }

            ft_proto::Action::Push { checkout } => {
                let (dest, branch, base) = self.checkout_refs(session_id, &checkout).await?;
                self.git.push(&dest, &branch, &base, credential).await
            }

            ft_proto::Action::Attach { name, data } => {
                let dest = self.workspace_of(session_id).await?;
                let bytes = ft_proto::decode(&data).context("that attachment was not base64")?;
                attachments::keep(&dest, &name, &bytes).await
            }

            ft_proto::Action::Describe {
                asked_for,
                task,
                env,
            } => {
                let workspace = self.workspace_of(session_id).await?;
                let (agent, prompt) = self.store.session_brief(session_id).await?;

                // Every checkout, one after another. A change that spans two
                // repositories is one piece of work and wants one sentence
                // describing it — so the model sees all of it, with each part
                // labelled by the repository it came from.
                let mut diff = String::new();
                for c in self.checkouts_or_workspace(session_id, &workspace).await? {
                    let part = self.git.diff(&c.dest, &c.base).await.unwrap_or_default();
                    if part.trim().is_empty() {
                        continue;
                    }
                    if !diff.is_empty() {
                        diff.push('\n');
                    }
                    diff.push_str(&format!("# {}\n{part}", c.slug));
                }

                // What the control plane knows, then what this machine knows.
                // The session's prompt is empty for every workspace cut from an
                // issue — those put the issue in the composer rather than in a
                // prompt — which is exactly when the control plane has
                // something better to send.
                let asked_for = asked_for
                    .as_deref()
                    .map(str::trim)
                    .filter(|a| !a.is_empty())
                    .unwrap_or(prompt.trim());

                let proposal = describe::propose(describe::About {
                    agent,
                    workspace: &workspace,
                    session_id: session_id.as_str(),
                    asked_for: Some(asked_for).filter(|a| !a.is_empty()),
                    task: task.as_deref(),
                    diff: &diff,
                    state: &self.root,
                    env: &env,
                })
                .await?;

                // Three values through a channel that carries one string. The
                // shape the control plane reads it back with is right beside
                // this, in `sessions::describe`.
                Ok(serde_json::to_string(&ft_proto::Described {
                    title: proposal.title,
                    body: proposal.body,
                    issues: proposal.issues,
                })?)
            }

            ft_proto::Action::Diff {
                checkout,
                since,
                names_only,
            } => {
                let (dest, base) = self.checkout_diff_refs(session_id, &checkout).await?;
                if names_only {
                    // JSON, because there is no unified diff to send and the
                    // caller would have nothing to split.
                    let files = self.git.changed_since(&dest, &base, since).await?;
                    return Ok(serde_json::to_string(&files)?);
                }
                self.git.diff_since(&dest, &base, since).await
            }

            ft_proto::Action::RenameBranch { name } => {
                let renamed = self.rename_branch(session_id, &name).await?;
                // JSON through a channel that carries one string, as
                // `Describe` above already does. The shape the control plane
                // reads it back with is `ft_proto::Renamed`.
                Ok(serde_json::to_string(&renamed)?)
            }

            ft_proto::Action::AddRepo { repo, mut env } => {
                let workspace = self.workspace_of(session_id).await?;
                let position = self.store.checkouts_of(session_id).await?.len() as i64;

                // The same ones the session started with, so a setup script run
                // now can find its way home exactly as one run at launch could
                // — and so a repository whose setup brings up a database gets
                // it in this session's Compose project rather than in a shared
                // one that teardown would never find.
                env.push((ft_core::SESSION_ENV.to_string(), session_id.to_string()));
                env.push((
                    ft_core::WORKER_ROOT_ENV.to_string(),
                    self.root.display().to_string(),
                ));
                env.push((
                    "COMPOSE_PROJECT_NAME".to_string(),
                    crate::docker::project(session_id),
                ));

                // The only path among the three — and the one that matters, for
                // the reason bring-up names. Neither `PATH` nor the agent's home
                // is pushed on this route, and a name that is not here is not
                // exempt.
                let paths = [ft_core::WORKER_ROOT_ENV];

                // This checkout's file, which is the only one this route is
                // told about: the frame carries the repository being added and
                // the environment to run its setup in, and nothing about the
                // files already in the workspace. A setup script run now that
                // printed one of *those* is outside what this can replace —
                // narrower than what it closes, bounded by the frame rather
                // than by this call, and said here rather than implied.
                let written: Vec<(String, String)> = repo
                    .env_file
                    .iter()
                    .flat_map(|f| f.variables.iter().cloned())
                    .collect();

                self.prepare_checkout(
                    session_id, &workspace, position, &repo, &env, &paths, &written, out,
                )
                .await?;
                self.write_workspace_guide(session_id, &workspace).await;

                Ok(format!(
                    "{} is checked out at ./{}",
                    repo.slug,
                    if repo.path.is_empty() {
                        "."
                    } else {
                        &repo.path
                    }
                ))
            }
        }
    }

    /// What is unsaved, per checkout.
    ///
    /// One per repository, because "two commits ahead" means nothing without
    /// saying ahead in *what*. A checkout that cannot be read reports nothing
    /// rather than failing the lot: one broken worktree should not hide what
    /// the others are holding.
    async fn summarize(&self, session_id: &SessionId) -> Result<Vec<ft_core::CheckoutSummary>> {
        let workspace = self.workspace_of(session_id).await?;
        let recorded = self.store.checkouts_of(session_id).await?;

        if recorded.is_empty() {
            // Recorded before checkouts were, or a bare agent. The workspace is
            // the checkout, if it is anything.
            let Some((branch, base)) = self.store.refs_of(session_id).await? else {
                return Ok(Vec::new());
            };
            let slug = self.store.repo_of(session_id).await?.unwrap_or_default();
            // Reported, not fatal — the same choice the per-checkout loop below
            // makes, and for the same reason. A `?` here failed the whole
            // request for one unreadable worktree, the control plane called
            // that `HostUnreachable`, and the screen said the machine was gone.
            // One row carrying git's own sentence says what is true instead.
            return Ok(vec![match self
                .git
                .summary(&workspace, &branch, &git::Base::named(&base))
                .await
            {
                Ok(summary) => ft_core::CheckoutSummary {
                    path: String::new(),
                    slug,
                    summary,
                    trouble: None,
                },
                Err(e) => {
                    tracing::warn!(session = %session_id, "summarising the workspace: {e:#}");
                    ft_core::CheckoutSummary {
                        path: String::new(),
                        slug,
                        summary: ft_core::WorkSummary {
                            branch,
                            uncommitted: 0,
                            ahead: 0,
                            pushed: false,
                            commits: None,
                            unborn: false,
                        },
                        trouble: Some(format!("{e:#}")),
                    }
                }
            }]);
        }

        let mut out = Vec::new();
        for c in recorded {
            let dest = if c.path.is_empty() {
                workspace.clone()
            } else {
                workspace.join(&c.path)
            };
            let base = git::Base {
                name: c.base.clone(),
                unborn: c.unborn,
            };
            match self.git.summary(&dest, &c.branch, &base).await {
                Ok(summary) => out.push(ft_core::CheckoutSummary {
                    path: c.path,
                    slug: c.slug,
                    summary,
                    trouble: None,
                }),
                // Reported, not dropped. Left out, this row reached the
                // control plane as nothing, and nothing became zeros — so a
                // worktree git could not read looked like a repository with
                // no changes in it. The sentence git gave is the one thing
                // that would have said otherwise.
                Err(e) => {
                    tracing::warn!(session = %session_id, repo = %c.slug, "summarising: {e:#}");
                    out.push(ft_core::CheckoutSummary {
                        path: c.path,
                        slug: c.slug,
                        summary: ft_core::WorkSummary {
                            branch: c.branch,
                            uncommitted: 0,
                            ahead: 0,
                            pushed: false,
                            commits: None,
                            unborn: c.unborn,
                        },
                        trouble: Some(format!("{e:#}")),
                    });
                }
            }
        }
        Ok(out)
    }

    /// Attach to a session's terminal.
    ///
    /// No scrollback is sent first, though it looks like it should be: `tmux
    /// attach` enters the alternate screen and clears it, so anything written
    /// beforehand is wiped a few milliseconds later — and until it is, it lands
    /// as a staircase, because captured lines end in `\n` and a raw terminal
    /// needs `\r\n` to return to column zero.
    ///
    /// tmux redraws the pane itself on attach, which is the same content by a
    /// shorter route. History above the visible screen stays reachable through
    /// tmux's own copy mode, since every key reaches it.
    async fn open_terminal(
        &self,
        session_id: &SessionId,
        pty: Pty,
        cols: u16,
        rows: u16,
        out: &Out,
    ) -> Result<()> {
        let tmux = Tmux::named(pty.tmux_name(session_id.as_str()));

        match pty {
            // A shell is made when you ask for one, in the directory the agent
            // works in and carrying what the agent carries — read back out of
            // the agent's own tmux session, which is the only place those
            // values live on this machine.
            Pty::Shell => {
                if !tmux.exists().await {
                    let workspace = self.workspace_of(session_id).await?;
                    let agent = Tmux::for_session(session_id.as_str());
                    let env = match agent.environment().await {
                        Ok(env) => env,
                        // A session whose agent has already gone still gets a
                        // shell; it just gets a plain one.
                        Err(e) => {
                            tracing::warn!(session = %session_id, "no environment to copy: {e:#}");
                            Vec::new()
                        }
                    };

                    tmux.start(&workspace, &login_shell(), &env)
                        .await
                        .context("starting a shell")?;
                }
            }
        }

        let key = terminal_key(session_id, pty);

        // Reuse a live attachment rather than replacing it. Two viewers share
        // one, and tearing the old one down would send its dying client's
        // "[lost tty]" to everyone still watching — which is what a second tab,
        // or a development double-mount, would do on every open.
        {
            let attached = self.attached.lock().await;
            if let Some(existing) = attached.get(&key) {
                if existing.is_alive() {
                    // The last repaint went to whoever was watching then, so
                    // ask for another one on behalf of whoever just arrived.
                    let _ = existing.repaint(cols.max(20), rows.max(5));
                    return Ok(());
                }
            }
        }
        self.attached.lock().await.remove(&key);

        let attachment = attach::Attachment::open(
            tmux.name(),
            session_id.clone(),
            pty,
            cols.max(20),
            rows.max(5),
            out.clone(),
        )?;

        self.attached.lock().await.insert(key, attachment);

        Ok(())
    }

    /// Record then send. Durable before it leaves, so a crash between the two
    /// costs a replayed event rather than a lost one.
    async fn emit(&self, session_id: &SessionId, kind: EventKind, out: &Out) -> Result<()> {
        let stored = self.store.append(session_id, &kind).await?;

        // Under the cursor's lock, so the tail below cannot look between the
        // append and the send and decide this one is unsent.
        let mut forwarded = self.forwarded.lock().await;
        let seq = stored.seq;
        out.send(ToServer::Event {
            seq,
            session_id: stored.session_id,
            kind: stored.kind,
            at: stored.at,
        })
        .await
        .map_err(|_| anyhow::anyhow!("nobody is listening for events"))?;
        *forwarded = (*forwarded).max(seq);
        Ok(())
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Send anything that appeared in the log without going through us.
    ///
    /// Which means hooks: a separate process, started by the agent, appending
    /// what the agent just did. Polled rather than watched because SQLite has
    /// no notification a second process can wait on — and a second is well
    /// inside the time it takes somebody to look at a screen.
    ///
    /// When no control plane is connected this never runs, and it does not
    /// need to: the rows stay in the log, and the next `Resume` collects them.
    /// That is the whole reason a hook writes to a file rather than to us.
    /// Say what this machine has and what each workspace is taking of it.
    ///
    /// Best effort from end to end. A worker that cannot read a cgroup, cannot
    /// reach its daemon, or whose control plane has gone quiet reports what it
    /// has and drops the rest — none of which is a reason to disturb a session.
    /// The interface draws a workspace with no reading as one with no meters,
    /// which is honest: nothing is being measured there.
    /// Ask each live session's provider what its plan has left.
    ///
    /// Off the turn's path on purpose. A quota is a standing fact about an
    /// account, and this used to be asked as a turn was closing — so a turn
    /// finished its work and then sat waiting on somebody else's API before it
    /// could be reported done. That is our bookkeeping making an agent look
    /// slow, which is never a trade worth making.
    ///
    /// Off *this* loop's path too. The request is spawned rather than awaited,
    /// because the same tick forwards every agent's events every second and an
    /// eight-second timeout here would stall all of them. Nothing downstream
    /// waits for the answer: it arrives as a message whenever it arrives, or
    /// never, and the page shows the previous reading until it does.
    ///
    /// Every failure is silence. No network, a refused token, a body in a
    /// shape nobody expected, a provider that has no such endpoint — each ends
    /// as no message sent, and the limits already on the page stay as they are.
    async fn ask_about_limits(&self, out: &Out) {
        let Ok(places) = self.store.live_workspaces().await else {
            return;
        };
        for (session_id, path) in places {
            let home = crate::agentd::dir_for(std::path::Path::new(&path))
                .join(format!("agent-home-{session_id}"));
            let out = out.clone();
            tokio::spawn(async move {
                let Some(windows) = crate::kimi::allowance(&home).await else {
                    return;
                };
                if windows.is_empty() {
                    return;
                }
                let _ = out
                    .send(ToServer::AgentLimits {
                        session_id: session_id.to_string(),
                        windows: windows
                            .into_iter()
                            .map(|w| ft_proto::LimitWindow {
                                window: w.window,
                                used_percent: w.used_percent,
                                resets_at: w.resets_at,
                            })
                            .collect(),
                    })
                    .await;
            });
        }
    }

    /// Hand back any credential an agent has rewritten since we lent it one.
    ///
    /// Kimi issues a new refresh token every time it spends one and writes it
    /// into the home it was given, which lives inside the worktree and is
    /// deleted when that is reclaimed. The vault kept the token from sign-in;
    /// the first session to run spent it; every session after was handed
    /// something already used and reported itself unauthorised. An account
    /// worked exactly once.
    ///
    /// Sent on the control channel, never as an `AgentLine`: those are
    /// journalled to the database verbatim, and a credential written there in
    /// the clear is the thing the vault exists to prevent.
    ///
    /// Everything here is best effort. A home with no credentials in it is
    /// every agent that does not keep a bundle, and is skipped without a word.
    async fn return_rotated_credentials(
        &self,
        out: &Out,
        seen: &mut std::collections::HashMap<String, String>,
    ) {
        let Ok(places) = self.store.live_workspaces().await else {
            return;
        };
        // A session that has gone takes its remembered fingerprint with it,
        // or this map grows for as long as the worker runs.
        let live: std::collections::HashSet<String> =
            places.iter().map(|(id, _)| id.to_string()).collect();
        seen.retain(|id, _| live.contains(id));

        for (session_id, path) in &places {
            let home = crate::agentd::dir_for(std::path::Path::new(path))
                .join(format!("agent-home-{session_id}"));
            let Some(now) = crate::kimi::fingerprint(&home).await else {
                continue;
            };
            // The first sighting is *not* assumed to be what we lent it.
            // Kimi refreshes within seconds of starting, long before the first
            // minute is up, so by the time anything here looks the token has
            // usually already rotated once. Treating that as the baseline is
            // how the one rotation that matters gets missed. The server
            // compares against the vault and ignores a bundle it already has,
            // which is the only place the question can be answered properly.
            if seen.insert(session_id.to_string(), now.clone()).as_ref() == Some(&now) {
                continue;
            }
            match crate::kimi::collect(&home).await {
                // `collect` refuses a bundle with no token in it, which is
                // what Kimi leaves behind when a refresh fails — exactly the
                // moment it would be worst to overwrite a good vault entry.
                Err(e) => tracing::debug!(session = %session_id, "not re-vaulting: {e:#}"),
                Ok(bundle) => {
                    let _ = out
                        .send(ToServer::AgentCredentialRotated {
                            session_id: session_id.to_string(),
                            bundle: String::from_utf8_lossy(&bundle).into_owned(),
                        })
                        .await;
                }
            }
        }
    }

    async fn report_usage(
        &self,
        out: &Out,
        cpu_seen: &mut std::collections::HashMap<String, (u64, std::time::Instant)>,
    ) {
        let places = match self.store.live_workspaces().await {
            Ok(places) => places,
            Err(e) => {
                tracing::debug!("listing workspaces to report: {e:#}");
                return;
            }
        };

        let mut workspaces = Vec::with_capacity(places.len());
        for (session_id, path) in &places {
            let path = std::path::Path::new(path);
            let Some(raw) = crate::cgroup::usage(path).await else {
                continue;
            };

            // A total becomes a rate only once there is something to compare it
            // with, so the first reading after a connect reports no CPU rather
            // than a number computed against zero — which would read as the
            // workspace having used every core since the machine booted.
            let now = std::time::Instant::now();
            let key = crate::cgroup::name(path);
            let cpu = match cpu_seen.insert(key, (raw.cpu_usec, now)) {
                Some((was, then)) => {
                    let elapsed = now.duration_since(then).as_micros() as f64;
                    let spent = raw.cpu_usec.saturating_sub(was) as f64;
                    if elapsed > 0.0 {
                        (spent / elapsed) as f32
                    } else {
                        0.0
                    }
                }
                None => 0.0,
            };

            workspaces.push((
                session_id.clone(),
                ft_core::WorkspaceUsage {
                    memory_mb: raw.memory_current / 1024 / 1024,
                    memory_peak_mb: raw.memory_peak / 1024 / 1024,
                    memory_max_mb: raw.memory_max.map(|b| b / 1024 / 1024),
                    cpu,
                    oom_kills: raw.oom_kills,
                },
            ));
        }

        // Workspaces that have gone are dropped from the history, or a worker
        // up for weeks would keep a reading per workspace it had ever seen.
        let live: std::collections::HashSet<String> = places
            .iter()
            .map(|(_, p)| crate::cgroup::name(std::path::Path::new(p)))
            .collect();
        cpu_seen.retain(|name, _| live.contains(name));

        let capacity = crate::capacity::read().await;
        // The control plane is gone or not keeping up. Neither is worth a line
        // in the log every five seconds, and the next tick tries again.
        let _ = out
            .send(ToServer::Usage {
                capacity,
                workspaces,
            })
            .await;
    }

    async fn forward_new_events(&self, out: &Out) -> Result<()> {
        let mut forwarded = self.forwarded.lock().await;

        for e in self.store.events_since(*forwarded).await? {
            let seq = e.seq;
            out.send(ToServer::Event {
                seq,
                session_id: e.session_id,
                kind: e.kind,
                at: e.at,
            })
            .await
            .map_err(|_| anyhow::anyhow!("nobody is listening for events"))?;
            *forwarded = (*forwarded).max(seq);
        }

        Ok(())
    }

    pub fn git(&self) -> &GitRoot {
        &self.git
    }
}

/// Which directory a second agent actually runs in.
///
/// **The record wins, and after a branch rename it is the only thing that is
/// right.** `StartAgent::workspace` is derived from the branch by
/// `ft_core::workspace_name`, and the directory was named from the branch the
/// workspace was *created* on — so the two agree only while the branch has not
/// moved. Two things move it: git numbering a name it found taken
/// (`agent/hello` became `agent/hello-8`), and `rename_workspace` moving the
/// branch to match the name the agent gave the place on its first turn. After
/// either, deriving the name again points at a directory that is not there.
///
/// So this is a one-field margin on the directory an agent comes back to, and
/// the field is `StartAgent::workspace_session`. Both senders set it —
/// `sessions::relaunch` and `sessions::start_another_agent` — and
/// `a_renamed_branch_does_not_move_the_directory_an_agent_returns_to` in
/// `ft-server` is what fails if either stops. This end is pinned by
/// `the_recorded_path_wins_over_a_name_derived_from_a_moved_branch` below.
///
/// The derived name is the fallback rather than an error: a control plane
/// older than the field sends no record, and for a workspace whose branch
/// never moved the name is correct.
async fn workspace_for(recorded: Option<PathBuf>, derived: PathBuf) -> PathBuf {
    match recorded {
        Some(recorded) if tokio::fs::metadata(&recorded).await.is_ok() => recorded,
        _ => derived,
    }
}

fn num_cpus() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1)
}

/// What is already here under a session's name.
#[derive(Debug, PartialEq, Eq)]
enum Standing {
    /// Nothing. Start it.
    Fresh,
    /// The agent is there and listening. There is nothing to start.
    Running,
    /// A tmux session with no agent in it — the pane outlived the process.
    Abandoned,
}

/// Hand one frame to a session's agent, and say so upward if it will not go.
///
/// Retried for the whole startup window, an answer as much as a turn. An
/// answer used to get a single connect attempt, which was defensible while it
/// carried only a person's permission decision — rare, and retypable. The
/// delegation tools made it the busiest message in the system: `spawn`,
/// `children`, `update`, `plan` and every profile and skill call come back
/// this way, and a `spawn` is answered only after a repository has been cloned
/// and set up. So the one message with no retry became the one message always
/// in flight, and that is most of why "the agent is not running" started
/// appearing over agents that were running.
///
/// A send that still fails is not proof the agent has gone, and telling those
/// two apart is what [`undelivered_report`] is for.
async fn deliver_to_agent(session_id: &SessionId, sending: Sending) {
    let Sending { frame, what, out } = sending;
    let Err(e) = structured::tell_when_listening(session_id, &frame).await else {
        return;
    };
    tracing::warn!(session = %session_id, "sending {what}: {e:#}");

    let present = Tmux::for_session(session_id.as_str())
        .checked_exists()
        .await;
    if let Err(probe) = &present {
        tracing::warn!(session = %session_id, "asking tmux whether the agent is still there: {probe:#}");
    }
    let (code, message) = undelivered_report(what, present);

    let _ = out
        .send(ToServer::Error {
            session_id: Some(session_id.clone()),
            code: code.into(),
            message,
        })
        .await;
}

/// Which fault a frame that would not go is, given what tmux then said about
/// the agent.
///
/// Its own function so that the one decision in it can be read — and tested —
/// without first waiting out the thirty seconds that have to pass before it is
/// reached.
///
/// `AgentUnavailable` takes the session to `Failed` in the control plane,
/// which is right for an agent that has exited and wrong — loudly, with a
/// button offering to restart something that never stopped — for one that
/// merely did not answer in time. So only tmux saying there is no such session
/// earns it. A probe that could not be read is an unknown, and an unknown is
/// not a death: the same call [`Worker::watch_agent`] makes when this probe
/// will not answer. `MessageUndelivered` reports the message and says nothing
/// about the session — see `fleet::UNDELIVERED`.
///
/// Composed here rather than forwarded. Both of these used to carry the
/// `anyhow` chain the send failed with, and that chain ends in the socket it
/// could not reach — `/tmp/firetower-<user>/<session>.sock`, which is the name
/// of the account this worker runs as. `AgentUnavailable` never showed it,
/// because `note_for` replaces that one with a sentence of its own, but
/// `MessageUndelivered` is new and ordinary and is written into the session's
/// timeline as it arrives. A path on somebody's screen is not the widening
/// that matters; a path in a row that is kept is. So the chains stay in this
/// worker's log, where a host's own filesystem belongs, and what crosses the
/// connection is the diagnosis: which frame, how long it was given, and what
/// tmux said about the agent afterwards. That is the whole of what anybody
/// acts on.
fn undelivered_report(what: &str, present: Result<bool>) -> (&'static str, String) {
    let waited = structured::STARTUP.as_secs();
    match present {
        Ok(false) => (
            "AgentUnavailable",
            format!(
                "{what} could not be sent: nothing answered for {waited}s, and this host has no \
                 tmux session for this agent either — it is gone"
            ),
        ),
        Ok(true) => (
            "MessageUndelivered",
            format!(
                "{what} did not reach the agent within {waited}s. Its tmux session is still \
                 running on this host, so the agent has not gone — this message did not land"
            ),
        ),
        Err(_) => (
            "MessageUndelivered",
            format!(
                "{what} did not reach the agent within {waited}s, and tmux could not say whether \
                 its session is still there, so the agent is not assumed gone"
            ),
        ),
    }
}

/// Tell an agent that is running from the shell that outlived one.
///
/// `tmux has-session` answers neither question: it is true for a healthy agent
/// and equally true for the pane left behind when one exits. Refusing on it
/// alone meant a relaunch could never replace a dead agent, so the route back
/// from a failed run was the route that could not be taken. The socket is what
/// actually distinguishes them, because it is the thing the agent holds open.
///
/// It is at least asked about the right session now. The probe is exact — see
/// [`Tmux::target`] — so a session with a shell open is no longer reported
/// `Abandoned` on the strength of that shell, and the kill that answer leads
/// to no longer takes the shell with it.
async fn standing(tmux: &Tmux, id: &SessionId) -> Standing {
    if !tmux.exists().await {
        return Standing::Fresh;
    }
    if agentd::AgentClient::connect(id.as_str()).await.is_ok() {
        return Standing::Running;
    }
    Standing::Abandoned
}

/// Whether this frame does work, as opposed to answering from memory.
///
/// The slow ones clone repositories, run setup commands, talk to a git host, or
/// tear a workspace down. None of them need to be in step with the frames
/// around them: each carries its own session or request id, and the control
/// plane matches answers up by that rather than by arrival order.
///
/// The rest are cheap and stay in order deliberately — terminal input has to
/// arrive in the sequence it was typed, and a replay has to finish before the
/// events that follow it.
///
/// Which is why `SendTurn` and `Answer` are not here, though both can wait out
/// a thirty-second retry window and so plainly belong off this loop. Spawning
/// them would lose the order they are here to keep. They are handled by
/// [`Worker::hand_to_agent`] instead: the arm returns at once, and the waiting
/// happens on a queue belonging to the one session whose order it is.
fn takes_a_while(frame: &ToWorker) -> bool {
    matches!(
        frame,
        ToWorker::CreateWorkspace(_)
            // Starts a process and waits for it to bind its socket. Handled
            // inline it blocked the read loop, and the events it emitted then
            // sat in a channel only that loop drains — so a second agent
            // produced no tmux session, no events and no explanation.
            | ToWorker::StartAgent(_)
            | ToWorker::Destroy { .. }
            | ToWorker::Stop { .. }
            | ToWorker::RunAction { .. }
            | ToWorker::Summarize { .. }
            | ToWorker::ProbeRemote { .. }
            | ToWorker::ProbeAgents { .. }
            | ToWorker::CheckReadiness { .. }
            // Fetches a few hundred megabytes. Minutes on a slow line, and
            // every heartbeat is due during it.
            | ToWorker::InstallAgent { .. }
            // Starting a login is two round trips to a process this has to
            // spawn first. The waiting after that is its own task; getting as
            // far as a code is still too slow to do on the loop.
            | ToWorker::AgentLoginStart { .. }
            // Not because replaying is slow, but because it is unbounded: a
            // worker with a long history sends more events than the outbound
            // channel holds. Handled on the loop, the send that fills the
            // channel blocks the same loop that drains it, and the worker goes
            // silent for good with the connection still open.
            | ToWorker::Resume { .. }
            // Unbounded for the same reason, and slow on top of it: a hundred
            // megabytes leaves at a chunk a time. On the loop, once the
            // channel is full the loop blocks inside its own send and stops
            // reading — so nothing else on this machine is answered until the
            // last chunk of somebody's download has been handed over.
            | ToWorker::ReadFile { .. }
            // Everything that is true of a download, plus a walk of a
            // directory and a deflate of everything in it before the first
            // byte exists. The build is handed to a blocking thread, but the
            // waiting for it still has to happen somewhere that is not the
            // loop every other session on this machine is read from.
            | ToWorker::ReadArchive { .. }
    )
}

/// One terminal of one session.
///
/// Still keyed by kind rather than by session alone, even though only one kind
/// is left: a session that grows a second terminal should not need every map in
/// two files rewritten again.
fn terminal_key(session_id: &SessionId, pty: Pty) -> String {
    match pty {
        Pty::Shell => format!("{session_id}:shell"),
    }
}

/// The shell somebody would get if they logged in to this machine — if that
/// shell can edit a line, and the best one here if it cannot.
///
/// `$SHELL` is the obvious answer and usually the right one: a worker is
/// started by sshd, and sshd exports the account's shell out of `/etc/passwd`.
/// The trouble is what that account's shell *is*. `useradd -m agent`, which is
/// how a machine's account is commonly made, leaves it as `/bin/sh` — dash on
/// Debian and Ubuntu — and dash has no line editor at all. Measured on
/// `debian:12-slim`: Tab inserts a tab, the up arrow prints `^[[A`, and the
/// prompt is a bare `$`. The same container's bash completes the path.
///
/// So a shell with no line editor is not taken at its word. bash or zsh is
/// used instead when the machine has one, which is the shell somebody would
/// have picked had anybody asked. `/bin/sh` is still the last resort, because
/// a terminal that opens something is worth more than one that refuses to.
fn login_shell() -> String {
    let chosen = std::env::var("SHELL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(shell) = chosen.clone().filter(|s| edits_a_line(s)) {
        return shell;
    }
    if let Some(better) = ["bash", "zsh"].into_iter().find_map(on_path) {
        return better;
    }
    chosen.unwrap_or_else(|| "/bin/sh".to_string())
}

/// Whether a shell has a line editor, judged by its name.
///
/// By name because the answer is wanted before anything is run, and the three
/// that have no editor are exactly the three POSIX shells `/bin/sh` points at:
/// dash, ash and busybox's. Everything else — bash, zsh, fish, ksh — has one.
fn edits_a_line(shell: &str) -> bool {
    let name = Path::new(shell)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(shell);
    !matches!(name, "sh" | "dash" | "ash")
}

/// Where a command is, if it is on `PATH` and can be run.
///
/// `PATH` here is the worker's, which `path::adopt` has already widened to the
/// one the account actually has — so a Homebrew bash is found the same way the
/// agents are.
fn on_path(command: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(command))
        .find(|candidate| {
            std::fs::metadata(candidate).is_ok_and(|m| {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    m.is_file() && m.permissions().mode() & 0o111 != 0
                }
                #[cfg(not(unix))]
                {
                    m.is_file()
                }
            })
        })
        .map(|found| found.to_string_lossy().into_owned())
}

/// Resolve a path against a workspace, or refuse.
///
/// On components rather than on the joined string: `workspace/../escaped` does
/// start with `workspace` as far as `Path::starts_with` is concerned, which is
/// a check that passes exactly what it exists to stop.
///
/// An absolute path is refused *as an absolute path* rather than quietly made
/// relative. This used to trim the leading slash, so `/tmp/shot.png` was looked
/// up at `<workspace>/tmp/shot.png` and came back as a plain "no such file" —
/// a true sentence about a path nobody asked about, which sent whoever read it
/// looking for a missing file instead of telling them the one thing they needed
/// to know: this endpoint only reaches inside the workspace. The refusal has to
/// name that, because it is the part that cannot be guessed from the outcome.
fn inside(workspace: &Path, path: &str) -> Result<PathBuf> {
    let relative = Path::new(path);

    if relative.components().any(|c| {
        matches!(
            c,
            std::path::Component::RootDir | std::path::Component::Prefix(_)
        )
    }) {
        anyhow::bail!(
            "{path} is an absolute path, and this only reaches inside the workspace. \
             Give it a path relative to the workspace root, or copy the file in and \
             open it there"
        );
    }

    if relative
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        anyhow::bail!("{path} climbs out of the workspace");
    }

    Ok(workspace.join(relative))
}

/// Every file in a workspace, according to git.
///
/// Tracked plus untracked-but-not-ignored, which is what somebody means by
/// "the files in this repository" — and git already holds the answer, so it
/// arrives in milliseconds where a walk would take seconds. `None` when the
/// workspace is not a checkout, or git will not say; the caller walks instead.
async fn git_index(workspace: &Path) -> Option<Vec<String>> {
    let out = tokio::process::Command::new("git")
        .arg("-C")
        .arg(workspace)
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ])
        .output()
        .await
        .ok()?;

    if !out.status.success() {
        return None;
    }

    Some(
        String::from_utf8_lossy(&out.stdout)
            .split('\0')
            .filter(|line| !line.is_empty())
            .take(SEARCH_LIMIT)
            .map(str::to_string)
            .collect(),
    )
}

/// Every file under a directory, for a workspace git has nothing to say about.
///
/// Breadth-first, so a cap falls on the deepest corners rather than on the
/// second half of the alphabet. Links are skipped rather than followed: one
/// pointing at `/` would turn a filename search into a walk of the machine.
async fn walk(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut queue = std::collections::VecDeque::from([root.to_path_buf()]);

    while let Some(dir) = queue.pop_front() {
        let Ok(mut reading) = tokio::fs::read_dir(&dir).await else {
            continue;
        };

        while let Ok(Some(entry)) = reading.next_entry().await {
            let name = entry.file_name().to_string_lossy().to_string();
            if UNSEARCHED.contains(&name.as_str()) {
                continue;
            }

            let Ok(kind) = entry.file_type().await else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }

            let path = entry.path();
            if kind.is_dir() {
                queue.push_back(path);
            } else {
                found.push(showable(root, &path));
                if found.len() >= SEARCH_LIMIT {
                    return found;
                }
            }
        }
    }

    found
}

/// The paths that match, best first.
///
/// Loose matching, because nobody types a path — they type the four letters
/// they remember, in order, and expect `sesv` to find `SessionView.tsx`.
fn rank(paths: &[String], query: &str, limit: usize) -> Vec<String> {
    let needle: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();

    if needle.is_empty() {
        let mut all: Vec<String> = paths.to_vec();
        all.sort();
        all.truncate(limit);
        return all;
    }

    let mut scored: Vec<(i64, &String)> = paths
        .iter()
        .filter_map(|path| score(path, &needle).map(|s| (s, path)))
        .collect();

    // Score, then the shorter path, then alphabetical — so the same query
    // twice gives the same list rather than whatever order the walk found.
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.len().cmp(&b.1.len()))
            .then_with(|| a.1.cmp(b.1))
    });

    scored
        .into_iter()
        .take(limit)
        .map(|(_, path)| path.clone())
        .collect()
}

/// How well a path answers a query, or `None` if it does not.
///
/// Scored twice: once against the whole path and once against the filename
/// alone, with the filename worth much more. Somebody typing `session` wants
/// `session.rs`, not the eleven files that happen to live under `sessions/`.
fn score(path: &str, needle: &[char]) -> Option<i64> {
    let hay: Vec<char> = path.chars().flat_map(char::to_lowercase).collect();
    let name_at = hay.iter().rposition(|&c| c == '/').map_or(0, |i| i + 1);

    let whole = run(&hay, 0, needle);
    let name = run(&hay, name_at, needle).map(|s| s + 500);

    let best = whole.into_iter().chain(name).max()?;
    // Ties go to the shorter path: the same letters spread over a longer one is
    // a worse answer to the same question.
    Some(best * 100 - hay.len() as i64)
}

/// One pass of the match, from `from` onwards.
///
/// Leftmost-first. It is not the highest-scoring arrangement of the characters,
/// but it always finds one if one exists, and the bonuses below do the ranking
/// that the arrangement would have.
fn run(hay: &[char], from: usize, needle: &[char]) -> Option<i64> {
    let mut total = 0i64;
    let mut at = from;
    let mut last: Option<usize> = None;

    for &want in needle {
        let found = at + hay[at..].iter().position(|&c| c == want)?;

        let mut point = 1;
        // A run of letters is what somebody was actually typing.
        if last == Some(found.wrapping_sub(1)) {
            point += 6;
        }
        // The start of a word: `st` should find `SessionTab`, not `assets`.
        if found == 0 || matches!(hay[found - 1], '/' | '_' | '-' | '.' | ' ') {
            point += 4;
        }
        total += point;

        last = Some(found);
        at = found + 1;
    }

    Some(total)
}

/// A size in the unit somebody would say it in.
///
/// 101 MB was reading as "0.1 GB", which is both true and no use to anyone
/// deciding whether their file is nearly small enough.
fn readable(bytes: u64) -> String {
    const MB: f64 = 1_048_576.0;
    const GB: f64 = 1_073_741_824.0;

    match bytes as f64 {
        b if b >= GB => format!("{:.1} GB", b / GB),
        b if b >= MB => format!("{:.0} MB", b / MB),
        b => format!("{b:.0} bytes"),
    }
}

/// A path as somebody looking at the workspace would write it.
fn showable(workspace: &Path, path: &Path) -> String {
    path.strip_prefix(workspace)
        .unwrap_or(path)
        .display()
        .to_string()
}

/// Write an agent's own files, readable by nobody else.
///
/// `0600` on the files and `0700` on the directory, because these are
/// credentials — the mode is the whole reason this is a function rather than
/// two lines at the call site.
///
/// Relative paths only, and no climbing out: the names come from the control
/// plane rather than from a person, but a path that escaped the directory
/// would write a credential somewhere nothing cleans up.
/// Separate mutable authentication and thread storage for each run. Copy the old
/// workspace home once on upgrade so native Codex thread resume remains possible.
///
/// Returns the variables it pointed at a directory — the caller hands them to
/// [`redact::Secrets::carried_by`], which exempts a path variable the worker
/// injected by name. Returned rather than named at the call site so that an
/// agent given another directory here is covered without anybody remembering.
async fn prepare_agent_home(
    path: &std::path::Path,
    id: &SessionId,
    agent: ft_core::Agent,
    files: &[(String, String)],
    env: &mut Vec<(String, String)>,
    // Whether this session has skills to put in the same directory.
    wanted: bool,
) -> Result<Vec<&'static str>> {
    let Some(variable) = agent.home_var() else {
        return Ok(Vec::new());
    };
    let has_key = agent
        .api_key_var()
        .is_some_and(|key| env.iter().any(|(k, _)| k == key));
    // `wanted` is whether anything else needs this directory. Skills live
    // inside it for the agents that have one, so a session with skills and an
    // API key — no credential *file* at all — still needs it made and still
    // needs the variable pointing at it.
    if files.is_empty() && !has_key && !wanted {
        return Ok(Vec::new());
    }
    let home = agentd::dir_for(path).join(format!("agent-home-{}", id.as_str()));
    if !home.exists() {
        let old = agentd::dir_for(path).join("agent-home");
        let dest = home.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            fn copy_dir(source: &std::path::Path, dest: &std::path::Path) -> Result<()> {
                std::fs::create_dir_all(dest)?;
                if !source.exists() {
                    return Ok(());
                }
                for entry in std::fs::read_dir(source)? {
                    let entry = entry?;
                    let kind = entry.file_type()?;
                    let target = dest.join(entry.file_name());
                    if kind.is_dir() {
                        copy_dir(&entry.path(), &target)?;
                    } else if kind.is_file() && entry.file_name() != "auth.json" {
                        std::fs::copy(entry.path(), target)?;
                    }
                }
                Ok(())
            }
            copy_dir(&old, &dest)
        })
        .await??;
    }
    if files.is_empty() {
        match tokio::fs::remove_file(home.join("auth.json")).await {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    } else {
        write_agent_home(&home, files).await?;
    }
    if agent == ft_core::Agent::CursorAgent {
        cursor::prepare_home(&home).await?;
    }
    env.retain(|(k, _)| k != variable);
    env.push((variable.to_string(), home.display().to_string()));
    env.extend(
        agent
            .env()
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string())),
    );
    let mut paths = vec![variable];
    if agent == ft_core::Agent::CursorAgent {
        // Each name recorded beside the push that sets it, because the list
        // this returns is what keeps these out of `redact`.
        for (name, directory) in [
            ("CURSOR_CONFIG_DIR", home.join("config")),
            ("CURSOR_DATA_DIR", home.join("data")),
            ("XDG_CONFIG_HOME", home.clone()),
        ] {
            env.push((name.to_string(), directory.display().to_string()));
            paths.push(name);
        }
    }
    Ok(paths)
}

/// Put this session's persona where its supervisor will look for it.
///
/// `0600`, like the credentials next to it: a profile is not a secret, but it
/// is this person's writing and the workspace is shared with whatever the
/// agent runs.
///
/// An empty persona removes the file rather than writing nothing into it. A
/// run that is no longer a profile — relaunched after the profile was taken
/// off it — would otherwise come back as a profile it is no longer, because
/// what the supervisor reads is whatever is on disk.
async fn write_persona(workspace: &std::path::Path, id: &SessionId, persona: &str) -> Result<()> {
    let path = agentd::persona_path(workspace, id.as_str());
    if persona.trim().is_empty() {
        match tokio::fs::remove_file(&path).await {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e).with_context(|| format!("clearing {}", path.display())),
        }
        return Ok(());
    }

    let dir = agentd::dir_for(workspace);
    tokio::fs::create_dir_all(&dir)
        .await
        .with_context(|| format!("making {}", dir.display()))?;
    tokio::fs::write(&path, persona)
        .await
        .with_context(|| format!("writing {}", path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .await
            .with_context(|| format!("locking {}", path.display()))?;
    }

    Ok(())
}

async fn write_agent_home(home: &std::path::Path, files: &[(String, String)]) -> Result<()> {
    tokio::fs::create_dir_all(home)
        .await
        .with_context(|| format!("making {}", home.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(home, std::fs::Permissions::from_mode(0o700))
            .await
            .with_context(|| format!("locking {}", home.display()))?;
    }

    for (name, contents) in files {
        let relative = std::path::Path::new(name);
        if relative.is_absolute()
            || relative
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            anyhow::bail!("{name} is not a name inside the agent's own directory");
        }

        let file = home.join(relative);
        if let Some(parent) = file.parent() {
            tokio::fs::create_dir_all(parent).await.ok();
        }
        tokio::fs::write(&file, contents)
            .await
            .with_context(|| format!("writing {}", file.display()))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))
                .await
                .with_context(|| format!("locking {}", file.display()))?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod watcher_tests {
    use super::*;

    /// Whether a watcher was actually started, judged by what it did rather
    /// than by what is in the map: one with no agent to watch says so, and one
    /// that was never started says nothing at all.
    async fn started(out: &mut mpsc::Receiver<ToServer>) -> bool {
        tokio::time::timeout(std::time::Duration::from_millis(500), out.recv())
            .await
            .is_ok()
    }

    /// Two forwarders on one session send every line twice, and the control
    /// plane cannot tell — it stores one row either way, so it arrives in a
    /// browser as every word written twice.
    #[tokio::test]
    async fn a_second_watcher_is_refused_while_the_first_is_running() {
        let dir = tempfile::tempdir().unwrap();
        let worker = Worker::open(dir.path()).await.unwrap();
        let (tx, mut heard) = mpsc::channel(8);
        let out = Out::merged(tx);
        let id = SessionId::from_stored("s_01watch");

        // Something that does not finish, standing in for a live watcher.
        worker.watching.lock().await.insert(
            id.to_string(),
            tokio::spawn(async { std::future::pending::<()>().await }),
        );

        worker.watch_agent(&id, 0, &out).await;
        assert!(
            !started(&mut heard).await,
            "a second watcher started beside a running one"
        );
    }

    /// And the other way round, which cost a whole session: a watcher started
    /// before the agent was listening fails at once, and its leftover entry
    /// must not stop a real one starting. Treating it as alive meant the
    /// control plane heard not one word of a session that ran perfectly.
    #[tokio::test]
    async fn a_watcher_that_already_died_does_not_hold_the_slot() {
        let dir = tempfile::tempdir().unwrap();
        let worker = Worker::open(dir.path()).await.unwrap();
        let (tx, mut heard) = mpsc::channel(8);
        let out = Out::merged(tx);
        let id = SessionId::from_stored("s_01dead");

        let over = tokio::spawn(async {});
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert!(over.is_finished(), "the stand-in has to be over");
        worker.watching.lock().await.insert(id.to_string(), over);

        worker.watch_agent(&id, 0, &out).await;
        let event = tokio::time::timeout(std::time::Duration::from_millis(500), heard.recv())
            .await
            .expect("a watcher should report that its initial connection failed")
            .expect("the worker should send an event");
        assert!(
            matches!(event, ToServer::AgentUnwatched { session_id } if session_id == id),
            "an initial socket failure must remain an unwatch, not an agent close"
        );
    }

    /// A socket that disappears after Watch was accepted is ambiguous on its
    /// own. A real matching tmux session keeps the conversation open; a tmux
    /// session killed under an established socket proves the agent is gone.
    #[tokio::test]
    async fn abrupt_established_socket_eof_closes_only_when_tmux_is_absent() {
        async fn disconnect(id: SessionId, kill_tmux: bool) -> ToServer {
            use tokio::io::AsyncBufReadExt;

            let dir = tempfile::tempdir().unwrap();
            let tmux = tmux::Tmux::for_session(id.as_str());
            tmux.start(dir.path(), "sleep 30", &[]).await.unwrap();

            let socket = agentd::socket_path(id.as_str());
            tokio::fs::create_dir_all(socket.parent().unwrap())
                .await
                .unwrap();
            let _ = tokio::fs::remove_file(&socket).await;
            let listener = tokio::net::UnixListener::bind(&socket).unwrap();
            let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel();
            let (close_tx, close_rx) = tokio::sync::oneshot::channel();
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let mut reader = tokio::io::BufReader::new(stream);
                let mut frame = String::new();
                reader.read_line(&mut frame).await.unwrap();
                let frame: serde_json::Value = serde_json::from_str(&frame).unwrap();
                assert_eq!(frame["frame"], "Watch");
                accepted_tx.send(()).unwrap();
                let _ = close_rx.await;
                drop(reader);
            });

            let worker = Worker::open(dir.path()).await.unwrap();
            let (tx, mut heard) = mpsc::channel(8);
            let out = Out::merged(tx);
            worker.watch_agent(&id, 0, &out).await;
            accepted_rx.await.unwrap();

            if kill_tmux {
                tmux.kill().await.unwrap();
            }
            close_tx.send(()).unwrap();

            let event = tokio::time::timeout(std::time::Duration::from_secs(3), heard.recv()).await;
            let _ = server.await;
            let _ = tmux.kill().await;
            let _ = tokio::fs::remove_file(&socket).await;

            event
                .expect("the watcher should report the established socket EOF")
                .expect("the worker should send an event")
        }

        let exited = SessionId::new();
        assert!(matches!(
            disconnect(exited.clone(), true).await,
            ToServer::AgentClosed { session_id } if session_id == exited
        ));

        let still_running = SessionId::new();
        assert!(matches!(
            disconnect(still_running.clone(), false).await,
            ToServer::AgentUnwatched { session_id } if session_id == still_running
        ));
    }
}

#[cfg(test)]
mod agent_home_tests {
    use super::*;

    /// The mode is the point. A credential written 0644 into a workspace is a
    /// credential anybody with an account on that host can read.
    #[tokio::test]
    async fn a_credential_is_written_readable_by_nobody_else() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("agent-home");

        write_agent_home(&home, &[("auth.json".into(), "{\"tokens\":{}}".into())])
            .await
            .unwrap();

        let file = home.join("auth.json");
        assert_eq!(
            tokio::fs::read_to_string(&file).await.unwrap(),
            "{\"tokens\":{}}"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = tokio::fs::metadata(&file)
                .await
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "the file has to be private");
            let mode = tokio::fs::metadata(&home)
                .await
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700, "so does the directory holding it");
        }
    }

    /// The names come from the control plane rather than a person, which is a
    /// reason to expect them to be fine and not a reason to trust them: a path
    /// that climbed out would write a credential somewhere nothing cleans up.
    #[tokio::test]
    async fn a_path_that_climbs_out_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("agent-home");

        for escape in ["../stolen.json", "/etc/stolen.json", "a/../../stolen.json"] {
            assert!(
                write_agent_home(&home, &[(escape.into(), "x".into())])
                    .await
                    .is_err(),
                "{escape} should be refused"
            );
        }
        assert!(!dir.path().join("stolen.json").exists());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_core::{Agent, WorkspaceSize};
    use tempfile::TempDir;

    /// The margin the directory an agent comes back to stands on.
    ///
    /// After `rename_workspace` moves the branch, `ft_core::workspace_name`
    /// derives a directory name the workspace has never had — the real one was
    /// named from the branch it was *created* on, and does not move, because an
    /// agent keys its conversation history by working directory. So the
    /// recorded path is the only thing that is right, and it has to win.
    ///
    /// If this stops being true, a second agent or a relaunch after a rename
    /// comes up in the wrong place or refuses to come up at all.
    #[tokio::test]
    async fn the_recorded_path_wins_over_a_name_derived_from_a_moved_branch() {
        let root = TempDir::new().unwrap();
        // What is actually on disk, named from the branch at creation.
        let real = root
            .path()
            .join("agent-okay-team-working-security-84xdh3j1");
        tokio::fs::create_dir_all(&real).await.unwrap();
        // What `workspace_name` now derives, the branch having moved.
        let derived = root.path().join("agent-security-design-review-84xdh3j1");

        assert_eq!(
            workspace_for(Some(real.clone()), derived.clone()).await,
            real,
            "the recorded path has to win, or a renamed workspace is lost"
        );

        // No record — a control plane older than the field. The derived name
        // is all there is, and for a branch that never moved it is right.
        assert_eq!(workspace_for(None, derived.clone()).await, derived);

        // A record pointing at a directory that has since gone falls back
        // rather than insisting on it: `start_agent` then fails by name on the
        // derived path, which is the error somebody can act on.
        let gone = root.path().join("torn-down");
        assert_eq!(workspace_for(Some(gone), derived.clone()).await, derived);
    }

    /// A profile reaches its agent on disk, which is what keeps it off the
    /// command line tmux has to carry.
    ///
    /// And goes again when there is none: what the supervisor reads is
    /// whatever is in the file, so a run that stopped being a profile has to
    /// stop having one here too.
    #[tokio::test]
    async fn a_persona_is_left_for_the_supervisor_and_cleared_when_there_is_none() {
        let workspace = TempDir::new().unwrap();
        let id = SessionId::from_stored("s_01persona".to_string());
        let path = agentd::persona_path(workspace.path(), id.as_str());

        write_persona(
            workspace.path(),
            &id,
            "# You are the \"Orchestrator\" profile",
        )
        .await
        .unwrap();
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .contains("Orchestrator"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(
                mode & 0o777,
                0o600,
                "a person's writing, not world-readable"
            );
        }

        write_persona(workspace.path(), &id, "   ").await.unwrap();
        assert!(!path.exists(), "an empty persona leaves nothing behind");
    }

    /// The refusal somebody actually reads.
    ///
    /// An agent that captures a screenshot puts it in `/tmp`, says so, and the
    /// path it printed is clickable. This used to strip the slash and report
    /// `<workspace>/tmp/shot.png` missing — true, and about a path nobody
    /// named. The sentence has to carry the rule, or the next person spends
    /// their afternoon looking for a file that was never supposed to be found.
    #[test]
    fn an_absolute_path_is_refused_for_being_absolute() {
        let workspace = Path::new("/srv/work");
        let refused = inside(workspace, "/tmp/annotation/shot.png")
            .unwrap_err()
            .to_string();

        assert!(refused.contains("/tmp/annotation/shot.png"), "{refused}");
        assert!(
            refused.contains("absolute"),
            "say what is wrong with it: {refused}"
        );
        assert!(
            refused.contains("workspace"),
            "say what it can reach: {refused}"
        );
    }

    /// The old behaviour, named so it cannot come back by accident: an
    /// absolute path must not be silently reinterpreted as a relative one.
    #[test]
    fn an_absolute_path_is_not_quietly_made_relative() {
        assert!(inside(Path::new("/srv/work"), "/etc/passwd").is_err());
    }

    #[test]
    fn climbing_out_is_still_refused() {
        let refused = inside(Path::new("/srv/work"), "src/../../secrets")
            .unwrap_err()
            .to_string();
        assert!(refused.contains("climbs out"), "{refused}");
    }

    /// And the ordinary case still resolves, including the dotted directory
    /// attachments live in — refusing that would take the Files panel with it.
    #[test]
    fn a_workspace_path_resolves() {
        let workspace = Path::new("/srv/work");
        assert_eq!(
            inside(workspace, "src/main.rs").unwrap(),
            workspace.join("src/main.rs")
        );
        assert_eq!(
            inside(workspace, ".firetower/attachments/shot.png").unwrap(),
            workspace.join(".firetower/attachments/shot.png"),
        );
        // The Files panel asks for the root with an empty string.
        assert_eq!(inside(workspace, "").unwrap(), workspace.to_path_buf());
    }

    /// An agent told nothing runs `docker compose up`, meets `command not
    /// found`, and concludes the workspace is broken. Being told plainly is
    /// the whole point of putting this in the file it reads first.
    #[test]
    fn a_session_without_docker_is_told_so_rather_than_left_to_find_out() {
        let id = SessionId::new();
        let said = Worker::docker_guidance(&ft_core::DockerState::absent(), &id);

        assert!(said.contains("no Docker on this machine"), "{said}");
        assert!(
            !said.contains("docker compose up"),
            "do not suggest the thing that cannot work: {said}"
        );
    }

    /// The two surprises about a shared daemon, in the file that gets read
    /// before anybody trips over either.
    #[test]
    fn a_session_with_docker_is_told_what_it_shares_and_how_to_be_swept() {
        let id = SessionId::new();
        let said = Worker::docker_guidance(&ft_core::DockerState::running("27.0.3"), &id);

        assert!(said.contains("shared"), "the port space is shared: {said}");
        assert!(
            said.contains(&crate::docker::project(&id)),
            "it has to name the project its own containers are in: {said}"
        );
        // The one thing an agent must do for a bare `docker run` to be cleared
        // up. Without the label in front of it, it will not add one.
        assert!(said.contains(crate::docker::SESSION_LABEL), "{said}");
        assert!(said.contains(id.as_str()), "{said}");
    }

    /// A daemon that died has a reason, and the reason is the whole value of
    /// saying anything at all.
    #[test]
    fn a_broken_daemon_carries_why_rather_than_only_that() {
        let id = SessionId::new();
        let said = Worker::docker_guidance(
            &ft_core::DockerState::stopped("failed to start daemon: no space left"),
            &id,
        );
        assert!(said.contains("no space left"), "{said}");

        // And one that would not say why still produces a usable sentence
        // rather than a dangling colon.
        let vague = Worker::docker_guidance(
            &ft_core::DockerState {
                status: ft_core::DockerStatus::Stopped,
                detail: None,
            },
            &id,
        );
        assert!(vague.contains("it did not say why"), "{vague}");
    }

    /// Nothing established means nothing claimed. A guess in either direction
    /// is worse than the silence — and this is what an older worker reports.
    #[test]
    fn an_unestablished_answer_says_nothing_at_all() {
        let said = Worker::docker_guidance(&ft_core::DockerState::default(), &SessionId::new());
        assert!(said.is_empty(), "{said}");
    }

    /// The filename wins over the directory it is in.
    ///
    /// Somebody typing `session` means the file called that, not the eleven
    /// files that happen to live under `sessions/` — which is what a match
    /// against the whole path, scored evenly, hands back.
    #[test]
    fn a_name_beats_the_directory_around_it() {
        let paths = vec![
            "crates/ft-server/src/api/sessions.rs".to_string(),
            "crates/ft-server/src/sessions/mod.rs".to_string(),
            "crates/ft-core/src/session.rs".to_string(),
        ];

        let found = rank(&paths, "session.rs", 10);
        assert_eq!(found[0], "crates/ft-core/src/session.rs");
    }

    /// The letters somebody remembers, in order, with the rest left out.
    #[test]
    fn letters_in_order_are_enough() {
        let paths = vec![
            "web/components/workspace/SessionTab.tsx".to_string(),
            "web/components/Settings.chat.tsx".to_string(),
            "web/app/page.tsx".to_string(),
        ];

        let found = rank(&paths, "sestab", 10);
        assert_eq!(found, vec!["web/components/workspace/SessionTab.tsx"]);
    }

    /// A run of letters beats the same letters scattered, and a shorter path
    /// beats a longer one holding the same match — so the order is the order
    /// somebody would have picked, not the order the walk found them in.
    #[test]
    fn the_closer_match_comes_first() {
        let paths = vec![
            "a/b/c/d/e/tree.tsx".to_string(),
            "tree.tsx".to_string(),
            "the/rest/of/everything.tsx".to_string(),
        ];

        let found = rank(&paths, "tree", 10);
        assert_eq!(found[0], "tree.tsx");
        assert_eq!(found[1], "a/b/c/d/e/tree.tsx");
    }

    /// Nothing typed is not "nothing matches": it is the workspace, in order.
    #[test]
    fn an_empty_query_is_the_whole_list() {
        let paths = vec!["b.rs".to_string(), "a.rs".to_string()];
        assert_eq!(rank(&paths, "  ", 10), vec!["a.rs", "b.rs"]);
    }

    /// Case is not something anybody remembers about a filename.
    #[test]
    fn case_is_not_asked_about() {
        let paths = vec!["web/components/FileGlyph.tsx".to_string()];
        assert_eq!(rank(&paths, "FILEGLYPH", 10).len(), 1);
        assert_eq!(rank(&paths, "fileglyph", 10).len(), 1);
    }

    /// The file a repository asked for, where it asked for it, and invisible
    /// to git.
    ///
    /// In a linked worktree, because that is what a session runs in and it is
    /// not the same thing: a worktree's own `info/exclude` is never read, so a
    /// test in a plain checkout passes while every real session leaves a `.env`
    /// sitting there untracked, waiting to be committed.
    ///
    /// And git is the oracle. `check-ignore` is the question actually being
    /// asked — whether the file is invisible — where reading the exclude file
    /// back only proves we wrote something somewhere.
    #[tokio::test]
    async fn an_env_file_is_written_and_kept_out_of_git() {
        let dir = TempDir::new().unwrap();
        let mirror = dir.path().join("mirror");
        let workspace = dir.path().join("work");

        let git = |args: &[&str], cwd: &Path| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(cwd)
                .output()
                .unwrap()
        };

        std::fs::create_dir_all(&mirror).unwrap();
        git(&["init", "-q", "-b", "main"], &mirror);
        std::fs::write(mirror.join("README.md"), "# demo\n").unwrap();
        git(&["add", "-A"], &mirror);
        git(
            &[
                "-c",
                "user.email=a@b",
                "-c",
                "user.name=t",
                "commit",
                "-qm",
                "init",
            ],
            &mirror,
        );
        git(
            &["worktree", "add", "-q", workspace.to_str().unwrap()],
            &mirror,
        );

        Worker::write_env_file(
            &workspace,
            &ft_proto::EnvFile {
                path: "config/.env".into(),
                variables: vec![
                    (
                        "DATABASE_URL".into(),
                        "postgres://user:pa'ss@host/db".into(),
                    ),
                    ("NOTE".into(), "two words # not a comment".into()),
                ],
            },
        )
        .await
        .unwrap();

        let written = std::fs::read_to_string(workspace.join("config/.env")).unwrap();
        let read_back = ft_core::dotenv::parse(&written);
        assert_eq!(read_back.variables.len(), 2);
        assert_eq!(
            read_back.variables[0].value,
            "postgres://user:pa'ss@host/db"
        );
        assert_eq!(read_back.variables[1].value, "two words # not a comment");

        let ignored = git(&["check-ignore", "config/.env"], &workspace);
        assert!(
            ignored.status.success(),
            "git itself has to be the one that can't see it"
        );

        let untracked = git(&["status", "--porcelain"], &workspace);
        let untracked = String::from_utf8_lossy(&untracked.stdout);
        assert!(
            !untracked.contains(".env"),
            "and it stays out of what an agent would commit: {untracked}"
        );

        // Starting a second session on the same checkout must not write the
        // line again.
        Worker::exclude_from_git(&workspace, "config/.env").await;
        let common = git(&["rev-parse", "--git-common-dir"], &workspace);
        let common = PathBuf::from(String::from_utf8_lossy(&common.stdout).trim().to_string());
        let exclude = std::fs::read_to_string(
            if common.is_absolute() {
                common
            } else {
                workspace.join(common)
            }
            .join("info")
            .join("exclude"),
        )
        .unwrap();
        assert_eq!(
            exclude
                .lines()
                .filter(|l| l.trim() == "config/.env")
                .count(),
            1,
            "and only once"
        );
    }

    /// A path out of the workspace is refused by the side holding the disk.
    #[tokio::test]
    async fn an_env_file_cannot_be_written_outside_the_workspace() {
        let dir = TempDir::new().unwrap();
        let workspace = dir.path().join("work");
        std::fs::create_dir_all(&workspace).unwrap();

        let refused = Worker::write_env_file(
            &workspace,
            &ft_proto::EnvFile {
                path: "../escaped".into(),
                variables: vec![("A".into(), "1".into())],
            },
        )
        .await;

        assert!(refused.is_err(), "a frame is not a promise");
        assert!(!dir.path().join("escaped").exists());
    }

    /// A worker served over a live pipe, with both ends still open.
    ///
    /// [`exchange`] hands the loop a finished slice of bytes and reads what it
    /// wrote once it has stopped. That cannot express the case that matters
    /// here: a frame sent *while* the loop is mid-await, with another task
    /// filling the outbound channel underneath it. This keeps both halves open
    /// so a test can drive the connection the way a control plane does.
    struct Served {
        to_worker: mpsc::UnboundedSender<ToWorker>,
        from_worker: mpsc::UnboundedReceiver<ToServer>,
    }

    impl Served {
        fn send(&self, frame: ToWorker) {
            self.to_worker.send(frame).expect("the worker has stopped");
        }

        /// The next frame this test cares about, or `None` if none arrives.
        ///
        /// Frames the worker sends on its own — `Usage` every five seconds —
        /// are skipped rather than asserted against, so a test says what it is
        /// about instead of restating the whole conversation.
        async fn wait_for(
            &mut self,
            within: std::time::Duration,
            mut matching: impl FnMut(&ToServer) -> bool,
        ) -> Option<ToServer> {
            let deadline = tokio::time::Instant::now() + within;
            loop {
                let left = deadline.saturating_duration_since(tokio::time::Instant::now());
                if left.is_zero() {
                    return None;
                }
                match tokio::time::timeout(left, self.from_worker.recv()).await {
                    Ok(Some(frame)) if matching(&frame) => return Some(frame),
                    Ok(Some(_)) => continue,
                    Ok(None) | Err(_) => return None,
                }
            }
        }
    }

    /// Serve a worker over a duplex pair and hand back both ends.
    fn serve_over_duplex(worker: std::sync::Arc<Worker>) -> Served {
        serve_over_duplex_at(worker, std::time::Duration::ZERO)
    }

    /// The same, over a link that reads at a limited rate.
    ///
    /// The pipe to a real worker is an ssh connection to another machine, and
    /// the failures worth testing here are all failures of *queueing* — which
    /// an in-memory duplex that drains instantly can never produce. `per_frame`
    /// is what makes the far end slower than the worker, so the queue actually
    /// forms.
    fn serve_over_duplex_at(
        worker: std::sync::Arc<Worker>,
        per_frame: std::time::Duration,
    ) -> Served {
        let (ours, theirs) = tokio::io::duplex(16 * 1024);
        let (their_read, their_write) = tokio::io::split(theirs);
        tokio::spawn(async move {
            let _ = worker.serve(their_read, their_write).await;
        });

        let (our_read, our_write) = tokio::io::split(ours);
        let (to_worker, mut outgoing) = mpsc::unbounded_channel::<ToWorker>();
        let (incoming, from_worker) = mpsc::unbounded_channel::<ToServer>();

        let mut writer = ft_proto::FrameWriter::new(our_write);
        tokio::spawn(async move {
            while let Some(frame) = outgoing.recv().await {
                if writer.write(&frame).await.is_err() {
                    break;
                }
            }
        });

        let mut reader = ft_proto::FrameReader::new(our_read);
        tokio::spawn(async move {
            loop {
                if !per_frame.is_zero() {
                    tokio::time::sleep(per_frame).await;
                }
                match reader.read::<ToServer>().await {
                    Ok(frame) => {
                        if incoming.send(frame).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        let served = Served {
            to_worker,
            from_worker,
        };
        served.send(hello());
        served
    }

    /// A session with enough recorded for the worker to answer about it.
    async fn recorded(worker: &Worker, title: &str) -> SessionId {
        let session = SessionId::new();
        worker
            .store
            .create_session(
                &session,
                None,
                title,
                "do a thing",
                None,
                None,
                "Shell",
                WorkspaceSize::Small,
            )
            .await
            .unwrap();
        session
    }

    /// The serve loop must never be the only drain of a channel it also fills.
    ///
    /// [`a_history_longer_than_the_channel_still_replays`] pinned this for
    /// `Resume` and only for `Resume`, so the same deadlock came back through
    /// every other arm that sends: a worker whose outbound channel filled while
    /// the loop was mid-await stopped draining it, and stopped for good. The
    /// connection stayed open and perfectly healthy-looking; the control plane
    /// heard nothing at all and gave the host up as dead fifty seconds later.
    ///
    /// So this asserts the property rather than the frame that happened to
    /// expose it: whatever is in the channel, a `Ping` is still answered.
    #[tokio::test]
    async fn a_full_outbound_channel_never_wedges_the_serve_loop() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let session = recorded(&worker, "A busy one").await;

        // More than the channel holds, appended from underneath the loop the
        // way a tunnel's reader task does — not through a frame the loop is
        // handling, which is the case that was already covered.
        for _ in 0..(OUTBOUND + 500) {
            worker
                .store
                .append(
                    &session,
                    &EventKind::StepProgress {
                        step: ft_core::Step::Fetch,
                        detail: "counting objects".into(),
                    },
                )
                .await
                .unwrap();
        }

        let mut served = serve_over_duplex(worker.clone());

        // Long enough for the one-second tick to have forwarded them. That is
        // what fills the channel: `forward_new_events` sends every event it
        // finds without returning to the loop in between, so past the
        // channel's capacity it is waiting on a drain that only the loop it is
        // running on can perform.
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;

        served.send(ToWorker::Ping);

        let pong = served
            .wait_for(std::time::Duration::from_secs(20), |f| {
                matches!(f, ToServer::Pong)
            })
            .await;

        assert!(
            pong.is_some(),
            "a worker with a full outbound channel must still answer a heartbeat"
        );
    }

    /// A download must not make the worker deaf until it finishes.
    ///
    /// `ReadFile` was not in [`takes_a_while`], so a download ran on the loop
    /// that also reads. Past the outbound channel's capacity the loop blocks
    /// inside its own send, and from then until the last chunk it reads
    /// nothing at all — every other session on the machine goes unanswered.
    ///
    /// The file here is deliberately larger than the channel, because below
    /// that the chunks all fit and the loop never has to wait: the bug only
    /// shows once the queue is full, which is exactly the case a real download
    /// spends nearly all of its time in.
    #[tokio::test]
    async fn a_download_does_not_make_the_worker_deaf() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let session = recorded(&worker, "A big file").await;

        let workspace = home.path().join("workspace");
        tokio::fs::create_dir_all(&workspace).await.unwrap();
        worker
            .store
            .record_workspace(&session, workspace.to_str().unwrap(), session.as_str())
            .await
            .unwrap();

        let big = vec![b'x'; CHUNK * (OUTBOUND + 600)];
        tokio::fs::write(workspace.join("big.bin"), &big)
            .await
            .unwrap();

        let mut served = serve_over_duplex_at(worker.clone(), std::time::Duration::from_millis(2));
        served.send(ToWorker::ReadFile {
            req: "r1".into(),
            session_id: session.clone(),
            path: "big.bin".into(),
        });

        // Only once it is demonstrably streaming is the question worth asking.
        assert!(
            served
                .wait_for(std::time::Duration::from_secs(30), |f| matches!(
                    f,
                    ToServer::FileChunk { .. }
                ))
                .await
                .is_some(),
            "the download should be under way"
        );

        let asked = std::time::Instant::now();
        served.send(ToWorker::Ping);
        let answered = served
            .wait_for(std::time::Duration::from_secs(30), |f| {
                matches!(f, ToServer::Pong)
            })
            .await;
        let took = asked.elapsed();

        assert!(answered.is_some(), "the heartbeat must be answered at all");
        assert!(
            took < std::time::Duration::from_millis(500),
            "a frame arriving mid-download must be read and answered promptly, not \
             after the download drains — took {took:?}"
        );
    }

    /// What is being asked for must not queue behind what is being streamed.
    ///
    /// One pipe carries every preview, terminal and download on this machine,
    /// strictly ordered — so a `Pong` sent behind a page load arrived a page
    /// load later, and the control plane, which gives a host fifty seconds to
    /// say something, could not tell a busy worker from a dead one. The same
    /// queue sat in front of every summary and every commit, which is what
    /// made shipping work impossible while a preview was open.
    #[tokio::test]
    async fn control_frames_overtake_a_saturated_bulk_lane() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let session = recorded(&worker, "A busy one").await;

        let workspace = home.path().join("workspace");
        tokio::fs::create_dir_all(&workspace).await.unwrap();
        worker
            .store
            .record_workspace(&session, workspace.to_str().unwrap(), session.as_str())
            .await
            .unwrap();

        // Bulk, and plenty of it: a download is the same shape as a preview
        // page as far as the pipe is concerned.
        let big = vec![b'x'; CHUNK * 400];
        tokio::fs::write(workspace.join("big.bin"), &big)
            .await
            .unwrap();

        // A link slower than the worker, so a queue actually forms — which is
        // the condition being tested, and the one an in-memory pipe that
        // drains instantly can never produce.
        let mut served = serve_over_duplex_at(worker.clone(), std::time::Duration::from_millis(2));
        served.send(ToWorker::ReadFile {
            req: "r1".into(),
            session_id: session.clone(),
            path: "big.bin".into(),
        });

        // Wait until it is demonstrably streaming before asking anything.
        // Sleeping a fixed time instead would race the download's first frame
        // and end up measuring which task was scheduled first.
        assert!(
            served
                .wait_for(std::time::Duration::from_secs(20), |f| matches!(
                    f,
                    ToServer::FileChunk { .. }
                ))
                .await
                .is_some(),
            "the download should be under way"
        );
        // And then let it get well ahead.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;

        served.send(ToWorker::Ping);

        let mut chunks_first = 0usize;
        let answered = served
            .wait_for(std::time::Duration::from_secs(30), |f| {
                if matches!(f, ToServer::FileChunk { .. }) {
                    chunks_first += 1;
                }
                matches!(f, ToServer::Pong | ToServer::FileChunk { last: true, .. })
            })
            .await;

        assert!(
            matches!(answered, Some(ToServer::Pong)),
            "the heartbeat must arrive before the download ends"
        );
        // A quarter of the download is the line: without overtaking, all four
        // hundred chunks go first. How many are already committed to the pipe
        // when the ping lands varies with the machine (a dozen here, near
        // fifty on a shared runner), so the bound is loose on purpose.
        assert!(
            chunks_first < 100,
            "it should have overtaken the queue, not waited most of it out — \
             {chunks_first} chunks went first"
        );
    }

    /// A stand-in for a session's supervisor.
    ///
    /// Binds the socket the worker looks for, collects the frames handed to it
    /// in the order they arrive, and gives them back. One connection per
    /// frame, because that is what `structured::tell_when_listening` makes.
    ///
    /// `after` is how long to wait before binding. The window this change is
    /// about is the one where a session's socket is briefly not there — a
    /// supervisor that has just restarted under a session that never stopped,
    /// or an ACP process that lost its socket after `session/new` — and a test
    /// that binds first never enters it.
    fn fake_agent(
        session_id: &SessionId,
        expect: usize,
        after: std::time::Duration,
    ) -> tokio::task::JoinHandle<Vec<serde_json::Value>> {
        use tokio::io::AsyncBufReadExt;

        let socket = agentd::socket_path(session_id.as_str());
        tokio::spawn(async move {
            tokio::fs::create_dir_all(socket.parent().unwrap())
                .await
                .unwrap();
            // Never a name a live session could hold: these are `SessionId::new`
            // ids, and the directory is shared with whatever else is running on
            // this machine.
            let _ = tokio::fs::remove_file(&socket).await;
            tokio::time::sleep(after).await;

            let listener = tokio::net::UnixListener::bind(&socket).unwrap();
            let mut heard = Vec::new();
            while heard.len() < expect {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let mut line = String::new();
                let read = tokio::io::BufReader::new(stream).read_line(&mut line).await;
                if read.is_ok() && !line.trim().is_empty() {
                    heard.push(serde_json::from_str(line.trim()).expect("a frame"));
                }
            }
            drop(listener);
            let _ = tokio::fs::remove_file(&socket).await;
            heard
        })
    }

    /// Once this session's socket is there, which is the moment a turn sent
    /// now could overtake one still waiting for it.
    async fn wait_for_socket(session_id: &SessionId) {
        let socket = agentd::socket_path(session_id.as_str());
        for _ in 0..500 {
            if socket.exists() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("the fake agent never bound {}", socket.display());
    }

    /// Turns to one session arrive in the order they were sent.
    ///
    /// The risk in taking `SendTurn` off the read loop, and the reason it is a
    /// queue per session rather than a task per frame. Terminal input has to
    /// arrive in the sequence it was typed.
    ///
    /// The fourth turn here is the one that catches a task per frame. The
    /// first three are sent while the socket is away, so each is sitting in
    /// its retry loop — a hundred milliseconds between attempts — when the
    /// agent comes up. A turn typed at that moment connects on its first try
    /// and arrives in front of all three. Through one queue it cannot: it is
    /// behind them, and the queue is what holds the order the read loop used
    /// to hold by doing the waiting itself.
    #[tokio::test]
    async fn turns_to_one_session_arrive_in_the_order_they_were_sent() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let served = serve_over_duplex(worker);

        let id = SessionId::new();
        let agent = fake_agent(&id, 4, std::time::Duration::from_millis(400));

        // In quick succession, at an agent that is not listening yet.
        for typed in 0..3 {
            served.send(ToWorker::SendTurn {
                session_id: id.clone(),
                message: serde_json::json!({ "method": "session/prompt", "typed": typed }),
            });
        }

        // And one more the moment it is, which is the overtaking one.
        wait_for_socket(&id).await;
        served.send(ToWorker::SendTurn {
            session_id: id.clone(),
            message: serde_json::json!({ "method": "session/prompt", "typed": 3 }),
        });

        let heard = tokio::time::timeout(std::time::Duration::from_secs(20), agent)
            .await
            .expect("the agent should have been reached inside the retry window")
            .unwrap();

        let order: Vec<u64> = heard
            .iter()
            .map(|frame| frame["message"]["typed"].as_u64().expect("the turn"))
            .collect();
        assert_eq!(
            order,
            vec![0, 1, 2, 3],
            "turns to one session have to arrive as they were sent"
        );
    }

    /// One session waiting out its retry window does not silence the worker.
    ///
    /// `SendTurn` ran on the read loop, and reaching an agent can take the
    /// whole thirty seconds — so while one session's socket was away, this
    /// worker read nothing for any session on the machine. With one agent per
    /// host nobody saw it; with a lead and its children sharing one, the stall
    /// spread.
    #[tokio::test]
    async fn a_session_waiting_for_its_agent_does_not_stall_the_others() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let mut served = serve_over_duplex(worker);

        // Nothing is listening for this one and nothing will be, so its send
        // waits out the full window.
        served.send(ToWorker::SendTurn {
            session_id: SessionId::new(),
            message: serde_json::json!({ "method": "session/prompt" }),
        });
        served.send(ToWorker::Ping);

        let answered = served
            .wait_for(std::time::Duration::from_secs(5), |f| {
                matches!(f, ToServer::Pong)
            })
            .await;

        assert!(
            answered.is_some(),
            "the worker should still be answering while one session's send waits"
        );
    }

    /// A delegation result reaches an agent whose socket is briefly away.
    ///
    /// `Answer` had one connect attempt and no retry, which was defensible
    /// while it carried only a person's permission decision. Delegation made
    /// it the vehicle for every tool result a lead produces — `spawn`,
    /// `children`, `update`, `plan`, and the profile and skill calls — and a
    /// `spawn` is answered only once a repository has been cloned and set up,
    /// so it is also the message most often in flight. The one message with no
    /// retry became the one message always in flight.
    #[tokio::test]
    async fn an_answer_waits_for_a_socket_that_is_not_there_yet() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let served = serve_over_duplex(worker);

        let id = SessionId::new();
        let agent = fake_agent(&id, 1, std::time::Duration::from_millis(300));

        served.send(ToWorker::Answer {
            session_id: id.clone(),
            req: "req-1".into(),
            result: serde_json::json!({ "text": "the child is on its way" }),
        });

        let heard = tokio::time::timeout(std::time::Duration::from_secs(20), agent)
            .await
            .expect("the answer should have waited for the socket")
            .unwrap();

        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0]["frame"], "Decide");
        assert_eq!(heard[0]["req"], "req-1");
    }

    /// Only an agent tmux says is gone is reported as gone.
    ///
    /// `AgentUnavailable` takes the session to `Failed`, and the panel it
    /// draws says the agent is not running and offers to start it again. Over
    /// an agent that merely did not answer in time that is wrong twice: the
    /// session is condemned, and the one thing on offer restarts something
    /// that never stopped. So a message that would not go reports itself, and
    /// only a tmux session that is actually absent reports the agent.
    #[test]
    fn a_message_that_would_not_go_only_condemns_a_session_tmux_says_is_gone() {
        let (gone, _) = undelivered_report("a turn", Ok(false));
        assert_eq!(gone, "AgentUnavailable");

        let (there, said) = undelivered_report("an answer", Ok(true));
        assert_eq!(there, "MessageUndelivered");
        assert!(said.contains("an answer"), "{said}");
        assert!(said.contains("still running"), "{said}");

        // Unreadable is unknown, and an unknown is not a death — the same call
        // `watch_agent` makes when this probe will not answer.
        let (unknown, said) = undelivered_report(
            "a turn",
            Err(anyhow::anyhow!(
                "checking firetower-s_1: connection refused"
            )),
        );
        assert_eq!(unknown, "MessageUndelivered");
        assert!(said.contains("not assumed gone"), "{said}");
    }

    /// Nothing that crosses the connection carries this host's filesystem.
    ///
    /// These sentences are written into a session's timeline and kept. The
    /// chain a send fails with ends in the socket it could not reach, which
    /// names the account this worker runs as — so the chain stays in the log
    /// and the diagnosis is composed instead. Asserted rather than trusted,
    /// because the natural way to write any of these three is to pass the
    /// error straight through.
    #[test]
    fn what_a_failed_send_reports_upward_carries_no_path() {
        let probes = [
            Ok(false),
            Ok(true),
            Err(anyhow::anyhow!(
                "no server running on /tmp/tmux-501/default"
            )),
        ];
        for present in probes {
            let (_, said) = undelivered_report("a turn", present);
            assert!(
                !said.contains('/'),
                "a path reached the control plane: {said}"
            );
            assert!(
                said.contains("30s"),
                "how long it was given is the part somebody acts on: {said}"
            );
        }
    }

    /// A pane that outlived its agent must not block the way back.
    ///
    /// `tmux has-session` is true for a healthy agent and just as true for the
    /// shell left behind when one exits, and `start` refused on that alone. So
    /// a session whose agent had gone — an account out of credit does it —
    /// could never be relaunched: every attempt was refused with "is already
    /// running" about a corpse, and marked the run failed again. Three of them
    /// sat like that, reading to their owner as crashed agents.
    #[tokio::test]
    async fn a_tmux_session_with_no_agent_in_it_is_not_mistaken_for_a_running_one() {
        let id = SessionId::new();
        let tmux = tmux::Tmux::for_session(id.as_str());

        // Nothing yet.
        assert_eq!(standing(&tmux, &id).await, Standing::Fresh);

        // A pane with no agent in it: a shell, exactly what tmux keeps when an
        // agent exits and nothing tears the session down.
        let dir = TempDir::new().unwrap();
        tmux.start(dir.path(), "sleep 30", &[]).await.unwrap();
        assert!(tmux.exists().await, "the fixture should be there");

        assert_eq!(
            standing(&tmux, &id).await,
            Standing::Abandoned,
            "a session with nothing listening is one to replace, not to refuse"
        );

        cleanup(&id).await;
        assert_eq!(standing(&tmux, &id).await, Standing::Fresh);
    }

    /// A second agent in a workspace inherits where its repositories are.
    ///
    /// `record_checkout` only ever runs while a workspace is being *cut*, so
    /// every agent added to one afterwards had no checkout rows of its own.
    /// `summarize` reads those rows to know which directory each repository is
    /// in; with none it falls back to "the workspace is the checkout" and runs
    /// git at the workspace root. For a workspace whose repository sits in a
    /// named subdirectory — which is every workspace with a slug — that is the
    /// wrong directory, and git says `fatal: not a git repository`.
    #[tokio::test]
    async fn an_agent_added_to_a_workspace_knows_where_its_repositories_are() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());

        let first = recorded(&worker, "The one that cut it").await;
        let workspace = home.path().join("workspace");
        tokio::fs::create_dir_all(workspace.join("sandbox-firetower"))
            .await
            .unwrap();
        worker
            .store
            .record_workspace(&first, workspace.to_str().unwrap(), first.as_str())
            .await
            .unwrap();
        worker
            .store
            .record_checkout(
                &first,
                0,
                "kevinpiac/sandbox-firetower",
                "https://example.invalid/kevinpiac/sandbox-firetower.git",
                "main",
                "agent/test-3",
                "sandbox-firetower",
                false,
            )
            .await
            .unwrap();

        let second = recorded(&worker, "The one that joined").await;
        worker
            .store
            .record_workspace(&second, workspace.to_str().unwrap(), second.as_str())
            .await
            .unwrap();

        // What `start_agent` does for a second agent, which it did not before.
        for (position, c) in worker
            .store
            .checkouts_of(&first)
            .await
            .unwrap()
            .iter()
            .enumerate()
        {
            worker
                .store
                .record_checkout(
                    &second,
                    position as i64,
                    &c.slug,
                    &c.remote,
                    &c.base,
                    &c.branch,
                    &c.path,
                    c.unborn,
                )
                .await
                .unwrap();
        }

        let mine = worker.store.checkouts_of(&second).await.unwrap();
        assert_eq!(
            mine.len(),
            1,
            "the joining agent has the workspace's repositories"
        );
        assert_eq!(
            mine[0].path, "sandbox-firetower",
            "and above all where it is — an empty path here is the workspace root, \
             which is the wrong directory and the whole of this bug"
        );

        // The summary now reaches a real worktree rather than the root. It is
        // not a git repository in this fixture either, but the difference is
        // the one that matters: a row carrying git's sentence, not a failed
        // request that the control plane reports as an unreachable machine.
        let summaries = worker
            .summarize(&second)
            .await
            .expect("reported, not fatal");
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].slug, "kevinpiac/sandbox-firetower");
        assert!(summaries[0].trouble.is_some());
    }

    /// The same tolerance for a workspace with no checkout rows at all.
    ///
    /// A `?` here failed the whole request, and `session_work` stamped that
    /// `HostUnreachable` — so a machine that answered was reported as gone.
    #[tokio::test]
    async fn a_workspace_that_is_not_a_repository_is_reported_not_fatal() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        // With a branch and a base: `refs_of` reads them off the session row,
        // and without them `summarize` answers "nothing here" long before it
        // reaches the branch under test.
        let session = SessionId::new();
        worker
            .store
            .create_session(
                &session,
                None,
                "No checkouts recorded",
                "do a thing",
                Some("agent/test-3"),
                Some("main"),
                "Shell",
                WorkspaceSize::Small,
            )
            .await
            .unwrap();

        let workspace = home.path().join("workspace");
        tokio::fs::create_dir_all(&workspace).await.unwrap();
        worker
            .store
            .record_workspace(&session, workspace.to_str().unwrap(), session.as_str())
            .await
            .unwrap();
        let summaries = worker
            .summarize(&session)
            .await
            .expect("a workspace git cannot read is an answer, not an error");
        assert_eq!(summaries.len(), 1);
        assert!(
            summaries[0].trouble.is_some(),
            "carrying what git actually said"
        );
    }

    /// A checkout git cannot read is news, not silence.
    ///
    /// It used to be dropped from the answer with only a line in this worker's
    /// log — `summarising: fatal: not a git repository`. The control plane then
    /// had no row for it and filled one with zeros, and zero is exactly what a
    /// session with nothing left to commit looks like. So the one fact that
    /// would have explained an empty screen was the one thing never sent.
    #[tokio::test]
    async fn a_checkout_that_cannot_be_read_is_reported_not_dropped() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let session = recorded(&worker, "A broken worktree").await;

        let workspace = home.path().join("workspace");
        tokio::fs::create_dir_all(workspace.join("backend"))
            .await
            .unwrap();
        worker
            .store
            .record_workspace(&session, workspace.to_str().unwrap(), session.as_str())
            .await
            .unwrap();
        // A directory, and deliberately not a repository.
        worker
            .store
            .record_checkout(
                &session,
                0,
                "acme/backend",
                "https://example.invalid/acme/backend.git",
                "main",
                "agent/fix",
                "backend",
                false,
            )
            .await
            .unwrap();

        let summaries = worker.summarize(&session).await.unwrap();

        assert_eq!(summaries.len(), 1, "the checkout must still get a row");
        let trouble = summaries[0]
            .trouble
            .as_deref()
            .expect("a checkout that could not be read must say why");
        assert!(
            trouble.contains("not a git repository"),
            "it should carry what git actually said, got: {trouble}"
        );
    }

    /// A directory leaves the workspace as one zip, with its tree intact.
    ///
    /// The three things that have to hold, because each was a way for the
    /// first version of this to be useless: the entries are named *relative to
    /// the directory asked for* rather than carrying the worker's absolute
    /// paths, the nesting survives, and a symlink is skipped rather than
    /// followed — one pointing at `/` would make this an archive of the
    /// machine.
    #[tokio::test]
    async fn a_directory_comes_back_as_a_zip() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let session = recorded(&worker, "Something to download").await;

        let workspace = home.path().join("workspace");
        tokio::fs::create_dir_all(workspace.join("out/clips"))
            .await
            .unwrap();
        worker
            .store
            .record_workspace(&session, workspace.to_str().unwrap(), session.as_str())
            .await
            .unwrap();

        tokio::fs::write(workspace.join("out/notes.txt"), b"keep me")
            .await
            .unwrap();
        tokio::fs::write(workspace.join("out/clips/one.mp4"), vec![b'v'; 4096])
            .await
            .unwrap();
        // Outside what was asked for, so it must not be in the archive.
        tokio::fs::write(workspace.join("elsewhere.txt"), b"not this")
            .await
            .unwrap();

        #[cfg(unix)]
        std::os::unix::fs::symlink("/", workspace.join("out/root")).unwrap();

        let out = exchange(
            &worker,
            vec![
                hello(),
                ToWorker::ReadArchive {
                    req: "a1".into(),
                    session_id: session.clone(),
                    path: "out".into(),
                },
            ],
        )
        .await;

        let size = out
            .iter()
            .find_map(|f| match f {
                ToServer::FileOpened { result, .. } => Some(result.clone()),
                _ => None,
            })
            .expect("it should answer with a size before any bytes");
        let size = size.expect("building the archive should not refuse");
        assert!(size > 0, "an archive of two files is not empty");

        let mut bytes = Vec::new();
        for frame in &out {
            if let ToServer::FileChunk { data, .. } = frame {
                bytes.extend_from_slice(&ft_proto::decode(data).expect("chunks are base64"));
            }
        }
        assert_eq!(bytes.len() as u64, size, "the size must describe the body");

        let read = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("it should be a zip");
        let mut names: Vec<String> = read
            .file_names()
            .map(|name| name.expect("every name we write is utf-8").to_string())
            .collect();
        names.sort();

        assert_eq!(
            names,
            vec!["clips/one.mp4".to_string(), "notes.txt".to_string()],
            "named relative to the directory asked for, nesting kept, link skipped \
             and nothing from outside it"
        );

        cleanup(&session).await;
    }

    /// Asking for a file gets an archive holding exactly that file.
    ///
    /// Allowed because it is how a large log becomes a small download, and the
    /// interface offers it beside the plain download for every file. The entry
    /// is named after the file and not after the chain of directories above
    /// it, which is what it would be if the root were the workspace.
    #[tokio::test]
    async fn a_single_file_can_be_zipped_on_its_own() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let session = recorded(&worker, "One file").await;

        let workspace = home.path().join("workspace");
        tokio::fs::create_dir_all(workspace.join("deep/down"))
            .await
            .unwrap();
        worker
            .store
            .record_workspace(&session, workspace.to_str().unwrap(), session.as_str())
            .await
            .unwrap();
        tokio::fs::write(workspace.join("deep/down/agent.log"), vec![b'a'; 100_000])
            .await
            .unwrap();

        let out = exchange(
            &worker,
            vec![
                hello(),
                ToWorker::ReadArchive {
                    req: "a2".into(),
                    session_id: session.clone(),
                    path: "deep/down/agent.log".into(),
                },
            ],
        )
        .await;

        let mut bytes = Vec::new();
        for frame in &out {
            if let ToServer::FileChunk { data, .. } = frame {
                bytes.extend_from_slice(&ft_proto::decode(data).expect("chunks are base64"));
            }
        }

        let zipped = bytes.len();
        let read = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("it should be a zip");
        let names: Vec<String> = read
            .file_names()
            .map(|name| name.expect("every name we write is utf-8").to_string())
            .collect();
        assert_eq!(
            names,
            vec!["agent.log".to_string()],
            "the file, not the path to it"
        );
        // A hundred thousand identical bytes is the easiest thing there is to
        // deflate, so this also proves the entries are actually compressed.
        assert!(
            zipped < 100_000,
            "it should be smaller than what went in, got {zipped}"
        );

        cleanup(&session).await;
    }

    /// A path that climbs out is refused, and refused *before* a size.
    ///
    /// The same rule as every other read, asked again here because this one
    /// walks a tree: `../..` as a directory would archive somebody's home.
    #[tokio::test]
    async fn an_archive_cannot_climb_out_of_the_workspace() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let session = recorded(&worker, "Nope").await;

        let workspace = home.path().join("workspace");
        tokio::fs::create_dir_all(&workspace).await.unwrap();
        worker
            .store
            .record_workspace(&session, workspace.to_str().unwrap(), session.as_str())
            .await
            .unwrap();

        let out = exchange(
            &worker,
            vec![
                hello(),
                ToWorker::ReadArchive {
                    req: "a3".into(),
                    session_id: session.clone(),
                    path: "../..".into(),
                },
            ],
        )
        .await;

        let answer = out
            .iter()
            .find_map(|f| match f {
                ToServer::FileOpened { result, .. } => Some(result.clone()),
                _ => None,
            })
            .expect("it should still answer");
        assert!(answer.is_err(), "climbing out must be refused");
        assert!(
            !out.iter().any(|f| matches!(f, ToServer::FileChunk { .. })),
            "and not a byte should follow a refusal"
        );

        cleanup(&session).await;
    }

    /// Drive a worker over an in-memory pipe, the way the control plane does.
    async fn exchange(worker: &std::sync::Arc<Worker>, frames: Vec<ToWorker>) -> Vec<ToServer> {
        let mut input = Vec::new();
        for f in frames {
            input.extend_from_slice(&serde_json::to_vec(&f).unwrap());
            input.push(b'\n');
        }

        let mut output = Vec::new();
        worker.clone().serve(&input[..], &mut output).await.unwrap();

        String::from_utf8_lossy(&output)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// Kill whatever a test started, so a run never leaves agents behind.
    async fn cleanup(id: &SessionId) {
        let _ = tmux::Tmux::for_session(id.as_str()).kill().await;
    }

    /// A detached process in a workspace, of the kind teardown has to find
    /// again with no parent left to ask.
    ///
    /// `None` where the platform hands teardown no handle at all — a Linux
    /// host with no cgroup v2 — and there is nothing for the caller to assert.
    ///
    /// What gets started differs because the handles do. On Linux the shell
    /// joins the workspace's cgroup before forking, the way a pane does, and
    /// anything at all will do after that. On macOS the handle is the session
    /// tag the process inherits, so it has to be a binary whose environment
    /// can be read — and `/bin/sleep`, the obvious choice, is not one. See
    /// the "What the tag cannot see" section of the `strays` module header
    /// for whose environments are hidden and why it is silent about it. This
    /// test binary is not one of them, so it is what gets started, sitting
    /// still in `strays::tests::the_sleeper`.
    fn detached_in(workspace: &std::path::Path, session: &SessionId) -> Option<i32> {
        if !cgroup::available() && !cfg!(target_os = "macos") {
            return None;
        }

        let join = match cgroup::available() {
            true => format!(
                "echo $$ > {};",
                cgroup::agents_dir(workspace).join("cgroup.procs").display()
            ),
            false => String::new(),
        };
        let command = match cfg!(target_os = "macos") {
            true => format!(
                "'{}' --exact strays::tests::the_sleeper --ignored",
                std::env::current_exe().ok()?.display()
            ),
            false => "sleep 60".to_string(),
        };

        let started = std::process::Command::new("sh")
            .env(ft_core::SESSION_ENV, session.as_str())
            .env("FT_STRAY_SLEEPER", "1")
            .args([
                "-c",
                &format!("{join} {command} >/dev/null 2>&1 </dev/null & echo $!"),
            ])
            .output()
            .expect("the shell should run");

        let pid: i32 = String::from_utf8_lossy(&started.stdout)
            .trim()
            .parse()
            .expect("the shell should have said the pid");

        // Started is not the same as findable, and teardown is about to go
        // looking. On Linux the shell joined the cgroup before it forked, so
        // the child is in it from birth and running is the whole of it. On
        // macOS the handle is the environment, and a process has none to read
        // until it has finished `exec`ing — see `strays::visible`, which is
        // the same wait the tests over there do, for the same reason.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            #[cfg(target_os = "macos")]
            let ready = crate::strays::visible(pid, session.as_str());
            #[cfg(not(target_os = "macos"))]
            let ready = running(pid);

            if ready {
                return Some(pid);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        // Rather than handing back a decoy nothing can see, which would make
        // the assertions below pass for the wrong reason.
        panic!("the decoy {pid} never became something teardown could find")
    }

    /// Whether a pid is still a process that is running.
    ///
    /// Not merely `kill(pid, 0)`. A process that has been killed but not yet
    /// reaped still answers that, and who reaps an orphan is whatever PID 1
    /// happens to be — in a container that is sometimes a shell blocked
    /// waiting on the test run itself, which reaps nothing until it exits.
    /// Linux can be asked what state a process is in; macOS reparents orphans
    /// onto launchd, which takes them as they go.
    fn running(pid: i32) -> bool {
        // SAFETY: signal 0 asks whether a pid exists and sends nothing.
        if unsafe { libc::kill(pid, 0) } != 0 {
            return false;
        }

        #[cfg(target_os = "linux")]
        if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            // `pid (comm) state …`, and a comm may hold spaces and brackets of
            // its own, so the state is the character after the last `)`.
            if let Some((_, rest)) = stat.rsplit_once(')') {
                return !rest.trim_start().starts_with('Z');
            }
        }
        true
    }

    fn hello() -> ToWorker {
        ToWorker::Hello {
            protocol: PROTOCOL_VERSION,
            client_version: "test".into(),
        }
    }

    /// A worker with a longer history than it can hold in flight.
    ///
    /// Replaying used to happen on the serve loop, so the send that filled the
    /// outbound channel blocked the only task that drains it. The worker went
    /// silent with the connection still open, the control plane recorded
    /// nothing, and every reconnect replayed the same events into the same
    /// deadlock.
    #[tokio::test]
    async fn a_history_longer_than_the_channel_still_replays() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());

        let session = SessionId::new();
        worker
            .store
            .create_session(
                &session,
                None,
                "A long one",
                "do a thing",
                None,
                None,
                "Shell",
                WorkspaceSize::Small,
            )
            .await
            .unwrap();

        let count = OUTBOUND + 100;
        for _ in 0..count {
            worker
                .store
                .append(
                    &session,
                    &EventKind::StepProgress {
                        step: ft_core::Step::Fetch,
                        detail: "counting objects".into(),
                    },
                )
                .await
                .unwrap();
        }

        let out = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            exchange(&worker, vec![hello(), ToWorker::Resume { since: 0 }]),
        )
        .await
        .expect("replaying must not wedge the worker");

        let replayed = out
            .iter()
            .filter(|f| matches!(f, ToServer::Event { .. }))
            .count();

        assert_eq!(replayed, count, "every event should have been sent");
    }

    async fn origin() -> (TempDir, String) {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        for args in [
            vec!["init", "--initial-branch=main", "."],
            vec!["config", "user.email", "t@firetower.dev"],
            vec!["config", "user.name", "T"],
        ] {
            tokio::process::Command::new("git")
                .args(&args)
                .current_dir(p)
                .output()
                .await
                .unwrap();
        }
        tokio::fs::write(p.join("README.md"), "# fixture\n")
            .await
            .unwrap();
        for args in [vec!["add", "."], vec!["commit", "-m", "first"]] {
            tokio::process::Command::new("git")
                .args(&args)
                .current_dir(p)
                .output()
                .await
                .unwrap();
        }
        let remote = p.to_str().unwrap().to_string();
        (dir, remote)
    }

    fn spec(remote: &str, id: &SessionId, setup: Option<&str>) -> ToWorker {
        ToWorker::CreateWorkspace(Box::new(CreateWorkspace {
            session_id: id.clone(),
            repos: vec![ft_proto::RepoSpec {
                remote: remote.to_string(),
                slug: "acme/backend".into(),
                base: "main".into(),
                branch: "agent/fix-retries".into(),
                path: "backend".into(),
                setup: setup.map(str::to_string),
                env_file: None,
                credential: None,
            }],
            prompt: "Fix retry handling for Stripe webhooks".into(),
            // A shell, not a real agent: these tests should not launch
            // anything that talks to a network or expects a subscription.
            agent: Agent::Shell,
            size: WorkspaceSize::Medium,
            share: ft_core::Share::Equal,
            workspace: id.as_str().to_string(),
            env: vec![],
            agent_home: vec![],
            skills: vec![],
            skills_required: false,
            persona: String::new(),
            setup: None,
        }))
    }

    #[tokio::test]
    async fn the_handshake_comes_first() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let out = exchange(&worker, vec![hello(), ToWorker::Ping]).await;

        assert!(matches!(
            out[0],
            ToServer::Hello {
                protocol: PROTOCOL_VERSION,
                ..
            }
        ));
        assert!(matches!(out[1], ToServer::Pong));
    }

    #[tokio::test]
    async fn a_protocol_mismatch_refuses_loudly() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());

        let input = serde_json::to_vec(&ToWorker::Hello {
            protocol: 99,
            client_version: "future".into(),
        })
        .unwrap();

        let err = worker.serve(&input[..], Vec::new()).await.unwrap_err();
        assert!(format!("{err:#}").contains("protocol 99"), "{err:#}");
    }

    #[tokio::test]
    async fn building_a_workspace_narrates_every_step() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        let out = exchange(&worker, vec![hello(), spec(&remote, &id, None)]).await;

        let labels: Vec<&str> = out
            .iter()
            .filter_map(|f| match f {
                // A slower fetch emits progress updates between its start and
                // finish. Those updates are not additional lifecycle steps.
                ToServer::Event {
                    kind: EventKind::StepProgress { .. },
                    ..
                } => None,
                ToServer::Event { kind, .. } => Some(kind.label()),
                _ => None,
            })
            .collect();

        // Every step says it has begun before it does the work, which is the
        // whole point: a fetch that takes minutes should be visible while it
        // takes them, not only once it is over.
        assert_eq!(
            labels,
            vec![
                "Session created",
                // The workspace comes first now: it is the directory the
                // checkouts go into, so it has to exist before any of them do.
                "Making the workspace",
                "Started the workspace",
                "Fetching the repository",
                "Fetched the repository",
                "Creating the worktree",
                "Added a worktree",
                "Starting the agent",
                "Opened tmux",
                "Launched the agent",
                "Status",
            ]
        );

        cleanup(&id).await;
    }

    #[tokio::test]
    async fn native_host_tools_and_source_survive_workspace_cleanup() {
        use std::os::unix::fs::PermissionsExt;
        let (origin_dir, remote) = origin().await;
        let tools = TempDir::new().unwrap();
        let executable = tools.path().join("video-tool");
        tokio::fs::write(&executable, "#!/bin/sh\nprintf host-tool-ran\n")
            .await
            .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        let marker = tools.path().join("result");
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let other = home.path().join("unrelated-application");
        tokio::fs::write(&other, "keep").await.unwrap();
        let id = SessionId::new();
        let setup = format!("'{}' > '{}'", executable.display(), marker.display());
        let created = exchange(&worker, vec![hello(), spec(&remote, &id, Some(&setup))]).await;
        assert!(
            created.iter().any(|frame| matches!(
                frame,
                ToServer::Event {
                    kind: EventKind::AgentLaunched { .. },
                    ..
                }
            )),
            "{created:?}"
        );
        assert_eq!(
            tokio::fs::read_to_string(&marker).await.unwrap(),
            "host-tool-ran"
        );
        exchange(
            &worker,
            vec![
                hello(),
                ToWorker::Destroy {
                    session_id: id.clone(),
                    force: true,
                },
            ],
        )
        .await;
        assert!(executable.exists());
        assert!(origin_dir.path().join("README.md").exists());
        assert_eq!(tokio::fs::read_to_string(&other).await.unwrap(), "keep");
        assert!(!worker.git.worktree_path(id.as_str()).exists());
        cleanup(&id).await;
    }

    /// The plan and the narration have to agree, or the checklist ticks off
    /// steps that never appear and waits forever on ones that did.
    #[tokio::test]
    async fn every_planned_step_is_both_started_and_finished() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        let out = exchange(&worker, vec![hello(), spec(&remote, &id, None)]).await;

        let kinds: Vec<&EventKind> = out
            .iter()
            .filter_map(|f| match f {
                ToServer::Event { kind, .. } => Some(kind),
                _ => None,
            })
            .collect();

        for step in ft_core::Step::plan(true, false) {
            assert!(
                kinds
                    .iter()
                    .any(|k| matches!(k, EventKind::StepStarted { step: s } if *s == step)),
                "{step:?} never said it had started"
            );
            assert!(
                kinds
                    .iter()
                    .any(|k| ft_core::Step::completed_by(k) == Some(step)),
                "{step:?} never finished"
            );
        }

        cleanup(&id).await;
    }

    /// The bug that made every long session look frozen: while a workspace was
    /// being built, the worker answered nothing and heard nothing.
    ///
    /// A slow build here is a repository whose setup script sleeps. Everything
    /// the worker says during it — and its answer to a question asked in the
    /// middle — has to come out anyway.
    #[tokio::test]
    async fn a_slow_build_does_not_stop_the_worker_talking() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        let mut build = spec(&remote, &id, None);
        if let ToWorker::CreateWorkspace(ref mut c) = build {
            c.repos[0].setup = Some("sleep 2".into());
        }

        // The Ping arrives while the build is still sleeping. Before this was
        // fixed its Pong waited for the build to finish; now it overtakes it.
        let out = exchange(&worker, vec![hello(), build, ToWorker::Ping]).await;

        let order: Vec<usize> = out
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                matches!(f, ToServer::Pong)
                    || matches!(
                        f,
                        ToServer::Event {
                            kind: EventKind::AgentLaunched { .. },
                            ..
                        }
                    )
            })
            .map(|(i, _)| i)
            .collect();

        assert_eq!(order.len(), 2, "expected a Pong and a launch");
        assert!(
            order[0] < order[1],
            "the Pong should not have waited for the build"
        );

        cleanup(&id).await;
    }

    /// Every event this worker wrote into its own database, by label and as
    /// the JSON that was persisted.
    ///
    /// Read back rather than reasoned about. The claim these two tests make
    /// is about bytes in `worker.db`, which is append-only and never pruned,
    /// so asserting on what the worker *sent* would be asserting on the
    /// wrong thing.
    async fn stored_events(worker: &Worker) -> Vec<(String, String)> {
        worker
            .store
            .events_since(0)
            .await
            .unwrap()
            .into_iter()
            .map(|e| {
                (
                    e.kind.label().to_string(),
                    serde_json::to_string(&e.kind).unwrap(),
                )
            })
            .collect()
    }

    /// **A secret the session carries, printed by a setup script that then
    /// fails.**
    ///
    /// The script runs with the whole session environment, so anything it or
    /// anything it starts writes to stderr can hold one: a connection string
    /// inside a database error, `set -x`, a tool echoing its configuration
    /// on a bad credential. That stderr is the message of a stored `Failed`
    /// event.
    #[tokio::test]
    async fn a_secret_a_failing_setup_script_printed_is_not_in_the_stored_event() {
        const SECRET: &str = "sk_live_51QxR7mKv9ZtB3nWfA8";

        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        let mut build = spec(&remote, &id, None);
        if let ToWorker::CreateWorkspace(ref mut c) = build {
            c.env = vec![("STRIPE_KEY".to_string(), SECRET.to_string())];
            // The script never names the value, only the variable. The one
            // route from the environment into an event is the leak this test
            // is about.
            c.repos[0].setup = Some(r#"echo "charge failed: $STRIPE_KEY" >&2; exit 1"#.into());
        }

        exchange(&worker, vec![hello(), build]).await;

        let stored = stored_events(&worker).await;
        assert!(!stored.is_empty(), "the session recorded nothing at all");
        for (label, payload) in &stored {
            assert!(!payload.contains(SECRET), "{label} kept it: {payload}");
        }

        let (_, failure) = stored
            .iter()
            .find(|(label, _)| label == "Failed")
            .expect("a setup script that exits 1 fails the checkout");

        // Still worth reading. A failure that says only that it failed sends
        // somebody to the host with ssh, which is the thing these events
        // exist to avoid.
        assert!(
            failure.contains("[redacted: STRIPE_KEY]"),
            "the reader should see which variable stood there: {failure}"
        );
        assert!(
            failure.contains("charge failed:") && failure.contains("exited 1"),
            "the rest of the line is what makes it debuggable: {failure}"
        );

        cleanup(&id).await;
    }

    /// **A credential written into the setup script itself.**
    ///
    /// `export STRIPE_KEY=sk_live_…` is what people paste into one, and the
    /// script's whole text used to go into `SetupFinished` on every run that
    /// worked. The happy path, so it fired far more often than the failure
    /// above.
    ///
    /// Nothing in the environment holds this value, so redaction is not what
    /// saves it: the only fix is not writing the script down.
    #[tokio::test]
    async fn a_setup_script_is_not_copied_into_the_event_saying_it_ran() {
        const SECRET: &str = "sk_live_51QxR7mKv9ZtB3nWfA8";

        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        let script = format!("export STRIPE_KEY={SECRET}\ntrue\n");
        exchange(&worker, vec![hello(), spec(&remote, &id, Some(&script))]).await;

        let stored = stored_events(&worker).await;
        for (label, payload) in &stored {
            assert!(!payload.contains(SECRET), "{label} kept it: {payload}");
        }

        let (_, finished) = stored
            .iter()
            .find(|(label, _)| label == "Ran the setup script")
            .expect("the script succeeded, so setup finished");

        assert!(
            !finished.contains("export"),
            "no part of the script belongs in here: {finished}"
        );
        assert!(
            finished.contains("acme/backend"),
            "which repository's setup ran is the part worth keeping: {finished}"
        );

        cleanup(&id).await;
    }

    #[tokio::test]
    async fn a_bare_agent_gets_a_workspace_with_nothing_in_it() {
        // No repository: somewhere to work, no mirror, no worktree, no branch.
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        let out = exchange(
            &worker,
            vec![
                hello(),
                ToWorker::CreateWorkspace(Box::new(CreateWorkspace {
                    session_id: id.clone(),
                    repos: vec![],
                    prompt: "poke around".into(),
                    agent: Agent::Shell,
                    size: WorkspaceSize::Medium,
                    share: ft_core::Share::Equal,
                    workspace: id.as_str().to_string(),
                    env: vec![],
                    agent_home: vec![],
                    skills: vec![],
                    skills_required: false,
                    persona: String::new(),
                    setup: None,
                })),
            ],
        )
        .await;

        let labels: Vec<&str> = out
            .iter()
            .filter_map(|f| match f {
                ToServer::Event { kind, .. } => Some(kind.label()),
                _ => None,
            })
            .collect();

        assert!(
            !labels.contains(&"Fetched the repository") && !labels.contains(&"Added a worktree"),
            "nothing should be cloned: {labels:?}"
        );
        assert!(labels.contains(&"Launched the agent"), "{labels:?}");

        let path = worker.store().workspace_path(&id).await.unwrap().unwrap();
        assert!(std::path::Path::new(&path).exists(), "it still needs a cwd");
        assert!(
            worker.store().branch_of(&id).await.unwrap().is_none(),
            "there is no branch without a repository"
        );

        cleanup(&id).await;
    }

    /// A second agent, in a workspace the first one made.
    ///
    /// The point of the whole arrangement: one directory, two agents, each with
    /// its own session id — which is what gives each its own socket and its own
    /// tmux without anything being invented for it.
    #[tokio::test]
    async fn a_second_agent_joins_a_workspace_that_exists() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let first = SessionId::new();

        // A place, made the usual way.
        exchange(
            &worker,
            vec![
                hello(),
                ToWorker::CreateWorkspace(Box::new(CreateWorkspace {
                    session_id: first.clone(),
                    repos: vec![],
                    prompt: String::new(),
                    agent: Agent::Shell,
                    size: WorkspaceSize::Medium,
                    share: ft_core::Share::Equal,
                    workspace: first.as_str().to_string(),
                    env: vec![],
                    agent_home: vec![],
                    skills: vec![],
                    skills_required: false,
                    persona: String::new(),
                    setup: None,
                })),
            ],
        )
        .await;

        let path = worker
            .store()
            .workspace_path(&first)
            .await
            .unwrap()
            .unwrap();

        // And another agent in it.
        let second = SessionId::new();
        let out = exchange(
            &worker,
            vec![
                hello(),
                ToWorker::RunAction {
                    req: "acknowledged-launch".into(),
                    session_id: second.clone(),
                    credential: None,
                    action: ft_proto::Action::StartAgent {
                        spec: Box::new(ft_proto::StartAgent {
                            session_id: second.clone(),
                            workspace: first.as_str().to_string(),
                            prompt: String::new(),
                            agent: Agent::Shell,
                            title: "Shell".into(),
                            repo: None,
                            branch: None,
                            base: None,
                            size: WorkspaceSize::Medium,
                            share: ft_core::Share::Equal,
                            env: vec![],
                            agent_home: vec![],
                            skills: vec![],
                            persona: String::new(),
                            workspace_session: None,
                        }),
                    },
                },
            ],
        )
        .await;
        assert!(out.iter().any(|frame| matches!(frame,ToServer::ActionDone { req, result } if req=="acknowledged-launch" && result.is_ok())), "launch must acknowledge readiness");

        let labels: Vec<&str> = out
            .iter()
            .filter_map(|f| match f {
                ToServer::Event { kind, .. } => Some(kind.label()),
                _ => None,
            })
            .collect();

        assert!(labels.contains(&"Launched the agent"), "{labels:?}");
        assert!(
            !labels.contains(&"Fetched the repository") && !labels.contains(&"Added a worktree"),
            "a second agent builds nothing: {labels:?}"
        );

        // The same directory, under its own id.
        assert_eq!(
            worker
                .store()
                .workspace_path(&second)
                .await
                .unwrap()
                .unwrap(),
            path,
            "both agents work in one place"
        );

        cleanup(&first).await;
        cleanup(&second).await;
    }

    #[tokio::test]
    async fn ending_one_agent_leaves_the_workspace_for_the_others() {
        // Closing an agent's tab ends that agent. If that also reclaimed the
        // worktree, the sibling still working in it would have the directory
        // deleted underneath it — its files, its git metadata, its socket.
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let first = SessionId::new();

        exchange(
            &worker,
            vec![
                hello(),
                ToWorker::CreateWorkspace(Box::new(CreateWorkspace {
                    session_id: first.clone(),
                    repos: vec![],
                    prompt: String::new(),
                    agent: Agent::Shell,
                    size: WorkspaceSize::Medium,
                    share: ft_core::Share::Equal,
                    workspace: first.as_str().to_string(),
                    env: vec![],
                    agent_home: vec![],
                    skills: vec![],
                    skills_required: false,
                    persona: String::new(),
                    setup: None,
                })),
            ],
        )
        .await;

        let path = worker
            .store()
            .workspace_path(&first)
            .await
            .unwrap()
            .unwrap();

        let second = SessionId::new();
        exchange(
            &worker,
            vec![
                hello(),
                ToWorker::StartAgent(Box::new(ft_proto::StartAgent {
                    session_id: second.clone(),
                    workspace: first.as_str().to_string(),
                    prompt: String::new(),
                    agent: Agent::Shell,
                    title: "Shell".into(),
                    repo: None,
                    branch: None,
                    base: None,
                    size: WorkspaceSize::Medium,
                    share: ft_core::Share::Equal,
                    env: vec![],
                    agent_home: vec![],
                    skills: vec![],
                    persona: String::new(),
                    workspace_session: None,
                })),
            ],
        )
        .await;

        // One process in the shape of the leak per agent: detached from the
        // shell that started it, orphaned, and reachable afterwards only by
        // the handle the platform hands teardown. This is the dev server an
        // agent leaves running — no `kill-session` goes anywhere near it, and
        // teardown used to leave it holding its memory for as long as the
        // machine was up.
        //
        // Two of them, because one would not test what this workspace is for.
        // The tag a process carries names the *session* that started it while
        // the thing being reclaimed is the *workspace*, so the agent that ends
        // first leaves strays that no later teardown would recognise unless it
        // asks which sessions ever worked here. With only a stray of the last
        // agent's, matching the destroying session's own id would pass, and
        // the store lookup that makes macOS cover what the cgroup covers could
        // be deleted without a test noticing.
        let workspace = std::path::Path::new(&path);
        let from_first = detached_in(workspace, &first);
        let from_second = detached_in(workspace, &second);

        // End the second one, the way closing its tab does.
        exchange(
            &worker,
            vec![
                hello(),
                ToWorker::Destroy {
                    session_id: second.clone(),
                    force: false,
                },
            ],
        )
        .await;

        assert_eq!(
            worker.store().status_of(&second).await.unwrap(),
            Some(SessionStatus::Ended),
            "the agent that was asked to end should be gone"
        );
        assert!(
            !tmux::Tmux::for_session(second.as_str()).exists().await,
            "its process should be gone with it"
        );
        assert!(
            std::path::Path::new(&path).exists(),
            "the workspace belongs to the place, and another agent is still in it"
        );
        assert!(
            tmux::Tmux::for_session(first.as_str()).exists().await,
            "the agent nobody ended should still be running"
        );
        for pid in [from_first, from_second].into_iter().flatten() {
            // And so should everything either of them started, including the
            // ended agent's own. Both handles are the workspace's rather than
            // the session's — the cgroup holds every pane in the place, and
            // every process here carries a tag from the same workspace — so a
            // teardown that swept now would take out the agent nobody ended
            // along with whatever it had running. Which is why the sweep is on
            // the last one out and not on every one, and why what the agent
            // that ended first left behind waits for the workspace to go.
            assert!(
                running(pid),
                "nothing in a workspace is swept while an agent is still working in it"
            );
        }

        // And when the last one goes, the worktree is reclaimed.
        exchange(
            &worker,
            vec![
                hello(),
                ToWorker::Destroy {
                    session_id: first.clone(),
                    force: false,
                },
            ],
        )
        .await;

        assert!(
            !std::path::Path::new(&path).exists(),
            "the last agent out should reclaim the worktree, not leak it"
        );
        if let Some(pid) = from_first {
            assert!(
                !running(pid),
                "the last agent out should take the workspace's processes with it"
            );
        }
        if let Some(pid) = from_second {
            // The one that proves the workspace is the unit. This process
            // carries the tag of the agent that ended first, so reaching it
            // means teardown asked which sessions had ever worked here rather
            // than only which one it was told to destroy — `alone` says the
            // workspace is finished, and finished means all of it.
            assert!(
                !running(pid),
                "and what the agent that ended first left behind, which only \
                 asking for every session of this workspace will find"
            );
        }
        if cgroup::available() {
            // And on Linux the cgroup goes too, which is a second proof of the
            // first: the kernel refuses `rmdir` on a cgroup that still holds a
            // live process, so an absent directory says both that the dev
            // server was killed and that the accounting it was in went with
            // it.
            assert!(
                !cgroup::dir(workspace).exists(),
                "the last agent out should take the workspace's cgroup with it"
            );
        }

        cleanup(&first).await;
        cleanup(&second).await;
    }

    /// The workspace guide tells the agent to name the place, when it is the
    /// kind of session that may.
    ///
    /// `AGENTS.md` is how the ACP engines receive this at all: Codex, Kimi and
    /// Cursor are driven over a protocol with no append-a-prompt flag, so for
    /// them the file is not belt and braces, it is the only channel. And the
    /// file is per *workspace* while the instruction is per session — see
    /// `agentd::names_itself_path` — so what gates it is what the control plane
    /// put in this workspace's environment, which is what is asserted here.
    #[tokio::test]
    async fn the_workspace_guide_says_to_name_the_place_when_it_is_asked_to() {
        let (_origin, remote) = origin().await;

        for told in [true, false] {
            let home = TempDir::new().unwrap();
            let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
            let id = SessionId::new();
            let mut frame = spec(&remote, &id, None);
            if told {
                if let ToWorker::CreateWorkspace(spec) = &mut frame {
                    spec.env
                        .push((ft_core::NAME_WORKSPACE_ENV.into(), "1".into()));
                }
            }

            exchange(&worker, vec![hello(), frame]).await;

            let path = worker.store().workspace_path(&id).await.unwrap().unwrap();
            let guide = std::fs::read_to_string(std::path::Path::new(&path).join("AGENTS.md"))
                .expect("the guide is written");
            assert_eq!(
                guide.contains("rename_workspace"),
                told,
                "told={told}, guide was:\n{guide}"
            );
            assert!(
                guide.contains(".firetower/artifacts/"),
                "and the artifact guidance is there either way"
            );

            cleanup(&id).await;
        }
    }

    #[tokio::test]
    async fn a_built_workspace_holds_its_checkouts() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        exchange(&worker, vec![hello(), spec(&remote, &id, None)]).await;

        // The workspace holds the repository rather than being it, so a second
        // one can be added later without the first having to move.
        let path = worker.store().workspace_path(&id).await.unwrap().unwrap();
        let workspace = std::path::Path::new(&path);
        assert!(
            workspace.join("backend").join("README.md").exists(),
            "the checkout should be in its own directory"
        );
        assert!(
            workspace.join("AGENTS.md").exists(),
            "the agent starts here and needs to be told what is where"
        );
        assert!(
            !workspace.join("backend").join(agentd::DIR).exists(),
            "Firetower's own files belong beside the checkout, not inside it"
        );
        assert_eq!(
            worker.store().status_of(&id).await.unwrap(),
            Some(SessionStatus::Working)
        );
        assert!(
            tmux::Tmux::for_session(id.as_str()).exists().await,
            "the agent should be running under tmux"
        );

        cleanup(&id).await;
    }

    #[tokio::test]
    async fn destroying_a_session_takes_the_agent_with_it() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        exchange(&worker, vec![hello(), spec(&remote, &id, None)]).await;
        assert!(tmux::Tmux::for_session(id.as_str()).exists().await);
        let path = worker.store().workspace_path(&id).await.unwrap().unwrap();
        assert!(std::path::Path::new(&path).exists());

        exchange(
            &worker,
            vec![
                hello(),
                ToWorker::Destroy {
                    session_id: id.clone(),
                    force: false,
                },
            ],
        )
        .await;

        assert!(
            !tmux::Tmux::for_session(id.as_str()).exists().await,
            "ending a session should leave nothing running"
        );
        assert!(
            !std::path::Path::new(&path).exists(),
            "ending a session should reclaim the worktree, not leak it"
        );
        assert_eq!(
            worker.store().status_of(&id).await.unwrap(),
            Some(SessionStatus::Ended)
        );
    }

    #[tokio::test]
    async fn a_failing_setup_script_fails_the_session_and_says_where() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        let out = exchange(&worker, vec![hello(), spec(&remote, &id, Some("exit 1"))]).await;

        let failed = out.iter().any(|f| {
            matches!(
                f,
                ToServer::Event {
                    kind: EventKind::Failed { .. },
                    ..
                }
            )
        });
        assert!(failed, "the failure should be an event, not a silent stop");
        assert_eq!(
            worker.store().status_of(&id).await.unwrap(),
            Some(SessionStatus::Failed)
        );
    }

    #[tokio::test]
    async fn a_setup_script_runs_inside_its_own_checkout() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        exchange(
            &worker,
            vec![
                hello(),
                spec(&remote, &id, Some("echo ready > setup-ran.txt")),
            ],
        )
        .await;

        // In the repository it belongs to, not in the workspace above it: two
        // repositories have two setup scripts, and each wants to run where its
        // own package file is.
        let path = worker.store().workspace_path(&id).await.unwrap().unwrap();
        let workspace = std::path::Path::new(&path);
        assert!(workspace.join("backend").join("setup-ran.txt").exists());
        assert!(
            !workspace.join("setup-ran.txt").exists(),
            "it should not run in the directory that merely holds the checkout"
        );

        cleanup(&id).await;
    }

    /// A frame carrying a repository's setup script and the workspace's own.
    ///
    /// The workspace's is what a project's environment brings; `name` is what
    /// the events about it call it, and is the environment's.
    fn with_workspace_setup(
        remote: &str,
        id: &SessionId,
        repo_setup: Option<&str>,
        script: &str,
    ) -> ToWorker {
        let mut frame = spec(remote, id, repo_setup);
        if let ToWorker::CreateWorkspace(ref mut c) = frame {
            c.setup = Some(ft_proto::WorkspaceSetup {
                script: script.to_string(),
                name: "Platform".into(),
            });
        }
        frame
    }

    /// **An environment's setup script runs, and runs last.**
    ///
    /// The thing this whole path exists for, asserted by its effect on the
    /// disk rather than by the worker having meant to: `environments.setup`
    /// was editable and stored and nothing executed it.
    ///
    /// Two claims, and no single mutation reddens both. Where it ran is the
    /// first — the workspace, not the one checkout that happens to be in it.
    /// When it ran is the second, and the script reports that itself rather
    /// than failing on it, so moving the call earlier leaves a workspace with
    /// both files in it and one of them wrong.
    #[tokio::test]
    async fn an_environments_setup_script_runs_in_the_assembled_workspace() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        let out = exchange(
            &worker,
            vec![
                hello(),
                with_workspace_setup(
                    &remote,
                    &id,
                    // The checkout's own, which runs inside `backend/`.
                    Some("echo installed > installed.txt"),
                    "pwd > where-it-ran.txt\n\
                     if [ -f backend/installed.txt ]; then \
                       cat backend/installed.txt > after.txt; \
                     else echo 'no checkout yet' > after.txt; fi\n",
                ),
            ],
        )
        .await;

        let path = worker.store().workspace_path(&id).await.unwrap().unwrap();
        let workspace = std::path::Path::new(&path);

        // **Where.** In the directory that holds the checkouts, which is where
        // the agent starts too — not inside whichever checkout came first.
        assert_eq!(
            tokio::fs::read_to_string(workspace.join("where-it-ran.txt"))
                .await
                .expect("the environment's script never ran")
                .trim(),
            tokio::fs::canonicalize(workspace)
                .await
                .unwrap()
                .to_string_lossy(),
        );
        assert!(
            !workspace.join("backend").join("where-it-ran.txt").exists(),
            "it ran inside a checkout rather than in the workspace"
        );

        // **When.** After every checkout and after each one's own script, so a
        // workspace script can see what they produced.
        assert_eq!(
            tokio::fs::read_to_string(workspace.join("after.txt"))
                .await
                .unwrap()
                .trim(),
            "installed",
            "it ran before the checkouts it is supposed to compose"
        );

        // And it says which script it was. A session can run three of these
        // and they tick off one step, so the detail is the whole of how
        // somebody tells them apart.
        let details: Vec<String> = out
            .iter()
            .filter_map(|f| match f {
                ToServer::Event {
                    kind: EventKind::SetupFinished { detail },
                    ..
                } => Some(detail.clone()),
                _ => None,
            })
            .collect();
        assert!(
            details
                .iter()
                .any(|d| d.starts_with("Platform environment")),
            "nothing said the environment's script ran: {details:?}"
        );
        assert!(
            details.iter().any(|d| d.starts_with("acme/backend")),
            "the repository's own script stopped being reported: {details:?}"
        );

        cleanup(&id).await;
    }

    /// **An environment with no script starts no shell.**
    ///
    /// Most of them have none, and the cost of getting this wrong is paid by
    /// every session in every project rather than by whoever set the field: a
    /// login shell forked to run no command, and a step ticked off for it.
    ///
    /// The frame here carries a blank one rather than nothing, which is the
    /// case a `Some` check lets through — the resolver filters it as well, and
    /// this is the half that holds for any caller.
    #[tokio::test]
    async fn an_environment_with_a_blank_script_runs_nothing_and_says_nothing() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        let out = exchange(
            &worker,
            vec![hello(), with_workspace_setup(&remote, &id, None, "   \n  ")],
        )
        .await;

        let kinds: Vec<&EventKind> = out
            .iter()
            .filter_map(|f| match f {
                ToServer::Event { kind, .. } => Some(kind),
                _ => None,
            })
            .collect();

        assert!(
            !kinds.iter().any(|k| matches!(
                k,
                EventKind::StepStarted { step: Step::Setup } | EventKind::SetupFinished { .. }
            )),
            "a step was narrated for a script that does not exist"
        );
        // And the session is otherwise ordinary: the bait is that a blank
        // script must cost nothing, not that it must break the launch.
        assert!(
            kinds
                .iter()
                .any(|k| matches!(k, EventKind::AgentLaunched { .. })),
            "the session did not start at all, so this proves nothing"
        );

        cleanup(&id).await;
    }

    /// **A failing environment script fails the session instead of starting
    /// it.**
    ///
    /// The checkout succeeded, so there is a workspace an agent could have
    /// been launched in — which is the failure mode worth a test. A session
    /// that comes up without the script its project says every session begins
    /// with is not a smaller version of what somebody asked for.
    #[tokio::test]
    async fn a_failing_environment_setup_script_is_reported_rather_than_swallowed() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        let out = exchange(
            &worker,
            vec![
                hello(),
                with_workspace_setup(
                    &remote,
                    &id,
                    None,
                    "echo 'migrations need a database' >&2; exit 3",
                ),
            ],
        )
        .await;

        let kinds: Vec<&EventKind> = out
            .iter()
            .filter_map(|f| match f {
                ToServer::Event { kind, .. } => Some(kind),
                _ => None,
            })
            .collect();

        // The checkout is there, so nothing else explains the failure.
        assert!(
            kinds
                .iter()
                .any(|k| matches!(k, EventKind::WorktreeAdded { .. })),
            "the checkout failed, so this proves nothing about setup"
        );

        let failure = kinds
            .iter()
            .find_map(|k| match k {
                EventKind::Failed { message, .. } => Some(message.clone()),
                _ => None,
            })
            .expect("a failing environment script is an event, not a silent stop");
        assert!(
            failure.contains("Platform environment"),
            "somebody debugging this cannot tell which script failed: {failure}"
        );
        assert!(
            failure.contains("exited 3") && failure.contains("migrations need a database"),
            "the reason is the part anybody reads: {failure}"
        );

        // **And no agent.** A session that started anyway is the thing this is
        // for: the workspace is sound, the checkout is cut, and the script
        // that was supposed to prepare it did not finish.
        assert!(
            !kinds
                .iter()
                .any(|k| matches!(k, EventKind::AgentLaunched { .. })),
            "the agent was started in a workspace whose setup had failed"
        );
        assert_eq!(
            worker.store().status_of(&id).await.unwrap(),
            Some(SessionStatus::Failed)
        );

        cleanup(&id).await;
    }

    /// **The same secrets a repository's script could print, from the one that
    /// runs in the workspace.**
    ///
    /// `Failed` is stored append-only and never pruned, so this is the
    /// standing known-positive for the new route rather than a repetition of
    /// the repository one. Two values, by the two ways a session carries one:
    ///
    /// * `STRIPE_KEY` is in the environment, which is the obvious half;
    /// * `DATABASE_URL` is in **no process environment at all** — it reaches
    ///   this session only as a line in a checkout's `.env`, which is the set
    ///   `Secrets::carried_by`'s third argument is for. It is the bait: with
    ///   `written` left out of this call, the environment holds nothing to
    ///   match it against and it is stored whole.
    ///
    /// The workspace's script is also the one that can read *every* checkout's
    /// file, because it runs after the last of them is written.
    #[tokio::test]
    async fn a_secret_a_failing_environment_setup_script_printed_is_not_in_the_stored_event() {
        const IN_THE_ENVIRONMENT: &str = "sk_live_51QxR7mKv9ZtB3nWfA8";
        const IN_A_FILE_ONLY: &str = "postgres://app:Qm4vT8xLe2Rd@db:5432/web";

        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        // The script names neither value, only the variable and the file —
        // which is how a real one meets them: `set -x`, a tool echoing its
        // configuration, a migration failing against a URL it was given.
        let mut frame = with_workspace_setup(
            &remote,
            &id,
            None,
            "echo \"charge failed: $STRIPE_KEY\" >&2\n\
             cat backend/.env >&2\n\
             exit 1\n",
        );
        if let ToWorker::CreateWorkspace(ref mut c) = frame {
            c.env = vec![("STRIPE_KEY".to_string(), IN_THE_ENVIRONMENT.to_string())];
            c.repos[0].env_file = Some(ft_proto::EnvFile {
                path: ".env".into(),
                variables: vec![("DATABASE_URL".to_string(), IN_A_FILE_ONLY.to_string())],
            });
        }

        exchange(&worker, vec![hello(), frame]).await;

        let stored = stored_events(&worker).await;
        assert!(!stored.is_empty(), "the session recorded nothing at all");
        for (label, payload) in &stored {
            for secret in [IN_THE_ENVIRONMENT, IN_A_FILE_ONLY] {
                assert!(!payload.contains(secret), "{label} kept it: {payload}");
            }
        }

        let (_, failure) = stored
            .iter()
            .find(|(label, _)| label == "Failed")
            .expect("a workspace script that exits 1 fails the session");
        for name in ["[redacted: STRIPE_KEY]", "[redacted: DATABASE_URL]"] {
            assert!(
                failure.contains(name),
                "the reader should see which variable stood there: {failure}"
            );
        }

        cleanup(&id).await;
    }

    #[tokio::test]
    async fn resume_replays_what_a_sleeping_laptop_missed() {
        let (_origin, remote) = origin().await;
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();

        // the laptop was awake for this
        exchange(&worker, vec![hello(), spec(&remote, &id, None)]).await;
        cleanup(&id).await;
        let head = worker.store().head().await.unwrap();
        assert!(head > 0);

        // it slept, then came back and asked from the beginning
        let replayed = exchange(&worker, vec![hello(), ToWorker::Resume { since: 0 }]).await;
        let events = replayed
            .iter()
            .filter(|f| matches!(f, ToServer::Event { .. }))
            .count();
        assert_eq!(events as i64, head, "everything recorded should replay");

        // and from where it left off, there is nothing new
        let nothing = exchange(&worker, vec![hello(), ToWorker::Resume { since: head }]).await;
        assert!(!nothing.iter().any(|f| matches!(f, ToServer::Event { .. })));
    }

    #[tokio::test]
    async fn a_malformed_frame_does_not_kill_a_worker_with_live_sessions() {
        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());

        let mut input = serde_json::to_vec(&hello()).unwrap();
        input.push(b'\n');
        input.extend_from_slice(b"{ not a frame }\n");
        input.extend_from_slice(&serde_json::to_vec(&ToWorker::Ping).unwrap());
        input.push(b'\n');

        let mut output = Vec::new();
        worker.clone().serve(&input[..], &mut output).await.unwrap();

        assert!(
            String::from_utf8_lossy(&output).contains("Pong"),
            "the frame after the bad one should still be served"
        );
    }

    /// A repository with no commits in it, from this side of the wire.
    ///
    /// The cut is the part that was impossible: `git worktree add -b x <dir>
    /// main` has no `main` to cut from and answers `fatal: invalid reference`.
    /// What comes out of it is the flag every count and diff afterwards is
    /// gated on, so this follows it from the frame to the summary.
    #[tokio::test]
    async fn a_workspace_can_be_cut_from_a_repository_with_no_commits() {
        let dir = TempDir::new().unwrap();
        let bare = dir.path().join("fresh.git");
        tokio::process::Command::new("git")
            .args([
                "init",
                "--bare",
                "--initial-branch=main",
                bare.to_str().unwrap(),
            ])
            .output()
            .await
            .unwrap();

        let home = TempDir::new().unwrap();
        let worker = std::sync::Arc::new(Worker::open(home.path()).await.unwrap());
        let id = SessionId::new();
        let out = exchange(
            &worker,
            vec![hello(), spec(bare.to_str().unwrap(), &id, None)],
        )
        .await;

        assert!(
            out.iter().any(|f| matches!(
                f,
                ToServer::Event {
                    kind: EventKind::WorktreeAdded { .. },
                    ..
                }
            )),
            "it got as far as a worktree: {out:?}"
        );

        let checkouts = worker.store.checkouts_of(&id).await.unwrap();
        assert_eq!(checkouts.len(), 1);
        assert!(
            checkouts[0].unborn,
            "and it remembers there was no trunk to cut from"
        );

        let summaries = worker.summarize(&id).await.unwrap();
        assert_eq!(summaries.len(), 1);
        assert!(summaries[0].trouble.is_none(), "{:?}", summaries[0].trouble);
        assert!(
            summaries[0].summary.unborn,
            "which is what makes the one button say push rather than open"
        );
        assert_eq!(
            summaries[0].summary.commits,
            Some(0),
            "nothing committed yet, counted from nothing rather than refused"
        );

        cleanup(&id).await;
    }

    /// The defect this guards: a machine whose account was made with a plain
    /// `useradd` has `/bin/sh` in `/etc/passwd`, sshd exports that as `$SHELL`,
    /// and the shell the terminal opened was dash — which has no line editor,
    /// so Tab inserted a tab and nothing ever completed.
    #[test]
    fn a_shell_with_no_line_editor_is_not_taken_at_its_word() {
        for bare in ["/bin/sh", "/usr/bin/dash", "/bin/ash", "sh"] {
            assert!(!edits_a_line(bare), "{bare} has no line editor");
        }
        for real in [
            "/bin/bash",
            "/bin/zsh",
            "/opt/homebrew/bin/fish",
            "/usr/bin/ksh",
        ] {
            assert!(edits_a_line(real), "{real} has one");
        }
    }

    /// And what it is replaced with has to be a shell that is really there —
    /// naming one that is not turns "no completion" into "no terminal".
    #[test]
    fn the_shell_chosen_instead_is_one_this_machine_has() {
        let chosen = login_shell();
        assert!(
            Path::new(&chosen).is_absolute() || chosen == "/bin/sh",
            "{chosen} is not a path to a shell"
        );
        assert!(
            std::fs::metadata(&chosen).is_ok(),
            "{chosen} is not on this machine"
        );
        // `on_path` finds what is there and refuses what is not.
        assert!(on_path("sh").is_some());
        assert!(on_path("definitely-not-a-shell-7f3a").is_none());
    }
}

#[cfg(test)]
mod account_home_tests {
    use super::*;
    #[tokio::test]
    async fn accounts_in_one_workspace_have_independent_credentials_and_keep_legacy_threads() {
        let dir = tempfile::tempdir().unwrap();
        let old = agentd::dir_for(dir.path()).join("agent-home");
        tokio::fs::create_dir_all(old.join("sessions"))
            .await
            .unwrap();
        tokio::fs::write(old.join("auth.json"), "old-token")
            .await
            .unwrap();
        tokio::fs::write(old.join("sessions/thread.jsonl"), "history")
            .await
            .unwrap();
        let a = SessionId::new();
        let b = SessionId::new();
        let mut env_a = vec![];
        let mut env_b = vec![];
        prepare_agent_home(
            dir.path(),
            &a,
            ft_core::Agent::Codex,
            &[("auth.json".into(), "token-a".into())],
            &mut env_a,
            false,
        )
        .await
        .unwrap();
        prepare_agent_home(
            dir.path(),
            &b,
            ft_core::Agent::Codex,
            &[("auth.json".into(), "token-b".into())],
            &mut env_b,
            false,
        )
        .await
        .unwrap();
        let home_a = std::path::Path::new(&env_a[0].1);
        let home_b = std::path::Path::new(&env_b[0].1);
        assert_ne!(home_a, home_b);
        assert_eq!(
            tokio::fs::read_to_string(home_a.join("auth.json"))
                .await
                .unwrap(),
            "token-a"
        );
        assert_eq!(
            tokio::fs::read_to_string(home_b.join("auth.json"))
                .await
                .unwrap(),
            "token-b"
        );
        assert_eq!(
            tokio::fs::read_to_string(home_a.join("sessions/thread.jsonl"))
                .await
                .unwrap(),
            "history"
        );
        assert_eq!(
            tokio::fs::read_to_string(old.join("auth.json"))
                .await
                .unwrap(),
            "old-token"
        );
    }

    /// **What the list of names gives up, guarded where it can be.** `redact`
    /// exempts a worker-injected path variable by name, and a name list does
    /// not cover a variable added later the way the shape test it replaced
    /// did. This is the half of the declaration that is a function, so it is
    /// checked both ways: every directory this sets is declared, and every
    /// name it declares is set.
    ///
    /// Shape is the wrong question to ask of a *secret* and the right one to
    /// ask here — these values are directories this function has just built,
    /// so anything absolute among them is one. Adding a fifth directory and
    /// forgetting to declare it is what turns this red.
    #[tokio::test]
    async fn every_directory_the_agent_home_sets_is_one_it_declares() {
        for agent in ft_core::Agent::all()
            .into_iter()
            .chain([ft_core::Agent::Shell])
        {
            let dir = tempfile::tempdir().unwrap();
            let id = SessionId::new();
            let mut env = Vec::new();
            let declared = prepare_agent_home(
                dir.path(),
                &id,
                agent,
                &[("auth.json".into(), "token".into())],
                &mut env,
                true,
            )
            .await
            .unwrap();

            for (name, value) in &env {
                assert!(
                    !Path::new(value).is_absolute() || declared.contains(&name.as_str()),
                    "{} sets {name} to a directory and does not declare it",
                    agent.label()
                );
            }
            for name in &declared {
                assert!(
                    env.iter().any(|(k, _)| k == name),
                    "{} declares {name} and does not set it",
                    agent.label()
                );
            }
        }
    }
}
