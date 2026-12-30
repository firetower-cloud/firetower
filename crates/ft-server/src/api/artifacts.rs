//! What somebody has published, and where to open it.
//!
//! Listed by owner rather than by session: an artifact outlives the workspace
//! that produced it, so "the artifacts in this session" is a filter on the
//! list and not the shape of it.

use axum::{extract::Path, http::HeaderMap, Extension, Json};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::conversation::host_to_work_in;
use super::sessions::session_context;
use super::{Acting, ApiError, ApiResult, ErrorCode};
use crate::auth::Principal;
use crate::db::ArtifactRow;
use crate::AppState;

/// One artifact, with the address it can be opened at.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    #[serde(flatten)]
    pub row: ArtifactRow,
    /// Ready to put in an `iframe` or paste into a tab.
    pub url: String,
    /// Where the picture of it is, for an `<img>` in a library or a transcript.
    ///
    /// Always an address, even before anything has rendered the page —
    /// `hasPoster` is what says whether it answers yet. Two fields rather than
    /// an optional URL because the client needs to tell "no picture taken" from
    /// "no picture possible", and only the first of those is worth queueing.
    pub poster_url: String,
}

/// One row, as the API presents it.
///
/// Built in one place because four handlers return this shape and three of
/// them used to assemble it by hand — which is how `posterUrl` would have
/// arrived on the list and been missing from the thing `publish` hands back.
fn present(state: &AppState, headers: &HeaderMap, row: ArtifactRow) -> Artifact {
    let id = ft_core::ArtifactId::from_stored(row.id.clone());

    // **The version has to be in the address.**
    //
    // The path alone names the *artifact*, and the picture is served with
    // `immutable` — which was a straightforward lie, because publishing a new
    // version changes what that one path answers with. A browser that had v1's
    // poster was told it could keep it for a year, so it never asked again:
    // the artifact moved to v3 and the library went on drawing v1 with nothing
    // to say it was stale.
    //
    // A query string rather than a second signed path: it costs nothing to
    // verify, the signature still covers the only thing that grants access,
    // and the server ignores it — it always serves whatever is current. All it
    // does is make the cache key move when the version does, which is exactly
    // what `immutable` needs to be true.
    let poster_url = match &row.version_id {
        Some(version) => format!("{}?v={version}", state.names.poster_path(&id)),
        None => state.names.poster_path(&id),
    };

    Artifact {
        url: state
            .names
            .artifact_url(scheme_of(headers), port_of(headers), &id),
        poster_url,
        row,
    }
}

/// Everything this person has published.
#[utoipa::path(
    get, path = "/api/v1/artifacts", tag = "artifacts",
    responses((status = 200, body = Vec<Artifact>), (status = 401, body = ApiError)),
)]
pub(super) async fn list_artifacts(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<Artifact>>> {
    let owner = principal
        .owner()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "Sign in to see your artifacts."))?;

    let rows = state.db.artifacts_of(owner).await?;

    Ok(Json(
        rows.into_iter()
            .map(|row| present(&state, &headers, row))
            .collect(),
    ))
}

/// What the workspaces in one project have published.
///
/// **Here rather than in `api::projects`, because it is a filter on this list
/// and not a shape of its own** — the same argument the module opens with for
/// "the artifacts in this session". `present` is what builds a row, and one
/// handler is not a reason to widen it.
///
/// **Two gates, and they are not the same gate.** The project has to be
/// visible, or this is a 404 like every other read of one. Then each artifact
/// is filtered by its *own* path: an artifact is born at its owner's root
/// rather than in the workspace's directory, so being let into a project
/// grants nothing over what its workspaces made. Somebody who can see the
/// project and none of its artifacts gets an empty list, which is how many of
/// them they could open.
#[utoipa::path(
    get, path = "/api/v1/projects/{id}/artifacts", tag = "artifacts",
    params(("id" = String, Path, description = "Project id")),
    responses((status = 200, body = Vec<Artifact>), (status = 404, body = ApiError)),
)]
pub(super) async fn project_artifacts(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<Artifact>>> {
    let owner = principal
        .owner()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "Sign in to see your artifacts."))?;

    if state.projects.one(owner, &id).await?.is_none() {
        return Err(ApiError::not_found("project"));
    }

    let rows = state.db.artifacts_in_project(owner, &id).await?;

    Ok(Json(
        rows.into_iter()
            .map(|row| present(&state, &headers, row))
            .collect(),
    ))
}

/// Where one artifact can be opened.
#[utoipa::path(
    get, path = "/api/v1/artifacts/{id}/address", tag = "artifacts",
    params(("id" = String, Path, description = "Artifact id")),
    responses((status = 200, body = Artifact), (status = 404, body = ApiError)),
)]
pub(super) async fn artifact_address(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Json<Artifact>> {
    let owner = principal
        .owner()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "Sign in to open an artifact."))?;

    let row = state
        .db
        .artifact_of(owner, &ft_core::ArtifactId::from_stored(id))
        .await?
        .ok_or_else(|| ApiError::not_found("artifact"))?;

    Ok(Json(present(&state, &headers, row)))
}

/// The same two questions `forwards.rs` answers, for the same reason: only the
/// request that arrived knows what address the browser is actually using.
fn scheme_of(headers: &HeaderMap) -> &'static str {
    let forwarded = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if forwarded.eq_ignore_ascii_case("https") {
        "https"
    } else {
        "http"
    }
}

fn port_of(headers: &HeaderMap) -> Option<u16> {
    if let Some(p) = headers
        .get("x-forwarded-port")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse().ok())
    {
        return Some(p);
    }
    let host = headers.get(axum::http::header::HOST)?.to_str().ok()?;
    let (_, port) = host.rsplit_once(':')?;
    port.parse().ok()
}

/// A new name for an artifact.
///
/// **Not `Rename`.** A host already registers one of those, and utoipa keys a
/// schema by its short name — so a second `Rename` silently becomes whichever
/// the generator reached last, and the clients typecheck against a shape the
/// server never sends. `SkillNaming` exists for the same reason.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactNaming {
    pub title: String,
}

