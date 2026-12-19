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
use crate::accounts::{AdoptedOrganization, NewOrganization};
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
    /// Unique across the installation, so an address that already has an
    /// account is refused here — **not** because a person may only be in one
    /// organisation, which has not been true since
    /// `20261215120000_a_principal_is_a_membership.sql`, but because this
    /// endpoint *creates* the administrator and there is nothing to create
    /// for an address that already has an account.
    ///
    /// [`AdoptedOrganizationRequest`] is the other door:
    /// `POST /api/v1/organizations/for-existing-account` takes an address
    /// that does have an account and makes that person the administrator.
    /// [`copy::ADDRESS_IS_TAKEN`] names it.
    pub email: String,
}

/// An organisation to create for somebody who already has an account here.
///
/// **Two fields, and the absence of a third is the security property.**
/// There is no organisation identifier of any kind — no id, no slug, no name
/// that resolves to an existing one. The organisation is always created by
/// the call, so there is nothing a caller can put in this body that names an
/// organisation that already exists.
///
/// That is deliberate and it is load-bearing. An endpoint that accepted an
/// organisation id would be a privilege-escalation primitive one careless
/// commit away: whoever holds the provisioning credential could name any
/// organisation on the deployment and be made its administrator. One that
/// cannot name an existing organisation is safe by construction rather than
/// by a check somebody could remove.
///
/// `api::organizations::tests::the_adoption_request_names_no_organisation`
/// holds this against the generated contract, so adding a field here is a
/// failing test rather than a review somebody has to catch.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdoptedOrganizationRequest {
    /// What the organisation is called. The same rules as
    /// [`NewOrganizationRequest::name`]: shown wherever an organisation is
    /// named, changeable afterwards, and not unique — two organisations may
    /// share a name, which is part of why a name cannot be used to reach an
    /// existing one.
    pub name: String,
    /// The address of the account that will administer it.
    ///
    /// It must already have an account on this installation;
    /// [`copy::NO_ACCOUNT_AT_THAT_ADDRESS`] is the refusal if it does not,
    /// and it names the other endpoint. An address rather than a username
    /// because that is what the operator automating this has, and because
    /// one identifier means there is no pair that can disagree.
    pub email: String,
}

/// **An attacker-chosen string, quoted so it cannot forge a log line.**
///
/// Both endpoints log the organisation's name, which is up to eighty
/// characters the caller chose with no charset restriction behind it —
/// `Accounts::create_organization` checks that it is non-empty and short and
/// nothing else, because a display name should not have a charset. So a
/// newline in it ends the log line and whatever follows reads as a record of
/// its own, which is how a log becomes unparseable or says something it was
/// not told.
///
/// `%` (`Display`) interpolates the string raw. `?` (`Debug`) on a `&str`
/// goes through `str`'s own escaping, so a newline arrives as `\n` inside
/// quotes and the record stays one line. That is the whole fix, and it is a
/// one-character change at each of the two call sites rather than a
/// validator on the name — the name is fine, it is the *rendering* that was
/// wrong.
///
/// Only the name is treated this way. The organisation id is a ULID this
/// process minted and the username went through
/// `create_user`'s charset check, so neither is attacker-shaped.
/// Which door the provisioning credential was presented at.
///
/// **An enum rather than two `&'static str` arguments**, which is what this
/// started as: the sentence an operator reads in the log and the sentence the
/// caller is answered with are both per-door, they are both strings, and two
/// strings in a row is an order a call site can get wrong silently. Here they
/// cannot be swapped, and adding a third door is a variant rather than a pair
/// of literals at a call site.
///
/// The copy lives with the door it belongs to:
/// [`crate::provisioning::copy`] for the one this module serves, and
/// `api::selling::copy` for the one next door.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Door {
    /// `POST /api/v1/organizations` and `…/for-existing-account`.
    CreatingAnOrganisation,
    /// `POST /api/v1/subscription-confirmations/stale` —
    /// `api::selling::subscription_is_stale`, which is Firetower Cloud
    /// saying that what this installation was last told about an
    /// organisation is out of date.
    ReCheckingASubscription,
}

