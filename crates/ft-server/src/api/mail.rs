//! Mail: what this Firetower sends with, and whether it can send at all.
//!
//! **"The pane" below is the settings screen these three routes exist to
//! serve, and it is not part of this release** — see the note at the top of
//! [`crate::mail`]. The reasoning is kept in its terms because that is what
//! it is reasoning about.
//!
//! Three routes, all an administrator's. The shape is `api/connectors.rs`'s
//! `set_client` — a typed row behind an admin-gated `PUT`, the secret into the
//! vault, and the row answering only `hasSecret` — with the one thing a form
//! needs that a one-off paste did not: an omitted password means *keep the one
//! you have*, because nothing can read it back to send it again.
//!
//! ## Who may call what
//!
//! All of it is an administrator's, including the read. The row carries the
//! relay's hostname and username, which is a credential's other half and
//! operational detail about the deployment rather than about any member's own
//! work. `set_telemetry_settings` is the precedent for the write;
//! `rename_organization` for reading what the installation is.
//!
//! ## What is never here
//!
//! The password. There is no route that returns it, no field on any type here
//! that could hold it, and `mail::Relay`'s own copy is private with no
//! accessor. The one answer about it is `hasSecret`.
//!
//! ## And no request reaches a link
//!
//! Every link in a message is built from `mail::Origin`, which is constructed
//! from configuration. These handlers take `State` and `Extension` and no
//! `HeaderMap`, no `Host` and no `Uri`, so there is nothing in scope here that
//! a `Host` header could be read out of.

use super::{ApiError, ApiResult, ErrorCode};
use crate::auth::Principal;
use crate::mail::{self, copy, Field, Locked, Proof, Security};
use crate::AppState;
use axum::{extract::State, Extension, Json};
use lettre::message::Mailbox;
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use utoipa::ToSchema;

/// The signed-in administrator, or a refusal.
///
/// `telemetry::admin`'s shape, with this surface's own sentence: a refusal
/// should say what was refused rather than name a role.
fn admin<'a>(
    principal: &'a Principal,
    what: &'static str,
) -> ApiResult<Option<&'a crate::accounts::User>> {
    let Some(user) = principal.user.as_ref() else {
        // Authentication is off, which is a development mode and not an
        // account. There is nobody to be an administrator, and nobody to send
        // a test message to either.
        return Ok(None);
    };
    if user.role != "admin" {
        return Err(ApiError::new(ErrorCode::Forbidden, what));
    }
    Ok(Some(user))
}

/// How this Firetower sends email, as the pane draws it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MailSettings {
    /// Whether this Firetower may be relied on to send.
    ///
    /// **The first-class answer to "mail is not available here".** False is
    /// the expected state on a self-hosted install rather than a fault, so a
    /// caller reads this instead of inferring it from empty fields — and a
    /// later ticket leaves the methods that need mail out of `authModes` on
    /// the strength of it.
    ///
    /// **A complete configuration is not enough.** It also takes one test send
    /// having got through: a relay with a wrong character in its host or its
    /// password looks configured and delivers nothing, which on a deployment
    /// whose sign-in needs an emailed code is every account locked out at
    /// once. `proven` below is that half of the answer on its own.
    pub available: bool,
    /// Why mail may be relied on here, when it may.
    ///
    /// `test` is a message that got through, recorded when it did and cleared
    /// by any change to the settings — a send that worked against the old host
    /// says nothing about the new one. `environment` is a relay the container
    /// was started with, which is not gated on a test at all: see
    /// `mail::proven` for why gating it would cause the harm the gate prevents.
    ///
    /// `null` is a deployment where nothing has been proven, which includes one
    /// configured a moment ago and one whose settings were just edited.
    ///
    /// **Enablement, not health.** It does not claim the next message will
    /// arrive, and nothing monitors or revalidates it.
    pub proven_by: Option<Proof>,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub security: Security,
    pub username: Option<String>,
    /// Whether there is a password. The whole of what can ever be said about
    /// it: it is in the vault, and nothing reads it back.
    pub has_secret: bool,
    /// The name and address recipients see.
    pub from: Option<String>,
    /// The address every link in every message is built from.
    pub public_url: Option<String>,
    /// Which fields this deployment sets in its environment, and which
    /// variable set each.
    ///
    /// Shown locked rather than hidden. An operator who set a value elsewhere
    /// owns it, and a pane that hid it would lie about what the deployment is
    /// doing while silently discarding the edit.
    pub locked: Vec<Locked>,
    /// Whether this deployment's relay comes from the environment and cannot
    /// be read.
    ///
    /// `FIRETOWER_SMTP_URL` is set and is not an SMTP address, so nothing is
    /// sent — rather than something being sent through a relay the operator
    /// did not name. The sentence is here because the pane cannot work it out
    /// from `locked` and `available` alone.
    pub trouble: Option<String>,
}