/// Rename an artifact.
///
/// The title is what a person calls it. The slug — the folder the agent writes
/// into, and what a republish is matched on — is deliberately untouched.
#[utoipa::path(
    patch, path = "/api/v1/artifacts/{id}", tag = "artifacts",
    params(("id" = String, Path, description = "Artifact id")),
    request_body = ArtifactNaming,
    responses((status = 200, body = Artifact), (status = 400, body = ApiError), (status = 404, body = ApiError)),
)]
pub(super) async fn rename_artifact(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ArtifactNaming>,
) -> ApiResult<Json<Artifact>> {
    let owner = principal
        .owner()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "Sign in to rename."))?;

    let title = body.title.trim();
    if title.is_empty() || title.chars().count() > 200 {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "a title is between one and two hundred characters",
        ));
    }

    let artifact = ft_core::ArtifactId::from_stored(id.clone());
    if !state.db.rename_artifact(owner, &artifact, title).await? {
        // Not found and not allowed answer the same way on purpose: telling
        // somebody a thing exists but is not theirs is itself a disclosure.
        return Err(ApiError::not_found("artifact"));
    }

    let row = state
        .db
        .artifact_of(owner, &artifact)
        .await?
        .ok_or_else(|| ApiError::not_found("artifact"))?;

    Ok(Json(present(&state, &headers, row)))
}

/// Remove an artifact.
///
/// There is no undo and nothing to restore from: the bytes live here and
/// nowhere else once the workspace that produced them is gone. The client
/// asks before calling this; the server does not ask twice.
#[utoipa::path(
    delete, path = "/api/v1/artifacts/{id}", tag = "artifacts",
    params(("id" = String, Path, description = "Artifact id")),
    responses((status = 204), (status = 404, body = ApiError)),
)]
pub(super) async fn delete_artifact(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<axum::http::StatusCode> {
    let owner = principal
        .owner()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "Sign in to delete."))?;

    let artifact = ft_core::ArtifactId::from_stored(id);
    if !state.db.delete_artifact(owner, &artifact).await? {
        // Not found and not permitted answer alike: saying "it exists but is
        // not yours" is itself a disclosure.
        return Err(ApiError::not_found("artifact"));
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Every sentence this module can refuse with, in one place.
///
/// **None of them is a detail from somewhere else.** `ApiError`'s own
/// documentation says the message is *for humans and logs* and that the
/// interface should switch on `code` and write its own copy — so what goes
/// here is a sentence, and the thing that actually went wrong goes to
/// `tracing::warn!` beside it, where an operator can read it and a customer
/// cannot.
///
/// That was not true of this module and the silence fix made it visible: a
/// failed publish returned `format!("{e:#}")` over an `anyhow` error, so a
/// unique-constraint violation reached the browser as
/// `duplicate key value violates unique constraint "artifacts_by_path"` —
/// a schema detail, on a screen, in a product where the whole point of the
/// surrounding work is that one tenant learns nothing about the deployment.
/// The worker's `errno` strings went the same way by the same route.
///
/// Lowercase and un-terminated, which is this API's register: they are
/// fragments a client may compose, not finished lines. The finished lines
/// are `desktop/src/ui/artifacts/publishing.ts`.
pub(crate) mod words {
    /// The machine is connected and could not read the workspace.
    ///
    /// `ErrorCode::ActionFailed`, which is what `api::sessions::act` gives a
    /// worker that tried and said no.
    pub(crate) const UNREADABLE: &str = "the host could not read this session's workspace";

    /// We could not ask the machine at all.
    ///
    /// Verbatim from `api::sessions::session_context`, which is the sentence
    /// this product already uses for a machine that is not answering. A
    /// second phrasing of one refusal is a second thing to keep right.
    pub(crate) const UNREACHABLE: &str = "the host running this session isn't responding";

    /// Something on our side did not finish. The cause is in the log.
    pub(crate) const NOT_SAVED: &str = "this artifact could not be saved";
}

/// Where a session writes the artifacts it publishes.
///
/// Under the session's own directory, which is already outside git — the same
/// reasoning `attachments.rs` gives: a mock-up is an output of the work, not
/// part of it, and should never turn up in the pull request.
pub const DIR: &str = ".firetower/artifacts";

/// The most one version may weigh. Past this it is an asset, not a document.
const BIGGEST: u64 = 5 * 1024 * 1024;

/// How many files one artifact may be. A page and its handful of assets.
const MOST_FILES: usize = 40;

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Publish {
    /// The folder under `.firetower/artifacts/`.
    pub slug: String,
    /// What a person should call it. Falls back to the slug.
    #[serde(default)]
    pub title: Option<String>,
}

/// Publish what a session wrote, as a new version.
///
/// The bytes are *copied* out of the workspace rather than read on every
/// request. That is the whole difference between this and a preview: a minute
/// after the last session in a workspace ends, `reclaim.rs` takes the
/// workspace — and the artifact has to still be there.
#[utoipa::path(
    post, path = "/api/v1/sessions/{id}/artifacts", tag = "artifacts",
    params(("id" = String, Path, description = "Session id")),
    request_body = Publish,
    responses(
        (status = 201, body = Artifact),
        (status = 400, body = ApiError),
        (status = 404, body = ApiError),
        // A machine that would not answer, a session that has ended, or a
        // worker that tried and could not read the folder.
        (status = 409, body = ApiError),
        // A write that did not land. The interface draws this one and
        // nothing else: it is the only point at which the folder is known
        // to be a page and the publish is known to have failed.
        (status = 500, body = ApiError),
    ),
)]
pub(super) async fn publish_artifact(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<Publish>,
) -> ApiResult<(axum::http::StatusCode, Json<Artifact>)> {
    let owner = principal
        .owner()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "Sign in to publish."))?
        .to_string();
    let session = ft_core::SessionId::from_stored(id.clone());
    let (session_row, host) = session_context(&state, &principal, &session).await?;

    // One label and nothing else: this becomes a directory to read and, later,
    // a row keyed by it. A separator here would reach outside the folder.
    let slug = req.slug.trim().to_string();
    if slug.is_empty()
        || slug.len() > 64
        || !slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "an artifact's folder is lowercase letters, digits and hyphens",
        ));
    }

    let root = format!("{DIR}/{slug}");
    // **Three outcomes, three answers, and the detail stays here.** This
    // read `format!("{e:#}")` for the outer and `why` for the inner, which
    // put the worker's `errno` on a screen the moment the client stopped
    // discarding these. `InvalidRequest` was also the wrong code for the
    // inner one: nothing the caller sent was wrong.
    let listing = match state.fleet.list_files(&host, &session, &root).await {
        Ok(Ok(entries)) => entries,
        Ok(Err(why)) => {
            tracing::warn!(session = %session, slug = %slug, "reading an artifact: {why}");
            return Err(ApiError::new(ErrorCode::ActionFailed, words::UNREADABLE));
        }
        Err(e) => {
            tracing::warn!(session = %session, slug = %slug, "reading an artifact: {e:#}");
            return Err(ApiError::new(
                ErrorCode::HostUnreachable,
                words::UNREACHABLE,
            ));
        }
    };

    let mut files = Vec::new();
    let mut total = 0u64;
    for entry in listing.iter().filter(|e| !e.directory && !e.link) {
        if files.len() >= MOST_FILES {
            break;
        }
        total += entry.size;
        if total > BIGGEST {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                format!(
                    "that artifact is over {} MB. Inline what it needs, or make it smaller —                      this is a document, not a bundle",
                    BIGGEST / 1_048_576
                ),
            ));
        }
        let path = format!("{root}/{}", entry.name);
        let (_, mut chunks) = match state.fleet.read_file(&host, &session, &path).await {
            Ok(Ok(open)) => open,
            Ok(Err(why)) => {
                tracing::warn!(session = %session, path = %path, "reading an artifact: {why}");
                return Err(ApiError::new(ErrorCode::ActionFailed, words::UNREADABLE));
            }
            Err(e) => {
                tracing::warn!(session = %session, path = %path, "reading an artifact: {e:#}");
                return Err(ApiError::new(
                    ErrorCode::HostUnreachable,
                    words::UNREACHABLE,
                ));
            }
        };

        let mut body = Vec::new();
        while let Some(chunk) = chunks.recv().await {
            body.extend_from_slice(&chunk);
        }
        files.push((
            entry.name.clone(),
            crate::artifact::content_type_of(&entry.name),
            body,
        ));
    }

    // A page is what makes this an artifact rather than a folder of assets.
    let entry = if files.iter().any(|(p, _, _)| p == "index.html") {
        "index.html".to_string()
    } else {
        files
            .iter()
            .find(|(p, _, _)| p.ends_with(".html"))
            .map(|(p, _, _)| p.clone())
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::InvalidRequest,
                    format!("nothing in {root} is an HTML page. An artifact needs an index.html"),
                )
            })?
    };

    // **The organisation off the request, not off the owner's account.**
    // It used to be `db.org_of_user`, which read `users.org_id` — so somebody
    // who had switched organisations would publish into the one they signed
    // up in. M3 takes that column away and this is the call site the
    // compiler could not find, because it went through a different path to
    // the same answer.
    let org = super::access::acting_in(&principal)?.as_str().to_string();
    let title = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or(&slug)
        .to_string();

    // **The database's own words do not leave this process.** `?` here
    // meant `ApiError::from(anyhow::Error)`, which is
    // `format!("{e:#}")` — so a constraint violation went to the browser
    // naming the index it broke. That is a schema detail on a customer's
    // screen, and it is how the `artifacts_by_path` collision was first
    // read: as Postgres, by whoever happened to open the console.
    let (artifact, version) = state
        .db
        .publish_artifact(
            &owner,
            &org,
            &slug,
            &title,
            &entry,
            &files,
            Some(session.as_str()),
            Some(session_row.name.as_str()),
        )
        .await
        .map_err(|e| {
            tracing::warn!(session = %session, slug = %slug, "publishing an artifact: {e:#}");
            ApiError::new(ErrorCode::Internal, words::NOT_SAVED)
        })?;

    // Version 0: the slug is tombstoned — the person deleted it, and the folder
    // the agent left behind must not bring it back. Report it as published, so
    // the client's watcher marks it done and stops retrying, but keep it
    // deleted. `artifact_of_any` finds the tombstoned row to hand back.
    if version == 0 {
        let row = state
            .db
            .artifact_of_any(&owner, &artifact)
            .await
            .map_err(|e| {
                tracing::warn!(artifact = %artifact, "reading back an artifact: {e:#}");
                ApiError::new(ErrorCode::Internal, words::NOT_SAVED)
            })?
            .ok_or_else(|| ApiError::not_found("artifact"))?;
        return Ok((
            axum::http::StatusCode::OK,
            Json(present(&state, &headers, row)),
        ));
    }

    tracing::info!(artifact = %artifact, version, files = files.len(), "published an artifact");

    let row = state
        .db
        .artifact_of(&owner, &artifact)
        .await
        .map_err(|e| {
            tracing::warn!(artifact = %artifact, "reading back an artifact: {e:#}");
            ApiError::new(ErrorCode::Internal, words::NOT_SAVED)
        })?
        .ok_or_else(|| ApiError::not_found("artifact"))?;

    Ok((
        axum::http::StatusCode::CREATED,
        Json(present(&state, &headers, row)),
    ))
}

