//! Finishing setting up.
//!
//! There is no step here that creates an account. The administrator exists
//! before this control plane answers its first request — from `ADMIN_USERNAME`
//! and `ADMIN_INITIAL_PASSWORD`, or generated and printed once — so there is no
//! window in which a fresh Firetower on a public address is waiting for whoever
//! finds it first to claim it.
//!
//! What is left is what only a person can answer: a password that did not come
//! from a file, a name for the organisation, and optionally a GitHub
//! application to authorize against.

use super::{Acting, ApiError, ApiResult, ErrorCode};
use crate::auth::Principal;
use crate::AppState;
use axum::{extract::State, Extension, Json};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Which parts of setting up are still outstanding.
///
/// Read before anything else, so the interface knows whether to show the
/// wizard, and how much of it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetupState {
    /// The signed-in account's password was chosen by somebody else and has
    /// to be replaced. The only step of setting up that is not about the
    /// install — it is raised for anybody invited or reset, long after.
    pub needs_password: bool,
    /// Nobody has named the organisation yet.
    pub needs_organization: bool,
    /// No git host can be authorized yet. Not a blocker — it is skippable, and
    /// pasting a repository URL works without one.
    ///
    /// Still called `needs_github`, and still true of GitHub specifically in
    /// the ordinary case, because three committed clients read the field under
    /// that name. What it means now is "nothing here can be connected": a host
    /// connected by token needs nothing registered, so adding a GitLab or a
    /// Gitea answers it too.
    pub needs_github: bool,
    /// Where a person reaches this Firetower in a browser.
    ///
    /// **Not whatever host served the page.** The interface and the control
    /// plane are two addresses — in development they are two ports, and in a
    /// deployment behind a proxy they can be two names — so a screen that hands
    /// somebody a sign-in link cannot read it off its own `window.location`
    /// and be right anywhere but the installation it happens to be running on.
    ///
    /// `FIRETOWER_PUBLIC_URL` when it is set, and the interface's own address
    /// otherwise. It is the same value the session notifications link to.
    pub public_url: String,
    /// Somebody has been through onboarding, however much they skipped.
    ///
    /// Once true it stays true: the steps after the organisation exist to point
    /// somewhere, and a tour that reappears every time this page is opened is a
    /// tour nobody finishes twice. Connecting GitHub later is asked for on the
    /// screen that needs it, where there is no skipping it.
    pub completed: bool,
    /// **The organisation this request is acting in**, which the client puts
    /// in *"<name> is set up"*.
    ///
    /// Not the installation's, and slice E is where the two stop being the
    /// same answer: a second organisation's first administrator would
    /// otherwise be shown the *first* organisation's name on the first screen
    /// they see — a wrong label, and another tenant's name where it has no
    /// business being.
    ///
    /// **Nothing on the wire changed shape and no installation that exists
    /// sees a different value**, because with one organisation the request's
    /// is the installation's. The two fields that must not move are
    /// `/bootstrap`'s `serverId` and `/auth/me`'s `organization`; both are
    /// read from the `installation` row and neither is this one.
    ///
    /// `None` on a first boot, before there is any organisation at all —
    /// **and `None` for a request that is acting in none**, which is not the
    /// same state and used to answer the installation's name. See the
    /// handler: a signed-in account with no membership must not be told what
    /// somebody else's organisation is called.
    pub organization: Option<crate::accounts::Organization>,
    /// Whether this organisation's onboarding is on the **own-machine** path:
    /// *a computer I own* was chosen at its first step, rather than a
    /// Firetower machine.
    ///
    /// **Here because nothing else could answer it, and somebody reloading a
    /// paid-for signup needs it answered.** The choice rode across the
    /// payment provider in a `sessionStorage` blob, and that blob is
    /// single-use — cleared the moment the subscription is recorded, which
    /// must stay, because a stale held purchase is how somebody gets charged
    /// twice. A reload after that has the provider's return address, no blob,
    /// and a flow that has to decide which of two step orders it is on.
    /// Without this it guessed *rented*, and everybody who had chosen their
    /// own computer was returned to the step after the one that connects it.
    ///
    /// `false` for every organisation nobody has said otherwise about, which
    /// is every one made before this field existed and every one made outside
    /// the signup flow. Renting is what the flow does unless asked, so that is
    /// the state the absence means. `POST /api/v1/setup/machine` is what says
    /// otherwise.
    pub own_machine: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NameOrganization {
    pub name: String,
}

