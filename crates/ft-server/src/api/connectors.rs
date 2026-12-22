//! Connecting a connector, as the person who asked.
//!
//! Four routes and one of them is not an API call at all: the callback is a
//! browser landing on the control plane, so it answers with a page a person
//! reads rather than with JSON.
//!
//! **The authorization is per person and the connector is not.** A connector
//! travels with a plugin through a directory or a profile; the token it needs
//! does not. So every route here is about `me`, and a colleague reading the
//! same plugin's row sees their own answer.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::access::{acting_in, whoever};
use super::{Acting, ApiError, ApiResult, AppState, ErrorCode};
use crate::auth::Principal;
use crate::connectors::{self, Discovered};
use crate::vault::Key;

/// Where a browser comes back to.
///
/// Loopback, which RFC 8252 is explicit about for a client that is not a
/// hosted web application — and which every server offering dynamic
/// registration accepts.
///
/// **`api_url` and not `public_url`.** The second is where a *person* opens
/// Firetower, and in development that is a separate dev server on another
/// port: a redirect built from it sends the browser somewhere that does not
/// serve this route, and the authorization is lost at the last step with
/// nothing to say why. In production the two are one origin.
fn redirect_uri(state: &AppState) -> String {
    format!("{}/api/v1/connectors/callback", state.api_url)
}

/// Whether **you** are connected, and how this one is authorized at all.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorState {
    /// Where the browser comes back to, for somebody registering an
    /// application by hand. **Said rather than guessed**: it is built from
    /// `api_url`, and the difference between that and the address a person
    /// types in the app is the mistake that loses an authorization at the
    /// last step with nothing to say why.
    pub redirect_uri: String,
    /// `none`, `borrow-git` or `oauth`. What the row on the screen says about
    /// what pressing Connect will do.
    pub auth: String,
    /// What the agent calls this server.
    pub server: String,
    pub url: String,
    /// Whether this person holds a credential for it.
    pub connected: bool,
    /// Why it cannot be connected here, when that is the answer. A connector
    /// whose git host nobody has authorized is not broken — it is waiting on
    /// a different screen, and saying so is cheaper than a failed attempt.
    pub blocked: Option<String>,
    /// Exactly what will be asked for, already narrowed by what the entry
    /// said it needs. **Shown because a consent screen has to carry them**:
    /// Google refuses the whole authorization over one scope nobody
    /// configured, and "it didn't work" is all the person doing the
    /// configuring would otherwise get.
    pub scopes: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    /// Send the person's browser here.
    pub authorize_url: String,
}

#[derive(Debug, Deserialize)]
pub struct Returned {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[utoipa::path(
    get, path = "/api/v1/connectors/{id}", tag = "connectors",
    params(("id" = String, Path, description = "The plugin the connector belongs to")),
    responses((status = 200, body = ConnectorState), (status = 404, body = ApiError)),
)]
pub(super) async fn connector_state(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<ConnectorState>> {
    let me = whoever(&principal)?;
    let org = acting_in(&principal)?;
    let row = one(&state, &id).await?;

    let (connected, blocked) = match row.auth.as_str() {
        "borrow-git" => {
            let hosts = state.connections.all().await;
            let host = row.borrow.as_deref().and_then(|kind| {
                hosts
                    .iter()
                    .find(|h| h.kind.id == kind && h.configured())
                    .cloned()
            });
            // **There is nothing to press here, either way.** This connector
            // has no browser flow of its own — it reads the token that host
            // already holds — so an unconnected one is not a button that
            // would fail, it is a sentence naming the screen that fixes it.
            let held = match &host {
                Some(conn) => super::git_token(
                    &state,
                    org,
                    conn,
                    me.id.as_str(),
                    "reading a connector's state",
                )
                .await
                .is_some(),
                None => false,
            };
            let where_to = format!(
                "Connect {} under Git hosts and this comes with it — the connector reads the \
                 token you already have there rather than asking for a second one.",
                host.as_ref()
                    .map(|h| h.label.clone())
                    .unwrap_or_else(|| row.borrow.clone().unwrap_or_else(|| "that host".into()))
            );
            (held, (!held).then_some(where_to))
        }
        "oauth" => (
            state
                .vault
                .holds(Key::of(
                    org,
                    crate::vault::CONNECTOR,
                    &connectors::credential_key(state.skills.pool(), org, &id).await,
                    me.id.as_str(),
                ))
                .await
                .unwrap_or(false),
            None,
        ),
        _ => (true, None),
    };

    // What the server offered, as discovery recorded it, bounded by what the
    // entry asked to be narrowed to — which is what `client_for` will send.
    let offered: Option<String> =
        sqlx::query_scalar("SELECT scopes FROM connector_clients WHERE skill_id = $1")
            .bind(&id)
            .fetch_optional(state.skills.pool())
            .await
            .ok()
            .flatten();
    let wanted: Option<String> =
        sqlx::query_scalar("SELECT scopes FROM connectors WHERE skill_id = $1 AND org_id = $2")
            .bind(&id)
            .bind(org.as_str())
            .fetch_optional(state.skills.pool())
            .await
            .ok()
            .flatten();

    Ok(Json(ConnectorState {
        redirect_uri: redirect_uri(&state),
        auth: row.auth,
        server: row.server,
        url: row.url,
        connected,
        blocked,
        scopes: connectors::narrowed(offered.as_deref(), wanted.as_deref()),
    }))
}

#[utoipa::path(
    post, path = "/api/v1/connectors/{id}/connect", tag = "connectors",
    params(("id" = String, Path, description = "The plugin the connector belongs to")),
    responses(
        (status = 200, body = Opened, description = "Open this in the person's browser"),
        (status = 400, body = ApiError),
        (status = 404, body = ApiError),
    ),
)]
pub(super) async fn connect(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Opened>> {
    let me = whoever(&principal)?;
    // **Read here and nowhere else on this flow.** The callback that finishes
    // this authorization is a redirect from somebody else's server and has no
    // principal at all, so this request is the last moment anything knows
    // which organisation the connection is for. It goes on the row.
    let org = acting_in(&principal)?.clone();
    let row = one(&state, &id).await?;
    if row.auth != "oauth" {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "this connector does not authorize in a browser".to_string(),
        ));
    }

    let (found, client_id) = client_for(&state, &org, &id, &row.url).await?;
    let pkce = connectors::Pkce::new();
    // The handle the browser carries. Random and single-use: it is the only
    // thing tying a callback back to the person who started it.
    let handle = {
        use chacha20poly1305::aead::rand_core::RngCore;
        let mut raw = [0u8; 24];
        chacha20poly1305::aead::OsRng.fill_bytes(&mut raw);
        ft_proto::encode(&raw).replace(['+', '/', '='], "")
    };

    remember_pending(
        state.skills.pool(),
        &handle,
        &id,
        me.id.as_str(),
        &org,
        &pkce.verifier,
    )
    .await
    .map_err(|e| ApiError::new(ErrorCode::ActionFailed, format!("starting it: {e}")))?;

    Ok(Json(Opened {
        authorize_url: connectors::authorize_url(
            &found,
            &client_id,
            &redirect_uri(&state),
            &handle,
            &pkce,
        ),
    }))
}

