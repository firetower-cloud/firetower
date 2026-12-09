//! The repositories sessions cut worktrees from.
//!
//! Connecting one reaches for it first, on the host that would do the cloning:
//! only that machine knows what it can see, and an answer from anywhere else
//! would be a guess about someone else's network.

use super::access::acting_in;
use super::{credential_for, Acting, ApiError, ApiResult, ErrorCode};
use crate::auth::Principal;
use crate::vault::Key;
use crate::AppState;
use axum::{extract::Path, http::StatusCode, Extension, Json};
use ft_core::{Repo, RepoId};
use ft_proto::ProbeFailure;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Whoever is asking, and the repository they are asking about — if it is
/// theirs.
///
/// A repository is personal and does not move, so "may I see it" and "is it
/// mine" are the same question, and there is nothing to be granted. Every
/// write below goes through this. They went through nothing at all before, and
/// a member could rewrite any repository's setup script — a shell command the
/// worker runs in every session cut from it.
///
/// `not_found` rather than `Forbidden`: somebody else's repository is not
/// something you are being refused, it is something that does not exist as far
/// as you are concerned. Telling them apart tells a member which codebases
/// their colleagues work on.
/// Whose repositories these are. There is no connecting one as nobody: with
/// authentication off there is no owner to file it under, and a repository
/// with no owner is the state this module exists to prevent.
fn owner(principal: &Principal) -> ApiResult<&str> {
    principal.owner().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unauthorized,
            "a repository belongs to whoever connected it, so this needs signing in",
        )
    })
}

async fn mine(state: &AppState, principal: &Principal, id: &RepoId) -> ApiResult<Repo> {
    // The slug off the principal, not a lookup: it is the same label the path
    // was built from, and it is already in hand on every request.
    let slug = principal
        .user
        .as_ref()
        .map(|u| u.slug.as_str())
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;

    state
        .db
        .repo(id)
        .await?
        .filter(|r| r.path.root() == Some((ft_core::path::PERSONAL, slug)))
        .ok_or_else(|| ApiError::not_found("repository"))
}

#[utoipa::path(
    get, path = "/api/v1/repos", tag = "repos",
    responses((status = 200, body = Vec<Repo>)),
)]
pub(super) async fn list_repos(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<Vec<Repo>>> {
    let mut repos = state.db.repos_of(owner(&principal)?).await?;
    // Names only, and from one read of the vault rather than one per
    // repository. Nothing is decrypted: a screen that says how many variables a
    // session will bring has no business opening any of them.
    let held = state.vault.names_in(acting_in(&principal)?).await?;

    for repo in &mut repos {
        let scope = env_scope(&repo.id);
        repo.env = held
            .iter()
            .filter(|held| held.scope == scope)
            .map(|held| held.name.clone())
            .collect();
    }

    Ok(Json(repos))
}

/// Where a repository's variables live in the vault.
///
/// By id rather than by slug: a slug has a `/` in it, and these end up in a URL
/// path on the way to being revealed.
pub fn env_scope(id: &RepoId) -> String {
    format!("repo:{id}")
}

/// Change what a repository does before an agent starts.
///
/// Both fields are optional, and absent means "leave it alone" rather than
/// "clear it" — a form that edits one must not wipe the other.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepoChanges {
    /// A shell command, or an empty string to run nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<String>,
    /// Where to write the variables in the workspace, or an empty string for
    /// no file at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_file: Option<String>,
}

#[utoipa::path(
    patch, path = "/api/v1/repos/{id}", tag = "repos",
    params(("id" = String, Path, description = "Repository id")),
    request_body = RepoChanges,
    responses((status = 200, body = Repo), (status = 400, body = ApiError), (status = 404, body = ApiError)),
)]
pub(super) async fn update_repo(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<RepoChanges>,
) -> ApiResult<Json<Repo>> {
    let id = RepoId::from_stored(id);
    // The setup script is a shell command the worker runs in every session cut
    // from this repository. Of everything here, this is the one that had to be
    // closed first.
    mine(&state, &principal, &id).await?;

    // A path out of the workspace is not a path in it. The worker joins this
    // onto the worktree, and `../../.ssh/authorized_keys` would be joined just
    // as happily.
    let file = req.env_file.as_deref().map(str::trim);
    if let Some(path) = file.filter(|p| !p.is_empty()) {
        if path.starts_with('/') || path.split('/').any(|part| part == "..") {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                "the file goes somewhere inside the workspace — a relative path with no `..`",
            ));
        }
    }

    state
        .db
        .update_repo(
            &id,
            req.setup
                .as_deref()
                .map(|s| Some(s.trim()).filter(|s| !s.is_empty())),
            file.map(|p| Some(p).filter(|p| !p.is_empty())),
        )
        .await?;

    let repos = list_repos(Acting(state), Extension(principal)).await?;
    repos
        .0
        .into_iter()
        .find(|r| r.id == id)
        .map(Json)
        .ok_or_else(|| ApiError::not_found("repository"))
}

