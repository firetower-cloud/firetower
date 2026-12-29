//! The HTTP surface.
//!
//! Handlers carry `#[utoipa::path]`, types derive `ToSchema`, and the document
//! generated from them is the single contract the typed client is built from.
//! A field renamed here becomes a compile error in the web application rather
//! than a runtime surprise.
//!
//! One module per tag, which is also one module per screen. What lives here is
//! only what every one of them needs: the error type, the document, and the
//! router that puts them in order.

pub(crate) mod access;
pub(crate) mod accounts;
mod acting;
pub(crate) mod agent_teams;
pub(crate) mod agents;
mod annotations;
pub(crate) mod artifacts;
mod auth;
mod connectors;
mod consumption;
mod conversation;
mod environments;
mod events;
mod forwards;
pub(crate) mod hosts;
mod invitations;
mod library;
pub(crate) mod limits;
pub(crate) mod machines;
mod mail;
mod marketplaces;
mod organizations;
mod projects;
mod providers;
mod repos;
mod roles;
pub(crate) mod schedules;
mod secrets;
pub mod selling;
pub(crate) mod sessions;
mod setup;
mod skills;
mod stream;
mod tasks;
mod telemetry;
mod terminal;
mod trackers;
mod updates;
mod users;
mod voice;

// `providers` on its own is the module below, which is this crate's git-host
// screen rather than the git hosts themselves.
use crate::oauth::{Grant, RemoteRepo};
use crate::providers::{PendingAuth, ProviderStatus};
use crate::vault;
use crate::AppState;
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use ft_core::{Agent, AgentMode, AgentPresence, Event, SessionStatus};
use ft_proto::Credential;
use serde::Serialize;
use utoipa::{OpenApi, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};

/// An authorization in flight, held by the control plane so that closing the
/// browser tab doesn't abandon it.
pub use providers::Pending;

/// The state a handler is handed, keyed to the organisation its request
/// resolved. See [`acting`] — it is the door this whole module goes through.
pub(crate) use acting::Acting;

/// Every non-success response, so failures are as typed as everything else.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub code: ErrorCode,
    /// For humans and logs. The interface should switch on `code` and write its
    /// own copy — only it knows the context and what to offer next.
    pub message: String,
}

/// The catalogue is the type, so there is no separate list to keep in sync.
///
/// `PartialEq` so a test can hold two refusals to the same code. That is
/// load-bearing for exactly one claim —
/// `a_refused_switch_cannot_tell_you_whether_the_organisation_exists`, where
/// two failures being the *same* failure is the property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub enum ErrorCode {
    InvalidRequest,
    NotFound,
    NoCapacity,
    HostUnreachable,
    RepoNotConnected,
    SessionEnded,
    /// This build has no registered application for that git host.
    ProviderNotConfigured,
    /// The git host's application has had too many authorizations this hour.
    ///
    /// Its own code because the interface answers it differently: nothing is
    /// misconfigured and nothing is unreachable, so the screen offers the two
    /// ways round it rather than a correction or a retry.
    ProviderBusy,
    /// Nobody has authorized that git host yet.
    ProviderNotConnected,
    /// We reached the repository's host and were refused.
    RepoAccessDenied,
    /// We could not reach the repository at all.
    RepoUnreachable,
    /// Reachable, but there is nothing there to work from.
    RepoUnusable,
    /// Disconnecting would orphan running work.
    RepoInUse,
    /// This server will not hand out an OAuth client, so one has to be made
    /// by hand and pasted in.
    ///
    /// **Its own code because the screen answers it with a form.** The row
    /// used to tell the difference by reading the sentence, which works until
    /// somebody rewords the sentence and the form silently stops opening.
    /// Nothing is misconfigured and there is nothing to retry: there is a
    /// thing to supply, and the interface should put it in front of the
    /// person rather than describe where it lives.
    ConnectorNeedsClient,
    /// The host tried and it didn't work — nothing to commit, push rejected.
    ActionFailed,
    /// Something else moved while a switch was being arranged.
    ///
    /// **Its own code because the automatic switcher reads it.** Both of the
    /// conditions behind it — another switch already running on this session,
    /// and the session having moved onto a different account since the target
    /// was chosen — are races that the next sweep resolves by reading the
    /// state again. They are not an `InvalidRequest`: nothing the caller sent
    /// was wrong, and classifying them with the real refusals would turn a
    /// five-second race into automatic switching disabling itself for good,
    /// which is the exact failure this release is correcting.
    SwitchRaced,
    /// The card was refused by the payment provider. **Nothing was
    /// subscribed** — Firetower Cloud guarantees either the money moved or
    /// no subscription exists.
    ///
    /// **Its own code rather than `InvalidRequest`**, and the reason is what
    /// the screen does with it: a decline is permanent, so the remedy is a
    /// different card and the button beside the sentence opens the provider's
    /// own portal. `SupplierUnavailable` is the opposite — temporary, and the
    /// right answer is the same button again. A client that read them as one
    /// thing would have to pick one sentence and be wrong about half the
    /// time, which is `machines::copy::MACHINE_REFUSED`'s lesson.
    PaymentDeclined,
    /// Nobody is signed in, or the session has ended. The interface shows the
    /// sign-in screen rather than reporting a fault.
    Unauthorized,
    /// Signed in, with a password somebody else chose. Every other request is
    /// refused until it is replaced, which happens in a browser: the web
    /// interface turns this into its one remaining step, and the desktop and
    /// phone apps turn it into a panel pointing at that address.
    PasswordChangeRequired,
    /// Signed in, in an organisation nobody has paid for. Every request is
    /// refused except the ones that buy it, leave it, or ask where you are.
    ///
    /// **Its own code rather than `PaymentDeclined`**, which it shares a
    /// status with and is not. That one is read by somebody standing in
    /// front of a payment page whose card has just been refused, and its
    /// remedy is a different card. This one is read by somebody who is not
    /// on that page at all — it is `PasswordChangeRequired`'s shape applied
    /// to money, and the client's answer to it is to draw the step of the
    /// buy flow that was never finished. A client reading the two as one
    /// thing would offer *change your card* to somebody who has never
    /// entered one.
    ///
    /// **Only reachable where this deployment sells organisations**, which
    /// almost none do. `crate::billing::paywall` is mounted on
    /// `AppState::selling`, so no self-hosted installation can answer this
    /// — see the rule in that module's header.
    SubscriptionRequired,
    /// Signed in, and not allowed to do this. Not `Unauthorized`, which the
    /// interface reads as a session that has ended — being refused one thing
    /// must not sign somebody out of everything.
    Forbidden,
    /// More signups from one network address than
    /// [`crate::auth::signups::WINDOW`] allows.
    ///
    /// **Its own code rather than `ProviderBusy`**, which is the only other
    /// 429 here: that one is about a git host's quota, which is somebody
    /// else's ceiling and is answered by offering two ways round it. This
    /// one is about what this deployment will do for one address, nothing is
    /// misconfigured, and the remedy is to come back — so a client that read
    /// them as the same thing would offer the wrong screen.
    ///
    /// **It is not an oracle**, which is the question to ask of any second
    /// status on `POST /auth/signup`: it is decided entirely by requests the
    /// caller made themselves, so it says nothing about which addresses have
    /// accounts here. The 409 that used to live on that endpoint was decided
    /// by rows somebody else had written, which is why it is gone.
    TooManySignups,
    /// More first-sign-in codes asked for from one network address than
    /// [`crate::auth::first_signins::WINDOW`] allows.
    ///
    /// **Its own code rather than `TooManySignups`**, which it sits beside
    /// and is not. That one is read by somebody buying an organisation and
    /// means *this deployment will not make you another account yet*; this
    /// one is read by somebody accepting an invitation to an organisation
    /// that already exists, and means *the code is not coming yet*. Two
    /// screens, two sentences, two remedies — a client switching on one code
    /// for both would draw the wrong one on at least one of them.
    ///
    /// **It is not an oracle**, which is the question to ask of any status
    /// on `POST /auth/first-signin` that is not the uniform 200: it is
    /// decided entirely by requests this caller made themselves, so every
    /// address they try meets it at the same point and it says nothing about
    /// which addresses have an account waiting.
    ///
    /// **Only reachable where `FIRETOWER_BILLING_URL` is set.** The budget
    /// behind it is consulted nowhere else, so no self-hosted installation
    /// answers this. See `crate::auth::first_signins`.
    TooManyFirstCodes,
    /// Firetower Cloud did not answer, or answered with something this build
    /// cannot read. **Only reachable on an installation that rents
    /// machines**, which almost none do.
    ///
    /// Its own code because the interface answers it by offering the verb
    /// again. Nothing is misconfigured here, nothing the caller sent was
    /// wrong, and nobody was refused — the other end is not talking, and the
    /// honest next step is to press it once more. A refusal that *was*
    /// decided over there comes back as `ActionFailed` instead, which the
    /// interface does not invite a retry on.
    SupplierUnavailable,
    Internal,
}

