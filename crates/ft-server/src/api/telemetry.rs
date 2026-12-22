//! Telemetry: the outbox, the acknowledgement, and the switch.
//!
//! The control plane does not call out. It computes a digest per completed UTC
//! day into an outbox and waits to be collected; a desktop app reads this
//! surface, posts what it finds to the address it is given, and says so.
//!
//! ## Who may call what
//!
//! Collecting is any signed-in person's, because a courier is whoever happens
//! to open the app — restricting it to administrators would mean an
//! organisation whose admin is on holiday stops reporting. What they can see by
//! doing so is daily counts about an organisation they are already a member of.
//!
//! Changing the setting is an administrator's, and the organisation's rather
//! than the person's: one switch for the whole install, so turning it off means
//! off rather than off-for-me-but-not-my-colleagues.
//!
//! **And on a deployment that sells organisations it is a tenant's least of
//! all.** Somebody administering an organisation on Firetower Cloud
//! administers a tenant, not an installation. The installation is the
//! operator's, the digest is about the installation — `telemetry_digests` is
//! keyed on `day` alone, with no `org_id` — so one tenant's administrator
//! turning it off would turn it off for every other tenant on the same box.
//! [`set_telemetry_settings`] refuses that write. See
//! [`TELEMETRY_IS_NOT_A_TENANTS`] for which signal decides it, and the
//! comment in the handler for why it is `billing` and not `selling`.
//!
//! ## There is no flag for the client to check
//!
//! A disabled install simply has nothing in its outbox — `sweep` stops
//! computing and discards what it had. So the client never decides whether to
//! send; it asks what is owed and is told nothing. The enforcement is on the
//! server, where it cannot be skipped by an old or modified build.

use super::{Acting, ApiError, ApiResult, ErrorCode};
use crate::auth::Principal;
use crate::telemetry;
use crate::AppState;
use axum::{extract::Query, Extension, Json};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

/// What a tenant is told when they ask to turn telemetry off on a deployment
/// that sells organisations.
///
/// **The only string this change adds, anywhere.** The client draws no
/// control where the choice is not offered, so nothing on the hosted product
/// routinely renders this — what reaches it is a direct call, an old build
/// whose bundle still has the control, or a script. `ApiError` takes a
/// message, so a refusal with no sentence is not one of the options.
///
/// Two facts, and no third: the rule, and the one place the setting still
/// exists. Without the second, somebody reads the first as the setting having
/// been removed from the product.
///
/// **It names no variable**, which is where it parts company with
/// [`crate::billing::copy`]. Those are start-up refusals read by an operator
/// who can set `FIRETOWER_BILLING_URL`; this is read by a tenant who cannot,
/// and naming it would offer a remedy that is somebody else's to apply.
///
/// It does not say *Firetower Cloud* either. The rule is
/// [`crate::billing::Billing::is_on`] — *this deployment sells
/// organisations* — and another operator running this build with a billing
/// URL is hosting for their own customers, for whom the sentence is still
/// true and the brand name would not be.
///
/// Through `human-ui-copy`.
const TELEMETRY_IS_NOT_A_TENANTS: &str =
    "Telemetry stays on where Firetower is hosted for you. Turn it off on a Firetower you run \
     yourself.";

/// The signed-in administrator, or a refusal.
fn admin(principal: &Principal) -> ApiResult<()> {
    let user = principal
        .user
        .as_ref()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;
    if user.role != "admin" {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "only an administrator can change what this install reports",
        ));
    }
    Ok(())
}

/// Which desktop is collecting.
#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct Collecting {
    /// The client's own version, remembered so the digest can report the
    /// distribution of desktops in use.
    ///
    /// Told to the server rather than added to the payload on the way past, so
    /// that `/telemetry/preview` shows the whole document. A preview missing a
    /// field the client would add is not a preview.
    #[serde(default)]
    pub courier: Option<String>,
}

/// What is owed, and where it goes.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Outbox {
    /// Where to post each payload.
    ///
    /// Given by the server so there is one source of truth for the address and
    /// no hostname compiled into a shipped binary that cannot be corrected.
    pub endpoint: String,
    /// Newest first — see `telemetry::undelivered` for why that end leads.
    /// Empty when telemetry is off, which is how the client is told without
    /// being trusted to check.
    pub digests: Vec<telemetry::Pending>,
}