/// The variables a session on this repository will be given.
///
/// Names, never values. One value comes back from one route, the same one
/// everything else in the vault uses, and that route writes to the log first.
#[utoipa::path(
    get, path = "/api/v1/repos/{id}/env", tag = "repos",
    params(("id" = String, Path, description = "Repository id")),
    responses((status = 200, body = Vec<String>), (status = 404, body = ApiError)),
)]
pub(super) async fn list_repo_env(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<String>>> {
    let id = RepoId::from_stored(id);
    mine(&state, &principal, &id).await?;

    let scope = env_scope(&id);
    Ok(Json(
        state
            .vault
            .names_in(acting_in(&principal)?)
            .await?
            .into_iter()
            .filter(|held| held.scope == scope)
            .map(|held| held.name)
            .collect(),
    ))
}

/// Variables to hold for this repository.
///
/// Either typed one at a time, or pasted as a whole `.env` — the same route,
/// because they are the same thing arriving in two shapes, and the file is the
/// shape people already have.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewEnv {
    #[serde(default)]
    pub variables: Vec<EnvVariable>,
    /// A pasted `.env`, parsed here rather than in a browser: quoting is where
    /// this goes wrong, and there should be one implementation of it.
    #[serde(default)]
    pub dotenv: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EnvVariable {
    pub name: String,
    pub value: String,
}

/// What was stored, and what was not.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoredEnv {
    /// Every variable this repository now has, in order.
    pub names: Vec<String>,
    /// Lines that were skipped, and why — said rather than swallowed, because
    /// a variable that silently never arrives is a long afternoon.
    pub skipped: Vec<String>,
}

#[utoipa::path(
    put, path = "/api/v1/repos/{id}/env", tag = "repos",
    params(("id" = String, Path, description = "Repository id")),
    request_body = NewEnv,
    responses((status = 200, body = StoredEnv), (status = 400, body = ApiError), (status = 404, body = ApiError)),
)]
pub(super) async fn put_repo_env(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<NewEnv>,
) -> ApiResult<Json<StoredEnv>> {
    let id = RepoId::from_stored(id);
    // Values here are never readable back through the API, which made writing
    // them look harmless. It is not: overwriting somebody's variables changes
    // what their next session runs against.
    let repo = mine(&state, &principal, &id).await?;

    let mut keeping: Vec<ft_core::dotenv::Variable> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();

    for typed in req.variables {
        let name = typed.name.trim().to_string();
        match ft_core::dotenv::check(&name) {
            Ok(()) => keeping.push(ft_core::dotenv::Variable {
                name,
                value: typed.value,
            }),
            Err(reason) => skipped.push(reason),
        }
    }

    if let Some(text) = req.dotenv.as_deref() {
        let parsed = ft_core::dotenv::parse(text);
        keeping.extend(parsed.variables);
        skipped.extend(
            parsed
                .rejected
                .into_iter()
                .map(|r| format!("line {}: {}", r.line, r.reason)),
        );
    }

    if keeping.is_empty() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            if skipped.is_empty() {
                "nothing to store".to_string()
            } else {
                skipped.join("; ")
            },
        ));
    }

    let scope = env_scope(&id);
    for variable in &keeping {
        state
            .vault
            .put(
                // The repository's own variables, shared by everybody who
                // works on it. A personal override would be a second scope
                // read over this one, not a different value here.
                Key::shared(acting_in(&principal)?, &scope, &variable.name),
                &variable.value,
                &format!("set for {} on the repository screen", repo.slug),
            )
            .await?;
    }

    let names = list_repo_env(Acting(state), Extension(principal), Path(id.to_string()))
        .await?
        .0;
    Ok(Json(StoredEnv { names, skipped }))
}