impl ErrorCode {
    pub(crate) fn status(self) -> StatusCode {
        match self {
            Self::InvalidRequest => StatusCode::BAD_REQUEST,
            // Nothing is malformed and nothing is forbidden: the request
            // cannot be answered until somebody supplies an application, so
            // it is the same shape of "not yet" as the hosts below.
            Self::ConnectorNeedsClient => StatusCode::CONFLICT,
            Self::NotFound | Self::RepoNotConnected => StatusCode::NOT_FOUND,
            Self::ProviderNotConfigured => StatusCode::NOT_IMPLEMENTED,
            // The only thing that means "we do not know who you are". Anything
            // else answering 401 signs the person out: the interface reads a
            // 401 as a session that has ended, forgets the token and goes to
            // the sign-in screen.
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            // Not 401: the credential was accepted. It is 403 because this
            // account may do exactly one thing until it does it.
            Self::PasswordChangeRequired | Self::Forbidden => StatusCode::FORBIDDEN,
            Self::RepoUnreachable | Self::RepoUnusable => StatusCode::BAD_REQUEST,
            // Not 401 either, for the same reason, and these two used to be —
            // which meant a GitHub authorization that had never been done, or a
            // private repository the token could not see, signed the person out
            // of Firetower. They are about a credential we hold for somebody
            // else's host, not about theirs: whoever asked is signed in, and
            // this deployment is not in a state where the request can be
            // answered yet.
            Self::NoCapacity
            | Self::HostUnreachable
            | Self::SessionEnded
            | Self::RepoInUse
            | Self::ProviderNotConnected
            | Self::RepoAccessDenied
            | Self::SwitchRaced
            | Self::ActionFailed => StatusCode::CONFLICT,
            Self::ProviderBusy | Self::TooManySignups | Self::TooManyFirstCodes => {
                StatusCode::TOO_MANY_REQUESTS
            }
            // A gateway this control plane depends on did not answer, which
            // is what 502 is for and what `api::machines` documents on all
            // four routes.
            // **Both 402, and they are two codes on purpose** — see
            // `SubscriptionRequired`. The status is the same because the
            // condition is: this cannot be answered until somebody pays.
            // What differs is which screen says so, and the status cannot
            // carry that.
            Self::PaymentDeclined | Self::SubscriptionRequired => StatusCode::PAYMENT_REQUIRED,
            Self::SupplierUnavailable => StatusCode::BAD_GATEWAY,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    fn not_found(what: &str) -> Self {
        Self::new(ErrorCode::NotFound, format!("no such {what}"))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.code.status(), Json(self)).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        tracing::error!("{e:#}");
        Self::new(ErrorCode::Internal, format!("{e:#}"))
    }
}

type ApiResult<T> = Result<T, ApiError>;

/// What the web application needs before it can do anything else.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub version: String,
    /// Which build of the interface this binary carries, when it carries one.
    ///
    /// `version` names the last release, so it is the same string on every
    /// image built from `main` between two of them — including every `edge`
    /// image, which is rebuilt on each push. That makes it unable to answer
    /// the question the deployment screen is read for: whether what was
    /// deployed is what is running. This changes whenever the interface does.
    ///
    /// `None` for a binary built without the bundles, which is every test run
    /// and every `cargo run` that skipped `just build`. See
    /// [`crate::web::interface_build`].
    pub build: Option<&'static str>,
    /// Where the event stream lives. Config, never assumed same-origin — which
    /// is what lets one bundle serve localhost and a hosted deployment alike.
    pub events_path: String,
    /// Which Firetower this is, independent of the address it answers on.
    ///
    /// **Deprecated, and kept only because the API is additive-only.** Read
    /// `installationId` instead; this field is unchanged and will keep
    /// answering what it always has, because a client out there is keying
    /// local state on it.
    ///
    /// It is the installation's **organisation** id. That answered "which
    /// Firetower is this" for exactly as long as an installation had exactly
    /// one organisation to be confused with. It now answers a different
    /// question from the one it is read for: `/auth/me`'s `current` moves
    /// when somebody switches and this does not, so the two stop agreeing
    /// the first time anybody does.
    ///
    /// `None` before the setup wizard has been finished, because until then
    /// there is nothing here to be trusted yet.
    #[schema(deprecated)]
    pub server_id: Option<String>,
    /// Which Firetower this is, independent of the address it answers on and
    /// of any organisation on it.
    ///
    /// The installation's own id, which belongs to the installation and to
    /// nothing else. A client pins its token to this rather than to a URL, so
    /// the same server on a new address is still the same server — and a
    /// different server on a familiar address is not, which is the case worth
    /// catching.
    ///
    /// **It does not move, ever.** Not when somebody switches organisation,
    /// not when an organisation is renamed, and not when one is added or
    /// removed. That is the whole of what it is for: `serverId`, which this
    /// replaces, is an organisation id, so an installation with two
    /// organisations has one identity and two answers for it.
    ///
    /// `None` on a first boot that has not written the `installation` row
    /// yet. A client with nothing here should fall back to `serverId` and
    /// then to the address it typed, in that order — the first is what it
    /// has always used, and the second is all there is.
    pub installation_id: Option<String>,
    /// What the people who run it call it. For a client that is about to ask
    /// somebody to hand over a password, and should say whose.
    pub organization: Option<String>,
    /// How to sign in here: a way, `proxy`, or `open`.
    ///
    /// A native client cannot see the deployment's configuration and must not
    /// guess: a password form shown to an SSO deployment is a dead end, and a
    /// browser round trip demanded of a laptop install is rude.
    ///
    /// **A way travels as one token.** `password+code` means *a password,
    /// then a code emailed to the address on the account* — one entry with
    /// two steps, which a client walks through `POST /auth/challenge` and
    /// then `POST /auth/challenge/answer`. It is not `password` or `code`,
    /// and a client that splits it on the `+` has read it wrong.
    ///
    /// **Only what can actually be completed is listed.** A way the
    /// administrator permits that this deployment cannot finish — a code with
    /// no working relay — is left out, because a door that draws a control
    /// nobody can use is worse than one that draws fewer. `GET /auth/policy`
    /// is the wider list, for the administrator who needs to see their own
    /// decision.
    ///
    /// `proxy` is appended where a trusted proxy names people, which is not
    /// one of the ways and never has been. `open` is the answer when nothing
    /// is asked of anybody.
    ///
    /// **An installation that configures nothing answers `["password"]`**,
    /// which is what it has always answered.
    ///
    /// A client is expected to tolerate a value it does not know: a way added
    /// in a later release will appear here on a server that is ahead of it.
    pub auth_modes: Vec<&'static str>,
    /// Where somebody pays for an organisation, where this deployment sells
    /// them.
    ///
    /// **`None` on every self-hosted Firetower**, which is the default and
    /// the thing this field is read for: a client with nothing here draws no
    /// signup line under the password form, no *Set one up* on the
    /// no-organisation door, and no Billing row. Those three were deliberately
    /// given one switch rather than three — see [`crate::billing`].
    ///
    /// **It is as public as the link on a marketing page**, which is what it
    /// is, so it may be here while
    /// [`crate::provisioning::Provisioning::is_on`] deliberately may not: one
    /// is an address, the other is the existence of a secret worth guessing
    /// at.
    ///
    /// Beside `authModes` because it is the same kind of fact — what this
    /// deployment *is*, asked before anybody has a credential for it.
    pub billing_url: Option<String>,
}

