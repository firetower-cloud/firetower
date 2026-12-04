//! The workspace limit policy, over HTTP.
//!
//! Three endpoints for a workspace's policy, and three for the one thing that
//! is not a workspace's: what the *next* workspace will be started with. In
//! particular there is **no per-session, per-team or per-profile policy
//! endpoint**: a session resolves this from its workspace, and a child
//! resolves its lead's workspace, which is the whole point of collapsing four
//! settings into one.
//!
//! The remembered default is read at one moment — when a workspace is created
//! without a policy — and never again, so it cannot become a second answer
//! that disagrees with a workspace's own. `new-workspace` reads what that
//! moment *would* produce, from the same function that produces it, so that
//! showing somebody the policy in advance costs no second definition of it.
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
    //
    // **The nested lists too, which were not checked at all.** A saved
    // selection is a set of plans somebody picks later, so an unchecked one is
    // the same hole a turn further out: a name that activates an account this
    // person was never entitled to spend.
    for account in edit.selection.iter().flatten().chain(
        edit.selections
            .iter()
            .flatten()
            .flat_map(|s| &s.account_ids),
    ) {
        super::accounts::usable(&state.db, me.id.as_str(), account).await?;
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
    // `Option<Policy>`, because `null` is one of the two answers and the
    // generated client has to say so. Typed as `Policy` it read as a promise
    // the server does not make, and the desk handled the null anyway —
    // correctly, and against its own types.
    responses((status = 200, body = Option<Policy>), (status = 401, body = ApiError)),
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
    // The merge base when nothing has been remembered yet is *what a new
    // workspace would get now*, not an empty policy — so a write naming only
    // the mode keeps the plans the bar was showing when it was clicked.
    let usable: Vec<String> = super::accounts::spendable(&state, me.id.as_str())
        .await?
        .into_iter()
        .map(|a| a.id)
        .collect();
    let effective = state.limits.seed_for(me.id.as_str(), &usable).await?;
    Ok(Json(
        state
            .limits
            .remember_default(me.id.as_str(), &edit, &effective)
            .await
            .map_err(wrote)?,
    ))
}

/// **What a workspace created right now would be started with.**
///
/// The new-workspace bar has to show somebody the policy before the workspace
/// exists, and until this existed the only way to answer that was for the
/// client to recompute it from the accounts it had in hand. That is a
/// client-side mirror of a server rule, which is the thing this whole feature
/// was written to remove — `exhausted()` in `accounts.ts` disagreeing with
/// `quota.rs` is the same mistake one year older, and it is why the desk has
/// been offering switches the server would never make. Deleting one mirror and
/// adding another in the same change is not a trade worth making.
///
/// So the server answers it, from [`crate::limits::Limits::seed_for`] — the
/// same call `ensure` makes when the workspace is actually created. The two
/// cannot drift.
///
/// Never null, unlike the remembered default beside it: there is always an
/// answer to *what would this be*, even when nobody has chosen one. Same shape
/// as a workspace's own policy, so the bar draws it with the code it already
/// has.
#[utoipa::path(
    get, path = "/api/v1/limit-policy/new-workspace", tag = "limits",
    responses((status = 200, body = Policy), (status = 401, body = ApiError)),
)]
pub(super) async fn new_workspace_limit_policy(
    State(state): State<AppState>,
    Extension(p): Extension<Principal>,
) -> ApiResult<Json<Policy>> {
    let me = whoever(&p)?;
    // `spendable` is the one definition of "a plan this person could actually
    // run on", and it is what `create_session_as` hands `ensure`. Asked here
    // for the same reason and in the same words, so the figure the bar shows
    // is the figure the workspace gets.
    let usable: Vec<String> = super::accounts::spendable(&state, me.id.as_str())
        .await?
        .into_iter()
        .map(|a| a.id)
        .collect();
    Ok(Json(state.limits.seed_for(me.id.as_str(), &usable).await?))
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