#[utoipa::path(
    delete, path = "/api/v1/repos/{id}/env/{name}", tag = "repos",
    params(
        ("id" = String, Path, description = "Repository id"),
        ("name" = String, Path, description = "Variable name"),
    ),
    responses((status = 204), (status = 404, body = ApiError)),
)]
pub(super) async fn remove_repo_env(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path((id, name)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let id = RepoId::from_stored(id);
    let repo = mine(&state, &principal, &id).await?;

    state
        .vault
        .forget(
            Key::shared(acting_in(&principal)?, &env_scope(&id), &name),
            &format!("removed from {} on the repository screen", repo.slug),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Connect a repository. Nothing is cloned until a session needs it.
///
/// Connecting reaches for the remote anyway, and what it answers with is the
/// truth — a branch named by the caller is not taken over it, because one that
/// was accepted and then ignored is worse than one never asked for.
#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewRepo {
    /// `acme/backend`
    pub slug: String,
    /// Anything git can clone: a URL, or a path for a local repository.
    pub remote: String,
    /// Runs once per session, before the agent starts.
    #[serde(default)]
    pub setup: Option<String>,
    /// What the trunk is called, for a repository with no commits in it.
    ///
    /// Only then. A repository with commits says so itself and is believed
    /// over anybody; an empty one cannot — `ls-remote` on one answers with
    /// nothing at all, not even the name of the branch it would have — so
    /// without this the first session invents `main` and a repository set up
    /// for `master` quietly gets a second trunk. The picker knows the real
    /// name from the host's API and sends it here.
    #[serde(default)]
    pub default_branch: Option<String>,
    /// Which git host it came from, when the caller knows.
    ///
    /// The picker does — it is listing one host's repositories — and saying so
    /// is what makes two accounts on one hostname work: `github.com` names two
    /// hosts then, and the remote alone cannot say which. Left off, the
    /// hostname is matched instead, which is what every existing client sends
    /// and what every existing row means.
    #[serde(default)]
    pub provider: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProbeRequest {
    /// A URL or a path on the host that will do the cloning.
    pub remote: String,
}

/// What we learned by actually reaching for the repository.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProbeResponse {
    /// Derived from the remote, and editable before saving.
    pub slug: String,
    /// Read from the remote rather than assumed.
    ///
    /// For a repository with no commits there is nothing to read: a guess at
    /// `main`, which whoever is connecting it can correct before saving.
    pub default_branch: String,
    /// True when only this machine could clone it — an ssh remote or a path.
    #[serde(default)]
    pub only_here: bool,
    /// No commits in it yet.
    ///
    /// Said rather than refused. There is nothing to branch from, so the first
    /// session on it cuts a branch with no parent and its first push is what
    /// creates the trunk — which is worth knowing while looking at the form,
    /// and is not a reason to decline to record a URL.
    #[serde(default)]
    pub empty: bool,
}

/// Whether a remote is a directory here rather than something reachable.
pub(super) fn is_local_path(remote: &str) -> bool {
    remote.starts_with('/') || remote.starts_with('.') || remote.starts_with('~')
}

/// Whether every host could clone this, or only this one.
///
/// A token Firetower holds is sent with the work, so an https remote clones
/// anywhere with a route to it. Two shapes can't use one:
///
/// - `git@host:acme/thing` authenticates with an ssh key. Yours is on this
///   machine and travels nowhere, and git never asks the askpass helper, so the
///   token we attach is quietly ignored.
/// - a path is a directory that exists here and nowhere else.
///
/// Both clone perfectly on this machine and fail on every other one, so the
/// difference is worth saying at the moment a URL is pasted rather than during
/// a clone half an hour later.
pub(super) fn only_here(remote: &str) -> bool {
    let remote = remote.trim();
    if is_local_path(remote) {
        return true;
    }
    if remote.starts_with("ssh://") {
        return true;
    }
    // `git@host:path` — an `@` and a `:` before any `/`, which is the scp-like
    // form and not a URL.
    match remote.split_once('@') {
        Some((_, rest)) => rest
            .split_once(':')
            .is_some_and(|(host, _)| !host.contains('/')),
        None => false,
    }
}

/// `https://host/acme/backend.git` and `git@host:acme/backend.git` both give
/// `acme/backend`; a path gives its last component.
///
/// **`nested` is not cosmetic.** GitLab projects live inside groups that nest,
/// so `platform/infra/deploy` is one project three levels down — and GitLab
/// addresses a project by its *whole* path. Reading only the last two segments
/// gave `infra/deploy`, which names nothing: every call made with it came back
/// 404, from opening a merge request to reading an issue, and none of them said
/// why. The picker was never affected because it sends the slug the host gave
/// it; this is the paste path, and it was wrong on its own.
fn slug_from_remote(remote: &str, nested: bool) -> String {
    let trimmed = remote.trim().trim_end_matches('/').trim_end_matches(".git");

    if trimmed.starts_with('/') || trimmed.starts_with('.') || trimmed.starts_with('~') {
        return trimmed.rsplit('/').next().unwrap_or(trimmed).to_string();
    }

    // Past the scheme, then past the hostname. The scp-like form puts the path
    // after a `:` instead, and a URL's own `:` — a port — is before the first
    // `/`, so the two are told apart by looking at the host part only.
    let after_scheme = trimmed
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);
    let path = match after_scheme.split_once('/') {
        // A URL: everything after the hostname.
        Some((_, path)) if trimmed.contains("://") => path,
        // `git@host:acme/backend`.
        _ => after_scheme
            .split_once(':')
            .map(|(_, rest)| rest)
            .unwrap_or(after_scheme),
    };

    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [] => trimmed.to_string(),
        [name] => name.to_string(),
        // Every segment, for a host where a project can be three deep.
        _ if nested => parts.join("/"),
        [.., owner, name] => format!("{owner}/{name}"),
    }
}

