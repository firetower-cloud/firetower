//! Signing in, signing out, replacing a password, and changing your own email.
//!
//! `auth` rather than `sessions`: a session in Firetower is an agent working on
//! a branch, and two meanings for one noun in one API is how somebody calls the
//! wrong endpoint.

use super::{Acting, ApiError, ApiResult, ErrorCode};
use crate::accounts::User;
use crate::auth::copy;
use crate::auth::policy::{standing, Change, Reachable, Step, Way};
use crate::auth::{challenge, Principal};
use crate::AppState;
use axum::response::IntoResponse;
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
/// **Four fields here name an organisation and they do not all mean the same
/// thing.** Read them as:
///
/// | field | which organisation |
/// |---|---|
/// | `current` | the one this session is **looking at**. The only one a switch moves, and the one to draw "which organisation am I in" from |
/// | `organizations` | every one this **person belongs to**. The list a switcher offers |
/// | `organization` | the **installation's**, the same value `/bootstrap` returns as `serverId`. A switch does not move it, because the server has not changed. To tell one Firetower from another, read `/bootstrap`'s `installationId` instead — `serverId` is this organisation's id and is deprecated |
/// | `user.orgId` | the one this **record was read in**, which on this endpoint is `current`. Deprecated — see `User::orgId` |
///
/// **Do not fall back to `organization` or to `user.orgId` when `current` is
/// absent.** The first answers a different question; the second is a field
/// that stops meaning anything the moment somebody is in two organisations,
/// and it survives only because the API is additive-only.
///
/// All four have been identical on every installation that has ever existed,
/// because an installation has exactly one organisation. The first switch is
/// where they stop being.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Me {
    pub user: User,
    /// **This installation's** organisation, not the one being looked at.
    ///
    /// The same value `/bootstrap` answers with as `serverId`, read from the
    /// `installation` row. **A switch does not move it**, because the server
    /// has not changed. The field that moves is `current`.
    ///
    /// **It does not name which Firetower this is, either.** It is the
    /// organisation this installation was seeded with, which answers that
    /// question only while an installation has one organisation.
    /// `/bootstrap`'s `installationId` is the identity to key anything on.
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
    ///
    /// Each entry carries the caller's **role in that organisation**, read
    /// from `memberships.role`. A switcher draws it on every row because
    /// somebody can be an administrator of one organisation and an ordinary
    /// member of another, and arriving is different in each.
    pub organizations: Vec<crate::accounts::Membership>,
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
    /// Also absent when the membership behind it has gone — somebody removed
    /// from an organisation while signed in. They stay signed in and every
    /// other request is refused; `organizations` is what they can move to.
    ///
    /// **Do not fall back to `organization` when this is absent.**
    /// That field is the installation's and answers a different question.
    pub current: Option<crate::accounts::Organization>,
    /// Whether this person can rent a machine on this installation.
    ///
    /// **`false` on every self-hosted Firetower**, because there is no
    /// machine supplier and never will be — and the interface answers that
    /// by leaving the verb out entirely. Not greyed out with *available on
    /// Firetower Cloud* beneath it, and no second line on the empty Compute
    /// screen hinting machines can be bought: the AGPL build does not
    /// advertise, and an interface that drew a control it could not honour
    /// would be advertising at the one audience that cannot buy.
    ///
    /// **One field for two conditions, because the interface has one
    /// question.** It is `true` when this installation has a supplier *and*
    /// this person may spend the organisation's money on one. A member of a
    /// Cloud tenant gets exactly what a self-hoster gets — no verb — which
    /// is right: a control that is drawn and then refused teaches people
    /// not to trust the controls.
    ///
    /// It is a capability and **not a security boundary**, which
    /// `docs/which-surface.md` is explicit about. `machines::permission` is
    /// the thing that actually refuses, on every one of the four routes,
    /// and it would refuse just as hard if this field said `true`.
    #[serde(default)]
    pub can_rent_machines: bool,
    /// Whether [`Self::current`] has to be paid for before it can be used.
    ///
    /// **`false` on every self-hosted Firetower**, and on every organisation
    /// anybody has paid for, and on the installation's own organisation,
    /// which nobody bought. True only on a deployment that sells
    /// organisations, for an organisation that has never been subscribed —
    /// somebody who pressed through the first step of the buy flow and
    /// closed the tab. The interface answers it by drawing the step they did
    /// not finish.
    ///
    /// **A capability and not a security boundary**, which is
    /// `canRentMachines` above's distinction and `docs/which-surface.md`'s
    /// rule. What actually refuses is `crate::billing::paywall`, in the
    /// authentication gate, on every request this account makes — and it
    /// would refuse just as hard if this field said `false`. It is here so
    /// that the interface can route somebody to the screen that fixes it
    /// rather than letting them walk into a wall of refusals, which is the
    /// same job `mustChangePassword` does one door along.
    ///
    /// Read for the organisation this session is **looking at**. Somebody in
    /// two organisations, one paid and one not, gets `true` while they are
    /// in the unpaid one and `false` the moment they switch.
    #[serde(default)]
    pub must_subscribe: bool,
    /// Whether this person has a Billing pane to go to.
    ///
    /// **`false` on every self-hosted Firetower**, because there is no
    /// subscription to draw and never will be — and the interface answers
    /// that by leaving the pane out entirely rather than greying it.
    /// `config/organisation.ts` states the rule it is read by: *"a disabled
    /// pane invites a support question; an absent one does not."*
    ///
    /// **One field for two conditions, because the interface has one
    /// question**, which is `can_rent_machines`'s arrangement one field up
    /// and for the same reason. It is `true` when this installation sells
    /// organisations *and* this person administers the one they are looking
    /// at. A member of a Cloud tenant gets what a self-hoster gets: no row,
    /// because a subscription has no per-person narrowing and there is no
    /// reduced version of it to show.
    ///
    /// **A capability and not a security boundary.**
    /// `api::selling::administered` is what actually refuses, on every one
    /// of the routes behind this pane, and it would refuse just as hard if
    /// this field said `true`.
    #[serde(default)]
    pub can_manage_billing: bool,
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
    noted: crate::reached::Noted,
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
    // installation (`20261210120200_users_by_username.sql`), so the lookup
    // matches at most one row. The filter was never the control against two
    // organisations' `admin` accounts answering each other's sign-in; the
    // index is, and it is a stronger one.
    let Some((user, home)) = state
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

    // **Where the second step is insisted on, and the only behaviour
    // `POST /auth/login` has that it did not have before this release.**
    //
    // The password was right. On a deployment whose standing password way is
    // `password+code`, right is not enough: `POST /auth/challenge` is the
    // same check followed by a code, and this endpoint cannot do the second
    // half. A client that read `/bootstrap` never arrives here; one too old
    // to know about the step does, and is told what the deployment wants
    // rather than being signed in on half of it.
    //
    // **Deliberately the only condition.** Everything else — no policy row, a
    // policy that permits a bare password, `FIRETOWER_AUTH=none`, a relay
    // that has stopped working — falls straight through to the lines below,
    // which are the ones that were already here. That is what makes this
    // release behaviourally identical for an installation that configures
    // nothing.
    //
    // **The cached row is asked first, and the database only if the answer
    // could matter.** `ways()` clones an `Arc`; `Reachable::of` is a read of
    // `mail_settings`. An installation that permits no code never reaches the
    // second, so signing in costs exactly what it cost before this release —
    // and, more usefully, `POST /auth/login` on such an installation cannot
    // be affected by the mail subsystem at all, however it misbehaves.
    //
    // It is a short-circuit and not a second rule: `password_way` is still
    // the only thing that decides, and a `ways` without `password+code` in it
    // cannot make it answer `password+code`.
    let may_ask_for_a_code = state.sign_in.ways().await.contains(&Way::PasswordCode);
    if may_ask_for_a_code
        && state
            .sign_in
            .password_way(&Reachable::of(&state).await)
            .await
            == Some(Way::PasswordCode)
    {
        // **Unless there is nowhere to send a code, in which case this is the
        // only door this account has.**
        //
        // `create_first_admin` never asks for an address — the first
        // administrator on every self-hosted install comes out of
        // `ADMIN_USERNAME`/`ADMIN_INITIAL_PASSWORD` with none — so a hosted
        // container started with `FIRETOWER_AUTH_METHODS=password+code` would
        // otherwise refuse a password, be unable to send a code, and have
        // locked out the one account that could add an address. Nobody has
        // changed anything; the deployment simply never comes up.
        //
        // **It is not an escape hatch, and that is what makes it safe.**
        // `set_email` is the only thing in the crate that writes the column
        // and it refuses an empty value, so an account cannot be *moved* into
        // this state — it can only never have left it. The accounts this
        // admits are the ones that predate anybody asking for an address, and
        // the remedy puts them back under the sequence immediately.
        //
        // Same shape as the relay fallback in `policy::password_way`: a step
        // that cannot be walked falls through to one that can, loudly, rather
        // than shutting the building.
        //
        // **It is one of the two ways round the write path's enforcement, and
        // both are listed in one place** — `policy::SignIn::would_not_prove`
        // — so that somebody who finds this exception does not read it as the
        // whole story. The residual it leaves, and why closing it belongs to
        // the setup flow rather than here, is written down there.
        if user
            .email
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
        {
            tracing::error!(
                user = %user.username,
                "signed in on a password alone. This deployment asks for a code \
                 and this account has no address to send one to, so the second \
                 step was skipped. Set an address for them in People."
            );
        } else {
            return Err(ApiError::new(ErrorCode::Unauthorized, copy::NEEDS_A_CODE));
        }
    }

    // **A deployment that asked for proven addresses and is not getting
    // them.** `change_sign_in_policy` refuses to store this combination, so
    // reaching it means something moved underneath a running process: the
    // operator narrowed `FIRETOWER_AUTH_METHODS`, or the relay stopped being
    // proved and `password_way` fell back to the step that can be walked.
    //
    // Said rather than enforced, and the choice is argued in
    // `policy::SignIn::would_not_prove`. Refusing here would shut every
    // account out of a deployment whose mail is already broken, which is the
    // one state in which nobody can fix it from inside. What it costs is that
    // sign-ins in this window do not prove an address — they do not claim to
    // either, because `email_proven_at` is only ever written by a code that
    // came back.
    if state.sign_in.stored().await.require_proven_email {
        tracing::error!(
            user = %user.username,
            "signing in with a password on a deployment that requires a proven \
             address. No way in that proves one can be completed, so this \
             session's address is unproven. Check the mail settings and \
             {}.",
            crate::auth::policy::METHODS_ENV
        );
    }

    forget_failures(&username);

    // The organisation the session is opened in, resolved by
    // `authenticate_person` from `memberships` rather than from
    // `users.org_id` — M3 takes that column away, and the oldest membership
    // is the same value on every installation that exists
    // (`20261208120200_memberships_backfill.sql`). `org::at_home` is where
    // the ordering is argued.
    if home.is_none() {
        // A person with no membership at all, which the trigger makes
        // unreachable through the product. The session opens anyway, looking
        // at nothing: signing in is how somebody finds out, and refusing
        // here would be a lock-out wearing a different error — M2 declined
        // to change who may sign in and M3 keeps that. Every request they
        // make then resolves no organisation and is refused one layer in, at
        // `access::acting_in`. Loud, because the row ought to exist.
        tracing::error!(
            user = %user.username,
            "signed in, but belongs to no organisation. The session will not \
             be looking at one"
        );
    }

    let token = state.accounts.open_session(&user.id, home.as_ref()).await?;

    // **The record of who this is**, because the gate could not say. This
    // path is one of the sixteen `auth::require` returns out of before it
    // decides who anybody is, so without this line a successful sign-in is
    // recorded as `principal=-` — and on a `code+password` or Google
    // installation that is every sign-in there is. See
    // `reached::Noted::signed_in`, and `tests::every_sign_in_says_who_signed_in`,
    // which is what stops these five drifting apart.
    noted.signed_in(&user, home.as_ref());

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
    // **The id is already on the principal after M3 — the *name* is not.**
    // `auth::admit` resolves `current_org_id` against `memberships` on every
    // request and carries the `Org` on `Principal`, so this read is for the
    // name beside it, which only `organizations` holds. It is deliberately
    // the same statement M2 shipped: a second way of answering "which
    // organisation is this session looking at" is a second thing to keep in
    // step with the first.
    let current = match bearer(&headers) {
        Some(token) => state.accounts.current_org_of_session(&token).await?,
        None => None,
    };

    // Both halves of the one question the interface asks. Nothing is read
    // from the database for it: whether this deployment has a supplier is a
    // field on the state, and the role is already on the principal.
    let can_rent_machines = state.machines.is_some() && user.role == "admin";

    // **The same object the gate refuses with**, asked the same way, rather
    // than a second reading of the same columns. A client routed by one
    // answer and refused by another is the failure this endpoint exists to
    // prevent, and two pieces of code deciding "is this paid for" would be
    // free to disagree the moment either changed.
    //
    // This route is on `auth::permitted_while_unpaid` — it has to be, it is
    // how the interface finds out — so asking here costs a primary-key read
    // on a deployment that sells organisations and nothing at all on one
    // that does not.
    //
    // An error is not a refusal and not `true`: `/auth/me` is the one call
    // somebody in this state can still make, and failing it over a question
    // about billing would take away the screen that signs them out. The
    // gate answers the same request with a 500 and says why; this answers
    // `false`, which is the interface it had before this field existed.
    let must_subscribe = match &principal.org {
        Some(org) => matches!(
            state.paywall.admits(org).await,
            Ok(crate::billing::paywall::Admission::Unpaid)
        ),
        None => false,
    };

    // **The same `Option` every route behind the pane is mounted on**, asked
    // through the object that already holds the answer, so the row and the
    // routes cannot come to disagree about whether this deployment sells
    // anything. `can_rent_machines` two conditions up is the shape.
    let can_manage_billing = state.paywall.sells_organisations() && user.role == "admin";

    Ok(Json(Me {
        organizations: state.accounts.memberships_of(&user.id).await?,
        user,
        organization: state.accounts.organization().await?,
        current,
        can_rent_machines,
        must_subscribe,
        can_manage_billing,
    }))
}

/// Look at another organisation you belong to.
///
/// Moves this session and nothing else. `/auth/me`'s `current` is the field
/// that changes. `/auth/me`'s `organization`, `/bootstrap`'s `serverId` and
/// `/bootstrap`'s `installationId` do not move, because the server has not
/// changed.
///
/// **An organisation you are not in and one that does not exist are the same
/// answer** — same status, same body, same time taken. There is no way to
/// learn from this endpoint whether an organisation exists.
///
/// **M3 is what made this bite.** Every request now resolves its
/// organisation from the column this moves, so switching changes what every
/// query returns from the next request onward. This endpoint did not change
/// when that landed, which was the point of writing it this way.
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
// **What it must still not move.** `/auth/me`'s `organization`,
// `/bootstrap`'s `serverId` and `/bootstrap`'s `installationId` are all read
// from the `installation` row, not from here — a client keys its stored token
// on the third of those (and, before this release, on the second), and either
// moving would read a switch as a connection to a different server.
// `execution_tests::switching_moves_current_and_leaves_the_server_where_it_
// was` is that pinned.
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
    Acting(state): Acting<AppState>,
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
    Acting(state): Acting<AppState>,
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

// ── Sign-in policy ────────────────────────────────────────────────────────
//
// Which ways in this organisation permits. `crate::auth::policy` is where the
// rule these enforce is written, and `crate::auth::copy` holds every string
// they return.

/// How people sign in here, for the pane that changes it.
///
/// **Four fields and four different questions**, and they are reported apart
/// because conflating any two of them is how a whole-set write comes to fold
/// the operator's allowlist into storage.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SignInPolicy {
    /// What is accepted right now, before dropping what cannot be completed.
    ///
    /// Read, never written. The pane draws each row's state from this.
    ///
    /// **Not the same list as `/bootstrap`'s `authModes`**, which is this
    /// narrowed to what the deployment can actually finish and with `proxy`
    /// appended. An administrator needs to see their own decision even where
    /// it cannot currently be walked; a client needs to know what to draw.
    pub effective: Vec<Way>,
    /// Ways the administrator has permitted. **Not what is in force** — a way
    /// here that the allowlist forbids is still refused, and is deliberately
    /// kept rather than quietly dropped, so removing the allowlist restores
    /// it.
    pub permitted: Vec<Way>,
    /// Ways the administrator has forbidden.
    ///
    /// A way in neither list has no opinion recorded, so the default decides.
    /// The pane does not need to know which — it reads `effective` — but a
    /// caller changing policy does, because that is what makes a change
    /// nameable one way at a time.
    pub forbidden: Vec<Way>,
    /// What the operator permits, where they named anything.
    ///
    /// `None` means they named nothing, so every way is available and the
    /// pane says nothing about a floor.
    pub allowlist: Option<Vec<Way>>,
    /// Whether every way in has to prove the address on the account.
    ///
    /// Switching this on is refused while a way that cannot prove one is
    /// standing, which is what stops it being a lock-out. See
    /// `auth::policy::SignIn::would_not_prove`.
    pub require_proven_email: bool,
    pub google_domains: Vec<String>,
    /// Whether a trusted proxy also names people on this deployment.
    ///
    /// **Reported because it is not one of the ways above and nothing else
    /// here would say so.** A request a proxy identifies opens no session and
    /// walks no sequence, so forbidding every way would still leave that door
    /// open — an administrator reading this pane should be able to see that.
    pub trusted_proxy: bool,
    /// How many accounts here have no email address.
    ///
    /// **Reported rather than only logged, because a log is the wrong
    /// audience for a standing weakness.** An operator reads logs when
    /// something has already gone wrong; this is a fact about the deployment
    /// that matters *while somebody is deciding*, and it is wanted in the
    /// same place the decision is made: a deployment that asks for a code
    /// and holds accounts that cannot receive one.
    ///
    /// Zero on almost every installation. Non-zero means either the first
    /// administrator — `create_first_admin` is the only path in the product
    /// that makes an addressless account, and `create_user` refuses an empty
    /// address — or accounts made before one was asked for.
    ///
    /// What it is *for* is the exception in `api::auth::login`: an account
    /// with no address signs in on its password alone even where the policy
    /// asks for a code, because refusing would shut out the one account that
    /// could add the address. This number is how an administrator finds out
    /// that is happening.
    ///
    /// **Absent means the count could not be taken, which is not zero.** The
    /// rest of this payload comes from a cache and is answerable without the
    /// database, so a failed count returns the policy with no answer to this
    /// rather than failing the read. It is an `Option` and not a `-1`
    /// because a sentinel inside a namespace of real values is the mistake
    /// `db::pool` already paid for with `const UNKNOWN: &str = "unknown"` —
    /// an installation whose organisation was called `unknown` was treated as
    /// having none, for ever.
    pub accounts_without_an_address: Option<i64>,
}

/// What an administrator is changing. **A change, not a replacement.**
///
/// A whole-set `PUT` is what this replaces, and it is dangerous by
/// construction rather than by accident: the pane is shown the *effective*
/// policy, so writing a whole set back folds the operator's allowlist into
/// storage — toggling Google on a narrowed deployment would delete `password`
/// from the stored row, invisibly, until the variable left the container.
///
/// **There is no field here for a whole set**, so a client that cannot see a
/// way has no way to touch it.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSignInPolicy {
    /// Ways to permit. Every way not named keeps the opinion it had.
    ///
    /// `password+code` is one entry. A typed list rather than strings, so the
    /// generated clients cannot send a name that is not a way in and the
    /// sequence cannot arrive split in two.
    #[serde(default)]
    pub permit: Vec<Way>,
    /// Ways to forbid. Every way not named keeps the opinion it had.
    #[serde(default)]
    pub forbid: Vec<Way>,
    /// Absent leaves it as it was — a caller that does not draw a field must
    /// not be able to clear it.
    #[serde(default)]
    pub require_proven_email: Option<bool>,
    #[serde(default)]
    pub google_domains: Option<Vec<String>>,
}

#[utoipa::path(
    get, path = "/api/v1/auth/policy", tag = "auth",
    responses(
        (status = 200, body = SignInPolicy),
        (status = 403, body = ApiError, description = "Not an administrator"),
    ),
)]
pub(super) async fn sign_in_policy(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<SignInPolicy>> {
    // **Administrators only, and there is no reduced shape for a member.**
    // There is no reduced version of *how signing in is configured* that is
    // both safe and useful. What a member may know about the door is what
    // `/bootstrap` already tells anybody who can reach the port: which ways
    // in exist, and nothing about what this organisation requires.
    administrator(&principal)?;
    Ok(Json(said(&state).await))
}

/// The policy, as both handlers report it.
///
/// One function rather than the same seven fields built twice, which is how a
/// read and a write come to disagree about what they are describing.
async fn said(state: &AppState) -> SignInPolicy {
    let stored = state.sign_in.stored().await;
    // **Counted on every read rather than cached.** It changes whenever
    // anybody is added or given an address, which is not an event this
    // module hears about, and a stale zero here is the one value that would
    // read as *nothing to worry about*. It is one `count(*)` over `users`.
    let without_an_address = match state.accounts.people_without_an_address().await {
        Ok(count) => Some(count),
        // Not a refusal: the rest of this payload comes from a cache and the
        // pane needs it. `None` rather than `0`, because zero is a claim and
        // this is the absence of one.
        Err(e) => {
            tracing::warn!("could not count the accounts with no address: {e:#}");
            None
        }
    };
    SignInPolicy {
        accounts_without_an_address: without_an_address,
        effective: state.sign_in.ways().await,
        permitted: stored.permitted.to_vec(),
        forbidden: stored.forbidden.to_vec(),
        allowlist: state.sign_in.floor().allowed().map(<[Way]>::to_vec),
        require_proven_email: stored.require_proven_email,
        google_domains: stored.google_domains.to_vec(),
        trusted_proxy: state.sign_in.floor().names_a_proxy(),
    }
}

#[utoipa::path(
    patch, path = "/api/v1/auth/policy", tag = "auth",
    request_body = ChangeSignInPolicy,
    responses(
        (status = 200, body = SignInPolicy),
        (status = 400, body = ApiError, description = "No way in, one the operator forbids, or one that cannot prove an address"),
        (status = 403, body = ApiError, description = "Not an administrator"),
    ),
)]
pub(super) async fn change_sign_in_policy(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<ChangeSignInPolicy>,
) -> ApiResult<Json<SignInPolicy>> {
    let who = administrator(&principal)?.clone();

    // Saying both about one way is not a change, it is two contradictory
    // changes. Refused rather than resolved by an order nobody can see.
    if let Some(both) = body.permit.iter().find(|w| body.forbid.contains(w)) {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            copy::both_ways(*both),
        ));
    }

    // **Enforced here, not by the pane.** A screen that does not draw a
    // control does not stop anybody calling the endpoint, so a crafted
    // request asking to permit a way the operator forbids is refused by
    // exactly this check and gets exactly the message the pane would have
    // been given.
    //
    // **Only what is being newly permitted is checked.** A stored row may
    // legitimately hold a way the allowlist now forbids — that is the whole
    // point of never folding the floor into storage — so checking the result
    // instead would make a narrowed deployment's policy unchangeable until
    // somebody noticed why.
    if let Some(allowed) = state.sign_in.floor().allowed() {
        if let Some(refused) = body.permit.iter().find(|w| !allowed.contains(w)) {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                copy::not_permitted_here(*refused, allowed),
            ));
        }
    }

    // What the change would make of the row, built with the same function
    // that will write it, so what is refused and what is stored cannot
    // differ.
    let next = state.sign_in.stored().await.with(&Change {
        permit: body.permit.clone(),
        forbid: body.forbid.clone(),
        require_proven_email: body.require_proven_email,
        google_domains: body.google_domains.clone(),
    });
    // **`standing`, not `effective`.** `effective` has a last-resort fallback
    // so that an operator cannot brick a running container by tightening the
    // allowlist; checking against it here would let somebody forbid every way
    // in, be told it was fine, and have the fallback quietly un-forbid them.
    // A locked door is refused where it is created.
    let would_be = standing(
        state.sign_in.floor().allowed(),
        state.sign_in.floor().is_disabled(),
        &next,
    );

    // A policy with no way in is a locked door, and this endpoint is reachable
    // by the one person who would then be unable to get back in and undo it.
    // Checked against the result rather than the request, because a change
    // that names one way can still leave nothing standing.
    if would_be.is_empty() {
        return Err(ApiError::new(ErrorCode::InvalidRequest, copy::NO_WAY_IN));
    }

    // **The same door, shut a different way.** A policy whose every way needs
    // something this deployment has not got is as locked as an empty one:
    // permitting only Google on a build with no Google client shuts everybody
    // out, including whoever just did it.
    //
    // **Every way, not any.** A self-hoster who permits a password *and*
    // turns the code on before configuring mail is not refused — the password
    // still works, and the code becomes available when mail does. Refusing
    // that would make turning the sequence on a thing you can only do in the
    // right order.
    let there = Reachable::of(&state).await;
    let blocked: Vec<(Way, Step)> = would_be
        .iter()
        .filter_map(|w| w.blocked_by(&there).map(|s| (*w, s)))
        .collect();
    if blocked.len() == would_be.len() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            copy::nothing_usable(&blocked),
        ));
    }

    // **The locked door the two checks above cannot see**, and the one this
    // release makes reachable.
    //
    // `code+password` is the first way in this product that an account with
    // a password **cannot walk**, by design: `account_without_a_password_at`
    // is the read behind it and `users.has_had_a_password` is true for every
    // account on any installation that has been running. So a policy
    // forbidding `password` and `password+code` leaves one way standing,
    // completable, and useless to every person on the deployment — including
    // whoever just made the change. Recovery is an operator setting
    // `FIRETOWER_AUTH_METHODS` and restarting, which is the one remedy
    // nobody inside the product can reach.
    //
    // ## It asks for a good way rather than against the bad ones
    //
    // The first draft was `would_be.iter().all(|w| w.only_without_a_password())`
    // — *are all the standing ways first-sign-in-only* — and an independent
    // review defeated it by **permitting `google` as well**. Google is not
    // `only_without_a_password`, so `all` answered false, the write was
    // accepted, and the lockout landed with one extra word in the request.
    //
    // So the condition is *at least one standing way is **both** finishable
    // here **and** walkable by an account that has a password*, and it needs
    // both halves:
    //
    // | without | what gets through |
    // |---|---|
    // | `completable` | `google`, which is modelled and unwired, so nothing can finish it |
    // | `!only_without_a_password` | `code+password` standing on its own, which is the lockout itself |
    //
    // The general form is worth more than the fix. A guard phrased as *none
    // of the bad things* fails the moment a new kind of thing appears, and
    // `Way` is an enum anybody can add to; a guard phrased as *at least one
    // good thing* does not. `Way::Google` was already sitting in that enum
    // waiting to be permitted.
    //
    // ## After the blocked-step check, not before
    //
    // Every-way-blocked is strictly narrower than this — a deployment where
    // nothing is completable has nothing completable-and-walkable either —
    // so putting this first would make `nothing_usable` unreachable. That
    // message names the missing dependency per way, which is more useful
    // wherever it applies.
    //
    // ## It over-refuses where no account has a password yet, deliberately
    //
    // Counting accounts would make *may I store this policy* depend on
    // mutable rows, which is the one thing this module computes rather than
    // reads. And the state it forbids is self-destroying in any case: the
    // first person to finish a first sign-in gets a password, and locks
    // themselves out of the policy that let them in.
    if !would_be
        .iter()
        .any(|w| w.completable(&there) && !w.only_without_a_password())
    {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            copy::only_a_first_signin_would_stand(),
        ));
    }

    // **Requiring a proven address is a statement about the ways, and this is
    // where it is held to.** Nothing in Firetower has ever proven an address,
    // so a check at the door would refuse every account the moment this was
    // first switched on. Instead the combination that would make that check
    // bite is refused here, where somebody is present who can choose
    // otherwise, and what is left is self-discharging: every standing way
    // proves as it works. `SignIn::would_not_prove` is the argument in full.
    let unproving = state.sign_in.would_not_prove(&next);
    if !unproving.is_empty() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            copy::would_not_prove(&unproving),
        ));
    }

    // **And the one way a proving policy can still shut somebody out: an
    // account with no address.** A code has nowhere to go. Refused only when
    // it is the administrator making the change, because they are the person
    // nobody else can let back in; for everybody else it is said and the
    // change is allowed, since refusing on a dormant account's behalf would
    // make the change impossible to ever make.
    if would_be.iter().all(|w| w.proves_email()) {
        if who.email.as_deref().map(str::trim).unwrap_or("").is_empty() {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                copy::NO_ADDRESS_OF_YOUR_OWN,
            ));
        }
        // Said in the log *and* carried back on the response, which is the
        // one that matters: `SignInPolicy::accounts_without_an_address` is
        // what a pane draws, and a log line is read after something has gone
        // wrong rather than while somebody is deciding.
        let stranded = state.accounts.people_without_an_address().await?;
        if stranded > 0 {
            tracing::warn!(
                by = %who.username,
                "{}",
                copy::others_without_an_address(stranded)
            );
        }
    }

    let google_domains = match &body.google_domains {
        Some(domains) => Some(domains_of(domains)?),
        None => None,
    };

    state
        .sign_in
        .apply(
            &Change {
                permit: body.permit,
                forbid: body.forbid,
                require_proven_email: body.require_proven_email,
                google_domains,
            },
            Some(who.id.as_str()),
        )
        .await?;

    let now = said(&state).await;
    tracing::info!(
        by = %who.username,
        ways = %now.effective.iter().map(|w| w.name()).collect::<Vec<_>>().join(", "),
        proven_email = now.require_proven_email,
        "sign-in policy changed"
    );
    Ok(Json(now))
}

/// The signed-in administrator, or a refusal.
///
/// The same shape as `telemetry::admin`, which is the neighbour this follows:
/// `rename_organization` and `set_telemetry_settings` are both `admin`, and
/// which ways in are permitted is a larger decision than either.
fn administrator(principal: &Principal) -> ApiResult<&User> {
    let user = principal
        .user
        .as_ref()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;
    if user.role != "admin" {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            copy::ONLY_AN_ADMINISTRATOR_MAY_CHANGE,
        ));
    }
    Ok(user)
}

/// Domains, tidied and checked.
///
/// Lower-cased and de-duplicated because a domain is case-insensitive and two
/// spellings of one domain is a list that cannot be reasoned about. An address
/// is refused rather than trimmed down to its domain: somebody who typed one
/// meant a person, and silently widening that to everybody at their company is
/// the one mistake this list must not make quietly.
fn domains_of(asked: &[String]) -> ApiResult<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for value in asked {
        let domain = value.trim().trim_start_matches('@').to_ascii_lowercase();
        if domain.is_empty() {
            continue;
        }
        let shaped = domain.contains('.')
            && !domain.contains('@')
            && !domain.contains(char::is_whitespace)
            && !domain.starts_with('.')
            && !domain.ends_with('.');
        if !shaped {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                copy::not_a_domain(value.trim()),
            ));
        }
        if !out.contains(&domain) {
            out.push(domain);
        }
    }
    Ok(out)
}

// ── The second step of `password+code` ────────────────────────────────────
//
// Two endpoints rather than a second shape on `POST /auth/login`, and the
// reason is the contract rather than taste: `SignedIn` has a required `token`
// and a required `user`, and the API is additive-only — making either of them
// optional is a response field narrowing, which `.github/scripts/
// additive-only.mjs` refuses. So `login` keeps exactly the shape and exactly
// the behaviour it had, and the sequence that needs two round trips gets two
// paths.
//
// Both are holes in the gate (`auth::require`), for `login`'s reason: signing
// in cannot require being signed in. Neither is weaker than `login` — the
// first checks the same password, and the second takes a handle nobody is
// given without that password having matched.

/// What a correct password gets on a deployment that sends a code.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CodeSent {
    /// Sent back beside the code. 24 bytes of randomness, so the endpoint
    /// that answers a challenge cannot be reached by somebody who did not
    /// complete the password step.
    pub challenge: String,
    /// Where it went, with most of the address hidden. `k•••@gmail.com`.
    ///
    /// Shown so somebody can tell a code that is on its way from one that
    /// went to an address they no longer read. Masked because whoever got the
    /// password right is not necessarily the owner of the mailbox.
    pub sent_to: String,
    /// How long the code is good for.
    pub expires_in_seconds: u64,
}

/// The code, and which challenge it answers.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CodeAnswer {
    pub challenge: String,
    /// Eight digits. Whitespace anywhere in it is ignored, so a code pasted
    /// out of the message is accepted whatever came with it.
    pub code: String,
}

