//! Signing in, signing out, replacing a password, and changing your own email.
//!
//! `auth` rather than `sessions`: a session in Firetower is an agent working on
//! a branch, and two meanings for one noun in one API is how somebody calls the
//! wrong endpoint.

use super::{ApiError, ApiResult, ErrorCode};
use crate::accounts::User;
use crate::auth::policy::{standing, Change, Reachable, Step, Way, METHODS_ENV};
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
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Me {
    pub user: User,
    /// Absent until setting up has finished.
    pub organization: Option<crate::accounts::Organization>,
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

    let Some(user) = state
        .accounts
        .authenticate(&username, &credentials.password)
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
    let token = state.accounts.open_session(&user.id).await?;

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
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<Me>> {
    let user = principal
        .user
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;

    Ok(Json(Me {
        user,
        organization: state.accounts.organization().await?,
    }))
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
    let user = principal
        .user
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;

    if state
        .accounts
        .authenticate(&user.username, &request.current)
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
        .set_password(&user.id, &request.new)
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
    let user = principal
        .user
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;
    let user = state
        .accounts
        .set_email(&user.id, &request.email)
        .await
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?;
    tracing::info!(user = %user.username, "own email changed");
    Ok(Json(user))
}

// ── Sign-in policy ────────────────────────────────────────────────────────
//
// Which ways in this organisation permits. The `Sign-in` Organisation pane is
// the one thing that calls these, and `crate::auth::policy` is where the rule
// they enforce is written.

/// Every refusal these two handlers can give, in one place.
///
/// Together rather than spelt at each `return`, so they can be read and
/// replaced as a set. They reach a person: the pane puts them under the
/// control that was refused.
mod refused {
    use super::*;

    pub fn not_an_administrator() -> ApiError {
        ApiError::new(
            ErrorCode::Forbidden,
            "only an administrator can change how people sign in",
        )
    }

    /// A way in the operator's allowlist does not contain.
    ///
    /// **Leads with what would work**, then says who can change the rest.
    /// The first draft opened with the variable name, at a reader who may have
    /// no shell and nobody to ask; this one gives them the live permitted list
    /// first, names the **role** as well as the variable so somebody who
    /// cannot act knows who can, and leaves the mechanism last where a reader
    /// who does not need it can stop early.
    ///
    /// The list is in `Way::EVERY`'s order, which is the order the pane,
    /// `/bootstrap`, the start-up log and the stored row all use. One string
    /// sorting differently would be the only place in the feature where the
    /// ways appear in another order.
    pub fn not_permitted_here(refused: Way, permitted: &[Way]) -> ApiError {
        ApiError::new(
            ErrorCode::InvalidRequest,
            format!(
                "{} is not permitted on this deployment. It permits {}. \
                 An operator sets that in {METHODS_ENV}.",
                refused.name(),
                and_then(permitted)
            ),
        )
    }

    /// A policy with nothing left standing.
    ///
    /// **The consequence before the remedy**, which is the entire reason this
    /// refusal exists: the person reading it is one request away from locking
    /// themselves out, and *including you* is what makes that land.
    pub fn no_way_in() -> ApiError {
        ApiError::new(
            ErrorCode::InvalidRequest,
            "that would leave nobody a way to sign in, including you. Permit at least one.",
        )
    }

    /// Everything permitted needs something this deployment has not got.
    ///
    /// Names the way and the missing thing, because "that will not work" with
    /// neither is a refusal somebody can only guess their way out of. The
    /// first blocked step rather than all of them: a way is walked in order,
    /// so the first thing they would hit is the thing to fix.
    pub fn nothing_usable(blocked: &[(Way, Step)]) -> ApiError {
        let said = blocked
            .iter()
            .filter_map(|(way, step)| {
                step.needs()
                    .map(|needs| format!("{} needs {needs}", way.name()))
            })
            .collect::<Vec<_>>()
            .join("; ");
        ApiError::new(
            ErrorCode::InvalidRequest,
            format!("{said}. Permit a way that works, or set that up first."),
        )
    }

    /// One way, permitted and forbidden in the same breath.
    pub fn both_ways(way: Way) -> ApiError {
        ApiError::new(
            ErrorCode::InvalidRequest,
            format!(
                "{} is both permitted and forbidden here. Say one.",
                way.name()
            ),
        )
    }

    pub fn not_a_domain(value: &str) -> ApiError {
        ApiError::new(
            ErrorCode::InvalidRequest,
            format!("{value} is not a domain"),
        )
    }
}

/// How people sign in here, for the pane that changes it.
///
/// **Four fields and four different questions**, and they are reported apart
/// because the pane needs all four and conflating any two of them is how the
/// defect QA found happened. The field that used to be called `permitted` was
/// the *operator's* ceiling while `chosen` was the administrator's — one word
/// for two ideas, in a payload where telling them apart is the whole job.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SignInPolicy {
    /// What is accepted right now, and the same list `/bootstrap` reports
    /// before it drops what cannot be completed.
    ///
    /// Read, never written. The pane draws each row's state from this.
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
    /// `None` means they named nothing, so every way is available and the pane
    /// says nothing about a floor. `Some` is what makes it draw *Not on its
    /// own* and leave the forbidden options **out** rather than greyed —
    /// `docs/which-surface.md`'s convention, and the handler enforces it
    /// either way because that document is explicit that the surface rule is
    /// not a security boundary.
    pub allowlist: Option<Vec<Way>>,
    pub require_proven_email: bool,
    pub google_domains: Vec<String>,
}

