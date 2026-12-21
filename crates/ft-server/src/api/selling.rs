//! An organisation's whole life: the eight calls between this surface and the
//! money.
//!
//! The layer the onboarding design found missing. Every `/v1/organisations*`
//! route on Firetower Cloud is `provisioning`-authed server-to-server, so a
//! browser cannot reach any of it — which is why *Set up an organisation*
//! opened a browser at a billing site and why there was nothing useful on the
//! other end. These are the Firetower half: session-authed here,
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
//! All but one name an organisation in the path, and every one of them
//! checks that **the caller administers it** before anything leaves this
//! process. That check is the whole authorization story here: Firetower Cloud
//! believes this deployment about which organisations exist, so a route that
//! forwarded an id without checking would let anybody with a session open a
//! payment page for — or read the billing of, or **delete** — any
//! organisation on the installation.
//!
//! ## The one that ends the relationship rather than beginning it
//!
//! `DELETE /api/v1/organizations/{orgId}` destroys an organisation and
//! everything filed under it. It sits here, beside the four that sell one,
//! for two reasons that are the same reason: it is mounted on the same
//! condition, and it has to be.
//!
//! ## The two the Billing pane added
//!
//! `POST …/billing-portal` opens the provider's own settings — **one door
//! for every subscription the organisation holds**, because the portal is per
//! customer and an organisation has one. `POST …/subscription/seats` quotes a
//! seat count and applies one, through the same route, so a figure somebody
//! read is a figure of the change that is then made.
//!
//! Both are `administered`, like their neighbours, and for the sharper
//! reason: one is a door onto a card and the other spends money.
//!
//! **Cloud-only, deliberately.** It is in [`router`], so it exists only where
//! `FIRETOWER_CLOUD_URL` and `FIRETOWER_TO_CLOUD_TOKEN` are both set. A
//! self-hoster gets no new route, no new control and no behaviour change —
//! the hardest standing constraint on this seam — and that is not a cost
//! being paid here. The delete **must** cancel a subscription before it runs,
//! and the thing that cancels is the client this module is built around; a
//! version of this route mounted without one would be a delete that silently
//! skipped the money, which is the state this whole change exists to prevent.
//! A self-hosted installation almost always has exactly one organisation, and
//! it is the installation's own, which this route refuses anyway.
//!
//! Making it general later is moving one registration. Making it general now
//! and narrowing later is taking a button away from somebody who has used
//! it.
//!
//! ## The one that nobody is behind
//!
//! `POST /api/v1/subscription-confirmations/stale` is the only route here a
//! browser never makes. Firetower Cloud calls it when something has happened
//! that could change what `billing::paywall` would answer about an
//! organisation — a subscription deleted, a status moved, a payment failed,
//! a payment cured — and what it says is *what you were last told is out of
//! date*, never *refuse this organisation*. The paywall stays the only thing
//! that decides.
//!
//! It is credentialed rather than session-authed, by the same
//! `FIRETOWER_PROVISIONING_TOKEN` that stands in front of
//! `POST /api/v1/organizations` — there is nobody behind the call to have a
//! session. `auth::require` has a hole for it, conditioned on the same
//! `Option` this whole module is mounted on, and `api::organizations::
//! permitted` is the one implementation of the check.
//!
//! **Nothing is load-bearing on it arriving.** `billing::paywall::
//! CONFIRMED_FOR` is the backstop it makes prompt, and a deployment that
//! never hears from Firetower Cloud behaves exactly as it does without this
//! route.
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
use crate::billing::cloud::{
    Buying, ChangeSeats, CloudError, HostedPage, SeatsChanged, Selling, Subscribed, Subscription,
};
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