#[utoipa::path(
    get, path = "/api/v1/bootstrap", tag = "meta",
    responses((status = 200, body = Bootstrap)),
)]
async fn bootstrap(State(state): State<AppState>) -> Json<Bootstrap> {
    // Unauthenticated, and deliberately says almost nothing: a name, a version
    // and how to knock. Enough for a client to tell one Firetower from another
    // before it hands anything over, and nothing that is worth reading if you
    // are not meant to be here.
    let org = state.accounts.organization().await.ok().flatten();

    // What this deployment can actually finish, asked here rather than
    // cached: a relay proved a minute ago changes the answer, and a client
    // that is told about a code nobody can send has nowhere to go.
    let there = crate::auth::policy::Reachable::of(&state).await;

    Json(Bootstrap {
        version: env!("CARGO_PKG_VERSION").to_string(),
        build: crate::web::interface_build(),
        events_path: "/api/v1/events".to_string(),
        server_id: org.as_ref().map(|o| o.id.as_str().to_string()),
        installation_id: state.accounts.installation_id().await.ok().flatten(),
        organization: org.map(|o| o.name),
        auth_modes: state.sign_in.modes(&there).await,
        billing_url: state.billing.url().map(str::to_string),
    })
}

/// Which git host a repository is on.
///
/// The row first, the remote's hostname second. Both are needed and neither is
/// redundant: a repository picked from a host has its id written down and is
/// unambiguous, while one whose remote was pasted has no row and has to be
/// matched on the hostname — which is also every row written before there was
/// more than one host.
///
/// The row is what makes two accounts on one hostname work. With a personal and
/// a work GitHub both connected, `github.com` names two hosts and the remote
/// alone cannot say which token opens this repository.
pub(crate) async fn connection_for_repo(
    state: &AppState,
    org: &crate::org::Org,
    repo: &ft_core::Repo,
    owner: &str,
) -> Option<std::sync::Arc<crate::providers::Connection>> {
    if let Some(id) = repo.connection_id.as_deref() {
        // A host that has since been removed falls through rather than failing.
        // The remote is still a real address and may still be reachable by
        // another host at the same name.
        if let Some(conn) = state.connections.get(id).await {
            return Some(conn);
        }
    }
    connection_for_remote(state, org, &repo.remote, owner).await
}

/// Which git host a bare remote is on, preferring one this person can use.
///
/// Where two hosts share a hostname and there is no row to disambiguate, the
/// one they hold a token for is the better guess by a wide margin — the other
/// answer is a credential that opens nothing. Where they hold tokens for both,
/// the first in the list wins, which is the built-in one.
/// The same, reachable from the submodules that need it by name.
pub(crate) async fn connection_for_remote_pub(
    state: &AppState,
    org: &crate::org::Org,
    remote: &str,
    owner: &str,
) -> Option<std::sync::Arc<crate::providers::Connection>> {
    connection_for_remote(state, org, remote, owner).await
}

async fn connection_for_remote(
    state: &AppState,
    org: &crate::org::Org,
    remote: &str,
    owner: &str,
) -> Option<std::sync::Arc<crate::providers::Connection>> {
    let candidates = state.connections.all_for_remote(remote).await;
    if candidates.len() <= 1 {
        return candidates.into_iter().next();
    }

    for conn in &candidates {
        if state
            .vault
            .holds(crate::vault::Key::of(org, vault::GIT, &conn.id, owner))
            .await
            .unwrap_or(false)
        {
            return Some(conn.clone());
        }
    }
    candidates.into_iter().next()
}

/// The token that applies to a remote, if we hold one.
///
/// A remote we have no token for isn't an error: local paths and self-hosted
/// git work off whatever credentials the worker already has.
///
/// `owner` is **whose** token, and the answer differs by caller: a repository
/// picker asks with the token of the person looking at it, while pushing a
/// session's branch asks with the token of whoever started that session. Those
/// are two different people the moment there are two people, and conflating
/// them is how one person's branch goes up under another's name.
async fn credential_for(
    state: &AppState,
    org: &crate::org::Org,
    remote: &str,
    owner: &str,
    why: &str,
) -> Option<Credential> {
    let conn = connection_for_remote(state, org, remote, owner).await?;
    credential_on(state, org, &conn, owner, why).await
}

/// The same, for a repository that knows which host it is on.
pub(crate) async fn credential_for_repo(
    state: &AppState,
    org: &crate::org::Org,
    repo: &ft_core::Repo,
    owner: &str,
    why: &str,
) -> Option<Credential> {
    let conn = connection_for_repo(state, org, repo, owner).await?;
    credential_on(state, org, &conn, owner, why).await
}

/// This person's working token for one host, renewed if it was about to lapse.
///
/// **Everything that reads a git token goes through here.** A GitLab access
/// token lasts two hours and the figure cannot be changed, so "read the vault
/// and use what is in it" is only correct for the first two hours after
/// somebody signs in. What is in the vault is a [`Grant`] — usually just the
/// token, and on GitLab a token with a refresh token and an expiry beside it.
///
/// `None` means we hold nothing for this person on this host, which is not an
/// error: a local path or a host nobody has authorized works off whatever
/// credentials the worker already has.
///
/// A renewal that *fails* also answers `None`, and logs why. The alternative is
/// every caller growing a second error path for a case whose only remedy is the
/// one the connect screen already offers.
pub(crate) async fn git_token(
    state: &AppState,
    org: &crate::org::Org,
    conn: &crate::providers::Connection,
    owner: &str,
    why: &str,
) -> Option<zeroize::Zeroizing<String>> {
    let key = || crate::vault::Key::of(org, vault::GIT, &conn.id, owner);
    let held = Grant::parse(&state.vault.get(key(), why).await.ok().flatten()?);

    if !held.stale(chrono::Utc::now()) {
        return Some(zeroize::Zeroizing::new(held.access));
    }

    // Past here we are spending a single-use refresh token, so only one task
    // per person per host may be in flight — and whoever waited has to look
    // again rather than renew the grant it arrived with, because the one that
    // went first has already replaced it.
    let _queued = state.renewals.at(&format!("{}:{owner}", conn.id)).await;
    let held = Grant::parse(
        &state
            .vault
            .get(key(), "renewing the authorization")
            .await
            .ok()
            .flatten()?,
    );
    if !held.stale(chrono::Utc::now()) {
        return Some(zeroize::Zeroizing::new(held.access));
    }

    let (Some(refresh), Some(client_id)) = (held.refresh.as_deref(), conn.client_id()) else {
        // Expired with nothing to renew it: a token somebody pasted with an end
        // date on it, or one stored before grants were kept whole. Handing it
        // over anyway is right — the host is the authority on whether it still
        // works, and our copy of the expiry may be the thing that is wrong.
        return Some(zeroize::Zeroizing::new(held.access));
    };

    match crate::oauth::grant::renew(conn, &client_id, refresh).await {
        Ok(fresh) => {
            if let Err(e) = state
                .vault
                .put(
                    key(),
                    &fresh.to_stored(),
                    &format!("{} renewed the authorization", conn.label),
                )
                .await
            {
                // The host has already rotated the refresh token, so the one in
                // the vault is now spent and this person will have to sign in
                // again. Worth a loud line: it is the only failure here that
                // loses a credential rather than just failing a request.
                tracing::error!("storing the renewed {} token: {e:#}", conn.label);
            }
            Some(zeroize::Zeroizing::new(fresh.access))
        }
        Err(e) => {
            tracing::warn!("renewing the {} authorization: {e:#}", conn.label);
            None
        }
    }
}