/// Where the browser lands. **Not an API route** — a person is looking at it.
#[utoipa::path(
    get, path = "/api/v1/connectors/callback", tag = "connectors",
    responses((status = 200, description = "A page saying what happened")),
)]
pub(super) async fn connector_callback(
    State(state): State<AppState>,
    Query(back): Query<Returned>,
) -> impl IntoResponse {
    match finish(&state, back).await {
        Ok(name) => (
            StatusCode::OK,
            Html(page(
                "Connected",
                &format!("{name} is connected. You can close this tab."),
            )),
        ),
        Err(why) => (StatusCode::BAD_REQUEST, Html(page("Not connected", &why))),
    }
}

/// An authorization that left for a browser, taken back off its row.
///
/// Everything the callback knows. It arrives with an authorization code and a
/// random handle and nothing else — no session, no principal, no
/// organisation — so every one of these fields is something the request that
/// *started* the authorization wrote down for it.
struct Pending {
    skill_id: String,
    owner: String,
    verifier: String,
    /// Which organisation this connection is being made for.
    ///
    /// An [`crate::org::Org`] rather than a `String`, so that what comes off
    /// the row is the same entitlement type every other scoped call site
    /// takes, and the vault key built from it cannot be built from anything
    /// looser. [`crate::org::Org::resolved`] is crate-visible for exactly
    /// this: the resolution paths and what reads their answer back.
    org: crate::org::Org,
}

/// Write down an authorization that is about to leave for a browser.
///
/// Its own function so that the organisation cannot be left off by the next
/// caller, and so a test can plant one without standing up an OAuth server.
async fn remember_pending(
    pool: &crate::db::Pool,
    handle: &str,
    skill_id: &str,
    owner: &str,
    org: &crate::org::Org,
    verifier: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO connector_pending (state, skill_id, owner, org_id, verifier) \
         VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(handle)
    .bind(skill_id)
    .bind(owner)
    .bind(org.as_str())
    .bind(verifier)
    .execute(pool)
    .await?;
    Ok(())
}

/// Take an authorization back, once.
///
/// **Deliberately not filtered by organisation, and this is the one query in
/// the module that needs saying so.** `state` is a 192-bit random handle and
/// `connector_pending`'s primary key — globally unique by construction, which
/// `docs/global-uniques.md` records and which it has to stay, because it is
/// matched on the way back from a provider that knows nothing about
/// organisations. There is nothing to narrow to: the row *is* where the
/// organisation comes from.
///
/// The delete is the match, so a replayed callback finds nothing.
///
/// ## Unguarded, and the `WHERE` clause was only half of it
///
/// **A statement with no organisation in it is not therefore unscoped**, and
/// the paragraph above said the first half and stopped. `connector_pending`
/// gained `org_id` in `20261205120000`, a day before slice D, so the
/// catalogue loop in `20261206120000` gave it the `org_isolation` policy
/// along with every other org-bearing table — and the policy is set from
/// `db::pool::Key` rather than from anything on the line. So this statement
/// was held to whichever organisation the handle it ran through had resolved,
/// which is the **installation's**. The row it is looking for may
/// belong to another, and then there is no row: the browser coming back from
/// GitHub is told the authorization has already been used, the pending row is
/// left behind, and nothing says why.
///
/// It is the same circularity `org::of_installation` is unguarded for, in a
/// smaller place. The row is what *answers* which organisation this
/// authorization is for; a read of it that already had to know could never
/// run. So it is the second shape in `docs/org-scoping.md` — asked before
/// there is an organisation to be held to — and it goes on the
/// `Pool::unguarded` list with the rest.
///
/// **It discloses nothing.** The key is 192 random bits and the delete
/// consumes the row, so a caller reaching a row at all has proved possession
/// of a handle that was minted for it; there is no id to guess and nothing to
/// enumerate. The *write* needs no opt-out and does not have one —
/// [`remember_pending`] runs on the request's own keyed handle and binds the
/// organisation it resolved. Only the read has to find out.
async fn claim_pending(
    pool: &crate::db::Pool,
    handle: &str,
) -> Result<Option<Pending>, sqlx::Error> {
    use sqlx::Row as _;
    let row = sqlx::query(
        "DELETE FROM connector_pending WHERE state = $1 \
         RETURNING skill_id, owner, org_id, verifier",
    )
    .bind(handle)
    .fetch_optional(&pool.unguarded())
    .await?;

    Ok(row.map(|row| Pending {
        skill_id: row.get("skill_id"),
        owner: row.get("owner"),
        verifier: row.get("verifier"),
        org: crate::org::Org::resolved(row.get::<String, _>("org_id")),
    }))
}

async fn finish(state: &AppState, back: Returned) -> Result<String, String> {
    if let Some(e) = back.error {
        // The server's own words, which say more than ours would: a declined
        // consent screen and an expired code are different things.
        return Err(back.error_description.unwrap_or(e));
    }
    let (code, handle) = match (back.code, back.state) {
        (Some(c), Some(s)) => (c, s),
        _ => return Err("that callback carried no authorization code".into()),
    };

    let Pending {
        skill_id,
        owner,
        verifier,
        // **This is why the column exists.** The callback is a redirect from
        // somebody else's authorization server: unauthenticated by
        // construction, with no principal and no request context to ask. It
        // used to resolve the installation's organisation, which is right for
        // exactly as long as an installation holds one and silently wrong the
        // moment it holds two — a customer's GitHub credential sealed into
        // another organisation's vault.
        //
        // Not a second resolver. `docs/org-scoping.md` is explicit that there
        // is one, and this is the answer it already gave on the request that
        // started the authorization, carried across the gap the browser
        // opens.
        org,
    } = claim_pending(state.skills.pool(), &handle)
        .await
        .map_err(|e| e.to_string())?
        // Consumed on use, so a replayed callback finds nothing — which is the
        // same answer as one the control plane restarted out from under.
        .ok_or("that authorization has already been used, or this Firetower restarted during it")?;

    // **The one place off a request that keys its own state.** Everywhere
    // else [`crate::api::Acting`] does it at the door, from the principal;
    // this callback has no principal to read one off, so it reads the
    // organisation the request that *started* the authorization wrote down
    // and keys the state to that instead. Same seam, same
    // [`crate::org::Org`], and the reads below — the connector row, the
    // shared credential name — are then held to the organisation the
    // authorization belongs to rather than to the installation's.
    let state = &state.acting_in(&org);

    let connector = one(state, &skill_id).await.map_err(|e| e.message.clone())?;
    let (found, client_id) = client_for(state, &org, &skill_id, &connector.url)
        .await
        .map_err(|e| e.message.clone())?;

    // **The secret, when this application has one.** A client somebody
    // registered by hand is usually confidential — GitHub's OAuth apps have
    // no public mode at all — and a token request without it is refused with
    // `invalid_client`, which reads as a bad code rather than a missing
    // secret.
    let shared = connectors::credential_key(state.skills.pool(), &org, &skill_id).await;
    let secret = state
        .vault
        .get(
            crate::vault::Key::of(&org, crate::vault::CONNECTOR_CLIENT, &shared, ""),
            "authorizing a connector",
        )
        .await
        .ok()
        .flatten();

    let grant = connectors::exchange(
        &found,
        &client_id,
        secret.as_ref().map(|s| s.as_str()),
        &code,
        &redirect_uri(state),
        &verifier,
    )
    .await
    .map_err(|e| format!("{e:#}"))?;

    state
        .vault
        .put(
            Key::of(
                &org,
                crate::vault::CONNECTOR,
                &connectors::credential_key(state.skills.pool(), &org, &skill_id).await,
                &owner,
            ),
            &grant.to_stored(),
            "connected a plugin's connector",
        )
        .await
        .map_err(|e| format!("storing it: {e}"))?;

    Ok(connector.server)
}