/// Whether a call reached Firetower Cloud, in this surface's error
/// vocabulary.
///
/// **`pub(super)` because the seat ceiling reaches it from
/// `api::invitations`.** Inviting somebody has to read a seat count off
/// Firetower Cloud, and a second mapping of the same three outcomes would be
/// a second set of sentences for one condition — which is what this function
/// exists to prevent.
///
/// **Three outcomes and not two**, because the screen answers them
/// differently and giving somebody the wrong one costs: a declined card is
/// permanent and wants a different card, an outage is temporary and wants the
/// same button pressed again. A client that could not tell them apart would
/// have to pick one sentence and be wrong about half the time.
pub(super) fn translate(error: CloudError, what: &str) -> ApiError {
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
/// **It answers with the organisation**, which is the entitlement rather
/// than a courtesy. `crate::org::Org` has no public constructor, so the only
/// way a handler here can name an organisation to act in is to have been
/// handed one by this function — and the id it carries is read back out of
/// the **membership**, not the one that came in on the URL. They are equal by
/// the comparison above; taking it from the row is what makes it a thing that
/// was found rather than a thing that was sent, which is the discipline
/// `org::of_membership` states one module along.
///
/// The callers that only need the check ignore it, and that costs them
/// nothing. The one that deletes an organisation cannot: without this it
/// would have to mint an `Org` from the path, which is the bug the type
/// exists to prevent.
async fn administered(
    state: &AppState,
    principal: &Principal,
    org_id: &str,
) -> ApiResult<crate::org::Org> {
    let user = whoever(principal)?;
    let mine = state.accounts.memberships_of(&user.id).await?;
    let found = mine
        .iter()
        .find(|m| m.id.as_str() == org_id && m.role == "admin");
    let Some(found) = found else {
        tracing::debug!(
            organization = %org_id,
            "somebody asked about the billing of an organisation they do not administer"
        );
        return Err(ApiError::new(
            ErrorCode::NotFound,
            copy::NO_SUCH_ORGANISATION,
        ));
    };
    Ok(crate::org::Org::resolved(found.id.as_str()))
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
    let org = administered(&state, &principal, &org_id).await?;
    let subscribed = selling
        .subscribe(&org_id, &buying)
        .await
        .map_err(|e| translate(e, "recording a subscription"))?;

    // **This is what lifts the paywall**, and it is here rather than left to
    // `billing::paywall` to discover because the answer has just arrived in
    // the response being written: the organisation is subscribed, this
    // process knows it, and making the next request go and ask Firetower
    // Cloud the same question would be a round trip to learn what is already
    // in hand. `crate::billing::paywall` is where the column is argued.
    //
    // **`org` and not the path**, which are equal by `administered` — taking
    // it from the organisation that was resolved is what makes the id a
    // thing that was found rather than a thing that was sent.
    // `org::of_membership` states the discipline.
    //
    // **Not fatal, and that is deliberate.** The money has moved and the
    // subscription exists; a cache that could not be written is not a reason
    // to answer this call with a failure, which would invite a retry of a
    // purchase. The next request finds no confirmation, asks Firetower
    // Cloud, gets the same answer and writes it then — which is the heal
    // path, working exactly as it does for somebody who closed the tab.
    if let Err(e) = state.accounts.set_subscription_seen(&org, true).await {
        tracing::warn!(
            organization = %org_id,
            "an organisation was subscribed and the confirmation could not be \
             written down; the next request will ask Firetower Cloud: {e:#}"
        );
    }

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

/// Open the payment provider's own billing settings for this organisation.
///
/// **One door for both of an organisation's subscriptions**, because the
/// provider's portal is per *customer* and an organisation has one. The
/// Billing pane draws one control for that reason and the metered section
/// draws none of its own.
///
/// **Nothing is charged and nothing is written.** A URL comes back and the
/// browser goes there; the card, the invoices and the cancellation are all on
/// the page at the other end, which is why there is no Cancel control in this
/// product.
#[utoipa::path(
    post, path = "/api/v1/organizations/{orgId}/billing-portal", tag = "organization",
    params(("orgId" = String, Path, description = "The organisation whose billing settings to open.")),
    responses(
        (status = 200, body = HostedPage,
         description = "Send the browser here. **The link is single-use and \
                        short-lived**, so it is fetched each time somebody \
                        asks rather than stored; asking twice mints two \
                        links and charges nothing either time.\n\n\
                        **A cancellation made on that page does not come \
                        back through this call.** It arrives as \
                        `cancelAtPeriodEnd` on the next \
                        `GET …/subscription`."),
        (status = 400, body = ApiError, description = "This organisation has no billing identity"),
        (status = 401, body = ApiError, description = "Nobody is signed in"),
        (status = 404, body = ApiError, description = "No such organisation, or you do not administer it"),
        (status = 502, body = ApiError, description = "Firetower Cloud did not answer. No page was made"),
    ),
)]
pub(super) async fn open_billing_portal(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(org_id): Path<String>,
) -> ApiResult<Json<HostedPage>> {
    let selling = selling(&state)?;
    // **The same gate `read_subscription` uses**, and it has to be: a portal
    // session is a door onto somebody's card and their invoices, so an id
    // forwarded without this check would open that door for any organisation
    // on the installation. `administered` answers `NotFound` rather than
    // `Forbidden` so the refusal is not an oracle for which exist here.
    let org = administered(&state, &principal, &org_id).await?;
    let page = selling
        .billing_portal(org.as_str())
        .await
        .map_err(|e| translate(e, "opening the billing portal"))?;
    tracing::info!(organization = %org_id, "a billing portal was opened");
    Ok(Json(page))
}