/// Whether a remote is on a host where a project path can be more than two
/// segments.
///
/// Answered from the host when there is one. A remote on nothing we know keeps
/// the two-segment reading, which is right for GitHub, right for Gitea, and the
/// only safe guess for a git server nobody has told us about.
async fn nested_groups(state: &AppState, org: &crate::org::Org, remote: &str, owner: &str) -> bool {
    super::connection_for_remote_pub(state, org, remote, owner)
        .await
        .is_some_and(|c| c.kind.nested_groups)
}

/// Turn a refusal into something worth reading.
/// Which host was asked, for a message that would otherwise be about nothing
/// in particular. The answer depends entirely on the machine that gave it —
/// its network, its credentials, its git — so a failure has to name it.
fn asked(host: &ft_core::Host) -> String {
    host.name.clone()
}

/// `on` is the git host this remote belongs to, when it belongs to one.
///
/// Passed in rather than looked up, because looking one up is now a question
/// for the registry and this function is called from paths that have the answer
/// already — and "authorize GitLab (internal) first" is only useful when it
/// names the host the person is actually looking at.
fn probe_error(
    remote: &str,
    failure: ProbeFailure,
    host: &ft_core::Host,
    on: Option<&str>,
) -> ApiError {
    match failure {
        ProbeFailure::Denied => ApiError::new(
            ErrorCode::RepoAccessDenied,
            match on {
                Some(label) => format!(
                    "{remote} refused access. If it's private, authorize {label} first."
                ),
                None => format!(
                    "{remote} refused access. Firetower uses the git credentials \
                     already on the host — if `git ls-remote` works there, it works here."
                ),
            },
        ),
        // The bucket everything unrecognised falls into, so it is also where a
        // probe that timed out and a connection that dropped mid-question end
        // up. Naming the host is the difference between looking at the right
        // machine and looking at your own.
        ProbeFailure::Unreachable => ApiError::new(
            ErrorCode::RepoUnreachable,
            format!(
                "{} couldn't reach {remote}. If it works from a terminal there,                  check the control plane's log for what git said.",
                asked(host)
            ),
        ),
        ProbeFailure::NotARepository => ApiError::new(
            ErrorCode::RepoUnusable,
            format!("{remote} isn't a git repository"),
        ),
        ProbeFailure::GitMissing => ApiError::new(
            ErrorCode::RepoUnreachable,
            format!("git isn't installed on {}", asked(host)),
        ),
    }
}

