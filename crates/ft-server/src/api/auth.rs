//! Signing in, signing out, replacing a password, and changing your own email.
//!
//! `auth` rather than `sessions`: a session in Firetower is an agent working on
//! a branch, and two meanings for one noun in one API is how somebody calls the
//! wrong endpoint.

use super::{ApiError, ApiResult, ErrorCode};
use crate::accounts::User;
use crate::auth::policy::{Chosen, Reachable, Step, Way, METHODS_ENV};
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
    /// Names the variable, because that is the one thing that tells whoever
    /// reads it where the constraint is set and therefore where to change it.
    pub fn not_permitted_here(refused: Way, permitted: &[Way]) -> ApiError {
        let permitted = permitted
            .iter()
            .map(|w| w.name())
            .collect::<Vec<_>>()
            .join(", ");
        ApiError::new(
            ErrorCode::InvalidRequest,
            format!(
                "{} is not permitted here. {METHODS_ENV} permits {permitted}.",
                refused.name()
            ),
        )
    }

    pub fn no_way_in() -> ApiError {
        ApiError::new(
            ErrorCode::InvalidRequest,
            "permit at least one way to sign in",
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

    pub fn not_a_domain(value: &str) -> ApiError {
        ApiError::new(
            ErrorCode::InvalidRequest,
            format!("{value} is not a domain"),
        )
    }
}

/// How people sign in here, for the pane that changes it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SignInPolicy {
    /// What is accepted right now: the administrator's choice narrowed to the
    /// operator's allowlist, which is the same list `/bootstrap` reports.
    ///
    /// Read rather than written. The pane draws the state of each row from
    /// this and sends `ways` back whole.
    pub ways: Vec<Way>,
    /// What the administrator chose, where they have chosen.
    ///
    /// `None` means they have not, which is *no narrowing* rather than
    /// *nothing permitted* — a freshly provisioned instance accepts whatever
    /// the operator permits before anybody has opened this pane. Kept
    /// separate from `ways` because the two differ on exactly the deployment
    /// this feature exists for, and collapsing them would make the pane
    /// unable to tell "I chose this" from "this is what is left".
    pub chosen: Option<Vec<Way>>,
    /// What the operator permits, where they named anything.
    ///
    /// `None` means they named nothing, so every way is available and the
    /// pane says nothing about a floor. `Some` is what makes it draw *Not on
    /// its own* and leave the forbidden options **out** rather than greyed —
    /// `docs/which-surface.md`'s convention, and the handler enforces it
    /// either way because that document is explicit that the surface rule is
    /// not a security boundary.
    pub permitted: Option<Vec<Way>>,
    pub require_proven_email: bool,
    pub google_domains: Vec<String>,
}

/// What an administrator is asking for. A whole replacement, not a patch.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetSignInPolicy {
    /// The ways in to permit, as whole sequences.
    ///
    /// `password+code` is one entry. A typed list rather than strings, so the
    /// generated clients cannot send a name that is not a way in and the
    /// sequence cannot arrive split in two.
    pub ways: Vec<Way>,
    #[serde(default)]
    pub require_proven_email: bool,
    #[serde(default)]
    pub google_domains: Vec<String>,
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

    let stored = state.policy.stored().await;
    Ok(Json(SignInPolicy {
        ways: state.policy.ways().await,
        chosen: stored.ways.as_deref().map(<[Way]>::to_vec),
        permitted: state.policy.floor().allowed().map(<[Way]>::to_vec),
        require_proven_email: stored.require_proven_email,
        google_domains: stored.google_domains.to_vec(),
    }))
}