/// Check a password and email a code.
///
/// **The same password check `POST /auth/login` does**, including the shared
/// lockout: ten wrong passwords leaves a username alone for fifteen minutes
/// whichever of the two endpoints they arrived at, so adding this step did
/// not add a way round the first one.
#[utoipa::path(
    post, path = "/api/v1/auth/challenge", tag = "auth",
    request_body = Credentials,
    responses(
        (status = 200, body = CodeSent, description = "A code is on its way"),
        (status = 400, body = ApiError, description = "No address to send to, or nothing to send with"),
        (status = 401, body = ApiError, description = "Wrong, or too many tries"),
    ),
)]
pub(super) async fn open_challenge(
    State(state): State<AppState>,
    Json(credentials): Json<Credentials>,
) -> ApiResult<Json<CodeSent>> {
    let username = credentials.username.trim().to_string();

    if locked_out(&username) {
        return Err(ApiError::new(
            ErrorCode::Unauthorized,
            "too many attempts. Wait a few minutes and try again.",
        ));
    }

    let Some((user, _)) = state
        .accounts
        .authenticate_person(&username, &credentials.password)
        .await?
    else {
        record_failure(&username);
        // Verbatim what `login` answers, because a caller that can tell these
        // two endpoints' refusals apart can tell whether an account exists by
        // asking the one that is less careful.
        return Err(ApiError::new(
            ErrorCode::Unauthorized,
            "that username and password don't match",
        ));
    };

    // **After the password, so this cannot be used to ask what a deployment
    // is configured for without a credential.** `/bootstrap` answers that
    // question on purpose and in less detail.
    let there = Reachable::of(&state).await;
    if state.sign_in.password_way(&there).await != Some(Way::PasswordCode) {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            copy::NO_CODE_NEEDED,
        ));
    }

    let Some(address) = user.email.clone().filter(|a| !a.trim().is_empty()) else {
        // Not a 401. They got the password right; what is missing is on the
        // account and only an administrator can put it there.
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            copy::NO_ADDRESS_TO_SEND_TO,
        ));
    };

    // Read per send rather than carried, like every other send in the
    // product: saving in the Mail pane takes effect at once and without a
    // restart.
    let Some(config) = crate::mail::configured(state.db.pool(), &state.vault, &state.mail).await?
    else {
        // `password_way` already said this way was completable, which asks
        // `mail::available` — a stricter question than this one. Reaching
        // here means the settings changed between the two reads.
        tracing::error!("a code was asked for and this Firetower cannot send email");
        return Err(ApiError::new(ErrorCode::Internal, copy::COULD_NOT_SEND));
    };

    let opened =
        challenge::open(user.id.as_str(), &address).map_err(|challenge::NotSent::TooMany| {
            ApiError::new(ErrorCode::Unauthorized, copy::TOO_MANY_CODES)
        })?;

    let organization = state.accounts.organization().await?;
    let written = crate::mail::copy::sign_in_code(
        organization.as_ref().map(|o| o.name.as_str()),
        &opened.code,
        opened.good_for.as_secs() / 60,
    );
    let message = lettre::Message::builder()
        .from(config.from.clone())
        .to(address
            .parse()
            .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, copy::NO_ADDRESS_TO_SEND_TO))?)
        .subject(written.subject)
        .body(written.body)
        .map_err(|e| {
            tracing::error!("could not build a sign-in code message: {e}");
            ApiError::new(ErrorCode::Internal, copy::COULD_NOT_SEND)
        })?;

    if let Err(e) = crate::mail::send(&config, message).await {
        // **The challenge goes with it.** Nothing reached a mailbox, so
        // nothing was spent: a person retrying against a relay that has just
        // been fixed should not find they have used up their allowance on
        // sends that never happened.
        challenge::forget(user.id.as_str());
        // The relay's own answer, which is what an administrator reading the
        // log needs and what the person at the door must not be shown.
        tracing::error!(user = %user.username, "a sign-in code could not be sent: {e}");
        return Err(ApiError::new(ErrorCode::Internal, copy::COULD_NOT_SEND));
    }

    forget_failures(&username);
    tracing::info!(user = %user.username, "a sign-in code was sent");

    Ok(Json(CodeSent {
        challenge: opened.id,
        sent_to: copy::sent_to(&address),
        expires_in_seconds: opened.good_for.as_secs(),
    }))
}

/// Answer a challenge with the code, and be signed in.
///
/// **This is also what proves the address.** The code went to
/// `users.email` and came back, which is the only demonstration of control
/// over a mailbox this build can make, so the same request that opens the
/// session stamps `users.email_proven_at`.
#[utoipa::path(
    post, path = "/api/v1/auth/challenge/answer", tag = "auth",
    request_body = CodeAnswer,
    responses(
        (status = 200, body = SignedIn),
        (status = 401, body = ApiError, description = "Wrong, expired, or out of guesses"),
    ),
)]
pub(super) async fn answer_challenge(
    State(state): State<AppState>,
    noted: crate::reached::Noted,
    Json(answer): Json<CodeAnswer>,
) -> ApiResult<Json<SignedIn>> {
    let answered = challenge::answer(&answer.challenge, &answer.code).map_err(|why| {
        ApiError::new(
            ErrorCode::Unauthorized,
            match why {
                challenge::Refused::Unknown => copy::CHALLENGE_UNKNOWN,
                challenge::Refused::Expired => copy::CODE_EXPIRED,
                challenge::Refused::Wrong => copy::WRONG_CODE,
                challenge::Refused::OutOfGuesses => copy::OUT_OF_GUESSES,
            },
        )
    })?;

    let who = ft_core::UserId::from_stored(answered.user_id.clone());

    // **Asked again rather than carried from the first step.** Ten minutes
    // is long enough for an administrator to switch somebody off, and
    // offboarding that completes while a code is in flight must not be
    // undone by the code. `password_opens` makes the same check on the first
    // step; this is the same check at the other end of the gap.
    let Some(user) = state
        .accounts
        .user_by_id(&who)
        .await?
        .filter(|u| !u.disabled)
    else {
        return Err(ApiError::new(
            ErrorCode::Unauthorized,
            copy::CHALLENGE_UNKNOWN,
        ));
    };

    // The address the code was *sent* to, not whatever the row holds now.
    // `prove_email` writes nothing if they no longer match, which is the
    // right answer: the proof is about an address, and that is not this
    // person's address any more.
    match state.accounts.prove_email(&who, &answered.address).await {
        // **And the membership an invitation was waiting to give them, in
        // the same transaction.** `invitations::complete_for` is reached
        // from inside `prove_email`, not from here, because proving an
        // address and acting on that proof must not be two transactions —
        // see its documentation. Said out loud because it is the only place
        // in the product where somebody gains a membership with no
        // administrator pressing anything.
        Ok(proven) if proven.proven => {
            for joined in &proven.joined {
                tracing::info!(
                    user = %user.username,
                    org = %joined.org,
                    role = %joined.role,
                    "an invitation completed on a proven address"
                );
            }
        }
        Ok(_) => tracing::warn!(
            user = %user.username,
            "a sign-in code was answered for an address that has since changed, \
             so nothing was proven"
        ),
        // **Not a refusal.** They read a code out of their own mailbox; a
        // failed write of the record of that should not cost them the
        // session. The address stays unproven, which is a true statement.
        Err(e) => tracing::error!(
            user = %user.username,
            "could not record a proven address: {e:#}"
        ),
    }

    let home = state.accounts.home_org(&who).await?;
    if home.is_none() {
        // `login` says the same thing in the same state and for the same
        // reason — see the comment there.
        tracing::error!(
            user = %user.username,
            "signed in, but belongs to no organisation. The session will not \
             be looking at one"
        );
    }
    let token = state.accounts.open_session(&who, home.as_ref()).await?;

    // **The record of who this is**, because the gate could not say. This
    // path is one of the sixteen `auth::require` returns out of before it
    // decides who anybody is, so without this line a successful sign-in is
    // recorded as `principal=-` — and on a `code+password` or Google
    // installation that is every sign-in there is. See
    // `reached::Noted::signed_in`, and `tests::every_sign_in_says_who_signed_in`,
    // which is what stops these five drifting apart.
    noted.signed_in(&user, home.as_ref());

    // The password lockout is keyed by username and is a different counter
    // from the challenge's. Somebody who has just signed in should not be
    // carrying either.
    forget_failures(&user.username);
    tracing::info!(user = %user.username, "signed in with a code");

    // Read back, so the `emailProven` the client gets is what was just
    // written rather than what was true before it.
    let user = state.accounts.user_by_id(&who).await?.unwrap_or(user);
    Ok(Json(SignedIn { token, user }))
}

// ── The first sign-in of an account that has never had a password ────────
//
// Three endpoints, one way in: `code+password`. Somebody types their
// address, a code goes to it, and answering the code earns the right to
// choose the first password this account has ever had — which is also the
// moment `users.email_proven_at` is stamped and any invitation waiting on
// the address becomes a membership.
//
// **Holes in the gate, for `login`'s reason**, and the same sentence
// applies: signing in cannot require being signed in. None of the three is
// weaker than the door beside it. The first sends a code and discloses
// nothing; the second takes five guesses at eight digits inside a
// fifteen-minute window, which is `challenge.rs`'s own limit and not a new
// one; the third takes a handle nobody is given unless a code came back out
// of a mailbox.
//
// ## The two things this path does differently, and why
//
// **Every answer is the same answer.** The address is typed by somebody with
// no credential at all, so a response that varied — an account here, no
// account here, an account that has a password — would tell anybody who can
// reach the port which addresses have been invited to this Firetower.
// [`first_signin`] therefore answers 200 whatever it finds, and
// [`answer_first_code`] collapses all four of `challenge::Refused` into one
// sentence. `invitations::copy::NOT_OUTSTANDING` is the established
// precedent for one message over several states and says why.
//
// What that costs is said out loud rather than discovered: a relay that
// breaks after `mail::available` last proved it produces a person who is
// told a code is on its way and never gets one, with the failure in the log
// and not on their screen. The alternative is `copy::COULD_NOT_SEND` here,
// which is only ever reachable for an address that *does* have an account
// waiting — an oracle wearing a helpful sentence.
//
// **There is no challenge handle at the first step.** `password+code` hands
// one back because the password step has already happened and the handle is
// what proves it; here there is nothing before the code, so a handle would
// be minted for whoever typed an address — which is whoever is guessing — and
// would protect nothing while giving the response something account-shaped
// to vary on. `challenge::answer_as` is that decision, argued there.

/// Where to send the code. Nothing else identifies anybody.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FirstSignIn {
    pub email: String,
}

/// What asking for a first-sign-in code gets, whatever was found.
///
/// **One field, and deliberately nothing that depends on the address.** No
/// handle, no masked address, no account. See the note above this group: the
/// body is identical for an address with an invited account waiting and for
/// one that has never existed.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FirstCodeSent {
    /// How long a code is good for, if one went. A constant, so it says
    /// nothing about whether one did.
    pub expires_in_seconds: u64,
}

/// The address and the code that went to it.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FirstCodeAnswer {
    pub email: String,
    /// Eight digits. Whitespace anywhere in it is ignored, so a code pasted
    /// out of the message is accepted whatever came with it.
    pub code: String,
}

/// A mailbox proved, and the right to set one password.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FirstCodeAccepted {
    /// Sent back with the password. 24 bytes of randomness, so the endpoint
    /// that sets a first password cannot be reached by somebody who did not
    /// read the code. Spent on first use.
    pub setup: String,
    /// How long there is to choose a password before it has to start again.
    pub expires_in_seconds: u64,
}

/// The handle, and the password to set.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FirstPasswordChoice {
    pub setup: String,
    pub password: String,
}

/// Email a code to an account that has never had a password.
///
/// **Answers 200 whatever it finds**, including for an address this
/// Firetower has never heard of, and takes the same time over it either
/// way. See the note above this group.
// Not in the doc comment, because utoipa publishes that as the endpoint's
// description and these are two private names: [`SAME_ANSWER_FOR`] is the
// floor every answer here is held to, and [`post_a_first_signin_code`] is
// why the floor is enough — the send is handed to a task rather than
// awaited, so no part of the relay's cost is on this request's clock.
#[utoipa::path(
    post, path = "/api/v1/auth/first-signin", tag = "auth",
    request_body = FirstSignIn,
    responses(
        (status = 200, body = FirstCodeSent, description = "A code is on its way, if that address has an account that has never had a password"),
        (status = 400, body = ApiError, description = "Not an address, or this deployment does not offer a first sign-in"),
        (status = 429, body = ApiError, description = "This network address has asked for too many codes lately. Only on a deployment that signs people up"),
    ),
)]
pub(super) async fn first_signin(
    State(state): State<AppState>,
    caller: crate::auth::Caller,
    Json(request): Json<FirstSignIn>,
) -> ApiResult<Json<FirstCodeSent>> {
    let there = Reachable::of(&state).await;
    first_signin_is_offered(&state, &there).await?;

    // Shape first, and it is not an oracle: it is a fact about the string
    // that was typed rather than about this Firetower, and the client can
    // check it without asking.
    let email = crate::accounts::check_address(&request.email)
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?
        .to_string();

    // **The budget on the amplifier itself, and the gate in front of it is
    // the whole design.**
    //
    // `signups` bounds how fast accounts are made. It does not bound the
    // stock, and every password-less account is a five-codes-per-window
    // faucet that opens here — so a caller with a day's accumulated stock
    // could ask for thousands of messages from one address through an
    // endpoint that counted nothing. `crate::auth::first_signins` is that
    // bound.
    //
    // *Only where `billing.is_on()`*, which is what keeps this off every
    // installation that exists today. This door is reached on **every**
    // deployment — it is how an invited colleague completes their account —
    // so unlike `signup` there is no refusal to hide behind, and a plain
    // limit here would start refusing a self-hosted office of six. The
    // variable is the one condition that separates a deployment anybody can
    // mint an account on from one where every account arrives by invitation,
    // and a self-hoster has never set it. Nothing above this line changed,
    // so their path is what it was.
    //
    // *After `first_signin_is_offered` and `check_address`*, on `signup`'s
    // two reasons: a deployment that offers nothing here records nothing,
    // and a typo does not spend an allowance shared with everybody behind
    // the same network address.
    //
    // *Before `started`*, so the refusal sits outside the timing envelope
    // like the two above it. It is identical for every address — the key is
    // the caller and nothing else — so there is nothing here for the uniform
    // answer to protect.
    if state.billing.is_on() {
        crate::auth::first_signins::take(caller.0).map_err(
            |crate::auth::first_signins::TooMany| {
                tracing::info!(
                    "a network address asked for more first-sign-in codes than one window allows"
                );
                ApiError::new(
                    ErrorCode::TooManyFirstCodes,
                    copy::too_many_first_codes(crate::auth::first_signins::WINDOW),
                )
            },
        )?;
    }

    // **The one answer, built before anything is looked up**, so that every
    // path below returns the same value rather than each remembering to.
    let same_either_way = Json(FirstCodeSent {
        expires_in_seconds: challenge::good_for().as_secs(),
    });

    // **Everything from here answers the same way**, so the clock starts
    // here — before the one read whose result decides how much work follows.
    let started = std::time::Instant::now();

    // **No `?` on this read, and that is deliberate.** It is the one
    // statement on this path whose outcome depends on the address, and a `?`
    // here leaves through `IntoResponse` — a different status, *and* a fast
    // one, because it skips `same_answer_after` below. An address can reach
    // it: `check_address` passes `a\0b@acme.test`, and Postgres refuses a
    // NUL in a text parameter, so a caller gets to choose which addresses
    // fail. A read that did not answer is not a fact about this address, so
    // it is answered exactly as "no account here" is.
    // `a_first_sign_in_answers_the_same_way_when_the_read_itself_fails` is
    // what holds it.
    let found = match state.accounts.account_without_a_password_at(&email).await {
        Ok(found) => found,
        Err(e) => {
            // The address is not in this line, for `signup`'s reason.
            tracing::error!("looking for an account to send a first code to failed: {e:#}");
            None
        }
    };
    let Some((who, address)) = found else {
        tracing::info!("a first sign-in was asked for by an address with no account waiting");
        same_answer_after(started).await;
        return Ok(same_either_way);
    };

    // Over the allowance. The code already in their inbox still works —
    // `challenge::open` puts the entry back untouched — so there is nothing
    // to tell them that asking again would not, and saying it would single
    // this address out.
    let Ok(opened) = challenge::open(who.as_str(), &address) else {
        tracing::info!("a first-sign-in code was asked for too many times in one window");
        same_answer_after(started).await;
        return Ok(same_either_way);
    };

    // **Handed over, not awaited.** See [`post_a_first_signin_code`] for why
    // the rest of this path cannot be on the clock this answer is measured
    // against.
    post_a_first_signin_code(state.clone(), who, address, opened, Saying::SettingUp);

    same_answer_after(started).await;
    Ok(same_either_way)
}

/// Build a first-sign-in code and hand it to the relay, **off the request's
/// clock**.
///
/// ## The envelope is not enough on its own, and this is why
///
/// [`SAME_ANSWER_FOR`] is a floor, so it hides a difference only while the
/// difference is smaller than the floor. The three things [`first_signin`]
/// could do cost wildly different amounts: an address with no account is one
/// indexed `SELECT`; one over its allowance is that plus a lookup in a map;
/// an address with an account waiting was that plus a vault decrypt, a second
/// read for the organisation's name, and **a live SMTP round trip to somebody
/// else's relay**. A floor above the third would have to be seconds, which is
/// not a floor, it is an outage.
///
/// So the work moves instead of the floor. What stays on the request is one
/// `SELECT` and one map lookup whatever the address turns out to be, and the
/// floor covers the rest — which is the same bargain [`signup`] makes, and
/// the reason [`same_answer_after`] now has two call sites rather than one.
///
/// **It closes a second oracle on the way**, which the old shape had and the
/// contract never admitted to: `mail::configured` and `organization` were
/// reached with `?`, so a vault or database failure answered 500 for an
/// address with an account waiting and 200 for every other one. A refusal
/// only some addresses can provoke is the same leak as a slow one. Nothing in
/// here can change what the caller is told, because by the time it runs the
/// caller has already been told.
///
/// **What it costs.** Nobody is waiting on the relay any more, so nobody
/// learns that it failed — which was already true of this endpoint, whose
/// answer never depended on the send. The operator's copy is still the
/// `error` line, and it is still the only place the truth appears.
/// Which of the two whole-credential codes this is.
///
/// **A parameter rather than a second copy of [`post_a_first_signin_code`],
/// which is the call that function's own documentation makes about itself:
/// the challenge has to be put back on every failure below, and a second
/// copy of that handling is a second chance to forget it.** What differs
/// between the two paths is one function call — the words — and everything
/// around it is identical.
///
/// It decides nothing else. Both are built after the answer has gone, both
/// keep their digits out of the subject, and neither says anything that
/// depends on what was found.
#[derive(Clone, Copy)]
enum Saying {
    /// `code+password`. Ends *lets you choose your password*, which is
    /// true there and false on the other one.
    SettingUp,
    /// `code`. Ends *nothing happens without the code*, which is the only
    /// honest warning on a door anybody can cause a send from.
    SigningIn,
}

impl Saying {
    fn written(self, org: Option<&str>, code: &str, minutes: u64) -> crate::mail::copy::SignInCode {
        match self {
            Saying::SettingUp => crate::mail::copy::first_signin_code(org, code, minutes),
            Saying::SigningIn => crate::mail::copy::code_sign_in(org, code, minutes),
        }
    }
}

fn post_a_first_signin_code(
    state: AppState,
    who: ft_core::UserId,
    address: String,
    opened: challenge::Opened,
    saying: Saying,
) {
    tokio::spawn(async move {
        // **The challenge goes with every failure below**, for
        // `open_challenge`'s reason: nothing reached a mailbox, so nothing
        // was spent, and somebody retrying against a relay that has just been
        // fixed should not find their allowance used up by sends that never
        // happened.
        let config = match crate::mail::configured(state.db.pool(), &state.vault, &state.mail).await
        {
            Ok(Some(config)) => config,
            // `first_signin_is_offered` already asked `mail::available`,
            // which is the stricter question. Reaching here means the
            // settings changed between the two reads.
            Ok(None) => {
                challenge::forget(who.as_str());
                tracing::error!(
                    "a first-sign-in code was asked for and this Firetower cannot send email"
                );
                return;
            }
            Err(e) => {
                challenge::forget(who.as_str());
                tracing::error!("a first-sign-in code could not read the mail settings: {e:#}");
                return;
            }
        };

        let organization = match state.accounts.organization().await {
            Ok(organization) => organization,
            Err(e) => {
                challenge::forget(who.as_str());
                tracing::error!("a first-sign-in code could not read the organisation: {e:#}");
                return;
            }
        };

        let written = saying.written(
            organization.as_ref().map(|o| o.name.as_str()),
            &opened.code,
            opened.good_for.as_secs() / 60,
        );
        let message = address.parse().ok().and_then(|to| {
            lettre::Message::builder()
                .from(config.from.clone())
                .to(to)
                .subject(written.subject)
                .body(written.body)
                .ok()
        });
        let Some(message) = message else {
            challenge::forget(who.as_str());
            tracing::error!("could not build a first-sign-in code message");
            return;
        };

        if let Err(e) = crate::mail::send(&config, message).await {
            challenge::forget(who.as_str());
            // At `error` rather than `warn`, and with the relay's own answer,
            // because this is the one failure on this path that nobody is
            // told about. The person is looking at *a code is on its way*;
            // the only place the truth appears is here.
            tracing::error!("a first-sign-in code could not be sent: {e}");
            return;
        }

        tracing::info!("a first-sign-in code was sent");
    });
}

/// Answer a first-sign-in code, and earn the right to set a password.
///
/// **No session opens here.** The way is not finished until a password has
/// been chosen, and a session on an account that still has no password is
/// the half-walked state this design does not have.
#[utoipa::path(
    post, path = "/api/v1/auth/first-signin/answer", tag = "auth",
    request_body = FirstCodeAnswer,
    responses(
        (status = 200, body = FirstCodeAccepted),
        (status = 400, body = ApiError, description = "This deployment does not offer a first sign-in"),
        (status = 401, body = ApiError, description = "Not the code"),
    ),
)]
pub(super) async fn answer_first_code(
    State(state): State<AppState>,
    Json(answer): Json<FirstCodeAnswer>,
) -> ApiResult<Json<FirstCodeAccepted>> {
    let there = Reachable::of(&state).await;
    first_signin_is_offered(&state, &there).await?;

    let not_the_code = || ApiError::new(ErrorCode::Unauthorized, copy::NOT_THE_FIRST_CODE);

    let email = crate::accounts::check_address(&answer.email)
        .map_err(|_| not_the_code())?
        .to_string();

    // **An address with nothing waiting on it is refused exactly as a wrong
    // code is**, which is the whole of why there are not four sentences
    // here. An account that has since been given a password, or switched
    // off, lands here too.
    let Some((who, _)) = state.accounts.account_without_a_password_at(&email).await? else {
        return Err(not_the_code());
    };

    // One sentence for all four of `challenge::Refused`. The remedy is the
    // same for every one of them — ask for another code — and the four are
    // not distinguishable from outside without saying whether this address
    // had a live challenge, which is the thing this path must not say.
    let answered = challenge::answer_as(who.as_str(), &answer.code).map_err(|_| not_the_code())?;

    // The code came out of the mailbox. What that earns is one chance to set
    // one password, not a session.
    let claim = challenge::prove(&answered.user_id, &answered.address);
    tracing::info!("a first-sign-in code was answered");
    Ok(Json(FirstCodeAccepted {
        setup: claim.handle,
        expires_in_seconds: claim.good_for.as_secs(),
    }))
}

/// Choose the first password this account has ever had, and be signed in.
///
/// **This is where the way finishes**: the password is written, the address
/// is proven, and every invitation waiting on it becomes a membership — all
/// in one transaction, in `accounts::set_first_password`.
#[utoipa::path(
    post, path = "/api/v1/auth/first-signin/password", tag = "auth",
    request_body = FirstPasswordChoice,
    responses(
        (status = 200, body = SignedIn),
        (status = 400, body = ApiError, description = "Too short, or this account has a password now"),
        (status = 401, body = ApiError, description = "That setup has expired"),
    ),
)]
pub(super) async fn choose_first_password(
    State(state): State<AppState>,
    noted: crate::reached::Noted,
    Json(request): Json<FirstPasswordChoice>,
) -> ApiResult<Json<SignedIn>> {
    let there = Reachable::of(&state).await;
    first_signin_is_offered(&state, &there).await?;

    // **Before the handle is spent**, because spending it costs another
    // code and an email. A password that is too short is the one refusal
    // here somebody can act on immediately, so it must not end the attempt.
    crate::accounts::check_password(&request.password)
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?;

    // Spent whether or not what follows works. See `challenge::claim`.
    let claimed = challenge::claim(&request.setup)
        .map_err(|_| ApiError::new(ErrorCode::Unauthorized, copy::FIRST_SIGNIN_OVER))?;
    let who = ft_core::UserId::from_stored(claimed.user_id.clone());

    let set = state
        .accounts
        .set_first_password(&who, &claimed.address, &request.password)
        .await
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?;

    let crate::accounts::FirstPassword::Chosen { joined } = set else {
        // The door shut between the code and the password: an administrator
        // reset the password, switched the account off, or changed its
        // address. Said rather than hidden — the person has already proved
        // the mailbox, so there is nobody left to keep this from.
        tracing::warn!("a first password was refused: the account is not one any more");
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            copy::ALREADY_HAS_A_PASSWORD,
        ));
    };

    let Some(user) = state.accounts.user_by_id(&who).await? else {
        tracing::error!("a first password was written for an account that is gone");
        return Err(ApiError::new(
            ErrorCode::Unauthorized,
            copy::FIRST_SIGNIN_OVER,
        ));
    };

    for seat in &joined {
        tracing::info!(
            user = %user.username,
            org = %seat.org,
            role = %seat.role,
            "an invitation completed on a first sign-in"
        );
    }

    // The organisation the session opens in, read after the memberships the
    // transaction above wrote — which on this path is normally the one that
    // invited them, and is their only one.
    let home = state.accounts.home_org(&who).await?;
    if home.is_none() {
        // `login` says the same thing in the same state and for the same
        // reason. Here it means the invitation that made this account was
        // withdrawn or expired while they were reading their code: they have
        // an account and a password of their own, and belong to nothing.
        tracing::error!(
            user = %user.username,
            "chose a first password, and belongs to no organisation. The \
             invitation was withdrawn or has expired"
        );
    }
    let token = state.accounts.open_session(&who, home.as_ref()).await?;

    // **The record of who this is**, because the gate could not say. This
    // path is one of the sixteen `auth::require` returns out of before it
    // decides who anybody is, so without this line a successful sign-in is
    // recorded as `principal=-` — and on a `code+password` or Google
    // installation that is every sign-in there is. See
    // `reached::Noted::signed_in`, and `tests::every_sign_in_says_who_signed_in`,
    // which is what stops these five drifting apart.
    noted.signed_in(&user, home.as_ref());

    tracing::info!(user = %user.username, "signed in for the first time");
    Ok(Json(SignedIn { token, user }))
}

/// Whether this deployment offers a first sign-in at all, as a refusal.
///
/// **Asked at every one of the three steps rather than carried**, which is
/// `answer_challenge`'s rule one door along: the three are minutes apart, and
/// an administrator forbidding the way, or a relay that stops being proved,
/// should stop the walk rather than be overtaken by it.
///
/// It discloses what `/bootstrap` already answers on purpose, so there is
/// nothing here for the uniform answers above to protect.
async fn first_signin_is_offered(state: &AppState, there: &Reachable) -> Result<(), ApiError> {
    if state.sign_in.can_walk_a_first_signin(there).await {
        return Ok(());
    }
    Err(ApiError::new(
        ErrorCode::InvalidRequest,
        copy::NO_FIRST_SIGNIN_HERE,
    ))
}

// ── Signing up ──────────────────────────────────────────────────────────
//
// One endpoint, and it is the shortest one on this path because it is the
// only step of a signup that did not already exist. Somebody with no account
// anywhere types their address; an account is made with no password and no
// membership; and the three endpoints above — the shipped `code+password` —
// finish it.
//
// **It is not a fourth step of the first sign-in**, and the distinction is
// the one this ticket is most likely to be got wrong on. `code+password`'s
// last step completes an *invitation*, which is what writes the membership;
// a signup has no invitation, and the membership arrives later from billing
// through `POST /api/v1/organizations/for-existing-account`. The two flows
// share their first two screens and diverge at the third, which is why
// nothing here reaches `invitations`.
//
// **Why an account has to be made at all**, rather than sending somebody
// straight to pay: `for-existing-account` refuses an address with no account,
// deliberately — it adopts an administrator rather than minting one, which is
// what keeps a password from travelling through a third party. So the account
// exists first, chooses its own password, and is adopted afterwards.

/// Where to send the code. Nothing else identifies anybody.
///
/// The same one field as [`FirstSignIn`], and a type of its own rather than
/// that one reused: these are two endpoints with two meanings, and a shared
/// request type is how a field added for one of them turns up on the other.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SignUp {
    pub email: String,
}

/// How long every answer from [`signup`] and [`first_signin`] takes, at
/// least.
///
/// **The timing half of answering identically.** The body and the status are
/// the same for an address with no account, one with an account, and one with
/// a password — but the work behind them is not: one writes a row and the
/// others collide on a unique index and stop. Left alone, a caller with a
/// stopwatch has the oracle back, on an endpoint that is on the open
/// internet by design.
///
/// **Both endpoints or neither.** They are unauthenticated, they sit next to
/// each other, and they partition the same set of addresses — so an envelope
/// on one of them is worth nothing while the other answers at the speed of
/// what it found. Probing `first-signin`, then `signup`, then `first-signin`
/// again separated all three classes for exactly as long as this had one call
/// site. [`post_a_first_signin_code`] is what made the second one affordable.
///
/// So every answer is held to a floor well above the spread between those
/// paths. It is a floor rather than a fixed delay: a request that has already
/// taken longer is answered at once, because padding past it would be waiting
/// for a deadline that has gone.
///
/// **What it does not claim.** A database slow enough to push the write past
/// this would widen the envelope again. The honest statement is that the
/// difference a caller can measure is bounded by how much the *work* varies
/// above this floor, which on any deployment that is answering at all is
/// nothing. `signup_answers_the_same_way_whatever_it_finds` is where that is
/// held.
pub(crate) const SAME_ANSWER_FOR: std::time::Duration = std::time::Duration::from_millis(250);

/// Hold an answer until [`SAME_ANSWER_FOR`] has passed since `started`.
///
/// Its own function because three handlers' worth of paths return through it
/// and a floor written at each of them is a floor one of them gets wrong.
/// What its own test holds, and what it cannot, is written on
/// `the_envelope_holds_an_answer_until_its_floor` — the short version is
/// that the *call sites* are held by the endpoint cases and the *shape* is
/// held there.
async fn same_answer_after(started: std::time::Instant) {
    let spent = started.elapsed();
    if let Some(left) = SAME_ANSWER_FOR.checked_sub(spent) {
        tokio::time::sleep(left).await;
    }
}

