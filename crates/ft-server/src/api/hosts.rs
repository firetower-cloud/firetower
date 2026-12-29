//! Where agents run: a machine you own, reached over ssh.
//!
//! Adding one connects to it there and then, so a wrong address is a message
//! on the form rather than a host that quietly never works.

use super::access::{acting_in, whoever};
use super::{Acting, ApiError, ApiResult, ErrorCode};
use crate::auth::Principal;
use crate::{fleet, AppState};
use axum::{
    extract::{Path, Query},
    http::StatusCode,
    Extension, Json,
};
use ft_core::Host;
use ft_proto::ToWorker;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewHost {
    /// What you'll call it. Defaults to something derived from the kind.
    pub name: Option<String>,
    pub compute: ft_core::Compute,
    /// This SSH connection reaches the machine hosting Firetower.
    #[serde(default)]
    pub same_machine: bool,
}

/// Add somewhere for agents to run.
///
/// Connecting happens straight away rather than on the next restart, so a
/// mistake in an address is a message here instead of a host that silently
/// never works.
///
/// A host that doesn't answer is still created, and comes back `Unreachable`
/// with a `diagnosis` saying why and what to run. That is not the same as the
/// request failing: what someone typed was accepted, and the machine at the
/// other end has something to fix. Only what we can rule out from here —
/// an empty address, a key that isn't a key, a name already taken — is a 400.
#[utoipa::path(
    post, path = "/api/v1/hosts", tag = "hosts",
    request_body = NewHost,
    responses((status = 201, body = Host), (status = 400, body = ApiError), (status = 409, body = ApiError)),
)]
pub(super) async fn create_host(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(req): Json<NewHost>,
) -> ApiResult<(StatusCode, Json<Host>)> {
    // Needed before anything is written: a machine is filed at
    // `u/<whoever added it>/…`, so there has to be somebody adding it.
    let me = whoever(&principal)?;
    // Retired. Agents used to be able to run in the control plane's own
    // container, with its filesystem and its database; nothing can start one
    // there any more, and the kind is only still understood so that the
    // sessions which ran there keep opening.
    if req.compute == ft_core::Compute::Local {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "Firetower does not run agents on itself. Add the machine over ssh instead.",
        ));
    }

    let compute = settled(req.compute)?;

    let name = called(req.name.as_deref(), &compute);

    if state.db.host_by_name(&name).await?.is_some() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            format!("there is already a host called {name}"),
        ));
    }

    // Two questions with one answer. This organisation having it already is
    // an ordinary mistake; another organisation having it is the invariant
    // `Db::ensure_host` enforces — a machine belongs to exactly one
    // organisation, because everything that runs on it shares one worker and
    // one state directory.
    //
    // **The same sentence either way, on purpose.** Saying which organisation
    // holds it would tell somebody who may not see that organisation that it
    // exists, and the refusal already says as much as it is safe to say.
    // The reason is in the server log, where an operator who can see across
    // organisations reads it: see the message `ensure_host` carries.
    if state
        .db
        .hosts()
        .await?
        .iter()
        .any(|host| host.compute == compute)
        || state.db.machine_held_elsewhere(&compute).await?.is_some()
    {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "That machine is already added.",
        ));
    }

    let host = state.db.ensure_host(&name, compute, me.id.as_str()).await?;
    if req.same_machine {
        sqlx::query("UPDATE hosts SET machine = 'local' WHERE id = $1")
            .bind(host.id.as_str())
            .execute(state.db.pool())
            .await?;
    }

    // Connect now, so a bad address is a message rather than a silence.
    let transport = fleet::Fleet::transport_for(
        &host,
        &state.home,
        Some(&state.vault_in(acting_in(&principal)?)),
    )
    .map_err(|e| ApiError::new(ErrorCode::Internal, format!("{e:#}")))?;

    // A host that didn't answer is kept, not discarded. Most reasons a first
    // connection fails are fixable on the machine — no worker installed, the
    // wrong key — and deleting the row would mean retyping the form to retry.
    // It is stored `Unreachable` with a diagnosis, and the supervisor keeps
    // trying, so fixing the machine is enough.
    state.fleet.supervise(host.id.clone(), transport).await;

    let host = state
        .db
        .host_by_name(&name)
        .await?
        .ok_or_else(|| ApiError::not_found("host"))?;

    Ok((StatusCode::CREATED, Json(seen(&state, host).await)))
}

