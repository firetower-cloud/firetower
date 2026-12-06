//! Creating an organisation, which is the one request on this deployment
//! that needs no account.
//!
//! **Who may, and why it is not an administrator.**
//! [`crate::provisioning`] holds that argument whole. The short version: the
//! ability to create a tenant on a hosted deployment is the operator's and
//! not a customer's, so it is gated on a credential in the environment that
//! is absent by default — which makes it off on every installation that
//! upgrades into this release, and off until somebody who can restart the
//! container acts.
//!
//! **Why this handler takes `State<AppState>`.** It has no principal and no
//! organisation, because it *creates* one. `Acting<AppState>` resolves the
//! organisation a request is acting in and refuses when there is none, which
//! would refuse every call here. It is the tenth entry in
//! `isolation::resolution::WITHOUT_AN_ORGANISATION`, with its reason beside
//! the other nine.
//!
//! **Why it is a hole in the gate.** `auth::require` admits nobody without a
//! session or a trusted header, and the caller here has neither — the same
//! shape as `connectors/callback`, which is authorized by a handle rather
//! than by a session. What authorizes this one is the provisioning
//! credential, which is 32 characters an operator chose and nothing else on
//! this deployment accepts.

use super::{ApiError, ApiResult, ErrorCode};
use crate::accounts::NewOrganization;
use crate::provisioning::{copy, Permitted};
use crate::AppState;
use axum::{extract::State, http::HeaderMap, Json};
use serde::Deserialize;
use utoipa::ToSchema;

/// An organisation to create, and the one person who will administer it.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewOrganizationRequest {
    /// What the organisation is called. Shown wherever an organisation is
    /// named, and changeable afterwards in the organisation's own settings.
    pub name: String,
    /// The first administrator's username, which they sign in with.
    ///
    /// Unique across the installation, not within the organisation: a
    /// username names a person here. A name somebody already has is refused.
    pub username: String,
    /// Their email address. **Required**, unlike the first administrator of
    /// the installation itself — see [`copy::NEEDS_AN_ADDRESS`].
    ///
    /// Unique across the installation. An address that already has an
    /// account is refused rather than joined, because a person holds exactly
    /// one identity and can be in one organisation.
    pub email: String,
}

/// Create an organisation and the account that administers it.
///
/// Needs this deployment's provisioning credential in
/// `X-Firetower-Provisioning`. Deployments that have not set one create no
/// organisations and refuse every call.
///
/// The administrator's password is in the response and nowhere else. They
/// have to replace it before they can do anything else.
#[utoipa::path(
    post, path = "/api/v1/organizations", tag = "organization",
    request_body = NewOrganizationRequest,
    // **Declared, so the generated clients can send it.** An endpoint whose
    // credential is not in the contract is an endpoint the typed clients
    // cannot call — which is the failure this codebase has shipped three
    // times in a week, each one found by the owner trying to use the thing.
    // It is a header rather than `Authorization` because both clients attach
    // the session token to that one in an interceptor.
    params((
        "X-Firetower-Provisioning" = String, Header,
        description = "This deployment's provisioning credential, from FIRETOWER_PROVISIONING_TOKEN"
    )),
    responses(
        (status = 200, body = NewOrganization),
        (status = 400, body = ApiError, description = "Not a name, not a username, not an address, or an address or username that is already somebody's"),
        (status = 403, body = ApiError, description = "This Firetower does not create organisations, or that is not its provisioning credential"),
    ),
    security(()),
)]
pub(super) async fn create_organization(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<NewOrganizationRequest>,
) -> ApiResult<Json<NewOrganization>> {
    // **Before the body is looked at.** A caller without the credential gets
    // the same refusal for a well-formed request and a nonsense one, so
    // nothing here can be used to find out which addresses or usernames are
    // taken.
    //
    // **One sentence outward, three in the log**, and that split is the whole
    // of this block. The operator needs to know which of the three happened;
    // the caller must not be able to tell, for `copy::NEEDS_THE_CREDENTIAL`'s
    // reason.
    //
    // Each arm logs and returns on its own, with no catch-all: an arm added
    // to `Permitted` later is a compile error here rather than a refusal
    // nothing writes down. The alternative — a wildcard with an
    // `unreachable!()` inside it — is a branch no test can reach, which this
    // programme has shipped more than ten of.
    //
    // `Forbidden` rather than `Unauthorized` in all three. The interface
    // reads `Unauthorized` as a session that has ended and shows the sign-in
    // screen, and no session is involved here — there is nothing to sign back
    // in to. `desktop/src/client/http.ts`'s `meansSignedOut` is where that
    // reading lives.
    let refused = || ApiError::new(ErrorCode::Forbidden, copy::NEEDS_THE_CREDENTIAL);
    match state.provisioning.permits(&headers) {
        Permitted::Yes => {}
        Permitted::NotEnabled => {
            tracing::debug!(
                "somebody tried to create an organisation and {} is not set, so this \
                 Firetower creates none",
                crate::provisioning::TOKEN_ENV
            );
            return Err(refused());
        }
        Permitted::WrongCredential => {
            tracing::warn!(
                "an organisation was asked for without this Firetower's provisioning credential"
            );
            return Err(refused());
        }
        // `warn` rather than `debug`, like `auth::admit`'s repeated header: a
        // second value means something in front of this is rewriting
        // headers, which is a fact about the deployment rather than about the
        // request.
        Permitted::Repeated => {
            tracing::warn!(
                "the {} header arrived more than once, so no credential was believed",
                crate::provisioning::HEADER
            );
            return Err(refused());
        }
    }

    let made = state
        .accounts
        .create_organization(&request.name, &request.username, &request.email)
        .await
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?;

    // **After the commit, best effort, and the organisation stands without
    // them.** `api::users::create_user` offers the built-ins on the same
    // terms. `seed_builtin_skills` runs the whole of this at every boot, so a
    // failure here is a shelf that fills within a restart rather than an
    // organisation that has to be created again — which is why none of it is
    // in the transaction that made the organisation.
    furnish(&state, &made).await;

    tracing::info!(
        organization = %made.organization.id,
        name = %made.organization.name,
        administrator = %made.administrator.username,
        "an organisation was created"
    );
    Ok(Json(made))
}

