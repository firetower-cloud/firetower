//! Inviting somebody to this organisation, and seeing who is waiting.
//!
//! Administrator-only, and the check is `super::users::admin`, which asks
//! about the role in **this request's organisation** — `memberships.role`
//! since M3b, so somebody who runs one company and is an ordinary member of
//! another cannot invite into the second.
//!
//! The module that does the work is [`crate::invitations`], and its
//! documentation is where the design is argued: membership follows a proven
//! address, there is no link and no acceptance step. What is here is the
//! three things a request can do with one.

use super::{Acting, ApiError, ApiResult, ErrorCode};
use crate::auth::policy::Reachable;
use crate::auth::Principal;
use crate::invitations::{copy, Invitation, InvitationOutcome};
use crate::AppState;
use axum::{extract::Path, Extension, Json};
use ft_core::InvitationId;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Who to invite, and as what.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewInvitation {
    /// The address the membership will follow. Nothing else identifies the
    /// person: an invitation is an offer to whoever proves they hold this.
    pub email: String,
    /// `admin` or `member`.
    pub role: String,
}

/// An invitation, and the account it is waiting on.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Invited {
    pub invitation: Invitation,
    /// What writing it did: `joined`, `waiting`, or `accountCreated`.
    pub outcome: InvitationOutcome,
    /// **Always absent, and kept so that its absence is the only change a
    /// client has to notice.**
    ///
    /// It used to carry the temporary password of an account this call
    /// created, for the administrator to read out to the person it belonged
    /// to. That hand-over is what this release removes: an invited account
    /// is created with no password at all and chooses its own through
    /// `code+password`, so there is no longer a password here to return,
    /// for any outcome.
    ///
    /// **The field stays rather than going.** Dropping a response field is a
    /// narrowing, which `.github/scripts/additive-only.mjs` refuses, and the
    /// clients were already written to open the hand-over panel on a
    /// password being *present* rather than on the outcome being named
    /// `accountCreated` — exactly so that this change makes the panel stop
    /// opening with nothing redrawn. A client that switched on the outcome
    /// instead would now show an empty panel, which is why they do not.
    ///
    /// `POST /api/v1/users` still answers with a password, and
    /// `POST /api/v1/users/{id}/password` still resets one. Both are
    /// deliberate: they are how somebody is added on a deployment that
    /// cannot send email, and how an invitation is rescued when a relay is
    /// not delivering.
    pub password: Option<String>,
}