/// A machine that can answer a question about a repository.
///
/// Any machine that is up and taking work, out of the ones this person may run
/// on. A repository belongs to no host — every host clones it with the same
/// provider token — so which machine looks is arbitrary; that one can is the
/// whole requirement.
///
/// This used to be the control plane's own container, always, which is why the
/// refusals said "this machine". Nothing runs there now, so the question is
/// which of the fleet is answering — and on a fresh install the answer is none
/// of them, which is a different sentence. See [`no_machine`].
///
/// `None` is not always a refusal: saving a URL does not need a worker, and
/// `create_repo` carries on without one.
async fn a_host_to_ask(state: &AppState, asking: &str) -> Option<ft_core::Host> {
    state
        .db
        .hosts_for(asking, crate::access::Level::Writer)
        .await
        .ok()?
        .into_iter()
        .find(|h| h.state == ft_core::HostState::Online && !h.drained)
}

/// Why nothing could read it — which of two problems this is.
///
/// A fleet nobody has added a machine to yet and a fleet whose machines are
/// all down have different answers, and the one message for both named a
/// machine that no longer exists: "this machine's worker isn't running".
///
/// `savable` is for the paths where the URL is still worth keeping. Listing a
/// repository's branches is not one of them — it is already saved.
async fn no_machine(state: &AppState, asking: &str, remote: &str, savable: bool) -> ApiError {
    let any = state
        .db
        .hosts_for(asking, crate::access::Level::Writer)
        .await
        .map(|hosts| !hosts.is_empty())
        .unwrap_or(false);

    ApiError::new(
        ErrorCode::HostUnreachable,
        match (any, savable) {
            (false, _) => "No machine is connected yet, and a repository is read by a machine. \
                           Add one under Compute, then try again."
                .to_string(),
            (true, true) => format!(
                "No machine is answering, so nothing can read {remote}. The URL can still be \
                 saved and read when one comes back."
            ),
            (true, false) => format!("No machine is answering, so nothing can read {remote}."),
        },
    )
}

/// Can we reach it, and what is it called?
///
/// Answered by a worker, because the worker is what holds the credentials and
/// what will do the clone. Anything decided here would be a guess about someone
/// else's network.
#[utoipa::path(
    post, path = "/api/v1/repos/probe", tag = "repos",
    request_body = ProbeRequest,
    responses(
        (status = 200, body = ProbeResponse),
        (status = 400, body = ApiError),
        (status = 409, body = ApiError, description = "The remote refused us"),
    ),
)]
pub(super) async fn probe_repo(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(req): Json<ProbeRequest>,
) -> ApiResult<Json<ProbeResponse>> {
    // Asked with this person's token: whether *they* can reach it is the
    // question, and somebody else's access is not an answer to it.
    let asking = principal.owner().unwrap_or("");
    let remote = req.remote.trim();
    if remote.is_empty() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "paste a repository URL or a path",
        ));
    }

    // Which git host this is on, if any — needed twice below, for how to read
    // the path and for whose name to put in a refusal.
    let org = acting_in(&principal)?;
    let on = super::connection_for_remote_pub(&state, org, remote, asking)
        .await
        .map(|c| c.label.clone());
    let nested = nested_groups(&state, org, remote, asking).await;

    let host = match a_host_to_ask(&state, asking).await {
        Some(host) => host,
        None => return Err(no_machine(&state, asking, remote, true).await),
    };
    let info = state
        .fleet
        .probe(
            &host.id,
            remote,
            credential_for(&state, org, remote, asking, &format!("checking {remote}")).await,
        )
        .await
        .map_err(|e| ApiError::new(ErrorCode::HostUnreachable, format!("{e:#}")))?
        .map_err(|f| probe_error(remote, f, &host, on.as_deref()))?;

    Ok(Json(ProbeResponse {
        slug: slug_from_remote(remote, nested),
        default_branch: info.default_branch,
        only_here: only_here(remote),
        empty: info.empty,
    }))
}

