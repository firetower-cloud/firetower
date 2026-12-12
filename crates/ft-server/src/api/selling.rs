//! Buying an organisation: the four calls between this surface and the money.
//!
//! The layer the onboarding design found missing. Every `/v1/organisations*`
//! route on Firetower Cloud is `provisioning`-authed server-to-server, so a
//! browser cannot reach any of it — which is why *Set up an organisation*
//! opened a browser at a billing site and why there was nothing useful on the
//! other end. These four are the Firetower half: session-authed here,
//! credentialed on the way out.
//!
//! ## Nothing here exists without configuration
//!
//! [`router_for`] mounts nothing without a [`Selling`], and `Selling::from_env`
//! answers `None` unless **both** `FIRETOWER_CLOUD_URL` and
//! `FIRETOWER_TO_CLOUD_TOKEN` are set. On a self-hosted Firetower they are
//! not, so these paths are a 404 — not a refusal, which would be telling
//! somebody about a feature they do not have.
//!
//! The client never asks either: `/bootstrap` answers `billingUrl: null` and
//! `Gate` draws the no-organisation door with no button at all. Two
//! mechanisms, and [`crate::billing::Billing::from_env`] refuses to start a
//! deployment where they disagree.
//!
//! ## What each call may do, which is less than it looks
//!
//! Three of the four name an organisation in the path, and every one of them
//! checks that **the caller administers it** before anything leaves this
//! process. That check is the whole authorization story here: Firetower Cloud
//! believes this deployment about which organisations exist, so a route that
//! forwarded an id without checking would let anybody with a session open a
//! payment page for — or read the billing of — any organisation on the
//! installation.
//!
//! The fourth creates one, and is the one that reverses a prior decision.
//! `NoOrganisation.tsx` said: *"`provisioning.rs` rejected letting a tenant
//! mint tenants, and a Set one up that called an endpoint here would be that
//! decision undone by a button."* This is that button, and the reason it is
//! now right is that the premise has gone — that decision was made under two
//! surfaces, where billing was the system of record and called *in* with a
//! provisioning credential, and the console it called from is deleted. What
//! remains of the guard is the rule on the route: **an account with no
//! organisation may create exactly one, and becomes its administrator.**

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::{Extension, Json};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use super::{ApiError, ApiResult, ErrorCode};
use crate::auth::Principal;
use crate::billing::cloud::{Buying, CloudError, HostedPage, Selling, Subscribed, Subscription};
use crate::AppState;

pub mod copy;

/// An organisation to create for the person asking.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyOrganisation {
    /// What the organisation is called. Goes on the invoice and is shown
    /// wherever an organisation is named.
    pub name: String,
    /// Where the bill goes.
    ///
    /// **The organisation's address rather than the person's**, which is why
    /// it is a field rather than taken from the account: somebody signing up
    /// with their own address routinely wants the invoice to go to accounts
    /// payable. It is pre-filled with the account's own address on the screen
    /// and may be changed.
    pub billing_email: String,
}

/// The organisation that now exists, and what the caller is in it.
#[derive(Debug, serde::Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyOrganisationCreated {
    /// Its id, which the next three calls take in the path.
    pub org_id: String,
    pub name: String,
}

/// Whether a call reached Firetower Cloud, in this surface's error vocabulary.
///
/// **Three outcomes and not two**, because the screen answers them
/// differently and giving somebody the wrong one costs: a declined card is
/// permanent and wants a different card, an outage is temporary and wants the
/// same button pressed again. A client that could not tell them apart would
/// have to pick one sentence and be wrong about half the time.
fn translate(error: CloudError, what: &str) -> ApiError {
    match error {
        // **402.** The one status the client reads as *your card was
        // declined*, and the far side guarantees nothing was subscribed.
        CloudError::Declined => {
            tracing::warn!("{what}: the card was declined and nothing was subscribed");
            ApiError::new(ErrorCode::PaymentDeclined, copy::DECLINED)
        }
        CloudError::Unavailable(why) => {
            tracing::warn!("{what}: Firetower Cloud was unavailable: {why:#}");
            ApiError::new(ErrorCode::SupplierUnavailable, copy::PROVIDER_SILENT)
        }
        // **Its sentence, not ours.** Firetower Cloud knows what happened and
        // its `message` is written for a customer to read — the plan and seat
        // refusals there are the Designer's and are used verbatim rather than
        // translated into a second phrasing of the same thing.
        CloudError::Refused { code, message } => {
            tracing::warn!("{what}: Firetower Cloud refused it as {code}: {message}");
            ApiError::new(ErrorCode::InvalidRequest, message)
        }
    }
}

/// The signed-in account, or a refusal.
fn whoever(principal: &Principal) -> ApiResult<&crate::accounts::User> {
    principal
        .user
        .as_ref()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, copy::NOBODY_IS_SIGNED_IN))
}