/// Tidy what was typed into something worth storing, or say what is wrong with
/// it while the person who typed it is still looking at the form.
///
/// The address field takes a whole destination, because `root@fire-01:2222` is
/// what gets pasted and what every other tool accepts. Anything it carries only
/// fills a gap, though: a field somebody filled in deliberately wins over a
/// value parsed out of a different one.
fn settled(compute: ft_core::Compute) -> Result<ft_core::Compute, ApiError> {
    match compute {
        ft_core::Compute::Server {
            host,
            user,
            port,
            key,
            host_key,
        } => {
            let typed = ft_core::parse_destination(&host);

            if typed.host.is_empty() {
                return Err(ApiError::new(
                    ErrorCode::InvalidRequest,
                    "a server needs an address to reach it at",
                ));
            }

            // An address is the last argument to `ssh`, and ssh reads anything
            // beginning with `-` as an option: `-oProxyCommand=…` is a command
            // it would run *here*, in the control plane's container, as the
            // control plane. `SshTransport::command` passes `--` before the
            // destination so this cannot happen whatever is stored; this is the
            // other half, so that nothing of the shape is ever stored at all.
            //
            // **The first character, and only the first.** ssh reads an
            // argument as an option when it *starts* with `-`; a dash anywhere
            // else is an ordinary character in an ordinary hostname —
            // `build-box`, `eu-west-1.example.com` — and searching for one
            // would refuse addresses that are perfectly good.
            if typed.host.starts_with('-') {
                return Err(ApiError::new(
                    ErrorCode::InvalidRequest,
                    "an address cannot start with `-` — ssh would read it as an option \
                     rather than a machine",
                ));
            }

            let user = given(user).or(typed.user);

            // The same refusal for the account, because the destination is
            // assembled from both: `ssh_destination` is `format!("{user}@{host}")`,
            // so a user of `-oProxyCommand=…` is the same word in the same
            // place. Not reachable past the `--` above, and that is the point
            // of saying it twice — the two halves of this fix should not
            // depend on each other to hold.
            if user.as_deref().is_some_and(|u| u.starts_with('-')) {
                return Err(ApiError::new(
                    ErrorCode::InvalidRequest,
                    "an ssh account cannot start with `-` — ssh would read the destination \
                     as an option rather than a machine",
                ));
            }

            // Read now rather than at the first connection. A host that was
            // accepted should not then fail on something we could have learned
            // from the filesystem before saying yes.
            //
            // Only a path can be checked here. A key the vault holds is not a
            // question about this filesystem, and whether the *other* machine
            // has been given the public half is not something any amount of
            // validation here can answer — that is what the first connection is
            // for, and what its diagnosis says.
            if let ft_core::SshKey::File { path } = &key {
                crate::transport::identity_path(path)
                    .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?;
            }

            Ok(ft_core::Compute::Server {
                host: typed.host,
                user,
                port: port.or(typed.port),
                key,
                host_key: given(host_key),
            })
        }
        other => Ok(other),
    }
}

/// What this machine is called.
///
/// A server is called what you call it, and if you called it nothing it is
/// called where it is. Refusing the form until a name was typed made the
/// address field a trick question: the answer most people want for `10.0.4.7`
/// is `10.0.4.7`, and whoever wants `build-box` types it. Either way there is
/// one label, and every screen uses it — nothing shows a bare address on its
/// own.
fn called(given: Option<&str>, compute: &ft_core::Compute) -> String {
    match given.map(str::trim).filter(|n| !n.is_empty()) {
        Some(given) => given.to_string(),
        None => match compute {
            ft_core::Compute::Server { host, .. } => host.clone(),
            // Refused before this is reached — `create_host` and `probe_host`
            // both turn one away — and there is no address to fall back on.
            ft_core::Compute::Local => "localhost".to_string(),
        },
    }
}

/// A field the form left alone arrives as an empty string, which is not a value.
fn given(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Call it something else.
///
/// The name and nothing else: what a host *is* was settled when it was added,
/// and pointing it somewhere different is removing it and adding another.
#[utoipa::path(
    patch, path = "/api/v1/hosts/{id}", tag = "hosts",
    params(("id" = String, Path, description = "Host id")),
    request_body = Rename,
    responses(
        (status = 200, body = Host),
        (status = 400, body = ApiError, description = "Empty, or already taken"),
        (status = 404, body = ApiError),
    ),
)]
pub(super) async fn rename_host(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<Rename>,
) -> ApiResult<Json<Host>> {
    let _ = to_administer(&state, &principal, &id).await?;
    let id = ft_core::HostId::from_stored(id);

    let name = req.name.trim();
    if name.is_empty() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "a host needs a name",
        ));
    }

    state
        .db
        .host_by_id(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("host"))?;

    // Checked rather than caught, so the message names the host instead of
    // repeating a constraint.
    if let Some(existing) = state.db.host_by_name(name).await? {
        if existing.id != id {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                format!("there is already a host called {name}"),
            ));
        }
    }

    state.db.rename_host(&id, name).await?;

    let host = state
        .db
        .host_by_id(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("host"))?;

    Ok(Json(seen(&state, host).await))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct Rename {
    pub name: String,
}