#[utoipa::path(
    get, path = "/api/v1/telemetry/pending", tag = "telemetry",
    params(Collecting),
    responses((status = 200, body = Outbox)),
)]
pub async fn pending(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Query(who): Query<Collecting>,
) -> ApiResult<Json<Outbox>> {
    principal
        .user
        .as_ref()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;

    if let Some(courier) = who.courier.as_deref() {
        telemetry::note_courier(&state.accounts, courier).await?;
    }

    // Off is enforced here rather than by the caller.
    if !telemetry::enabled(&state.accounts).await? {
        return Ok(Json(Outbox {
            endpoint: telemetry::endpoint(),
            digests: Vec::new(),
        }));
    }

    Ok(Json(Outbox {
        endpoint: telemetry::endpoint(),
        // The whole window, because the whole window is the most that can ever
        // be owed: `KEEP_UNDELIVERED_DAYS` bounds what is computed and `prune`
        // drops anything past it. A fortnight was the number here, and it was
        // the wrong kind of caution — a digest is a few hundred bytes, so the
        // cap saved nothing measurable, while any backlog longer than the cap
        // needed several rounds to clear and left the newest day until last.
        //
        // The per-request body limit this might otherwise argue with is the
        // gateway's, and that is per POST: the client posts one digest at a
        // time, so the size of this batch never reaches it.
        digests: telemetry::undelivered(&state.db, telemetry::KEEP_UNDELIVERED_DAYS).await?,
    }))
}

/// Which days got through.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Delivered {
    pub days: Vec<chrono::NaiveDate>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Acknowledged {
    /// How many were still owed and are now not. Fewer than asked for means
    /// another client got there first, which is ordinary.
    pub acknowledged: u64,
}

#[utoipa::path(
    post, path = "/api/v1/telemetry/delivered", tag = "telemetry",
    request_body = Delivered,
    responses((status = 200, body = Acknowledged)),
)]
pub async fn delivered(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Delivered>,
) -> ApiResult<Json<Acknowledged>> {
    principal
        .user
        .as_ref()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;

    let acknowledged = telemetry::mark_delivered(&state.db, &body.days).await?;
    Ok(Json(Acknowledged { acknowledged }))
}

/// Exactly what would leave this install.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub enabled: bool,
    pub endpoint: String,
    /// The most recent completed day, computed now.
    ///
    /// Computed rather than read from the outbox so that it answers even on an
    /// install where collection is off and the outbox is therefore empty —
    /// which is the state somebody deciding whether to turn it on is in.
    #[schema(value_type = Object)]
    pub example: serde_json::Value,
    /// How many days are waiting to be collected.
    pub waiting: usize,
}