#[utoipa::path(
    delete, path = "/api/v1/connectors/{id}", tag = "connectors",
    params(("id" = String, Path, description = "The plugin the connector belongs to")),
    responses((status = 204, description = "Forgotten"), (status = 404, body = ApiError)),
)]
pub(super) async fn disconnect(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let me = whoever(&principal)?;
    let org = acting_in(&principal)?;
    // **Yours and only yours.** Disconnecting takes your credential out and
    // leaves everybody else's, which is the whole shape of the thing: the
    // connector is shared and the authorization is not.
    state
        .vault
        .forget(
            Key::of(
                org,
                crate::vault::CONNECTOR,
                &connectors::credential_key(state.skills.pool(), org, &id).await,
                me.id.as_str(),
            ),
            "disconnected a plugin's connector",
        )
        .await
        .map_err(|e| ApiError::new(ErrorCode::ActionFailed, format!("forgetting it: {e}")))?;
    Ok(StatusCode::NO_CONTENT)
}

/// The connector row, refused as a 404 when the plugin has none.
async fn one(state: &AppState, id: &str) -> Result<crate::skills::SessionConnector, ApiError> {
    state
        .skills
        .connector_of(id)
        .await
        .map_err(|e| ApiError::new(ErrorCode::ActionFailed, format!("reading it: {e}")))?
        .ok_or_else(|| ApiError::not_found("connector"))
}

