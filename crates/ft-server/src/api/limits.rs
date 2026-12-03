//! The workspace limit policy, over HTTP.
//!
//! Three endpoints and no fourth. In particular there is **no per-session,
//! per-team or per-profile policy endpoint**: a session resolves this from its
//! workspace, and a child resolves its lead's workspace, which is the whole
//! point of collapsing four settings into one.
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