/// Publish every artifact folder a session has written, as its finished bytes.
///
/// The client-side watcher only publishes the workspace a person is *looking
/// at*, and it fingerprints a folder once — so a child off in its own
/// workspace, or one captured a beat before it finished writing `index.html`,
/// ends up unpublished or blank and never re-captured. This runs when a session
/// hands back, from the control plane, for whatever it is reading: the agent is
/// done, so the bytes are complete, and `db.publish_artifact` drops a version
/// identical to the current one — so calling it on every hand-back is cheap and
/// supersedes a stale blank version with the real page.
///
/// Best effort throughout: a missing folder, an unreachable host or a file that
/// will not read is skipped, not surfaced. Nobody asked for this directly.
pub(crate) async fn capture_session_artifacts(
    fleet: &crate::fleet::Fleet,
    db: &crate::db::Db,
    host: &ft_core::HostId,
    session: &ft_core::SessionId,
) {
    let Ok(Some(row)) = db.session(session).await else {
        return;
    };
    let owner = row.owner.as_str();
    // The *session's* organisation. There is no request here — a worker has
    // just finished and the control plane is sweeping up what it left — so
    // the row is what answers, and it is the right answer rather than a
    // stand-in: the artifact belongs to the workspace it came out of.
    let Ok(Some(org)) = db.org_of_session(session).await else {
        return;
    };

    let folders = match fleet.list_files(host, session, DIR).await {
        Ok(Ok(entries)) => entries,
        _ => return,
    };

    for dir in folders.into_iter().filter(|e| e.directory && !e.link) {
        let slug = dir.name.clone();
        // The same shape a slug must be, so a stray directory name is passed
        // over rather than rejected loudly.
        if slug.is_empty()
            || slug.len() > 64
            || !slug
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            continue;
        }

        let root = format!("{DIR}/{slug}");
        let Ok(Ok(listing)) = fleet.list_files(host, session, &root).await else {
            continue;
        };

        let mut files = Vec::new();
        let mut total = 0u64;
        let mut over = false;
        for entry in listing.iter().filter(|e| !e.directory && !e.link) {
            if files.len() >= MOST_FILES {
                break;
            }
            total += entry.size;
            if total > BIGGEST {
                over = true;
                break;
            }
            let path = format!("{root}/{}", entry.name);
            let Ok(Ok((_, mut chunks))) = fleet.read_file(host, session, &path).await else {
                continue;
            };
            let mut body = Vec::new();
            while let Some(chunk) = chunks.recv().await {
                body.extend_from_slice(&chunk);
            }
            files.push((
                entry.name.clone(),
                crate::artifact::content_type_of(&entry.name),
                body,
            ));
        }
        // A folder that is only assets, too heavy, or has no page is not an
        // artifact — leave it for the person to publish by hand if they meant it.
        if over || files.is_empty() {
            continue;
        }
        let entry = if files.iter().any(|(p, _, _)| p == "index.html") {
            "index.html".to_string()
        } else {
            match files.iter().find(|(p, _, _)| p.ends_with(".html")) {
                Some((p, _, _)) => p.clone(),
                None => continue,
            }
        };

        let title = slug.replace('-', " ");
        match db
            .publish_artifact(
                owner,
                &org,
                &slug,
                &title,
                &entry,
                &files,
                Some(session.as_str()),
                Some(row.name.as_str()),
            )
            .await
        {
            // Version 0 means the slug is tombstoned — deleted by the person.
            // Leave it; the hand-back must not resurrect what they removed.
            Ok((_artifact, 0)) => {}
            Ok((artifact, version)) => {
                tracing::info!(%artifact, version, slug, "captured an artifact on hand-back")
            }
            Err(e) => tracing::warn!("capturing artifact {slug} on hand-back: {e:#}"),
        }
    }
}