impl Door {
    /// What the caller was trying to do, for the operator's three log lines.
    fn doing(self) -> &'static str {
        match self {
            Self::CreatingAnOrganisation => "create an organisation",
            Self::ReCheckingASubscription => "have a subscription re-checked",
        }
    }

    /// The one sentence the caller is answered with, however it failed.
    fn refusal(self) -> &'static str {
        match self {
            Self::CreatingAnOrganisation => copy::NEEDS_THE_CREDENTIAL,
            Self::ReCheckingASubscription => {
                crate::api::selling::copy::NEEDS_THE_CREDENTIAL_TO_RE_CHECK
            }
        }
    }
}

/// **The credential, checked before anything else.**
///
/// One implementation for all three handlers, which is the point: a second
/// endpoint on this path that forgot the gate would be an unauthenticated
/// way to create organisations, and a copied `match` is how that happens.
/// Neither handler here can run without calling this, because neither reaches
/// `state.accounts` any other way.
///
/// **`pub(super)` for the third caller**, which is `api::selling::
/// subscription_is_stale` — the other endpoint on this deployment authorized
/// by a credential rather than by a session. It is the same credential, the
/// same four outcomes and the same split between what the log says and what
/// the caller is told, so a second copy of this `match` would be a second
/// place for one of those to go wrong. What differs is two sentences, and
/// [`Door`] is what carries them.
pub(super) fn permitted(state: &AppState, headers: &HeaderMap, door: Door) -> Result<(), ApiError> {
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
    let refused = || ApiError::new(ErrorCode::Forbidden, door.refusal());
    match state.provisioning.permits(headers) {
        Permitted::Yes => {}
        Permitted::NotEnabled => {
            tracing::debug!(
                "somebody tried to {} and {} is not set, so this Firetower \
                 answers neither door",
                door.doing(),
                crate::provisioning::TOKEN_ENV
            );
            return Err(refused());
        }
        Permitted::WrongCredential => {
            tracing::warn!(
                "somebody tried to {} without this Firetower's provisioning credential",
                door.doing()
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
    Ok(())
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
    permitted(&state, &headers, Door::CreatingAnOrganisation)?;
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
    //
    // **Resolved from the row that was just written**, which is the only
    // honest source here: there is no request acting in this organisation,
    // because this is the act that made one. `marketplace::ensure_default`
    // resolves its organisations the same way and for the same reason, and
    // `Org::resolved` is crate-visible for exactly this.
    furnish_for(
        &state,
        &crate::org::Org::resolved(made.organization.id.as_str()),
    )
    .await;

    tracing::info!(
        organization = %made.organization.id,
        // `?` rather than `%`: see the note above `permitted`.
        name = ?made.organization.name,
        administrator = %made.administrator.username,
        "an organisation was created"
    );
    Ok(Json(made))
}

/// Create an organisation for somebody who already has an account here.
///
/// Needs this deployment's provisioning credential in
/// `X-Firetower-Provisioning`, exactly as `POST /api/v1/organizations` does
/// — the same [`permitted`], so neither endpoint can be opened without the
/// other.
///
/// **There is no password in the response and no field for one.** The
/// account existed before the call and keeps the credential it had;
/// [`AdoptedOrganization`] has the argument for why that is a second type
/// rather than a nullable field.
///
/// **The body carries no organisation identifier**, which is the security
/// property rather than a convenience: the organisation is always created by
/// the call, so this cannot be used to gain or grant administration of one
/// that already exists. [`AdoptedOrganizationRequest`] states it on the type
/// and `tests::the_adoption_request_names_no_organisation` holds it against
/// the generated contract.
#[utoipa::path(
    post, path = "/api/v1/organizations/for-existing-account", tag = "organization",
    request_body = AdoptedOrganizationRequest,
    // Declared for `create_organization`'s reason: an endpoint whose
    // credential is not in the contract is one the typed clients cannot call.
    params((
        "X-Firetower-Provisioning" = String, Header,
        description = "This deployment's provisioning credential, from FIRETOWER_PROVISIONING_TOKEN"
    )),
    responses(
        (status = 200, body = AdoptedOrganization),
        (status = 400, body = ApiError, description = "Not a name, not an address, no account at that address, or an account that is switched off"),
        (status = 403, body = ApiError, description = "This Firetower does not create organisations, or that is not its provisioning credential"),
    ),
    security(()),
)]
pub(super) async fn adopt_organization(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<AdoptedOrganizationRequest>,
) -> ApiResult<Json<AdoptedOrganization>> {
    permitted(&state, &headers, Door::CreatingAnOrganisation)?;
    let made = state
        .accounts
        .adopt_organization(&request.name, &request.email)
        .await
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?;

    // The same three best-effort furnishings the other endpoint does, for the
    // same reason and keyed the same way. An adopted administrator wants the
    // shelf full when they first switch to the organisation, not after the
    // next restart.
    furnish_for(
        &state,
        &crate::org::Org::resolved(made.organization.id.as_str()),
    )
    .await;

    // **Nothing is emailed, and the place to do it is here.** Whether an
    // adopted administrator should be told is a product question;
    // `Accounts::adopt_organization`'s documentation records that this is the
    // seam — after the commit, best effort, with the organisation and the
    // person in hand — so adding a notification is a call on this line and a
    // `mail::copy` string rather than a change to the transaction or to the
    // response type.

    // `administrator` is their existing username, not one this call invented,
    // which is the fact an operator reading the log wants: it says *who* was
    // adopted rather than that somebody was.
    tracing::info!(
        organization = %made.organization.id,
        // `?` rather than `%`: see the note above `permitted`.
        name = ?made.organization.name,
        administrator = %made.administrator.username,
        email_already_proven = made.email_already_proven,
        "an organisation was created for an account that already existed"
    );
    Ok(Json(made))
}

/// The shelf a new organisation starts with: Firetower's own skills, turned
/// on for the one person in it, and the default marketplace.
///
/// `lib::seed_builtin_skills` named this place before it existed:
///
/// > a new organisation gets its built-ins offered when it is made, the way a
/// > new *person* already does in `offer_builtins_to`; start-up is not the
/// > place to discover organisations that appeared while it was running
///
/// Every failure is logged and swallowed, and each step is independent of the
/// one before it so that one failing does not skip the rest. The organisation
/// stands either way — all three of these are things a boot sweep does for
/// every organisation on the deployment, so the worst case is a shelf that
/// fills at the next restart rather than an organisation to create again.
pub(super) async fn furnish_for(state: &AppState, resolved: &crate::org::Org) {
    let org = resolved.as_str();

    // **`state.skills` is not keyed here, and that is deliberate rather
    // than an oversight.** This handler takes `State<AppState>`, so the
    // handle on it resolves the *installation's* organisation — and every
    // statement below writes rows under policies set from the pool key, so an
    // unkeyed statement would silently write nothing for the organisation
    // that has just been made.
    //
    // What makes that safe is that **each of the three is handed the `Org`
    // and keys itself**, which is what `docs/org-scoping.md` requires of a
    // method that takes one: *every component method that is handed an
    // organisation runs through a `Scoped` keyed to it*.
    // `skills::seed_builtins_for` and `skills::offer_builtins_once` were
    // corrected to do that in this ticket, and
    // `marketplace::ensure_default_for` always did.
    //
    // A `state.skills.as_org(&resolved)` here would read as the control and
    // be none: a mutation run that removed it changed nothing, because the
    // callees were already right. Redundancy no test can distinguish is the
    // shape this programme has shipped more than ten of, so it is gone and
    // the two mutations that *do* fail — one per callee's own keying — are
    // what hold this.

    // The skills themselves, into the new organisation's own directory. The
    // boot sweep does this for every organisation; doing it here is what
    // makes the shelf full when the administrator first signs in rather than
    // after the next restart.
    if let Err(e) = state.skills.seed_builtins_for(resolved).await {
        tracing::warn!(organization = %org, "seeding the built-in skills: {e:#}");
    }

    // Turned on for everybody in the organisation, once — which here is the
    // one person in it, so there is no second call for the administrator
    // alone. `api::users::create_user` needs `offer_builtins_to` because it
    // adds somebody to an organisation whose marker is already set; a
    // new organisation's marker cannot be, so this covers its only member
    // and a call beside it would write the same rows.
    if let Err(e) = state
        .skills
        .offer_builtins_once(&state.accounts, resolved)
        .await
    {
        tracing::warn!(organization = %org, "offering the built-in skills: {e:#}");
    }

    // The source is added; the catalogue is not read. Booting must not depend
    // on reaching GitHub and neither must this — an installation behind a
    // firewall gets a new organisation with an empty shelf that says why.
    if let Err(e) = crate::marketplace::ensure_default_for(state.skills.pool(), resolved).await {
        tracing::warn!(organization = %org, "adding the Firetower marketplace: {e:#}");
    }
}

#[cfg(test)]
mod tests;