/// What an administrator is changing. **A change, not a replacement.**
///
/// A whole-set `PUT` is what this replaces, and it was dangerous by
/// construction rather than by accident: the pane is shown the *effective*
/// policy, so writing a whole set back folded the operator's allowlist into
/// storage. QA reproduced it — toggling Google on a narrowed deployment
/// deleted `password` from the stored row, invisibly, until the variable left
/// the container.
///
/// **There is no field here for a whole set**, so a client that cannot see a
/// way has no way to touch it. Correcting the pane would have fixed one
/// screen; this fixes the shape, and the next pane that filters its list for
/// any other reason cannot reintroduce it.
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
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<SignInPolicy>> {
    // **Administrators only, and there is no reduced shape for a member.**
    // `organisation.ts` makes the argument for the pane — "there is no reduced
    // version of *how signing in is configured* that is safe and useful" — and
    // this is that argument on the endpoint, where it is the one that counts.
    // What a member may know about the door is what `/bootstrap` already tells
    // anybody who can reach the port: which ways in exist, and nothing about
    // who may join by Google or what this organisation requires.
    administrator(&principal)?;

    Ok(Json(said(&state).await))
}

/// The policy, as both handlers report it.
///
/// One function rather than the same five fields built twice, which is how a
/// read and a write come to disagree about what they are describing.
async fn said(state: &AppState) -> SignInPolicy {
    let stored = state.policy.stored().await;
    SignInPolicy {
        effective: state.policy.ways().await,
        permitted: stored.permitted.to_vec(),
        forbidden: stored.forbidden.to_vec(),
        allowlist: state.policy.floor().allowed().map(<[Way]>::to_vec),
        require_proven_email: stored.require_proven_email,
        google_domains: stored.google_domains.to_vec(),
    }
}