/// Stop sending work here, or start again.
#[utoipa::path(
    post, path = "/api/v1/hosts/{id}/drain", tag = "hosts",
    params(("id" = String, Path, description = "Host id")),
    request_body = Drain,
    responses((status = 204), (status = 404, body = ApiError)),
)]
pub(super) async fn drain_host(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<Drain>,
) -> ApiResult<StatusCode> {
    let _ = to_administer(&state, &principal, &id).await?;
    let id = ft_core::HostId::from_stored(id);
    state.db.set_drained(&id, req.drained).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct Drain {
    pub drained: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Removal {
    /// Take the host with whatever is running on it.
    ///
    /// Off by default, so removing a host you forgot was busy asks first.
    #[serde(default)]
    pub force: bool,
}

/// Forget a host.
///
/// Refuses while sessions are running unless `force`, in which case they are
/// told to end first — an agent that gets to shut down leaves its worktree and
/// tmux session behind cleanly, rather than having the floor pulled out.
///
/// Nothing on the machine is touched: the worker installed there is the
/// account's, and removing a host is forgetting it, not uninstalling it.
#[utoipa::path(
    delete, path = "/api/v1/hosts/{id}", tag = "hosts",
    params(
        ("id" = String, Path, description = "Host id"),
        ("force" = Option<bool>, Query, description = "End running sessions instead of refusing"),
    ),
    responses((status = 204), (status = 404, body = ApiError), (status = 409, body = ApiError)),
)]
pub(super) async fn delete_host(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Query(req): Query<Removal>,
) -> ApiResult<StatusCode> {
    let _ = to_administer(&state, &principal, &id).await?;
    let id = ft_core::HostId::from_stored(id);
    let hosts = state.db.hosts().await?;
    let host = hosts
        .iter()
        .find(|h| h.id == id)
        .ok_or_else(|| ApiError::not_found("host"))?;

    let live = state.db.live_sessions_on(&id).await?;
    if !live.is_empty() && !req.force {
        return Err(ApiError::new(
            ErrorCode::RepoInUse,
            format!(
                "{} still has {} running: {}. Remove it anyway to end {}.",
                host.name,
                if live.len() == 1 {
                    "a session".to_string()
                } else {
                    format!("{} sessions", live.len())
                },
                live.join(", "),
                if live.len() == 1 { "it" } else { "them" }
            ),
        ));
    }

    // Ask before taking the floor away. Each one gets to tear down its own
    // worktree and tmux session — that machine keeps running afterwards.
    for session in state.db.live_session_ids_on(&id).await? {
        if !state.fleet.is_connected(&id).await {
            break;
        }
        if let Err(e) = state
            .fleet
            .send(
                &id,
                ToWorker::Destroy {
                    session_id: session.clone(),
                    force: true,
                },
            )
            .await
        {
            tracing::warn!(%session, "ending before removing the host: {e:#}");
        }
    }

    // Ours on purpose: the transport is about to stop working, and an error
    // logged for something we did deliberately reads like a fault.
    state.fleet.stop_supervising(&id).await;

    // Its sessions and events go with it — they are a record of what that
    // worker reported, and the worker is what is being removed.
    state.db.delete_host(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The machine, if this person may decide *about* it.
///
/// Renaming it, draining it, installing a worker on it, forgetting it: all
/// administrative, all felt by everybody running on it. So the same question
/// `may_share` answers about moving it — the person whose own space it sits
/// in, or an administrator of the directory it has been handed to. Writer is
/// deliberately not enough: a member may put their own server into the shared
/// directory and may not drain the fleet's out from under everybody.
///
/// Eight of the ten handlers in this file took no principal at all before
/// this. A machine became personal when paths arrived, and the endpoints that
/// act on one did not notice — so any member could delete, rename or drain any
/// machine in the organisation, including a colleague's own.
async fn to_administer(
    state: &AppState,
    principal: &Principal,
    id: &str,
) -> ApiResult<ft_core::HostId> {
    let me = whoever(principal)?;
    super::access::may_share(
        state,
        me,
        super::access::acting_in(principal)?,
        crate::access::FiledKind::Machine,
        id,
    )
    .await
    .map_err(|e| match e.code {
        ErrorCode::NotFound => e,
        _ => ApiError::new(
            ErrorCode::Forbidden,
            "that machine is somebody else's to change",
        ),
    })?;
    Ok(ft_core::HostId::from_stored(id.to_string()))
}

/// The machine, if this person may see it at all.
///
/// For the two that only look: whether it is ready, and nudging a connection
/// the supervisor would retry anyway. Both are about using a machine rather
/// than deciding its fate, and both are useless to somebody the list already
/// hides it from.
async fn to_look_at(
    state: &AppState,
    principal: &Principal,
    id: &str,
) -> ApiResult<ft_core::HostId> {
    let me = whoever(principal)?;
    state
        .db
        .hosts_for(me.id.as_str(), crate::access::Level::Viewer)
        .await?
        .into_iter()
        .find(|h| h.id.as_str() == id)
        .map(|h| h.id)
        .ok_or_else(|| ApiError::not_found("machine"))
}

/// A machine that was removed, named so that what ran on it can be found.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RetiredMachine {
    pub id: ft_core::HostId,
    /// What it was called while it existed.
    pub name: String,
}

/// The machines that are gone, for the one line that says so.
///
/// `list_hosts` does not carry them: a retired machine is absent from the
/// fleet rather than flagged in it, because "inert" has to be enforced at
/// every site that enumerates machines — three pickers, the profile screen,
/// the update targets, the phone — and one of them being missed makes it
/// selectable again.
///
/// Absent, though, it would take the record of what ran there with it off the
/// screen. So the way in is sessions rather than machines: this names the
/// machine, and the client counts the sessions it already holds and opens
/// them. Nothing here can be run on, drained, renamed or connected to.
#[utoipa::path(
    get, path = "/api/v1/hosts/retired", tag = "hosts",
    responses((status = 200, body = Vec<RetiredMachine>)),
)]
pub(super) async fn retired_hosts(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<Vec<RetiredMachine>>> {
    let me = whoever(&principal)?;
    Ok(Json(
        state
            .db
            .retired_hosts(me.id.as_str(), crate::access::Level::Viewer)
            .await?
            .into_iter()
            .map(|host| RetiredMachine {
                id: host.id,
                name: host.name,
            })
            .collect(),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/hosts", tag = "hosts",
    responses((status = 200, body = Vec<Host>)),
)]
pub(super) async fn list_hosts(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<Vec<Host>>> {
    // Filtered, and by the same predicate as everything else. A machine is
    // personal until it is shared, so an unfiltered list here would show
    // somebody the server their colleague added with their own key — and this
    // endpoint feeds the picker that starts a session, which would then offer a
    // machine the request is about to refuse.
    //
    // Viewer, not writer: seeing that a machine exists is what a list is. What
    // it takes to run on one is asked where a session is started.
    let me = whoever(&principal)?;
    let mut hosts = Vec::new();
    for host in state
        .db
        .hosts_for(me.id.as_str(), crate::access::Level::Viewer)
        .await?
    {
        hosts.push(seen(&state, host).await);
    }
    note_a_phone_with_nowhere_to_run(&headers, hosts.is_empty());
    Ok(Json(hosts))
}

/// **A phone that opened onto an empty fleet.**
///
/// The one moment in this product that costs a signup and leaves no trace.
/// Nothing is included with any plan, so a new customer arrives with no
/// machine; the phone writes no access of any kind, so it cannot offer to
/// add one and says where it is done instead; and somebody whose only device
/// is a phone then has an inert product and nothing to raise a ticket about.
/// *It never came up* and *it quietly cost us signups* are the same silence.
///
/// This is the smallest thing that tells them apart. **A log line, not a
/// metric**, and that is a deliberate limit rather than laziness: the
/// telemetry digest is `fixtures/digest-v1.json`, committed identically in
/// `backend` and diffed by its CI, so a field there is a cross-repository
/// contract change and not one engineer's to make. A line with a stable
/// marker can be counted by whoever runs the control plane and promises
/// nothing to anybody who does not.
///
/// **Nothing about anybody is recorded** — not who, not which organisation,
/// not an address. The event is that a phone asked and the answer was
/// nothing.
fn note_a_phone_with_nowhere_to_run(headers: &axum::http::HeaderMap, empty: bool) {
    if !empty {
        return;
    }
    let from_a_phone = headers
        .get("x-firetower-client")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|client| client.eq_ignore_ascii_case("mobile"));
    if from_a_phone {
        tracing::info!(
            event = "mobile_no_machine",
            "a phone asked for the fleet and there is nothing in it"
        );
    }
}

/// Fill in what only the live fleet knows.
///
/// Whether a host is being retried is not a fact about the row — it is a fact
/// about this process — so it is answered here rather than stored and left to
/// go stale across a restart.
async fn seen(state: &AppState, mut host: Host) -> Host {
    host.reconnecting =
        host.state != ft_core::HostState::Online && state.fleet.is_supervised(&host.id).await;
    // For the same reason, and from the same place: what a machine has is what
    // it last said it has, which no row can hold and no restart should invent.
    host.capacity = state.fleet.capacity_of(&host.id).await;
    host
}

/// What answered after a worker was put there.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    /// What `firetower-worker --version` said on the machine.
    ///
    /// Absent when the install ran and the probe did not answer. The install
    /// still happened; the supervisor's next connection is the verdict.
    pub version: Option<String>,
}

/// Put a worker on this machine.
///
/// Runs the installer script over the ssh connection Firetower already has —
/// the same script a person runs with `curl | sh` — pinned to this control
/// plane's version. It fetches the build for *that* machine, so a Linux
/// control plane installs onto a Mac. No sudo, nothing outside the account's
/// home, and nothing touched that somebody else installed.
#[utoipa::path(
    post, path = "/api/v1/hosts/{id}/worker", tag = "hosts",
    params(("id" = String, Path, description = "Host id")),
    responses(
        (status = 200, body = Installed),
        (status = 400, body = ApiError, description = "Not a machine reached over ssh"),
        (status = 404, body = ApiError),
    ),
)]
pub(super) async fn install_worker(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Installed>> {
    let _ = to_administer(&state, &principal, &id).await?;
    let id = ft_core::HostId::from_stored(id);
    let host = state
        .db
        .host_by_id(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("host"))?;

    let ssh = fleet::Fleet::ssh_transport_for(
        &host,
        &state.home,
        Some(&state.vault_in(acting_in(&principal)?)),
    )
    .map_err(|e| ApiError::new(ErrorCode::Internal, format!("{e:#}")))?
    .ok_or_else(|| {
        ApiError::new(
            ErrorCode::InvalidRequest,
            // `ssh_transport_for` answers `None` for a machine that is
            // not reached over ssh, and the only kind left is the retired
            // one: the control plane's own container, which runs no
            // worker to install.
            "that machine was removed from the fleet, so there is no worker to install on it",
        )
    })?;

    let version = crate::install::install(&ssh)
        .await
        .map_err(|e| ApiError::new(ErrorCode::HostUnreachable, format!("{e:#}")))?;

    // There is a worker there now, and the supervisor is holding a backoff from
    // when there was not. Nobody should have to wait it out to see the machine
    // come up.
    state.fleet.try_now(&id).await;

    Ok(Json(Installed { version }))
}

/// Try a host again now, instead of waiting out the backoff.
///
/// The supervisor would get there on its own; this is for the moment just after
/// you have fixed the machine and would rather not wait.
#[utoipa::path(
    post, path = "/api/v1/hosts/{id}/connect", tag = "hosts",
    params(("id" = String, Path, description = "Host id")),
    responses((status = 202), (status = 404, body = ApiError)),
)]
pub(super) async fn connect_host(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let _ = to_look_at(&state, &principal, &id).await?;
    let id = ft_core::HostId::from_stored(id);
    state
        .db
        .host_by_id(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("host"))?;

    if !state.fleet.try_now(&id).await {
        return Err(ApiError::new(
            ErrorCode::Internal,
            "nothing is keeping that host connected",
        ));
    }

    // Accepted, not done: the attempt happens on the supervisor's own task and
    // its result arrives as the host's state changing.
    Ok(StatusCode::ACCEPTED)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What someone types into the address field, and what gets stored.
    fn server(host: &str, user: Option<&str>) -> ft_core::Compute {
        ft_core::Compute::Server {
            host: host.into(),
            user: user.map(Into::into),
            port: None,
            key: ft_core::SshKey::Default,
            host_key: None,
        }
    }

    #[test]
    fn a_machine_nobody_named_is_called_where_it_is() {
        let compute = settled(server("editor@10.0.4.7:2222", None)).unwrap();
        assert_eq!(called(None, &compute), "10.0.4.7");
        assert_eq!(called(Some("   "), &compute), "10.0.4.7");
        assert_eq!(called(Some(" build-box "), &compute), "build-box");
    }

    #[test]
    fn a_destination_pasted_into_the_address_comes_apart() {
        // Muscle memory puts the whole thing in one box, and ssh takes it, so
        // refusing it here would be Firetower being the awkward one.
        assert_eq!(
            settled(server("root@203.0.113.44:2222", None)).unwrap(),
            ft_core::Compute::Server {
                host: "203.0.113.44".into(),
                user: Some("root".into()),
                port: Some(2222),
                key: ft_core::SshKey::Default,
                host_key: None,
            }
        );
    }

    #[test]
    fn a_field_someone_filled_in_beats_one_parsed_out_of_another() {
        // Both were typed, so the one typed deliberately into its own box is
        // the one that was meant.
        let ft_core::Compute::Server { user, .. } =
            settled(server("root@fire-01", Some("deploy"))).unwrap()
        else {
            panic!("a server stays a server");
        };
        assert_eq!(user.as_deref(), Some("deploy"));
    }

    #[test]
    fn a_box_left_empty_is_absent_rather_than_blank() {
        // A form sends "", and an empty user would become `@fire-01`.
        let ft_core::Compute::Server { user, .. } = settled(server("fire-01", Some("  "))).unwrap()
        else {
            panic!("a server stays a server");
        };
        assert!(user.is_none(), "ssh should be left to decide");
    }

    #[test]
    fn a_server_with_nowhere_to_dial_is_refused() {
        let e = settled(server("   ", None)).unwrap_err();
        assert!(matches!(e.code, ErrorCode::InvalidRequest), "{}", e.message);
    }

    /// An address is the last argument to `ssh`, and ssh reads a leading `-`
    /// as an option: `-oProxyCommand=…` is a command it runs here, as this
    /// process, in this container. Refused on the way in, and `--` in
    /// [`crate::transport::SshTransport::command`] means it would not matter
    /// if one were already stored.
    #[test]
    fn an_address_that_ssh_would_read_as_an_option_is_refused() {
        for typed in [
            "-oProxyCommand=touch /tmp/pwned",
            "-obatchmode=no",
            "--fire-01",
        ] {
            let e = settled(server(typed, None)).unwrap_err();
            assert!(matches!(e.code, ErrorCode::InvalidRequest), "{typed}");
            assert!(e.message.contains("cannot start with"), "{}", e.message);
        }

        // And a machine whose name merely contains one is still a machine:
        // ssh only reads an argument as an option when it *starts* with `-`.
        assert!(settled(server("fire-01-a", None)).is_ok());
        assert!(settled(server("eu-west-1.example.com", Some("build-user"))).is_ok());
    }

    /// The destination is assembled from both parts — `user@host` — so the
    /// account is the same bug in the same word. Refused in both the field it
    /// was typed into and the one parsed out of an address.
    #[test]
    fn an_account_that_ssh_would_read_as_an_option_is_refused() {
        let typed =
            settled(server("fire-01", Some("-oProxyCommand=touch /tmp/pwned"))).unwrap_err();
        assert!(matches!(typed.code, ErrorCode::InvalidRequest));
        assert!(
            typed.message.contains("cannot start with"),
            "{}",
            typed.message
        );

        let pasted = settled(server("-oProxyCommand=id@fire-01", None)).unwrap_err();
        assert!(
            matches!(pasted.code, ErrorCode::InvalidRequest),
            "{}",
            pasted.message
        );
    }

    #[test]
    fn a_key_that_cannot_work_is_refused_before_the_host_exists() {
        // Otherwise it is added, fails to connect, and the message is about
        // authentication rather than about the path being wrong.
        let e = settled(ft_core::Compute::Server {
            host: "fire-01".into(),
            user: None,
            port: None,
            key: ft_core::SshKey::File {
                path: "~/.ssh/nothing-is-here".into(),
            },
            host_key: None,
        })
        .unwrap_err();

        assert!(matches!(e.code, ErrorCode::InvalidRequest), "{}", e.message);
        assert!(e.message.contains("no key at"), "{}", e.message);
    }

    /* ── What a machine with no worker says about itself ─────────────────── */

    /// The line `not_connected` offers when ssh is what failed, quoted rather
    /// than read off the source.
    ///
    /// A test that compares the handler's string against the handler's own
    /// constant agrees with any reword, including one that puts this sentence
    /// back where it does not belong. The claim here is about a sentence
    /// somebody acted on, so it is written out.
    const THE_KEY: &str =
        "Give the machine Firetower's public key — Add a machine shows it — then check again.";

    /// A machine that is not connected, with whatever the last attempt found.
    ///
    /// `None` is the state this block is about: **nothing has tried**. It is
    /// a real row — a host saved before anything dialled it, and a control
    /// plane restarted since the last attempt — and it is not a failure.
    fn unconnected(diagnosis: Option<ft_core::Diagnosis>) -> Host {
        Host {
            machine: None,
            id: ft_core::HostId::from_stored("h_1".to_string()),
            name: "fire-01".to_string(),
            state: ft_core::HostState::Unreachable,
            path: ft_core::ResourcePath::from_stored("u.dan.fire-01"),
            compute: server("fire-01", Some("deploy")),
            lease: None,
            drained: false,
            cpus: None,
            memory_mb: None,
            worker_version: None,
            diagnosis,
            docker: ft_core::DockerState::default(),
            capacity: None,
            reconnecting: false,
        }
    }

    fn row(readiness: &ft_core::Readiness, name: &str) -> ft_core::Requirement {
        readiness
            .checks
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("a {name} row"))
            .clone()
    }

    /// **Diagnosed, and ssh got in.** The address, the account and the key are
    /// all right; what is missing is over there, so the installer is the line
    /// and the key is not.
    #[test]
    fn a_machine_that_answered_is_past_ssh_and_wants_the_installer() {
        let readiness = not_connected(&unconnected(Some(ft_core::Diagnosis::new(
            ft_core::Cause::WorkerMissing,
            "There is no firetower-worker on that machine.",
        ))));

        let ssh = row(&readiness, "SSH");
        assert!(ssh.available, "ssh got in");
        assert_eq!(ssh.detail, "connected as deploy");
        assert_eq!(ssh.remedy, None, "the key is not what is missing");

        let worker = row(&readiness, "Worker");
        assert!(worker.required, "the worker was asked for and is not there");
        assert_eq!(
            worker.detail,
            "There is no firetower-worker on that machine."
        );
        assert!(worker.remedy.is_some(), "the installer is the line here");
    }

    /// **Diagnosed, and ssh did not get in.** Something tried, ssh is what
    /// failed, and this is the one state the key belongs to. The row carries
    /// what the far end said rather than a sentence invented here.
    #[test]
    fn a_machine_that_refused_is_the_one_told_about_the_key() {
        let readiness = not_connected(&unconnected(Some(ft_core::Diagnosis::new(
            ft_core::Cause::AuthRefused,
            "fire-01 refused the key Firetower offered.",
        ))));

        let ssh = row(&readiness, "SSH");
        assert!(!ssh.available);
        assert_eq!(ssh.detail, "fire-01 refused the key Firetower offered.");
        assert_eq!(ssh.remedy.as_deref(), Some(THE_KEY));

        let worker = row(&readiness, "Worker");
        assert!(!worker.required, "it was never asked");
        assert_eq!(worker.detail, "not checked");
        assert_eq!(worker.remedy, None);
    }

    /// **Nothing has tried**, which is the row that shipped as a guess.
    ///
    /// It printed *Not connected yet.* and then recommended the public key —
    /// a fix for a cause nothing had established. Three customers whose keys
    /// were fine acted on it. Both rows now say what is true of them, which
    /// is that neither question has been asked, and nothing is recommended
    /// off the back of no evidence.
    #[test]
    fn a_machine_nothing_has_tried_recommends_nothing() {
        let readiness = not_connected(&unconnected(None));

        let ssh = row(&readiness, "SSH");
        assert!(!ssh.available, "not reached is not the same as reached");
        assert!(
            ssh.required,
            "ssh is still required, so nothing reads ready"
        );
        assert_eq!(ssh.detail, "not checked");
        assert_eq!(ssh.remedy, None, "nothing established a cause to fix");

        let worker = row(&readiness, "Worker");
        assert!(!worker.required);
        assert_eq!(worker.detail, "not checked");

        assert_eq!(readiness.user, None, "nobody connected as anybody");
        assert!(!readiness.ready(), "a machine nothing reached is not ready");
    }

    /// **Exactly one of the three.**
    ///
    /// Asserted as a count over all three states rather than three times in
    /// three tests: the defect was the sentence appearing in a second one,
    /// and only the whole set says that it does not.
    #[test]
    fn the_key_is_offered_in_exactly_one_of_the_three_states() {
        let states = [
            None,
            Some(ft_core::Diagnosis::new(
                ft_core::Cause::WorkerMissing,
                "no worker there",
            )),
            Some(ft_core::Diagnosis::new(
                ft_core::Cause::AuthRefused,
                "it refused the key",
            )),
        ];
        let offered: Vec<bool> = states
            .into_iter()
            .map(|d| {
                not_connected(&unconnected(d))
                    .checks
                    .iter()
                    .any(|c| c.remedy.as_deref() == Some(THE_KEY))
            })
            .collect();
        assert_eq!(
            offered,
            [false, false, true],
            "the key belongs to the diagnosed ssh failure and to nothing else"
        );
    }
}