/// Invite somebody to this organisation by email address.
///
/// They become a member at the moment that address is proven, which on this
/// build means signing in with an emailed code. If the address is already
/// proven on an account here, the membership exists when this answers and
/// there is nothing for them to do.
#[utoipa::path(
    post, path = "/api/v1/invitations", tag = "organization",
    request_body = NewInvitation,
    responses(
        (status = 200, body = Invited),
        (status = 400, body = ApiError, description = "Not an address, not a role, already a member, or nothing here can prove an address"),
        (status = 403, body = ApiError),
    ),
)]
pub(super) async fn invite(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(request): Json<NewInvitation>,
) -> ApiResult<Json<Invited>> {
    let me = super::users::admin(&principal).map_err(only_an_administrator(
        copy::ONLY_AN_ADMINISTRATOR_MAY_INVITE,
    ))?;
    let org = super::access::acting_in(&principal)?;

    let email = crate::accounts::check_address(&request.email)
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?
        .to_string();

    // Who is already at this address, if anybody. `users_by_email` is unique
    // across the installation, so this is at most one account wherever it
    // lives.
    let found = state.accounts.account_at(&email).await?;

    // Already in this organisation is not an invitation, it is a no-op worth
    // saying out loud: an administrator who meant to change somebody's role
    // should be told they are here rather than shown a second row that will
    // never complete.
    if let Some(account) = &found {
        let who = ft_core::UserId::from_stored(account.id.clone());
        if state.accounts.is_member(org, &who).await? {
            return Err(ApiError::new(ErrorCode::InvalidRequest, copy::ALREADY_HERE));
        }
        // **The seam M4 could not close, refused rather than left to
        // surprise somebody.** A person has exactly one `principals` row, in
        // one organisation, and everything that decides what they may see is
        // built from it. Writing the membership anyway would give them a
        // switcher entry leading to an empty product, and would not even
        // show them to the administrator who invited them —
        // `Access::is_filed_in` carries the argument and
        // `invitations::tests::a_membership_without_a_principal_is_an_organisation_you_cannot_use`
        // measures all three.
        //
        // The pattern is the one `accounts::delete_user_in` uses for the
        // same reason: where the correct behaviour is undesigned, close the
        // door loudly rather than leave a silent wrong answer.
        //
        // **It is reachable as of slice E**, which is the ticket this was
        // written against being ambushed by. `POST /api/v1/organizations`
        // creates a second organisation, so an administrator of it can now
        // invite somebody whose account is filed in the first one and get
        // this refusal. `api::organizations` refuses the mirror image — an
        // existing address cannot be a new organisation's first
        // administrator — so the two features agree about the one
        // limitation rather than each discovering it separately.
        if !state.access.is_filed_in(org, &account.id).await? {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                copy::FILED_SOMEWHERE_ELSE,
            ));
        }
    }

    // **Before anything is written, and which question is asked depends on
    // who is at this address.** An invitation completes when the address is
    // proven, so a deployment where nobody could ever prove it would accept
    // the invitation and strand it for ever with nothing to say so. That is
    // refused rather than written.
    //
    // The two questions are different and reading one for both is wrong in
    // both directions — `SignIn::can_walk_a_first_signin` carries the table.
    // In short: an address with **no account** needs the way an account with
    // no password can walk, because that is the account this is about to
    // make; an address on an account that **already has a password** needs a
    // way that proves an address and that such an account can walk.
    //
    // An address already proven needs neither: the membership is written
    // when this answers and nobody has to go anywhere.
    let there = Reachable::of(&state).await;
    match &found {
        Some(account) if account.email_proven => {}
        Some(_) => {
            if !state.sign_in.can_prove_an_address(&there).await {
                return Err(ApiError::new(
                    ErrorCode::InvalidRequest,
                    copy::NO_WAY_TO_PROVE_AN_ADDRESS,
                ));
            }
        }
        None => {
            if !state.sign_in.can_walk_a_first_signin(&there).await {
                return Err(ApiError::new(
                    ErrorCode::InvalidRequest,
                    copy::NO_WAY_IN_FOR_A_NEW_ACCOUNT,
                ));
            }
        }
    }

    // **The account is made before the invitation, in its own transaction.**
    // It has to be: `invitations::invite` needs something for the membership
    // to land on. An account left behind by an invitation that then fails is
    // an account with no membership, which is exactly the state an
    // outstanding invitation puts one in anyway — so there is nothing
    // stranded, and it has no password either, so there is nothing to strand
    // *with* it.
    let account = match found {
        Some(account) => account,
        None => state
            .accounts
            .create_invited_user(org, &email, &request.role)
            .await
            .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?,
    };

    let written = state
        .invitations
        .invite(org, &email, &request.role, &me.id, &me.username, &account)
        .await
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?;

    // Somebody who joins after a built-in shipped still gets it turned on,
    // for `api::users::create_user`'s reason and on the same best-effort
    // terms. Offered to the account rather than to the membership, because
    // that is what the skill library is keyed by.
    if written.outcome == InvitationOutcome::AccountCreated {
        if let Err(e) = state.skills.offer_builtins_to(&account.id).await {
            tracing::warn!(user = %account.username, "offering the built-in skills: {e:#}");
        }
    }

    // **Best effort, and after the commit.** The invitation is already a fact
    // and completes when the address is proven whether or not this arrives.
    // A deployment with a broken relay therefore has a feature that works and
    // a notification that did not — which is the right trade, and the reason
    // `mail::available` is consulted above rather than depended on here.
    notify(&state, &written, &email).await;

    tracing::info!(
        by = %me.username,
        role = %written.invitation.role,
        outcome = ?written.outcome,
        "somebody was invited"
    );
    Ok(Json(Invited {
        invitation: written.invitation,
        outcome: written.outcome,
        // **Never a password, for any outcome.** See the field.
        password: None,
    }))
}

