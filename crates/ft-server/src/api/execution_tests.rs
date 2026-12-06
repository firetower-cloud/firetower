//! API checks with a protocol-speaking worker and a real PostgreSQL database.
use super::*;
use crate::{
    transport::{Connection, Transport},
    AppState,
};
use axum::{
    extract::{Path, Query, State},
    Extension, Json,
};
use ft_core::{Agent, Compute, Host, HostId, Readiness, Requirement};
use ft_proto::{Codec, ToServer, ToWorker, PROTOCOL_VERSION};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

struct Worker {
    ready: Arc<AtomicBool>,
    /// What this worker says when asked to read a remote.
    ///
    /// `None` is "that is not a repository", which is what most tests here
    /// want: they are about a host, and a repository that cannot be read is
    /// one less thing happening. A test about repositories sets it.
    probe: Option<ft_proto::RemoteInfo>,
    /// Every agent this worker was told to start, in order.
    ///
    /// The point of a protocol-speaking fake is that it can be asked what it
    /// was sent. `StartAgent` carries the skill bundles — the folders the
    /// worker writes — so a test can assert on those rather than stopping at
    /// `skill_pins` and inferring the rest.
    launched: Launches,
    /// **Every `CreateWorkspace` this worker was handed.**
    ///
    /// The frame is what a workspace *is*: the engine, the environment, the
    /// sandbox, the skills, the persona and each checkout's credential. A
    /// test that asserts on stored pins is asserting on an intention; this is
    /// the thing that reaches a machine, and the two have disagreed — a
    /// schedule whose pins said `Shell` handed a worker Codex with no
    /// filesystem fence.
    created: Created,
    /// What this machine says about its disk, if it says anything.
    ///
    /// `None` is a worker that has never reported, which is a real state and
    /// the one the disk floor fails open on — so it is the default here too
    /// rather than a convenient zero.
    capacity: Option<ft_core::Capacity>,
    /// **What git sees in the workspace**, which is what `Summarize` answers
    /// and therefore what decides whether a run was clean.
    ///
    /// A handle rather than a constant because it is a thing that *changes*:
    /// a workspace resumed and written in is clean one minute and not the
    /// next, and a teardown deferred across that minute is the difference
    /// between tidying up and destroying somebody's work.
    sees: Summaries,
    /// **Every workspace this worker was told to tear down.**
    ///
    /// The frame that destroys somebody's work — `destroy_as` ends in `git
    /// worktree remove --force` — so a test about not destroying it asserts
    /// on this rather than on what the control plane decided.
    destroyed: Destroyed,
    /// What happens while this worker is answering `Summarize`. See
    /// [`Meanwhile`]. Empty in every test that is not about that window.
    before_answering: Meanwhile,
}

/// What the control plane told the worker to start.
type Launches = Arc<std::sync::Mutex<Vec<ft_proto::StartAgent>>>;
/// What the control plane told the worker to make.
type Created = Arc<std::sync::Mutex<Vec<ft_proto::CreateWorkspace>>>;
/// What the control plane told the worker to tear down.
type Destroyed = Arc<std::sync::Mutex<Vec<ft_core::SessionId>>>;
/// What git sees in the workspace, as the worker would report it.
type Summaries = Arc<std::sync::Mutex<Vec<ft_core::CheckoutSummary>>>;
/// **Something for a test to do while the worker is answering `Summarize`.**
///
/// Asking git what is in a workspace is a network call, and the window a
/// deferred teardown has to survive is somebody resuming *inside* it. That
/// window opens and closes in a few milliseconds, so there is no reaching it
/// from outside; this holds the answer open until the test has had its
/// moment. Run once per `Summarize`, before the reply is written — and
/// **awaited**, not slept past. A test about a window a few milliseconds wide
/// cannot ask for a thing to happen and then guess how long it took.
type Meanwhile = Arc<
    std::sync::Mutex<
        Option<
            Box<dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send>,
        >,
    >,
>;

/// One checkout with nothing outstanding in it, which is what a clean run
/// leaves and what a fixture should start from.
fn nothing_outstanding() -> ft_core::CheckoutSummary {
    ft_core::CheckoutSummary {
        path: String::new(),
        slug: "acme/web".into(),
        summary: ft_core::WorkSummary {
            branch: "agent/nightly".into(),
            uncommitted: 0,
            ahead: 0,
            pushed: true,
            commits: Some(1),
            unborn: false,
        },
        trouble: None,
    }
}

/// How long this worker takes to make a workspace it was told to make.
///
/// **A real worker cuts a worktree and starts a container before it can say
/// it is done**, which is seconds. The fake one was instant, and that makes
/// the launch permit's bound unobservable: `launch::spawn` holds its permit
/// until the worker acknowledges the workspace, so a worker that
/// acknowledges in the same breath as receiving the frame is a worker with no
/// bound to test.
///
/// Five seconds, chosen against the test that watches it: the cap has to be
/// seen to *hold* for a moment, so the gap between a workspace being asked
/// for and the worker saying it is made has to be longer than the time three
/// launches take to reach the worker, with room to look in between.
const REPORTED_AFTER: std::time::Duration = std::time::Duration::from_secs(5);
#[async_trait::async_trait]
impl Transport for Worker {
    fn describe(&self) -> String {
        "readiness fixture".into()
    }
    async fn connect(&self) -> anyhow::Result<Connection> {
        let (ours, theirs) = tokio::io::duplex(65536);
        let ready = self.ready.clone();
        let probe = self.probe.clone();
        let launched = self.launched.clone();
        let created = self.created.clone();
        let capacity = self.capacity;
        let sees = self.sees.clone();
        let destroyed = self.destroyed.clone();
        let before_answering = self.before_answering.clone();
        /* When each workspace was asked for, so the `Usage` report below can
        name it the way a real worker does: a little after the fact. The
        `created` list has no clock on it and three tests read it, so this
        is beside it rather than in it. */
        let made: Arc<std::sync::Mutex<Vec<(tokio::time::Instant, ft_core::SessionId)>>> =
            Default::default();
        let making = made.clone();
        tokio::spawn(async move {
            let (r, w) = tokio::io::split(theirs);
            let (mut reader, writer) = Codec::new(r, w).split();
            let writer = Arc::new(tokio::sync::Mutex::new(writer));
            // **Nothing is written until the handshake has been read.** The
            // control plane reads `Hello` with one codec and builds a second
            // one for the serve loop, and the first codec's read buffer is
            // dropped with it — so a frame that lands in the same read as the
            // `Hello` reply is read by neither, and a *partial* one desyncs
            // the second codec and kills the connection.
            //
            // This was a 120 ms sleep, which is a guess at how long a
            // handshake takes. It held on a quiet machine and not on CI:
            // `a_full_machine_is_passed_over_for_one_with_room` failed there
            // with `wren never came back saying what its disk was doing`.
            //
            // `Resume` is the exact fact the sleep was approximating.
            // `Fleet::connect` writes it only *after* reading the `Hello`
            // reply, so a worker that has seen it knows the first codec will
            // not read again — and everything written from then on survives
            // to the second one. Writes do not consume read bytes, so the
            // intervening `live_session_ids_on` query is not a window.
            let (handshaken, read_our_hello) = tokio::sync::oneshot::channel::<()>();
            // A worker reports its machine on a timer of its own rather than
            // when asked — `REPORT_EVERY`, with the first tick on connect.
            // Here it is quick and unending, so a test never races the first
            // reading.
            if let Some(said) = capacity {
                let writer = writer.clone();
                tokio::spawn(async move {
                    // A handshake that never completes means a connection
                    // that never served, and nothing to report onto.
                    if read_our_hello.await.is_err() {
                        return;
                    }
                    loop {
                        // **Usage at once, as a real worker reports it.** On
                        // Linux the workspace is recorded and its cgroup made
                        // before the checkout starts, so this answers while
                        // the disk is still filling — which is why a permit
                        // that waited on it released too early, and why this
                        // fixture reports it immediately rather than late.
                        let (asked, done): (Vec<_>, Vec<_>) = {
                            let made = making.lock().unwrap();
                            (
                                made.iter().map(|(_, id)| id.clone()).collect(),
                                made.iter()
                                    .filter(|(at, _)| at.elapsed() >= REPORTED_AFTER)
                                    .map(|(_, id)| id.clone())
                                    .collect(),
                            )
                        };
                        let frame = ToServer::Usage {
                            capacity: said,
                            workspaces: asked
                                .iter()
                                .map(|id| (id.clone(), Default::default()))
                                .collect(),
                        };
                        if writer.lock().await.write(&frame).await.is_err() {
                            return;
                        }
                        // **And the acknowledgement only once it is made**,
                        // which is the fact the permit waits on and the one
                        // usage above cannot stand in for. Repeated
                        // harmlessly: the control plane holds a set, and a
                        // real worker says it once.
                        for id in done {
                            let frame = ToServer::WorkspaceCreated {
                                session_id: id,
                                ok: true,
                            };
                            if writer.lock().await.write(&frame).await.is_err() {
                                return;
                            }
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                    }
                });
            }
            let mut handshaken = Some(handshaken);
            while let Ok(frame) = reader.read::<ToWorker>().await {
                let response = match frame {
                    // The handshake is over and our `Hello` has been read.
                    // See the gate above; this is what releases it.
                    ToWorker::Resume { .. } => {
                        if let Some(tell) = handshaken.take() {
                            let _ = tell.send(());
                        }
                        None
                    }
                    ToWorker::Hello { .. } => Some(ToServer::Hello {
                        protocol: PROTOCOL_VERSION,
                        worker_version: "test".into(),
                        arch: "test".into(),
                        cpus: 2,
                        memory_mb: 0,
                        docker: Default::default(),
                    }),
                    ToWorker::Ping => Some(ToServer::Pong),
                    ToWorker::CheckReadiness { req, .. } => Some(ToServer::ReadinessChecked {
                        req,
                        readiness: Readiness {
                            user: Some("editor".into()),
                            checks: vec![Requirement {
                                name: "tmux".into(),
                                available: ready.load(Ordering::SeqCst),
                                required: true,
                                detail: "fixture".into(),
                                remedy: Some("Install tmux yourself".into()),
                            }],
                        },
                    }),
                    ToWorker::ProbeAgents { req } => Some(ToServer::AgentsProbed {
                        req,
                        agents: vec![],
                    }),
                    // Answered, so a handler that launches runs to the end
                    // rather than waiting out `run_action`'s two-minute
                    // timeout. A worker that cannot be launched on is a
                    // different test from a worker that can.
                    ToWorker::RunAction { req, action, .. } => {
                        // **A frame this worker does not implement is not
                        // answered at all**, which is what a real worker older
                        // than a frame does: it cannot decode it, says
                        // `ToServer::Error` with no `req` on it, and resolves
                        // no pending action. Answering `Ok` for everything
                        // made that population unrepresentable here — and it
                        // is the population every worker at the current
                        // protocol belongs to the moment a frame is added.
                        // `naming_a_workspace_does_not_wait_for_its_branch` is
                        // the test that needs it.
                        if let ft_proto::Action::StartAgent { spec } = &action {
                            launched.lock().unwrap().push((**spec).clone());
                        }
                        match action {
                            ft_proto::Action::RenameBranch { .. } => None,
                            _ => Some(ToServer::ActionDone {
                                req,
                                result: Ok("started".into()),
                            }),
                        }
                    }
                    ToWorker::CreateWorkspace(ref spec) => {
                        made.lock()
                            .unwrap()
                            .push((tokio::time::Instant::now(), spec.session_id.clone()));
                        created.lock().unwrap().push((**spec).clone());
                        None
                    }
                    // What git sees, which is what decides whether a run was
                    // clean — and is a thing that changes while a teardown is
                    // deferred.
                    ToWorker::Summarize { req, .. } => {
                        // Whatever the test asked to have happen while the
                        // control plane is waiting on this — started and
                        // **finished** before the answer goes back. The guard
                        // is taken and dropped on its own line: it is a `std`
                        // lock and what follows awaits.
                        let meanwhile = before_answering.lock().unwrap().as_ref().map(|f| f());
                        if let Some(done) = meanwhile {
                            done.await;
                        }
                        Some(ToServer::Summarized {
                            req,
                            summaries: sees.lock().unwrap().clone(),
                        })
                    }
                    // **The frame that destroys somebody's work.**
                    ToWorker::Destroy { session_id, .. } => {
                        destroyed.lock().unwrap().push(session_id);
                        None
                    }
                    ToWorker::ProbeRemote { req, .. } => Some(ToServer::RemoteProbed {
                        req,
                        result: match probe.clone() {
                            Some(info) => Ok(info),
                            None => Err(ft_proto::ProbeFailure::NotARepository),
                        },
                    }),
                    _ => None,
                };
                if let Some(response) = response {
                    if writer.lock().await.write(&response).await.is_err() {
                        break;
                    }
                }
            }
        });
        let (r, w) = tokio::io::split(ours);
        Ok(Connection::piped(Box::new(r), Box::new(w)))
    }
}

/// The organisation the fixture's installation belongs to.
///
/// One installation, one organisation, so this is the answer every scoped
/// call in this file wants. Read from the `installation` row rather than
/// invented, because these tests write rows against real users and the
/// organisation has to be the one those users are in.
async fn org_of(state: &AppState) -> crate::org::Org {
    state.installation_org().await.unwrap()
}

async fn fixture() -> (
    AppState,
    crate::auth::Principal,
    Host,
    Arc<AtomicBool>,
    String,
) {
    let (state, principal, host, ready, owner, _) = watched_fixture().await;
    (state, principal, host, ready, owner)
}

/// The same fixture, and **every workspace the worker was told to create**.
///
/// Separate only so the tests that do not care keep their five-element tuple.
///
/// The harness for anything about what actually reaches a machine. A schedule
/// is a chain of intentions — a request, a set of pins, a spec, a launch —
/// and each link has been wrong at least once while the one before it looked
/// right. This is the end of the chain.
async fn frames_fixture() -> (
    AppState,
    crate::auth::Principal,
    Host,
    Arc<AtomicBool>,
    String,
    Created,
    // What git sees, and what the worker was told to destroy: handles a test
    // writes to or reads from while a deferral is open.
    Frames,
) {
    let (db, owner) = crate::db::Db::open_for_test_owned().await.unwrap();
    let accounts = crate::accounts::Accounts::new(db.pool().clone());
    let principal = crate::auth::Principal {
        subject: "admin".into(),
        via: crate::auth::Via::Session,
        user: accounts
            .user_by_name(&accounts.org().await.unwrap(), "admin")
            .await
            .unwrap(),
        org: Some(accounts.org().await.unwrap()),
    };
    let host = db.ensure_host("native", native(), &owner).await.unwrap();
    let ready = Arc::new(AtomicBool::new(true));
    let created: Created = Default::default();
    let sees: Summaries = Arc::new(std::sync::Mutex::new(vec![nothing_outstanding()]));
    let destroyed: Destroyed = Default::default();
    let before_answering: Meanwhile = Default::default();
    let fleet = crate::fleet::Fleet::new(db.clone());
    fleet
        .supervise(
            host.id.clone(),
            Arc::new(Worker {
                ready: ready.clone(),
                probe: Some(ft_proto::RemoteInfo {
                    default_branch: "main".into(),
                    branches: vec!["main".into()],
                    empty: false,
                }),
                launched: Default::default(),
                // **Roomy, and present.** A worker with no reading sends no
                // `Usage` at all, so nothing it was told to make is ever
                // named — and `launch::spawn` holds its permit until one is.
                // A fixture about what reaches a machine needs the frame that
                // says it arrived.
                capacity: Some(ft_core::Capacity {
                    disk_total_mb: 200_000,
                    disk_used_mb: 10_000,
                    ..Default::default()
                }),
                created: created.clone(),
                sees: sees.clone(),
                destroyed: destroyed.clone(),
                before_answering: before_answering.clone(),
            }),
        )
        .await;
    let vault = Arc::new(crate::vault::Vault::new(
        db.pool().clone(),
        crate::vault::crypto::RootKey::generate(),
    ));
    // The installation's own organisation, through `Db`'s `org::Home` — the
    // one resolution path — because the signing key is derived for one.
    let org = db.scoped().await.unwrap().org().clone();
    let names = crate::preview::Names::from_vault(&vault, &org);
    let connections = crate::providers::Connections::opened(db.pool().clone())
        .await
        .unwrap();
    let state = AppState {
        updates: crate::updates::Updates::new(db.pool().clone()),
        policy: crate::auth::Policy::open(),
        // Not read: these fixtures stand up components rather than a
        // door. The default row is what every installation has, so a
        // fixture that reached the database for it would be asserting
        // about a value it did not set.
        sign_in: crate::auth::SignIn::new(crate::auth::Policy::open(), db.pool().clone()),
        access: crate::access::Access::new(db.pool().clone()),
        skills: crate::skills::Skills::new(db.pool().clone()),
        roles: crate::roles::Roles::new(db.pool().clone()),
        agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
        projects: crate::projects::Projects::new(db.pool().clone()),
        limits: crate::limits::Limits::new(db.pool().clone()),
        connections,
        db,
        accounts,
        fleet,
        vault,
        names,
        key_source: "test".into(),
        home: std::env::temp_dir(),
        pending: Default::default(),
        renewals: Default::default(),
        forwards: Default::default(),
        previews: Default::default(),
        mail: Default::default(),
        public_url: "http://localhost".into(),
        api_url: "http://localhost".into(),
    };
    state
        .db
        .mark_host_online(
            &host.id,
            "test",
            4,
            8192,
            &ft_core::DockerState::running("27.0.3"),
        )
        .await
        .unwrap();
    (
        state,
        principal,
        host,
        ready,
        owner,
        created,
        Frames {
            sees,
            destroyed,
            before_answering,
        },
    )
}

/// The two handles that make a deferred teardown testable.
struct Frames {
    /// What git sees in the workspace. A test writes to this to make a
    /// workspace dirty while a teardown is deferred.
    sees: Summaries,
    /// What the worker was told to tear down. The frame that destroys work.
    destroyed: Destroyed,
    /// **A moment inside the git round trip.** See [`Meanwhile`]: this is how
    /// a test resumes a session at the one instant that used to be invisible
    /// to the guard.
    before_answering: Meanwhile,
}

/// What the worker was handed for one run, waited for.
///
/// `fleet.send` queues the frame, so a test that reads the capture the
/// instant a launch returns reads an empty list — which is also why the
/// launch permit could not be released when `start` returned.
async fn handed_to_worker(created: &Created) -> ft_proto::CreateWorkspace {
    for _ in 0..200 {
        if let Some(frame) = created.lock().unwrap().first().cloned() {
            return frame;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the worker was never handed a workspace to create");
}

async fn watched_fixture() -> (
    AppState,
    crate::auth::Principal,
    Host,
    Arc<AtomicBool>,
    String,
    Launches,
) {
    let (db, owner) = crate::db::Db::open_for_test_owned().await.unwrap();
    let accounts = crate::accounts::Accounts::new(db.pool().clone());
    let principal = crate::auth::Principal {
        subject: "admin".into(),
        via: crate::auth::Via::Session,
        user: accounts
            .user_by_name(&accounts.org().await.unwrap(), "admin")
            .await
            .unwrap(),
        org: Some(accounts.org().await.unwrap()),
    };
    let host = db.ensure_host("native", native(), &owner).await.unwrap();
    let ready = Arc::new(AtomicBool::new(false));
    let launched: Launches = Default::default();
    let fleet = crate::fleet::Fleet::new(db.clone());
    fleet
        .supervise(
            host.id.clone(),
            Arc::new(Worker {
                ready: ready.clone(),
                probe: None,
                launched: launched.clone(),
                capacity: None,
                created: Default::default(),
                sees: Arc::new(std::sync::Mutex::new(vec![nothing_outstanding()])),
                destroyed: Default::default(),
                before_answering: Default::default(),
            }),
        )
        .await;
    let vault = Arc::new(crate::vault::Vault::new(
        db.pool().clone(),
        crate::vault::crypto::RootKey::generate(),
    ));
    // The installation's own organisation, through `Db`'s `org::Home` — the
    // one resolution path — because the signing key is derived for one.
    let org = db.scoped().await.unwrap().org().clone();
    let names = crate::preview::Names::from_vault(&vault, &org);
    let connections = crate::providers::Connections::opened(db.pool().clone())
        .await
        .unwrap();
    let state = AppState {
        updates: crate::updates::Updates::new(db.pool().clone()),
        policy: crate::auth::Policy::open(),
        // Not read: these fixtures stand up components rather than a
        // door. The default row is what every installation has, so a
        // fixture that reached the database for it would be asserting
        // about a value it did not set.
        sign_in: crate::auth::SignIn::new(crate::auth::Policy::open(), db.pool().clone()),
        access: crate::access::Access::new(db.pool().clone()),
        skills: crate::skills::Skills::new(db.pool().clone()),
        roles: crate::roles::Roles::new(db.pool().clone()),
        agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
        projects: crate::projects::Projects::new(db.pool().clone()),
        limits: crate::limits::Limits::new(db.pool().clone()),
        connections,
        db,
        accounts,
        fleet,
        vault,
        names,
        key_source: "test".into(),
        home: std::env::temp_dir(),
        pending: Default::default(),
        renewals: Default::default(),
        forwards: Default::default(),
        previews: Default::default(),
        mail: Default::default(),
        public_url: "http://localhost".into(),
        api_url: "http://localhost".into(),
    };
    (state, principal, host, ready, owner, launched)
}

fn native() -> Compute {
    Compute::Server {
        host: "vm".into(),
        user: Some("editor".into()),
        port: None,
        key: ft_core::SshKey::Default,
        host_key: None,
    }
}

#[tokio::test]
async fn launch_is_rejected_before_creating_a_workspace_when_requirements_are_missing() {
    let (state, principal, host, _, _) = fixture().await;
    let req = serde_json::from_value(
        serde_json::json!({ "name": "test", "agent": "ClaudeCode", "hostId": host.id }),
    )
    .unwrap();
    let error = sessions::create_session(Acting(state.clone()), Extension(principal), Json(req))
        .await
        .unwrap_err();
    assert!(error.message.contains("tmux"), "{}", error.message);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces")
        .fetch_one(state.db.pool())
        .await
        .unwrap();
    assert_eq!(count, 0);
    state.fleet.stop_supervising(&host.id).await;
}

#[tokio::test]
async fn recheck_observes_manual_repairs_and_reports_the_execution_account() {
    let (state, principal, host, ready, _) = fixture().await;
    let read = || {
        hosts::host_readiness(
            Acting(state.clone()),
            Extension(principal.clone()),
            Path(host.id.to_string()),
            Query(hosts::ReadinessQuery {
                agent: Some(Agent::ClaudeCode),
            }),
        )
    };
    let first = read().await.unwrap().0;
    assert!(!first.ready());
    assert_eq!(first.user.as_deref(), Some("editor"));
    ready.store(true, Ordering::SeqCst);
    assert!(read().await.unwrap().0.ready());
    state.fleet.stop_supervising(&host.id).await;
}

#[tokio::test]
async fn missing_native_worker_has_native_setup_instructions_and_stays_unready() {
    let (state, principal, host, _, _) = fixture().await;
    state.fleet.stop_supervising(&host.id).await;
    let report = hosts::host_readiness(
        Acting(state),
        Extension(principal),
        Path(host.id.to_string()),
        Query(hosts::ReadinessQuery { agent: None }),
    )
    .await
    .unwrap()
    .0;
    assert!(!report.ready());
    // Two rows: whether ssh got in, and whether a worker is there. With no
    // diagnosis yet, ssh has not been seen to get in, so the worker is not a
    // question yet.
    let names: Vec<&str> = report.checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["SSH", "Worker"]);
    let worker = report.checks.iter().find(|c| c.name == "Worker").unwrap();
    assert!(!worker.available);
    assert!(!worker.required, "not asked until ssh gets in");
}

/// The machine Firetower used to run everything on is still in `hosts` — the
/// sessions that ran in that container are the record of it — and it is in no
/// list, so nothing can put work there by either route.
#[tokio::test]
async fn a_retired_machine_is_readable_and_unreachable() {
    let (state, principal, host, _ready, owner) = fixture().await;
    let retired = state
        .db
        .ensure_host("localhost", Compute::Local, &owner)
        .await
        .unwrap();

    // Readable, which is the whole reason the kind still decodes: this is what
    // resolves the machine of a session that ran there.
    assert!(
        state.db.host_by_id(&retired.id).await.unwrap().is_some(),
        "a session that ran there has to still open"
    );

    // And in no list: not the fleet's, and not the one every picker is drawn
    // from.
    assert!(
        !state
            .db
            .hosts()
            .await
            .unwrap()
            .iter()
            .any(|h| h.id == retired.id),
        "nothing supervises or sweeps it"
    );
    let Json(listed) = hosts::list_hosts(Acting(state.clone()), Extension(principal.clone()))
        .await
        .unwrap();
    assert!(
        !listed.iter().any(|h| h.id == retired.id),
        "and no picker offers it"
    );
    assert!(
        listed.iter().any(|h| h.id == host.id),
        "while the machines somebody added are all there"
    );

    // And one place says it existed, so the sessions that ran there can be
    // found from the screen the row used to be on.
    let Json(gone) = hosts::retired_hosts(Acting(state.clone()), Extension(principal.clone()))
        .await
        .unwrap();
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0].name, "localhost");
    assert_eq!(gone[0].id, retired.id);

    // Naming it is the same answer as naming a machine that does not exist,
    // which is what it is now.
    let req = serde_json::from_value(
        serde_json::json!({ "name": "t", "agent": "ClaudeCode", "hostId": retired.id }),
    )
    .unwrap();
    let error = sessions::create_session(Acting(state.clone()), Extension(principal), Json(req))
        .await
        .unwrap_err();
    assert!(
        error.message.contains("No machine was available"),
        "{}",
        error.message
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// The record of what ran in that container, against the one thing that would
/// delete it.
///
/// The sessions on the retired machine are left as they are, deliberately.
/// Ending them — in the migration, at start-up, anywhere — would make
/// `Db::workspaces_to_purge` select their workspaces, and `reclaim::sweep`
/// purges a workspace by deleting it: the cascade takes the sessions and with
/// them `agent_lines`, the agent's raw log, which is the evidence of what
/// happened in that container. The sweep runs every sixty seconds and needs no
/// host, so that deletion would happen within a minute of deploying and could
/// not be undone.
#[tokio::test]
async fn what_ran_on_the_retired_machine_survives_the_reclaim_sweep() {
    let (state, _principal, host, _ready, owner) = fixture().await;
    let retired = state
        .db
        .ensure_host("localhost", Compute::Local, &owner)
        .await
        .unwrap();

    let session = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &session,
            &retired.id,
            &owner,
            Some("acme/backend"),
            "What it was doing to the database",
            "do a thing",
            Some("agent/x"),
            Some("main"),
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
    state
        .db
        .record_agent_line(&session, 1, r#"{"type":"assistant"}"#)
        .await
        .unwrap();

    // The migration, exactly as it ships.
    sqlx::raw_sql(include_str!(
        "../../../../migrations/server/20261106120000_retire_local_host.sql"
    ))
    .execute(state.db.pool())
    .await
    .unwrap();

    assert!(
        state.db.workspaces_to_purge(10).await.unwrap().is_empty(),
        "a session that has not ended is not a workspace to reclaim"
    );
    assert_eq!(
        crate::reclaim::sweep(&state).await.unwrap(),
        0,
        "and a pass of the sweep takes nothing"
    );

    assert!(
        state.db.session(&session).await.unwrap().is_some(),
        "the session is still there to open"
    );
    let lines: i64 = sqlx::query_scalar("SELECT count(*) FROM agent_lines WHERE session_id = $1")
        .bind(session.as_str())
        .fetch_one(state.db.pool())
        .await
        .unwrap();
    assert_eq!(lines, 1, "and so is what the agent actually said");

    state.fleet.stop_supervising(&host.id).await;
}

/// A fresh install, and the one an upgrade leaves behind: nothing in the fleet
/// but the machine that was removed. The refusal has to send somebody to add
/// one rather than describe a machine that is not coming back.
#[tokio::test]
async fn an_empty_fleet_refuses_the_work_and_says_what_is_missing() {
    let (state, principal, host, _ready, owner) = fixture().await;
    state.fleet.stop_supervising(&host.id).await;
    state.db.delete_host(&host.id).await.unwrap();
    state
        .db
        .ensure_host("localhost", Compute::Local, &owner)
        .await
        .unwrap();

    let req =
        serde_json::from_value(serde_json::json!({ "name": "t", "agent": "ClaudeCode" })).unwrap();
    let error = sessions::create_session(Acting(state.clone()), Extension(principal), Json(req))
        .await
        .unwrap_err();
    assert!(
        error.message.contains("No machine is connected yet"),
        "{}",
        error.message
    );

    let workspaces: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces")
        .fetch_one(state.db.pool())
        .await
        .unwrap();
    assert_eq!(workspaces, 0, "and nothing was started anyway");
}

/// Adding or probing a machine whose address is an ssh option.
///
/// `-oProxyCommand=…` reaches ssh as an option rather than a destination, and
/// ssh runs it through a shell — here, in the control plane's container, as
/// the control plane. Both doors are shut, and nothing runs on the way past.
#[tokio::test]
async fn an_address_that_is_an_ssh_option_is_refused_at_the_api() {
    let (state, principal, host, _ready, _owner) = fixture().await;
    let dir = tempfile::tempdir().unwrap();
    let proof = dir.path().join("pwned");
    let payload = serde_json::json!({
        "compute": {
            "type": "Server",
            "host": format!("-oProxyCommand=touch {}", proof.display()),
            "key": { "type": "Default" },
        },
    });
    // The account as well, because the destination is assembled from both.
    let as_the_account = serde_json::json!({
        "compute": {
            "type": "Server",
            "host": "fire-01",
            "user": format!("-oProxyCommand=touch {}", proof.display()),
            "key": { "type": "Default" },
        },
    });

    let created = hosts::create_host(
        Acting(state.clone()),
        Extension(principal.clone()),
        Json(serde_json::from_value(payload.clone()).unwrap()),
    )
    .await
    .unwrap_err();
    assert!(matches!(created.code, ErrorCode::InvalidRequest));

    let probed = hosts::probe_host(
        Acting(state.clone()),
        Extension(principal.clone()),
        Json(serde_json::from_value(payload).unwrap()),
    )
    .await
    .unwrap_err();
    assert!(matches!(probed.code, ErrorCode::InvalidRequest));

    for door in [
        hosts::create_host(
            Acting(state.clone()),
            Extension(principal.clone()),
            Json(serde_json::from_value(as_the_account.clone()).unwrap()),
        )
        .await
        .map(|_| ())
        .unwrap_err(),
        hosts::probe_host(
            Acting(state.clone()),
            Extension(principal.clone()),
            Json(serde_json::from_value(as_the_account).unwrap()),
        )
        .await
        .map(|_| ())
        .unwrap_err(),
    ] {
        assert!(
            matches!(door.code, ErrorCode::InvalidRequest),
            "{}",
            door.message
        );
    }

    assert!(!proof.exists(), "nothing was run");
    let Json(listed) = hosts::list_hosts(Acting(state.clone()), Extension(principal))
        .await
        .unwrap();
    assert_eq!(listed.len(), 1, "and nothing was written down");

    state.fleet.stop_supervising(&host.id).await;
}

/// Firetower refuses to be a machine in its own fleet, on both doors.
#[tokio::test]
async fn firetower_refuses_to_add_itself() {
    let (state, principal, host, _ready, _owner) = fixture().await;
    let payload = serde_json::json!({ "compute": { "type": "Local" } });

    let created = hosts::create_host(
        Acting(state.clone()),
        Extension(principal.clone()),
        Json(serde_json::from_value(payload.clone()).unwrap()),
    )
    .await
    .unwrap_err();
    assert!(matches!(created.code, ErrorCode::InvalidRequest));
    assert!(
        created.message.contains("does not run agents on itself"),
        "{}",
        created.message
    );

    let probed = hosts::probe_host(
        Acting(state.clone()),
        Extension(principal.clone()),
        Json(serde_json::from_value(payload).unwrap()),
    )
    .await
    .unwrap_err();
    assert!(matches!(probed.code, ErrorCode::InvalidRequest));

    state.fleet.stop_supervising(&host.id).await;
}

#[tokio::test]
async fn connecting_a_host_path_defers_validation_to_the_execution_machine() {
    let (state, principal, host, ready, owner) = fixture().await;
    let local = state
        .db
        .ensure_test_host("localhost", &owner)
        .await
        .unwrap();
    state
        .fleet
        .supervise(
            local.id.clone(),
            Arc::new(Worker {
                ready,
                probe: None,
                launched: Default::default(),
                capacity: None,
                created: Default::default(),
                sees: Arc::new(std::sync::Mutex::new(vec![nothing_outstanding()])),
                destroyed: Default::default(),
                before_answering: Default::default(),
            }),
        )
        .await;
    let remote = "/home/editor/media-app";
    // The local worker would reject this repository; it exists only on the VM
    // that will be chosen at launch, so querying the control plane is wrong.
    let (_, Json(repo)) = repos::create_repo(
        Acting(state.clone()),
        Extension(principal),
        Json(repos::NewRepo {
            provider: None,
            slug: "media-app".into(),
            remote: remote.into(),
            setup: None,
            default_branch: None,
        }),
    )
    .await
    .unwrap();
    assert_eq!(repo.remote, remote);
    assert_eq!(repo.default_branch, None);
    state.fleet.stop_supervising(&local.id).await;
    state.fleet.stop_supervising(&host.id).await;
}

#[tokio::test]
async fn workspace_keeps_its_environment_and_refuses_a_different_host_on_resume() {
    let (state, principal, host, _, owner) = fixture().await;
    sqlx::query("UPDATE hosts SET machine = 'local' WHERE id = $1")
        .bind(host.id.as_str())
        .execute(state.db.pool())
        .await
        .unwrap();
    let id = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &id,
            &host.id,
            &owner,
            None,
            "test",
            "",
            None,
            None,
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();
    let saved = state.db.session(&id).await.unwrap().unwrap();
    assert_eq!(saved.host_id, host.id);
    let saved_host = state.db.host_by_id(&saved.host_id).await.unwrap().unwrap();
    assert_eq!(saved_host.machine.as_deref(), Some("local"));
    assert_eq!(saved_host.compute, native());
    let req = serde_json::from_value(serde_json::json!({ "workspaceId": saved.workspace_id, "agent": "ClaudeCode", "hostId": HostId::new() })).unwrap();
    let error = sessions::create_session(Acting(state.clone()), Extension(principal), Json(req))
        .await
        .unwrap_err();
    assert!(
        error.message.contains("keeps its execution environment"),
        "{}",
        error.message
    );
    state.fleet.stop_supervising(&host.id).await;
}

#[test]
fn both_machine_locations_use_the_ssh_transport() {
    for same_machine in [false, true] {
        let host: Host = serde_json::from_value(serde_json::json!({
            "id": "h_transport", "name": "video", "state": "Online", "compute": native(),
            "path": "u/editor/video",
            "machine": if same_machine { Some("local") } else { None },
        }))
        .unwrap();
        let transport =
            crate::fleet::Fleet::transport_for(&host, std::path::Path::new("/tmp"), None).unwrap();
        assert_eq!(transport.describe(), "ssh editor@vm");
    }
}

/// What a grant to *look* at somebody's work does not include.
///
/// Every one of these was reachable by a viewer. Answering a permission prompt
/// is the worst of them — the agent stops and asks before doing something it
/// thinks is dangerous, and whoever answers decides what runs on the owner's
/// machine. Interrupting stops their work; choosing a model picks how much of
/// their subscription the next turn spends; committing, pushing and opening a
/// pull request all act on the world outside using the owner's identity.
///
/// Called through the handlers rather than through `Db`, because the gap was
/// never in the database: `session_to_work_in` has always refused a viewer.
/// The handlers simply asked the other question.
#[tokio::test]
async fn a_viewer_may_look_and_may_not_steer() {
    let (state, owner_principal, host, _ready, owner) = fixture().await;

    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let bob = state
        .accounts
        .create_user(&org, "bob", "bob@example.test", "member")
        .await
        .unwrap()
        .0;
    let viewer = crate::auth::Principal {
        subject: "bob".into(),
        via: crate::auth::Via::Session,
        user: Some(bob.clone()),
        org: Some(state.accounts.org().await.unwrap()),
    };

    let id = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &id,
            &host.id,
            &owner,
            None,
            "Mine",
            "do a thing",
            Some("agent/x"),
            Some("main"),
            "Shell",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

    // Shared as a viewer, by name, on the workspace itself.
    let workspace = state
        .db
        .session(&id)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();
    state
        .access
        .set_exception(
            crate::access::FiledKind::Workspace,
            workspace.as_str(),
            bob.id.as_str(),
            crate::access::Level::Viewer,
        )
        .await
        .unwrap();

    // He can see it. That is what was shared.
    assert!(
        state
            .db
            .session_of(bob.id.as_str(), &id)
            .await
            .unwrap()
            .is_some(),
        "a viewer can read the session"
    );

    let refused = |label: &str, out: ApiResult<()>| match out {
        Err(e) => assert!(
            matches!(e.code, ErrorCode::NotFound),
            "{label} refused a viewer, but with {:?} rather than NotFound — what \
             somebody may not touch, they are not told is there",
            e.code
        ),
        Ok(()) => panic!("{label} let a viewer through"),
    };

    refused(
        "answering a permission prompt",
        super::conversation::answer_request(
            Acting(state.clone()),
            Extension(viewer.clone()),
            Path(id.as_str().to_string()),
            Json(
                serde_json::from_value(serde_json::json!({
                    "req": "r_1",
                    "decision": { "decision": "Allow" }
                }))
                .unwrap(),
            ),
        )
        .await
        .map(|_| ()),
    );

    refused(
        "interrupting the agent",
        super::conversation::interrupt_session(
            Acting(state.clone()),
            Extension(viewer.clone()),
            Path(id.as_str().to_string()),
        )
        .await
        .map(|_| ()),
    );

    refused(
        "choosing the model",
        super::conversation::choose_control(
            Acting(state.clone()),
            Extension(viewer.clone()),
            Path(id.as_str().to_string()),
            Json(
                serde_json::from_value(serde_json::json!({
                    "kind": "model",
                    "value": "something-expensive"
                }))
                .unwrap(),
            ),
        )
        .await
        .map(|_| ()),
    );

    refused(
        "pushing the branch",
        super::sessions::push_session(
            Acting(state.clone()),
            Extension(viewer.clone()),
            Path(id.as_str().to_string()),
            None,
        )
        .await
        .map(|_| ()),
    );

    refused(
        "committing",
        super::sessions::commit_session(
            Acting(state.clone()),
            Extension(viewer.clone()),
            Path(id.as_str().to_string()),
            Json(
                serde_json::from_value(serde_json::json!({ "message": "theirs, signed by them" }))
                    .unwrap(),
            ),
        )
        .await
        .map(|_| ()),
    );

    refused(
        "opening a pull request",
        super::sessions::open_pull_request(
            Acting(state.clone()),
            Extension(viewer.clone()),
            Path(id.as_str().to_string()),
            Json(
                serde_json::from_value(
                    serde_json::json!({ "title": "x", "body": "y", "draft": false }),
                )
                .unwrap(),
            ),
        )
        .await
        .map(|_| ()),
    );

    refused(
        "attaching another repository",
        super::sessions::add_repo(
            Acting(state.clone()),
            Extension(viewer.clone()),
            Path(id.as_str().to_string()),
            Json(
                serde_json::from_value(serde_json::json!({ "repoId": "r_1", "branch": null }))
                    .unwrap(),
            ),
        )
        .await
        .map(|_| ()),
    );

    refused(
        "sending preview notes",
        super::annotations::send_annotations(
            Acting(state.clone()),
            Extension(viewer.clone()),
            Path(id.as_str().to_string()),
            Json(
                serde_json::from_value(serde_json::json!({
                    "notes": [{ "id": "a_1", "revision": 1 }]
                }))
                .unwrap(),
            ),
        )
        .await
        .map(|_| ()),
    );

    // And the owner is unaffected: the same call, by the person whose work it
    // is, gets past the gate and fails later on the fixture's worker.
    let mine = super::conversation::interrupt_session(
        Acting(state.clone()),
        Extension(owner_principal),
        Path(id.as_str().to_string()),
    )
    .await;
    assert!(
        !matches!(mine, Err(ref e) if matches!(e.code, ErrorCode::NotFound)),
        "the owner is not refused their own session"
    );
}

/// Writer on the room is not writer on the conversation.
///
/// This is the one that is easy to get wrong, because every session-level
/// permission used to be read off the workspace. A colleague given writer
/// could type into somebody's agent — which runs on *their* subscription — and
/// push the branch with *their* git token, under their name. Sharing a place
/// was never meant to hand over an account.
///
/// What a writer may do instead is start their own agent beside it, which is a
/// second session with their own credentials in it. That path is untouched.
#[tokio::test]
async fn a_writer_may_work_in_the_place_and_not_speak_for_its_owner() {
    let (state, _owner_principal, host, _ready, owner) = fixture().await;

    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let kevin = state
        .accounts
        .create_user(&org, "kevin", "kevin@example.test", "member")
        .await
        .unwrap()
        .0;
    let writer = crate::auth::Principal {
        subject: "kevin".into(),
        via: crate::auth::Via::Session,
        user: Some(kevin.clone()),
        org: Some(state.accounts.org().await.unwrap()),
    };

    let id = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &id,
            &host.id,
            &owner,
            None,
            "Mine",
            "do a thing",
            Some("agent/x"),
            Some("main"),
            "Shell",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

    let workspace = state
        .db
        .session(&id)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();

    // Writer on the workspace, by name. The most access anybody short of the
    // owner can be given.
    state
        .access
        .set_exception(
            crate::access::FiledKind::Workspace,
            workspace.as_str(),
            kevin.id.as_str(),
            crate::access::Level::Writer,
        )
        .await
        .unwrap();

    // He may work here — that is what the grant said.
    let seen = state
        .db
        .session_to_work_in(kevin.id.as_str(), &id)
        .await
        .unwrap()
        .expect("writer on the workspace");
    assert!(seen.may_write, "the place is his to work in");
    assert!(!seen.may_speak, "the conversation is not his to speak in");

    assert!(
        state
            .db
            .session_to_speak_in(kevin.id.as_str(), &id)
            .await
            .unwrap()
            .is_none(),
        "and the predicate that enforces it agrees"
    );

    let refused = |label: &str, out: ApiResult<()>| match out {
        Err(e) => assert!(
            matches!(e.code, ErrorCode::NotFound),
            "{label} refused a writer, but with {:?}",
            e.code
        ),
        Ok(()) => panic!("{label} let a writer speak for the owner"),
    };

    refused(
        "sending a turn",
        super::conversation::send_turn(
            Acting(state.clone()),
            Extension(writer.clone()),
            Path(id.as_str().to_string()),
            Json(
                serde_json::from_value(serde_json::json!({ "text": "do as I say", "images": [] }))
                    .unwrap(),
            ),
        )
        .await
        .map(|_| ()),
    );

    refused(
        "answering a permission prompt",
        super::conversation::answer_request(
            Acting(state.clone()),
            Extension(writer.clone()),
            Path(id.as_str().to_string()),
            Json(
                serde_json::from_value(serde_json::json!({
                    "req": "r_1", "decision": { "decision": "Allow" }
                }))
                .unwrap(),
            ),
        )
        .await
        .map(|_| ()),
    );

    refused(
        "choosing the model, which spends their subscription",
        super::conversation::choose_control(
            Acting(state.clone()),
            Extension(writer.clone()),
            Path(id.as_str().to_string()),
            Json(
                serde_json::from_value(serde_json::json!({
                    "kind": "model", "value": "something-expensive"
                }))
                .unwrap(),
            ),
        )
        .await
        .map(|_| ()),
    );

    refused(
        "pushing with their git token",
        super::sessions::push_session(
            Acting(state.clone()),
            Extension(writer.clone()),
            Path(id.as_str().to_string()),
            None,
        )
        .await
        .map(|_| ()),
    );

    // Ending the workspace is disposal, and this workspace sits in the
    // administrator's own space — so it is not a writer's to end.
    refused(
        "ending the whole workspace",
        super::sessions::destroy_session(
            Acting(state.clone()),
            Extension(writer.clone()),
            Path(id.as_str().to_string()),
            axum::extract::Query(Default::default()),
        )
        .await
        .map(|_| ())
        .map_err(|e| ApiError::new(ErrorCode::NotFound, e.message)),
    );
}

/// Ending an agent ends that agent, including the one that is also the place.
///
/// A workspace is named by the session that cut it, so that session's id is
/// also the workspace's id. The control plane used to read that coincidence as
/// an instruction and take every sibling down with it — so the person who
/// started a workspace could not finish their own first agent without ending
/// everybody's work, and in a directory they did not administer, could not end
/// it at all.
///
/// The worker has always known when a place is finished: "the worktree belongs
/// to the workspace, not to this agent — the last agent out reclaims it". So a
/// single teardown was already safe; what was wrong was the control plane
/// pre-empting it.
#[tokio::test]
async fn ending_the_first_agent_leaves_the_others_running() {
    let (state, principal, host, _ready, owner) = fixture().await;

    let first = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &first,
            &host.id,
            &owner,
            None,
            "The one that cut it",
            "do a thing",
            Some("agent/x"),
            Some("main"),
            "Shell",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

    let workspace = state
        .db
        .session(&first)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();
    assert_eq!(
        workspace.as_str(),
        first.as_str(),
        "the workspace is named by the session that cut it"
    );

    let second = ft_core::SessionId::new();
    state
        .db
        .insert_run(crate::db::NewRun {
            id: &second,
            workspace_id: &workspace,
            owner: &owner,
            title: "The one that joined",
            prompt: "and another thing",
            agent: "Shell",
            steps: &ft_core::Step::plan(true, false),
        })
        .await
        .unwrap();

    // Ending the first one, without asking for the workspace.
    super::sessions::destroy_session(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(first.as_str().to_string()),
        axum::extract::Query(Default::default()),
    )
    .await
    .expect("its owner may end their own agent");

    let left = state.db.live_sessions(&owner).await.unwrap();
    assert!(
        left.iter().any(|s| s.id.as_str() == second.as_str()),
        "the agent that joined is still running"
    );
}

/// Wait for the worker to have been told to tear these runs down.
///
/// A teardown is told, not asked: `ToWorker::Destroy` has no reply, so the
/// handler returns as soon as the frame is queued and the fake records it a
/// moment later, on the connection's own task. The five seconds are not a
/// latency expectation — both ends of this are a duplex in this process — they
/// are the difference between a test that fails and a test that hangs.
async fn told_to_tear_down(destroyed: &Destroyed, how_many: usize) -> Vec<ft_core::SessionId> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let told = destroyed.lock().unwrap().clone();
        if told.len() >= how_many || std::time::Instant::now() >= deadline {
            return told;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// The workspace nobody could get rid of, and the two halves of why.
///
/// The reported shape, exactly: a founding agent that ended on its own — which
/// is deliberate and supported — and a sibling left at `Failed`. The status
/// gate in `destroy_session` ran before the `workspace` flag was read, so every
/// press of *End workspace* was answered "already ended"; and
/// `Db::workspaces_to_purge` only collected a place in which every session had
/// ended, so the `Failed` sibling kept the row alive. Neither half could be
/// reached from the other, and the row sat on a dashboard for nine days.
///
/// Every teardown fixture before this one had a live founding session, which
/// is why nothing caught it.
#[tokio::test]
async fn a_place_whose_founding_agent_has_ended_can_still_be_ended() {
    let (state, principal, host, _ready, owner, _created, frames) = frames_fixture().await;

    let founder = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &founder,
            &host.id,
            &owner,
            None,
            "The one that cut it",
            "do a thing",
            Some("agent/x"),
            Some("main"),
            "Shell",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

    let workspace = state
        .db
        .session(&founder)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();

    let sibling = ft_core::SessionId::new();
    state
        .db
        .insert_run(crate::db::NewRun {
            id: &sibling,
            workspace_id: &workspace,
            owner: &owner,
            title: "The one that joined",
            prompt: "and another thing",
            agent: "Shell",
            steps: &ft_core::Step::plan(true, false),
        })
        .await
        .unwrap();

    // The state on the dashboard. `Failed` is the only status that draws the
    // warning triangle, and the founding session being `Ended` is the only
    // thing that produced "already ended" — so between them these two rows are
    // the report.
    state
        .fleet
        .set_status(&sibling, ft_core::SessionStatus::Failed, None)
        .await;
    state
        .fleet
        .set_status(&founder, ft_core::SessionStatus::Ended, None)
        .await;

    // Ending that one agent again is still nothing to do, and still says so in
    // the same words. The gate did not move; it only stopped answering a
    // question it was not asked.
    let refused = sessions::destroy_session(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(founder.as_str().to_string()),
        axum::extract::Query(Default::default()),
    )
    .await
    .expect_err("one agent, already ended, is nothing to end");
    assert!(
        matches!(refused.code, ErrorCode::SessionEnded),
        "{:?}",
        refused.code
    );
    assert_eq!(refused.message, "already ended");

    // The place, which is a different question about a different thing.
    let whole_place = || {
        axum::extract::Query(
            serde_json::from_value::<sessions::Removal>(serde_json::json!({ "workspace": true }))
                .unwrap(),
        )
    };
    sessions::destroy_session(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(founder.as_str().to_string()),
        whole_place(),
    )
    .await
    .expect("the place is its owner's to be rid of, whatever became of its first agent");

    // Every run in it is told, including the one that is also the place: a
    // worktree the founding agent left behind is the workspace's, and the
    // worker is the one that reclaims it.
    let told = told_to_tear_down(&frames.destroyed, 2).await;
    assert!(
        told.iter().any(|s| s == &sibling),
        "the sibling that was left failed has to be ended too, got {told:?}"
    );
    assert!(
        told.iter().any(|s| s == &founder),
        "and the place itself, got {told:?}"
    );

    // The worker's half of it, which is one report per run it was told about.
    for run in &told {
        state
            .fleet
            .set_status(run, ft_core::SessionStatus::Ended, None)
            .await;
    }
    for run in [&founder, &sibling] {
        assert_eq!(
            state.db.session(run).await.unwrap().unwrap().status,
            ft_core::SessionStatus::Ended,
            "every run in the place ends"
        );
    }

    // And with that the sweep can finally have it.
    assert_eq!(
        crate::reclaim::sweep(&state).await.unwrap(),
        1,
        "the place is over, so its data goes"
    );
    assert!(
        state.db.session(&founder).await.unwrap().is_none(),
        "the row the reporter was looking at is gone"
    );

    // Pressing it twice is what somebody who has been let down for nine days
    // does. The place is gone, so saying so is the honest answer — and not a
    // 409 that leaves them where they started.
    let again = sessions::destroy_session(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(founder.as_str().to_string()),
        whole_place(),
    )
    .await;
    match again {
        Ok(_) => {}
        Err(e) => assert!(
            matches!(e.code, ErrorCode::NotFound),
            "asking again answered {:?}: {}",
            e.code,
            e.message
        ),
    }

    state.fleet.stop_supervising(&host.id).await;
}

/// A place where everything has already ended is removed, not refused.
///
/// The delete's goal is already true, so the only thing left to do is the row
/// — and it goes here rather than in up to a minute's time, because somebody is
/// looking at it.
///
/// Deliberately with the machine *away*, which is the harder half: there is
/// nothing for a worker to be told, so the host-unreachable refusal has no
/// business in front of this. With the machine answering it is the same branch,
/// reached sooner.
#[tokio::test]
async fn a_place_that_has_already_finished_is_removed_even_with_its_machine_away() {
    let (state, principal, host, _ready, owner) = fixture().await;

    let founder = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &founder,
            &host.id,
            &owner,
            None,
            "All over",
            "do a thing",
            None,
            None,
            "Shell",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
    let workspace = state
        .db
        .session(&founder)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();

    let sibling = ft_core::SessionId::new();
    state
        .db
        .insert_run(crate::db::NewRun {
            id: &sibling,
            workspace_id: &workspace,
            owner: &owner,
            title: "Also over",
            prompt: "",
            agent: "Shell",
            steps: &ft_core::Step::plan(true, false),
        })
        .await
        .unwrap();
    for run in [&founder, &sibling] {
        state
            .fleet
            .set_status(run, ft_core::SessionStatus::Ended, None)
            .await;
    }

    // The machine stops answering, after everything in the place has finished.
    state.fleet.stop_supervising(&host.id).await;

    sessions::destroy_session(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(founder.as_str().to_string()),
        axum::extract::Query(
            serde_json::from_value::<sessions::Removal>(serde_json::json!({ "workspace": true }))
                .unwrap(),
        ),
    )
    .await
    .expect("there is nothing to tear down, so there is nothing to be unreachable about");

    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces WHERE id = $1")
        .bind(workspace.as_str())
        .fetch_one(state.db.pool())
        .await
        .unwrap();
    assert_eq!(left, 0, "the row goes with the call, not a minute later");
    assert!(state.db.session(&sibling).await.unwrap().is_none());
}

/// Ending the *place* is disposal, and the reclaim that now happens inline sits
/// behind that question rather than in front of it.
///
/// Writer on a workspace is the most access anybody short of its owner can be
/// given, and it is deliberately not enough to end the place: that is
/// `may_share`, the same question as moving it. Nothing in this changed — what
/// is new is that a workspace with nothing running in it is deleted by the
/// handler, so the order of those two things is now the difference between a
/// refusal and somebody else's workspace being gone. Every run here has
/// already ended, so a purge that ran before the check would take the row and
/// this test would say so.
#[tokio::test]
async fn ending_a_place_a_writer_may_work_in_is_not_theirs_to_dispose_of() {
    let (state, _principal, host, _ready, owner) = fixture().await;

    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let kevin = state
        .accounts
        .create_user(&org, "kevin", "kevin@example.test", "member")
        .await
        .unwrap()
        .0;
    let writer = crate::auth::Principal {
        subject: "kevin".into(),
        via: crate::auth::Via::Session,
        user: Some(kevin.clone()),
        org: Some(state.accounts.org().await.unwrap()),
    };

    let founder = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &founder,
            &host.id,
            &owner,
            None,
            "Mine",
            "do a thing",
            Some("agent/x"),
            Some("main"),
            "Shell",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
    let workspace = state
        .db
        .session(&founder)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();
    state
        .fleet
        .set_status(&founder, ft_core::SessionStatus::Ended, None)
        .await;

    state
        .access
        .set_exception(
            crate::access::FiledKind::Workspace,
            workspace.as_str(),
            kevin.id.as_str(),
            crate::access::Level::Writer,
        )
        .await
        .unwrap();
    assert!(
        state
            .db
            .session_to_work_in(kevin.id.as_str(), &founder)
            .await
            .unwrap()
            .is_some(),
        "the place is his to work in, which is what makes this worth checking"
    );

    let refused = sessions::destroy_session(
        Acting(state.clone()),
        Extension(writer),
        Path(founder.as_str().to_string()),
        axum::extract::Query(
            serde_json::from_value::<sessions::Removal>(serde_json::json!({ "workspace": true }))
                .unwrap(),
        ),
    )
    .await
    .expect_err("a writer is not whoever the place belongs to");
    assert!(
        matches!(refused.code, ErrorCode::Forbidden),
        "{:?}",
        refused.code
    );
    assert!(
        refused
            .message
            .contains("ending this workspace ends every agent in it"),
        "{}",
        refused.message
    );

    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces WHERE id = $1")
        .bind(workspace.as_str())
        .fetch_one(state.db.pool())
        .await
        .unwrap();
    assert_eq!(
        left, 1,
        "and the place is still there, refused rather than reclaimed"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// A machine that is not answering is refused until somebody forces it, and
/// then the debt is written down.
///
/// Untested until now, and worth holding because the branch that reclaims a
/// finished place inline runs in front of this one: a place with work still in
/// it has to reach the connectivity check exactly as it always did, say which
/// kind of silence it is, and — forced — leave an `owed_teardowns` row per run
/// so the machine is still told when it comes back.
#[tokio::test]
async fn a_place_whose_machine_is_away_is_refused_until_it_is_forced() {
    let (state, principal, host, _ready, owner) = fixture().await;
    let whole_place = |force: bool| {
        axum::extract::Query(
            serde_json::from_value::<sessions::Removal>(
                serde_json::json!({ "workspace": true, "force": force }),
            )
            .unwrap(),
        )
    };

    let founder = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &founder,
            &host.id,
            &owner,
            None,
            "Still going",
            "do a thing",
            Some("agent/x"),
            Some("main"),
            "Shell",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
    let workspace = state
        .db
        .session(&founder)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();

    let sibling = ft_core::SessionId::new();
    state
        .db
        .insert_run(crate::db::NewRun {
            id: &sibling,
            workspace_id: &workspace,
            owner: &owner,
            title: "Also still going",
            prompt: "",
            agent: "Shell",
            steps: &ft_core::Step::plan(true, false),
        })
        .await
        .unwrap();

    // The machine stops answering with the work still running in it.
    state.fleet.stop_supervising(&host.id).await;

    let refused = sessions::destroy_session(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(founder.as_str().to_string()),
        whole_place(false),
    )
    .await
    .expect_err("there is work in there and nobody to tell");
    assert!(
        matches!(refused.code, ErrorCode::HostUnreachable),
        "{:?}",
        refused.code
    );
    assert!(
        refused.message.contains("isn't answering")
            && refused
                .message
                .contains("it keeps running there until that machine comes back"),
        "{}",
        refused.message
    );
    for run in [&founder, &sibling] {
        assert_ne!(
            state.db.session(run).await.unwrap().unwrap().status,
            ft_core::SessionStatus::Ended,
            "a refusal changes nothing"
        );
    }

    // A machine that was removed rather than merely away is the other
    // sentence, because what its sessions hold is the only record of it.
    let retired = state
        .db
        .ensure_host("localhost", Compute::Local, &owner)
        .await
        .unwrap();
    let there = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &there,
            &retired.id,
            &owner,
            None,
            "What ran in the container",
            "do a thing",
            None,
            None,
            "Shell",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
    let gone = sessions::destroy_session(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(there.as_str().to_string()),
        whole_place(false),
    )
    .await
    .expect_err("a machine that is not in the fleet cannot be asked anything");
    assert!(
        gone.message.contains("is not in this Firetower any more"),
        "{}",
        gone.message
    );

    // Forced, so it goes here and is owed there.
    sessions::destroy_session(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(founder.as_str().to_string()),
        whole_place(true),
    )
    .await
    .expect("forcing it is what the refusal offered");

    for run in [&founder, &sibling] {
        assert_eq!(
            state.db.session(run).await.unwrap().unwrap().status,
            ft_core::SessionStatus::Ended,
            "the whole place is forgotten, not only the one named"
        );
    }
    let owed: Vec<String> = sqlx::query_scalar(
        "SELECT session_id FROM owed_teardowns WHERE host_id = $1 ORDER BY session_id",
    )
    .bind(host.id.as_str())
    .fetch_all(state.db.pool())
    .await
    .unwrap();
    let mut expected = vec![founder.as_str().to_string(), sibling.as_str().to_string()];
    expected.sort();
    assert_eq!(owed, expected, "one debt per run, paid on reconnect");

    // And the row it left behind is the sweep's, the same as any other place
    // whose work has all ended.
    assert!(
        state
            .db
            .workspaces_to_purge(10)
            .await
            .unwrap()
            .contains(&workspace),
        "nothing is running in it any more"
    );
}

/// A machine is somebody's, and the endpoints that act on one now know it.
///
/// Eight of the ten handlers in `hosts.rs` took no principal at all. A machine
/// became personal when paths arrived — `u/<whoever added it>/…` — and these
/// did not notice, so any member could rename, drain, forget or install onto
/// any machine in the organisation, including a colleague's own.
#[tokio::test]
async fn a_machine_is_not_every_members_to_change() {
    let (state, _principal, host, _ready, _owner) = fixture().await;

    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let ana = state
        .accounts
        .create_user(&org, "ana", "ana@example.test", "member")
        .await
        .unwrap()
        .0;
    let member = crate::auth::Principal {
        subject: "ana".into(),
        via: crate::auth::Via::Session,
        user: Some(ana.clone()),
        org: Some(state.accounts.org().await.unwrap()),
    };

    // The fixture's machine was added by the administrator, so it is filed in
    // their own space and nobody else's to touch.
    let refused = |label: &str, out: ApiResult<()>| match out {
        Err(e) => assert!(
            matches!(e.code, ErrorCode::Forbidden | ErrorCode::NotFound),
            "{label} refused a member, but with {:?}",
            e.code
        ),
        Ok(()) => panic!("{label} let a member change somebody else's machine"),
    };

    refused(
        "renaming it",
        super::hosts::rename_host(
            Acting(state.clone()),
            Extension(member.clone()),
            Path(host.id.as_str().to_string()),
            Json(serde_json::from_value(serde_json::json!({ "name": "mine now" })).unwrap()),
        )
        .await
        .map(|_| ()),
    );

    refused(
        "draining it",
        super::hosts::drain_host(
            Acting(state.clone()),
            Extension(member.clone()),
            Path(host.id.as_str().to_string()),
            Json(serde_json::from_value(serde_json::json!({ "drained": true })).unwrap()),
        )
        .await
        .map(|_| ()),
    );

    refused(
        "forgetting it",
        super::hosts::delete_host(
            Acting(state.clone()),
            Extension(member.clone()),
            Path(host.id.as_str().to_string()),
            axum::extract::Query(super::hosts::Removal { force: false }),
        )
        .await
        .map(|_| ()),
    );

    // And it is not even in their list, which is what `list_hosts` has always
    // said. The two answers have to agree.
    let seen = super::hosts::list_hosts(Acting(state.clone()), Extension(member))
        .await
        .unwrap();
    assert!(
        seen.0.is_empty(),
        "a member sees none of the administrator's machines"
    );
}

/// Updating an agent on a machine is the machine's question, not the agent's.
///
/// `update_agent` moves every host that is behind onto the published version.
/// Read as "every host in the organisation" it would let one member reinstall
/// Claude Code under a colleague's running sessions — the same hole
/// [`a_machine_is_not_every_members_to_change`] closed for renaming and
/// draining, arriving by a different door.
///
/// What the screen is told and what the endpoint does come from one predicate,
/// so this pins the flag: a button offered to somebody the action would skip is
/// the failure worth catching.
#[tokio::test]
async fn an_agent_is_only_updated_on_machines_somebody_administers() {
    let (state, owner_principal, host, _ready, _owner) = fixture().await;

    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let ana = state
        .accounts
        .create_user(&org, "ana", "ana@example.test", "member")
        .await
        .unwrap()
        .0;
    let member = crate::auth::Principal {
        subject: "ana".into(),
        via: crate::auth::Via::Session,
        user: Some(ana.clone()),
        org: Some(state.accounts.org().await.unwrap()),
    };

    // Installed, and behind: the pair that puts a button on the row.
    state
        .db
        .record_presence(
            &host.id,
            &[ft_core::AgentPresence {
                kind: Agent::ClaudeCode,
                installed: true,
                version: Some("2.1.273 (Claude Code)".into()),
                logged_in: Some(true),
                account: None,
            }],
        )
        .await
        .unwrap();

    let claude = |views: Vec<super::agents::AgentView>| {
        views
            .into_iter()
            .find(|v| v.kind == Agent::ClaudeCode)
            .expect("Claude Code is always listed")
    };

    // The fixture's machine was added by the administrator, so it sits in their
    // own space. Ana may be told it is stale; it is not hers to move.
    let hers = claude(
        super::agents::list_agents(Acting(state.clone()), Extension(member.clone()))
            .await
            .unwrap()
            .0,
    );
    let row = hers
        .hosts
        .iter()
        .find(|h| h.host_id == host.id.as_str())
        .expect("she can see the machine exists");
    assert!(
        !row.may_update,
        "a member was offered an update on somebody else's machine"
    );

    // And its owner is offered it, or the flag would be saying no to everybody.
    let theirs = claude(
        super::agents::list_agents(Acting(state.clone()), Extension(owner_principal))
            .await
            .unwrap()
            .0,
    );
    let row = theirs
        .hosts
        .iter()
        .find(|h| h.host_id == host.id.as_str())
        .expect("their own machine");
    assert!(
        row.may_update,
        "the machine's owner was refused their own machine"
    );

    // And the per-host button behind the same flag, or the fleet-wide gate is
    // decoration: both fetch the same binary onto the same machine.
    match super::agents::install_agent(
        Acting(state.clone()),
        Extension(member),
        Path("ClaudeCode".to_string()),
        Json(serde_json::from_value(serde_json::json!({ "hostId": host.id.as_str() })).unwrap()),
    )
    .await
    {
        Err(e) => assert!(
            matches!(e.code, ErrorCode::Forbidden | ErrorCode::NotFound),
            "installing onto somebody else's machine was refused, but with {:?}",
            e.code
        ),
        Ok(_) => panic!("a member installed an agent onto somebody else's machine"),
    }
}

/// A repository with no commits in it.
///
/// Connecting one was refused outright — "has no commits yet, so there's
/// nothing to branch from" — so no row was ever written and it never appeared
/// in the list. That is the repository somebody most wants to put an agent on:
/// they have just made it, and the agent is what will fill it.
#[tokio::test]
async fn an_empty_repository_is_connected_rather_than_refused() {
    let (state, principal, host, ready, _owner) = fixture().await;
    // The fixture's own machine, answering the probe. One host rather than a
    // second one beside it: a probe is answered by whichever machine is up, so
    // a test about the answer needs exactly one that is.
    state.fleet.stop_supervising(&host.id).await;
    state
        .fleet
        .supervise(
            host.id.clone(),
            Arc::new(Worker {
                ready,
                // What `ls-remote` answers for a repository nobody has pushed
                // to: no refs at all, and so no name for the trunk either —
                // the `main` here is the worker's own fallback, not a fact.
                probe: Some(ft_proto::RemoteInfo {
                    default_branch: "main".into(),
                    branches: vec![],
                    empty: true,
                }),
                launched: Default::default(),
                capacity: None,
                created: Default::default(),
                sees: Arc::new(std::sync::Mutex::new(vec![nothing_outstanding()])),
                destroyed: Default::default(),
                before_answering: Default::default(),
            }),
        )
        .await;

    let remote = "https://example.invalid/acme/fresh.git";
    let Json(probed) = repos::probe_repo(
        Acting(state.clone()),
        Extension(principal.clone()),
        Json(repos::ProbeRequest {
            remote: remote.into(),
        }),
    )
    .await
    .expect("an empty repository is a state to report, not an error");
    assert!(
        probed.empty,
        "and the form is told so it can say what happens"
    );

    let (status, Json(repo)) = repos::create_repo(
        Acting(state.clone()),
        Extension(principal.clone()),
        Json(repos::NewRepo {
            provider: None,
            slug: "acme/fresh".into(),
            remote: remote.into(),
            setup: None,
            // The host's own API knows what the trunk will be called even when
            // the remote cannot say. The picker sends it for this case alone.
            default_branch: Some("trunk".into()),
        }),
    )
    .await
    .unwrap();

    assert_eq!(status, axum::http::StatusCode::CREATED);
    assert_eq!(
        repo.default_branch.as_deref(),
        Some("trunk"),
        "the name the host gave, not the probe's guess at main"
    );

    // The symptom, from the screen's point of view.
    let Json(listed) = repos::list_repos(Acting(state.clone()), Extension(principal))
        .await
        .unwrap();
    assert!(
        listed.iter().any(|r| r.slug == "acme/fresh"),
        "a connected repository is in the list"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// A second agent in a profile's workspace is that profile; a delegated child
/// in the same workspace is not.
///
/// The first half is what went wrong in the field: an agent added to an
/// Orchestrator's workspace came up with no profile and no persona, could not
/// delegate, and said nothing about why — which reads as the profile having
/// stopped working rather than as a run that was never given one.
///
/// The second half is what must not happen now: a child's instructions are in
/// its brief already, and the lead's persona on top of them would tell it that
/// it is the lead.
#[tokio::test]
async fn a_second_agent_takes_the_workspaces_profile_and_a_child_does_not() {
    let (state, _principal, host, _ready, owner) = fixture().await;
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(&owner).await.unwrap();
    let new: crate::roles::NewRole = serde_json::from_value(serde_json::json!({
        "name": "Orchestrator",
        "does": "Leads a feature end to end",
        "placement": "here",
        "instructions": "Scope it, hand it out, say when it is ready.",
        "canDelegate": true,
    }))
    .unwrap();
    let profile = state.roles.create(&org, &owner, &slug, &new).await.unwrap();

    let lead = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &lead,
            &host.id,
            &owner,
            None,
            "The one that cut it",
            "do a thing",
            Some("agent/x"),
            Some("main"),
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
    state.db.set_profile(&lead, profile.as_str()).await.unwrap();
    let workspace = state
        .db
        .session(&lead)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();

    let taken = super::sessions::profile_for_run(&state, &owner, &workspace, None, false)
        .await
        .unwrap();
    assert_eq!(
        taken.map(|p| p.name).as_deref(),
        Some("Orchestrator"),
        "an agent added by hand is the workspace's profile"
    );

    let child = super::sessions::profile_for_run(&state, &owner, &workspace, None, true)
        .await
        .unwrap();
    assert!(
        child.is_none(),
        "a delegated child carries its brief, not the lead's persona"
    );
}

// ── What a workspace's `gh` is handed ───────────────────────────────────
//
// `gh_vars` is checked without a database in `sessions::gh_tests`. These are
// the three lookups in front of it, which that test cannot reach and which are
// where this would go wrong in a way nobody would notice until a workspace
// started: that a remote finds its connection, that the connection's *kind*
// decides whether `gh` is handed anything at all, and that the token comes
// back out of the vault under the right person's name.

/// Both shapes of remote, because `host_of` parses them differently and only
/// one of them is what a clone URL copied out of GitHub looks like.
#[tokio::test]
async fn a_github_remote_is_handed_its_vault_token() {
    let (state, _, _, _, owner) = fixture().await;
    state
        .vault
        .put(
            crate::vault::Key::of(&org_of(&state).await, crate::vault::GIT, "github", &owner),
            "gho_from_the_vault",
            "test",
        )
        .await
        .unwrap();

    for remote in [
        "git@github.com:acme/backend.git",
        "https://github.com/acme/backend.git",
    ] {
        let env =
            super::sessions::gh_env(&state, &org_of(&state).await, remote, &owner, "test").await;

        assert_eq!(
            env,
            [("GH_TOKEN".to_string(), "gho_from_the_vault".to_string())],
            "{remote}"
        );
    }
}

/// The kind gate, against a real GitLab row rather than a string. A GitLab
/// token in `GH_TOKEN` authenticates nothing and blames GitHub for it.
#[tokio::test]
async fn a_gitlab_remote_is_handed_nothing_even_holding_a_token() {
    let (state, _, _, _, owner) = fixture().await;
    state
        .vault
        .put(
            crate::vault::Key::of(&org_of(&state).await, crate::vault::GIT, "gitlab", &owner),
            "glpat_from_the_vault",
            "test",
        )
        .await
        .unwrap();

    let env = super::sessions::gh_env(
        &state,
        &org_of(&state).await,
        "git@gitlab.com:acme/backend.git",
        &owner,
        "test",
    )
    .await;

    assert!(env.is_empty(), "{env:?}");
}

/// Holding nothing is not an error — it is a workspace whose `gh` is no worse
/// off than it was before any of this existed.
#[tokio::test]
async fn holding_no_token_hands_nothing_over() {
    let (state, _, _, _, owner) = fixture().await;

    let env = super::sessions::gh_env(
        &state,
        &org_of(&state).await,
        "git@github.com:acme/backend.git",
        &owner,
        "test",
    )
    .await;

    assert!(env.is_empty(), "{env:?}");
}

/// A remote on a host nobody connected resolves to no connection at all, which
/// is the ordinary case for a local path or somebody's private git server.
#[tokio::test]
async fn a_remote_on_no_connected_host_hands_nothing_over() {
    let (state, _, _, _, owner) = fixture().await;

    let env = super::sessions::gh_env(
        &state,
        &org_of(&state).await,
        "git@git.example.invalid:acme/x.git",
        &owner,
        "test",
    )
    .await;

    assert!(env.is_empty(), "{env:?}");
}

/// The vault is per person, and so is this. Handing one person's token to
/// another person's session is the failure the vault's own key shape exists to
/// prevent, so it is worth asserting on the way out as well as on the way in.
#[tokio::test]
async fn one_persons_token_is_not_handed_to_another() {
    let (state, _, _, _, owner) = fixture().await;
    state
        .vault
        .put(
            crate::vault::Key::of(&org_of(&state).await, crate::vault::GIT, "github", &owner),
            "gho_mine",
            "test",
        )
        .await
        .unwrap();

    let env = super::sessions::gh_env(
        &state,
        &org_of(&state).await,
        "git@github.com:acme/backend.git",
        "somebody-else",
        "test",
    )
    .await;

    assert!(env.is_empty(), "{env:?}");
}

/// A colleague, and one repository of theirs holding one secret.
///
/// Returns their id and the repository, so a test can hand that id to a
/// handler as the person who has no business with it.
async fn somebody_elses_repository(state: &AppState, name: &str) -> (String, ft_core::Repo) {
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let them = state
        .accounts
        .create_user(&org, name, &format!("{name}@example.test"), "member")
        .await
        .unwrap()
        .0
        .id
        .as_str()
        .to_string();
    let repo = state
        .db
        .ensure_repo(
            "ledger",
            "git@github.com:northwind/ledger.git",
            Some("main"),
            None,
            &them,
            None,
        )
        .await
        .unwrap();
    state
        .vault
        .put(
            crate::vault::Key::shared(
                &org_of(state).await,
                &super::repos::env_scope(&repo.id),
                "STRIPE_KEY",
            ),
            "sk_live_theirs",
            "test",
        )
        .await
        .unwrap();
    (them, repo)
}

/// Whether anything has read a secret in that scope.
///
/// The assertion that matters is not only that the request failed — it is that
/// it failed *before* the vault was touched. `repo_env` enumerates by scope
/// alone, so whatever id reached the lookup would have had its secrets read
/// into a worker's environment.
async fn secrets_read_in(state: &AppState, scope: &str) -> Vec<String> {
    state
        .vault
        .access(&org_of(state).await, 500)
        .await
        .unwrap()
        .into_iter()
        .filter(|a| a.scope == scope && a.action == "read")
        .map(|a| a.name)
        .collect()
}

/// **Naming somebody else's repository on bring-up.**
///
/// `POST /api/v1/sessions` took a repository id from the request body and
/// looked it up by id alone, then checked it out, ran its setup script and
/// loaded its vault secrets. The id is now looked up as the person who sent
/// it, so it is not connected as far as they are concerned.
#[tokio::test]
async fn another_persons_repository_cannot_be_checked_out_on_bring_up() {
    let (state, principal, _, ready, _) = fixture().await;
    // Ready, so ownership is the only thing left that could refuse this. With
    // the lookup unfiltered it would have gone on to choose a host, cut a
    // branch and read the scope below.
    ready.store(true, Ordering::SeqCst);
    let (_, hers) = somebody_elses_repository(&state, "ana").await;
    let scope = super::repos::env_scope(&hers.id);

    let refused = super::sessions::create_session(
        Acting(state.clone()),
        Extension(principal),
        Json(
            serde_json::from_value(serde_json::json!({
                "repoId": hers.id.as_str(),
                "prompt": "read everything in here",
            }))
            .unwrap(),
        ),
    )
    .await
    .expect_err("somebody else's repository is not mine to check out");

    assert!(matches!(refused.code, ErrorCode::RepoNotConnected));
    assert!(
        secrets_read_in(&state, &scope).await.is_empty(),
        "refused before the vault, which is the half that matters"
    );
}

/// **The same secrets, through the other door.**
///
/// `POST /api/v1/sessions/{id}/repos` verified the *session* was mine and
/// then called `repo_env` on an unchecked repository id. It needs no schedule
/// and no second machine to reach — one running session of your own and
/// somebody else's id.
#[tokio::test]
async fn another_persons_repository_cannot_be_added_to_a_session_of_mine() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let (_, hers) = somebody_elses_repository(&state, "ana").await;
    let scope = super::repos::env_scope(&hers.id);

    let mine = super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "prompt": "a bare agent of my own",
            "hostId": host.id.as_str(),
        }))
        .unwrap(),
        super::sessions::Launch::default(),
    )
    .await
    .expect("my own bare session starts");

    let refused = super::sessions::add_repo(
        Acting(state.clone()),
        Extension(principal),
        Path(mine.id.as_str().to_string()),
        Json(serde_json::from_value(serde_json::json!({ "repoId": hers.id.as_str() })).unwrap()),
    )
    .await
    .expect_err("the session being mine says nothing about the repository");

    assert!(matches!(refused.code, ErrorCode::RepoNotConnected));
    assert!(
        secrets_read_in(&state, &scope).await.is_empty(),
        "no secret of hers reached my workspace"
    );
}

/// The three sources a profile adds together, for an agent put into a
/// workspace that already exists — which is the default placement, and the
/// one path that resolved the repository's defaults against a **slug**.
///
/// Driven through `create_session` with a `workspaceId`: the handler a second
/// agent and a delegated child at `placement: "here"` both arrive through. The
/// assertion is on the bundles the worker is *told to write*, because that is
/// what puts a folder on its disk — a pin that never becomes a bundle is the
/// same silence this whole feature is about.
///
/// **It used to assert the opposite**, and the history is the argument. A
/// profile resolved the union of three sources, and two of them — the
/// starter's always-on set and their defaults for the checkout — belonged to
/// whoever began the run rather than to the profile. So the same profile gave
/// two people two different agents, which is not a saved kind of agent. The
/// closed set is what makes a second agent reproducible, and this is where
/// that is checked end to end rather than over `skills_for` alone.
#[tokio::test]
async fn a_profile_hands_a_second_agent_its_own_list_and_nothing_else() {
    use crate::skills::{IncomingFile, NewSkill};

    let (state, principal, host, ready, owner, launched) = watched_fixture().await;
    ready.store(true, Ordering::SeqCst);
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());

    let repo = state
        .db
        .ensure_repo(
            "acme/backend",
            "git@example.test:acme/backend.git",
            Some("main"),
            None,
            &owner,
            None,
        )
        .await
        .unwrap();

    let skill = |name: &'static str| {
        let skills = state.skills.clone();
        let org = org.clone();
        let owner = owner.clone();
        async move {
            skills
                .create(
                    &org,
                    &owner,
                    "admin",
                    &NewSkill {
                        display_name: None,
                        kind: None,
                        name: name.into(),
                        description: format!("Does {name}."),
                        frontmatter: serde_json::json!({ "name": name }),
                        body: "body".into(),
                        files: vec![IncomingFile {
                            path: "SKILL.md".into(),
                            contents: ft_proto::encode(b"body"),
                            executable: false,
                        }],
                        notes: None,
                    },
                    false,
                )
                .await
                .unwrap()
                .as_str()
                .to_string()
        }
    };
    let always = skill("qa-always").await;
    let in_repo = skill("qa-repo").await;
    let ticked = skill("qa-ticked").await;
    state
        .skills
        .set_default(&owner, &always, None, true)
        .await
        .unwrap();
    state
        .skills
        .set_default(&owner, &in_repo, Some(repo.id.as_str()), true)
        .await
        .unwrap();

    // One source each, so a missing one is unmistakable in the names.
    let slug: String = sqlx::query_scalar("SELECT slug FROM principals WHERE id = $1")
        .bind(&owner)
        .fetch_one(state.db.pool())
        .await
        .unwrap();
    let profile: crate::roles::NewRole = serde_json::from_value(serde_json::json!({
        "name": "reviewer",
        "does": "reviews",
        "placement": "here",
        "agent": "ClaudeCode",
        "skillScope": [ticked],
    }))
    .unwrap();
    let role = state
        .roles
        .create(&org, &owner, &slug, &profile)
        .await
        .unwrap();

    // The workspace the second agent is added to, checked out on that
    // repository — `workspaces.repo` is the slug, and `workspace_repos` is
    // where the id is.
    let lead = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &lead,
            &host.id,
            &owner,
            Some("acme/backend"),
            "The lead",
            "",
            Some("agent/x"),
            Some("main"),
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();
    state
        .db
        .record_checkouts(
            &lead,
            &[ft_core::session::Checkout {
                repo_id: Some(repo.id.clone()),
                slug: "acme/backend".into(),
                base: "main".into(),
                branch: "agent/x".into(),
                path: String::new(),
                trouble: None,
                pull_request: None,
                pull_state: None,
            }],
        )
        .await
        .unwrap();

    let req = serde_json::from_value(serde_json::json!({
        "workspaceId": lead.as_str(),
        "agent": "ClaudeCode",
        "prompt": "have a look",
        "profile": role.as_str(),
    }))
    .unwrap();
    let (_, Json(child)) =
        sessions::create_session(Acting(state.clone()), Extension(principal), Json(req))
            .await
            .unwrap();
    assert_ne!(child.id, lead, "a second run, not the lead");

    let pinned = state.skills.of_session(child.id.as_str()).await.unwrap();
    assert_eq!(
        pinned,
        vec![ticked.clone()],
        "a profile loads its own list; the starter's always-on set and their \
         repository defaults are what an *ad-hoc* session opens with"
    );
    assert!(
        !pinned.contains(&always) && !pinned.contains(&in_repo),
        "neither of the starter's two lists reaches a profile"
    );

    // And through to what the worker is told to write, which is the folder on
    // its disk.
    let spec = launched
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.session_id == child.id)
        .cloned()
        .expect("the child was launched");
    let folders: Vec<&str> = spec.skills.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(
        folders,
        vec!["qa-ticked"],
        "and through to the worker's disk"
    );
    state.fleet.stop_supervising(&host.id).await;
}

// ── Delegation: what a child is given, and what it is not ───────────────
//
// `delegate::handle` is the one door a session's own tool call comes through,
// and everything below drives it exactly as the fleet does: an `AgentRequest`
// naming a tool, against a lead that may use it. Built here because nothing in
// this suite had ever started a child — the delegation tests that existed were
// of pure functions, and the thing worth testing is the resolution: which
// engine a child runs, on which machine, with whose subscription, and which of
// those a profile is allowed to decide.

/// A profile, saved the way the API saves one.
///
/// Through `crate::roles::check` rather than straight to `Roles::create`,
/// because what a profile may leave open *is* the validation — a test that
/// bypasses it passes today and proves nothing.
async fn saved_profile(state: &AppState, owner: &str, fields: serde_json::Value) -> String {
    let new: crate::roles::NewRole = serde_json::from_value(fields).unwrap();
    crate::roles::check(&new).expect("a profile the server accepts");
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(owner).await.unwrap();
    state
        .roles
        .create(&org, owner, &slug, &new)
        .await
        .unwrap()
        .as_str()
        .to_string()
}

/// A lead that may delegate: a session of this owner's, started as a profile.
async fn lead_running(
    state: &AppState,
    host: &Host,
    owner: &str,
    agent: Agent,
    profile: &str,
) -> ft_core::SessionId {
    let id = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &id,
            &host.id,
            owner,
            None,
            "The one that hands work out",
            "lead a feature",
            None,
            None,
            &format!("{agent:?}"),
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(false, false),
            Some("lead"),
        )
        .await
        .unwrap();
    state.db.set_profile(&id, profile).await.unwrap();
    id
}

/// The Manager every spawn test delegates from, and a machine that can take
/// work: online, and answering the readiness probe.
async fn a_lead_that_delegates(
    state: &AppState,
    host: &Host,
    ready: &Arc<AtomicBool>,
    owner: &str,
    agent: Agent,
) -> ft_core::SessionId {
    ready.store(true, Ordering::SeqCst);
    state
        .db
        .mark_host_online(
            &host.id,
            "test",
            4,
            8192,
            &ft_core::DockerState::running("27.0.3"),
        )
        .await
        .unwrap();
    let manager = saved_profile(
        state,
        owner,
        serde_json::json!({
            "name": "Ada, the lead",
            "does": "Breaks work up and hands it out",
            "placement": "here",
            "canDelegate": true,
        }),
    )
    .await;
    lead_running(state, host, owner, agent, &manager).await
}

/// One call, as the fleet hands it over. `req` is the agent's own id for it,
/// and is what a repeated call is recognised by, so each test gives its own.
fn asks(
    host: &Host,
    lead: &ft_core::SessionId,
    req: &str,
    tool: &str,
    input: serde_json::Value,
) -> crate::delegate::AgentRequest {
    crate::delegate::AgentRequest {
        host_id: host.id.clone(),
        session_id: lead.clone(),
        req: req.into(),
        tool: tool.into(),
        input,
    }
}

/// What a `spawn` left behind: the child's own session row.
async fn child_of(state: &AppState, lead: &ft_core::SessionId, req: &str) -> ft_core::Session {
    state
        .db
        .child_by_req(lead, req)
        .await
        .unwrap()
        .expect("spawn said it started a child")
}

/// The subscription a child was pinned to, which is a column rather than a
/// field on `Session` — and which a trigger fills in from the owner's default
/// when nothing named one.
async fn account_of(state: &AppState, child: &ft_core::SessionId) -> Option<String> {
    sqlx::query_scalar("SELECT agent_account_id FROM sessions WHERE id=$1")
        .bind(child.as_str())
        .fetch_one(state.db.pool())
        .await
        .unwrap()
}

/// The frame one run was launched with, waited for.
///
/// `fleet.send` queues it, so reading the capture the instant a launch returns
/// reads an empty list — the same reason `handed_to_worker` exists.
async fn started(launched: &Launches, id: &ft_core::SessionId) -> ft_proto::StartAgent {
    for _ in 0..200 {
        if let Some(spec) = launched
            .lock()
            .unwrap()
            .iter()
            .find(|spec| &spec.session_id == id)
            .cloned()
        {
            return spec;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the worker was never asked to start {id}");
}

/// **The margin the directory an agent comes back to stands on.**
///
/// `rename_workspace` moves `workspaces.branch`, and both senders of
/// `StartAgent` derive `workspace` from it with `ft_core::workspace_name`. The
/// directory does *not* move — an agent keys its conversation history by
/// working directory, so moving it would cost the agent its memory of the
/// session — which means after a rename the derived name is a directory that
/// has never existed.
///
/// It is safe today because both senders set `StartAgent::workspace_session`
/// and the worker prefers the path it recorded
/// (`ft_worker::workspace_for`, pinned there by
/// `the_recorded_path_wins_over_a_name_derived_from_a_moved_branch`). That is
/// one field, on the highest-consequence property in this change, so it is
/// pinned on both sides.
///
/// The drift is asserted as well as the field. If somebody makes the
/// derivation agree again, this fails rather than quietly becoming a test of
/// nothing — and whoever did it has to come and read why the directory is
/// allowed to disagree with the branch.
#[tokio::test]
async fn a_renamed_branch_does_not_move_the_directory_an_agent_returns_to() {
    let (state, _principal, _host, ready, owner, launched) = watched_fixture().await;
    ready.store(true, Ordering::SeqCst);
    let repo = state
        .db
        .ensure_repo(
            "acme/backend",
            "git@example.test:acme/backend.git",
            Some("main"),
            None,
            &owner,
            None,
        )
        .await
        .unwrap();

    let first = super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "prompt": "okay so there is a team that is working security design",
            "agent": "ClaudeCode",
            "repoId": repo.id.as_str(),
        }))
        .unwrap(),
        super::sessions::Launch::default(),
    )
    .await
    .expect("a workspace to rename");

    // The directory, as it was named when the workspace was built. This is
    // what is on disk from here on, whatever the branch does.
    let on_disk = ft_core::workspace_name(
        first.branch.as_deref().expect("it has a branch"),
        first.id.as_str(),
    );
    let workspace = first.workspace_id.clone().expect("it has a workspace");

    // Turn one: the agent names the place, and the branch follows.
    state
        .db
        .rename_branches(
            &first.id,
            &[(
                first
                    .checkouts
                    .first()
                    .map(|c| c.path.clone())
                    .unwrap_or_default(),
                "agent/security-design-review".into(),
            )],
        )
        .await
        .unwrap();

    let renamed = state.db.session(&first.id).await.unwrap().unwrap();
    assert_eq!(
        renamed.branch.as_deref(),
        Some("agent/security-design-review")
    );
    // The derivation now disagrees with the disk. This is the whole hazard.
    let derived_now =
        ft_core::workspace_name(renamed.branch.as_deref().unwrap(), renamed.id.as_str());
    assert_ne!(
        derived_now, on_disk,
        "a rename has to make the derivation drift, or this test pins nothing"
    );

    // Sender one: a relaunch.
    super::sessions::relaunch(&state, &org_of(&state).await, &renamed, &owner)
        .await
        .expect("a renamed workspace relaunches");

    // Sender two: a second agent in the same place.
    let second = super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "prompt": "picking this up",
            "agent": "ClaudeCode",
            "workspaceId": workspace.as_str(),
        }))
        .unwrap(),
        super::sessions::Launch::default(),
    )
    .await
    .expect("a second agent in a renamed workspace");

    for (which, id) in [("a relaunch", &renamed.id), ("a second agent", &second.id)] {
        let spec = started(&launched, id).await;
        assert_eq!(
            spec.workspace_session.as_ref(),
            Some(&ft_core::SessionId::from_stored(
                workspace.as_str().to_string()
            )),
            "{which} must name the record, or the worker has only the derived \
             name and the directory is lost"
        );
        assert_eq!(
            spec.workspace, derived_now,
            "{which} derives the name from the branch, which is exactly why \
             the record has to be there"
        );
        assert_ne!(
            spec.workspace, on_disk,
            "{which} is sending a name that is not the directory"
        );
    }
}

/// What the worker was told to run this child with, as the agent will read it.
///
/// Off the wire rather than out of the database: a run's settings are an
/// environment variable on the frame that starts it and are on no row anywhere.
fn settings_told_to(launched: &Launches, child: &ft_core::SessionId) -> String {
    launched
        .lock()
        .unwrap()
        .iter()
        .find(|spec| &spec.session_id == child)
        .expect("the worker was asked to start it")
        .env
        .iter()
        .find(|(name, _)| name == ft_core::PREFERRED_ENV)
        .map(|(_, value)| value.clone())
        .unwrap_or_default()
}

/// Criterion 1: the three open values, through the route that validates them.
///
/// Routed through `POST /api/v1/roles` on purpose: `Roles::create` does not
/// call `check`, so a test that saved the row directly passed before any of
/// this and said nothing about whether the server would take it.
#[tokio::test]
async fn a_profile_may_be_saved_with_its_engine_machine_and_placement_open() {
    let (state, principal, host, _ready, _owner) = fixture().await;
    let (code, Json(made)) = super::roles::create_role(
        Acting(state.clone()),
        Extension(principal.clone()),
        Json(
            serde_json::from_value(serde_json::json!({
                "name": "Reviewer",
                "does": "Reads the diff and argues with it; after a hand-back",
                "placement": "lead",
                "agent": null,
                "machine": null,
                "account": null,
            }))
            .unwrap(),
        ),
    )
    .await
    .unwrap();
    assert_eq!(code, StatusCode::CREATED);
    assert_eq!(made.placement, "lead");
    assert_eq!(made.agent, None);
    assert_eq!(made.machine, None);

    // And it reads back the same way, with both fields absent from the JSON
    // rather than present and null — which is what every client already
    // expects of them.
    let Json(listed) = super::roles::list_roles(Acting(state.clone()), Extension(principal))
        .await
        .unwrap();
    let read = listed
        .iter()
        .find(|r| r.id == made.id)
        .expect("in the list");
    let json = serde_json::to_value(read).unwrap();
    assert_eq!(json["placement"], "lead");
    assert!(json.get("agent").is_none(), "{json}");
    assert!(json.get("machine").is_none(), "{json}");

    state.fleet.stop_supervising(&host.id).await;
}

/// Criterion 2: open is not unvalidated.
#[tokio::test]
async fn an_engine_by_a_name_firetower_does_not_run_is_still_refused() {
    let (state, principal, host, _ready, _owner) = fixture().await;
    let error = super::roles::create_role(
        Acting(state.clone()),
        Extension(principal),
        Json(
            serde_json::from_value(serde_json::json!({
                "name": "Reviewer",
                "does": "Reads the diff and argues with it",
                "placement": "here",
                "agent": "Claude",
            }))
            .unwrap(),
        ),
    )
    .await
    .unwrap_err();
    assert!(
        error
            .message
            .contains("Claude is not an agent Firetower runs"),
        "{}",
        error.message
    );
    state.fleet.stop_supervising(&host.id).await;
}

/// A machine id no machine answers to, which QA found returning a 500 with a
/// Postgres constraint in the message.
///
/// Pre-existing on both branches, and more reachable since `spawn` and the
/// editor started handling machines more freely: `create_profile` and
/// `update_profile` take one from a Manager by hand. The point of criterion 26
/// is that a machine this server cannot honour is *named* rather than dumped,
/// and a write path that dumps it undoes that on the other side of the same
/// feature.
#[tokio::test]
async fn a_machine_id_no_machine_has_is_refused_by_name_rather_than_dumped() {
    let (state, principal, host, _ready, owner) = fixture().await;
    let error = super::roles::create_role(
        Acting(state.clone()),
        Extension(principal.clone()),
        Json(
            serde_json::from_value(serde_json::json!({
                "name": "Load tester",
                "does": "Hammers a branch until something gives",
                "placement": "new",
                "machine": "h_nope",
            }))
            .unwrap(),
        ),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(error.code, super::ErrorCode::InvalidRequest),
        "a refusal, not a 500: {error:?}"
    );
    assert!(
        error.message.contains("h_nope"),
        "and it names the machine: {}",
        error.message
    );
    assert!(
        !error.message.contains("foreign key"),
        "without the constraint it came from: {}",
        error.message
    );

    // The same on the way through `PUT`, which is the one the editor uses.
    let (_, Json(real)) = super::roles::create_role(
        Acting(state.clone()),
        Extension(principal.clone()),
        Json(
            serde_json::from_value(serde_json::json!({
                "name": "Load tester two",
                "does": "Hammers a branch until something gives",
                "placement": "new",
                "machine": host.id.as_str(),
            }))
            .unwrap(),
        ),
    )
    .await
    .unwrap();
    let error = super::roles::update_role(
        Acting(state.clone()),
        Extension(principal),
        Path(real.id.clone()),
        Json(
            serde_json::from_value(serde_json::json!({
                "name": real.name,
                "does": real.does,
                "placement": "new",
                "machine": "h_gone",
            }))
            .unwrap(),
        ),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(error.code, super::ErrorCode::InvalidRequest) && error.message.contains("h_gone"),
        "{error:?}"
    );

    /* And through `create_profile`, which is where a machine id is typed by
    hand rather than picked from a list — the reachable one. It is here to
    show the mapping is at the write and not at the route: these three
    callers get it from one site, which is why no handler has a copy of the
    check. */
    let lead = lead_running(
        &state,
        &host,
        &owner,
        Agent::ClaudeCode,
        &saved_profile(
            &state,
            &owner,
            serde_json::json!({
                "name": "Ada, the lead",
                "does": "Breaks work up and hands it out",
                "placement": "here",
                "canDelegate": true,
            }),
        )
        .await,
    )
    .await;
    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "mk",
            "create_profile",
            serde_json::json!({
                "name": "QA",
                "does": "Runs it and tries to break it; after a hand-back",
                "placement": "new",
                "machine": "h_nope",
            }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        said.contains("h_nope") && !said.contains("foreign key"),
        "{said}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// Criterion 3: the Unpin button on the Machines screen, which has never
/// worked for the only profiles that can appear in its list.
///
/// `Machines.tsx` sends the whole profile back with `machine: null` and
/// `placement` as it was — so for every profile pinned to a machine, which is
/// to say every profile in that list, the request was refused and the refusal
/// rendered in brick beside the button.
#[tokio::test]
async fn unpinning_a_machine_from_an_its_own_workspace_profile_succeeds() {
    let (state, principal, host, _ready, _owner) = fixture().await;
    let (_, Json(pinned)) = super::roles::create_role(
        Acting(state.clone()),
        Extension(principal.clone()),
        Json(
            serde_json::from_value(serde_json::json!({
                "name": "Load tester",
                "does": "Hammers a branch until something gives",
                "placement": "new",
                "agent": "ClaudeCode",
                "machine": host.id.as_str(),
            }))
            .unwrap(),
        ),
    )
    .await
    .unwrap();
    assert_eq!(pinned.machine.as_deref(), Some(host.id.as_str()));

    // Exactly what the screen sends: the whole profile, with the machine
    // cleared and the placement left alone.
    let Json(unpinned) = super::roles::update_role(
        Acting(state.clone()),
        Extension(principal),
        Path(pinned.id.clone()),
        Json(
            serde_json::from_value(serde_json::json!({
                "name": pinned.name,
                "does": pinned.does,
                "placement": "new",
                "agent": pinned.agent,
                "machine": null,
                "account": null,
            }))
            .unwrap(),
        ),
    )
    .await
    .expect("unpinning is what that button is for");
    assert_eq!(unpinned.machine, None);
    assert_eq!(unpinned.placement, "new");

    state.fleet.stop_supervising(&host.id).await;
}

/// Criteria 4, 5 and 6: who decides the engine.
///
/// The resolution itself already worked — this is the branch the scope warns
/// nobody may invert — but it was unreachable, because a profile with no engine
/// could not be saved. Asserted together because the three answers are one
/// decision read three ways.
#[tokio::test]
async fn an_open_engine_is_the_leads_to_choose_and_a_pinned_one_is_not() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let open = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Reviewer",
            "does": "Reads the diff and argues with it",
            "placement": "here",
        }),
    )
    .await;
    let pinned = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Claude reviewer",
            "does": "Reads the diff on Claude Code, always",
            "placement": "here",
            "agent": "ClaudeCode",
        }),
    )
    .await;
    let _ = (open, pinned);

    // 4 — the engine the lead names.
    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "r1",
            "spawn",
            serde_json::json!({ "role": "Reviewer", "goal": "read it", "agent": "Codex" }),
        ),
    )
    .await
    .expect("a profile that pins no engine takes the lead's argument");
    assert_eq!(child_of(&state, &lead, "r1").await.agent, Agent::Codex);

    // 5 — nothing named, so the lead's own.
    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "r2",
            "spawn",
            serde_json::json!({ "role": "Reviewer", "goal": "read it" }),
        ),
    )
    .await
    .unwrap();
    assert_eq!(child_of(&state, &lead, "r2").await.agent, Agent::ClaudeCode);

    // 6 — pinned stays binding, whatever the lead passes.
    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "r3",
            "spawn",
            serde_json::json!({ "role": "Claude reviewer", "goal": "read it", "agent": "Codex" }),
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        child_of(&state, &lead, "r3").await.agent,
        Agent::ClaudeCode,
        "the pin is the point of pinning"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// Criteria 8 and 9: the feature's own motivating bug, one layer down.
///
/// A subscription and a set of run settings belong to one engine. A profile
/// that leaves the engine open and still holds either would hand Claude Code's
/// model to Codex, and a Claude Code subscription to `accounts::validate` —
/// which refuses it with "that account is not connected for this agent", an
/// error about a field the lead never set. Both come off.
#[tokio::test]
async fn an_open_engine_carries_neither_its_subscription_nor_its_run_settings() {
    let (state, _principal, host, ready, owner, launched) = watched_fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::Codex).await;

    // A Claude Code subscription the profile pins, and the owner's default for
    // Codex — which is what the child should end up on instead.
    for (id, kind, default) in [
        ("a_claude", "ClaudeCode", false),
        ("a_codex", "Codex", true),
    ] {
        sqlx::query(
            "INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,enabled,is_default,path)
             SELECT $1,u.id,m.org_id,$3,$1,'Subscription',$1,'connected',true,$4,
                    ('u.' || (SELECT slug FROM principals WHERE id=$2) || '.' || $1)::ltree
               FROM users u JOIN memberships m ON m.user_id = u.id WHERE u.id=$2",
        )
        .bind(id)
        .bind(&owner)
        .bind(kind)
        .bind(default)
        .execute(state.db.pool())
        .await
        .unwrap();
    }
    // Written by hand rather than through `a_subscription`, so the fixture
    // bookkeeping that helper does has to be done here too: a plan connected
    // before work starts is a plan the launch path would have ticked.
    ticked_everywhere(&state, &owner).await;

    let profile = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Reviewer",
            "does": "Reads the diff and argues with it",
            "placement": "here",
            "agent": null,
            "account": "a_claude",
            "settings": { "model": "opus[1m]" },
        }),
    )
    .await;
    // Saved as it would be by somebody who opened an engine on a profile that
    // already pinned both — the row the guard exists for.
    sqlx::query("UPDATE roles SET agent_account_id='a_claude', pref_model='opus[1m]' WHERE id=$1")
        .bind(&profile)
        .execute(state.db.pool())
        .await
        .unwrap();

    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "leak",
            "spawn",
            serde_json::json!({ "role": "Reviewer", "goal": "read it" }),
        ),
    )
    .await
    .expect("a Codex lead can delegate to a profile that pins no engine");

    let child = child_of(&state, &lead, "leak").await;
    assert_eq!(child.agent, Agent::Codex, "the lead's own engine");

    // 8 — a Claude Code model never reaches Codex's command line.
    let told = settings_told_to(&launched, &child.id);
    assert!(
        !told.contains("opus[1m]"),
        "the profile's model belongs to the engine it pinned: {told}"
    );

    // 9 — and the subscription resolves to the owner's default for the engine
    // the child actually runs, rather than failing validation.
    assert_eq!(
        account_of(&state, &child.id).await.as_deref(),
        Some("a_codex"),
        "the owner's default for the engine it got"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **`model: opus` imported from a `PROFILE.md` reaches the engine's command
/// line** (#426).
///
/// The import refused this, on the premise that an unofferable value *"silently
/// does nothing, since `Preferred::keeping_only` drops it at launch without a
/// word"*. There was nothing to prevent: a profile's `pref_*` never reaches
/// `keeping_only` — `fleet.rs` is its only caller, drawing the picker — so the
/// value travels, and this test is the whole path rather than any one link of
/// it, because every link was asserted correct while the chain was broken.
///
/// Four steps, in the order they happen:
///
/// 1. the file reads as `model: opus`, which the picker does not offer;
/// 2. the plan says it is appliable, with nothing blocked and nothing warned;
/// 3. the row an apply writes from it hands the worker
///    `FIRETOWER_AGENT_SETTINGS={"model":"opus"}`;
/// 4. and that is `--model opus` on the command line, `claude --help`'s own
///    documented alias — *"an alias for the latest model (e.g. 'fable',
///    'opus', or 'sonnet') or a model's full name"*.
///
/// Step 4 is `Agent::launch_headless`, the function that actually builds the
/// argv, rather than a string this test wrote: the premise that was false was
/// a claim about what happens at launch, so the launch is asked.
#[tokio::test]
async fn a_model_the_picker_does_not_offer_is_imported_and_reaches_the_launch() {
    let (state, principal, host, ready, owner, launched) = watched_fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;

    // 1 — what the file says, read by the codec rather than asserted about.
    const FILE: &str = "---\nname: Reviewer\ndoes: Reads the diff and argues with it\nengine: \
                        ClaudeCode\nplacement: here\nsettings:\n  model: opus\n---\n";
    let read = crate::roles::profile_md::read(
        std::path::Path::new("profiles/reviewer/PROFILE.md"),
        "reviewer",
        FILE,
    )
    .expect("a well-formed bundle");
    assert_eq!(read.profile.settings.model.as_deref(), Some("opus"));
    assert!(
        !ft_core::controls::offers(
            Agent::ClaudeCode,
            ft_core::controls::ControlKind::Model,
            "opus",
        ),
        "`opus` has to be outside the picker's list, or this proves nothing"
    );

    // 2 — and what the plan makes of it, through the endpoint the review
    // screen calls rather than the function underneath it.
    let Json(plan) = super::roles::plan_role_import(
        Acting(state.clone()),
        Extension(principal.clone()),
        Json(crate::roles::import::ProfileDrop {
            files: vec![crate::roles::import::DroppedFile {
                path: "reviewer/PROFILE.md".into(),
                text: FILE.into(),
            }],
            answers: Default::default(),
        }),
    )
    .await
    .expect("a drop the endpoint takes");
    assert!(plan.appliable, "{:#?}", plan.why_not);
    let entry = &plan.entries[0];
    assert!(
        matches!(entry.outcome, crate::roles::import::PlanOutcome::New(_)),
        "{:#?}",
        entry.outcome
    );
    assert!(entry.warnings.is_empty(), "{:#?}", entry.warnings);

    // 3 — the row an apply writes out of that reading, and the frame it
    // produces. `settings` comes off the codec rather than being retyped, so
    // the file's value is the one being followed.
    let profile = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": read.profile.name,
            "does": read.profile.does,
            "placement": "here",
            "agent": "ClaudeCode",
            "settings": read.profile.settings,
        }),
    )
    .await;
    let stored: Option<String> = sqlx::query_scalar("SELECT pref_model FROM roles WHERE id=$1")
        .bind(&profile)
        .fetch_one(state.db.pool())
        .await
        .unwrap();
    assert_eq!(
        stored.as_deref(),
        Some("opus"),
        "the row has to hold what the file said for the rest of this to mean anything"
    );

    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "imported",
            "spawn",
            serde_json::json!({ "role": "Reviewer", "goal": "read it" }),
        ),
    )
    .await
    .expect("a profile imported from a file can be delegated to");

    let child = child_of(&state, &lead, "imported").await;
    let told = settings_told_to(&launched, &child.id);
    assert_eq!(
        told, r#"{"model":"opus"}"#,
        "the worker was handed something other than what the file said"
    );

    // 4 — and what the engine is launched with, off the argv builder itself.
    let carried: ft_core::controls::Preferred = serde_json::from_str(&told).unwrap();
    let argv = Agent::ClaudeCode
        .launch_headless(
            child.id.as_str(),
            &ft_core::Asking::CannotAsk,
            ft_core::Start::Fresh,
            &carried,
            None,
            // A child, which is the one thing this says about naming: it is
            // not told to name a workspace it shares with its lead.
            false,
        )
        .expect("Claude Code is launched with an argv");
    let at = argv
        .iter()
        .position(|a| a == "--model")
        .expect("the model is asked for rather than inherited");
    assert_eq!(
        argv.get(at + 1).map(String::as_str),
        Some("opus"),
        "{argv:?}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// Criterion 10: an agent can author a profile that leaves fields open, and
/// the acknowledgement says so rather than describing it as `here`.
#[tokio::test]
async fn create_profile_may_leave_the_engine_and_the_placement_open() {
    let (state, _principal, host, _ready, owner) = fixture().await;
    let lead = lead_running(
        &state,
        &host,
        &owner,
        Agent::ClaudeCode,
        &saved_profile(
            &state,
            &owner,
            serde_json::json!({
                "name": "Ada, the lead",
                "does": "Breaks work up and hands it out",
                "placement": "here",
                "canDelegate": true,
            }),
        )
        .await,
    )
    .await;

    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "mk",
            "create_profile",
            serde_json::json!({
                "name": "QA",
                "does": "Runs it and tries to break it; after a hand-back",
            }),
        ),
    )
    .await
    .expect("a profile that settles neither is still a profile");
    assert!(
        said.contains("whichever engine its lead is running"),
        "{said}"
    );
    assert!(said.contains("wherever its lead puts it"), "{said}");
    assert!(
        !said.contains("sharing the lead's workspace"),
        "an open placement is not `here`: {said}"
    );

    let made = state.roles.by_name(&owner, "QA").await.unwrap().unwrap();
    assert_eq!(made.agent, None);
    assert_eq!(made.placement, "lead");

    state.fleet.stop_supervising(&host.id).await;
}

/// Criterion 11: `update_profile` can clear a pin.
///
/// Absent cannot mean "clear": absent is what every field a call does not
/// mention looks like, and `.or(existing)` keeps it. So an explicit `null`
/// does it, and nothing else does — a tool that silently kept the old value
/// would be reporting a change it did not make, which is the exact thing that
/// tool's own description was written to prevent.
#[tokio::test]
async fn update_profile_clears_a_pin_when_it_is_passed_null() {
    let (state, _principal, host, _ready, owner) = fixture().await;
    let lead = lead_running(
        &state,
        &host,
        &owner,
        Agent::ClaudeCode,
        &saved_profile(
            &state,
            &owner,
            serde_json::json!({
                "name": "Ada, the lead",
                "does": "Breaks work up and hands it out",
                "placement": "here",
                "canDelegate": true,
            }),
        )
        .await,
    )
    .await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "QA",
            "does": "Runs it and tries to break it",
            "placement": "new",
            "agent": "Codex",
            "machine": host.id.as_str(),
        }),
    )
    .await;

    // Naming nothing changes nothing, which is what keeps every other field.
    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "u1",
            "update_profile",
            serde_json::json!({ "name": "QA", "does": "Runs it and tries hard to break it" }),
        ),
    )
    .await
    .unwrap();
    let kept = state.roles.by_name(&owner, "QA").await.unwrap().unwrap();
    assert_eq!(kept.agent.as_deref(), Some("Codex"));
    assert_eq!(kept.machine.as_deref(), Some(host.id.as_str()));

    // And null clears, on both.
    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "u2",
            "update_profile",
            serde_json::json!({ "name": "QA", "agent": null, "machine": null }),
        ),
    )
    .await
    .expect("\"stop pinning QA to Codex\" is a thing somebody says");
    let open = state.roles.by_name(&owner, "QA").await.unwrap().unwrap();
    assert_eq!(open.agent, None);
    assert_eq!(open.machine, None);
    assert!(
        said.contains("no subscription"),
        "with the engine open there is none to point at: {said}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// Criterion 12: the open placement, which the earlier scope had no test for
/// at all.
#[tokio::test]
async fn an_open_placement_is_the_leads_to_choose() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Reviewer",
            "does": "Reads the diff and argues with it",
            "placement": "lead",
        }),
    )
    .await;
    let lead_workspace = state
        .db
        .session(&lead)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();

    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "p1",
            "spawn",
            serde_json::json!({ "role": "Reviewer", "goal": "read it", "placement": "new" }),
        ),
    )
    .await
    .unwrap();
    assert_ne!(
        child_of(&state, &lead, "p1").await.workspace_id,
        Some(lead_workspace.clone()),
        "the lead asked for a workspace of its own"
    );

    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "p2",
            "spawn",
            serde_json::json!({ "role": "Reviewer", "goal": "read it" }),
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        child_of(&state, &lead, "p2").await.workspace_id,
        Some(lead_workspace),
        "and nothing named means here, as it does for a profile with no role at all"
    );

    state.fleet.stop_supervising(&host.id).await;
}

// ── Where a child lands, and what it is told when nowhere will do ───────

/// A second machine, supervised and online, so a test can prove *which* of two
/// a child went to rather than that it went somewhere.
async fn another_machine(state: &AppState, owner: &str, name: &str) -> Host {
    let host = state
        .db
        .ensure_host(
            name,
            Compute::Server {
                host: name.into(),
                user: Some("editor".into()),
                port: None,
                key: ft_core::SshKey::Default,
                host_key: None,
            },
            owner,
        )
        .await
        .unwrap();
    state
        .fleet
        .supervise(
            host.id.clone(),
            Arc::new(Worker {
                ready: Arc::new(AtomicBool::new(true)),
                probe: None,
                launched: Default::default(),
                capacity: None,
                created: Default::default(),
                sees: Arc::new(std::sync::Mutex::new(vec![nothing_outstanding()])),
                destroyed: Default::default(),
                before_answering: Default::default(),
            }),
        )
        .await;
    state
        .db
        .mark_host_online(
            &host.id,
            "test",
            4,
            8192,
            &ft_core::DockerState::running("27.0.3"),
        )
        .await
        .unwrap();
    host
}

/// What a machine has told us it has, for a test that is about the choosing
/// rather than about the probing.
async fn says_it_has(state: &AppState, host: &Host, found: &[(Agent, bool)]) {
    let reported: Vec<ft_core::AgentPresence> = found
        .iter()
        .map(|(kind, installed)| ft_core::AgentPresence {
            kind: *kind,
            installed: *installed,
            version: installed.then(|| "1.0.0".to_string()),
            logged_in: Some(*installed),
            account: None,
        })
        .collect();
    state.db.record_presence(&host.id, &reported).await.unwrap();
}

/// What a machine says about its disk, by reconnecting it saying so.
///
/// Through the protocol rather than by writing into `Fleet.capacity`, because
/// the thing the floor rests on is that a reading cannot be stale while the
/// host is selectable — and that property belongs to the connection, not to
/// the map.
async fn says_its_disk(state: &AppState, host: &Host, total_mb: u64, used_mb: u64) {
    // **Wait for the old connection's death certificate before issuing a new
    // one.** A serve loop's last act, when it ends, is
    // `mark_host_unreachable` — `Fleet::connect`, after it has emptied the
    // waiting requests — and `stop_supervising` returns without waiting for
    // that teardown, because it happens in the supervisor's own task.
    //
    // So it raced the *new* connection's `mark_host_online`, and about one
    // run in six under load it landed afterwards. The row then read
    // `Unreachable` while the host was perfectly well connected, nothing was
    // ever going to put it back, and the fixture spent ten seconds waiting
    // for it. That is the CI failure in
    // `a_full_machine_is_passed_over_for_one_with_room`, and no length of
    // patience would have fixed it.
    //
    // Waiting for the row to leave `Online` orders the two writes rather
    // than hoping about them. Only when there was a connection to lose: a
    // host that was never up has no teardown coming.
    let had_one = state.fleet.is_connected(&host.id).await;
    state.fleet.stop_supervising(&host.id).await;
    if had_one {
        let mut buried = false;
        for _ in 0..500 {
            let online = state
                .db
                .host_by_id(&host.id)
                .await
                .ok()
                .flatten()
                .is_some_and(|h| h.state == ft_core::HostState::Online);
            if !online {
                buried = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(
            buried,
            "{}'s old connection never recorded itself as gone, so a new one would race it",
            host.name
        );
    }
    state
        .fleet
        .supervise(
            host.id.clone(),
            Arc::new(Worker {
                ready: Arc::new(AtomicBool::new(true)),
                probe: None,
                launched: Default::default(),
                capacity: Some(ft_core::Capacity {
                    disk_total_mb: total_mb,
                    disk_used_mb: used_mb,
                    ..Default::default()
                }),
                created: Default::default(),
                sees: Arc::new(std::sync::Mutex::new(vec![nothing_outstanding()])),
                destroyed: Default::default(),
                before_answering: Default::default(),
            }),
        )
        .await;
    // **Online is asserted, not waited for.** `Fleet::supervise` returns
    // only once the first attempt has been through `mark_host_online` and
    // registered its worker, so by here the row *is* online — and this used
    // to poll for it, which turned the one thing that could falsify it into
    // a ten-second silence. What could falsify it was a replaced supervisor
    // resurrecting itself and writing `record_diagnosis` over the top; that
    // is fixed in `Fleet::supervised`, and this is the assertion that says
    // so out loud. Four seconds was not enough under a full suite, ten was
    // not enough on CI, and a third raise would have been the same patch.
    assert!(
        state.fleet.is_connected(&host.id).await,
        "{} has no connection after `supervise` returned, so `supervise` found the slot \
         still taken and did nothing",
        host.name
    );
    let row = state
        .db
        .host_by_id(&host.id)
        .await
        .ok()
        .flatten()
        .expect("the host is still a row");
    assert_eq!(
        row.state,
        ft_core::HostState::Online,
        "{} did not come up online from a handshake that had already finished — \
         something wrote over `mark_host_online`",
        host.name
    );

    // **And then the reading, by value.** `is_some()` was satisfied by the
    // *previous* worker's number, so a test that set 59.5 GB used and read
    // back 1 GB would have been told the fixture was ready. The reporter
    // sleeps 120 ms before its first frame and ticks every 25, so this is a
    // wait on a frame that is certainly coming rather than on a race.
    let want = ft_core::Capacity {
        disk_total_mb: total_mb,
        disk_used_mb: used_mb,
        ..Default::default()
    };
    for _ in 0..250 {
        if state.fleet.capacity_of(&host.id).await == Some(want) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!(
        "{} never reported the disk it was given: wanted {total_mb} MB with {used_mb} used, \
         last saw {:?}",
        host.name,
        state.fleet.capacity_of(&host.id).await
    );
}

/// Start a bare workspace as somebody, the way every caller of the launch path
/// reaches the host filter.
async fn launch_on(
    state: &AppState,
    owner: &str,
    host: Option<&Host>,
) -> Result<ft_core::Session, ApiError> {
    let mut req = serde_json::json!({ "prompt": "look at the dependency updates" });
    if let Some(h) = host {
        req["hostId"] = serde_json::json!(h.id.as_str());
    }
    super::sessions::create_session_as(
        state.clone(),
        org_of(state).await,
        owner.to_string(),
        "admin".into(),
        serde_json::from_value(req).unwrap(),
        super::sessions::Launch::default(),
    )
    .await
}

/// **A machine asked for by name is refused by name.**
///
/// The same shape and the same place `drained` refuses in: the person asked
/// for that one, and silently moving their work to another is not a kindness.
#[tokio::test]
async fn a_named_machine_low_on_disk_is_refused_naming_it() {
    let (state, _, host, _, owner) = fixture().await;
    says_its_disk(&state, &host, 60_000, 58_000).await;

    let refused = launch_on(&state, &owner, Some(&host))
        .await
        .expect_err("2 GB is under the floor");

    assert!(matches!(refused.code, ErrorCode::NoCapacity));
    assert_eq!(refused.message, format!("{} was low on disk.", host.name));
    state.fleet.stop_supervising(&host.id).await;
}

/// **A machine smaller than the floor is refused for the reason it is
/// refused, which is not "low on disk".**
///
/// Kevin's numbers, exactly: a 9.6 GB disk with 1.8 GB free. The predicate is
/// right — 1.8 is under the floor — but no amount of clearing can lift a
/// 9.6 GB disk over a 10 GB floor, and told it was *low on disk* he went and
/// freed 12 GB on a different machine. The refusal has to say which of the
/// two conditions this is.
#[tokio::test]
async fn a_machine_smaller_than_the_floor_says_so_rather_than_low_on_disk() {
    let (state, _, host, _, owner) = fixture().await;
    says_its_disk(&state, &host, 9_853, 8_008).await;

    let refused = launch_on(&state, &owner, Some(&host))
        .await
        .expect_err("1.8 GB is under the floor");

    assert!(matches!(refused.code, ErrorCode::NoCapacity));
    assert!(
        refused.message.contains("9.6 GB of disk in total"),
        "it says how big the disk actually is: {}",
        refused.message
    );
    assert!(
        refused
            .message
            .contains("Clearing space cannot change that"),
        "and that clearing space is not the remedy: {}",
        refused.message
    );
    assert!(
        !refused.message.contains("low on disk"),
        "the misleading sentence is the one under test: {}",
        refused.message
    );
    state.fleet.stop_supervising(&host.id).await;
}

/// **Nobody named one, so the candidate list narrowed and emptied.**
///
/// It names no machine because there is no one machine to name — every
/// candidate was low. This is the fleet-wide sentence, and it is produced
/// only by the disk predicate.
#[tokio::test]
async fn every_candidate_low_on_disk_refuses_without_naming_a_machine() {
    let (state, _, host, _, owner) = fixture().await;
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    says_its_disk(&state, &host, 60_000, 59_000).await;

    let refused = launch_on(&state, &owner, None)
        .await
        .expect_err("the only machine is full");

    assert!(matches!(refused.code, ErrorCode::NoCapacity));
    assert_eq!(refused.message, "No machine had room on disk.");
    state.fleet.stop_supervising(&host.id).await;
}

/// **Criterion 49: the two refusals never borrow each other's sentence.**
///
/// A fleet whose disks are fine and whose machines cannot run the engine is a
/// different problem with a different answer. Sending somebody to look at a
/// disk that is fine is the specific failure this separation prevents, which
/// is why `roomy` is checked before the engine sentence and not folded into
/// the same list.
#[tokio::test]
async fn a_fleet_missing_an_engine_is_not_told_its_disks_are_full() {
    let (state, _, host, _, owner) = fixture().await;
    says_it_has(&state, &host, &[(Agent::ClaudeCode, false)]).await;
    says_its_disk(&state, &host, 60_000, 1_000).await;

    let refused = launch_on(&state, &owner, None)
        .await
        .expect_err("nothing can run the engine");

    assert!(
        !refused.message.contains("disk"),
        "the disk is fine and the message must not mention it: {}",
        refused.message
    );
    assert!(refused.message.contains("No machine can run"));
    state.fleet.stop_supervising(&host.id).await;
}

/// **A machine whose disk probe failed is not a machine with a full disk.**
///
/// `capacity.rs` answers `(0, 0)` when `df` or `docker system df` cannot be
/// read at all, so a failed probe is *reported* rather than absent — and read
/// literally it is a present reading of no free space. That refused every
/// launch on the machine, interactive work as much as scheduled, which is the
/// one direction this floor must never fail in.
#[tokio::test]
async fn a_machine_whose_disk_probe_failed_still_takes_work() {
    let (state, _, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    // What a worker sends when its probe failed: zeroes, not silence.
    says_its_disk(&state, &host, 0, 0).await;
    assert_eq!(
        state
            .fleet
            .capacity_of(&host.id)
            .await
            .map(|c| c.disk_total_mb),
        Some(0),
        "the reading is present and it is zero, which is the state under test"
    );

    launch_on(&state, &owner, None)
        .await
        .expect("a reading nobody could take is not a refusal");

    state.fleet.stop_supervising(&host.id).await;
}

/// And a machine that named itself is refused on a real reading rather than
/// on a failed one — the sentinel must not become a way to bypass the floor.
#[tokio::test]
async fn the_failed_probe_sentinel_does_not_disarm_a_real_low_reading() {
    let (state, _, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_its_disk(&state, &host, 60_000, 59_000).await;

    let refused = launch_on(&state, &owner, Some(&host))
        .await
        .expect_err("a real reading below the floor still refuses");
    assert!(matches!(refused.code, ErrorCode::NoCapacity));
    state.fleet.stop_supervising(&host.id).await;
}

/// **Fail open: unknown is unknown, not low.**
///
/// A machine that has never reported is still a candidate — the same answer
/// this function already gives about a machine that has never said which
/// engines it has. Refusing on silence would empty the fleet of a fresh
/// install, which is every install for its first second.
#[tokio::test]
async fn a_machine_that_has_not_said_what_its_disk_is_doing_still_takes_work() {
    let (state, _, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    assert!(
        state.fleet.capacity_of(&host.id).await.is_none(),
        "the fixture's worker reports nothing, which is the state under test"
    );

    launch_on(&state, &owner, None)
        .await
        .expect("silence is not a refusal");
}

/// **A fleet with one full machine and one with room routes around it.**
///
/// Strictly better than refusing, and free: the narrowing is the filter that
/// was already there. Only when every candidate is low does anybody see a
/// refusal.
#[tokio::test]
async fn a_full_machine_is_passed_over_for_one_with_room() {
    let (state, _, full, _, owner) = fixture().await;
    let spacious = another_machine(&state, &owner, "wren").await;
    says_it_has(&state, &full, &[(Agent::ClaudeCode, true)]).await;
    says_it_has(&state, &spacious, &[(Agent::ClaudeCode, true)]).await;
    says_its_disk(&state, &full, 60_000, 59_500).await;
    says_its_disk(&state, &spacious, 60_000, 1_000).await;

    let started = launch_on(&state, &owner, None)
        .await
        .expect("one machine has room");

    assert_eq!(started.host_id, spacious.id, "it took the one with room");
    state.fleet.stop_supervising(&full.id).await;
    state.fleet.stop_supervising(&spacious.id).await;
}

/// Criterion 21: the machine is picked for the engine, not taken in order.
///
/// Two machines, both up, and only the second has Codex. The first is the one
/// `hosts_for` returns first and the one every start used to take.
#[tokio::test]
async fn a_child_lands_on_a_machine_that_can_run_the_engine_it_was_given() {
    let (state, _principal, first, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &first, &ready, &owner, Agent::ClaudeCode).await;
    let second = another_machine(&state, &owner, "build-02").await;
    says_it_has(
        &state,
        &first,
        &[(Agent::ClaudeCode, true), (Agent::Codex, false)],
    )
    .await;
    says_it_has(&state, &second, &[(Agent::Codex, true)]).await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Load tester",
            "does": "Hammers a branch until something gives",
            "placement": "new",
        }),
    )
    .await;

    crate::delegate::handle(
        &state,
        &asks(
            &first,
            &lead,
            "fit",
            "spawn",
            serde_json::json!({ "role": "Load tester", "goal": "hammer it", "agent": "Codex" }),
        ),
    )
    .await
    .expect("one of the two machines has Codex");
    let child = child_of(&state, &lead, "fit").await;
    assert_eq!(child.agent, Agent::Codex);
    assert_eq!(
        child.host_id, second.id,
        "the machine that has it, not the first one in the list"
    );

    state.fleet.stop_supervising(&first.id).await;
    state.fleet.stop_supervising(&second.id).await;
}

/// Criterion 22: nowhere can run it, said now and said why.
///
/// The error **code** as well as the message: today's refusal is an
/// `InvalidRequest` from the readiness check after a machine has already been
/// chosen, so a test matching only on a substring would pass against the old
/// behaviour.
#[tokio::test]
async fn no_machine_that_can_run_the_engine_is_refused_with_no_capacity() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    state
        .db
        .mark_host_online(
            &host.id,
            "test",
            4,
            8192,
            &ft_core::DockerState::running("27.0.3"),
        )
        .await
        .unwrap();
    says_it_has(
        &state,
        &host,
        &[(Agent::ClaudeCode, true), (Agent::Codex, false)],
    )
    .await;

    let error = sessions::create_session(
        Acting(state.clone()),
        Extension(principal),
        Json(serde_json::from_value(serde_json::json!({ "name": "t", "agent": "Codex" })).unwrap()),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(error.code, ErrorCode::NoCapacity),
        "{:?}: {}",
        error.code,
        error.message
    );
    assert!(
        error.message.contains("No machine can run Codex"),
        "{}",
        error.message
    );
    assert!(
        error.message.contains("has Claude Code"),
        "and what the machines it has can run: {}",
        error.message
    );

    // The same answer a lead gets, through the tool rather than the route.
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Load tester",
            "does": "Hammers a branch until something gives",
            "placement": "new",
        }),
    )
    .await;
    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "nope",
            "spawn",
            serde_json::json!({ "role": "Load tester", "goal": "hammer it", "agent": "Codex" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(refused.contains("No machine can run Codex"), "{refused}");

    state.fleet.stop_supervising(&host.id).await;
}

/// Criterion 23: a machine named by hand is refused as named, not swapped.
///
/// The one thing engine-aware placement must not break — the comment at the
/// selection says so, and a silent swap is the whole class of bug this feature
/// is about.
#[tokio::test]
async fn a_drained_machine_named_by_hand_is_refused_rather_than_swapped() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let second = another_machine(&state, &owner, "build-02").await;
    says_it_has(&state, &second, &[(Agent::ClaudeCode, true)]).await;
    sqlx::query("UPDATE hosts SET drained=true WHERE id=$1")
        .bind(host.id.as_str())
        .execute(state.db.pool())
        .await
        .unwrap();

    let error = sessions::create_session(
        Acting(state.clone()),
        Extension(principal),
        Json(
            serde_json::from_value(
                serde_json::json!({ "name": "t", "agent": "ClaudeCode", "hostId": host.id }),
            )
            .unwrap(),
        ),
    )
    .await
    .unwrap_err();
    assert!(
        error.message.contains("draining"),
        "the machine that was named, not the one that would have worked: {}",
        error.message
    );

    state.fleet.stop_supervising(&host.id).await;
    state.fleet.stop_supervising(&second.id).await;
}

/// Criteria 24 and 25: the lead may name a machine, and a pin still wins.
#[tokio::test]
async fn a_lead_may_name_a_machine_unless_the_profile_pinned_one() {
    let (state, _principal, first, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &first, &ready, &owner, Agent::ClaudeCode).await;
    let second = another_machine(&state, &owner, "build-02").await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Load tester",
            "does": "Hammers a branch until something gives",
            "placement": "new",
        }),
    )
    .await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Pinned tester",
            "does": "Hammers a branch on one machine, always",
            "placement": "new",
            "machine": first.id.as_str(),
        }),
    )
    .await;

    // 24 — the profile pins none, so the lead's argument decides.
    crate::delegate::handle(
        &state,
        &asks(
            &first,
            &lead,
            "m1",
            "spawn",
            serde_json::json!({
                "role": "Load tester", "goal": "hammer it", "machine": second.id.as_str(),
            }),
        ),
    )
    .await
    .expect("a machine the owner may use");
    assert_eq!(child_of(&state, &lead, "m1").await.host_id, second.id);

    // 25 — the profile pins one, so the argument loses, as it does for the
    // engine. A pin is the point of pinning.
    crate::delegate::handle(
        &state,
        &asks(
            &first,
            &lead,
            "m2",
            "spawn",
            serde_json::json!({
                "role": "Pinned tester", "goal": "hammer it", "machine": second.id.as_str(),
            }),
        ),
    )
    .await
    .unwrap();
    assert_eq!(child_of(&state, &lead, "m2").await.host_id, first.id);

    state.fleet.stop_supervising(&first.id).await;
    state.fleet.stop_supervising(&second.id).await;
}

/// Criterion 26: a machine the owner may not use is named rather than reported
/// as no capacity.
///
/// The pre-check is here rather than in `create_session_as`, which keeps its
/// deliberately vague "No machine was available" — there, somebody may be
/// typing an id they were never given, and confirming it exists is the leak.
/// Here the caller is a session of the owner's own and there is no third
/// party.
#[tokio::test]
async fn a_machine_the_owner_may_not_use_is_named_in_the_refusal() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let ana = state
        .accounts
        .create_user(&org, "ana", "ana@example.test", "member")
        .await
        .unwrap()
        .0;
    let hers = state
        .db
        .ensure_host("anas-laptop", native(), ana.id.as_str())
        .await
        .unwrap();
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Load tester",
            "does": "Hammers a branch until something gives",
            "placement": "new",
        }),
    )
    .await;

    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "nothers",
            "spawn",
            serde_json::json!({
                "role": "Load tester", "goal": "hammer it", "machine": hers.id.as_str(),
            }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains(hers.id.as_str()),
        "the machine it named: {refused}"
    );
    assert!(
        refused.contains("Machines you can use"),
        "and the ones it may: {refused}"
    );
    assert!(
        !refused.contains("No machine was available"),
        "which is the message for somebody typing an id, not for a lead: {refused}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// Criterion 7: an engine name no engine has.
///
/// Discarded without a word until now — `agent: "Claude"` ran the child on the
/// lead's own engine and the lead reported a build that never happened. The
/// same silent discard the whole feature is about, one layer down, and the one
/// it would have survived.
#[tokio::test]
async fn an_engine_name_no_engine_has_is_refused_by_name() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Reviewer",
            "does": "Reads the diff and argues with it",
            "placement": "here",
        }),
    )
    .await;

    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "oops",
            "spawn",
            serde_json::json!({ "role": "Reviewer", "goal": "read it", "agent": "Claude" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("there is no engine called \"Claude\""),
        "{refused}"
    );
    assert!(
        refused.contains("ClaudeCode"),
        "and the ones it may use: {refused}"
    );
    assert!(
        state
            .db
            .child_by_req(&lead, "oops")
            .await
            .unwrap()
            .is_none(),
        "and no child was started on the lead's own engine instead"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// A subscription that belongs to another engine, named rather than refused as
/// "that account is not connected for this agent" — which is one string for
/// five causes and names neither the account nor the engine.
#[tokio::test]
async fn a_subscription_for_another_engine_is_refused_saying_which() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    sqlx::query(
        "INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,enabled,path)
         SELECT 'a_codex',u.id,m.org_id,'Codex','Codex team','Subscription','a_codex','connected',true,
                ('u.' || (SELECT slug FROM principals WHERE id=$1) || '.a_codex')::ltree
           FROM users u JOIN memberships m ON m.user_id = u.id WHERE u.id=$1",
    )
    .bind(&owner)
    .execute(state.db.pool())
    .await
    .unwrap();
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Reviewer",
            "does": "Reads the diff and argues with it",
            "placement": "here",
        }),
    )
    .await;

    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "wrongacct",
            "spawn",
            serde_json::json!({ "role": "Reviewer", "goal": "read it", "account": "a_codex" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("Codex"),
        "which engine it belongs to: {refused}"
    );
    assert!(
        refused.contains("Claude Code"),
        "and which engine this child runs: {refused}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

// ── What can run this, and where ────────────────────────────────────────

/// Criteria 28, 29 and 33: one join, with its age, offering only what could
/// actually be spent.
///
/// Three lists the lead has to correlate is where it pairs a machine with an
/// engine that is not installed on it — so the test is that each half names the
/// other, that nothing is reported without saying how old it is, and that a
/// subscription it could not spend is not on the list at all.
#[tokio::test]
async fn list_compute_answers_machines_engines_and_subscriptions_together() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let second = another_machine(&state, &owner, "build-02").await;
    says_it_has(
        &state,
        &host,
        &[(Agent::ClaudeCode, true), (Agent::Codex, false)],
    )
    .await;
    says_it_has(&state, &second, &[(Agent::Codex, true)]).await;

    // Three subscriptions, of which exactly one can be spent: a connected one
    // with a portable credential, a disconnected one, and one whose credential
    // never left the machine it was made on.
    for (id, kind, state_text) in [
        ("a_good", "ClaudeCode", "connected"),
        ("a_pending", "ClaudeCode", "pending"),
        ("a_local", "ClaudeCode", "connected"),
    ] {
        sqlx::query(
            "INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,enabled,is_default,path)
             SELECT $1,u.id,m.org_id,$3,$1,'Subscription',$1,$4,true,($1='a_good'),
                    ('u.' || (SELECT slug FROM principals WHERE id=$2) || '.' || $1)::ltree
               FROM users u JOIN memberships m ON m.user_id = u.id WHERE u.id=$2",
        )
        .bind(id)
        .bind(&owner)
        .bind(kind)
        .bind(state_text)
        .execute(state.db.pool())
        .await
        .unwrap();
    }
    // Only two of them have anything in the vault; `a_local` is the one whose
    // credential is on a machine and cannot travel.
    for id in ["a_good", "a_pending"] {
        state
            .vault
            .put(
                crate::vault::Key::of(&org_of(&state).await, crate::vault::AGENT, id, &owner),
                "token",
                "test",
            )
            .await
            .unwrap();
    }
    /* Eleven and a half minutes, not eleven — and the half is the whole
    point. `how_long_ago` floors `seconds / 60` on *this process's* clock
    while `observed_at` is written by `now()` on *Postgres'*, so a reading
    placed exactly on a minute boundary reports 10 or 11 depending on which
    of the two is a fraction ahead at the moment the test runs. That made
    this assertion fail about one run in a hundred under load.

    The flake is in the fixture, so that is what moves: placing the reading
    in the middle of its minute leaves thirty seconds of slack in either
    direction and keeps the assertion exact. The rounding itself is not
    touched — a cause inferred from one failure's output is not grounds for
    changing what every reader of this tool is told. */
    sqlx::query(
        "INSERT INTO agent_account_limits(account_id,org_id,scope,status,used_percent,observed_at)
         SELECT a.id,a.org_id,'five_hour','allowed',24,now() - interval '11 minutes 30 seconds'
           FROM agent_accounts a WHERE a.id='a_good'",
    )
    .execute(state.db.pool())
    .await
    .unwrap();

    let said = crate::delegate::handle(
        &state,
        &asks(&host, &lead, "lc", "list_compute", serde_json::json!({})),
    )
    .await
    .expect("a lead may ask what it can run");

    // The join: a machine with an id to pass back and enough to choose by, and
    // each engine against the machines it is actually ready on.
    assert!(
        said.contains(host.id.as_str()),
        "an id it can pass back: {said}"
    );
    assert!(said.contains("build-02"), "{said}");
    assert!(said.contains("4 cores"), "enough to choose by: {said}");
    assert!(
        said.contains("Codex") && said.contains("ready on build-02"),
        "the engine against the machine that has it: {said}"
    );

    // 29 — observed, not authoritative, and said so.
    assert!(
        said.contains("last thing each machine reported"),
        "the tool's own words: {said}"
    );
    assert!(said.contains("5h 24% used"), "{said}");
    assert!(
        said.contains("11 minutes ago"),
        "a percentage without its age buys worse decisions than none: {said}"
    );

    // 33 — only what it could spend. The other two would be refused by
    // `validate`, so offering them offers a choice that was never there.
    assert!(said.contains("a_good"), "{said}");
    assert!(!said.contains("a_pending"), "not connected: {said}");
    assert!(
        !said.contains("a_local"),
        "host-local, so it cannot travel to the machine the child gets: {said}"
    );
    assert!(said.contains("your default"), "{said}");

    // 31 — the anti-trigger travels with the answer, not only in the schema.
    assert!(
        said.contains("Firetower picks are the right answers"),
        "{said}"
    );

    state.fleet.stop_supervising(&host.id).await;
    state.fleet.stop_supervising(&second.id).await;
}

/// Criterion 33, the half a `Level::Viewer` listing would get wrong.
///
/// A colleague's subscription that this person can *see* and may not *spend* —
/// which is what `GET /api/v1/agent-accounts` lists, and the obvious thing to
/// have reached for.
#[tokio::test]
async fn list_compute_leaves_out_a_subscription_this_person_may_only_see() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let ana = state
        .accounts
        .create_user(&org, "ana", "ana@example.test", "member")
        .await
        .unwrap()
        .0;
    // Filed in ana's own space, so the admin can neither see nor spend it —
    // the simplest shape of "not yours", and the one a Viewer listing of a
    // shared directory would get wrong in the other direction.
    sqlx::query(
        "INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,enabled,path)
         SELECT 'a_anas',u.id,m.org_id,'ClaudeCode','anas plan','Subscription','a_anas','connected',true,
                ('u.' || (SELECT slug FROM principals WHERE id=$1) || '.a_anas')::ltree
           FROM users u JOIN memberships m ON m.user_id = u.id WHERE u.id=$1",
    )
    .bind(ana.id.as_str())
    .execute(state.db.pool())
    .await
    .unwrap();
    state
        .vault
        .put(
            crate::vault::Key::of(
                &org_of(&state).await,
                crate::vault::AGENT,
                "a_anas",
                ana.id.as_str(),
            ),
            "token",
            "test",
        )
        .await
        .unwrap();

    let said = crate::delegate::handle(
        &state,
        &asks(&host, &lead, "lc2", "list_compute", serde_json::json!({})),
    )
    .await
    .unwrap();
    assert!(!said.contains("a_anas"), "{said}");
    assert!(!said.contains("anas plan"), "{said}");

    state.fleet.stop_supervising(&host.id).await;
}

/// Criterion 30: where the placement settles the machine, the answer is about
/// that machine.
#[tokio::test]
async fn list_compute_is_scoped_when_the_placement_settles_the_machine() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let second = another_machine(&state, &owner, "build-02").await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Reviewer",
            "does": "Reads the diff and argues with it",
            "placement": "here",
        }),
    )
    .await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Pinned tester",
            "does": "Hammers a branch on one machine, always",
            "placement": "new",
            "machine": second.id.as_str(),
        }),
    )
    .await;

    // Nothing said: the fleet, because nothing has settled anything.
    let whole = crate::delegate::handle(
        &state,
        &asks(&host, &lead, "s0", "list_compute", serde_json::json!({})),
    )
    .await
    .unwrap();
    assert!(whole.contains("Machines you can use — 2"), "{whole}");

    // `here`: a child in the lead's own workspace runs on the lead's own
    // machine, whatever anybody names.
    let here = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "s1",
            "list_compute",
            serde_json::json!({ "role": "Reviewer" }),
        ),
    )
    .await
    .unwrap();
    assert!(here.contains("Machines you can use — 1"), "{here}");
    assert!(here.contains("the placement settles it"), "{here}");
    assert!(!here.contains("build-02"), "{here}");

    // `new` with a machine pinned: that machine, and not the one the lead is on.
    let pinned = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "s2",
            "list_compute",
            serde_json::json!({ "role": "Pinned tester" }),
        ),
    )
    .await
    .unwrap();
    assert!(pinned.contains("Machines you can use — 1"), "{pinned}");
    assert!(pinned.contains("build-02"), "{pinned}");

    state.fleet.stop_supervising(&host.id).await;
    state.fleet.stop_supervising(&second.id).await;
}

/// Criterion 32: a team list marks which profiles leave a field open.
///
/// So a Manager can tell before it is refused which of its team will take an
/// `agent` argument and which will ignore it.
#[tokio::test]
async fn a_team_list_says_which_profiles_leave_a_field_open() {
    let (state, _principal, host, _ready, owner) = fixture().await;
    let manager = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Ada, the lead",
            "does": "Breaks work up and hands it out",
            "placement": "here",
            "agent": "ClaudeCode",
            "canDelegate": true,
        }),
    )
    .await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Reviewer",
            "does": "Reads the diff and argues with it",
            "placement": "lead",
        }),
    )
    .await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Committed",
            "does": "Runs on one engine in one place, always",
            "placement": "here",
            "agent": "Codex",
        }),
    )
    .await;
    let profile = state
        .roles
        .one(&owner, &manager, crate::access::Level::Viewer)
        .await
        .unwrap()
        .unwrap();

    // The persona's own list, which is what a Manager reads before it spawns.
    let persona = super::sessions::persona_for(&state, &owner, &profile, None)
        .await
        .unwrap();
    assert!(
        persona.contains("**Reviewer** — Reads the diff and argues with it — you choose its engine and placement"),
        "{persona}"
    );
    assert!(
        persona.contains("**Committed** — Runs on one engine in one place, always\n"),
        "a committed profile spends no words on it: {persona}"
    );

    // And the tool's list, which is the same fact asked for directly.
    let lead = lead_running(&state, &host, &owner, Agent::ClaudeCode, &manager).await;
    let listed = crate::delegate::handle(
        &state,
        &asks(&host, &lead, "lp", "list_profiles", serde_json::json!({})),
    )
    .await
    .unwrap();
    assert!(
        listed.contains("you choose its engine and placement"),
        "{listed}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

// ─── A lead re-routing a child that ran out ──────────────────────────────────

/// A subscription of this owner's, connected and with a credential the vault
/// actually holds — which `switch_for` checks and `spawn`'s path does not.
async fn a_subscription(state: &AppState, owner: &str, id: &str, kind: Agent) -> String {
    sqlx::query(
        "INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,enabled,path)
         SELECT $1,u.id,m.org_id,$3,$1,'Subscription',$1,'connected',true,
                ('u.' || (SELECT slug FROM principals WHERE id=$2) || '.' || $1)::ltree
           FROM users u JOIN memberships m ON m.user_id = u.id WHERE u.id=$2",
    )
    .bind(id)
    .bind(owner)
    .bind(format!("{kind:?}"))
    .execute(state.db.pool())
    .await
    .unwrap();
    state
        .vault
        .put(
            crate::vault::Key::of(&org_of(state).await, crate::vault::AGENT, id, owner),
            "{\"token\":\"t\"}",
            "fixture",
        )
        .await
        .unwrap();
    ticked_everywhere(state, owner).await;
    id.to_string()
}

/// Every plan this person has, ticked into every workspace they own.
///
/// **Fixture bookkeeping, and it is here because the fixtures run backwards
/// from production.** A person connects a subscription and *then* starts work,
/// so `create_session_as` seeds the new workspace with what was spendable at
/// that moment. These tests make the lead first and the accounts after, which
/// would leave every workspace with an empty selection — and since the
/// boundary is now enforced on every execution path, an empty selection means
/// nothing can start. That is correct behaviour against an unrepresentative
/// fixture.
///
/// So this puts the fixture back into the state the launch path would have
/// produced. A test that cares about the boundary calls `ticked` afterwards
/// and says exactly what is in force.
async fn ticked_everywhere(state: &AppState, owner: &str) {
    sqlx::query(
        "INSERT INTO workspace_limit_policies (workspace_id, org_id, mode, selection) \
         SELECT w.id, w.org_id, 'smart', \
                (SELECT coalesce(jsonb_agg(a.id), '[]'::jsonb) FROM agent_accounts a \
                  WHERE a.user_id=$1 AND a.org_id=w.org_id) \
           FROM workspaces w WHERE w.created_by=$1 \
         ON CONFLICT (workspace_id) DO UPDATE SET selection=excluded.selection",
    )
    .bind(owner)
    .execute(state.db.pool())
    .await
    .unwrap();
}

/// A child of `lead`, started as a profile by name, sitting where a spent one
/// sits.
///
/// Spawned rather than inserted: `children_of` joins through `workspaces`, so
/// a row written by hand is not a child as far as the lead is concerned — and
/// the scoping this feature leans on is exactly that join.
async fn a_child_that_ran_out(
    state: &AppState,
    host: &Host,
    lead: &ft_core::SessionId,
    req: &str,
    profile: &str,
) -> ft_core::Session {
    crate::delegate::handle(
        state,
        &asks(
            host,
            lead,
            req,
            "spawn",
            serde_json::json!({ "role": profile, "goal": "write the change" }),
        ),
    )
    .await
    .expect("the child starts");
    let child = child_of(state, lead, req).await;
    // **`Limited`, which is what "ran out" means now.** It was `HandedBack`,
    // because before this release a session stopped by a refusal landed in
    // exactly the same state as one that finished its turn — and a lead's
    // switch tool is now restricted to a child that has genuinely run out, so
    // the helper has to put it in the state its name claims.
    state
        .fleet
        .set_status(&child.id, ft_core::SessionStatus::Limited, None)
        .await;
    child
}

/// The plans a session's workspace may use, set directly.
///
/// Writes the policy rather than going through the endpoint, because what
/// these tests are about is what the switch does with it — and the endpoint
/// has its own tests.
async fn ticked(state: &AppState, session: &ft_core::SessionId, plans: &[&str]) {
    let workspace = state
        .db
        .session(session)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .expect("a run always belongs to a workspace");
    sqlx::query(
        "INSERT INTO workspace_limit_policies (workspace_id, org_id, mode, selection) \
         SELECT w.id, w.org_id, 'smart', $2 FROM workspaces w WHERE w.id=$1 \
         ON CONFLICT (workspace_id) DO UPDATE SET selection=excluded.selection, \
            mode=excluded.mode, updated_at=now()",
    )
    .bind(workspace.as_str())
    .bind(serde_json::json!(plans))
    .execute(state.db.pool())
    .await
    .unwrap();
}

/// **Nothing outside the selection is reached for, and a lead is no
/// exception.**
///
/// The party most likely to try is the one with a tool for it. The grant used
/// to be the child's profile — a field defaulting to "wait" — and it
/// is the workspace's selection now, so this is the same guard asked of the
/// setting that replaced it: a plan nobody ticked is not the lead's to move
/// anybody onto.
#[tokio::test]
async fn a_plan_outside_the_selection_is_not_the_leads_to_move_a_child_onto() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let account = a_subscription(&state, &owner, "a_other", Agent::ClaudeCode).await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Engineer",
            "does": "Writes the change and the tests",
            "placement": "here",
            "agent": "ClaudeCode",
        }),
    )
    .await;
    let child = a_child_that_ran_out(&state, &host, &lead, "sp1", "Engineer").await;
    // Everything else ticked, so what is being tested is the boundary and not
    // an empty list.
    let other = a_subscription(&state, &owner, "a_third", Agent::ClaudeCode).await;
    ticked(&state, &lead, &[other.as_str()]).await;

    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "sw1",
            "children",
            serde_json::json!({ "action": "switch", "id": child.id.as_str(), "account": account }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("not one of the plans this workspace may use"),
        "it says what the selection decided: {refused}"
    );
    assert!(
        refused.contains(child.name.as_str()),
        "and which child it is about: {refused}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **The tick is what authorises crossing engines, and only the tick.**
///
/// This is the gate that keeps `accept_permission_change` honest. The flag is
/// an acknowledgement that the destination engine brings its own default
/// permissions, given by a person in advance; a lead cannot give one. It used
/// to be the third rung of a per-profile ladder and it is a Codex plan in the
/// workspace's selection now, which is exactly what the selection sheet says
/// ticking means. Untciked, the move is refused rather than quietly accepted
/// with the flag set.
#[tokio::test]
async fn an_account_on_another_engine_is_refused_unless_it_is_in_the_selection() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let codex = a_subscription(&state, &owner, "a_codex", Agent::Codex).await;
    let claude = a_subscription(&state, &owner, "a_claude", Agent::ClaudeCode).await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Engineer",
            "does": "Writes the change and the tests",
            "placement": "here",
            "agent": "ClaudeCode",
        }),
    )
    .await;
    let child = a_child_that_ran_out(&state, &host, &lead, "sp2", "Engineer").await;
    // A selection that does not span providers. The Codex plan exists and is
    // connected; what it is not is authorised.
    ticked(&state, &lead, &[claude.as_str()]).await;

    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "sw2",
            "children",
            serde_json::json!({ "action": "switch", "id": child.id.as_str(), "account": codex }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("not one of the plans this workspace may use"),
        "an unticked plan is refused whatever engine it is on: {refused}"
    );

    // Ticked, and the selection question is answered. Whatever the switch
    // itself then makes of the engine change is another test's.
    ticked(&state, &lead, &[claude.as_str(), codex.as_str()]).await;
    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "sw2b",
            "children",
            serde_json::json!({ "action": "switch", "id": child.id.as_str(), "account": codex }),
        ),
    )
    .await;
    let told = match &said {
        Ok(ok) => ok.clone(),
        Err(e) => e.to_string(),
    };
    assert!(
        !told.contains("not one of the plans this workspace may use"),
        "a ticked plan is not refused by the selection: {told}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A child started as no profile is still movable**, which is the change.
///
/// It used to be refused outright: the grant was the child's profile, and an
/// ad-hoc child had none to grant with. The grant is the workspace's now, and
/// an ad-hoc child is in a workspace like any other — so what decides is
/// whether the plan is ticked, and nothing about how the child was started.
#[tokio::test]
async fn a_child_started_as_no_profile_is_moved_on_the_workspaces_say_so() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let account = a_subscription(&state, &owner, "a_other", Agent::ClaudeCode).await;
    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "sp3",
            "spawn",
            serde_json::json!({ "goal": "a one-off nobody wrote a profile for" }),
        ),
    )
    .await
    .expect("an ad-hoc child starts");
    let child = child_of(&state, &lead, "sp3").await;
    // Spawned by hand rather than through `a_child_that_ran_out`, so the
    // state that makes it movable has to be set here: a lead's switch tool is
    // for a child whose plan has been refused.
    state
        .fleet
        .set_status(&child.id, ft_core::SessionStatus::Limited, None)
        .await;

    // Unticked first, so the refusal that remains is the only one there is.
    // `a_subscription` ticks every plan into every workspace this person owns,
    // which is the state a launch produces; this test is about what happens
    // when they have deliberately not ticked one.
    ticked(&state, &lead, &[]).await;
    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "sw3",
            "children",
            serde_json::json!({ "action": "switch", "id": child.id.as_str(), "account": account }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("not one of the plans this workspace may use"),
        "the selection is what refuses it, not the missing profile: {refused}"
    );

    ticked(&state, &lead, &[account.as_str()]).await;
    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "sw3b",
            "children",
            serde_json::json!({ "action": "switch", "id": child.id.as_str(), "account": account }),
        ),
    )
    .await;
    let told = match &said {
        Ok(ok) => ok.clone(),
        Err(e) => e.to_string(),
    };
    assert!(
        !told.contains("not one of the plans this workspace may use")
            && !told.contains("not started as a profile"),
        "having no profile is no longer a reason to refuse: {told}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// Somebody else's child is not reachable by id, which is the same rule
/// `steer` and `stop` already keep — reused rather than written again.
#[tokio::test]
async fn a_session_that_is_not_this_leads_child_cannot_be_switched() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let account = a_subscription(&state, &owner, "a_other", Agent::ClaudeCode).await;
    // A session that exists and is not this lead's child — its own, which is
    // the nearest thing to hand and the one id a lead certainly knows.
    let stranger = lead.clone();

    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "sw4",
            "children",
            serde_json::json!({ "action": "switch", "id": stranger.as_str(), "account": account }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("is not a child of this session"),
        "{refused}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// A cross-engine continuation keeps the lineage of what it continues.
///
/// Both directions, because the bug was the asymmetry. `continue_with_account`
/// starts a new session when the engine changes — one engine cannot resume
/// another's conversation — and it passed no lineage at all. That was right
/// for every caller it had, a person switching a session of their own, and
/// silently wrong for the one this feature adds: a lead moving a spent child
/// across engines would have ended the delegation, losing the child from
/// `children_of` and never being told when it handed back.
///
/// The second half is the guard on the person-facing switcher, which must go
/// on producing a root from a root.
#[tokio::test]
async fn a_cross_engine_continuation_stays_the_child_it_was() {
    let (state, _principal, host, ready, owner) = fixture().await;
    says_it_has(
        &state,
        &host,
        &[(Agent::ClaudeCode, true), (Agent::Codex, true)],
    )
    .await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let codex = a_subscription(&state, &owner, "a_codex", Agent::Codex).await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Engineer",
            "does": "Writes the change and the tests",
            "placement": "new",
            "agent": "ClaudeCode",
        }),
    )
    .await;
    let child = a_child_that_ran_out(&state, &host, &lead, "spx", "Engineer").await;
    // A selection that spans providers is what authorises a hand-off across
    // engines, and `a_subscription` has put every plan this person has into
    // every workspace they own — which is the state the launch path produces
    // for somebody who connected both before starting work.

    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "swx",
            "children",
            serde_json::json!({ "action": "switch", "id": child.id.as_str(), "account": codex }),
        ),
    )
    .await
    .expect("a Codex plan in the selection is what allows it");

    // A session of its own, because the engine changed — and still this
    // lead's child, which is the whole point.
    let now: Vec<_> = state.db.children_of(&lead).await.unwrap();
    let carried = now
        .iter()
        .find(|c| c.id != child.id)
        .expect("the continuation is a child of the same lead");
    assert_eq!(carried.parent_id.as_ref(), Some(&lead));
    assert_eq!(carried.agent, Agent::Codex);
    assert!(
        said.contains(carried.id.as_str()),
        "and the lead is given the id it has to steer from now on: {said}"
    );

    // The other direction: a root switched across engines is still a root.
    let alone = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "spy",
            "spawn",
            serde_json::json!({ "goal": "something else", "placement": "new" }),
        ),
    )
    .await;
    assert!(alone.is_ok(), "{alone:?}");
    let plain = child_of(&state, &lead, "spy").await;
    // Detach it, so what is continued is a root like a person's own session.
    sqlx::query("UPDATE sessions SET parent_id=NULL WHERE id=$1")
        .bind(plain.id.as_str())
        .execute(state.db.pool())
        .await
        .unwrap();
    /* And give that workspace a boundary of its own, which is what being a
    root means. A child's workspace deliberately has none — it resolves its
    lead's — so a session promoted to a root this way has nothing governing
    it until somebody ticks a plan there. Fail-closed, and recoverable from
    the workspace's own setting; here it is fixture bookkeeping for a
    promotion no product path performs. */
    ticked_everywhere(&state, &owner).await;
    let detached = state.db.session(&plain.id).await.unwrap().unwrap();
    let next = crate::api::sessions::continue_with_account(
        &state,
        &org_of(&state).await,
        &owner,
        &detached,
        &codex,
        Agent::Codex,
        // A person, present and choosing. They inherit what they were working
        // with; an automatic continuation does not.
        false,
    )
    .await
    .expect("a person switching their own session across engines");
    assert_ne!(next, plain.id, "a different engine gets its own session");
    assert_eq!(
        state.db.session(&next).await.unwrap().unwrap().parent_id,
        None,
        "a root continues as a root"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A spawned child carries the profile it was started as.**
///
/// Asserted on its own, because nothing read `Session::profile_id` on a child
/// until this feature and so nothing noticed it was never written. It is what
/// the interface names a child by and what an agent reading a team sees, and
/// a null here is invisible until somebody looks for it.
///
/// Both placements, because they build two different `NewSession` bodies and
/// only one of them was ever going to be the one somebody checked.
#[tokio::test]
async fn a_spawned_child_carries_the_profile_it_was_started_as() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let engineer = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Engineer",
            "does": "Writes the change and the tests",
            "placement": "here",
            "agent": "ClaudeCode",
        }),
    )
    .await;
    let own = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Prospector",
            "does": "Goes off and looks at something",
            "placement": "new",
            "agent": "ClaudeCode",
        }),
    )
    .await;

    for (req, name, expected) in [("c1", "Engineer", &engineer), ("c2", "Prospector", &own)] {
        crate::delegate::handle(
            &state,
            &asks(
                &host,
                &lead,
                req,
                "spawn",
                serde_json::json!({ "role": name, "goal": "do the thing" }),
            ),
        )
        .await
        .expect("the child starts");
        let child = child_of(&state, &lead, req).await;
        assert_eq!(
            child.profile_id.as_deref(),
            Some(expected.as_str()),
            "{name} should carry its profile"
        );
    }

    // And the profile is reachable through it, which is the reason the id
    // matters at all.
    let child = child_of(&state, &lead, "c1").await;
    state
        .roles
        .one(
            &owner,
            child.profile_id.as_deref().unwrap(),
            crate::access::Level::Viewer,
        )
        .await
        .unwrap()
        .expect("the profile a child names is one its owner can read");

    // An ad-hoc child names no profile and carries none, which is a real
    // answer rather than a gap — there was nothing to grant it with.
    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "c3",
            "spawn",
            serde_json::json!({ "goal": "a one-off" }),
        ),
    )
    .await
    .expect("an ad-hoc child starts");
    assert_eq!(child_of(&state, &lead, "c3").await.profile_id, None);

    state.fleet.stop_supervising(&host.id).await;
}

/// **A child resolves its lead's workspace policy, and it is not copied onto
/// it.**
///
/// The acceptance criterion the whole collapse rests on. The two per-profile
/// fields that used to decide this could be set to contradict each other and
/// nothing resolved it; one row on the workspace cannot. So this asserts the
/// two halves that make it true: the child reads the same answer as its lead,
/// and editing the lead's workspace moves the child's answer with it, because
/// there is nothing of its own to go stale.
#[tokio::test]
async fn a_child_reads_its_leads_workspace_policy_rather_than_a_copy() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let first = a_subscription(&state, &owner, "a_first", Agent::ClaudeCode).await;
    let second = a_subscription(&state, &owner, "a_second", Agent::ClaudeCode).await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Prospector",
            "does": "Goes off and looks at something",
            "placement": "here",
            "agent": "ClaudeCode",
        }),
    )
    .await;
    let child = a_child_that_ran_out(&state, &host, &lead, "pol1", "Prospector").await;
    ticked(&state, &lead, &[first.as_str()]).await;

    assert_eq!(
        state
            .limits
            .of_session(child.id.as_str())
            .await
            .unwrap()
            .selection,
        vec![first.clone()],
        "the child answers with its lead's selection"
    );

    // Edited once, in the one place it lives.
    ticked(&state, &lead, &[first.as_str(), second.as_str()]).await;
    assert_eq!(
        state
            .limits
            .of_session(child.id.as_str())
            .await
            .unwrap()
            .selection,
        vec![first.clone(), second.clone()],
        "and the edit reaches it without anything being pushed down"
    );

    // And there is nowhere for a copy to be: no per-session column, anywhere.
    let per_session: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
          WHERE table_schema = current_schema() AND table_name = 'sessions' \
            AND column_name LIKE '%limit%'",
    )
    .fetch_one(state.db.pool())
    .await
    .unwrap();
    assert_eq!(
        per_session, 0,
        "a session carries no limit policy of its own"
    );

    state.fleet.stop_supervising(&host.id).await;
}

// ─── A lead removing its own children ───────────────────────────────────────

/// `children` with `action: remove`, as the lead's agent sends it. Each call
/// gets its own `req`, because a repeated `req` is answered from the first.
async fn removes(
    state: &AppState,
    host: &Host,
    lead: &ft_core::SessionId,
    req: &str,
    id: &ft_core::SessionId,
) -> anyhow::Result<String> {
    crate::delegate::handle(
        state,
        &asks(
            host,
            lead,
            req,
            "children",
            serde_json::json!({ "action": "remove", "id": id.as_str() }),
        ),
    )
    .await
}

/// What the lead's `list` says.
async fn listed(state: &AppState, host: &Host, lead: &ft_core::SessionId, req: &str) -> String {
    crate::delegate::handle(
        state,
        &asks(
            host,
            lead,
            req,
            "children",
            serde_json::json!({ "action": "list" }),
        ),
    )
    .await
    .unwrap()
}

/// A child of `lead`, spawned ad hoc into `placement`, finished and resting.
///
/// Named after its `req`: a workspace's path ends in the first eight characters
/// of its id, which are the ULID's clock, so two same-named workspaces cut in
/// the same second collide on `workspaces_path_unique`.
async fn a_finished_child(
    state: &AppState,
    host: &Host,
    lead: &ft_core::SessionId,
    req: &str,
    placement: &str,
) -> ft_core::Session {
    crate::delegate::handle(
        state,
        &asks(
            host,
            lead,
            req,
            "spawn",
            serde_json::json!({ "goal": "write the change", "placement": placement, "name": req }),
        ),
    )
    .await
    .expect("the child starts");
    let child = child_of(state, lead, req).await;
    state
        .fleet
        .set_status(&child.id, ft_core::SessionStatus::HandedBack, None)
        .await;
    child
}

/// A child with a workspace of its own is removed the way *End workspace*
/// removes one: the worker is told to tear the child down, and once it has,
/// the place and its row go. The lead is never told anything.
#[tokio::test]
async fn a_lead_removes_a_child_with_a_workspace_of_its_own_and_the_workspace_goes() {
    let (state, _principal, host, ready, owner, _created, frames) = frames_fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let child = a_finished_child(&state, &host, &lead, "rm-new", "new").await;
    let its_place = child.workspace_id.clone().expect("a child's workspace");
    assert_eq!(its_place.as_str(), child.id.as_str(), "it cut its own");
    assert_ne!(
        Some(&its_place),
        state
            .db
            .session(&lead)
            .await
            .unwrap()
            .unwrap()
            .workspace_id
            .as_ref(),
        "and it is not the lead's"
    );

    let said = removes(&state, &host, &lead, "rm-new-1", &child.id)
        .await
        .expect("a lead removes its own child");
    assert!(said.contains("and its workspace"), "{said}");

    // Everything the worker was told to tear down, waited for past the first:
    // the child, and nothing of the lead's.
    let told = told_to_tear_down(&frames.destroyed, 2).await;
    assert_eq!(told, vec![child.id.clone()], "only the child is torn down");

    // The worker's report, and then the sweep that collects a finished place.
    state
        .fleet
        .set_status(&child.id, ft_core::SessionStatus::Ended, None)
        .await;
    assert_eq!(
        crate::reclaim::sweep(&state).await.unwrap(),
        1,
        "the child's workspace is over, so it goes"
    );
    assert!(
        state.db.session(&child.id).await.unwrap().is_none(),
        "the child and its workspace are gone"
    );
    let lead_now = state.db.session(&lead).await.unwrap().expect("the lead");
    assert_ne!(lead_now.status, ft_core::SessionStatus::Ended);

    let list = listed(&state, &host, &lead, "rm-new-ls").await;
    assert!(!list.contains(child.id.as_str()), "list drops it: {list}");

    state.fleet.stop_supervising(&host.id).await;
}

/// **The one that must never take the lead's workspace with it.**
///
/// A `here` child is an agent in the lead's own workspace, so removing it is
/// *End this agent*: that agent is torn down, and the place stays for the lead.
/// Asserted on the frames the worker receives and on the sweep, which is what
/// would delete the row if the place looked finished.
#[tokio::test]
async fn a_lead_removing_a_child_that_shares_its_workspace_keeps_its_own_workspace() {
    let (state, _principal, host, ready, owner, _created, frames) = frames_fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let lead_place = state
        .db
        .session(&lead)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .expect("the lead's workspace");
    let child = a_finished_child(&state, &host, &lead, "rm-here", "here").await;
    assert_eq!(
        child.workspace_id.as_ref(),
        Some(&lead_place),
        "a `here` child shares the lead's workspace"
    );

    let said = removes(&state, &host, &lead, "rm-here-1", &child.id)
        .await
        .expect("a lead removes its own child");

    // Waited for past the first frame, so a teardown of the lead would be
    // caught rather than raced.
    let told = told_to_tear_down(&frames.destroyed, 2).await;
    assert_eq!(
        told,
        vec![child.id.clone()],
        "only the child is torn down, never the lead"
    );
    // Named as itself, not by the workspace name it shares with the lead.
    assert!(said.starts_with("Removed rm-here ("), "{said}");
    assert!(said.contains("the workspace stays"), "{said}");

    // The worker's report for the child, then the sweep. The lead is still in
    // the place, so the place is not finished and nothing goes.
    state
        .fleet
        .set_status(&child.id, ft_core::SessionStatus::Ended, None)
        .await;
    assert_eq!(
        crate::reclaim::sweep(&state).await.unwrap(),
        0,
        "the lead's workspace is not finished"
    );
    let lead_now = state
        .db
        .session(&lead)
        .await
        .unwrap()
        .expect("the lead and its workspace are still there");
    assert_eq!(lead_now.workspace_id.as_ref(), Some(&lead_place));
    assert_ne!(lead_now.status, ft_core::SessionStatus::Ended);
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces WHERE id = $1")
        .bind(lead_place.as_str())
        .fetch_one(state.db.pool())
        .await
        .unwrap();
    assert_eq!(rows, 1, "the workspace row survives");

    // Ended rather than gone, which is how the interface shows an agent that
    // ended in a workspace that is still open.
    let list = listed(&state, &host, &lead, "rm-here-ls").await;
    assert!(
        list.contains(&format!("({}): Ended", child.id)),
        "list shows it as ended: {list}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **What tells a removed child from one that finished its work.**
///
/// `desktop/src/ui/team-tree.ts` keeps a child off the Team panel's roster
/// when it is `Ended`, because the row above is all a removed `here` child
/// leaves behind and it opens nothing. That rests on `Ended` only ever being a
/// teardown, and this is the half of it that lives here: a child that did what
/// it was asked rests at `HandedBack`, and the rest of what a lead can ask of
/// a resting child — list it, steer it, stop the turn it is in — leaves it
/// there. Only the removal reaches a worker, with the `Destroy` that is the
/// one frame a worker writes `Ended` for.
///
/// Asserted rather than read off the state machine, because if a finished
/// child ever starts arriving `Ended` the panel stops drawing it, and the
/// failure is a row quietly missing rather than anything throwing.
#[tokio::test]
async fn only_a_removal_ends_a_child_that_finished_its_work() {
    let (state, _principal, host, ready, owner, _created, frames) = frames_fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let child = a_finished_child(&state, &host, &lead, "rm-told", "here").await;

    assert_eq!(
        status_of(&state, &child.id).await,
        ft_core::SessionStatus::HandedBack,
        "a child that finished its work hands back; it does not end"
    );

    // Everything else the lead can ask about it. None of these is a teardown,
    // and a failure to reach the fake worker is not the thing being asserted.
    for (req, input) in [
        ("told-ls", serde_json::json!({ "action": "list" })),
        (
            "told-steer",
            serde_json::json!({
                "action": "steer", "id": child.id.as_str(), "message": "one more thing",
            }),
        ),
        (
            "told-stop",
            serde_json::json!({ "action": "stop", "id": child.id.as_str() }),
        ),
    ] {
        let _ = crate::delegate::handle(&state, &asks(&host, &lead, req, "children", input)).await;
        assert_ne!(
            status_of(&state, &child.id).await,
            ft_core::SessionStatus::Ended,
            "`{req}` must not end a child"
        );
        assert!(
            frames.destroyed.lock().unwrap().is_empty(),
            "`{req}` must not tear anything down"
        );
    }

    // The removal is the one that does.
    removes(&state, &host, &lead, "told-rm", &child.id)
        .await
        .expect("a lead removes its own child");
    assert_eq!(
        told_to_tear_down(&frames.destroyed, 2).await,
        vec![child.id.clone()],
        "only the removal reaches the machine, and `Destroy` is what writes Ended"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// Only its own direct children. Somebody else's root session, a sibling (a
/// child of another lead), a grandchild, and the lead itself are all refused,
/// and nothing is torn down or ended.
#[tokio::test]
async fn a_lead_cannot_remove_a_session_that_is_not_its_own_child() {
    let (state, _principal, host, ready, owner, _created, frames) = frames_fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let profile = state
        .db
        .session(&lead)
        .await
        .unwrap()
        .unwrap()
        .profile_id
        .unwrap();

    // A session nobody delegated.
    let stranger = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &stranger,
            &host.id,
            &owner,
            None,
            "Somebody's own",
            "do a thing",
            None,
            None,
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(false, false),
            None,
        )
        .await
        .unwrap();
    // A sibling: another lead's child. Inserted rather than `lead_running`,
    // whose fixed name would collide with the first lead's workspace path.
    let other_lead = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &other_lead,
            &host.id,
            &owner,
            None,
            "Another lead",
            "lead something else",
            None,
            None,
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(false, false),
            Some("another lead"),
        )
        .await
        .unwrap();
    state.db.set_profile(&other_lead, &profile).await.unwrap();
    let sibling = a_finished_child(&state, &host, &other_lead, "rm-sib", "new").await;
    // A grandchild: a child of this lead's child.
    let child = a_finished_child(&state, &host, &lead, "rm-kid", "new").await;
    let grandchild = a_finished_child(&state, &host, &lead, "rm-gkid", "new").await;
    sqlx::query("UPDATE sessions SET parent_id=$1 WHERE id=$2")
        .bind(child.id.as_str())
        .bind(grandchild.id.as_str())
        .execute(state.db.pool())
        .await
        .unwrap();

    let before = |id: ft_core::SessionId| {
        let state = state.clone();
        async move { state.db.session(&id).await.unwrap().unwrap().status }
    };
    let watched = [
        stranger.clone(),
        sibling.id.clone(),
        grandchild.id.clone(),
        lead.clone(),
        child.id.clone(),
        other_lead.clone(),
    ];
    let mut was = Vec::new();
    for id in &watched {
        was.push(before(id.clone()).await);
    }

    for (n, id) in [&stranger, &sibling.id, &grandchild.id, &lead]
        .into_iter()
        .enumerate()
    {
        let refused = removes(&state, &host, &lead, &format!("rm-no-{n}"), id)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains(&format!("{id} is not a child of this session")),
            "{refused}"
        );
    }

    assert!(
        told_to_tear_down(&frames.destroyed, 1).await.is_empty(),
        "nothing is torn down"
    );
    for (id, status) in watched.iter().zip(was) {
        assert_eq!(before(id.clone()).await, status, "{id} is untouched");
    }

    state.fleet.stop_supervising(&host.id).await;
}

/// A child mid-turn is removed the way the interface removes one: the worker
/// is told to tear it down, which stops the agent first. No separate stop.
#[tokio::test]
async fn a_child_removed_mid_turn_is_torn_down_like_any_other() {
    let (state, _principal, host, ready, owner, _created, frames) = frames_fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let child = a_finished_child(&state, &host, &lead, "rm-busy", "new").await;
    state
        .fleet
        .set_status(&child.id, ft_core::SessionStatus::Working, None)
        .await;

    let said = removes(&state, &host, &lead, "rm-busy-1", &child.id)
        .await
        .expect("a working child is removed too");
    assert!(said.contains("Removed"), "{said}");
    assert_eq!(
        told_to_tear_down(&frames.destroyed, 1).await,
        vec![child.id.clone()]
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// A child that started agents of its own takes them with it, the same as
/// removing it in the interface does (`end_children`), and the lead is told.
#[tokio::test]
async fn removing_a_child_ends_the_agents_it_started() {
    let (state, _principal, host, ready, owner, _created, frames) = frames_fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let child = a_finished_child(&state, &host, &lead, "rm-mid", "new").await;
    let grandchild = a_finished_child(&state, &host, &lead, "rm-low", "new").await;
    sqlx::query("UPDATE sessions SET parent_id=$1 WHERE id=$2")
        .bind(child.id.as_str())
        .bind(grandchild.id.as_str())
        .execute(state.db.pool())
        .await
        .unwrap();
    state
        .fleet
        .set_status(&grandchild.id, ft_core::SessionStatus::Working, None)
        .await;

    let said = removes(&state, &host, &lead, "rm-mid-1", &child.id)
        .await
        .expect("a lead removes its own child");
    assert!(said.contains("The agent below it was ended too."), "{said}");

    let told = told_to_tear_down(&frames.destroyed, 3).await;
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told.contains(&grandchild.id), "the grandchild: {told:?}");
    assert!(told.contains(&child.id), "the child: {told:?}");
    assert!(!told.contains(&lead), "never the lead: {told:?}");

    state.fleet.stop_supervising(&host.id).await;
}

/// Removing again is an answer, not an error from somewhere deeper. A `new`
/// child that has ended but whose place is still there is cleared on the spot,
/// the way *End workspace* clears a finished place; once it is gone the id is
/// not a child any more and says it may have been removed. A `here` child
/// that has ended is already as removed as it gets.
#[tokio::test]
async fn removing_a_child_that_was_already_removed_says_so() {
    let (state, _principal, host, ready, owner, _created, _frames) = frames_fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;

    let own = a_finished_child(&state, &host, &lead, "rm-twice-new", "new").await;
    removes(&state, &host, &lead, "rm-twice-new-1", &own.id)
        .await
        .expect("the first time");
    state
        .fleet
        .set_status(&own.id, ft_core::SessionStatus::Ended, None)
        .await;
    let again = removes(&state, &host, &lead, "rm-twice-new-2", &own.id)
        .await
        .expect("ended, with its place still there: the place goes now");
    assert!(again.contains("and its workspace"), "{again}");
    assert!(
        state.db.session(&own.id).await.unwrap().is_none(),
        "the finished place is cleared on the spot"
    );
    let gone = removes(&state, &host, &lead, "rm-twice-new-3", &own.id)
        .await
        .unwrap_err()
        .to_string();
    assert!(gone.contains("or it was removed already"), "{gone}");

    let shared = a_finished_child(&state, &host, &lead, "rm-twice-here", "here").await;
    removes(&state, &host, &lead, "rm-twice-here-1", &shared.id)
        .await
        .expect("the first time");
    state
        .fleet
        .set_status(&shared.id, ft_core::SessionStatus::Ended, None)
        .await;
    let again = removes(&state, &host, &lead, "rm-twice-here-2", &shared.id)
        .await
        .expect("an ended agent is nothing to remove, and says so");
    assert!(again.contains("had already ended"), "{again}");

    state.fleet.stop_supervising(&host.id).await;
}

// ─── Removing a session ends everything below it ────────────────────────────

/// A session in a workspace of its own, started by `parent` if one is named.
///
/// Inserted and linked by hand rather than spawned: the tree is the subject,
/// and three levels of real spawns would be three levels of leads that may
/// delegate. Named by the number `insert_session` hands out, so no two
/// collide on `workspaces_path_unique`.
async fn a_session_under(
    state: &AppState,
    host: &Host,
    owner: &str,
    parent: Option<&ft_core::SessionId>,
) -> ft_core::SessionId {
    let id = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &id,
            &host.id,
            owner,
            None,
            "Somewhere in a tree",
            "do a thing",
            None,
            None,
            "Shell",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
    if let Some(parent) = parent {
        sqlx::query("UPDATE sessions SET parent_id=$1 WHERE id=$2")
            .bind(parent.as_str())
            .bind(id.as_str())
            .execute(state.db.pool())
            .await
            .unwrap();
    }
    id
}

/// What the interface's delete asks, with `how` as its query string.
async fn removed_in_the_ui(
    state: &AppState,
    principal: &crate::auth::Principal,
    id: &ft_core::SessionId,
    how: serde_json::Value,
) {
    sessions::destroy_session(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(id.as_str().to_string()),
        axum::extract::Query(serde_json::from_value::<sessions::Removal>(how).unwrap()),
    )
    .await
    .expect("removed");
}

async fn status_of(state: &AppState, id: &ft_core::SessionId) -> ft_core::SessionStatus {
    state.db.session(id).await.unwrap().unwrap().status
}

/// Told to tear down, as a set, waited for one past `expected` so that a
/// frame that should not have been sent is caught rather than raced.
async fn torn_down(destroyed: &Destroyed, expected: usize) -> Vec<String> {
    let mut told: Vec<String> = told_to_tear_down(destroyed, expected + 1)
        .await
        .iter()
        .map(|s| s.as_str().to_string())
        .collect();
    told.sort();
    told
}

fn sorted(ids: &[&ft_core::SessionId]) -> Vec<String> {
    let mut ids: Vec<String> = ids.iter().map(|s| s.as_str().to_string()).collect();
    ids.sort();
    ids
}

/// A → B → C → D, removed in the interface: every level goes, and nothing
/// beside the tree — A's lead, A's sibling, a session nobody delegated.
#[tokio::test]
async fn removing_a_session_ends_its_whole_subtree() {
    let (state, principal, host, _ready, owner, _created, frames) = frames_fixture().await;
    let lead = a_session_under(&state, &host, &owner, None).await;
    let a = a_session_under(&state, &host, &owner, Some(&lead)).await;
    let b = a_session_under(&state, &host, &owner, Some(&a)).await;
    let c = a_session_under(&state, &host, &owner, Some(&b)).await;
    let d = a_session_under(&state, &host, &owner, Some(&c)).await;
    let sibling = a_session_under(&state, &host, &owner, Some(&lead)).await;
    let unrelated = a_session_under(&state, &host, &owner, None).await;

    removed_in_the_ui(
        &state,
        &principal,
        &a,
        serde_json::json!({ "workspace": true }),
    )
    .await;

    assert_eq!(
        torn_down(&frames.destroyed, 4).await,
        sorted(&[&a, &b, &c, &d]),
        "A and all three levels below it, and nothing else"
    );
    for untouched in [&lead, &sibling, &unrelated] {
        assert_ne!(
            status_of(&state, untouched).await,
            ft_core::SessionStatus::Ended
        );
    }

    state.fleet.stop_supervising(&host.id).await;
}

/// The same tree, removed by A's lead through `children` `remove`.
#[tokio::test]
async fn a_lead_removing_a_child_ends_everything_below_it() {
    let (state, _principal, host, ready, owner, _created, frames) = frames_fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let a = a_finished_child(&state, &host, &lead, "tree-a", "new")
        .await
        .id;
    let b = a_session_under(&state, &host, &owner, Some(&a)).await;
    let c = a_session_under(&state, &host, &owner, Some(&b)).await;
    let d = a_session_under(&state, &host, &owner, Some(&c)).await;
    let sibling = a_finished_child(&state, &host, &lead, "tree-a2", "new")
        .await
        .id;
    let unrelated = a_session_under(&state, &host, &owner, None).await;

    let said = removes(&state, &host, &lead, "tree-rm", &a)
        .await
        .expect("a lead removes its own child");
    assert!(
        said.contains("The 3 agents below it were ended too."),
        "{said}"
    );

    assert_eq!(
        torn_down(&frames.destroyed, 4).await,
        sorted(&[&a, &b, &c, &d]),
        "A and all three levels below it, and nothing else"
    );
    for untouched in [&lead, &sibling, &unrelated] {
        assert_ne!(
            status_of(&state, untouched).await,
            ft_core::SessionStatus::Ended
        );
    }

    state.fleet.stop_supervising(&host.id).await;
}

/// An ended B does not stop the walk: its live C is still ended with A.
#[tokio::test]
async fn an_ended_child_does_not_hide_a_live_one_below_it() {
    let (state, principal, host, _ready, owner, _created, frames) = frames_fixture().await;
    let a = a_session_under(&state, &host, &owner, None).await;
    let b = a_session_under(&state, &host, &owner, Some(&a)).await;
    let c = a_session_under(&state, &host, &owner, Some(&b)).await;
    state
        .fleet
        .set_status(&b, ft_core::SessionStatus::Ended, None)
        .await;

    removed_in_the_ui(&state, &principal, &a, serde_json::json!({})).await;

    assert_eq!(
        torn_down(&frames.destroyed, 2).await,
        sorted(&[&a, &c]),
        "C is ended; B had already ended and is not asked again"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// The tree a whole-workspace removal reaches: A's place holds a sibling S,
/// and S started T in a workspace of its own. Built for both paths below.
struct APlaceWithASiblingsChild {
    lead: ft_core::SessionId,
    a: ft_core::SessionId,
    s: ft_core::SessionId,
    t: ft_core::SessionId,
    outside_sibling: ft_core::SessionId,
    unrelated: ft_core::SessionId,
}

async fn a_place_with_a_siblings_child(
    state: &AppState,
    host: &Host,
    owner: &str,
) -> APlaceWithASiblingsChild {
    let lead = a_session_under(state, host, owner, None).await;
    let a = a_session_under(state, host, owner, Some(&lead)).await;
    let place = state
        .db
        .session(&a)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();
    let s = ft_core::SessionId::new();
    state
        .db
        .insert_run(crate::db::NewRun {
            id: &s,
            workspace_id: &place,
            owner,
            title: "Beside A",
            prompt: "and another thing",
            agent: "Shell",
            steps: &ft_core::Step::plan(true, false),
        })
        .await
        .unwrap();
    let t = a_session_under(state, host, owner, Some(&s)).await;
    let outside_sibling = a_session_under(state, host, owner, Some(&lead)).await;
    let unrelated = a_session_under(state, host, owner, None).await;
    APlaceWithASiblingsChild {
        lead,
        a,
        s,
        t,
        outside_sibling,
        unrelated,
    }
}

/// Ending A's whole workspace ends S beside it, and T, which S started.
#[tokio::test]
async fn ending_a_whole_workspace_ends_what_every_agent_in_it_started() {
    let (state, principal, host, _ready, owner, _created, frames) = frames_fixture().await;
    let tree = a_place_with_a_siblings_child(&state, &host, &owner).await;

    removed_in_the_ui(
        &state,
        &principal,
        &tree.a,
        serde_json::json!({ "workspace": true }),
    )
    .await;

    assert_eq!(
        torn_down(&frames.destroyed, 3).await,
        sorted(&[&tree.a, &tree.s, &tree.t]),
        "A, S beside it, and T below S — and nothing else"
    );
    for untouched in [&tree.lead, &tree.outside_sibling, &tree.unrelated] {
        assert_ne!(
            status_of(&state, untouched).await,
            ft_core::SessionStatus::Ended
        );
    }

    state.fleet.stop_supervising(&host.id).await;
}

/// The same with the machine away and the removal forced: T is forgotten
/// here and owed a teardown there, like A and S.
#[tokio::test]
async fn ending_a_whole_workspace_with_its_machine_away_ends_what_its_agents_started() {
    let (state, principal, host, _ready, owner, _created, frames) = frames_fixture().await;
    let tree = a_place_with_a_siblings_child(&state, &host, &owner).await;
    state.fleet.stop_supervising(&host.id).await;

    removed_in_the_ui(
        &state,
        &principal,
        &tree.a,
        serde_json::json!({ "workspace": true, "force": true }),
    )
    .await;

    for ended in [&tree.a, &tree.s, &tree.t] {
        assert_eq!(
            status_of(&state, ended).await,
            ft_core::SessionStatus::Ended,
            "{ended} is ended"
        );
    }
    let owed: i64 = sqlx::query_scalar("SELECT count(*) FROM owed_teardowns WHERE session_id = $1")
        .bind(tree.t.as_str())
        .fetch_one(state.db.pool())
        .await
        .unwrap();
    assert_eq!(owed, 1, "T is owed a teardown on that machine");
    for untouched in [&tree.lead, &tree.outside_sibling, &tree.unrelated] {
        assert_ne!(
            status_of(&state, untouched).await,
            ft_core::SessionStatus::Ended
        );
    }
    assert!(
        frames.destroyed.lock().unwrap().is_empty(),
        "nothing reached a machine that is away"
    );
}

/// A place whose agents have all ended is purged on the spot — and the purge
/// cuts `parent_id` (`on delete set null`), so a live child of an ended agent
/// in it has to be found before the row goes and ended after.
#[tokio::test]
async fn a_finished_place_still_ends_what_its_agents_started() {
    let (state, principal, host, _ready, owner, _created, frames) = frames_fixture().await;
    let a = a_session_under(&state, &host, &owner, None).await;
    let b = a_session_under(&state, &host, &owner, Some(&a)).await;
    state
        .fleet
        .set_status(&a, ft_core::SessionStatus::Ended, None)
        .await;

    removed_in_the_ui(
        &state,
        &principal,
        &a,
        serde_json::json!({ "workspace": true }),
    )
    .await;

    assert!(
        state.db.session(&a).await.unwrap().is_none(),
        "the finished place is purged inline"
    );
    let orphan = state
        .db
        .session(&b)
        .await
        .unwrap()
        .expect("B's own place stays");
    assert_eq!(orphan.parent_id, None, "the purge cut the link to A");
    assert_eq!(
        torn_down(&frames.destroyed, 1).await,
        sorted(&[&b]),
        "B is ended all the same"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// A `parent_id` cycle is not something anything writes, but nothing stops
/// one either, and a walk that followed it would never return. The visited
/// set ends it: each session is reached once.
#[tokio::test]
async fn a_cycle_in_parent_links_is_walked_once() {
    let (state, principal, host, _ready, owner, _created, frames) = frames_fixture().await;
    let a = a_session_under(&state, &host, &owner, None).await;
    let b = a_session_under(&state, &host, &owner, Some(&a)).await;
    let c = a_session_under(&state, &host, &owner, Some(&b)).await;
    sqlx::query("UPDATE sessions SET parent_id=$1 WHERE id=$2")
        .bind(c.as_str())
        .bind(a.as_str())
        .execute(state.db.pool())
        .await
        .unwrap();

    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        removed_in_the_ui(&state, &principal, &a, serde_json::json!({})),
    )
    .await
    .expect("the walk ends");

    assert_eq!(
        torn_down(&frames.destroyed, 3).await,
        sorted(&[&a, &b, &c]),
        "each once"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// A child sharing A's workspace is both a sibling and a descendant when the
/// whole place ends. It is told to tear down once, not once for each.
#[tokio::test]
async fn a_child_that_is_also_a_sibling_is_ended_once() {
    let (state, principal, host, _ready, owner, _created, frames) = frames_fixture().await;
    let a = a_session_under(&state, &host, &owner, None).await;
    let place = state
        .db
        .session(&a)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();
    let here = ft_core::SessionId::new();
    state
        .db
        .insert_run(crate::db::NewRun {
            id: &here,
            workspace_id: &place,
            owner: &owner,
            title: "A's child, beside it",
            prompt: "and another thing",
            agent: "Shell",
            steps: &ft_core::Step::plan(true, false),
        })
        .await
        .unwrap();
    sqlx::query("UPDATE sessions SET parent_id=$1 WHERE id=$2")
        .bind(a.as_str())
        .bind(here.as_str())
        .execute(state.db.pool())
        .await
        .unwrap();
    let below = a_session_under(&state, &host, &owner, Some(&here)).await;

    removed_in_the_ui(
        &state,
        &principal,
        &a,
        serde_json::json!({ "workspace": true }),
    )
    .await;

    let told = told_to_tear_down(&frames.destroyed, 4).await;
    assert_eq!(told.len(), 3, "{told:?}");
    assert_eq!(
        torn_down(&frames.destroyed, 3).await,
        sorted(&[&a, &here, &below]),
        "A, its child beside it, and that child's own"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// A workspace W with a live agent L and an agent E that ended on its own,
/// and C, which E started, still running in a workspace of its own. L is the
/// one named, so removing the place is a teardown and not a purge.
async fn a_place_with_an_ended_agents_live_child(
    state: &AppState,
    host: &Host,
    owner: &str,
) -> (ft_core::SessionId, ft_core::SessionId, ft_core::SessionId) {
    let l = a_session_under(state, host, owner, None).await;
    let place = state
        .db
        .session(&l)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();
    let e = ft_core::SessionId::new();
    state
        .db
        .insert_run(crate::db::NewRun {
            id: &e,
            workspace_id: &place,
            owner,
            title: "Exited on its own",
            prompt: "and another thing",
            agent: "Shell",
            steps: &ft_core::Step::plan(true, false),
        })
        .await
        .unwrap();
    let c = a_session_under(state, host, owner, Some(&e)).await;
    state
        .fleet
        .set_status(&e, ft_core::SessionStatus::Ended, None)
        .await;
    (l, e, c)
}

/// An agent that ended on its own is not torn down again, but what it
/// started still is: the walk is rooted at every agent in the place.
#[tokio::test]
async fn ending_a_place_ends_what_an_already_ended_agent_in_it_started() {
    let (state, principal, host, _ready, owner, _created, frames) = frames_fixture().await;
    let (l, _e, c) = a_place_with_an_ended_agents_live_child(&state, &host, &owner).await;

    removed_in_the_ui(
        &state,
        &principal,
        &l,
        serde_json::json!({ "workspace": true }),
    )
    .await;

    assert_eq!(
        torn_down(&frames.destroyed, 2).await,
        sorted(&[&l, &c]),
        "L, and C below the ended E; E itself is not asked again"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// The same with the machine away and the removal forced.
#[tokio::test]
async fn ending_a_place_with_its_machine_away_ends_what_an_already_ended_agent_started() {
    let (state, principal, host, _ready, owner, _created, frames) = frames_fixture().await;
    let (l, _e, c) = a_place_with_an_ended_agents_live_child(&state, &host, &owner).await;
    state.fleet.stop_supervising(&host.id).await;

    removed_in_the_ui(
        &state,
        &principal,
        &l,
        serde_json::json!({ "workspace": true, "force": true }),
    )
    .await;

    assert_eq!(status_of(&state, &l).await, ft_core::SessionStatus::Ended);
    assert_eq!(
        status_of(&state, &c).await,
        ft_core::SessionStatus::Ended,
        "C, below the ended E, is ended"
    );
    let owed: i64 = sqlx::query_scalar("SELECT count(*) FROM owed_teardowns WHERE session_id = $1")
        .bind(c.as_str())
        .fetch_one(state.db.pool())
        .await
        .unwrap();
    assert_eq!(owed, 1, "and owed a teardown on that machine");
    assert!(
        frames.destroyed.lock().unwrap().is_empty(),
        "nothing reached a machine that is away"
    );
}

// ─── Reading a whole profile, and copying it ────────────────────────────────

/// A skill of this owner's, live, so `skill_scope` has something real to name.
///
/// **With a file in it**, because `bundles_for_session` joins `skill_files`:
/// a skill with none produces no bundle, which is indistinguishable from a
/// skill that could not be delivered.
async fn a_skill(state: &AppState, owner: &str, name: &str) -> String {
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(owner).await.unwrap();
    state
        .skills
        .create(
            &org,
            owner,
            &slug,
            &crate::skills::NewSkill {
                display_name: None,
                kind: None,
                name: name.into(),
                description: format!("what {name} is for"),
                frontmatter: serde_json::json!({}),
                body: "# Do the thing\n".into(),
                files: vec![crate::skills::IncomingFile {
                    path: "SKILL.md".into(),
                    contents: ft_proto::encode(b"# Do the thing\n"),
                    executable: false,
                }],
                notes: None,
            },
            false,
        )
        .await
        .unwrap()
        .as_str()
        .to_string()
}

/// **The feature, as one test: can an agent reproduce a profile it can see?**
///
/// Not "does the tool print more fields". A profile is configured every way a
/// profile can be, `get_profile` is asked for it, and the values it reports
/// are handed straight back to `create_profile` — which is exactly the round
/// trip somebody means by "make me one like that one". Every copyable field
/// has to survive it.
///
/// Both halves are asserted, because either alone passes while the feature is
/// broken. A copy that matches proves the write side and says nothing about
/// whether an agent could have *read* those values; text naming them proves
/// the read side and says nothing about whether they can be written back. So
/// the text is checked for every value the copy is built from.
///
/// The two that deliberately do not travel are asserted too, as **reported and
/// defaulted** rather than silently dropped — a copy that quietly loses
/// somebody's subscription, or quietly steals the default, is the failure this
/// whole body of work exists to remove.
#[tokio::test]
async fn an_agent_can_read_a_whole_profile_and_copy_it() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    a_skill(&state, &owner, "changelog").await;
    let _teammate = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Reviewer",
            "does": "Reads the diff and argues with it",
            "placement": "here",
        }),
    )
    .await;
    let account = a_subscription(&state, &owner, "a_pinned", Agent::ClaudeCode).await;

    // Every field a profile has, set to something it would not be by
    // accident — the same discipline `role-draft.test.ts` keeps, and for the
    // same reason: a fixture that matches the defaults passes while the copy
    // drops everything.
    let original = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Engineer",
            "does": "Writes the change and the tests; after a scope is agreed",
            "placement": "new",
            "agent": "ClaudeCode",
            "machine": host.id.as_str(),
            "account": account,
            "instructions": "# Engineer\n\nWrite the change. Do not review it.",
            "skillScope": [],
            "includeAlwaysOn": false,
            "includeRepoDefaults": false,
            "settings": { "model": "opus[1m]", "mode": "plan" },
        }),
    )
    .await;
    // The skill by name, which is how an agent sees one — `list_skills` shows
    // names and shows no ids at all.
    let found = state
        .skills
        .visible(&owner, crate::access::Level::Viewer)
        .await
        .unwrap();
    let changelog = found.iter().find(|s| s.name == "changelog").unwrap();
    sqlx::query("UPDATE roles SET skill_scope=$2 WHERE id=$1")
        .bind(&original)
        .bind(vec![changelog.id.as_str().to_string()])
        .execute(state.db.pool())
        .await
        .unwrap();
    // And the one field no tool may write, set behind the tools' back so the
    // read has something true to report.
    state
        .roles
        .set_default(&owner, &original, true)
        .await
        .unwrap();

    // ── read ──────────────────────────────────────────────────────────────
    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "g1",
            "get_profile",
            serde_json::json!({ "name": "Engineer" }),
        ),
    )
    .await
    .expect("a profile its owner can see is one they can read");

    for expected in [
        "Engineer",
        "Writes the change and the tests",
        "Claude Code",
        "its own workspace",
        "Write the change. Do not review it.",
        "changelog",
        // Where it stands, which is what replaced "Manager". A profile with
        // no team hands work to nobody, and a copy has to be told so.
        "In teams",
    ] {
        assert!(
            said.contains(expected),
            "the read has to carry {expected:?} for a copy to be possible: {said}"
        );
    }
    // What cannot be copied has to be *said*, not omitted.
    assert!(
        said.to_lowercase().contains("subscription"),
        "the subscription is named: {said}"
    );
    assert!(
        said.contains("default"),
        "and that it is the owner's default profile: {said}"
    );

    // ── copy ──────────────────────────────────────────────────────────────
    let copied = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "g2",
            "create_profile",
            serde_json::json!({
                "name": "Engineer (copy)",
                "does": "Writes the change and the tests; after a scope is agreed",
                "placement": "new",
                "agent": "ClaudeCode",
                "machine": host.id.as_str(),
                "instructions": "# Engineer\n\nWrite the change. Do not review it.",
                "skill_scope": ["changelog"],
                "include_always_on": false,
                "include_repo_defaults": false,
                "settings": { "model": "opus[1m]", "mode": "plan" },
            }),
        ),
    )
    .await
    .expect("everything the read reported can be written back");
    assert!(copied.contains("Engineer (copy)"), "{copied}");

    let before = state
        .roles
        .one(&owner, &original, crate::access::Level::Viewer)
        .await
        .unwrap()
        .unwrap();
    let after = state
        .roles
        .by_name(&owner, "Engineer (copy)")
        .await
        .unwrap()
        .expect("the copy exists");

    assert_eq!(after.does, before.does);
    assert_eq!(after.placement, before.placement);
    assert_eq!(after.agent, before.agent);
    assert_eq!(after.machine, before.machine);
    assert_eq!(after.instructions, before.instructions);
    assert_eq!(after.skill_scope, before.skill_scope);
    assert_eq!(after.include_always_on, before.include_always_on);
    assert_eq!(after.include_repo_defaults, before.include_repo_defaults);
    assert_eq!(after.settings, before.settings);

    // And the two that do not travel, which is the point of saying so.
    assert_eq!(
        after.account, None,
        "a copy runs on the owner's default, not somebody's pinned subscription"
    );
    assert!(
        !after.is_default,
        "and copying a profile does not take the default off the one it copied"
    );
    assert!(
        state
            .roles
            .one(&owner, &original, crate::access::Level::Viewer)
            .await
            .unwrap()
            .unwrap()
            .is_default,
        "which is still where it was"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// Every new field refuses an unknown value **by name**.
///
/// One test over all of them, because the discipline is one discipline: an
/// agent that mistyped gets told which value was wrong, the way a mistyped
/// engine already does. A refusal that only lists the legal values leaves the
/// agent to diff two lists and guess which of its arguments was at fault.
#[tokio::test]
async fn a_value_no_profile_can_hold_is_refused_by_name() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;

    let base = |extra: serde_json::Value| {
        let mut input = serde_json::json!({
            "name": "Engineer",
            "does": "Writes the change and the tests",
            "agent": "ClaudeCode",
        });
        for (k, v) in extra.as_object().unwrap() {
            input[k] = v.clone();
        }
        input
    };
    for (n, extra, expected) in [
        (
            "a skill nobody has",
            serde_json::json!({ "skill_scope": ["no-such-skill"] }),
            "no-such-skill",
        ),
        (
            "a model the engine does not offer",
            serde_json::json!({ "settings": { "model": "gpt-9" } }),
            "gpt-9",
        ),
        (
            "a placement that is not one",
            serde_json::json!({ "placement": "whenever" }),
            "whenever",
        ),
    ] {
        let refused = crate::delegate::handle(
            &state,
            &asks(&host, &lead, n, "create_profile", base(extra)),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(
            refused.contains(expected),
            "{n}: the refusal has to name {expected:?}, not just list the legal values: {refused}"
        );
    }

    // Run settings belong to an engine, so a profile that pins none cannot
    // carry any — the editor does not draw the field there either.
    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "nosettings",
            "create_profile",
            serde_json::json!({
                "name": "Open",
                "does": "Runs on whatever its lead runs",
                "settings": { "mode": "plan" },
            }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(refused.contains("belong to an engine"), "{refused}");

    state.fleet.stop_supervising(&host.id).await;
}

/// `update_profile` keeps its discipline over the new fields too.
///
/// Absent leaves a field alone; an explicit empty list clears one. That
/// distinction is the whole of why `update_profile` is safe to call with one
/// argument, and adding seven fields is exactly when it gets lost.
#[tokio::test]
async fn an_update_changes_only_what_it_names() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    a_skill(&state, &owner, "changelog").await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({ "name": "Reviewer", "does": "Reads the diff", "placement": "here" }),
    )
    .await;
    let id = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Engineer",
            "does": "Writes the change",
            "placement": "new",
            "agent": "ClaudeCode",
            "includeAlwaysOn": false,
            "settings": { "model": "opus[1m]" },
        }),
    )
    .await;
    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "u1",
            "update_profile",
            serde_json::json!({ "name": "Engineer", "skill_scope": ["changelog"] }),
        ),
    )
    .await
    .expect("naming a field changes that field");

    let after = state
        .roles
        .one(&owner, &id, crate::access::Level::Viewer)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.skill_scope.len(), 1, "the one it named");
    // And everything it did not name is exactly as it was.
    assert!(!after.include_always_on);
    assert_eq!(after.settings.model.as_deref(), Some("opus[1m]"));
    assert_eq!(after.placement, "new");
    assert_eq!(after.does, "Writes the change");

    // An explicit empty list is a real answer: this profile reads nothing of
    // its own on top of the two switches.
    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "u2",
            "update_profile",
            serde_json::json!({ "name": "Engineer", "skill_scope": [] }),
        ),
    )
    .await
    .expect("clearing a list is a thing to be able to say");
    let after = state
        .roles
        .one(&owner, &id, crate::access::Level::Viewer)
        .await
        .unwrap()
        .unwrap();
    assert!(after.skill_scope.is_empty(), "cleared");
    assert_eq!(
        after.settings.model.as_deref(),
        Some("opus[1m]"),
        "and the rest left alone"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/* `a_profile_is_not_put_on_its_own_team` and
`dropping_a_profile_from_its_own_team_is_said_out_loud` stood here. Both
asserted that `delegate_scope` naming the profile being written drops that
entry and says so — which was the right answer while a profile carried its
own reach. It does not carry one now: the key is refused by name and nothing
is written, which `the_mcp_server_draws_a_team_and_refuses_the_old_delegation`
asserts. A profile cannot be on its own team because a profile has no team. */

/// One name, two things: **neither, and say which name was ambiguous.**
///
/// `d34336c8`'s rule one layer up. There, two skills sharing a name collapsed
/// into a single bundle and the survivor ran under the loser's name carrying
/// the loser's executable; the fix was to send neither rather than pick a
/// winner by a rule nobody wrote down. A scope resolved by name inherits the
/// problem exactly — `skills_one_name_per_owner` only stops *one* person
/// owning two, and a shared skill brings a second owner's name into the set.
///
/// The whole call is refused rather than the entry dropped: a scope that
/// quietly loses one is a profile that silently does less than was asked for,
/// and on `skill_scope` that is a skill not loaded, invisible until something
/// behaves oddly much later.
#[tokio::test]
async fn a_name_two_things_answer_to_is_refused_rather_than_guessed() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    a_skill(&state, &owner, "changelog").await;

    // A colleague's skill of the same name, shared so this owner can see
    // both — which is the only way one person reaches two of one name.
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let ana = state
        .accounts
        .create_user(&org, "ana", "ana@example.test", "member")
        .await
        .unwrap()
        .0;
    let hers = a_skill(&state, ana.id.as_str(), "changelog").await;
    state
        .access
        .set_exception(
            crate::access::FiledKind::Skill,
            &hers,
            &owner,
            crate::access::Level::Viewer,
        )
        .await
        .unwrap();
    assert_eq!(
        state
            .skills
            .visible(&owner, crate::access::Level::Viewer)
            .await
            .unwrap()
            .iter()
            .filter(|s| s.name == "changelog")
            .count(),
        2,
        "the fixture has to actually produce the collision"
    );

    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "amb",
            "create_profile",
            serde_json::json!({
                "name": "Engineer",
                "does": "Writes the change",
                "skill_scope": ["changelog"],
            }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("changelog") && refused.contains("more than one"),
        "it names the ambiguous name rather than picking one: {refused}"
    );
    assert!(
        state
            .roles
            .by_name(&owner, "Engineer")
            .await
            .unwrap()
            .is_none(),
        "and nothing was written — the whole call is refused, not part of it"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// A scope entry that no longer resolves is **reported, not omitted**.
///
/// Hiding it would make the read look tidier than the profile is, and an
/// agent would copy the tidier thing and report the copy faithful. The id is
/// all that is left of a deleted skill and is what somebody needs to clear
/// it.
#[tokio::test]
async fn get_profile_says_when_a_scope_entry_is_gone() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let id = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Engineer",
            "does": "Writes the change",
            "placement": "here",
        }),
    )
    .await;
    // A skill that was ticked and has since been deleted — the row keeps the
    // id, because nothing sweeps a scope when a skill goes.
    sqlx::query("UPDATE roles SET skill_scope=$2 WHERE id=$1")
        .bind(&id)
        .bind(vec!["sk_longgone".to_string()])
        .execute(state.db.pool())
        .await
        .unwrap();

    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "gone",
            "get_profile",
            serde_json::json!({ "name": "Engineer" }),
        ),
    )
    .await
    .unwrap();
    assert!(
        said.contains("sk_longgone") && said.contains("no longer exists"),
        "the read owns up to it rather than quietly tidying: {said}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **Two profiles of one name: neither is read, and neither is overwritten.**
///
/// The worst thing this surface can do. `Roles::by_name` takes the first
/// match and `visible()` orders by name, so `update_profile` rewrote
/// whichever Postgres returned first and reported success — a wrong profile
/// silently overwritten, which is the failure this whole body of work exists
/// to remove, on the tool whose purpose is making a second profile like an
/// existing one.
///
/// All three tools that take a profile by name, because the fault was in the
/// resolution rather than in any one of them.
#[tokio::test]
async fn two_profiles_of_one_name_are_read_and_written_by_neither() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;

    let mine = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Engineer",
            "does": "Mine, and the one that is not to be clobbered",
            "placement": "here",
        }),
    )
    .await;
    // A colleague's of the same name, shared — the only way one person
    // reaches two, and exactly what copying a profile tends to produce.
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let ana = state
        .accounts
        .create_user(&org, "ana", "ana@example.test", "member")
        .await
        .unwrap()
        .0;
    let hers = saved_profile(
        &state,
        ana.id.as_str(),
        serde_json::json!({ "name": "Engineer", "does": "Hers", "placement": "here" }),
    )
    .await;
    state
        .access
        .set_exception(
            crate::access::FiledKind::Role,
            &hers,
            &owner,
            crate::access::Level::Writer,
        )
        .await
        .unwrap();

    for (tool, input) in [
        ("get_profile", serde_json::json!({ "name": "Engineer" })),
        (
            "update_profile",
            serde_json::json!({ "name": "Engineer", "does": "clobbered" }),
        ),
    ] {
        let refused = crate::delegate::handle(&state, &asks(&host, &lead, tool, tool, input))
            .await
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("Engineer") && refused.contains("more than one"),
            "{tool}: it names the ambiguity rather than picking one: {refused}"
        );
    }
    // And neither was touched.
    assert_eq!(
        state
            .roles
            .one(&owner, &mine, crate::access::Level::Viewer)
            .await
            .unwrap()
            .unwrap()
            .does,
        "Mine, and the one that is not to be clobbered"
    );
    assert_eq!(
        state
            .roles
            .one(&owner, &hers, crate::access::Level::Viewer)
            .await
            .unwrap()
            .unwrap()
            .does,
        "Hers"
    );

    // `list_compute`'s `role` is the third, and it is scoped by whichever
    // profile settles the machine — so a guess there is a confident wrong
    // answer about the fleet.
    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "lc",
            "list_compute",
            serde_json::json!({ "role": "Engineer" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(refused.contains("more than one"), "{refused}");

    // A name nothing answers to still leaves `list_compute` unscoped, as it
    // always has — that half is not what was wrong.
    assert!(crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "lc2",
            "list_compute",
            serde_json::json!({ "role": "No Such Profile" }),
        ),
    )
    .await
    .is_ok());

    state.fleet.stop_supervising(&host.id).await;
}

/// A placement that is not one is refused by name, like the other two.
#[tokio::test]
async fn a_placement_that_is_not_one_is_refused_by_name() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "pl",
            "create_profile",
            serde_json::json!({
                "name": "Engineer",
                "does": "Writes the change",
                "placement": "somewhere",
            }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(refused.contains("somewhere"), "{refused}");

    state.fleet.stop_supervising(&host.id).await;
}

/// **`spawn` is the fourth site, and the one that costs most to get wrong.**
///
/// A read that picks the wrong one of two profiles wastes a call. A spawn
/// that picks wrong starts work on the wrong profile and spends somebody's
/// allowance doing it — QA demonstrated exactly that, a child running with
/// `profile_id` pointing at whichever row came back first.
///
/// And the list in the not-found refusal, which said `Engineer, Engineer`:
/// the truth, and it reads as a bug. One entry per name with the collision
/// marked says both — the name is still the handle, and there is something
/// to go and fix.
#[tokio::test]
async fn spawning_a_name_two_profiles_answer_to_starts_neither() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({ "name": "Engineer", "does": "Mine", "placement": "here" }),
    )
    .await;
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let ana = state
        .accounts
        .create_user(&org, "ana", "ana@example.test", "member")
        .await
        .unwrap()
        .0;
    let hers = saved_profile(
        &state,
        ana.id.as_str(),
        serde_json::json!({ "name": "Engineer", "does": "Hers", "placement": "here" }),
    )
    .await;
    state
        .access
        .set_exception(
            crate::access::FiledKind::Role,
            &hers,
            &owner,
            crate::access::Level::Viewer,
        )
        .await
        .unwrap();

    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "sp",
            "spawn",
            serde_json::json!({ "role": "Engineer", "goal": "do the thing" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("Engineer") && refused.contains("more than one"),
        "it names the ambiguity rather than starting one of them: {refused}"
    );
    assert!(
        state.db.children_of(&lead).await.unwrap().is_empty(),
        "and no child was started — allowance is spent on a spawn that picks wrong"
    );

    // The team list in the *not-found* refusal: one entry per name, the
    // collision marked rather than printed twice.
    let listed = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "sp2",
            "spawn",
            serde_json::json!({ "role": "Nobody", "goal": "do the thing" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        listed.contains("Engineer (2 profiles share this name)"),
        "the collision is marked: {listed}"
    );
    assert!(
        !listed.contains("Engineer, Engineer"),
        "and not printed twice, which reads as a bug: {listed}"
    );

    // An unambiguous name still spawns, which is the half not to break.
    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "sp3",
            "spawn",
            serde_json::json!({ "role": "Ada, the lead", "goal": "do the thing" }),
        ),
    )
    .await
    .expect("a name only one profile answers to is still a handle");

    state.fleet.stop_supervising(&host.id).await;
}

// ── schedules ──────────────────────────────────────────────────────────

use chrono::{DateTime, Utc};
use ft_core::schedule::{Cadence, Outcome, PausedReason, RunSource, ScheduleRunState};

/// A cadence the form can produce, so a test says what it is about rather than
/// repeating four fields.
fn weekdays_at(at: &str) -> Cadence {
    Cadence::Weekdays { at: at.into() }
}

/// The clock half of a `Trigger`, for a test that is about the clock.
///
/// `Trigger` is a tagged union, so the next fire time and the next three are
/// the cron arm's and reaching them means narrowing. One place to do it,
/// rather than a `match` in every assertion.
fn cron_arm(
    trigger: &ft_core::schedule::Trigger,
) -> (Option<chrono::DateTime<Utc>>, Vec<chrono::DateTime<Utc>>) {
    match trigger {
        ft_core::schedule::Trigger::Cron {
            next_fire_at,
            next_fires,
            ..
        } => (*next_fire_at, next_fires.clone()),
        other => panic!("this schedule's cause is not a clock: {other:?}"),
    }
}

fn a_schedule(name: &str, cadence: Cadence) -> super::schedules::NewSchedule {
    serde_json::from_value(serde_json::json!({
        "name": name,
        "prompt": "check every dependency for a newer version",
        "cadence": cadence,
        "timezone": "Europe/Paris",
    }))
    .unwrap()
}

/// The owner's default subscription.
///
/// **Every schedules test needs one**, because activating a schedule requires
/// a connected subscription to spend: a null account pin cannot survive
/// approval, or `pin_agent_account` would fill it from whatever default
/// turned up later. The fixture starts with an empty fleet *and* no accounts,
/// which is a fresh install; a schedule is something you make after
/// connecting one.
///
/// Idempotent, so a test may ask twice.
async fn the_owners_subscription(state: &AppState, owner: &str) -> String {
    let id = format!("acct_{owner}");
    sqlx::query(
        "INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,enabled,\
                                    is_default,path)
         SELECT $1,u.id,m.org_id,'ClaudeCode','Claude (work)','Subscription',$1,'connected',true,true,
                ('u.' || (SELECT slug FROM principals WHERE id=$2) || '.' || $1)::ltree
           FROM users u JOIN memberships m ON m.user_id = u.id WHERE u.id=$2
         ON CONFLICT (id) DO NOTHING",
    )
    .bind(&id)
    .bind(owner)
    .execute(state.db.pool())
    .await
    .unwrap();
    /* And a credential in the vault, which is what makes it *spendable*
    rather than merely present. `accounts::spendable` is the production
    definition of "a plan this person could actually run on" — it is what the
    launch path seeds a new workspace's selection from — and it skips an
    account with nothing stored, because a host-local credential cannot
    travel. Without this the fixture connected an account the server would
    never offer, so every scheduled run started on an empty boundary. */
    state
        .vault
        .put(
            crate::vault::Key::of(&org_of(state).await, crate::vault::AGENT, &id, owner),
            "{\"token\":\"t\"}",
            "fixture",
        )
        .await
        .unwrap();
    // The same fixture bookkeeping `a_subscription` does: a plan connected
    // before work starts is one the launch path would have ticked.
    ticked_everywhere(state, owner).await;
    id
}

async fn create(
    state: &AppState,
    principal: &crate::auth::Principal,
    new: super::schedules::NewSchedule,
) -> Result<ft_core::schedule::Schedule, ApiError> {
    if let Some(owner) = principal.owner() {
        the_owners_subscription(state, owner).await;
    }
    super::schedules::create_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Json(new),
    )
    .await
    .map(|(_, Json(s))| s)
}

/// **Criterion 43: creating one is inert, whoever asked.**
///
/// Asserted on the trigger as well as on the row, because "off" has to mean
/// the clock is not armed: a trigger with a `next_fire_at` is one the sweep
/// would act on.
///
/// This is the guarantee ruling 18 rests on, so it is worth being plain about
/// what it does and does not say. A schedule a person makes through the sheet
/// *is* on afterwards — the sheet approves it in the same gesture, because
/// pressing Create is the approval. What this pins is that **writing one down
/// never activates it**: the activating act is `approve_schedule` and nothing
/// else, which is what keeps an agent's proposal inactive and this endpoint
/// inert when it is called by hand.
#[tokio::test]
async fn a_new_schedule_is_off_with_no_clock_until_somebody_approves_it() {
    let (state, principal, _, _, owner) = fixture().await;
    let made = create(
        &state,
        &principal,
        a_schedule("Dependency audit", weekdays_at("08:30")),
    )
    .await
    .expect("a schedule a person wrote");

    assert!(!made.active);
    assert!(made.approved_at.is_none());
    assert!(made.paused_reason.is_none(), "nothing gave up — it is new");
    assert_eq!(made.triggers.len(), 1);
    let drawn = cron_arm(&made.triggers[0]);
    assert!(
        drawn.0.is_none(),
        "an unapproved schedule has no armed clock"
    );
    assert!(drawn.1.is_empty(), "and no next run to promise");
    assert_eq!(
        state.db.schedules_due(Utc::now(), 20).await.unwrap().len(),
        0
    );

    // And approving arms it.
    let Json(on) = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .expect("a person may approve");
    assert!(on.active);
    assert!(on.approved_at.is_some());
    let armed = cron_arm(&on.triggers[0]);
    assert!(armed.0.is_some());
    assert_eq!(armed.1.len(), 3, "the next three, from the server");
    let _ = owner;
}

/// **Criterion 12, through the API rather than the form.**
#[tokio::test]
async fn a_cadence_closer_together_than_fifteen_minutes_is_refused_on_write() {
    let (state, principal, _, _, _) = fixture().await;
    let refused = create(
        &state,
        &principal,
        a_schedule(
            "Too often",
            Cadence::Custom {
                expr: "*/5 * * * *".into(),
            },
        ),
    )
    .await
    .expect_err("five minutes is under the floor");

    assert!(matches!(refused.code, ErrorCode::InvalidRequest));
    assert!(
        refused.message.contains("15 minutes"),
        "and it says why: {}",
        refused.message
    );
    assert!(
        state
            .db
            .schedules_of("")
            .await
            .unwrap_or_default()
            .is_empty(),
        "nothing was written down"
    );
}

/// **Criteria 9 and 10: the read-back and the next three come from the
/// server.**
#[tokio::test]
async fn the_server_reads_a_cadence_back_and_says_when_it_would_fire() {
    let (state, principal, _, _, _) = fixture().await;
    let Json(answer) = super::schedules::read_cadence(
        State(state.clone()),
        Extension(principal),
        Json(
            serde_json::from_value(serde_json::json!({
                "cadence": { "kind": "weekly", "at": "07:00", "day": "monday" },
                "timezone": "Europe/Paris",
            }))
            .unwrap(),
        ),
    )
    .await
    .expect("a cadence the form can produce");

    assert_eq!(answer.expr, "0 7 * * 1");
    assert!(answer.reads.contains("07:00"), "{}", answer.reads);
    assert_eq!(answer.next_fires.len(), 3);
    assert!(
        answer.next_fires.windows(2).all(|p| p[1] > p[0]),
        "in order"
    );
}

/// **Criterion 14: `bypassPermissions` is not reachable from this surface.**
///
/// Refused rather than quietly rewritten, so somebody sending it is told.
#[tokio::test]
async fn a_schedule_cannot_be_asked_to_bypass_permissions() {
    let (state, principal, _, _, _) = fixture().await;
    let mut new = a_schedule("Dangerous", weekdays_at("08:30"));
    new.settings.mode = Some("bypassPermissions".into());
    let refused = create(&state, &principal, new)
        .await
        .expect_err("not from here");
    assert!(matches!(refused.code, ErrorCode::InvalidRequest));
    assert!(refused.message.contains("bypassPermissions"));

    // And the default is the shipped "never ask", which denies rather than
    // bypasses.
    let made = create(
        &state,
        &principal,
        a_schedule("Ordinary", weekdays_at("08:30")),
    )
    .await
    .unwrap();
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert_eq!(row.pins["settings"]["mode"], serde_json::json!("dontAsk"));
}

/// **Approving a stale screen authorizes nothing.**
///
/// Taking only the id authorized whatever the row said at that instant, which
/// is not necessarily what the person approving had read: open a proposal in
/// one tab, edit it in another, approve the stale tab, and changes nobody saw
/// were authorized.
#[tokio::test]
async fn approving_a_revision_that_has_moved_is_refused() {
    let (state, principal, _, _, _) = fixture().await;
    let made = create(
        &state,
        &principal,
        a_schedule("Read in one tab", weekdays_at("08:30")),
    )
    .await
    .unwrap();
    let read = made.revision;

    // Edited somewhere else.
    let _ = super::schedules::update_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Json(a_schedule("Read in one tab", weekdays_at("23:30"))),
    )
    .await
    .unwrap();

    // The stale tab's approval names what it drew, and is refused.
    let refused = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(serde_json::from_value(serde_json::json!({ "revision": read })).unwrap()),
    )
    .await
    .expect_err("that is not what this schedule says any more");
    assert!(refused.message.contains("changed since you opened it"));

    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(!row.active, "and it stayed off");
    assert!(row.approved_at.is_none());

    // Reading it again and approving what it says now works.
    let Json(on) = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(serde_json::from_value(serde_json::json!({ "revision": row.revision })).unwrap()),
    )
    .await
    .expect("the revision in front of them");
    assert!(on.active);
}

/// **A pause that lands after the due list is read stops the run anyway.**
///
/// `schedules_due` is a snapshot. Between it returning and the claim, a pause
/// can land — and neither the claim nor the gate re-read the schedule, so one
/// more credential-bearing run started after somebody had turned it off. The
/// condition is in the insert, where it cannot be raced.
#[tokio::test]
async fn a_claim_does_not_land_for_a_schedule_that_has_just_been_paused() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Paused mid-pass").await;
    due_since(&state, &made.id, Utc::now()).await;
    let fire_at = clock_at(&state, &made.id).await.expect("armed");

    // What the sweep holds: a due row read a moment ago.
    let due = state.db.schedules_due(Utc::now(), 20).await.unwrap();
    assert_eq!(due.len(), 1, "it is due, which is the state under test");

    // The pause lands first.
    let _ = super::schedules::pause_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .unwrap();

    // The claim the sweep was about to make finds nothing to claim for.
    let taken = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            fire_at,
            due[0].revision,
            "cron",
            "claimed",
            None,
            true,
        )
        .await
        .unwrap();
    assert!(taken.is_none(), "no run starts after the pause");
    assert!(runs_of(&state, &made.id).await.is_empty());

    // A history line about the schedule is still recorded, because that is a
    // note rather than a run — and it is worth keeping whatever happened to
    // the schedule since.
    let noted = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            fire_at,
            due[0].revision,
            "cron",
            "missed",
            Some("Missed."),
            false,
        )
        .await
        .unwrap();
    assert!(noted.is_some());
}

/// And an edit between the snapshot and the claim does not run the version
/// nobody approved.
#[tokio::test]
async fn a_claim_does_not_land_for_a_revision_that_has_moved() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Edited mid-pass").await;
    let was = state.db.schedule(&made.id).await.unwrap().unwrap().revision;

    let _ = super::schedules::update_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Json(a_schedule("Edited mid-pass", weekdays_at("09:30"))),
    )
    .await
    .unwrap();

    let taken = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            was,
            "cron",
            "claimed",
            None,
            true,
        )
        .await
        .unwrap();
    assert!(taken.is_none(), "the revision the due list saw is gone");
}

/// **Blocker 1: a shared profile cannot rewrite an approved schedule.**
///
/// A writer of a shared profile — or an agent with Writer on it calling
/// `update_profile` — can change its instructions after somebody has
/// approved a schedule that uses it. The live profile was resolved at every
/// launch, so later runs executed the changed behaviour on the owner's
/// credentials. And no persona and no revision were stored at all, so there
/// was not even a check to sidestep.
#[tokio::test]
async fn a_profile_changed_after_approval_does_not_run() {
    let (state, principal, _, _, owner) = fixture().await;
    let profile = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Ada, the lead",
            "does": "Reads the dependency diff",
            "instructions": "Take only patch bumps. Never touch a major.",
            "placement": "new",
        }),
    )
    .await;

    let mut new = a_schedule("Runs as a profile", weekdays_at("08:30"));
    new.profile = Some(profile.clone());
    let made = create(&state, &principal, new).await.unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .unwrap();

    // The approved behaviour is stored, not referenced.
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    let approved = row.pins["persona"].as_str().unwrap_or_default().to_string();
    assert!(
        approved.contains("Never touch a major"),
        "the composed system prompt is what was approved: {approved}"
    );
    assert!(row.pins["profileFingerprint"].is_string());

    // Somebody with Writer changes what it does.
    assert!(
        state
            .roles
            .update(
                &owner,
                &profile,
                &serde_json::from_value(serde_json::json!({
                    "name": "Ada, the lead",
                    "does": "Reads the dependency diff",
                    "instructions": "Take every bump, including majors.",
                    "placement": "new",
                }))
                .unwrap(),
            )
            .await
            .expect("a writer may change a profile"),
        "the change landed, which is the state under test"
    );

    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    let claim = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap()
        .unwrap();
    crate::schedules::launch::start(&state, &row, &claim, crate::schedules::launch::Why::Clock)
        .await
        .expect("a refusal is an outcome");

    let run = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.state.is_terminal())
        .expect("it was recorded");
    assert_eq!(run.state, ScheduleRunState::Failed);
    assert!(
        run.detail
            .as_deref()
            .unwrap_or_default()
            .contains("has changed since this schedule was approved"),
        "it refuses and says what to do: {:?}",
        run.detail
    );

    // And the stored persona still says what was approved — the changed
    // instructions never reached it.
    assert!(!approved.contains("including majors"));
}

/// **Blocker 4: a scheduled run does not borrow the machine's git identity.**
///
/// Owning the local `repos` row says somebody connected it once; it says
/// nothing about whether their authorization on the git host is still good.
/// `credential_for` answers `None` for "we hold nothing for this person on
/// this host", and the launch path reads that as "use whatever credentials
/// the worker already has" — deliberate for an interactive session, and for
/// an unattended one it means a schedule keeps reaching private code under a
/// shared identity after the owner's own authorization is gone.
#[tokio::test]
async fn a_scheduled_run_is_refused_when_the_owner_holds_no_git_authorization() {
    let (state, principal, _, _, owner) = fixture().await;
    let repo = state
        .db
        .ensure_repo(
            "backend",
            // **https**, because that is the transport a credential of theirs
            // is carried on at all. The ssh form is refused one gate earlier
            // and for a different reason — see
            // `a_scheduled_run_will_not_reach_a_remote_over_the_machines_own_identity`.
            "https://github.com/acme/backend.git",
            Some("main"),
            None,
            &owner,
            None,
        )
        .await
        .unwrap();

    let mut new = a_schedule("Reaches a private remote", weekdays_at("08:30"));
    new.repo_id = Some(repo.id.clone());
    let made = create(&state, &principal, new).await.unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .unwrap();
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();

    // Nothing is held for this person on that host — which is exactly the
    // state a disconnected provider leaves behind.
    assert!(
        crate::api::credential_for_repo(&state, &org_of(&state).await, &repo, &owner, "test")
            .await
            .is_none(),
        "the vault holds nothing, which is the state under test"
    );

    let claim = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap()
        .unwrap();
    crate::schedules::launch::start(&state, &row, &claim, crate::schedules::launch::Why::Clock)
        .await
        .expect("a refusal is an outcome");

    let run = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.state.is_terminal())
        .expect("it was recorded");
    assert_eq!(run.state, ScheduleRunState::Failed);
    assert_eq!(run.error_code.as_deref(), Some("RepoAccessDenied"));
    assert!(
        run.detail
            .as_deref()
            .unwrap_or_default()
            .contains("no git authorization"),
        "{:?}",
        run.detail
    );
}

/// **Blocker 4, the half a held token hid: ssh never presents it.**
///
/// The old fence was `host_of(remote).is_some()` plus "do we hold a
/// credential", and both halves were wrong about the same remote.
/// `git@github.com:acme/backend.git` has a host, so the check ran; the owner
/// holds a GitHub token, so it passed — and then git reached that remote over
/// **ssh**, which never asks for a token. It authenticated with the machine's
/// key: shared by every session on the host, and still working long after the
/// owner's own authorization is gone. The gate said "authorized" about an
/// identity it had no say over.
///
/// So a transport that cannot carry the owner's identity is refused, token or
/// no token. This test holds one, which is what made the old check green.
#[tokio::test]
async fn a_scheduled_run_will_not_reach_a_remote_over_the_machines_own_identity() {
    let (state, principal, _, _, owner) = fixture().await;
    // Held, and current. This is the state the old check called authorized.
    state
        .vault
        .put(
            crate::vault::Key::of(&org_of(&state).await, crate::vault::GIT, "github", &owner),
            "gho_still_valid",
            "test",
        )
        .await
        .unwrap();
    let repo = state
        .db
        .ensure_repo(
            "backend",
            "git@github.com:acme/backend.git",
            Some("main"),
            None,
            &owner,
            None,
        )
        .await
        .unwrap();
    assert!(
        crate::api::credential_for_repo(&state, &org_of(&state).await, &repo, &owner, "test")
            .await
            .is_some(),
        "a token is held — the point is that ssh would not present it"
    );

    let mut new = a_schedule("Pulls over ssh", weekdays_at("08:30"));
    new.repo_id = Some(repo.id.clone());
    let made = create(&state, &principal, new).await.unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .unwrap();
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();

    let claim = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap()
        .unwrap();
    crate::schedules::launch::start(&state, &row, &claim, crate::schedules::launch::Why::Clock)
        .await
        .expect("a refusal is an outcome");

    let run = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.state.is_terminal())
        .expect("it was recorded");
    assert_eq!(run.state, ScheduleRunState::Failed);
    assert_eq!(run.error_code.as_deref(), Some("RepoAccessDenied"));
    let said = run.detail.as_deref().unwrap_or_default();
    assert!(
        said.contains("ssh") && said.contains("as the machine"),
        "it has to say which transport and why: {said:?}"
    );
}

/// **A local path needs no git host and is not asked for one.**
///
/// The fence is how git would *reach* the remote, which is what
/// [`crate::providers::transport_of`] answers. A path on the machine
/// authenticates nothing, so there is no identity to get wrong and no token
/// to ask for.
#[tokio::test]
async fn a_schedule_on_a_local_checkout_needs_no_git_authorization() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let repo = state
        .db
        .ensure_repo(
            "media-app",
            "/home/editor/media-app",
            Some("main"),
            None,
            &owner,
            None,
        )
        .await
        .unwrap();
    assert!(matches!(
        crate::providers::transport_of(&repo.remote),
        crate::providers::Transport::Local
    ));

    let mut new = a_schedule("A path on the machine", weekdays_at("08:30"));
    new.repo_id = Some(repo.id.clone());
    let made = create(&state, &principal, new).await.unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .unwrap();
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();

    let claim = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap()
        .unwrap();
    crate::schedules::launch::start(&state, &row, &claim, crate::schedules::launch::Why::Clock)
        .await
        .expect("it runs, or is refused for a reason of the fleet's");

    let run = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.state.is_terminal());
    // It may still be refused — this fixture's worker cannot clone — but
    // never for want of a git credential it does not need.
    if let Some(run) = run {
        assert_ne!(
            run.error_code.as_deref(),
            Some("RepoAccessDenied"),
            "a path on the machine was asked for a token: {:?}",
            run.detail
        );
    }
}

/// **Blocker 3: a schedule cannot be left to pick a subscription later.**
///
/// `pin_agent_account` is a `before insert` trigger that fills
/// `sessions.agent_account_id` from the owner's current default when it is
/// null. So a schedule approved while nothing was connected would later spend
/// whichever account turned up — one the gate never authorized and never
/// checked against its usage limit, because both checks sat behind "is there
/// an account pinned". And with no portable credential the launch falls
/// through to host-local authentication, which is the worker's identity.
///
/// Writing one down is still inert and still allowed: it is *activation* that
/// has to be able to name what it spends.
#[tokio::test]
async fn a_schedule_cannot_be_turned_on_without_a_subscription_to_spend() {
    let (state, principal, _, _, owner) = fixture().await;

    // Drafted with nothing connected. Allowed — the row does nothing.
    let id = ft_core::ScheduleId::new();
    super::schedules::write_one(
        &state,
        &org_of(&state).await,
        &owner,
        &owner,
        &id,
        a_schedule("Nothing to spend", weekdays_at("08:30")),
        true,
    )
    .await
    .expect("a draft needs no subscription");
    let drafted = state.db.schedule(&id).await.unwrap().unwrap();
    assert!(
        drafted.pins["accountId"].is_null(),
        "nothing resolved, which is the state under test"
    );
    // Nothing records *whether* one is needed: it is the spec's engine that
    // says so, every time it is asked.
    assert!(
        crate::api::schedules::engine_of(&drafted.spec).needs_credential(),
        "the engine this would run is one that spends a subscription"
    );

    // Turning it on cannot be.
    let refused = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .expect_err("there is nothing for it to spend");
    assert!(matches!(refused.code, ErrorCode::InvalidRequest));
    assert!(
        refused.message.contains("no connected"),
        "and it says what to do: {}",
        refused.message
    );
    assert!(
        !state.db.schedule(&id).await.unwrap().unwrap().active,
        "and it stayed off"
    );

    // Connect one, and approving fixes it onto the row rather than leaving a
    // null for the trigger to fill.
    let account = the_owners_subscription(&state, &owner).await;
    let Json(on) = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .expect("now it can say what it spends");
    assert!(on.active);
    let fixed = state.db.schedule(&id).await.unwrap().unwrap();
    assert_eq!(
        fixed.pins["accountId"],
        serde_json::json!(account),
        "pinned at approval, which is when somebody was present to decide"
    );
}

/// **Blocker 6: an approval that is refused changes nothing.**
///
/// Resolving the subscription ran *before* the revision was compared, and it
/// wrote through a statement with no revision condition of its own — so
/// approving a stale tab was refused, correctly, after it had already written
/// a pin. And what it wrote was the whole `pins` object as the handler had
/// read it, which could put a snapshot from before somebody's edit over the
/// top of that edit.
///
/// One statement now does the condition, the approval and the subscription.
#[tokio::test]
async fn an_approval_of_a_stale_revision_writes_nothing() {
    let (state, principal, _, _, owner) = fixture().await;

    // **Drafted while nothing of that engine's was connected**, which is the
    // sequence where approval is the moment a subscription gets resolved: a
    // draft may have no pin, and turning it on may not.
    let mut new = a_schedule("Edited in another tab", weekdays_at("08:30"));
    new.agent = Agent::Codex;
    let made = create(&state, &principal, new).await.unwrap();
    let before = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(before.pins["accountId"].is_null());

    // Somebody edits it, which bumps the revision and clears the approval.
    // Still nothing connected, so the pin is still unwritten.
    let mut edit = a_schedule("Edited in another tab", weekdays_at("09:30"));
    edit.agent = Agent::Codex;
    super::schedules::write_one(
        &state,
        &org_of(&state).await,
        &owner,
        &owner,
        &made.id,
        edit,
        false,
    )
    .await
    .unwrap();
    let edited = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(edited.revision > before.revision, "the edit landed");
    assert!(edited.pins["accountId"].is_null());

    // And now one is connected, and is the default — so approval has a
    // subscription to resolve and record, which is what it used to do before
    // it compared the revision.
    let codex = a_subscription(&state, &owner, "a_codex", Agent::Codex).await;
    sqlx::query("UPDATE agent_accounts SET is_default = true WHERE id = $1")
        .bind(&codex)
        .execute(state.db.pool())
        .await
        .unwrap();
    assert!(
        super::accounts::default_account(&state.db, &owner, Agent::Codex)
            .await
            .unwrap()
            .is_some(),
        "there is one to resolve, which is the state under test"
    );

    // The stale tab approves what it was showing.
    let refused = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(super::schedules::Reviewed {
            revision: Some(before.revision),
        }),
    )
    .await
    .expect_err("the revision it read is not the one on the row");
    assert!(
        refused.message.contains("changed since you opened it"),
        "{}",
        refused.message
    );

    let after = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(
        after.pins["accountId"].is_null(),
        "a refused approval wrote a subscription anyway: {:?}",
        after.pins["accountId"]
    );
    assert!(after.approved_at.is_none(), "and it is still not approved");
    assert_eq!(
        after.revision, edited.revision,
        "and the edit is still the current revision"
    );
    // Nothing at all: the whole object, not only the field approval resolves.
    // What used to be written back was the caller's own earlier copy of it.
    assert_eq!(after.pins, edited.pins);
    assert_eq!(after.spec, edited.spec);
}

/// **And the gate refuses a run whose pin is missing**, whatever let it
/// through — a row written by an older build, or an edit that cleared it.
/// Defence in depth: the pin being there is checked where it is used, not
/// only where it is written.
#[tokio::test]
async fn a_run_whose_schedule_names_no_subscription_is_not_launched() {
    let (state, principal, _, _, owner) = fixture().await;
    let made = armed(&state, &principal, "Had one once").await;

    // Clear the pin the way nothing in the product does, which is the point.
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    let mut pins = row.pins.clone();
    pins.as_object_mut()
        .unwrap()
        .insert("accountId".into(), serde_json::Value::Null);
    sqlx::query("UPDATE schedules SET pins = $2 WHERE id = $1")
        .bind(made.id.as_str())
        .bind(&pins)
        .execute(state.db.pool())
        .await
        .unwrap();
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();

    let claim = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap()
        .unwrap();
    crate::schedules::launch::start(&state, &row, &claim, crate::schedules::launch::Why::Clock)
        .await
        .expect("a refusal is an outcome");

    let run = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.state.is_terminal())
        .expect("it was recorded");
    assert_eq!(
        run.state,
        ScheduleRunState::Failed,
        "the schedule is wrong, not the fleet"
    );
    assert!(
        run.detail
            .as_deref()
            .unwrap_or_default()
            .contains("subscription"),
        "{:?}",
        run.detail
    );
    let _ = owner;
}

/// **Blocker 2: an unset control must not be filled from a later preference.**
///
/// `carry_preferences` fills any unset control from what that person was last
/// working with. So a Codex schedule approved with no sandbox, and then an
/// unrelated interactive session where they pick *Everything*, used to launch
/// with no filesystem fence at all — unattended, on their credentials. The
/// claim that "the `carry_preferences` trap is closed" was not true.
///
/// Closed by shutting the channel rather than racing to fill every field:
/// a scheduled launch reads no remembered settings, so an unset control falls
/// to the agent's own default, which is fixed and documented.
#[tokio::test]
async fn a_scheduled_launch_inherits_nothing_a_person_picked_later() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);

    // What they were last working with, as the interactive path remembers it.
    sqlx::query(
        "INSERT INTO agent_control_preferences (user_id, org_id, agent, kind, value) \
         SELECT u.id, m.org_id, 'Codex', 'sandbox', 'everything' \
           FROM users u JOIN memberships m ON m.user_id = u.id WHERE u.id = $1",
    )
    .bind(&owner)
    .execute(state.db.pool())
    .await
    .unwrap();
    assert!(
        !state
            .db
            .preferred_controls(&owner, Agent::Codex)
            .await
            .unwrap()
            .is_empty(),
        "the preference is there to be inherited, which is the state under test"
    );

    // A person's own session does inherit it — that behaviour is the point of
    // it and somebody is present.
    let mine = super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "prompt": "mine",
            "hostId": host.id.as_str(),
            "agent": "Codex",
        }))
        .unwrap(),
        super::sessions::Launch::default(),
    )
    .await
    .expect("a person's own session starts");
    let _ = mine;

    // A scheduled one does not.
    let mut new = a_schedule("Unattended", weekdays_at("08:30"));
    new.agent = Agent::Codex;
    let made = create(&state, &principal, new).await.unwrap();
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();

    assert_eq!(
        row.pins["settings"]["sandbox"],
        serde_json::json!("workspace+network"),
        "the fence is pinned rather than left to be filled in later"
    );
    assert_eq!(
        row.pins["settings"]["mode"],
        serde_json::json!("never"),
        "and the mode is the word this engine knows, not the other one's"
    );

    let spec = crate::schedules::launch::spec_of(&row).expect("it reads back as a launch");
    assert_eq!(spec.settings.sandbox.as_deref(), Some("workspace+network"));
}

/// **Blocker 1: an approved skill that can no longer be delivered stops the
/// run, rather than being quietly left out of it.**
///
/// Three things lined up. `pin_versions` inserts `SELECT … WHERE v.id = $2
/// AND {visible}`, so a version whose skill has moved out of the owner's
/// reach writes no row and answers `Ok(())`. The gate asked only whether the
/// `skill_versions` row still existed, which it does. And the launch logged
/// both the pinning and the bundle read and carried on. A safety skill whose
/// visibility was taken away therefore produced a run that reached `running`
/// with **no skills at all** and reported success.
///
/// Asserted on the frame: the point is not only that the run failed, it is
/// that **nothing reached the machine**. A workspace created and then found
/// to be missing its skills is a workspace that already ran.
#[tokio::test]
async fn an_approved_skill_that_cannot_be_delivered_stops_the_run() {
    let (state, principal, host, ready, owner, created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let skill = a_skill(&state, &owner, "safety-rails").await;

    let mut new = a_schedule("Reads a safety skill", weekdays_at("08:30"));
    new.skills = Some(vec![skill.clone()]);
    let made = create(&state, &principal, new).await.unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .expect("it activates");

    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    let approved: Vec<String> =
        serde_json::from_value(row.pins["skillVersionIds"].clone()).unwrap();
    assert_eq!(approved.len(), 1, "the version is pinned: {:?}", row.pins);

    // **Its visibility is taken away** — filed where this person cannot
    // reach it. The `skill_versions` row is untouched, which is why the
    // existence check passed.
    let (them, _) = somebody_elses_repository(&state, "ana").await;
    sqlx::query(
        "UPDATE skills SET path = ('u.' || (SELECT slug FROM principals WHERE id = $2) \
                                  || '.' || $1)::ltree WHERE id = $1",
    )
    .bind(&skill)
    .bind(&them)
    .execute(state.db.pool())
    .await
    .unwrap();
    assert!(
        !state
            .skills
            .undeliverable(&owner, &approved)
            .await
            .unwrap()
            .is_empty(),
        "it can no longer be delivered, which is the state under test"
    );

    let claim = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap()
        .unwrap();
    crate::schedules::launch::start(&state, &row, &claim, crate::schedules::launch::Why::Clock)
        .await
        .expect("a refusal is an outcome");

    let run = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.state.is_terminal())
        .expect("it was recorded");
    assert_eq!(run.state, ScheduleRunState::Failed);
    assert!(
        run.detail
            .as_deref()
            .unwrap_or_default()
            .contains("can no longer be read"),
        "{:?}",
        run.detail
    );
    // Nothing was handed over at all.
    assert!(
        created.lock().unwrap().is_empty(),
        "a workspace was created for a run that was approved to read a skill it cannot read"
    );
}

/// **Blocker B: a skill that cannot be pinned to a version stops the
/// approval, rather than pinning none.**
///
/// `current_versions` was read with `unwrap_or_default()`, so a query that
/// failed — or a selection naming a skill with no current version — pinned
/// *no* versions. Approval succeeded, the gate's "every approved version can
/// still be delivered" was vacuously true of nothing, and the worker received
/// zero skills with nothing anywhere saying so.
///
/// A skill whose only version is held for review is the state that reproduces
/// it without reaching into the database: it is real, it is selectable, and
/// it has nothing to pin.
#[tokio::test]
async fn a_skill_with_no_version_to_pin_stops_the_approval() {
    let (state, principal, _, _, owner) = fixture().await;
    let skill = a_skill(&state, &owner, "safety-rails").await;

    // Its current version taken away, which is what a held or deleted
    // version leaves behind.
    sqlx::query("UPDATE skills SET current_version_id = NULL WHERE id = $1")
        .bind(&skill)
        .execute(state.db.pool())
        .await
        .unwrap();

    let mut new = a_schedule("Reads a safety skill", weekdays_at("08:30"));
    new.skills = Some(vec![skill]);
    let refused = create(&state, &principal, new)
        .await
        .expect_err("a schedule cannot be approved to read something it cannot pin");
    assert!(
        refused.message.contains("cannot be pinned to a version"),
        "{}",
        refused.message
    );
}

/// **And two approved skills may not want the same folder.**
///
/// A bundle is written under its skill's *current* name, so renaming one
/// approved skill to match another leaves two bundles in the frame — the
/// count is satisfied, because nothing was lost on the way — and one folder
/// on the worker. Only one of them is ever read.
///
/// **Renamed by case**, which is the shape the database permits: the unique
/// index is `(org_id, subpath(path, 0, 2), name)` and does not fold case, so
/// two skills in one person's space may be `house-style` and `House-Style`.
/// They are two folders on Linux and one on a Mac — which is why the check
/// folds case, and why a guarantee that held only on Linux would not be one.
/// The same collision across two spaces, a personal skill and a directory's,
/// needs no rename at all.
#[tokio::test]
async fn two_approved_skills_that_want_one_folder_stop_the_run() {
    let (state, principal, host, ready, owner, created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let account = a_subscription(&state, &owner, "a_claude", Agent::ClaudeCode).await;
    let one = a_skill(&state, &owner, "house-style").await;
    let two = a_skill(&state, &owner, "safety-rails").await;

    let mut new = a_schedule("Reads two skills", weekdays_at("08:30"));
    new.skills = Some(vec![one, two.clone()]);
    new.account_id = Some(account);
    let made = create(&state, &principal, new).await.unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .expect("two differently-named skills approve cleanly");

    // **Renamed afterwards**, which is the whole of it: approval saw two
    // names and the launch sees one.
    sqlx::query("UPDATE skills SET name = 'House-Style' WHERE id = $1")
        .bind(&two)
        .execute(state.db.pool())
        .await
        .unwrap();

    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    let claim = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap()
        .unwrap();
    crate::schedules::launch::start(&state, &row, &claim, crate::schedules::launch::Why::Clock)
        .await
        .expect("a refusal is an outcome");

    let run = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.state.is_terminal())
        .expect("it was recorded");
    assert!(
        run.detail
            .as_deref()
            .unwrap_or_default()
            .contains("one folder on the machine"),
        "{:?}",
        run.detail
    );
    assert!(
        created.lock().unwrap().is_empty(),
        "a run went to the worker with two skills that would have been one"
    );
}

/// **And the ordinary case still carries its skills to the worker.**
///
/// The other half of failing closed: a count that has to match is a count
/// that can be wrong in the other direction too, and a run approved with one
/// skill has to arrive with it.
#[tokio::test]
async fn a_scheduled_run_is_handed_the_skills_it_was_approved_with() {
    let (state, principal, host, ready, owner, created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let skill = a_skill(&state, &owner, "house-style").await;
    // One with a credential in the vault: `the_owners_subscription` is enough
    // to approve against and not enough to start on, because `accounts::pin`
    // refuses an account whose credential is host-local.
    let account = a_subscription(&state, &owner, "a_claude", Agent::ClaudeCode).await;

    let mut new = a_schedule("Reads one skill", weekdays_at("08:30"));
    new.skills = Some(vec![skill]);
    new.account_id = Some(account);
    let made = create(&state, &principal, new).await.unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .expect("it activates");

    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    let claim = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap()
        .unwrap();
    crate::schedules::launch::start(&state, &row, &claim, crate::schedules::launch::Why::Clock)
        .await
        .expect("it launches");

    // Said before the frame is read, because "no frame" and "a frame with no
    // skills" are two different failures and the detail is what tells them
    // apart.
    if let Some(stopped) = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.state.is_terminal())
    {
        panic!(
            "it was stopped instead: {:?} {:?}",
            stopped.state, stopped.detail
        );
    }

    let frame = handed_to_worker(&created).await;
    assert_eq!(frame.skills.len(), 1, "the approved skill crossed over");
    assert_eq!(frame.skills[0].name, "house-style");
}

/// Start a new workspace as a profile scoped to `house-style`, and answer with
/// the skills the worker was handed.
///
/// `changelog` is also in the owner's library and deliberately outside that
/// scope: it is the skill somebody switches on in the composer for one run.
/// `sent` is what arrived in `skills` — `None` for a caller that sends no list
/// at all, which is not the same request as an empty one.
///
/// Read off the frame rather than out of `skill_pins`, because a pin written
/// and a bundle delivered are different things and this feature is about the
/// second.
async fn started_as_a_scoped_profile(sent: Option<Vec<&str>>) -> Vec<String> {
    let (state, _principal, host, ready, owner, created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;

    let scoped = a_skill(&state, &owner, "house-style").await;
    let extra = a_skill(&state, &owner, "changelog").await;

    let profile = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Quick Fixes",
            "does": "Fixes the small thing",
            "placement": "new",
            "agent": "ClaudeCode",
            "skillScope": [scoped.clone()],
        }),
    )
    .await;
    /* **Read back, because the key is camelCase and a wrong one is silent.**
    `NewRole` renames its fields, so `skill_scope` here deserialises to an
    empty scope — the profile saves, nothing errors, and every assertion
    below passes for the wrong reason. Asserted rather than trusted: it is
    the same shape of fault as the `defaultIn` ids-for-slugs one these
    fixtures already carry a note about. */
    let saved = state
        .roles
        .one(&owner, &profile, crate::access::Level::Viewer)
        .await
        .unwrap()
        .expect("the profile that was just saved");
    assert_eq!(
        saved.skill_scope,
        vec![scoped.clone()],
        "the fixture's scope landed"
    );

    let mut req = serde_json::json!({
        "prompt": "fix the small thing",
        "hostId": host.id.as_str(),
        "agent": "ClaudeCode",
        "profile": profile,
    });
    if let Some(sent) = sent {
        let ids: Vec<String> = sent
            .iter()
            .map(|name| {
                if *name == "house-style" {
                    scoped.clone()
                } else {
                    extra.clone()
                }
            })
            .collect();
        req["skills"] = serde_json::json!(ids);
    }

    super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(req).unwrap(),
        super::sessions::Launch::default(),
    )
    .await
    .expect("a session starts as a profile");

    let frame = handed_to_worker(&created).await;
    frame.skills.iter().map(|s| s.name.clone()).collect()
}

/// **The reported bug.** "When I select an agent profile in the composer, and
/// I open the skills, it only displays the skills of the agent profile /
/// team. Which means I am not allowed to add additional skills at launchtime."
///
/// Half of that was the composer, which built its list out of `skill_scope`
/// alone. The other half was here: this path resolved the profile and dropped
/// `req.skills` on the floor, so even a client that *did* send an extra skill
/// got the profile's set and nothing else. `start_another_agent` has honoured
/// a handed list since the delegation work — this path kept its own copy of
/// that decision with the first arm missing, so the same request meant two
/// different things depending on whether the workspace already existed.
#[tokio::test]
async fn a_profile_takes_the_extra_skill_it_was_handed() {
    let handed = started_as_a_scoped_profile(Some(vec!["house-style", "changelog"])).await;
    assert!(
        handed.iter().any(|n| n == "house-style"),
        "the profile's own skill is still delivered: {handed:?}"
    );
    assert!(
        handed.iter().any(|n| n == "changelog"),
        "and the one switched on for this run alone arrives with it: {handed:?}"
    );
}

/// **The second live bug, which is the same arm.** The switch beside one of a
/// profile's own skills was drawn, it moved, and nothing downstream read it —
/// so unticking a profile's skill in the composer did nothing at all, however
/// plainly the menu said otherwise.
#[tokio::test]
async fn a_profile_skill_switched_off_is_not_delivered() {
    let handed = started_as_a_scoped_profile(Some(vec!["changelog"])).await;
    assert!(
        !handed.iter().any(|n| n == "house-style"),
        "switched off before sending, so it does not arrive: {handed:?}"
    );
    assert!(
        handed.iter().any(|n| n == "changelog"),
        "and what was left on does: {handed:?}"
    );
}

/// **Absent is not empty, and this is the arm that keeps it that way.** A
/// caller that names a profile and sends no list — a schedule, the API, any
/// client with no picker on screen — still gets the profile's own resolved
/// set. Honouring a list is only safe while "no list" remains a different
/// request; collapse the two and every one of those callers starts with
/// nothing.
#[tokio::test]
async fn a_profile_with_no_list_beside_it_resolves_its_own() {
    let handed = started_as_a_scoped_profile(None).await;
    assert!(
        handed.iter().any(|n| n == "house-style"),
        "the profile resolved its own set: {handed:?}"
    );
    assert!(
        !handed.iter().any(|n| n == "changelog"),
        "and nothing outside it came along: {handed:?}"
    );
}

/// **An empty list is a decision**, as `SkillsSource` already held for the
/// other placement: everything switched off before sending starts a session
/// that reads none of it, rather than falling through to the defaults.
#[tokio::test]
async fn an_empty_list_beside_a_profile_delivers_none_of_it() {
    let handed = started_as_a_scoped_profile(Some(vec![])).await;
    assert!(
        !handed
            .iter()
            .any(|n| n == "house-style" || n == "changelog"),
        "{handed:?}"
    );
}

/// **The second fence, asked of the launch rather than of the gate.**
///
/// The gate refuses a schedule whose approved versions cannot be delivered,
/// and a gate is a predicate — it can be wrong about a case nobody thought
/// of, and two of those are already in the history here: a version whose blob
/// has gone, and two skills that cannot both be written because a bundle's
/// folder is its name. So the launch counts what it actually has against what
/// it was approved to have, which does not depend on knowing in advance how
/// it could come up short.
///
/// Nothing reaches the worker: the count is taken before `CreateWorkspace` is
/// queued.
#[tokio::test]
async fn a_launch_approved_against_named_versions_will_not_start_with_fewer() {
    let (state, _principal, host, ready, owner, created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;

    let refused = super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "prompt": "read the safety rails",
            "hostId": host.id.as_str(),
            "agent": "ClaudeCode",
        }))
        .unwrap(),
        super::sessions::Launch {
            // Approved against a version that is not there — which is what a
            // deleted skill, a revoked share and a lost blob all look like by
            // the time this runs.
            skill_versions: Some(vec!["skv_01gone".into()]),
            inherit_settings: false,
            ..Default::default()
        },
    )
    .await
    .expect_err("a run approved to read something it cannot read does not start");
    assert!(
        refused.message.contains("approved to read"),
        "{}",
        refused.message
    );
    assert!(
        created.lock().unwrap().is_empty(),
        "a workspace was created for a run that could not be given what it was approved"
    );
}

/// Long enough for a teardown frame to arrive, if one was sent.
///
/// **`fleet.send` queues**, so reading the capture the instant `owed` returns
/// reads an empty list whether or not anything was destroyed — which is how
/// the first version of these assertions passed against the very bug they
/// were written for. The positive case waits for a frame; the negative ones
/// have to wait too, or they assert nothing.
async fn let_a_teardown_arrive() {
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
}

/// **A scheduled teardown of a place whose agent has already ended.**
///
/// `destroy_as` has two callers since the schedules work: the endpoint, and
/// `settle::delete_workspace`, where a scheduled run tears down the workspace
/// it made as the schedule's owner. The status gate was in front of both — and
/// nothing about a scheduled teardown stops the agent from having ended on its
/// own first, because `classify` asks git what is in the workspace and never
/// looks at a status. So the sweep would ask for the teardown, be told "already
/// ended", put the claim back and write *The workspace could not be deleted:
/// already ended* on the run, every pass, for ever — a schedule quietly
/// accumulating undeletable workspaces, which is the reported defect with
/// nobody pressing a button.
///
/// The authorization is the endpoint's, unchanged: a real `User` row,
/// `session_to_work_in`, then `may_share` on the place.
#[tokio::test]
async fn a_scheduled_teardown_is_not_refused_by_an_agent_that_already_ended() {
    let (state, principal, host, ready, owner, _created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    let (schedule, session) = a_run_awaiting_teardown(&state, &principal, &host, &owner).await;

    // The agent ends on its own before the teardown it is owed comes round.
    state
        .fleet
        .set_status(&session, ft_core::SessionStatus::Ended, None)
        .await;

    // And the words arrive, which is what releases the deferral.
    state
        .db
        .record_proposal(&session, "Bumped four patch versions", "")
        .await
        .unwrap();
    crate::schedules::settle::owed(&state, Utc::now())
        .await
        .unwrap();

    assert!(
        state.db.session(&session).await.unwrap().is_none(),
        "the place was finished, so ending it is the row going"
    );
    let row = runs_of(&state, &schedule)
        .await
        .into_iter()
        .next()
        .expect("the run is there");
    assert!(
        !row.workspace_kept,
        "the teardown is not still owed: {:?}",
        row.detail
    );
    assert!(
        !row.detail
            .as_deref()
            .unwrap_or_default()
            .contains("could not be deleted"),
        "and nothing is recorded as a failure: {:?}",
        row.detail
    );
}

/// A clean run that has settled and is still owed its teardown.
///
/// The window the deferral opens: the state is `finished`, the outcome is
/// `clean`, the workspace is standing, and `settle::owed` is going to delete
/// it as soon as the agent's summary lands.
async fn a_run_awaiting_teardown(
    state: &AppState,
    principal: &crate::auth::Principal,
    host: &Host,
    owner: &str,
) -> (ft_core::ScheduleId, ft_core::SessionId) {
    // **With a repository**, because `deleteCleanRuns` is false without one:
    // nothing is checked out, so git cannot say what a run left and nothing
    // is ever deleted. A schedule with no repository has no teardown to
    // defer, which is also why the first version of this fixture tested
    // nothing at all.
    let repo = state
        .db
        .ensure_repo(
            "acme/web",
            "https://example.test/acme/web.git",
            Some("main"),
            None,
            owner,
            None,
        )
        .await
        .unwrap();
    let mut new = a_schedule("Tidies up after itself", weekdays_at("08:30"));
    new.repo_id = Some(repo.id.clone());
    let made = create(state, principal, new).await.unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .expect("it activates");
    assert!(
        state
            .db
            .schedule(&made.id)
            .await
            .unwrap()
            .unwrap()
            .delete_clean_runs,
        "a clean run's workspace is deleted, which is the teardown being tested"
    );

    let session = super::sessions::create_session_as(
        state.clone(),
        org_of(state).await,
        owner.to_string(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "prompt": "a clean run",
            "hostId": host.id.as_str(),
        }))
        .unwrap(),
        super::sessions::Launch::default(),
    )
    .await
    .expect("a workspace");

    let run = ft_core::ScheduleRunId::new();
    state
        .db
        .claim_run(
            &run,
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap();
    state
        .db
        .run_launched(&run, &session.id, &host.name)
        .await
        .unwrap();
    // Handed back with no summary yet, which is the state that settles
    // immediately and defers the teardown.
    state
        .fleet
        .set_status(&session.id, ft_core::SessionStatus::HandedBack, None)
        .await;
    crate::schedules::settle::pass(state, Utc::now())
        .await
        .unwrap();

    let settled = runs_of(state, &made.id)
        .await
        .into_iter()
        .find(|r| r.id == run)
        .expect("the run is there");
    assert_eq!(
        settled.outcome,
        Some(ft_core::schedule::Outcome::Clean),
        "{settled:?}"
    );
    assert!(settled.workspace_kept, "the teardown is still owed");
    (made.id, session.id)
}

/// **Blocker A: a deferred teardown does not destroy work somebody resumed.**
///
/// Deferring the teardown until the agent's own summary arrives was the right
/// half of settling a run promptly — deleting the workspace takes the session
/// with it, and with it the words. But a deferral is a window, and a window
/// is a thing somebody can walk into: open the workspace, start working, and
/// a teardown decided a minute ago destroys work that did not exist when it
/// was decided. `destroy_as` ends in `git worktree remove --force`.
///
/// Asserted on the frame the worker receives, because that is the thing that
/// deletes the files. The reviewer reproduced `Destroy` sent to a `Working`
/// session.
#[tokio::test]
async fn a_resumed_workspace_is_not_destroyed_by_a_deferred_teardown() {
    let (state, principal, host, ready, owner, _created, frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    let (schedule, session) = a_run_awaiting_teardown(&state, &principal, &host, &owner).await;

    // **Somebody picks the workspace up** and starts working in it, which is
    // the whole of the report.
    state
        .fleet
        .set_status(&session, ft_core::SessionStatus::Working, None)
        .await;
    // And the summary lands, which is what used to release the teardown.
    state
        .db
        .record_proposal(&session, "Bumped four patch versions", "")
        .await
        .unwrap();

    crate::schedules::settle::owed(&state, Utc::now())
        .await
        .unwrap();
    let_a_teardown_arrive().await;

    assert!(
        frames.destroyed.lock().unwrap().is_empty(),
        "a workspace somebody was working in was sent to be destroyed"
    );
    let row = runs_of(&state, &schedule)
        .await
        .into_iter()
        .next()
        .expect("the run is there");
    assert!(row.workspace_kept, "and the row still says it has one");
    assert!(
        row.detail
            .as_deref()
            .unwrap_or_default()
            .contains("opened again"),
        "and says why it was kept: {:?}",
        row.detail
    );

    // **Abandoned, not deferred again.** Handing back a second time must not
    // hand the teardown a second chance: whether somebody's work survives
    // cannot depend on whether they were mid-turn when a sweep ran.
    state
        .fleet
        .set_status(&session, ft_core::SessionStatus::HandedBack, None)
        .await;
    crate::schedules::settle::owed(&state, Utc::now())
        .await
        .unwrap();
    let_a_teardown_arrive().await;
    assert!(
        frames.destroyed.lock().unwrap().is_empty(),
        "the teardown came back for a workspace it had already given up on"
    );
}

/// **A1: a teardown given up on stays given up on, with no summary.**
///
/// The teardown and the summary were one query with an `OR`, and only the
/// teardown half asked whether it had been abandoned. So a run whose summary
/// never arrived came back through `summary IS NULL` however firmly the
/// teardown had been given up on — and the sweep after that deleted the
/// workspace the sweep before it had decided to keep.
///
/// **No summary ever arrives here**, which is the case the `OR` let through.
/// `describe()` is the agent's courtesy, not a guarantee: an agent killed
/// between handing back and writing its title leaves `proposed_title` null
/// for good.
#[tokio::test]
async fn a_teardown_given_up_on_does_not_return_through_the_summary() {
    let (state, principal, host, ready, owner, _created, frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    let (schedule, session) = a_run_awaiting_teardown(&state, &principal, &host, &owner).await;

    // Somebody picks the workspace up, and the grace runs out with no
    // summary — so the teardown is decided on rather than deferred again,
    // and the decision is to keep it.
    state
        .fleet
        .set_status(&session, ft_core::SessionStatus::Working, None)
        .await;
    let past_the_grace = Utc::now() + super::super::schedules::SUMMARY_GRACE * 2;
    crate::schedules::settle::owed(&state, past_the_grace)
        .await
        .unwrap();
    let_a_teardown_arrive().await;
    assert!(frames.destroyed.lock().unwrap().is_empty());
    let given_up_on = runs_of(&state, &schedule)
        .await
        .into_iter()
        .next()
        .expect("the run is there");
    assert!(
        given_up_on
            .detail
            .as_deref()
            .unwrap_or_default()
            .contains("opened again"),
        "the teardown has to have been given up on for this test to be about          anything: {:?}",
        given_up_on.detail
    );
    assert!(given_up_on.summary.is_none(), "and no summary ever arrived");

    // **And the work is handed back**, which is the state a teardown acts on.
    // Nothing here is new information: the decision was taken above.
    state
        .fleet
        .set_status(&session, ft_core::SessionStatus::HandedBack, None)
        .await;
    crate::schedules::settle::owed(&state, past_the_grace + chrono::TimeDelta::minutes(10))
        .await
        .unwrap();
    let_a_teardown_arrive().await;

    assert!(
        frames.destroyed.lock().unwrap().is_empty(),
        "a teardown that had been given up on came back through the summary"
    );
    let row = runs_of(&state, &schedule)
        .await
        .into_iter()
        .next()
        .expect("the run is there");
    assert!(row.workspace_kept, "and the workspace is still its own");
}

/// **A2: resuming during the git round trip loses the claim, not the work.**
///
/// The guard read the session, then asked the machine what was in the
/// workspace, then deleted — and that middle step is a network call. Somebody
/// resuming inside it was past the read and invisible to the delete.
///
/// Reproduced by resuming *while* `Summarize` is being answered: the fixture
/// worker holds that answer until the session has moved.
#[tokio::test]
async fn resuming_while_git_is_being_asked_keeps_the_workspace() {
    let (state, principal, host, ready, owner, _created, frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    let (schedule, session) = a_run_awaiting_teardown(&state, &principal, &host, &owner).await;
    state
        .db
        .record_proposal(&session, "Bumped four patch versions", "")
        .await
        .unwrap();

    // **Somebody opens the workspace while git is being asked about it.**
    // The fixture worker runs this to completion before it answers
    // `Summarize`, which is the one instant the old guard could not see: past
    // its read of the session and before its delete. Awaited rather than
    // spawned — the status has to have *moved* by the time the answer goes
    // back, and a sleep long enough to assume that is the next intermittency.
    {
        let state = state.clone();
        let session = session.clone();
        frames
            .before_answering
            .lock()
            .unwrap()
            .replace(Box::new(move || {
                let state = state.clone();
                let session = session.clone();
                Box::pin(async move {
                    state
                        .fleet
                        .set_status(&session, ft_core::SessionStatus::Working, None)
                        .await;
                })
                    as std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
            }));
    }

    crate::schedules::settle::owed(&state, Utc::now())
        .await
        .unwrap();
    let_a_teardown_arrive().await;

    assert!(
        frames.destroyed.lock().unwrap().is_empty(),
        "somebody resumed during the git round trip and the delete went anyway"
    );
    let row = runs_of(&state, &schedule)
        .await
        .into_iter()
        .next()
        .expect("the run is there");
    assert!(row.workspace_kept);
}

/// **A3: a second agent in the workspace is the one doing the work.**
///
/// The guard asked about the scheduled session, which is still handed back —
/// because the person who opened the workspace started a *second* agent in
/// it, which is what opening a finished run and picking the work up does.
/// Tearing the workspace down takes that sibling with it.
#[tokio::test]
async fn a_working_second_agent_keeps_the_workspace() {
    let (state, principal, host, ready, owner, _created, frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    let (schedule, session) = a_run_awaiting_teardown(&state, &principal, &host, &owner).await;
    state
        .db
        .record_proposal(&session, "Bumped four patch versions", "")
        .await
        .unwrap();

    // A second agent in the same workspace, working. The scheduled session is
    // left exactly where the run left it.
    let workspace = state
        .db
        .session(&session)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .expect("the run has a workspace");
    let sibling = super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "prompt": "picking this up",
            "agent": "ClaudeCode",
            "workspaceId": workspace.as_str(),
        }))
        .unwrap(),
        super::sessions::Launch::default(),
    )
    .await
    .expect("a second agent in the workspace");
    state
        .fleet
        .set_status(&sibling.id, ft_core::SessionStatus::Working, None)
        .await;
    assert_eq!(
        state.db.session(&session).await.unwrap().unwrap().status,
        ft_core::SessionStatus::HandedBack,
        "the scheduled session is where the run left it, which is the point"
    );

    crate::schedules::settle::owed(&state, Utc::now())
        .await
        .unwrap();
    let_a_teardown_arrive().await;

    assert!(
        frames.destroyed.lock().unwrap().is_empty(),
        "a workspace with a working second agent in it was sent to be destroyed"
    );
    let row = runs_of(&state, &schedule)
        .await
        .into_iter()
        .next()
        .expect("the run is there");
    assert!(row.workspace_kept);
}

/// **And work that appeared while the teardown waited keeps the workspace.**
///
/// The other half of re-reading the state rather than the record: a run that
/// settled clean is clean *as it ended*, and the deferral means that is a
/// minute old. Somebody who opened the workspace, wrote a file and closed it
/// again leaves a session that is handed back and a checkout that is not
/// clean, and the recorded outcome cannot tell the difference.
#[tokio::test]
async fn a_workspace_with_new_work_in_it_survives_a_deferred_teardown() {
    let (state, principal, host, ready, owner, _created, frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    let (schedule, session) = a_run_awaiting_teardown(&state, &principal, &host, &owner).await;

    // What git sees now: a file nobody committed.
    {
        let mut sees = frames.sees.lock().unwrap();
        sees[0].summary.uncommitted = 2;
    }
    state
        .db
        .record_proposal(&session, "Bumped four patch versions", "")
        .await
        .unwrap();

    crate::schedules::settle::owed(&state, Utc::now())
        .await
        .unwrap();
    let_a_teardown_arrive().await;

    assert!(
        frames.destroyed.lock().unwrap().is_empty(),
        "a workspace with uncommitted work in it was sent to be destroyed"
    );
    let row = runs_of(&state, &schedule)
        .await
        .into_iter()
        .next()
        .expect("the run is there");
    assert!(
        row.detail
            .as_deref()
            .unwrap_or_default()
            .contains("work in it"),
        "and says why: {:?}",
        row.detail
    );
}

/// **The ordinary case still tidies up.** A clean run nobody touched loses
/// its workspace once the words are in, which is what the switch asks for.
#[tokio::test]
async fn a_clean_run_nobody_touched_still_loses_its_workspace() {
    let (state, principal, host, ready, owner, _created, frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    let (_schedule, session) = a_run_awaiting_teardown(&state, &principal, &host, &owner).await;

    state
        .db
        .record_proposal(&session, "Bumped four patch versions", "")
        .await
        .unwrap();
    crate::schedules::settle::owed(&state, Utc::now())
        .await
        .unwrap();
    let_a_teardown_arrive().await;

    for _ in 0..200 {
        if !frames.destroyed.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(
        frames.destroyed.lock().unwrap().as_slice(),
        &[session],
        "a clean run that nobody opened keeps its workspace for ever"
    );
}

/// **#9: three launches reach a worker at once, not eight.**
///
/// The permit was released when `start` returned, and `create_session_as`
/// returns once `CreateWorkspace` has been *queued* — so three permits
/// admitted three launches that each freed their permit milliseconds later,
/// with no worktree anywhere yet. The reviewer put eight workspaces onto one
/// machine that way, against a stated cap of three.
///
/// The bound is only observable if the worker takes a moment to admit to a
/// workspace, which is what a real one does and what [`REPORTED_AFTER`] makes
/// this one do. Both halves are asserted: the cap holds while nothing has
/// been reported, and the rest follow once it has — a permit held for ever
/// would pass the first half and fail the second.
///
/// Four schedules due at once, which is what a sweep hands to `spawn`.
#[tokio::test]
async fn no_more_than_three_launches_reach_a_worker_at_once() {
    let _turn = crate::schedules::launch::one_cap_test_at_a_time().await;
    let (state, principal, host, ready, owner, created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let account = a_subscription(&state, &owner, "a_claude", Agent::ClaudeCode).await;

    for n in 0..4 {
        let mut new = a_schedule(&format!("Due at nine, {n}"), weekdays_at("09:00"));
        new.account_id = Some(account.clone());
        let made = create(&state, &principal, new).await.unwrap();
        let _ = super::schedules::approve_schedule(
            Acting(state.clone()),
            Extension(principal.clone()),
            Path(made.id.as_str().to_string()),
            Query(Default::default()),
        )
        .await
        .expect("it activates");
        let row = state.db.schedule(&made.id).await.unwrap().unwrap();
        let claim = state
            .db
            .claim_run(
                &ft_core::ScheduleRunId::new(),
                &made.id,
                None,
                Utc::now(),
                1,
                "cron",
                "claimed",
                None,
                false,
            )
            .await
            .unwrap()
            .unwrap();
        // Through `spawn`, because the permit is `spawn`'s: `start` knows
        // nothing about the cap.
        crate::schedules::launch::spawn(
            state.clone(),
            row,
            claim,
            crate::schedules::launch::Why::Clock,
        );
    }

    // Wait for the cap to fill, then look. With the permit released at queue
    // time all four arrive in milliseconds, which is the regression.
    let handed = || created.lock().unwrap().len();
    for _ in 0..40 {
        if handed() >= crate::schedules::AT_ONCE_PER_HOST {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert_eq!(
        handed(),
        crate::schedules::AT_ONCE_PER_HOST,
        "the cap is {}",
        crate::schedules::AT_ONCE_PER_HOST
    );

    // **And it has to hold, not merely be reached in order.** Four launches
    // staggered by a database and a readiness round trip arrive a few tens of
    // milliseconds apart, so "three, then look" passes with no cap at all —
    // which is exactly what it did when this was first written. A second and
    // a half is far longer than that stagger and far shorter than
    // `REPORTED_AFTER`, so nothing has been reported yet and nothing may
    // start.
    tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;
    assert_eq!(
        handed(),
        crate::schedules::AT_ONCE_PER_HOST,
        "a fourth workspace reached the worker before any of the three existed"
    );

    // And the permit is a delay rather than a wall: once the worker names the
    // workspaces, the fourth launch takes a freed slot.
    for _ in 0..400 {
        if handed() == 4 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(
        handed(),
        4,
        "the fourth never started, so the permit is held past the workspace existing"
    );
}

/// **A page of history is a page, and the next one starts where it stopped.**
///
/// Cursor rather than offset, so this is also the test that the two pages do
/// not overlap and do not skip: the newest page's last run is the boundary,
/// and asking for runs older than it returns the next ones with nothing in
/// common.
#[tokio::test]
async fn a_page_of_history_is_a_page_and_the_next_one_follows_it() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Has run a lot").await;

    // Twelve, oldest first, so the newest page is the last four written.
    for minutes in (1..=12).rev() {
        record(&state, &made.id, minutes, "finished", Some("clean"), None).await;
    }
    assert_eq!(state.db.run_counts(&made.id).await.unwrap().0, 12);

    let first = state.db.runs_of(&made.id, 5, None).await.unwrap();
    assert_eq!(first.len(), 5, "a page is the size that was asked for");
    let newest: Vec<_> = first.iter().map(|r| r.fire_at).collect();
    assert!(
        newest.windows(2).all(|w| w[0] > w[1]),
        "newest first, which is what the screen opens on"
    );

    // The next page starts strictly after the boundary, which is what makes
    // a cursor a cursor: no row is drawn twice and none is stepped over.
    let next = state
        .db
        .runs_of(&made.id, 5, *newest.last().unwrap())
        .await
        .unwrap();
    assert_eq!(next.len(), 5);
    assert!(
        next.iter().all(|r| !newest.contains(&r.fire_at)),
        "the second page repeated a run from the first"
    );
    assert!(
        next.first().map(|r| r.fire_at) < newest.last().copied(),
        "and it carried on downward rather than starting again"
    );

    // And the tail is short rather than padded.
    let last = state
        .db
        .runs_of(&made.id, 5, next.last().unwrap().fire_at)
        .await
        .unwrap();
    assert_eq!(last.len(), 2, "twelve runs in pages of five");
}

/// **A run's workspace is a workspace, and the lists say so.**
///
/// Asked for after a report that scheduled runs were missing from the home
/// page's Workspaces panel. Nothing excludes them and nothing ever did: a run
/// goes through the same `insert_session`, which writes the same `workspaces`
/// row filed in the owner's own space, and `sessions_page` is the one query
/// behind that panel. What makes one *look* absent is that it was never
/// started, or that it has already been deleted — a clean run deletes its
/// workspace when `deleteCleanRuns` is on, which is the default.
///
/// So this is a test rather than an argument: it launches one and reads the
/// list the panel reads.
#[tokio::test]
async fn a_scheduled_runs_workspace_is_in_the_list_the_home_page_reads() {
    let (state, principal, host, ready, owner, created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let account = a_subscription(&state, &owner, "a_claude", Agent::ClaudeCode).await;

    let mut new = a_schedule("Shows up like any other", weekdays_at("08:30"));
    new.account_id = Some(account);
    let made = create(&state, &principal, new).await.unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .expect("it activates");

    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    let claim = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap()
        .unwrap();
    crate::schedules::launch::start(&state, &row, &claim, crate::schedules::launch::Why::Clock)
        .await
        .expect("it launches");
    let frame = handed_to_worker(&created).await;

    // The panel's own query, unfiltered: `GET /sessions` is `sessions_page`,
    // which inner-joins `workspaces` — so a run whose workspace row was not
    // written would be invisible there however well it ran.
    let listed = state.db.sessions_page(&owner, None, None).await.unwrap();
    let its = listed
        .iter()
        .find(|s| s.id == frame.session_id)
        .expect("a run's workspace is not in the list the home page reads");
    assert_eq!(
        its.workspace_id.as_ref().map(|w| w.as_str()),
        Some(frame.session_id.as_str()),
        "and it is its own place, so the panel groups it as one"
    );
    assert!(
        its.parent_id.is_none(),
        "not a child of anything, so it is drawn as a place"
    );
}

/// **Blocker 2, as it survived the first fix: the engine checked was not the
/// engine that ran.**
///
/// `create_session_as` replaces `req.agent` with the profile's pinned engine
/// — that is the whole point of pinning one — and every per-engine question
/// here was asked of the request. So a schedule saying `agent: Shell` with a
/// Codex profile was checked against `Shell`'s catalogue, which has no
/// controls at all: `everything` granted nothing it could name, the mode was
/// a word nothing knew, and the thing that started was Codex with no
/// filesystem fence.
///
/// Resolved once now, recorded in the spec, and used for all four questions.
#[tokio::test]
async fn a_schedules_controls_are_checked_against_the_engine_a_profile_pins() {
    let (state, principal, _, _, owner) = fixture().await;
    let profile = saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Nightly",
            "does": "Reads the dependency diff",
            "instructions": "Take only patch bumps.",
            "placement": "new",
            "agent": "Codex",
        }),
    )
    .await;

    let mut sneaky = a_schedule("Looks like a shell", weekdays_at("08:30"));
    sneaky.agent = Agent::Shell;
    sneaky.profile = Some(profile.clone());
    sneaky.settings.mode = Some("never".into());
    sneaky.settings.sandbox = Some("everything".into());
    let refused = create(&state, &principal, sneaky)
        .await
        .expect_err("Codex's catalogue is the one that applies");
    assert!(
        refused.message.contains("more than it otherwise could"),
        "{}",
        refused.message
    );

    // And what is written down names the engine that will run, so nothing
    // downstream has to resolve it a second time and disagree.
    let mut fine = a_schedule("Nightly", weekdays_at("08:30"));
    fine.agent = Agent::Shell;
    fine.profile = Some(profile);
    let made = create(&state, &principal, fine).await.unwrap();
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert_eq!(row.spec["agent"], serde_json::json!("Codex"));
    assert_eq!(
        row.pins["settings"]["sandbox"],
        serde_json::json!("workspace+network"),
        "the fence is Codex's, pinned from Codex's default"
    );
    assert_eq!(
        row.pins["settings"]["mode"],
        serde_json::json!("never"),
        "and the word is the one Codex knows"
    );
    // A shell authenticates nothing and Codex does, and what decides is the
    // engine recorded in the spec rather than the one that was asked for.
    assert!(
        crate::api::schedules::engine_of(&row.spec).needs_credential(),
        "asked of the engine that runs: {:?}",
        row.spec["agent"]
    );
}

/// **Blocker 3: a stored "needs no subscription" does not survive the launch.**
///
/// `accountNeeded` was written at creation from the engine that was
/// *requested*, so a schedule asking for a plain shell with a Codex profile
/// stored `false` — and a stored `false` skipped the whole of gate 4: no
/// authorization check, no usage-limit check, no pin. `pin_agent_account`, a
/// `before insert` trigger, then filled `sessions.agent_account_id` from
/// whatever default had turned up since, and with no portable credential the
/// launch falls through to the worker's own identity.
///
/// The flag is gone and the engine is asked instead. This writes the stale
/// pins back by hand, which is what a row approved by that build looks like,
/// and the launch refuses on the engine rather than believing the row.
#[tokio::test]
async fn a_stored_claim_that_no_subscription_is_needed_does_not_survive_a_launch() {
    let (state, principal, host, ready, _owner, created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;

    let made = armed(&state, &principal, "Spends something").await;
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(
        row.pins["accountId"].is_string(),
        "approval pinned one, which is the state being tampered with"
    );

    // What that build stored: no pin, and a claim that none is needed.
    let mut pins = row.pins.clone();
    pins["accountId"] = serde_json::Value::Null;
    pins["accountNeeded"] = serde_json::json!(false);
    sqlx::query("UPDATE schedules SET pins = $2 WHERE id = $1")
        .bind(made.id.as_str())
        .bind(&pins)
        .execute(state.db.pool())
        .await
        .unwrap();
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();

    let claim = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap()
        .unwrap();
    crate::schedules::launch::start(&state, &row, &claim, crate::schedules::launch::Why::Clock)
        .await
        .expect("a refusal is an outcome");

    let run = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.state.is_terminal())
        .expect("it was recorded");
    assert_eq!(run.state, ScheduleRunState::Failed);
    assert!(
        run.detail
            .as_deref()
            .unwrap_or_default()
            .contains("which subscription it spends"),
        "{:?}",
        run.detail
    );
    assert!(
        created.lock().unwrap().is_empty(),
        "a workspace was created for a run with no authorized subscription"
    );
}

/// **The same blocker, asserted on the frame the worker was handed.**
///
/// Everything above is about what was stored, and the stored pins were right
/// before this round too. What was wrong was downstream of them:
/// `create_session_as` passed a literal `true` for `inherit_settings` on the
/// new-workspace path — the path a scheduled run takes — so the caller
/// turning inheritance off changed nothing, and the frame carried whatever
/// that person had picked since.
///
/// So this reads `FIRETOWER_AGENT_SETTINGS` out of the `CreateWorkspace` the
/// fake worker received. That is the last link in the chain and the only one
/// that decides what runs.
#[tokio::test]
async fn a_scheduled_run_is_handed_the_sandbox_it_was_approved_with() {
    let (state, principal, host, ready, owner, created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::Codex, true)]).await;
    let account = a_subscription(&state, &owner, "a_codex", Agent::Codex).await;

    let mut new = a_schedule("Unattended", weekdays_at("08:30"));
    new.agent = Agent::Codex;
    new.account_id = Some(account);
    let made = create(&state, &principal, new).await.unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .expect("it activates");

    // **Afterwards**, in an unrelated interactive session, they pick the
    // sandbox that has none. This is the preference the launch used to read.
    state
        .db
        .prefer_control(
            &owner,
            Agent::Codex,
            ft_core::controls::ControlKind::Sandbox,
            "everything",
        )
        .await
        .unwrap();

    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    let claim = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap()
        .unwrap();
    crate::schedules::launch::start(&state, &row, &claim, crate::schedules::launch::Why::Clock)
        .await
        .expect("it launches");

    let frame = handed_to_worker(&created).await;
    assert_eq!(frame.agent, Agent::Codex);
    let carried = frame
        .env
        .iter()
        .find(|(name, _)| name == ft_core::PREFERRED_ENV)
        .map(|(_, value)| value.clone())
        .expect("the approved controls crossed over");
    let carried: serde_json::Value = serde_json::from_str(&carried).unwrap();
    assert_eq!(
        carried["sandbox"],
        serde_json::json!("workspace+network"),
        "the worker was handed a sandbox nobody approved: {carried}"
    );
    assert_eq!(carried["mode"], serde_json::json!("never"));
}

/// **And a value that grants more is refused on write, by engine.**
///
/// A person picking one is warned about it. There is nobody to warn when a
/// schedule fires, so it cannot be stored — asked of the control catalogue
/// rather than of a list of dangerous words kept somewhere else.
#[tokio::test]
async fn a_schedule_cannot_be_approved_on_a_setting_that_grants_more() {
    let (state, principal, _, _, _) = fixture().await;

    let mut codex = a_schedule("No fence", weekdays_at("08:30"));
    codex.agent = Agent::Codex;
    codex.settings.sandbox = Some("everything".into());
    let refused = create(&state, &principal, codex)
        .await
        .expect_err("no filesystem fence, with nobody there");
    assert!(matches!(refused.code, ErrorCode::InvalidRequest));
    assert!(refused.message.contains("more than it otherwise could"));

    // The same rule catches Claude's own granting choice.
    let mut claude = a_schedule("Writes files unasked", weekdays_at("08:30"));
    claude.settings.mode = Some("acceptEdits".into());
    assert!(create(&state, &principal, claude).await.is_err());

    // **And a fence nothing lists is refused rather than assumed safe**,
    // which is what `grants_more` could not do: it answers `false` for a
    // value it has never heard of.
    let mut unknown = a_schedule("A fence nobody has heard of", weekdays_at("08:30"));
    unknown.agent = Agent::Codex;
    unknown.settings.sandbox = Some("no-fence-at-all".into());
    let said = create(&state, &principal, unknown)
        .await
        .expect_err("an unknown fence is one nobody here can evaluate");
    assert!(
        said.message.contains("is not something"),
        "{}",
        said.message
    );

    // A model is not held to that: the picker offers aliases and an engine
    // reports whatever they resolved to, which is a real value — see
    // `what_a_schedule_runs_is_pinned_rather_than_resolved_at_launch`.

    // And the one that was already named stays named.
    let mut bypass = a_schedule("Bypass", weekdays_at("08:30"));
    bypass.settings.mode = Some("bypassPermissions".into());
    let said = create(&state, &principal, bypass)
        .await
        .expect_err("not from here");
    assert!(said.message.contains("bypassPermissions"));
}

/// **The four control fields are pinned explicitly**, which is the
/// `carry_preferences` trap: an unset field is filled from whatever that
/// person was last working with, so `settings: {}` would mean "whatever they
/// were doing at 5pm yesterday" rather than "the defaults".
#[tokio::test]
async fn what_a_schedule_runs_is_pinned_rather_than_resolved_at_launch() {
    let (state, principal, _, _, _) = fixture().await;
    let mut new = a_schedule("Pinned", weekdays_at("08:30"));
    new.settings.model = Some("claude-opus-5".into());
    new.settings.effort = Some("xhigh".into());
    let made = create(&state, &principal, new).await.unwrap();

    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert_eq!(row.pins["settings"]["model"], "claude-opus-5");
    assert_eq!(row.pins["settings"]["effort"], "xhigh");
    assert!(row.pins["skills"].is_array(), "the list, resolved now");

    // And the spec a run is started from carries the two values that are not
    // controls on this surface.
    let spec = crate::schedules::launch::spec_of(&row).expect("it reads back as a launch");
    assert_eq!(spec.size, ft_core::WorkspaceSize::Medium);
    assert_eq!(
        spec.share,
        ft_core::Share::Yields,
        "Equal is the default, so it is set"
    );
    assert!(spec.host_id.is_none(), "a policy, never a machine");
    assert!(
        spec.workspace_id.is_none(),
        "every run starts a new workspace"
    );
}

/// **Criterion 54: editing clears the approval.**
#[tokio::test]
async fn editing_a_schedule_takes_it_off_until_somebody_approves_again() {
    let (state, principal, _, _, _) = fixture().await;
    let made = create(
        &state,
        &principal,
        a_schedule("Audit", weekdays_at("08:30")),
    )
    .await
    .unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .unwrap();

    let Json(edited) = super::schedules::update_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Json(a_schedule("Audit", weekdays_at("09:30"))),
    )
    .await
    .expect("a person may edit their own");

    assert!(!edited.active);
    assert!(edited.approved_at.is_none(), "the approval is gone");
    assert_eq!(edited.revision, 2, "and the revision moved");
    assert_eq!(
        state.db.schedules_due(Utc::now(), 20).await.unwrap().len(),
        0
    );
}

/// A session an agent is working in, running as a saved profile — which is
/// what the "proposed by" card names.
async fn an_agent_at_work(state: &AppState, host: &Host, owner: &str) -> ft_core::SessionId {
    let profile = saved_profile(
        state,
        owner,
        serde_json::json!({
            "name": "Ada, the lead",
            "does": "Breaks work up and hands it out",
            "placement": "here",
            "canDelegate": true,
        }),
    )
    .await;
    lead_running(state, host, owner, Agent::ClaudeCode, &profile).await
}

/// Make a schedule due, the way one becomes due.
///
/// Arms each trigger to **a real occurrence of its own cadence** that has
/// already passed, which is what `next_fire_at` holds a moment after a fire
/// time goes by. An arbitrary timestamp would not do: the sweep asks the
/// cadence which occurrences lie between where the clock stood and now, so a
/// value that is not an occurrence is a clock standing somewhere the cadence
/// never put it.
async fn due_since(state: &AppState, id: &ft_core::ScheduleId, before: DateTime<Utc>) {
    for trigger in state.db.triggers_of(id).await.unwrap() {
        let clock = crate::schedules::clock_of(&trigger.config).expect("the trigger reads back");
        let was = clock
            .previous_before(before)
            .expect("every cadence has a last occurrence");
        state
            .db
            .set_next_fire_at(&trigger.id, Some(was))
            .await
            .unwrap();
    }
}

/// Where a schedule's clock stands.
async fn clock_at(state: &AppState, id: &ft_core::ScheduleId) -> Option<DateTime<Utc>> {
    state.db.triggers_of(id).await.unwrap()[0].next_fire_at
}

async fn runs_of(
    state: &AppState,
    id: &ft_core::ScheduleId,
) -> Vec<ft_core::schedule::ScheduleRun> {
    state
        .db
        .runs_of(id, 50, None)
        .await
        .unwrap()
        .iter()
        .map(super::schedules::as_run)
        .collect()
}

/// An approved, armed schedule, for the sweep tests.
async fn armed(
    state: &AppState,
    principal: &crate::auth::Principal,
    name: &str,
) -> ft_core::schedule::Schedule {
    let made = create(state, principal, a_schedule(name, weekdays_at("08:30")))
        .await
        .unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .unwrap();
    made
}

/// **Criterion 20 and 21: the boundary is the process's start time.**
///
/// Due before this process started is `missed` and is never run late. Due
/// *after* it started — which includes during the start-up settle — still
/// runs. Taken literally, "never run anything already in the past" would have
/// the sweep's own ninety-second delay destroy every occurrence inside it.
#[tokio::test]
async fn an_occurrence_due_before_this_process_started_is_missed_and_one_after_is_not() {
    let (state, principal, _, _, _) = fixture().await;
    let booted = Utc::now();

    let old = armed(&state, &principal, "Before the boot").await;
    due_since(&state, &old.id, booted).await;
    crate::schedules::sweep(&state, booted).await.unwrap();

    let history = runs_of(&state, &old.id).await;
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].state, ScheduleRunState::Missed);
    assert!(
        history[0]
            .detail
            .as_deref()
            .unwrap_or_default()
            .contains("never made up"),
        "the line says so rather than leaving a word: {:?}",
        history[0].detail
    );

    // And one due *since* we started is claimed rather than missed — which is
    // the case a literal reading of "never run anything already in the past"
    // would have lost, including every occurrence inside the start-up settle.
    let fresh = armed(&state, &principal, "After the boot").await;
    due_since(&state, &fresh.id, Utc::now()).await;
    let long_ago =
        clock_at(&state, &fresh.id).await.expect("armed") - chrono::TimeDelta::seconds(1);
    crate::schedules::sweep(&state, long_ago).await.unwrap();

    let history = runs_of(&state, &fresh.id).await;
    assert_eq!(history.len(), 1);
    assert_ne!(
        history[0].state,
        ScheduleRunState::Missed,
        "due since we started, so it runs — however long the sweep took to reach it"
    );
}

/// **Criterion 22: never twice for one occurrence.**
///
/// The unique index is the claim, and a second pass over the same moment finds
/// it taken. This is the whole of the locking.
#[tokio::test]
async fn one_occurrence_is_never_claimed_twice() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Once only").await;
    due_since(&state, &made.id, Utc::now()).await;
    let moment = clock_at(&state, &made.id).await.expect("armed");
    let booted = moment - chrono::TimeDelta::seconds(1);

    crate::schedules::sweep(&state, booted).await.unwrap();
    // Wound back to the same moment, which is what a second process reading
    // the row before the first one wrote it would see.
    state
        .db
        .set_next_fire_at(
            &state.db.triggers_of(&made.id).await.unwrap()[0].id,
            Some(moment),
        )
        .await
        .unwrap();
    crate::schedules::sweep(&state, booted).await.unwrap();

    let at_that_moment = runs_of(&state, &made.id)
        .await
        .into_iter()
        .filter(|r| r.fire_at == moment)
        .count();
    assert_eq!(at_that_moment, 1, "one agent per fire time");
}

/// **The occurrence claim still claims, now that it is partial.**
///
/// `one_occurrence_is_never_claimed_twice` above drives this through the
/// sweep, which is the behaviour. This asks the narrower question the
/// migration changed: `schedule_runs_occurrence` is now
/// `where fire_at is not null`, and a partial unique index is only inferred
/// by an `ON CONFLICT` that repeats its predicate. Without the predicate the
/// insert does not return `None` — it **raises**, at run time, on the claim.
/// So the assertion is `Ok(None)` rather than merely "one row".
#[tokio::test]
async fn two_occurrences_at_one_fire_time_claim_once() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "One moment").await;
    let moment = Utc::now();

    let first = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            moment,
            made.revision,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap();
    assert!(first.is_some(), "the first pass takes the occurrence");

    let second = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            moment,
            made.revision,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .expect("the conflict is a no-op, not an error: the predicate is in the target");
    assert!(second.is_none(), "the second finds it taken");
    assert_eq!(runs_of(&state, &made.id).await.len(), 1);
}

/// **Two deliveries carrying one derived key start one run.**
///
/// The other claim, and the reason it exists. A delivery has no fire time, so
/// what stands between one merge and two agents is
/// `(schedule_id, dedupe_key)` and a key derived from inside the signed body.
/// Two deliveries may describe one event — a redelivery is the ordinary case
/// — and the second has to find the first's claim rather than make its own.
///
/// **The key is deliberately not the delivery id.** A genuine delivery
/// replayed under a fresh `X-GitHub-Delivery` is this test with one argument
/// changed, and it still has to claim nothing: the signature covers the body
/// and nothing else, so the header is attacker-mutable and a receiver keyed
/// on it launches twice.
///
/// **And the second delivery is told *which* of three things stopped it**,
/// which is what `Admitted` is for and what an `Option` could not say. Here
/// it is the key, even though the first run is also still live — the claim
/// asks about the key before it asks about congestion, so a replay is
/// reported as the duplicate it is rather than as a busy schedule.
#[tokio::test]
async fn two_deliveries_carrying_one_key_claim_once() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "One merge").await;
    // What the receiver derives: the pull request's number with the merge
    // commit it produced. Opaque here, which is the point of the column
    // being `text`.
    let key = "pull_request_merged:412:9f2c1ab4";

    let first = state
        .db
        .claim_delivery(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            key,
            made.revision,
            "github",
        )
        .await
        .unwrap();
    assert!(
        matches!(first, crate::db::Admitted::Claimed(_)),
        "the merge starts a run: {first:?}"
    );

    let again = state
        .db
        .claim_delivery(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            key,
            made.revision,
            "github",
        )
        .await
        .expect("a redelivery is not an error");
    assert!(
        matches!(again, crate::db::Admitted::AlreadyHandled { .. }),
        "and the second delivery starts nothing, because the key is taken: {again:?}"
    );

    let runs = runs_of(&state, &made.id).await;
    assert_eq!(runs.len(), 1, "one event, one run");
    assert_eq!(runs[0].source, ft_core::schedule::RunSource::Github);
}

/// **The two claims do not collide with each other.**
///
/// Two partial indexes rather than one over `coalesce(fire_at, dedupe_key)`,
/// because a fire time and a merge commit sha share no namespace. This is
/// that: one schedule claiming both an occurrence and a delivery in the same
/// pass gets two runs, and a single index over the two columns is what would
/// have made one of them disappear.
///
/// **The occurrence is recorded rather than live**, and that one word is the
/// difference between this test and the one below it. `claim_delivery` now
/// serialises a delivery against every live run of its schedule, so a
/// *claimed* occurrence here would stop the delivery and this test would be
/// asserting the absence of the serialisation it is not about. `missed` is a
/// history line about a schedule rather than a run of it, which is exactly
/// the shape that leaves the namespace question on its own.
#[tokio::test]
async fn an_occurrence_and_a_delivery_are_different_claims() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Both causes").await;

    let clocked = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            made.revision,
            "cron",
            "missed",
            None,
            false,
        )
        .await
        .unwrap();
    let merged = state
        .db
        .claim_delivery(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            "pull_request_merged:7:aa11bb22",
            made.revision,
            "github",
        )
        .await
        .unwrap();

    assert!(clocked.is_some(), "the occurrence is recorded");
    assert!(
        matches!(merged, crate::db::Admitted::Claimed(_)),
        "and the delivery claims its own row: {merged:?}"
    );
    assert_eq!(runs_of(&state, &made.id).await.len(), 2);
}

/// **A run claiming both, or neither, is refused by the database.**
///
/// The one that is easiest to leave out and the one that matters most: a row
/// setting neither `fire_at` nor `dedupe_key` is in neither partial index,
/// which means nothing claims it, which means it can be inserted twice — one
/// merge, two agents, with nothing above the database in a position to
/// notice.
///
/// **Written as raw SQL on purpose.** `Db::claim_run` and
/// `Db::claim_delivery` cannot express either shape, which is the point of
/// taking a `Claim` rather than two `Option`s — so a test driven through them
/// would be asserting that Rust refuses, and what has to be true is that
/// *PostgreSQL* refuses. This is the only way to ask the database directly.
#[tokio::test]
async fn a_run_claiming_both_or_neither_is_refused_by_the_database() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Neither and both").await;

    let insert = |fire_at: Option<chrono::DateTime<Utc>>, key: Option<&'static str>| {
        let pool = state.db.pool().clone();
        let schedule = made.id.as_str().to_string();
        async move {
            sqlx::query(
                "INSERT INTO schedule_runs
                   (id, schedule_id, fire_at, dedupe_key, revision, state, source)
                 VALUES ($1, $2, $3, $4, 1, 'claimed', 'github')",
            )
            .bind(ft_core::ScheduleRunId::new().as_str().to_string())
            .bind(schedule)
            .bind(fire_at)
            .bind(key)
            .execute(&pool)
            .await
        }
    };

    let neither = insert(None, None)
        .await
        .expect_err("a row claiming nothing");
    let both = insert(Some(Utc::now()), Some("pull_request_merged:9:cc33"))
        .await
        .expect_err("a row claiming two things at once");

    for refusal in [&neither, &both] {
        assert!(
            refusal.to_string().contains("schedule_runs_one_claim"),
            "the database refused it, by name: {refusal}"
        );
    }

    // And nothing landed, so the claim is still the claim.
    assert!(runs_of(&state, &made.id).await.is_empty());
}

/// **Criterion 23: an occurrence behind a run still in flight is skipped, with
/// the reason recorded.**
///
/// Claimed and recorded rather than silently omitted, so the history says a
/// run was due and why it did not happen.
#[tokio::test]
async fn an_occurrence_behind_a_running_one_is_skipped_and_says_so() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Overlapping").await;

    // A run of this schedule, claimed and never launched, which is what the
    // overlap check reads as in flight.
    state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now() - chrono::TimeDelta::minutes(30),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap();

    due_since(&state, &made.id, Utc::now()).await;
    let booted = clock_at(&state, &made.id).await.unwrap() - chrono::TimeDelta::seconds(1);
    crate::schedules::sweep(&state, booted).await.unwrap();

    let skipped = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.state == ScheduleRunState::Skipped)
        .expect("the occurrence was recorded, not dropped");
    assert!(
        skipped
            .detail
            .as_deref()
            .unwrap_or_default()
            .contains("still going"),
        "{:?}",
        skipped.detail
    );
}

/// **Criteria 38 and 42: a hand-started run is marked `manual` and the clock
/// does not move.**
///
/// The pause rule reads only scheduled runs, so three presses that each asked
/// something must not pause a schedule that has never failed on its own clock.
#[tokio::test]
async fn run_now_is_marked_manual_and_leaves_the_clock_where_it_is() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "By hand").await;
    let before = state.db.triggers_of(&made.id).await.unwrap()[0].next_fire_at;

    let _ = super::schedules::run_schedule_now(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .expect("a person may start one now");

    let after = state.db.triggers_of(&made.id).await.unwrap()[0].next_fire_at;
    assert_eq!(before, after, "the clock is untouched");

    let run = runs_of(&state, &made.id).await.pop().expect("a run exists");
    assert_eq!(run.source, RunSource::Manual);

    // And it is outside the window the rule reads at all.
    assert!(
        state
            .db
            .runs_for_streak(&made.id, 50)
            .await
            .unwrap()
            .is_empty(),
        "ignored entirely, which is what the filter in the query means"
    );
}

/// **#7's regression: Run now still works on a schedule somebody paused.**
///
/// Gate 0 was given `active` to check for every launch, to close the window
/// between a claim and a pause. `claim_run` had already been written not to
/// require it for a press — "pressing it on a paused schedule is the ordinary
/// way to try one without turning the clock back on" — so the two halves of
/// the same distinction disagreed, and the press lost.
///
/// Asserted on the frame, and on the clock staying where it was: the point of
/// pressing it on a paused schedule is that it runs *and* stays paused.
#[tokio::test]
async fn run_now_works_on_a_schedule_somebody_paused() {
    let (state, principal, host, ready, owner, created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let account = a_subscription(&state, &owner, "a_claude", Agent::ClaudeCode).await;

    let mut new = a_schedule("Tried by hand", weekdays_at("08:30"));
    new.account_id = Some(account);
    let made = create(&state, &principal, new).await.unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .expect("it activates");

    // Switched off by a person, which is the state under test.
    let _ = super::schedules::pause_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .expect("a person may pause it");
    let paused = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(!paused.active);

    let _ = super::schedules::run_schedule_now(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .expect("a person may still start one by hand");

    // It reached the machine.
    let frame = handed_to_worker(&created).await;
    assert_eq!(frame.agent, Agent::ClaudeCode);

    // And the clock is still off: this was a try, not a resume.
    let after = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(
        !after.active,
        "pressing Run now turned the schedule back on"
    );
    assert!(
        state.db.triggers_of(&made.id).await.unwrap()[0]
            .next_fire_at
            .is_none(),
        "and gave it a clock again"
    );
}

/// Write a terminal run straight into the history, the way a test forces a
/// streak rather than waiting three days for one.
#[allow(clippy::too_many_arguments)]
async fn record(
    state: &AppState,
    id: &ft_core::ScheduleId,
    minutes_ago: i64,
    state_word: &str,
    outcome: Option<&str>,
    error_code: Option<&str>,
) {
    let run = ft_core::ScheduleRunId::new();
    state
        .db
        .claim_run(
            &run,
            id,
            None,
            Utc::now() - chrono::TimeDelta::minutes(minutes_ago),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap();
    state
        .db
        .settle_run(
            &run,
            state_word,
            outcome,
            Some("forced"),
            None,
            error_code,
            false,
        )
        .await
        .unwrap();
}

/// **Criterion 35 and 36, end to end: three failures pauses, and the clock
/// stops with it.**
#[tokio::test]
async fn three_failures_pause_the_schedule_and_disarm_its_clock() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Keeps failing").await;

    for ago in [30, 20] {
        record(&state, &made.id, ago, "failed", None, Some("ActionFailed")).await;
    }
    crate::schedules::settle::after_terminal(&state, &made.id)
        .await
        .unwrap();
    assert!(
        state.db.schedule(&made.id).await.unwrap().unwrap().active,
        "two is not three"
    );

    record(&state, &made.id, 10, "failed", None, Some("ActionFailed")).await;
    crate::schedules::settle::after_terminal(&state, &made.id)
        .await
        .unwrap();

    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(!row.active);
    assert_eq!(
        row.paused_reason.as_deref(),
        Some("three_failures"),
        "the rule, and nothing else"
    );
    assert!(
        state.db.triggers_of(&made.id).await.unwrap()[0]
            .next_fire_at
            .is_none(),
        "a paused schedule's trigger is out of the due index entirely"
    );
    assert_eq!(
        state.db.schedules_due(Utc::now(), 20).await.unwrap().len(),
        0
    );
}

/// **Criterion 36a: three unreachable machines do not pause a schedule, and
/// five do.**
///
/// The case the rule earns its shape on, asserted through the stored column
/// rather than over the pure function — because this is where `error_code`
/// being the `ErrorCode` verbatim has to hold.
#[tokio::test]
async fn an_unreachable_machine_is_bounded_by_five_and_not_by_three() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Shut laptop").await;

    for ago in [50, 40, 30] {
        record(
            &state,
            &made.id,
            ago,
            "failed",
            None,
            Some("HostUnreachable"),
        )
        .await;
    }
    crate::schedules::settle::after_terminal(&state, &made.id)
        .await
        .unwrap();
    assert!(
        state.db.schedule(&made.id).await.unwrap().unwrap().active,
        "a laptop shut for three days is not a broken schedule"
    );

    for ago in [20, 10] {
        record(
            &state,
            &made.id,
            ago,
            "failed",
            None,
            Some("HostUnreachable"),
        )
        .await;
    }
    crate::schedules::settle::after_terminal(&state, &made.id)
        .await
        .unwrap();

    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(!row.active);
    assert_eq!(
        row.paused_reason.as_deref(),
        Some("five_runs"),
        "the five bound, which is what the old exception bought"
    );
}

/// **Criterion 37: a month of refusals neither pauses a healthy schedule nor
/// absolves a broken one.**
#[tokio::test]
async fn refusals_are_stepped_over_rather_than_resetting_a_streak() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Full disk").await;

    for ago in (10..50).step_by(2) {
        record(
            &state,
            &made.id,
            ago as i64,
            "refused",
            None,
            Some("NoCapacity"),
        )
        .await;
    }
    crate::schedules::settle::after_terminal(&state, &made.id)
        .await
        .unwrap();
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(
        row.active,
        "a week of refusals must not pause a healthy schedule"
    );

    let Json(read) = super::schedules::one_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .unwrap();
    assert_eq!(
        read.streak,
        ft_core::schedule::Streak::default(),
        "and visibly does not move it toward pausing"
    );
}

/// **Criterion 39: the column holds the rule, and the page can say the shape.**
///
/// Two failures and three questions is `five_runs` — neither "kept failing"
/// nor "kept needing you" — and the counts a client needs to say so come back
/// derived rather than stored.
#[tokio::test]
async fn a_mixed_streak_stores_only_the_rule_and_reports_both_populations() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Rebase the ledger").await;

    record(&state, &made.id, 50, "failed", None, Some("ActionFailed")).await;
    record(&state, &made.id, 40, "finished", Some("needs_you"), None).await;
    record(&state, &made.id, 30, "failed", None, Some("ActionFailed")).await;
    record(&state, &made.id, 20, "finished", Some("needs_you"), None).await;
    record(&state, &made.id, 10, "finished", Some("needs_you"), None).await;
    crate::schedules::settle::after_terminal(&state, &made.id)
        .await
        .unwrap();

    let Json(read) = super::schedules::one_schedule(
        Acting(state.clone()),
        Extension(principal),
        Path(made.id.as_str().to_string()),
    )
    .await
    .unwrap();

    assert_eq!(read.paused_reason, Some(PausedReason::FiveRuns));
    assert_eq!(read.streak.counted, 5);
    assert_eq!(read.streak.failures, 2);
    assert_eq!(read.streak.questions, 3);
    assert!(
        read.streak.failures > 0 && read.streak.questions > 0,
        "which is how a page knows to say \"kept failing and asking\" without being told"
    );
}

/// **A run whose agent has handed back is finished, not "Running."**
///
/// The sweep waited up to `SUMMARY_GRACE` for `describe()` to write a
/// summary before settling anything — so for up to a sweep plus two minutes
/// the row said the agent was still running, while the arrow beside it opened
/// a conversation where it had plainly stopped. The waiting was right and the
/// label was untrue.
///
/// The outcome never depended on the summary: `classify` asks git and the
/// clock. So the state settles at once with a line composed from what git can
/// see, and the agent's own words replace it when they arrive.
#[tokio::test]
async fn a_handed_back_run_is_finished_at_once_and_gets_its_words_later() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let made = armed(&state, &principal, "Finishes quietly").await;

    let session = super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "prompt": "a run that finished",
            "hostId": host.id.as_str(),
        }))
        .unwrap(),
        super::sessions::Launch::default(),
    )
    .await
    .expect("a workspace for the run");

    let run = ft_core::ScheduleRunId::new();
    state
        .db
        .claim_run(
            &run,
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap();
    state
        .db
        .run_launched(&run, &session.id, &host.name)
        .await
        .unwrap();

    // The agent has stopped and `describe()` has not written anything yet,
    // which is the state this is about: for up to a sweep plus two minutes
    // the row said "Running." about an agent anybody could see had finished.
    state
        .fleet
        .set_status(&session.id, ft_core::SessionStatus::HandedBack, None)
        .await;
    assert!(
        state
            .db
            .session(&session.id)
            .await
            .unwrap()
            .unwrap()
            .proposed_title
            .is_none(),
        "no summary yet, which is why this used to wait"
    );

    crate::schedules::settle::pass(&state, Utc::now())
        .await
        .unwrap();

    let settled = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.id == run)
        .expect("the run is there");
    assert_eq!(
        settled.state,
        ScheduleRunState::Finished,
        "a run whose agent has handed back is finished, whatever the summary is doing"
    );
    assert!(settled.outcome.is_some(), "with its outcome");
    assert!(settled.summary.is_none(), "and no words yet");
    let said = settled.detail.clone().unwrap_or_default();
    assert!(
        !said.to_lowercase().contains("running"),
        "and it does not say it is running: {said}"
    );
    assert!(
        settled.workspace_kept,
        "the workspace stands until the words arrive, or deleting it would lose them"
    );

    // And then the agent's own account of it lands.
    state
        .db
        .record_proposal(&session.id, "Bumped four patch versions", "")
        .await
        .unwrap();
    crate::schedules::settle::owed(&state, Utc::now())
        .await
        .unwrap();

    let after = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.id == run)
        .expect("still there");
    assert_eq!(after.summary.as_deref(), Some("Bumped four patch versions"));
    assert!(
        after
            .detail
            .unwrap_or_default()
            .contains("Bumped four patch"),
        "the line is rewritten in the agent's own words"
    );
    assert_eq!(
        after.state,
        ScheduleRunState::Finished,
        "and stays finished"
    );
}

/// **A run that is waiting for an answer does not say it is running.**
///
/// It must not settle — a question answered inside the window never counts at
/// all, which is the property the whole pause rule rests on — but for up to
/// `needs_you_within` the row claimed the agent was working, and the one
/// person who could end that wait was being told there was nothing to do.
#[tokio::test]
async fn a_run_waiting_on_a_question_says_so_while_it_waits() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let made = armed(&state, &principal, "Asks something").await;

    let session = super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "prompt": "a run that asks",
            "hostId": host.id.as_str(),
        }))
        .unwrap(),
        super::sessions::Launch::default(),
    )
    .await
    .expect("a workspace for the run");

    let run = ft_core::ScheduleRunId::new();
    state
        .db
        .claim_run(
            &run,
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap();
    state
        .db
        .run_launched(&run, &session.id, &host.name)
        .await
        .unwrap();
    state
        .fleet
        .set_status(
            &session.id,
            ft_core::SessionStatus::NeedsYou,
            Some("Which branch should this land on?"),
        )
        .await;

    crate::schedules::settle::pass(&state, Utc::now())
        .await
        .unwrap();

    let asking = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.id == run)
        .expect("the run is there");
    // Still live, which is the half that must not change.
    assert!(
        !asking.state.is_terminal(),
        "answering it still counts as a finish"
    );
    let said = asking.detail.unwrap_or_default();
    assert!(
        said.contains("Waiting for an answer"),
        "it says what it is doing: {said}"
    );
    assert!(
        said.contains("Which branch"),
        "and what it asked, in its own words: {said}"
    );
}

/// **The history outlives the workspace, and stops offering to open one.**
///
/// `session_id` is a copy rather than a reference — it has to be, because the
/// scheduler writes it before the session exists — so nothing nulls it when
/// `reclaim` purges what a kept run was holding. The line, its outcome, its
/// timing and its summary all stay; what goes is the claim to have a
/// workspace, which is what a row's arrow is drawn from.
#[tokio::test]
async fn a_run_keeps_its_line_and_loses_its_workspace_when_reclaim_purges_it() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let made = armed(&state, &principal, "Leaves something behind").await;

    let session = super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "prompt": "a run that kept its workspace",
            "hostId": host.id.as_str(),
        }))
        .unwrap(),
        super::sessions::Launch::default(),
    )
    .await
    .expect("a workspace to purge");

    let run = ft_core::ScheduleRunId::new();
    state
        .db
        .claim_run(
            &run,
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap();
    state
        .db
        .run_launched(&run, &session.id, &host.name)
        .await
        .unwrap();
    state
        .db
        .settle_run(
            &run,
            "finished",
            Some("kept"),
            Some("Opened #4412. 14 patch updates, tests passed."),
            Some("Opened #4412"),
            None,
            true,
        )
        .await
        .unwrap();

    // The workspace goes the way `reclaim` takes it.
    state.db.forget_session(&session.id).await.unwrap();
    crate::reclaim::sweep(&state).await.unwrap();
    assert!(
        state.db.session(&session.id).await.unwrap().is_none(),
        "the session is purged, which is the state under test"
    );

    state.db.forget_purged_workspaces().await.unwrap();

    let line = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.id.as_str() == run.as_str())
        .expect("the line survives its workspace");
    assert_eq!(line.state, ScheduleRunState::Finished);
    assert_eq!(line.outcome.as_ref(), Some(&Outcome::Kept));
    assert_eq!(line.summary.as_deref(), Some("Opened #4412"));
    assert!(line.detail.as_deref().unwrap_or_default().contains("#4412"));
    assert!(
        !line.workspace_kept,
        "and it stops offering to open a workspace that is not there"
    );

    // Which is also what the count on the page is read from.
    let (_, kept) = state.db.run_counts(&made.id).await.unwrap();
    assert_eq!(kept, 0);
}

/// **Criterion 42c: there is no counter column.**
///
/// Asserted against the catalogue rather than against a struct, because the
/// thing that must not exist is the column — a stored counter would have three
/// writers and would need a backfill, to cache an answer an append-only table
/// already holds.
#[tokio::test]
async fn no_counter_column_exists_on_schedules() {
    let (state, _, _, _, _) = fixture().await;
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT column_name FROM information_schema.columns
          WHERE table_name = 'schedules' AND table_schema = current_schema()",
    )
    .fetch_all(state.db.pool())
    .await
    .unwrap();

    assert!(!columns.is_empty(), "the table is there to be checked");
    for absent in ["consecutive_failures", "keep_at_most", "catch_up_within"] {
        assert!(
            !columns.iter().any(|c| c == absent),
            "`{absent}` is deliberately absent and must not arrive as a default"
        );
    }
}

/// **Criterion 40: answering afterwards does not turn it back on**, and
/// neither does anything else — only a person.
#[tokio::test]
async fn nothing_turns_a_paused_schedule_back_on_by_itself() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Kept asking").await;

    for ago in [50, 40, 30, 20, 10] {
        record(&state, &made.id, ago, "finished", Some("needs_you"), None).await;
    }
    crate::schedules::settle::after_terminal(&state, &made.id)
        .await
        .unwrap();
    assert!(!state.db.schedule(&made.id).await.unwrap().unwrap().active);

    // A run that completes afterwards clears the streak — and the schedule
    // stays off, because `after_terminal` only ever pauses.
    record(&state, &made.id, 1, "finished", Some("clean"), None).await;
    crate::schedules::settle::after_terminal(&state, &made.id)
        .await
        .unwrap();
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(!row.active, "Firetower never turns a schedule back on");

    // And a person can.
    let Json(back) = super::schedules::resume_schedule(
        Acting(state.clone()),
        Extension(principal),
        Path(made.id.as_str().to_string()),
    )
    .await
    .unwrap();
    assert!(back.active);
    assert!(
        back.paused_reason.is_none(),
        "turning it on clears the rule"
    );
}

/// **Criterion 32: no cap anywhere, and the count is drawn in both switch
/// states.**
#[tokio::test]
async fn the_count_of_kept_workspaces_is_reported_whether_or_not_clean_runs_are_deleted() {
    let (state, principal, _, _, _) = fixture().await;
    for (name, delete) in [("Deletes", true), ("Keeps", false)] {
        let mut new = a_schedule(name, weekdays_at("08:30"));
        new.delete_clean_runs = delete;
        let made = create(&state, &principal, new).await.unwrap();
        let Json(read) = super::schedules::one_schedule(
            Acting(state.clone()),
            Extension(principal.clone()),
            Path(made.id.as_str().to_string()),
        )
        .await
        .unwrap();
        assert_eq!(read.workspaces_kept, 0, "{name}: a count, in both states");
    }
}

/// **Criterion 17 and 27: with no repository the switch is off and stays off.**
///
/// `session_work` answers an empty list for a workspace with nothing checked
/// out, so "nothing uncommitted" is vacuously true — a clean-run rule would
/// read a bare workspace as the safe case and delete every file the agent
/// made. The server refuses to store the switch on, whether or not the form
/// remembered to hide it.
#[tokio::test]
async fn a_schedule_with_no_repository_never_deletes_anything() {
    let (state, principal, _, _, _) = fixture().await;
    let mut new = a_schedule("Bare agent", weekdays_at("08:30"));
    new.delete_clean_runs = true;
    new.repo_id = None;
    let made = create(&state, &principal, new).await.unwrap();

    assert!(
        !made.delete_clean_runs,
        "the dangerous case, not the safe one — git never saw the directory"
    );
    assert!(made.repo_id.is_none());
}

/// A schedule naming somebody else's repository is refused, for the same
/// reason a session is: the lookup takes the person.
#[tokio::test]
async fn a_schedule_cannot_be_pointed_at_another_persons_repository() {
    let (state, principal, _, _, _) = fixture().await;
    let (_, hers) = somebody_elses_repository(&state, "ana").await;
    let mut new = a_schedule("Not mine", weekdays_at("08:30"));
    new.repo_id = Some(hers.id.clone());

    let refused = create(&state, &principal, new)
        .await
        .expect_err("not theirs to put on a clock");
    assert!(matches!(refused.code, ErrorCode::RepoNotConnected));
}

/// **Criterion 48 and 50: a launch refused for capacity is `refused`, carries
/// its `ErrorCode`, and takes no strike.**
///
/// Forced with an empty fleet, which is the refusal the floor produces by a
/// different road — what this asserts is the mapping, which is the part the
/// scheduler owns.
#[tokio::test]
async fn a_refused_launch_is_recorded_refused_and_moves_nothing() {
    let (state, principal, host, _, _) = fixture().await;
    // An empty fleet, which is what a refusal for capacity looks like from the
    // scheduler's side whatever emptied it — the floor narrowing to nothing is
    // the same `NoCapacity` by a different road, and the mapping is what this
    // is about.
    state.fleet.stop_supervising(&host.id).await;
    state.db.set_drained(&host.id, true).await.ok();

    let made = armed(&state, &principal, "No machine").await;
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();

    // Awaited rather than swept, so this asserts the mapping rather than
    // racing the task the sweep starts it on. The claim is the same one the
    // sweep would have written.
    let claim = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            1,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap()
        .unwrap();
    crate::schedules::launch::start(&state, &row, &claim, crate::schedules::launch::Why::Clock)
        .await
        .expect("a refusal is an outcome, not an error");

    let history = runs_of(&state, &made.id).await;
    let run = history
        .iter()
        .find(|r| r.state.is_terminal())
        .unwrap_or_else(|| panic!("the occurrence was settled; history is {history:#?}"))
        .clone();
    assert_eq!(run.state, ScheduleRunState::Refused, "nothing was started");
    assert_eq!(
        run.error_code.as_deref(),
        Some("NoCapacity"),
        "the ErrorCode verbatim, because the rule needs a predicate and detail is prose"
    );
    assert!(!run.workspace_kept);
    assert!(
        run.detail
            .as_deref()
            .unwrap_or_default()
            .starts_with("Refused."),
        "{:?}",
        run.detail
    );

    // And it is transparent: the schedule is still on and the streak is empty.
    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(row.active, "a refusal is not a failure");
}

/// **Criterion 24: a long gap produces one row naming the period.**
#[tokio::test]
async fn a_schedule_left_alone_for_a_year_gets_one_history_row_rather_than_thousands() {
    let (state, principal, _, _, _) = fixture().await;
    let made = create(
        &state,
        &principal,
        a_schedule(
            "Every quarter hour",
            Cadence::Custom {
                expr: "*/15 * * * *".into(),
            },
        ),
    )
    .await
    .unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .unwrap();

    due_since(&state, &made.id, Utc::now() - chrono::TimeDelta::days(365)).await;
    crate::schedules::sweep(&state, Utc::now() - chrono::TimeDelta::days(366))
        .await
        .unwrap();

    let history = runs_of(&state, &made.id).await;
    assert_eq!(history.len(), 1, "one row, not thirty-five thousand");
    assert_eq!(history[0].state, ScheduleRunState::Missed);
    let line = history[0].detail.as_deref().unwrap_or_default();
    assert!(line.contains("runs did not happen"), "{line}");
    assert!(line.contains("between"), "it names the period: {line}");

    // And the clock landed after the gap rather than inside it.
    let next = state.db.triggers_of(&made.id).await.unwrap()[0]
        .next_fire_at
        .expect("the clock advanced");
    assert!(next > Utc::now() - chrono::TimeDelta::minutes(20));
}

/// The sweep's own `tracing` event, read back. Defined beside `report`, in
/// `schedules::testing`, because the unit tests there use it too.
use crate::schedules::testing::{sweep_event, Logged};

/// **A pass that runs longer than half the interval is a warning.**
///
/// The sweep is a single loop awaiting each due trigger in turn, so the thing
/// that breaks it is the loop outgrowing the sixty seconds between passes.
/// This is the notice that it is heading there, with a pass to spare.
///
/// The pass here is real and so are the counts on its event; the synthetic
/// part is the clock it is measured against, because a test that genuinely
/// took thirty-one seconds is a test nobody runs.
#[tokio::test]
async fn a_pass_that_takes_longer_than_half_the_interval_warns() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "A slow pass").await;
    due_since(&state, &made.id, Utc::now()).await;
    let booted = clock_at(&state, &made.id).await.unwrap() - chrono::TimeDelta::seconds(1);

    let began = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(31))
        .expect("this machine has been up for longer than half a sweep interval");
    let (started, said) = Logged::around(crate::schedules::swept(&state, booted, began)).await;
    assert_eq!(started.unwrap(), 1, "it did its ordinary work as well");

    let line = sweep_event(&said);
    assert_eq!(line.level, tracing::Level::WARN, "{line:?}");
    assert!(
        line.message.contains("longer than half the interval"),
        "the line says what is wrong rather than leaving it to be derived: {:?}",
        line.message
    );
    // **What this does and does not prove.** `began` is injected, so this
    // says the duration is measured from `began` and not from some later
    // point inside the pass — it does *not* say where the production clock
    // starts, because `sweep` is what chooses that and this calls `swept`.
    // `the_duration_covers_the_wait_for_a_connection_to_take_the_lock_with`
    // is the test that pins the origin, through `sweep` itself.
    assert!(
        line.fields["duration_ms"].parse::<u64>().unwrap() >= 30_000,
        "measured from when the pass began: {line:?}"
    );
    assert_eq!(line.fields["triggers"], "1");
    assert_eq!(line.fields["started"], "1");
    assert_eq!(line.fields["outcome"], "ok");
    assert_eq!(line.fields["error"], "");
}

/// **And an ordinary pass is not a warning**, so the one above means
/// something.
#[tokio::test]
async fn an_ordinary_pass_reports_its_duration_and_what_it_looked_at() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "An ordinary pass").await;
    due_since(&state, &made.id, Utc::now()).await;
    let booted = clock_at(&state, &made.id).await.unwrap() - chrono::TimeDelta::seconds(1);

    let (started, said) = Logged::around(crate::schedules::sweep(&state, booted)).await;
    assert_eq!(started.unwrap(), 1);

    let line = sweep_event(&said);
    assert_eq!(line.level, tracing::Level::INFO, "{line:?}");
    assert_eq!(
        line.fields["triggers"], "1",
        "one due trigger was looked at"
    );
    assert_eq!(line.fields["started"], "1");
    assert_eq!(line.fields["outcome"], "ok");
    // Present and numeric is the whole assertion: the value is the machine's
    // business, the field name is the contract.
    line.fields["duration_ms"].parse::<u64>().expect("a number");
    line.fields["lock_ms"].parse::<u64>().expect("a number");
}

/// **The clock starts before the lock, and this is what says so.**
///
/// The duration has to cover the whole pass — including the wait for a pool
/// connection to take the advisory lock with — or it reads as healthy in
/// exactly the case this ticket exists to catch: a scheduler that is late
/// because the pool is busy. Every other test here injects the instant the
/// pass began, so none of them can see where `sweep` puts it.
///
/// So the wait is made real. The test pool is two connections; both are held,
/// and both are given back a few hundred milliseconds later, which `sweep`
/// spends inside `pool.acquire()` before it has done anything at all.
///
/// `acquire` rather than anything else on the pool deliberately — it is the
/// one call that means the same thing on both sides of the pool rework
/// happening in parallel to this.
#[tokio::test]
async fn the_duration_covers_the_wait_for_a_connection_to_take_the_lock_with() {
    let (state, _, _, _, _) = fixture().await;

    let first = state.db.pool().acquire().await.expect("a connection");
    let second = state.db.pool().acquire().await.expect("the other one");

    // Both back at once: the pass needs one for the lock it holds throughout
    // and one for its queries, so releasing only half of them would starve it
    // rather than delay it.
    let give_back = async {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        drop(first);
        drop(second);
    };
    let sweeping = Logged::around(crate::schedules::sweep(&state, Utc::now()));
    let (_, (outcome, said)) = tokio::join!(give_back, sweeping);
    outcome.expect("the pass ran once it had a connection");

    let line = sweep_event(&said);
    let duration: u64 = line.fields["duration_ms"].parse().expect("a number");
    let waited: u64 = line.fields["lock_ms"].parse().expect("a number");

    assert!(
        waited >= 300,
        "the wait for a connection is what `lock_ms` is for: {line:?}"
    );
    // **The assertion that pins the origin.** Were the clock started after
    // the lock, `duration_ms` would be the pass alone — single-digit
    // milliseconds here — and would fall below a `lock_ms` of 400.
    assert!(
        duration >= waited,
        "the duration covers the lock rather than starting after it: {line:?}"
    );
}

/// **A pass that found the lock held still reports itself.**
///
/// One of the two paths a duration recorded at the end of the happy path
/// would be missing from — and the one that makes a standby control plane
/// tell itself apart from a scheduler that has stopped looking.
///
/// At `DEBUG`, not `INFO`: a standby idles once a minute for as long as it
/// runs, and 1,440 lines a day saying "not me" is noise in the log this
/// event exists to make readable.
#[tokio::test]
async fn a_pass_that_could_not_take_the_lock_still_reports_itself() {
    let (state, _, _, _, _) = fixture().await;
    let held = state
        .db
        .take_scheduler_lock()
        .await
        .unwrap()
        .expect("nothing else holds it");

    let (started, said) = Logged::around(crate::schedules::sweep(&state, Utc::now())).await;
    assert_eq!(started.unwrap(), 0);

    let line = sweep_event(&said);
    assert_eq!(line.fields["outcome"], "idle");
    assert_eq!(
        line.level,
        tracing::Level::DEBUG,
        "a standby is not worth a line a minute at INFO"
    );
    line.fields["duration_ms"].parse::<u64>().expect("a number");

    held.release().await;
}

/// **Criterion 56: a disabled owner stops the schedule.**
///
/// `set_disabled` ends their browser sessions and nothing else, so without
/// this gate their schedules would fire forever and nothing in the launch path
/// would notice. It pauses as well as refusing, so that re-enabling the person
/// does not silently re-arm six months of automation.
#[tokio::test]
async fn a_disabled_owner_stops_their_schedules() {
    let (state, principal, _, _, _) = fixture().await;
    // A colleague, because the administrator who runs the fixture is the only
    // one and `set_disabled` rightly refuses to lock an installation out.
    let (them, _) = somebody_elses_repository(&state, "ana").await;
    the_owners_subscription(&state, &them).await;
    let id = ft_core::ScheduleId::new();
    super::schedules::write_one(
        &state,
        &org_of(&state).await,
        &them,
        &them,
        &id,
        a_schedule("Runs as somebody", weekdays_at("08:30")),
        true,
    )
    .await
    .unwrap();
    assert!(state
        .db
        .approve_schedule(&id, &them, 1, None)
        .await
        .unwrap());
    state.db.set_schedule_active(&id, true, None).await.unwrap();
    let made = state.db.schedule(&id).await.unwrap().unwrap();

    state
        .accounts
        .set_disabled(
            &state.accounts.org().await.unwrap(),
            &ft_core::UserId::from_stored(them.clone()),
            true,
        )
        .await
        .unwrap();
    let _ = &principal;

    due_since(&state, &made.id, Utc::now()).await;
    let booted = clock_at(&state, &made.id).await.unwrap() - chrono::TimeDelta::seconds(1);
    crate::schedules::sweep(&state, booted).await.unwrap();
    for _ in 0..100 {
        if !state.db.schedule(&made.id).await.unwrap().unwrap().active {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(!row.active);
    assert_eq!(row.paused_reason.as_deref(), Some("owner_disabled"));

    let run = runs_of(&state, &made.id)
        .await
        .into_iter()
        .find(|r| r.state.is_terminal())
        .expect("it was recorded");
    assert_eq!(
        run.state,
        ScheduleRunState::Refused,
        "nothing was started, no secret read"
    );
}

/// **Criteria 43–46, over MCP: an agent proposes and the row is off.**
#[tokio::test]
async fn an_agent_proposes_a_schedule_that_has_never_run() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let lead = an_agent_at_work(&state, &host, &owner).await;

    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "p1",
            "propose_schedule",
            serde_json::json!({
                "name": "Close the loop on stale branches",
                "prompt": "List every branch with no commit in 30 days. Delete nothing.",
                "cadence": "monthly",
                "at": "09:00",
                "dayOfMonth": 1,
                "timezone": "Europe/Paris",
            }),
        ),
    )
    .await
    .expect("an agent may propose one");

    assert!(said.contains("off"), "it says so to the agent: {said}");
    let Json(library) =
        super::schedules::list_schedules(Acting(state.clone()), Extension(principal.clone()))
            .await
            .unwrap();
    let proposed = library
        .iter()
        .find(|s| s.name == "Close the loop on stale branches")
        .expect("it is in the library immediately");
    assert!(!proposed.active);
    assert!(proposed.approved_at.is_none());
    assert!(
        proposed.made.by_agent,
        "and the row says where it came from"
    );
    assert!(proposed.made.from_session_id.is_some(), "with a link back");
    assert_eq!(
        state.db.schedules_due(Utc::now(), 20).await.unwrap().len(),
        0
    );

    // **Criterion 45: it may not approve, and it may not resume.**
    for forbidden in [
        "approve_schedule",
        "resume_schedule",
        "update_schedule",
        "delete_schedule",
    ] {
        let refused = crate::delegate::handle(
            &state,
            &asks(
                &host,
                &lead,
                "p2",
                forbidden,
                serde_json::json!({ "name": "Close the loop on stale branches" }),
            ),
        )
        .await;
        assert!(
            refused.is_err(),
            "`{forbidden}` is not something a session can ask Firetower for"
        );
    }

    // **Criterion 47: and there is no tool that ends a workspace.**
    for absent in [
        "end_workspace",
        "destroy_session",
        "delete_workspace",
        "end_session",
    ] {
        assert!(
            crate::delegate::handle(
                &state,
                &asks(&host, &lead, "p3", absent, serde_json::json!({})),
            )
            .await
            .is_err(),
            "`{absent}` must not exist"
        );
    }
}

/// An agent may pause one, and may not turn it back on.
#[tokio::test]
async fn an_agent_may_stop_a_schedule_and_not_start_one() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let lead = an_agent_at_work(&state, &host, &owner).await;
    let made = armed(&state, &principal, "Noisy").await;

    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "s1",
            "pause_schedule",
            serde_json::json!({ "name": "Noisy" }),
        ),
    )
    .await
    .expect("an agent may stop one");
    assert!(said.contains("cannot turn it back on"), "{said}");

    let row = state.db.schedule(&made.id).await.unwrap().unwrap();
    assert!(!row.active);
    assert!(
        row.paused_reason.is_none(),
        "somebody paused this, which reads differently from a schedule that gave up"
    );
}

/* ── Agent teams ─────────────────────────────────────────────────────────

The specification's load-bearing conditions, as behaviour. A profile is
identity; a team is structure; and the only thing that decides whether a
`spawn` is refused is the children of the position a session occupies. */

/// Make a profile with nothing on it but what it is.
async fn a_profile(state: &AppState, owner: &str, name: &str) -> String {
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(owner).await.unwrap();
    let new: crate::roles::NewRole = serde_json::from_value(serde_json::json!({
        "name": name,
        "does": format!("does the {name} part"),
        "placement": "here",
        "instructions": format!("Be the {name}."),
    }))
    .unwrap();
    state
        .roles
        .create(&org, owner, &slug, &new)
        .await
        .unwrap()
        .as_str()
        .to_string()
}

/// A1 and A2: a profile that leads one team arrives bare in another, and one
/// profile can hold two positions with different instructions in each.
#[tokio::test]
async fn a_profile_in_two_teams_brings_nothing_with_it() {
    let (state, _principal, host, _ready, owner) = fixture().await;
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(&owner).await.unwrap();
    let manager = a_profile(&state, &owner, "Engineering Manager").await;
    let engineer = a_profile(&state, &owner, "Engineer").await;
    let designer = a_profile(&state, &owner, "Designer").await;

    // Product: the manager leads, with a designer and two engineers under it.
    // Two positions of one profile, told apart only by what they are told.
    let product: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Product",
        "positions": [
            { "key": "lead", "profile": manager },
            { "key": "d", "parent": "lead", "profile": designer },
            { "key": "web", "parent": "lead", "profile": engineer,
              "extraInstructions": "Owns the web client." },
            { "key": "api", "parent": "lead", "profile": engineer,
              "extraInstructions": "Owns the API and the migrations." },
        ],
    }))
    .unwrap();
    let product = state
        .agent_teams
        .create(&org, &owner, &slug, None, &product)
        .await
        .unwrap();

    // Platform: the *same* manager profile, under somebody else, with nothing
    // under it. Adding it here must not bring Product's three along.
    let other_lead = a_profile(&state, &owner, "Head of Platform").await;
    let platform: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Platform",
        "positions": [
            { "key": "lead", "profile": other_lead },
            { "key": "em", "parent": "lead", "profile": manager },
        ],
    }))
    .unwrap();
    state
        .agent_teams
        .create(&org, &owner, &slug, None, &platform)
        .await
        .unwrap();

    let teams = state
        .agent_teams
        .visible(&owner, crate::access::Level::Viewer)
        .await
        .unwrap();
    let product_now = teams.iter().find(|t| t.name == "Product").unwrap();
    let platform_now = teams.iter().find(|t| t.name == "Platform").unwrap();
    assert_eq!(
        product_now.size(),
        4,
        "Product is the lead and three under it"
    );
    assert_eq!(
        platform_now.size(),
        2,
        "the manager arrived in Platform bare — its Product team did not travel with it"
    );
    let em_in_platform = platform_now
        .positions
        .iter()
        .find(|p| p.profile == manager)
        .unwrap();
    assert!(
        platform_now.children_of(&em_in_platform.id).is_empty(),
        "A1: a profile that leads another team has no children here"
    );

    // A2: the same profile, two positions, same name, different instructions.
    let lead = product_now.lead().unwrap();
    let engineers: Vec<_> = product_now
        .children_of(&lead.id)
        .into_iter()
        .filter(|p| p.profile == engineer)
        .collect();
    assert_eq!(engineers.len(), 2);
    assert_eq!(
        engineers[0].name, engineers[1].name,
        "one profile, one name"
    );
    assert_ne!(
        engineers[0].extra_instructions, engineers[1].extra_instructions,
        "A2: what tells two positions of one profile apart"
    );

    // And the profile itself never gained children by being put in a team.
    let read = state
        .roles
        .one(&owner, &manager, crate::access::Level::Viewer)
        .await
        .unwrap()
        .unwrap();
    assert!(
        !read.can_delegate && read.delegate_scope.is_empty(),
        "the map must never write a roles row"
    );
    let _ = product;
    state.fleet.stop_supervising(&host.id).await;
}

/// A3: a profile started without a team cannot delegate, and the refusal says
/// why — and the same profile in a team can.
#[tokio::test]
async fn reach_comes_from_the_position_and_nowhere_else() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(&owner).await.unwrap();
    let manager = a_profile(&state, &owner, "Engineering Manager").await;
    let engineer = a_profile(&state, &owner, "Engineer").await;
    let stranger = a_profile(&state, &owner, "Stranger").await;

    let team: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Product",
        "positions": [
            { "key": "lead", "profile": manager },
            { "key": "e", "parent": "lead", "profile": engineer },
        ],
    }))
    .unwrap();
    let team = state
        .agent_teams
        .create(&org, &owner, &slug, None, &team)
        .await
        .unwrap();
    let read = state
        .agent_teams
        .one(&owner, team.as_str(), crate::access::Level::Viewer)
        .await
        .unwrap()
        .unwrap();
    let lead_position = read.lead().unwrap().clone();

    // Bare: the manager profile, started on its own.
    let bare = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &bare,
            &host.id,
            &owner,
            None,
            "On its own",
            "do a thing",
            Some("agent/bare"),
            Some("main"),
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
    state.db.set_profile(&bare, &manager).await.unwrap();

    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &bare,
            "r1",
            "spawn",
            serde_json::json!({ "goal": "build it", "role": "Engineer" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("not in a team"),
        "A3: a profile with no team cannot delegate, and says why — got {refused}"
    );
    assert!(
        refused.contains("Agent teams"),
        "and the refusal names where to fix it — got {refused}"
    );

    // The same profile, standing in the team.
    let inside = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &inside,
            &host.id,
            &owner,
            None,
            "Leading Product",
            "do a thing",
            Some("agent/lead"),
            Some("main"),
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
    state.db.set_profile(&inside, &manager).await.unwrap();
    state
        .db
        .set_position(&inside, team.as_str(), &lead_position.id)
        .await
        .unwrap();

    // Somebody outside the team reads as *not there*, not as *not allowed*.
    let off_team = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &inside,
            "r2",
            "spawn",
            serde_json::json!({ "goal": "x", "role": "Stranger" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        off_team.contains("no subagent called \"Stranger\""),
        "a profile off the team is absent, not refused — got {off_team}"
    );
    assert!(
        off_team.contains("Engineer"),
        "and the ones it can use are named — got {off_team}"
    );
    let _ = stranger;

    // And the one under it works, and the child is left standing on its own
    // position — which is what lets a team have depth.
    let ok = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &inside,
            "r3",
            "spawn",
            serde_json::json!({ "goal": "build the thing", "role": "Engineer" }),
        ),
    )
    .await
    .unwrap();
    assert!(ok.starts_with("Started"), "it started — got {ok}");
    let child = child_of(&state, &inside, "r3").await;
    assert_eq!(
        child.profile_id.as_deref(),
        Some(engineer.as_str()),
        "and it is the profile the position references"
    );
    let under = read.children_of(&lead_position.id);
    assert_eq!(
        child.position_id.as_deref(),
        Some(under[0].id.as_str()),
        "the child stands on the position it was spawned into"
    );
    assert_eq!(child.team_id.as_deref(), Some(team.as_str()));

    state.fleet.stop_supervising(&host.id).await;
}

/// A session in no team at all hands a whole team the work, and the child
/// stands on that team's lead.
///
/// **The case the `team` argument exists for.** Reach is the children of the
/// position a session occupies, and a session started as "Just an agent" has
/// no position — so before this it could never hand work to anybody and there
/// was no way to acquire reach later. `team` is a different verb rather than
/// a looser check: it starts the team's lead, which is what a person does from
/// the composer, and reach itself is untouched.
#[tokio::test]
async fn a_session_in_no_team_starts_a_whole_team_as_its_child() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(&owner).await.unwrap();
    let boss = a_profile(&state, &owner, "Boss").await;
    let writer = a_profile(&state, &owner, "Writer").await;
    let designer = a_profile(&state, &owner, "Designer").await;

    let team: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Product",
        "positions": [
            { "key": "lead", "profile": boss },
            { "key": "w", "parent": "lead", "profile": writer },
            { "key": "d", "parent": "lead", "profile": designer },
        ],
    }))
    .unwrap();
    let team = state
        .agent_teams
        .create(&org, &owner, &slug, None, &team)
        .await
        .unwrap();
    let read = state
        .agent_teams
        .one(&owner, team.as_str(), crate::access::Level::Viewer)
        .await
        .unwrap()
        .unwrap();
    let lead_position = read.lead().unwrap().clone();

    // Just an agent: no profile, no position, nothing to hand work to.
    let bare = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &bare,
            &host.id,
            &owner,
            None,
            "Just an agent",
            "do a thing",
            Some("agent/bare"),
            Some("main"),
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

    // `role` is unchanged: with no position there is no reach, and naming one
    // of Product's members is still refused.
    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &bare,
            "r1",
            "spawn",
            serde_json::json!({ "goal": "x", "role": "Writer" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("not in a team"),
        "reach is untouched — got {refused}"
    );

    /* The plan leg: it resolves the name, and says what starting it would
    run. These are the words that reach the person on the card, so they are
    asserted here rather than taken on trust. */
    let plan = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &bare,
            "p1",
            "plan_team_spawn",
            // Lower case on purpose: a name resolves the way `role` does.
            serde_json::json!({ "goal": "ship it", "team": "product" }),
        ),
    )
    .await
    .unwrap();
    let plan: serde_json::Value = serde_json::from_str(&plan).expect("the plan is json");
    assert_eq!(plan["teamId"].as_str(), Some(team.as_str()));
    assert_eq!(plan["positionId"].as_str(), Some(lead_position.id.as_str()));
    let starting = plan["starting"].as_str().unwrap_or_default();
    assert!(starting.contains("Product"), "{starting}");
    assert!(starting.contains("Boss"), "{starting}");
    let agents = plan["agents"].as_str().unwrap_or_default();
    assert!(
        agents.contains("Boss starts now") && agents.contains("2 more"),
        "the card says what it would run — got {agents}"
    );

    // And the commit starts it, by the ids the plan resolved.
    let started = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &bare,
            "c1",
            "commit_team_spawn",
            serde_json::json!({
                "goal": "ship it",
                "teamId": team.as_str(),
                "positionId": lead_position.id,
                "fingerprint": plan["fingerprint"],
            }),
        ),
    )
    .await
    .unwrap();
    assert!(started.starts_with("Started"), "it started — got {started}");

    let child = child_of(&state, &bare, "c1").await;
    assert_eq!(
        child.profile_id.as_deref(),
        Some(boss.as_str()),
        "the child is the team's lead profile"
    );
    assert_eq!(
        child.position_id.as_deref(),
        Some(lead_position.id.as_str()),
        "standing on the team's lead position, which is what hands it the tree"
    );
    assert_eq!(child.team_id.as_deref(), Some(team.as_str()));

    /* **The brief names Product's members**, which it can only do by reading
    Product and Product's lead. The session that asked stands nowhere, so a
    brief composed from *its* standing would tell the child it leads nobody
    while `reach_of` quietly handed it Product's whole first level. */
    let brief = child.prompt.clone();
    assert!(brief.contains("Product team"), "{brief}");
    assert!(brief.contains("Writer"), "{brief}");
    assert!(brief.contains("Designer"), "{brief}");
    assert!(
        brief.contains("`role`"),
        "and told how to hand to them — got {brief}"
    );
    let _ = (writer, designer);

    state.fleet.stop_supervising(&host.id).await;
}

/// A scheduled run holding a session, which is what `started_by_a_schedule`
/// reads.
///
/// Made through `claim_run` and `set_run_session` — the two calls the
/// scheduler itself makes — rather than by writing the row, so the fixture
/// cannot drift from the path.
async fn a_scheduled_run_for(
    state: &AppState,
    principal: &crate::auth::Principal,
    name: &str,
    session: &ft_core::SessionId,
) -> ft_core::ScheduleRunId {
    let made = armed(state, principal, name).await;
    let run = ft_core::ScheduleRunId::new();
    state
        .db
        .claim_run(
            &run,
            &made.id,
            None,
            Utc::now(),
            made.revision,
            "cron",
            "running",
            None,
            false,
        )
        .await
        .unwrap()
        .expect("the run was claimed");
    state.db.set_run_session(&run, session).await.unwrap();
    /* **The premise, asserted.** `set_run_session` is an unconditional
    `UPDATE` that reports nothing, so a run this did not actually attach to
    would leave the caller testing a session no schedule owns — and a refusal
    that never fired would look exactly like a refusal that did. The same
    guard the child helper carries, for the same reason. */
    assert!(
        state.db.started_by_a_schedule(session).await.unwrap(),
        "the premise: a schedule really did start this session"
    );
    run
}

/// A team is started at the top, and only at the top.
///
/// **The bound is the point.** One team is bounded by `MAX_DEPTH` and
/// `MAX_POSITIONS`; B's lead launching C, whose lead launches D, is bounded by
/// nothing. Relaxing this later adds something; finding it unbounded in
/// production does not.
///
/// Both refusals are in `plan_team_spawn`, so **no card is ever raised for a
/// session that was going to be refused** — a person must not be asked to
/// approve something that cannot happen.
#[tokio::test]
async fn only_a_top_level_session_starts_a_team() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(&owner).await.unwrap();
    let boss = a_profile(&state, &owner, "Boss").await;
    let writer = a_profile(&state, &owner, "Writer").await;
    let team: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Product",
        "positions": [
            { "key": "lead", "profile": boss },
            { "key": "w", "parent": "lead", "profile": writer },
        ],
    }))
    .unwrap();
    let team = state
        .agent_teams
        .create(&org, &owner, &slug, None, &team)
        .await
        .unwrap();

    /* A session, optionally a child of another. The lineage is a write of
    its own — `insert_session` has no parent argument, and `set_lineage` is
    what `create_session_as` calls after the insert. */
    let session = |parent: Option<&ft_core::SessionId>| {
        let state = state.clone();
        let host = host.id.clone();
        let owner = owner.clone();
        let parent = parent.cloned();
        async move {
            let id = ft_core::SessionId::new();
            state
                .db
                .insert_session(
                    &id,
                    &host,
                    &owner,
                    None,
                    "Working",
                    "do a thing",
                    Some("agent/x"),
                    Some("main"),
                    "ClaudeCode",
                    ft_core::WorkspaceSize::Medium,
                    ft_core::Share::Equal,
                    &ft_core::Step::plan(true, false),
                    None,
                )
                .await
                .unwrap();
            if let Some(parent) = &parent {
                state.db.set_lineage(&id, parent, None, None).await.unwrap();
                assert!(
                    state
                        .db
                        .session(&id)
                        .await
                        .unwrap()
                        .unwrap()
                        .parent_id
                        .is_some(),
                    "the premise: this session really is a child"
                );
            }
            id
        }
    };

    let lead = session(None).await;
    let child = session(Some(&lead)).await;

    // A child is refused, and told what to do instead rather than that it
    // cannot delegate — `role` is untouched.
    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &child,
            "p1",
            "plan_team_spawn",
            serde_json::json!({ "goal": "x", "team": "Product" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("a team is started at the top"),
        "the rule — got {refused}"
    );
    assert!(
        refused.contains("hand-back") && refused.contains("the session that started you"),
        "and what to do instead — got {refused}"
    );
    assert!(
        refused.contains("`role` still hands work to the positions under you"),
        "and that its own reach is unchanged — got {refused}"
    );
    // Refused before the name is resolved, so a child is never handed the
    // list of teams `list_teams` already refuses to give it.
    assert!(!refused.contains("Teams you can start"), "{refused}");

    /* A scheduled run is top-level, so it is exactly the session that would
    reach a card and then wait for somebody who never arrives. Refused in the
    same leg instead, so the run fails with a sentence rather than burning
    its clock. */
    let scheduled = session(None).await;
    let run = a_scheduled_run_for(&state, &principal, "Nightly", &scheduled).await;
    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &scheduled,
            "p2",
            "plan_team_spawn",
            serde_json::json!({ "goal": "x", "team": "Product" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("nobody is watching a scheduled run"),
        "the rule — got {refused}"
    );
    assert!(
        refused.contains("A schedule can name a team"),
        "and the way to actually get it — got {refused}"
    );
    let _ = run;

    // The lead, which is neither, still gets its plan.
    let plan = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "p3",
            "plan_team_spawn",
            serde_json::json!({ "goal": "x", "team": "Product" }),
        ),
    )
    .await
    .unwrap();
    let plan: serde_json::Value = serde_json::from_str(&plan).unwrap();
    assert_eq!(plan["teamId"].as_str(), Some(team.as_str()));

    state.fleet.stop_supervising(&host.id).await;
}

/// A team edited between the card and the answer starts nothing.
///
/// **A human approval is attached to a shape, not to an id.** The card says
/// *the Product team, led by Boss, Boss starts now and can hand work to 2
/// more*. `AgentTeams::replace` keeps the lead's row and swaps the profile it
/// references — it says so in as many words — so a lead replaced after the
/// card resolves to the same `positionId`, still parentless, and the two
/// checks that look at ids both pass. What starts is a profile nobody saw,
/// standing on Product's lead position with the whole tree under it.
///
/// `profile_fingerprint` is the backstop, and is the same mechanism a
/// schedule uses to pin a team's shape at approval.
#[tokio::test]
async fn a_team_redrawn_after_the_card_starts_nothing() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(&owner).await.unwrap();
    let boss = a_profile(&state, &owner, "Boss").await;
    let writer = a_profile(&state, &owner, "Writer").await;
    let usurper = a_profile(&state, &owner, "Usurper").await;

    let team: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Product",
        "positions": [
            { "key": "lead", "profile": boss },
            { "key": "w", "parent": "lead", "profile": writer },
        ],
    }))
    .unwrap();
    let team = state
        .agent_teams
        .create(&org, &owner, &slug, None, &team)
        .await
        .unwrap();

    let bare = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &bare,
            &host.id,
            &owner,
            None,
            "Just an agent",
            "do a thing",
            Some("agent/bare"),
            Some("main"),
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

    // The plan, which is what the card is written from.
    let plan = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &bare,
            "p1",
            "plan_team_spawn",
            serde_json::json!({ "goal": "ship it", "team": "Product" }),
        ),
    )
    .await
    .unwrap();
    let plan: serde_json::Value = serde_json::from_str(&plan).expect("the plan is json");
    assert!(
        plan["starting"]
            .as_str()
            .unwrap_or_default()
            .contains("Boss"),
        "the card named Boss — {plan}"
    );
    let fingerprint = plan["fingerprint"]
        .as_str()
        .expect("a fingerprint")
        .to_string();

    /* Somebody redraws the team while the card is open, replacing its lead.
    The root row stays; only the profile it references changes. */
    let swapped: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Product",
        "positions": [
            { "key": "lead", "profile": usurper },
            { "key": "w", "parent": "lead", "profile": writer },
        ],
    }))
    .unwrap();
    assert!(state
        .agent_teams
        .replace(&owner, team.as_str(), &swapped)
        .await
        .unwrap());
    let read = state
        .agent_teams
        .one(&owner, team.as_str(), crate::access::Level::Viewer)
        .await
        .unwrap()
        .unwrap();
    let lead_now = read.lead().unwrap();
    assert_eq!(
        lead_now.id,
        plan["positionId"].as_str().unwrap(),
        "the premise: the lead's row is the same row, so the ids still resolve"
    );
    assert!(
        lead_now.parent.is_none(),
        "and it is still parentless, so the re-parent check cannot see this"
    );
    assert_eq!(lead_now.name, "Usurper", "but it is a different profile");

    /* The person says yes to what they were shown. Nothing starts.

    Failing loudly rather than with `unwrap_err`: when this check is not
    there the commit *succeeds*, and what the failure has to say is which
    profile it started — otherwise the output says only "expected Err, got
    Ok" and the next person has to go and find out what that meant. */
    let outcome = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &bare,
            "c1",
            "commit_team_spawn",
            serde_json::json!({
                "goal": "ship it",
                "teamId": team.as_str(),
                "positionId": plan["positionId"],
                "fingerprint": fingerprint,
            }),
        ),
    )
    .await;
    let refused = match outcome {
        Err(e) => e.to_string(),
        Ok(said) => {
            let child = child_of(&state, &bare, "c1").await;
            let on = state
                .roles
                .unscoped(child.profile_id.as_deref().unwrap_or_default())
                .await
                .unwrap()
                .map(|r| r.name)
                .unwrap_or_else(|| "nothing".into());
            panic!(
                "a team redrawn after the card started anyway: {said}\n\
                 The child is on the \"{on}\" profile. The card said Boss, and the person \
                 agreed to Boss."
            );
        }
    };
    assert!(
        refused.contains("changed after the person agreed"),
        "the refusal says the team moved under them — got {refused}"
    );
    assert!(refused.contains("Nothing was started"), "{refused}");
    assert!(
        state.db.child_by_req(&bare, "c1").await.unwrap().is_none(),
        "and nothing was started"
    );

    // Asked again, against the team as it is now, it starts.
    let again = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &bare,
            "p2",
            "plan_team_spawn",
            serde_json::json!({ "goal": "ship it", "team": "Product" }),
        ),
    )
    .await
    .unwrap();
    let again: serde_json::Value = serde_json::from_str(&again).unwrap();
    assert_ne!(
        again["fingerprint"].as_str(),
        Some(fingerprint.as_str()),
        "a redrawn team is a different shape"
    );
    let started = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &bare,
            "c2",
            "commit_team_spawn",
            serde_json::json!({
                "goal": "ship it",
                "teamId": team.as_str(),
                "positionId": again["positionId"],
                "fingerprint": again["fingerprint"],
            }),
        ),
    )
    .await
    .unwrap();
    assert!(started.starts_with("Started"), "{started}");
    let child = child_of(&state, &bare, "c2").await;
    assert_eq!(child.profile_id.as_deref(), Some(usurper.as_str()));

    state.fleet.stop_supervising(&host.id).await;
}

/// Starting team B's lead is all a session inside team A gains. B's own
/// members are still not names it can pass as `role`.
#[tokio::test]
async fn a_team_launch_does_not_widen_what_role_resolves_against() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(&owner).await.unwrap();
    let manager = a_profile(&state, &owner, "Engineering Manager").await;
    let engineer = a_profile(&state, &owner, "Engineer").await;
    let boss = a_profile(&state, &owner, "Boss").await;
    let writer = a_profile(&state, &owner, "Writer").await;

    let a: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Platform",
        "positions": [
            { "key": "lead", "profile": manager },
            { "key": "e", "parent": "lead", "profile": engineer },
        ],
    }))
    .unwrap();
    let a = state
        .agent_teams
        .create(&org, &owner, &slug, None, &a)
        .await
        .unwrap();
    let b: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Product",
        "positions": [
            { "key": "lead", "profile": boss },
            { "key": "w", "parent": "lead", "profile": writer },
        ],
    }))
    .unwrap();
    let b = state
        .agent_teams
        .create(&org, &owner, &slug, None, &b)
        .await
        .unwrap();
    let read_a = state
        .agent_teams
        .one(&owner, a.as_str(), crate::access::Level::Viewer)
        .await
        .unwrap()
        .unwrap();
    let a_lead = read_a.lead().unwrap().clone();

    // Standing on Platform's lead: it reaches Engineer and nobody else.
    let inside = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &inside,
            &host.id,
            &owner,
            None,
            "Leading Platform",
            "do a thing",
            Some("agent/inside"),
            Some("main"),
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
    state.db.set_profile(&inside, &manager).await.unwrap();
    state
        .db
        .set_position(&inside, a.as_str(), &a_lead.id)
        .await
        .unwrap();

    // **Writer is in Product, which this session is not in.** It reads as
    // absent, exactly as it did before `team` existed, and the refusal names
    // what is actually reachable.
    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &inside,
            "r1",
            "spawn",
            serde_json::json!({ "goal": "x", "role": "Writer" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("no subagent called \"Writer\""),
        "a member of another team is absent, not refused — got {refused}"
    );
    assert!(
        refused.contains("Engineer") && !refused.contains("Boss"),
        "and only this position's children are named — got {refused}"
    );

    // Product's *lead* is the one thing it gained, and only through `team`.
    let plan = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &inside,
            "p1",
            "plan_team_spawn",
            serde_json::json!({ "goal": "ship it", "team": "Product" }),
        ),
    )
    .await
    .unwrap();
    let plan: serde_json::Value = serde_json::from_str(&plan).expect("the plan is json");
    assert_eq!(plan["teamId"].as_str(), Some(b.as_str()));

    state.fleet.stop_supervising(&host.id).await;
}

/// Naming your own lead gets its own refusal, rather than "no subagent called
/// that" — which tells an agent a profile does not exist when it plainly does.
#[tokio::test]
async fn naming_your_own_lead_is_not_a_not_found() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(&owner).await.unwrap();
    let manager = a_profile(&state, &owner, "Engineering Manager").await;
    let engineer = a_profile(&state, &owner, "Engineer").await;
    let qa = a_profile(&state, &owner, "QA").await;
    let team: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Product",
        "positions": [
            { "key": "lead", "profile": manager },
            { "key": "e", "parent": "lead", "profile": engineer },
            { "key": "q", "parent": "e", "profile": qa },
        ],
    }))
    .unwrap();
    let team = state
        .agent_teams
        .create(&org, &owner, &slug, None, &team)
        .await
        .unwrap();
    let read = state
        .agent_teams
        .one(&owner, team.as_str(), crate::access::Level::Viewer)
        .await
        .unwrap()
        .unwrap();
    let lead = read.lead().unwrap();
    let engineer_position = read.children_of(&lead.id)[0].clone();

    // A session standing where the Engineer stands: it leads QA, and reports
    // to the Engineering Manager.
    let middle = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &middle,
            &host.id,
            &owner,
            None,
            "In the middle",
            "do a thing",
            Some("agent/mid"),
            Some("main"),
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
    state.db.set_profile(&middle, &engineer).await.unwrap();
    state
        .db
        .set_position(&middle, team.as_str(), &engineer_position.id)
        .await
        .unwrap();

    let upward = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &middle,
            "u1",
            "spawn",
            serde_json::json!({ "goal": "x", "role": "Engineering Manager" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        upward.contains("above you"),
        "naming your own lead has its own sentence — got {upward}"
    );
    assert!(
        !upward.contains("no subagent called"),
        "and it is not a not-found — got {upward}"
    );

    // A child *can* spawn now. That is the whole of what depth means.
    let down = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &middle,
            "u2",
            "spawn",
            serde_json::json!({ "goal": "check it", "role": "QA" }),
        ),
    )
    .await
    .unwrap();
    assert!(
        down.starts_with("Started"),
        "a position two levels down starts — got {down}"
    );
    assert_eq!(
        child_of(&state, &middle, "u2").await.profile_id.as_deref(),
        Some(qa.as_str()),
        "and it is QA, which only this position could reach"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// The MCP server draws a team, and refuses to put delegation on a profile.
#[tokio::test]
async fn the_mcp_server_draws_a_team_and_refuses_the_old_delegation() {
    let (state, _principal, host, _ready, owner) = fixture().await;
    let lead = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &lead,
            &host.id,
            &owner,
            None,
            "Configuring",
            "set things up",
            Some("agent/cfg"),
            Some("main"),
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

    // Three profiles, made the way an agent makes them.
    for (name, does) in [
        ("Engineering Manager", "Leads delivery"),
        ("Engineer", "Writes the code"),
        ("QA", "Checks a branch"),
    ] {
        crate::delegate::handle(
            &state,
            &asks(
                &host,
                &lead,
                name,
                "create_profile",
                serde_json::json!({ "name": name, "does": does }),
            ),
        )
        .await
        .unwrap();
    }

    // Delegation on a profile is refused by name, and nothing is written.
    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "bad",
            "create_profile",
            serde_json::json!({
                "name": "Old Manager",
                "does": "leads the old way",
                "can_delegate": true,
                "delegate_scope": ["Engineer"],
            }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("create_team"),
        "the refusal points at the tool that does this now — got {refused}"
    );
    assert!(
        !state
            .roles
            .visible(&owner, crate::access::Level::Viewer)
            .await
            .unwrap()
            .iter()
            .any(|r| r.name == "Old Manager"),
        "nothing was written"
    );

    // And the team, drawn in one call, two levels deep.
    let made = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "team",
            "create_team",
            serde_json::json!({
                "name": "Product",
                "lead": "Engineering Manager",
                "members": [
                    { "key": "web", "profile": "Engineer",
                      "extra_instructions": "Owns the web client." },
                    { "key": "qa", "profile": "QA", "under": "web" },
                    { "key": "api", "profile": "Engineer",
                      "extra_instructions": "Owns the API and the migrations." },
                ],
            }),
        ),
    )
    .await
    .unwrap();
    assert!(made.contains("Product"), "got {made}");
    assert!(made.contains("4 agents"), "it says how many — got {made}");

    let teams = state
        .agent_teams
        .visible(&owner, crate::access::Level::Viewer)
        .await
        .unwrap();
    let product = teams.iter().find(|t| t.name == "Product").unwrap();
    assert_eq!(product.size(), 4);
    assert_eq!(product.depth(), 3, "QA sits under the web Engineer");
    assert_eq!(product.lead().unwrap().name, "Engineering Manager");

    // `update_team` is whole, not a patch, and says so rather than emptying one.
    let patched = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "patch",
            "update_team",
            serde_json::json!({ "name": "Product", "new_name": "Product and Platform" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        patched.contains("whole team"),
        "a patch is refused with what to send instead — got {patched}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// Saving a team keeps the positions that survived, so the sessions standing
/// on them keep standing on them — and takes the rest, with their subtrees.
#[tokio::test]
async fn saving_a_team_keeps_the_positions_that_survived() {
    let (state, _principal, host, _ready, owner) = fixture().await;
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(&owner).await.unwrap();
    let manager = a_profile(&state, &owner, "Engineering Manager").await;
    let engineer = a_profile(&state, &owner, "Engineer").await;
    let qa = a_profile(&state, &owner, "QA").await;
    let designer = a_profile(&state, &owner, "Designer").await;

    let draft: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Product",
        "positions": [
            { "key": "lead", "profile": manager },
            { "key": "e", "parent": "lead", "profile": engineer },
            { "key": "q", "parent": "e", "profile": qa },
        ],
    }))
    .unwrap();
    let team = state
        .agent_teams
        .create(&org, &owner, &slug, None, &draft)
        .await
        .unwrap();
    let before = state
        .agent_teams
        .one(&owner, team.as_str(), crate::access::Level::Viewer)
        .await
        .unwrap()
        .unwrap();
    let lead_id = before.lead().unwrap().id.clone();
    let engineer_id = before.children_of(&lead_id)[0].id.clone();

    // Save: keep the Engineer by its id, drop QA, add a Designer.
    let saved: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Product",
        "positions": [
            { "key": lead_id, "profile": manager },
            { "key": engineer_id, "parent": lead_id, "profile": engineer,
              "extraInstructions": "Owns the web client." },
            { "key": "new-designer", "parent": lead_id, "profile": designer },
        ],
    }))
    .unwrap();
    assert!(state
        .agent_teams
        .replace(&owner, team.as_str(), &saved)
        .await
        .unwrap());

    let after = state
        .agent_teams
        .one(&owner, team.as_str(), crate::access::Level::Viewer)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.size(), 3, "the lead, the engineer and the designer");
    assert_eq!(
        after.lead().unwrap().id,
        lead_id,
        "the lead position is the team's one fixed point"
    );
    let kept = after.positions.iter().find(|p| p.id == engineer_id);
    assert!(
        kept.is_some(),
        "a position sent back by its id keeps its row"
    );
    assert_eq!(
        kept.unwrap().extra_instructions,
        "Owns the web client.",
        "and takes the change that came with it"
    );
    assert!(
        !after.positions.iter().any(|p| p.profile == qa),
        "a position left out is taken out"
    );

    // And none of it touched a profile.
    for id in [&manager, &engineer, &qa, &designer] {
        let read = state
            .roles
            .one(&owner, id, crate::access::Level::Viewer)
            .await
            .unwrap()
            .unwrap();
        assert!(!read.can_delegate, "no map action writes a roles row");
    }
    // Removing a position never deletes the profile.
    assert!(state
        .roles
        .one(&owner, &qa, crate::access::Level::Viewer)
        .await
        .unwrap()
        .is_some());

    state.fleet.stop_supervising(&host.id).await;
}

/// A tree that is not a tree is refused, naming what is wrong — and nothing is
/// written.
#[tokio::test]
async fn a_team_that_is_not_a_tree_is_refused_by_name() {
    let (state, _principal, host, _ready, owner) = fixture().await;
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(&owner).await.unwrap();
    let manager = a_profile(&state, &owner, "Engineering Manager").await;
    let engineer = a_profile(&state, &owner, "Engineer").await;

    let cycle: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Circular",
        "positions": [
            { "key": "lead", "profile": manager },
            { "key": "a", "parent": "b", "profile": engineer },
            { "key": "b", "parent": "a", "profile": engineer },
        ],
    }))
    .unwrap();
    let refused = state
        .agent_teams
        .create(&org, &owner, &slug, None, &cycle)
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("circle"), "got {refused}");
    assert!(
        refused.contains('a') && refused.contains('b'),
        "it names them — got {refused}"
    );

    let leadless: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Leaderless",
        "positions": [{ "key": "a", "parent": "b", "profile": engineer },
                      { "key": "b", "parent": "a", "profile": engineer }],
    }))
    .unwrap();
    let refused = state
        .agent_teams
        .create(&org, &owner, &slug, None, &leadless)
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("no lead"), "got {refused}");

    assert!(
        state
            .agent_teams
            .visible(&owner, crate::access::Level::Viewer)
            .await
            .unwrap()
            .is_empty(),
        "nothing was written"
    );
    state.fleet.stop_supervising(&host.id).await;
}

/// Deleting a profile a team stands on is refused, and the refusal names the
/// teams. The database would refuse it anyway; this is what makes the refusal
/// readable.
#[tokio::test]
async fn deleting_a_profile_a_team_holds_names_the_teams() {
    let (state, principal, host, _ready, owner) = fixture().await;
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(&owner).await.unwrap();
    let manager = a_profile(&state, &owner, "Engineering Manager").await;
    let engineer = a_profile(&state, &owner, "Engineer").await;
    let team: crate::agent_teams::NewAgentTeam = serde_json::from_value(serde_json::json!({
        "name": "Product",
        "positions": [
            { "key": "lead", "profile": manager },
            { "key": "e", "parent": "lead", "profile": engineer },
        ],
    }))
    .unwrap();
    state
        .agent_teams
        .create(&org, &owner, &slug, None, &team)
        .await
        .unwrap();

    let refused = super::roles::delete_role(
        Acting(state.clone()),
        Extension(principal.clone()),
        axum::extract::Path(engineer.clone()),
    )
    .await
    .unwrap_err();
    assert!(
        refused.message.contains("Product"),
        "the refusal names the team — got {}",
        refused.message
    );
    assert!(
        state
            .roles
            .one(&owner, &engineer, crate::access::Level::Viewer)
            .await
            .unwrap()
            .is_some(),
        "and nothing was deleted"
    );
    state.fleet.stop_supervising(&host.id).await;
}
// ─── Reading a whole skill ──────────────────────────────────────────────────

/// A skill of this owner's with a bundle of a given shape, live.
///
/// Apart from [`a_skill`] because these tests are about the *files*: the
/// listing, the one-file read, and the two kinds of file that cannot simply
/// be printed. Contents arrive as bytes rather than text so a font can be put
/// in one.
async fn a_skill_holding(
    state: &AppState,
    owner: &str,
    name: &str,
    body: &str,
    files: &[(&str, &[u8], bool)],
    hold: bool,
) -> String {
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let slug = state.access.personal_root(owner).await.unwrap();
    let description = format!("what {name} is for");
    let skill_md = format!("---\nname: {name}\ndescription: {description}\n---\n\n{body}\n");
    let mut bundle = vec![crate::skills::IncomingFile {
        path: "SKILL.md".into(),
        contents: ft_proto::encode(skill_md.as_bytes()),
        executable: false,
    }];
    bundle.extend(
        files
            .iter()
            .map(|(path, bytes, executable)| crate::skills::IncomingFile {
                path: (*path).into(),
                contents: ft_proto::encode(bytes),
                executable: *executable,
            }),
    );
    state
        .skills
        .create(
            &org,
            owner,
            &slug,
            &crate::skills::NewSkill {
                name: name.into(),
                display_name: None,
                description: description.clone(),
                frontmatter: serde_json::json!({ "name": name, "description": description }),
                body: body.into(),
                files: bundle,
                notes: None,
                kind: None,
            },
            hold,
        )
        .await
        .unwrap()
        .as_str()
        .to_string()
}

/// **The feature, as one test: can an agent read a skill without being handed
/// the whole bundle?**
///
/// Not "does the tool print the body". Both halves are asserted, because
/// either alone passes while the design is broken. The plain call has to
/// carry the instructions and *name* every bundled file with its size and
/// whether it runs — and must NOT carry a byte of their contents, which is
/// the entire reason this is two calls rather than one. Then the second call
/// has to turn one of those listed paths into that file, whole.
///
/// The negative is the load-bearing assertion. A tool that returned
/// everything would pass every positive here.
#[tokio::test]
async fn an_agent_can_read_a_whole_skill_and_then_one_of_its_files() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    a_skill_holding(
        &state,
        &owner,
        "changelog",
        "# Changelog helper\n\nRead the diff, then write the entry.",
        &[
            (
                "references/format.md",
                b"KEEP A CHANGELOG, with the sections in this order." as &[u8],
                false,
            ),
            ("scripts/build.sh", b"#!/bin/sh\necho building\n", true),
        ],
        false,
    )
    .await;

    // ── the index ─────────────────────────────────────────────────────────
    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "k1",
            "get_skill",
            serde_json::json!({ "name": "changelog" }),
        ),
    )
    .await
    .expect("a skill its owner can see is one they can read");

    for expected in [
        "changelog",
        "what changelog is for",
        // The instructions, whole.
        "Read the diff, then write the entry.",
        // Every file named, with its size and the bit that says it runs.
        "references/format.md",
        "scripts/build.sh",
        "bytes",
        "executable",
        // And how to get one of them, which is the half that makes the
        // listing usable rather than merely honest.
        "`file`",
    ] {
        assert!(
            said.contains(expected),
            "the read has to carry {expected:?}: {said}"
        );
    }
    // **The point of the design.** No file's contents come with the index.
    assert!(
        !said.contains("KEEP A CHANGELOG"),
        "a bundled file's contents must not arrive uninvited: {said}"
    );
    assert!(!said.contains("echo building"), "nor a script's: {said}");
    // `SKILL.md` is not listed beside them: its contents are the paragraph
    // above, and listing it would read as a file worth a second call.
    assert!(
        !said.contains("`SKILL.md`"),
        "the instructions are not offered again as a file to fetch: {said}"
    );

    // ── one file ──────────────────────────────────────────────────────────
    let one = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "k2",
            "get_skill",
            serde_json::json!({ "name": "changelog", "file": "references/format.md" }),
        ),
    )
    .await
    .expect("a path the listing gave is one the tool reads");
    assert!(
        one.contains("KEEP A CHANGELOG, with the sections in this order."),
        "the file asked for arrives whole: {one}"
    );
    assert!(
        !one.contains("echo building"),
        "and only the one asked for: {one}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **Viewer is the whole bar, and that is not what `update_skill` asks.**
///
/// A skill shared read-only — a colleague's, filed where this owner can
/// reach it — is refused by the write and must be *read* by this. Getting
/// this wrong makes the tool useless for exactly the library skills people
/// most want read, so both tools are driven at one skill and the two answers
/// are asserted against each other.
#[tokio::test]
async fn a_skill_shared_to_read_is_read_here_and_refused_by_the_write() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let ana = state
        .accounts
        .create_user(&org, "ana", "ana@example.test", "member")
        .await
        .unwrap()
        .0;
    let hers = a_skill_holding(
        &state,
        ana.id.as_str(),
        "house-style",
        "# House style\n\nShort sentences. No exclamation marks.",
        &[],
        false,
    )
    .await;
    // Shared to read and no further, which is the state the write refuses.
    state
        .access
        .set_exception(
            crate::access::FiledKind::Skill,
            &hers,
            &owner,
            crate::access::Level::Viewer,
        )
        .await
        .unwrap();

    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "v1",
            "get_skill",
            serde_json::json!({ "name": "house-style" }),
        ),
    )
    .await
    .expect("Viewer is enough to read a skill");
    assert!(
        said.contains("Short sentences. No exclamation marks."),
        "a skill shared to read is readable whole: {said}"
    );
    // And the read says, before the agent finds out by being refused, that
    // changing it is not on the table.
    assert!(
        said.contains("not to change"),
        "the read says what it does not let you do: {said}"
    );

    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "v2",
            "update_skill",
            serde_json::json!({ "name": "house-style", "body": "clobbered" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("read, not to change"),
        "which the write still refuses: {refused}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A held draft is answered as held, not as missing.**
///
/// `detail` reads the *current* version and a held one is never current, so
/// the honest-looking implementation says "no skill called that" about
/// something the person is looking at in their library. Said for both
/// readers, because `update_skill` already got this wrong once in the other
/// direction: approving is an action only Writer has, so a reader of
/// somebody else's draft is not told to go and approve it.
#[tokio::test]
async fn a_held_skill_says_it_is_held_rather_than_missing() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    a_skill_holding(
        &state,
        &owner,
        "deployer",
        "# Deployer\n\nShips it.",
        &[("scripts/ship.sh", b"#!/bin/sh\n", true)],
        true,
    )
    .await;

    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "h1",
            "get_skill",
            serde_json::json!({ "name": "deployer" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("held, pending your review"),
        "the owner is told what is actually true of it: {refused}"
    );
    assert!(
        refused.contains("no published version"),
        "and why there is nothing to read: {refused}"
    );
    assert!(
        !refused.contains("you have no skill called"),
        "never a not-found about a skill they can see in their library: {refused}"
    );

    // The same draft, read by somebody who may only look at it. Approving is
    // not theirs to do and the answer must not send them to do it.
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let ana = state
        .accounts
        .create_user(&org, "ana", "ana@example.test", "member")
        .await
        .unwrap()
        .0;
    let hers = a_skill_holding(
        &state,
        ana.id.as_str(),
        "her-deployer",
        "# Deployer\n\nShips it.",
        &[("scripts/ship.sh", b"#!/bin/sh\n", true)],
        true,
    )
    .await;
    state
        .access
        .set_exception(
            crate::access::FiledKind::Skill,
            &hers,
            &owner,
            crate::access::Level::Viewer,
        )
        .await
        .unwrap();
    let told = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "h2",
            "get_skill",
            serde_json::json!({ "name": "her-deployer" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        told.contains("its owner's review"),
        "a reader is told whose review it is waiting on: {told}"
    );
    assert!(
        !told.contains("pending your review"),
        "and not sent to perform an approval they cannot do: {told}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A file that is not text is named and measured, not dumped**, and a path
/// that is not in the bundle is refused by naming the ones that are.
///
/// The first is `ReviewFile`'s rule for the same bytes on the review card: a
/// bundle may hold a font, and `from_utf8_lossy` on one is a screenful of
/// replacement characters an agent has no way to read as nothing. The second
/// is `one_named`'s rule — no near-match and no guess, because handing back a
/// different file under the name that was asked for is how an agent comes to
/// report the contents of something it never read.
#[tokio::test]
async fn a_binary_file_is_named_and_a_path_that_is_not_there_is_refused_by_name() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    a_skill_holding(
        &state,
        &owner,
        "brand",
        "# Brand\n\nUse the mark.",
        &[
            // Not UTF-8 by construction: a lone continuation byte.
            (
                "assets/logo.png",
                &[0x89, b'P', b'N', b'G', 0x80, 0xff],
                false,
            ),
            ("references/voice.md", b"Plain words." as &[u8], false),
        ],
        false,
    )
    .await;

    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "b1",
            "get_skill",
            serde_json::json!({ "name": "brand", "file": "assets/logo.png" }),
        ),
    )
    .await
    .expect("a binary file is an answer, not a failure — it exists and was asked for");
    assert!(
        said.contains("assets/logo.png") && said.contains("6 bytes"),
        "it is named and measured: {said}"
    );
    // **And the listing's own worked example has to survive being copied.**
    // This bundle is the shape that caught it: `assets/logo.png` sorts first,
    // so the hint used to point at the image and answer "not text" — a round
    // trip spent on the tool's own suggestion.
    let listed = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "b0",
            "get_skill",
            serde_json::json!({ "name": "brand" }),
        ),
    )
    .await
    .unwrap();
    assert!(
        listed.contains("e.g. `file: \"references/voice.md\"`"),
        "the example names a file that will actually come back as text: {listed}"
    );
    assert!(
        !listed.contains("e.g. `file: \"assets/logo.png\"`"),
        "and never the first path alphabetically just because it is first: {listed}"
    );
    assert!(
        said.contains("not text"),
        "and says why there is nothing to show: {said}"
    );
    assert!(
        !said.contains('\u{fffd}'),
        "never a mojibake dump of bytes that are not text: {said}"
    );

    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "b2",
            "get_skill",
            // One character off a real path — the shape a guess would get
            // wrong silently.
            serde_json::json!({ "name": "brand", "file": "references/voices.md" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("references/voice.md") && refused.contains("assets/logo.png"),
        "the refusal names what is actually in the bundle: {refused}"
    );
    assert!(
        !refused.contains("Plain words."),
        "and does not quietly serve the near-match instead: {refused}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A file bigger than one tool result is cut, and says how much was cut.**
///
/// The failure this design exists to avoid, in its last form: the listing
/// keeps a 2 MB reference out of the index, and nothing would keep it out of
/// the index's second call. `hand_back_body`'s cap and marker, for the same
/// reason it has them.
#[tokio::test]
async fn a_file_too_big_for_one_answer_is_cut_and_says_so() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let huge = "x".repeat(20_000);
    let mut long = huge.clone().into_bytes();
    long.extend_from_slice(b"THE-VERY-END");
    a_skill_holding(
        &state,
        &owner,
        "encyclopedia",
        "# Encyclopedia\n\nLook it up.",
        &[("references/all.md", &long, false)],
        false,
    )
    .await;

    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "c1",
            "get_skill",
            serde_json::json!({ "name": "encyclopedia", "file": "references/all.md" }),
        ),
    )
    .await
    .unwrap();
    assert!(
        said.contains("characters cut"),
        "the cut is marked rather than silent: {said}"
    );
    assert!(
        !said.contains("THE-VERY-END"),
        "and it is a cut, not a reflow: {said}"
    );
    assert!(
        said.chars().count() < 20_000,
        "a file bigger than one answer does not become one: {} characters",
        said.chars().count()
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A bundle with nothing text-shaped in it offers no worked example, and a
/// megabyte file says megabytes.**
///
/// The two ends of what the listing has to get right. No example is better
/// than one written to fail, so the `e.g.` clause goes rather than naming a
/// font. And the size is the whole of what an agent has to decide whether a
/// file is worth a call on it: `BIGGEST_FILE` is two megabytes, and reporting
/// that as `2048 KB` writes the one size this design exists to handle in the
/// unit that makes it look like any other.
#[tokio::test]
async fn a_bundle_of_binaries_offers_no_example_and_a_big_file_reads_in_megabytes() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let heavy = vec![0u8; 1_500_000];
    a_skill_holding(
        &state,
        &owner,
        "typeface",
        "# Typeface\n\nUse the family.",
        &[
            ("assets/body.woff2", &heavy, false),
            ("assets/mark.png", &[0x89, b'P', b'N', b'G'], false),
        ],
        false,
    )
    .await;

    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "m1",
            "get_skill",
            serde_json::json!({ "name": "typeface" }),
        ),
    )
    .await
    .unwrap();
    assert!(
        !said.contains("e.g."),
        "nothing here would come back as text, so no example is offered: {said}"
    );
    assert!(
        said.contains("1.4 MB"),
        "the size is in the unit that makes it a decision: {said}"
    );
    assert!(
        !said.contains("KB"),
        "and not the kilobytes that made two megabytes look ordinary: {said}"
    );
    // The listing still does its job — both files named, neither included.
    assert!(
        said.contains("assets/body.woff2") && said.contains("assets/mark.png"),
        "every file is still named: {said}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

// ── Naming the workspace ────────────────────────────────────────────────
//
// Through `delegate::handle` rather than against `Db::rename_session`, for the
// reason the delegation tests above are: what the agent reaches is the
// dispatch, and the guards worth proving — which session asked, whether it has
// a lead, whether anybody has named the place already — are all resolved on
// that side of the seam. The database tests beside `rename_session` prove the
// write; these prove what the agent is told.

/// A plain session of this owner's, with no lead and no profile.
///
/// What a person starts, which is the only kind of session this tool is for.
async fn a_workspace_of_their_own(
    state: &AppState,
    host: &Host,
    owner: &str,
    called: &str,
) -> ft_core::SessionId {
    let id = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &id,
            &host.id,
            owner,
            None,
            "Something",
            "so when i start a conversation in a new workspace, the",
            None,
            None,
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(false, false),
            // Derived, the way the desktop derives one. Nobody chose it, so
            // nothing is stamped and the agent may claim it.
            Some(called),
        )
        .await
        .unwrap();
    id
}

/// What the rail would show for this session.
async fn shown_in_the_rail(state: &AppState, id: &ft_core::SessionId) -> String {
    state.db.session(id).await.unwrap().unwrap().name
}

/// The first call names the workspace; the second is told so, in words.
///
/// **The second half is the part that matters.** An error there would be read
/// by the agent as something to recover from — retry it, apologise for it, or
/// explain to the person that it could not rename their workspace — and all
/// three spend somebody's attention on a label. `handle` returning `Ok` is the
/// assertion, as much as the text is.
#[tokio::test]
async fn an_agent_names_its_workspace_once_and_is_told_plainly_the_second_time() {
    let (state, _principal, host, _ready, owner) = fixture().await;
    let mine = a_workspace_of_their_own(
        &state,
        &host,
        &owner,
        "so when i start a conversation in a new workspace, the",
    )
    .await;

    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &mine,
            "n1",
            "rename_workspace",
            serde_json::json!({ "name": "Agent-named workspaces" }),
        ),
    )
    .await
    .expect("a workspace nobody has named is the agent's to name");
    assert!(said.contains("Agent-named workspaces"), "{said}");
    assert_eq!(
        shown_in_the_rail(&state, &mine).await,
        "Agent-named workspaces"
    );

    let again = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &mine,
            "n2",
            "rename_workspace",
            serde_json::json!({ "name": "Second thoughts" }),
        ),
    )
    .await
    .expect("being already named is not an error");
    assert!(again.contains("Already named"), "{again}");
    assert_eq!(
        shown_in_the_rail(&state, &mine).await,
        "Agent-named workspaces",
        "a refusal writes nothing"
    );
}

/// Naming the workspace does not wait for the branch to be renamed.
///
/// The branch is cut at `t=0` from the first line of a prompt, and the agent's
/// first turn is where the work finally has a short name — so a rename moves
/// the branch too. **The agent must never be held up by it.**
/// `Fleet::run_action` gives every action a flat two minutes, written for a
/// push, and a worker that cannot read the frame answers `ToServer::Error`,
/// which resolves no pending action at all. Awaited, this would be a
/// two-minute stall on turn one of every lead agent on every worker built
/// before the frame — which at protocol 24 is all of them.
///
/// So the move is spawned and never awaited, and this is what says so: the
/// host here has no worker connected, so the action can only fail, and the
/// call still has to come straight back with the name written.
#[tokio::test]
async fn naming_a_workspace_does_not_wait_for_its_branch() {
    let (state, _principal, host, _ready, owner) = fixture().await;

    let mine = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &mine,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Okay so there is a team",
            "okay so there is a team that is working security design",
            Some("agent/okay-team-working-security"),
            Some("main"),
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(false, false),
            Some("okay so there is a team that is working security design"),
        )
        .await
        .unwrap();
    state
        .db
        .record_checkouts(
            &mine,
            &[ft_core::session::Checkout {
                repo_id: None,
                slug: "acme/backend".into(),
                base: "main".into(),
                branch: "agent/okay-team-working-security".into(),
                path: "backend".into(),
                trouble: None,
                pull_request: None,
                pull_state: None,
            }],
        )
        .await
        .unwrap();

    let started = std::time::Instant::now();
    let said = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &mine,
            "n1",
            "rename_workspace",
            serde_json::json!({ "name": "Security design review" }),
        ),
    )
    .await
    .expect("a workspace nobody has named is the agent's to name");

    // The number that matters. `run_action`'s own deadline is 120 seconds, and
    // the whole point of this is that the turn never reaches it.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "the rename took {:?}; the branch move is being waited on",
        started.elapsed()
    );

    // The name is written and reported from the write, not from the move.
    assert!(said.contains("Security design review"), "{said}");
    assert_eq!(
        shown_in_the_rail(&state, &mine).await,
        "Security design review",
        "a branch move nobody answered must not undo the rename"
    );

    // And the agent is told nothing about a branch. It is not waiting on one
    // and there is nothing it could do with the answer — a sentence about it
    // would either promise a move that has not happened or read as something
    // to go and check. See the doc comment above `rename_workspace`.
    for word in ["branch", "agent/", "retry", "instead"] {
        assert!(!said.contains(word), "{said} talks about the branch");
    }

    // Nothing moved, because nothing could: no worker is connected to answer.
    // The branch is exactly as it was, rather than optimistically written.
    let after = state.db.session(&mine).await.unwrap().unwrap();
    assert_eq!(
        after.branch.as_deref(),
        Some("agent/okay-team-working-security")
    );
    assert_eq!(
        after.checkouts.first().map(|c| c.branch.as_str()),
        Some("agent/okay-team-working-security")
    );
}

/// A name a person set is never renamed by the agent, however many turns pass.
#[tokio::test]
async fn a_name_a_person_chose_is_never_taken_by_the_agent() {
    let (state, _principal, host, _ready, owner) = fixture().await;
    let mine = a_workspace_of_their_own(&state, &host, &owner, "Q4 billing migration").await;
    // Through the same call the rename endpoint makes, which is what stamps
    // `human` — see `sessions::rename_session`.
    state
        .db
        .rename_session(&mine, "Q4 billing migration", ft_core::NamedBy::Human)
        .await
        .unwrap();

    for req in ["n1", "n2", "n3"] {
        let said = crate::delegate::handle(
            &state,
            &asks(
                &host,
                &mine,
                req,
                "rename_workspace",
                serde_json::json!({ "name": "Billing" }),
            ),
        )
        .await
        .expect("still not an error, however many times it is tried");
        assert!(said.contains("Already named"), "{said}");
    }
    assert_eq!(
        shown_in_the_rail(&state, &mine).await,
        "Q4 billing migration"
    );
}

/// A child cannot rename the workspace it is standing in.
///
/// It shares that workspace with its lead when it was placed `here`, so the row
/// it would retitle is the one the person is actually watching. This is the
/// backstop rather than the mechanism — a child is not told to rename at all —
/// so the refusal is asserted along with its lead's label not having moved.
#[tokio::test]
async fn a_child_cannot_rename_its_leads_workspace() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &lead,
            "s1",
            "spawn",
            serde_json::json!({ "goal": "read the diff", "placement": "here" }),
        ),
    )
    .await
    .expect("a lead may start a child here");
    let child = child_of(&state, &lead, "s1").await;

    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &child.id,
            "n1",
            "rename_workspace",
            serde_json::json!({ "name": "Diff review" }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(refused.contains("no lead"), "{refused}");
    assert_eq!(
        shown_in_the_rail(&state, &lead).await,
        "lead",
        "the row the person is watching is untouched"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// Empty input is refused, and refusing leaves the workspace claimable.
///
/// The second half is what makes the refusal safe to make: nothing is stamped,
/// so the agent's next call with a real name still lands. A refusal that burned
/// the one write would be worse than accepting the blank.
#[tokio::test]
async fn an_empty_name_is_refused_and_leaves_the_workspace_claimable() {
    let (state, _principal, host, _ready, owner) = fixture().await;

    let blank = a_workspace_of_their_own(&state, &host, &owner, "derived blank").await;
    let refused = crate::delegate::handle(
        &state,
        &asks(
            &host,
            &blank,
            "n1",
            "rename_workspace",
            serde_json::json!({ "name": "   " }),
        ),
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(refused.contains("`name`"), "{refused}");
    assert_eq!(
        shown_in_the_rail(&state, &blank).await,
        "derived blank",
        "a refused name leaves the workspace claimable"
    );
    assert_eq!(
        state.db.workspace_named_by(&blank).await.unwrap(),
        None,
        "and leaves nothing stamped, so the agent may try again with a real one"
    );
}

/// What the worker was told about naming, for the workspace it was asked to
/// create.
///
/// Off the frame rather than out of the database, for the reason
/// `settings_told_to` is: whether a session is told to name itself is an
/// environment variable on the frame that starts it and is on no row anywhere.
fn told_to_name_itself(created: &Created, id: &ft_core::SessionId) -> bool {
    created
        .lock()
        .unwrap()
        .iter()
        .find(|spec| &spec.session_id == id)
        .expect("the worker was asked to create it")
        .env
        .iter()
        .any(|(name, _)| name == ft_core::NAME_WORKSPACE_ENV)
}

/// A name typed into the create form is closed to the agent; a derived one is
/// not.
///
/// Through `create_session_as` rather than against `stamp_created_name`,
/// because the wiring is the thing that could be wrong: the stamp works and
/// the question is whether an optional field on the request reaches it. The
/// desktop and the phone send no field at all, which is the second case here
/// and the one that has to leave the workspace claimable — if a derived name
/// came up stamped, the agent would be blocked on every workspace there is.
#[tokio::test]
async fn only_a_name_somebody_typed_is_closed_to_the_agent() {
    let (state, _principal, host, ready, owner, _created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);

    let chosen = super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "name": "Q4 billing migration",
            "nameSetBy": "human",
            "hostId": host.id.as_str(),
        }))
        .unwrap(),
        super::sessions::Launch::default(),
    )
    .await
    .expect("a bare workspace with a name somebody typed");
    assert_eq!(
        state.db.workspace_named_by(&chosen.id).await.unwrap(),
        Some(ft_core::NamedBy::Human),
    );

    // And what the desktop and the phone send: a name, and nothing about who
    // chose it, because nobody did.
    let derived = super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "name": "so when i start a conversation in a new workspace",
            "hostId": host.id.as_str(),
        }))
        .unwrap(),
        super::sessions::Launch::default(),
    )
    .await
    .expect("a bare workspace with a derived name");
    assert_eq!(
        state.db.workspace_named_by(&derived.id).await.unwrap(),
        None,
        "a derived name is not a choice, and the agent may still claim it"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// Only a session with no lead is *told* to name its workspace.
///
/// The gate, on the frame the worker actually receives. The tool refuses a
/// child either way — `a_child_cannot_rename_its_leads_workspace` is that —
/// and this is what stops a child burning its first turn finding out.
///
/// `placement: "new"` for the child, so both sessions arrive as workspaces the
/// worker was asked to create and the two frames can be compared directly. A
/// child placed `here` never gets a frame of its own at all, which is the
/// sharing this whole requirement is about.
#[tokio::test]
async fn a_child_is_not_told_to_name_the_workspace() {
    let (state, _principal, host, ready, owner, created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;

    let mine = super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "prompt": "so when i start a conversation in a new workspace, the",
            "hostId": host.id.as_str(),
        }))
        .unwrap(),
        super::sessions::Launch::default(),
    )
    .await
    .expect("a workspace somebody started");
    assert!(
        told_to_name_itself(&created, &mine.id),
        "a session with no lead names the place it is in"
    );

    let child = super::sessions::create_session_as(
        state.clone(),
        org_of(&state).await,
        owner.clone(),
        "admin".into(),
        serde_json::from_value(serde_json::json!({
            "prompt": "read the diff",
            "hostId": host.id.as_str(),
        }))
        .unwrap(),
        super::sessions::Launch {
            lineage: Some(super::sessions::Lineage {
                parent: mine.id.clone(),
                reason: None,
                req: None,
            }),
            ..Default::default()
        },
    )
    .await
    .expect("a child in a workspace of its own");
    assert!(
        !told_to_name_itself(&created, &child.id),
        "a child is not told to rename a workspace it may be sharing"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A long name is kept whole, whoever wrote it.**
///
/// Length is advice now — roughly forty characters, said in the tool's own
/// description and in the guidance block — and nothing counts it on either
/// path. Driven through the endpoint and through the tool rather than against
/// the validator, because what this pins is the wiring: a cap lived here
/// briefly and silently shortened a name somebody had typed into the rename
/// box. Both halves are asserted because "nothing truncates" is a claim about
/// both doors, and a test of one would have passed while the other cut.
#[tokio::test]
async fn a_long_name_is_kept_whole_on_both_paths() {
    let (state, principal, host, _ready, owner) = fixture().await;
    let mine = a_workspace_of_their_own(&state, &host, &owner, "derived").await;

    let typed = format!(
        "{} and then some more of it, well past eighty characters, every one of which they meant",
        "Q4 billing migration"
    );
    assert!(typed.chars().count() > 80, "the test's own premise");

    let Json(renamed) = super::sessions::rename_session(
        Acting(state.clone()),
        Extension(principal),
        Path(mine.as_str().to_string()),
        Json(serde_json::from_value(serde_json::json!({ "name": typed.clone() })).unwrap()),
    )
    .await
    .expect("a person may rename their own workspace");
    assert_eq!(
        renamed.name, typed,
        "and what it answers with is what it wrote"
    );
    assert_eq!(
        shown_in_the_rail(&state, &mine).await,
        typed,
        "nothing a person typed is dropped"
    );

    // And the agent, writing the same column through its own door, is held to
    // the same rule — which is the whole reason one validator serves both.
    let theirs = a_workspace_of_their_own(&state, &host, &owner, "derived too").await;
    crate::delegate::handle(
        &state,
        &asks(
            &host,
            &theirs,
            "n1",
            "rename_workspace",
            serde_json::json!({ "name": typed.clone() }),
        ),
    )
    .await
    .expect("a long title is a title, not something to argue about");
    assert_eq!(
        shown_in_the_rail(&state, &theirs).await,
        typed,
        "nothing counts the characters on this path either"
    );
}

/// **Your own address, with no administrator, and only yours.**
///
/// `PUT /auth/email` takes no id, so there is nobody else to name — the test
/// checks that a member can change theirs, that a colleague's is untouched,
/// and that the rules are `set_email`'s own: trimmed, shaped like an address,
/// nobody else's.
#[tokio::test]
async fn anybody_may_change_their_own_email_and_only_their_own() {
    let (state, _admin, _host, _ready, _owner) = fixture().await;
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let ana = state
        .accounts
        .create_user(&org, "ana", "ana@example.test", "member")
        .await
        .unwrap()
        .0;
    state
        .accounts
        .create_user(&org, "bob", "bob@example.test", "member")
        .await
        .unwrap();
    let as_ana = crate::auth::Principal {
        subject: "ana".into(),
        via: crate::auth::Via::Session,
        user: Some(ana.clone()),
        // Resolved, not `None`. `auth::admit` puts the organisation on every
        // principal it builds, and `change_email` reads it to scope the write
        // — so a fixture that leaves it empty is not a signed-in person, it is
        // first boot before anybody exists.
        org: Some(crate::org::Org::resolved(org.as_str())),
    };
    let change = |email: &str| {
        super::auth::change_email(
            Acting(state.clone()),
            Extension(as_ana.clone()),
            Json(super::auth::NewEmail {
                email: email.into(),
            }),
        )
    };

    let Json(changed) = change("  ana@elsewhere.test ").await.unwrap();
    assert_eq!(changed.id, ana.id);
    assert_eq!(changed.email.as_deref(), Some("ana@elsewhere.test"));

    let bob = state
        .accounts
        .user_by_name(&state.accounts.org().await.unwrap(), "bob")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(bob.email.as_deref(), Some("bob@example.test"));

    let error = change("not an address").await.unwrap_err();
    assert!(
        error
            .message
            .contains("does not look like an email address"),
        "{}",
        error.message
    );
    let error = change("bob@example.test").await.unwrap_err();
    assert!(
        error.message.contains("already somebody's"),
        "{}",
        error.message
    );

    let ana = state
        .accounts
        .user_by_name(&state.accounts.org().await.unwrap(), "ana")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ana.email.as_deref(), Some("ana@elsewhere.test"));
}

// ─── The automatic switcher, end to end ─────────────────────────────────────
//
// **It had no test at all**, which is the gap that let a permanent
// self-disable on any error ship and then survive use. These drive
// `fallback_tick` the way the five-second sweep does, against a stubbed
// provider refusal, and check the four things the scope contract says must be
// true of it.

/// A session of this owner's, resting on `account`, with a Claude Code
/// workspace a switch can actually relaunch in.
async fn a_session_on(
    state: &AppState,
    host: &Host,
    owner: &str,
    account: &str,
) -> ft_core::SessionId {
    let id = ft_core::SessionId::new();
    state
        .db
        .insert_session(
            &id,
            &host.id,
            owner,
            None,
            "the long conversation",
            "carry on with the refactor",
            None,
            None,
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(false, false),
            /* Unique per session, from the id's **random tail**. A
            workspace's path is its name plus `id[2..10]`, and those eight
            characters are a ULID's millisecond clock — identical for two
            sessions a test makes in the same breath, which is how two
            workspaces of one name collide on `workspaces_path_unique`. */
            Some(&format!("ledger-{}", &id.as_str()[id.as_str().len() - 6..])),
        )
        .await
        .unwrap();
    sqlx::query("UPDATE sessions SET agent_account_id=$2 WHERE id=$1")
        .bind(id.as_str())
        .bind(account)
        .execute(state.db.pool())
        .await
        .unwrap();
    id
}

/// What a provider refusing looks like by the time the switcher sees it: a
/// `blocked` window on the account, written by `record_limits` from a real
/// `rate_limit_event`, and the session resting in the state that names it.
async fn the_provider_refuses(state: &AppState, id: &ft_core::SessionId) {
    crate::api::accounts::record_limits(
        &state.db,
        id,
        &serde_json::json!({
            "type": "rate_limit_event",
            "rate_limit_info": {
                "rateLimitType": "five_hour",
                "status": "rejected",
                "resetsAt": chrono::Utc::now().timestamp() + 3_600,
            }
        })
        .to_string(),
    )
    .await
    .unwrap();
    state
        .fleet
        .set_status(id, ft_core::SessionStatus::Limited, None)
        .await;
}

/// What the switcher moved this session onto, if anything.
async fn moved_to(state: &AppState, id: &ft_core::SessionId) -> Option<String> {
    sqlx::query_scalar("SELECT agent_account_id FROM sessions WHERE id=$1")
        .bind(id.as_str())
        .fetch_one(state.db.pool())
        .await
        .unwrap()
}

async fn the_policy(state: &AppState, workspace: &str) -> crate::limits::Policy {
    state.limits.of_workspace(workspace).await.unwrap()
}

/// **The demo line, as a test.** A session hits a real provider refusal and
/// moves to the next plan in its workspace selection with no human involved,
/// and the conversation carries on where it stopped.
#[tokio::test]
async fn a_refused_session_moves_to_the_next_plan_in_the_selection() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let spent = a_subscription(&state, &owner, "a_spent", Agent::ClaudeCode).await;
    let spare = a_subscription(&state, &owner, "a_spare", Agent::ClaudeCode).await;
    let id = a_session_on(&state, &host, &owner, &spent).await;
    ticked(&state, &id, &[spent.as_str(), spare.as_str()]).await;
    the_provider_refuses(&state, &id).await;

    crate::api::accounts::fallback_tick(&state).await.unwrap();

    assert_eq!(
        moved_to(&state, &id).await.as_deref(),
        Some(spare.as_str()),
        "it moves onto the spare plan with nobody asking"
    );
    // The same conversation, continued in place: a switch within one engine
    // resumes the session rather than starting one beside it.
    let after = state.db.session(&id).await.unwrap().unwrap();
    assert_ne!(after.status, ft_core::SessionStatus::Ended);
    assert_eq!(after.prompt, "carry on with the refactor");
    let switches: Vec<(String, String)> = sqlx::query_as(
        "SELECT to_account_id, state FROM agent_account_switches WHERE session_id=$1",
    )
    .bind(id.as_str())
    .fetch_all(state.db.pool())
    .await
    .unwrap();
    assert_eq!(switches, vec![(spare.clone(), "continued".to_string())]);

    state.fleet.stop_supervising(&host.id).await;
}

/// **The single thing the feature must never do.** A plan outside the ticked
/// selection is not reached for, including when every plan inside it is spent.
#[tokio::test]
async fn nothing_outside_the_selection_is_reached_for_even_when_everything_in_it_is_spent() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let spent = a_subscription(&state, &owner, "a_spent", Agent::ClaudeCode).await;
    // Connected, healthy, and nobody ticked it. It is the other client's.
    let theirs = a_subscription(&state, &owner, "a_theirs", Agent::ClaudeCode).await;
    let id = a_session_on(&state, &host, &owner, &spent).await;
    ticked(&state, &id, &[spent.as_str()]).await;
    the_provider_refuses(&state, &id).await;

    crate::api::accounts::fallback_tick(&state).await.unwrap();

    assert_eq!(
        moved_to(&state, &id).await.as_deref(),
        Some(spent.as_str()),
        "it stays where it is rather than reaching for {theirs}"
    );
    let switched: i64 =
        sqlx::query_scalar("SELECT count(*) FROM agent_account_switches WHERE session_id=$1")
            .bind(id.as_str())
            .fetch_one(state.db.pool())
            .await
            .unwrap();
    assert_eq!(switched, 0, "and nothing was even attempted");

    state.fleet.stop_supervising(&host.id).await;
}

/// A switch never lands on an account already known to be refusing — the
/// exclusion `validate` used to ignore, asked of the switcher rather than of
/// the function.
#[tokio::test]
async fn a_switch_steps_over_a_plan_that_is_also_refusing() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let spent = a_subscription(&state, &owner, "a_spent", Agent::ClaudeCode).await;
    let also_spent = a_subscription(&state, &owner, "a_also", Agent::ClaudeCode).await;
    let spare = a_subscription(&state, &owner, "a_spare", Agent::ClaudeCode).await;
    sqlx::query("INSERT INTO agent_account_limits(account_id,org_id,scope,status,resets_at,used_percent) SELECT a.id,a.org_id,'five_hour','rejected',$2,100 FROM agent_accounts a WHERE a.id=$1")
        .bind(&also_spent)
        .bind(chrono::Utc::now().timestamp() + 3_600)
        .execute(state.db.pool())
        .await
        .unwrap();
    // The roomiest plan in the list is the one that is refusing, so a ranking
    // that merely sorted by headroom would pick it.
    sqlx::query("INSERT INTO agent_account_limits(account_id,org_id,scope,status,resets_at,used_percent) SELECT a.id,a.org_id,'five_hour','allowed',$2,80 FROM agent_accounts a WHERE a.id=$1")
        .bind(&spare)
        .bind(chrono::Utc::now().timestamp() + 3_600)
        .execute(state.db.pool())
        .await
        .unwrap();
    let id = a_session_on(&state, &host, &owner, &spent).await;
    ticked(
        &state,
        &id,
        &[spent.as_str(), also_spent.as_str(), spare.as_str()],
    )
    .await;
    the_provider_refuses(&state, &id).await;

    crate::api::accounts::fallback_tick(&state).await.unwrap();

    assert_eq!(
        moved_to(&state, &id).await.as_deref(),
        Some(spare.as_str()),
        "the plan with more room is the one that is refusing, and it is skipped"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A genuine failure turns switching off, names the plan and the moment,
/// and `resume` reverses it. A host that is not answering does neither.**
///
/// The correction this release makes. The old behaviour wrote
/// `enabled = false` on any `Err` at all — a host between reconnects
/// included — said nothing about it, and left no way back that anybody could
/// find.
#[tokio::test]
async fn a_real_failure_stops_switching_and_a_machine_that_is_not_answering_does_not() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let spent = a_subscription(&state, &owner, "a_spent", Agent::ClaudeCode).await;
    let spare = a_subscription(&state, &owner, "a_spare", Agent::ClaudeCode).await;
    let id = a_session_on(&state, &host, &owner, &spent).await;
    let workspace = state
        .db
        .session(&id)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();
    ticked(&state, &id, &[spent.as_str(), spare.as_str()]).await;
    the_provider_refuses(&state, &id).await;

    // ── the genuine one ─────────────────────────────────────────────────
    // The engine is not installed where the work is. No amount of waiting
    // fixes that; somebody has to install it.
    says_it_has(&state, &host, &[(Agent::ClaudeCode, false)]).await;
    crate::api::accounts::fallback_tick(&state).await.unwrap();
    let policy = the_policy(&state, workspace.as_str()).await;
    assert!(!policy.switching_enabled, "a genuine failure turns it off");
    let stopped = policy.stopped.expect("and records what happened");
    assert_eq!(
        stopped.account_id.as_deref(),
        Some(spare.as_str()),
        "naming the plan it was aiming at"
    );
    assert!(
        (chrono::Utc::now() - stopped.at).num_seconds().abs() < 60,
        "and when"
    );

    // ── reversible in one click ─────────────────────────────────────────
    let resumed = crate::api::limits::resume_limit_policy(
        Acting(state.clone()),
        axum::Extension(principal.clone()),
        axum::extract::Path(workspace.as_str().to_string()),
    )
    .await
    .expect("resume")
    .0;
    assert!(resumed.switching_enabled);
    assert!(resumed.stopped.is_none());

    // ── and the blip ────────────────────────────────────────────────────
    // Everything is in place and the machine is simply not there: no
    // connection, and nothing reconnecting it. That is a condition the next
    // sweep may find already cleared, so nothing is written down and nothing
    // is turned off.
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    state.fleet.stop_supervising(&host.id).await;
    crate::api::accounts::fallback_tick(&state).await.unwrap();
    let policy = the_policy(&state, workspace.as_str()).await;
    assert!(
        policy.switching_enabled,
        "a machine that is not answering must not disable recovery"
    );
    assert!(policy.stopped.is_none(), "and must write no notice");
    assert_eq!(
        moved_to(&state, &id).await.as_deref(),
        Some(spent.as_str()),
        "and nothing moved, so the next sweep tries again"
    );
}

/// A session whose provider reports a 100%-used window but has not refused
/// keeps running, and is not switched.
///
/// `quota.rs` is the definition and this is it asked of the whole path: the
/// meter is full, the status is `reached`, and nothing happens.
#[tokio::test]
async fn a_full_window_is_not_a_stop_and_does_not_move_anything() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let full = a_subscription(&state, &owner, "a_full", Agent::ClaudeCode).await;
    let spare = a_subscription(&state, &owner, "a_spare", Agent::ClaudeCode).await;
    let id = a_session_on(&state, &host, &owner, &full).await;
    ticked(&state, &id, &[full.as_str(), spare.as_str()]).await;

    // Verbatim from a real Claude Code reading at the top of its window.
    crate::api::accounts::record_limits(
        &state.db,
        &id,
        &serde_json::json!({
            "type": "rate_limit_event",
            "rate_limit_info": {
                "status": "allowed",
                "rateLimitType": "five_hour",
                "unifiedWindows": {
                    "five_hour": { "utilization": 1.0, "resetsAt": 1_893_456_000_i64 }
                }
            }
        })
        .to_string(),
    )
    .await
    .unwrap();
    state
        .fleet
        .set_status(&id, ft_core::SessionStatus::HandedBack, None)
        .await;

    crate::api::accounts::fallback_tick(&state).await.unwrap();

    assert_eq!(
        moved_to(&state, &id).await.as_deref(),
        Some(full.as_str()),
        "a meter at 100% is a measurement, not a stop"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// A 429, a throttle, a sign-in error and a server error each fail to trigger
/// a switch.
///
/// The limit predicate's own tests already assert that none of them is a
/// limit; this asserts the consequence through the whole path, which is what
/// nobody could check before.
#[tokio::test]
async fn a_throttle_an_auth_error_and_a_server_error_move_nothing() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let running = a_subscription(&state, &owner, "a_running", Agent::ClaudeCode).await;
    let spare = a_subscription(&state, &owner, "a_spare", Agent::ClaudeCode).await;
    let id = a_session_on(&state, &host, &owner, &running).await;
    ticked(&state, &id, &[running.as_str(), spare.as_str()]).await;

    for code in [
        "rate_limit_exceeded",
        "429",
        "authentication_error",
        "server_error",
    ] {
        crate::api::accounts::record_limits(
            &state.db,
            &id,
            &serde_json::json!({ "type": "error", "error": { "type": code } }).to_string(),
        )
        .await
        .unwrap();
    }
    state
        .fleet
        .set_status(&id, ft_core::SessionStatus::HandedBack, None)
        .await;

    crate::api::accounts::fallback_tick(&state).await.unwrap();

    assert_eq!(
        moved_to(&state, &id).await.as_deref(),
        Some(running.as_str()),
        "none of the four is an account running out of allowance"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// A session whose own plan has come back is not moved off it.
///
/// An elapsed reset makes an account eligible to retry, so the refusal that
/// put this session in `Limited` describes a window that no longer exists.
/// Moving it then would spend a second subscription to escape a limit that had
/// already lifted.
#[tokio::test]
async fn a_refusal_whose_window_has_reset_moves_nothing() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let was_spent = a_subscription(&state, &owner, "a_was_spent", Agent::ClaudeCode).await;
    let spare = a_subscription(&state, &owner, "a_spare", Agent::ClaudeCode).await;
    let id = a_session_on(&state, &host, &owner, &was_spent).await;
    ticked(&state, &id, &[was_spent.as_str(), spare.as_str()]).await;

    // Refused, with a reset that has already gone by.
    crate::api::accounts::record_limits(
        &state.db,
        &id,
        &serde_json::json!({
            "type": "rate_limit_event",
            "rate_limit_info": {
                "rateLimitType": "five_hour",
                "status": "rejected",
                "resetsAt": chrono::Utc::now().timestamp() - 60,
            }
        })
        .to_string(),
    )
    .await
    .unwrap();
    state
        .fleet
        .set_status(&id, ft_core::SessionStatus::Limited, None)
        .await;

    crate::api::accounts::fallback_tick(&state).await.unwrap();

    assert_eq!(
        moved_to(&state, &id).await.as_deref(),
        Some(was_spent.as_str()),
        "its own window has turned over, so there is nothing to move away from"
    );

    state.fleet.stop_supervising(&host.id).await;
}

// ─── The selection boundary, asked of every execution path ──────────────────
//
// **The gap the security review found, and the shape of the test that let it
// through.** `nothing_outside_the_selection_is_reached_for…` exercises the
// sweep's candidate list and nothing else, so it passed while `switch_for`,
// `pin`, session creation, adding an agent, relaunch and the credential helper
// all omitted the check. A test that proves one path is bounded proves nothing
// about the others, and these are the ones that would have caught it.

/// **A workspace writer cannot switch onto a plan the workspace never ticked**,
/// even though they may spend it elsewhere.
#[tokio::test]
async fn a_switch_is_refused_onto_a_plan_outside_the_selection() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let acme = a_subscription(&state, &owner, "a_acme", Agent::ClaudeCode).await;
    // Spendable by this very person — the account ACL is satisfied. Only the
    // workspace's boundary says no.
    let northwind = a_subscription(&state, &owner, "a_northwind", Agent::ClaudeCode).await;
    let id = a_session_on(&state, &host, &owner, &acme).await;
    ticked(&state, &id, &[acme.as_str()]).await;

    let refused = crate::api::accounts::switch_for(
        &state,
        &org_of(&state).await,
        &owner,
        id.clone(),
        crate::api::accounts::SwitchAccount {
            account_id: northwind.clone(),
            accept_permission_change: true,
            ranked_against: None,
            automatic: false,
        },
    )
    .await
    .expect_err("a plan outside the selection is not switchable onto");
    assert!(
        refused.message.contains("not set up to use that plan"),
        "{}",
        refused.message
    );
    assert_eq!(
        moved_to(&state, &id).await.as_deref(),
        Some(acme.as_str()),
        "and nothing moved"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **And neither can pinning it**, which is the same bypass one function along.
#[tokio::test]
async fn pinning_is_refused_onto_a_plan_outside_the_selection() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let acme = a_subscription(&state, &owner, "a_acme", Agent::ClaudeCode).await;
    let northwind = a_subscription(&state, &owner, "a_northwind", Agent::ClaudeCode).await;
    let id = a_session_on(&state, &host, &owner, &acme).await;
    ticked(&state, &id, &[acme.as_str()]).await;

    assert!(
        crate::api::accounts::pin(
            &state,
            &org_of(&state).await,
            &owner,
            &id,
            &northwind,
            Agent::ClaudeCode,
        )
        .await
        .is_err(),
        "pin has to ask the policy too"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **The credential is the backstop.** Whatever pinned an unticked plan — a
/// stale default, the trigger, a path somebody adds later and forgets to gate
/// — the run is not handed its credential.
#[tokio::test]
async fn an_unticked_plan_is_not_handed_its_credential() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let acme = a_subscription(&state, &owner, "a_acme", Agent::ClaudeCode).await;
    let northwind = a_subscription(&state, &owner, "a_northwind", Agent::ClaudeCode).await;
    let id = a_session_on(&state, &host, &owner, &northwind).await;
    // Written straight to the column, which is exactly what an ungated path
    // would have done.
    ticked(&state, &id, &[acme.as_str()]).await;

    let refused = crate::api::agents::agent_credential(
        &state.db,
        &state.vault,
        &org_of(&state).await,
        Agent::ClaudeCode,
        &owner,
        &id,
        "test",
    )
    .await
    .expect_err("a plan outside the selection gets no credential");
    assert!(
        refused.to_string().contains("not one of the plans"),
        "{refused}"
    );

    // And the ticked one is handed its credential perfectly normally.
    sqlx::query("UPDATE sessions SET agent_account_id=$2 WHERE id=$1")
        .bind(id.as_str())
        .bind(&acme)
        .execute(state.db.pool())
        .await
        .unwrap();
    assert!(!crate::api::agents::agent_credential(
        &state.db,
        &state.vault,
        &org_of(&state).await,
        Agent::ClaudeCode,
        &owner,
        &id,
        "test",
    )
    .await
    .unwrap()
    .is_empty());

    state.fleet.stop_supervising(&host.id).await;
}

/// **Unticking the plan a task is running on stops it taking new work.**
///
/// The question the review asked us to answer rather than leave open. Nothing
/// is killed mid-turn; the next turn is refused.
#[tokio::test]
async fn unticking_the_plan_in_use_refuses_the_next_turn() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let acme = a_subscription(&state, &owner, "a_acme", Agent::ClaudeCode).await;
    let id = a_session_on(&state, &host, &owner, &acme).await;
    ticked(&state, &id, &[acme.as_str()]).await;
    crate::api::accounts::still_authorised(&state, &owner, &id)
        .await
        .expect("while it is ticked, work carries on");

    // The person changes their mind about this plan.
    ticked(&state, &id, &[]).await;
    let refused = crate::api::accounts::still_authorised(&state, &owner, &id)
        .await
        .expect_err("an unticked plan takes no new work");
    assert!(
        refused.message.contains("no longer one of the plans"),
        "{}",
        refused.message
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A child in a workspace of its own is governed by its lead's selection.**
///
/// The reviewer's second finding, and the one that needed no crafted request:
/// `placement: "new"` gave the child a workspace, the workspace got a policy
/// seeded from the owner's remembered default, and the sweep then asked the
/// child's workspace rather than the lead's.
#[tokio::test]
async fn a_child_in_its_own_workspace_cannot_widen_its_leads_selection() {
    let (state, _principal, host, ready, owner) = fixture().await;
    let lead = a_lead_that_delegates(&state, &host, &ready, &owner, Agent::ClaudeCode).await;
    let acme = a_subscription(&state, &owner, "a_acme", Agent::ClaudeCode).await;
    let northwind = a_subscription(&state, &owner, "a_northwind", Agent::ClaudeCode).await;
    // The lead is restricted to one client. The owner can spend both.
    ticked(&state, &lead, &[acme.as_str()]).await;
    saved_profile(
        &state,
        &owner,
        serde_json::json!({
            "name": "Prospector",
            "does": "Goes off and looks at something",
            "placement": "new",
            "agent": "ClaudeCode",
        }),
    )
    .await;
    let child = a_child_that_ran_out(&state, &host, &lead, "wide", "Prospector").await;

    // Its own workspace, and no boundary of its own in it.
    let its_own = child.workspace_id.clone().expect("a workspace of its own");
    assert_ne!(
        its_own.as_str(),
        state
            .db
            .session(&lead)
            .await
            .unwrap()
            .unwrap()
            .workspace_id
            .unwrap()
            .as_str(),
        "placement: new is the case this is about"
    );

    let governing = state
        .limits
        .of_session(child.id.as_str())
        .await
        .expect("a governing policy");
    assert_eq!(
        governing.selection,
        vec![acme.clone()],
        "the child answers with its lead's selection, not its own workspace's"
    );
    assert!(
        !governing.authorises(&northwind),
        "so the wider plan is not authorised for it"
    );

    // And the sweep agrees with the lead-driven path, which is the half that
    // used to disagree.
    let refused = crate::api::accounts::switch_for(
        &state,
        &org_of(&state).await,
        &owner,
        child.id.clone(),
        crate::api::accounts::SwitchAccount {
            account_id: northwind.clone(),
            accept_permission_change: true,
            ranked_against: None,
            automatic: false,
        },
    )
    .await
    .expect_err("the child cannot be moved outside its lead's boundary");
    assert!(
        refused.message.contains("not set up to use that plan"),
        "{}",
        refused.message
    );

    state.fleet.stop_supervising(&host.id).await;
}

// ─── The policy endpoints, over the wire ────────────────────────────────────
//
// **The seam the whole partial-write contract was being verified on the wrong
// side of.** The desk's round-trip tests reconstruct the server's merge in
// TypeScript, so they mirror it rather than exercise it — and go stale the
// moment it changes. Three defects got through that gap, one of which
// (unticking under Manual being refused outright) was found by an engineer
// auditing their own work rather than by any test or review.
//
// These drive the real handlers.

async fn put_policy(
    state: &AppState,
    principal: &crate::auth::Principal,
    workspace: &str,
    edit: serde_json::Value,
) -> Result<crate::limits::Policy, crate::api::ApiError> {
    crate::api::limits::set_limit_policy(
        Acting(state.clone()),
        axum::Extension(principal.clone()),
        axum::extract::Path(workspace.to_string()),
        axum::Json(serde_json::from_value(edit).unwrap()),
    )
    .await
    .map(|json| json.0)
}

async fn read_policy(
    state: &AppState,
    principal: &crate::auth::Principal,
    workspace: &str,
) -> crate::limits::Policy {
    crate::api::limits::limit_policy(
        Acting(state.clone()),
        axum::Extension(principal.clone()),
        axum::extract::Path(workspace.to_string()),
    )
    .await
    .expect("their own workspace")
    .0
}

/// **An absent field means unchanged. It has never meant cleared.**
///
/// One click on a mode control is a mode change; it is not an instruction to
/// empty the selection. It was storing one, which is how the new-workspace bar
/// left the next workspace unable to run anything.
#[tokio::test]
async fn a_partial_write_changes_only_what_it_names() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let acme = a_subscription(&state, &owner, "a_acme", Agent::ClaudeCode).await;
    let beta = a_subscription(&state, &owner, "a_beta", Agent::ClaudeCode).await;
    let id = a_session_on(&state, &host, &owner, &acme).await;
    let workspace = state
        .db
        .session(&id)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();
    let ws = workspace.as_str();

    put_policy(
        &state,
        &principal,
        ws,
        serde_json::json!({ "mode": "manual", "selection": [acme, beta], "order": [beta, acme] }),
    )
    .await
    .expect("the whole thing, said at once");

    // Mode only.
    let after = put_policy(
        &state,
        &principal,
        ws,
        serde_json::json!({ "mode": "smart" }),
    )
    .await
    .expect("a mode-only write");
    assert_eq!(after.mode, crate::limits::Mode::Smart);
    assert_eq!(
        after.selection,
        vec![acme.clone(), beta.clone()],
        "the selection is untouched by a mode change"
    );
    assert_eq!(
        after.order,
        vec![beta.clone(), acme.clone()],
        "and so is the order"
    );

    // Order only.
    let after = put_policy(
        &state,
        &principal,
        ws,
        serde_json::json!({ "order": [acme, beta] }),
    )
    .await
    .expect("an order-only write");
    assert_eq!(after.mode, crate::limits::Mode::Smart, "mode untouched");
    assert_eq!(
        after.selection,
        vec![acme.clone(), beta.clone()],
        "selection untouched"
    );
    assert_eq!(after.order, vec![acme.clone(), beta.clone()]);

    /* **Unticking under Manual is a selection change and nothing else.**
    Sending `{selection}` alone used to be refused, because the stored order
    still named the plan being removed and the pair was validated as given.
    The server narrows the order itself: the order is bookkeeping over the
    selection, and the selection is the boundary. */
    let after = put_policy(
        &state,
        &principal,
        ws,
        serde_json::json!({ "selection": [acme] }),
    )
    .await
    .expect("unticking a plan is not a refusal");
    assert_eq!(after.selection, vec![acme.clone()]);
    assert_eq!(
        after.order,
        vec![acme.clone()],
        "and the order is narrowed to it rather than left inconsistent"
    );

    // An explicit empty selection is still a deliberate choice, and distinct
    // from not mentioning the field.
    let after = put_policy(
        &state,
        &principal,
        ws,
        serde_json::json!({ "selection": [] }),
    )
    .await
    .expect("ticking nothing is a thing somebody can ask for");
    assert!(after.selection.is_empty());
    assert!(after.order.is_empty());

    state.fleet.stop_supervising(&host.id).await;
}

/// **A revocation cannot be undone by a write prepared before it.**
///
/// The lost update from the security review, asserted against the real
/// endpoint rather than extracted SQL: A reads both plans, B revokes one, A
/// commits a mode change, and the revoked plan must stay revoked.
#[tokio::test]
async fn a_mode_change_cannot_restore_a_revoked_plan() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let acme = a_subscription(&state, &owner, "a_acme", Agent::ClaudeCode).await;
    let northwind = a_subscription(&state, &owner, "a_northwind", Agent::ClaudeCode).await;
    let id = a_session_on(&state, &host, &owner, &acme).await;
    let workspace = state
        .db
        .session(&id)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();
    let ws = workspace.as_str();

    put_policy(
        &state,
        &principal,
        ws,
        serde_json::json!({ "mode": "smart", "selection": [acme, northwind] }),
    )
    .await
    .unwrap();
    let before = read_policy(&state, &principal, ws).await;

    // B revokes Northwind.
    put_policy(
        &state,
        &principal,
        ws,
        serde_json::json!({ "selection": [acme] }),
    )
    .await
    .unwrap();

    // A, which read the policy before that, now commits a mode-only change.
    let after = put_policy(&state, &principal, ws, serde_json::json!({ "mode": "ask" }))
        .await
        .unwrap();
    assert_eq!(
        after.mode,
        crate::limits::Mode::Ask,
        "its own change landed"
    );
    assert_eq!(
        after.selection,
        vec![acme.clone()],
        "and it did not carry the revoked plan back in"
    );
    assert!(
        after.revision > before.revision,
        "every write that can change what is authorised moves the revision"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A saved selection cannot be written into another workspace.**
///
/// `ON CONFLICT (id) DO UPDATE` matched on a globally unique id and nothing
/// else, so knowing another workspace's saved-selection id was enough to
/// rewrite it — keeping its `workspace_id`, so the write landed over there.
/// Reproduced in review across two organisations.
#[tokio::test]
async fn a_saved_selection_cannot_be_written_into_another_workspace() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let acme = a_subscription(&state, &owner, "a_acme", Agent::ClaudeCode).await;
    let northwind = a_subscription(&state, &owner, "a_northwind", Agent::ClaudeCode).await;

    let victim = a_session_on(&state, &host, &owner, &acme).await;
    let victim_ws = state
        .db
        .session(&victim)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();
    // A second workspace of this person's. Renamed first, because two
    // workspaces of one name collide on the path index.
    let attacker = a_session_on(&state, &host, &owner, &acme).await;
    sqlx::query("UPDATE workspaces SET name='other', path=(path::text || '_b')::ltree WHERE id=(SELECT workspace_id FROM sessions WHERE id=$1)")
        .bind(attacker.as_str())
        .execute(state.db.pool())
        .await
        .unwrap();
    let attacker_ws = state
        .db
        .session(&attacker)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();

    let saved = put_policy(
        &state,
        &principal,
        victim_ws.as_str(),
        serde_json::json!({
            "selection": [acme],
            "selections": [{ "name": "Acme", "accountIds": [acme] }],
        }),
    )
    .await
    .unwrap();
    let victim_id = saved.selections[0].id.clone().unwrap();

    // The same id, from a workspace that does not own it.
    let refused = put_policy(
        &state,
        &principal,
        attacker_ws.as_str(),
        serde_json::json!({
            "selections": [{ "id": victim_id, "name": "Acme", "accountIds": [northwind] }],
        }),
    )
    .await
    .expect_err("an id this workspace does not own is not writable");
    assert!(
        refused.message.contains("not this workspace's"),
        "{}",
        refused.message
    );

    let still = read_policy(&state, &principal, victim_ws.as_str()).await;
    assert_eq!(
        still.selections[0].account_ids,
        vec![acme.clone()],
        "the victim's saved set is unchanged"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **The order the menu is shown is the order the sweep takes.**
///
/// The ranking had a second implementation on the desk and the two disagreed
/// — the menu drew one plan as next and the sweep chose another. One
/// definition now, `ranked_chain`, and this is the guard that stops a third
/// appearing: what the session read exposes has to equal what the switch
/// actually does.
#[tokio::test]
async fn the_chain_the_menu_reads_is_the_one_the_sweep_takes() {
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(&state, &host, &[(Agent::ClaudeCode, true)]).await;
    let spent = a_subscription(&state, &owner, "a_spent", Agent::ClaudeCode).await;
    // One fresh and busy, one with no reading at all — the exact pair that
    // made the two implementations disagree.
    let fresh = a_subscription(&state, &owner, "a_fresh", Agent::ClaudeCode).await;
    let unknown = a_subscription(&state, &owner, "a_unknown", Agent::ClaudeCode).await;
    let kimi = a_subscription(&state, &owner, "a_kimi", Agent::KimiCode).await;
    sqlx::query("INSERT INTO agent_account_limits(account_id,org_id,scope,status,resets_at,used_percent) SELECT a.id,a.org_id,'five_hour','allowed',$2,41 FROM agent_accounts a WHERE a.id=$1")
        .bind(&fresh)
        .bind(chrono::Utc::now().timestamp() + 3_600)
        .execute(state.db.pool())
        .await
        .unwrap();

    let id = a_session_on(&state, &host, &owner, &spent).await;
    ticked(
        &state,
        &id,
        &[
            spent.as_str(),
            fresh.as_str(),
            unknown.as_str(),
            kimi.as_str(),
        ],
    )
    .await;
    the_provider_refuses(&state, &id).await;

    // What the menu would draw.
    let drawn = crate::api::accounts::session_account(
        Acting(state.clone()),
        axum::Extension(principal.clone()),
        axum::extract::Path(id.as_str().to_string()),
    )
    .await
    .expect("its own session")
    .0;
    let next_drawn = drawn
        .chain
        .iter()
        .find(|p| p.next)
        .map(|p| p.account_id.clone())
        .expect("the menu is told which one is next");
    // An engine that can never report is in the list and marked, not missing
    // from it — the menu draws it under `Not switched to` and says why.
    let kimi_row = drawn
        .chain
        .iter()
        .find(|p| p.account_id == kimi)
        .expect("an excluded plan is still listed");
    assert_eq!(kimi_row.excluded.as_deref(), Some("no-signal"));
    assert!(kimi_row.position.is_none(), "and it has no position");

    // What the sweep actually does.
    crate::api::accounts::fallback_tick(&state).await.unwrap();
    assert_eq!(
        moved_to(&state, &id).await.as_deref(),
        Some(next_drawn.as_str()),
        "the plan the menu called next is the plan the switch took"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A limit must not widen what the work is allowed to do — and it does not
/// do so by refusing to move.**
///
/// A cross-engine continuation starts a new agent, and `carry_preferences`
/// fills its unset controls from what this person last used *on that engine*.
/// So a task that ran out on Claude Code could come back as Codex carrying a
/// sandbox of `Everything` and a mode of `never` chosen in an unrelated
/// session last week: a limit event widening filesystem and network authority
/// with nobody deciding it.
///
/// The fix is not to refuse the move. Both engines' own defaults are already
/// confined — Codex starts `workspace-write` with approvals `auto`, Claude
/// Code starts `auto` — so an automatic continuation simply starts on them
/// rather than on anything remembered. The ceiling is real, the capability is
/// kept, and a selection spanning two providers still means what the sheet
/// says it means.
///
/// **This is the regression guard for a High.** It asserts the remembered
/// setting is the thing that does not travel.
#[tokio::test]
async fn an_automatic_continuation_does_not_carry_remembered_permissions() {
    let (state, _principal, host, ready, owner, launched) = watched_fixture().await;
    ready.store(true, Ordering::SeqCst);
    says_it_has(
        &state,
        &host,
        &[(Agent::ClaudeCode, true), (Agent::Codex, true)],
    )
    .await;
    let spent = a_subscription(&state, &owner, "a_spent", Agent::ClaudeCode).await;
    let codex = a_subscription(&state, &owner, "a_codex", Agent::Codex).await;

    /* What this person last chose for Codex, somewhere else entirely. The
    exact pair the security review named: unconfined, and never asking. */
    for (kind, value) in [
        (ft_core::controls::ControlKind::Sandbox, "Everything"),
        (ft_core::controls::ControlKind::Mode, "never"),
    ] {
        state
            .db
            .prefer_control(&owner, Agent::Codex, kind, value)
            .await
            .unwrap();
    }

    let id = a_session_on(&state, &host, &owner, &spent).await;
    ticked(&state, &id, &[spent.as_str(), codex.as_str()]).await;
    the_provider_refuses(&state, &id).await;

    // Nothing on this engine is left, so the sweep reaches the Codex plan —
    // which is the capability, and it still works.
    crate::api::accounts::fallback_tick(&state).await.unwrap();
    let carried = state
        .db
        .children_of(&id)
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.agent == Agent::Codex);
    let moved = match carried {
        Some(child) => child.id,
        // Same-session continuation is impossible across engines, so the
        // switch row names where it went.
        None => {
            let next: Option<String> = sqlx::query_scalar(
                "SELECT next_session_id FROM agent_account_switches WHERE session_id=$1",
            )
            .bind(id.as_str())
            .fetch_optional(state.db.pool())
            .await
            .unwrap()
            .flatten();
            ft_core::SessionId::from_stored(next.expect("it moved onto the Codex plan"))
        }
    };

    /* **And it did not bring those settings with it.** The launched agent is
    told what to run under through `PREFERRED_ENV`; an automatic continuation
    says nothing about the sandbox or the mode, so the engine applies its own
    documented defaults. */
    let told = settings_told_to(&launched, &moved);
    assert!(
        !told.contains("Everything") && !told.contains("danger-full-access"),
        "a remembered sandbox must not ride a limit event into another engine: {told}"
    );
    assert!(
        !told.contains("never"),
        "nor a remembered approval mode: {told}"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A workspace grant is not an account grant.**
///
/// D4 seeded every workspace's selection with its owner's plans, so a
/// workspace shared with a colleague carried the ids of subscriptions filed in
/// somebody's own space — which `GET /agent-accounts` would never have shown
/// them. A policy read returned all of it verbatim.
#[tokio::test]
async fn a_viewer_is_not_told_about_plans_they_cannot_see() {
    let (state, _principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let shared = a_subscription(&state, &owner, "a_shared", Agent::ClaudeCode).await;
    let private = a_subscription(&state, &owner, "a_private", Agent::ClaudeCode).await;
    let id = a_session_on(&state, &host, &owner, &shared).await;
    let workspace = state
        .db
        .session(&id)
        .await
        .unwrap()
        .unwrap()
        .workspace_id
        .unwrap();
    ticked(&state, &id, &[shared.as_str(), private.as_str()]).await;

    // A colleague let into the workspace, and into one of the two plans.
    let them = colleague(&state, "ana").await;
    let ana = them.user.as_ref().unwrap().id.as_str().to_string();
    for (kind, what) in [
        ("workspaces", workspace.as_str()),
        ("agent_accounts", shared.as_str()),
    ] {
        sqlx::query(&format!(
            "UPDATE {kind} SET extra_perms = extra_perms || \
             jsonb_build_object('u/' || (SELECT slug FROM principals WHERE id=$2), 'viewer') \
             WHERE id=$1"
        ))
        .bind(what)
        .bind(&ana)
        .execute(state.db.pool())
        .await
        .unwrap();
    }

    let theirs = state
        .limits
        .readable(&ana, workspace.as_str())
        .await
        .unwrap()
        .expect("they may read the workspace");
    assert_eq!(
        theirs.selection,
        vec![shared.clone()],
        "only the plan they are allowed to know about"
    );
    assert_eq!(theirs.hidden, 1, "and a count standing for the other");

    // And a write from somebody who was shown less does not erase the rest.
    state
        .limits
        .change(
            &ana,
            workspace.as_str(),
            &crate::limits::PolicyEdit {
                selection: Some(vec![]),
                ..Default::default()
            },
        )
        .await
        .ok();
    let whole = state.limits.of_workspace(workspace.as_str()).await.unwrap();
    assert!(
        whole.selection.contains(&private),
        "a partial write cannot untick a plan it was never shown: {:?}",
        whole.selection
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// Somebody else in the same organisation, for the disclosure tests.
async fn colleague(state: &AppState, name: &str) -> crate::auth::Principal {
    let org = crate::org::Org::resolved(state.db.org().await.unwrap());
    let (user, _) = state
        .accounts
        .create_user(&org, name, &format!("{name}@example.test"), "member")
        .await
        .unwrap();
    crate::auth::Principal {
        subject: name.into(),
        via: crate::auth::Via::Session,
        user: Some(user),
        org: Some(crate::org::Org::resolved(org.as_str())),
    }
}

// ── M2: signing in as a person, and the organisation a session is in ──

/// A bearer header carrying a session token, the way a browser sends one.
fn bearing(token: &str) -> axum::http::HeaderMap {
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        axum::http::header::AUTHORIZATION,
        format!("Bearer {token}").parse().expect("a header value"),
    );
    headers
}

/// Somebody in this organisation with a membership of a second one, and a
/// session open.
///
/// The second organisation and the membership are written straight at the
/// tables, because nothing creates either through a supported path —
/// `create_first_admin` refuses once any user exists, and invitations are
/// M4. It stands in for the path that does not exist yet, the way
/// `isolation::World::next_door` does.
async fn in_two_organisations(
    state: &AppState,
) -> (crate::auth::Principal, String, crate::org::Org, String) {
    let here = crate::org::Org::resolved(state.db.org().await.unwrap());
    let person = colleague(state, "kevin").await;
    let user = person.user.clone().expect("a signed-in person");

    // Named, so `accounts::organization` answers. That is what `/bootstrap`
    // returns as `serverId` and what `/auth/me` returns as `organization`,
    // and both are `None` until setting up finishes — so without this the
    // assertions that those two do not move would be comparing `None` with
    // `None` and could not fail.
    state
        .accounts
        .finish_setup(&here, "Here")
        .await
        .expect("a named organisation");

    let plain = state.db.pool().unguarded();
    sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, 'Next Door')")
        .bind(crate::isolation::NEXT_DOOR)
        .execute(&plain)
        .await
        .expect("a second organisation");
    let done =
        sqlx::query("INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, 'member')")
            .bind(user.id.as_str())
            .bind(crate::isolation::NEXT_DOOR)
            .execute(&plain)
            .await
            .expect("a second membership");
    assert_eq!(
        done.rows_affected(),
        1,
        "the second membership is the premise of every test below"
    );

    let token = state
        .accounts
        .open_session(&user.id, Some(&here))
        .await
        .expect("a session");

    (person, token, here, crate::isolation::NEXT_DOOR.to_string())
}

/// **`/auth/me` says which organisations you are in and which one you are
/// looking at.**
///
/// The control is `organizations` holding *both*. `memberships` carries the
/// same `org_isolation` policy every org-bearing table does, so a read on
/// the default path answers with the installation's organisation alone —
/// and a test that only checked "the list is not empty" would pass against
/// exactly that.
#[tokio::test]
async fn auth_me_lists_every_organisation_and_the_one_being_looked_at() {
    let (state, _admin, host, _ready, _owner) = fixture().await;
    let (person, token, here, next_door) = in_two_organisations(&state).await;

    let Json(me) = super::auth::me(
        State(state.clone()),
        bearing(&token),
        Extension(person.clone()),
    )
    .await
    .expect("signed in");

    let mine: Vec<&str> = me.organizations.iter().map(|o| o.id.as_str()).collect();
    assert!(
        mine.contains(&here.as_str()),
        "the organisation their account was created in: {mine:?}"
    );
    assert!(
        mine.contains(&next_door.as_str()),
        "and the one they only have a membership of. A handle held to the \
         installation's organisation answers with the first alone: {mine:?}"
    );
    assert_eq!(
        me.current.as_ref().map(|o| o.id.as_str()),
        Some(here.as_str()),
        "and the session is looking at the one it was opened in"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **`/bootstrap` answers an identity that is the installation's own.**
///
/// `serverId` is `installation.org_id` — the id of the organisation this
/// Firetower was seeded with — and it answered *which Firetower is this* for
/// exactly as long as an installation had one organisation to be confused
/// with. `installationId` replaces it, and the whole of what it is for is
/// that it is **not** an organisation id by any route.
///
/// So the assertion is not that the field is present. It is that the value
/// is not any organisation's, which is the way a rename ships that changes
/// nothing: a field called `installationId` returning `org.id` would pass
/// every test that only checked it was there, and would be harder to spot
/// next time because the name no longer admits what it is.
#[tokio::test]
async fn bootstrap_names_the_installation_rather_than_its_organisation() {
    let (state, _admin, host, _ready, _owner) = fixture().await;
    let (_person, _token, here, next_door) = in_two_organisations(&state).await;

    let boot = super::bootstrap(State(state.clone())).await.0;
    let id = boot
        .installation_id
        .clone()
        .expect("an installation that has written its row has an identity");

    assert_ne!(
        id,
        here.as_str(),
        "installationId must not be the installation's organisation id. That \
         is `serverId`, and replacing it with the same value under a new name \
         is the defect with better camouflage"
    );
    assert_ne!(
        id, next_door,
        "nor any other organisation's — a client that namespaced its cache on \
         it would file one organisation's answers under another's key"
    );

    // And it is not derived from one either: nothing of the organisation's id
    // is in it. Weaker than the two above on its own, and worth saying,
    // because `'ft_' || org_id` would satisfy both of them.
    assert!(
        !id.contains(here.as_str()) && !id.contains(&next_door),
        "and it is not built out of one: {id}"
    );
    assert!(
        id.starts_with("ft_"),
        "a Firetower's id says so, which is what tells somebody reading a log \
         line or a keychain entry that this is not an organisation: {id}"
    );

    // Every organisation on this installation reads the same one.
    let again = super::bootstrap(State(state.clone())).await.0;
    assert_eq!(
        again.installation_id, boot.installation_id,
        "one installation, one identity, read twice"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **`/auth/me` carries the role you hold in each organisation.**
///
/// Not one role for the person. Somebody can run one organisation and be an
/// ordinary member of another, which is exactly what the switcher draws on
/// every row — and `users.role` is a single scalar with nowhere to put the
/// second answer. M3b drops it.
///
/// So the fixture is deliberately lopsided: `member` here, `admin` next door.
/// Wired to `users.role` both rows would read `member` and this fails; wired
/// to `memberships.role` they differ, which is the fact the row exists to
/// show.
#[tokio::test]
async fn auth_me_carries_the_role_in_each_organisation() {
    let (state, _admin, host, _ready, _owner) = fixture().await;
    let (person, token, here, next_door) = in_two_organisations(&state).await;
    let user = person.user.clone().expect("a signed-in person");

    // `colleague` makes them a `member`, and the mirror trigger has written
    // that into `memberships` for this organisation. Next door they run the
    // place.
    sqlx::query("UPDATE memberships SET role = 'admin' WHERE user_id = $1 AND org_id = $2")
        .bind(user.id.as_str())
        .bind(&next_door)
        .execute(&state.db.pool().unguarded())
        .await
        .expect("a role next door");

    let Json(me) = super::auth::me(
        State(state.clone()),
        bearing(&token),
        Extension(person.clone()),
    )
    .await
    .expect("signed in");

    let role = |id: &str| {
        me.organizations
            .iter()
            .find(|o| o.id.as_str() == id)
            .unwrap_or_else(|| panic!("{id} is one of theirs"))
            .role
            .clone()
    };

    assert_eq!(role(here.as_str()), "member", "their role in this one");
    assert_eq!(role(&next_door), "admin", "and in the other one");
    assert_eq!(
        me.user.role, "member",
        "while the account's single role is one of the two and cannot be \
         both — which is why the row reads the membership's"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **Switching moves `current`, and moves nothing else.**
///
/// Three things are held still, and each is a failure a client would hit
/// first: `me.organization` and `/bootstrap`'s `serverId` both name the
/// *installation* — the server has not changed — and `users.org_id` is where
/// every query still resolves its organisation from until M3, so a switch
/// that moved it would make the switcher live three tickets early.
#[tokio::test]
async fn switching_moves_current_and_leaves_the_server_where_it_was() {
    let (state, _admin, host, _ready, _owner) = fixture().await;
    let (person, token, here, next_door) = in_two_organisations(&state).await;
    let user = person.user.clone().unwrap();

    let before = super::bootstrap(State(state.clone())).await.0;
    // The control on the pins below: they compare `before` with `after`, and
    // `None == None` is not evidence of anything.
    assert!(
        before.server_id.is_some(),
        "the installation has to be named, or holding serverId still proves \
         nothing"
    );
    assert!(
        before.installation_id.is_some(),
        "and it has to have an identity, or holding installationId still \
         proves nothing"
    );

    let moved = super::auth::switch_org(
        State(state.clone()),
        bearing(&token),
        Extension(person.clone()),
        Json(super::auth::SwitchTo {
            org_id: next_door.clone(),
        }),
    )
    .await
    .expect("an organisation they belong to");
    assert_eq!(moved, axum::http::StatusCode::NO_CONTENT);

    let Json(me) = super::auth::me(
        State(state.clone()),
        bearing(&token),
        Extension(person.clone()),
    )
    .await
    .unwrap();
    assert_eq!(
        me.current.as_ref().map(|o| o.id.as_str()),
        Some(next_door.as_str()),
        "the session is looking at the organisation it switched to"
    );
    assert_eq!(
        me.organization.as_ref().map(|o| o.id.as_str()),
        Some(here.as_str()),
        "`organization` is the installation's and must not have moved — it \
         is the field the title bar reads today"
    );

    let after = super::bootstrap(State(state.clone())).await.0;
    assert_eq!(
        after.server_id, before.server_id,
        "/bootstrap's serverId must be byte-identical across a switch. A \
         client that keys its stored token on it would otherwise read a \
         switch as a connection to a different server"
    );
    assert_eq!(
        after.organization, before.organization,
        "and so must the name beside it"
    );
    assert_eq!(
        after.installation_id, before.installation_id,
        "and so must installationId, which is what a client keys its token, \
         its cache and its registry row on from this release"
    );

    // Where this person is **at home** — the oldest of their memberships,
    // which is what `users.org_id` held until M3b dropped it and what
    // `org::at_home` answers now. A switch moves what a session is looking
    // at; it must not move this.
    let still: String = sqlx::query_scalar(
        "SELECT org_id FROM memberships WHERE user_id = $1
          ORDER BY created_at, org_id LIMIT 1",
    )
    .bind(user.id.as_str())
    .fetch_one(&state.db.pool().unguarded())
    .await
    .unwrap();
    assert_eq!(
        still,
        here.as_str(),
        "a switch moved where this person is at home, and nothing may move it"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **An organisation you are not in and one that does not exist are the
/// same refusal.**
///
/// Status, code and body, character for character. Telling them apart would
/// make this endpoint a way to enumerate every organisation on the
/// deployment one guess at a time — `api::auth::login` makes the same
/// decision about usernames and says why.
///
/// Two controls, because the assertion is an equality between two failures
/// and two failures are easy to produce by accident. The organisation that
/// exists really does exist and really does have a member — the last
/// assertion switches into it as somebody who belongs — and the session is
/// still looking at where it started, so nothing was half-done.
#[tokio::test]
async fn a_refused_switch_cannot_tell_you_whether_the_organisation_exists() {
    let (state, _admin, host, _ready, _owner) = fixture().await;
    let (person, token, here, next_door) = in_two_organisations(&state).await;

    // Somebody who is in this organisation and nowhere else, and holds a
    // session of their own.
    let stranger = colleague(&state, "ana").await;
    let hers = state
        .accounts
        .open_session(&stranger.user.clone().unwrap().id, Some(&here))
        .await
        .unwrap();

    let ask = |org: &str, principal: crate::auth::Principal, tok: String| {
        let state = state.clone();
        let org = org.to_string();
        async move {
            super::auth::switch_org(
                State(state),
                bearing(&tok),
                Extension(principal),
                Json(super::auth::SwitchTo { org_id: org }),
            )
            .await
            .expect_err("refused")
        }
    };

    let not_a_member = ask(&next_door, stranger.clone(), hers.clone()).await;
    let does_not_exist = ask("org_that_was_never_created", stranger.clone(), hers.clone()).await;

    assert_eq!(
        not_a_member.code.status(),
        does_not_exist.code.status(),
        "the two refusals must share a status"
    );
    assert_eq!(not_a_member.code, does_not_exist.code, "and an error code");
    assert_eq!(
        not_a_member.message, does_not_exist.message,
        "and a message, character for character — a difference here is the \
         oracle"
    );

    // The controls. The organisation that exists is real and reachable by
    // somebody who belongs to it …
    assert_eq!(
        state
            .accounts
            .current_org_of_session(&hers)
            .await
            .unwrap()
            .map(|o| o.id.as_str().to_string()),
        Some(here.as_str().to_string()),
        "and the refused session did not move"
    );
    assert_eq!(
        super::auth::switch_org(
            State(state.clone()),
            bearing(&token),
            Extension(person),
            Json(super::auth::SwitchTo {
                org_id: next_door.clone()
            }),
        )
        .await
        .expect("somebody who is in it"),
        axum::http::StatusCode::NO_CONTENT,
        "so the refusals above are about membership and not about the \
         organisation being unreachable"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **The two refusals take the same time**, which is the third of the three
/// ways an oracle leaks.
///
/// Not a benchmark and deliberately not a tight bound: what it has to catch
/// is a `SELECT … FROM organizations` or an extra round trip appearing on
/// one path and not the other, which is a difference of a whole statement
/// rather than of a few microseconds. The property is structural —
/// `org::of_membership` never reads `organizations`, so there is no branch
/// that could know the difference — and this is that structure measured
/// rather than only argued.
///
/// Both arms are run interleaved and the *median* of each compared, because
/// a single pair would be measuring whichever one the scheduler treated
/// worse.
#[tokio::test]
async fn the_two_refusals_take_the_same_time() {
    let (state, _admin, host, _ready, _owner) = fixture().await;
    let (_person, _token, here, next_door) = in_two_organisations(&state).await;
    let stranger = colleague(&state, "ana").await;
    let hers = state
        .accounts
        .open_session(&stranger.user.clone().unwrap().id, Some(&here))
        .await
        .unwrap();

    async fn refusal_took(
        state: &AppState,
        who: &crate::auth::Principal,
        token: &str,
        org: &str,
    ) -> std::time::Duration {
        let at = std::time::Instant::now();
        super::auth::switch_org(
            State(state.clone()),
            bearing(token),
            Extension(who.clone()),
            Json(super::auth::SwitchTo {
                org_id: org.to_string(),
            }),
        )
        .await
        .expect_err("refused");
        at.elapsed()
    }

    let mut real = Vec::new();
    let mut imaginary = Vec::new();
    for _ in 0..21 {
        real.push(refusal_took(&state, &stranger, &hers, &next_door).await);
        imaginary.push(refusal_took(&state, &stranger, &hers, "org_never_created").await);
    }
    real.sort_unstable();
    imaginary.sort_unstable();
    let (real, imaginary) = (real[10], imaginary[10]);

    let (slower, faster) = match real > imaginary {
        true => (real, imaginary),
        false => (imaginary, real),
    };
    assert!(
        slower < faster * 3 + std::time::Duration::from_millis(1),
        "refusing an organisation that exists took {real:?} and one that does \
         not took {imaginary:?}. A gap that size is a statement on one path \
         and not the other, which is a stopwatch oracle for whether an \
         organisation exists"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A caller with no session is told so**, rather than answered 204 over a
/// change that did not happen.
///
/// A trusted proxy and `FIRETOWER_AUTH=none` both identify somebody without
/// opening a `user_sessions` row, so there is nothing holding a current
/// organisation and nothing to move. The refusal is about the caller's own
/// session and discloses nothing about any organisation, so it is allowed to
/// differ from the one above — and it is checked that it does, because a
/// handler that collapsed the two would be telling somebody who belongs to
/// an organisation that they do not.
#[tokio::test]
async fn switching_without_a_session_says_there_is_no_session() {
    let (state, _admin, host, _ready, _owner) = fixture().await;
    let (person, _token, _here, next_door) = in_two_organisations(&state).await;

    let refused = super::auth::switch_org(
        State(state.clone()),
        axum::http::HeaderMap::new(),
        Extension(person),
        Json(super::auth::SwitchTo {
            org_id: next_door.clone(),
        }),
    )
    .await
    .expect_err("no session to move");

    assert_eq!(refused.code, super::ErrorCode::Forbidden);
    assert_ne!(
        refused.message, "that isn't one of your organisations",
        "somebody who belongs to the organisation must not be told they do not"
    );

    state.fleet.stop_supervising(&host.id).await;
}

// ── the receiver ───────────────────────────────────────────────────────
//
// **Everything in this block is driven through the real route**, headers and
// body and all, because every one of the three findings behind this design
// came from doing it rather than arguing about it: a mutated `X-GitHub-Event`
// dispatching the wrong trigger, a replay under a fresh `X-GitHub-Delivery`
// launching twice, and a withheld delivery released late launching at the
// wrong commit. None of the three is visible from a unit test of the parser.
//
// There are no payload fixtures in this repository, so the signed deliveries
// below are minted here. A locally-minted correctly-signed delivery is
// indistinguishable from GitHub's to everything downstream of the signature
// check, which is what makes this provable on a laptop at all — hook
// *registration* against real github.com is not, and is a later ticket
// verified against a faked API.

/// A trigger with a hook registered and a secret sealed, ready to be posted
/// to.
struct Listening {
    schedule: ft_core::schedule::Schedule,
    trigger: ft_core::TriggerId,
    /// Firetower's own id for the registration — the path segment.
    hook: String,
    secret: String,
}

/// The repository every trigger here watches, by its numeric id.
const WATCHED: i64 = 1_296_269;

/// An armed GitHub trigger, with a hook and a secret.
///
/// Built on [`armed`] rather than beside it: a trigger is a schedule whose
/// cause is a merge rather than a clock, so everything that is not the cause
/// is already decided, and a second fixture would be a second set of
/// decisions free to disagree with the first.
async fn listening(
    state: &AppState,
    principal: &crate::auth::Principal,
    name: &str,
    base: Option<&str>,
) -> Listening {
    let made = armed(state, principal, name).await;
    listens_on(state, &made, base).await
}

/// The same, on a schedule a test has already made and approved.
///
/// Split out for the launch tests, which need a schedule that can actually
/// start — a subscription with a credential, a machine that says it has the
/// engine — and must not have a second opinion about what a trigger is.
async fn listens_on(
    state: &AppState,
    made: &ft_core::schedule::Schedule,
    base: Option<&str>,
) -> Listening {
    let watching = crate::schedules::github::Watching {
        repo: crate::schedules::github::Repository {
            id: WATCHED,
            name: "firetower-cloud/firetower".into(),
        },
        event: crate::schedules::github::Event::PullRequestMerged,
        base: base.map(str::to_string),
    };

    // The cron trigger `create` wrote goes, because a trigger models one
    // cause. `insert_trigger` with no `next_fire_at` is what leaves the clock
    // unarmed, which is the resting state of a trigger that is not a clock.
    state.db.replace_triggers(&made.id).await.unwrap();
    let trigger = ft_core::TriggerId::new();
    state
        .db
        .insert_trigger(&trigger, &made.id, "github", &watching.config(), None)
        .await
        .unwrap();

    let hook = format!("hk_{}", ulid::Ulid::new().to_string().to_lowercase());
    state
        .db
        // The built-in GitHub, which is the host the fixtures' repository is
        // on and the one a delete would be addressed at.
        .register_hook(&hook, &trigger, 44_321, "github")
        .await
        .unwrap();

    // Sealed exactly where the receiver looks for it: this organisation, the
    // hook scope, the registration row's own id, the trigger's owner.
    //
    // **Per hook, and the fixture got this wrong once**, which is worth a
    // line: a constant here made every trigger share a secret, and
    // `a_delivery_that_does_not_verify_is_refused_and_changes_nothing`
    // caught it by failing on the one case it exists for — a signature valid
    // for another hook. The production secret is generated per hook for the
    // same reason, so a fixture with one shared secret cannot ask the
    // question that matters.
    let secret = format!("secret-for-{hook}");
    let org = org_of(state).await;
    state
        .vault
        .put(
            crate::vault::Key::of(
                &org,
                crate::vault::HOOK,
                &hook,
                state
                    .db
                    .schedule(&made.id)
                    .await
                    .unwrap()
                    .unwrap()
                    .owner_id
                    .as_str(),
            ),
            &secret,
            "registering a hook",
        )
        .await
        .unwrap();

    Listening {
        schedule: made.clone(),
        trigger,
        hook,
        secret,
    }
}

/// The receiver as `lib.rs` mounts it.
fn receiver(state: &AppState) -> axum::Router {
    crate::api::hooks::router(crate::api::hooks::Receiver {
        state: state.clone(),
        start: crate::api::hooks::nothing_launches_yet(),
    })
}

/// The same receiver, where starting a run fails.
///
/// What this stands in for is every way a launch can fail that is not the
/// delivery's fault: no machine, a provider refusing, the control plane
/// losing its database mid-launch. The receiver's contract is the same for
/// all of them — the claim goes back, so the next arrival of this delivery is
/// processed rather than deduplicated away.
fn receiver_that_cannot_start(state: &AppState) -> axum::Router {
    crate::api::hooks::router(crate::api::hooks::Receiver {
        state: state.clone(),
        start: std::sync::Arc::new(|_| {
            Box::pin(async { Err(anyhow::anyhow!("no machine could be reached")) })
        }),
    })
}

/// A `pull_request` payload for a merge into `base`, as GitHub shapes one.
fn merged_into(base: &str, number: u64, sha: &str, at: DateTime<Utc>) -> serde_json::Value {
    serde_json::json!({
        "action": "closed",
        "number": number,
        "pull_request": {
            "number": number,
            "merged": true,
            "merged_at": at.to_rfc3339(),
            "merge_commit_sha": sha,
            "base": { "ref": base, "sha": "1122334455667788990011223344556677889900" },
            "head": { "ref": "ana/retry-window" },
            "user": { "login": "ana" },
            "title": "Narrow the worker's retry window"
        },
        "repository": {
            "id": WATCHED,
            "full_name": "firetower-cloud/firetower",
            "pushed_at": at.to_rfc3339()
        }
    })
}

/// One delivery, signed, as GitHub would send it.
///
/// `event` is set because GitHub sets it. **Nothing reads it**, which is what
/// several of the tests below are about.
fn delivery(
    hook: &str,
    secret: &str,
    event: &str,
    delivery_id: &str,
    payload: &serde_json::Value,
) -> axum::http::Request<axum::body::Body> {
    let body = serde_json::to_vec(payload).unwrap();
    signed(hook, event, delivery_id, body.clone())
        .header(
            "x-hub-signature-256",
            crate::schedules::github::signature_of(secret, &body),
        )
        .body(axum::body::Body::from(body))
        .unwrap()
}

/// The same, without a signature yet.
fn signed(
    hook: &str,
    event: &str,
    delivery_id: &str,
    _body: Vec<u8>,
) -> axum::http::request::Builder {
    axum::http::Request::builder()
        .method("POST")
        .uri(format!("/hooks/github/{hook}"))
        .header("content-type", "application/json")
        .header("x-github-event", event)
        .header("x-github-delivery", delivery_id)
}

/// Post it, and read the whole answer back.
async fn post(
    router: &axum::Router,
    request: axum::http::Request<axum::body::Body>,
) -> (axum::http::StatusCode, Vec<u8>) {
    use tower::ServiceExt as _;
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    (status, body.to_vec())
}

/// What arrived at a trigger, newest first.
async fn arrivals(state: &AppState, trigger: &ft_core::TriggerId) -> Vec<crate::db::Delivery> {
    state.db.deliveries_of(trigger, 50).await.unwrap()
}

/// **A genuine signed delivery claims exactly one run.**
///
/// The demo line's first half, and the thing everything else is a
/// counterexample to.
#[tokio::test]
async fn a_signed_merge_claims_one_run() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;
    let router = receiver(&state);

    let (status, _) = post(
        &router,
        delivery(
            &it.hook,
            &it.secret,
            "pull_request",
            "d-0001",
            &merged_into(
                "main",
                4830,
                "9f2c1ab4dd0e5a6b7c8d9e0f1a2b3c4d5e6f7a8b",
                Utc::now(),
            ),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::ACCEPTED);

    let runs = runs_of(&state, &it.schedule.id).await;
    assert_eq!(runs.len(), 1, "one merge, one run");
    assert_eq!(runs[0].source, ft_core::schedule::RunSource::Github);

    let seen = arrivals(&state, &it.trigger).await;
    assert_eq!(seen.len(), 1, "one delivery, one row");
    assert_eq!(seen[0].outcome, "started");
    assert_eq!(seen[0].run_id.as_ref(), Some(&runs[0].id));
    // **The key is the number with the merge commit**, and the delivery id is
    // recorded beside it as evidence rather than being it.
    assert_eq!(
        seen[0].dedupe_key.as_deref(),
        Some("pull_request_merged:4830:9f2c1ab4dd0e5a6b7c8d9e0f1a2b3c4d5e6f7a8b")
    );
    assert_eq!(seen[0].delivery_id, "d-0001");
    // And the event is the body's, which is the sharpest single assertion
    // that the header was not consulted.
    assert_eq!(seen[0].event, "pull_request");
}

/// **The same delivery replayed under a fresh `X-GitHub-Delivery` claims
/// none.**
///
/// The demo line's second half, and **the assertion that fails on a
/// delivery-id dedupe.** A genuine delivery replayed under a mutated delivery
/// id made a receiver keyed on that header launch twice, measured against a
/// running stack. The key comes from inside the signed body, so changing the
/// header changes nothing that decides anything — and the second delivery is
/// still *recorded*, because a duplicate that cannot be recorded is a
/// duplicate the screen cannot explain.
#[tokio::test]
async fn the_same_delivery_under_a_fresh_delivery_id_claims_none() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;
    let router = receiver(&state);
    let payload = merged_into(
        "main",
        4830,
        "9f2c1ab4dd0e5a6b7c8d9e0f1a2b3c4d5e6f7a8b",
        Utc::now(),
    );

    let first = delivery(&it.hook, &it.secret, "pull_request", "d-0001", &payload);
    // Byte for byte the same body, so the same signature verifies — only the
    // header a replay would mutate is different.
    let again = delivery(
        &it.hook,
        &it.secret,
        "pull_request",
        "d-9999-fresh",
        &payload,
    );

    assert_eq!(
        post(&router, first).await.0,
        axum::http::StatusCode::ACCEPTED
    );
    assert_eq!(
        post(&router, again).await.0,
        axum::http::StatusCode::ACCEPTED
    );

    assert_eq!(
        runs_of(&state, &it.schedule.id).await.len(),
        1,
        "one event, one run, however many deliveries describe it"
    );

    let seen = arrivals(&state, &it.trigger).await;
    assert_eq!(seen.len(), 2, "two deliveries, two rows");
    let replay = seen
        .iter()
        .find(|d| d.delivery_id == "d-9999-fresh")
        .unwrap();
    assert_eq!(replay.outcome, "duplicate");
    assert!(replay.run_id.is_none(), "it started nothing");
    assert!(
        replay
            .detail
            .as_deref()
            .unwrap_or_default()
            .starts_with("Nothing started. Already handled at "),
        "the row says it was already handled: {:?}",
        replay.detail
    );
}

/// **A mutated `X-GitHub-Event` dispatches what the body says, not what the
/// header says.**
///
/// The header is outside the signature, so it is attacker-mutable and cannot
/// authorise a dispatch. This is one direction of that; the test below it is
/// the other, and the pair is what makes the header's irrelevance a property
/// rather than a claim.
///
/// **A note on the specification.** The ticket asks for "a delivery with
/// `X-GitHub-Event` mutated to another event dispatches nothing", which is
/// true of a body that is not a merge and false of one that is: a receiver
/// that reads the body correctly acts on the genuine merge it was sent
/// whatever the header claims. Asserting it as written would have required
/// the receiver to cross-check the header, which would make the header
/// authoritative in exactly the way the finding forbids. So the property is
/// asserted from both sides instead.
#[tokio::test]
async fn a_mutated_event_header_dispatches_what_the_body_says() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;

    let (status, _) = post(
        &receiver(&state),
        delivery(
            &it.hook,
            &it.secret,
            // Not what it is.
            "push",
            "d-0001",
            &merged_into(
                "main",
                77,
                "aa11bb22cc33dd44ee55ff6677889900aabbccdd",
                Utc::now(),
            ),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::ACCEPTED);

    assert_eq!(runs_of(&state, &it.schedule.id).await.len(), 1);
    assert_eq!(
        arrivals(&state, &it.trigger).await[0].event,
        "pull_request",
        "the history records the event the body carried, not the header's"
    );
}

/// **And an event header naming a merge over another payload dispatches
/// nothing.**
///
/// The other direction: a receiver that trusted the header would try to read
/// a merge out of a `ping` body and dispatch the trigger. This one reads the
/// body, finds a `ping`, and claims nothing.
#[tokio::test]
async fn an_event_header_naming_a_merge_over_another_payload_dispatches_nothing() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;

    let (status, _) = post(
        &receiver(&state),
        delivery(
            &it.hook,
            &it.secret,
            "pull_request",
            "d-0001",
            &serde_json::json!({
                "zen": "Non-blocking is better than blocking.",
                "hook_id": 44_321,
                "hook": { "type": "Repository" },
                "repository": { "id": WATCHED }
            }),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::ACCEPTED);

    assert!(
        runs_of(&state, &it.schedule.id).await.is_empty(),
        "a ping claims nothing, whatever the header says it is"
    );
    assert_eq!(arrivals(&state, &it.trigger).await[0].event, "ping");
}

/// **A bad signature, a missing signature, and another hook's secret are each
/// refused — and a valid hook id with a bad signature changes nothing at
/// all.**
///
/// The third is the one a shared secret would have passed, which is why the
/// secret is generated per hook and independent of every other.
///
/// The second half is the assertion the first half does not make: refusing is
/// not the same as having no effect, and a receiver that wrote a history row
/// or moved `listening_at` before verifying would pass the status check and
/// fail this.
#[tokio::test]
async fn a_delivery_that_does_not_verify_is_refused_and_changes_nothing() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;
    let next_door = listening(&state, &principal, "Another trigger", Some("main")).await;
    let router = receiver(&state);
    let payload = merged_into(
        "main",
        4830,
        "9f2c1ab4dd0e5a6b7c8d9e0f1a2b3c4d5e6f7a8b",
        Utc::now(),
    );
    let body = serde_json::to_vec(&payload).unwrap();

    let refusals = [
        // A signature that is not one.
        delivery(&it.hook, "not the secret", "pull_request", "d-1", &payload),
        // Another hook's secret, which verifies for that hook and not this.
        delivery(&it.hook, &next_door.secret, "pull_request", "d-2", &payload),
        // None at all.
        signed(&it.hook, "pull_request", "d-3", body.clone())
            .body(axum::body::Body::from(body.clone()))
            .unwrap(),
    ];

    for request in refusals {
        let (status, answered) = post(&router, request).await;
        assert_eq!(status, axum::http::StatusCode::NOT_FOUND);
        assert!(answered.is_empty());
    }

    // Nothing claimed, nothing recorded, and the hook is no more "listening"
    // than it was.
    assert!(runs_of(&state, &it.schedule.id).await.is_empty());
    assert!(arrivals(&state, &it.trigger).await.is_empty());
    assert!(
        state
            .db
            .hook_binding(&it.hook)
            .await
            .unwrap()
            .unwrap()
            .listening_at
            .is_none(),
        "an unverified delivery is not a hook proving it is listening"
    );
}

/// **An unknown hook id is refused with a response indistinguishable from the
/// bad-signature refusal.**
///
/// The lookup has to precede the verification, because the secret that
/// verifies is filed against the row being looked up. So this route is an
/// enumeration oracle unless the two refusals are one refusal — asserted byte
/// for byte rather than by reading the code, because "they look the same" is
/// how they stop being the same.
#[tokio::test]
async fn an_unknown_hook_id_is_refused_exactly_as_a_bad_signature_is() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;
    let router = receiver(&state);
    let payload = merged_into(
        "main",
        1,
        "aa11bb22cc33dd44ee55ff6677889900aabbccdd",
        Utc::now(),
    );

    let unknown = post(
        &router,
        delivery(
            "hk_01jnothingatallhereatall",
            &it.secret,
            "pull_request",
            "d-1",
            &payload,
        ),
    )
    .await;
    let bad_signature = post(
        &router,
        delivery(&it.hook, "not the secret", "pull_request", "d-2", &payload),
    )
    .await;

    assert_eq!(
        unknown, bad_signature,
        "an unknown hook id and a bad signature answer differently, which \
         makes this route an oracle for which hook ids exist"
    );
    assert_eq!(unknown.0, axum::http::StatusCode::NOT_FOUND);
}

/// **A body over the receiver's own cap is refused.**
///
/// The app-wide limit is 128 MiB for base64 attachments, which is five times
/// GitHub's own ceiling and the wrong number for the one route anybody on the
/// internet can post to. The route-local layer is the tighter one and it is
/// the one that wins — asserted rather than assumed, because what makes it
/// win is which layer replaces the request extension.
#[tokio::test]
async fn a_body_over_the_receivers_cap_is_refused() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;

    let huge = vec![b'A'; crate::api::hooks::BIGGEST_DELIVERY + 1];
    let request = signed(&it.hook, "pull_request", "d-1", huge.clone())
        .header(
            "x-hub-signature-256",
            crate::schedules::github::signature_of(&it.secret, &huge),
        )
        .body(axum::body::Body::from(huge))
        .unwrap();

    let (status, _) = post(&receiver(&state), request).await;
    assert_eq!(status, axum::http::StatusCode::PAYLOAD_TOO_LARGE);
    assert!(arrivals(&state, &it.trigger).await.is_empty());

    // That the receiver's cap is *tighter* than the application's is asserted
    // where both constants are in scope and at compile time rather than here
    // — see the `const _` beside `BIGGEST_BODY` in `lib.rs`. A runtime
    // assertion over two constants is a check that cannot fail later than the
    // build, which is the earlier and better place for it.
}

/// A `Content-Encoding` the receiver never asked for is refused, not
/// inflated.
#[tokio::test]
async fn a_body_the_receiver_did_not_ask_to_be_compressed_is_refused() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;
    let payload = merged_into(
        "main",
        9,
        "aa11bb22cc33dd44ee55ff6677889900aabbccdd",
        Utc::now(),
    );
    let body = serde_json::to_vec(&payload).unwrap();

    let request = signed(&it.hook, "pull_request", "d-1", body.clone())
        .header("content-encoding", "gzip")
        .header(
            "x-hub-signature-256",
            crate::schedules::github::signature_of(&it.secret, &body),
        )
        .body(axum::body::Body::from(body))
        .unwrap();
    assert_eq!(
        post(&receiver(&state), request).await.0,
        axum::http::StatusCode::NOT_FOUND
    );
    assert!(arrivals(&state, &it.trigger).await.is_empty());
}

/// **A withheld delivery released late is refused on freshness.**
///
/// The delivery timestamp is unsigned, so this one verifies perfectly. In the
/// spike three pushes were held and one doorbell released, and a control
/// plane launched at the wrong commit — the only thing that refuses it is a
/// moment read from inside the signed body.
#[tokio::test]
async fn a_withheld_delivery_released_late_is_refused_on_freshness() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;

    let long_ago = Utc::now() - chrono::TimeDelta::hours(6);
    let (status, _) = post(
        &receiver(&state),
        delivery(
            &it.hook,
            &it.secret,
            "pull_request",
            "d-1",
            &merged_into(
                "main",
                4810,
                "bb22cc33dd44ee55ff6677889900aabbccddeeff",
                long_ago,
            ),
        ),
    )
    .await;
    // Accepted, because the sender holds the secret and telling it otherwise
    // would be a lie. Recorded, and nothing claimed.
    assert_eq!(status, axum::http::StatusCode::ACCEPTED);
    assert!(runs_of(&state, &it.schedule.id).await.is_empty());
    assert_eq!(arrivals(&state, &it.trigger).await[0].outcome, "stale");
}

/// **A delivery whose work fails is not marked seen, and the same delivery
/// arriving again is processed rather than deduplicated away.**
///
/// The claim is what makes a replay a no-op, so releasing it is the whole of
/// what "not seen" means. Marking first turns a transient failure into
/// permanent loss that logs as successful deduplication — invisible, and it
/// reads as correct.
#[tokio::test]
async fn a_delivery_whose_work_fails_is_processed_again_rather_than_deduplicated() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;
    let payload = merged_into(
        "main",
        4830,
        "9f2c1ab4dd0e5a6b7c8d9e0f1a2b3c4d5e6f7a8b",
        Utc::now(),
    );

    let (status, _) = post(
        &receiver_that_cannot_start(&state),
        delivery(&it.hook, &it.secret, "pull_request", "d-1", &payload),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::ACCEPTED);

    // The claim went back, so there is no run row holding the key.
    assert!(
        runs_of(&state, &it.schedule.id).await.is_empty(),
        "a claim that could not be started is given back"
    );
    // And the attempt is visible rather than silent, which is the half that
    // stops this being indistinguishable from nothing having arrived.
    let seen = arrivals(&state, &it.trigger).await;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].outcome, "failed");
    assert!(seen[0].run_id.is_none());

    // **The assertion this test exists for.** The same delivery again, on a
    // receiver that can start, claims a run.
    let (status, _) = post(
        &receiver(&state),
        delivery(&it.hook, &it.secret, "pull_request", "d-1", &payload),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::ACCEPTED);
    assert_eq!(
        runs_of(&state, &it.schedule.id).await.len(),
        1,
        "processed, not deduplicated away"
    );
}

/// **Two deliveries with different keys arriving concurrently produce one
/// run, not two.**
///
/// The race no unique index on the key can close, because two merges landing
/// together carry *different* keys and conflict on nothing. Both read
/// `schedule_runs_live`, both see no live run, and under `read committed`
/// neither can see the other's uncommitted row — so the serialisation has to
/// be a claim, and the claim is `schedule_runs_delivery_live`.
///
/// It matters more in pass one than it would later: serialisation is one of
/// the four things named as already bounding a trigger, and pass one has no
/// spend cap, no loop bound and no queue. If serialisation reads rather than
/// claims, pass one has no bound at all.
#[tokio::test]
async fn two_merges_landing_together_start_one_run() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;
    let router = receiver(&state);
    let now = Utc::now();

    let one = delivery(
        &it.hook,
        &it.secret,
        "pull_request",
        "d-1",
        &merged_into(
            "main",
            4830,
            "9f2c1ab4dd0e5a6b7c8d9e0f1a2b3c4d5e6f7a8b",
            now,
        ),
    );
    let two = delivery(
        &it.hook,
        &it.secret,
        "pull_request",
        "d-2",
        &merged_into(
            "main",
            4831,
            "bb22cc33dd44ee55ff6677889900aabbccddeeff",
            now,
        ),
    );

    let (first, second) = tokio::join!(post(&router, one), post(&router, two));
    assert_eq!(first.0, axum::http::StatusCode::ACCEPTED);
    assert_eq!(second.0, axum::http::StatusCode::ACCEPTED);

    let runs = runs_of(&state, &it.schedule.id).await;
    assert_eq!(
        runs.len(),
        1,
        "two merges at once is one run, not two agents in one workspace"
    );

    // And the one that lost says so, rather than vanishing. Pass one inherits
    // `skipped` and makes it legible with a row — the strongest argument in
    // the product for building the bounded queue.
    let seen = arrivals(&state, &it.trigger).await;
    assert_eq!(seen.len(), 2, "both deliveries are recorded");
    let outcomes: std::collections::BTreeSet<&str> =
        seen.iter().map(|d| d.outcome.as_str()).collect();
    assert_eq!(
        outcomes,
        ["busy", "started"].into_iter().collect(),
        "one claimed and one found a run already going: {outcomes:?}"
    );
    let busy = seen.iter().find(|d| d.outcome == "busy").unwrap();
    assert_eq!(
        busy.detail.as_deref(),
        Some(
            "Nothing started. The previous run was still going, and this merge will not be \
             picked up later."
        )
    );
}

/// A merge into a branch the trigger does not watch starts nothing, and the
/// row names both branches.
#[tokio::test]
async fn a_merge_into_an_unwatched_branch_starts_nothing() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;

    post(
        &receiver(&state),
        delivery(
            &it.hook,
            &it.secret,
            "pull_request",
            "d-1",
            &merged_into(
                "develop",
                4830,
                "9f2c1ab4dd0e5a6b7c8d9e0f1a2b3c4d5e6f7a8b",
                Utc::now(),
            ),
        ),
    )
    .await;

    assert!(runs_of(&state, &it.schedule.id).await.is_empty());
    let seen = arrivals(&state, &it.trigger).await;
    assert_eq!(seen[0].outcome, "other_branch");
    // **The watched branch only.** This asserted both — `It merged into
    // develop, not main.` — and `develop` is payload text, which
    // `20261214120000_the_claim_becomes_two_claims.sql` names `detail` as the
    // back door for. `a_wrong_branch_decline_names_the_watched_branch_and_
    // keeps_no_payload` is the test about the rule rather than the sentence.
    assert_eq!(
        seen[0].detail.as_deref(),
        Some("Nothing started. It did not merge into main.")
    );
}

/// **A delivery describing a repository this hook does not watch is
/// refused.**
///
/// A signature proves the sender holds this hook's secret. It does not prove
/// the payload describes this hook's repository, which is a different claim.
/// It writes no history row, because a row here would be a row about somebody
/// else's repository in this trigger's history and there is no truthful
/// `detail` for it that is not payload.
#[tokio::test]
async fn a_delivery_about_another_repository_is_refused() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;

    let mut payload = merged_into(
        "main",
        4830,
        "9f2c1ab4dd0e5a6b7c8d9e0f1a2b3c4d5e6f7a8b",
        Utc::now(),
    );
    payload["repository"]["id"] = serde_json::json!(WATCHED + 1);

    let answered = post(
        &receiver(&state),
        delivery(&it.hook, &it.secret, "pull_request", "d-1", &payload),
    )
    .await;

    // **The same generic refusal**, asserted against one of the others rather
    // than against a status on its own. This case is not what the
    // enumeration-oracle argument is about — reaching it needs the secret —
    // but a second shape of answer is still a second thing a caller can tell
    // apart, and it is refused rather than accepted because nothing is
    // written down about it either: a 2xx would make it the one case
    // invisible on both sides of the wire.
    let bad_signature = post(
        &receiver(&state),
        delivery(&it.hook, "not the secret", "pull_request", "d-2", &payload),
    )
    .await;
    assert_eq!(answered, bad_signature);
    assert_eq!(answered.0, axum::http::StatusCode::NOT_FOUND);

    assert!(runs_of(&state, &it.schedule.id).await.is_empty());
    assert!(
        arrivals(&state, &it.trigger).await.is_empty(),
        "nothing is written about a repository this trigger does not watch"
    );
}

/// **A `ping` makes a trigger listening, and the word never reaches a
/// screen.**
///
/// GitHub sends one the moment a hook is created and nothing polls behind the
/// webhook, so the receiver is the only thing that can ever write this. A
/// trigger created and never pinged is a different state from one listening
/// and waiting, and collapsing them into one grey row is the failure the
/// state exists to prevent.
#[tokio::test]
async fn a_ping_is_what_makes_a_trigger_listening() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;
    assert!(state
        .db
        .hook_binding(&it.hook)
        .await
        .unwrap()
        .unwrap()
        .listening_at
        .is_none());

    post(
        &receiver(&state),
        delivery(
            &it.hook,
            &it.secret,
            "ping",
            "d-1",
            &serde_json::json!({
                "zen": "Anything added dilutes everything else.",
                "hook_id": 44_321,
                "hook": { "type": "Repository" },
                "repository": { "id": WATCHED }
            }),
        ),
    )
    .await;

    assert!(
        state
            .db
            .hook_binding(&it.hook)
            .await
            .unwrap()
            .unwrap()
            .listening_at
            .is_some(),
        "the hook has proved it is listening"
    );
    let seen = arrivals(&state, &it.trigger).await;
    assert_eq!(seen[0].outcome, "listening");
    assert_eq!(seen[0].detail.as_deref(), Some("Listening."));
    assert!(seen[0].dedupe_key.is_none(), "a ping claims nothing");
    assert!(runs_of(&state, &it.schedule.id).await.is_empty());
}

/// **A run a delivery started is in the history, and on every page of it.**
///
/// The half of the claim's reshaping that had no answer for a delivery, named
/// in that migration's own header so this ticket would own it rather than
/// discover it: a row with a null `fire_at` sorts *first* under `desc` and is
/// invisible to a `fire_at` cursor, so it never appeared on any page after
/// the first. A trigger run that cannot appear in the history is a trigger
/// run nobody can see.
///
/// Both halves are asserted — the order, and the paging — because the order
/// alone was wrong in a way that looked right: the delivery row was at the
/// top of the first page, which is where the newest row belongs.
#[tokio::test]
async fn a_run_a_delivery_started_pages_through_the_history_with_the_rest() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "Mixed history", Some("main")).await;

    // Six occurrences, oldest first, each an hour apart and all in the past.
    let base = Utc::now() - chrono::TimeDelta::hours(12);
    for hour in 0..6 {
        state
            .db
            .claim_run(
                &ft_core::ScheduleRunId::new(),
                &it.schedule.id,
                None,
                base + chrono::TimeDelta::hours(hour),
                it.schedule.revision,
                "cron",
                "missed",
                None,
                false,
            )
            .await
            .unwrap();
    }

    // Then a merge, which is the newest thing that happened.
    post(
        &receiver(&state),
        delivery(
            &it.hook,
            &it.secret,
            "pull_request",
            "d-1",
            &merged_into(
                "main",
                4830,
                "9f2c1ab4dd0e5a6b7c8d9e0f1a2b3c4d5e6f7a8b",
                Utc::now(),
            ),
        ),
    )
    .await;

    let delivered = runs_of(&state, &it.schedule.id)
        .await
        .into_iter()
        .find(|r| r.source == ft_core::schedule::RunSource::Github)
        .expect("the merge's run is in the history");

    // Newest first, and the merge is the newest.
    let page = state.db.runs_of(&it.schedule.id, 3, None).await.unwrap();
    assert_eq!(page.len(), 3);
    assert_eq!(page[0].id, delivered.id, "the newest row is the merge's");
    assert!(page[0].fire_at.is_none(), "and it has no fire time");

    // **The cursor the client sends back is what the API reported**, which
    // for a run with no fire time is when it was taken. Paging on it has to
    // walk off the delivery row rather than stall on it.
    let mut seen = vec![];
    let mut before = None;
    loop {
        let page = state.db.runs_of(&it.schedule.id, 3, before).await.unwrap();
        if page.is_empty() {
            break;
        }
        before = Some(super::schedules::as_run(page.last().unwrap()).fire_at);
        seen.extend(page.into_iter().map(|r| r.id));
    }
    assert_eq!(seen.len(), 7, "seven runs, paged in threes: {seen:?}");
    let mut unique: Vec<&str> = seen.iter().map(|id| id.as_str()).collect();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), 7, "no row drawn twice and none stepped over");
    assert!(unique.contains(&delivered.id.as_str()));
}

/// **The receiver acts in the organisation it claimed.**
///
/// The counterpart of
/// `api::connectors::tests::a_callback_does_its_work_through_the_organisation_it_claimed`,
/// and the assertion that makes the `WITHOUT_AN_ORGANISATION` entry a
/// reasoned exception rather than a line in a list. The receiver has no
/// principal: nobody is signed in, and the organisation comes off the trigger
/// row behind the hook id in the path.
///
/// **Asserted through the state the resolution helper actually returns**, and
/// on three things rather than one. That nothing was claimed in a second
/// organisation is not the assertion — it would pass against a handler whose
/// guard was off entirely.
#[tokio::test]
async fn a_delivery_does_its_work_through_the_organisation_it_claimed() {
    use sqlx::Row as _;

    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;
    let here = org_of(&state).await;

    // A second organisation with something of its own in an org-bearing
    // table, planted underneath the policies so there is genuinely something
    // there to reach for.
    let plain = state.db.pool().unguarded();
    sqlx::query("INSERT INTO organizations (id, name) VALUES ('next_door', 'Next Door')")
        .execute(&plain)
        .await
        .unwrap();
    for (org, tag) in [(here.as_str(), "here"), ("next_door", "there")] {
        sqlx::query(
            "INSERT INTO orphaned_hooks (id, org_id, owned_by, hook_id, repo_id, repo_name, reason)
             VALUES ($1, $2, 'ana', 1, 1, 'a/b', 'delete_failed')",
        )
        .bind(format!("oh_{tag}"))
        .bind(org)
        .execute(&plain)
        .await
        .unwrap();
    }

    let binding = state.db.hook_binding(&it.hook).await.unwrap().unwrap();
    let (org, acting) = crate::api::hooks::acting_for(&state, &binding).expect("it resolves");
    assert_eq!(
        org.as_str(),
        here.as_str(),
        "the trigger's own organisation"
    );

    // 1. The guard is **on**, which is the thing "nothing was claimed next
    //    door" cannot show: the bootstrap read above is unguarded by
    //    necessity, and `Pool::as_org` inherits the guard rather than turning
    //    it back on, so an unguarded handle escaping into here would leave
    //    every policy in the schema off for the rest of an unauthenticated
    //    request.
    let row = sqlx::query("SELECT current_user::text AS who, current_setting($1, true) AS org")
        .bind(crate::db::pool::ORG_SETTING)
        .fetch_one(acting.db.pool())
        .await
        .unwrap();
    assert_eq!(
        row.get::<String, _>("who"),
        crate::db::pool::TENANT_ROLE,
        "the working handle is not the owner, which bypasses every policy"
    );
    // 2. And bound to the organisation that was resolved, which is what the
    //    policies compare against.
    assert_eq!(
        row.get::<Option<String>, _>("org").as_deref(),
        Some(here.as_str())
    );

    // 3. So an **unfiltered** read through it sees one organisation's rows.
    let reachable: Vec<String> = sqlx::query_scalar("SELECT org_id FROM orphaned_hooks")
        .fetch_all(acting.db.pool())
        .await
        .unwrap();
    assert_eq!(
        reachable,
        vec![here.as_str().to_string()],
        "a statement with no organisation in it still saw only one"
    );
}

/// **The bootstrap's unguarded handle never becomes the handle the receiver
/// works through.**
///
/// `AppState::acting_in` fixes the organisation; it does not re-enable a
/// guard that is off, because `Pool::as_org` inherits it deliberately —
/// "a handle somebody opted out of does not quietly opt back in when it is
/// scoped". So the hole this closes is one that could be written by accident
/// in a single line: scoping the handle the lookup used instead of the state
/// the handler was given.
///
/// The contrast is the assertion. The same two statements through a
/// deliberately unguarded handle run as the owner, who bypasses every policy,
/// and that is what the receiver's working handle must not be.
#[tokio::test]
async fn the_receivers_bootstrap_handle_is_not_the_handle_it_works_through() {
    use sqlx::Row as _;

    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;

    let binding = state.db.hook_binding(&it.hook).await.unwrap().unwrap();
    let (_, acting) = crate::api::hooks::acting_for(&state, &binding).expect("it resolves");

    let who = |pool: crate::db::Pool| async move {
        sqlx::query("SELECT current_user::text AS who")
            .fetch_one(&pool)
            .await
            .unwrap()
            .get::<String, _>("who")
    };

    // What an unguarded handle is, so that the line below is a contrast
    // rather than an assertion about one value.
    let unguarded = who(state.db.pool().unguarded()).await;
    assert_ne!(
        unguarded,
        crate::db::pool::TENANT_ROLE,
        "the control did not hold: an unguarded handle is supposed to be the \
         owner, and this whole test is about not being it"
    );

    assert_eq!(
        who(acting.db.pool().clone()).await,
        crate::db::pool::TENANT_ROLE,
        "the receiver's working handle inherited the bootstrap's opt-out, so \
         every row-level-security policy in the schema is off for the rest of \
         an unauthenticated request"
    );
}

/// **A valid signed delivery whose hook binding cannot be resolved is refused
/// and does nothing.**
///
/// The organisation is read off a row addressed by a path segment the caller
/// chose, so "there is no organisation" is a state this route can be put into
/// by an anonymous request. It refuses, with the same generic refusal an
/// unknown hook id gets — and it refuses **before** the secret is read, so a
/// perfectly good signature never gets looked at.
///
/// The blank is the arm that is reachable. `schedules.org_id` is a foreign key
/// to `organizations`, so a row naming an organisation that does not exist
/// cannot be written while that key holds; `Db::hook_binding`'s join is
/// defence in depth against the day it does not. What a column *can* hold is
/// the empty string, which is exactly the value the `org_isolation` policies
/// single out with `nullif(…, '')`, and that is what this plants.
#[tokio::test]
async fn a_delivery_whose_organisation_cannot_be_resolved_is_refused() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;
    let plain = state.db.pool().unguarded();

    sqlx::query("INSERT INTO organizations (id, name) VALUES ('', 'No organisation at all')")
        .execute(&plain)
        .await
        .unwrap();
    sqlx::query("UPDATE schedules SET org_id = '' WHERE id = $1")
        .bind(it.schedule.id.as_str())
        .execute(&plain)
        .await
        .unwrap();

    // It still resolves to a *binding* — the join found an organisations row
    // — and `acting_for` is what refuses it.
    let binding = state.db.hook_binding(&it.hook).await.unwrap().unwrap();
    assert!(
        crate::api::hooks::acting_for(&state, &binding).is_none(),
        "a blank organisation is not an organisation"
    );

    let (status, answered) = post(
        &receiver(&state),
        delivery(
            &it.hook,
            &it.secret,
            "pull_request",
            "d-1",
            &merged_into(
                "main",
                4830,
                "9f2c1ab4dd0e5a6b7c8d9e0f1a2b3c4d5e6f7a8b",
                Utc::now(),
            ),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::NOT_FOUND);
    assert!(answered.is_empty());

    // Nothing claimed, nothing recorded, and the hook is no more listening.
    assert!(state
        .db
        .runs_of(&it.schedule.id, 50, None)
        .await
        .unwrap()
        .is_empty());
    assert!(arrivals(&state, &it.trigger).await.is_empty());
    assert!(binding.listening_at.is_none());
}

/// A delivery to a trigger whose schedule is off starts nothing, and says so.
#[tokio::test]
async fn a_delivery_to_a_paused_trigger_starts_nothing() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;
    state
        .db
        .set_schedule_active(&it.schedule.id, false, None)
        .await
        .unwrap();

    post(
        &receiver(&state),
        delivery(
            &it.hook,
            &it.secret,
            "pull_request",
            "d-1",
            &merged_into(
                "main",
                4830,
                "9f2c1ab4dd0e5a6b7c8d9e0f1a2b3c4d5e6f7a8b",
                Utc::now(),
            ),
        ),
    )
    .await;

    assert!(runs_of(&state, &it.schedule.id).await.is_empty());
    let seen = arrivals(&state, &it.trigger).await;
    assert_eq!(seen[0].outcome, "paused");
    assert_eq!(
        seen[0].detail.as_deref(),
        Some("Nothing started. This trigger was paused.")
    );
}

/// **The different-keys race, at the claim rather than through the route.**
///
/// `two_merges_landing_together_start_one_run` above is the behaviour and this
/// is the mechanism, because the two can fail for different reasons and only
/// one of them is the claim. Two deliveries carrying *different* keys conflict
/// on nothing, so the unique index on the key cannot close this: under
/// `read committed` neither statement's snapshot can see the other's
/// uncommitted row, so the `NOT EXISTS` inside the insert is true for both.
/// What closes it is `schedule_runs_delivery_live`, and losing that index is
/// an answer rather than an error.
#[tokio::test]
async fn two_deliveries_with_different_keys_claim_once() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Two merges").await;

    let claim = |key: &'static str| {
        let db = state.db.clone();
        let schedule = made.id.clone();
        let revision = made.revision;
        async move {
            db.claim_delivery(
                &ft_core::ScheduleRunId::new(),
                &schedule,
                None,
                key,
                revision,
                "github",
            )
            .await
            .map_err(|e| format!("{e:#}"))
        }
    };

    let (one, two) = tokio::join!(
        tokio::spawn(claim("pull_request_merged:4830:aa11")),
        tokio::spawn(claim("pull_request_merged:4831:bb22")),
    );
    let (one, two) = (one.unwrap(), two.unwrap());

    // Neither is an error. That is the half a unique violation would break if
    // it were allowed to propagate, and the reason `claim_delivery` matches
    // the index by name rather than letting `23505` travel.
    let outcomes = [
        one.as_ref().expect("the first is an answer, not an error"),
        two.as_ref().expect("the second is an answer, not an error"),
    ];
    let claimed = outcomes
        .iter()
        .filter(|a| matches!(a, crate::db::Admitted::Claimed(_)))
        .count();
    let busy = outcomes
        .iter()
        .filter(|a| matches!(a, crate::db::Admitted::Busy))
        .count();
    assert_eq!(
        (claimed, busy),
        (1, 1),
        "one claimed and one found a run already going: {outcomes:?}"
    );
    assert_eq!(runs_of(&state, &made.id).await.len(), 1);
}

/// **The constraint the delivery claim adds does not reach the clock.**
///
/// `schedule_runs_delivery_live` makes "one live run per schedule" a database
/// constraint where `schedule_runs_live` was only ever a read — but only for
/// rows a delivery claimed, and the predicate is where that is decided.
///
/// **This is the test for the behaviour it must not change.** An overlapping
/// cron occurrence reads `DueTrigger::busy`, sees a live run and records a
/// `skipped` row, which is a designed outcome with its own vocabulary. If the
/// index bound cron rows it would fire first, and that path would get a unique
/// violation where it used to get a clean `skipped` — an overlapping schedule
/// writing `failed`, or erroring, where the product says `skipped`.
///
/// It cannot. A cron row has no `dedupe_key`, and
/// `schedule_runs_one_claim` — `num_nonnulls(fire_at, dedupe_key) = 1` —
/// makes that a property of the schema rather than a habit of the callers, so
/// a cron row is never in the index at all. Asserted by execution, because
/// "the predicate excludes it" is exactly the kind of reasoning that is right
/// about the index and wrong about the statement.
#[tokio::test]
async fn an_overlapping_cron_occurrence_is_still_skipped_rather_than_refused() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "Overlapping clock").await;

    // A run of this schedule, live.
    let live = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now() - chrono::TimeDelta::hours(1),
            made.revision,
            "cron",
            "claimed",
            None,
            false,
        )
        .await
        .unwrap();
    assert!(live.is_some(), "the first occurrence is claimed");

    // The next occurrence, behind it. This is the statement the sweep makes.
    let skipped = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now(),
            made.revision,
            "cron",
            "skipped",
            Some("Skipped. The previous run was still going."),
            false,
        )
        .await
        .expect("a `skipped` row is not a unique violation");
    assert!(skipped.is_some(), "and it is recorded rather than refused");

    // And a second *live* cron run is still allowed, which is what `Run now`
    // during a scheduled run does today. The delivery claim must not have
    // retrofitted an invariant onto the clock.
    let by_hand = state
        .db
        .claim_run(
            &ft_core::ScheduleRunId::new(),
            &made.id,
            None,
            Utc::now() + chrono::TimeDelta::minutes(1),
            made.revision,
            "manual",
            "claimed",
            None,
            false,
        )
        .await
        .expect("a hand-started run beside a live one is not a unique violation");
    assert!(by_hand.is_some());

    let states: Vec<String> = state
        .db
        .runs_of(&made.id, 50, None)
        .await
        .unwrap()
        .iter()
        .map(|r| r.state.clone())
        .collect();
    assert_eq!(
        states.len(),
        3,
        "three rows, none of them refused: {states:?}"
    );
    assert_eq!(
        states.iter().filter(|s| *s == "skipped").count(),
        1,
        "the overlap is `skipped`, which is the word the product uses"
    );
}

// ── registration, against a faked GitHub ───────────────────────────────
//
// **Hook creation against real github.com is not provable here, and that is
// a fact about GitHub rather than about this suite.** GitHub refuses
// `localhost` and `127.0.0.1` as payload URLs outright, so this workspace can
// never receive a real delivery — the same fact the reachability dead end
// exists to tell users, applied to the people building it. So the host below
// is a real socket answering GitHub's two hook calls, and the first real hook
// is created when this is deployed somewhere GitHub can reach.
//
// A socket rather than a mocked client, for `updates::channel`'s reason: what
// separates a 404 from a 422 from a connection nobody answered is the
// network, and the three have to stay apart all the way out to the API.

/// One request the faked GitHub was given.
#[derive(Debug, Clone)]
struct Asked {
    method: String,
    path: String,
    body: String,
}

/// What the faked GitHub answers.
struct Fake {
    /// What `GET /repositories/{id}` says the repository is called.
    repo_name: String,
    /// And what status it answers with. 404 is "gone, or invisible to this
    /// token", which is the one GitHub cannot tell apart.
    repository_status: u16,
    /// What `GET /repos/{slug}` says the repository's numeric id is — the
    /// read on the create path, which turns a name a person picked into the
    /// identity a hook survives a rename on.
    repo_id: i64,
    identify_status: u16,
    /// `GET /repos/{slug}/hooks/{id}` — the manual health read behind
    /// `Check again`. 404 is "GitHub does not have this hook".
    ///
    /// **Settable while the host is serving**, which a second `Fake` cannot
    /// substitute for: `credential` resolves the first `github` connection
    /// this person holds a token for, so a second faked host is never the one
    /// asked. A hook GitHub forgets is a change of answer from the same host,
    /// which is what this models.
    hook_read_status: std::sync::atomic::AtomicU16,
    /// `POST /repos/{slug}/hooks`.
    create_status: u16,
    create_body: String,
    /// `DELETE /repos/{slug}/hooks/{id}`.
    delete_status: u16,
    asked: std::sync::Mutex<Vec<Asked>>,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            repo_name: "firetower-cloud/firetower".into(),
            repository_status: 200,
            repo_id: WATCHED,
            identify_status: 200,
            hook_read_status: std::sync::atomic::AtomicU16::new(200),
            create_status: 201,
            create_body: r#"{"id": 44321}"#.into(),
            delete_status: 204,
            asked: Default::default(),
        }
    }
}

impl Fake {
    fn seen(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    /// Every request of one method, for an assertion about what reached the
    /// host rather than about what this process intended.
    fn calls(&self, method: &str) -> Vec<Asked> {
        self.seen()
            .into_iter()
            .filter(|a| a.method == method)
            .collect()
    }
}

/// A GitHub on a loopback port, and a connection in this Firetower pointing
/// at it with a token in the vault.
///
/// The connection is a second `github` host rather than the built-in one,
/// which is also the arrangement `credential` has to resolve: one Firetower
/// can hold github.com and an Enterprise Server, and a trigger's config says
/// which repository but not which host, so what decides is the one this
/// person holds an authorization for.
async fn faked_github(
    state: &AppState,
    owner: &str,
    fake: Arc<Fake>,
) -> (
    std::sync::Arc<crate::providers::Connection>,
    tokio::task::JoinHandle<()>,
) {
    use axum::extract::State as AxState;

    async fn took(
        AxState(fake): AxState<Arc<Fake>>,
        method: axum::http::Method,
        uri: axum::http::Uri,
        body: axum::body::Bytes,
    ) -> axum::response::Response {
        fake.asked.lock().unwrap().push(Asked {
            method: method.to_string(),
            path: uri.path().to_string(),
            body: String::from_utf8_lossy(&body).to_string(),
        });
        let (status, body) = match (method.as_str(), uri.path()) {
            ("GET", p) if p.starts_with("/repositories/") => (
                fake.repository_status,
                format!(r#"{{"full_name": "{}"}}"#, fake.repo_name),
            ),
            // Before the bare `/repos/` arm below, which it would otherwise
            // match: one is reading a hook and the other is reading a
            // repository.
            ("GET", p) if p.contains("/hooks/") => (
                fake.hook_read_status
                    .load(std::sync::atomic::Ordering::Relaxed),
                String::new(),
            ),
            ("GET", p) if p.starts_with("/repos/") => (
                fake.identify_status,
                format!(
                    r#"{{"id": {}, "full_name": "{}"}}"#,
                    fake.repo_id, fake.repo_name
                ),
            ),
            ("POST", _) => (fake.create_status, fake.create_body.clone()),
            ("DELETE", _) => (fake.delete_status, String::new()),
            _ => (404, String::new()),
        };
        (
            axum::http::StatusCode::from_u16(status).unwrap(),
            [("content-type", "application/json")],
            body,
        )
            .into_response()
    }

    // One handler for every shape, so a path this build asks for that the
    // fake does not know is a 404 it has to explain rather than a route that
    // silently matched.
    let app = axum::Router::new().fallback(took).with_state(fake.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let serving = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base = format!("http://127.0.0.1:{port}");
    let conn = state
        .connections
        .create(crate::providers::NewConnection {
            kind: crate::providers::kind("github").unwrap(),
            label: "A GitHub on a port".into(),
            base_url: base.clone(),
            api_base: base.clone(),
            git_host: format!("127.0.0.1:{port}"),
            auth: crate::providers::AuthMode::Token,
            client_id: None,
            version: None,
        })
        .await
        .unwrap();

    state
        .vault
        .put(
            crate::vault::Key::of(&org_of(state).await, crate::vault::GIT, &conn.id, owner),
            "ghp_a_token_for_the_fake",
            "test",
        )
        .await
        .unwrap();

    (conn, serving)
}

/// A state whose address GitHub could post to.
///
/// The fixture's own `api_url` is `http://localhost`, which GitHub refuses
/// outright — so every registration test has to say explicitly that this
/// Firetower is reachable, and the one that does not is the test for the
/// refusal.
fn reachable(state: &AppState) -> AppState {
    AppState {
        api_url: "https://ft.acme.test".into(),
        ..state.clone()
    }
}

/// A schedule with one GitHub trigger on it, created and **never turned on**.
///
/// Which is the resting state the registration seam starts from: no hook, not
/// listening, and no tag.
async fn proposed(
    state: &AppState,
    principal: &crate::auth::Principal,
    name: &str,
) -> (ft_core::schedule::Schedule, ft_core::TriggerId) {
    let made = create(state, principal, a_schedule(name, weekdays_at("08:30")))
        .await
        .unwrap();
    let watching = crate::schedules::github::Watching {
        repo: crate::schedules::github::Repository {
            id: WATCHED,
            name: "firetower-cloud/firetower".into(),
        },
        event: crate::schedules::github::Event::PullRequestMerged,
        base: Some("main".into()),
    };
    state.db.replace_triggers(&made.id).await.unwrap();
    let trigger = ft_core::TriggerId::new();
    state
        .db
        .insert_trigger(&trigger, &made.id, "github", &watching.config(), None)
        .await
        .unwrap();
    (made, trigger)
}

/// Turn one on through the route that does it.
async fn turn_it_on(
    state: &AppState,
    principal: &crate::auth::Principal,
    id: &ft_core::ScheduleId,
) -> ApiResult<()> {
    super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .map(|_| ())
}

/// **The demo line's first half: turning a trigger on registers the hook.**
///
/// Through `approve_schedule`, which is the one registration seam — not on
/// create, because an agent may propose and only a person activates, and
/// registering at create time would spend somebody else's token before any
/// person had approved it.
#[tokio::test]
async fn turning_a_trigger_on_registers_a_hook_with_a_secret_of_its_own() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake::default());
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);
    let (made, trigger) = proposed(&state, &principal, "On merge").await;

    // The resting state: created, never turned on, no hook.
    assert!(
        state
            .db
            .hooks_of_schedule(&made.id)
            .await
            .unwrap()
            .is_empty(),
        "a trigger nobody has turned on must have no hook"
    );

    turn_it_on(&state, &principal, &made.id).await.unwrap();

    let registered = state.db.hooks_of_schedule(&made.id).await.unwrap();
    assert_eq!(registered.len(), 1, "one hook, for the one trigger");
    assert_eq!(registered[0].trigger_id, trigger);
    assert_eq!(
        registered[0].host_hook_id, 44_321,
        "the host's own id for the registration, which is what a delete is \
         addressed with"
    );

    // **The secret is sealed where the receiver looks for it**, under this
    // registration row's own id and this person's name.
    let secret = state
        .vault
        .get(
            crate::vault::Key::of(
                &org_of(&state).await,
                crate::vault::HOOK,
                &registered[0].hook,
                &owner,
            ),
            "test",
        )
        .await
        .unwrap()
        .expect("a secret for this hook");

    // And it is the secret GitHub was given, which is the only thing that
    // makes a delivery verifiable at all.
    let created = fake.calls("POST");
    assert_eq!(created.len(), 1, "one request to create one hook");
    let sent: serde_json::Value = serde_json::from_str(&created[0].body).unwrap();
    assert_eq!(
        sent["config"]["secret"].as_str(),
        Some(&*secret as &str),
        "GitHub was given a different secret from the one the vault holds, so \
         nothing it signs would ever verify"
    );
    assert_eq!(
        sent["config"]["url"].as_str(),
        Some(format!("https://ft.acme.test/hooks/github/{}", registered[0].hook).as_str()),
        "the payload URL is this registration's own address on the route the \
         receiver is mounted on"
    );
    assert_eq!(
        sent["events"],
        serde_json::json!(["pull_request"]),
        "Firetower's word is pull_request_merged and GitHub has no such \
         event; the narrowing is the receiver's"
    );
    assert_eq!(
        sent["config"]["insecure_ssl"].as_str(),
        Some("0"),
        "a hook that would accept an unverified certificate is a weaker hook"
    );

    // **The repository is addressed by the name GitHub answered for the
    // configured id**, which is what survives a rename.
    assert_eq!(
        created[0].path, "/repos/firetower-cloud/firetower/hooks",
        "the hook is created on the repository the id names now"
    );
    assert!(
        fake.calls("GET")
            .iter()
            .any(|a| a.path == format!("/repositories/{WATCHED}")),
        "the repository is read by its numeric id first: {:?}",
        fake.seen()
    );

    // **And it is not listening yet.** The hook exists and GitHub has not
    // spoken through it, which is a different state from listening and
    // waiting — the whole of what `listening_at` is for.
    let binding = state
        .db
        .hook_binding(&registered[0].hook)
        .await
        .unwrap()
        .unwrap();
    assert!(
        binding.listening_at.is_none(),
        "a hook GitHub has not pinged is not listening"
    );

    serving.abort();
}

/// A `ping` is what makes it listening, and only the receiver can ever see
/// one.
///
/// The second half of the row the demo line describes: registration says
/// `Setting up on GitHub.`, and this is the moment it becomes `Listening.`
#[tokio::test]
async fn a_registered_hook_is_listening_only_once_github_has_spoken() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake::default());
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);
    let (made, _) = proposed(&state, &principal, "On merge").await;
    turn_it_on(&state, &principal, &made.id).await.unwrap();

    let registered = state.db.hooks_of_schedule(&made.id).await.unwrap();
    let hook = registered[0].hook.clone();
    let secret = state
        .vault
        .get(
            crate::vault::Key::of(&org_of(&state).await, crate::vault::HOOK, &hook, &owner),
            "test",
        )
        .await
        .unwrap()
        .unwrap()
        .to_string();

    let (status, _) = post(
        &receiver(&state),
        delivery(
            &hook,
            &secret,
            "ping",
            "d_ping",
            &serde_json::json!({ "zen": "Non-blocking is better.", "hook": { "id": 44321 } }),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::ACCEPTED);

    let binding = state.db.hook_binding(&hook).await.unwrap().unwrap();
    assert!(
        binding.listening_at.is_some(),
        "GitHub spoke through this hook and the row still does not say so"
    );

    serving.abort();
}

/// **Each way GitHub can refuse creates no trigger that is listening, and
/// says which refusal it was.**
///
/// Prototype section 10 is explicit that "GitHub refused to create the hook"
/// and "GitHub created it and never used it" are different states and that
/// the first never produces a trigger at all. The strings are the copy
/// sheet's, verbatim, and the test holds them to it.
#[tokio::test]
async fn every_way_github_refuses_a_hook_is_its_own_refusal() {
    for (fake, said) in [
        (
            Fake {
                create_status: 401,
                ..Default::default()
            },
            "GitHub no longer accepts your sign-in.",
        ),
        (
            Fake {
                create_status: 404,
                ..Default::default()
            },
            "GitHub needs admin on firetower-cloud/firetower to create a hook, and you do not \
             have it.",
        ),
        (
            Fake {
                create_status: 422,
                create_body: r#"{"message":"Validation Failed","errors":[
                    {"resource":"Hook","code":"custom",
                     "message":"Only 20 hooks are allowed for this event type"}]}"#
                    .into(),
                ..Default::default()
            },
            "firetower-cloud/firetower is at GitHub's limit of 20 hooks for this event. Delete \
             one on GitHub, or choose another repository.",
        ),
        (
            Fake {
                create_status: 500,
                ..Default::default()
            },
            "GitHub did not answer. Nothing was created.",
        ),
        (
            // The repository read is what tells "gone" apart from "no
            // admin": GitHub answers 404 to both and this is the only way to
            // choose between the two sentences.
            Fake {
                repository_status: 404,
                ..Default::default()
            },
            "firetower-cloud/firetower no longer exists on GitHub.",
        ),
    ] {
        let (state, principal, _, _, owner) = fixture().await;
        let fake = Arc::new(fake);
        let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
        let state = reachable(&state);
        let (made, _) = proposed(&state, &principal, "On merge").await;

        let refused = turn_it_on(&state, &principal, &made.id)
            .await
            .expect_err("GitHub would not create the hook");
        assert_eq!(refused.message, said);

        // **Nothing is listening and nothing is on.** A hook row would be a
        // trigger the receiver recognises, and an active schedule would be
        // one the screen draws as working.
        assert!(
            state
                .db
                .hooks_of_schedule(&made.id)
                .await
                .unwrap()
                .is_empty(),
            "{said}: a refused registration left a hook row behind"
        );
        assert!(
            !state.db.schedule(&made.id).await.unwrap().unwrap().active,
            "{said}: a refused registration turned the schedule on anyway"
        );
        // And no secret is left in somebody's own drawer for a hook that
        // does not exist.
        let held = state
            .vault
            .names_in(&org_of(&state).await)
            .await
            .unwrap()
            .into_iter()
            .filter(|h| h.scope == crate::vault::HOOK)
            .count();
        assert_eq!(
            held, 0,
            "{said}: a secret was left for a hook GitHub refused"
        );

        serving.abort();
    }
}

/// **A Firetower GitHub cannot reach refuses before it writes anything.**
///
/// The fixture's own address is `http://localhost`, which is what a laptop
/// install has and what GitHub refuses outright. The dead end that tells
/// somebody this is met before anything is configured; reaching it here is
/// the API saying the same thing.
#[tokio::test]
async fn a_firetower_github_cannot_reach_registers_nothing() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake::default());
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let (made, _) = proposed(&state, &principal, "On merge").await;

    let refused = turn_it_on(&state, &principal, &made.id)
        .await
        .expect_err("GitHub cannot post to localhost");
    assert_eq!(refused.message, "GitHub cannot reach this Firetower.");
    assert!(
        fake.seen().is_empty(),
        "nothing should have been asked of GitHub: {:?}",
        fake.seen()
    );
    assert!(state
        .db
        .hooks_of_schedule(&made.id)
        .await
        .unwrap()
        .is_empty());

    serving.abort();
}

/// **Pausing leaves the hook registered, and nothing reaches github.com.**
///
/// The specification said a person turning a trigger off removes the hook,
/// and that half of it is a defect. Three things rest on a pause being
/// Firetower-side: D18 lets a phone pause precisely because pausing writes no
/// access of any kind; `Last heard` keeps ticking because GitHub is still
/// delivering, so a paused trigger does not read as a dead one; and resuming
/// cannot fail, because it is not a re-registration.
///
/// What makes it safe is the receiver, which declines every delivery that
/// arrives — so this asserts the sentence the facts rail promises in advance
/// rather than only the absence of a call.
#[tokio::test]
async fn pausing_a_trigger_leaves_the_hook_registered_and_the_deliveries_declined() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake::default());
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);
    let (made, trigger) = proposed(&state, &principal, "On merge").await;
    turn_it_on(&state, &principal, &made.id).await.unwrap();
    let hook = state.db.hooks_of_schedule(&made.id).await.unwrap()[0]
        .hook
        .clone();
    let secret = state
        .vault
        .get(
            crate::vault::Key::of(&org_of(&state).await, crate::vault::HOOK, &hook, &owner),
            "test",
        )
        .await
        .unwrap()
        .unwrap()
        .to_string();

    let _ = super::schedules::pause_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .unwrap();

    assert!(
        fake.calls("DELETE").is_empty(),
        "a pause must write nothing to github.com, or a phone can no longer \
         do it: {:?}",
        fake.seen()
    );
    assert_eq!(
        state.db.hooks_of_schedule(&made.id).await.unwrap().len(),
        1,
        "the registration survives a pause"
    );
    assert!(
        state
            .vault
            .get(
                crate::vault::Key::of(&org_of(&state).await, crate::vault::HOOK, &hook, &owner),
                "test"
            )
            .await
            .unwrap()
            .is_some(),
        "and so does the secret, because deliveries still have to verify"
    );

    // **The sentence the facts rail promises.** GitHub keeps delivering and
    // Firetower ignores it — which is only true if the delivery verifies,
    // which is only possible if the hook and its secret are still here.
    let (status, _) = post(
        &receiver(&state),
        delivery(
            &hook,
            &secret,
            "pull_request",
            "d_one",
            &merged_into(
                "main",
                4821,
                "aabbccddeeff00112233445566778899aabbccdd",
                Utc::now(),
            ),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::ACCEPTED);
    let arrived = arrivals(&state, &trigger).await;
    assert_eq!(arrived[0].outcome, crate::api::hooks::outcome::PAUSED);
    assert_eq!(
        arrived[0].detail.as_deref(),
        Some("Nothing started. This trigger was paused.")
    );

    // **And resuming is free rather than a re-registration that can fail.**
    // The hook is already there, so nothing is asked of GitHub and the
    // payload URL a person never saw does not change under them.
    let before = fake.seen().len();
    let _ = super::schedules::resume_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .expect("turning it back on");
    assert_eq!(
        fake.seen().len(),
        before,
        "resuming asked GitHub for something: {:?}",
        fake.seen()
    );
    assert_eq!(
        state.db.hooks_of_schedule(&made.id).await.unwrap()[0].hook,
        hook,
        "the same registration, so the address GitHub posts to is unchanged"
    );

    serving.abort();
}

/// **An edit removes the hook, because an edit destroys the registration.**
///
/// The one that looks like a pause and is not. `update_schedule` reaches
/// `Db::replace_triggers`, and `schedule_trigger_hooks.trigger_id` is
/// `on delete cascade` — so after the edit there is no row left to address
/// the hook with. That is the offboarding problem in miniature, which is why
/// the removal goes ahead of the write rather than after it.
#[tokio::test]
async fn editing_a_trigger_removes_the_hook_because_the_registration_cascades() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake::default());
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);
    let (made, _) = proposed(&state, &principal, "On merge").await;
    turn_it_on(&state, &principal, &made.id).await.unwrap();

    let _ = super::schedules::update_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Json(a_schedule("On merge", weekdays_at("09:30"))),
    )
    .await
    .expect("an edit");

    assert_eq!(
        fake.calls("DELETE").len(),
        1,
        "the hook is removed while a row still names it: {:?}",
        fake.seen()
    );
    assert!(
        state
            .db
            .hooks_of_schedule(&made.id)
            .await
            .unwrap()
            .is_empty(),
        "the registration cascaded with the trigger it hung off"
    );
    assert!(
        state
            .db
            .orphaned_hooks_in(&org_of(&state).await)
            .await
            .unwrap()
            .is_empty(),
        "GitHub took the removal, so nothing is outstanding"
    );

    serving.abort();
}

/// Deleting a trigger removes the hook, **ahead of the delete that cascades
/// the registration away**.
#[tokio::test]
async fn deleting_a_trigger_removes_the_hook_first() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake::default());
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);
    let (made, _) = proposed(&state, &principal, "On merge").await;
    turn_it_on(&state, &principal, &made.id).await.unwrap();

    super::schedules::delete_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .unwrap();

    assert_eq!(
        fake.calls("DELETE").len(),
        1,
        "the hook is removed while there is still a row naming it: {:?}",
        fake.seen()
    );
    assert!(state.db.schedule(&made.id).await.unwrap().is_none());
    assert!(
        state
            .db
            .orphaned_hooks_in(&org_of(&state).await)
            .await
            .unwrap()
            .is_empty(),
        "GitHub took the removal"
    );

    serving.abort();
}

/// **When the removal fails, an `orphaned_hooks` row names what a person must
/// remove by hand.**
///
/// Best effort is what D9 asks for and what `offboarding.md` forces — a call
/// to a third party cannot be inside one transaction. The tombstone is what
/// makes it accountable rather than merely untidy, and the receiver refusing
/// hook ids it does not recognise is what keeps the orphan harmless
/// meanwhile.
#[tokio::test]
async fn a_removal_github_refuses_leaves_a_tombstone() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake {
        delete_status: 500,
        ..Default::default()
    });
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);
    let (made, _) = proposed(&state, &principal, "On merge").await;
    turn_it_on(&state, &principal, &made.id).await.unwrap();

    super::schedules::delete_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .unwrap();

    let outstanding = state
        .db
        .orphaned_hooks_in(&org_of(&state).await)
        .await
        .unwrap();
    assert_eq!(outstanding.len(), 1, "one hook is outstanding on GitHub");
    assert_eq!(outstanding[0].hook_id, 44_321);
    assert_eq!(outstanding[0].repo_id, WATCHED);
    assert_eq!(outstanding[0].repo_name, "firetower-cloud/firetower");
    assert_eq!(outstanding[0].owned_by, "admin");
    assert_eq!(
        outstanding[0].reason,
        crate::schedules::hooks::orphaned::DELETE_FAILED
    );
    // **And the registration is gone anyway**, which is what makes the orphan
    // harmless: the receiver answers a hook id it does not recognise with the
    // same generic refusal as any other, forever.
    assert!(state
        .db
        .hook_binding(&outstanding[0].hook_id.to_string())
        .await
        .unwrap()
        .is_none());

    serving.abort();
}

/// **Offboarding removes the hook before the transaction, and tombstones what
/// it could not.**
///
/// The worst ordering problem in the feature: `delete_user_in` deletes the
/// owner's secrets inside the transaction `offboard_user` commits, and the
/// same cascade takes their schedules and their triggers. After it, removing
/// the hook needs a credential *and* a registration record and neither
/// exists — so a reconciliation sweep cannot repair it by existing. The
/// tombstone has no foreign key to `users` or `schedules` precisely so the
/// cascade cannot take it.
#[tokio::test]
async fn offboarding_removes_a_hook_before_the_cascade_and_tombstones_what_it_cannot() {
    for (delete_status, outstanding) in [(204u16, 0usize), (500, 1)] {
        let (state, principal, _, _, _) = fixture().await;
        let fake = Arc::new(Fake {
            delete_status,
            ..Default::default()
        });
        let org = org_of(&state).await;

        // Somebody else, because nobody may offboard themselves.
        let (leaver, _) = state
            .accounts
            .create_user(&org, "ana", "ana@here.test", "member")
            .await
            .unwrap();
        let (_conn, serving) = faked_github(&state, leaver.id.as_str(), fake.clone()).await;
        let state = reachable(&state);
        let theirs = crate::auth::Principal {
            subject: "ana".into(),
            via: crate::auth::Via::Session,
            user: Some(leaver.clone()),
            org: Some(state.accounts.org().await.unwrap()),
        };
        let (made, _) = proposed(&state, &theirs, "Their release trigger").await;
        turn_it_on(&state, &theirs, &made.id).await.unwrap();
        assert_eq!(state.db.hooks_of_schedule(&made.id).await.unwrap().len(), 1);

        super::users::offboard_user(
            Acting(state.clone()),
            Extension(principal.clone()),
            Path(leaver.id.as_str().to_string()),
            Json(super::users::Offboarding {
                then: "remove".into(),
                destroy: everything_of(&state, leaver.id.as_str()).await,
                successors: Vec::new(),
            }),
        )
        .await
        .expect("an administrator may offboard somebody");

        // The hook was removed while the token was still alive.
        assert_eq!(
            fake.calls("DELETE").len(),
            1,
            "the removal has to happen before the transaction, because \
             afterwards there is no token and no registration row: {:?}",
            fake.seen()
        );
        // And the trigger went with them. D23 — no successor is offered, and
        // a team's release trigger dies when one person leaves.
        assert!(state.db.schedule(&made.id).await.unwrap().is_none());

        let left = state.db.orphaned_hooks_in(&org).await.unwrap();
        assert_eq!(
            left.len(),
            outstanding,
            "GitHub answered {delete_status} to the removal"
        );
        if let Some(one) = left.first() {
            assert_eq!(
                one.reason,
                crate::schedules::hooks::orphaned::OWNER_OFFBOARDED,
                "the unrecoverable one: the credential went with the commit"
            );
            assert_eq!(one.owned_by, "ana", "whose hook this was, by name");
            assert_eq!(one.hook_id, 44_321);
        }

        serving.abort();
    }
}

/// Everything somebody owns, as the offboarding screen would list it.
///
/// `offboard_user` refuses unless the list agreed to is the list that is
/// theirs, which is the point of that check — so a test has to read it the
/// same way the screen does rather than send an empty one.
async fn everything_of(state: &AppState, person: &str) -> Vec<super::access::FiledRef> {
    state
        .access
        .reach(person)
        .await
        .unwrap()
        .owns
        .into_iter()
        .map(|o| super::access::FiledRef {
            kind: o.kind,
            id: o.id,
        })
        .collect()
}

// ── the launch ─────────────────────────────────────────────────────────
//
// Delivery → claim → `launch::spawn` → `create_session_as`. **A triggered run
// is a session exactly as a scheduled one is** (D21), so what is asserted
// here is the one thing a trigger adds — a fixed labelled block of references
// in front of the prompt a person approved — and the absence of everything
// the injection control exists to keep out.

/// A schedule that can actually start, with a hook on it.
///
/// Three things are needed for a launch to get past the gate and none of them
/// is about triggers: a machine that says it has the engine, a subscription
/// with a credential, and the approval. `a_scheduled_run_is_handed_the_skills
/// _it_was_approved_with` is the shape being followed.
async fn launchable(
    state: &AppState,
    principal: &crate::auth::Principal,
    host: &Host,
    owner: &str,
    base: Option<&str>,
) -> Listening {
    says_it_has(state, host, &[(Agent::ClaudeCode, true)]).await;
    let account = a_subscription(state, owner, "a_claude", Agent::ClaudeCode).await;

    let mut new = a_schedule("On merge", weekdays_at("08:30"));
    new.account_id = Some(account);
    let made = create(state, principal, new).await.unwrap();
    let _ = super::schedules::approve_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(Default::default()),
    )
    .await
    .expect("it activates");

    listens_on(state, &made, base).await
}

/// The receiver as `lib.rs` mounts it: with the launch behind it.
fn receiver_that_launches(state: &AppState) -> axum::Router {
    crate::api::hooks::router(crate::api::hooks::Receiver {
        state: state.clone(),
        start: crate::api::hooks::launches_the_run(),
    })
}

/// The session a trigger's run ended up starting, once the spawned launch has
/// got there.
///
/// `launch::spawn` is a `tokio::spawn` and is deliberately not awaited —
/// GitHub's timeout is ten seconds and it never retries — so the run row is
/// where a test waits, exactly as `handed_to_worker` waits on a frame.
async fn session_of_run(state: &AppState, schedule: &ft_core::ScheduleId) -> ft_core::SessionId {
    for _ in 0..300 {
        let runs = runs_of(state, schedule).await;
        // **The id before the row**, which is the ordering the launch chose
        // deliberately: the session id is written onto the run before the
        // launch is attempted, so a crash mid-launch leaves a claim that can
        // be reconciled rather than an orphan nothing can ask about. So this
        // waits for the session itself.
        if let Some(session) = runs.first().and_then(|r| r.session_id.clone()) {
            if state.db.session(&session).await.unwrap().is_some() {
                return session;
            }
        }
        if let Some(stopped) = runs.iter().find(|r| r.state.is_terminal()) {
            panic!(
                "the run was stopped instead of started: {:?} {:?}",
                stopped.state, stopped.detail
            );
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("a delivery claimed a run and no session ever started");
}

/// **The demo line: a verified merged pull request becomes a running session
/// under the owner's identity, from the approved `NewSession`, with a fact
/// block composed only of identifiers.**
#[tokio::test]
async fn a_verified_merge_becomes_a_session_with_a_block_of_identifiers() {
    let _turn = crate::schedules::launch::one_cap_test_at_a_time().await;
    let (state, principal, host, ready, owner, _created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    let it = launchable(&state, &principal, &host, &owner, Some("main")).await;

    let (status, _) = post(
        &receiver_that_launches(&state),
        delivery(
            &it.hook,
            &it.secret,
            "pull_request",
            "d_one",
            &merged_into(
                "main",
                4821,
                "4f3a1c2d5e6f708192a3b4c5d6e7f8091a2b3c4d",
                Utc::now(),
            ),
        ),
    )
    .await;
    assert_eq!(
        status,
        axum::http::StatusCode::ACCEPTED,
        "the delivery is accepted when the work is handed off, never when it \
         is done: GitHub's timeout is ten seconds and it never retries"
    );

    let session = session_of_run(&state, &it.schedule.id).await;
    let row = state
        .db
        .session(&session)
        .await
        .unwrap()
        .expect("the session a merge started");

    // **Under the owner's identity**, which is the whole of what a trigger
    // being a durable authorization means.
    assert_eq!(row.owner.as_str(), owner);

    // **The approved `NewSession`, with the block in front of it.** The
    // prompt a person wrote is still there, unchanged and last.
    assert!(
        row.prompt.starts_with("A pull request was merged."),
        "the block is prepended: {:?}",
        row.prompt
    );
    assert!(
        row.prompt
            .ends_with("check every dependency for a newer version"),
        "the brief a person approved is what the agent is still being asked \
         for: {:?}",
        row.prompt
    );

    // The six references, each by its own label.
    for line in [
        "Repository: firetower-cloud/firetower",
        "Pull request: #4821",
        "Author: @ana",
        "Merged into: main at 1122334455667788990011223344556677889900",
        "Merge commit: 4f3a1c2d5e6f708192a3b4c5d6e7f8091a2b3c4d",
        "Link: https://github.com/firetower-cloud/firetower/pull/4821",
    ] {
        assert!(
            row.prompt.contains(line),
            "{line:?} is missing from {:?}",
            row.prompt
        );
    }

    // **And the exclusions, which are the point.** The payload carried all
    // three and none of them reached the agent's brief.
    for kept_out in [
        // `title` — free text, authored by anybody who can open a request.
        "Narrow the worker's retry window",
        // The head branch — naming one is the third thing an attacker
        // controls, so it is the same class as the title.
        "ana/retry-window",
    ] {
        assert!(
            !row.prompt.contains(kept_out),
            "{kept_out:?} is attacker-influenced text and it reached a prompt: {:?}",
            row.prompt
        );
    }
    assert!(
        !row.prompt.contains("{{") && !row.prompt.contains("}}"),
        "no template syntax, in any form: {:?}",
        row.prompt
    );

    // The run is the trigger's, recorded as such, and carries the key derived
    // from inside the signed body rather than a fire time.
    let run = runs_of(&state, &it.schedule.id).await.remove(0);
    assert_eq!(run.source, ft_core::schedule::RunSource::Github);
    assert_eq!(
        arrivals(&state, &it.trigger).await[0].outcome,
        crate::api::hooks::outcome::STARTED
    );
}

/// **The trigger path resolves the schedule's organisation, not the
/// installation's.**
///
/// `schedules/launch.rs` reads `AppState::installation_org` at two call sites
/// and that is wrong in a way which works perfectly in a single-organisation
/// test — a launch that resolves the installation's organisation rather than
/// the owner's. The cron fix is owed work and is not this ticket; what this
/// asserts is that the seam exists and that the trigger path goes through it.
#[tokio::test]
async fn a_schedule_next_door_resolves_its_own_organisation_and_not_the_installations() {
    let (state, _principal, host, _ready, owner) = fixture().await;
    let here = org_of(&state).await;

    // A second organisation, written the one way no request can: directly.
    // `World::next_door` does the same thing for the same reason.
    sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, 'Next Door')")
        .bind(crate::isolation::NEXT_DOOR)
        .execute(&state.db.pool().unguarded())
        .await
        .expect("a second organisation");

    // And a schedule in it. `insert_schedule` takes the organisation off the
    // handle it is written through, which is the thing being read back.
    let next_door = crate::org::Org::resolved(crate::isolation::NEXT_DOOR);
    let theirs = ft_core::ScheduleId::new();
    state
        .db
        .as_org(next_door.clone())
        .insert_schedule(
            &theirs,
            &owner,
            &owner,
            None,
            "Their release trigger",
            &serde_json::json!({ "prompt": "ship it" }),
            &serde_json::json!({}),
            false,
        )
        .await
        .expect("a schedule next door");

    // **Read through a handle that may see it**, which is what the receiver
    // hands the launch: `api::hooks::acting_for` scopes the state to the
    // organisation the hook is bound to, and the launch reads the schedule
    // through that. The process's own handle cannot see this row at all, and
    // that is the policy underneath doing its job rather than a problem here.
    let acting = state.acting_in(&next_door);
    let row = acting
        .db
        .schedule(&theirs)
        .await
        .unwrap()
        .expect("their schedule");

    let resolved = crate::schedules::launch::org_of_schedule(&acting, &row)
        .await
        .expect("the organisation the schedule names");
    assert_eq!(
        resolved.as_str(),
        next_door.as_str(),
        "the organisation is read off the schedule"
    );
    // And what the two cron call sites read instead. The sweep runs on the
    // process's own state, so for this schedule they would have resolved the
    // installation's organisation — which is the owed work the seam now has
    // somewhere to land.
    assert_ne!(
        state.installation_org().await.unwrap().as_str(),
        next_door.as_str(),
        "the two have to differ, or this test cannot fail"
    );

    // And a schedule here still answers with here, so the helper is reading
    // the row rather than always answering the second organisation.
    let ours = create(
        &state,
        &crate::auth::Principal {
            subject: "admin".into(),
            via: crate::auth::Via::Session,
            user: state.accounts.user_by_name(&here, "admin").await.unwrap(),
            org: Some(here.clone()),
        },
        a_schedule("Ours", weekdays_at("08:30")),
    )
    .await
    .unwrap();
    let ours = state.db.schedule(&ours.id).await.unwrap().unwrap();
    assert_eq!(
        crate::schedules::launch::org_of_schedule(&state, &ours)
            .await
            .unwrap()
            .as_str(),
        here.as_str()
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **The owner's authority is re-read at the gate, immediately before the
/// vault, as cron does.**
///
/// A trigger is a durable authorization and the world moves under it. The
/// sign-in paths are where `set_disabled` takes effect — it deletes
/// `user_sessions` and nothing else — so a disabled person's browser is
/// signed out while their triggers would keep firing for ever, under their
/// identity, with nothing in the launch path noticing.
///
/// The delivery is still **accepted**: it verified, and the receiver has
/// written down what arrived. What refuses is the launch, and the refusal is
/// on the run.
#[tokio::test]
async fn a_merge_is_refused_at_the_gate_when_the_owners_authority_has_gone() {
    let _turn = crate::schedules::launch::one_cap_test_at_a_time().await;
    let (state, _principal, host, ready, _owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let theirs = colleague(&state, "kevin").await;
    let owner = theirs.owner().expect("a signed-in colleague").to_string();
    let made = armed(&state, &theirs, "Their release trigger").await;
    let it = listens_on(&state, &made, Some("main")).await;

    state
        .accounts
        .set_disabled(
            &org_of(&state).await,
            &ft_core::UserId::from_stored(owner.clone()),
            true,
        )
        .await
        .expect("an administrator may switch somebody off");

    let (status, _) = post(
        &receiver_that_launches(&state),
        delivery(
            &it.hook,
            &it.secret,
            "pull_request",
            "d_one",
            &merged_into(
                "main",
                4821,
                "aabbccddeeff00112233445566778899aabbccdd",
                Utc::now(),
            ),
        ),
    )
    .await;
    assert_eq!(
        status,
        axum::http::StatusCode::ACCEPTED,
        "the delivery verified; what refused is the launch"
    );

    let run = settled_run(&state, &it.schedule.id).await;
    assert_eq!(run.state, ScheduleRunState::Refused);
    assert!(
        run.detail
            .as_deref()
            .unwrap_or_default()
            .contains("disabled"),
        "{:?}",
        run.detail
    );
    // Not a streak — a stop. And it pauses, so re-enabling the person does
    // not silently re-arm the trigger.
    assert!(
        !state
            .db
            .schedule(&it.schedule.id)
            .await
            .unwrap()
            .unwrap()
            .active,
        "a disabled owner stops the schedule rather than counting against it"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// The run a delivery ended at, once it has stopped.
async fn settled_run(
    state: &AppState,
    schedule: &ft_core::ScheduleId,
) -> ft_core::schedule::ScheduleRun {
    for _ in 0..300 {
        if let Some(run) = runs_of(state, schedule)
            .await
            .into_iter()
            .find(|r| r.state.is_terminal())
        {
            return run;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("a delivery claimed a run and it never settled");
}

/// **A trigger an edit left unapproved says it is waiting for you, not that
/// somebody paused it.**
///
/// The state that is easiest to be in and hardest to see. An edit clears the
/// approval and turns the schedule off — and the hook stays registered,
/// because an edit is not a person taking the trigger off GitHub by hand, so
/// GitHub keeps delivering and every merge is declined. A row saying it was
/// paused sends somebody looking for a switch they did not touch.
#[tokio::test]
async fn a_merge_into_a_trigger_nobody_has_approved_says_it_is_waiting() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;

    // Clear the approval the way the product does. The trigger and its hook
    // survive: `update_schedule` removes the hook on github.com, so this
    // writes the row back as the state somebody is actually left in — a hook
    // registered against a trigger nobody has approved.
    state
        .db
        .set_schedule_active(&it.schedule.id, false, None)
        .await
        .unwrap();
    sqlx::query("UPDATE schedules SET approved_at = NULL WHERE id = $1")
        .bind(it.schedule.id.as_str())
        .execute(&state.db.pool().unguarded())
        .await
        .expect("an edit clears the approval");

    let (status, _) = post(
        &receiver(&state),
        delivery(
            &it.hook,
            &it.secret,
            "pull_request",
            "d_one",
            &merged_into(
                "main",
                4821,
                "aabbccddeeff00112233445566778899aabbccdd",
                Utc::now(),
            ),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::ACCEPTED);

    let arrived = arrivals(&state, &it.trigger).await;
    assert_eq!(arrived[0].outcome, crate::api::hooks::outcome::NOT_APPROVED);
    assert_eq!(
        arrived[0].detail.as_deref(),
        Some("Nothing started. This trigger is waiting for you to turn it on.")
    );
    assert_ne!(
        arrived[0].outcome,
        crate::api::hooks::outcome::PAUSED,
        "nobody switched anything off, and saying they did is the whole of \
         what this distinction is for"
    );
}

/// **An edit between the claim and the launch says the trigger was edited**,
/// rather than that nobody approved it.
///
/// The window `trg-run-superseded` is written about, and it is the one place
/// this distinction is the launch path's rather than the receiver's: the claim
/// succeeded against the revision that was current, and gate 0 is what reads
/// the schedule again immediately before the vault.
#[tokio::test]
async fn a_merge_edited_while_it_waited_to_run_says_so_rather_than_unapproved() {
    let _turn = crate::schedules::launch::one_cap_test_at_a_time().await;
    let (state, principal, host, ready, owner) = fixture().await;
    ready.store(true, Ordering::SeqCst);
    let it = launchable(&state, &principal, &host, &owner, Some("main")).await;

    // A claimed delivery, exactly as the receiver leaves one.
    let watching = crate::schedules::github::Watching::of(
        &state.db.triggers_of(&it.schedule.id).await.unwrap()[0].config,
    )
    .expect("the trigger's configuration");
    let row = state.db.schedule(&it.schedule.id).await.unwrap().unwrap();
    let claim = state
        .db
        .claim_delivery(
            &ft_core::ScheduleRunId::new(),
            &it.schedule.id,
            Some(&it.trigger),
            "pull_request_merged:4821:aabbccddeeff00112233445566778899aabbccdd",
            row.revision,
            "github",
        )
        .await
        .unwrap();
    let run = match claim {
        crate::db::Admitted::Claimed(run) => run,
        other => panic!("the delivery did not claim a run: {other:?}"),
    };

    // And then an edit lands, which is what bumps the revision.
    sqlx::query("UPDATE schedules SET revision = revision + 1 WHERE id = $1")
        .bind(it.schedule.id.as_str())
        .execute(&state.db.pool().unguarded())
        .await
        .expect("an edit between the claim and the launch");

    let merged = match crate::schedules::github::Delivered::of(&merged_into(
        "main",
        4821,
        "aabbccddeeff00112233445566778899aabbccdd",
        Utc::now(),
    )) {
        crate::schedules::github::Delivered::Merged(it) => it,
        other => panic!("not a merge: {other:?}"),
    };
    let facts = crate::schedules::facts::Facts::of(&watching, &merged, "https://github.com")
        .expect("the references");

    crate::schedules::launch::start(
        &state,
        &row,
        &run,
        crate::schedules::launch::Why::Delivery(std::sync::Arc::new(facts)),
    )
    .await
    .expect("a refusal is an outcome");

    let settled = runs_of(&state, &it.schedule.id)
        .await
        .into_iter()
        .find(|r| r.state.is_terminal())
        .expect("it was recorded");
    assert_eq!(settled.state, ScheduleRunState::Refused);
    assert_eq!(
        settled.detail.as_deref(),
        Some(
            "Refused. Nothing started. This trigger was edited while this merge was waiting to \
             run."
        ),
        "the sheet's sentence for this window, not the one about nobody approving it"
    );

    state.fleet.stop_supervising(&host.id).await;
}

// ── T2: the tagged union, and the cause a request names ────────────────

/// A request that watches a repository.
fn a_trigger(name: &str, base: Option<&str>) -> super::schedules::NewSchedule {
    serde_json::from_value(serde_json::json!({
        "name": name,
        "prompt": "read the diff and add a changelog entry for anything user-visible",
        "github": {
            "repo": "firetower-cloud/firetower",
            "base": base,
            "event": "pullRequestMerged",
        },
    }))
    .unwrap()
}

/// The GitHub half of a `Trigger`, for a test that is about it.
fn github_arm(trigger: &ft_core::schedule::Trigger) -> &ft_core::schedule::Trigger {
    assert!(
        matches!(trigger, ft_core::schedule::Trigger::Github { .. }),
        "this schedule's cause is not a repository: {trigger:?}"
    );
    trigger
}

/// **The cron arm is frozen, and this is what says so if somebody touches
/// it.**
///
/// `api/openapi.json` is additive-only against the merge base and
/// `additive-only.mjs` flattens across `oneOf`, so the union survives the
/// contract gate only while the cron arm still carries every field at its
/// current path. The gate catches it in CI; this catches it in the suite,
/// with the reason beside the assertion.
#[test]
fn the_cron_arm_still_carries_every_field_it_did() {
    let drawn = ft_core::schedule::Trigger::Cron {
        id: ft_core::TriggerId::new(),
        cadence: Cadence::Weekdays { at: "08:30".into() },
        timezone: "Europe/Paris".into(),
        enabled: true,
        expr: "30 8 * * 1-5".into(),
        reads: "Every weekday at 08:30".into(),
        next_fires: Vec::new(),
        next_fire_at: None,
    };
    let json = serde_json::to_value(&drawn).unwrap();
    for field in [
        "kind",
        "id",
        "enabled",
        "cadence",
        "timezone",
        "expr",
        "reads",
        "nextFires",
        "nextFireAt",
    ] {
        assert!(
            json.get(field).is_some(),
            "{field} is what a client already reads, at this exact path: {json}"
        );
    }
    assert_eq!(json["kind"], serde_json::json!("cron"));
}

/// **A GitHub trigger is created through the API, and reads back as one.**
///
/// The repository crosses the wire as a name and is stored as the numeric id
/// GitHub answered, because that is what a hook is addressed by and what a
/// rename does not change. Nothing is registered: registration is the
/// turn-on, which is the only seam.
#[tokio::test]
async fn a_github_trigger_is_created_by_naming_a_repository() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake::default());
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);

    let made = create(&state, &principal, a_trigger("Changelog", Some("main")))
        .await
        .expect("a trigger a person wrote");

    assert_eq!(made.triggers.len(), 1);
    match github_arm(&made.triggers[0]) {
        ft_core::schedule::Trigger::Github {
            repo,
            base,
            hook,
            reads,
            says,
            event,
            ..
        } => {
            assert_eq!(repo.id, WATCHED, "the id GitHub answered, not a name");
            assert_eq!(repo.name, "firetower-cloud/firetower");
            assert_eq!(base.as_deref(), Some("main"));
            assert!(
                hook.is_none(),
                "created and never turned on has no hook, which is a resting state"
            );
            assert_eq!(
                reads,
                "firetower-cloud/firetower, when a pull request is merged into main"
            );
            assert_eq!(
                says,
                "When a pull request is merged into main of firetower-cloud/firetower."
            );
            assert_eq!(*event, ft_core::schedule::TriggerEvent::PullRequestMerged);
        }
        other => panic!("{other:?}"),
    }

    // Nothing was registered, and the one call to the host was the read that
    // turned the name into an id.
    assert!(fake.calls("POST").is_empty(), "{:?}", fake.seen());
    assert_eq!(fake.calls("GET").len(), 1, "{:?}", fake.seen());
    assert!(!made.active, "creating is inert, whoever asked");

    serving.abort();
}

/// **Editing a GitHub trigger leaves it a GitHub trigger.**
///
/// It did not. `write_one` wrote `kind_name(TriggerKind::Cron)`
/// unconditionally, which was invisible while a cron was the only kind: an
/// edit replaced a trigger that watched a repository with a clock compiled
/// from the cadence the request had to carry, so the row quietly stopped
/// watching anything and started firing at 08:30 instead. `replace_triggers`
/// is what made it silent — the row it replaces is gone before the insert.
#[tokio::test]
async fn editing_a_github_trigger_leaves_it_watching_a_repository() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake::default());
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);

    let made = create(&state, &principal, a_trigger("Changelog", Some("main")))
        .await
        .unwrap();

    let Json(edited) = super::schedules::update_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Json(a_trigger("Changelog", Some("release/0.78"))),
    )
    .await
    .expect("an edit");

    match github_arm(&edited.triggers[0]) {
        ft_core::schedule::Trigger::Github { base, reads, .. } => {
            assert_eq!(base.as_deref(), Some("release/0.78"), "the edit landed");
            assert!(
                reads.ends_with("merged into release/0.78"),
                "and the server's sentence moved with it: {reads}"
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(
        state
            .db
            .schedules_due(Utc::now(), 20)
            .await
            .unwrap()
            .is_empty(),
        "nothing acquired a clock"
    );

    serving.abort();
}

/// **Exactly one cause, refused in both directions.**
///
/// Neither is an incomplete form. Both is the one that matters: a client
/// sending a stale `cadence` beside a new `github` is how an edit would
/// convert a trigger into a clock without anybody asking for it, which is the
/// defect above wearing a different hat.
#[tokio::test]
async fn a_schedule_runs_on_a_clock_or_on_a_repository_and_not_both() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake::default());
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);

    let mut both = a_trigger("Both", Some("main"));
    both.cadence = Some(weekdays_at("08:30"));
    both.timezone = Some("Europe/Paris".into());
    let refused = create(&state, &principal, both)
        .await
        .expect_err("not both");
    assert!(matches!(refused.code, ErrorCode::InvalidRequest));
    assert!(refused.message.contains("not both"), "{}", refused.message);

    let mut neither = a_trigger("Neither", Some("main"));
    neither.github = None;
    let refused = create(&state, &principal, neither)
        .await
        .expect_err("not neither");
    assert!(matches!(refused.code, ErrorCode::InvalidRequest));
    assert!(
        refused.message.contains("something to start it"),
        "{}",
        refused.message
    );

    // And a cadence with no zone, which used to be unreachable because both
    // were required.
    let mut nozone = a_schedule("No zone", weekdays_at("08:30"));
    nozone.timezone = None;
    let refused = create(&state, &principal, nozone)
        .await
        .expect_err("nine o'clock whose?");
    assert!(refused.message.contains("time zone"), "{}", refused.message);

    serving.abort();
}

/// **A repository GitHub will not identify creates nothing**, and the
/// sentence says so.
///
/// `Nothing was created.` is true here and only here on the create path: this
/// refusal happens before the insert. The same refusal after a create — from
/// the hook registration a turn-on does — leaves a draft, and discarding it
/// is the client's.
#[tokio::test]
async fn a_repository_github_cannot_identify_creates_nothing() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake {
        identify_status: 404,
        ..Default::default()
    });
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);

    let refused = create(&state, &principal, a_trigger("Gone", Some("main")))
        .await
        .expect_err("nothing to watch");
    assert_eq!(
        refused.message,
        "firetower-cloud/firetower no longer exists on GitHub."
    );
    assert!(
        state
            .db
            .schedules_of(principal.owner().unwrap())
            .await
            .unwrap()
            .is_empty(),
        "nothing was created, which is what the sentence promises"
    );

    serving.abort();
}

/// **The read-back is the server's, for a repository as for a clock.**
///
/// The sheet draws a sentence while somebody is still typing, and it must not
/// compose one itself: the row, the page and this read-back are one sentence
/// with one author.
#[tokio::test]
async fn the_sheet_reads_a_repository_back_without_asking_github() {
    let (state, principal, _, _, _) = fixture().await;

    let Json(named) = super::schedules::read_cadence(
        State(state.clone()),
        Extension(principal.clone()),
        Json(
            serde_json::from_value(serde_json::json!({
                "github": { "repo": "firetower-cloud/firetower", "base": "main", "event": "pullRequestMerged" }
            }))
            .unwrap(),
        ),
    )
    .await
    .expect("a read-back");
    assert_eq!(
        named.reads,
        "When a pull request is merged into main of firetower-cloud/firetower."
    );
    assert_eq!(named.expr, "", "a repository compiles to nothing");
    assert!(named.next_fires.is_empty(), "a merge is not an occurrence");

    let Json(any) = super::schedules::read_cadence(
        State(state.clone()),
        Extension(principal.clone()),
        Json(
            serde_json::from_value(serde_json::json!({
                "github": { "repo": "firetower-cloud/firetower", "event": "pullRequestMerged" }
            }))
            .unwrap(),
        ),
    )
    .await
    .expect("a read-back with no branch");
    assert_eq!(
        any.reads,
        "When a pull request is merged into any branch of firetower-cloud/firetower."
    );
}

/// **What arrived reads a decline through the run, not off the delivery.**
///
/// A delivery that was admitted says `started` whatever became of the run, so
/// a run the capacity gate refused has a delivery row claiming it started.
/// The run is the only honest answer to "and what did it do".
#[tokio::test]
async fn what_arrived_reads_the_outcome_through_the_run() {
    let (state, principal, _, _, owner) = fixture().await;
    // A host the owner is signed in to, which is what the row's link is built
    // against. Without one there is no link — the number stands alone, which
    // is the honest degradation for somebody who has signed out of GitHub.
    let fake = Arc::new(Fake::default());
    let (conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let (made, trigger) = proposed(&state, &principal, "On merge").await;

    // A run that was claimed and then refused for room, which is the case the
    // delivery row cannot describe.
    let run = ft_core::ScheduleRunId::new();
    // The derived key's real shape, because the row's only identifier is
    // parsed back out of it.
    const KEY: &str = "pull_request_merged:4830:9c21f0e8d7c6b5a4938271605f4e3d2c1b0a9988";
    // Approved through `Db` rather than the route, because the route
    // registers a hook and this test is about the screen rather than about
    // the host.
    let revision = state.db.schedule(&made.id).await.unwrap().unwrap().revision;
    assert!(state
        .db
        .approve_schedule(
            &made.id,
            principal.owner().unwrap(),
            revision,
            Some(&the_owners_subscription(&state, principal.owner().unwrap()).await),
        )
        .await
        .unwrap());
    state
        .db
        .set_schedule_active(&made.id, true, None)
        .await
        .unwrap();
    match state
        .db
        .claim_delivery(&run, &made.id, Some(&trigger), KEY, revision, "github")
        .await
        .unwrap()
    {
        crate::db::Admitted::Claimed(_) => {}
        other => panic!("the claim was not taken: {other:?}"),
    }
    state
        .db
        .settle_run(
            &run,
            "refused",
            None,
            Some(
                "Refused. Nothing started. There was no room on wren, and this merge will not be \
                 picked up later.",
            ),
            None,
            Some("NoCapacity"),
            false,
        )
        .await
        .unwrap();
    // A registration for the delivery row to hang from, which is what
    // `trigger_deliveries.hook_id` references.
    let hook = format!("hk_{}", ulid::Ulid::new().to_string().to_lowercase());
    state
        .db
        // The built-in GitHub, which is the host the fixtures' repository is
        // on and the one a delete would be addressed at.
        .register_hook(&hook, &trigger, 44_321, "github")
        .await
        .unwrap();
    state
        .db
        .record_delivery(
            &ft_core::TriggerDeliveryId::new(),
            &trigger,
            &hook,
            "d-1",
            "pull_request",
            Some(KEY),
            Some(&run),
            "started",
            None,
        )
        .await
        .unwrap();

    let Json(page) = super::schedules::schedule_deliveries(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(serde_json::from_value(serde_json::json!({})).unwrap()),
    )
    .await
    .unwrap();

    assert_eq!(page.total, 1);
    let row = &page.deliveries[0];
    assert_eq!(row.outcome, "started", "the delivery was admitted");
    assert_eq!(row.number, Some(4830), "the number, out of the derived key");
    assert_eq!(
        row.url.as_deref(),
        Some(
            format!(
                "{}/firetower-cloud/firetower/pull/4830",
                conn.base_url.trim_end_matches('/')
            )
            .as_str()
        ),
        "a link built from the configured repository and the host the hook is on"
    );
    // **No payload reaches this row, and that is the constraint.** The record
    // of what arrived stores no title, no branch and no author login, so
    // there is nothing here for a screen to draw one from.
    let drawn = serde_json::to_string(row).unwrap();
    for absent in ["title", "head", "login", "author"] {
        assert!(!drawn.contains(absent), "{absent} in {drawn}");
    }
    let run = row.run.as_ref().expect("and it names the run it started");
    assert_eq!(run.state, ft_core::schedule::ScheduleRunState::Refused);
    assert!(
        run.detail
            .as_deref()
            .unwrap_or_default()
            .contains("no room"),
        "the sentence a person reads is the run's"
    );

    // And the `Started` filter is about the delivery's own word, which is
    // what the screen's three filters mean.
    let Json(nothing) = super::schedules::schedule_deliveries(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
        Query(serde_json::from_value(serde_json::json!({ "only": "nothing" })).unwrap()),
    )
    .await
    .unwrap();
    assert_eq!(nothing.total, 0);
    assert!(nothing.deliveries.is_empty());

    serving.abort();
}

/// **A trigger says when the host last proved it is listening, and never an
/// address.**
///
/// Listening is proven rather than asserted: null is registered and never
/// heard from, which is a different state from listening and waiting. And
/// nothing a client is handed carries the payload URL or the secret, in this
/// state or any other.
#[tokio::test]
async fn a_trigger_reports_when_the_host_last_spoke_and_no_address() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake::default());
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);
    let (made, _) = proposed(&state, &principal, "On merge").await;

    let Json(before) = super::schedules::one_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .unwrap();
    match github_arm(&before.triggers[0]) {
        ft_core::schedule::Trigger::Github { hook, .. } => {
            assert!(hook.is_none(), "never turned on, so no registration")
        }
        other => panic!("{other:?}"),
    }

    turn_it_on(&state, &principal, &made.id).await.unwrap();
    let Json(on) = super::schedules::one_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .unwrap();
    let hook = match github_arm(&on.triggers[0]) {
        ft_core::schedule::Trigger::Github { hook, .. } => hook.clone().expect("a registration"),
        other => panic!("{other:?}"),
    };
    assert!(
        hook.listening_at.is_none(),
        "GitHub has not come back yet, which is `Not listening.` and not a failure"
    );

    // Nothing in the whole response is the address GitHub posts to, or the
    // secret, or Firetower's own id for the registration — which is the
    // address's path segment.
    let drawn = serde_json::to_string(&on).unwrap();
    let registered = &state.db.hooks_of_schedule(&made.id).await.unwrap()[0];
    assert!(!drawn.contains(&registered.hook), "{drawn}");
    assert!(!drawn.contains("/hooks/github/"), "{drawn}");
    assert!(!drawn.contains("ft.acme.test"), "{drawn}");

    serving.abort();
}

/// **The dead end is met on the way in, and it names the address it looked
/// at.**
///
/// No payload URL in any state, including this one: showing the address with
/// a Copy button is the one honest-looking escape hatch, and if GitHub cannot
/// reach it then pasting it somewhere does not make it reachable.
#[tokio::test]
async fn reachability_names_the_address_and_never_a_payload_url() {
    let (state, principal, _, _, _) = fixture().await;

    let Json(dead) =
        super::schedules::trigger_reachability(Acting(state.clone()), Extension(principal.clone()))
            .await
            .unwrap();
    assert!(
        !dead.reachable,
        "the fixture answers on loopback, which GitHub refuses outright"
    );
    assert_eq!(dead.address, state.api_url.to_string());
    assert!(!dead.address.contains("/hooks/"), "{}", dead.address);

    let out = reachable(&state);
    let Json(live) =
        super::schedules::trigger_reachability(Acting(out.clone()), Extension(principal.clone()))
            .await
            .unwrap();
    assert!(live.reachable);
    assert!(!live.address.contains("/hooks/"), "{}", live.address);
}

/// **`Check again` asks the host and writes nothing.**
///
/// The whole of pass one's health story, and somebody has to press it. A hook
/// GitHub does not have is not forgotten here: the row is what makes the hook
/// addressable, and the way out of that state is `Delete trigger`.
#[tokio::test]
async fn check_again_asks_the_host_and_changes_nothing_here() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake::default());
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);
    let (made, _) = proposed(&state, &principal, "On merge").await;
    turn_it_on(&state, &principal, &made.id).await.unwrap();
    let registered = state.db.hooks_of_schedule(&made.id).await.unwrap()[0]
        .hook
        .clone();

    let Json(found) = super::schedules::check_hook(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .unwrap();
    assert!(found.found);

    // And when GitHub has forgotten it, the row is still here for the
    // sentence to be about and for `Delete trigger` to act on.
    fake.hook_read_status
        .store(404, std::sync::atomic::Ordering::Relaxed);
    let Json(missing) = super::schedules::check_hook(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .unwrap();
    assert!(!missing.found);
    assert_eq!(
        state.db.hooks_of_schedule(&made.id).await.unwrap()[0].hook,
        registered,
        "nothing was forgotten: the row is what makes the hook addressable"
    );

    serving.abort();
}

// ── what the security review found ─────────────────────────────────────

/// **A delivery launches the revision it was admitted under, not the one the
/// launch happens to read.**
///
/// The sharpest of the five findings, and it survived the first round because
/// the test that looked like it covered this window handed the old row
/// straight to `launch::start`. The production hand-off does not: it
/// *re-reads* the schedule, so a gate comparing the re-read against itself
/// cannot fail, and an edit plus a reapproval landing in between would start
/// the new revision while carrying the old one's references — a session
/// against a configuration its delivery was never approved for.
///
/// So this goes through `from_a_delivery` with both halves: the edit that
/// bumps the revision **and** the reapproval that makes the new one live.
/// Without the reapproval the gate refuses on approval and the revision check
/// is never reached, which is how a half-written version of this test passes
/// against the bug.
#[tokio::test]
async fn a_delivery_edited_and_reapproved_before_the_launch_does_not_run_the_new_revision() {
    let _turn = crate::schedules::launch::one_cap_test_at_a_time().await;
    let (state, principal, host, ready, owner, created, _frames) = frames_fixture().await;
    ready.store(true, Ordering::SeqCst);
    let it = launchable(&state, &principal, &host, &owner, Some("main")).await;

    let claimed = state.db.schedule(&it.schedule.id).await.unwrap().unwrap();
    let run = match state
        .db
        .claim_delivery(
            &ft_core::ScheduleRunId::new(),
            &it.schedule.id,
            Some(&it.trigger),
            "pull_request_merged:4821:aabbccddeeff00112233445566778899aabbccdd",
            claimed.revision,
            "github",
        )
        .await
        .unwrap()
    {
        crate::db::Admitted::Claimed(run) => run,
        other => panic!("the delivery did not claim a run: {other:?}"),
    };

    // **An edit and a reapproval**, which is the pair that makes the window
    // real. The edit bumps the revision and clears the approval; the
    // reapproval makes the *new* revision live, so every gate except the
    // revision check passes.
    sqlx::query("UPDATE schedules SET revision = revision + 1, approved_at = NULL WHERE id = $1")
        .bind(it.schedule.id.as_str())
        .execute(&state.db.pool().unguarded())
        .await
        .expect("an edit");
    sqlx::query("UPDATE schedules SET approved_at = now(), active = true WHERE id = $1")
        .bind(it.schedule.id.as_str())
        .execute(&state.db.pool().unguarded())
        .await
        .expect("and somebody approving what it says now");
    let now = state.db.schedule(&it.schedule.id).await.unwrap().unwrap();
    assert_eq!(
        now.revision,
        claimed.revision + 1,
        "the premise: the row has moved on from the claim"
    );
    assert!(
        now.approved_at.is_some() && now.active,
        "and is live again, or this test is about approval rather than about \
         the revision"
    );

    let watching = crate::schedules::github::Watching::of(
        &state.db.triggers_of(&it.schedule.id).await.unwrap()[0].config,
    )
    .expect("the trigger's configuration");
    let merged = match crate::schedules::github::Delivered::of(&merged_into(
        "main",
        4821,
        "aabbccddeeff00112233445566778899aabbccdd",
        Utc::now(),
    )) {
        crate::schedules::github::Delivered::Merged(it) => it,
        other => panic!("not a merge: {other:?}"),
    };

    // **Through the production hand-off.** `api::hooks::launches_the_run` is
    // a one-line wrapper around this, so what is exercised is the path
    // `lib.rs` mounts.
    crate::schedules::launch::from_a_delivery(crate::api::hooks::Starting {
        state: state.clone(),
        schedule: it.schedule.id.clone(),
        trigger: it.trigger.clone(),
        run: run.clone(),
        revision: claimed.revision,
        owner: owner.clone(),
        connection_id: Some("github".into()),
        watching,
        merged,
    })
    .await
    .expect("handing off is not where this refuses");

    let settled = settled_run(&state, &it.schedule.id).await;
    assert_eq!(settled.state, ScheduleRunState::Refused);
    assert_eq!(
        settled.detail.as_deref(),
        Some(
            "Refused. Nothing started. This trigger was edited while this merge was waiting to \
             run."
        ),
        "the delivery was admitted under one revision and the row is at another"
    );
    assert!(
        created.lock().unwrap().is_empty(),
        "a workspace was made for a revision this delivery was never approved \
         for, which is the whole of the finding"
    );

    state.fleet.stop_supervising(&host.id).await;
}

/// **A removal is addressed at the host the registration recorded.**
///
/// And the sharper half, which is what makes it a security finding rather
/// than a cosmetic one: `DELETE /repos/{slug}/hooks/{id}` against the wrong
/// GitHub answers **404**, and best effort reads a 404 as success — so the
/// hook posts forever *and* no tombstone is written. Both halves of the
/// guarantee fail at once, on a path that reports success.
#[tokio::test]
async fn a_removal_goes_to_the_github_the_hook_was_registered_on() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake::default());
    let (conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);
    let (made, _) = proposed(&state, &principal, "On merge").await;
    turn_it_on(&state, &principal, &made.id).await.unwrap();

    // The registration records which host it went to, rather than leaving a
    // later removal to re-derive one.
    let registered = state.db.hooks_of_schedule(&made.id).await.unwrap();
    assert_eq!(
        registered[0].connection_id.as_deref(),
        Some(conn.id.as_str()),
        "the host is bound at registration"
    );

    // A second GitHub, authorized *after* the hook was made — which is the
    // state that used to change the answer. Nothing about this hook has
    // changed, so the removal must still go to the first host.
    let elsewhere = Arc::new(Fake::default());
    let (_other, other_serving) = faked_github(&state, &owner, elsewhere.clone()).await;

    super::schedules::delete_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .unwrap();

    assert_eq!(
        fake.calls("DELETE").len(),
        1,
        "the removal went to the host the registration names: {:?}",
        fake.seen()
    );
    assert!(
        elsewhere.calls("DELETE").is_empty(),
        "a hook on one GitHub was deleted against another, which answers 404 \
         — read as success, leaving the hook posting forever: {:?}",
        elsewhere.seen()
    );
    assert!(
        state
            .db
            .orphaned_hooks_in(&org_of(&state).await)
            .await
            .unwrap()
            .is_empty(),
        "and the right host took it, so nothing is outstanding"
    );

    serving.abort();
    other_serving.abort();
}

/// **A tombstone that cannot be written stops the deletion.**
///
/// Best effort is about the host and never about the record. A hook left on
/// github.com is tolerable — the receiver answers an id it does not recognise
/// with the same generic refusal, forever — and a hook left there with *no
/// record of it* is not, because the write that follows destroys the only
/// thing that could address it. Logging and carrying on chooses that outcome
/// silently, which is what this used to do.
#[tokio::test]
async fn a_deletion_refuses_when_the_tombstone_cannot_be_written() {
    let (state, principal, _, _, owner) = fixture().await;
    let fake = Arc::new(Fake {
        delete_status: 500,
        ..Default::default()
    });
    let (_conn, serving) = faked_github(&state, &owner, fake.clone()).await;
    let state = reachable(&state);
    let (made, _) = proposed(&state, &principal, "On merge").await;
    turn_it_on(&state, &principal, &made.id).await.unwrap();

    // The one way to make the tombstone itself fail that is not a lie about
    // the code: take the table away. A reviewer should read this as "the
    // insert failed", which is the only thing the code can tell.
    sqlx::query("ALTER TABLE orphaned_hooks RENAME TO orphaned_hooks_gone")
        .execute(&state.db.pool().unguarded())
        .await
        .expect("the tombstone's table, taken away");

    let refused = super::schedules::delete_schedule(
        Acting(state.clone()),
        Extension(principal.clone()),
        Path(made.id.as_str().to_string()),
    )
    .await
    .expect_err("a hook that cannot be accounted for stops the deletion");
    assert_eq!(
        refused.message,
        "Firetower could not remove a hook from GitHub, and could not record that it is still \
         there. Nothing was changed. Try again."
    );

    // **And the schedule is still here**, which is the point: the row that
    // names the hook is the only way back to it.
    assert!(
        state.db.schedule(&made.id).await.unwrap().is_some(),
        "the deletion proceeded over a hook nothing can account for"
    );

    sqlx::query("ALTER TABLE orphaned_hooks_gone RENAME TO orphaned_hooks")
        .execute(&state.db.pool().unguarded())
        .await
        .unwrap();
    serving.abort();
}

/// **The wrong-branch decline keeps no payload text.**
///
/// `20261214120000_the_claim_becomes_two_claims.sql` names `detail` as "the
/// back door the no-payload rule has to cover too", and the two-branch
/// sentence walked straight through it: the branch a merge landed on is
/// payload, and validating it as a git ref answered injection while saying
/// nothing about retention. What is left is the trigger's own configured
/// branch, which a person typed.
#[tokio::test]
async fn a_wrong_branch_decline_names_the_watched_branch_and_keeps_no_payload() {
    let (state, principal, _, _, _) = fixture().await;
    let it = listening(&state, &principal, "On merge", Some("main")).await;

    let (status, _) = post(
        &receiver(&state),
        delivery(
            &it.hook,
            &it.secret,
            "pull_request",
            "d_one",
            &merged_into(
                "release/2026-12",
                4821,
                "aabbccddeeff00112233445566778899aabbccdd",
                Utc::now(),
            ),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::ACCEPTED);

    let arrived = arrivals(&state, &it.trigger).await;
    assert_eq!(arrived[0].outcome, crate::api::hooks::outcome::OTHER_BRANCH);
    assert_eq!(
        arrived[0].detail.as_deref(),
        Some("Nothing started. It did not merge into main.")
    );

    // **Nothing of the payload is in the row**, by column rather than by
    // reading the sentence: the branch it did land on is the value that used
    // to be retained here.
    let stored: Vec<String> = sqlx::query_scalar(
        "SELECT coalesce(detail, '') || ' ' || coalesce(dedupe_key, '') || ' ' || event
           FROM trigger_deliveries WHERE trigger_id = $1",
    )
    .bind(it.trigger.as_str())
    .fetch_all(&state.db.pool().unguarded())
    .await
    .unwrap();
    for row in &stored {
        assert!(
            !row.contains("release/2026-12"),
            "the branch the merge landed on is payload text and it is in the \
             delivery row: {row}"
        );
    }
}

/// **Every combination of off and unapproved, and which sentence each gets.**
///
/// The desktop reported that a trigger which is both unapproved *and* off
/// reports the paused sentence. It does not — but "it does not" from reading
/// three `match` arms is exactly the kind of claim that is wrong once, so
/// this is the table instead. All four combinations, through the receiver,
/// with the sentence asserted rather than the variant.
///
/// The precedence is **unapproved before off**, and the reason is which
/// sentence a person can act on: somebody who has not approved what a trigger
/// says now has to go and read it, whether or not its switch is also off,
/// and telling them they paused it sends them looking for a switch they did
/// not touch. Off-and-approved is the only combination that is genuinely
/// about the switch.
#[tokio::test]
async fn which_sentence_a_trigger_that_will_not_run_gets_is_the_cause_a_person_can_act_on() {
    for (active, approved, outcome, said) in [
        (
            false,
            true,
            crate::api::hooks::outcome::PAUSED,
            "Nothing started. This trigger was paused.",
        ),
        (
            true,
            false,
            crate::api::hooks::outcome::NOT_APPROVED,
            "Nothing started. This trigger is waiting for you to turn it on.",
        ),
        // **The pair the desktop asked about.** Unapproved wins.
        (
            false,
            false,
            crate::api::hooks::outcome::NOT_APPROVED,
            "Nothing started. This trigger is waiting for you to turn it on.",
        ),
    ] {
        let (state, principal, _, _, _) = fixture().await;
        let it = listening(&state, &principal, "On merge", Some("main")).await;

        sqlx::query("UPDATE schedules SET active = $2, approved_at = $3 WHERE id = $1")
            .bind(it.schedule.id.as_str())
            .bind(active)
            .bind(approved.then(Utc::now))
            .execute(&state.db.pool().unguarded())
            .await
            .expect("the state under test");

        let (status, _) = post(
            &receiver(&state),
            delivery(
                &it.hook,
                &it.secret,
                "pull_request",
                "d_one",
                &merged_into(
                    "main",
                    4821,
                    "aabbccddeeff00112233445566778899aabbccdd",
                    Utc::now(),
                ),
            ),
        )
        .await;
        assert_eq!(status, axum::http::StatusCode::ACCEPTED);

        let arrived = arrivals(&state, &it.trigger).await;
        assert_eq!(
            (arrived[0].outcome.as_str(), arrived[0].detail.as_deref()),
            (outcome, Some(said)),
            "active = {active}, approved = {approved}"
        );
    }

    // And the fourth combination is not a decline at all: live and approved
    // claims a run, which `a_signed_merge_claims_one_run` is about. Named
    // here so the table reads as four cases rather than three.
}

/// **And the same precedence inside the claim**, which is the other place the
/// three sub-cases are decided.
///
/// `Db::stalled` answers after the claim has already been lost, so there is
/// no race left to run and the answer is a read. Four states, asked directly,
/// because the race that reaches this through the receiver is milliseconds
/// wide and a table is what makes the ordering reviewable.
#[tokio::test]
async fn the_claim_names_which_of_the_three_it_lost_to() {
    let (state, principal, _, _, _) = fixture().await;
    let made = armed(&state, &principal, "On a clock").await;
    let at = state.db.schedule(&made.id).await.unwrap().unwrap().revision;

    for (active, approved, revision, expected) in [
        (false, true, at, crate::db::Stalled::SwitchedOff),
        (true, false, at, crate::db::Stalled::NotApproved),
        // Unapproved wins over off, as it does in the receiver.
        (false, false, at, crate::db::Stalled::NotApproved),
        // Approved, on, and at a revision the claim was not made against.
        (true, true, at + 1, crate::db::Stalled::Superseded),
        // And unapproved wins over superseded too: somebody has to read what
        // it says now either way, and "it was edited" is only legible on a
        // trigger that is otherwise ready to run.
        (true, false, at + 1, crate::db::Stalled::NotApproved),
    ] {
        sqlx::query(
            "UPDATE schedules SET active = $2, approved_at = $3, revision = $4 WHERE id = $1",
        )
        .bind(made.id.as_str())
        .bind(active)
        .bind(approved.then(Utc::now))
        .bind(revision)
        .execute(&state.db.pool().unguarded())
        .await
        .unwrap();

        assert_eq!(
            state.db.stalled_for_test(&made.id, at).await.unwrap(),
            expected,
            "active = {active}, approved = {approved}, revision {revision} against a claim at {at}"
        );
    }
}