#[utoipa::path(
    get, path = "/api/v1/telemetry/preview", tag = "telemetry",
    responses((status = 200, body = Preview)),
)]
pub async fn preview(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<Preview>> {
    principal
        .user
        .as_ref()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;

    let yesterday = chrono::Utc::now().date_naive() - chrono::Duration::days(1);
    let digest = telemetry::build(&state.db, &state.accounts, yesterday).await?;

    Ok(Json(Preview {
        enabled: telemetry::enabled(&state.accounts).await?,
        endpoint: telemetry::endpoint(),
        example: serde_json::to_value(&digest)
            .map_err(|e| ApiError::new(ErrorCode::Internal, format!("rendering a digest: {e}")))?,
        waiting: telemetry::undelivered(&state.db, 60).await?.len(),
    }))
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub enabled: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetSettings {
    pub enabled: bool,
}

#[utoipa::path(
    get, path = "/api/v1/telemetry/settings", tag = "telemetry",
    responses((status = 200, body = Settings)),
)]
pub async fn telemetry_settings(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<Settings>> {
    principal
        .user
        .as_ref()
        .ok_or_else(|| ApiError::new(ErrorCode::Unauthorized, "nobody is signed in"))?;

    Ok(Json(Settings {
        enabled: telemetry::enabled(&state.accounts).await?,
    }))
}

#[utoipa::path(
    put, path = "/api/v1/telemetry/settings", tag = "telemetry",
    request_body = SetSettings,
    responses((status = 200, body = Settings)),
)]
pub async fn set_telemetry_settings(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<SetSettings>,
) -> ApiResult<Json<Settings>> {
    admin(&principal)?;

    // **The rule, and it lives here rather than in the client.** A control
    // the interface does not draw is still an endpoint anybody can call, so
    // hiding the switch would leave the hosted product's telemetry switchable
    // with one `curl`. The client's half of this change is cosmetic on top of
    // this one condition.
    //
    // **`billing.is_on()` and not `selling.is_some()`**, which are not the
    // same question. `selling` is a credential for calling Firetower Cloud
    // about money, and a deployment can hold one while offering nobody
    // anything; `is_on` is *this deployment sells organisations*, which is
    // the fact that makes the person at the screen a tenant rather than an
    // operator. It is also the only one of the two the client can see — it is
    // `billingUrl` on `/bootstrap` — so server and interface answer from one
    // fact instead of two that can disagree.
    //
    // The direction that would be a bug is covered at boot: `Billing::load`
    // refuses to start when the URL is set and `selling` is not, so this
    // never catches a deployment that is not wired to Firetower Cloud. The
    // other direction — selling configured, nothing sold — keeps its switch.
    //
    // Only the write that turns it *off*. Turning it on is permitted
    // everywhere, so an install that got here already off is not stranded.
    if !body.enabled && state.billing.is_on() {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            TELEMETRY_IS_NOT_A_TENANTS,
        ));
    }

    telemetry::set_enabled(&state.accounts, body.enabled).await?;

    if body.enabled {
        // Sweep now rather than waiting up to an hour for the next one.
        // Without this, an administrator who turns collection on sees "waiting:
        // 0" on the page they turned it on from, which reads as broken rather
        // than as pending.
        //
        // Failure is not the caller's: the setting is saved either way, and the
        // hourly sweep will pick the days up regardless.
        match telemetry::sweep(&state.db, &state.accounts, chrono::Utc::now().date_naive()).await {
            Ok(n) => tracing::info!("telemetry turned on; computed {n} digest(s)"),
            Err(e) => tracing::warn!("telemetry turned on, but computing digests failed: {e:#}"),
        }
    } else {
        // Switching off throws away what was computed and not yet collected.
        // Otherwise "off" would stop new digests while the ones already made
        // went out on the next client to connect, which is the one behaviour
        // that would make this setting a lie.
        let dropped = telemetry::discard_undelivered(&state.db).await?;
        tracing::info!("telemetry turned off; discarded {dropped} undelivered digest(s)");
    }

    Ok(Json(Settings {
        enabled: body.enabled,
    }))
}

#[cfg(test)]
mod tests {
    //! The one rule this file enforces that no client can be trusted with.
    //!
    //! Handlers called directly against a real database, which is
    //! `api::mail::tests`' arrangement: the question is about the handler,
    //! not about a request, and nothing here needs a forged header.
    //!
    //! **Both directions, against a known answer**, because that is the
    //! shape of the defect this is guarding. A refusal written as *refuse
    //! unless the deployment looks self-hosted* passes every cloud assertion
    //! and silently takes the switch away from almost every installation
    //! Firetower has — so the self-hoster is pinned first and in full, on,
    //! off and back.
    use super::*;
    use crate::db::Db;
    use std::sync::Arc;

    struct Fixture {
        state: AppState,
        admin: Principal,
    }

    async fn fixture() -> Fixture {
        let db = Db::open_for_test().await.unwrap();
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let user = accounts
            .create_first_admin("dan", "first-password")
            .await
            .unwrap();
        let org = crate::org::of_installation(db.pool()).await.unwrap();

        let vault = Arc::new(crate::vault::Vault::new(
            db.pool().clone(),
            crate::vault::crypto::RootKey::generate(),
        ));
        let names = crate::preview::Names::from_vault(&vault, &org);
        let connections = crate::providers::Connections::opened(db.pool().clone())
            .await
            .unwrap();
        let fleet = crate::fleet::Fleet::new(db.clone());

        let state = AppState {
            paywall: Default::default(),
            seats: Default::default(),
            // Off, which is every deployment that has not set the variable —
            // and the state the no-regression test below is about.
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
            policy: crate::auth::Policy::open(),
            sign_in: crate::auth::SignIn::new(crate::auth::Policy::open(), db.pool().clone()),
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
            // Not read by the rule under test, deliberately. See the comment
            // in `set_telemetry_settings` on why it is `billing` and not this.
            selling: None,
            google: None,
        };

        Fixture {
            state,
            admin: Principal {
                subject: "dan".into(),
                via: crate::auth::Via::Session,
                user: Some(user),
                org: Some(org),
            },
        }
    }