/// What somebody saved in the pane.
///
/// Every field optional, and a field the environment has taken must be absent
/// or the write is refused. The pane does not draw a locked field as editable,
/// so a body carrying one came from somewhere else and is answered the same
/// way.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetMailSettings {
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub security: Option<Security>,
    #[serde(default)]
    pub username: Option<String>,
    /// Absent keeps whatever is there; `""` removes it; anything else replaces
    /// it.
    ///
    /// Three answers rather than two, because the pane cannot send the
    /// password back to keep it — nothing can read it back to send. That is
    /// what makes the control a *Replace* beside a state rather than a field
    /// with dots in it.
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub public_url: Option<String>,
}

/// What a test send did.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TestSent {
    /// Where it went, so the pane can name the mailbox to go and look in.
    pub to: String,
}

/// Read how this Firetower sends email.
#[utoipa::path(
    get, path = "/api/v1/mail/settings", tag = "mail",
    responses(
        (status = 200, body = MailSettings),
        (status = 403, body = ApiError),
    ),
)]
pub async fn mail_settings(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<MailSettings>> {
    admin(&principal, copy::ONLY_AN_ADMINISTRATOR_MAY_SET)?;
    Ok(Json(view(&state).await?))
}

/// Set how this Firetower sends email.
///
/// Takes effect at once and without a restart: the relay is read per send
/// rather than cached, which is what the pane's *Takes effect at once* says.
#[utoipa::path(
    put, path = "/api/v1/mail/settings", tag = "mail",
    request_body = SetMailSettings,
    responses(
        (status = 200, body = MailSettings),
        (status = 400, body = ApiError),
        (status = 403, body = ApiError),
    ),
)]
pub async fn set_mail_settings(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<SetMailSettings>,
) -> ApiResult<Json<MailSettings>> {
    let me = admin(&principal, copy::ONLY_AN_ADMINISTRATOR_MAY_SET)?;

    let taken = |field: Field| mail::locked_by(&state.mail, field);

    // **Refused rather than stored and ignored.** Enforced here and not in the
    // pane, so a request that went round the interface is answered the same
    // way — and the refusal names the variable, which is the only thing that
    // tells somebody where to go.
    for (given, field) in [
        (body.host.is_some(), Field::Host),
        (body.port.is_some(), Field::Port),
        (body.security.is_some(), Field::Security),
        (body.username.is_some(), Field::Username),
        (body.password.is_some(), Field::Secret),
        (body.from.is_some(), Field::From),
        (body.public_url.is_some(), Field::PublicUrl),
    ] {
        if !given {
            continue;
        }
        if let Some(variable) = taken(field) {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                copy::set_in_the_environment(field.label(), &variable),
            ));
        }
    }

    let locked_host = taken(Field::Host).is_some();
    let locked_port = taken(Field::Port).is_some();
    let locked_security = taken(Field::Security).is_some();
    let locked_username = taken(Field::Username).is_some();
    let locked_from = taken(Field::From).is_some();
    let locked_public_url = taken(Field::PublicUrl).is_some();

    let tidy = |value: Option<String>| {
        value
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let host = tidy(body.host);
    let username = tidy(body.username);
    let from = tidy(body.from);
    let public_url = tidy(body.public_url);

    // A host that is only whitespace is somebody trying to configure a relay
    // rather than somebody clearing one, so it is a refusal and not an empty
    // row. Clearing is every field absent.
    if host.is_none() && (username.is_some() || body.password.is_some()) {
        return Err(ApiError::new(ErrorCode::InvalidRequest, copy::NEEDS_A_HOST));
    }
    if let Some(0) = body.port {
        return Err(ApiError::new(ErrorCode::InvalidRequest, copy::NEEDS_A_PORT));
    }
    if let Some(from) = &from {
        if Mailbox::from_str(from).is_err() {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                copy::NOT_A_FROM_ADDRESS,
            ));
        }
    }
    if let Some(url) = &public_url {
        if mail::Origin::parse(url).is_none() {
            return Err(ApiError::new(
                ErrorCode::InvalidRequest,
                copy::NOT_A_PUBLIC_ADDRESS,
            ));
        }
    }

    // **A field the environment has taken keeps whatever is stored.**
    //
    // This is a form, so a save writes the whole row — and the pane cannot
    // send a locked field, because it does not draw one as editable. Without
    // this, saving the one field an operator *can* change would quietly
    // overwrite every locked column with a default, and the day the variable
    // came out of the environment the deployment would fall back to values
    // nobody chose. Harmless while the variable is set, which is exactly what
    // makes it worth writing down.
    let kept = mail::read(state.db.pool()).await?;
    let written = mail::Written {
        host: if locked_host { kept.host } else { host },
        port: if locked_port { kept.port } else { body.port },
        security: if locked_security {
            kept.security
        } else {
            body.security
        },
        username: if locked_username {
            kept.username
        } else {
            username
        },
        from: if locked_from { kept.from } else { from },
        public_url: if locked_public_url {
            kept.public_url
        } else {
            public_url
        },
    };

    mail::write(
        state.db.pool(),
        &state.vault,
        &written,
        body.password.as_deref(),
        me.map(|u| u.username.as_str()).unwrap_or("the environment"),
    )
    .await?;

    // Which fields were set, never what they were set to. The relay's
    // hostname is operational detail and the password is not in scope here at
    // all — see the module note.
    tracing::info!(
        by = %me.map(|u| u.username.as_str()).unwrap_or("nobody"),
        "the mail settings were changed"
    );

    Ok(Json(view(&state).await?))
}