/// What this connector's authorization server told us, discovered once.
///
/// Cached in `connector_clients` rather than re-walked per press: discovery is
/// three round trips to somebody else's server, and the registration it
/// produces identifies *Firetower* rather than a person, so everybody here
/// shares one.
async fn client_for(
    state: &AppState,
    org: &crate::org::Org,
    id: &str,
    url: &str,
) -> Result<(Discovered, String), ApiError> {
    use sqlx::Row as _;
    let pool = state.skills.pool();
    // **Read before either branch, because both have to narrow.** It was
    // applied only where discovery runs, so the first press of Connect asked
    // for the curated set and every press after it — once a client id was
    // stored and the early return took over — asked for everything the
    // server advertises. Measured on Drive: one scope, then three.
    let wanted: Option<String> =
        sqlx::query_scalar("SELECT scopes FROM connectors WHERE skill_id = $1 AND org_id = $2")
            .bind(id)
            .bind(org.as_str())
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    let held = sqlx::query(
        "SELECT resource, authorize_url, token_url, register_url, client_id, scopes \
           FROM connector_clients WHERE skill_id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| ApiError::new(ErrorCode::ActionFailed, e.to_string()))?;

    if let Some(r) = held {
        if let Some(client_id) = r.get::<Option<String>, _>("client_id") {
            return Ok((
                Discovered {
                    name: None,
                    resource: r.get("resource"),
                    authorize_url: r.get("authorize_url"),
                    token_url: r.get("token_url"),
                    register_url: r.get("register_url"),
                    scopes: connectors::narrowed(
                        r.get::<Option<String>, _>("scopes").as_deref(),
                        wanted.as_deref(),
                    ),
                },
                client_id,
            ));
        }
    }

    let mut found = connectors::discover(url)
        .await
        .map_err(|e| ApiError::new(ErrorCode::ActionFailed, format!("{e:#}")))?;
    // **What the entry says it needs, bounded by what the server offers.**
    // Gmail advertises twenty scopes including the whole mailbox and delete;
    // an entry that wants to read, compose and send should ask for that and
    // nothing else. `narrowed` can only subtract, so a catalogue from a
    // repository nobody here wrote cannot widen what is requested.
    found.scopes = connectors::narrowed(found.scopes.as_deref(), wanted.as_deref());
    // **Says where the answer is, because there is one.** This sentence was
    // written before `set_client` existed and still ended "which Firetower
    // cannot do for you yet" — so somebody pressing Connect on one of the
    // eleven servers that register nothing was told the product could not
    // help, with the form that does it on the same screen.
    let at = found.register_url.clone().ok_or_else(|| {
        ApiError::new(
            ErrorCode::ConnectorNeedsClient,
            "this server does not hand out clients, so it needs an OAuth application you \
             create once. Open it and use Set it up — the form has the redirect URL to paste \
             and a link to the right page."
                .to_string(),
        )
    })?;
    let registered = match connectors::register(&at, &redirect_uri(state)).await {
        Ok(got) => got,
        // **A server that advertises registration and then refuses it is the
        // same problem as one that advertises none.** Figma publishes
        // `api.figma.com/v1/oauth/mcp/register` and answers `403 Forbidden`,
        // so the row offered a Connect button that could only ever fail, and
        // failed with somebody else's error text. `needs_a_client` records
        // what we just learned, which flips the row to "Set it up" — the
        // answer was always there, we were just taking the server's word for
        // what it could do instead of finding out.
        Err(e) => {
            tracing::info!(
                connector = %id, at = %at,
                "registration was refused, so this one needs an application by hand: {e:#}"
            );
            needs_a_client(state, id, &found).await;
            return Err(ApiError::new(
                ErrorCode::ConnectorNeedsClient,
                "this server offers to hand out clients and then refuses, so it needs an \
                 OAuth application you create once. Open it and use Set it up — the form has \
                 the redirect URL to paste and a link to the right page."
                    .to_string(),
            ));
        }
    };

    sqlx::query(
        "INSERT INTO connector_clients \
           (skill_id, resource, authorize_url, token_url, register_url, client_id, scopes) \
         VALUES ($1,$2,$3,$4,$5,$6,$7) \
         ON CONFLICT (skill_id) DO UPDATE SET \
           resource = excluded.resource, authorize_url = excluded.authorize_url, \
           token_url = excluded.token_url, register_url = excluded.register_url, \
           client_id = excluded.client_id, scopes = excluded.scopes",
    )
    .bind(id)
    .bind(&found.resource)
    .bind(&found.authorize_url)
    .bind(&found.token_url)
    .bind(&found.register_url)
    .bind(&registered.client_id)
    .bind(&found.scopes)
    .execute(pool)
    .await
    .map_err(|e| ApiError::new(ErrorCode::ActionFailed, e.to_string()))?;

    Ok((found, registered.client_id))
}

/// The page a browser lands on. Plain, self-contained, and it says what to do
/// next rather than only what happened.
fn page(title: &str, says: &str) -> String {
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><title>{title} — Firetower</title>
<style>body{{margin:0;min-height:100vh;display:grid;place-items:center;background:#f2f2f3;
color:#47474d;font:16px/1.6 ui-sans-serif,-apple-system,system-ui,sans-serif}}
main{{max-width:36rem;padding:40px;text-align:center}}
h1{{font-size:24px;color:#161617;margin:0 0 8px;letter-spacing:-.02em}}
p{{margin:0}}</style></head>
<body><main><h1>{title}</h1><p>{says}</p></main></body></html>"#,
        title = html(title),
        says = html(says),
    )
}

/// The server's own error text lands in this page, so it is escaped.
fn html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// An address somebody pasted.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FromUrl {
    pub url: String,
}

/// What the server turned out to be, before anybody commits to it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Probed {
    /// The name the plugin will take, derived from the address.
    pub name: String,
    /// `oauth` or `none`, as the server itself answered.
    pub auth: String,
    /// What it will reach, which is the one fact worth reading before saying yes.
    pub host: String,
    /// What it publishes as its scopes, when it publishes any.
    pub scopes: Option<String>,
    /// Its own mark, as a data URI, when its site serves one.
    ///
    /// Inline rather than a URL: this is shown in a review before anything is
    /// stored, and the app must not be made to fetch from somebody else's
    /// origin to draw a row.
    pub logo: Option<String>,
}

/// A name from an address.
///
/// `mcp.linear.app` is Linear and `api.githubcopilot.com` is githubcopilot —
/// the subdomain everybody uses for this is noise, and the suffix is never the
/// name. Editable afterwards, because a guess from a hostname is a guess.
fn name_from(url: &str) -> String {
    let host = reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default();
    let parts: Vec<&str> = host.split('.').filter(|p| !p.is_empty()).collect();
    let middle = match parts.as_slice() {
        [] => "connector",
        // Drop a leading `mcp`/`api` and the public suffix, and take what is
        // left of the registrable name.
        [first, rest @ ..] if matches!(*first, "mcp" | "api") && rest.len() >= 2 => rest[0],
        [_, second, ..] if parts.len() >= 3 => second,
        [first, ..] => first,
    };
    as_name(middle)
}

/// Free text as a skill name.
///
/// **Not `slug_of`.** That one joins words with an underscore, because it
/// builds the segment of a placed path; a skill name forbids underscores, so
/// routing a typed name through it rejected every name with a space or a
/// hyphen in it — which is most of the names somebody would type.
fn as_name(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.extend(ch.to_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-');
    if out.is_empty() {
        "connector".into()
    } else {
        out.chars()
            .take(64)
            .collect::<String>()
            .trim_matches('-')
            .to_string()
    }
}

/// The scheme and host of a URL, with nothing after it.
fn origin_of(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    Some(format!("{}://{}", u.scheme(), u.host_str()?))
}

/// Where a brand's mark is likely to be, best guess first.
///
/// **The authorization server is not reliably the brand's site.** Linear's
/// issuer is `mcp.linear.app`, which serves no page at all, while the mark is
/// one label up at `linear.app`. So each origin is also tried with its leading
/// label dropped, which turns `mcp.linear.app` into `linear.app` and
/// `mcp.sentry.dev` into `sentry.dev`. Two-label hosts are left alone, because
/// dropping a label there leaves a public suffix rather than a site.
fn brand_origins(issuer: Option<&str>, endpoint: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for from in [issuer, Some(endpoint)].into_iter().flatten() {
        let Some(origin) = origin_of(from) else {
            continue;
        };
        for at in [origin.clone()].into_iter().chain(parent_of(&origin)) {
            if !out.contains(&at) {
                out.push(at);
            }
        }
    }
    out
}

/// An origin with its leading hostname label removed, when there is one to spare.
fn parent_of(origin: &str) -> Option<String> {
    let (scheme, host) = origin.split_once("://")?;
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 3 {
        return None;
    }
    Some(format!("{scheme}://{}", labels[1..].join(".")))
}

/// A published name, as somebody would say it.
///
/// Measured: the two servers that publish one call themselves "Zernio MCP
/// Server" and "Notion MCP (Beta)". A library row is already a list of MCP
/// servers, so repeating it on every row is noise — and a release qualifier
/// belongs to a version rather than to a name.
fn tidy(said: &str) -> String {
    let mut out = said.trim().to_string();
    for tail in [" MCP Server", " MCP server", " (Beta)", " (beta)", " MCP"] {
        if let Some(rest) = out.strip_suffix(tail) {
            out = rest.trim().to_string();
        }
    }
    if out.is_empty() {
        said.trim().to_string()
    } else {
        out
    }
}

#[utoipa::path(
    post, path = "/api/v1/connectors/from-url", tag = "connectors",
    request_body = FromUrl,
    responses(
        (status = 200, body = Probed, description = "What that address turned out to be"),
        (status = 400, body = ApiError),
    ),
)]
pub(super) async fn probe_url(
    State(_state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<FromUrl>,
) -> ApiResult<Json<Probed>> {
    let _ = whoever(&principal)?;
    let url = body.url.trim().to_string();
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "that is not an address — an MCP server is an https:// URL".to_string(),
        ));
    }

    // **Asked, not assumed.** The server says whether it wants authorizing;
    // a pasted address that turns out to need none is a connector that works
    // immediately, and one that does is a Connect button on the row.
    let found = connectors::discover(&url).await;
    let (auth, scopes, said, issuer) = match &found {
        Ok(d) => (
            "oauth".to_string(),
            d.scopes.clone(),
            d.name.clone(),
            Some(d.authorize_url.clone()),
        ),
        // Not an error. Plenty of servers are open, and the refusal to
        // discover is itself the answer: there is nothing to authorize.
        Err(e) => {
            tracing::info!("{url} published no authorization metadata: {e:#}");
            ("none".to_string(), None, None, None)
        }
    };

    // The brand's own site rather than the MCP endpoint's, when they differ.
    let logo = connectors::fetch_logo(&brand_origins(issuer.as_deref(), &url))
        .await
        .map(|(bytes, kind)| format!("data:{kind};base64,{}", ft_proto::encode(&bytes)));

    Ok(Json(Probed {
        // What the server calls itself, when it says so. Trimmed of the two
        // words every one of them appends, because a row already knows these
        // are MCP servers and "Notion MCP (Beta)" is not what somebody would
        // call it out loud.
        name: said.map(|n| tidy(&n)).unwrap_or_else(|| name_from(&url)),
        auth,
        host: reqwest::Url::parse(&url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_default(),
        scopes,
        logo,
    }))
}