/// Give every plugin bundle the `.mcp.json` its connector needs, filled in
/// with **this person's** credential.
///
/// Synthesised here rather than stored, and that is the whole of the design:
/// no byte in `blobs` ever holds a secret, a bundle on a worker cannot outlive
/// the authorization it was written with, and the connector travels through a
/// directory or a profile while the token never does.
///
/// **A credential granted for git is not a credential for an MCP server.**
/// There used to be a third path here that handed the token Firetower holds
/// for a git host to a server that named the same authorization server — true
/// of GitHub's — and it was convenient and wrong: somebody who connected
/// GitHub so Firetower could do git had not agreed to an agent calling
/// GitHub's whole tool surface. Every connector authorizes for itself now.
///
/// **A connector with no credential is not an error.** The plugin loads
/// without it, its skills work, and the interface is where somebody is asked
/// to connect — refusing the whole session here would make one unauthorized
/// connector cost every other plugin in the set.
pub(crate) async fn with_connectors(
    state: &AppState,
    org: &crate::org::Org,
    session: &str,
    owner: &str,
    mut bundles: Vec<ft_proto::SkillBundle>,
) -> Vec<ft_proto::SkillBundle> {
    let connectors = match state.skills.connectors_for_session(session).await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("reading this session's connectors: {e:#}");
            return bundles;
        }
    };
    if connectors.is_empty() {
        return bundles;
    }

    for c in connectors {
        let Some(bundle) = bundles.iter_mut().find(|b| b.name == c.plugin) else {
            continue;
        };
        let token = match c.auth.as_str() {
            // Brokered: this person's own grant, renewed on the way out if it
            // has gone stale. An access token has an hour on it and a session
            // may be starting long after the browser closed, so the renewal
            // happens here rather than being hoped for.
            "oauth" => connector_token(state, org, &c.skill_id, owner).await,
            _ => None,
        };
        let Some(token) = token else {
            tracing::info!(
                plugin = %c.plugin,
                "nobody has authorized this connector yet; the plugin loads without it"
            );
            continue;
        };

        let doc = serde_json::json!({
            "mcpServers": {
                c.server.clone(): {
                    "type": "http",
                    "url": c.url,
                    "headers": { "Authorization": format!("Bearer {}", token.as_str()) },
                }
            }
        });
        let Ok(text) = serde_json::to_string_pretty(&doc) else {
            continue;
        };
        // Replaced, never appended to: a bundle that already carried one is
        // holding a token from an earlier session.
        bundle.files.retain(|f| f.path != ".mcp.json");
        bundle.files.push(ft_proto::SkillFile {
            path: ".mcp.json".to_string(),
            contents: ft_proto::encode(text.as_bytes()),
            executable: false,
        });
        tracing::info!(plugin = %c.plugin, server = %c.server, "this session's connector is authorized");
    }
    bundles
}

/// This person's access token for one brokered connector, renewed if stale.
///
/// `None` is "nobody has authorized this yet", which is not an error: the
/// plugin loads with its skills and without its tools, and the interface is
/// where somebody is asked to connect. Refusing a whole session because one
/// connector is unauthorized would make it cost every other plugin in the set.
pub(crate) async fn connector_token(
    state: &AppState,
    org: &crate::org::Org,
    skill_id: &str,
    owner: &str,
) -> Option<zeroize::Zeroizing<String>> {
    // Resolved to the server's own key rather than this bundle's, so two
    // bundles naming one address share the authorization they both need.
    let shared = crate::connectors::credential_key(state.skills.pool(), org, skill_id).await;
    let key = || crate::vault::Key::of(org, crate::vault::CONNECTOR, &shared, owner);
    let held = crate::oauth::Grant::parse(
        &state
            .vault
            .get(key(), "a plugin's connector asked for it")
            .await
            .ok()
            .flatten()?,
    );
    if !held.stale(chrono::Utc::now()) {
        return Some(zeroize::Zeroizing::new(held.access));
    }

    // Past here a single-use refresh token is being spent, so one task per
    // person per connector — the same gate `git_token` takes, for the same
    // reason: whoever waited has to look again rather than renew the grant
    // they arrived with.
    let _queued = state
        .renewals
        .at(&format!("connector:{skill_id}:{owner}"))
        .await;
    let held = crate::oauth::Grant::parse(
        &state
            .vault
            .get(key(), "renewing a connector's authorization")
            .await
            .ok()
            .flatten()?,
    );
    if !held.stale(chrono::Utc::now()) {
        return Some(zeroize::Zeroizing::new(held.access));
    }

    let (found, client_id) = connector_client(state, skill_id).await?;
    let refresh = held.refresh.as_deref()?;
    match crate::connectors::refresh(&found, &client_id, None, refresh).await {
        Ok(fresh) => {
            if let Err(e) = state
                .vault
                .put(
                    key(),
                    &fresh.to_stored(),
                    "renewed a connector's authorization",
                )
                .await
            {
                // The server has already rotated the refresh token, so the one
                // in the vault is spent and this person will have to connect
                // again. The only failure here that loses a credential.
                tracing::error!("storing a renewed connector token: {e:#}");
            }
            Some(zeroize::Zeroizing::new(fresh.access))
        }
        Err(e) => {
            tracing::warn!(skill = %skill_id, "renewing a connector: {e:#}");
            None
        }
    }
}

/// What was discovered for this connector, if it has ever been connected.
async fn connector_client(
    state: &AppState,
    skill_id: &str,
) -> Option<(crate::connectors::Discovered, String)> {
    use sqlx::Row as _;
    let r = sqlx::query(
        "SELECT resource, authorize_url, token_url, register_url, client_id, scopes \
           FROM connector_clients WHERE skill_id = $1",
    )
    .bind(skill_id)
    .fetch_optional(state.skills.pool())
    .await
    .ok()??;
    Some((
        crate::connectors::Discovered {
            name: None,
            resource: r.get("resource"),
            authorize_url: r.get("authorize_url"),
            token_url: r.get("token_url"),
            register_url: r.get("register_url"),
            scopes: r.get("scopes"),
        },
        r.get::<Option<String>, _>("client_id")?,
    ))
}

/// This person's token for one host, as git wants it.
async fn credential_on(
    state: &AppState,
    org: &crate::org::Org,
    conn: &crate::providers::Connection,
    owner: &str,
    why: &str,
) -> Option<Credential> {
    let secret = git_token(state, org, conn, owner, why).await?;

    Some(Credential {
        // All three hosts read the token out of the password and ignore this,
        // which was checked against a real Gitea rather than assumed — see
        // `Kind::git_username`.
        username: conn.kind.git_username.to_string(),
        secret: secret.to_string(),
    })
}