/// Quote a new seat count, or apply one.
///
/// **`confirm: false` quotes and changes nothing; `confirm: true` applies
/// it.** One route for both, which is the far side's own rule — a preview
/// reached by a different path from the change it previews is a preview of
/// something else.
///
/// **Nothing on this side computes a proration.** A seat count goes out and
/// an amount in integer cents comes back. A reduction answers with a
/// **negative** `amountDueCents`, which is a credit against the next invoice
/// and never a refund to the card; an increase bills immediately.
#[utoipa::path(
    post, path = "/api/v1/organizations/{orgId}/subscription/seats", tag = "organization",
    params(("orgId" = String, Path, description = "The organisation whose seat count is changing.")),
    request_body = ChangeSeats,
    responses(
        (status = 200, body = SeatsChanged,
         description = "With `confirm: false`, what the change would cost and \
                        nothing else — `applied` is false and `subscription` \
                        is null. With `confirm: true`, the change, made.\n\n\
                        **`preview.amountDueCents` is negative on a \
                        reduction.** That is a credit against the next \
                        invoice, not a refund to the card, and a screen that \
                        drew it as a charge would tell somebody lowering \
                        their bill that money is about to be taken.\n\n\
                        **Adding a seat bills immediately**, prorated across \
                        the part of the period still to run."),
        (status = 400, body = ApiError, description = "Not a seat count, or more seats than are sold"),
        (status = 401, body = ApiError, description = "Nobody is signed in"),
        (status = 404, body = ApiError, description = "No such organisation, or you do not administer it"),
        (status = 502, body = ApiError, description = "Firetower Cloud did not answer. The seat count has not changed"),
    ),
)]
pub(super) async fn change_seats(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(org_id): Path<String>,
    Json(change): Json<ChangeSeats>,
) -> ApiResult<Json<SeatsChanged>> {
    let selling = selling(&state)?;
    let org = administered(&state, &principal, &org_id).await?;
    let changed = selling
        .change_seats(org.as_str(), &change)
        .await
        .map_err(|e| translate(e, "changing the seat count"))?;
    // **Only the confirmed one is an event.** A quote is a number somebody
    // read, and the stepper fires one per press; a line per keystroke would
    // bury the one that moved money.
    if changed.applied {
        tracing::info!(
            organization = %org_id,
            seats = change.seats,
            amount_due_cents = changed.preview.amount_due_cents,
            "an organisation's seat count was changed"
        );
    }
    Ok(Json(changed))
}