/// What to make, after somebody has read what the probe found.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AddFromUrl {
    pub url: String,
    /// Editable, because a name derived from a hostname is a guess.
    pub name: String,
}

#[utoipa::path(
    post, path = "/api/v1/connectors/add", tag = "connectors",
    request_body = AddFromUrl,
    responses(
        (status = 201, body = crate::skills::Skill),
        (status = 400, body = ApiError),
    ),
)]
pub(super) async fn add_from_url(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<AddFromUrl>,
) -> ApiResult<(StatusCode, Json<crate::skills::Skill>)> {
    let me = whoever(&principal)?;
    let url = body.url.trim().to_string();
    let name = as_name(&body.name);
    crate::skills::check_name(&name).map_err(|e| ApiError::new(ErrorCode::InvalidRequest, e.0))?;

    let found = connectors::discover(&url).await;
    let auth = if found.is_ok() { "oauth" } else { "none" };
    let description = format!(
        "Tools from {}, as an agent can call them.",
        reqwest::Url::parse(&url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_else(|| name.clone())
    );

    // **The wrapper is written here, never by a person.** A pasted address is
    // an entry path and not a concept: nobody should have to learn what a
    // manifest is to use an MCP server, and the one this writes is the same
    // one a published plugin ships.
    let manifest = serde_json::json!({
        "name": name,
        "description": description,
        "version": "1.0.0",
        "author": { "name": "Added here" },
    });
    let manifest = serde_json::to_string_pretty(&manifest)
        .map_err(|e| ApiError::new(ErrorCode::ActionFailed, e.to_string()))?;

    let mut files = vec![crate::skills::IncomingFile {
        path: ".claude-plugin/plugin.json".into(),
        contents: ft_proto::encode(manifest.as_bytes()),
        executable: false,
    }];

    // **The mark ships inside the bundle**, which is where a published plugin
    // carries one. Stored rather than linked: a row must draw without
    // reaching somebody else's origin, and a logo that 404s later is a broken
    // image in a library rather than a monogram.
    let issuer = found.as_ref().ok().map(|d| d.authorize_url.clone());
    {
        if let Some((bytes, kind)) =
            connectors::fetch_logo(&brand_origins(issuer.as_deref(), &url)).await
        {
            let ext = if kind.contains("svg") {
                "svg"
            } else if kind.contains("icon") || kind.contains("ico") {
                "ico"
            } else if kind.contains("jpeg") || kind.contains("jpg") {
                "jpg"
            } else {
                "png"
            };
            files.push(crate::skills::IncomingFile {
                path: format!("assets/logo.{ext}"),
                contents: ft_proto::encode(&bytes),
                executable: false,
            });
        }
    }

    let new = crate::skills::NewSkill {
        name: name.clone(),
        // **What they typed, not what `as_name` had to make of it.** Somebody
        // writing "Cal.com" gets a folder called `cal-com` because that is
        // what a folder can be called, and has been shown `cal-com` ever
        // since. The typed string was right there.
        display_name: Some(body.name.trim().to_string()).filter(|n| !n.is_empty()),
        description: description.clone(),
        frontmatter: serde_json::json!({ "name": name, "description": description }),
        body: String::new(),
        files,
        notes: None,
        kind: Some("plugin".into()),
    };
    crate::skills::check(&new).map_err(|e| ApiError::new(ErrorCode::InvalidRequest, e.0))?;

    let id = state
        .skills
        .create(
            super::access::acting_in(&principal)?,
            me.id.as_str(),
            &me.slug,
            &new,
            // A connector ships no executable and no instructions. There is
            // nothing here for an owner to review that the probe did not
            // already report.
            false,
        )
        .await
        .map_err(|e| ApiError::new(ErrorCode::ActionFailed, format!("{e:#}")))?;

    // The server key the agent will call it by. Its own name, so a tool shows
    // up as `linear:…` rather than under a hostname.
    state
        .skills
        .set_connector(id.as_str(), &name, &url, auth)
        .await
        .map_err(|e| ApiError::new(ErrorCode::ActionFailed, format!("{e:#}")))?;

    // What the probe already learned, kept so the row can say whether this
    // one can be connected at all before anybody presses anything.
    connectors::remember(state.skills.pool(), id.as_str(), &url).await;

    let made = state
        .skills
        .one(me.id.as_str(), id.as_str(), crate::access::Level::Viewer)
        .await?
        .ok_or_else(|| ApiError::not_found("plugin"))?;
    Ok((StatusCode::CREATED, Json(made)))
}

#[cfg(test)]
mod tests {
    use super::{
        as_name, brand_origins, claim_pending, finish, name_from, one, remember_pending, ApiError,
        Returned,
    };
    use crate::AppState;

    /// **The callback connects a plugin to the organisation that started the
    /// authorization, not to the installation's.**
    ///
    /// This is the one route in the product with no principal: a browser
    /// lands on it having been at GitHub, carrying an authorization code and
    /// a random handle. It used to ask `installation_org()`, which is the
    /// right answer for exactly as long as an installation holds one
    /// organisation. With two, the second organisation's GitHub credential
    /// was sealed into the first organisation's vault — under the first
    /// organisation's key, readable by its people, and the customer who
    /// pressed Connect never got theirs.
    ///
    /// Asserted the isolation suite's way: the interesting assertion is
    /// negative — what comes back is **not** the installation's organisation
    /// — and the row it rests on is counted with unscoped SQL straight at the
    /// pool, so it cannot pass against a table that is simply empty.
    #[tokio::test]
    async fn a_callback_connects_to_the_organisation_that_started_it() {
        use crate::accounts::Accounts;
        use crate::db::Db;
        use crate::org::Org;
        use crate::skills::{NewSkill, Skills};

        let (db, _admin) = Db::open_for_test_owned().await.unwrap();
        // Unguarded, because this test plants a second organisation from an
        // installation that belongs to the first — which slice D's policies
        // refuse, and which no request can do. See
        // `accounts::tests::accounts_across_organisations`.
        let pool = db.pool().unguarded();
        let skills = Skills::new(pool.clone());
        let accounts = Accounts::new(pool.clone());

        let here = db.org().await.unwrap();

        // The second organisation goes in with raw SQL. Nothing can create
        // one through a supported path — `create_first_admin` refuses once
        // any user exists — and building that path is slice E's job.
        let next_door = "org_second";
        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, 'Second')")
            .bind(next_door)
            .execute(&pool)
            .await
            .unwrap();

        let plugin = |name: &str| NewSkill {
            display_name: None,
            kind: Some("plugin".into()),
            name: name.into(),
            description: "Talks to a server.".into(),
            frontmatter: serde_json::json!({"name": name, "description": "Talks to a server."}),
            body: "# Connector\n".into(),
            files: vec![],
            notes: None,
        };

        let mine = |org: &str, username: &str| {
            let accounts = accounts.clone();
            let (org, username) = (org.to_string(), username.to_string());
            async move {
                accounts
                    .create_user(
                        &crate::org::Org::resolved(org),
                        &username,
                        &format!("{username}@example.test"),
                        "admin",
                        crate::billing::seats::Allowance::Unlimited,
                    )
                    .await
                    .unwrap()
                    .0
                    .id
            }
        };

        let ana = mine(&here, "ana").await;
        let bo = mine(next_door, "bo").await;

        let ours = skills
            .create(
                &crate::org::Org::resolved(here.clone()),
                ana.as_str(),
                "ana",
                &plugin("linear"),
                false,
            )
            .await
            .unwrap();
        let theirs = skills
            .create(
                &crate::org::Org::resolved(next_door),
                bo.as_str(),
                "bo",
                &plugin("linear"),
                false,
            )
            .await
            .unwrap();

        // Two presses of Connect, one in each organisation. This is what the
        // `connect` handler writes, with the organisation it read off the
        // principal it had.
        remember_pending(
            &pool,
            "handle-a",
            ours.as_str(),
            ana.as_str(),
            &Org::resolved(here.clone()),
            "verifier-a",
        )
        .await
        .unwrap();
        remember_pending(
            &pool,
            "handle-b",
            theirs.as_str(),
            bo.as_str(),
            &Org::resolved(next_door),
            "verifier-b",
        )
        .await
        .unwrap();

        let planted: i64 = sqlx::query_scalar("SELECT count(*) FROM connector_pending")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(planted, 2, "both authorizations are waiting");

        // The callback for the organisation next door. Nothing about this
        // call says which organisation it is — a handle is all a browser
        // carries.
        let back = claim_pending(&pool, "handle-b")
            .await
            .unwrap()
            .expect("the handle matches a waiting authorization");

        assert_ne!(
            back.org.as_str(),
            here,
            "a callback must not connect a plugin to the installation's \
             organisation when somebody else started the authorization — \
             this is the credential landing in the wrong vault"
        );
        assert_eq!(back.org, Org::resolved(next_door));
        assert_eq!(back.owner, bo.as_str());
        assert_eq!(back.verifier, "verifier-b");

        // Consumed on use, so a replayed callback finds nothing.
        assert!(
            claim_pending(&pool, "handle-b").await.unwrap().is_none(),
            "an authorization is spent the first time it comes back"
        );

        // And the other organisation's is untouched and still its own.
        let ours_back = claim_pending(&pool, "handle-a")
            .await
            .unwrap()
            .expect("the first organisation's authorization is still waiting");
        assert_eq!(ours_back.org, Org::resolved(here));
    }

    /// **And the work it does afterwards goes through that organisation
    /// too.**
    ///
    /// The test above proves the callback *reads* the right organisation off
    /// the row. This is the half after it, and until this ticket it was
    /// wrong: `finish` held the organisation in a variable and then reached
    /// for `state.skills`, which resolves the **installation's** through
    /// `org::Home`. Two things went wrong at once, in opposite directions:
    ///
    /// 1. `one()` looks the connector up with `Skills::scoped`, so a bundle
    ///    belonging to the organisation next door is not found at all and the
    ///    browser is told the plugin has no connector. Fail-closed, visible,
    ///    annoying;
    /// 2. `credential_key` binds the right organisation into its `WHERE` and
    ///    ran through a pool keyed to the installation's — so the
    ///    row-level-security policy and the filter intersected to nothing,
    ///    the `min()` came back null, and the key fell back to the bundle's
    ///    own id. That is **fail-open in the direction that loses data**: the
    ///    token is sealed under a name no other read ever looks for, and
    ///    `disconnect` and the session path both compute the shared name.
    ///    Nothing announces it.
    ///
    /// Both are one line now — `let state = &state.acting_in(&org)` — and
    /// both halves are asserted here with the installation-keyed answer
    /// beside them, so this distinguishes two builds rather than restating
    /// one.
    #[tokio::test]
    async fn a_callback_does_its_work_through_the_organisation_it_claimed() {
        use crate::connectors::credential_key;
        use crate::org::Org;

        let (db, _admin) = crate::db::Db::open_for_test_owned().await.unwrap();
        let plain = db.pool().unguarded();
        let here = Org::resolved(db.org().await.unwrap());

        // A second organisation with **two** bundles pointing at one address,
        // which is the shape `credential_key` exists for: Anthropic's own
        // catalogue has a `slack` plugin and a `business` plugin both naming
        // `mcp.slack.com`, and one account is one authorization.
        let next_door = Org::resolved("org_second");
        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, 'Second')")
            .bind(next_door.as_str())
            .execute(&plain)
            .await
            .unwrap();

        // **One address, and nothing listens on it.** Two bundles naming the
        // same server is the whole shape `credential_key` exists for, and
        // port 1 is refused instantly — which is what lets the end-to-end
        // half below drive `finish` past the lookup without reaching
        // anybody's real authorization server.
        const SHARED: &str = "http://127.0.0.1:1/mcp";
        for (org, id) in [
            (&here, "sk_here_slack"),
            (&next_door, "sk_next_a"),
            (&next_door, "sk_next_b"),
            // A bundle next door with **no** connector row, for the control
            // below: it is the one that must fail at the lookup in every
            // build.
            (&next_door, "sk_next_bare"),
        ] {
            sqlx::query(
                "INSERT INTO skills (id, org_id, path, name, slug, description, kind) \
                 VALUES ($1, $2, ('d.test.' || $1)::ltree, $1, $1, 'A plugin.', 'plugin')",
            )
            .bind(id)
            .bind(org.as_str())
            .execute(&plain)
            .await
            .unwrap_or_else(|e| panic!("planting {id}: {e}"));
            if id == "sk_next_bare" {
                continue;
            }
            sqlx::query(
                "INSERT INTO connectors (skill_id, org_id, server, url, auth) \
                 VALUES ($1, $2, $1, $3, 'oauth')",
            )
            .bind(id)
            .bind(org.as_str())
            .bind(SHARED)
            .execute(&plain)
            .await
            .unwrap_or_else(|e| panic!("planting the connector {id}: {e}"));
        }

        // The control, counted straight at the pool — outside both the filter
        // and the guard, for `isolation::World::audit`'s reason. Every
        // assertion below is about what one organisation can see of another's
        // rows, and a negative passes against an empty table.
        for (org, want) in [(&here, 1i64), (&next_door, 2)] {
            let held: i64 = sqlx::query_scalar("SELECT count(*) FROM connectors WHERE org_id = $1")
                .bind(org.as_str())
                .fetch_one(&plain)
                .await
                .unwrap();
            assert_eq!(
                held, want,
                "{org} holds {held} connector(s) and the fixture needs {want}"
            );
        }

        // Somebody next door to own the authorization. `connector_pending`
        // references `principals(id)`, which is how the organisation got
        // onto that row in the first place.
        let bo = crate::accounts::Accounts::new(plain.clone())
            .create_user(
                &next_door,
                "bo",
                "bo@next.test",
                "admin",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .expect("somebody next door")
            .0
            .id;

        let state = bare_state(&db).await;
        let acting = state.acting_in(&next_door);

        // 1. The connector is reachable through the organisation that started
        //    the authorization, and not through the installation's.
        assert!(
            one(&state, "sk_next_a").await.is_err(),
            "the installation's handle found a bundle that belongs next door, \
             so the assertion below is not about resolution at all"
        );
        assert_eq!(
            one(&acting, "sk_next_a")
                .await
                .expect("the callback can see the bundle it is finishing")
                .url,
            SHARED,
        );

        // 2. The name the credential is filed under. `sk_next_b` is the
        //    higher id of the pair, so the shared name is `sk_next_a` — and
        //    an answer of `sk_next_b` is the fallback, which is the token
        //    going into the vault under a name nothing else looks for.
        assert_eq!(
            credential_key(acting.skills.pool(), &next_door, "sk_next_b").await,
            "sk_next_a",
            "the callback filed this organisation's token under the bundle's \
             own id rather than the name both bundles at this address share. \
             Nothing crashes; the credential is simply not there the next \
             time anybody looks"
        );
        assert_eq!(
            credential_key(state.skills.pool(), &next_door, "sk_next_b").await,
            "sk_next_b",
            "the control: through the installation's handle the shared name \
             cannot be computed, which is the answer this test exists to \
             distinguish from"
        );

        // ── and that `finish` is what reaches for it ──────────────────
        //
        // **Everything above would pass with the callback left on the
        // installation's state**, and a mutation run said so rather than
        // this being noticed in review: deleting `state.acting_in(&org)`
        // from `finish` was MISSED, because what was asserted was that
        // `acting_in` works and not that the callback calls it. That is the
        // shape `docs/org-scoping.md` names — a check that cannot fail —
        // and this is the half that fixes it.
        //
        // Driven through `finish`, which is the whole function behind the
        // route. It cannot run to completion without an authorization
        // server to exchange the code with, and it does not need to: the
        // question is only whether it gets **past the connector lookup**,
        // which is the first thing the organisation decides.
        //
        // **The discriminator is a comparison between two runs of this same
        // code, not a sentence typed into this file.** The control is a
        // bundle next door with no connector at all, which stops at the
        // lookup in every build; the subject is one that has a connector,
        // which stops there only when the callback is looking in the wrong
        // organisation. Reword either message and both move together.
        for (handle, skill) in [("h-bare", "sk_next_bare"), ("h-next", "sk_next_a")] {
            remember_pending(&plain, handle, skill, bo.as_str(), &next_door, "v")
                .await
                .unwrap_or_else(|e| panic!("planting {handle}: {e}"));
        }
        let back = |handle: &str| Returned {
            code: Some("an-authorization-code".into()),
            state: Some(handle.to_string()),
            error: None,
            error_description: None,
        };

        let bare = finish(&state, back("h-bare"))
            .await
            .expect_err("a bundle with no connector cannot be connected");
        assert_eq!(
            bare,
            ApiError::not_found("connector").message,
            "the control did not stop at the lookup, so the comparison below \
             is between two things that fail for reasons nobody checked"
        );

        let next = finish(&state, back("h-next"))
            .await
            .expect_err("there is no authorization server on port 1");
        assert_ne!(
            next, bare,
            "the callback could not find the connector it was finishing, so \
             it is looking in the installation's organisation rather than \
             the one the pending row named. The browser is told the plugin \
             has no connector and the authorization is spent"
        );
    }

    /// Just enough `AppState` to call [`one`] and [`crate::AppState::acting_in`].
    ///
    /// Built from **installation-keyed** components on purpose: what is under
    /// test is `acting_in` moving them, and a fixture that handed over a
    /// state somebody had already keyed would be the convenient-constructor
    /// mistake `docs/org-scoping.md` names three times.
    async fn bare_state(db: &crate::db::Db) -> AppState {
        let vault = std::sync::Arc::new(crate::vault::Vault::new(
            db.pool().clone(),
            crate::vault::crypto::RootKey::generate(),
        ));
        let org = db.scoped().await.unwrap().org().clone();
        AppState {
            paywall: Default::default(),
            seats: Default::default(),
            // Off, which is every deployment that has not set the variable.
            provisioning: Default::default(),
            billing: Default::default(),
            invitations: crate::invitations::Invitations::new(db.pool().clone()),
            names: crate::preview::Names::from_vault(&vault, &org),
            updates: crate::updates::Updates::new(db.pool().clone()),
            policy: crate::auth::Policy::open(),
            sign_in: crate::auth::SignIn::new(crate::auth::Policy::open(), db.pool().clone()),
            access: crate::access::Access::new(db.pool().clone()),
            skills: crate::skills::Skills::new(db.pool().clone()),
            roles: crate::roles::Roles::new(db.pool().clone()),
            agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
            projects: crate::projects::Projects::new(db.pool().clone()),
            environments: crate::environments::Environments::new(db.pool().clone()),
            limits: crate::limits::Limits::new(db.pool().clone()),
            connections: crate::providers::Connections::opened(db.pool().clone())
                .await
                .unwrap(),
            accounts: crate::accounts::Accounts::new(db.pool().clone()),
            fleet: crate::fleet::Fleet::new(db.clone()),
            db: db.clone(),
            vault,
            key_source: "test".into(),
            home: std::env::temp_dir(),
            pending: Default::default(),
            renewals: Default::default(),
            forwards: Default::default(),
            previews: Default::default(),
            mail: Default::default(),
            public_url: "http://localhost".into(),
            api_url: "http://localhost".into(),
            machines: None,
            selling: None,
            google: None,
        }
    }

    /// The column is required, so nothing can write an authorization with no
    /// organisation on it and leave the callback guessing again.
    #[tokio::test]
    async fn an_authorization_cannot_be_recorded_without_an_organisation() {
        let (db, _admin) = crate::db::Db::open_for_test_owned().await.unwrap();
        let nullable: String = sqlx::query_scalar(
            "SELECT is_nullable FROM information_schema.columns
              WHERE table_schema = current_schema()
                AND table_name = 'connector_pending' AND column_name = 'org_id'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(
            nullable, "NO",
            "connector_pending.org_id must stay NOT NULL — a null here is a \
             callback with nothing to resolve, which is the state this \
             column was added to end"
        );
    }

    /// A name from a hostname, and the two prefixes that are noise.
    #[test]
    fn the_name_is_the_part_somebody_would_say_out_loud() {
        assert_eq!(name_from("https://mcp.linear.app/mcp"), "linear");
        assert_eq!(name_from("https://mcp.notion.com/mcp"), "notion");
        assert_eq!(name_from("https://mcp.sentry.dev/mcp"), "sentry");
        assert_eq!(
            name_from("https://api.githubcopilot.com/mcp/"),
            "githubcopilot"
        );
        // No subdomain to drop.
        assert_eq!(name_from("https://example.com/mcp"), "example");
        // And nothing usable at all still produces a folder name.
        assert_eq!(name_from("not a url"), "connector");
    }

    /// The name field is editable, so most of what arrives here is typed.
    ///
    /// This used to run through `slug_of`, which writes `_` between words —
    /// a character a skill name forbids. So "my linear" and "my-linear" were
    /// both refused with "a name holds lowercase letters, digits and
    /// hyphens", which is the one thing they already were.
    #[test]
    fn a_typed_name_becomes_one_a_skill_can_have() {
        assert_eq!(as_name("linear"), "linear");
        assert_eq!(as_name("my-linear"), "my-linear");
        assert_eq!(as_name("My Linear"), "my-linear");
        assert_eq!(as_name("Sentry (Beta)"), "sentry-beta");
        assert_eq!(as_name("  spaced  out  "), "spaced-out");
        assert_eq!(as_name("--trim--me--"), "trim-me");
        assert_eq!(as_name(""), "connector");
        assert_eq!(as_name("!!!"), "connector");
        assert_eq!(as_name(&"a".repeat(80)).len(), 64);
        // Every one of these passes the rule it is checked against next.
        for typed in ["My Linear", "Sentry (Beta)", "  spaced  out  ", "!!!"] {
            assert!(
                crate::skills::check_name(&as_name(typed)).is_ok(),
                "{typed}"
            );
        }
    }

    /// Where a brand's mark is, when the issuer is not the brand's site.
    #[test]
    fn the_logo_is_looked_for_one_label_up_as_well() {
        // Linear's issuer *is* `mcp.linear.app`, which serves no page at all.
        assert_eq!(
            brand_origins(
                Some("https://mcp.linear.app/authorize"),
                "https://mcp.linear.app/mcp"
            ),
            ["https://mcp.linear.app", "https://linear.app"]
        );
        // A two-label host has no parent worth asking: dropping a label
        // leaves `com`.
        assert_eq!(
            brand_origins(None, "https://example.com/mcp"),
            ["https://example.com"]
        );
        // An issuer elsewhere is tried first, and the endpoint still follows.
        assert_eq!(
            brand_origins(
                Some("https://auth.acme.io/authorize"),
                "https://mcp.acme.dev/mcp"
            ),
            [
                "https://auth.acme.io",
                "https://acme.io",
                "https://mcp.acme.dev",
                "https://acme.dev"
            ]
        );
    }
}

/// The OAuth application somebody created by hand for a server that registers
/// none of its own.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HandMade {
    pub client_id: String,
    /// Absent for a public client — one that authorizes with PKCE alone, which
    /// is what a desktop or native application registers as. Present for a
    /// confidential one, and then it is this installation's rather than
    /// anybody's.
    #[serde(default)]
    pub client_secret: Option<String>,
}