/// **The caller administers this organisation**, checked before anything
/// leaves this process.
///
/// Firetower Cloud believes this deployment about which organisations exist,
/// so this is the only thing standing between a session and somebody else's
/// billing. `memberships_of` is a question about a *person*, filtered by the
/// user id their session proved, so there is nothing in the request that can
/// widen it.
///
/// **`NotFound` and not `Forbidden`**, for the reason `tenants::owned` gives
/// one repository along: an organisation somebody may not administer and one
/// that does not exist should be the same answer, or the refusal is an oracle
/// for which organisations are on this installation.
async fn administered(state: &AppState, principal: &Principal, org_id: &str) -> ApiResult<()> {
    let user = whoever(principal)?;
    let mine = state.accounts.memberships_of(&user.id).await?;
    let found = mine
        .iter()
        .any(|m| m.id.as_str() == org_id && m.role == "admin");
    if !found {
        tracing::debug!(
            organization = %org_id,
            "somebody asked about the billing of an organisation they do not administer"
        );
        return Err(ApiError::new(
            ErrorCode::NotFound,
            copy::NO_SUCH_ORGANISATION,
        ));
    }
    Ok(())
}

/// The configured client, or the 404 an unconfigured deployment gives.
///
/// Unreachable through [`router_for`], which mounts nothing without one. It
/// exists because the handler needs a value and because a second way to reach
/// a handler is one route registration away.
fn selling(state: &AppState) -> ApiResult<&Arc<Selling>> {
    state
        .selling
        .as_ref()
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, copy::NOT_SOLD_HERE))
}

/// Create the organisation this account will administer, and give it a
/// billing identity.
///
/// Nothing is charged. What this writes is an organisation, a membership
/// making the caller its administrator, and — at Firetower Cloud — one
/// customer at the payment provider.
#[utoipa::path(
    post, path = "/api/v1/organizations/for-me", tag = "organization",
    request_body = MyOrganisation,
    responses(
        (status = 200, body = MyOrganisationCreated,
         description = "Created, and registered for billing. **Nothing was \
                        charged** — `POST \
                        /api/v1/organizations/{orgId}/checkout-session` is \
                        what takes a payment."),
        (status = 400, body = ApiError, description = "Not a name, not an address, or this account is already in an organisation"),
        (status = 401, body = ApiError, description = "Nobody is signed in"),
        (status = 404, body = ApiError, description = "This Firetower does not sell organisations"),
        (status = 502, body = ApiError, description = "Firetower Cloud did not answer. Nothing was charged; sending the same request again is what finishes it"),
    ),
)]
pub(super) async fn create_my_organisation(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(request): Json<MyOrganisation>,
) -> ApiResult<Json<MyOrganisationCreated>> {
    let selling = selling(&state)?;
    let user = whoever(&principal)?;
    let billing_email = request.billing_email.trim().to_string();

    let mine = state.accounts.memberships_of(&user.id).await?;

    // **An account with no organisation may create exactly one.** That rule
    // is what replaces the provisioning credential on the endpoint next door,
    // and it is the whole of the gate.
    //
    // The one exception is not an exception to it. An account that already
    // administers exactly one organisation is given **that** organisation
    // back and nothing is created: `adopt_organization` is not called, no id
    // is minted and no membership is written. What it does is re-register it
    // with Firetower Cloud, which is idempotent — 200 and the same customer —
    // and that is what heals the window this call has in the middle of it.
    // Without it, a registration interrupted after the organisation is
    // written here leaves somebody with an organisation that can never be
    // paid for and a button that now refuses them.
    //
    // **And not the installation's own organisation**, which is the
    // narrowing a test found. On a self-hosted Firetower the first
    // administrator administers exactly one organisation and it is the
    // deployment's — so without this they would take the heal branch and
    // register *the installation itself* for billing, which is not a thing
    // this door may do. `installation` is which organisation this Firetower
    // *is*, and nothing here may repoint or sell it.
    let here = state.db.org().await?;
    let existing = match mine.as_slice() {
        [] => None,
        [only] if only.role == "admin" && only.id.as_str() != here => Some(only.clone()),
        _ => {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                copy::ALREADY_IN_AN_ORGANISATION,
            ))
        }
    };

    let (org_id, name) = match existing {
        Some(found) => {
            tracing::info!(
                organization = %found.id,
                "registering an organisation that already exists here, which \
                 is what a retry after an interrupted registration does"
            );
            (found.id.as_str().to_string(), found.name)
        }
        None => {
            // **The account's own address**, not the billing one. This looks
            // up who is to administer the organisation, and that is the
            // person whose session is making the request. Where the bill goes
            // is a separate fact and goes to Firetower Cloud below.
            // **By address**, which is how `adopt_organization` finds the
            // person who will administer it. An account with none is
            // unreachable from the signup flow — that path is an address
            // from its first step — and is refused with the remedy rather
            // than a panic.
            let email = user
                .email
                .as_deref()
                .ok_or_else(|| ApiError::new(ErrorCode::InvalidRequest, copy::NEEDS_AN_ADDRESS))?;
            let made = state
                .accounts
                .adopt_organization(&request.name, email)
                .await
                .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?;

            super::organizations::furnish_for(
                &state,
                &crate::org::Org::resolved(made.organization.id.as_str()),
            )
            .await;

            tracing::info!(
                organization = %made.organization.id,
                // `?` rather than `%`: an attacker-chosen string, quoted so
                // it cannot forge a log line. See `api::organizations`.
                name = ?made.organization.name,
                "somebody created the organisation they will administer"
            );
            (
                made.organization.id.as_str().to_string(),
                made.organization.name,
            )
        }
    };

    // **Second, and not first.** A crash between the two leaves an
    // organisation with no billing identity, which the retry above heals into
    // exactly one. Reversed, a crash would leave a customer at the payment
    // provider that nothing references. `ft-cloud-api`'s `organisations`
    // module makes the same trade one step along and in the same order.
    selling
        .register(&org_id, &name, &billing_email)
        .await
        .map_err(|e| translate(e, "registering an organisation"))?;

    Ok(Json(MyOrganisationCreated { org_id, name }))
}