/// Make an account from an address, with no password and no organisation.
///
/// **Answers 202 whatever it finds**, including for an address that already
/// has an account and for one that already has a password. See the note
/// above this group, and [`SAME_ANSWER_FOR`] for the half of that which is
/// not about the body.
///
/// 202 rather than 201: what the caller is told is that the request was
/// accepted, and *whether a row was created* is precisely the thing this
/// endpoint must not say. There is no body and no `Location`, for the same
/// reason.
// Not in the doc comment, for the reason written on `first_signin`: utoipa
// publishes that as the endpoint's description, and this paragraph is about
// private Rust names an API consumer cannot see.
//
// **One answer for every address, which is the claim worth making.** It was
// written here as "one answer and not two", and that is no longer the shape:
// a 429 is the second status, from the budget below. The two are not the
// same kind of thing and the distinction is the whole of why one went and
// the other is allowed to stay.
//
// A 409 lived here, for an address no username could be found for — held to
// the same envelope, and still a second status that some addresses reached
// and others did not. A caller could fill nineteen of the twenty names under
// a prefix and let somebody else's row decide the twentieth, which read back
// as *an address beginning with these characters is registered here*.
// [`crate::accounts::username_with_own_id`] removes the condition rather
// than the status: there is no address a username cannot be found for, and
// `no_row_the_caller_did_not_write_changes_what_signup_answers` is what
// holds it.
//
// The 429 is decided by **requests this caller made**, and by nothing in the
// database. Every address this caller tries is answered the same way at the
// same point, and no row anybody else wrote moves it — which is the property
// the 409 failed and `no_row_the_caller_did_not_write_changes_what_signup_
// answers` now holds across the budget as well.
#[utoipa::path(
    post, path = "/api/v1/auth/signup", tag = "auth",
    request_body = SignUp,
    responses(
        (status = 202, description = "Accepted. Walk `code+password` next, whatever was found here"),
        (status = 400, body = ApiError, description = "Not an address, or this deployment does not sign anybody up"),
        (status = 429, body = ApiError, description = "This network address has signed up too many times lately"),
    ),
    security(()),
)]
pub(super) async fn signup(
    State(state): State<AppState>,
    caller: crate::auth::Caller,
    Json(request): Json<SignUp>,
) -> ApiResult<axum::http::StatusCode> {
    // **Before the envelope, and that is safe.** This is a fact about the
    // deployment rather than about the address — `/bootstrap` answers it
    // already, through `billingUrl` and `authModes` — so it is identical for
    // every caller and there is nothing here for the uniform answer below to
    // protect.
    let there = Reachable::of(&state).await;
    signup_is_offered(&state, &there).await?;

    // Shape next, and it is not an oracle either: it is a fact about the
    // string that was typed, and the client can check it without asking.
    // `first_signin` takes it in the same order for the same reason.
    let email = crate::accounts::check_address(&request.email)
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?
        .to_string();

    // **The budget, and it is third for three reasons.**
    //
    // *After `signup_is_offered`*, so a deployment that sells nothing never
    // records anything: a self-hoster's calls are refused before this line
    // and the map stays empty on every installation that exists today.
    //
    // *After `check_address`*, so a typo does not spend an allowance that is
    // shared with everybody behind the same network address. A string that
    // is not an address cannot manufacture an account, and the office this
    // bound is measured against is the one that should not pay for somebody
    // mistyping.
    //
    // *Before `started`*, so the refusal sits outside the timing envelope
    // like the two above it. It is identical for every address — the key is
    // the caller and nothing else — so there is nothing here for the uniform
    // answer to protect, and holding it to the floor would only mean a
    // caller who is already being refused occupies a task for a quarter of a
    // second each time.
    //
    // **Why this endpoint rather than `challenge::open`**, which is where
    // the five-per-window allowance being amplified actually lives: a limit
    // there would also be reached by `first_signin` and `open_challenge`, on
    // every installation, signed up or not. An invited person completing
    // their account from an office of six would start being refused by a
    // change made for signup. `crate::auth::signups` has the rest.
    crate::auth::signups::take(caller.0).map_err(|crate::auth::signups::TooMany| {
        tracing::info!("a network address signed up more times than one window allows");
        ApiError::new(
            ErrorCode::TooManySignups,
            copy::too_many_signups(crate::auth::signups::WINDOW),
        )
    })?;

    // **Everything from here answers the same way**, so the clock starts
    // here — before the one statement whose cost depends on what is in the
    // database.
    let started = std::time::Instant::now();

    // **The address is not logged, on any arm — including the error one.**
    // It is the one value a caller supplies, and a log that recorded which
    // addresses already had accounts would be the oracle with a slower read
    // path. `first_signin` writes its lines the same way.
    //
    // The third arm is the one that needed saying out loud. `{e:#}` is
    // whatever came back from below, and `Access::provision_principal_on`
    // used to end `could not find a free name for ana@acme.com` — the
    // address, in the operator's log, ten lines under this sentence, and
    // reachable in twenty-one requests. Every error raised on this path now
    // names the installation's own values and none of the caller's.
    match state.accounts.create_signup_user(&email).await {
        Ok(crate::accounts::SignedUp::Created(_)) => {
            tracing::info!("an account was signed up for and has no organisation yet");
        }
        Ok(crate::accounts::SignedUp::AlreadyAnAccount) => {
            tracing::info!("somebody signed up at an address that already has an account");
        }
        // **A failure is answered the same way too.** Anything else would be
        // a refusal only reachable for some addresses, which is the oracle
        // again — and there is nothing the person could do about it. The
        // operator's copy of it is this line.
        Err(e) => {
            tracing::error!("signing somebody up failed: {e:#}");
        }
    }

    same_answer_after(started).await;
    Ok(axum::http::StatusCode::ACCEPTED)
}

/// Whether this deployment signs anybody up, as a refusal.
///
/// **Two conditions and both are necessary**, which is why this is not
/// `billing.is_on()` on its own:
///
/// * the operator has said where somebody pays, which is what makes a
///   signup lead anywhere;
/// * `code+password` can actually be finished here — the administrator
///   permits it and there is a proved relay — which is what makes the three
///   steps after this one walkable.
///
/// The second is the per-request half of the refusal `billing::from_env`
/// makes at boot. That one is about the operator's ceiling, which cannot
/// change while the process runs; this one is about the stored policy and
/// the relay, which can.
///
/// It discloses what `/bootstrap` already answers, on purpose.
async fn signup_is_offered(state: &AppState, there: &Reachable) -> Result<(), ApiError> {
    if state.billing.is_on() && state.sign_in.can_walk_a_first_signin(there).await {
        return Ok(());
    }
    Err(ApiError::new(
        ErrorCode::InvalidRequest,
        copy::NO_SIGNUP_HERE,
    ))
}

// ── Signing in with a code and nothing else ─────────────────────────────
//
// `code`. Two endpoints, and they are `first-signin`'s first two with the
// third deleted and one term taken out of a `WHERE` clause. What that leaves
// is the whole way in: an address, a code, a session.
//
// **Why it is two endpoints and not three.** `code+password` cannot end at
// the code, because a session on an account with no password is a state that
// design does not have — the way finishes by giving the account the password
// it was missing. This way has nothing to give it. The code came out of the
// mailbox on the account and that is the credential, so the second request
// returns a session and there is nothing left to ask for.
//
// **The enumeration rule is the same rule and is stricter here.** The
// `first-signin` group answers one body, one status and one elapsed time for
// every address so that nobody can learn which addresses have been invited.
// This door does that and has one more thing to hide: on a deployment that
// signs people up it *creates* an account for an address it does not know,
// so it must not say which addresses it already had either. What makes that
// affordable is that the two cases converge — found or created, the next
// thing that happens is a code to that mailbox — so there is one path below
// the lookup rather than two held to the same clock.
//
// **It is not a fourth way for a self-hoster to worry about.**
// `code_signin_is_offered` is `Way::Code` standing and completable, and
// `policy::on_by_default` answers `false` for it. An installation that has
// not been configured for this answers `NO_CODE_SIGNIN_HERE` to every call
// here, exactly as it answers `NO_SIGNUP_HERE` today.

/// Where to send the code. Nothing else identifies anybody.
///
/// A type of its own rather than [`FirstSignIn`] reused, for that type's own
/// reason: two endpoints with two meanings, and a shared request type is how
/// a field added for one of them turns up on the other.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CodeSignIn {
    pub email: String,
}

/// What asking for a code gets, whatever was found.
///
/// **One field, and deliberately nothing that depends on the address.** No
/// handle, no masked address, no account, and nothing that says whether one
/// was created. See the note above this group.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CodeOnItsWay {
    /// How long a code is good for, if one went. A constant, so it says
    /// nothing about whether one did.
    pub expires_in_seconds: u64,
}

/// The address and the code that went to it.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CodeSignInAnswer {
    pub email: String,
    /// Eight digits. Whitespace anywhere in it is ignored, so a code pasted
    /// out of the message is accepted whatever came with it.
    pub code: String,
}

/// Email a code to this address, making an account for it if there is none.
///
/// **Answers 200 whatever it finds**, including for an address this
/// Firetower has never heard of and for one whose account is switched off,
/// and takes the same time over it either way. See the note above this
/// group.
// Not in the doc comment, for `first_signin`'s reason: utoipa publishes that
// as the endpoint's description and these are private Rust names.
//
// **An account is created only where this deployment signs people up**,
// which is `billing.is_on()` — the same single condition `signup_is_offered`
// rests on and the one that separates a deployment anybody may mint an
// account on from one where every account arrives by invitation. A
// self-hoster who deliberately permits `code` gets passwordless sign-in for
// the accounts they already have and **not** a public account factory, and
// that is a deliberate narrowing rather than an oversight: the owner asked
// for self-serve signup on the cloud, and widening it to every installation
// that turns a sign-in method on is not the same decision.
#[utoipa::path(
    post, path = "/api/v1/auth/code", tag = "auth",
    request_body = CodeSignIn,
    responses(
        (status = 200, body = CodeOnItsWay, description = "A code is on its way, if that address can be signed in"),
        (status = 400, body = ApiError, description = "Not an address, or this deployment does not sign in with a code"),
        (status = 429, body = ApiError, description = "This network address has asked for too many codes lately. Only on a deployment that signs people up"),
    ),
    security(()),
)]
pub(super) async fn code_signin(
    State(state): State<AppState>,
    caller: crate::auth::Caller,
    Json(request): Json<CodeSignIn>,
) -> ApiResult<Json<CodeOnItsWay>> {
    let there = Reachable::of(&state).await;
    code_signin_is_offered(&state, &there).await?;

    // Shape first, and it is not an oracle: it is a fact about the string
    // that was typed rather than about this Firetower. `first_signin` and
    // `signup` take it in the same order for the same reason.
    let email = crate::accounts::check_address(&request.email)
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?
        .to_string();

    // **`first_signins`' budget rather than a fourth one**, and that is a
    // decision rather than reuse for its own sake. That module bounds *how
    // many codes one network address may have this deployment send*, which
    // is exactly what this endpoint spends, and it is sized on the case this
    // one has too — a company onboarding a team from one office network. Two
    // budgets over one relay would mean a caller refused by neither could
    // still send twice what either allows.
    //
    // Behind `billing.is_on()` for its reason, which holds here unchanged: a
    // self-hosted installation never reaches it, counts nothing, and
    // remembers nothing.
    //
    // After the two checks above and before `started`, on `first_signin`'s
    // three reasons — a deployment that offers nothing records nothing, a
    // typo does not spend an office's allowance, and a refusal keyed on the
    // caller has nothing for the uniform answer to protect.
    if state.billing.is_on() {
        crate::auth::first_signins::take(caller.0).map_err(
            |crate::auth::first_signins::TooMany| {
                tracing::info!(
                    "a network address asked for more sign-in codes than one window allows"
                );
                ApiError::new(
                    ErrorCode::TooManyFirstCodes,
                    copy::too_many_first_codes(crate::auth::first_signins::WINDOW),
                )
            },
        )?;
    }

    // **The one answer, built before anything is looked up.**
    let same_either_way = Json(CodeOnItsWay {
        expires_in_seconds: challenge::good_for().as_secs(),
    });

    // Everything from here answers the same way, so the clock starts before
    // the first statement whose cost depends on the address.
    let started = std::time::Instant::now();

    let found = who_to_send_to(&state, &email).await;
    let Some((who, address)) = found else {
        tracing::info!("a sign-in code was asked for by an address with nothing to send to");
        same_answer_after(started).await;
        return Ok(same_either_way);
    };

    // Over the allowance. The code already in their inbox still works, so
    // there is nothing to tell them that asking again would not — and saying
    // it would single this address out.
    let Ok(opened) = challenge::open(who.as_str(), &address) else {
        tracing::info!("a sign-in code was asked for too many times in one window");
        same_answer_after(started).await;
        return Ok(same_either_way);
    };

    // **Handed over, not awaited, and the message is not the same
    // message.** `post_a_first_signin_code` is reused whole — a second copy
    // of it would be a second chance to forget `challenge::forget` on a
    // send that failed — and [`Saying`] is the one thing that differs.
    // `first_signin_code` ends *lets you choose your password*, which is
    // false here: this code opens a session and the walk is over.
    post_a_first_signin_code(state.clone(), who, address, opened, Saying::SigningIn);

    same_answer_after(started).await;
    Ok(same_either_way)
}

/// The account a code should go to, creating one where this deployment
/// signs people up and there is none.
///
/// **Its own function because the uniform answer depends on it having
/// exactly one exit.** Written inline, the create arm acquires a `?` sooner
/// or later and a database failure starts answering a different status for
/// the addresses that reach it — which is the oracle the envelope above
/// exists to shut, rebuilt out of error handling.
/// `first_signin`'s `No `?` on this read` note is the same argument on the
/// read, and this is it on the write.
///
/// **Every failure is `None`, which is answered exactly as *nothing to send
/// to* is.** There is nothing the person could do about any of them and the
/// operator's copy is the log line.
async fn who_to_send_to(state: &AppState, email: &str) -> Option<(ft_core::UserId, String)> {
    // **The write is attempted before the read, and the order is the whole
    // of why this is not an oracle.**
    //
    // Written the obvious way round — read, and insert only on a miss — an
    // address that already has an account costs one indexed `SELECT`, and
    // an address that does not costs that `SELECT`, a transaction with two
    // inserts, and a second `SELECT`. [`SAME_ANSWER_FOR`] is a floor rather
    // than a fixed delay, so it hides that difference only while the
    // difference stays under it. A caller with a stopwatch gets back
    // exactly the question this endpoint exists not to answer: **which
    // addresses are already here.**
    //
    // Attempting the insert first makes both answers the same work.
    // `create_signup_user` collides on `users_by_email` and rolls back, so
    // an address that is somebody's costs a transaction that writes nothing
    // and an address that is nobody's costs one that commits. That is the
    // bargain [`signup`] already makes and is why that endpoint is uniform;
    // this is the same one.
    //
    // **It removes a race rather than handling one.** The read-first shape
    // has a window between the miss and the insert, and what stood here was
    // a comment about what to do in it. There is no window now: the insert
    // is the first thing that happens and the database decides.
    //
    // **Only where this deployment signs people up**, which is
    // `billing.is_on()` — `signup_is_offered`'s own condition. A
    // self-hosted installation does none of it and answers out of one read
    // whatever it finds, which is uniform by being the same statement.
    if state.billing.is_on() {
        match state.accounts.create_signup_user(email).await {
            Ok(crate::accounts::SignedUp::Created(_)) => {
                tracing::info!(
                    "an account was made at a sign-in code's address and has no organisation yet"
                );
            }
            Ok(crate::accounts::SignedUp::AlreadyAnAccount) => {
                tracing::info!("a sign-in code's address already had an account");
            }
            // **Not a refusal, and the read below still runs.** A failure
            // to *create* says nothing about whether there is already an
            // account to send to, and a refusal only some addresses could
            // provoke is the oracle again. `signup` swallows this class the
            // same way.
            Err(e) => {
                tracing::error!("making an account for a sign-in code failed: {e:#}");
            }
        }
    }

    // **One read, and it is the same statement on every path. No `?`**, for
    // `first_signin`'s reason: a read that did not answer is not a fact
    // about this address, so it is answered exactly as *no account here* is.
    state
        .accounts
        .account_a_code_may_sign_in(email)
        .await
        .unwrap_or_else(|e| {
            // The address is not in this line, for `signup`'s reason.
            tracing::error!("looking for an account to send a sign-in code to failed: {e:#}");
            None
        })
}

/// Answer the code, and be signed in.
///
/// **This is where the way finishes.** The code came out of the mailbox on
/// the account, so the address is proven and every invitation waiting on it
/// becomes a membership — `accounts::prove_email`, the same transaction
/// `password+code` runs.
#[utoipa::path(
    post, path = "/api/v1/auth/code/answer", tag = "auth",
    request_body = CodeSignInAnswer,
    responses(
        (status = 200, body = SignedIn),
        (status = 400, body = ApiError, description = "This deployment does not sign in with a code"),
        (status = 401, body = ApiError, description = "Not the code"),
    ),
    security(()),
)]
pub(super) async fn answer_code_signin(
    State(state): State<AppState>,
    noted: crate::reached::Noted,
    Json(answer): Json<CodeSignInAnswer>,
) -> ApiResult<Json<SignedIn>> {
    let there = Reachable::of(&state).await;
    code_signin_is_offered(&state, &there).await?;

    let not_the_code = || ApiError::new(ErrorCode::Unauthorized, copy::NOT_THE_CODE);

    let email = crate::accounts::check_address(&answer.email)
        .map_err(|_| not_the_code())?
        .to_string();

    // **An address with nothing waiting on it is refused exactly as a wrong
    // code is**, which is `answer_first_code`'s rule and is why there are
    // not four sentences here. An account switched off since the code was
    // sent lands here too.
    let Some((who, _)) = state
        .accounts
        .account_a_code_may_sign_in(&email)
        .await
        .map_err(|_| not_the_code())?
    else {
        return Err(not_the_code());
    };

    // One sentence for all four of `challenge::Refused`, for
    // `answer_first_code`'s reason: the remedy is the same for every one of
    // them, and the four this path could distinguish are the four that would
    // say whether this address had a live code.
    let answered = challenge::answer_as(who.as_str(), &answer.code).map_err(|_| not_the_code())?;

    // **The address is proven here and the invitations complete with it**,
    // in one transaction. A code that came back out of a mailbox is the
    // demonstration `Way::proves_email` is about, and it is the same write
    // `answer_challenge` makes for `password+code`.
    let who = ft_core::UserId::from_stored(answered.user_id.clone());
    let proven = state.accounts.prove_email(&who, &answered.address).await?;
    for seat in &proven.joined {
        tracing::info!(
            org = %seat.org,
            role = %seat.role,
            "an invitation completed on a code sign-in"
        );
    }

    let Some(user) = state.accounts.user_by_id(&who).await? else {
        tracing::error!("a code was answered for an account that is gone");
        return Err(not_the_code());
    };

    // **No organisation is not a refusal here.** It is the ordinary state of
    // an account this endpoint has just created: `create_signup_user` writes
    // no membership, and what gives them one is buying an organisation or
    // being invited to one. `Gate`'s no-organisation door is where they
    // land. `login` and `choose_first_password` say the same thing in the
    // same state.
    let home = state.accounts.home_org(&who).await?;
    if home.is_none() {
        tracing::info!(
            user = %user.username,
            "signed in with a code and belongs to no organisation yet"
        );
    }
    let token = state.accounts.open_session(&who, home.as_ref()).await?;

    // **The record of who this is**, because the gate could not say. This
    // path is one of the sixteen `auth::require` returns out of before it
    // decides who anybody is, so without this line a successful sign-in is
    // recorded as `principal=-` — and on a `code+password` or Google
    // installation that is every sign-in there is. See
    // `reached::Noted::signed_in`, and `tests::every_sign_in_says_who_signed_in`,
    // which is what stops these five drifting apart.
    noted.signed_in(&user, home.as_ref());

    tracing::info!(user = %user.username, "signed in with a code");
    Ok(Json(SignedIn { token, user }))
}

/// Whether this deployment signs anybody in with a code alone, as a refusal.
///
/// **Asked at both steps rather than carried**, which is
/// `first_signin_is_offered`'s rule: the two are minutes apart, and an
/// administrator forbidding the way or a relay that stops being proved
/// should stop the walk rather than be overtaken by it.
///
/// It discloses what `/bootstrap` already answers, on purpose, so there is
/// nothing here for the uniform answers above to protect.
async fn code_signin_is_offered(state: &AppState, there: &Reachable) -> Result<(), ApiError> {
    if state.sign_in.offers(Way::Code, there).await {
        return Ok(());
    }
    Err(ApiError::new(
        ErrorCode::InvalidRequest,
        copy::NO_CODE_SIGNIN_HERE,
    ))
}

// ── Signing in with Google ──────────────────────────────────────────────
//
// Three endpoints, and the shape is forced by the one fact that makes this
// different from every other way in: **the person leaves.** A password, a
// code and a first sign-in are all one browser talking to one server. This
// is a browser sent to Google and sent back, and the request that comes back
// carries no session, no header and nothing of ours but a handle.
//
// `POST /auth/google/start`     mint the handles, answer where to go
// `GET  /auth/google/callback`  Google returns here; exchange, and redirect
// `POST /auth/google/claim`     the page swaps a one-time handle for a session
//
// **Why the callback does not return a session.** It is a navigation, not a
// fetch: what it can return is a page or a redirect, and a token in either
// of those is a token in the browser's history and in any referrer that
// follows. So it mints what `code+password` already uses between its own two
// steps — `challenge::prove`, a 24-byte handle spent on first use with ten
// minutes on it — puts *that* in the redirect, and the page trades it for a
// session over `POST`. The handle is worth one session to whoever holds it
// for one use; the token would be worth every request that account can make,
// for thirty days.
//
// **It is Google that is one-shot here, not just the token.** Nothing Google
// issues is stored: no refresh token is asked for, no grant is written to the
// vault, and `oauth::grant::Renewals` is never reached. The `id_token` is
// read once, inside the request that fetched it, and dropped. Once the
// session exists this account has no relationship with Google at all — the
// next sign-in is a fresh round trip, exactly as the next sign-in with a
// password is a fresh password.

/// Where to come back to once Google is done.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StartGoogle {
    /// A path on this installation's own interface, such as `/`, or
    /// [`APP_LANDING`].
    ///
    /// **A path and never a URL of the caller's choosing**, checked by
    /// [`safe_back_to`]. A caller who could put an absolute address here
    /// would have an open redirector on an unauthenticated endpoint, which
    /// is how a phishing page comes to be reached through a link that
    /// genuinely starts at this Firetower.
    ///
    /// [`APP_LANDING`] is the one exception and it is not an exception to
    /// that rule: it is a constant this server holds, matched whole, so a
    /// caller naming it chooses nothing about where the browser goes. See
    /// its own note.
    #[serde(default)]
    pub back_to: Option<String>,
}

/// Where to send the browser.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GoogleStarted {
    pub authorize_url: String,
}

/// What a page trades for a session.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GoogleClaim {
    pub handle: String,
}

/// Begin a Google sign-in.
///
/// **Answers a URL rather than redirecting**, because the caller is a page
/// script rather than a navigation: it reads this and sets `location`, which
/// keeps the decision to leave on the client where a person pressed a
/// button. `api::connectors::start_connector_authorization` answers the same
/// shape one door along.
#[utoipa::path(
    post, path = "/api/v1/auth/google/start", tag = "auth",
    request_body = StartGoogle,
    responses(
        (status = 200, body = GoogleStarted),
        (status = 400, body = ApiError, description = "This deployment does not sign in with Google"),
    ),
    security(()),
)]
pub(super) async fn start_google(
    State(state): State<AppState>,
    Json(request): Json<StartGoogle>,
) -> ApiResult<Json<GoogleStarted>> {
    let there = Reachable::of(&state).await;
    let client = google_is_offered(&state, &there).await?;

    let begun = crate::oauth::google::begin(
        &client,
        &state.api_url,
        &safe_back_to(request.back_to.as_deref()),
    );
    Ok(Json(GoogleStarted {
        authorize_url: begun.url,
    }))
}

/// Where Google sends the browser back to.
///
/// **Every exit is a redirect to this installation's own interface**,
/// including every failure, and that is the whole shape of this handler. A
/// person who pressed *Continue with Google* and changed their mind is
/// looking at Google's screen; what they should find when they come back is
/// the sign-in page they left, not a bare error document on an API path with
/// no way back to the product.
///
/// `api::connectors::connector_callback` renders a page instead, and the
/// difference is who is reading. That one is a tab somebody opened out of a
/// settings pane and will close; this one is the one window they are trying
/// to get into Firetower through.
#[utoipa::path(
    get, path = "/api/v1/auth/google/callback", tag = "auth",
    responses((status = 303, description = "Back to the interface, with a handle or a reason")),
    security(()),
)]
pub(super) async fn google_callback(
    State(state): State<AppState>,
    axum::extract::Query(back): axum::extract::Query<GoogleReturned>,
) -> axum::response::Response {
    let landing = |back_to: &str, said: (&str, &str)| -> axum::response::Response {
        axum::response::Redirect::to(&landing_at(&state.public_url, back_to, said)).into_response()
    };

    let there = Reachable::of(&state).await;
    let Ok(client) = google_is_offered(&state, &there).await else {
        // The deployment stopped offering Google while somebody was at
        // Google. There is nothing to exchange the code with.
        return landing("/", (PROBLEM, "refused"));
    };

    // **Google's own `error` first**, which is what *Cancel* sends and is
    // not a failure of ours. It is answered as every other refusal is: there
    // is nothing for a person to do about `access_denied` that *try again*
    // does not cover.
    if back.error.is_some() || back.code.is_none() || back.state.is_none() {
        tracing::info!(
            reason = back.error.as_deref().unwrap_or("no code"),
            "a Google sign-in came back without one"
        );
        return landing("/", (PROBLEM, "refused"));
    }
    let (code, handle) = (
        back.code.unwrap_or_default(),
        back.state.unwrap_or_default(),
    );

    let who = match crate::oauth::google::finish(&client, &state.api_url, &handle, &code).await {
        Ok(who) => who,
        Err(crate::oauth::google::Refused::Unknown) => {
            // Never started here, already spent, past its ten minutes, or
            // lost to a restart. There is no `back_to` to honour, because
            // the thing that held it is the thing that has gone.
            tracing::info!("a Google sign-in came back on a handle this Firetower does not hold");
            return landing("/", (PROBLEM, "expired"));
        }
        Err(crate::oauth::google::Refused::NotSignedIn(why)) => {
            // **The operator's copy, and the only place it appears.** What
            // reaches the person is one sentence on the sign-in page.
            tracing::error!("a Google sign-in did not complete: {why}");
            return landing("/", (PROBLEM, "refused"));
        }
    };

    // **The administrator's domain list, honoured at last.**
    // `auth_policy.google_domains` has been stored, normalised and shown in
    // the pane since before Google was wired, and nothing read it because
    // nothing could. It is read here: an empty list is no restriction, and a
    // non-empty one is the administrator saying who may be in this
    // Firetower.
    let stored = state.sign_in.stored().await;
    if !allowed_domain(&stored.google_domains, &who.email) {
        tracing::info!("a Google sign-in was refused by this deployment's domain list");
        return landing(&who.back_to, (PROBLEM, "domain"));
    }

    let Some((user, _)) = google_account(&state, &who.email).await else {
        return landing(&who.back_to, (PROBLEM, "refused"));
    };

    // **The same handle `code+password` uses between its own two steps.**
    // See the note above this group for why a session does not travel in
    // the redirect.
    let proof = challenge::prove(user.as_str(), &who.email);
    tracing::info!(
        subject = %who.subject,
        "a Google sign-in completed and is waiting to be claimed"
    );
    landing(&who.back_to, (HANDLE, &proof.handle))
}

/// Trade the handle the redirect carried for a session.
///
/// **The handle is spent on first use**, so a page that reloads with it
/// still in the address bar gets the same refusal a replay does — which is
/// why the client strips it the moment it has read it.
#[utoipa::path(
    post, path = "/api/v1/auth/google/claim", tag = "auth",
    request_body = GoogleClaim,
    responses(
        (status = 200, body = SignedIn),
        (status = 400, body = ApiError, description = "This deployment does not sign in with Google"),
        (status = 401, body = ApiError, description = "That handle is spent or expired"),
    ),
    security(()),
)]
pub(super) async fn claim_google(
    State(state): State<AppState>,
    noted: crate::reached::Noted,
    Json(request): Json<GoogleClaim>,
) -> ApiResult<Json<SignedIn>> {
    let there = Reachable::of(&state).await;
    google_is_offered(&state, &there).await?;

    let over = || ApiError::new(ErrorCode::Unauthorized, copy::GOOGLE_SIGNIN_OVER);
    let claimed = challenge::claim(request.handle.trim()).map_err(|_| over())?;
    let who = ft_core::UserId::from_stored(claimed.user_id.clone());

    // **The address is proven and the invitations complete**, in one
    // transaction, exactly as the code path does it. Google asserting an
    // address is the demonstration `Way::proves_email` is about.
    let proven = state.accounts.prove_email(&who, &claimed.address).await?;
    for seat in &proven.joined {
        tracing::info!(
            org = %seat.org,
            role = %seat.role,
            "an invitation completed on a Google sign-in"
        );
    }

    let Some(user) = state.accounts.user_by_id(&who).await? else {
        tracing::error!("a Google sign-in was claimed for an account that is gone");
        return Err(over());
    };

    let home = state.accounts.home_org(&who).await?;
    if home.is_none() {
        tracing::info!(
            user = %user.username,
            "signed in with Google and belongs to no organisation yet"
        );
    }
    let token = state.accounts.open_session(&who, home.as_ref()).await?;

    // **The record of who this is**, because the gate could not say. This
    // path is one of the sixteen `auth::require` returns out of before it
    // decides who anybody is, so without this line a successful sign-in is
    // recorded as `principal=-` — and on a `code+password` or Google
    // installation that is every sign-in there is. See
    // `reached::Noted::signed_in`, and `tests::every_sign_in_says_who_signed_in`,
    // which is what stops these five drifting apart.
    noted.signed_in(&user, home.as_ref());

    tracing::info!(user = %user.username, "signed in with Google");
    Ok(Json(SignedIn { token, user }))
}

/// What Google puts in the query string on the way back.
#[derive(Debug, Default, Deserialize)]
pub struct GoogleReturned {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    /// `access_denied` is *Cancel*. Anything else is Google refusing.
    #[serde(default)]
    pub error: Option<String>,
}

/// Whether this deployment signs anybody in with Google, as the client to
/// do it with.
///
/// **Returns the client rather than a `bool`**, so a caller cannot ask the
/// question and then reach for `state.google` with an `unwrap`. There is one
/// place the `Option` is opened.
async fn google_is_offered(
    state: &AppState,
    there: &Reachable,
) -> Result<std::sync::Arc<crate::oauth::google::Client>, ApiError> {
    let offered = state.sign_in.offers(Way::Google, there).await;
    match (offered, state.google.clone()) {
        // `Reachable::google` *is* `state.google.is_some()`, so the second
        // arm is unreachable — and it is written rather than unwrapped
        // because the day those two come apart, this should refuse rather
        // than panic on a sign-in page.
        (true, Some(client)) => Ok(client),
        _ => Err(ApiError::new(
            ErrorCode::InvalidRequest,
            copy::NO_GOOGLE_HERE,
        )),
    }
}

/// Whether this address is on a domain the administrator accepts.
///
/// **An empty list is no restriction**, which is what every installation has
/// and is why this is not a refusal by default.
///
/// Matched on the part after the last `@`, lower-cased, against a list
/// `api::auth::domains_of` has already trimmed and lower-cased. A subdomain
/// is **not** a match: `acme.test` does not admit `evil.acme.test.co`, and
/// a suffix comparison is exactly how it would.
fn allowed_domain(domains: &[String], email: &str) -> bool {
    if domains.is_empty() {
        return true;
    }
    let Some((_, domain)) = email.rsplit_once('@') else {
        return false;
    };
    let domain = domain.trim().to_lowercase();
    domains.iter().any(|d| d.trim().to_lowercase() == domain)
}

/// The account this Google address names, making one if there is none.
///
/// **Google signs up as well as signing in**, which is what the owner asked
/// for and is the same find-or-create [`who_to_send_to`] does for a code.
/// The difference is that there is no uniform answer to protect: whoever is
/// here has just proved to Google that they hold this address, so there is
/// nobody to keep anything from — but every failure is still the same
/// refusal, because none of them is a thing a person can act on.
///
/// **An account is created only where this deployment signs people up**,
/// `who_to_send_to`'s condition and for its reason.
async fn google_account(state: &AppState, email: &str) -> Option<(ft_core::UserId, String)> {
    match state.accounts.account_a_code_may_sign_in(email).await {
        Ok(Some(found)) => return Some(found),
        Ok(None) => {}
        Err(e) => {
            tracing::error!("looking for the account a Google sign-in named failed: {e:#}");
            return None;
        }
    }

    if !state.billing.is_on() {
        tracing::info!("a Google sign-in named an address with no account, and this deployment signs nobody up");
        return None;
    }

    match state.accounts.create_signup_user(email).await {
        Ok(_) => {}
        Err(e) => {
            tracing::error!("making an account for a Google sign-in failed: {e:#}");
            return None;
        }
    }

    state
        .accounts
        .account_a_code_may_sign_in(email)
        .await
        .unwrap_or_else(|e| {
            tracing::error!("reading back the account a Google sign-in made failed: {e:#}");
            None
        })
}

/// Where an installed Firetower app receives the end of a Google sign-in.
///
/// **The phone has no address bar for Google to come back to**, which is
/// the fact the whole of this constant is about. Every other client of this
/// flow is a page: it starts the round trip, Google returns to
/// `/auth/google/callback`, and that handler redirects to a path on this
/// installation's own interface, where the script reads the handle out of
/// the query string. An app has no such page. What it has is a registered
/// URL scheme — `scheme: "firetower"` in `mobile/app.config.ts` — and a
/// system browser that hands the session back the moment a navigation
/// matches it.
///
/// So this is the one destination off this origin that the callback will
/// redirect to, and **naming it is the whole of what a caller may do**. It
/// is matched as a literal in [`safe_back_to`] and emitted as a literal in
/// [`landing_at`], so a caller cannot vary the scheme, the host or the path
/// — which is why admitting it is not [`safe_back_to`]'s rule being
/// relaxed. The set of places this endpoint will send a browser is still
/// *paths on this interface*, now with exactly one constant beside it.
///
/// **Google never sees this.** `oauth::google::redirect_uri` is what is
/// registered in the Cloud Console and it is built from `api_url`
/// regardless of who started the sign-in, so the app needs no OAuth client
/// of its own and no second URI registered. The handle travels Google →
/// this server → the app, and only the last leg is this.
///
/// It carries no deployment's address because it does not need one: the app
/// already knows which Firetower it asked, and the handle is only worth
/// anything to the server that minted it.
pub const APP_LANDING: &str = "firetower://auth/google/callback";