/// Delete the organisation, and everything filed under it.
///
/// **This ends the subscription and tears the machines down**, rather than
/// refusing until somebody has done both by hand. See the three steps below,
/// which are the whole of this handler.
//
// ## What changed, and why it is worth the paragraph
//
// **Written with `//` rather than `///`, deliberately.** Everything above
// this line is the *contract* — it reaches `api/openapi.json` and from
// there the generated TypeScript in `desktop/` and `mobile/`, four files a
// caller reads to find out what this endpoint does. What follows is this
// repository's history, which a caller does not need and should not have
// to scroll past in a generated client.
//
// This route used to refuse while an organisation held a subscription or a
// live lease, on a previous ruling of the owner's: *"the user should have
// no active subscription, no active machine, so the user has to destroy
// everything on his own before."* That produced a deadlock, which this
// change closes and which the owner put in these words:
//
//   When you have a subscription running, you cannot delete your
//   organisation. But when you don't have a sub, you cannot access the
//   product. So in the end, you can never delete your organisation.
//
// Both halves of that were real. This one is the server half: an
// organisation with a subscription was refused here. The other half is
// `Gate` in the desktop client, which replaced every screen except
// `/account` with the payment flow once an organisation was unpaid — so the
// Configuration pane holding the delete control was unreachable for exactly
// the person who had cancelled in order to reach it.
//
// **The API door was never the client's problem.** `auth::require` has
// exempted `DELETE /api/v1/organizations/{orgId}` from the paywall since
// the gate was written — see `a_selling_route_for_one_organisation`. A
// request that reached this handler was never refused for want of a
// subscription, which is why only the drawing needed fixing on that side.
#[utoipa::path(
    delete, path = "/api/v1/organizations/{orgId}", tag = "organization",
    params(("orgId" = String, Path, description = "The organisation to delete.")),
    responses(
        (status = 204,
         description = "Deleted. **Everything the organisation owned is \
                        gone**: every workspace, session, transcript, agent, \
                        project, skill, connected repository, membership, \
                        invitation and stored credential. There is no undo \
                        and no retention period.\n\n\
                        Accounts are not deleted. Somebody who was only in \
                        this organisation keeps their sign-in and is in no \
                        organisation.\n\n\
                        **The subscription was ended by this call**, at the \
                        moment of it rather than at the end of the period, \
                        and the unused remainder of the period was refunded. \
                        An organisation deleted in the last hours of a \
                        period may get nothing back, because there is \
                        nothing left to give back.\n\n\
                        **Rented machines are destroyed.** Ending the \
                        subscription is what starts that, and Firetower \
                        Cloud performs it — the machines are not gone at the \
                        moment this answers, and nothing on this side waits \
                        for them. What is guaranteed is that they are no \
                        longer this organisation's to be charged for."),
        (status = 400, body = ApiError,
         description = "This is the installation's own organisation. \
                        **Nothing was deleted and nothing was cancelled.** \
                        There is no remedy: deleting it would delete the \
                        installation."),
        (status = 401, body = ApiError, description = "Nobody is signed in"),
        (status = 404, body = ApiError, description = "No such organisation, or you do not administer it"),
        (status = 502, body = ApiError,
         description = "Firetower Cloud did not answer, so the subscription \
                        could not be ended. **Nothing was deleted** — the \
                        organisation is intact and the same request can be \
                        sent again.\n\n\
                        Deliberately the order it is: an organisation \
                        deleted while its subscription runs is a card \
                        charged every month for something nobody can see, \
                        and nothing left in this database would name it. A \
                        retry is safe at any distance — the cancellation \
                        takes no money, gives back only what is unused, and \
                        a second call finds the subscription already over \
                        and gives back nothing further."),
    ),
)]
pub(super) async fn delete_my_organisation(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(org_id): Path<String>,
) -> ApiResult<axum::http::StatusCode> {
    let selling = selling(&state)?;

    // ── 1. May this caller delete this organisation? ──────────────────────
    //
    // **An administrator of *this* organisation.** Not an administrator of
    // any organisation and not a member of this one, which is what
    // `administered` checks and which is the only thing standing between a
    // session and somebody else's entire account. It answers `NotFound`
    // rather than `Forbidden` so that the refusal does not say which
    // organisations exist here, and it hands back the `Org` — the one way
    // anything below can name an organisation it was entitled to act in.
    let org = administered(&state, &principal, &org_id).await?;

    // ── 2. The organisation that may never be deleted ─────────────────────
    //
    // **The installation's own.** `installation.org_id` cascades from
    // `organizations`, so deleting it takes the `installation` row and the
    // control plane comes back up unconfigured. Reachable by the most
    // privileged account on the box, which is the whole reason it is checked
    // rather than assumed: on a cloud deployment the first administrator
    // administers exactly this organisation and nothing else would stop
    // them. `Accounts::delete_organization` refuses it again, because a
    // second route onto that delete is one registration away.
    let here = state.db.org().await?;
    if org.as_str() == here {
        tracing::warn!(
            organization = %org_id,
            "somebody asked to delete the organisation this Firetower runs as"
        );
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            copy::THE_INSTALLATIONS_OWN_ORGANISATION,
        ));
    }

    // ── 3. Stop the money, before anything is destroyed ───────────────────
    //
    // **Ends the subscription now and gives back the unused remainder**,
    // which is the owner's ruling and reverses the previous one — see the
    // note over this handler for both, and for the deadlock the previous one
    // produced.
    //
    // ## Why this is before the delete and not after it
    //
    // The two orders fail in opposite directions and only one of them is
    // recoverable. Cancel-then-delete can leave an organisation whose
    // billing has stopped and whose rows are still here: somebody presses
    // the button again and it finishes, and in the meantime they are not
    // being charged. Delete-then-cancel can leave a subscription charging a
    // card every month with **nothing in this database naming the
    // organisation it is for** and no screen that could cancel it. The first
    // is an inconvenience; the second is somebody's money with no way back.
    //
    // ## And why an error here stops the delete
    //
    // `CloudError` from this call means *the subscription may still be
    // live*. Going on would produce exactly the orphan above. Firetower
    // Cloud guarantees the retry: the route takes no money, asks the
    // provider what it is holding every time, and a second call finds the
    // subscription already over — so it reports `cancelled: false`, refunds
    // nothing further, and this handler goes on to delete.
    //
    // ## The machines
    //
    // **Nothing here releases them, and nothing here waits for them.** The
    // cancellation is what tears them down: Firetower Cloud suspends the
    // organisation on `customer.subscription.deleted` with
    // `subscription_ended` and queues every live lease for release, which is
    // its `machines::teardown` sweep. That path is the one the machines
    // already travel when a subscription ends for any other reason, and it
    // was measured end to end — `queued, reason subscription_ended,
    // released 1`, with the machine destroyed at the supplier.
    //
    // Releasing them from here instead would be a second way to destroy a
    // machine, over a lease this database only mirrors, with
    // `ReleaseOutcome::AtEndOfTerm` as a possible answer — a machine kept to
    // the end of a term belonging to an organisation that no longer exists.
    let cancelled = selling
        .cancel_subscription(org.as_str())
        .await
        .map_err(|e| {
            tracing::error!(
                organization = %org_id,
                "could not end this organisation's subscription, so it has \
                 not been deleted: an organisation deleted while its \
                 subscription runs is a card charged every month for \
                 something nobody can see: {e:#}"
            );
            // **Not `translate`'s sentence.** `PROVIDER_SILENT` is for a
            // payment that did not go through, and what matters to somebody
            // who has just typed a word to destroy their company's work is
            // that **nothing was deleted**. A declined card is not a thing
            // this call can produce either — it takes no money — so the
            // three-way split `translate` exists for has one outcome here.
            ApiError::new(
                ErrorCode::SupplierUnavailable,
                copy::NOT_CANCELLED_SO_NOT_DELETED,
            )
        })?;

    if cancelled.cancelled {
        tracing::info!(
            organization = %org_id,
            status = ?cancelled.status,
            "an organisation's subscription was ended because the \
             organisation is being deleted; its machines are being torn down"
        );
    }

    // ── 4. Then everything else ───────────────────────────────────────────
    let destroyed = state
        .accounts
        .delete_organization(&org)
        .await
        .map_err(|e| {
            tracing::error!(
                organization = %org_id,
                "deleting an organisation: {e:#}"
            );
            // **Its own sentence rather than the error's.**
            // `From<anyhow::Error>` would pass the database's words through
            // to somebody who has just typed a word to destroy their
            // company's work. The detail stays in the line above.
            //
            // **And it says whether the billing stopped**, because by this
            // line it has: step 3 ended the subscription and this is the
            // step after it. See `copy::not_deleted` for why that fact is
            // kept and why it is conditional.
            ApiError::new(ErrorCode::Internal, copy::not_deleted(cancelled.cancelled))
        })?;

    tracing::info!(
        organization = %org_id,
        credentials = destroyed.credentials,
        // **Accounts that outlived it**, which is the one thing this delete
        // does outside the organisation it was asked about: an identity each,
        // moved into the installation's own organisation so that somebody
        // whose only organisation this was can still sign in. See
        // `Accounts::delete_organization`.
        identities_kept = destroyed.identities_kept,
        "an organisation was deleted"
    );
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Where Firetower Cloud says a subscription confirmation has gone out of
/// date.
///
/// **A literal path with nothing variable in it**, and that is not a
/// stylistic choice. `auth::require` compares whole paths, and the exemption
/// this endpoint needs is written against this constant — so a path with an
/// organisation id in it would need a *matcher* in the gate, and a matcher in
/// the gate is the shape that opens every future sub-path somebody adds. The
/// organisation travels in the body instead.
///
/// Outside `/api/v1/organizations/` for the same reason: everything under
/// that prefix is session-authed and administered, and a credentialed door
/// among them is a door somebody will eventually reach by pattern-matching
/// its neighbours.
pub const STALE_CONFIRMATION_PATH: &str = "/api/v1/subscription-confirmations/stale";