#[utoipa::path(
    patch, path = "/api/v1/auth/policy", tag = "auth",
    request_body = ChangeSignInPolicy,
    responses(
        (status = 200, body = SignInPolicy),
        (status = 400, body = ApiError, description = "No way in, or one the operator forbids"),
        (status = 403, body = ApiError, description = "Not an administrator"),
    ),
)]
pub(super) async fn change_sign_in_policy(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<ChangeSignInPolicy>,
) -> ApiResult<Json<SignInPolicy>> {
    let who = administrator(&principal)?;

    // Saying both about one way is not a change, it is two contradictory
    // changes. Refused rather than resolved by an order nobody can see.
    if let Some(both) = body.permit.iter().find(|w| body.forbid.contains(w)) {
        return Err(refused::both_ways(*both));
    }

    // **D3. Enforced here, not by the pane.** `docs/which-surface.md` is
    // explicit that the surface rule "is not a security boundary" — a screen
    // that does not draw a control does not stop anybody calling the
    // endpoint — so a crafted request asking to permit a way the operator
    // forbids is refused by exactly this check, and gets exactly the message
    // the pane would have been given.
    //
    // **Only what is being newly permitted is checked.** A stored row may
    // legitimately hold a way the allowlist now forbids — that is the whole
    // point of never folding the floor into storage — so checking the result
    // instead would make a narrowed deployment's policy unchangeable until
    // somebody noticed why.
    if let Some(allowed) = state.policy.floor().allowed() {
        if let Some(refused) = body.permit.iter().find(|w| !allowed.contains(w)) {
            return Err(refused::not_permitted_here(*refused, allowed));
        }
    }

    // What the change would make of the row, built with the same function that
    // will write it, so what is refused and what is stored cannot differ.
    let next = state.policy.stored().await.with(&Change {
        permit: body.permit.clone(),
        forbid: body.forbid.clone(),
        require_proven_email: body.require_proven_email,
        google_domains: body.google_domains.clone(),
    });
    // **`standing`, not `effective`.** `effective` has a last-resort fallback
    // so that an operator cannot brick a running container by tightening the
    // allowlist; checking against it here would let somebody forbid every way
    // in, be told it was fine, and have the fallback silently un-forbid them.
    // A locked door is refused where it is created.
    let would_be = standing(state.policy.floor(), &next);

    // **D6.** A policy with no way in is a locked door, and this endpoint is
    // reachable by the one person who would then be unable to get back in and
    // undo it. Checked against the result rather than the request, because a
    // change that names one way can still leave nothing standing.
    if would_be.is_empty() {
        return Err(refused::no_way_in());
    }

    // **D6's other half, and the word the criterion uses is "usable".** A
    // policy whose every way needs something this deployment has not got is
    // as locked a door as an empty one: permitting only Google on a build with
    // no Google client shuts everybody out, including whoever just did it.
    //
    // **Every way, not any.** A self-hoster who permits a password *and* turns
    // the code on before configuring mail is not refused — the password still
    // works, and the code becomes available when mail does. That is `spec.md`
    // §4's self-hosted row, and refusing it would make turning the sequence on
    // a thing you can only do in the right order.
    let there = Reachable::of(&state).await;
    let blocked: Vec<(Way, Step)> = would_be
        .iter()
        .filter_map(|w| w.blocked_by(&there).map(|s| (*w, s)))
        .collect();
    if blocked.len() == would_be.len() {
        return Err(refused::nothing_usable(&blocked));
    }

    let google_domains = match &body.google_domains {
        Some(domains) => Some(domains_of(domains)?),
        None => None,
    };

    state
        .policy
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
        "sign-in policy changed"
    );
    Ok(Json(now))
}