/// The shelf a new organisation starts with: Firetower's own skills, turned
/// on for the one person in it, and the default marketplace.
///
/// `lib::seed_builtin_skills` said in as many words that this is where it
/// belongs — *"a new organisation gets its built-ins offered when it is made,
/// the way a new person already does in `offer_builtins_to`; start-up is not
/// the place to discover organisations that appeared while it was running"*.
///
/// Every failure is logged and swallowed, and each step is independent of the
/// one before it so that one failing does not skip the rest.
async fn furnish(state: &AppState, made: &NewOrganization) {
    let org = &made.organization.id;

    // **The organisation this handler is furnishing, and the only one it may
    // touch.** `create_organization` just wrote it, so this is resolved from
    // a row rather than from anything a caller sent —
    // `marketplace::ensure_default` resolves its organisations the same way
    // and for the same reason: this is not a request acting in an
    // organisation, it is the act that made one.
    let resolved = crate::org::Org::resolved(org.as_str());

    // **Every call below goes through a handle keyed to it.** This handler
    // takes `State<AppState>`, so `state.skills` resolves the
    // *installation's* organisation — and every statement in this function
    // writes rows under policies that are set from the pool key, so an
    // unkeyed handle would silently write nothing for the organisation that
    // has just been made. That is `AppState::acting_in` reached the one way
    // available here, which is `api::connectors::finish`'s situation
    // exactly.
    let skills = state.skills.as_org(&resolved);

    // The skills themselves, into the new organisation's own directory. The
    // boot sweep does this for every organisation; doing it here is what
    // makes the shelf full when the administrator first signs in rather than
    // after the next restart.
    if let Err(e) = skills.seed_builtins_for(&resolved).await {
        tracing::warn!(organization = %org, "seeding the built-in skills: {e:#}");
    }

    // Turned on for everybody in the organisation, once. Keyed to the
    // organisation rather than to the deployment, which `offer_builtins_once`
    // records as a defect it already had to fix.
    if let Err(e) = skills.offer_builtins_once(&state.accounts, &resolved).await {
        tracing::warn!(organization = %org, "offering the built-in skills: {e:#}");
    }

    // And to the one person in it, for the account's own sake:
    // `offer_builtins_once` writes a row per member and this writes the rows
    // for a member, and only both together survive either arriving first.
    // It takes no organisation at all — it joins `memberships` — so the
    // keyed handle is the whole of what holds it to the right one.
    if let Err(e) = skills
        .offer_builtins_to(made.administrator.id.as_str())
        .await
    {
        tracing::warn!(organization = %org, "offering the built-ins to the administrator: {e:#}");
    }

    // The source is added; the catalogue is not read. Booting must not depend
    // on reaching GitHub and neither must this — an installation behind a
    // firewall gets a new organisation with an empty shelf that says why.
    if let Err(e) = crate::marketplace::ensure_default_for(state.skills.pool(), &resolved).await {
        tracing::warn!(organization = %org, "adding the Firetower marketplace: {e:#}");
    }
}

#[cfg(test)]
mod tests;