/// The organisation Firetower Cloud has something new to say about.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StaleConfirmation {
    /// The organisation whose subscription should be asked about again.
    ///
    /// **The whole of the message.** There is deliberately no status, no
    /// event kind, no `subscribed` flag and no reason: what arrives is *this
    /// is out of date*, and what it is replaced with is whatever Firetower
    /// Cloud answers when asked. A field here saying what the answer should
    /// be would put `billing::paywall`'s policy in two repositories.
    pub org_id: String,
}

/// Ask Firetower Cloud again about one organisation, now.
///
/// **The push half of `billing::paywall::CONFIRMED_FOR`**, and the whole of
/// what this installation does with an invalidation. The module there carries
/// the argument. What is worth having in front of the handler:
///
/// **It carries no verdict and this handler reaches no decision.** The body
/// names an organisation and nothing else. What happens is
/// `Paywall::ask_again`, which is the same call a request that found a stale
/// confirmation makes, answered by the same `subscribed` over the same
/// `Subscription`.
///
/// **Nothing is load-bearing on it arriving.** A caller that never calls, or
/// is dropped, or finds this control plane mid-restart, leaves the
/// installation exactly as it is without this endpoint: holding a
/// confirmation that `CONFIRMED_FOR` expires on its own schedule. That is why
/// the answer says nothing about what was found and why there is nothing here
/// to retry.
///
/// **Cloud-only.** It is in [`router`], so it exists only where
/// `FIRETOWER_CLOUD_URL` and `FIRETOWER_TO_CLOUD_TOKEN` are both set. A
/// self-hosted Firetower serves no such path, has no paywall for it to be
/// prompt about, and `auth::require`'s exemption for it is conditional on the
/// same `Option` — so there is no route, no requirement and no new way for a
/// request to fail there.
#[utoipa::path(
    post, path = "/api/v1/subscription-confirmations/stale", tag = "organization",
    // **Declared, so the generated clients can send it**, which is
    // `api::organizations`' reason: an endpoint whose credential is not in
    // the contract is one the typed clients cannot call.
    params((
        "X-Firetower-Provisioning" = String, Header,
        description = "This deployment's provisioning credential, from \
                       FIRETOWER_PROVISIONING_TOKEN. The same credential \
                       POST /api/v1/organizations takes."
    )),
    request_body = StaleConfirmation,
    responses(
        (status = 202,
         description = "Taken. This Firetower will ask Firetower Cloud about \
                        the organisation again.\n\n\
                        **It says nothing about what was found**, and \
                        deliberately: the question is asked behind this \
                        answer, the caller is not the one who acts on it, and \
                        a body describing the subscription would be a second \
                        place for the two sides to disagree about who decides.\n\n\
                        Also the answer for an organisation this installation \
                        does not have, so nothing here enumerates them."),
        (status = 400, body = ApiError, description = "Not an organisation id"),
        (status = 403, body = ApiError,
         description = "Not this deployment's provisioning credential. The \
                        same answer whether none is configured, none was \
                        sent, the wrong one was, or the header arrived twice."),
        (status = 404, body = ApiError, description = "This Firetower does not sell organisations"),
    ),
)]
pub(super) async fn subscription_is_stale(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(request): Json<StaleConfirmation>,
) -> ApiResult<axum::http::StatusCode> {
    // **The credential, before anything is read or written.** The same
    // implementation `api::organizations` uses, for its reason: a second copy
    // of that `match` is how one of the four outcomes comes to be the one
    // that is quietly admitted.
    crate::api::organizations::permitted(
        &state,
        &headers,
        crate::api::organizations::Door::ReCheckingASubscription,
    )?;

    // The 404 an unconfigured deployment gives. Unreachable through
    // `router_for`, which mounts nothing without a `Selling` — and kept for
    // the reason `fn selling` states one screen up, that a second way to
    // reach a handler is one route registration away.
    selling(&state)?;

    let named = request.org_id.trim();
    // **The same answer for an organisation that is not here**, which is why
    // this returns rather than refusing. The caller holds the credential that
    // creates organisations, so it is already believed about which exist and
    // an oracle here would buy an attacker nothing — but an endpoint that
    // answered differently is an endpoint somebody would later reach for to
    // find out, and this one has nothing to find out with.
    let Some(org) = state.accounts.organization_registered_here(named).await? else {
        tracing::info!(
            organization = ?named,
            "Firetower Cloud says a subscription confirmation is out of date \
             for an organisation this Firetower does not have"
        );
        return Ok(axum::http::StatusCode::ACCEPTED);
    };

    // **Handed over, not awaited**, which `api::auth::post_a_first_signin_code`
    // argues at length and which is sharper here: behind this caller is a
    // payment provider's webhook, and a provider that is not answered promptly
    // retries. The work on the other side of this line is a call to Firetower
    // Cloud with `billing::cloud`'s thirty-second patience behind it, and
    // nothing in it can change what the caller is told — by the time it runs,
    // the caller has been told.
    //
    // `tokio::spawn` and not an awaited future, so that a caller giving up on
    // the connection does not cancel the question. An invalidation is cheap to
    // lose and there is no reason to lose one to a client timeout.
    let paywall = state.paywall.clone();
    let asking_about = org.clone();
    tokio::spawn(async move {
        paywall.ask_again(&asking_about).await;
    });

    tracing::info!(
        organization = %org,
        "Firetower Cloud says this organisation's subscription confirmation \
         is out of date; asking it again"
    );
    Ok(axum::http::StatusCode::ACCEPTED)
}

/// The eight routes, for a deployment that sells organisations.
pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(create_my_organisation))
        .routes(routes!(open_payment_page))
        .routes(routes!(record_subscription, read_subscription))
        .routes(routes!(open_billing_portal))
        .routes(routes!(change_seats))
        .routes(routes!(delete_my_organisation))
        // **The only one here that is not a browser's.** Server-to-server,
        // credentialed rather than session-authed, and mounted on the same
        // `Option` as the other seven — so it arrives and leaves with them.
        .routes(routes!(subscription_is_stale))
}

#[cfg(test)]
mod tests;