/// Open the page that takes a card and subscribes the organisation.
///
/// **Firetower draws no card field in any state.** What comes back is a URL
/// on the payment provider's own domain; the money moves there.
#[utoipa::path(
    post, path = "/api/v1/organizations/{orgId}/checkout-session", tag = "organization",
    params(("orgId" = String, Path, description = "The organisation being paid for.")),
    request_body = Buying,
    responses(
        (status = 200, body = HostedPage,
         description = "Send the browser here. **Nothing has been charged by \
                        this call.** The page collects a billing address and, \
                        optionally, a tax id, and charges the card; somebody \
                        who backs out leaves nothing behind."),
        (status = 400, body = ApiError, description = "Not a plan sold here, not a seat count, or this organisation is already subscribed"),
        (status = 401, body = ApiError, description = "Nobody is signed in"),
        (status = 404, body = ApiError, description = "No such organisation, or you do not administer it"),
        (status = 502, body = ApiError, description = "Firetower Cloud did not answer. Nothing was charged"),
    ),
)]
pub(super) async fn open_payment_page(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(org_id): Path<String>,
    Json(buying): Json<Buying>,
) -> ApiResult<Json<HostedPage>> {
    let selling = selling(&state)?;
    administered(&state, &principal, &org_id).await?;
    let page = selling
        .hosted_page(&org_id, &buying)
        .await
        .map_err(|e| translate(e, "opening a payment page"))?;
    tracing::info!(
        organization = %org_id,
        plan = %buying.plan,
        seats = buying.seats,
        "a payment page was opened"
    );
    Ok(Json(page))
}

/// Record what the payment page bought.
///
/// **Safe to refresh.** A replay answers with the same subscription, charges
/// nothing and reports a null invoice.
#[utoipa::path(
    post, path = "/api/v1/organizations/{orgId}/subscription", tag = "organization",
    params(("orgId" = String, Path, description = "The organisation that paid.")),
    request_body = Buying,
    responses(
        (status = 200, body = Subscribed,
         description = "What the organisation is paying for. `invoice` is \
                        what was charged, and is **null on a replay** — \
                        nothing was charged by that call."),
        (status = 400, body = ApiError, description = "Not a plan sold here, or not a seat count"),
        (status = 401, body = ApiError, description = "Nobody is signed in"),
        (status = 402, body = ApiError, description = "The card was declined. **Nothing was subscribed**"),
        (status = 404, body = ApiError, description = "No such organisation, or you do not administer it"),
        (status = 502, body = ApiError, description = "Firetower Cloud did not answer. Sending the same request again is what finishes it"),
    ),
)]
pub(super) async fn record_subscription(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(org_id): Path<String>,
    Json(buying): Json<Buying>,
) -> ApiResult<Json<Subscribed>> {
    let selling = selling(&state)?;
    administered(&state, &principal, &org_id).await?;
    let subscribed = selling
        .subscribe(&org_id, &buying)
        .await
        .map_err(|e| translate(e, "recording a subscription"))?;
    tracing::info!(
        organization = %org_id,
        charged = subscribed.invoice.as_ref().map(|i| i.amount_due_cents),
        "an organisation's subscription was recorded"
    );
    Ok(Json(subscribed))
}

/// What the organisation is paying for.
#[utoipa::path(
    get, path = "/api/v1/organizations/{orgId}/subscription", tag = "organization",
    params(("orgId" = String, Path, description = "The organisation.")),
    responses(
        (status = 200, body = Subscription,
         description = "`stripeSubscriptionId` is null for an organisation \
                        that intended to buy and has not been subscribed."),
        (status = 401, body = ApiError, description = "Nobody is signed in"),
        (status = 404, body = ApiError, description = "No such organisation, you do not administer it, or it has never been subscribed"),
    ),
)]
pub(super) async fn read_subscription(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(org_id): Path<String>,
) -> ApiResult<Json<Subscription>> {
    let selling = selling(&state)?;
    administered(&state, &principal, &org_id).await?;
    let subscription = selling
        .subscription(&org_id)
        .await
        .map_err(|e| translate(e, "reading a subscription"))?;
    Ok(Json(subscription))
}

/// The four routes, for a deployment that sells organisations.
pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(create_my_organisation))
        .routes(routes!(open_payment_page))
        .routes(routes!(record_subscription, read_subscription))
}

#[cfg(test)]
mod tests;
