//! Signing in, signing out, replacing a password, and changing your own email.
//!
//! `auth` rather than `sessions`: a session in Firetower is an agent working on
//! a branch, and two meanings for one noun in one API is how somebody calls the
//! wrong endpoint.

use super::{ApiError, ApiResult, ErrorCode};
use crate::accounts::User;
use crate::auth::Principal;
use crate::AppState;
use axum::{extract::State, http::StatusCode, Extension, Json};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use utoipa::ToSchema;

/// How many wrong passwords before a username is left alone for a while.
const ATTEMPTS: usize = 10;
const LOCKOUT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

/// What a browser gets for a correct password.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SignedIn {
    /// Sent back on every later request. Said once — only its hash is kept.
    pub token: String,
    pub user: User,
}

/// Who the caller is, and what they belong to.
///
/// **Two of these name an organisation and they are not the same
/// organisation.** `current` is the one this session is looking at and is
/// the only one a switch moves. `organization` is the *installation's* — the
/// same value `/bootstrap` returns as `serverId` — and it does not move,
/// because the server has not changed. Draw "which organisation am I in"
/// from `current`, and do not fall back to `organization` when it is absent.
///
/// They have been identical on every installation that has ever existed,
/// because an installation has exactly one organisation. The first switch is
/// where they stop being.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Me {
    pub user: User,
    /// **This installation's** organisation, not the one being looked at.
    ///
    /// The same value `/bootstrap` answers with, read from the
    /// `installation` row. It names which Firetower this is and **a switch
    /// does not move it**, because the server has not changed. The field
    /// that moves is `current`.
    ///
    /// The two have been identical on every installation that has ever
    /// existed, because an installation has exactly one organisation. They
    /// stop being identical the moment somebody switches, and anything
    /// drawing "which organisation am I in" from this field will keep
    /// showing the old one.
    ///
    /// Absent until setting up has finished.
    pub organization: Option<crate::accounts::Organization>,
    /// Every organisation this person belongs to, oldest membership first.
    ///
    /// The list a switcher offers. Stable between requests, so it does not
    /// reshuffle under a pointer.
    ///
    /// Empty for a caller with no account, which is `FIRETOWER_AUTH=none`.
    pub organizations: Vec<crate::accounts::Organization>,
    /// The organisation this session is looking at.
    ///
    /// **The only field a switch moves.** It is a property of the session,
    /// so two browsers signed in as the same person can be in different
    /// organisations, and it survives a reload.
    ///
    /// Absent for a caller identified by a trusted proxy or by
    /// `FIRETOWER_AUTH=none`, who has no session row at all. **Not** for a
    /// session that predates this release: upgrading fills every one of
    /// those in with the organisation it was already acting in, so nobody
    /// signed in at the moment of an upgrade sees this go empty.
    ///
    /// **Do not fall back to `organization` when this is absent.**
    /// That field is the installation's and answers a different question.
    pub current: Option<crate::accounts::Organization>,
}

/// Which organisation to move this session to.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SwitchTo {
    pub org_id: String,
}

/// What the browser that changed a password gets back.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Rotated {
    /// A new session, because the old one went with every other. Store this
    /// and carry on — being signed out is not part of changing a password.
    pub token: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewPassword {
    /// The one in use. Required even when it came from a file: knowing the
    /// session token should not be enough to lock the owner out.
    pub current: String,
    pub new: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewEmail {
    /// The address to be reached at. Held to the same rules as an
    /// administrator setting it: trimmed, shaped like an address, and nobody
    /// else's here.
    pub email: String,
}

#[utoipa::path(
    post, path = "/api/v1/auth/login", tag = "auth",
    request_body = Credentials,
    responses(
        (status = 200, body = SignedIn),
        (status = 401, body = ApiError, description = "Wrong, or too many tries"),
    ),
)]
pub(super) async fn login(
    State(state): State<AppState>,
    Json(credentials): Json<Credentials>,
) -> ApiResult<Json<SignedIn>> {
    let username = credentials.username.trim().to_string();

    if locked_out(&username) {
        return Err(ApiError::new(
            ErrorCode::Unauthorized,
            "too many attempts. Wait a few minutes and try again.",
        ));
    }

    // **No organisation is resolved first, and that is ticket M2.** Signing
    // in and choosing an organisation are two acts: you sign in as a person,
    // and the session that opens records which organisation you are looking
    // at. This used to read the installation's organisation and filter the
    // lookup by it, which made a username a property of an organisation.
    //
    // What replaces the filter is that `users.username` is unique across the
    // installation (`20261209120200_users_by_username.sql`), so the lookup
    // matches at most one row. The filter was never the control against two
    // organisations' `admin` accounts answering each other's sign-in; the
    // index is, and it is a stronger one.
    let Some(user) = state
        .accounts
        .authenticate_person(&username, &credentials.password)
        .await?
    else {
        record_failure(&username);
        // One message for both "no such user" and "wrong password". The
        // difference is how somebody learns which usernames exist.
        return Err(ApiError::new(
            ErrorCode::Unauthorized,
            "that username and password don't match",
        ));
    };

    forget_failures(&username);

    // The organisation the session is opened in. `users.org_id` is still
    // where a person's organisation comes from until M3, and
    // `20261208120100_memberships_mirrored.sql` guarantees it is one of
    // their memberships — so this resolves rather than asserts, and what it
    // returns is an organisation checked against the same table M3 will
    // check every request against.
    let home = state
        .accounts
        .membership(&user.id, user.org_id.as_str())
        .await?;
    if home.is_none() {
        // A person with no membership at all, which the trigger makes
        // unreachable through the product. The session opens anyway, looking
        // at nothing — see `Accounts::open_session` for why that is the
        // right branch and why M3 has to revisit it. Loud, because the row
        // ought to exist.
        tracing::error!(
            user = %user.username,
            "signed in, but belongs to no organisation. The session will not \
             be looking at one"
        );
    }

    let token = state.accounts.open_session(&user.id, home.as_ref()).await?;

    tracing::info!(user = %user.username, "signed in");
    Ok(Json(SignedIn { token, user }))
}

