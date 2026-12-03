//! The workspace limit policy, over HTTP.
//!
//! Three endpoints for a workspace's policy, and two for the one thing that
//! is not a workspace's: what the *next* workspace will be started with. In
//! particular there is **no per-session, per-team or per-profile policy
//! endpoint**: a session resolves this from its workspace, and a child
//! resolves its lead's workspace, which is the whole point of collapsing four
//! settings into one.
//!
//! The remembered default is read at one moment — when a workspace is created
//! without a policy — and never again, so it cannot become a second answer
//! that disagrees with a workspace's own.
//!
//! Reads pass at `Viewer` and writes at `Writer`, and a workspace somebody
//! holds no grant on is **absent rather than refused** — the same rule every
//! other kind follows, and the reason a 403 here would be a disclosure.

use super::access::whoever;
use super::{ApiError, ApiResult, ErrorCode};
use crate::auth::Principal;
use crate::limits::{Policy, PolicyEdit, Refused};
use crate::AppState;
use axum::{
    extract::{Path, State},
    Extension, Json,
};

/// A refusal somebody can act on, rather than a 500 with a backtrace in it.
///
/// The sentences are written in `limits.rs`, together, rather than assembled
/// here: they are what the form puts under the field.
fn wrote(e: anyhow::Error) -> ApiError {
    match e.downcast::<Refused>() {
        Ok(no) => ApiError::new(ErrorCode::InvalidRequest, no.to_string()),
        Err(e) => e.into(),
    }
}

#[utoipa::path(
    get, path = "/api/v1/workspaces/{workspace_id}/limit-policy", tag = "limits",
    params(("workspace_id" = String, Path, description = "Workspace id")),
    responses((status = 200, body = Policy), (status = 404, body = ApiError)),
)]
pub(super) async fn limit_policy(
    State(state): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(workspace_id): Path<String>,
) -> ApiResult<Json<Policy>> {
    let me = whoever(&p)?;
    state
        .limits
        .readable(me.id.as_str(), &workspace_id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("workspace"))
}

#[utoipa::path(
    put, path = "/api/v1/workspaces/{workspace_id}/limit-policy", tag = "limits",
    params(("workspace_id" = String, Path, description = "Workspace id")),
    request_body = PolicyEdit,
    responses((status = 200, body = Policy), (status = 400, body = ApiError), (status = 404, body = ApiError)),
)]
pub(super) async fn set_limit_policy(
    State(state): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(workspace_id): Path<String>,
    Json(edit): Json<PolicyEdit>,
) -> ApiResult<Json<Policy>> {
    let me = whoever(&p)?;
    // Every ticked plan has to be one this person could actually spend.
    // Offering a selection the switch then refuses would be a fresh instance
    // of the failure this work exists to remove.
    if let Some(selection) = &edit.selection {
        for account in selection {
            super::accounts::usable(&state.db, me.id.as_str(), account).await?;
        }
    }
    state
        .limits
        .change(me.id.as_str(), &workspace_id, &edit)
        .await
        .map_err(wrote)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("workspace"))
}

/// What a new workspace will be started with.
///
/// **A different question from every other endpoint here**, and the reason it
/// is a different endpoint: those act on a workspace that exists, this is what
/// the next one gets. It is read at one moment — when a workspace is created
/// without a policy — and never consulted again, so it cannot become a second
/// answer that disagrees with the workspace's own.
///
/// Absent means this person has never said, and a new workspace then gets
/// Smart over every plan they can spend. An empty selection is a different
/// answer: they ticked nothing, and work cannot start.
#[utoipa::path(
    get, path = "/api/v1/limit-policy/default", tag = "limits",
    responses((status = 200, body = Policy), (status = 401, body = ApiError)),
)]
pub(super) async fn default_limit_policy(
    State(state): State<AppState>,
    Extension(p): Extension<Principal>,
) -> ApiResult<Json<Option<Policy>>> {
    let me = whoever(&p)?;
    Ok(Json(state.limits.default_for(me.id.as_str()).await?))
}

/// Remember what to start the next workspace with.
///
/// **Only the new-workspace bar writes this.** Setting a policy on a workspace
/// that already exists deliberately does not, which is what the two surfaces
/// are for: one says *kept for new workspaces* and the other says nothing,
/// because it changes this workspace and only this one.
#[utoipa::path(
    put, path = "/api/v1/limit-policy/default", tag = "limits",
    request_body = PolicyEdit,
    responses((status = 200, body = Policy), (status = 400, body = ApiError)),
)]
pub(super) async fn set_default_limit_policy(
    State(state): State<AppState>,
    Extension(p): Extension<Principal>,
    Json(edit): Json<PolicyEdit>,
) -> ApiResult<Json<Policy>> {
    let me = whoever(&p)?;
    // The same gate the workspace endpoint keeps: a plan nobody could spend is
    // not one to start the next workspace with.
    if let Some(selection) = &edit.selection {
        for account in selection {
            super::accounts::usable(&state.db, me.id.as_str(), account).await?;
        }
    }
    Ok(Json(
        state
            .limits
            .remember_default(me.id.as_str(), &edit)
            .await
            .map_err(wrote)?,
    ))
}

/// Automatic switching back on, and the notice cleared with it.
///
/// The one-click half of "a failed switch is visible as a state and is
/// reversible". The other half is that a *transient* failure never turns it
/// off in the first place — see `accounts::fallback_tick`.
#[utoipa::path(
    post, path = "/api/v1/workspaces/{workspace_id}/limit-policy/resume", tag = "limits",
    params(("workspace_id" = String, Path, description = "Workspace id")),
    responses((status = 200, body = Policy), (status = 404, body = ApiError)),
)]
pub(super) async fn resume_limit_policy(
    State(state): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(workspace_id): Path<String>,
) -> ApiResult<Json<Policy>> {
    let me = whoever(&p)?;
    state
        .limits
        .resume(me.id.as_str(), &workspace_id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("workspace"))
}