/// The public half of Firetower's own ssh key, and the one line that installs
/// a worker with it.
///
/// Read before adding a server, because the machine has to be given this before
/// it will let Firetower in — and that is a step on the *other* machine, which
/// nothing here can do.
///
/// There is no companion endpoint for the private half, and there should never
/// be one. It goes from the vault to a file ssh reads and no further.
#[utoipa::path(
    get, path = "/api/v1/ssh-key", tag = "hosts",
    responses((status = 200, body = crate::sshkey::PublicIdentity)),
)]
pub(super) async fn ssh_key(
    Acting(state): Acting<AppState>,
    // The key is the organisation's own, so this needs to know whose. The
    // route already sat behind the authenticated router.
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<crate::sshkey::PublicIdentity>> {
    // `ensure` rather than `public`: start-up makes the pair, and an
    // installation upgraded while running has not been through start-up since.
    // Asking for it is a reasonable moment to make it.
    let identity = crate::sshkey::ensure(&state.vault, acting_in(&principal)?)
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, format!("{e:#}")))?;

    Ok(Json(identity))
}

/// What a machine would say, before anything is written down.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Reached {
    /// Whether ssh got onto the machine.
    ///
    /// Not the same as "everything is fine". A machine with no worker on it has
    /// been reached — the address, the account and the key are all right — and
    /// is worth adding, because what is left is a command to run over there.
    pub reached: bool,
    /// Why not, or what is still wrong once we were in.
    pub diagnosis: Option<ft_core::Diagnosis>,
}