/// Send one message, to the address on your own account.
///
/// Reports the transport's own answer verbatim when it fails. A test that said
/// "something went wrong" would be worth nothing to the person configuring it,
/// which is the whole reason this route exists rather than leaving the first
/// real sign-in code to be the test.
#[utoipa::path(
    post, path = "/api/v1/mail/test", tag = "mail",
    responses(
        (status = 200, body = TestSent),
        (status = 403, body = ApiError),
        (status = 409, body = ApiError, description = "The relay refused it, in its own words"),
    ),
)]
pub async fn send_test_mail(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<TestSent>> {
    let me = admin(&principal, copy::ONLY_AN_ADMINISTRATOR_MAY_TEST)?;

    // The address on the account, and not one supplied by the caller. A route
    // that sent to whatever it was handed is an open relay with a password on
    // it. The answer names the mailbox it went to for the same reason: the
    // person has to know where to go and look, and they did not choose it.
    let to = me
        .and_then(|u| u.email.clone())
        .map(|e| e.trim().to_string())
        .filter(|e| !e.is_empty())
        .and_then(|e| e.parse::<Mailbox>().ok())
        .ok_or_else(|| ApiError::new(ErrorCode::InvalidRequest, copy::NO_ADDRESS_OF_YOUR_OWN))?;

    let Some(config) = mail::configured(state.db.pool(), &state.vault, &state.mail).await? else {
        return Err(ApiError::new(
            ErrorCode::InvalidRequest,
            copy::CANNOT_SEND_YET,
        ));
    };

    let organization = state
        .accounts
        .organization()
        .await
        .ok()
        .flatten()
        .map(|o| o.name);
    let message = mail::test_message(&config, &to, organization.as_deref())
        .map_err(|e| ApiError::new(ErrorCode::ActionFailed, e.to_string()))?;

    match mail::send(&config, message).await {
        Ok(()) => {
            // **The one thing that proves a relay, and the reason this route
            // is more than a convenience.** Until a message has got through,
            // `mail::available` answers false and the methods that need mail
            // stay out of the door — so a relay with one wrong character is a
            // button to press rather than an organisation locked out.
            //
            // Failure here is not the caller's: the message was delivered, and
            // saying it was not would be the lie in the other direction.
            if let Err(e) = mail::mark_proven(state.db.pool(), &state.mail).await {
                tracing::warn!("a test message got through, but recording it failed: {e:#}");
            }
            tracing::info!(by = %me.map(|u| u.username.as_str()).unwrap_or("nobody"), "sent a test message");
            Ok(Json(TestSent {
                to: to.email.to_string(),
            }))
        }
        Err(refused) => {
            // **Verbatim, and `ActionFailed`.** The relay was reached and said
            // no: nothing here is misconfigured as far as this process can
            // tell, and the only useful thing to pass on is what it said. The
            // pane draws this string under *The server's own answer*.
            //
            // Logged at warn with the same string. It is a server's SMTP
            // response, which is not a credential — the credential is not in
            // scope in this function.
            tracing::warn!("a test message was refused: {refused}");
            Err(ApiError::new(ErrorCode::ActionFailed, refused.to_string()))
        }
    }
}

/// The settings, for either a read or the answer to a write.
async fn view(state: &AppState) -> ApiResult<MailSettings> {
    let stored = mail::read(state.db.pool()).await?;
    let env = &state.mail;
    let relay = env.relay();

    // The environment's values are what the pane shows for the fields it has
    // taken. A locked field drawn with the stored value under it would be the
    // pane saying one thing and the deployment doing another.
    let security = relay
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .map(|r| r.security)
        .or(stored.security)
        .unwrap_or(Security::Starttls);

    Ok(MailSettings {
        available: mail::available(state.db.pool(), &state.vault, env).await?,
        proven_by: mail::proven(&stored, env),
        host: relay
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map(|r| r.host.clone())
            .or(stored.host),
        port: relay
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map(|r| r.port)
            .or(stored.port),
        security,
        username: relay
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|r| r.username.clone())
            .or(stored.username),
        has_secret: relay
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map(|r| r.has_secret())
            .unwrap_or(stored.has_secret),
        from: env.from.clone().or(stored.from),
        public_url: env.public_url.clone().or(stored.public_url),
        locked: mail::locks(env),
        trouble: match relay {
            Some(Err(_)) => Some(copy::UNREADABLE_SMTP_URL.to_string()),
            _ => None,
        },
    })
}

#[cfg(test)]
mod tests;