#[utoipa::path(
    put, path = "/api/v1/auth/policy", tag = "auth",
    request_body = SetSignInPolicy,
    responses(
        (status = 200, body = SignInPolicy),
        (status = 400, body = ApiError, description = "No way in, or one the operator forbids"),
        (status = 403, body = ApiError, description = "Not an administrator"),
    ),
)]
pub(super) async fn set_sign_in_policy(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<SetSignInPolicy>,
) -> ApiResult<Json<SignInPolicy>> {
    let who = administrator(&principal)?;

    // **D3. Enforced here, not by the pane.** `docs/which-surface.md` is
    // explicit that the surface rule "is not a security boundary" — a screen
    // that does not draw a control does not stop anybody calling the
    // endpoint — so a crafted request asking for a way the operator forbids
    // is refused by exactly this check, and gets exactly the message the pane
    // would have been given.
    //
    // Checked before the emptiness test below, so somebody who asks only for
    // forbidden ways is told which one was refused rather than told their
    // policy is empty. The second answer is true and useless.
    if let Some(permitted) = state.policy.floor().allowed() {
        if let Some(refused) = body.ways.iter().find(|w| !permitted.contains(w)) {
            return Err(refused::not_permitted_here(*refused, permitted));
        }
    }

    // **D6.** A policy with nothing in it is a locked door, and this endpoint
    // is reachable by the one person who would then be unable to get back in
    // and undo it.
    if body.ways.is_empty() {
        return Err(refused::no_way_in());
    }

    // **D6's other half, and the word the criterion uses is "usable".** A
    // policy whose every way needs something this deployment has not got is
    // as locked a door as an empty one: permitting only Google on a build with
    // no Google client shuts everybody out, including whoever just did it.
    //
    // **Before the write, not after.** Checked against what the write would
    // produce rather than against what it did, so a refusal leaves the old
    // policy in place without anything having to be undone. That is sound
    // because the ways checked above are already all within the allowlist, so
    // the effective policy after this write is exactly what was asked for.
    //
    // **Every way, not any.** A self-hoster who permits a password *and*
    // turns the code on before configuring mail is not refused — the password
    // still works, and the code becomes available when mail does. That is
    // `spec.md` §4's self-hosted row, and refusing it would make turning the
    // sequence on a thing you can only do in the right order.
    let there = Reachable::of(&state).await;
    let blocked: Vec<(Way, Step)> = body
        .ways
        .iter()
        .filter_map(|w| w.blocked_by(&there).map(|s| (*w, s)))
        .collect();
    if blocked.len() == body.ways.len() {
        return Err(refused::nothing_usable(&blocked));
    }

    let google_domains = domains(&body.google_domains)?;

    state
        .policy
        .choose(
            &Chosen {
                ways: body.ways,
                require_proven_email: body.require_proven_email,
                google_domains,
            },
            Some(who.id.as_str()),
        )
        .await?;

    let ways = state.policy.ways().await;
    tracing::info!(
        by = %who.username,
        ways = %ways.iter().map(|w| w.name()).collect::<Vec<_>>().join(", "),
        "sign-in policy changed"
    );

    let stored = state.policy.stored().await;
    Ok(Json(SignInPolicy {
        ways,
        chosen: stored.ways.as_deref().map(<[Way]>::to_vec),
        permitted: state.policy.floor().allowed().map(<[Way]>::to_vec),
        require_proven_email: stored.require_proven_email,
        google_domains: stored.google_domains.to_vec(),
    }))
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
fn domains(asked: &[String]) -> ApiResult<Vec<String>> {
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

    fn asking(ways: &[Way]) -> SetSignInPolicy {
        SetSignInPolicy {
            ways: ways.to_vec(),
            require_proven_email: false,
            google_domains: Vec::new(),
        }
    }

    /// What cloud sets.
    fn hosted() -> Floor {
        testing::permitting(&[Way::PasswordCode, Way::Google])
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
        assert_eq!(before.ways, vec![Way::Password], "today's behaviour");
        assert!(before.chosen.is_none(), "nobody has chosen");
        assert!(before.permitted.is_none(), "and nothing is forbidden");

        let after = set_sign_in_policy(
            State(state.clone()),
            Extension(admin),
            Json(asking(&[Way::Password])),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(after.ways, vec![Way::Password]);
    }

    /// **D2 and D3.** With the hosted allowlist, an API call permitting
    /// password on its own is refused — and this *is* the crafted request,
    /// because nothing in the interface would offer it.
    #[tokio::test]
    async fn password_on_its_own_is_refused_where_the_operator_forbids_it() {
        let (state, admin) = state(hosted()).await;

        let refusal = set_sign_in_policy(
            State(state.clone()),
            Extension(admin.clone()),
            Json(asking(&[Way::Password, Way::PasswordCode])),
        )
        .await
        .expect_err("password alone is not permitted here");

        assert!(matches!(refusal.code, ErrorCode::InvalidRequest));
        assert_eq!(
            refusal.message,
            "password is not permitted here. FIRETOWER_AUTH_METHODS permits password+code, google."
        );

        // Nothing was written, so the refusal cost the deployment nothing.
        let now = sign_in_policy(State(state.clone()), Extension(admin.clone()))
            .await
            .unwrap()
            .0;
        assert!(now.chosen.is_none());
        assert_eq!(now.ways, vec![Way::PasswordCode, Way::Google]);

        // And the sequence containing a password is permitted, which is the
        // distinction the whole feature turns on.
        let after = set_sign_in_policy(
            State(state),
            Extension(admin),
            Json(asking(&[Way::PasswordCode])),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(after.ways, vec![Way::PasswordCode]);
        assert_eq!(after.permitted, Some(vec![Way::PasswordCode, Way::Google]));
    }

    /// **D6, and the criterion's word is "usable".** A policy whose every way
    /// needs something this deployment has not got is as locked a door as an
    /// empty one — and this is the case that exists today, because Google is
    /// permitted on a hosted instance from its first boot and there is no
    /// client to sign in with yet.
    #[tokio::test]
    async fn a_policy_nothing_could_complete_is_refused() {
        let (state, admin) = state(testing::permitting(&[Way::PasswordCode, Way::Google])).await;

        let refusal = set_sign_in_policy(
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
        assert!(now.chosen.is_none());
    }

    /// **Every way, not any.** A self-hoster who permits a password *and*
    /// turns the code on before configuring mail is not refused: the password
    /// still works and the code becomes available when mail does. That is
    /// `spec.md` §4's self-hosted row, and refusing it would make turning the
    /// sequence on a thing you can only do in the right order.
    #[tokio::test]
    async fn one_way_that_works_is_enough_to_permit_one_that_does_not_yet() {
        let (state, admin) = state(testing::signing_in()).await;
        let after = set_sign_in_policy(
            State(state),
            Extension(admin),
            Json(asking(&[Way::Password, Way::PasswordCode])),
        )
        .await
        .expect("a password still works, so this is not a locked door")
        .0;
        assert_eq!(after.ways, vec![Way::Password, Way::PasswordCode]);
    }

    /// **D6.** The policy cannot be set to a state with no way in.
    #[tokio::test]
    async fn a_policy_with_no_way_in_is_refused() {
        let (state, admin) = state(testing::signing_in()).await;
        let refusal = set_sign_in_policy(State(state), Extension(admin), Json(asking(&[])))
            .await
            .expect_err("a locked door");
        assert_eq!(refusal.message, "permit at least one way to sign in");
    }

    /// Asking only for forbidden ways says which one was refused rather than
    /// that the result is empty. The second answer is true and useless.
    #[tokio::test]
    async fn being_told_which_way_was_refused_beats_being_told_the_result_is_empty() {
        let (state, admin) = state(hosted()).await;
        let refusal = set_sign_in_policy(
            State(state),
            Extension(admin),
            Json(asking(&[Way::Password])),
        )
        .await
        .expect_err("refused");
        assert!(refusal
            .message
            .starts_with("password is not permitted here"));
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
            set_sign_in_policy(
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

    /// **D1 through the handler.** A write changes what `/bootstrap` says,
    /// in the same process.
    #[tokio::test]
    async fn the_door_is_told_the_new_policy_with_no_restart() {
        let (state, admin) = state(testing::signing_in()).await;
        assert_eq!(
            state.policy.modes(&Reachable::all()).await,
            vec!["password"]
        );

        let written = set_sign_in_policy(
            State(state.clone()),
            Extension(admin),
            Json(asking(&[Way::Password, Way::PasswordCode])),
        )
        .await
        .expect("a self-hoster may permit both")
        .0;
        assert_eq!(written.ways, vec![Way::Password, Way::PasswordCode]);

        assert_eq!(
            state.policy.modes(&Reachable::all()).await,
            vec!["password", "password+code"],
            "and `password+code` arrives as one token"
        );
    }

    #[test]
    fn domains_are_tidied_and_an_address_is_refused() {
        assert_eq!(
            domains(&[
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
            domains(&["dan@westlabs.com".to_string()])
                .unwrap_err()
                .message,
            "dan@westlabs.com is not a domain"
        );
        assert!(domains(&["westlabs".to_string()]).is_err());
        assert!(domains(&["west labs.com".to_string()]).is_err());
        assert!(domains(&[".westlabs.com".to_string()]).is_err());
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