#[utoipa::path(
    post, path = "/api/v1/auth/logout", tag = "auth",
    responses((status = 204, description = "Signed out")),
)]
pub(super) async fn logout(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> ApiResult<StatusCode> {
    // The token that is being ended is the one that arrived, which the
    // middleware has already checked. Reading it again here is cheaper than
    // carrying it through the principal, and it cannot be a different one.
    if let Some(token) = bearer(&headers) {
        state.accounts.close_session(&token).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get, path = "/api/v1/auth/me", tag = "auth",
    responses((status = 200, body = Me)),
)]
pub(super) async fn me(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<Me>> {
    let user = principal
        .user
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;

    // The token off the request, the way `logout` does and for the same
    // reason: the middleware has already checked it, it cannot be a
    // different one, and reading it here is cheaper than carrying it on the
    // principal. Which organisation a session is looking at is a property of
    // the session row, so the token is what finds it.
    //
    // **Not on `Principal`, deliberately.** Putting it there would mean
    // `auth::admit` resolving it on every request, and the thing that reads
    // it would then be one line away from the 55 call sites that resolve an
    // organisation from `users.org_id`. M3 is where those move onto the
    // session together; a seam opened early is a seam somebody uses early.
    let current = match bearer(&headers) {
        Some(token) => state.accounts.current_org_of_session(&token).await?,
        None => None,
    };

    Ok(Json(Me {
        organizations: state.accounts.memberships_of(&user.id).await?,
        user,
        organization: state.accounts.organization().await?,
        current,
    }))
}

/// Look at another organisation you belong to.
///
/// Moves this session and nothing else. `/auth/me`'s `current` is the field
/// that changes. `/auth/me`'s `organization` and `/bootstrap`'s `serverId`
/// both name the installation and do not move, because the server has not
/// changed.
///
/// **An organisation you are not in and one that does not exist are the same
/// answer** — same status, same body, same time taken. There is no way to
/// learn from this endpoint whether an organisation exists.
///
/// Today it changes what `/auth/me` reports and nothing else: every other
/// request still resolves its organisation the way it always has. A later
/// release moves that onto the session, and this endpoint does not change
/// when it does.
///
/// 403 with no session to move means this deployment identifies you some way
/// other than a password — a trusted proxy, or authentication switched off —
/// so there is no session row holding a current organisation.
#[utoipa::path(
    post, path = "/api/v1/auth/org/switch", tag = "auth",
    request_body = SwitchTo,
    responses(
        (status = 204, description = "Looking at that organisation"),
        (status = 404, body = ApiError, description = "Not one of yours"),
        (status = 403, body = ApiError, description = "No session to move"),
    ),
)]
// **Why the refusal cannot be an oracle, which is the part that is not in
// the contract above.** It is structural rather than careful:
// `org::of_membership` never reads `organizations` at all. It asks
// `memberships` for a row naming this person, and an id no organisation has
// is simply an id no membership has — same statement, same index, same work,
// same `None`. There is no branch here that could know the difference, so
// there is none to keep in step. `login` above makes the same decision about
// usernames and says why.
//
// **And it is deliberately inert.** Until M3 every query resolves its
// organisation from `users.org_id`, so moving this column changes what
// `/auth/me` reports and nothing a user can see. If you find yourself making
// a switch change what a query returns, that is M3 and not this.
pub(super) async fn switch_org(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Extension(principal): Extension<Principal>,
    Json(request): Json<SwitchTo>,
) -> ApiResult<StatusCode> {
    let user = principal
        .user
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;

    // The membership check comes first and the session is found second, so
    // that the work done before the refusal is the same whether or not the
    // caller holds a session. Ordered the other way, a caller with no
    // session would be refused without the `memberships` lookup ever
    // running, which is a different amount of time for a different reason —
    // not the oracle this endpoint is guarding against, but a difference
    // that would have to be reasoned about every time somebody edits this.
    let Some(org) = state
        .accounts
        .membership(&user.id, request.org_id.trim())
        .await?
    else {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            "that isn't one of your organisations",
        ));
    };

    let moved = match bearer(&headers) {
        Some(token) => state.accounts.switch_session_org(&token, &org).await?,
        None => false,
    };

    if !moved {
        // Signed in through a trusted proxy, or with `FIRETOWER_AUTH=none`:
        // there is no `user_sessions` row, so there is nothing holding a
        // current organisation and nothing to move. Says so rather than
        // answering 204 over a change that did not happen.
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "there is no session to switch. That needs signing in with a password",
        ));
    }

    tracing::info!(user = %user.username, org = %org, "looking at another organisation");
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post, path = "/api/v1/auth/password", tag = "auth",
    request_body = NewPassword,
    responses(
        (status = 200, body = Rotated, description = "Changed. Every other browser is signed out."),
        (status = 400, body = ApiError, description = "Too short, or the current one is wrong"),
    ),
)]
pub(super) async fn change_password(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(request): Json<NewPassword>,
) -> ApiResult<Json<Rotated>> {
    // The organisation comes off the request rather than being looked up
    // again — this is the shape every scoped call site should have, and the
    // reason the principal carries one.
    let org = principal
        .org
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;

    let user = principal
        .user
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;

    if state
        .accounts
        .authenticate(&org, &user.username, &request.current)
        .await?
        .is_none()
    {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "that isn't the current password",
        ));
    }

    let token = state
        .accounts
        .set_password(&org, &user.id, &request.new)
        .await
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?;

    tracing::info!(user = %user.username, "password changed; every other session ended");
    Ok(Json(Rotated { token }))
}