#[utoipa::path(
    post, path = "/api/v1/repos", tag = "repos",
    request_body = NewRepo,
    responses((status = 201, body = Repo), (status = 400, body = ApiError)),
)]
pub(super) async fn create_repo(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(req): Json<NewRepo>,
) -> ApiResult<(StatusCode, Json<Repo>)> {
    let asking = principal.owner().unwrap_or("");
    let remote = req.remote.trim();
    if remote.is_empty() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "a repository needs a remote",
        ));
    }

    // Looked at when something can look, and saved either way.
    //
    // Reading the remote catches a typo while the person who made it is still
    // on the form, and it is where the trunk's real name comes from. Neither is
    // worth refusing to record a URL over: the row is a URL, and a session that
    // clones it later answers the same question against the machine that
    // actually matters.
    let mut trunk = None;

    let org = acting_in(&principal)?;
    let on = super::connection_for_remote_pub(&state, org, remote, asking).await;

    // A filesystem path belongs to the execution host selected at launch.
    // The control plane may be in a container or on another machine entirely.
    // Defer reading its default branch until that worker can check it.
    if let Some(host) = a_host_to_ask(&state, asking)
        .await
        .filter(|_| !is_local_path(remote))
    {
        match state
            .fleet
            .probe(
                &host.id,
                remote,
                credential_for(&state, org, remote, asking, &format!("connecting {remote}")).await,
            )
            .await
        {
            Ok(Ok(info)) => {
                // An empty repository has no trunk to read, so the probe's
                // answer is its own guess at `main`. Whoever is connecting it
                // may know better — the picker has the name from the host's
                // API — and is believed in that one case and no other.
                trunk = Some(match info.empty {
                    true => req
                        .default_branch
                        .as_deref()
                        .map(str::trim)
                        .filter(|b| !b.is_empty())
                        .unwrap_or(&info.default_branch)
                        .to_string(),
                    false => info.default_branch,
                });
            }

            // Facts about what was typed, and true from any machine.
            Ok(Err(f @ (ProbeFailure::NotARepository | ProbeFailure::Denied))) => {
                return Err(probe_error(
                    remote,
                    f,
                    &host,
                    on.as_ref().map(|c| c.label.as_str()),
                ))
            }

            // Facts about this machine right now — a network that is down, a
            // worker that stopped answering. Neither says anything about the
            // repository, so the URL is kept and read later.
            Ok(Err(f)) => {
                tracing::info!(remote, ?f, "saving without checking it");
            }
            Err(e) => {
                tracing::info!(remote, "saving without checking it: {e:#}");
            }
        }
    }

    let slug = match req.slug.trim() {
        "" => slug_from_remote(remote, on.as_ref().is_some_and(|c| c.kind.nested_groups)),
        given => given.to_string(),
    };

    // Which host it came from, written down. The picker names one; a pasted
    // remote is matched on its hostname here and the answer kept, so the row
    // stays right afterwards even if a second host at the same address is added
    // later.
    let connection = match req
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        Some(named) => state.connections.get(named).await.map(|c| c.id.clone()),
        None => on.as_ref().map(|c| c.id.clone()),
    };

    let repo = state
        .db
        .ensure_repo(
            &slug,
            remote,
            trunk.as_deref(),
            req.setup.as_deref(),
            // Whose it is, not merely who brought it in. Required: with
            // authentication off there is nobody to own one, and a repository
            // with no owner is the state this whole change exists to remove.
            owner(&principal)?,
            connection.as_deref(),
        )
        .await?;

    Ok((StatusCode::CREATED, Json(repo)))
}