/// Every file of a version in one archive, deflated.
///
/// What Download sends, and what a mention of a page with assets beside it
/// sends too — the attach frame carries one file, and the assets have to stay
/// next to the page that refers to them.
fn zipped(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, ApiError> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    let mut buffer = std::io::Cursor::new(Vec::new());
    let mut zipped = zip::ZipWriter::new(&mut buffer);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (path, body) in files {
        zipped
            .start_file(path, options)
            .map_err(|e| ApiError::new(ErrorCode::Internal, format!("{e}")))?;
        zipped
            .write_all(body)
            .map_err(|e| ApiError::new(ErrorCode::Internal, format!("{e}")))?;
    }
    // `finish` consumes the writer and hands the sink back, which is also
    // what releases the borrow on the buffer.
    zipped
        .finish()
        .map_err(|e| ApiError::new(ErrorCode::Internal, format!("{e}")))?;
    Ok(buffer.into_inner())
}

/// What a mention asks for.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Mention {
    pub artifact_id: String,
}

/// Where a mentioned artifact landed, and what to call it.
///
/// `Placed` with a name on it: the chip in the composer carries the title and
/// the version, and should not have to look them up again on the way back.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Mentioned {
    /// Where it is, relative to the workspace — what to say to the agent, and
    /// what the agent can open.
    pub path: String,
    pub slug: String,
    pub title: String,
    pub version: i32,
}

/// Hand an artifact to a session's agent.
///
/// **A mention is an attachment.** The page goes into the workspace through
/// the same frame a dropped file takes, lands beside the other attachments,
/// and is only *named* in the turn — so it costs the agent no context until
/// it opens the file, and it works for every agent, because every agent reads
/// files. No worker change and no protocol bump, which is the reason it is
/// shaped this way.
///
/// Not under `.firetower/artifacts/`: the client publishes whatever appears
/// there, and a mention must never republish.
///
/// Two checks, both ones that already exist. The asker must be able to
/// *speak* in the session — the owner, as for any turn, since a mention
/// becomes part of one — and must be able to *see* the artifact, by the rule
/// the library applies. A mention of what this session itself made copies
/// nothing: the folder is already there, and the answer names it.
#[utoipa::path(
    post, path = "/api/v1/sessions/{id}/mention", tag = "artifacts",
    params(("id" = String, Path, description = "Session id")),
    request_body = Mention,
    responses((status = 200, body = Mentioned), (status = 404, body = ApiError), (status = 409, body = ApiError)),
)]
pub(super) async fn mention_artifact(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<Mention>,
) -> ApiResult<Json<Mentioned>> {
    let owner = principal
        .owner()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "Sign in to mention an artifact."))?;
    let session = ft_core::SessionId::from_stored(id);
    let host = host_to_work_in(&state, &principal, &session).await?;

    let artifact = ft_core::ArtifactId::from_stored(req.artifact_id);
    let row = state
        .db
        .artifact_of(owner, &artifact)
        .await?
        .ok_or_else(|| ApiError::not_found("artifact"))?;

    // Made here. The agent wrote it, so it is already in the workspace, at
    // the path the handle will name.
    if row.from_session_id.as_deref() == Some(session.as_str()) {
        let entry = state
            .db
            .artifact_current(&artifact)
            .await?
            .map(|v| v.entry)
            .unwrap_or_else(|| "index.html".to_string());
        return Ok(Json(Mentioned {
            path: format!("{DIR}/{}/{entry}", row.slug),
            slug: row.slug,
            title: row.title,
            version: row.version,
        }));
    }

    let (slug, version, files) = state
        .db
        .artifact_bundle(&artifact)
        .await?
        .ok_or_else(|| ApiError::not_found("artifact"))?;

    // One file is the page, and goes as itself. Several go as one zip.
    let (name, bytes) = match files.as_slice() {
        [(_, body)] => (format!("{slug}-v{version}.html"), body.clone()),
        _ => (format!("{slug}-v{version}.zip"), zipped(&files)?),
    };

    let path = state
        .fleet
        .run_action(
            &host,
            &session,
            ft_proto::Action::Attach {
                name,
                data: ft_proto::encode(&bytes),
            },
            None,
        )
        .await
        .map_err(|e| ApiError::new(ErrorCode::HostUnreachable, format!("{e:#}")))?
        .map_err(|why| ApiError::new(ErrorCode::ActionFailed, why))?;

    Ok(Json(Mentioned {
        path,
        slug,
        title: row.title,
        version,
    }))
}