/// Registered so the generated client gets a type and a validator for the
/// stream, even though no path returns one. The schema document doubles as a
/// type registry rather than only a list of paths.
#[derive(OpenApi)]
#[openapi(
    // Deliberately not the crate version. This number is written into the
    // committed contract, so tying it to the release means every release makes
    // `api/openapi.json` stale without a single handler having changed — which
    // is how `api/updater.json` came to sit three minor versions behind. The
    // contract moves when the handlers move, and nothing else should move it.
    //
    // A client asking which Firetower it is talking to reads `version` off
    // /bootstrap, which is the real answer and is always current.
    info(title = "Firetower", version = "0"),
    components(schemas(
        crate::roles::Role,
        crate::roles::NewRole,
        crate::agent_teams::AgentTeam,
        crate::agent_teams::Position,
        crate::agent_teams::NewAgentTeam,
        crate::agent_teams::DraftPosition,
        crate::projects::Project,
        crate::projects::NewProject,
        crate::projects::ProjectEdit,
        crate::environments::Environment,
        crate::environments::NewEnvironment,
        crate::environments::EnvironmentEdit,
        environments::EnvironmentRepos,
        environments::EnvironmentVariables,
        environments::NewVariable,
        environments::ChosenEnvironment,
        crate::roles::import::ProfileDrop,
        crate::roles::import::ImportPlan,
        crate::auth::Way,
        crate::mail::Security,
        crate::mail::Proof,
        crate::mail::Field,
        crate::mail::Locked,
        crate::db::Bucket,
        crate::db::Dimension,
        crate::db::Direction,
        crate::db::Sort,
        Event,
        Agent,
        SessionStatus,
        ft_core::EventKind,
        ft_core::HostState,
        ProviderStatus,
        PendingAuth,
        crate::providers::AuthMode,
        crate::providers::KindInfo,
        ft_core::controls::Control,
        ft_core::controls::Choice,
        ft_core::controls::ControlKind,
        ft_core::controls::Preferred,
        RemoteRepo,
        AgentMode,
        AgentPresence,
        agents::Updated,
        ft_core::WorkSummary,
        ft_core::CheckoutSummary,
        ft_core::CheckoutWork,
        ft_core::session::Checkout,
        ft_core::session::NewCheckout,
        ft_core::FileDiff,
        ft_core::DiffSince,
        users::OrganizationName,
        users::NewUser,
        crate::access::Team,
        crate::access::Directory,
        crate::access::Grant,
        ft_core::Level,
        ft_core::SubjectKind,
        access::Colleague,
        access::NewTeam,
        access::TeamName,
        access::NewDirectory,
        access::DirectoryName,
        access::NewGrant,
        access::Placement,
        access::FiledRef,
        crate::access::Filed,
        crate::access::FiledKind,
        users::CreatedUser,
        users::UserChange,
        users::TemporaryPassword,
        invitations::NewInvitation,
        invitations::Invited,
        crate::invitations::Invitation,
        crate::invitations::InvitationOutcome,
        ft_core::Compute,
        ft_core::SshKey,
        crate::sshkey::PublicIdentity,
        hosts::Reached,
        hosts::RetiredMachine,
        hosts::Installed,
        forwards::Ports,
        forwards::PreviewAddress,
        forwards::NewForward,
        crate::forward::Forwarded,
        stream::Topic,
        stream::ChangedWhat,
        stream::ClientFrame,
        stream::ServerFrame,
        crate::tasks::Task,
        crate::tasks::Page,
        crate::tasks::TaskKind,
        crate::tasks::TaskState,
        crate::tasks::Person,
        crate::tasks::Label,
        trackers::TrackerStatus,
        trackers::TaskScope,
        trackers::Connected,
        crate::trackers::Auth,
        crate::trackers::ScopeKind,
        crate::updates::RunState,
        crate::updates::StepState,
        crate::updates::deploy::FileVerdict,
        crate::updates::deploy::FilePlan,
        crate::updates::store::Targets,
        crate::updates::channel::Channel,
        crate::updates::channel::Package,
        crate::updates::channel::ManifestOutcome,
        crate::updates::channel::Act,
        crate::updates::channel::Pins,
        crate::updates::channel::ManifestView,
        crate::updates::channel::Offer,
        crate::updates::channel::ChannelSwitch,
        crate::updates::channel::ImageLine,
        crate::updates::channel::ChannelStatus,
        ft_core::schedule::Schedule,
        ft_core::schedule::ScheduleRun,
        ft_core::schedule::Trigger,
        ft_core::schedule::TriggerKind,
        ft_core::schedule::Cadence,
        ft_core::schedule::MonthlyOn,
        ft_core::schedule::Weekday,
        ft_core::schedule::Streak,
        ft_core::schedule::ScheduleRunState,
        ft_core::schedule::RunSource,
        ft_core::schedule::Outcome,
        ft_core::schedule::PausedReason,
        ft_core::schedule::Provenance,
        schedules::NewSchedule,
        schedules::CadenceQuestion,
        schedules::CadenceAnswer,
        schedules::RunOf,
        schedules::StartedRun
    ))
)]
pub struct ApiDoc;