/// Try a machine without adding it.
///
/// Adding used to create the row and then connect, which left a host behind
/// whenever the first attempt failed — and with Firetower's own key, the first
/// attempt failing is the ordinary path rather than the exception: a machine has
/// not been told about the key yet.
///
/// So the interface asks this first. Nothing is stored, so a mistyped address
/// leaves nothing to delete, and retrying is a button rather than a form to fill
/// in again.
#[utoipa::path(
    post, path = "/api/v1/hosts/probe", tag = "hosts",
    request_body = NewHost,
    responses((status = 200, body = Reached), (status = 400, body = ApiError)),
)]
pub(super) async fn probe_host(
    Acting(state): Acting<AppState>,
    // A probe dials the machine with the organisation's own ssh key, so it
    // has to know whose. Behind the authenticated router already.
    Extension(principal): Extension<Principal>,
    Json(req): Json<NewHost>,
) -> ApiResult<Json<Reached>> {
    if req.compute == ft_core::Compute::Local {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "Firetower does not run agents on itself. Add the machine over ssh instead.",
        ));
    }

    // The same tidying and the same refusals as adding, so what is tried here
    // is what would be stored.
    let compute = settled(req.compute)?;

    // A probe needs a transport, and building one wants a host. This one is
    // never saved: it exists for the length of the attempt.
    let pretend = ft_core::Host {
        machine: None,
        id: ft_core::HostId::from_stored("probe".to_string()),
        name: "probe".to_string(),
        state: ft_core::HostState::Unreachable,
        // Nowhere. Nothing reads it on this path — a probe is a connection
        // attempt, not a machine anybody could be granted — and the row is
        // never saved, so there is nothing to file.
        path: ft_core::ResourcePath::from_stored("u.probe.probe"),
        compute: compute.clone(),
        // Nobody rents a probe.
        lease: None,
        drained: false,
        cpus: None,
        memory_mb: None,
        worker_version: None,
        diagnosis: None,
        // Nothing has been asked, and a probe never asks: it only wants to
        // know whether the machine answers as a worker at all.
        docker: ft_core::DockerState::default(),
        capacity: None,
        reconnecting: false,
    };

    let transport = fleet::Fleet::transport_for(
        &pretend,
        &state.home,
        Some(&state.vault_in(acting_in(&principal)?)),
    )
    .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?;

    let diagnosis = fleet::Fleet::probe_host(transport, &compute).await;

    Ok(Json(Reached {
        // No diagnosis at all means it answered as a worker.
        reached: diagnosis
            .as_ref()
            .is_none_or(|d| d.cause.reached_the_machine()),
        diagnosis,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReadinessQuery {
    pub agent: Option<ft_core::Agent>,
}

/// Check requirements on the selected worker. This never installs anything.
#[utoipa::path(
    get, path = "/api/v1/hosts/{id}/readiness", tag = "hosts",
    params(("id" = String, Path), ("agent" = Option<ft_core::Agent>, Query)),
    responses((status = 200, body = ft_core::Readiness), (status = 404, body = ApiError), (status = 409, body = ApiError)),
)]
pub(super) async fn host_readiness(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Query(query): Query<ReadinessQuery>,
) -> ApiResult<Json<ft_core::Readiness>> {
    let _ = to_look_at(&state, &principal, &id).await?;
    let id = ft_core::HostId::from_stored(id);
    let host = state
        .db
        .host_by_id(&id)
        .await?
        .ok_or_else(|| ApiError::not_found("host"))?;
    if !state.fleet.is_connected(&id).await {
        return Ok(Json(not_connected(&host)));
    }
    let readiness = state
        .fleet
        .check_readiness(&id, query.agent)
        .await
        .map_err(|e| ApiError::new(ErrorCode::HostUnreachable, format!("{e:#}")))?;
    if let Ok(agents) = state.fleet.probe_agents(&id).await {
        state.db.record_presence(&id, &agents).await?;
    }
    Ok(Json(readiness))
}

/// What a machine with no worker connected has to say about itself.
///
/// Two facts, told apart. Whether ssh got in and whether there is a worker to
/// run are different questions with different fixes — the key, or the
/// installer — and one red row saying "worker connection" read as the key
/// having failed on a machine it had got into perfectly well.
///
/// `SSH` passes when the last diagnosis says the machine answered — see
/// [`ft_core::Cause::reached_the_machine`] — and then `Worker` carries what
/// was found there and the one line that fixes it. When ssh did not get in,
/// `SSH` carries the diagnosis and `Worker` is not required: it was never
/// asked, and a row that says so is worth more than one that guesses.
///
/// ## Three states, and the third one was being guessed at
///
/// A diagnosis is **absent** when nothing has tried: a machine saved before
/// anything dialled it, or a control plane that has not attempted it since it
/// started. That is not a failure and it is not an ssh failure in particular.
///
/// It read as one. `SSH` fell back to *Not connected yet.* and then carried
/// the public-key line anyway, so a screen with no evidence at all
/// confidently named the key as the thing to fix. A customer worked through
/// three machines on it whose keys were fine.
///
/// So the remedy is now conditioned on there having been an attempt, not on
/// `!reached` — the two agree on everything except the state nothing has
/// measured — and both rows say `not checked`, which is the same words the
/// `Worker` row has always used for *this was never asked*. `SSH` stays
/// `required`, so nothing upstream reads a machine nobody has reached as
/// ready.
pub(crate) fn not_connected(host: &Host) -> ft_core::Readiness {
    let ft_core::Compute::Server { user, .. } = &host.compute else {
        return ft_core::Readiness {
            user: None,
            checks: vec![ft_core::Requirement {
                name: "Worker".into(),
                available: false,
                required: true,
                detail: "The worker on this machine is not running.".into(),
                remedy: Some(
                    "Install Git, tmux and a POSIX shell on the machine running Firetower.".into(),
                ),
            }],
        };
    };

    /// What a row says when the question behind it was never asked. Used by
    /// both rows, because "nothing tried" leaves both of them unmeasured.
    const NOT_CHECKED: &str = "not checked";

    // **The attempt, and what it found, kept apart.** They used to be one
    // `reached` boolean, which answers *no* to both "ssh failed" and "nothing
    // tried" and so could not tell a measurement from the absence of one.
    let attempt = host.diagnosis.as_ref();
    let reached = attempt.is_some_and(|d| d.cause.reached_the_machine());
    let said = attempt.map(|d| d.summary.clone());
    let account = user
        .clone()
        .unwrap_or_else(|| "the ssh account".to_string());

    let ssh = ft_core::Requirement {
        name: "SSH".into(),
        available: reached,
        required: true,
        detail: match attempt {
            Some(_) if reached => format!("connected as {account}"),
            // What the far end said, which is the only account of this
            // anybody here is entitled to give.
            Some(found) => found.summary.clone(),
            None => NOT_CHECKED.to_string(),
        },
        // **Only where something tried and ssh is what failed.** Offering it
        // for a machine nothing has dialled is a fix for a cause nothing
        // established, and it reads as confidently as one that was measured.
        remedy: (attempt.is_some() && !reached).then(|| {
            "Give the machine Firetower's public key — Add a machine shows it — then check again."
                .to_string()
        }),
    };
    let worker = ft_core::Requirement {
        name: "Worker".into(),
        available: false,
        // Not asked until ssh gets in, and a row that says "not checked" is
        // worth more than one that guesses.
        required: reached,
        detail: if reached {
            said.unwrap_or_else(|| "Firetower isn't installed on that machine.".into())
        } else {
            NOT_CHECKED.to_string()
        },
        remedy: reached.then(|| crate::install::one_liner(None)),
    };

    ft_core::Readiness {
        user: reached.then_some(account),
        checks: vec![ssh, worker],
    }
}
