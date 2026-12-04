//! The state a handler is handed, already keyed to the organisation its
//! request resolved.
//!
//! **What this closes.** M3a put the request's organisation on
//! [`Principal::org`] and every component method that *takes* one has been
//! right since. The methods that take none were not: `state.db.…` resolves
//! through [`crate::org::Home::of_installation`], so 127 call sites in `api/`
//! acted in the **installation's** organisation whatever the request had
//! resolved — 279 counting every component a handler reaches that way rather
//! than `Db` alone.
//!
//! Fixing those one at a time closes 279 holes and leaves the 280th, written
//! next year by somebody reaching for the obvious constructor. So the handle
//! is keyed at the door instead:
//!
//! ```ignore
//! // before — resolves the installation, whatever this request is acting in
//! async fn list_sessions(State(state): State<AppState>, …) {
//!     state.db.sessions_for(…)
//! }
//!
//! // after — the same line, the right organisation
//! async fn list_sessions(Acting(state): Acting<AppState>, …) {
//!     state.db.sessions_for(…)
//! }
//! ```
//!
//! The call site did not change. What changed is what it was handed, which is
//! the property `docs/org-scoping.md` keeps asking for: **forgetting is
//! safe**.
//!
//! **`State<AppState>` is still there, and is now the deliberate act.**
//! Seven handlers keep it. Six do no organisation-scoped work or must answer
//! when there is no organisation to do it in — `/auth/me` and
//! `/auth/logout`, which are how somebody in that state finds out and gets
//! out of it; the routes the gate lets past unauthenticated; `/setup`, which
//! answers before an installation has an organisation at all. The seventh,
//! the connector callback, is **not** on that list for that reason: it does
//! organisation-scoped work and keys its own state off
//! `connector_pending.org_id`, because a redirect from somebody else's
//! authorization server carries no principal to key one from.
//!
//! `isolation::resolution::WITHOUT_AN_ORGANISATION` names all seven with a
//! sentence each, and the ratchet beside it fails on an eighth — otherwise
//! "every handler is keyed" quietly becomes "most of them are".
//!
//! [`Principal::org`]: crate::auth::Principal::org

use axum::extract::{FromRef, FromRequestParts};
use axum::http::request::Parts;

use super::{ApiError, ErrorCode};
use crate::auth::Principal;
use crate::AppState;

/// Application state, keyed to the organisation this request is acting in.
///
/// Destructured at the handler exactly the way [`axum::extract::State`] is —
/// `Acting(state): Acting<AppState>` — so that swapping one for the other is
/// one word on one line and nothing inside the handler moves.
///
/// **The field is public because a test calls a handler as a function.**
/// There are around two hundred such call sites in this crate and they hand
/// in a state they built themselves, which is right: what those tests are
/// about is what the handler does, not where its state came from. The test
/// that is about *this* — where the state came from — goes through
/// [`FromRequestParts`] with a principal `auth::admit` resolved, and lives in
/// `isolation::resolution` with the rest of the two-organisation suite.
pub(crate) struct Acting<S>(pub S);

impl<S> FromRequestParts<S> for Acting<AppState>
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    /// **One refusal, worded in one place.**
    ///
    /// [`super::access::acting_in`] is that place, and it has been since M3a.
    /// Reaching it from here rather than copying the two branches is what
    /// keeps `Forbidden` for a session whose organisation went away — which
    /// the interface must not read as a sign-out — and `InvalidRequest` for
    /// first boot, where there is genuinely no organisation on this
    /// deployment yet.
    ///
    /// A request with no [`Principal`] at all cannot be one the gate
    /// admitted: `auth::require` inserts one on every path but the three it
    /// lets past, and those three are routed with `State<AppState>`. So this
    /// arm means a route was wired past the gate and then asked for an
    /// organisation, and the honest answer is the gate's own refusal rather
    /// than a 500.
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let principal = parts.extensions.get::<Principal>().ok_or_else(|| {
            ApiError::new(ErrorCode::Unauthorized, "sign in to use this Firetower")
        })?;
        let org = super::access::acting_in(principal)?;
        Ok(Acting(AppState::from_ref(state).acting_in(org)))
    }
}