/// A list, in the English the copy table uses: *a*, *a and b*, *a, b and c*.
///
/// Lower-case names throughout, which is deliberate across all of these
/// refusals: they are the values a caller sent, quoted back, and that is what
/// makes the message useful in a terminal.
fn and_then(ways: &[Way]) -> String {
    let said: Vec<&str> = ways.iter().map(|w| w.name()).collect();
    match said.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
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
        return Err(refused::not_an_administrator());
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
            return Err(refused::not_a_domain(value.trim()));
        }
        if !out.contains(&domain) {
            out.push(domain);
        }
    }
    Ok(out)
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
    use crate::auth::policy::{testing, Floor, Policy};
    use crate::AppState;
    use std::sync::Arc;

    /// A state whose policy sits on a real database behind a given floor.
    ///
    /// The floor is the parameter because every criterion below is about what
    /// changes when the operator's half changes and the rest does not.
    async fn state(floor: Floor) -> (AppState, Principal) {
        let (db, _) = crate::db::Db::open_for_test_owned().await.unwrap();
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let user = accounts.user_by_name("admin").await.unwrap().unwrap();
        // With an address, because a test send goes to the caller's own and
        // `mail_works` below needs one. An administrator with no address is a
        // real state, and `api/mail/tests.rs` covers the refusal for it.
        let user = accounts
            .set_email(&user.id, "dan@westlabs.com")
            .await
            .unwrap();
        let principal = Principal {
            subject: "admin".into(),
            via: crate::auth::Via::Session,
            user: Some(user),
        };
        let vault = Arc::new(crate::vault::Vault::new(
            db.pool().clone(),
            crate::vault::crypto::RootKey::generate(),
        ));
        let names = crate::preview::Names::from_vault(&vault);
        let connections = crate::providers::Connections::opened(db.pool().clone())
            .await
            .unwrap();
        let policy = Policy::opened(floor, db.pool().clone()).await.unwrap();
        let fleet = crate::fleet::Fleet::new(db.clone());
        (
            AppState {
                skills: crate::skills::Skills::new(db.pool().clone()),
                roles: crate::roles::Roles::new(db.pool().clone()),
                agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
                updates: crate::updates::Updates::new(db.pool().clone()),
                policy,
                access: crate::access::Access::new(db.pool().clone()),
                connections,
                db,
                accounts,
                fleet,
                vault,
                names,
                key_source: "test".into(),
                deployment: crate::SELF_HOSTED,
                mail: Default::default(),
                home: std::env::temp_dir(),
                pending: Default::default(),
                renewals: Default::default(),
                forwards: Default::default(),
                previews: Default::default(),
                public_url: "http://localhost:3000".into(),
                api_url: "http://localhost:4400".into(),
            },
            principal,
        )
    }

    async fn member(state: &AppState, name: &str) -> Principal {
        let org = ft_core::OrgId::from_stored(state.db.org().await.unwrap());
        let (user, _) = state
            .accounts
            .create_user(&org, name, &format!("{name}@example.test"), "member")
            .await
            .unwrap();
        Principal {
            subject: name.into(),
            via: crate::auth::Via::Session,
            user: Some(user),
        }
    }

    /// Only these permitted and the rest forbidden — the whole-set write, said
    /// as the delta that expresses it. For the criteria that are about what a
    /// policy *is* rather than about what a change touches.
    fn asking(ways: &[Way]) -> ChangeSignInPolicy {
        ChangeSignInPolicy {
            permit: ways.to_vec(),
            forbid: Way::EVERY
                .iter()
                .copied()
                .filter(|w| !ways.contains(w))
                .collect(),
            ..Default::default()
        }
    }

    /// One way, changed, and nothing else named. What the pane sends.
    fn toggling(way: Way, on: bool) -> ChangeSignInPolicy {
        ChangeSignInPolicy {
            permit: if on { vec![way] } else { Vec::new() },
            forbid: if on { Vec::new() } else { vec![way] },
            ..Default::default()
        }
    }

    /// What cloud sets.
    fn hosted() -> Floor {
        testing::permitting(&[Way::PasswordCode, Way::Google])
    }

    /// A deployment that can genuinely send mail, so a sequence needing a code
    /// is a sequence somebody could finish.
    ///
    /// **Through T1's own route rather than by writing the row**, because the
    /// proof is the point: `mail::available` is configured *and* proved by a
    /// test send that got through, and a fixture that set `proven_at` by hand
    /// would be asserting against a state the product cannot reach.
    ///
    /// Every test below that permits `password+code` needs this, and three of
    /// them were written without it and passed anyway — because
    /// `Reachable::of` returned `mail: true` from a literal. That is the whole
    /// shape of the defect QA found: a test that supplies a function's input
    /// cannot notice the production caller never asks for it. The returned
    /// sink has to stay alive, which is what makes the dependency visible at
    /// each call site.
    #[must_use]
    async fn mail_works(state: &AppState, admin: &Principal) -> crate::mail::sink::Sink {
        let sink = crate::mail::sink::Sink::open().await;
        let _ = crate::api::mail::set_mail_settings(
            State(state.clone()),
            Extension(admin.clone()),
            Json(crate::api::mail::SetMailSettings {
                host: Some("127.0.0.1".into()),
                port: Some(sink.port),
                security: Some(crate::mail::Security::None),
                username: Some("westlabs".into()),
                password: Some("hunter2".into()),
                from: Some("Westlabs Firetower <no-reply@westlabs.com>".into()),
                public_url: Some("https://ft-e1.tail9c2b.ts.net".into()),
            }),
        )
        .await
        .expect("saving a relay");
        let _ = crate::api::mail::send_test_mail(State(state.clone()), Extension(admin.clone()))
            .await
            .expect("the sink takes it");
        assert!(
            crate::auth::policy::Reachable::of(state).await.mail,
            "the fixture is only useful if mail really is available"
        );
        sink
    }

    /// **D5.** A self-hoster who set no allowlist may permit password on its
    /// own, and gets today's behaviour until they say otherwise.
    #[tokio::test]
    async fn a_self_hoster_with_no_allowlist_may_permit_password_alone() {
        let (state, admin) = state(testing::signing_in()).await;

        let before = sign_in_policy(State(state.clone()), Extension(admin.clone()))
            .await
            .unwrap()
            .0;
        assert_eq!(before.effective, vec![Way::Password], "today's behaviour");
        assert!(before.permitted.is_empty(), "nobody has chosen");
        assert!(before.forbidden.is_empty());
        assert!(before.allowlist.is_none(), "and nothing is forbidden");

        let after = change_sign_in_policy(
            State(state.clone()),
            Extension(admin),
            Json(asking(&[Way::Password])),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(after.effective, vec![Way::Password]);
    }

    /// **D2 and D3.** With the hosted allowlist, an API call permitting
    /// password on its own is refused — and this *is* the crafted request,
    /// because nothing in the interface would offer it.
    #[tokio::test]
    async fn password_on_its_own_is_refused_where_the_operator_forbids_it() {
        let (state, admin) = state(hosted()).await;
        let _mail = mail_works(&state, &admin).await;

        let refusal = change_sign_in_policy(
            State(state.clone()),
            Extension(admin.clone()),
            Json(asking(&[Way::Password, Way::PasswordCode])),
        )
        .await
        .expect_err("password alone is not permitted on this deployment");

        assert!(matches!(refusal.code, ErrorCode::InvalidRequest));
        assert_eq!(
            refusal.message,
            "password is not permitted on this deployment. It permits password+code and \
             google. An operator sets that in FIRETOWER_AUTH_METHODS."
        );

        // Nothing was written, so the refusal cost the deployment nothing.
        let now = sign_in_policy(State(state.clone()), Extension(admin.clone()))
            .await
            .unwrap()
            .0;
        assert!(now.permitted.is_empty());
        assert!(now.forbidden.is_empty());
        assert_eq!(now.effective, vec![Way::PasswordCode, Way::Google]);

        // And the sequence containing a password is permitted, which is the
        // distinction the whole feature turns on.
        let after = change_sign_in_policy(
            State(state),
            Extension(admin),
            Json(asking(&[Way::PasswordCode])),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(after.effective, vec![Way::PasswordCode]);
        assert_eq!(after.allowlist, Some(vec![Way::PasswordCode, Way::Google]));
    }

    /// **D6, and the criterion's word is "usable".** A policy whose every way
    /// needs something this deployment has not got is as locked a door as an
    /// empty one — and this is the case that exists today, because Google is
    /// permitted on a hosted instance from its first boot and there is no
    /// client to sign in with yet.
    #[tokio::test]
    async fn a_policy_nothing_could_complete_is_refused() {
        let (state, admin) = state(testing::permitting(&[Way::PasswordCode, Way::Google])).await;

        let refusal = change_sign_in_policy(
            State(state.clone()),
            Extension(admin.clone()),
            Json(asking(&[Way::Google])),
        )
        .await
        .expect_err("nobody could sign in");

        assert_eq!(
            refusal.message,
            "google needs a registered Google client. Permit a way that works, or set that up first."
        );

        // And nothing was written, so the refusal cost the deployment nothing.
        let now = sign_in_policy(State(state), Extension(admin))
            .await
            .unwrap()
            .0;
        assert!(now.permitted.is_empty());
    }

    /// **Every way, not any.** A self-hoster who permits a password *and*
    /// turns the code on before configuring mail is not refused: the password
    /// still works and the code becomes available when mail does. That is
    /// `spec.md` §4's self-hosted row, and refusing it would make turning the
    /// sequence on a thing you can only do in the right order.
    #[tokio::test]
    async fn one_way_that_works_is_enough_to_permit_one_that_does_not_yet() {
        let (state, admin) = state(testing::signing_in()).await;
        let after = change_sign_in_policy(
            State(state),
            Extension(admin),
            Json(asking(&[Way::Password, Way::PasswordCode])),
        )
        .await
        .expect("a password still works, so this is not a locked door")
        .0;
        assert_eq!(after.effective, vec![Way::Password, Way::PasswordCode]);
    }

    /// **D6.** The policy cannot be set to a state with no way in.
    #[tokio::test]
    async fn a_policy_with_no_way_in_is_refused() {
        let (state, admin) = state(testing::signing_in()).await;
        let refusal = change_sign_in_policy(State(state), Extension(admin), Json(asking(&[])))
            .await
            .expect_err("a locked door");
        assert_eq!(
            refusal.message,
            "that would leave nobody a way to sign in, including you. Permit at least one."
        );
    }

    /// Asking only for forbidden ways says which one was refused rather than
    /// that the result is empty. The second answer is true and useless.
    #[tokio::test]
    async fn being_told_which_way_was_refused_beats_being_told_the_result_is_empty() {
        let (state, admin) = state(hosted()).await;
        let refusal = change_sign_in_policy(
            State(state),
            Extension(admin),
            Json(asking(&[Way::Password])),
        )
        .await
        .expect_err("refused");
        assert!(refusal
            .message
            .starts_with("password is not permitted on this deployment."));
    }

    /// A member cannot read it and cannot change it. There is no reduced
    /// shape of how signing in is configured that is safe and useful.
    #[tokio::test]
    async fn only_an_administrator_may_read_or_change_it() {
        let (state, _admin) = state(testing::signing_in()).await;
        let them = member(&state, "ana").await;

        for refusal in [
            sign_in_policy(State(state.clone()), Extension(them.clone()))
                .await
                .err(),
            change_sign_in_policy(
                State(state.clone()),
                Extension(them),
                Json(asking(&[Way::PasswordCode])),
            )
            .await
            .err(),
        ] {
            let refusal = refusal.expect("a member is refused");
            // Not `Unauthorized`: being refused one thing must not sign
            // somebody out of everything.
            assert!(matches!(refusal.code, ErrorCode::Forbidden));
            assert_eq!(
                refusal.message,
                "only an administrator can change how people sign in"
            );
        }
    }

    /// **The defect QA reproduced, at the handler.**
    ///
    /// A narrowed deployment whose administrator permits a bare password: the
    /// pane is shown `[password+code, google]` — `password` is absent, because
    /// the allowlist forbids it — and toggling Google used to send that
    /// narrowed list back as the whole new policy, deleting `password` from
    /// storage. Invisible until the variable left the container, at which
    /// point the administrator's own choice had become the operator's floor.
    ///
    /// There is no field to send a whole set in any more. This drives the
    /// change the pane actually makes and asserts the untouched way survives.
    #[tokio::test]
    async fn changing_one_way_does_not_disturb_a_way_the_pane_cannot_see() {
        let (state, admin) = state(hosted()).await;
        let _mail = mail_works(&state, &admin).await;

        // The administrator permits all three while nothing is narrowed —
        // which is how the row gets a `password` the allowlist then hides.
        state
            .policy
            .apply(
                &crate::auth::policy::Change {
                    permit: Way::EVERY.to_vec(),
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap();

        let before = sign_in_policy(State(state.clone()), Extension(admin.clone()))
            .await
            .unwrap()
            .0;
        assert_eq!(
            before.permitted,
            Way::EVERY.to_vec(),
            "all three are stored"
        );
        assert_eq!(
            before.effective,
            vec![Way::PasswordCode, Way::Google],
            "and the pane is shown two of them, which is the trap"
        );

        // Toggle Google off, naming Google and nothing else.
        let after = change_sign_in_policy(
            State(state.clone()),
            Extension(admin),
            Json(toggling(Way::Google, false)),
        )
        .await
        .unwrap()
        .0;

        assert_eq!(after.effective, vec![Way::PasswordCode]);
        assert_eq!(after.forbidden, vec![Way::Google]);
        assert_eq!(
            after.permitted,
            vec![Way::Password, Way::PasswordCode],
            "password was never named, so it is still permitted"
        );

        // And the proof that matters: take the allowlist away, and the
        // administrator's choice is still theirs.
        let unnarrowed = Policy::opened(testing::signing_in(), state.db.pool().clone())
            .await
            .unwrap();
        assert_eq!(
            unnarrowed.ways().await,
            vec![Way::Password, Way::PasswordCode],
            "the floor never reached storage, through the client or otherwise"
        );
    }

    /// And the milder half of the same defect: a deployment where nobody has
    /// chosen yet.
    ///
    /// There is nothing stored to destroy, so the old shape did not lose data
    /// here — it wrote the **allowlist** down as the administrator's choice
    /// the first time anybody touched the pane. Removing the variable would
    /// then have left its effect behind, which is the failure the
    /// never-fold-the-floor ordering exists to prevent.
    #[tokio::test]
    async fn a_first_change_on_a_narrowed_deployment_does_not_record_the_floor() {
        let (state, admin) = state(hosted()).await;
        let _mail = mail_works(&state, &admin).await;

        let _ = change_sign_in_policy(
            State(state.clone()),
            Extension(admin),
            Json(toggling(Way::Google, false)),
        )
        .await
        .expect("forbidding one way is a change anybody may make");

        let stored = state.policy.stored().await;
        assert!(
            stored.permitted.is_empty(),
            "they said no to Google and yes to nothing"
        );
        assert_eq!(&*stored.forbidden, &[Way::Google][..]);

        let unnarrowed = Policy::opened(testing::signing_in(), state.db.pool().clone())
            .await
            .unwrap();
        assert_eq!(
            unnarrowed.ways().await,
            vec![Way::Password],
            "with the allowlist gone, the default is what it always was"
        );
    }

    /// Permitting and forbidding one way at once is two contradictory changes.
    #[tokio::test]
    async fn saying_both_about_one_way_is_refused() {
        let (state, admin) = state(testing::signing_in()).await;
        let refusal = change_sign_in_policy(
            State(state),
            Extension(admin),
            Json(ChangeSignInPolicy {
                permit: vec![Way::Password],
                forbid: vec![Way::Password],
                ..Default::default()
            }),
        )
        .await
        .expect_err("one way, two answers");
        assert_eq!(
            refusal.message,
            "password is both permitted and forbidden here. Say one."
        );
    }

    /// A field the caller did not send is left as it was, for the same reason
    /// a way it did not name is: a client that does not draw something must
    /// not be able to clear it.
    #[tokio::test]
    async fn a_field_that_is_not_sent_is_not_cleared() {
        let (state, admin) = state(testing::signing_in()).await;
        let _ = change_sign_in_policy(
            State(state.clone()),
            Extension(admin.clone()),
            Json(ChangeSignInPolicy {
                require_proven_email: Some(true),
                google_domains: Some(vec!["westlabs.com".to_string()]),
                ..Default::default()
            }),
        )
        .await
        .unwrap();

        // A later change that mentions neither.
        let after = change_sign_in_policy(
            State(state),
            Extension(admin),
            Json(toggling(Way::PasswordCode, true)),
        )
        .await
        .unwrap()
        .0;
        assert!(after.require_proven_email, "not cleared");
        assert_eq!(after.google_domains, vec!["westlabs.com".to_string()]);
    }

    /// **D1 through the handler.** A write changes what `/bootstrap` says,
    /// in the same process.
    #[tokio::test]
    async fn the_door_is_told_the_new_policy_with_no_restart() {
        let (state, admin) = state(testing::signing_in()).await;
        assert_eq!(
            state.policy.modes(&Reachable::all()).await,
            vec!["password"]
        );

        let written = change_sign_in_policy(
            State(state.clone()),
            Extension(admin),
            Json(asking(&[Way::Password, Way::PasswordCode])),
        )
        .await
        .expect("a self-hoster may permit both")
        .0;
        assert_eq!(written.effective, vec![Way::Password, Way::PasswordCode]);

        assert_eq!(
            state.policy.modes(&Reachable::all()).await,
            vec!["password", "password+code"],
            "and `password+code` arrives as one token"
        );
    }

    /// The English the copy table uses, at each length a refusal can hit.
    #[test]
    fn a_list_reads_as_a_sentence() {
        assert_eq!(and_then(&[]), "");
        assert_eq!(and_then(&[Way::Password]), "password");
        assert_eq!(
            and_then(&[Way::PasswordCode, Way::Google]),
            "password+code and google"
        );
        assert_eq!(
            and_then(Way::EVERY),
            "password, password+code and google",
            "`Way::EVERY`'s order, which every other surface uses too"
        );
    }

    #[test]
    fn domains_are_tidied_and_an_address_is_refused() {
        assert_eq!(
            domains_of(&[
                "  WestLabs.com ".to_string(),
                "westlabs.com".to_string(),
                "@westlabs.dev".to_string(),
                "".to_string(),
            ])
            .unwrap(),
            vec!["westlabs.com".to_string(), "westlabs.dev".to_string()]
        );

        // Widening one person's address to their whole company, silently, is
        // the mistake this list must not make.
        assert_eq!(
            domains_of(&["dan@westlabs.com".to_string()])
                .unwrap_err()
                .message,
            "dan@westlabs.com is not a domain"
        );
        assert!(domains_of(&["westlabs".to_string()]).is_err());
        assert!(domains_of(&["west labs.com".to_string()]).is_err());
        assert!(domains_of(&[".westlabs.com".to_string()]).is_err());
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
}