/// Every route an installation always has.
///
/// Grouped by tag, because that is what the client generator splits on: one
/// file per group in the web application, matching one module per group here.
///
/// **Not what `gen-openapi` reads** — that is [`contract`], which is this
/// plus the rented-machine routes. The difference between the two is the
/// whole of the capability gate: what is *published* and what is *served*
/// are different questions, and `api::machines` carries the argument.
pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::with_openapi(ApiDoc::openapi())
        .routes(routes!(bootstrap))
        .routes(routes!(consumption::consumption))
        .routes(routes!(telemetry::pending))
        .routes(routes!(telemetry::delivered))
        .routes(routes!(telemetry::preview))
        .routes(routes!(
            telemetry::telemetry_settings,
            telemetry::set_telemetry_settings
        ))
        .routes(routes!(mail::mail_settings, mail::set_mail_settings))
        .routes(routes!(mail::send_test_mail))
        .routes(routes!(auth::login))
        .routes(routes!(auth::open_challenge))
        .routes(routes!(auth::answer_challenge))
        .routes(routes!(auth::signup))
        .routes(routes!(auth::first_signin))
        .routes(routes!(auth::answer_first_code))
        .routes(routes!(auth::choose_first_password))
        .routes(routes!(auth::code_signin))
        .routes(routes!(auth::answer_code_signin))
        .routes(routes!(auth::start_google))
        .routes(routes!(auth::google_callback))
        .routes(routes!(auth::claim_google))
        .routes(routes!(auth::sign_in_policy, auth::change_sign_in_policy))
        .routes(routes!(auth::logout))
        .routes(routes!(auth::me))
        .routes(routes!(auth::switch_org))
        .routes(routes!(auth::change_password))
        .routes(routes!(auth::change_email))
        .routes(routes!(setup::setup_state))
        .routes(routes!(setup::name_organization))
        .routes(routes!(setup::complete_setup))
        .routes(routes!(setup::choose_machine))
        .routes(routes!(users::rename_organization))
        .routes(routes!(users::list_users, users::create_user))
        .routes(routes!(invitations::list_invitations, invitations::invite))
        .routes(routes!(organizations::create_organization))
        .routes(routes!(organizations::adopt_organization))
        .routes(routes!(invitations::revoke_invitation))
        .routes(routes!(users::change_user, users::delete_user))
        .routes(routes!(users::user_reach))
        .routes(routes!(users::offboard_user))
        .routes(routes!(users::reset_user_password))
        .routes(routes!(access::list_colleagues))
        .routes(routes!(access::list_teams, access::create_team))
        .routes(routes!(access::rename_team, access::delete_team))
        .routes(routes!(access::list_team_members))
        .routes(routes!(access::add_team_member, access::remove_team_member))
        .routes(routes!(access::list_directories, access::create_directory))
        .routes(routes!(access::rename_directory, access::delete_directory))
        .routes(routes!(access::list_grants, access::set_grant))
        .routes(routes!(access::revoke_grant))
        .routes(routes!(access::access_of))
        .routes(routes!(access::set_exception, access::drop_exception))
        .routes(routes!(
            access::list_items,
            access::file_items,
            access::unfile_items
        ))
        .routes(routes!(hosts::list_hosts, hosts::create_host))
        .routes(routes!(hosts::retired_hosts))
        .routes(routes!(hosts::delete_host))
        .routes(routes!(hosts::rename_host))
        .routes(routes!(hosts::connect_host))
        .routes(routes!(hosts::host_readiness))
        .routes(routes!(hosts::install_worker))
        .routes(routes!(hosts::drain_host))
        .routes(routes!(hosts::ssh_key))
        .routes(routes!(hosts::probe_host))
        .routes(routes!(repos::list_repos, repos::create_repo))
        .routes(routes!(repos::delete_repo, repos::update_repo))
        .routes(routes!(repos::list_repo_env, repos::put_repo_env))
        .routes(routes!(repos::remove_repo_env))
        .routes(routes!(repos::repo_branches))
        .routes(routes!(repos::probe_repo))
        .routes(routes!(accounts::list_accounts, accounts::create_account))
        .routes(routes!(accounts::update_account))
        .routes(routes!(accounts::session_account))
        .routes(routes!(accounts::switch_account))
        // Deprecated and inert — see `accounts::get_fallback`. Routed so an
        // older client gets the truth rather than a 404.
        .routes(routes!(accounts::get_fallback, accounts::set_fallback))
        .routes(routes!(limits::limit_policy, limits::set_limit_policy))
        .routes(routes!(limits::resume_limit_policy))
        .routes(routes!(
            limits::default_limit_policy,
            limits::set_default_limit_policy
        ))
        .routes(routes!(limits::new_workspace_limit_policy))
        .routes(routes!(agents::list_agents))
        .routes(routes!(agents::agent_controls))
        .routes(routes!(agents::configure_agent, agents::forget_agent))
        .routes(routes!(agents::check_agents))
        .routes(routes!(agents::sign_agent_in))
        .routes(routes!(agents::install_agent))
        .routes(routes!(agents::update_agent))
        .routes(routes!(artifacts::list_artifacts))
        .routes(routes!(artifacts::project_artifacts))
        .routes(routes!(
            artifacts::publish_artifact,
            artifacts::session_artifact_folders
        ))
        .routes(routes!(artifacts::artifact_address))
        .routes(routes!(artifacts::download_artifact))
        .routes(routes!(artifacts::mention_artifact))
        .routes(routes!(artifacts::put_artifact_poster))
        .routes(routes!(
            artifacts::rename_artifact,
            artifacts::delete_artifact
        ))
        .routes(routes!(connectors::connector_state, connectors::disconnect))
        .routes(routes!(connectors::connect))
        .routes(routes!(connectors::probe_url))
        .routes(routes!(connectors::add_from_url))
        .routes(routes!(connectors::connector_callback))
        .routes(routes!(connectors::set_client))
        .routes(routes!(
            marketplaces::list_marketplaces,
            marketplaces::add_marketplace
        ))
        .routes(routes!(marketplaces::remove_marketplace))
        .routes(routes!(marketplaces::refresh_marketplace))
        .routes(routes!(marketplaces::list_entries))
        .routes(routes!(marketplaces::install_entry))
        .routes(routes!(marketplaces::preview_entry))
        .routes(routes!(library::list_library))
        .routes(routes!(library::switch_item))
        .routes(routes!(library::connector_tools))
        .routes(routes!(skills::list_skills, skills::create_skill))
        .routes(routes!(skills::match_skills))
        .routes(routes!(skills::rename_skill, skills::delete_skill))
        .routes(routes!(skills::skill_detail))
        .routes(routes!(skills::skill_inside))
        .routes(routes!(skills::list_versions, skills::add_version))
        .routes(routes!(skills::review_skill))
        .routes(routes!(skills::approve_skill))
        .routes(routes!(skills::discard_skill))
        .routes(routes!(skills::set_default))
        .routes(routes!(skills::session_skills, skills::choose_skills))
        .routes(routes!(skills::skill_collisions))
        .routes(routes!(skills::share_skills))
        .routes(routes!(skills::set_repo_defaults))
        .routes(routes!(
            schedules::list_schedules,
            schedules::create_schedule
        ))
        .routes(routes!(
            schedules::one_schedule,
            schedules::update_schedule,
            schedules::delete_schedule
        ))
        .routes(routes!(schedules::approve_schedule))
        .routes(routes!(schedules::pause_schedule))
        .routes(routes!(schedules::resume_schedule))
        .routes(routes!(schedules::run_schedule_now))
        .routes(routes!(schedules::schedule_runs))
        .routes(routes!(schedules::all_runs))
        .routes(routes!(schedules::read_cadence))
        .routes(routes!(
            agent_teams::list_agent_teams,
            agent_teams::create_agent_team
        ))
        .routes(routes!(
            agent_teams::one_agent_team,
            agent_teams::update_agent_team,
            agent_teams::delete_agent_team
        ))
        .routes(routes!(projects::list_projects, projects::create_project))
        .routes(routes!(
            projects::one_project,
            projects::change_project,
            projects::delete_project
        ))
        .routes(routes!(
            environments::list_environments,
            environments::create_environment
        ))
        .routes(routes!(
            environments::one_environment,
            environments::change_environment,
            environments::delete_environment
        ))
        .routes(routes!(environments::set_environment_repos))
        .routes(routes!(environments::set_environment_variables))
        .routes(routes!(
            environments::set_environment_variable,
            environments::remove_environment_variable
        ))
        .routes(routes!(
            environments::select_environment,
            environments::deselect_environment
        ))
        .routes(routes!(roles::list_roles, roles::create_role))
        .routes(routes!(roles::update_role, roles::delete_role))
        .routes(routes!(roles::set_default_role))
        .routes(routes!(roles::export_role))
        .routes(routes!(roles::role_import_limits))
        .routes(routes!(roles::plan_role_import))
        .routes(routes!(roles::apply_role_import))
        .routes(routes!(secrets::list_secrets))
        .routes(routes!(secrets::replace_secret, secrets::remove_secret))
        .routes(routes!(secrets::reveal_secret))
        .routes(routes!(
            providers::list_providers,
            providers::create_provider
        ))
        .routes(routes!(providers::list_kinds))
        .routes(routes!(providers::probe_provider))
        .routes(routes!(providers::set_client_id))
        .routes(routes!(providers::set_provider_token))
        .routes(routes!(providers::delete_provider))
        .routes(routes!(
            providers::get_identity,
            providers::set_identity,
            providers::clear_identity
        ))
        .routes(routes!(providers::authorize_provider))
        .routes(routes!(
            providers::disconnect_provider,
            providers::update_provider
        ))
        .routes(routes!(providers::list_provider_repos))
        .routes(routes!(sessions::list_sessions, sessions::create_session))
        .routes(routes!(sessions::token_usage))
        .routes(routes!(sessions::end_all_sessions))
        .routes(routes!(sessions::get_session, sessions::destroy_session))
        .routes(routes!(events::list_events))
        .routes(routes!(events::stream_events))
        .routes(routes!(terminal::session_pty))
        .routes(routes!(voice::voice_state))
        .routes(routes!(voice::set_voice_key))
        .routes(routes!(voice::voice_ticket))
        .routes(routes!(sessions::list_files))
        .routes(routes!(sessions::find_files))
        .routes(routes!(sessions::download_file))
        .routes(routes!(sessions::download_archive))
        .routes(routes!(forwards::list_forwards, forwards::create_forward))
        .routes(routes!(forwards::delete_forward))
        .routes(routes!(forwards::preview_address))
        .routes(routes!(
            annotations::list_annotations,
            annotations::keep_annotation,
            annotations::drop_annotations
        ))
        .routes(routes!(annotations::send_annotations))
        .routes(routes!(sessions::stop_session))
        .routes(routes!(sessions::relaunch_session))
        .routes(routes!(sessions::session_persona))
        .routes(routes!(sessions::rename_session))
        .routes(routes!(sessions::set_share))
        .routes(routes!(sessions::set_project))
        .routes(routes!(sessions::push_session))
        .routes(routes!(sessions::commit_session))
        .routes(routes!(sessions::describe_session))
        .routes(routes!(sessions::session_diff))
        .routes(routes!(sessions::open_pull_request))
        .routes(routes!(sessions::session_work))
        .routes(routes!(sessions::add_repo))
        .routes(routes!(conversation::get_conversation))
        .routes(routes!(conversation::stream_conversation))
        .routes(routes!(stream::stream))
        .routes(routes!(tasks::list_tasks))
        .routes(routes!(updates::get_updates))
        .routes(routes!(updates::check_updates))
        .routes(routes!(updates::plan_update))
        .routes(routes!(updates::get_channel, updates::switch_channel))
        .routes(routes!(updates::plan_channel))
        .routes(routes!(updates::list_runs, updates::create_run))
        .routes(routes!(updates::get_run))
        .routes(routes!(updates::cancel_run))
        .routes(routes!(updates::continue_run))
        .routes(routes!(updates::back_up_now))
        .routes(routes!(tasks::get_task))
        .routes(routes!(trackers::list_trackers))
        .routes(routes!(trackers::set_tracker_key))
        .routes(routes!(trackers::disconnect_tracker))
        .routes(routes!(trackers::list_tracker_scopes))
        .routes(routes!(conversation::send_turn))
        .routes(routes!(
            conversation::session_controls,
            conversation::choose_control
        ))
        .routes(routes!(conversation::interrupt_session))
        .routes(routes!(conversation::answer_request))
        .routes(routes!(conversation::attach_file))
}