/// Change your own email address.
///
/// **Your own, and so no administrator.** `PATCH /users/{id}` changes anyone's
/// and is an administrator's; this one names nobody, because the only account
/// it can reach is the caller's. The rules are the same ones, in the same
/// place: `Accounts::set_email` trims it, checks its shape, and refuses an
/// address somebody else here already has.
///
/// **Its own path rather than a `PATCH` on `/auth/me`**, because the lock on
/// an account whose password has to be replaced lets `/auth/me` through by
/// path (`permitted_while_locked`). Changing an address on a credential
/// somebody else chose is exactly what that lock is for.
#[utoipa::path(
    put, path = "/api/v1/auth/email", tag = "auth",
    request_body = NewEmail,
    responses(
        (status = 200, body = User),
        (status = 400, body = ApiError, description = "Not an address, or somebody else's"),
    ),
)]
pub(super) async fn change_email(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(request): Json<NewEmail>,
) -> ApiResult<Json<User>> {
    // Off the request, like `change_password` above: the organisation a
    // request is acting in is decided once, in `auth::admit`.
    let org = principal
        .org
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;
    let user = principal
        .user
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;
    let user = state
        .accounts
        .set_email(&org, &user.id, &request.email)
        .await
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?;
    tracing::info!(user = %user.username, "own email changed");
    Ok(Json(user))
}

fn bearer(headers: &axum::http::HeaderMap) -> Option<String> {
    let value = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let (scheme, rest) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| rest.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Failed attempts, per username.
///
/// In memory, not in the database: this is a speed bump against guessing, and
/// losing it on restart costs an attacker one restart's worth of patience.
/// Keyed by username rather than by address, because the address is the easy
/// half to vary.
fn failures() -> &'static Mutex<HashMap<String, (usize, std::time::Instant)>> {
    static FAILURES: OnceLock<Mutex<HashMap<String, (usize, std::time::Instant)>>> =
        OnceLock::new();
    FAILURES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn locked_out(username: &str) -> bool {
    let held = failures().lock().unwrap();
    match held.get(username) {
        Some((count, since)) => *count >= ATTEMPTS && since.elapsed() < LOCKOUT,
        None => false,
    }
}

fn record_failure(username: &str) {
    let mut held = failures().lock().unwrap();
    let entry = held
        .entry(username.to_string())
        .or_insert((0, std::time::Instant::now()));

    // A window that has passed starts again, so a wrong password on Monday and
    // another on Friday are not two thirds of a lockout.
    if entry.1.elapsed() >= LOCKOUT {
        *entry = (0, std::time::Instant::now());
    }
    entry.0 += 1;
}

fn forget_failures(username: &str) {
    failures().lock().unwrap().remove(username);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_username_is_left_alone_after_enough_wrong_guesses() {
        let who = "someone-for-this-test";
        forget_failures(who);
        assert!(!locked_out(who));

        for _ in 0..ATTEMPTS {
            record_failure(who);
        }
        assert!(locked_out(who));

        // Signing in correctly clears it, so one forgotten password does not
        // cost the rest of the afternoon.
        forget_failures(who);
        assert!(!locked_out(who));
    }
}