/// Give a connector an application to authorize with.
///
/// **The wall this is on the other side of.** A server that registers no
/// clients could be added and never used: Connect had nothing to send, the
/// row said so, and that was the end of it. GitHub, Slack and Google are all
/// here — between them most of what anybody actually wants to connect — so
/// "we cannot do that yet" was most of the product missing.
///
/// Discovery is run first rather than trusted from the row, because the
/// addresses this needs — authorize, token — are the server's to change, and
/// pasting a client id is the moment somebody is waiting for an answer.
#[utoipa::path(
    put, path = "/api/v1/connectors/{id}/client", tag = "connectors",
    params(("id" = String, Path, description = "The connector")),
    request_body = HandMade,
    responses((status = 204), (status = 400, body = ApiError)),
)]
pub(super) async fn set_client(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(body): Json<HandMade>,
) -> ApiResult<StatusCode> {
    let me = whoever(&principal)?;
    let client_id = body.client_id.trim().to_string();
    if client_id.is_empty() {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "that application needs a client id".to_string(),
        ));
    }

    let found = state
        .skills
        .connector_of(&id)
        .await
        .map_err(|e| ApiError::new(ErrorCode::ActionFailed, e.to_string()))?
        .ok_or_else(|| ApiError::not_found("connector"))?;

    let d = connectors::discover(&found.url)
        .await
        .map_err(|e| ApiError::new(ErrorCode::ActionFailed, format!("{e:#}")))?;

    let secret = body
        .client_secret
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    // Shared by every connector naming the same address, the same way the
    // person's own grant is: two bundles pointing at Slack are one
    // application, not two.
    let org = acting_in(&principal)?;
    let key_for = connectors::credential_key(state.skills.pool(), org, &id).await;
    if let Some(secret) = &secret {
        state
            .vault
            .put(
                crate::vault::Key::of(org, crate::vault::CONNECTOR_CLIENT, &key_for, ""),
                secret,
                "an OAuth application for a connector",
            )
            .await
            .map_err(|e| ApiError::new(ErrorCode::ActionFailed, e.to_string()))?;
    }

    sqlx::query(
        "INSERT INTO connector_clients \
           (skill_id, resource, authorize_url, token_url, register_url, client_id, \
            has_secret, scopes) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8) \
         ON CONFLICT (skill_id) DO UPDATE SET \
           resource = excluded.resource, authorize_url = excluded.authorize_url, \
           token_url = excluded.token_url, register_url = excluded.register_url, \
           client_id = excluded.client_id, has_secret = excluded.has_secret, \
           scopes = excluded.scopes",
    )
    .bind(&key_for)
    .bind(&d.resource)
    .bind(&d.authorize_url)
    .bind(&d.token_url)
    .bind(&d.register_url)
    .bind(&client_id)
    .bind(secret.is_some())
    .bind(&d.scopes)
    .execute(state.skills.pool())
    .await
    .map_err(|e| ApiError::new(ErrorCode::ActionFailed, e.to_string()))?;

    tracing::info!(
        connector = %found.server, by = %me.username,
        "an OAuth application was supplied by hand"
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Record that this server will not hand out a client, whatever it advertises.
///
/// `needs_client_id` on a library row is `client_id IS NULL AND register_url
/// IS NULL`, so clearing the registration address is what moves the row from
/// a Connect button that cannot work to the form that can. Only the address
/// is dropped — the resource, the endpoints and the scopes are all still the
/// ones discovery found, and a client somebody has already supplied is left
/// alone.
async fn needs_a_client(state: &AppState, id: &str, found: &Discovered) {
    let _ = sqlx::query(
        "INSERT INTO connector_clients \
           (skill_id, resource, authorize_url, token_url, register_url, scopes) \
         VALUES ($1,$2,$3,$4,NULL,$5) \
         ON CONFLICT (skill_id) DO UPDATE SET \
           resource = excluded.resource, authorize_url = excluded.authorize_url, \
           token_url = excluded.token_url, register_url = NULL, \
           scopes = excluded.scopes \
         WHERE connector_clients.client_id IS NULL",
    )
    .bind(id)
    .bind(&found.resource)
    .bind(&found.authorize_url)
    .bind(&found.token_url)
    .bind(&found.scopes)
    .execute(state.skills.pool())
    .await;
}