/// The most a picture of a page may weigh.
///
/// A 1180-wide render scaled to 640 lands well under this. The cap is here so
/// that a client which hands back a full-resolution screen, or something that
/// is not a thumbnail at all, is refused rather than stored.
const BIGGEST_POSTER: usize = 4 * 1024 * 1024;

/// Keep a picture of a version.
///
/// Uploaded by whichever client rendered it rather than taken here: the
/// control plane has no browser and `docs/artifacts.md` is right that it
/// should not grow one. Every client already is one.
///
/// Addressed by *version*, not by artifact, because that is what the picture
/// is of. A republish makes a new version with no poster, which is the signal
/// to take another — there is no invalidation to perform and no way for this
/// to overwrite a picture of bytes somebody is still looking at.
#[utoipa::path(
    put, path = "/api/v1/artifact-versions/{id}/poster", tag = "artifacts",
    params(("id" = String, Path, description = "Artifact version id")),
    request_body(content = Vec<u8>, content_type = "image/png"),
    responses((status = 204), (status = 400, body = ApiError), (status = 404, body = ApiError)),
)]
pub(super) async fn put_artifact_poster(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult<axum::http::StatusCode> {
    let owner = principal
        .owner()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "Sign in to publish."))?;

    if body.len() > BIGGEST_POSTER {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "that is larger than a thumbnail should ever be",
        ));
    }

    // Checked rather than trusted, because this is served back with an
    // `image/png` content type: storing whatever arrived would let a caller
    // choose the bytes a browser is told to read as an image.
    if !body.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "a poster is a PNG",
        ));
    }

    if state
        .db
        .artifact_version_visible_to(owner, &id)
        .await?
        .is_none()
    {
        return Err(ApiError::not_found("artifact"));
    }

    // `false` means somebody else photographed it first, which is a success
    // from here: the version has its picture and this one is redundant.
    state.db.set_artifact_poster(&id, &body).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Whether a worker's refusal to list a directory means **there is no such
/// directory**.
///
/// The one failure that is not a fault. A session publishes nothing until
/// its agent writes into `.firetower/artifacts/`, so for most sessions that
/// directory has never existed, and reporting its absence would make an
/// ordinary workspace look broken every three seconds.
///
/// **It is a string match, and that is a compromise with a direction.** The
/// worker has the `std::io::ErrorKind` in hand and the wire does not carry
/// it: `ToServer::Listed` is `Result<Vec<FileEntry>, String>`, and widening
/// it is a protocol change every already-installed worker would have to
/// understand before the control plane could rely on it. What crosses is
/// `anyhow`'s rendering of `std::fs::read_dir`'s error, which on every
/// platform a worker runs on contains `std::io::Error`'s text for `ENOENT`.
///
/// If this match ever stops holding, the failure is that a missing
/// directory is reported as unreadable — **loud, and wrong in the direction
/// this ticket is about**. The shape that was there before was wrong in the
/// other direction, silently, and that is what cost a release.
///
/// It can go when the wire carries the kind. `nothing_there_is_not_a_fault`
/// and `a_worker_that_cannot_read_is_a_fault` are what hold it until then.
pub(crate) fn nothing_there(why: &str) -> bool {
    let why = why.to_ascii_lowercase();
    // Unix, which is every machine a worker runs on today.
    why.contains("no such file or directory")
        // Windows, whose `ENOENT` reads differently. Here so that a port is
        // not a silent behaviour change in this function.
        || why.contains("cannot find the file")
        || why.contains("cannot find the path")
}

/// One artifact folder a session has written, and whether it has changed.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub name: String,
    /// Changes whenever the folder's contents do.
    ///
    /// Sizes and modification times of the files inside, not of the directory:
    /// editing a file in place leaves the directory's own mtime untouched, so
    /// a fingerprint taken from the directory would say "unchanged" for
    /// exactly the edit somebody just asked for.
    pub fingerprint: String,
}