/// The branches a session can start from.
///
/// Asked of the remote rather than read from a cached list: a branch pushed a
/// minute ago should be offerable, and the probe that answers this is the same
/// one that validated the repository in the first place.
#[utoipa::path(
    get, path = "/api/v1/repos/{id}/branches", tag = "repos",
    params(("id" = String, Path, description = "Repository id")),
    responses((status = 200, body = Branches), (status = 404, body = ApiError)),
)]
pub(super) async fn repo_branches(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Branches>> {
    let asking = owner(&principal)?;
    // Theirs, or not found. Lower severity than the two on the session path —
    // what leaks is a remote address and a branch list rather than a secret —
    // and the same root: an id from the request, looked up without the person
    // who sent it.
    let repo = state
        .db
        .repo_of(asking, &RepoId::from_stored(id))
        .await?
        .ok_or_else(|| ApiError::not_found("repository"))?;

    let org = acting_in(&principal)?;
    let on = super::connection_for_repo(&state, org, &repo, asking).await;

    let host = match a_host_to_ask(&state, asking).await {
        Some(host) => host,
        None => return Err(no_machine(&state, asking, &repo.remote, false).await),
    };
    let info = state
        .fleet
        .probe(
            &host.id,
            &repo.remote,
            super::credential_for_repo(
                &state,
                org,
                &repo,
                asking,
                &format!("listing branches of {}", repo.slug),
            )
            .await,
        )
        .await
        .map_err(|e| ApiError::new(ErrorCode::HostUnreachable, format!("{e:#}")))?
        .map_err(|f| {
            probe_error(
                &repo.remote,
                f,
                &host,
                on.as_ref().map(|c| c.label.as_str()),
            )
        })?;

    Ok(Json(Branches {
        default_branch: repo
            .default_branch
            .filter(|_| info.empty)
            .unwrap_or(info.default_branch),
        branches: info.branches,
        empty: info.empty,
    }))
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Branches {
    /// For an empty repository, the trunk it is going to have: the name
    /// recorded when it was connected, since the remote cannot say.
    pub default_branch: String,
    pub branches: Vec<String>,
    /// No commits, so no branches either. The one in `default_branch` does not
    /// exist yet, and the first session is what creates it.
    #[serde(default)]
    pub empty: bool,
}

/// Disconnect a repository.
///
/// Refuses while sessions are still running on it — silently orphaning live
/// work is worse than making someone finish or stop it first. The on-disk
/// mirror is a cache and stays; it is not this button's business.
#[utoipa::path(
    delete, path = "/api/v1/repos/{id}", tag = "repos",
    params(("id" = String, Path, description = "Repository id")),
    responses((status = 204), (status = 404, body = ApiError), (status = 409, body = ApiError)),
)]
pub(super) async fn delete_repo(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let id = RepoId::from_stored(id);
    let repo = mine(&state, &principal, &id).await?;

    let live = state.db.live_sessions_for_repo(&repo.slug).await?;
    if !live.is_empty() {
        return Err(ApiError::new(
            ErrorCode::RepoInUse,
            format!(
                "{} still has {} running: {}",
                repo.slug,
                if live.len() == 1 {
                    "a session".to_string()
                } else {
                    format!("{} sessions", live.len())
                },
                live.join(", ")
            ),
        ));
    }

    state.db.delete_repo(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_here_is_told_apart_from_a_remote() {
        assert!(is_local_path("/Users/kevin/code/backend"));
        assert!(is_local_path("./backend"));
        assert!(!is_local_path("https://github.com/acme/backend.git"));
        assert!(!is_local_path("git@github.com:acme/backend.git"));
    }

    #[test]
    fn a_slug_comes_out_of_whatever_shape_the_remote_is() {
        for (remote, expected) in [
            ("https://github.com/acme/backend.git", "acme/backend"),
            ("https://github.com/acme/backend", "acme/backend"),
            ("git@github.com:acme/backend.git", "acme/backend"),
            ("ssh://git@git.example.com/acme/backend.git", "acme/backend"),
            ("/Users/kevin/code/backend", "backend"),
            ("/Users/kevin/code/backend/", "backend"),
            // A port in the URL is not the scp form's colon.
            (
                "https://git.example.com:8443/acme/backend.git",
                "acme/backend",
            ),
        ] {
            assert_eq!(slug_from_remote(remote, false), expected, "{remote}");
        }
    }

    /// GitLab addresses a project by its whole path, and groups nest. Read two
    /// segments deep this came out as `infra/deploy` — a project that does not
    /// exist — and every call made with it was a 404 with nothing saying why:
    /// opening a merge request, reading an issue, asking what became of one.
    #[test]
    fn a_nested_project_keeps_every_segment_of_its_path() {
        for (remote, expected) in [
            (
                "https://git.acme.internal/platform/infra/deploy.git",
                "platform/infra/deploy",
            ),
            (
                "git@git.acme.internal:platform/infra/deploy.git",
                "platform/infra/deploy",
            ),
            // Two segments is still two segments.
            ("https://git.acme.internal/acme/web.git", "acme/web"),
        ] {
            assert_eq!(slug_from_remote(remote, true), expected, "{remote}");
        }

        // And a host with no nesting keeps the old reading, which is what makes
        // this safe to switch on per host rather than everywhere.
        assert_eq!(
            slug_from_remote("https://github.com/acme/web.git", false),
            "acme/web"
        );
    }

    /// Every machine is reached over ssh, so a fixture is one.
    fn at(host: &str) -> ft_core::Compute {
        ft_core::Compute::Server {
            host: host.into(),
            user: None,
            port: None,
            key: ft_core::SshKey::Default,
            host_key: None,
        }
    }

    fn somewhere(name: &str, compute: ft_core::Compute) -> ft_core::Host {
        ft_core::Host {
            machine: None,
            id: ft_core::HostId::new(),
            name: name.into(),
            state: ft_core::HostState::Online,
            path: ft_core::ResourcePath::personal("kevin", "localhost"),
            compute,
            lease: None,
            drained: false,
            cpus: None,
            memory_mb: None,
            worker_version: None,
            diagnosis: None,
            docker: ft_core::DockerState::default(),
            capacity: None,
            reconnecting: false,
        }
    }

    #[test]
    fn a_refusal_on_a_known_host_points_at_authorizing_it() {
        let e = probe_error(
            "https://github.com/acme/private.git",
            ProbeFailure::Denied,
            &somewhere("build-box", at("10.0.4.7")),
            Some("GitHub"),
        );
        assert!(e.message.contains("authorize GitHub"), "{}", e.message);

        // The host's own label, not the kind's: with two GitLabs connected,
        // "authorize GitLab first" does not say which one.
        let named = probe_error(
            "https://git.acme.internal/acme/private.git",
            ProbeFailure::Denied,
            &somewhere("build-box", at("10.0.4.7")),
            Some("GitLab (internal)"),
        );
        assert!(
            named.message.contains("GitLab (internal)"),
            "{}",
            named.message
        );
    }

    #[test]
    fn a_refusal_anywhere_else_points_at_the_credentials_already_there() {
        let e = probe_error(
            "/Users/kevin/code/backend",
            ProbeFailure::Denied,
            &somewhere("build-box", at("10.0.4.7")),
            None,
        );
        assert!(e.message.contains("ls-remote"), "{}", e.message);
    }

    /// The answer depends entirely on the machine that gave it — its network,
    /// its credentials, its git. A failure that doesn't say which machine sends
    /// you to check the wrong one, which is exactly what happened.
    #[test]
    fn a_failure_says_which_machine_was_asked() {
        let e = probe_error(
            "https://github.com/acme/thing.git",
            ProbeFailure::Unreachable,
            &somewhere("fire-01", at("fire-01")),
            None,
        );
        assert!(e.message.contains("fire-01"), "{}", e.message);

        // What it is called, not where it is: the name is the one thing on
        // screen beside it, and an address nobody chose is not an answer to
        // "which machine".
        let named = probe_error(
            "https://github.com/acme/thing.git",
            ProbeFailure::Unreachable,
            &somewhere("build-box", at("10.0.4.7")),
            None,
        );
        assert!(named.message.contains("build-box"), "{}", named.message);
    }
}

#[cfg(test)]
mod portability_tests {
    use super::only_here;

    /// The token Firetower holds is sent with the work, so an https remote is
    /// the same everywhere. These two are not, and both look like they are.
    #[test]
    fn an_ssh_remote_and_a_path_only_work_on_this_machine() {
        assert!(only_here("git@github.com:acme/thing.git"));
        assert!(only_here("ssh://git@github.com/acme/thing.git"));
        assert!(only_here("/Users/kevin/code/thing"));
        assert!(only_here("~/code/thing"));
        assert!(only_here("./thing"));
    }

    #[test]
    fn an_https_remote_travels() {
        assert!(!only_here("https://github.com/acme/thing.git"));
        assert!(!only_here("https://user@github.com/acme/thing.git"));
        assert!(!only_here("http://internal.example/acme/thing.git"));
    }
}