    /// A day in the outbox, so "the refusal changed nothing" has something to
    /// be about.
    ///
    /// **The bait.** `enabled` answers `true` for a row that was never
    /// written as well as for one that says so, so an assertion on it alone
    /// passes against a handler that refused *after* doing the damage. The
    /// off path calls `discard_undelivered`, so a pending digest is the thing
    /// that would already be gone.
    async fn plant_a_pending_digest(db: &Db) {
        sqlx::query(
            "INSERT INTO telemetry_digests (day, payload) VALUES ('2026-12-01', '{\"day\":\"2026-12-01\"}'::jsonb)",
        )
        .execute(db.pool())
        .await
        .unwrap();
    }

    async fn set(f: &Fixture, enabled: bool) -> ApiResult<Json<Settings>> {
        set_telemetry_settings(
            Acting(f.state.clone()),
            Extension(f.admin.clone()),
            Json(SetSettings { enabled }),
        )
        .await
    }

    /// **The constraint that outranks the feature.**
    ///
    /// Almost every Firetower is self-hosted and nothing about this change
    /// may reach one. On, off, and back on again — all three, because a
    /// refusal that leaked here would most likely show up as the second of
    /// them, and a test that only turned it off would not notice a handler
    /// that then refused to turn it on.
    #[tokio::test]
    async fn a_self_hosted_install_still_turns_it_off_and_on_again() {
        let f = fixture().await;
        assert!(!f.state.billing.is_on(), "the fixture is a self-hoster");

        assert!(
            telemetry::enabled(&f.state.accounts).await.unwrap(),
            "an install that has set nothing collects"
        );

        let off = set(&f, false).await.expect("a self-hoster may turn it off");
        assert!(!off.enabled);
        assert!(!telemetry::enabled(&f.state.accounts).await.unwrap());

        let on = set(&f, true).await.expect("and may turn it back on");
        assert!(on.enabled);
        assert!(telemetry::enabled(&f.state.accounts).await.unwrap());
    }

    /// **The feature.** A deployment that sells organisations refuses the
    /// write that turns collection off, and refuses it before anything has
    /// happened.
    #[tokio::test]
    async fn a_deployment_that_sells_organisations_refuses_to_turn_it_off() {
        let mut f = fixture().await;
        f.state.billing = crate::billing::Billing::at("https://firetower.com/new-organisation");
        plant_a_pending_digest(&f.state.db).await;

        let refused = set(&f, false)
            .await
            .expect_err("a tenant may not turn it off");
        assert_eq!(refused.code, ErrorCode::Forbidden, "{refused:?}");
        assert_eq!(refused.message, TELEMETRY_IS_NOT_A_TENANTS);

        // Nothing happened, which is the half an error alone does not say.
        assert!(
            telemetry::enabled(&f.state.accounts).await.unwrap(),
            "the setting is untouched"
        );
        assert_eq!(
            telemetry::undelivered(&f.state.db, 60).await.unwrap().len(),
            1,
            "the refusal came before `discard_undelivered`, not after it"
        );
    }

    /// And it is a rule about the *direction*, not about the endpoint.
    ///
    /// A hosted installation that was already off — one an operator switched
    /// before this shipped — would otherwise be stranded off with no way back,
    /// which is the opposite of what the ticket asks for.
    #[tokio::test]
    async fn a_deployment_that_sells_organisations_may_still_turn_it_on() {
        let mut f = fixture().await;
        telemetry::set_enabled(&f.state.accounts, false)
            .await
            .unwrap();
        f.state.billing = crate::billing::Billing::at("https://firetower.com/new-organisation");

        let on = set(&f, true).await.expect("on is permitted everywhere");
        assert!(on.enabled);
        assert!(telemetry::enabled(&f.state.accounts).await.unwrap());
    }
}