/// Which of the two machines the onboarding is setting this organisation up
/// with.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MachineChoice {
    /// `true` for *a computer I own*, `false` for a Firetower machine.
    pub own_machine: bool,
}

#[utoipa::path(
    get, path = "/api/v1/setup", tag = "setup",
    responses((status = 200, body = SetupState)),
)]
pub(super) async fn setup_state(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<SetupState>> {
    // **The installation's**, which is what `needs_organization` is about:
    // naming it is what finishing the first boot's wizard means, and
    // `installation.named_at` is the only column that records it. An
    // organisation created through `POST /api/v1/organizations` is named when
    // it is made and has no naming step, so this is false for its people
    // from their first request.
    let named = state.accounts.organization().await?;

    // **And the request's, which is what the screen labels.** The two were
    // one value until an organisation could be created.
    //
    // **`None` where a request has no organisation, and the fallback that
    // used to be here was a disclosure.** It answered the *installation's*
    // organisation — which on a cloud control plane belongs to somebody else
    // entirely — so a signed-in account with no membership was shown
    // *"{another tenant's name} is set up"* on the first screen it ever saw,
    // over a button that could only ever refuse. It was reachable before
    // signup existed: `create_invited_user` writes a principal and no
    // membership, so anybody whose invitation was withdrawn between the code
    // and the password landed here.
    //
    // **Nothing is lost on the path the fallback was written for.** On a
    // first boot `named` is `None` too — the installation has not been named,
    // which is what `needs_organization` is about — so the two answers were
    // already the same value there, and the setup wizard asks for a name
    // rather than printing one. `setup::tests` holds both halves: the
    // memberless account is told nothing, and the first administrator's
    // wizard is unchanged.
    let organization = match &principal.org {
        Some(org) => state.accounts.organization_of(org).await?,
        None => None,
    };

    Ok(Json(SetupState {
        needs_password: principal.must_change_password(),
        needs_organization: named.is_none(),
        needs_github: !state.connections.all().await.iter().any(|c| c.configured()),
        // Per organisation: a second one on this installation has its own
        // wizard, and inheriting the first's "done" would skip it. Read off
        // the request rather than looked up, which is the shape every scoped
        // call site should have.
        completed: match &principal.org {
            Some(org) => state.accounts.onboarded(org).await?,
            // No organisation yet is first boot, which is precisely not
            // onboarded.
            None => false,
        },
        // Per organisation and off the request, for `completed`'s reason —
        // and `false` where there is no organisation, because a flow with no
        // organisation behind it has not reached the step that records this.
        own_machine: match &principal.org {
            Some(org) => state.accounts.chose_own_machine(org).await?,
            None => false,
        },
        public_url: state.public_url.to_string(),
        organization,
    }))
}

/// Record which machine the onboarding is setting this organisation up with.
///
/// Called at the hand-off to the payment provider, where the answer is final
/// and where the browser is about to leave this origin. **Overwritable**: the
/// flow has a Back from its payment step to the step that asks, so this is
/// the answer as of the last hand-off rather than the first one.
///
/// Nothing is charged, nothing is rented and no machine is created. All this
/// writes is which of two step orders a resumed flow belongs on.
#[utoipa::path(
    post, path = "/api/v1/setup/machine", tag = "setup",
    request_body = MachineChoice,
    responses(
        (status = 204, description = "Recorded. A resumed flow will come back to the right step"),
        (status = 400, body = ApiError, description = "There is no organisation to record it against yet"),
    ),
)]
pub(super) async fn choose_machine(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(request): Json<MachineChoice>,
) -> ApiResult<axum::http::StatusCode> {
    // The organisation off the request, as `complete_setup` next door takes
    // it: this is a write about one organisation and has to know which.
    let org = principal.org.as_ref().ok_or_else(|| {
        ApiError::new(
            ErrorCode::InvalidRequest,
            "there is no organisation to set a machine up for yet",
        )
    })?;
    state
        .accounts
        .record_machine_choice(org, request.own_machine)
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post, path = "/api/v1/setup/complete", tag = "setup",
    responses((status = 204, description = "Onboarding will not be offered again")),
)]
pub(super) async fn complete_setup(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<axum::http::StatusCode> {
    // Marking setup finished is a write about one organisation, so it needs
    // to know which. Taking the principal rather than resolving the
    // installation is what makes this correct the day a request can act in
    // an organisation other than the installation's own.
    let org = principal.org.as_ref().ok_or_else(|| {
        ApiError::new(
            ErrorCode::InvalidRequest,
            "there is no organisation to finish setting up yet",
        )
    })?;
    state.accounts.mark_onboarded(org).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post, path = "/api/v1/setup/organization", tag = "setup",
    request_body = NameOrganization,
    responses(
        (status = 200, body = crate::accounts::Organization),
        (status = 409, body = ApiError, description = "Already set up"),
    ),
)]
pub(super) async fn name_organization(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(request): Json<NameOrganization>,
) -> ApiResult<Json<crate::accounts::Organization>> {
    if principal.user.is_none() {
        return Err(ApiError::new(
            ErrorCode::Unauthorized,
            "nobody is signed in",
        ));
    }
    // The organisation off the request rather than off the account. M3 takes
    // `users.org_id` away, and naming an organisation is a write about the
    // one this request is acting in.
    let org = super::access::acting_in(&principal)?;

    // The database decides, not this handler: `installation` holds one row, so
    // two requests arriving together cannot both succeed.
    let organization = state
        .accounts
        .finish_setup(org, &request.name)
        .await
        .map_err(|e| ApiError::new(ErrorCode::InvalidRequest, format!("{e:#}")))?;

    tracing::info!(organization = %organization.name, "set up");
    Ok(Json(organization))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Accounts;
    use crate::auth::{Policy, Via};
    use crate::db::Db;
    use std::sync::Arc;

    /// A deployment with a first administrator, and the wizard still to walk.
    struct Fresh {
        state: AppState,
        accounts: Accounts,
        /// The first administrator, acting in the installation's own
        /// organisation — which is what `auth::admit` builds for them.
        admin: Principal,
        org: crate::org::Org,
    }

    async fn fresh() -> Fresh {
        let db = Db::open_for_test().await.expect("a test database");
        let accounts = Accounts::new(db.pool().clone());
        let admin_user = accounts
            .create_first_admin("dan", "first-password")
            .await
            .expect("the first administrator");
        let org = crate::org::of_installation(db.pool())
            .await
            .expect("the installation's organisation");
        let vault = Arc::new(crate::vault::Vault::new(
            db.pool().clone(),
            crate::vault::crypto::RootKey::generate(),
        ));
        let names = crate::preview::Names::from_vault(&vault, &org);
        let state = AppState {
            paywall: Default::default(),
            seats: Default::default(),
            provisioning: Default::default(),
            billing: Default::default(),
            invitations: crate::invitations::Invitations::new(db.pool().clone()),
            updates: crate::updates::Updates::new(db.pool().clone()),
            policy: Policy::signing_in(),
            sign_in: crate::auth::SignIn::new(Policy::signing_in(), db.pool().clone()),
            access: crate::access::Access::new(db.pool().clone()),
            skills: crate::skills::Skills::new(db.pool().clone()),
            roles: crate::roles::Roles::new(db.pool().clone()),
            agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
            projects: crate::projects::Projects::new(db.pool().clone()),
            environments: crate::environments::Environments::new(db.pool().clone()),
            limits: crate::limits::Limits::new(db.pool().clone()),
            connections: crate::providers::Connections::opened(db.pool().clone())
                .await
                .expect("the git hosts"),
            accounts: accounts.clone(),
            fleet: crate::fleet::Fleet::new(db.clone()),
            db,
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
        Fresh {
            admin: Principal {
                subject: "dan".into(),
                via: Via::Session,
                user: Some(admin_user),
                org: Some(org.clone()),
            },
            state,
            accounts,
            org,
        }
    }

    impl Fresh {
        async fn asked_by(&self, principal: &Principal) -> SetupState {
            setup_state(State(self.state.clone()), Extension(principal.clone()))
                .await
                .expect("reading what is left to do")
                .0
        }

        /// Somebody with an account here and no membership anywhere.
        ///
        /// **The state a signup produces**, and the one
        /// `create_invited_user` has produced since invitations shipped: a
        /// principal and no membership. `auth::admit` builds exactly this
        /// principal for them, because `org::of_membership` finds nothing to
        /// resolve.
        async fn with_nobody_s_membership(&self, email: &str) -> Principal {
            let made = self
                .accounts
                .create_signup_user(email)
                .await
                .expect("an account for somebody who signed up");
            let crate::accounts::SignedUp::Created(account) = made else {
                panic!("the fixture's address already had an account");
            };
            let who = ft_core::UserId::from_stored(account.id);
            assert!(
                self.accounts
                    .memberships_of(&who)
                    .await
                    .expect("reading")
                    .is_empty(),
                "the fixture put them in an organisation, so nothing below is \
                 about a memberless account"
            );
            Principal {
                subject: account.username.clone().into(),
                via: Via::Session,
                user: self.accounts.user_by_id(&who).await.expect("reading"),
                // What `auth::admit` resolves for a session whose
                // `current_org_id` names nothing they are a member of, which
                // with no memberships at all is every session they open.
                org: None,
            }
        }
    }

    /// **The disclosure, as a regression test.**
    ///
    /// `setup_state` used to answer the *installation's* organisation to a
    /// request acting in none, so a memberless account was shown
    /// *"{somebody else's name} is set up"* on the first screen it ever saw.
    /// On a cloud control plane that name belongs to another tenant.
    ///
    /// **The fixture names the installation first**, which is the whole of
    /// what makes this able to fail: with an unnamed installation the old
    /// fallback answered `None` too, and the assertion would have held
    /// against the defect it is written for.
    #[tokio::test]
    async fn a_memberless_account_is_told_no_organisation_name() {
        let f = fresh().await;
        f.accounts
            .finish_setup(&f.org, "Westlabs")
            .await
            .expect("the installation named");

        // The bait, and the control on the assertion below: the installation
        // *has* a name, and somebody who is in it is told it.
        let member = f.asked_by(&f.admin).await;
        assert_eq!(
            member.organization.as_ref().map(|o| o.name.as_str()),
            Some("Westlabs"),
            "the fixture has no name to leak, so the next assertion holds for \
             a handler that answers nothing to everybody"
        );

        let stranger = f.with_nobody_s_membership("ana@acme.com").await;
        let answered = f.asked_by(&stranger).await;
        assert!(
            answered.organization.is_none(),
            "a memberless account was told the installation's organisation is \
             called {:?}",
            answered.organization.map(|o| o.name)
        );
    }

    /// And nothing else about the installation travels with it.
    ///
    /// Its own case because it is a different mutation: a handler that
    /// cleared `organization` and left the name somewhere else on the
    /// response would pass the one above. Whole-body, so a field added later
    /// that carries a name is this going red rather than a review catching
    /// it.
    #[tokio::test]
    async fn nothing_in_the_answer_names_an_organisation_they_are_not_in() {
        let f = fresh().await;
        f.accounts
            .finish_setup(&f.org, "Westlabs")
            .await
            .expect("the installation named");

        let stranger = f.with_nobody_s_membership("ana@acme.com").await;
        let answered = f.asked_by(&stranger).await;
        let printed = serde_json::to_string(&answered).expect("a response");
        assert!(
            !printed.contains("Westlabs"),
            "the installation's organisation is named in what a memberless \
             account is sent: {printed}"
        );

        // The control: the same rendering of the *administrator's* answer
        // does carry it, so the assertion above is about this response rather
        // than about `to_string`.
        let member = serde_json::to_string(&f.asked_by(&f.admin).await).expect("a response");
        assert!(member.contains("Westlabs"), "{member}");
    }

    /// **The self-hosted regression, which is the one most likely to break.**
    ///
    /// A first administrator's wizard, end to end and in order: name the
    /// organisation, be told it is set up, finish. Every answer here is what
    /// this endpoint gave before the disclosure fix, and the fix is in the
    /// branch this path never takes.
    #[tokio::test]
    async fn the_first_administrators_wizard_is_unchanged() {
        let f = fresh().await;

        // Before anything: the wizard has a step, nothing is onboarded, and
        // there is no name to print because nobody has chosen one.
        let first = f.asked_by(&f.admin).await;
        assert!(first.needs_organization, "the wizard has nothing to ask");
        assert!(!first.completed);
        // **The placeholder, and it is the administrator's own.**
        // `create_first_admin` writes the organisation with the name
        // *Firetower* "so an interface that renders it before then has
        // something to render", and this request is acting in it — so this
        // comes from `organization_of`, not from the fallback that was
        // removed. Pinned because it is the answer a self-hosted wizard has
        // always had at this step.
        assert_eq!(
            first.organization.as_ref().map(|o| o.name.as_str()),
            Some("Firetower"),
            "the first administrator's own organisation stopped answering"
        );
        assert_eq!(first.public_url, "http://localhost:3000");

        // The name, through the endpoint the screen calls.
        let named = name_organization(
            crate::api::Acting(f.state.clone()),
            Extension(f.admin.clone()),
            Json(NameOrganization {
                name: "Westlabs".into(),
            }),
        )
        .await
        .expect("naming the installation")
        .0;
        assert_eq!(named.name, "Westlabs");

        // **The screen that carried the disclosure, drawn for the person it
        // was written for.** *"Westlabs is set up"*, where Westlabs is the
        // organisation this request is acting in and the administrator is in
        // it.
        let after = f.asked_by(&f.admin).await;
        assert!(!after.needs_organization);
        assert_eq!(
            after.organization.as_ref().map(|o| o.name.as_str()),
            Some("Westlabs"),
            "the first administrator is no longer told what they just named"
        );
        assert!(!after.completed, "nothing has finished the wizard yet");

        // And the button under it works, which is the half that refuses for
        // ever on a memberless account.
        let done = complete_setup(
            crate::api::Acting(f.state.clone()),
            Extension(f.admin.clone()),
        )
        .await
        .expect("finishing");
        assert_eq!(done, axum::http::StatusCode::NO_CONTENT);
        assert!(
            f.asked_by(&f.admin).await.completed,
            "the wizard comes back after it has been finished"
        );
    }

    /// The button a memberless account was shown refuses, and says so.
    ///
    /// **Unchanged behaviour, pinned rather than fixed.** `complete_setup`
    /// has always refused a request with no organisation, which is right —
    /// there is nothing to mark. What was wrong was drawing the button at
    /// all, and that is the client's half of this ticket.
    #[tokio::test]
    async fn finishing_setup_refuses_a_request_acting_in_no_organisation() {
        let f = fresh().await;
        let stranger = f.with_nobody_s_membership("ana@acme.com").await;

        let refused = complete_setup(crate::api::Acting(f.state.clone()), Extension(stranger))
            .await
            .expect_err("there is nothing to finish");
        assert_eq!(refused.code, ErrorCode::InvalidRequest);

        // The control: the administrator's call succeeds, so the refusal is
        // about having no organisation rather than about the endpoint.
        assert!(complete_setup(
            crate::api::Acting(f.state.clone()),
            Extension(f.admin.clone())
        )
        .await
        .is_ok());
    }

    /* ── Which machine the onboarding is on ──────────────────────────────── */

    impl Fresh {
        async fn chose(&self, own: bool) {
            let answered = choose_machine(
                crate::api::Acting(self.state.clone()),
                Extension(self.admin.clone()),
                Json(MachineChoice { own_machine: own }),
            )
            .await
            .expect("recording which machine");
            assert_eq!(answered, axum::http::StatusCode::NO_CONTENT);
        }
    }

    /// **The question the resume could not ask, now asked and answered.**
    ///
    /// Both values, and the default underneath them. A handler that recorded
    /// nothing and answered `false` passes a test that only checks the rented
    /// path, which is also the state everybody was wrongly resumed into.
    #[tokio::test]
    async fn an_organisation_remembers_which_machine_was_chosen() {
        let f = fresh().await;

        assert!(
            !f.asked_by(&f.admin).await.own_machine,
            "nobody has said otherwise, and renting is what the flow does \
             unless asked"
        );

        f.chose(true).await;
        assert!(
            f.asked_by(&f.admin).await.own_machine,
            "a computer of their own was chosen and the server forgot"
        );

        // **And it can be changed back**, because the flow has a Back from
        // the payment step to the step that asks. A write-once setting would
        // leave somebody who changed their mind resumed onto the order they
        // abandoned.
        f.chose(false).await;
        assert!(!f.asked_by(&f.admin).await.own_machine);
    }

    /// It is one organisation's answer, not the installation's.
    ///
    /// `setup.completed` beside it is per organisation for this reason, and a
    /// setting read off the deployment would put the first signup's choice in
    /// front of the second one's.
    #[tokio::test]
    async fn the_choice_belongs_to_one_organisation() {
        let f = fresh().await;
        f.chose(true).await;

        let stranger = f.with_nobody_s_membership("ana@acme.com").await;
        assert!(
            !f.asked_by(&stranger).await.own_machine,
            "somebody else's choice was answered to an account in no \
             organisation at all"
        );
    }

    /// And there is nothing to record it against before there is an
    /// organisation, which is `complete_setup`'s refusal next door.
    #[tokio::test]
    async fn choosing_a_machine_refuses_a_request_acting_in_no_organisation() {
        let f = fresh().await;
        let stranger = f.with_nobody_s_membership("ana@acme.com").await;

        let refused = choose_machine(
            crate::api::Acting(f.state.clone()),
            Extension(stranger),
            Json(MachineChoice { own_machine: true }),
        )
        .await
        .expect_err("there is no organisation to record it against");
        assert_eq!(refused.code, ErrorCode::InvalidRequest);
    }
}