/// **Every route the contract promises**, which is every route plus the
/// rented ones.
///
/// What `gen-openapi` reads, and therefore what `api/openapi.json` and the
/// three generated clients are.
///
/// Publishing routes almost no installation serves is a deliberate choice
/// and it was taken the other way first. The argument against was that the
/// desktop would generate calls that 404 everywhere; the argument that won
/// is that **a generated method nothing calls does not 404** — the verb is
/// absent with no supplier, so nothing calls these — and that the
/// alternative is one hand-written client beside three generated ones, with
/// four new request bodies that the `spec` job never checks. `api::machines`
/// has the whole of it.
pub fn contract() -> OpenApiRouter<AppState> {
    router().merge(machines::router()).merge(selling::router())
}

/// Every route **this** installation serves.
///
/// [`contract`] when there is a machine supplier, [`router`] when there is
/// not. On a self-hosted Firetower there is not, and this is `router()`
/// exactly — no configuration, no environment variable, nothing logged, and
/// nothing that fails.
///
/// Takes the supplier rather than the whole [`AppState`], which is the only
/// thing it reads. That is what lets
/// [`tests::the_machines_routes_are_absent_without_a_supplier`] ask the
/// question with no database behind it — and an acceptance criterion that
/// needs a Postgres to check is one that gets skipped.
pub fn router_for(
    supplier: Option<&std::sync::Arc<dyn crate::machines::MachineSupplier>>,
    selling: Option<&std::sync::Arc<crate::billing::cloud::Selling>>,
) -> OpenApiRouter<AppState> {
    let mut built = router();
    if supplier.is_some() {
        built = built.merge(machines::router());
    }
    // **Two independent switches**, because they are two different
    // configurations and a deployment can legitimately have either. Renting a
    // machine is `FIRETOWER_MACHINES`; selling an organisation is
    // `FIRETOWER_CLOUD_URL` plus `FIRETOWER_TO_CLOUD_TOKEN`. A self-hosted
    // Firetower has neither and this is `router()` exactly — no variable, no
    // default to override, nothing logged and nothing that fails.
    if selling.is_some() {
        built = built.merge(selling::router());
    }
    built
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A self-hosted Firetower behaves exactly as it does today.**
    ///
    /// The acceptance criterion for this whole seam, and the one worth
    /// asserting rather than reading: with no supplier, the rented-machine
    /// routes are **not there**. Not present and refusing — absent, so a
    /// client that asks gets a 404 from the router and nothing in the
    /// application has an opinion about renting at all.
    ///
    /// `None` is the **normal** state. There is no configuration field for a
    /// supplier, no environment variable, and deliberately nothing logged at
    /// start-up: an installation whose machines are its operator's own is the
    /// product, and a warning would be telling somebody they are missing
    /// something they are not.
    ///
    /// The second half matters as much as the first. Without it this test
    /// would pass against a build where `machines::router()` was empty, or
    /// where the merge had been deleted — which is the same green for the
    /// opposite reason.
    #[test]
    fn the_machines_routes_are_absent_without_a_supplier() {
        let (_, without) = router_for(None, None).split_for_parts();
        let leaked: Vec<&String> = without
            .paths
            .paths
            .keys()
            .filter(|path| path.contains("machines"))
            .collect();
        assert!(
            leaked.is_empty(),
            "an installation with no machine supplier is serving \
             rented-machine routes: {leaked:?}"
        );

        // And with one, all four arrive — so the assertion above is about the
        // mounting and not about the routes failing to exist.
        let supplier: std::sync::Arc<dyn crate::machines::MachineSupplier> =
            std::sync::Arc::new(crate::machines::FakeSupplier::new());
        let (_, with) = router_for(Some(&supplier), None).split_for_parts();
        for expected in [
            "/api/v1/machines",
            "/api/v1/machines/shapes",
            "/api/v1/machines/{reference}",
            "/api/v1/machines/{reference}/resize",
        ] {
            assert!(
                with.paths.paths.contains_key(expected),
                "{expected} is missing from an installation that does have a \
                 supplier"
            );
        }

        // Every route an installation always has is still there, unchanged.
        let (_, always) = router().split_for_parts();
        for path in always.paths.paths.keys() {
            assert!(
                with.paths.paths.contains_key(path),
                "{path} went missing when the machines routes were added"
            );
        }
    }

    /// **The other direction, and the reason the switch exists.** With
    /// `FIRETOWER_MACHINES=fake`, the four routes are mounted and the
    /// catalogue answers.
    ///
    /// The test above proves a Firetower told nothing serves nothing. On its
    /// own that is also true of a build where the supplier could not be
    /// constructed at all, which is what this one was for a while: `machines`
    /// was hard-coded `None` and nothing could change it. This asserts the
    /// capability is reachable from configuration — the switch, the mounting
    /// and a supplier that answers, in the order a deployment meets them.
    ///
    /// `machines::switch::chosen` rather than the environment, deliberately:
    /// a test that set `FIRETOWER_MACHINES` would set it for every other
    /// test in this binary, including the two that assert an absence.
    #[tokio::test]
    async fn the_machines_routes_are_there_when_the_fake_is_switched_on() {
        let supplier = crate::machines::switch::chosen(Some("fake"), None, None, None, None)
            .await
            .expect("FIRETOWER_MACHINES=fake did not produce a supplier");

        let (_, with) = router_for(Some(&supplier), None).split_for_parts();
        for expected in [
            "/api/v1/machines",
            "/api/v1/machines/shapes",
            "/api/v1/machines/{reference}",
            "/api/v1/machines/{reference}/resize",
        ] {
            assert!(
                with.paths.paths.contains_key(expected),
                "{expected} is not served by an installation that asked for the fake"
            );
        }

        // And the supplier behind them has something to sell, because four
        // mounted routes over an empty catalogue is a screen with nothing on
        // it — which is what somebody turning this on would see.
        let shapes = supplier
            .catalogue()
            .await
            .expect("the fake could not answer with a catalogue");
        assert!(
            shapes.iter().any(|s| s.code.as_str() == "standard-4x16"),
            "the shape the shared fixture names is not on offer: {:?}",
            shapes.iter().map(|s| s.code.as_str()).collect::<Vec<_>>()
        );
    }

    /// **The published contract does promise them, and that is the point.**
    ///
    /// `gen-openapi` reads [`contract`], so the four rented-machine routes
    /// are in `api/openapi.json` and in all three generated clients. This
    /// and the test above are a pair, and the pair is the whole design:
    /// **published, and still not served.** A generated method nothing calls
    /// does not 404, and the gate that stops it being called is the verb
    /// being absent in the interface.
    ///
    /// It was the other way round first. If this test is ever changed back,
    /// the thing to change back with it is the hand-written client that
    /// replaces the generated one.
    #[test]
    fn the_published_contract_carries_the_rented_machine_routes() {
        let (_, api) = contract().split_for_parts();
        for expected in [
            "/api/v1/machines",
            "/api/v1/machines/shapes",
            "/api/v1/machines/{reference}",
            "/api/v1/machines/{reference}/resize",
        ] {
            assert!(
                api.paths.paths.contains_key(expected),
                "{expected} is not in the published contract, so no client \
                 generates a method for it and somebody will hand-write one"
            );
        }

        // And the contract is a superset of what every installation has,
        // rather than a different document that happens to overlap.
        let (_, always) = router().split_for_parts();
        for path in always.paths.paths.keys() {
            assert!(api.paths.paths.contains_key(path));
        }
    }

    /// **Nothing is logged about a missing supplier.** Row 4 of the gate.
    ///
    /// Asserted by reading the source rather than by capturing a log,
    /// because the thing being asserted is an absence across start-up and
    /// there is no moment to attach a subscriber to that would catch all of
    /// it. The grep is narrow on purpose: it looks for a line *about the
    /// supplier* at any level, which is the regression — a well-meaning
    /// `warn!("no machine supplier configured")` added by somebody who read
    /// the `None` as a gap.
    ///
    /// **It is half of the criterion and the other half is measured.** This
    /// catches a line that would be *written*;
    /// `machines::switch::tests::an_installation_that_was_told_nothing_reads_one_variable`
    /// catches a variable that would be *read*, by handing `from_reader` an
    /// environment that records what it was asked for. The two were one
    /// claim — "no variable read, nothing logged" — and only one of them had
    /// a test, which stopped being affordable when the deployment's own
    /// credential became a second way into the cloud arm: that variable is
    /// set on every selling deployment, and reading it early would turn
    /// renting on for somebody who never asked.
    #[test]
    fn nothing_about_a_missing_supplier_is_logged() {
        for (file, source) in [
            ("lib.rs", include_str!("lib.rs")),
            ("machines/cloud.rs", include_str!("machines/cloud.rs")),
            // The file that now chooses a supplier, and so the file where a
            // start-up line about not having one would most naturally be
            // added. It does log — about a value somebody *set* — and none
            // of those lines is about an absence.
            ("machines/switch.rs", include_str!("machines/switch.rs")),
            // And the file that now holds the credential, which is the other
            // place a start-up line about an absence would be added — this
            // one does not log at all, and the assertion is what keeps that
            // true.
            (
                "machines/credential.rs",
                include_str!("machines/credential.rs"),
            ),
            // And the file the machines path now reads a credential *name*
            // out of. It is selling's, it logs about selling, and a line
            // here about an installation that rents nothing would reach the
            // same self-hoster — which is why it joined this list when the
            // two paths started sharing a constant.
            ("billing/cloud.rs", include_str!("billing/cloud.rs")),
        ] {
            for line in source.lines() {
                let code = line.trim_start();
                if code.starts_with("//") {
                    continue;
                }
                let logging = ["tracing::warn!", "tracing::info!", "tracing::error!"]
                    .iter()
                    .any(|m| code.contains(m));
                assert!(
                    !(logging && code.to_lowercase().contains("supplier")),
                    "{file} logs about the machine supplier: {code}\n\nAn \
                     unconfigured supplier is the normal case, not a degraded \
                     one, and a line at start-up tells a self-hoster they are \
                     missing something they are not."
                );
            }
        }
    }

    #[test]
    fn error_codes_map_to_sensible_statuses() {
        assert_eq!(ErrorCode::NotFound.status(), StatusCode::NOT_FOUND);
        assert_eq!(ErrorCode::HostUnreachable.status(), StatusCode::CONFLICT);
        assert_eq!(
            ErrorCode::Internal.status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    /// Every other code answering 401 would sign somebody out.
    ///
    /// The interface treats a 401 as "this session has ended": it forgets the
    /// token and goes to the sign-in screen. `ProviderNotConnected` and
    /// `RepoAccessDenied` were both 401 once, so a GitHub authorization nobody
    /// had done yet — asked for by the tasks list, the repository picker, and
    /// the issue chips while somebody was typing — logged them out of Firetower
    /// instead of saying which git host needed connecting.
    #[test]
    fn only_not_knowing_who_somebody_is_answers_401() {
        for code in [
            ErrorCode::InvalidRequest,
            ErrorCode::NotFound,
            ErrorCode::NoCapacity,
            ErrorCode::HostUnreachable,
            ErrorCode::RepoNotConnected,
            ErrorCode::SessionEnded,
            ErrorCode::ProviderNotConfigured,
            ErrorCode::ProviderNotConnected,
            ErrorCode::RepoAccessDenied,
            ErrorCode::RepoUnreachable,
            ErrorCode::RepoUnusable,
            ErrorCode::RepoInUse,
            ErrorCode::ActionFailed,
            ErrorCode::PasswordChangeRequired,
            ErrorCode::Forbidden,
            ErrorCode::Internal,
        ] {
            assert_ne!(
                code.status(),
                StatusCode::UNAUTHORIZED,
                "{code:?} answers 401, which the interface reads as a session that has ended"
            );
        }

        assert_eq!(ErrorCode::Unauthorized.status(), StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn an_error_serialises_with_a_code_the_interface_can_switch_on() {
        let json = serde_json::to_string(&ApiError::new(
            ErrorCode::HostUnreachable,
            "fire-02 isn't responding",
        ))
        .unwrap();
        assert!(json.contains("\"code\":\"HostUnreachable\""), "{json}");
    }

    /// **No two schemas claim one name, and this was found the expensive
    /// way.**
    ///
    /// `components(schemas(...))` above is a **flat namespace keyed by each
    /// type's last path segment**. Two types in different modules with the
    /// same final name are one entry: utoipa keeps whichever it saw, writes
    /// one `#/components/schemas/<Name>`, and says nothing. Every `$ref` to
    /// either then points at the survivor.
    ///
    /// It happened. `crate::invitations::InvitationOutcome` was written as
    /// `Outcome`, `ft_core::schedule::Outcome` was already registered, and
    /// both generated clients came out declaring the invitation field as
    /// `clean | kept | needs_you | overran | unknown` — the *scheduler's*
    /// values, on a field that can only ever hold `joined`, `waiting` or
    /// `accountCreated`. `just gen-check` passed, because the output was
    /// exactly what the sources produced; the sources were wrong.
    ///
    /// **So the check is on the list rather than on the document**, which is
    /// the only side the collision is visible from: by the time the document
    /// exists there is one entry where there should have been two, and
    /// nothing in it records that anything was dropped. This reads the list
    /// out of this file — the way `isolation::rls` counts `.unguarded()` in
    /// source — takes the last segment of each path, and refuses a repeat.
    #[test]
    fn no_two_schemas_claim_one_name() {
        let source = include_str!("api.rs");
        let opened = source
            .find("components(schemas(")
            .expect("the schema list is declared with `components(schemas(`");
        let list = &source[opened + "components(schemas(".len()..];
        // To the matching close, counting depth: entries carry `::` and no
        // brackets, so the first unbalanced `)` ends the list.
        let mut depth = 1usize;
        let mut end = 0usize;
        for (at, c) in list.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = at;
                        break;
                    }
                }
                _ => {}
            }
        }
        assert!(end > 0, "the schema list is not closed");

        let mut seen: std::collections::BTreeMap<&str, Vec<&str>> = Default::default();
        for entry in list[..end].split(',') {
            let path = entry.trim();
            if path.is_empty() || path.starts_with("//") {
                continue;
            }
            let name = path.rsplit("::").next().expect("a path has a last segment");
            seen.entry(name).or_default().push(path);
        }
        assert!(
            seen.len() > 100,
            "only {} schemas were read out of the list, so the parser above has \
             drifted from the file and this test is asserting about nothing",
            seen.len()
        );

        let clashing: Vec<String> = seen
            .iter()
            .filter(|(_, paths)| paths.len() > 1)
            .map(|(name, paths)| format!("{name}: {paths:?}"))
            .collect();
        assert!(
            clashing.is_empty(),
            "two or more types are registered under one schema name, and the \
             contract can only hold one of them — every `$ref` to either will \
             point at whichever utoipa kept, with nothing to say so:\n{}\n\n\
             Rename the Rust type. `#[schema(as = …)]` would also work and is \
             worse: the collision then returns the moment somebody adds a \
             third type with the plain name.",
            clashing.join("\n")
        );
    }

    #[test]
    fn the_document_describes_every_route() {
        let doc = ApiDoc::openapi();
        let json = serde_json::to_string(&doc).unwrap();
        for path in [
            "/api/v1/bootstrap",
            "/api/v1/sessions",
            "/api/v1/hosts",
            "/api/v1/events",
        ] {
            assert!(
                json.contains(path) || router().split_for_parts().1.paths.paths.contains_key(path),
                "{path} is missing from the contract"
            );
        }
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        Self::from(anyhow::Error::from(error))
    }
}

#[cfg(test)]
mod execution_tests;