/// A `back_to` that cannot leave this installation.
///
/// **One rule: it is a path on this interface, or it is [`APP_LANDING`], or
/// it is `/`.** An unauthenticated endpoint that will redirect a browser
/// wherever a caller asks is an open redirector, and the link it produces
/// genuinely starts at this Firetower — which is what makes one worth
/// building a phishing page around.
///
/// `//evil.test` is the case a `starts_with('/')` check alone admits: a
/// browser reads a protocol-relative URL as another origin. A backslash is
/// the same trick in the browsers that normalise it.
fn safe_back_to(asked: Option<&str>) -> String {
    let asked = asked.unwrap_or("/").trim();
    // **Whole, and before the path rule rather than inside it.** The app's
    // landing is a constant this server holds: a caller either names it
    // exactly or names something else, and there is no part of it they can
    // vary. Admitting a *scheme* here instead — anything starting
    // `firetower://` — would hand back the open redirector, because the
    // host and path after it would be theirs to choose and any app that
    // claims the scheme would receive it.
    if asked == APP_LANDING {
        return APP_LANDING.to_string();
    }
    let safe = asked.starts_with('/')
        && !asked.starts_with("//")
        && !asked.starts_with("/\\")
        && !asked.contains(['\\', '\n', '\r']);
    if safe {
        asked.to_string()
    } else {
        "/".to_string()
    }
}

/// The query parameter a finished Google sign-in lands with.
///
/// **Named on the server rather than agreed by convention**, because two
/// clients and one handler have to spell it the same way and a typo is a
/// sign-in that silently never completes. `signin-copy-port.test.ts` reads
/// this file for both of them.
pub const HANDLE: &str = "ftGoogle";

/// The query parameter an unfinished one lands with.
///
/// Three values — `refused`, `expired`, `domain` — and the client turns each
/// into one of `auth::copy`'s sentences. **A token rather than a sentence**,
/// which is the opposite of what the rest of this path does, and the reason
/// is the channel: this one travels in a URL a person can see and edit, so a
/// sentence here would be a sentence anybody could put on this Firetower's
/// own sign-in page by sending somebody a link.
pub const PROBLEM: &str = "ftGoogleProblem";