/// Which artifact folders a session has written, and a fingerprint of each.
///
/// The client polls this rather than the control plane watching the stream:
/// a guess that misses costs a card appearing late, never a lost artifact.
#[utoipa::path(
    get, path = "/api/v1/sessions/{id}/artifacts", tag = "artifacts",
    params(("id" = String, Path, description = "Session id")),
    responses(
        (status = 200, body = Vec<Folder>),
        (status = 404, body = ApiError),
        // **409 is new and the document has to say so.** The interface
        // switches on `code`, and a status the generated client was never
        // told about is one no screen can have a branch for. `SessionEnded`
        // and `HostUnreachable` were always reachable here through
        // `session_context`; `ActionFailed` is what a worker that tried and
        // could not now answers, instead of an empty list.
        (status = 409, body = ApiError),
    ),
)]
pub(super) async fn session_artifact_folders(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<Folder>>> {
    let session = ft_core::SessionId::from_stored(id);
    let (_, host) = session_context(&state, &principal, &session).await?;

    // **An empty list means the directory is empty, and nothing else.**
    //
    // This read `_ => return Ok(Json(Vec::new()))` — every failure, however
    // it arrived, reported as "this session has published nothing". The
    // client's watcher then had nothing to publish and said so to nobody,
    // and the two layers between an agent writing a page and a person
    // seeing it both answered "there is nothing here" when what they meant
    // was "we could not find out". An artifact that fails this way is
    // indistinguishable from one that was never written, which is why the
    // defect underneath it went a release without being noticed.
    //
    // The three outcomes are now three answers. `reached::record` writes one
    // line per request with the status it ended on, so an honest status is
    // also what makes this path visible to whoever is reading the access
    // record; a handler that answers 200 to a failure is invisible there by
    // construction.
    let listing = match state.fleet.list_files(&host, &session, DIR).await {
        Ok(Ok(entries)) => entries,
        // The session has published nothing, which is most of them. The
        // directory is made by the agent writing into it and by nothing
        // else, so its absence is the ordinary state and not a fault.
        Ok(Err(why)) if nothing_there(&why) => Vec::new(),
        // The worker read the workspace and could not answer: a permission,
        // a path that is a file, a disk that will not read. The request was
        // not wrong, so this is not `InvalidRequest`; the machine tried and
        // refused, which is what `ActionFailed` is for — the same code
        // `api::sessions::act` gives a worker that says no.
        Ok(Err(why)) => {
            tracing::warn!(session = %session, host = %host, "listing artifacts: {why}");
            return Err(ApiError::new(ErrorCode::ActionFailed, words::UNREADABLE));
        }
        // We could not ask at all. `session_context` has already found the
        // host connected, so this is a send that failed or an answer that
        // never came.
        Err(e) => {
            tracing::warn!(session = %session, host = %host, "listing artifacts: {e:#}");
            return Err(ApiError::new(
                ErrorCode::HostUnreachable,
                words::UNREACHABLE,
            ));
        }
    };

    // **All at once, not one after another.** This is polled every few seconds
    // for as long as a workspace is open, and it used to `await` each folder's
    // listing in turn — so a session with four artifacts paid four round trips
    // to the worker, serially, every time, and the whole thing took as long as
    // the slowest machine four times over. They do not depend on each other.
    //
    // The protocol has no recursive listing and adding one would mean a wire
    // change that every already-deployed worker would have to understand, so
    // this is the version of the fix that needs nothing on the other end:
    // still N requests, now one request's worth of waiting.
    let inside =
        futures::future::join_all(listing.into_iter().filter(|e| e.directory && !e.link).map(
            |entry| {
                let state = &state;
                let host = &host;
                let session = &session;
                async move {
                    let files = state
                        .fleet
                        .list_files(host, session, &format!("{DIR}/{}", entry.name))
                        .await;
                    (entry.name, files)
                }
            },
        ))
        .await;

    let mut folders = Vec::new();
    for (name, files) in inside {
        // **One folder's failure is that folder's, and it is logged
        // rather than returned.**
        //
        // This briefly answered the whole request with a 409 when any one
        // folder would not list, on the grounds that silently dropping a
        // folder is the outer swallow one level down. It is, and the cure
        // was worse: a workspace with four artifacts and one unreadable
        // directory published **none** of them, where before it published
        // three. A fix for artifacts not appearing that stops artifacts
        // appearing is not a fix, and QA caught it by running the same
        // fixture against both builds.
        //
        // The other three folders are real answers and the client can act
        // on them. This one is a line in the log with the session and the
        // folder on it, which is what an operator needs and what the
        // access record points at.
        let files = match files {
            Ok(Ok(files)) => files,
            // The folder went away between the two listings, which is an
            // ordinary race: the agent writes these directories while this
            // polls every three seconds. Not worth a line.
            Ok(Err(why)) if nothing_there(&why) => continue,
            Ok(Err(why)) => {
                tracing::warn!(session = %session, folder = %name, "listing an artifact: {why}");
                continue;
            }
            Err(e) => {
                tracing::warn!(session = %session, folder = %name, "listing an artifact: {e:#}");
                continue;
            }
        };
        let mut parts: Vec<String> = files
            .iter()
            .filter(|f| !f.directory)
            .map(|f| {
                format!(
                    "{}:{}:{}",
                    f.name,
                    f.size,
                    f.modified.map(|m| m.timestamp_millis()).unwrap_or(0)
                )
            })
            .collect();
        parts.sort();
        folders.push(Folder {
            name,
            fingerprint: parts.join("|"),
        });
    }

    // Order is the directory's, which `join_all` preserves, but the listing
    // itself is the worker's — so sort to make the response stable. The client
    // compares fingerprints per folder, not the list, but a stable order is
    // what makes two responses diffable by eye when one of them is wrong.
    folders.sort_by(|a, b| a.name.cmp(&b.name));

    Ok(Json(folders))
}

/// An artifact as a file somebody can send to anyone.
///
/// **This is the only sharing that reaches outside your network.** The control
/// plane is deliberately not on the public internet, so a link — signed,
/// unauthenticated, "public" — is still only openable by somebody who can
/// reach this machine. For a client, or a friend, the URL is not partly useful
/// but useless, and an export is the whole answer.
///
/// Always a zip, even for the one-file case. A download that is sometimes an
/// `.html` and sometimes a `.zip` is two behaviours to explain and two paths to
/// get wrong, and the saving is a few hundred bytes.
#[utoipa::path(
    get, path = "/api/v1/artifacts/{id}/download", tag = "artifacts",
    params(("id" = String, Path, description = "Artifact id")),
    responses((status = 200, description = "A zip of the current version"), (status = 404, body = ApiError)),
)]
pub(super) async fn download_artifact(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<axum::response::Response, ApiError> {
    let owner = principal
        .owner()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "Sign in to download."))?;

    // Ownership is checked here even though serving the artifact itself is not:
    // this endpoint is on the authenticated API, and an export is the one place
    // where "whose is this" is both answerable and cheap.
    let artifact = ft_core::ArtifactId::from_stored(id);
    if state.db.artifact_of(owner, &artifact).await?.is_none() {
        return Err(ApiError::not_found("artifact"));
    }

    let (slug, version, files) = state
        .db
        .artifact_bundle(&artifact)
        .await?
        .ok_or_else(|| ApiError::not_found("artifact"))?;

    let bytes = zipped(&files)?;

    let name = format!("{slug}-v{version}.zip");
    axum::response::Response::builder()
        .header(axum::http::header::CONTENT_TYPE, "application/zip")
        .header(axum::http::header::CONTENT_LENGTH, bytes.len())
        .header(
            axum::http::header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}\"", name.replace('"', "")),
        )
        .body(axum::body::Body::from(bytes))
        .map_err(|e| ApiError::new(ErrorCode::Internal, format!("{e:#}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Principal;
    use ft_core::SessionId;
    use std::sync::Arc;

    /// A signed-in owner, a session of theirs on a stand-in worker, and the
    /// state to call handlers with — the arrangement `annotations.rs` uses.
    async fn fixture() -> (
        AppState,
        Principal,
        SessionId,
        Arc<crate::forward::testing::Worker>,
    ) {
        let (db, who) = crate::db::Db::open_for_test_owned().await.unwrap();
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let user = accounts
            .user_by_name(&accounts.org().await.unwrap(), "admin")
            .await
            .unwrap()
            .unwrap();
        let principal = Principal {
            subject: "admin".into(),
            via: crate::auth::Via::Session,
            user: Some(user),
            org: Some(accounts.org().await.unwrap()),
        };
        let host = db.ensure_test_host("localhost", &who).await.unwrap();
        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &who,
            None,
            "Mention test",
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
        let fleet = crate::fleet::Fleet::new(db.clone());
        let worker = crate::forward::testing::worker();
        fleet.supervise(host.id, worker.clone()).await;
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
        (
            AppState {
                paywall: Default::default(),
                seats: Default::default(),
                // Off, which is every deployment that has not set the variable.
                provisioning: Default::default(),
                billing: Default::default(),
                invitations: crate::invitations::Invitations::new(db.pool().clone()),
                skills: crate::skills::Skills::new(db.pool().clone()),
                roles: crate::roles::Roles::new(db.pool().clone()),
                agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
                projects: crate::projects::Projects::new(db.pool().clone()),
                environments: crate::environments::Environments::new(db.pool().clone()),
                limits: crate::limits::Limits::new(db.pool().clone()),
                updates: crate::updates::Updates::new(db.pool().clone()),
                policy: crate::auth::Policy::open(),
                // Not read: these fixtures stand up components rather than a
                // door. The default row is what every installation has, so a
                // fixture that reached the database for it would be asserting
                // about a value it did not set.
                sign_in: crate::auth::SignIn::new(crate::auth::Policy::open(), db.pool().clone()),
                access: crate::access::Access::new(db.pool().clone()),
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
                public_url: "http://localhost:3000".into(),
                api_url: "http://localhost:4400".into(),
                machines: None,
                selling: None,
                google: None,
            },
            principal,
            id,
            worker,
        )
    }

    fn page(body: &[u8]) -> (String, String, Vec<u8>) {
        (
            "index.html".to_string(),
            "text/html; charset=utf-8".to_string(),
            body.to_vec(),
        )
    }

    /// Publish as the real path does, stamped with the session that made it
    /// when there was one.
    async fn publish(
        state: &AppState,
        owner: &str,
        slug: &str,
        files: Vec<(String, String, Vec<u8>)>,
        from: Option<&SessionId>,
    ) -> ft_core::ArtifactId {
        let org = crate::org::Org::resolved(state.db.org().await.unwrap());
        state
            .db
            .publish_artifact(
                owner,
                org.as_str(),
                slug,
                "Pricing, three tiers",
                "index.html",
                &files,
                from.map(|s| s.as_str()),
                from.map(|_| "pricing rework"),
            )
            .await
            .unwrap()
            .0
    }

    async fn mention(
        state: &AppState,
        principal: &Principal,
        session: &SessionId,
        artifact: &ft_core::ArtifactId,
    ) -> ApiResult<Mentioned> {
        mention_artifact(
            Acting(state.clone()),
            Extension(principal.clone()),
            Path(session.to_string()),
            Json(Mention {
                artifact_id: artifact.to_string(),
            }),
        )
        .await
        .map(|json| json.0)
    }

    #[tokio::test]
    async fn a_mention_places_the_page_beside_the_attachments_and_says_where() {
        let (state, principal, session, worker) = fixture().await;
        let owner = principal.owner().unwrap().to_string();
        let artifact = publish(
            &state,
            &owner,
            "pricing",
            vec![page(b"<html>one</html>")],
            None,
        )
        .await;

        let mentioned = mention(&state, &principal, &session, &artifact)
            .await
            .unwrap();

        assert_eq!(mentioned.path, ".firetower/attachments/pricing-v1.html");
        assert_eq!(mentioned.slug, "pricing");
        assert_eq!(mentioned.title, "Pricing, three tiers");
        assert_eq!(mentioned.version, 1);

        // The bytes went over as the page itself, under the name the answer
        // gave back.
        let actions = worker.actions.lock().unwrap();
        assert_eq!(actions.len(), 1);
        match &actions[0] {
            ft_proto::Action::Attach { name, data } => {
                assert_eq!(name, "pricing-v1.html");
                assert_eq!(ft_proto::decode(data).unwrap(), b"<html>one</html>");
            }
            other => panic!("not an attachment: {other:?}"),
        }
    }

    /// The folder is already in the workspace, so nothing travels and the
    /// handle names the page where the agent wrote it.
    #[tokio::test]
    async fn what_this_session_made_is_named_in_place() {
        let (state, principal, session, worker) = fixture().await;
        let owner = principal.owner().unwrap().to_string();
        let artifact = publish(
            &state,
            &owner,
            "checkout",
            vec![page(b"<html>here</html>")],
            Some(&session),
        )
        .await;

        let mentioned = mention(&state, &principal, &session, &artifact)
            .await
            .unwrap();

        assert_eq!(mentioned.path, ".firetower/artifacts/checkout/index.html");
        assert_eq!(mentioned.version, 1);
        assert!(worker.actions.lock().unwrap().is_empty());
    }

    /// Deleting an artifact is final. The agent's folder is still on disk, so
    /// the watcher — or a hand-back — publishes the slug again; it must not
    /// come back.
    #[tokio::test]
    async fn a_deleted_artifact_is_not_resurrected() {
        let (state, principal, session, _worker) = fixture().await;
        let owner = principal.owner().unwrap().to_string();
        let org = crate::org::Org::resolved(state.db.org().await.unwrap());

        let artifact = publish(
            &state,
            &owner,
            "ghost",
            vec![page(b"<p>boo")],
            Some(&session),
        )
        .await;
        assert_eq!(state.db.artifacts_of(&owner).await.unwrap().len(), 1);

        assert!(state.db.delete_artifact(&owner, &artifact).await.unwrap());
        assert!(
            state.db.artifacts_of(&owner).await.unwrap().is_empty(),
            "the list still shows a deleted artifact"
        );

        // The republish that used to resurrect it: same slug, same bytes.
        let (again, version) = state
            .db
            .publish_artifact(
                &owner,
                org.as_str(),
                "ghost",
                "Pricing, three tiers",
                "index.html",
                &[page(b"<p>boo")],
                Some(session.as_str()),
                None,
            )
            .await
            .unwrap();
        assert_eq!(version, 0, "a tombstoned slug was published again");
        assert_eq!(again, artifact, "the tombstone kept its id");
        assert!(
            state.db.artifacts_of(&owner).await.unwrap().is_empty(),
            "a deleted artifact came back"
        );
    }

    /// A page with assets beside it goes as one zip, with every file in it.
    #[tokio::test]
    async fn several_files_travel_as_one_zip() {
        let (state, principal, session, worker) = fixture().await;
        let owner = principal.owner().unwrap().to_string();
        let artifact = publish(
            &state,
            &owner,
            "funnel",
            vec![
                page(b"<html><link rel=stylesheet href=style.css></html>"),
                (
                    "style.css".to_string(),
                    "text/css; charset=utf-8".to_string(),
                    b"body{color:red}".to_vec(),
                ),
            ],
            None,
        )
        .await;

        let mentioned = mention(&state, &principal, &session, &artifact)
            .await
            .unwrap();
        assert_eq!(mentioned.path, ".firetower/attachments/funnel-v1.zip");

        let actions = worker.actions.lock().unwrap();
        let ft_proto::Action::Attach { name, data } = &actions[0] else {
            panic!("not an attachment: {:?}", actions[0]);
        };
        assert_eq!(name, "funnel-v1.zip");
        let bytes = ft_proto::decode(data).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut names: Vec<String> = archive
            .file_names()
            .map(|name| name.unwrap().to_string())
            .collect();
        names.sort();
        assert_eq!(names, vec!["index.html", "style.css"]);
        let mut css = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("style.css").unwrap(), &mut css)
            .unwrap();
        assert_eq!(css, "body{color:red}");
    }

    /// Somebody else's artifact, filed at their own root, is not found —
    /// the same answer the library gives — and nothing reaches the worker.
    #[tokio::test]
    async fn an_artifact_the_asker_cannot_see_is_not_found() {
        let (state, principal, session, worker) = fixture().await;
        let org = crate::org::Org::resolved(state.db.org().await.unwrap());
        let (lisa, _password) = state
            .accounts
            .create_user(
                &org,
                "lisa",
                "lisa@example.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();
        let hers = publish(
            &state,
            lisa.id.as_str(),
            "secret",
            vec![page(b"<html>hers</html>")],
            None,
        )
        .await;

        let error = mention(&state, &principal, &session, &hers)
            .await
            .unwrap_err();
        assert!(matches!(error.code, ErrorCode::NotFound), "{error:?}");
        assert!(worker.actions.lock().unwrap().is_empty());
    }

    /// A session that is not the asker's is not found either: a mention
    /// becomes part of a turn, and a turn is the owner's to send.
    #[tokio::test]
    async fn a_stranger_to_the_session_is_told_nothing() {
        let (state, principal, session, worker) = fixture().await;
        let owner = principal.owner().unwrap().to_string();
        let artifact = publish(
            &state,
            &owner,
            "pricing",
            vec![page(b"<html>one</html>")],
            None,
        )
        .await;

        let mut stranger = principal.clone();
        stranger.user.as_mut().unwrap().id = ft_core::UserId::from_stored("u_someone_else");

        let error = mention(&state, &stranger, &session, &artifact)
            .await
            .unwrap_err();
        assert!(matches!(error.code, ErrorCode::NotFound), "{error:?}");
        assert!(worker.actions.lock().unwrap().is_empty());
    }

    /// **Two gates, and they are not the same gate.**
    ///
    /// The project has to be visible, or this is a 404 like every other read
    /// of one — somebody holding no grant is not told it exists. And the
    /// artifacts come back through `filed_where` on their *own* paths, which
    /// is what makes being let into a project grant nothing over what its
    /// workspaces made.
    #[tokio::test]
    async fn a_project_lists_what_its_workspaces_published_and_is_absent_to_everyone_else() {
        let (state, principal, session, _worker) = fixture().await;
        let me = principal.user.clone().unwrap();
        let owner = me.id.as_str().to_string();

        let project = state
            .projects
            .create(
                crate::api::access::acting_in(&principal).unwrap(),
                &owner,
                &crate::projects::Root::Personal(me.slug.clone()),
                &crate::projects::NewProject {
                    name: "Acme".into(),
                    description: None,
                    directory_id: None,
                    environment_id: None,
                },
            )
            .await
            .unwrap();
        let workspace =
            sqlx::query_scalar::<_, String>("SELECT workspace_id FROM sessions WHERE id = $1")
                .bind(session.as_str())
                .fetch_one(state.db.pool())
                .await
                .unwrap();
        assert!(state
            .projects
            .assign(&owner, &workspace, project.as_str())
            .await
            .unwrap());

        publish(
            &state,
            &owner,
            "pricing",
            vec![page(b"<html>one</html>")],
            Some(&session),
        )
        .await;

        let listed = project_artifacts(
            Acting(state.clone()),
            Extension(principal.clone()),
            HeaderMap::new(),
            Path(project.to_string()),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].row.title, "Pricing, three tiers");
        // The same shape the library hands back, so one component draws both.
        assert!(listed[0].poster_url.contains("?v="));

        // Somebody with no grant on the project is not told it exists.
        let ana = state
            .accounts
            .create_user(
                crate::api::access::acting_in(&principal).unwrap(),
                "ana",
                "ana@example.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0;
        let hers = Principal {
            subject: "ana".into(),
            via: crate::auth::Via::Session,
            user: Some(ana),
            org: principal.org.clone(),
        };
        let error = project_artifacts(
            Acting(state.clone()),
            Extension(hers),
            HeaderMap::new(),
            Path(project.to_string()),
        )
        .await
        .unwrap_err();
        assert!(matches!(error.code, ErrorCode::NotFound), "{error:?}");
    }
}