/// Who this organisation is waiting for.
#[utoipa::path(
    get, path = "/api/v1/invitations", tag = "organization",
    responses((status = 200, body = Vec<Invitation>), (status = 403, body = ApiError)),
)]
pub(super) async fn list_invitations(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<Vec<Invitation>>> {
    super::users::admin(&principal)
        .map_err(only_an_administrator(copy::ONLY_AN_ADMINISTRATOR_MAY_SEE))?;
    let org = super::access::acting_in(&principal)?;
    Ok(Json(state.invitations.outstanding(org).await?))
}

/// Withdraw an invitation that has not completed.
///
/// **One refusal for every way this can fail**, including an id belonging to
/// another organisation — see [`copy::NOT_OUTSTANDING`].
#[utoipa::path(
    delete, path = "/api/v1/invitations/{id}", tag = "organization",
    params(("id" = String, Path, description = "Invitation id")),
    responses(
        (status = 204),
        (status = 400, body = ApiError, description = "Not outstanding"),
        (status = 403, body = ApiError),
    ),
)]
pub(super) async fn revoke_invitation(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<axum::http::StatusCode> {
    let me = super::users::admin(&principal).map_err(only_an_administrator(
        copy::ONLY_AN_ADMINISTRATOR_MAY_WITHDRAW,
    ))?;
    let org = super::access::acting_in(&principal)?;
    let id = InvitationId::from_stored(id);
    if !state.invitations.revoke(org, &id).await? {
        // `InvalidRequest` and not `NotFound`, because the common case is a
        // stale list rather than a wrong address, and because the two must
        // not be distinguishable.
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            copy::NOT_OUTSTANDING,
        ));
    }
    tracing::info!(by = %me.username, invitation = %id, "an invitation was withdrawn");
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// Keep `admin`'s refusal apart from its *reason*.
///
/// `super::users::admin` answers `Unauthorized` when nobody is signed in and
/// `Forbidden` when somebody is and may not. Collapsing both into one
/// sentence would tell an anonymous caller "only an administrator can do
/// that", which the interface reads as a permission problem rather than as a
/// session that never existed — and on a deployment with
/// `FIRETOWER_AUTH=none` there is no administrator to become.
///
/// So only the role refusal is reworded, and the other is passed through
/// untouched.
fn only_an_administrator(said: &'static str) -> impl Fn(ApiError) -> ApiError {
    move |e| match e.code {
        ErrorCode::Forbidden => ApiError::new(ErrorCode::Forbidden, said),
        _ => e,
    }
}

/// Tell them, if this Firetower can.
///
/// Every failure here is logged and swallowed. The invitation stands either
/// way, so refusing the request because a relay is down would throw away work
/// that is already committed and correct.
async fn notify(state: &AppState, written: &crate::invitations::Written, address: &str) {
    let config = match crate::mail::configured(state.db.pool(), &state.vault, &state.mail).await {
        Ok(Some(config)) => config,
        Ok(None) => {
            tracing::info!("an invitation was written and this Firetower cannot send email");
            return;
        }
        Err(e) => {
            tracing::warn!("could not tell whether an invitation could be announced: {e:#}");
            return;
        }
    };
    let organization = state.accounts.organization().await.ok().flatten();
    let written_copy = copy::invited(
        written.outcome,
        organization.as_ref().map(|o| o.name.as_str()),
        written
            .invitation
            .invited_by
            .as_deref()
            .unwrap_or("Somebody"),
        &written.invitation.role,
        config.origin.as_str(),
        &written
            .invitation
            .expires_at
            .format("%-d %B %Y")
            .to_string(),
    );
    let to = match address.parse() {
        Ok(to) => to,
        Err(_) => {
            tracing::warn!("an invitation was written to an address lettre cannot send to");
            return;
        }
    };
    let message = lettre::Message::builder()
        .from(config.from.clone())
        .to(to)
        .subject(written_copy.subject)
        .body(written_copy.body);
    match message {
        Err(e) => tracing::warn!("could not build an invitation message: {e}"),
        Ok(message) => {
            if let Err(e) = crate::mail::send(&config, message).await {
                // The relay's own answer, which is what an administrator
                // reading the log needs.
                tracing::warn!("an invitation could not be announced: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests;