/// Where the browser lands when Google is done, carrying one parameter.
///
/// **Built here rather than formatted at four call sites**, because every
/// one of those is a redirect an unauthenticated caller can reach and the
/// rule that keeps it on this origin has to be one rule.
/// [`safe_back_to`] is the other half and runs at the other end of the
/// round trip, on the value the caller supplied.
fn landing_at(public_url: &str, back_to: &str, (key, value): (&str, &str)) -> String {
    // **The app's landing is whole already.** It carries its own scheme, so
    // there is no interface to hang it off and `public_url` is not part of
    // the answer. Written from the constant rather than from `back_to`, so
    // that what goes in the `Location` header is this file's string even if
    // the value that arrived here somehow were not.
    if back_to == APP_LANDING {
        let mut url = reqwest::Url::parse(APP_LANDING).expect("a constant that parses");
        url.query_pairs_mut().append_pair(key, value);
        return url.to_string();
    }

    let base = public_url.trim_end_matches('/');
    let path = if back_to.starts_with('/') {
        back_to
    } else {
        "/"
    };
    let mut url = match reqwest::Url::parse(&format!("{base}{path}")) {
        Ok(url) => url,
        // `public_url` is the operator's own and is checked at start-up, so
        // this is unreachable — and a sign-in page is not the place to
        // panic about it.
        Err(_) => return format!("{base}/?{key}={value}"),
    };
    url.query_pairs_mut().append_pair(key, value);
    url.to_string()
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

    use crate::auth::policy::SignIn;
    use crate::mail::sink::Sink;
    use std::sync::Arc;

    /// Everything these tests act on: a deployment, its administrator, and a
    /// member for the refusals.
    struct Fixture {
        state: AppState,
        admin: Principal,
        member: Principal,
        /// The one `create_user` invented for the member. They have not
        /// replaced it, which is true of anybody who has just been added.
        member_password: String,
        org: crate::org::Org,
    }

    impl Fixture {
        /// What a client would be told at `/bootstrap`.
        async fn modes(&self) -> Vec<&'static str> {
            let there = Reachable::of(&self.state).await;
            self.state.sign_in.modes(&there).await
        }

        /// The same question asked of **the handler**.
        ///
        /// **Both exist because asserting only the first one is decorative,
        /// and a mutation run proved it.** Replacing `/bootstrap`'s body with
        /// `sign_in.ways()` — reporting what policy *permits* rather than
        /// what this deployment can *finish*, and dropping `proxy` — passed
        /// every test here. The one test that did call the handler was the
        /// default-installation one, where `modes` and `ways` happen to give
        /// the same answer, so it could not tell them apart.
        ///
        /// So the handler is asserted in the two fixtures where the two
        /// genuinely differ: behind a proxy, and where a permitted way cannot
        /// be completed. Either one kills that mutation; both are here
        /// because they are two different reasons for the difference.
        async fn bootstrap_modes(&self) -> Vec<String> {
            super::super::bootstrap(State(self.state.clone()))
                .await
                .0
                .auth_modes
                .into_iter()
                .map(str::to_string)
                .collect()
        }

        /// Point this deployment's mail at a sink, and prove the relay the
        /// way the pane does — a test send that got through.
        ///
        /// **Through `mail::write` and `mail::mark_proven`, which is the
        /// product's own path.** `mail::available` is what gates the code
        /// way, and it asks both halves; a fixture that wrote the row and
        /// skipped the proof would leave `password+code` incompletable and
        /// every test below would be asserting about the fallback.
        async fn sends_through(&self, sink: &Sink) {
            crate::mail::write(
                self.state.db.pool(),
                &self.state.vault,
                &crate::mail::Written {
                    host: Some("127.0.0.1".into()),
                    port: Some(sink.port),
                    security: Some(crate::mail::Security::None),
                    username: None,
                    from: Some("Westlabs Firetower <no-reply@westlabs.com>".into()),
                    public_url: Some("https://ft-e1.tail9c2b.ts.net".into()),
                },
                None,
                "dan",
            )
            .await
            .expect("the relay the pane would have saved");
            crate::mail::mark_proven(self.state.db.pool(), &self.state.mail)
                .await
                .expect("a test send that got through");

            // **The control, and this fixture is useless without it.** The
            // claim every test below rests on is that the deployment can
            // finish `password+code`; a relay that is configured and not
            // proven looks identical from the outside and silently turns
            // every one of them into a test of the fallback.
            assert!(
                Reachable::of(&self.state).await.mail,
                "the fixture did not make mail available, so nothing below is \
                 testing the code way"
            );
        }

        /// Make a change as the administrator.
        async fn change(&self, body: ChangeSignInPolicy) -> ApiResult<SignInPolicy> {
            change_sign_in_policy(
                Acting(self.state.clone()),
                Extension(self.admin.clone()),
                Json(body),
            )
            .await
            .map(|Json(it)| it)
        }

        /// Sign in with a password alone, as `POST /auth/login`.
        async fn sign_in(&self, username: &str, password: &str) -> ApiResult<SignedIn> {
            login(
                State(self.state.clone()),
                Default::default(),
                Json(Credentials {
                    username: username.into(),
                    password: password.into(),
                }),
            )
            .await
            .map(|Json(it)| it)
        }

        /// Ask for a code, as `POST /auth/challenge`.
        async fn ask_for_a_code(&self, username: &str, password: &str) -> ApiResult<CodeSent> {
            open_challenge(
                State(self.state.clone()),
                Json(Credentials {
                    username: username.into(),
                    password: password.into(),
                }),
            )
            .await
            .map(|Json(it)| it)
        }

        /// Ask for a first-sign-in code, as `POST /auth/first-signin`.
        ///
        /// **From a fresh network address every call**, which is
        /// [`somewhere_new`]'s reason one door along: `auth::first_signins`
        /// keeps one map for the whole program, so an address reused between
        /// two cases is one case spending another's allowance. The cases
        /// that are *about* the budget use [`Fixture::ask_to_set_up_from`]
        /// and hold one address across their requests, because that is the
        /// whole of what they assert.
        async fn ask_to_set_up(&self, email: &str) -> ApiResult<FirstCodeSent> {
            self.ask_to_set_up_from(somewhere_new(), email).await
        }

        /// [`Fixture::ask_to_set_up`], from a stated address.
        async fn ask_to_set_up_from(
            &self,
            from: crate::auth::Caller,
            email: &str,
        ) -> ApiResult<FirstCodeSent> {
            first_signin(
                State(self.state.clone()),
                from,
                Json(FirstSignIn {
                    email: email.into(),
                }),
            )
            .await
            .map(|Json(it)| it)
        }

        /// Answer one, as `POST /auth/first-signin/answer`.
        async fn confirm(&self, email: &str, code: &str) -> ApiResult<FirstCodeAccepted> {
            answer_first_code(
                State(self.state.clone()),
                Json(FirstCodeAnswer {
                    email: email.into(),
                    code: code.into(),
                }),
            )
            .await
            .map(|Json(it)| it)
        }

        /// Choose the first password, as `POST /auth/first-signin/password`.
        async fn choose(&self, setup: &str, password: &str) -> ApiResult<SignedIn> {
            choose_first_password(
                State(self.state.clone()),
                Default::default(),
                Json(FirstPasswordChoice {
                    setup: setup.into(),
                    password: password.into(),
                }),
            )
            .await
            .map(|Json(it)| it)
        }

        /// Answer one, as `POST /auth/challenge/answer`.
        async fn answer(&self, challenge: &str, code: &str) -> ApiResult<SignedIn> {
            answer_challenge(
                State(self.state.clone()),
                Default::default(),
                Json(CodeAnswer {
                    challenge: challenge.into(),
                    code: code.into(),
                }),
            )
            .await
            .map(|Json(it)| it)
        }

        async fn user(&self, id: &ft_core::UserId) -> User {
            self.state
                .accounts
                .user_by_id(id)
                .await
                .expect("reading a user")
                .expect("they exist")
        }
    }

    /// **An empty domain list is no restriction, and the inversion of this
    /// is a silent lockout.**
    ///
    /// `auth_policy.google_domains` has been stored, normalised and drawn in
    /// the Sign-in pane since before Google could be finished, and **nothing
    /// read it** — on `main` every reference is the struct field, the merge
    /// in `Stored::with`, and the two `SELECT`s. This release is where it
    /// starts deciding something, which makes an installation that typed a
    /// domain in once and forgot it a deployment whose behaviour changes
    /// under an upgrade.
    ///
    /// Every installation that never touched the setting has `[]`, so the
    /// empty case is the one that decides whether this is a quiet change or
    /// an outage. `domains.is_empty() -> true` is one line and reads as
    /// obviously right; written the other way round it is a deny-all that
    /// nobody would notice until a customer did.
    #[test]
    fn an_empty_domain_list_admits_everybody() {
        assert!(allowed_domain(&[], "ana@acme.test"));
        assert!(allowed_domain(&[], "ana@anything-at-all.example"));

        // **The control.** The two above pass against a function that
        // always answers `true`, which is the mutation worth killing: a
        // non-empty list has to be capable of refusing somebody, or this
        // test is asserting that the feature does nothing.
        let only_acme = vec!["acme.test".to_string()];
        assert!(allowed_domain(&only_acme, "ana@acme.test"));
        assert!(!allowed_domain(&only_acme, "ana@evil.test"));
    }

    /// A domain is matched whole, and a suffix comparison is how it would
    /// not be.
    ///
    /// `acme.test` must not admit `evil.acme.test.co` or
    /// `notacme.test` — the first is what `ends_with` gives you and the
    /// second is what a bare `contains` does.
    #[test]
    fn a_domain_is_matched_whole_and_not_by_its_ending() {
        let list = vec!["acme.test".to_string()];
        assert!(allowed_domain(&list, "ana@acme.test"));
        assert!(
            allowed_domain(&list, "ana@ACME.TEST"),
            "case is not a domain"
        );

        for refused in [
            "ana@evil.acme.test.co",
            "ana@notacme.test",
            "ana@acme.test.evil.example",
            "ana@sub.acme.test",
            "not-an-address",
        ] {
            assert!(!allowed_domain(&list, refused), "{refused}");
        }
    }

    /// **A stale domain list cannot deny a way that is not Google**, which
    /// is the self-hoster's guarantee and the reason this is a test rather
    /// than a sentence.
    ///
    /// The failure it is written for: an installation set `google_domains`
    /// once, nothing ever read it, and it then adopts `code` or keeps
    /// `password`. If the enforcement had been put anywhere but the Google
    /// callback — a shared helper on the way to `open_session`, say — that
    /// stale value would become a gate on every sign-in on the deployment,
    /// set by somebody who has forgotten doing it.
    ///
    /// **Asserted on the call sites rather than on behaviour**, because
    /// behaviour cannot show the absence of a check. There is one caller
    /// and it is the Google callback. A second one appearing is what this
    /// goes red for.
    #[test]
    fn the_domain_list_gates_google_and_nothing_else() {
        // **The shipped half of the file only.** Everything below
        // `mod tests` calls this function on purpose and would make the
        // count meaningless — including the lines of this test.
        let source = include_str!("auth.rs");
        let (shipped, suite) = source
            .split_once("\nmod tests {")
            .expect("this file has a test module");

        let called: Vec<&str> = shipped
            .lines()
            .filter(|l| l.contains("allowed_domain(") && !l.trim_start().starts_with("//"))
            .filter(|l| !l.contains("fn allowed_domain("))
            .collect();

        assert_eq!(
            called.len(),
            1,
            "the domain list is read somewhere other than the Google \
             callback, so a stale value now gates a way that is not \
             Google: {called:?}"
        );
        assert!(
            called[0].contains("stored.google_domains"),
            "{:?}",
            called[0]
        );

        // **Two controls, and the count is worthless without them.** The
        // first says the function the call sites are counted *of* still
        // exists; the second says the split actually divided the file,
        // because a `split_once` that put everything on one side would make
        // `called` empty and the count would then be asserting nothing.
        assert!(
            shipped.contains("fn allowed_domain("),
            "the function this counts call sites of is gone"
        );
        assert!(
            suite.contains("allowed_domain(&[]"),
            "the split did not separate the suite from the shipped code"
        );
    }

    async fn fixture() -> Fixture {
        with_policy(crate::auth::Policy::signing_in()).await
    }

    async fn with_policy(policy: crate::auth::Policy) -> Fixture {
        let db = crate::db::Db::open_for_test().await.unwrap();
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let admin_user = accounts
            .create_first_admin("dan", "first-password")
            .await
            .unwrap();
        let org = crate::org::of_installation(db.pool()).await.unwrap();
        let admin_user = accounts
            .set_email(&org, &admin_user.id, "dan@westlabs.com")
            .await
            .unwrap();
        let (member_user, member_password) = accounts
            .create_user(
                &org,
                "ana",
                "ana@westlabs.com",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();

        let vault = Arc::new(crate::vault::Vault::new(
            db.pool().clone(),
            crate::vault::crypto::RootKey::generate(),
        ));
        let names = crate::preview::Names::from_vault(&vault, &org);
        let connections = crate::providers::Connections::opened(db.pool().clone())
            .await
            .unwrap();
        let fleet = crate::fleet::Fleet::new(db.clone());
        // **The real thing, over the row the migration seeded.** Not
        // `SignIn::new`, which starts from a default and never reads the
        // database: every claim below is about what the stored policy does,
        // and a cache that was never filled would answer the default to all
        // of them.
        let sign_in = SignIn::opened(policy.clone(), db.pool().clone())
            .await
            .expect("the policy row the migration seeds");

        let state = AppState {
            paywall: Default::default(),
            seats: Default::default(),
            // Off, which is every deployment that has not set the variable.
            provisioning: Default::default(),
            billing: Default::default(),
            invitations: crate::invitations::Invitations::new(db.pool().clone()),
            skills: crate::skills::Skills::new(db.pool().clone()),
            roles: crate::roles::Roles::new(db.pool().clone()),
            agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
            projects: crate::projects::Projects::new(db.pool().clone()),
            environments: crate::environments::Environments::new(db.pool().clone()),
            limits: crate::limits::Limits::new(db.pool().clone()),
            updates: crate::updates::Updates::new(db.pool().clone()),
            policy,
            sign_in,
            access: crate::access::Access::new(db.pool().clone()),
            connections,
            db,
            accounts,
            fleet,
            vault,
            names,
            key_source: "test".into(),
            home: std::env::temp_dir(),
            pending: Default::default(),
            renewals: Default::default(),
            forwards: Default::default(),
            previews: Default::default(),
            mail: Default::default(),
            public_url: "http://localhost:3000".into(),
            api_url: "http://localhost:4400".into(),
            machines: None,
            selling: None,
            google: None,
        };

        Fixture {
            admin: Principal {
                subject: "dan".into(),
                via: crate::auth::Via::Session,
                user: Some(admin_user),
                org: Some(org.clone()),
            },
            member: Principal {
                subject: "ana".into(),
                via: crate::auth::Via::Session,
                user: Some(member_user),
                org: Some(org.clone()),
            },
            member_password,
            state,
            org,
        }
    }

    /// The eight digits out of the message that actually went down the wire.
    ///
    /// Read off the delivered bytes rather than returned by anything, which
    /// is the whole reason the sink exists: a test that took the code from
    /// the product could not notice a message built with the wrong one.
    fn code_in(delivered: &crate::mail::sink::Delivered) -> String {
        let subject = delivered.header("Subject").expect("a subject line");
        let digits: String = subject.chars().filter(|c| c.is_ascii_digit()).collect();
        assert_eq!(
            digits.len(),
            8,
            "the subject should carry the code so it is readable in a \
             notification: {subject}"
        );
        digits
    }

    /// The code out of a **first-sign-in** message, read off the body.
    ///
    /// Not [`code_in`], and the difference is the subject line.
    /// `mail::copy::first_signin_code` deliberately keeps the digits out of
    /// it — that code is a whole credential rather than half of one, and a
    /// subject travels further than a body. So this reads the line a person
    /// reads, which is also the stronger thing to assert.
    fn first_code_in(delivered: &crate::mail::sink::Delivered) -> String {
        let subject = delivered.header("Subject").expect("a subject line");
        assert!(
            !subject.chars().any(|c| c.is_ascii_digit()),
            "a first-sign-in code must not be in the subject, where a lock \
             screen and a relay log both see it: {subject}"
        );
        delivered
            .body()
            .lines()
            .map(|l| l.chars().filter(char::is_ascii_digit).collect::<String>())
            .find(|digits| digits.len() == 8)
            .expect("the message puts the code on a line of its own")
    }

    fn refusal(e: ApiError) -> String {
        e.message
    }

    /* ── What an installation that configures nothing sees ──────────── */

    /// **The release's central claim, at the API.** A deployment with a
    /// freshly migrated database and no environment signs in with a password
    /// and is told so.
    ///
    /// `Reachable::all()` rather than nothing: the point is that the default
    /// is `password`, not "whatever this deployment happens to be able to
    /// do". A build that offered every completable way would pass against a
    /// bare `Reachable::default()` and fail here.
    #[tokio::test]
    async fn a_deployment_that_configures_nothing_signs_in_with_a_password() {
        let f = fixture().await;

        assert_eq!(
            f.state.sign_in.modes(&Reachable::default()).await,
            vec!["password"],
            "an installation nobody has configured must look exactly as it \
             did before this release"
        );

        // **And what a relay changes, said rather than left to be
        // discovered.** `code+password` is on by default, so a deployment
        // that has proved its mail does advertise one more way than it did
        // before this release. That is the feature arriving and it is the
        // only visible difference: the way cannot be walked by any account
        // that has ever had a password, which on an installation that
        // upgrades is all of them.
        assert_eq!(
            f.state.sign_in.modes(&Reachable::all()).await,
            vec!["password", "code+password"],
        );

        // **Through `/bootstrap` itself**, not only through the method it
        // calls. What a client reads is the handler.
        //
        // **On its own this assertion is decorative, and saying so is the
        // point.** On a default installation `modes` and `ways` give the same
        // answer, so this cannot tell a handler wired to one from a handler
        // wired to the other — a mutation run proved exactly that. What
        // kills that mutation is `bootstrap_modes` in the proxy and
        // unsendable-code fixtures, where the two differ. This one is still
        // worth keeping: it is the claim that the *default* installation's
        // answer is `password`, read from the endpoint a client calls.
        assert_eq!(
            f.bootstrap_modes().await,
            vec!["password"],
            "the unauthenticated answer a client actually reads"
        );
        assert_eq!(
            f.state.sign_in.password_way(&Reachable::all()).await,
            Some(Way::Password)
        );

        let in_now = f
            .sign_in("dan", "first-password")
            .await
            .expect("the password that has always worked still works");
        assert!(!in_now.token.is_empty());
        assert_eq!(in_now.user.username, "dan");
        assert!(
            !in_now.user.email_proven,
            "nothing has proven anything, and the field says so rather than \
             guessing"
        );
    }

    /// The stored row an upgrade leaves behind: an opinion about nothing.
    #[tokio::test]
    async fn the_seeded_policy_has_no_opinion_about_anything() {
        let f = fixture().await;
        let said = sign_in_policy(Acting(f.state.clone()), Extension(f.admin.clone()))
            .await
            .expect("an administrator may read it")
            .0;

        assert_eq!(said.permitted, Vec::<Way>::new());
        assert_eq!(said.forbidden, Vec::<Way>::new());
        assert_eq!(said.allowlist, None);
        assert!(!said.require_proven_email);
        assert!(!said.trusted_proxy);
        assert_eq!(
            said.accounts_without_an_address,
            Some(0),
            "both accounts in this fixture have an address, so nobody is \
             relying on the exception in `login`"
        );
        assert_eq!(
            said.effective,
            vec![Way::Password, Way::CodeThenPassword],
            "silence means a password, plus the first sign-in that no account \
             with one can use. Not everything and not nothing"
        );
    }

    /// **A trusted proxy is not a way, and it does not disappear into one.**
    ///
    /// The ways govern the password door. A request the proxy identifies
    /// opens no session and walks no sequence, so nothing in the policy can
    /// permit or forbid it — and `/bootstrap` has always said `proxy` beside
    /// whatever else is on offer. A rebase that quietly dropped the mode
    /// would show up here.
    #[tokio::test]
    async fn a_trusted_proxy_is_reported_beside_the_ways_and_is_not_one_of_them() {
        let f = with_policy(crate::auth::Policy::behind_a_proxy()).await;

        assert_eq!(
            f.modes().await,
            vec!["password", "proxy"],
            "both doors, in that order, exactly as before this release"
        );
        assert_eq!(
            f.bootstrap_modes().await,
            vec!["password", "proxy"],
            "and the handler a client actually reads says the same. This is \
             the assertion that tells `modes` apart from `ways`: a build that \
             reported what policy permits would drop `proxy` here and nothing \
             else in this file would notice"
        );

        // It is reported on the policy payload too, because nothing else
        // there would tell an administrator that forbidding every way would
        // still leave that door open.
        let said = sign_in_policy(Acting(f.state.clone()), Extension(f.admin.clone()))
            .await
            .expect("an administrator may read it")
            .0;
        assert!(said.trusted_proxy);
        assert!(
            !said.effective.iter().any(|w| w.name() == "proxy"),
            "and it is not in the list of ways, because it is not one"
        );

        // And the policy cannot reach it. Forbidding every way is still
        // refused — the refusal is about the password door, which is the only
        // thing these ways describe.
        assert_eq!(
            refusal(
                f.change(ChangeSignInPolicy {
                    forbid: Way::EVERY.to_vec(),
                    ..Default::default()
                })
                .await
                .expect_err("a locked password door is still refused")
            ),
            crate::auth::copy::NO_WAY_IN
        );
    }

    /// Start-up does not report a deployment as shut when something in front
    /// of it is letting people in.
    #[tokio::test]
    async fn a_deployment_behind_a_proxy_is_never_reported_as_locked_out() {
        let f = with_policy(crate::auth::Policy::behind_a_proxy()).await;
        assert!(
            f.state
                .sign_in
                .locked_out(&Reachable::default())
                .await
                .is_none(),
            "there is a door and people are coming through it"
        );

        // The control: the same deployment without the proxy, where nothing
        // the operator permits can be completed, *is* reported as shut.
        let shut = with_policy(crate::auth::Policy::permitting(&[Way::Google])).await;
        assert!(
            shut.state
                .sign_in
                .locked_out(&Reachable::default())
                .await
                .is_some(),
            "or the assertion above is about nothing"
        );
    }

    /* ── Changing it ────────────────────────────────────────────────── */

    #[tokio::test]
    async fn only_an_administrator_may_read_or_change_it() {
        let f = fixture().await;
        assert_eq!(
            refusal(
                sign_in_policy(Acting(f.state.clone()), Extension(f.member.clone()))
                    .await
                    .expect_err("a member may not read it")
            ),
            crate::auth::copy::ONLY_AN_ADMINISTRATOR_MAY_CHANGE
        );
        assert_eq!(
            refusal(
                change_sign_in_policy(
                    Acting(f.state.clone()),
                    Extension(f.member.clone()),
                    Json(ChangeSignInPolicy::default()),
                )
                .await
                .expect_err("nor change it")
            ),
            crate::auth::copy::ONLY_AN_ADMINISTRATOR_MAY_CHANGE
        );
    }

    /// **The defect the two-list shape exists to make unrepresentable.**
    /// Turning one way on must not take another off.
    #[tokio::test]
    async fn a_change_names_one_way_and_leaves_the_rest_alone() {
        let sink = Sink::open().await;
        let f = fixture().await;
        f.sends_through(&sink).await;

        let after = f
            .change(ChangeSignInPolicy {
                permit: vec![Way::PasswordCode],
                ..Default::default()
            })
            .await
            .expect("permitting a second way");

        assert_eq!(after.permitted, vec![Way::PasswordCode]);
        assert_eq!(after.forbidden, Vec::<Way>::new());
        assert_eq!(
            after.effective,
            vec![Way::Password, Way::PasswordCode, Way::CodeThenPassword],
            "password and code+password had no opinion recorded and still fall \
             to the default"
        );
    }

    /// A locked door is refused where it is created, with the consequence
    /// before the remedy.
    #[tokio::test]
    async fn a_policy_with_no_way_in_is_refused() {
        let f = fixture().await;
        let said = refusal(
            f.change(ChangeSignInPolicy {
                forbid: Way::EVERY.to_vec(),
                ..Default::default()
            })
            .await
            .expect_err("that is a locked building"),
        );
        assert_eq!(said, crate::auth::copy::NO_WAY_IN);
        assert!(said.contains("including you"));

        // And nothing was written: the policy still lets them back in.
        assert_eq!(
            f.state.sign_in.ways().await,
            vec![Way::Password, Way::CodeThenPassword]
        );
    }

    /// **A policy that leaves only the first sign-in standing is a locked
    /// building, and `NO_WAY_IN` cannot see it.**
    ///
    /// This is the lockout the independent review on #671 found. An
    /// administrator forbids `password` and `password+code`; one way is
    /// still standing, so the emptiness check passes — and `code+password`
    /// can only be walked by an account that has never had a password, which
    /// after an upgrade is nobody. Every person on the installation is shut
    /// out at once, and the only remedy is an operator setting
    /// `FIRETOWER_AUTH_METHODS` and restarting the server.
    ///
    /// **Four assertions, and the second is the one that makes this a test
    /// of a lockout rather than of a string.** The refusal is checked; then
    /// the state it refuses is built through the shipped `standing` and shown
    /// to leave `password_way` with nothing to choose; then the policy is
    /// shown not to have moved, by signing in; then the remedy the message
    /// names is walked.
    ///
    /// Its sibling below is the one that holds the guard to the *shape* it
    /// had to be written in. Read them together.
    #[tokio::test]
    async fn a_policy_only_an_invited_account_could_walk_is_refused() {
        let (f, _sink, _invited) = setting_up().await;

        // The control: the administrator can sign in right now.
        assert!(f.sign_in("dan", "first-password").await.is_ok());

        let said = refusal(
            f.change(ChangeSignInPolicy {
                forbid: vec![Way::Password, Way::PasswordCode],
                ..Default::default()
            })
            .await
            .expect_err("that leaves nobody with a password a way in"),
        );
        assert_eq!(said, crate::auth::copy::only_a_first_signin_would_stand());
        assert!(
            said.contains("including you"),
            "the person reading it is the person who would be locked out: {said}"
        );

        // **What the refusal is about**, built through the shipped decision
        // functions rather than described. A row that forbade those two
        // leaves `code+password` standing — not nothing — and there is
        // still no way for an account with a password to get in.
        let shut = crate::auth::policy::Stored::default().with(&Change {
            forbid: vec![Way::Password, Way::PasswordCode],
            ..Default::default()
        });
        let left = crate::auth::policy::standing(None, false, &shut);
        assert_eq!(
            left,
            vec![Way::CodeThenPassword],
            "the premise: something *is* standing, which is why the emptiness \
             check cannot catch this"
        );
        assert!(
            left.iter().all(|w| w.only_without_a_password()),
            "and nothing standing can be walked by an account that has a password"
        );

        // Nothing was written: the policy still lets them in, and the door
        // still has a password way to choose.
        assert!(f.sign_in("dan", "first-password").await.is_ok());
        let still = f.state.sign_in.password_way(&Reachable::all()).await;
        assert!(
            still.is_some_and(|w| !w.only_without_a_password()),
            "the door still has a way somebody with a password can walk, and \
             that is the property rather than which way it picked: {still:?}"
        );

        // **The remedy the message names, walked.** Forbidding the sequence
        // while leaving the password is fine, because a password way is
        // still standing — so the guard refuses the lockout rather than the
        // act of narrowing.
        f.change(ChangeSignInPolicy {
            forbid: vec![Way::PasswordCode],
            permit: vec![Way::Password],
            ..Default::default()
        })
        .await
        .expect("a password beside it is a deployment somebody can get into");
        assert!(f.sign_in("dan", "first-password").await.is_ok());
    }

    /// **The same lockout with `google` permitted beside it**, which is how
    /// an independent review defeated the first version of the guard.
    ///
    /// The first draft asked *are all the standing ways first-sign-in-only*.
    /// `Way::Google` is not, so adding it to the permitted set made that
    /// answer false, the write was accepted, and the lockout landed anyway —
    /// `google` is modelled and unwired, so it stands without being
    /// finishable and keeps nobody's door open.
    ///
    /// **Two halves, and this holds both.** Deleting `completable` from the
    /// condition makes this green again while the test above stays red;
    /// deleting `!only_without_a_password` does the reverse. Neither half is
    /// decoration, and a single test could not say so.
    ///
    /// The relay is live here on purpose: with no mail, `code+password` is
    /// not completable either, every standing way is blocked, and the
    /// *blocked-step* refusal fires first — which would make this a test of
    /// a different guard.
    #[tokio::test]
    async fn permitting_google_does_not_buy_a_way_past_the_lockout_guard() {
        let (f, _sink, _invited) = setting_up().await;

        let said = refusal(
            f.change(ChangeSignInPolicy {
                permit: vec![Way::Google],
                forbid: vec![Way::Password, Way::PasswordCode],
                ..Default::default()
            })
            .await
            .expect_err("google stands and cannot be finished, so it saves nobody"),
        );
        assert_eq!(said, crate::auth::copy::only_a_first_signin_would_stand());

        // **The premise**, so this is not quietly testing the blocked-step
        // refusal: something standing *is* completable, which is what makes
        // the narrower guard sit this one out.
        let shut = crate::auth::policy::Stored::default().with(&Change {
            permit: vec![Way::Google],
            forbid: vec![Way::Password, Way::PasswordCode],
            ..Default::default()
        });
        let left = crate::auth::policy::standing(None, false, &shut);
        assert_eq!(left, vec![Way::CodeThenPassword, Way::Google]);
        let there = Reachable::all();
        assert!(
            left.iter().any(|w| w.completable(&there)),
            "if nothing here were completable the blocked-step check would \
             fire instead and this would prove nothing"
        );
        assert!(
            !Way::Google.only_without_a_password(),
            "google is the bypass precisely because it is *not* first-sign-in \
             only; what disqualifies it is that nothing can finish it"
        );

        // Nothing was written.
        assert!(f.sign_in("dan", "first-password").await.is_ok());
    }

    /// Permitting only something nothing here can finish is the same locked
    /// door wearing a different hat.
    #[tokio::test]
    async fn a_policy_nothing_here_can_finish_is_refused() {
        let f = fixture().await;
        let said = refusal(
            f.change(ChangeSignInPolicy {
                permit: vec![Way::Google],
                forbid: vec![Way::Password, Way::PasswordCode],
                ..Default::default()
            })
            .await
            .expect_err("there is no Google client in this build"),
        );
        assert!(
            said.contains("google needs a registered Google client"),
            "the refusal has to name the way and the missing thing: {said}"
        );
    }

    /// Permitting a way that needs mail *beside* one that works is allowed,
    /// so turning the sequence on is not a thing you can only do in the right
    /// order.
    #[tokio::test]
    async fn a_way_that_needs_mail_may_be_permitted_before_mail_exists() {
        let f = fixture().await;
        let after = f
            .change(ChangeSignInPolicy {
                permit: vec![Way::PasswordCode],
                ..Default::default()
            })
            .await
            .expect("the password still works, so nobody is shut out");
        assert_eq!(
            after.effective,
            vec![Way::Password, Way::PasswordCode, Way::CodeThenPassword]
        );
        assert_eq!(
            f.modes().await,
            vec!["password"],
            "and the door does not advertise a code it cannot send — neither \
             the one after a password nor the one before one"
        );
        assert_eq!(
            f.bootstrap_modes().await,
            vec!["password"],
            "through the handler too. `ways` is `password, password+code` \
             here, so a `/bootstrap` built on it would offer a code with no \
             relay to send it — which is the defect, and this is where the \
             two functions differ by completability rather than by `proxy`"
        );
    }

    /// The operator's ceiling is enforced at the endpoint, not by whichever
    /// screen happens to be drawing it.
    #[tokio::test]
    async fn permitting_a_way_the_operator_forbids_is_refused() {
        let f = with_policy(crate::auth::Policy::permitting(&[Way::Password])).await;
        let said = refusal(
            f.change(ChangeSignInPolicy {
                permit: vec![Way::Google],
                ..Default::default()
            })
            .await
            .expect_err("the allowlist is a ceiling"),
        );
        assert!(
            said.contains("google is not permitted on this deployment"),
            "{said}"
        );
        assert!(said.contains("It permits password"), "{said}");
        assert!(said.contains(crate::auth::policy::METHODS_ENV), "{said}");
    }

    #[tokio::test]
    async fn one_way_cannot_be_permitted_and_forbidden_at_once() {
        let f = fixture().await;
        let said = refusal(
            f.change(ChangeSignInPolicy {
                permit: vec![Way::Password],
                forbid: vec![Way::Password],
                ..Default::default()
            })
            .await
            .expect_err("that is two contradictory changes"),
        );
        assert_eq!(said, crate::auth::copy::both_ways(Way::Password));
    }

    #[tokio::test]
    async fn a_google_domain_is_a_domain_and_not_an_address() {
        let f = fixture().await;
        assert_eq!(
            refusal(
                f.change(ChangeSignInPolicy {
                    google_domains: Some(vec!["kevin@acme.test".into()]),
                    ..Default::default()
                })
                .await
                .expect_err("an address is a person, not a company")
            ),
            crate::auth::copy::not_a_domain("kevin@acme.test")
        );

        let after = f
            .change(ChangeSignInPolicy {
                google_domains: Some(vec!["  ACME.test ".into(), "acme.test".into()]),
                ..Default::default()
            })
            .await
            .expect("tidied and de-duplicated");
        assert_eq!(after.google_domains, vec!["acme.test".to_string()]);
    }

    /* ── Where a finished Google sign-in is allowed to land ─────────── */

    /// The app's landing is admitted, and **only as the whole constant**.
    ///
    /// The phone has no address bar, so the one thing that ends its round
    /// trip is a navigation to its own scheme. Admitting that is what makes
    /// mobile Google sign-in possible at all, and the cost is that this
    /// endpoint now has a destination off its own origin — so the shape of
    /// what is admitted is the thing worth holding.
    ///
    /// **The bait is the near miss, not the far one.** `https://evil.test`
    /// is refused by a rule that was already here and proves nothing about
    /// the one just added. What the cases below plant is the value a
    /// `starts_with("firetower://")` check would admit: a scheme the app
    /// claims, pointed at a host and path of the caller's choosing. Writing
    /// the rule that way is the mistake this is written for, and it is the
    /// natural one — it reads as *let the app through*.
    #[test]
    fn the_app_landing_is_admitted_whole_and_nothing_near_it() {
        assert_eq!(safe_back_to(Some(APP_LANDING)), APP_LANDING);
        // Surrounding whitespace is trimmed before the comparison, as it is
        // for a path.
        assert_eq!(
            safe_back_to(Some("  firetower://auth/google/callback ")),
            APP_LANDING
        );

        // Every one of these starts `firetower://`, and not one of them is
        // the constant. A scheme check admits all five.
        for near in [
            "firetower://evil.test/auth/google/callback",
            "firetower://auth/google/callback/../../evil",
            "firetower://auth/google/callback?next=https://evil.test",
            "firetower://auth/google/callbackx",
            "firetower:/auth/google/callback",
        ] {
            assert_eq!(
                safe_back_to(Some(near)),
                "/",
                "{near} is not the app's landing and was admitted anyway"
            );
        }
    }

    /// The standing rule is untouched, which is the half a new branch is
    /// most likely to cost.
    ///
    /// Every one of these was refused before [`APP_LANDING`] existed and has
    /// to go on being refused. `//evil.test` is the one the whole guard was
    /// written for: a browser reads a protocol-relative URL as another
    /// origin, and `starts_with('/')` alone admits it.
    #[test]
    fn nothing_else_may_leave_this_installation() {
        for asked in [
            "//evil.test",
            "/\\evil.test",
            "https://evil.test",
            "http://evil.test/",
            "evil.test",
            "/ok\\../evil",
            "/ok\nLocation: https://evil.test",
            "",
        ] {
            assert_eq!(safe_back_to(Some(asked)), "/", "{asked} was admitted");
        }
        assert_eq!(safe_back_to(None), "/");

        // The control. A `safe_back_to` that answered `/` to everything
        // would satisfy all of the above and strand every deep link.
        assert_eq!(safe_back_to(Some("/workspace/7")), "/workspace/7");
    }

    /// The app's landing is redirected to as itself, carrying the handle.
    ///
    /// **`public_url` is not part of the answer**, which is the assertion
    /// that would catch the obvious half-fix: a `safe_back_to` that admits
    /// the constant while `landing_at` goes on joining it onto the
    /// interface produces
    /// `https://cloud.usefiretower.com/?ftGoogle=…` — a URL the phone's
    /// browser never matches, so the session is never handed back and the
    /// sign-in hangs on Google's page with nothing said.
    #[test]
    fn the_app_lands_on_its_own_scheme_with_the_handle() {
        let landed = landing_at(
            "https://cloud.usefiretower.com",
            APP_LANDING,
            (HANDLE, "a1b2c3"),
        );
        assert_eq!(landed, "firetower://auth/google/callback?ftGoogle=a1b2c3");
        assert!(
            !landed.contains("cloud.usefiretower.com"),
            "the app's landing was hung off the interface: {landed}"
        );

        // And a refusal comes back the same way, so the app is told rather
        // than left on a page it cannot read.
        assert_eq!(
            landing_at(
                "https://cloud.usefiretower.com",
                APP_LANDING,
                (PROBLEM, "domain")
            ),
            "firetower://auth/google/callback?ftGoogleProblem=domain"
        );
    }

    /// And a page still lands on the interface, exactly as it did.
    ///
    /// The control on the case above: both of these were the only behaviour
    /// before this branch existed, and a `landing_at` that answered the app's
    /// URL to everything would take the web sign-in out entirely.
    #[test]
    fn a_page_still_lands_on_this_installations_interface() {
        assert_eq!(
            landing_at("https://cloud.usefiretower.com/", "/", (HANDLE, "a1b2c3")),
            "https://cloud.usefiretower.com/?ftGoogle=a1b2c3"
        );
        assert_eq!(
            landing_at("https://ft.acme.test", "/workspace/7", (PROBLEM, "refused")),
            "https://ft.acme.test/workspace/7?ftGoogleProblem=refused"
        );
    }

    /// What the phone is told to send, and what Google is told, are two
    /// different values — and only the second is registered anywhere.
    ///
    /// **This is the question the owner has to act on**, so it is a test
    /// rather than a sentence in a pull request: if the app's landing ever
    /// became the `redirect_uri`, somebody would have to register a second
    /// client in the Cloud Console and a mobile sign-in would fail with
    /// `redirect_uri_mismatch` until they did. It does not, and that is
    /// what makes the console task nothing.
    #[test]
    fn google_is_never_told_about_the_app() {
        let registered = crate::oauth::google::redirect_uri("https://cloud.usefiretower.com");
        assert_eq!(
            registered,
            "https://cloud.usefiretower.com/api/v1/auth/google/callback"
        );
        assert!(
            !registered.contains("firetower://"),
            "the app's scheme reached the URI Google compares byte for byte"
        );
        // The two are genuinely different strings, which is the whole claim.
        assert_ne!(registered, APP_LANDING);
    }

    /* ── Requiring a proven address ─────────────────────────────────── */

    /// **The decision this ticket turns on.** Switching the requirement on
    /// while a bare password stands would make every existing account fail a
    /// check nobody can discharge, so it is refused here instead — where
    /// somebody is present who can choose otherwise.
    #[tokio::test]
    async fn requiring_a_proven_address_is_refused_while_a_password_stands() {
        let f = fixture().await;
        let said = refusal(
            f.change(ChangeSignInPolicy {
                require_proven_email: Some(true),
                ..Default::default()
            })
            .await
            .expect_err("a password proves an account, not an address"),
        );
        assert_eq!(said, crate::auth::copy::would_not_prove(&[Way::Password]));
        assert!(said.contains("password+code"), "it names what would work");

        assert!(
            !f.state.sign_in.stored().await.require_proven_email,
            "and nothing was written"
        );
    }

    /// And it goes through once every standing way proves one — at which
    /// point it cannot lock anybody out, because the way that gets them in is
    /// the way that proves them.
    #[tokio::test]
    async fn requiring_a_proven_address_lands_once_only_a_proving_way_stands() {
        let sink = Sink::open().await;
        let f = fixture().await;
        f.sends_through(&sink).await;

        // `code+password` is forbidden here with `password`, and not
        // because it would fail the check: it proves an address, so a
        // requirement for proven addresses leaves it standing quite
        // happily. It goes so that the two assertions below are about one
        // way, which is what this test is for.
        let after = f
            .change(ChangeSignInPolicy {
                permit: vec![Way::PasswordCode],
                forbid: vec![Way::Password, Way::CodeThenPassword],
                require_proven_email: Some(true),
                ..Default::default()
            })
            .await
            .expect("every standing way proves an address");

        assert!(after.require_proven_email);
        assert_eq!(after.effective, vec![Way::PasswordCode]);
        assert_eq!(f.modes().await, vec!["password+code"]);

        // **Nobody's address is proven at this moment, and that is fine.**
        // The requirement discharges itself on the next sign-in, which is
        // what makes it safe to turn on.
        assert!(
            !f.user(&f.admin.user.as_ref().unwrap().id)
                .await
                .email_proven
        );
    }

    /// The one way a proving policy can still shut somebody out, refused for
    /// the person who could not undo it.
    #[tokio::test]
    async fn an_administrator_with_no_address_cannot_make_a_code_the_only_way_in() {
        let sink = Sink::open().await;
        let f = fixture().await;
        f.sends_through(&sink).await;

        // An administrator as a fresh self-hosted install makes one: out of a
        // file, never asked for an address.
        let mut bare = f.admin.clone();
        let mut user = bare.user.clone().unwrap();
        user.email = None;
        bare.user = Some(user);

        let said = refusal(
            change_sign_in_policy(
                Acting(f.state.clone()),
                Extension(bare),
                Json(ChangeSignInPolicy {
                    permit: vec![Way::PasswordCode],
                    forbid: vec![Way::Password],
                    ..Default::default()
                }),
            )
            .await
            .expect_err("a code would have nowhere to go"),
        );
        assert_eq!(said, crate::auth::copy::NO_ADDRESS_OF_YOUR_OWN);
    }

    /* ── The code itself ─────────────────────────────────────────────── */

    /// A fixture whose only standing way is `password+code`, over a live
    /// relay.
    async fn needing_a_code() -> (Fixture, Sink) {
        let sink = Sink::open().await;
        let f = fixture().await;
        f.sends_through(&sink).await;
        // `code+password` is forbidden here as well as `password`, and that
        // is what keeps the control below a single value. It is on by
        // default and completable over a live relay, so leaving it standing
        // would put a second entry in `modes` that has nothing to do with
        // what these tests are about — and every one of them would then be
        // asserting about a list it did not mean to describe.
        f.change(ChangeSignInPolicy {
            permit: vec![Way::PasswordCode],
            forbid: vec![Way::Password, Way::CodeThenPassword],
            ..Default::default()
        })
        .await
        .expect("a deployment that sends a code");
        assert_eq!(
            f.modes().await,
            vec!["password+code"],
            "the fixture has to actually be a code deployment or nothing below \
             is testing one"
        );
        (f, sink)
    }

    /* ── The first sign-in of an account that has never had a password ─ */

    /// A deployment that offers `code+password` over a live relay, with one
    /// invited account waiting on it.
    ///
    /// The administrator and the member from `fixture` are both here too,
    /// with passwords, which is what makes the door-shut assertions below
    /// about a real account rather than about an empty database.
    async fn setting_up() -> (Fixture, Sink, String) {
        let sink = Sink::open().await;
        let (f, invited) = setting_up_through(&sink).await;
        (f, sink, invited)
    }

    /// [`setting_up`], over a relay the caller chose.
    ///
    /// Split out for the one case that needs a **slow** one — see
    /// `a_first_sign_in_does_not_wait_for_the_relay`. Everything else takes
    /// the sink that answers at once.
    async fn setting_up_through(sink: &Sink) -> (Fixture, String) {
        let f = fixture().await;
        f.sends_through(sink).await;

        let org = f.state.accounts.org().await.expect("the organisation");
        let invited = f
            .state
            .accounts
            .create_invited_user(&org, "sam@westlabs.com", "member")
            .await
            .expect("somebody invited");

        assert!(
            f.modes().await.contains(&"code+password"),
            "the fixture has to actually offer the way or nothing below is \
             testing one"
        );
        (f, invited.id)
    }

    /// **The whole way in, end to end, on the bytes that reached a mail
    /// server** — and the address comes out proven on the far side.
    ///
    /// The four things this is for, in order: a code reaches the invited
    /// address, answering it earns a handle rather than a session, the
    /// password the person types is the one that works, and
    /// `users.email_proven_at` is set when they are done.
    #[tokio::test]
    async fn an_invited_account_sets_its_own_password_with_a_code() {
        let (f, sink, who) = setting_up().await;
        let who = ft_core::UserId::from_stored(who);

        let asked = f
            .ask_to_set_up("sam@westlabs.com")
            .await
            .expect("asking is never refused");
        assert_eq!(
            asked.expires_in_seconds, 600,
            "the code's life is `challenge.rs`'s, not a number this path chose"
        );

        let delivered = sink.only_settled().await;
        assert_eq!(delivered.rcpt_to, vec!["sam@westlabs.com".to_string()]);
        let code = first_code_in(&delivered);
        assert!(
            delivered.carries("works once"),
            "and says what it is worth: {}",
            delivered.data
        );
        assert!(
            !delivered.carries("somebody else has your password"),
            "that line is the sign-in code's and is false here: this account \
             has never had a password. {}",
            delivered.data
        );

        // **Answering earns a handle, not a session.** Half of this way is
        // not a way in.
        let accepted = f
            .confirm("sam@westlabs.com", &code)
            .await
            .expect("the code out of the message");
        assert_eq!(accepted.expires_in_seconds, 600);
        assert!(
            !f.user(&who).await.email_proven,
            "nothing is proven until the way is finished, because the \
             password and the proof are one transaction"
        );

        let inside = f
            .choose(&accepted.setup, "a-password-of-his-own")
            .await
            .expect("the first password this account has had");
        // **The address itself**, which is what `username_for` makes of an
        // invited account where it fits — so nobody has to be told a
        // username they never chose.
        assert_eq!(inside.user.username, "sam@westlabs.com");
        assert!(!inside.token.is_empty());
        assert!(
            !inside.user.must_change_password,
            "he chose it, so there is nothing to replace"
        );

        let after = f.user(&who).await;
        assert!(
            after.email_proven,
            "proving the address is the point of the way"
        );

        // And the password is his: it signs him in through the ordinary door.
        assert!(f
            .sign_in("sam@westlabs.com", "a-password-of-his-own")
            .await
            .is_ok());

        // The door has shut behind him, so the way cannot be walked again.
        assert!(f
            .state
            .accounts
            .account_without_a_password_at("sam@westlabs.com")
            .await
            .unwrap()
            .is_none());
    }

    /// **No oracle: the three answers an unauthenticated caller could use to
    /// tell addresses apart are one answer.**
    ///
    /// An address with an invited account, an address with an ordinary
    /// account that has a password, and an address this Firetower has never
    /// heard of. A caller who can tell any two of them apart can read off
    /// which addresses have been invited here, and which exist at all.
    ///
    /// **Three halves, because each is a separate way to leak it**: the
    /// **body** of the first step, the **refusal** of the second, and how
    /// long the first one took.
    ///
    /// The third is the one that was missing, and it is the one the work
    /// makes hardest: this endpoint's paths do wildly different amounts of
    /// it. [`SAME_ANSWER_FOR`] is half the answer and
    /// [`post_a_first_signin_code`] is the other — a floor cannot hide a
    /// live SMTP round trip, so the send moved off the clock rather than the
    /// floor moving over it. `a_first_sign_in_does_not_wait_for_the_relay`
    /// is where that half is held; this one holds the floor.
    #[tokio::test]
    async fn the_first_step_says_the_same_thing_about_every_address() {
        let (f, sink, _) = setting_up().await;

        let cases = [
            (
                "sam@westlabs.com",
                "an account that has never had a password",
            ),
            // `dan` is the administrator in this fixture, with a password.
            ("dan@westlabs.com", "an account that has a password"),
            ("nobody@westlabs.com", "an address with no account"),
        ];

        let mut answers = Vec::new();
        for (address, what) in cases {
            let began = std::time::Instant::now();
            let said = f.ask_to_set_up(address).await.expect("200");
            let took = began.elapsed();
            assert!(
                took >= SAME_ANSWER_FOR,
                "{what} was answered in {took:?}, inside the envelope of \
                 {SAME_ANSWER_FOR:?} — a caller with a stopwatch can tell it \
                 from the others"
            );
            answers.push((what, said.expires_in_seconds));
        }

        let (first_what, first_said) = &answers[0];
        for (what, said) in &answers[1..] {
            assert_eq!(said, first_said, "{what} differs from {first_what}");
        }

        // The control on all three: exactly one message went, and it went to
        // the one address that has an account waiting. An endpoint that
        // answered the same and *sent* the same would be a different defect.
        //
        // **Waited for, then counted.** The send is posted rather than
        // awaited, so it lands after the call that caused it has returned —
        // and an empty list would satisfy a count read straight away for
        // precisely the wrong reason. Nothing else can still be in flight:
        // the other two addresses returned without reaching
        // `post_a_first_signin_code` at all, and both of those calls have
        // already been awaited.
        let sent = sink.settled(1).await;
        assert_eq!(
            sent.iter()
                .flat_map(|d| d.rcpt_to.clone())
                .collect::<Vec<_>>(),
            vec!["sam@westlabs.com".to_string()],
        );

        // And the second step: a code is refused with one sentence whatever
        // was behind the address.
        let code = first_code_in(&sent[0]);
        for (address, what) in [
            ("dan@westlabs.com", "an account that has a password"),
            ("nobody@westlabs.com", "an address with no account"),
        ] {
            assert_eq!(
                refusal(f.confirm(address, &code).await.expect_err(what)),
                copy::NOT_THE_FIRST_CODE,
                "{what} must be refused exactly as a wrong code is"
            );
        }
        // Including a genuinely wrong code against the address that *does*
        // have one, which is the fourth corner of the same square.
        assert_eq!(
            refusal(
                f.confirm("sam@westlabs.com", "00000000")
                    .await
                    .expect_err("wrong")
            ),
            copy::NOT_THE_FIRST_CODE
        );
    }

    /// **A read that fails is answered exactly as a read that found
    /// nothing** — and a caller gets to choose which addresses fail.
    ///
    /// `account_without_a_password_at` is the one statement on this path
    /// whose outcome depends on the address, and it carried a `?`. A `?`
    /// leaves through `IntoResponse`, so a failure is a **different status**,
    /// and it leaves above `same_answer_after`, so it is also a **fast** one
    /// — both channels this endpoint exists to close, at once.
    ///
    /// **Reachable, which is why this is a test and not a comment.** An
    /// earlier pass called the same shape "a database that is down, not a
    /// property of the address". It is a property of the address:
    /// `check_address` is shaped rather than strict and passes a local part
    /// holding a NUL, and PostgreSQL refuses a NUL in a text parameter. So
    /// the caller, not the operator, decides which addresses make that read
    /// fail.
    ///
    /// The control is the first half of the assertion: the probe address
    /// really does fail the read. Without it a build that quietly accepted
    /// NUL would pass this while saying nothing about the `?` at all.
    #[tokio::test]
    async fn a_first_sign_in_answers_the_same_way_when_the_read_itself_fails() {
        let (f, _sink, _) = setting_up().await;

        // A NUL in the local part. `check_address` asks for a non-empty
        // local part, an `@`, and a dot after it — all true here.
        let refused = "a\u{0}b@westlabs.com";
        assert!(
            crate::accounts::check_address(refused).is_ok(),
            "the address is refused before the read, so this case is about \
             nothing"
        );
        assert!(
            f.state
                .accounts
                .account_without_a_password_at(refused)
                .await
                .is_err(),
            "the read answered, so there is no failure here to be answered \
             uniformly and this case is vacuous"
        );

        let answer = |email: &str| {
            let state = f.state.clone();
            let email = email.to_string();
            async move {
                use axum::response::IntoResponse as _;
                let began = std::time::Instant::now();
                let answered =
                    first_signin(State(state), somewhere_new(), Json(FirstSignIn { email })).await;
                let took = began.elapsed();
                let response = match answered {
                    Ok(it) => it.into_response(),
                    Err(e) => e.into_response(),
                };
                let status = response.status();
                let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
                    .await
                    .expect("a body small enough to read");
                (status, body.to_vec(), took)
            }
        };

        let (failed, failed_body, failed_took) = answer(refused).await;
        let (ordinary, ordinary_body, _) = answer("nobody@westlabs.com").await;

        assert_eq!(
            (failed, &failed_body),
            (ordinary, &ordinary_body),
            "an address the read fails on is told apart from one with no \
             account, which is the oracle this endpoint exists to close"
        );
        assert!(
            failed_took >= SAME_ANSWER_FOR,
            "it was answered in {failed_took:?}, inside the envelope of \
             {SAME_ANSWER_FOR:?} — a caller with a stopwatch has it back"
        );
    }

    /// **The answer does not wait for the relay**, which is the half of
    /// answering identically that a floor cannot buy.
    ///
    /// [`SAME_ANSWER_FOR`] hides a difference only while the difference fits
    /// underneath it, and this endpoint's paths did not fit: an address with
    /// an account waiting paid for a vault decrypt, a second read, and a
    /// **live SMTP round trip to somebody else's machine**, which is bounded
    /// by nothing this product controls. The floor could not be raised over
    /// that without being seconds long, so the work moved instead —
    /// [`post_a_first_signin_code`].
    ///
    /// The relay here holds its greeting for two seconds, which is an
    /// ordinary bad day for a mail server and eight times the envelope.
    ///
    /// **Both halves, because either one alone is green for the wrong
    /// reason.** An endpoint that answered quickly by never sending would
    /// pass the first; one that sent and waited would pass the second.
    /// Together they say the message is genuinely on its way *and* that
    /// nobody was held while it went.
    ///
    /// The assertion is the **gap** rather than either figure, because the
    /// gap is what a caller can actually measure: two addresses, one
    /// stopwatch, and the difference between them is the whole oracle.
    #[tokio::test]
    async fn a_first_sign_in_does_not_wait_for_the_relay() {
        const SLOW: std::time::Duration = std::time::Duration::from_secs(2);

        let sink = Sink::slow(SLOW).await;
        let (f, _) = setting_up_through(&sink).await;

        let began = std::time::Instant::now();
        f.ask_to_set_up("sam@westlabs.com")
            .await
            .expect("an account waiting");
        let waiting = began.elapsed();

        let began = std::time::Instant::now();
        f.ask_to_set_up("nobody@westlabs.com")
            .await
            .expect("no account at all");
        let stranger = began.elapsed();

        let gap = waiting.saturating_sub(stranger);
        assert!(
            gap < SLOW / 2,
            "the address with an account waiting was answered {gap:?} later \
             than the one with none, against a relay that takes {SLOW:?} — \
             the send is on the request's clock, so a caller with a \
             stopwatch can read which addresses have accounts here"
        );

        // And it is not the other, worse way of closing the gap: neither
        // answer may have grown to the relay's size.
        assert!(
            waiting < SLOW && stranger < SLOW,
            "answered in {waiting:?} and {stranger:?} against a {SLOW:?} \
             relay — the gap closed by making every answer as slow as the \
             send, which is an outage rather than a mitigation"
        );

        // **The other half.** Answering quickly is worth nothing if it was
        // bought by not sending, so the message has to turn up — late, which
        // is what posting it promises, and to the one address that has an
        // account.
        let delivered = sink.only_settled().await;
        assert_eq!(delivered.rcpt_to, vec!["sam@westlabs.com".to_string()]);
        assert!(
            !first_code_in(&delivered).is_empty(),
            "a message reached the relay with no code in it"
        );
    }

    /// The third class of address, which is the one nothing else times.
    ///
    /// An account that has already had its window's worth of codes is a
    /// **fourth** answer in the body's terms and a third in the clock's: it
    /// does the `SELECT`, finds the account, and then stops at an in-memory
    /// map without ever reaching a relay. Left outside the envelope that is
    /// a short answer that means *this address has an account and has been
    /// asked about before*, which is more than the other two leak together.
    #[tokio::test]
    async fn a_first_sign_in_over_its_allowance_costs_what_the_others_cost() {
        let (f, sink, _) = setting_up().await;

        // `challenge::ISSUED`, which is five and is private to that module.
        for _ in 0..5 {
            f.ask_to_set_up("sam@westlabs.com")
                .await
                .expect("inside the window");
        }
        let spent = sink.settled(5).await.len();

        let began = std::time::Instant::now();
        let over = f
            .ask_to_set_up("sam@westlabs.com")
            .await
            .expect("200, and that is the point");
        let took = began.elapsed();

        assert!(
            took >= SAME_ANSWER_FOR,
            "an address over its allowance was answered in {took:?}, inside \
             the envelope of {SAME_ANSWER_FOR:?}"
        );
        assert_eq!(
            over.expires_in_seconds,
            challenge::good_for().as_secs(),
            "and it said something different in the body too"
        );

        // **The control, and the case is worth nothing without it**: the
        // sixth request has to have been genuinely refused a code rather
        // than quietly sending a seventh. The `{SAME_ANSWER_FOR:?}` that
        // request spent in its own envelope is already longer than this
        // in-process relay takes to record a message, so anything it posted
        // has landed by now.
        assert_eq!(
            sink.delivered().len(),
            spent,
            "the request over the allowance sent a code anyway, so this case \
             is not the case it claims to be"
        );
    }

    /// **The guessing limits are `challenge.rs`'s**, and this is the one
    /// that would be easy to leave off a second door.
    ///
    /// Five wrong codes end the attempt. The sentence does not change on the
    /// fifth — see above — so what says the attempt is over is that the
    /// **right** code then stops working, which is the observable fact.
    #[tokio::test]
    async fn a_first_sign_in_code_gets_five_guesses_and_no_more() {
        let (f, sink, _) = setting_up().await;
        f.ask_to_set_up("sam@westlabs.com").await.expect("a code");
        let code = first_code_in(&sink.only_settled().await);
        let wrong = if code == "00000000" {
            "11111111"
        } else {
            "00000000"
        };

        for n in 1..=5 {
            assert_eq!(
                refusal(
                    f.confirm("sam@westlabs.com", wrong)
                        .await
                        .expect_err("wrong")
                ),
                copy::NOT_THE_FIRST_CODE,
                "guess {n}"
            );
        }
        assert!(
            f.confirm("sam@westlabs.com", &code).await.is_err(),
            "the real code stops working too: the attempt is over, not the guess"
        );
    }

    /// Asking again replaces the code and does not buy more guesses.
    ///
    /// The fourth of `challenge.rs`'s four limits, which is the one a second
    /// door is most likely to lose: the counter is the account's, so a fresh
    /// code inherits what is left of it.
    #[tokio::test]
    async fn asking_for_another_first_code_does_not_buy_more_guesses() {
        let (f, sink, _) = setting_up().await;
        f.ask_to_set_up("sam@westlabs.com").await.expect("a code");
        let first = first_code_in(&sink.settled(1).await[0]);

        for _ in 1..5 {
            let _ = f.confirm("sam@westlabs.com", "00000000").await;
        }

        f.ask_to_set_up("sam@westlabs.com")
            .await
            .expect("another code");
        let second = first_code_in(&sink.settled(2).await[1]);
        assert_ne!(first, second, "a new code, not the same one again");

        let _ = f.confirm("sam@westlabs.com", "11111111").await;
        assert!(
            f.confirm("sam@westlabs.com", &second).await.is_err(),
            "the fifth wrong guess spent the attempt, across both codes"
        );
    }

    /// The handle is spent once, and a password that is too short does not
    /// spend it.
    #[tokio::test]
    async fn a_setup_handle_is_worth_one_password() {
        let (f, sink, _) = setting_up().await;
        f.ask_to_set_up("sam@westlabs.com").await.expect("a code");
        let accepted = f
            .confirm(
                "sam@westlabs.com",
                &first_code_in(&sink.only_settled().await),
            )
            .await
            .expect("the code");

        // Too short: refused before the handle is touched, because the
        // remedy is to type a longer one rather than to start again.
        assert!(f.choose(&accepted.setup, "x").await.is_err());

        f.choose(&accepted.setup, "a-password-of-his-own")
            .await
            .expect("still good");
        assert_eq!(
            refusal(
                f.choose(&accepted.setup, "another-go")
                    .await
                    .expect_err("spent")
            ),
            copy::FIRST_SIGNIN_OVER
        );
    }

    /// **A deployment that does not offer the way refuses all three steps.**
    ///
    /// Asked at every step rather than only at the first, because the three
    /// are minutes apart and an administrator forbidding the way should stop
    /// a walk in progress rather than be overtaken by it.
    #[tokio::test]
    async fn a_deployment_that_does_not_offer_a_first_sign_in_says_so() {
        let (f, sink, _) = setting_up().await;
        f.ask_to_set_up("sam@westlabs.com").await.expect("a code");
        let accepted = f
            .confirm(
                "sam@westlabs.com",
                &first_code_in(&sink.only_settled().await),
            )
            .await
            .expect("the code");

        // The administrator forbids it while he is choosing a password.
        f.change(ChangeSignInPolicy {
            forbid: vec![Way::CodeThenPassword],
            ..Default::default()
        })
        .await
        .expect("an administrator may turn it off");

        for said in [
            refusal(f.ask_to_set_up("sam@westlabs.com").await.expect_err("off")),
            refusal(
                f.confirm("sam@westlabs.com", "12345678")
                    .await
                    .expect_err("off"),
            ),
            refusal(
                f.choose(&accepted.setup, "a-password")
                    .await
                    .expect_err("off"),
            ),
        ] {
            assert_eq!(said, copy::NO_FIRST_SIGNIN_HERE);
        }

        // And nothing was written on the way past.
        assert!(f
            .state
            .accounts
            .account_without_a_password_at("sam@westlabs.com")
            .await
            .unwrap()
            .is_some());
    }

    /// A correct password is not a session here, and the refusal says what
    /// the deployment wants.
    #[tokio::test]
    async fn a_password_alone_is_not_a_session_where_a_code_is_asked_for() {
        let (f, _sink) = needing_a_code().await;
        assert_eq!(
            refusal(
                f.sign_in("dan", "first-password")
                    .await
                    .expect_err("right, and not enough")
            ),
            crate::auth::copy::NEEDS_A_CODE
        );
    }

    /// **The whole way in, end to end, asserted on the bytes that reached a
    /// mail server** — and the address comes out proven on the far side.
    #[tokio::test]
    async fn the_code_that_arrives_opens_a_session_and_proves_the_address() {
        let (f, sink) = needing_a_code().await;

        let sent = f
            .ask_for_a_code("dan", "first-password")
            .await
            .expect("a correct password gets a code");
        assert_eq!(sent.sent_to, "d•••@westlabs.com");
        assert_eq!(sent.expires_in_seconds, 600);

        let delivered = sink.only();
        assert_eq!(delivered.rcpt_to, vec!["dan@westlabs.com".to_string()]);
        let code = code_in(&delivered);
        assert!(
            delivered.carries("works once"),
            "and says what it is worth: {}",
            delivered.data
        );

        // **The line somebody's pointer selects**, found by its digits rather
        // than by its text, so that what it holds is how the message writes
        // the code and not that the message contains a string this test
        // already built.
        let copied = delivered
            .body()
            .lines()
            .find(|l| l.chars().filter(|c| c.is_ascii_digit()).collect::<String>() == code)
            .expect("the message puts the code on a line of its own")
            .to_string();
        assert_eq!(
            copied.trim(),
            code,
            "the message writes the code whole. It used to group it — `1234 \
             5678` — and a pasted code was then refused as wrong, which is \
             the defect this is written against"
        );

        // A session, and the proof, in the one request — answered with what
        // was copied out of the message rather than with the digits this test
        // fished out of the subject. That is the path a person takes.
        let in_now = f.answer(&sent.challenge, &copied).await.expect("the code");
        assert!(!in_now.token.is_empty());
        assert_eq!(in_now.user.username, "dan");
        assert!(
            in_now.user.email_proven,
            "returning a code from that mailbox is the demonstration, and the \
             response has to carry what was just written"
        );
        assert!(
            f.user(&in_now.user.id).await.email_proven,
            "and so does the row"
        );
    }

    /// Four refusals, four different things to do about them.
    #[tokio::test]
    async fn a_wrong_code_is_refused_and_so_is_a_used_one() {
        let (f, sink) = needing_a_code().await;
        let sent = f.ask_for_a_code("dan", "first-password").await.unwrap();
        let code = code_in(&sink.only());

        let wrong = if code.starts_with('0') {
            "19999999"
        } else {
            "09999999"
        };
        assert_eq!(
            refusal(f.answer(&sent.challenge, wrong).await.expect_err("wrong")),
            crate::auth::copy::WRONG_CODE
        );

        f.answer(&sent.challenge, &code)
            .await
            .expect("the right one");
        assert_eq!(
            refusal(
                f.answer(&sent.challenge, &code)
                    .await
                    .expect_err("a code that has been used is worth nothing")
            ),
            crate::auth::copy::CHALLENGE_UNKNOWN
        );
    }

    /// **The carry-over this whole column exists to prevent.** Proving one
    /// address and then changing to another must not carry the proof across.
    #[tokio::test]
    async fn changing_the_address_takes_the_proof_with_it() {
        let (f, sink) = needing_a_code().await;
        let sent = f.ask_for_a_code("dan", "first-password").await.unwrap();
        let in_now = f
            .answer(&sent.challenge, &code_in(&sink.only()))
            .await
            .unwrap();
        assert!(in_now.user.email_proven);

        let moved = f
            .state
            .accounts
            .set_email(&f.org, &in_now.user.id, "dan@elsewhere.test")
            .await
            .expect("changing your own address");
        assert!(
            !moved.email_proven,
            "the proof was about the old address and nobody has checked this one"
        );
        assert!(!f.user(&in_now.user.id).await.email_proven);
    }

    /// The same race, won the other way: the address moves while the code is
    /// in flight. The session still opens — they read the code — and the new
    /// address is unproven, which it is.
    #[tokio::test]
    async fn a_code_for_an_address_that_has_since_moved_proves_nothing() {
        let (f, sink) = needing_a_code().await;
        let sent = f.ask_for_a_code("dan", "first-password").await.unwrap();
        let code = code_in(&sink.only());

        let who = f.admin.user.as_ref().unwrap().id.clone();
        f.state
            .accounts
            .set_email(&f.org, &who, "dan@elsewhere.test")
            .await
            .expect("an administrator changing it under them");

        let in_now = f
            .answer(&sent.challenge, &code)
            .await
            .expect("they still read the code, so they are still signed in");
        assert!(
            !in_now.user.email_proven,
            "a proof of the old address must not be filed against the new one"
        );
    }

    /// Offboarding that completes while a code is in flight is not undone by
    /// the code.
    #[tokio::test]
    async fn an_account_switched_off_while_a_code_was_in_flight_is_not_let_in() {
        let (f, sink) = needing_a_code().await;
        // The member rather than the administrator, because the last
        // administrator cannot be switched off — which is its own refusal and
        // not the one under test here.
        let sent = f
            .ask_for_a_code("ana", &f.member_password)
            .await
            .expect("a correct password, temporary or not");
        let code = code_in(&sink.only());

        let who = f.member.user.as_ref().unwrap().id.clone();
        f.state
            .accounts
            .set_disabled(&f.org, &who, true)
            .await
            .expect("switching somebody off");

        assert_eq!(
            refusal(
                f.answer(&sent.challenge, &code)
                    .await
                    .expect_err("offboarding completed while the code was in flight")
            ),
            crate::auth::copy::CHALLENGE_UNKNOWN
        );
    }

    /// **A hosted container must not shut out the only account that could fix
    /// it.** The first administrator comes out of a file with no address, so a
    /// deployment started with `FIRETOWER_AUTH_METHODS=password+code` has
    /// nowhere to send their code. The password gets them in and the log says
    /// why.
    ///
    /// Not an escape hatch: `set_email` refuses an empty value, so an account
    /// cannot be *moved* into this state — only never have left it. This test
    /// has to write the null directly for that very reason, which is why it
    /// reaches past the product to do it.
    #[tokio::test]
    async fn an_account_with_no_address_still_gets_in_and_is_told_why() {
        let (f, sink) = needing_a_code().await;
        let who = f.admin.user.as_ref().unwrap().id.clone();
        sqlx::query("UPDATE users SET email = NULL WHERE id = $1")
            .bind(who.as_str())
            .execute(f.state.db.pool().unguarded().raw())
            .await
            .expect("an account as a fresh self-hosted install makes one");

        // The control: this is still a deployment that asks for a code, so
        // the fallback below is the account's state and not the relay's.
        assert_eq!(f.modes().await, vec!["password+code"]);

        // **And the pane can see it.** The number is the only thing in the
        // product that says this exception is in use on this deployment, so
        // it is asserted where the state it reports actually exists rather
        // than only where it is zero.
        let said = sign_in_policy(Acting(f.state.clone()), Extension(f.admin.clone()))
            .await
            .expect("an administrator may read it")
            .0;
        assert_eq!(said.accounts_without_an_address, Some(1));

        // Asking for a code says what is missing, and says the password works.
        assert_eq!(
            refusal(
                f.ask_for_a_code("dan", "first-password")
                    .await
                    .expect_err("there is nowhere to send it")
            ),
            crate::auth::copy::NO_ADDRESS_TO_SEND_TO
        );
        assert!(sink.delivered().is_empty(), "and nothing was sent");

        // And the password does.
        let in_now = f
            .sign_in("dan", "first-password")
            .await
            .expect("the one account that could add an address has to be able to get in");
        assert!(!in_now.token.is_empty());
        assert!(!in_now.user.email_proven);

        // The control on the other side: an account that *does* have an
        // address is still held to the sequence, so the fallback is about the
        // missing address and not about the policy having stopped applying.
        assert_eq!(
            refusal(
                f.sign_in("ana", &f.member_password)
                    .await
                    .expect_err("they have an address, so they get a code")
            ),
            crate::auth::copy::NEEDS_A_CODE
        );
    }

    /// The two endpoints answer a wrong password identically, so neither can
    /// be used to learn which usernames exist.
    #[tokio::test]
    async fn both_doors_answer_a_wrong_password_the_same_way() {
        let (f, _sink) = needing_a_code().await;
        let from_login = refusal(f.sign_in("nobody", "wrong").await.expect_err("no"));
        let from_code = refusal(f.ask_for_a_code("nobody", "wrong").await.expect_err("no"));
        assert_eq!(from_login, from_code);
        assert_eq!(from_login, "that username and password don't match");
    }

    /// Asking for a code on a deployment that does not send them says so
    /// rather than sending one.
    #[tokio::test]
    async fn a_code_asked_for_where_there_is_none_is_refused() {
        let sink = Sink::open().await;
        let f = fixture().await;
        f.sends_through(&sink).await;

        assert_eq!(
            refusal(
                f.ask_for_a_code("dan", "first-password")
                    .await
                    .expect_err("this deployment signs in with a password")
            ),
            crate::auth::copy::NO_CODE_NEEDED
        );
        assert!(sink.delivered().is_empty(), "and nothing was sent");
    }

    /// **The failure the mail layer argued about, applied to the door.** A
    /// relay that stops being proved must not take every account with it.
    #[tokio::test]
    async fn a_relay_that_stops_working_falls_back_rather_than_locking_everybody_out() {
        let (f, sink) = needing_a_code().await;

        // The relay goes away, the way an operator rotating credentials makes
        // it: the settings change, so the proof is cleared.
        drop(sink);
        crate::mail::write(
            f.state.db.pool(),
            &f.state.vault,
            &crate::mail::Written {
                host: Some("127.0.0.1".into()),
                port: Some(1),
                security: Some(crate::mail::Security::None),
                username: None,
                from: Some("Westlabs Firetower <no-reply@westlabs.com>".into()),
                public_url: Some("https://ft-e1.tail9c2b.ts.net".into()),
            },
            None,
            "dan",
        )
        .await
        .expect("an operator editing the relay");

        // The control: `password+code` is still what the policy says.
        assert_eq!(f.state.sign_in.ways().await, vec![Way::PasswordCode]);
        assert!(
            !Reachable::of(&f.state).await.mail,
            "and mail is genuinely unavailable, or this proves nothing"
        );

        assert_eq!(
            f.modes().await,
            vec!["password"],
            "the door offers what the operator permits and this deployment can \
             finish"
        );
        f.sign_in("dan", "first-password")
            .await
            .expect("a password gets in rather than nobody getting in at all");
    }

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

    /* ── Signing up ─────────────────────────────────────────────────── */

    /// A deployment that sells organisations, with a relay that works.
    ///
    /// `setting_up`'s shape, with two differences that matter: the billing
    /// URL is set, which is the whole of what turns signup on, and `sam` is
    /// **not** invited — a signup has no invitation, and a fixture that
    /// planted one would let a handler that reached `invitations` stay green.
    async fn selling() -> (Fixture, Sink) {
        let sink = Sink::open().await;
        let mut f = fixture().await;
        f.sends_through(&sink).await;
        f.state.billing = crate::billing::Billing::at("https://firetower.com/new-organisation");

        // The controls on everything below. Without the first, every case
        // here is a test of `NO_SIGNUP_HERE`; without the second, the three
        // steps after signup cannot be walked and the end-to-end case is
        // asserting about a refusal.
        assert!(
            f.state.billing.is_on(),
            "the fixture does not sell organisations, so nothing below reaches \
             a signup at all"
        );
        assert!(
            f.modes().await.contains(&"code+password"),
            "the fixture does not offer the way a signed-up account walks"
        );
        (f, sink)
    }

    /// A network address nothing else in this process is signing up from.
    ///
    /// **`auth::signups` keeps one map for the whole program**, the way
    /// `challenge` and the password lockout do, so an address reused between
    /// two cases is one case spending another's allowance — and which one
    /// loses would depend on the order the runner picked. The discipline
    /// those two keep with user ids and usernames is kept here with
    /// addresses: every caller is minted, and the documentation range is
    /// used so nothing can be mistaken for a real one.
    fn somewhere_new() -> crate::auth::Caller {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        crate::auth::Caller(std::net::IpAddr::from(std::net::Ipv6Addr::new(
            0x2001,
            0xdb8,
            0xa11,
            0,
            0,
            0,
            (n >> 16) as u16,
            n as u16,
        )))
    }

    /// What a caller actually receives: the status, the bytes, and how long
    /// it took.
    ///
    /// **Through `IntoResponse` rather than over the `Result`**, which is the
    /// difference between comparing what two callers see and comparing two
    /// values this test happened to pick. A handler that answered 202 on one
    /// arm and 200 on another, or that grew a body on one of them, is
    /// invisible to `assert_eq!(a.is_ok(), b.is_ok())`.
    ///
    /// **From a fresh address every call**, which is [`somewhere_new`]'s
    /// reason and is what keeps the budget out of every case that is not
    /// about the budget. The ones that are about it use [`signed_up_from`]
    /// and hold one address across their requests, because that is the whole
    /// of what they are asserting.
    async fn signed_up(
        f: &Fixture,
        email: &str,
    ) -> (axum::http::StatusCode, Vec<u8>, std::time::Duration) {
        signed_up_from(f, somewhere_new(), email).await
    }

    /// [`signed_up`], from a stated address.
    async fn signed_up_from(
        f: &Fixture,
        from: crate::auth::Caller,
        email: &str,
    ) -> (axum::http::StatusCode, Vec<u8>, std::time::Duration) {
        use axum::response::IntoResponse as _;

        let began = std::time::Instant::now();
        let answered = signup(
            State(f.state.clone()),
            from,
            Json(SignUp {
                email: email.into(),
            }),
        )
        .await;
        let took = began.elapsed();

        let response = match answered {
            Ok(status) => status.into_response(),
            Err(e) => e.into_response(),
        };
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .expect("a body small enough to read");
        (status, body.to_vec(), took)
    }

    /// **The assertion this endpoint exists to satisfy.**
    ///
    /// `POST /auth/signup` is unauthenticated and on the open internet. If a
    /// caller can tell an address with no account from one with an account
    /// from one with a password, the endpoint is a way to read off which
    /// addresses have accounts here, one guess at a time.
    ///
    /// **All three dimensions, because each is a separate way to leak it**:
    /// the status, the body bytes, and the elapsed time. The third is the one
    /// that is easy to leave off — the first case writes a row and the other
    /// two collide on a unique index and stop, so without
    /// [`SAME_ANSWER_FOR`] the work itself is the oracle.
    #[tokio::test]
    async fn signup_answers_the_same_way_whatever_it_finds() {
        let (f, _sink) = selling().await;

        // Somebody invited, who has an account and has never had a password.
        let org = f.state.accounts.org().await.expect("the organisation");
        f.state
            .accounts
            .create_invited_user(&org, "sam@westlabs.com", "member")
            .await
            .expect("somebody invited");

        let cases = [
            ("nobody@westlabs.com", "an address with no account"),
            (
                "sam@westlabs.com",
                "an account that has never had a password",
            ),
            // `dan` is this fixture's administrator, with a password.
            ("dan@westlabs.com", "an account that has a password"),
        ];

        let mut answers = Vec::new();
        for (address, what) in cases {
            let (status, body, took) = signed_up(&f, address).await;
            assert_eq!(
                status,
                axum::http::StatusCode::ACCEPTED,
                "{what} was not accepted"
            );
            assert!(
                took >= SAME_ANSWER_FOR,
                "{what} was answered in {took:?}, inside the envelope of \
                 {SAME_ANSWER_FOR:?} — a caller with a stopwatch can tell it \
                 from the others"
            );
            answers.push((what, status, body));
        }

        let (first_what, first_status, first_body) = &answers[0];
        for (what, status, body) in &answers[1..] {
            assert_eq!(status, first_status, "{what} differs from {first_what}");
            assert_eq!(body, first_body, "{what} differs from {first_what}");
        }

        // **The control, and this case is worth little without it.** Three
        // identical answers prove nothing unless the three cases were
        // genuinely different underneath: one address had no account and now
        // has one, one had an account that is untouched, one had a password
        // and still does.
        assert!(
            f.state
                .accounts
                .account_at("nobody@westlabs.com")
                .await
                .expect("reading")
                .is_some(),
            "the stranger's account was not created, so the first case was \
             not the case it claims to be"
        );
        assert_eq!(
            f.state
                .accounts
                .account_at("dan@westlabs.com")
                .await
                .expect("reading")
                .expect("the administrator")
                .username,
            "dan",
            "the administrator's account was rewritten by somebody signing up \
             at their address"
        );
        assert!(
            f.sign_in("dan", "first-password").await.is_ok(),
            "signing up at an address that already has an account took its \
             password away"
        );
    }

    /// The row a signup writes, and the two things that must not be on it.
    ///
    /// Each of the three is its own assertion with its own control, because
    /// no single mutation can redden two of them: a handler that wrote a
    /// password, one that wrote a membership, and one that wrote neither but
    /// also no account are three different defects.
    #[tokio::test]
    async fn a_signup_writes_an_account_with_no_password_and_no_membership() {
        let (f, _sink) = selling().await;

        let organisations = || {
            let pool = f.state.db.pool().unguarded();
            async move {
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM organizations")
                    .fetch_one(&pool)
                    .await
                    .expect("counting organisations")
            }
        };
        let before = organisations().await;

        let (status, _, _) = signed_up(&f, "ana@acme.com").await;
        assert_eq!(status, axum::http::StatusCode::ACCEPTED);

        // **No organisation, which is the line `provisioning.rs` drew.** It
        // rejected letting a tenant mint tenants, and an unauthenticated
        // endpoint that made one would be that decision undone by a stranger
        // typing an address. What creates the organisation is billing,
        // through `for-existing-account` and the provisioning credential.
        assert_eq!(
            organisations().await,
            before,
            "signing up created an organisation"
        );
        assert!(
            before > 0,
            "the fixture has none, so the count proves nothing"
        );

        let account = f
            .state
            .accounts
            .account_at("ana@acme.com")
            .await
            .expect("reading")
            .expect("the account the signup made");
        let who = ft_core::UserId::from_stored(account.id.clone());

        // **It has never had a password**, which is the one fact that decides
        // whether `code+password` will open for them. `account_without_a_
        // password_at` is the product's own read of it rather than a query
        // this test invented.
        assert!(
            f.state
                .accounts
                .account_without_a_password_at("ana@acme.com")
                .await
                .expect("reading")
                .is_some(),
            "the account cannot walk the way it was made for"
        );

        // **And no membership.** Bait, because a negative assertion holds
        // against a fixture with nothing in it: `dan` is in an organisation
        // in this fixture, so the read is known to find memberships when
        // there are any.
        assert!(
            f.state
                .accounts
                .memberships_of(&who)
                .await
                .expect("reading")
                .is_empty(),
            "a signup made a membership, which is billing's to make"
        );
        assert!(
            !f.state
                .accounts
                .memberships_of(&f.admin.user.as_ref().expect("the administrator").id)
                .await
                .expect("reading")
                .is_empty(),
            "the fixture has nobody in an organisation, so the assertion above \
             holds for a database with no memberships in it at all"
        );
    }

    /// **The whole of journey 1 up to the point billing takes over.**
    ///
    /// A stranger signs up, walks the shipped `code+password` on the bytes
    /// that reached a mail server, holds a session — and is in no
    /// organisation, which is the state the client answers with a door.
    #[tokio::test]
    async fn somebody_who_signed_up_gets_a_session_and_no_organisation() {
        let (f, sink) = selling().await;

        let (status, _, _) = signed_up(&f, "ana@acme.com").await;
        assert_eq!(status, axum::http::StatusCode::ACCEPTED);

        // The shipped first sign-in, unchanged and uncalled by `signup`: the
        // client makes this request itself.
        f.ask_to_set_up("ana@acme.com")
            .await
            .expect("asking is never refused");
        let delivered = sink.only_settled().await;
        assert_eq!(delivered.rcpt_to, vec!["ana@acme.com".to_string()]);

        let accepted = f
            .confirm("ana@acme.com", &first_code_in(&delivered))
            .await
            .expect("the code that was sent");
        let inside = f
            .choose(&accepted.setup, "a-password-of-her-own")
            .await
            .expect("the first password this account has had");

        assert!(!inside.token.is_empty(), "no session came back");
        assert!(
            !inside.user.must_change_password,
            "she chose it, so there is nothing to replace"
        );

        // **In no organisation**, which is the part a signup does not share
        // with an invitation: there was no invitation to complete, so
        // `set_first_password` wrote a password and no membership.
        let who = ft_core::UserId::from_stored(inside.user.id.as_str().to_string());
        assert!(
            f.state
                .accounts
                .memberships_of(&who)
                .await
                .expect("reading")
                .is_empty(),
            "finishing a signup put somebody in an organisation"
        );

        // **And the session is real, through the shipped gate.**
        //
        // This is the guarantee the approved drawing calls *the risky one*:
        // every read in the product is organisation-scoped and resolves
        // through a `principals` row, so the question is whether a session
        // against an account with no membership is **admitted cleanly** or
        // refused outright. Driven through `auth::admit` with a bearer token
        // rather than by building a `Principal`, which would be a test about
        // the struct.
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::AUTHORIZATION,
            format!("Bearer {}", inside.token)
                .parse()
                .expect("a header value"),
        );
        let gate = crate::auth::Gate {
            paywall: Default::default(),
            policy: f.state.policy.clone(),
            accounts: f.state.accounts.clone(),
        };
        let principal = crate::auth::admit(
            &gate,
            &headers,
            None,
            std::net::IpAddr::from([203, 0, 113, 9]),
        )
        .await
        .expect("the gate answered")
        .expect("somebody with no membership is still somebody");
        assert_eq!(
            principal.user.as_ref().expect("an account").id.as_str(),
            who.as_str()
        );
        // **And acting in nothing**, which is what makes every scoped read
        // refuse and what the client answers with a door.
        assert!(
            principal.org.is_none(),
            "a signed-up account resolved an organisation it is not in"
        );

        // `/auth/me` answers rather than erroring, with an empty list and no
        // current organisation. It is the one read the door is drawn from.
        let answered = me(
            State(f.state.clone()),
            headers.clone(),
            Extension(principal.clone()),
        )
        .await
        .expect("/auth/me is what tells somebody they are nowhere")
        .0;
        assert!(answered.organizations.is_empty());
        assert!(answered.current.is_none());
        assert_eq!(answered.user.id.as_str(), who.as_str());

        // **And nothing they could reach answers.** `setup` is the read the
        // gate used to make on their behalf; it is refused at the extractor
        // the moment anything org-scoped is asked for.
        assert!(
            crate::api::access::acting_in(&principal).is_err(),
            "a request acting in no organisation was let through"
        );
    }

    /// A deployment that sells nothing signs nobody up, and says so.
    ///
    /// **Every self-hosted Firetower is one**, so this is the standing
    /// default rather than an edge: the fixture turns billing *on*, and this
    /// turns it back off to assert what every installation that upgrades into
    /// this release does.
    #[tokio::test]
    async fn a_deployment_that_sells_nothing_signs_nobody_up() {
        let (mut f, _sink) = selling().await;
        f.state.billing = Default::default();

        let (status, body, _) = signed_up(&f, "ana@acme.com").await;
        assert_eq!(status, axum::http::StatusCode::BAD_REQUEST);
        assert!(
            String::from_utf8_lossy(&body).contains(copy::NO_SIGNUP_HERE),
            "the refusal is not the one written for it: {}",
            String::from_utf8_lossy(&body)
        );

        // **And nothing was written**, which is the half that matters: a
        // refusal that happened after the insert would be an unauthenticated
        // way to make accounts on every self-hosted installation.
        assert!(
            f.state
                .accounts
                .account_at("ana@acme.com")
                .await
                .expect("reading")
                .is_none(),
            "a deployment that signs nobody up made an account anyway"
        );
    }

    /// Billing set and the way in unwalkable is still a refusal.
    ///
    /// The boot check in `billing::from_env` holds the operator's ceiling,
    /// which cannot move while the process runs. This holds the two things
    /// that can: the administrator's stored policy, and a relay that stops
    /// being proved. Without it, signup would take an address and create an
    /// account that could never choose a password.
    #[tokio::test]
    async fn a_deployment_that_cannot_finish_a_first_sign_in_signs_nobody_up() {
        let (f, sink) = selling().await;

        // The relay goes away, which is the half an operator can produce
        // without a restart.
        drop(sink);
        crate::mail::write(
            f.state.db.pool(),
            &f.state.vault,
            &crate::mail::Written {
                host: Some("127.0.0.1".into()),
                port: Some(1),
                security: Some(crate::mail::Security::None),
                username: None,
                from: Some("Westlabs Firetower <no-reply@westlabs.com>".into()),
                public_url: Some("https://ft-e1.tail9c2b.ts.net".into()),
            },
            None,
            "dan",
        )
        .await
        .expect("an operator editing the relay");

        assert!(
            !Reachable::of(&f.state).await.mail,
            "mail is still available, so this proves nothing"
        );
        assert!(
            f.state.billing.is_on(),
            "and billing is still on, or this is the case above"
        );

        let (status, body, _) = signed_up(&f, "ana@acme.com").await;
        assert_eq!(status, axum::http::StatusCode::BAD_REQUEST);
        assert!(String::from_utf8_lossy(&body).contains(copy::NO_SIGNUP_HERE));
        assert!(f
            .state
            .accounts
            .account_at("ana@acme.com")
            .await
            .expect("reading")
            .is_none());
    }

    /// A string that is not an address is refused, and refused for everybody.
    ///
    /// **Not an oracle**, which is why it may answer differently from the
    /// three cases above: it is a fact about what was typed rather than about
    /// what this Firetower holds, and the client can decide it without
    /// asking. `first_signin` takes the same order for the same reason.
    #[tokio::test]
    async fn a_string_that_is_not_an_address_is_refused() {
        let (f, _sink) = selling().await;

        let (status, _, _) = signed_up(&f, "not-an-address").await;
        assert_eq!(status, axum::http::StatusCode::BAD_REQUEST);

        // The control: the same call with an address is accepted, so the
        // refusal is about the string rather than about the endpoint.
        let (status, _, _) = signed_up(&f, "ana@acme.com").await;
        assert_eq!(status, axum::http::StatusCode::ACCEPTED);
    }

    /* ── The signup budget ──────────────────────────────────────────── */

    /// The refusal as the client reads it: the `code` it switches on and the
    /// `message` it draws.
    ///
    /// Off the bytes rather than off the `ApiError`, which is `Serialize`
    /// and not `Deserialize` — and which is the right way round anyway: the
    /// thing a client has is the body.
    fn refusal_read_back(body: &[u8]) -> (String, String) {
        let read: serde_json::Value = serde_json::from_slice(body)
            .unwrap_or_else(|e| panic!("not JSON: {e} — {}", String::from_utf8_lossy(body)));
        let at = |key: &str| {
            read.get(key)
                .and_then(|v| v.as_str())
                .unwrap_or_else(|| panic!("no {key} in {read}"))
                .to_string()
        };
        (at("code"), at("message"))
    }

    /// Everything the relay is going to be handed, once it has stopped
    /// arriving.
    ///
    /// **`Sink::settled` is the wrong tool for an upper bound and says so.**
    /// It returns the moment `at_least` have arrived, so a build sending
    /// twice as many passes an equality check against the lower number —
    /// which is exactly the shape of assertion this programme keeps finding
    /// cannot fail. The sends are posted to tasks rather than awaited, so
    /// there is no call to wait on either.
    ///
    /// So: wait for the ones that must arrive, then wait for the count to
    /// stop moving. A message that is going to arrive at a sink on loopback,
    /// from a task already spawned, arrives in milliseconds; `QUIET` is two
    /// orders of magnitude above that. It is still a quiescence check rather
    /// than a proof of absence, and the way that claim is tested is by
    /// mutation — removing the budget has to turn the case below red.
    async fn everything_that_arrives(
        sink: &Sink,
        at_least: usize,
    ) -> Vec<crate::mail::sink::Delivered> {
        const QUIET: std::time::Duration = std::time::Duration::from_secs(2);

        sink.settled(at_least).await;
        let mut seen = sink.delivered().len();
        let mut since = std::time::Instant::now();
        while since.elapsed() < QUIET {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            let now = sink.delivered().len();
            if now != seen {
                seen = now;
                since = std::time::Instant::now();
            }
        }
        sink.delivered()
    }

    /// **The acceptance criterion the bound is measured against**: an office
    /// behind one network address signing up three people is not refused.
    ///
    /// Rate limiting on a peer address punishes co-located people, and this
    /// is the sentence that says how much. Driven rather than asserted on
    /// the constant, so a change that keeps `ALLOWED` and breaks the key —
    /// counting per process instead of per address, say — is caught here
    /// too.
    #[tokio::test]
    async fn three_people_in_one_office_can_all_sign_up() {
        let (f, _sink) = selling().await;
        let office = somewhere_new();

        for who in ["ana", "ben", "cal"] {
            let address = format!("{who}@acme.com");
            let (status, _, _) = signed_up_from(&f, office, &address).await;
            assert_eq!(
                status,
                axum::http::StatusCode::ACCEPTED,
                "{who}, third at most behind one network address, was refused"
            );
            assert!(
                f.state
                    .accounts
                    .account_at(&address)
                    .await
                    .expect("reading")
                    .is_some(),
                "{who} was told yes and has no account"
            );
        }
    }

    /// The allowance, and the refusal past it.
    ///
    /// **The last request is the one that matters**, and the five before it
    /// are what make it mean anything: a build that refused the first call
    /// would pass an assertion written only about the sixth.
    #[tokio::test]
    async fn an_address_gets_the_allowance_and_then_is_asked_to_wait() {
        use crate::auth::signups;

        let (f, _sink) = selling().await;
        let office = somewhere_new();

        for n in 1..=signups::ALLOWED {
            let (status, body, _) = signed_up_from(&f, office, &format!("new{n}@acme.com")).await;
            assert_eq!(
                status,
                axum::http::StatusCode::ACCEPTED,
                "signup {n} of {} from one address was refused",
                signups::ALLOWED
            );
            assert!(body.is_empty(), "a body appeared on the accepted answer");
        }

        let (status, body, _) = signed_up_from(&f, office, "one-too-many@acme.com").await;
        assert_eq!(
            status,
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "the allowance is not a limit"
        );
        let (code, message) = refusal_read_back(&body);
        assert_eq!(code, "TooManySignups");
        assert_eq!(message, copy::too_many_signups(signups::WINDOW));

        // **Refused means nothing was written.** A limit that answered 429
        // after the insert would bound what a caller is told and nothing
        // else.
        assert!(
            f.state
                .accounts
                .account_at("one-too-many@acme.com")
                .await
                .expect("reading")
                .is_none(),
            "the refused signup made an account anyway"
        );

        // **The control: it is a key and not a counter.** Without this, a
        // limiter that shut the endpoint for everybody at the sixth request
        // passes everything above.
        let (status, _, _) = signed_up_from(&f, somewhere_new(), "next-door@acme.com").await;
        assert_eq!(
            status,
            axum::http::StatusCode::ACCEPTED,
            "one address running out shut signup for everybody else"
        );
    }

    /// **The amplification, counted in emails rather than in rows.**
    ///
    /// This is the defect. `challenge::open` allows [`challenge::issued`]
    /// codes per account per window and signup manufactures accounts, so
    /// before the budget, N signups bought N × that many emails out of this
    /// deployment's relay, to addresses the caller chose, through
    /// `POST /auth/first-signin` — which is unauthenticated too.
    ///
    /// So the caller here does the whole thing: signs up more addresses than
    /// the allowance, then asks each of them for every code it is entitled
    /// to, and the assertion is **what the mail server was handed**. Rows
    /// are not the defect and a count of them would stay green against a
    /// build that bounded the inserts and left the relay open.
    ///
    /// **Both bounds, because only one of them can fail by accident.** The
    /// lower one — the messages that must arrive — is what stops this
    /// passing on a deployment that sends nothing at all; the upper one is
    /// the fix.
    #[tokio::test]
    async fn manufactured_accounts_buy_no_more_mail_than_the_allowance() {
        use crate::auth::signups;

        let (f, sink) = selling().await;
        let attacker = somewhere_new();
        let at = |n: usize| format!("chosen{n}@elsewhere.test");

        // Past the allowance, so the budget is what decides how many
        // accounts exist rather than how many addresses were tried.
        let tried = signups::ALLOWED + 2;
        for n in 0..tried {
            signed_up_from(&f, attacker, &at(n)).await;
        }

        // Every code every address is entitled to, which is the harvest.
        for n in 0..tried {
            for _ in 0..challenge::issued() {
                f.ask_to_set_up(&at(n))
                    .await
                    .expect("asking is never refused");
            }
        }

        let bounded = signups::ALLOWED * challenge::issued();
        let unbounded = tried * challenge::issued();
        assert!(
            bounded < unbounded,
            "the fixture tries no more addresses than the allowance, so there \
             is no amplification here to close"
        );

        let delivered = everything_that_arrives(&sink, bounded).await;
        assert_eq!(
            delivered.len(),
            bounded,
            "{tried} signups from one address bought {} emails out of this \
             deployment's relay against a bound of {bounded}",
            delivered.len()
        );

        // **And none of them went to an address the budget refused.** The
        // count alone would hold against a build that made the last two
        // accounts and refused the first five.
        for n in signups::ALLOWED..tried {
            assert!(
                !delivered.iter().any(|m| m.rcpt_to.contains(&at(n))),
                "a code reached {}, whose signup was refused",
                at(n)
            );
        }
    }

    /// **The allowance is spent by a request, not by a row.**
    ///
    /// The obvious implementation counts the signups that created
    /// something, and it hands the oracle back: a caller who could spend
    /// nothing on addresses that already have accounts would learn which
    /// ones those are by watching when the refusal arrives. So every call
    /// counts, and this spends the whole allowance on an address that writes
    /// nothing at all.
    #[tokio::test]
    async fn the_allowance_is_spent_by_a_request_and_not_by_a_row() {
        use crate::auth::signups;

        let (f, _sink) = selling().await;
        let caller = somewhere_new();

        // `dan` is this fixture's administrator, with a password: every
        // signup at that address collides on `users_by_email` and stops.
        let taken = "dan@westlabs.com";
        let before = f
            .state
            .accounts
            .account_at(taken)
            .await
            .expect("reading")
            .expect("the administrator");

        for n in 1..=signups::ALLOWED {
            let (status, _, _) = signed_up_from(&f, caller, taken).await;
            assert_eq!(
                status,
                axum::http::StatusCode::ACCEPTED,
                "request {n} at a taken address was not answered the way every \
                 other address is"
            );
        }

        // The control: none of those wrote anything.
        assert_eq!(
            f.state
                .accounts
                .account_at(taken)
                .await
                .expect("reading")
                .expect("the administrator")
                .id,
            before.id,
            "the fixture's address was free, so the allowance above was spent \
             on rows after all"
        );

        let (status, _, _) = signed_up_from(&f, caller, "nobody@acme.com").await;
        assert_eq!(
            status,
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "signups that wrote nothing cost nothing, so a caller can spend \
             an unlimited number of them finding out which addresses are taken"
        );
    }

    /// **Being over the allowance says nothing about the address.**
    ///
    /// The question to ask of any second status on this endpoint, and the
    /// one the 409 failed. Over the budget, the three classes the endpoint
    /// exists to make indistinguishable — no account, an account with no
    /// password, an account with a password — are compared on status and
    /// body bytes again.
    #[tokio::test]
    async fn being_over_the_allowance_says_the_same_thing_about_every_address() {
        use crate::auth::signups;

        let (f, _sink) = selling().await;
        let caller = somewhere_new();

        let org = f.state.accounts.org().await.expect("the organisation");
        f.state
            .accounts
            .create_invited_user(&org, "sam@westlabs.com", "member")
            .await
            .expect("somebody invited");

        for n in 1..=signups::ALLOWED {
            signed_up_from(&f, caller, &format!("spent{n}@acme.com")).await;
        }

        let mut answers = Vec::new();
        for (address, what) in [
            ("nobody@westlabs.com", "an address with no account"),
            (
                "sam@westlabs.com",
                "an account that has never had a password",
            ),
            ("dan@westlabs.com", "an account that has a password"),
        ] {
            let (status, body, _) = signed_up_from(&f, caller, address).await;
            assert_eq!(
                status,
                axum::http::StatusCode::TOO_MANY_REQUESTS,
                "{what} was answered past the allowance, so the refusal is not \
                 about the caller after all"
            );
            answers.push((what, status, body));
        }

        let (first_what, first_status, first_body) = &answers[0];
        for (what, status, body) in &answers[1..] {
            assert_eq!(status, first_status, "{what} differs from {first_what}");
            assert_eq!(body, first_body, "{what} differs from {first_what}");
        }
    }

    /// **A deployment that sells nothing spends nobody's allowance.**
    ///
    /// The no-regression constraint, held at the one place this change could
    /// break it. `signup_is_offered` refuses before the budget is consulted,
    /// so on every installation that has not set `FIRETOWER_BILLING_URL` —
    /// which is all of them — nothing is counted and nothing is remembered.
    ///
    /// Driven rather than argued: the same address is refused well past the
    /// allowance while signup is off, and is then accepted the moment it is
    /// turned on. A budget consulted before the refusal would have eaten
    /// that allowance on calls that could never make an account.
    #[tokio::test]
    async fn a_deployment_that_sells_nothing_spends_nobodys_allowance() {
        use crate::auth::signups;

        let (mut f, _sink) = selling().await;
        let selling_again = std::mem::take(&mut f.state.billing);
        assert!(
            !f.state.billing.is_on(),
            "billing is still on, so this is not the self-hosted case"
        );

        let caller = somewhere_new();
        for n in 1..=signups::ALLOWED + 3 {
            let (status, body, _) = signed_up_from(&f, caller, "ana@acme.com").await;
            assert_eq!(
                status,
                axum::http::StatusCode::BAD_REQUEST,
                "call {n} to a deployment that sells nothing was answered by \
                 the budget rather than by the refusal"
            );
            assert!(String::from_utf8_lossy(&body).contains(copy::NO_SIGNUP_HERE));
        }

        f.state.billing = selling_again;
        let (status, _, _) = signed_up_from(&f, caller, "ana@acme.com").await;
        assert_eq!(
            status,
            axum::http::StatusCode::ACCEPTED,
            "the allowance was spent while this deployment signed nobody up"
        );
    }

    /// **The two-universe probe: somebody else's row never decides a
    /// caller's answer.**
    ///
    /// This is the shape of the HIGH finding the 409 was, written down so it
    /// cannot come back under another status. Two installations, identical
    /// but for one thing the caller does not control — whether an address it
    /// cannot see has an account — and in each the caller signs up addresses
    /// **of its own** that share that address's first sixty-four characters,
    /// which is what `username_for` cuts them all down to.
    ///
    /// Under the twenty-attempt loop the two universes answered differently
    /// and the difference was readable: twenty accepted then a 409 with no
    /// victim, nineteen then a 409 with one. The caller filled nineteen of
    /// twenty and **somebody else's row decided the twentieth**, which reads
    /// back as *an address beginning with these characters is registered
    /// here*.
    ///
    /// **Compared as whole vectors rather than as counts.** A count can be
    /// equal while the fifth answer differs; the status and the body bytes
    /// of every request, in order, is the thing the acceptance criterion
    /// actually says — *answers identically, body and status, for every
    /// address*.
    ///
    /// **And whether an account was made, in the same vector**, which was
    /// found by mutation rather than reasoned out: a build whose fallback
    /// name is not unique answers 202 to everything in *both* universes and
    /// makes nothing, so a probe comparing only what the caller is told
    /// stays green over the lie this endpoint's other case is about. Two
    /// universes that agree about a falsehood are not what is being claimed
    /// here.
    ///
    /// **Each request comes from its own network address**, through
    /// [`signed_up`]. The signup budget allows five per address per window
    /// and this probe needs twenty-two, so one address would stop it at the
    /// fifth — and what is being probed is whether the *answer* depends on
    /// somebody else's row, not how many requests one address may make. It
    /// is also the attacker's own move: rotating addresses is what the
    /// budget costs them, and the property asserted here has to hold after
    /// they have paid it.
    #[tokio::test]
    async fn no_row_the_caller_did_not_write_changes_what_signup_answers() {
        // Sixty-four characters in common, and different after them, so
        // every one of these — and the victim's address — reduces to the
        // same username.
        let at = |n: usize| format!("{}{}@westlabs.com", "a".repeat(64), "b".repeat(n));
        let victim = format!("{}@westlabs.com", "a".repeat(64));

        // **Past the old cliff.** Twenty was the number of names the loop
        // tried, so a probe that stopped at twenty would be green against
        // the build this test exists to refuse.
        const PROBES: usize = 22;

        async fn probe(
            victim: Option<&str>,
            at: &dyn Fn(usize) -> String,
        ) -> Vec<(u16, Vec<u8>, bool)> {
            let (f, _sink) = selling().await;
            if let Some(victim) = victim {
                // **Out of band**: invited by somebody already here, which
                // is a door the caller has no hand in and cannot observe.
                let org = f.state.accounts.org().await.expect("the organisation");
                f.state
                    .accounts
                    .create_invited_user(&org, victim, "member")
                    .await
                    .expect("a victim with an account");
            }
            let mut answers = Vec::new();
            for n in 1..=PROBES {
                let (status, body, took) = signed_up(&f, &at(n)).await;
                assert!(
                    took >= SAME_ANSWER_FOR,
                    "request {n} was answered in {took:?}, inside the envelope \
                     of {SAME_ANSWER_FOR:?} — the clock is a channel too"
                );
                let made = f
                    .state
                    .accounts
                    .account_at(&at(n))
                    .await
                    .expect("reading")
                    .is_some();
                answers.push((status.as_u16(), body, made));
            }
            answers
        }

        let without = probe(None, &at).await;
        let with = probe(Some(&victim), &at).await;

        assert_eq!(
            without, with,
            "the caller's own requests were answered differently depending on \
             a row somebody else wrote, so signup reads back whether an \
             address beginning with those characters is registered here"
        );

        // **The control, and the probe is worth nothing without it.** Two
        // runs of nothing but refusals would also be equal. Every answer has
        // to be the accepted one.
        assert!(
            without
                .iter()
                .all(|(status, body, made)| *status == 202 && body.is_empty() && *made),
            "a signup answered something other than an empty 202, or answered \
             202 and made no account: {without:?}"
        );
    }

    /// **A name space a caller can fill is not an answer it can reach.**
    ///
    /// The cheap half of the same defect, and the one that needed no
    /// sixty-four-character contrivance. `username_for` keeps
    /// `[alnum] . _ - @` and drops everything else while `check_address`
    /// accepts any local part, so `ana+@acme.com`, `ana++@acme.com` and as
    /// many more as anybody likes are **distinct accounts asking for one
    /// username**. Twenty-one of them ran the loop out, `provision_principal`
    /// `bail!`ed, and `signup` swallowed the `Err` into 202 — *accepted*,
    /// with no account behind it, in twenty-one ordinary requests.
    ///
    /// **The assertion is the account and not the status.** 202 was always
    /// the right status here; what was wrong was that it was not true. So
    /// this reads the row back.
    #[tokio::test]
    async fn a_signup_past_the_end_of_a_shared_name_makes_an_account_anyway() {
        let (f, _sink) = selling().await;
        let at = |n: usize| format!("ana{}@westlabs.com", "+".repeat(n));

        // The twenty in the way, through the product rather than seeded —
        // writing the rows by hand would be asserting against a collision
        // this test invented. Direct, because what is being set up is the
        // collision and not the handler's answer.
        for n in 1..=20 {
            match f.state.accounts.create_signup_user(&at(n)).await {
                Ok(crate::accounts::SignedUp::Created(_)) => {}
                other => panic!("filling name {n} of 20: {other:?}"),
            }
        }

        // The control on the fixture: they really do all want one username.
        assert_eq!(
            crate::accounts::username_for(&at(1)),
            crate::accounts::username_for(&at(20)),
            "these addresses do not collide, so nothing below is the case it \
             claims to be"
        );

        let (status, body, took) = signed_up(&f, &at(21)).await;
        assert_eq!(status, axum::http::StatusCode::ACCEPTED);
        assert!(
            body.is_empty(),
            "a body appeared: {:?}",
            String::from_utf8_lossy(&body)
        );
        assert!(took >= SAME_ANSWER_FOR, "answered in {took:?}");

        // **The cost of the retries stays under the envelope**, which is
        // what makes the names before the last one affordable. This request
        // walks all twenty-one names and an ordinary one takes the first, so
        // if those twenty round trips were expensive the clock would be a
        // channel again — the floor hides a difference only while the
        // difference fits underneath it.
        let (_, _, ordinary) = signed_up(&f, "nobody@westlabs.com").await;
        assert!(
            took < SAME_ANSWER_FOR * 2,
            "the contested address took {took:?} and an ordinary one \
             {ordinary:?}, against an envelope of {SAME_ANSWER_FOR:?} — the \
             names before the last one are no longer free"
        );

        // **The whole of it.** *Accepted* means an account exists to walk
        // `code+password` with; without this the case passes against the
        // build that told somebody their signup was accepted and made them
        // nothing.
        assert!(
            f.state
                .accounts
                .account_at(&at(21))
                .await
                .expect("reading")
                .is_some(),
            "signup answered 202 and made no account, which is the sentence \
             this endpoint must never say"
        );

        // And the twenty before it are untouched, so the collision was the
        // one this test set up rather than the fixture having broken.
        assert!(
            f.state
                .accounts
                .account_at(&at(20))
                .await
                .expect("reading")
                .is_some(),
            "the twentieth account went missing"
        );
    }

    /// **The other name space, which is cheaper still.**
    ///
    /// Two derivations stand between an address and an account, and fixing
    /// one would have left the other: `username_for` makes a username, and
    /// `ft_core::slug` makes the principal's slug *out of that username*.
    /// `slug` keeps only `[a-z0-9]` and turns every run of anything else
    /// into one `_`, so it is far lossier than the username ever was —
    /// `ana.-_bob@x.test` and `ana...bob@x.test` are **different usernames
    /// with one slug**.
    ///
    /// So `Access::provision_principal` had its own twenty and its own
    /// `bail!`, reachable without the sixty-four-character contrivance and
    /// without a repeated username. This drives twenty-seven addresses that
    /// differ only in which punctuation they use, which is as contrived as
    /// an attacker needs to be.
    ///
    /// **It is the same `bail!` whose message carried the address into the
    /// operator's log**, so the other half of this is
    /// `an_address_is_never_in_what_signup_hands_back`.
    #[tokio::test]
    async fn a_signup_whose_slug_is_already_taken_twenty_times_still_makes_an_account() {
        let (f, _sink) = selling().await;

        // Twenty-seven addresses, one slug. Distinct usernames — `.`, `-`
        // and `_` are all characters a username may hold — so this is the
        // slug space running out and not the username one.
        let marks = ['.', '-', '_'];
        let at = |n: usize| {
            format!(
                "ana{}{}{}bob@x.test",
                marks[n % 3],
                marks[(n / 3) % 3],
                marks[(n / 9) % 3]
            )
        };

        // The controls on the fixture: one slug, twenty-seven names.
        assert_eq!(
            ft_core::slug(&crate::accounts::username_for(&at(0))),
            ft_core::slug(&crate::accounts::username_for(&at(26))),
            "these addresses do not share a slug, so nothing below is the \
             case it claims to be"
        );
        assert_ne!(
            crate::accounts::username_for(&at(0)),
            crate::accounts::username_for(&at(26)),
            "these addresses share a username, so this is the other name \
             space over again"
        );

        for n in 0..20 {
            match f.state.accounts.create_signup_user(&at(n)).await {
                Ok(crate::accounts::SignedUp::Created(_)) => {}
                other => panic!("filling slug {n} of 20: {other:?}"),
            }
        }

        let (status, body, took) = signed_up(&f, &at(20)).await;
        assert_eq!(status, axum::http::StatusCode::ACCEPTED);
        assert!(
            body.is_empty(),
            "a body appeared: {:?}",
            String::from_utf8_lossy(&body)
        );
        assert!(took >= SAME_ANSWER_FOR, "answered in {took:?}");
        assert!(
            f.state
                .accounts
                .account_at(&at(20))
                .await
                .expect("reading")
                .is_some(),
            "signup answered 202 and made no account — the slug space ran \
             out where the username space no longer does"
        );
    }

    /// **Nothing a caller typed comes back out of `signup`**, in the answer
    /// or in the operator's log.
    ///
    /// The handler states on every arm that the address is not logged, and
    /// the error arm logs `{e:#}` — so the claim is only as good as what the
    /// paths underneath put in an error. One of them put the address in:
    /// `provision_principal_on` ended `could not find a free name for
    /// ana@acme.com`, where the name is the username a signup derives from
    /// the address. Twenty-one requests reached it.
    ///
    /// **Driven to the one error that path can still raise** rather than
    /// grepped for: the slug space filled as above *and* the name carrying
    /// the principal's own id planted in front of it, which is the only way
    /// left to make that `bail!` fire.
    #[tokio::test]
    async fn an_address_is_never_in_what_a_filled_name_space_says() {
        let (f, _sink) = selling().await;
        let org = f.state.accounts.org().await.expect("the organisation");
        let in_org = ft_core::OrgId::from_stored(org.as_str().to_string());

        let address = "ana+probe@westlabs.com";
        let id = ft_core::UserId::new();
        let name = crate::accounts::username_for(address);
        let base = ft_core::slug(&name);

        // Every numbered slug, and the one carrying this principal's own id.
        let mut taken: Vec<String> = (0..20u32)
            .map(|n| {
                if n == 0 {
                    base.clone()
                } else {
                    format!("{base}_{}", n + 1)
                }
            })
            .collect();
        taken.push(format!("{base}_{id}"));

        let pool = f.state.accounts.pool();
        for slug in &taken {
            sqlx::query(
                "INSERT INTO principals (id, org_id, kind, slug, name)
                 VALUES ($1, $2, 'team', $3, $3)",
            )
            .bind(ft_core::TeamId::new().as_str())
            .bind(org.as_str())
            .bind(slug)
            .execute(pool)
            .await
            .expect("planting a slug");
        }

        let mut tx = pool.begin().await.expect("a transaction");
        let refused = crate::access::Access::provision_principal(
            tx.tx(),
            &in_org,
            crate::access::Whose::Person(&id),
            &name,
        )
        .await
        .expect_err("every name it can ask for is taken");

        let said = format!("{refused:#}");
        assert!(
            !said.contains("ana"),
            "the address reaches the operator's log through this error: {said}"
        );
        assert!(
            !said.contains(&name),
            "the username derived from the address is in it: {said}"
        );
    }

    /// **Signing up at an address that already has an account leaves that
    /// account exactly as it was.**
    ///
    /// The sharpest thing on this path, because the collision is not only on
    /// the address. `username_for` derives a username *from the address*, and
    /// `create_invited_user` already gives an invited person their address as
    /// their username — so somebody who signs up at a colleague's address
    /// collides on `users_by_username` as well as on `users_by_email`. An
    /// `ON CONFLICT (username) DO UPDATE` written to make the insert
    /// "idempotent" would then clear a real account's password from an
    /// unauthenticated endpoint.
    ///
    /// **The bait is the whole of why this can fail.** Sam walks his first
    /// sign-in first, so by the time anybody signs up at his address he has a
    /// password of his own and a proven address — two columns the tempting
    /// change moves. A fixture that stopped at the invitation would hold
    /// `password_hash` null and `has_had_a_password` false *already*, which
    /// are exactly the values the attack would write, and the comparison
    /// below would be satisfied by a build doing the thing it refuses.
    /// `api::organizations::tests::adopting_writes_no_row_of_users` found
    /// that shape by measurement and this is the same trap one door along.
    #[tokio::test]
    async fn signing_up_at_a_taken_address_changes_nothing_that_was_there() {
        let (f, sink) = selling().await;
        let org = f.state.accounts.org().await.expect("the organisation");
        f.state
            .accounts
            .create_invited_user(&org, "sam@westlabs.com", "member")
            .await
            .expect("somebody invited");

        // **The bait.** He finishes his first sign-in, so the account that is
        // about to be signed up at holds a password he chose and an address
        // he has proven.
        f.ask_to_set_up("sam@westlabs.com").await.expect("a code");
        let accepted = f
            .confirm(
                "sam@westlabs.com",
                &first_code_in(&sink.only_settled().await),
            )
            .await
            .expect("the code that was sent");
        f.choose(&accepted.setup, "a-password-of-his-own")
            .await
            .expect("his own password");
        assert_eq!(
            f.state
                .accounts
                .account_at("sam@westlabs.com")
                .await
                .expect("reading")
                .expect("his account")
                .username,
            "sam@westlabs.com",
            "the fixture's username is not the one a signup at this address              would derive, so the username collision this is about never happens"
        );

        // **The second piece of bait, and it is a different column.** An
        // account somebody switched off is the one a careless *make signup
        // idempotent* change would most plausibly switch back on — and
        // `disabled` is false on every other account in this fixture, so
        // without a switched-off one here `disabled = FALSE` writes the value
        // that was already there and the comparison below cannot see it.
        // Measured: with this account absent, a signup that cleared
        // `disabled` left this test green.
        let (gone, _) = f
            .state
            .accounts
            .create_user(
                &org,
                "gone",
                "gone@westlabs.com",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .expect("somebody who used to be here");
        f.state
            .accounts
            .set_disabled(&org, &gone.id, true)
            .await
            .expect("switched off");

        let before = everything(&f).await;

        for (address, what) in [
            ("sam@westlabs.com", "an account with a password of its own"),
            ("gone@westlabs.com", "an account somebody switched off"),
        ] {
            let (status, _, _) = signed_up(&f, address).await;
            assert_eq!(
                status,
                axum::http::StatusCode::ACCEPTED,
                "{what} did not get the answer every other address gets"
            );
        }

        // The switched-off account is still switched off, which is the one
        // fact a `disabled = FALSE` would move and the diff below would miss
        // if this fixture had no bait in it.
        assert!(
            f.state
                .accounts
                .user_by_id(&gone.id)
                .await
                .expect("reading")
                .expect("the account")
                .disabled,
            "signing up at a switched-off account's address switched it on"
        );

        // **Behaviourally**: his password still signs him in, and the
        // code-first door is still shut behind him.
        f.sign_in("sam@westlabs.com", "a-password-of-his-own")
            .await
            .expect("his password stopped working");
        assert!(
            f.state
                .accounts
                .account_without_a_password_at("sam@westlabs.com")
                .await
                .expect("reading")
                .is_none(),
            "signing up at his address reopened the way in for an account              that has a password"
        );

        // **And structurally: nothing that already existed moved.**
        // Additions are not asserted against — an attempt that collides may
        // leave an identity behind, which grants nothing — but a row that was
        // there before and is not there now, or is there with different
        // values, is this endpoint reaching into somebody's account.
        let after = everything(&f).await;
        let gone: Vec<_> = before.difference(&after).collect();
        assert!(
            gone.is_empty(),
            "signing up at a taken address changed or removed rows that were              already here: {gone:#?}"
        );
    }

    /// Every row of every table in this schema, as a set.
    ///
    /// `api::organizations::tests::adopting_writes_no_row_of_users` is the
    /// precedent and the shape is its: the claim worth making is not "one row
    /// did not move" but *nothing that already existed moved*, so it is
    /// `before ⊆ after` over the whole database rather than a column list
    /// somebody has to keep current.
    async fn everything(f: &Fixture) -> std::collections::BTreeSet<(String, String)> {
        let pool = f.state.db.pool().unguarded();
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT c.relname::text FROM pg_class c
               JOIN pg_namespace n ON n.oid = c.relnamespace
              WHERE n.nspname = current_schema() AND c.relkind = 'r'
              ORDER BY c.relname",
        )
        .fetch_all(&pool)
        .await
        .expect("the tables in this schema");
        // The control on the diff: no tables is an empty set that equals
        // another empty set, which is a check that cannot fail.
        assert!(
            tables.len() > 30,
            "{} tables were found, which is not this schema",
            tables.len()
        );
        let mut rows = std::collections::BTreeSet::new();
        for table in tables {
            let found: Vec<serde_json::Value> =
                sqlx::query_scalar(&format!("SELECT row_to_json(t) FROM {table} t"))
                    .fetch_all(&pool)
                    .await
                    .unwrap_or_else(|e| panic!("reading {table}: {e}"));
            for row in found {
                rows.insert((table.clone(), row.to_string()));
            }
        }
        rows
    }

    /// The envelope is a floor, and it holds.
    ///
    /// **The note that stood here said this case exists because the mutation
    /// that matters is deleting the sleep, and that the endpoint cases would
    /// survive it. A mutation run disproved both halves**, and the correction
    /// is worth more than the claim was.
    ///
    /// Deleting `same_answer_after`'s **call** from a handler leaves this
    /// case green: it calls the function directly, so a handler that stopped
    /// calling it is invisible from here. What went red for that mutation is
    /// the endpoint cases —
    /// `signup_answers_the_same_way_whatever_it_finds`,
    /// `the_first_step_says_the_same_thing_about_every_address` and
    /// `a_signup_that_can_make_no_account_refuses_rather_than_accepting` all
    /// time a real request. They hold the call sites; this does not.
    ///
    /// **What this case does hold alone is its second half: a floor rather
    /// than a delay.** No endpoint case can tell those apart, because none of
    /// them produces a request that had already run past the floor before it
    /// got here. A `same_answer_after` rewritten to sleep for
    /// [`SAME_ANSWER_FOR`] unconditionally would pass every one of them and
    /// add a quarter of a second to every answer on a deployment slow enough
    /// to have spent it already. That is the mutation this case kills, and
    /// the first half is the control on it — without a case that waits, a
    /// function that never waits would satisfy the second assertion
    /// trivially.
    #[tokio::test]
    async fn the_envelope_holds_an_answer_until_its_floor() {
        let began = std::time::Instant::now();
        same_answer_after(began).await;
        assert!(
            began.elapsed() >= SAME_ANSWER_FOR,
            "answered after {:?}, inside the {SAME_ANSWER_FOR:?} envelope",
            began.elapsed()
        );

        let long_ago = std::time::Instant::now() - SAME_ANSWER_FOR * 4;
        let began = std::time::Instant::now();
        same_answer_after(long_ago).await;
        assert!(
            began.elapsed() < SAME_ANSWER_FOR,
            "a request that had already run past the floor was held anyway"
        );
    }

    /* ── The first-sign-in budget ───────────────────────────────────── */
    //
    // The residual `auth::signups` wrote down when it shipped. That budget
    // bounds the **rate** accounts are manufactured; this one bounds what
    // the accumulated **stock** of them can be turned into, which is the
    // half that was still open. `crate::auth::first_signins` is the
    // argument; these are the cases.
    //
    // **Everything here is asserted on what the relay was handed**, for the
    // reason the signup cases give one section up: the defect is
    // amplification, and a count of requests measures the mechanism rather
    // than the harm.

    /// What a caller actually receives from `POST /auth/first-signin`: the
    /// status and the bytes.
    ///
    /// Through `IntoResponse`, which is [`signed_up_from`]'s reason — the
    /// refusal a client reads is a body and a status, not a `Result` a test
    /// happened to match on.
    async fn asked_to_set_up_from(
        f: &Fixture,
        from: crate::auth::Caller,
        email: &str,
    ) -> (axum::http::StatusCode, Vec<u8>) {
        use axum::response::IntoResponse as _;

        let answered = first_signin(
            State(f.state.clone()),
            from,
            Json(FirstSignIn {
                email: email.into(),
            }),
        )
        .await;
        let response = match answered {
            Ok(it) => it.into_response(),
            Err(e) => e.into_response(),
        };
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .expect("a body small enough to read");
        (status, body.to_vec())
    }

    /// Spend one address's whole allowance at this door, and check every
    /// request was allowed.
    ///
    /// **On addresses with no account, so nothing is sent and nothing is
    /// written.** That is the property the cases below rest on rather than
    /// an economy: a budget that charged only for the calls that actually
    /// reached a mailbox would let a caller probe addresses for free and
    /// read off which ones have an account waiting by watching when the
    /// refusal arrives — the enumeration oracle this endpoint's uniform
    /// answer exists to shut, rebuilt out of the limiter. Spending the
    /// entire allowance on addresses this Firetower has never heard of is
    /// what proves the count is of requests.
    ///
    /// **Concurrent, because this is setup and not the assertion.** At this
    /// allowance a sequential loop is [`SAME_ANSWER_FOR`] times a hundred
    /// and fifty, which is most of a minute per case. The order cannot
    /// matter: every one of these is inside the allowance, so every one must
    /// be allowed whichever way they interleave. The requests that are
    /// *about* ordering — the one past the allowance, the three-class probe
    /// — stay sequential below.
    async fn spend_the_code_allowance(f: &Fixture, from: crate::auth::Caller, n: usize) {
        let unknown = |i: usize| format!("spent{i}@elsewhere.test");
        let asking: Vec<String> = (0..n).map(unknown).collect();
        let answers = futures::future::join_all(
            asking
                .iter()
                .map(|email| asked_to_set_up_from(f, from, email)),
        )
        .await;

        for (i, (status, body)) in answers.iter().enumerate() {
            assert_eq!(
                *status,
                axum::http::StatusCode::OK,
                "request {i} of {n}, all of which are inside the allowance, \
                 was refused: {}",
                String::from_utf8_lossy(body)
            );
        }
        assert!(
            f.state
                .accounts
                .account_at(&unknown(0))
                .await
                .expect("reading")
                .is_none(),
            "the addresses the allowance was spent on have accounts, so it \
             was spent on sends after all and the oracle is still open"
        );
    }

    /// **The defect, driven: a stock built across more than one window buys
    /// no more mail than one window allows.**
    ///
    /// This is the case the whole change exists for, and what makes it the
    /// right case is the **windows**. A caller is held to `signups::ALLOWED`
    /// accounts per window — and nothing ages those accounts out, so
    /// tomorrow they hold ninety-six windows' worth and every one is still a
    /// `challenge::issued()`-codes-per-window faucet at this door. A case
    /// that signed up inside one window would pass against a build whose
    /// only bound was the signup budget, which is exactly the build this is
    /// correcting: the amplification it leaves *is* the stock, and a test
    /// that cannot hold a stock cannot see it.
    ///
    /// So: a stock larger than one window's signups could make, built from
    /// one address across seven of them, then every code all of those
    /// accounts are entitled to asked for from that same address inside one
    /// window — and the assertion is **what the mail server was handed**.
    ///
    /// **The control is the next signup.** Winding the signup budget's clock
    /// back is how the windows pass, and if that had instead disabled the
    /// budget then the stock proves nothing about accumulation. So after the
    /// stock is built, one more signup from the same address inside the
    /// *current* window must still be refused: the budget is live, and a
    /// stock this size behind it can only have come from more than one
    /// window.
    ///
    /// **It is deliberately slow.** The harvest is sequential and every
    /// allowed request pays [`SAME_ANSWER_FOR`]. The setup above it is
    /// concurrent for the reason [`spend_the_code_allowance`] gives, but the
    /// harvest is the assertion, and which requests are allowed in what
    /// order is the thing being claimed.
    #[tokio::test]
    async fn a_stock_built_across_windows_buys_no_more_mail_than_one_window_allows() {
        use crate::auth::{first_signins, signups};

        let (f, sink) = selling().await;
        let attacker = somewhere_new();
        let at = |n: usize| format!("stock{n}@elsewhere.test");

        // Enough stock that, unbounded, it would buy more than the bound.
        let stock = (first_signins::ALLOWED / challenge::issued()) + signups::ALLOWED;
        let windows = stock.div_ceil(signups::ALLOWED);

        for window in 0..windows {
            // The clock moves, rather than the counter being cleared. See
            // `auth::budget::Budget::wind_back`.
            if window > 0 {
                signups::wind_back(attacker.0, signups::WINDOW);
            }
            let batch: Vec<String> = (0..signups::ALLOWED)
                .map(|n| at(window * signups::ALLOWED + n))
                .collect();
            let made = futures::future::join_all(
                batch
                    .iter()
                    .map(|who| async { signed_up_from(&f, attacker, who).await.0 }),
            )
            .await;
            for (n, status) in made.iter().enumerate() {
                assert_eq!(
                    *status,
                    axum::http::StatusCode::ACCEPTED,
                    "signup {n} of window {window} was refused, so the stock \
                     below is not the one this case is about"
                );
            }
        }

        // **The control on the premise.** The signup budget is still live
        // and still bites inside the current window, so the stock above was
        // accumulated across windows rather than handed over by a limiter
        // that had stopped working.
        let (status, _, _) = signed_up_from(&f, attacker, "one-more@elsewhere.test").await;
        assert_eq!(
            status,
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "the signup budget is not refusing anything, so winding its clock \
             back disabled it and this case proves nothing about a stock"
        );
        for n in [0, stock - 1] {
            assert!(
                f.state
                    .accounts
                    .account_at(&at(n))
                    .await
                    .expect("reading")
                    .is_some(),
                "account {n} of the stock does not exist"
            );
        }

        // The harvest: every code every account in the stock is entitled to,
        // from the one address, inside one window.
        for n in 0..stock {
            for _ in 0..challenge::issued() {
                let _ = f.ask_to_set_up_from(attacker, &at(n)).await;
            }
        }

        let bounded = first_signins::ALLOWED;
        let unbounded = stock * challenge::issued();
        assert!(
            bounded < unbounded,
            "the stock is no larger than one address's allowance at this \
             door, so there is no amplification here to close"
        );

        let delivered = everything_that_arrives(&sink, bounded).await;
        assert_eq!(
            delivered.len(),
            bounded,
            "a stock of {stock} password-less accounts, built from one address \
             across {windows} windows, bought {} emails out of this \
             deployment's relay in one window against a bound of {bounded}",
            delivered.len()
        );

        // **And the messages stop where the budget does.** The count alone
        // would hold against a build that served the last accounts of the
        // stock and refused the first ones, which is a different limit than
        // the one documented.
        let served = bounded / challenge::issued();
        for n in served..stock {
            assert!(
                !delivered.iter().any(|m| m.rcpt_to.contains(&at(n))),
                "a code reached {}, which is past the allowance",
                at(n)
            );
        }
    }

    /// **The acceptance criterion the bound is measured against**: a company
    /// that has bought twenty seats onboards its team from one office
    /// network, and nobody is refused.
    ///
    /// This is the scenario the bound is set from, and it is not an
    /// adversarial one. Firetower Cloud sells seats to teams; inviting
    /// somebody **emails** them (`api::invitations`), so twenty invitations
    /// put twenty people at this door the same afternoon, behind one
    /// address. And `challenge::open` replaces a code but still counts it,
    /// so somebody whose first message went to spam asking again is a
    /// **second email** rather than a replacement — twenty people each
    /// needing two is forty requests.
    ///
    /// A bound that refused that would trade a certainty for a risk: the
    /// company has paid, and what they would see is their colleagues unable
    /// to join. So this drives it, at two codes each.
    ///
    /// **It ends by finishing the way**, because *not refused* is not the
    /// claim that matters. A build that answered 200 and sent nothing would
    /// satisfy a case asserting only on status, so the last desk reads its
    /// code off the relay, answers it and chooses a password.
    #[tokio::test]
    async fn a_twenty_seat_organisation_onboards_from_one_office_network() {
        use crate::auth::first_signins;

        /// The seats the company bought.
        const SEATS: usize = 20;
        /// One code that went to spam, and the one they asked for next.
        const EACH: usize = 2;

        let (f, sink) = selling().await;
        let office = somewhere_new();
        let org = f.state.accounts.org().await.expect("the organisation");
        let desk = |n: usize| format!("desk{n}@westlabs.com");

        for n in 0..SEATS {
            f.state
                .accounts
                .create_invited_user(&org, &desk(n), "member")
                .await
                .expect("a colleague invited");
        }

        assert!(
            EACH <= challenge::issued(),
            "this office asks for more codes per person than one account is \
             entitled to, so it is `challenge` refusing them rather than the \
             bound under test"
        );
        for n in 0..SEATS {
            for ask in 1..=EACH {
                f.ask_to_set_up_from(office, &desk(n))
                    .await
                    .unwrap_or_else(|e| {
                        panic!(
                            "desk {n} of {SEATS} asking for code {ask} of {EACH} \
                             was refused, which is a paying customer's team \
                             unable to join: {}",
                            refusal(e)
                        )
                    });
            }
        }

        let asked = SEATS * EACH;
        assert!(
            asked <= first_signins::ALLOWED,
            "the bound is {} and this onboarding needs {asked}",
            first_signins::ALLOWED
        );
        let delivered = everything_that_arrives(&sink, asked).await;
        assert_eq!(
            delivered.len(),
            asked,
            "{SEATS} colleagues asking for {EACH} codes each from one office \
             network were handed {} messages",
            delivered.len()
        );
        for n in 0..SEATS {
            assert!(
                delivered.iter().any(|m| m.rcpt_to.contains(&desk(n))),
                "desk {n} of {SEATS} behind one network address never got a \
                 code, so the bound refuses the customer it was chosen for"
            );
        }

        // And the way finishes, on the bytes that reached the relay.
        let last = delivered
            .iter()
            .rev()
            .find(|m| m.rcpt_to.contains(&desk(SEATS - 1)))
            .expect("a code for the last desk");
        let accepted = f
            .confirm(&desk(SEATS - 1), &first_code_in(last))
            .await
            .expect("the code opens a first sign-in");
        f.choose(&accepted.setup, "a-password-of-their-own")
            .await
            .expect("a password of their own");
    }

    /// **A deployment that invites rather than sells spends nobody's
    /// allowance.**
    ///
    /// The no-regression constraint, held at the one place this change could
    /// break it, and it is a harder place than the signup budget's. That one
    /// sits behind a refusal — `signup_is_offered` answers first, so nothing
    /// is counted. This door is **offered on every installation**: it is how
    /// an invited colleague completes their account, and there is no refusal
    /// in front of it to hide behind. What makes it inert is the gate the
    /// handler puts the budget behind, `billing.is_on()`, which no
    /// self-hoster has ever set.
    ///
    /// Driven rather than argued, on
    /// `a_deployment_that_sells_nothing_spends_nobodys_allowance`'s model:
    /// one address asks well past the allowance while the deployment sells
    /// nothing, every call is answered the ordinary way, and the moment
    /// billing is turned on the allowance is still whole. A budget consulted
    /// in front of that gate would have eaten it on calls that are the
    /// invitation path working normally.
    #[tokio::test]
    async fn a_deployment_that_invites_rather_than_sells_spends_nobodys_allowance() {
        use crate::auth::first_signins;

        let (mut f, _sink) = selling().await;
        let selling_again = std::mem::take(&mut f.state.billing);
        assert!(
            !f.state.billing.is_on(),
            "billing is still on, so this is not the self-hosted case"
        );
        assert!(
            f.modes().await.contains(&"code+password"),
            "the invitation path is not offered here, so every call below is \
             a test of NO_FIRST_SIGNIN_HERE"
        );

        let office = somewhere_new();
        let past_it = first_signins::ALLOWED + 3;
        let answers = futures::future::join_all(
            (0..past_it).map(|_| asked_to_set_up_from(&f, office, "sam@westlabs.com")),
        )
        .await;
        for (n, (status, body)) in answers.iter().enumerate() {
            assert_eq!(
                *status,
                axum::http::StatusCode::OK,
                "call {n} of {past_it} on a deployment that sells nothing was \
                 answered by the budget rather than by the invitation path: {}",
                String::from_utf8_lossy(body)
            );
        }

        f.state.billing = selling_again;
        let (status, body) = asked_to_set_up_from(&f, office, "sam@westlabs.com").await;
        assert_eq!(
            status,
            axum::http::StatusCode::OK,
            "the allowance was spent while this deployment sold nothing, so a \
             self-hoster's invitations are being counted: {}",
            String::from_utf8_lossy(&body)
        );
    }

    /// The allowance, the refusal past it, and the window that ends it.
    ///
    /// **A wait and not a door closing**, which is the standard `signups`
    /// set and this has to match: nothing is remembered past the window, no
    /// account is marked, no administrator has to be asked, and a refusal
    /// does not push the window out — so somebody who keeps pressing is not
    /// punished for it. The last two parts are what hold that. The refusals
    /// run first, and then the window is wound into the past and the same
    /// address asks again: a build that moved the window on every refusal
    /// would still be refusing it.
    #[tokio::test]
    async fn an_address_gets_the_code_allowance_and_then_is_asked_to_wait() {
        use crate::auth::first_signins;

        let (f, _sink) = selling().await;
        let caller = somewhere_new();

        spend_the_code_allowance(&f, caller, first_signins::ALLOWED).await;

        let (status, body) = asked_to_set_up_from(&f, caller, "nobody@elsewhere.test").await;
        assert_eq!(
            status,
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "codes that sent nothing cost nothing, so a caller can ask an \
             unlimited number of times and read off which addresses have an \
             account waiting"
        );
        let (code, message) = refusal_read_back(&body);
        assert_eq!(code, "TooManyFirstCodes");
        assert_eq!(message, copy::too_many_first_codes(first_signins::WINDOW));

        // **The control: it is a key and not a counter.** Without this, a
        // build that shut the invitation path for everybody at the request
        // past the allowance passes everything above.
        let (status, _) = asked_to_set_up_from(&f, somewhere_new(), "nobody@elsewhere.test").await;
        assert_eq!(
            status,
            axum::http::StatusCode::OK,
            "one address running out shut the invitation path for everybody \
             else"
        );

        // **Pressing it again does not push the window out**, which is the
        // whole difference between a wait and a lockout. Half the window
        // passes, the caller presses again and is refused, and the second
        // half passes.
        //
        // **The two halves are what make this able to fail**, and the first
        // draft could not: winding the whole window back lets a caller in
        // whether or not the refusal moved their window, so the assertion
        // was decorative and a mutation run proved it. Split, a build that
        // restarts the window on a refusal is still refusing at the end of
        // it — the office that keeps pressing worse off than the attacker
        // who waits — while the one that does not lets them in on time.
        first_signins::wind_back(caller.0, first_signins::WINDOW / 2);
        let (status, _) = asked_to_set_up_from(&f, caller, "nobody@elsewhere.test").await;
        assert_eq!(
            status,
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "half a window in and the allowance was already back, so the \
             second half below proves nothing"
        );

        first_signins::wind_back(caller.0, first_signins::WINDOW / 2);
        let (status, _) = asked_to_set_up_from(&f, caller, "nobody@elsewhere.test").await;
        assert_eq!(
            status,
            axum::http::StatusCode::OK,
            "a refusal inside the window pushed the window out, so somebody \
             who keeps pressing is never let back in"
        );
    }

    /// **Being over the allowance says nothing about the address.**
    ///
    /// The question to ask of any answer on this endpoint that is not the
    /// uniform 200. Over the budget, the three classes `first_signin` exists
    /// to make indistinguishable — no account, an account with no password,
    /// an account with a password — are compared on status and body bytes
    /// again.
    #[tokio::test]
    async fn being_over_the_code_allowance_says_the_same_thing_about_every_address() {
        use crate::auth::first_signins;

        let (f, _sink) = selling().await;
        let caller = somewhere_new();

        let org = f.state.accounts.org().await.expect("the organisation");
        f.state
            .accounts
            .create_invited_user(&org, "sam@westlabs.com", "member")
            .await
            .expect("somebody invited");

        spend_the_code_allowance(&f, caller, first_signins::ALLOWED).await;

        let mut answers = Vec::new();
        for (address, what) in [
            ("nobody@westlabs.com", "an address with no account"),
            (
                "sam@westlabs.com",
                "an account that has never had a password",
            ),
            ("dan@westlabs.com", "an account that has a password"),
        ] {
            let (status, body) = asked_to_set_up_from(&f, caller, address).await;
            assert_eq!(
                status,
                axum::http::StatusCode::TOO_MANY_REQUESTS,
                "{what} was answered past the allowance, so the refusal is not \
                 about the caller after all"
            );
            answers.push((what, status, body));
        }

        let (first_what, first_status, first_body) = &answers[0];
        for (what, status, body) in &answers[1..] {
            assert_eq!(status, first_status, "{what} differs from {first_what}");
            assert_eq!(body, first_body, "{what} differs from {first_what}");
        }
    }

    /* ── Signing in with a code and nothing else ───────────────────── */

    /// A deployment configured the way Firetower Cloud is: the two
    /// passwordless ways standing, a proved relay, and organisations for
    /// sale.
    ///
    /// **Permitted through the stored policy rather than through
    /// `FIRETOWER_AUTH_METHODS`**, which is how the cloud is actually
    /// turned on: narrowing the operator's ceiling is a container restart
    /// and an administrator's opinion is not. It also keeps `password`
    /// standing beside them, which is the shape the deployment runs in.
    async fn signing_in_with_a_code() -> (Fixture, Sink) {
        let sink = Sink::open().await;
        let f = fixture().await;
        f.sends_through(&sink).await;
        f.change(ChangeSignInPolicy {
            permit: vec![Way::Code],
            ..Default::default()
        })
        .await
        .expect("an administrator permits the way");

        assert!(
            f.modes().await.contains(&"code"),
            "the fixture has to actually offer the way, or nothing below is \
             testing one"
        );
        (f, sink)
    }

    /// Ask for a code, from a fresh network address every time.
    ///
    /// `somewhere_new` for `ask_to_set_up`'s reason: `auth::first_signins`
    /// keeps one map for the whole program, and this endpoint spends the
    /// same budget, so an address reused between two cases is one case
    /// spending another's allowance.
    async fn ask_for_a_code(f: &Fixture, email: &str) -> ApiResult<CodeOnItsWay> {
        code_signin(
            State(f.state.clone()),
            somewhere_new(),
            Json(CodeSignIn {
                email: email.into(),
            }),
        )
        .await
        .map(|Json(it)| it)
    }

    async fn answer_a_code(f: &Fixture, email: &str, code: &str) -> ApiResult<SignedIn> {
        answer_code_signin(
            State(f.state.clone()),
            Default::default(),
            Json(CodeSignInAnswer {
                email: email.into(),
                code: code.into(),
            }),
        )
        .await
        .map(|Json(it)| it)
    }

    /// **The whole way in, end to end, on the bytes that reached a mail
    /// server** — for an account that already exists and already has a
    /// password.
    ///
    /// That last clause is the difference from `code+password` and is the
    /// whole of what `Way::Code` is: `account_without_a_password_at` would
    /// find nothing for this account, and this door finds it.
    #[tokio::test]
    async fn an_account_with_a_password_signs_in_with_a_code_alone() {
        let (f, sink) = signing_in_with_a_code().await;

        ask_for_a_code(&f, "ana@westlabs.com")
            .await
            .expect("asking is never refused");

        let delivered = sink.only_settled().await;
        assert_eq!(delivered.rcpt_to, vec!["ana@westlabs.com".to_string()]);
        let code = first_code_in(&delivered);

        let signed_in = answer_a_code(&f, "ana@westlabs.com", &code)
            .await
            .expect("the code that was emailed");
        assert_eq!(signed_in.user.username, "ana");
        assert!(!signed_in.token.is_empty());

        // **The password was never involved and still works.** This way
        // does not replace a credential, it stands beside one.
        f.sign_in("ana", &f.member_password)
            .await
            .expect("the password is untouched");

        // And the address comes out proven, because a code that came back
        // out of a mailbox is what `Way::proves_email` is about.
        let ana = f.user(&signed_in.user.id).await;
        assert!(
            ana.email_proven,
            "a code that reached the mailbox and came back did not prove it"
        );
    }

    /// **The message says what this code is actually worth**, which is
    /// neither of the two sentences already in `mail::copy`.
    ///
    /// Reusing `first_signin_code` was the obvious thing and would have
    /// been false in its most important line: *entering it confirms this
    /// address and lets you choose your password*, sent to somebody who is
    /// about to be signed in and never asked for a password. Reusing
    /// `sign_in_code` is false the other way — *somebody else has your
    /// password* is the right warning for a code that only goes out after
    /// one matched, and here anybody who knows an address can cause a
    /// send.
    ///
    /// **Read off the bytes that reached a mail server**, which is what
    /// the sink is for: a test that asked `mail::copy` directly could not
    /// notice the handler calling the wrong function, and the handler
    /// calling the wrong function is exactly what this is about.
    #[tokio::test]
    async fn the_message_a_code_arrives_in_promises_no_password() {
        let (f, sink) = signing_in_with_a_code().await;
        ask_for_a_code(&f, "ana@westlabs.com").await.expect("asked");
        let delivered = sink.only_settled().await;

        // What it must not say, and each is a real sentence from one of
        // the two neighbouring messages.
        let unwrapped = delivered.body().replace("=\n", "").replace("=\r\n", "");
        assert!(
            !unwrapped.contains("choose your password"),
            "the set-up message went out on a way that sets no password: {unwrapped}"
        );
        assert!(
            !unwrapped.contains("somebody else has your password"),
            "a code anybody can ask for was sent with the warning that \
             belongs to one that follows a password: {unwrapped}"
        );

        // **Soft line breaks taken out first.** The body is
        // quoted-printable, so the relay sees a sentence this long split
        // across two lines by an `=` — and a `carries` against the raw
        // bytes passes or fails on where the wrap happened to land rather
        // than on what was written. The existing cases get away with
        // `carries` because their phrases are short.
        let read = unwrapped;
        assert!(read.contains("works once"), "{read}");
        assert!(
            read.contains("Nothing happens without the code"),
            "the one warning that is true on a door anybody can trigger: {read}"
        );

        // **And the digits are not in the subject**, which is
        // `first_signin_code`'s rule and is worth more here: that code
        // opens a password form and this one opens a session.
        let subject = delivered.header("Subject").expect("a subject line");
        assert!(
            !subject.chars().any(|c| c.is_ascii_digit()),
            "the whole credential is in the subject, which travels to lock \
             screens and relay logs: {subject}"
        );
        assert!(subject.contains("Sign-in code"), "{subject}");

        // The control: the code is in the message somewhere, or every
        // assertion above is about an email nobody can use.
        assert_eq!(first_code_in(&delivered).len(), 8);
    }

    /// **A wrong code does not sign anybody in**, which is the control the
    /// case above is worth nothing without.
    #[tokio::test]
    async fn a_code_that_is_not_the_one_sent_signs_nobody_in() {
        let (f, sink) = signing_in_with_a_code().await;
        ask_for_a_code(&f, "ana@westlabs.com").await.expect("asked");
        let code = first_code_in(&sink.only_settled().await);

        let wrong: String = code
            .chars()
            .map(|c| if c == '0' { '1' } else { '0' })
            .collect();
        assert_ne!(wrong, code);

        let refused = answer_a_code(&f, "ana@westlabs.com", &wrong)
            .await
            .expect_err("eight digits that were not the eight sent");
        assert_eq!(refused.message, copy::NOT_THE_CODE);

        // And the real one still works afterwards, so the refusal above is
        // about the digits rather than about the attempt being over.
        answer_a_code(&f, "ana@westlabs.com", &code)
            .await
            .expect("the code that was sent");
    }

    /// **An address with no account gets one**, which is the self-serve
    /// half the owner asked for.
    ///
    /// The account arrives with no password and **no organisation**, which
    /// is `create_signup_user`'s model unchanged: the session opens, and
    /// what they can do with it is nothing until they buy an organisation
    /// or are invited to one. `Gate`'s no-organisation door is where they
    /// land.
    #[tokio::test]
    async fn an_address_nobody_knows_gets_an_account_and_a_code() {
        let (f, sink) = signing_in_with_a_code().await;
        // Selling organisations, which is what makes this door a signup —
        // see `who_to_send_to`.
        let f = Fixture {
            state: AppState {
                billing: crate::billing::Billing::at("https://cloud.test/buy"),
                ..f.state.clone()
            },
            ..f
        };

        assert!(
            f.state
                .accounts
                .account_at("stranger@acme.test")
                .await
                .expect("reading")
                .is_none(),
            "the premise: nobody is at this address yet"
        );

        ask_for_a_code(&f, "stranger@acme.test")
            .await
            .expect("asking is never refused");

        let code = first_code_in(&sink.only_settled().await);
        let signed_in = answer_a_code(&f, "stranger@acme.test", &code)
            .await
            .expect("the code that was emailed");

        // **An identity and nothing else.** No membership, so every request
        // this session makes resolves to no organisation and
        // `api::access::acting_in` refuses it. That is the state the account
        // is in until somebody gives them one, and widening it is not this
        // ticket.
        let home = f
            .state
            .accounts
            .home_org(&signed_in.user.id)
            .await
            .expect("reading");
        assert!(
            home.is_none(),
            "a brand-new account was given an organisation, which is a far \
             wider door than the one that was asked for"
        );
    }

    /// **A deployment that sells nothing makes no accounts**, which is the
    /// narrowing worth checking rather than taking.
    ///
    /// A self-hoster who deliberately permits `code` gets passwordless
    /// sign-in for the accounts they already have. They do not get a public
    /// account factory, and `billing.is_on()` — `signup_is_offered`'s own
    /// condition — is the one line that decides it.
    #[tokio::test]
    async fn a_deployment_that_sells_nothing_makes_no_account_for_a_stranger() {
        let (f, sink) = signing_in_with_a_code().await;
        assert!(!f.state.billing.is_on(), "the premise");

        ask_for_a_code(&f, "stranger@acme.test")
            .await
            .expect("the answer is the same answer");

        assert!(
            f.state
                .accounts
                .account_at("stranger@acme.test")
                .await
                .expect("reading")
                .is_none(),
            "an installation that sells nothing minted an account from an \
             unauthenticated request"
        );
        assert!(
            sink.delivered().is_empty(),
            "and sent mail to an address it has no account for"
        );

        // **The control.** An address it *does* know is answered the same
        // way and does get a code, so the assertion above is about creating
        // accounts rather than about the door being shut.
        ask_for_a_code(&f, "ana@westlabs.com").await.expect("asked");
        assert_eq!(
            sink.only_settled().await.rcpt_to,
            vec!["ana@westlabs.com".to_string()]
        );
    }

    /// **The same answer for an address it knows, one it does not, and one
    /// whose account is switched off.**
    ///
    /// `auth/copy.rs` argues this at length and the server already holds
    /// the line on two neighbouring doors. This one has a third thing to
    /// hide — on a deployment that signs people up it *creates* an account
    /// for an address it has never seen — so a body or a status that varied
    /// would say which addresses were already here.
    #[tokio::test]
    async fn asking_for_a_code_answers_the_same_way_whatever_it_finds() {
        let (f, _sink) = signing_in_with_a_code().await;

        // The member rather than the administrator: `set_disabled` refuses
        // to switch off the only administrator, which is a different guard
        // and is not the one being tested here.
        let ana = f.member.user.clone().expect("the member");
        f.state
            .accounts
            .set_disabled(&f.org, &ana.id, true)
            .await
            .expect("an account somebody switched off");

        // **Timed, on `signup_answers_the_same_way_whatever_it_finds`'s
        // model.** An identical body is half the claim. The other half is
        // that a caller with a stopwatch cannot tell the three apart, and
        // it is the half that was nearly lost: `who_to_send_to` attempts
        // the insert **before** the read for exactly this reason, because
        // read-then-insert-on-a-miss costs one `SELECT` for an address
        // that is somebody's and a `SELECT` plus a transaction plus a
        // second `SELECT` for one that is not.
        //
        // Asserted as *the floor was applied* rather than as *these three
        // durations are equal*, which is the only form of it that is not
        // flaky on a shared runner.
        let mut answers = Vec::new();
        for (address, what) in [
            ("dan@westlabs.com", "an address with an account"),
            ("nobody@acme.test", "an address with none"),
            ("ana@westlabs.com", "an account switched off"),
        ] {
            let began = std::time::Instant::now();
            let answer = ask_for_a_code(&f, address).await.expect("never refused");
            let took = began.elapsed();
            assert!(
                took >= SAME_ANSWER_FOR,
                "{what} was answered in {took:?}, inside the envelope of \
                 {SAME_ANSWER_FOR:?} — a caller with a stopwatch can tell \
                 it from the others"
            );
            answers.push(answer);
        }
        let (known, unknown, shut) = (&answers[0], &answers[1], &answers[2]);

        assert_eq!(known.expires_in_seconds, unknown.expires_in_seconds);
        assert_eq!(known.expires_in_seconds, shut.expires_in_seconds);
        assert_eq!(
            known.expires_in_seconds,
            challenge::good_for().as_secs(),
            "the figure is `challenge.rs`'s rather than one this path chose, \
             so it cannot vary with what was found"
        );

        // And answering is refused identically for all three, which is the
        // half a body comparison does not reach.
        for address in ["nobody@acme.test", "ana@westlabs.com"] {
            let refused = answer_a_code(&f, address, "12345678")
                .await
                .expect_err("nothing to answer");
            assert_eq!(refused.message, copy::NOT_THE_CODE, "{address}");
        }
    }

    /// **The insert is attempted before the read, which is what makes the
    /// two answers the same work.**
    ///
    /// ## Why this is a source check and not a measurement
    ///
    /// `asking_for_a_code_answers_the_same_way_whatever_it_finds` times
    /// the three cases, and what it holds is that **the envelope was
    /// applied** — `took >= SAME_ANSWER_FOR` — which is true in the broken
    /// shape too, because the floor is applied either way. It cannot see
    /// the thing that was wrong.
    ///
    /// Measuring the difference directly is the obvious alternative and is
    /// worse than nothing here: the gap between one `SELECT` and a
    /// transaction is tens of microseconds on a local database, far under
    /// the 250ms floor, so a test comparing two durations would pass on
    /// this machine and on CI **and still be passing on the day a slow
    /// database widened the gap past the floor in production.** A green
    /// signal over a condition the test cannot reach is this repository's
    /// defining defect, and a timing test on a fast machine is the purest
    /// form of it.
    ///
    /// So the property is held where it is decided: the order of two
    /// statements. `the_domain_list_gates_google_and_nothing_else` makes
    /// the same call one function along, and for the same reason — some
    /// claims are about the shape of the code and cannot be observed from
    /// outside it.
    ///
    /// ## What the order buys
    ///
    /// Read-first costs one indexed `SELECT` for an address that already
    /// has an account, and that `SELECT` plus a transaction plus a second
    /// `SELECT` for one that does not. Insert-first costs a transaction
    /// that rolls back plus a `SELECT`, or a transaction that commits plus
    /// a `SELECT` — the same work, which is why `api::auth::signup` is
    /// uniform and is the shape this follows.
    #[test]
    fn a_code_is_asked_for_in_an_order_that_tells_nobody_what_was_found() {
        let source = include_str!("auth.rs");
        let (shipped, _suite) = source
            .split_once("\nmod tests {")
            .expect("this file has a test module");
        let body = shipped
            .split_once("async fn who_to_send_to(")
            .expect("the function is still here")
            .1
            .split_once("\n}\n")
            .expect("and it ends")
            .0;

        let insert = body
            .find("create_signup_user(")
            .expect("the create is still here");
        let read = body
            .find("account_a_code_may_sign_in(")
            .expect("the read is still here");

        assert!(
            insert < read,
            "the read comes first, so an address that already has an \
             account costs one SELECT and one that does not costs a SELECT, \
             a transaction and a second SELECT — a difference a caller can \
             measure once it exceeds the {SAME_ANSWER_FOR:?} floor, on the \
             one endpoint whose design is to say nothing about what it \
             found"
        );

        // **The control.** Both `find`s returning `Some` is what makes the
        // comparison mean anything, and both are asserted above — but a
        // body that had been reduced to one of them would still pass that,
        // so the count is stated: one of each, and no second read tucked
        // in front.
        assert_eq!(body.matches("create_signup_user(").count(), 1);
        assert_eq!(body.matches("account_a_code_may_sign_in(").count(), 1);
    }

    /// **A self-hosted installation sees nothing of this**, which is the
    /// hardest standing constraint on the release.
    ///
    /// The `policy` module holds that `code` does not *stand* where nobody
    /// asked for it. This holds the consequence at the door: the two
    /// endpoints refuse, `/bootstrap` does not name the way, and what it
    /// does name is exactly what it named before.
    ///
    /// **Both halves are needed.** A policy that never stands the way and a
    /// handler that serves it anyway is an unadvertised public endpoint; a
    /// handler that refuses and a policy that stands the way is a page
    /// nobody can finish.
    #[tokio::test]
    async fn a_self_hosted_installation_cannot_reach_the_code_door() {
        // An ordinary installation with a working relay, which is the one
        // that has the most of this release available to it.
        let sink = Sink::open().await;
        let f = fixture().await;
        f.sends_through(&sink).await;

        assert_eq!(
            f.bootstrap_modes().await,
            vec!["password".to_string(), "code+password".to_string()],
            "what a self-hoster is offered has changed"
        );
        assert!(
            !f.modes().await.contains(&"code"),
            "a bare code is standing on an installation nobody configured \
             for one"
        );
        assert!(!f.modes().await.contains(&"google"));

        // The door itself, which is the half `policy` cannot assert.
        for address in ["ana@westlabs.com", "stranger@acme.test"] {
            let refused = ask_for_a_code(&f, address)
                .await
                .expect_err("this deployment does not sign in with a code");
            assert_eq!(refused.message, copy::NO_CODE_SIGNIN_HERE, "{address}");

            let refused = answer_a_code(&f, address, "12345678")
                .await
                .expect_err("nor answer one");
            assert_eq!(refused.message, copy::NO_CODE_SIGNIN_HERE, "{address}");
        }

        // **Nothing was created and nothing was sent**, which is the
        // consequence that matters rather than the status code.
        assert!(f
            .state
            .accounts
            .account_at("stranger@acme.test")
            .await
            .expect("reading")
            .is_none());
        assert!(sink.delivered().is_empty());

        // Google is refused too, and for the other reason: no client.
        let refused = start_google(State(f.state.clone()), Json(StartGoogle::default()))
            .await
            .expect_err("no application is registered here");
        assert_eq!(refused.message, copy::NO_GOOGLE_HERE);

        // **The control, and the whole test is decoration without it.**
        // Every assertion above passes against a build where `Way::Code`
        // was never written. The same fixture, with an administrator who
        // asked for it, has to reach the door.
        let (asked, _) = signing_in_with_a_code().await;
        assert!(asked.modes().await.contains(&"code"));
        ask_for_a_code(&asked, "ana@westlabs.com")
            .await
            .expect("an installation that asked for it can walk it");
    }

    /// **What `/bootstrap` advertises and what the door accepts are one
    /// list**, driven through the fallback state where they are most
    /// likely to come apart.
    ///
    /// ## What this does not claim, because a mutation run said so
    ///
    /// The two gates were first written as `ways().contains(w) &&
    /// w.completable(there)` and changed to [`SignIn::offers`] on the
    /// argument that the first is a different question from the one
    /// `/bootstrap` answers. **Reverting that change leaves this test
    /// green**, and the honest reading of that is that the argument was
    /// wrong rather than that the test is weak: the two agree in every
    /// state reachable today, because `effective` has a fallback to the
    /// ceiling of its own and `ways_offered` is `effective` filtered.
    ///
    /// So the change is a refactor — **one source of truth for *what is
    /// offered*** — and not a bug fix, and it is written down that way
    /// rather than left reading as one. What the test holds is the
    /// property itself, which is worth holding whichever expression is
    /// behind it: a way `/bootstrap` names is a way the door accepts. The
    /// day those two expressions diverge, this is what notices.
    ///
    /// The state is the one `ways_offered`'s fallback exists for — nothing
    /// standing, the ceiling advertised instead — and it is reached the
    /// only way it can be, which is the next comment down.
    #[tokio::test]
    async fn the_door_accepts_exactly_what_bootstrap_advertises() {
        let sink = Sink::open().await;
        let f = with_policy(crate::auth::Policy::permitting(&[Way::Code])).await;
        f.sends_through(&sink).await;

        // **Written through `SignIn::apply` rather than through the
        // handler, and that is the point rather than a shortcut.** The
        // write path validates against `policy::standing`, which has no
        // last-resort fallback precisely so that an administrator cannot
        // *create* a door onto nothing — `change_sign_in_policy` refuses
        // this with `NO_WAY_IN`. The state is still reachable: an operator
        // narrowing `FIRETOWER_AUTH_METHODS` under a running process gets
        // there with no handler involved, which is the case
        // `ways_offered`'s fallback exists for and is what this is
        // reproducing.
        f.state
            .sign_in
            .apply(
                &Change {
                    forbid: vec![Way::Code],
                    ..Default::default()
                },
                None,
            )
            .await
            .expect("the state an operator can reach without a handler");

        let advertised = f.bootstrap_modes().await;
        assert!(
            advertised.contains(&"code".to_string()),
            "the premise: the fallback is advertising a way nothing stands. \
             Got {advertised:?}"
        );

        // **And the door behind it opens.** Written as the narrower check,
        // this is the line that fails.
        ask_for_a_code(&f, "ana@westlabs.com")
            .await
            .expect("a way /bootstrap names has to be one the door accepts");

        // The control: on a deployment that advertises no code, it refuses.
        let plain = fixture().await;
        plain.sends_through(&Sink::open().await).await;
        assert!(!plain.bootstrap_modes().await.contains(&"code".to_string()));
        ask_for_a_code(&plain, "ana@westlabs.com")
            .await
            .expect_err("and a way it does not name is not accepted");
    }

    /// **The password way is untouched by any of it**, on the deployment
    /// that has both standing.
    ///
    /// The worry this is written for is not hypothetical: `Way::Code` is a
    /// session from a mailbox, and the shortest way to implement it badly
    /// is a shared helper on the way to `open_session` that starts
    /// deciding things for `password` too.
    #[tokio::test]
    async fn permitting_a_code_changes_nothing_about_the_password() {
        let (f, _sink) = signing_in_with_a_code().await;

        f.sign_in("ana", &f.member_password)
            .await
            .expect("a password still signs somebody in");
        f.sign_in("ana", "not-the-password")
            .await
            .expect_err("and a wrong one still does not");

        assert!(
            f.modes().await.contains(&"password"),
            "permitting one way forbade another"
        );
    }
}
