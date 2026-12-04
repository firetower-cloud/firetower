//! Finishing setting up.
//!
//! There is no step here that creates an account. The administrator exists
//! before this control plane answers its first request — from `ADMIN_USERNAME`
//! and `ADMIN_INITIAL_PASSWORD`, or generated and printed once — so there is no
//! window in which a fresh Firetower on a public address is waiting for whoever
//! finds it first to claim it.
//!
//! What is left is what only a person can answer: a password that did not come
//! from a file, a name for the organisation, and optionally a GitHub
//! application to authorize against.

use super::{Acting, ApiError, ApiResult, ErrorCode};
use crate::auth::Principal;
use crate::AppState;
use axum::{extract::State, Extension, Json};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Which parts of setting up are still outstanding.
///
/// Read before anything else, so the interface knows whether to show the
/// wizard, and how much of it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetupState {
    /// The signed-in account's password was chosen by somebody else and has
    /// to be replaced. The only step of setting up that is not about the
    /// install — it is raised for anybody invited or reset, long after.
    pub needs_password: bool,
    /// Nobody has named the organisation yet.
    pub needs_organization: bool,
    /// No git host can be authorized yet. Not a blocker — it is skippable, and
    /// pasting a repository URL works without one.
    ///
    /// Still called `needs_github`, and still true of GitHub specifically in
    /// the ordinary case, because three committed clients read the field under
    /// that name. What it means now is "nothing here can be connected": a host
    /// connected by token needs nothing registered, so adding a GitLab or a
    /// Gitea answers it too.
    pub needs_github: bool,
    /// Where a person reaches this Firetower in a browser.
    ///
    /// **Not whatever host served the page.** The interface and the control
    /// plane are two addresses — in development they are two ports, and in a
    /// deployment behind a proxy they can be two names — so a screen that hands
    /// somebody a sign-in link cannot read it off its own `window.location`
    /// and be right anywhere but the installation it happens to be running on.
    ///
    /// `FIRETOWER_PUBLIC_URL` when it is set, and the interface's own address
    /// otherwise. It is the same value the session notifications link to.
    pub public_url: String,
    /// Somebody has been through onboarding, however much they skipped.
    ///
    /// Once true it stays true: the steps after the organisation exist to point
    /// somewhere, and a tour that reappears every time this page is opened is a
    /// tour nobody finishes twice. Connecting GitHub later is asked for on the
    /// screen that needs it, where there is no skipping it.
    pub completed: bool,
    pub organization: Option<crate::accounts::Organization>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NameOrganization {
    pub name: String,
}

#[utoipa::path(
    get, path = "/api/v1/setup", tag = "setup",
    responses((status = 200, body = SetupState)),
)]
pub(super) async fn setup_state(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<SetupState>> {
    let organization = state.accounts.organization().await?;

    Ok(Json(SetupState {
        needs_password: principal.must_change_password(),
        needs_organization: organization.is_none(),
        needs_github: !state.connections.all().await.iter().any(|c| c.configured()),
        // Per organisation: a second one on this installation has its own
        // wizard, and inheriting the first's "done" would skip it. Read off
        // the request rather than looked up, which is the shape every scoped
        // call site should have.
        completed: match &principal.org {
            Some(org) => state.accounts.onboarded(org).await?,
            // No organisation yet is first boot, which is precisely not
            // onboarded.
            None => false,
        },
        public_url: state.public_url.to_string(),
        organization,
    }))
}

#[utoipa::path(
    post, path = "/api/v1/setup/complete", tag = "setup",
    responses((status = 204, description = "Onboarding will not be offered again")),
)]
pub(super) async fn complete_setup(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<axum::http::StatusCode> {
    // Marking setup finished is a write about one organisation, so it needs
    // to know which. Taking the principal rather than resolving the
    // installation is what makes this correct the day a request can act in
    // an organisation other than the installation's own.
    let org = principal.org.as_ref().ok_or_else(|| {
        ApiError::new(
            ErrorCode::InvalidRequest,
            "there is no organisation to finish setting up yet",
        )
    })?;
    state.accounts.mark_onboarded(org).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post, path = "/api/v1/setup/organization", tag = "setup",
    request_body = NameOrganization,
    responses(
        (status = 200, body = crate::accounts::Organization),
        (status = 409, body = ApiError, description = "Already set up"),
    ),
)]
pub(super) async fn name_organization(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(request): Json<NameOrganization>,
) -> ApiResult<Json<crate::accounts::Organization>> {
    if principal.user.is_none() {
        return Err(ApiError::new(
            ErrorCode::Unauthorized,
            "nobody is signed in",
        ));
    }
    // The organisation off the request rather than off the account. M3 takes
    // `users.org_id` away, and naming an organisation is a write about the
    // one this request is acting in.
    let org = super::access::acting_in(&principal)?;

    // The database decides, not this handler: `installation` holds one row, so
    // two requests arriving together cannot both succeed.
    let organization = state
        .accounts
        .finish_setup(org, &request.name)
        .await
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?;

    tracing::info!(organization = %organization.name, "set up");
    Ok(Json(organization))
}
