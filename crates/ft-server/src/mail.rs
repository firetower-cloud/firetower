//! Sending email: one SMTP transport, configured three ways.
//!
//! Firetower could not send email at all before this. It is the subsystem an
//! emailed sign-in code, an invitation and every recovery path sit on, so it
//! is deliberately small and deliberately has one way through it.
//!
//! **"The pane", throughout this module and `api/mail.rs`,** means the
//! settings screen these endpoints exist to serve: one administrator, one
//! form, a *Send a test* control beside it. **No such screen is part of this
//! release** — the API is, and the reasoning below is written against the
//! screen it is for, because several of the decisions here only make sense in
//! terms of somebody sitting in front of one. Where a sentence says the pane
//! does something, read it as the contract this module offers whatever draws
//! it.
//!
//! **And nothing in the product calls into this yet.** That is deliberate and
//! is what makes it safe to ship on its own: a deployment that sets none of
//! the three variables and writes no settings row behaves exactly as it did
//! before this module existed.
//! `api::mail::tests::configuring_mail_changes_nothing_the_door_says` is that
//! claim held to the one endpoint where it would show first.
//!
//! ## One transport, not a provider abstraction
//!
//! Resend, Postmark, SES and SendGrid all speak SMTP, so a self-hoster points
//! this at their own server and a hosted deployment points it at a provider's
//! relay. One implementation, one path to test, and the operator keeps the
//! choice of provider rather than inheriting ours. A trait with an HTTP-API
//! implementation behind it was considered and rejected, and what accepting
//! that costs is written here rather than left to be rediscovered: SMTP gives
//! no delivery receipts, no bounce webhooks and no per-message identifiers, so
//! complaints and hard bounces are invisible to the product. That is a
//! deliverability problem at scale rather than a correctness one, and the
//! trait can arrive the day bounce handling earns its keep.
//!
//! ## Three layers, and the environment wins
//!
//! | | |
//! |---|---|
//! | [`SMTP_URL_ENV`], [`MAIL_FROM_ENV`], [`crate::PUBLIC_URL_ENV`] | the deployment's |
//! | `mail_settings`, written by the pane | the administrator's |
//! | the vault, at `mail/smtp` | the password, and only ever written |
//!
//! **An environment value wins and locks the field**, per field, and the API
//! says which variable did it ([`locks`]). A hosted deployment is configured by
//! what its container was started with; a self-hoster who set nothing uses the
//! pane. The alternative — taking the edit and ignoring it — is a pane that
//! lies about what the deployment is doing.
//!
//! ## No mail configured is a state, not a failure
//!
//! Most self-hosters will never configure SMTP. [`configured`] answers `None`
//! and [`available`] answers `false`, so a caller asks rather than catching an
//! error, and the methods that need mail can be absent from the door instead
//! of drawn and broken.
//!
//! ## And a configured relay is not an offerable one
//!
//! Two questions, and the difference matters to every caller. [`configured`]
//! is *can a message be sent with this* — what the test send needs, and the
//! weaker one. [`available`] is *may this be relied on*, which also takes a
//! message having got through ([`proven`]): a relay with one wrong character
//! in its host or its password looks complete and delivers nothing, and on a
//! deployment whose sign-in needs an emailed code that is every account locked
//! out at once rather than a degraded state.
//!
//! The test send therefore runs on an unproven relay — it is what does the
//! proving — and only [`available`] is gated.
//!
//! ## The secret is written and never read back
//!
//! The password goes to the vault under [`crate::vault::MAIL`] and
//! `mail_settings.has_secret` is the whole of what any read can say about it.
//! There is no handler, no query and no type in this module that returns it —
//! [`Relay::credential`] is private and the only thing that opens it is
//! [`send`]. Following `api/connectors.rs`, which already ships this shape for
//! an OAuth client somebody pasted in by hand.
//!
//! ## `mail_settings` is the deployment's, and so is the secret behind it
//!
//! Two consequences of that, and both are easy to get wrong in opposite
//! directions.
//!
//! **The table is read on an unguarded handle.** It carries no `org_id`, so
//! no row-level-security policy applies to it and the guard was never
//! filtering it; what the guard would do is *refuse* the query whenever the
//! organisation cannot be resolved — a cold handle at process start, a
//! transient failure reading the `installation` row, or an installation that
//! has not been claimed yet. That would turn "this Firetower cannot send
//! email", which is the ordinary state of almost every self-hosted install,
//! into an error. `settings` and `deployment_setting` are the established
//! shape and the reason is the same one. Each statement says so at the call
//! site, and `docs/org-scoping.md` is the standard.
//!
//! **The secret is keyed to the installation's organisation, not to the
//! caller's.** See [`where_the_secret_is_filed`]; that comment is the one
//! worth reading before changing anything here.

pub mod copy;
/// An SMTP server in this process, so a test can assert on the message that
/// would actually have been delivered rather than on a mock at the call site.
#[cfg(test)]
pub(crate) mod sink;

use crate::db::Pool;
use crate::org::Org;
use crate::vault::{Key, Vault};
use anyhow::{Context, Result};
use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::str::FromStr;
use utoipa::ToSchema;
use zeroize::Zeroizing;

/// The whole relay in one line, password included.
///
/// `smtps://user:password@smtp.example.com:465`. One variable rather than
/// five, because this is the form every provider's documentation already
/// prints and the form an operator pastes.
pub const SMTP_URL_ENV: &str = "FIRETOWER_SMTP_URL";

/// What recipients see in the From line.
pub const MAIL_FROM_ENV: &str = "FIRETOWER_MAIL_FROM";

/// Where the vault holds the relay's password. One per installation.
///
/// No owner, because it is nobody's: one relay sends for everybody here and a
/// credential under a person would stop working the day they left. The
/// organisation is the installation's — [`where_the_secret_is_filed`] is the
/// whole of why, and is not a detail.
fn secret_key<'a>(org: &'a Org) -> Key<'a> {
    Key::shared(org, crate::vault::MAIL, "smtp")
}

/// Which organisation the relay's password is filed under: **the
/// installation's, never the caller's.**
///
/// ## Why not the principal's organisation
///
/// `mail_settings` is a **singleton** — one row for the whole deployment,
/// with no `org_id` on it, because one relay sends for every tenant on a
/// cloud deployment. The secret behind a singleton row has to be keyed to
/// something equally singular, and the organisation the request happens to
/// be acting in is not.
///
/// Key it to the acting principal and an administrator in organisation A
/// stores a password that an administrator in organisation B cannot read,
/// behind a settings row the two of them share. `secrets` carries `org_id`
/// and is under the `org_isolation` policy, so B's read does not fail — it
/// returns nothing, `has_secret` on the shared row still says `true`, and the
/// relay is configured and unopenable. The symptom is mail that works for
/// whoever configured it last and silently stops for everybody else, with no
/// error anywhere and nothing in the interface that could tell you why.
///
/// So this resolves `installation`, which has exactly one answer for the life
/// of the database, and the answer does not depend on who is asking.
///
/// **How much of that the database catches on its own, measured rather than
/// assumed.** Changing only this function to answer somebody else's
/// organisation fails loudly and at once: `Vault`'s pool is keyed to the
/// installation, the policy on `secrets` is evaluated against that, and the
/// insert comes back `new row violates row-level security policy`. So the
/// *half*-wrong version cannot ship.
///
/// The one that would ship is the consistent version — a caller reaching for
/// an [`crate::vault::OrgVault`] built from the request's organisation, which
/// is a type that exists and is the obvious thing to reach for. Then the pool
/// and the key agree, the policy is satisfied, every write succeeds, and the
/// breakage is exactly the silent one above. That is the mistake this
/// function is here to prevent, and it is the reason it takes a `Pool` and
/// resolves for itself rather than accepting an organisation from anybody.
///
/// ## The awkwardness, said out loud rather than hidden
///
/// This is the installation's organisation standing in for *the deployment*.
/// Those are not the same thing, and the only reason one is doing the other's
/// job is that `vault::crypto::Identity` requires an organisation — the
/// organisation is sealed into the ciphertext's associated data and
/// `secrets.org_id` is `not null`, so the vault has no slot for a secret that
/// belongs to no tenant.
///
/// It is the right pragmatic answer rather than a workaround, because
/// `installation.org_id` has the one property the job needs: it is stable for
/// the life of the database and the same for every caller. But it *is* a
/// stand-in. If the vault ever grows a deployment-wide slot of its own, this
/// is the call site that should move to it — and until then, nothing here
/// should learn to take an organisation from a request.
async fn where_the_secret_is_filed(pool: &Pool) -> Result<Org> {
    // No context added here. `format!("{e:#}")` puts an `anyhow` chain into
    // the API body verbatim, so a second sentence restating the cause would
    // reach somebody configuring mail as one line saying the same thing
    // twice. The two things this can fail on — no `installation` row, and the
    // database being unreadable — say different things and say them well
    // enough; what is missing is *what the person was doing*, and that is
    // known at the call site rather than here.
    crate::org::of_installation(pool).await
}

/// How the connection to the relay is encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    /// Connect in the clear and upgrade before saying anything. Port 587, and
    /// what most providers want. **Required, not opportunistic**: a relay that
    /// will not upgrade is refused rather than written to in the clear.
    Starttls,
    /// Encrypted from the first byte. Port 465.
    Tls,
    /// Not encrypted at all, which sends the credential in the clear. Only
    /// reasonable on a host the operator controls.
    None,
}

impl Security {
    /// What a scheme and a `?tls=` parameter mean together.
    fn of(scheme: &str, told: Option<&str>) -> Option<Self> {
        match (scheme, told) {
            // An explicit parameter outranks the scheme, which is how
            // `smtp://host?tls=none` says what it means out loud.
            (_, Some("none")) => Some(Self::None),
            (_, Some("required" | "starttls")) => Some(Self::Starttls),
            (_, Some("wrapper" | "tls")) => Some(Self::Tls),
            (_, Some(_)) => None,
            ("smtps", None) => Some(Self::Tls),
            // **STARTTLS rather than opportunistic.** `lettre`'s own reading
            // of a bare `smtp://` is "upgrade if the server offers it", which
            // means a relay that stops offering it silently starts receiving
            // passwords in the clear. There is one unencrypted mode here and
            // it has to be asked for.
            ("smtp", None) => Some(Self::Starttls),
            _ => None,
        }
    }

    /// The port nobody typed, which differs by what the connection is.
    fn usual_port(self) -> u16 {
        match self {
            Self::Starttls => 587,
            Self::Tls => 465,
            Self::None => 25,
        }
    }

    fn stored(self) -> &'static str {
        match self {
            Self::Starttls => "starttls",
            Self::Tls => "tls",
            Self::None => "none",
        }
    }

    fn from_stored(s: &str) -> Self {
        match s {
            "tls" => Self::Tls,
            "none" => Self::None,
            _ => Self::Starttls,
        }
    }
}

/// The address every link in every message is built from.
///
/// **Constructed from configuration and from nothing else.** There is
/// deliberately no constructor here that takes a request, a `HeaderMap`, a
/// `Host` or a `Uri`, and nothing in this type can reach one — so a link built
/// from a header the caller chose is not a mistake somebody can make here, it
/// is code that does not compile. A link built from an attacker-chosen `Host`
/// is a sign-in code delivered to an attacker's server, which is the finding
/// this shape exists to answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin(String);

impl Origin {
    /// A configured address, if it is one.
    ///
    /// `https://` or `http://`, no trailing slash, nothing else. `http` is
    /// accepted because a self-hoster on a mesh VPN runs one and the product
    /// says so elsewhere rather than refusing it.
    pub fn parse(configured: &str) -> Option<Self> {
        let trimmed = configured.trim().trim_end_matches('/');
        let rest = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))?;
        // A scheme and nothing after it is not an address, and neither is one
        // with a path or a query on it: this is an origin, and every link is
        // built by appending to it.
        if rest.is_empty() || rest.contains('/') || rest.contains('?') || rest.contains('#') {
            return None;
        }
        Some(Self(trimmed.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Where one path is, on this deployment.
    ///
    /// The one way a link into Firetower is written. Takes a path and not a
    /// base, so there is nowhere for a caller to supply an origin of its own.
    pub fn link(&self, path: &str) -> String {
        format!("{}/{}", self.0, path.trim_start_matches('/'))
    }
}

/// Where a message is handed over, and what the relay is told to let it in.
#[derive(Clone)]
pub struct Relay {
    pub host: String,
    pub port: u16,
    pub security: Security,
    /// Absent for a relay that wants no credential, which is the ordinary
    /// shape of an SMTP server on a private network.
    pub username: Option<String>,
    /// **Private, and the only thing that opens it is [`send`].** Not
    /// `Serialize`, not `Debug`, with no accessor — so there is no route from
    /// a handler to this value, however the handler is written.
    credential: Option<Zeroizing<String>>,
}

impl Relay {
    pub fn has_secret(&self) -> bool {
        self.credential.is_some()
    }
}

/// Everything one send needs, resolved across all three layers.
pub struct Config {
    pub relay: Relay,
    pub from: Mailbox,
    pub origin: Origin,
}

/// What this deployment's environment says, read once at start-up.
///
/// A value rather than a read of the process environment at the point of use,
/// for two reasons. It is read once, like [`crate::auth::load`] and
/// [`crate::PUBLIC_URL_ENV`] already are, so a variable cannot change meaning
/// between two requests. And a test can hand over an environment without
/// setting one, which is what lets the precedence rules below be table-driven
/// rather than serialised behind a process-wide lock.
#[derive(Debug, Clone, Default)]
pub struct Env {
    pub smtp_url: Option<String>,
    pub from: Option<String>,
    pub public_url: Option<String>,
}

impl Env {
    /// The three variables, as this process was started with them.
    pub fn from_process() -> Self {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        Self {
            smtp_url: read(SMTP_URL_ENV),
            from: read(MAIL_FROM_ENV),
            public_url: read(crate::PUBLIC_URL_ENV),
        }
    }

    /// The relay the environment names, if it names one.
    ///
    /// `Some(Err(_))` is a variable that is set and unreadable, which is worth
    /// telling an operator about rather than falling through to the stored row
    /// — a deployment configured by its environment and quietly using somebody
    /// else's settings is the worst of the three states.
    pub(crate) fn relay(&self) -> Option<std::result::Result<Relay, Unreadable>> {
        self.smtp_url.as_deref().map(parse_url)
    }
}

/// `FIRETOWER_SMTP_URL` is set and is not an SMTP address.
///
/// Carries nothing. The variable holds a password, so there is no field here
/// that could put part of it into an error body or a log line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreadable;

/// Which field of the mail configuration, for saying what is locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    Host,
    Port,
    Security,
    Username,
    Secret,
    From,
    PublicUrl,
}

impl Field {
    /// What the pane calls it, for a refusal that names one field.
    pub fn label(self) -> &'static str {
        match self {
            Self::Host => "The server",
            Self::Port => "The port",
            Self::Security => "The encryption",
            Self::Username => "The username",
            Self::Secret => "The password",
            Self::From => "The From address",
            Self::PublicUrl => "The public address",
        }
    }
}

/// One field this deployment sets in its environment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Locked {
    pub field: Field,
    /// Which variable did it. Named so the pane can say where to change it
    /// rather than only that it cannot be changed here.
    pub by: String,
}

/// Which fields the environment has taken, and which variable took each.
///
/// `FIRETOWER_SMTP_URL` is the whole relay in one string, so setting it locks
/// five fields at once — including the password, which is inside it.
pub fn locks(env: &Env) -> Vec<Locked> {
    let mut locked = Vec::new();
    if env.smtp_url.is_some() {
        for field in [
            Field::Host,
            Field::Port,
            Field::Security,
            Field::Username,
            Field::Secret,
        ] {
            locked.push(Locked {
                field,
                by: SMTP_URL_ENV.to_string(),
            });
        }
    }
    if env.from.is_some() {
        locked.push(Locked {
            field: Field::From,
            by: MAIL_FROM_ENV.to_string(),
        });
    }
    if env.public_url.is_some() {
        locked.push(Locked {
            field: Field::PublicUrl,
            by: crate::PUBLIC_URL_ENV.to_string(),
        });
    }
    locked
}

/// Whether a field is the environment's, and which variable made it so.
pub fn locked_by(env: &Env, field: Field) -> Option<String> {
    locks(env)
        .into_iter()
        .find(|l| l.field == field)
        .map(|l| l.by)
}

/// The stored row, as the pane reads it. Never the password.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stored {
    pub host: Option<String>,
    pub port: Option<u16>,
    pub security: Option<Security>,
    pub username: Option<String>,
    pub has_secret: bool,
    pub from: Option<String>,
    pub public_url: Option<String>,
    /// When a test send last got through with these settings.
    ///
    /// `None` is a relay nothing has ever been delivered by — which includes
    /// one that was just edited, because [`write`] clears this whenever a
    /// setting changes. See [`available`] for what it gates and what it does
    /// not claim.
    pub proven_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// What somebody wrote in the pane. The password is handled separately.
#[derive(Debug, Clone, Default)]
pub struct Written {
    pub host: Option<String>,
    pub port: Option<u16>,
    pub security: Option<Security>,
    pub username: Option<String>,
    pub from: Option<String>,
    pub public_url: Option<String>,
}

/// The stored row, or an empty one on a deployment nobody has configured.
///
/// **Not an `Option`.** No mail configured is the expected state, and a caller
/// that had to unwrap it would be unwrapping the common case.
pub async fn read(pool: &Pool) -> Result<Stored> {
    // **Unguarded: this is the question "can this deployment send email",
    // asked of a table with no organisation on it.**
    //
    // There is no policy on `mail_settings` for this read to be outside of —
    // it carries no `org_id`, so the guard never filtered it. What the guard
    // would do is refuse it: the default path holds every statement to a
    // resolved organisation and declines the ones it cannot resolve. This
    // read is reached on a deployment that has not been claimed yet (the
    // setup flow, before the first administrator exists), on a cold handle at
    // process start, and from the door, which has no principal at all — and
    // in every one of those the honest answer is the empty row, not a
    // failure. Making it refusable would mean a deployment that has merely
    // never configured SMTP sees an error where it should see "no".
    //
    // Same shape and same reason as `accounts::deployment_setting`.
    let row = sqlx::query(
        "SELECT host, port, security, username, has_secret, mail_from, public_url, proven_at \
         FROM mail_settings WHERE singleton",
    )
    .fetch_optional(&pool.unguarded())
    .await
    .context("reading the mail settings")?;

    let Some(row) = row else {
        return Ok(Stored::default());
    };

    let text = |column: &str| {
        row.get::<Option<String>, _>(column)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    Ok(Stored {
        host: text("host"),
        port: row
            .get::<Option<i32>, _>("port")
            .and_then(|p| u16::try_from(p).ok()),
        security: Some(Security::from_stored(&row.get::<String, _>("security"))),
        username: text("username"),
        has_secret: row.get::<bool, _>("has_secret"),
        from: text("mail_from"),
        public_url: text("public_url"),
        proven_at: row.get("proven_at"),
    })
}

/// Write the row, and the password beside it in the vault.
///
/// `secret` is three answers rather than two, which is what the pane's
/// *Replace* control needs: `None` leaves whatever is there, `Some("")` takes
/// it away, and `Some(value)` replaces it. A form that posts every field on
/// every save would otherwise have to send the password back to keep it —
/// and nothing can read it back to send.
///
/// This is `api/connectors.rs`'s pattern with that one deliberate difference.
/// There, an omitted secret clears `has_secret` while leaving the vault entry;
/// here the row and the vault cannot disagree, because `Mail` is a form
/// somebody saves repeatedly rather than a one-off paste.
pub async fn write(
    pool: &Pool,
    vault: &Vault,
    written: &Written,
    secret: Option<&str>,
    by: &str,
) -> Result<()> {
    // Resolved once, and eagerly, because all three arms below need it: the
    // `None` arm asks the vault whether a password is already there rather
    // than trusting the column, so that the row and the vault cannot
    // disagree about `has_secret`.
    //
    // Eager is safe here in a way it would not be on the read path. A write
    // only happens when an administrator saves the pane, and an
    // administrator existing means the `installation` row does too. A
    // deployment with no organisation yet has nobody to save anything.
    let org = where_the_secret_is_filed(pool)
        .await
        .context("the mail settings were not saved")?;
    let has_secret = match secret {
        Some("") => {
            vault
                .forget(secret_key(&org), "the mail password was removed")
                .await?;
            false
        }
        Some(value) => {
            vault
                .put(secret_key(&org), value, "the mail password was set")
                .await?;
            true
        }
        None => vault.holds(secret_key(&org)).await.unwrap_or(false),
    };

    // **Any change to the settings clears the proof.** A test that got through
    // to the old host says nothing about the new one, and a stale yes is worse
    // than no answer: it is a configured, broken relay with a reassuring
    // column behind it.
    //
    // Compared rather than cleared unconditionally, so that saving a form
    // nobody edited is not a way to silently turn the code method off. A
    // password write always counts as a change — it cannot be read back to be
    // compared, which is the point of where it is kept.
    let kept = read(pool).await?;
    let unchanged = secret.is_none()
        && kept.has_secret == has_secret
        && kept.host == written.host
        && kept.port == written.port
        && kept.security.unwrap_or(Security::Starttls)
            == written.security.unwrap_or(Security::Starttls)
        && kept.username == written.username
        && kept.from == written.from
        && kept.public_url == written.public_url;
    let proven_at = if unchanged { kept.proven_at } else { None };

    sqlx::query(
        "INSERT INTO mail_settings \
           (singleton, host, port, security, username, has_secret, mail_from, public_url, \
            proven_at, updated_by, updated_at) \
         VALUES (true,$1,$2,$3,$4,$5,$6,$7,$8,$9,now()) \
         ON CONFLICT (singleton) DO UPDATE SET \
           host = excluded.host, port = excluded.port, security = excluded.security, \
           username = excluded.username, has_secret = excluded.has_secret, \
           mail_from = excluded.mail_from, public_url = excluded.public_url, \
           proven_at = excluded.proven_at, \
           updated_by = excluded.updated_by, updated_at = now()",
    )
    .bind(written.host.as_deref())
    .bind(written.port.map(i32::from))
    .bind(written.security.unwrap_or(Security::Starttls).stored())
    .bind(written.username.as_deref())
    .bind(has_secret)
    .bind(written.from.as_deref())
    .bind(written.public_url.as_deref())
    .bind(proven_at)
    .bind(by)
    // **Unguarded, for [`read`]'s reason applied to a write.** The row is the
    // deployment's and carries no organisation, so there is no policy here to
    // step around — `with check` would have nothing to check. What the guard
    // would add is a refusal on a deployment whose organisation did not
    // resolve, which would make saving the settings fail on exactly the
    // installation that has not finished setting up.
    .execute(&pool.unguarded())
    .await
    .context("writing the mail settings")?;

    Ok(())
}

/// Record that a message got through.
///
/// Called after a successful test send, and after nothing else. Enablement
/// rather than health: see the migration for what this does not claim.
///
/// **Nothing is recorded when the environment names the relay**, and that is
/// not an optimisation. The send went through the environment's relay, so
/// stamping the stored row would be filing a proof against settings that were
/// never tested — and if the variable later came out of the container, that
/// row would read as proven on the strength of somebody else's relay. The
/// environment case needs no record anyway: [`proven`] answers it from the
/// variable.
pub async fn mark_proven(pool: &Pool, env: &Env) -> Result<()> {
    if env.smtp_url.is_some() {
        return Ok(());
    }
    // **Unguarded, and this one is the most load-bearing of the three.** It
    // runs immediately after a message has actually been delivered. The
    // settings row it stamps is the deployment's, with no organisation to
    // hold the statement to — and a refusal here would leave a relay that
    // has demonstrably worked recorded as unproven, which is the state that
    // keeps the methods needing mail out of the door. The send succeeded;
    // failing to write it down is the one outcome that would be a lie in
    // both directions.
    sqlx::query("UPDATE mail_settings SET proven_at = now() WHERE singleton")
        .execute(&pool.unguarded())
        .await
        .context("recording that a test send got through")?;
    Ok(())
}

/// Why this Firetower's relay may be relied on.
///
/// **Derived rather than stored**, and that is the cheaper and the more honest
/// shape. `proven_at` already records *when a test passed*, so a column beside
/// it could only ever hold one value; the environment case has no row to write
/// to at all, and inventing one at start-up would file configuration as stored
/// state. So the reason is computed from the two things that decide it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Proof {
    /// A message got through, and the pane recorded it.
    Test,
    /// The deployment's environment names the relay, and the operator who set
    /// the variable is making the claim.
    Environment,
}

/// Whether the relay has been proven, and by what.
///
/// **Two cases, and the asymmetry is the whole of the design.**
///
/// A relay typed into the pane is gated: one wrong character in a host or a
/// password is a configuration that looks complete and delivers nothing, and
/// on a deployment whose sign-in sequence requires an emailed code that is
/// every account locked out at once. The remedy has to be reachable, and in
/// the pane it is — *Send a test*, two inches away.
///
/// A relay the deployment's **environment** names is not gated, and gating it
/// would cause the very harm the gate exists to prevent. A hosted instance is
/// configured by the variables its container was started with, by an operator
/// who never sees this pane — so a gate there would mean booting with the code
/// method unavailable and **nobody inside the product who could ever discharge
/// it**. That is a guaranteed lockout in place of a possible one.
///
/// The principle underneath, because it generalises: **a gate is only worth
/// adding where somebody is present who can discharge it.** The test-send gate
/// works in the pane precisely because an administrator is already sitting
/// there with a button. There is no equivalent in the environment path, so a
/// gate there becomes a trap. An operator setting a variable is making a
/// deliberate claim and owns the consequence.
///
/// > The residual risk is accepted and operational rather than coded: wrong
/// > SMTP in a hosted deployment's own provisioning produces the lockout this
/// > gate exists to prevent, moved from the customer to whoever provisions. The
/// > answer is verifying the relay centrally before instances are spun against
/// > it, not a start-up probe here.
///
/// **This function is the one place that decision lives.** Making the gate
/// unconditional is deleting the first branch.
pub fn proven(stored: &Stored, env: &Env) -> Option<Proof> {
    if env.smtp_url.is_some() {
        return Some(Proof::Environment);
    }
    stored.proven_at.map(|_| Proof::Test)
}

/// Everything a send needs, or `None` because this Firetower cannot send.
///
/// The environment outranks the row, per field. A deployment with
/// `FIRETOWER_SMTP_URL` set and nothing else stored sends; one with a row and
/// no From address does not.
pub async fn configured(pool: &Pool, vault: &Vault, env: &Env) -> Result<Option<Config>> {
    let stored = read(pool).await?;

    let relay = match env.relay() {
        Some(Ok(relay)) => relay,
        // Set and unreadable. Nothing is sent rather than something being sent
        // through a relay the operator did not name.
        Some(Err(Unreadable)) => return Ok(None),
        None => {
            let Some(host) = stored.host.clone() else {
                return Ok(None);
            };
            let security = stored.security.unwrap_or(Security::Starttls);
            Relay {
                host,
                port: stored.port.unwrap_or_else(|| security.usual_port()),
                security,
                username: stored.username.clone(),
                // **The organisation is resolved only when there is a secret
                // to open.** A deployment that has never configured mail —
                // which is almost all of them — asks nothing of
                // `installation` on this path, so the common case cannot
                // fail on a lookup it does not need. The vault read itself is
                // on the ordinary guarded path and filters by organisation,
                // because `secrets` does carry one and is under a policy.
                credential: if stored.has_secret {
                    let org = where_the_secret_is_filed(pool).await?;
                    vault
                        .get(secret_key(&org), "sending email")
                        .await?
                        .map(|v| Zeroizing::new(v.to_string()))
                } else {
                    None
                },
            }
        }
    };

    let Some(from) = env
        .from
        .clone()
        .or_else(|| stored.from.clone())
        .and_then(|f| Mailbox::from_str(&f).ok())
    else {
        return Ok(None);
    };

    let Some(origin) = env
        .public_url
        .as_deref()
        .and_then(Origin::parse)
        .or_else(|| stored.public_url.as_deref().and_then(Origin::parse))
    else {
        // **Mandatory once mail exists.** Every link in every message is built
        // from it, and there is no fallback worth having: guessing from the
        // port this process listens on would put `http://localhost:4400` into
        // somebody's mailbox, and reading it off a request is the finding.
        return Ok(None);
    };

    Ok(Some(Config {
        relay,
        from,
        origin,
    }))
}

/// Whether this Firetower may be relied on to send email.
///
/// What a later ticket asks before offering a method that needs mail, so the
/// door never draws a control that cannot work.
///
/// **Stricter than [`configured`], deliberately.** A complete configuration is
/// not a working one, and a relay that looks right and delivers nothing is a
/// locked door on a deployment whose sign-in sequence needs an emailed code —
/// so this also asks whether a message has ever got through. See [`proven`].
///
/// `configured` is the weaker question and stays that way: the test send that
/// does the proving has to be able to run before anything is proven.
pub async fn available(pool: &Pool, vault: &Vault, env: &Env) -> Result<bool> {
    if configured(pool, vault, env).await?.is_none() {
        return Ok(false);
    }
    Ok(proven(&read(pool).await?, env).is_some())
}

/// Hand one message to the relay.
///
/// **The error is the transport's own and is not wrapped.** Somebody
/// configuring a mail server needs `535 5.7.8 Error: authentication failed`;
/// "something went wrong" is worth nothing to them, and the pane draws this
/// string verbatim under *The server's own answer*.
pub async fn send(
    config: &Config,
    message: Message,
) -> std::result::Result<(), lettre::transport::smtp::Error> {
    let host = config.relay.host.as_str();
    let builder = match config.relay.security {
        Security::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(host)?,
        Security::Starttls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host)?,
        // Named `dangerous` by `lettre` and it is: the credential below goes
        // over the wire in the clear. Reachable only by asking for it in the
        // pane, under a hint that says so.
        Security::None => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host),
    };

    let builder = builder.port(config.relay.port);
    let builder = match (&config.relay.username, &config.relay.credential) {
        (Some(user), Some(password)) => {
            builder.credentials(Credentials::new(user.clone(), password.to_string()))
        }
        // A username with no password, or a password with no username, is
        // neither half of a credential. Sent unauthenticated rather than with
        // an empty string, which some relays accept and then refuse the
        // envelope for.
        _ => builder,
    };

    builder.build().send(message).await.map(|_| ())
}

/// The message a test send delivers.
///
/// Built here rather than in the handler so that what reaches a mailbox is
/// decided in one place, next to the copy it is made of.
pub fn test_message(
    config: &Config,
    to: &Mailbox,
    organization: Option<&str>,
) -> Result<Message, lettre::error::Error> {
    let written = copy::test_message(organization, &config.origin);
    Message::builder()
        .from(config.from.clone())
        .to(to.clone())
        .subject(written.subject)
        .body(written.body)
}

/// Read `smtp://` or `smtps://` into a relay.
///
/// Hand-parsed rather than handed to `AsyncSmtpTransport::from_url`, for one
/// reason: the error. `from_url`'s failure can carry the URL, and the URL
/// carries the password — so a malformed variable would put a credential into
/// an error body. [`Unreadable`] carries nothing at all.
fn parse_url(url: &str) -> std::result::Result<Relay, Unreadable> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://").ok_or(Unreadable)?;
    let scheme = scheme.to_ascii_lowercase();

    let (authority, query) = match rest.split_once('?') {
        Some((a, q)) => (a, Some(q)),
        None => (rest, None),
    };
    // A path is not refused, only ignored: nothing after the host means
    // anything to SMTP, and `smtps://host:465/` is what a provider's
    // documentation sometimes prints.
    let authority = authority.split('/').next().unwrap_or_default();

    let told = query
        .and_then(|q| {
            q.split('&')
                .filter_map(|pair| pair.split_once('='))
                .find(|(k, _)| k.eq_ignore_ascii_case("tls"))
                .map(|(_, v)| v.to_ascii_lowercase())
        })
        .filter(|v| !v.is_empty());
    let security = Security::of(&scheme, told.as_deref()).ok_or(Unreadable)?;

    // The *last* `@`, so a password holding one still parses. Providers hand
    // out passwords that are email addresses often enough to matter.
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, authority),
    };

    let (host, port) = split_host_port(hostport)?;
    if host.is_empty() {
        return Err(Unreadable);
    }

    let (username, credential) = match userinfo {
        None => (None, None),
        Some(info) => {
            let (user, pass) = match info.split_once(':') {
                Some((u, p)) => (u, Some(p)),
                None => (info, None),
            };
            (
                Some(decode(user)).filter(|u| !u.is_empty()),
                pass.map(decode)
                    .filter(|p| !p.is_empty())
                    .map(Zeroizing::new),
            )
        }
    };

    Ok(Relay {
        host,
        port: port.unwrap_or_else(|| security.usual_port()),
        security,
        username,
        credential,
    })
}

/// `host`, `host:port`, `[::1]` or `[::1]:port`.
fn split_host_port(hostport: &str) -> std::result::Result<(String, Option<u16>), Unreadable> {
    if let Some(rest) = hostport.strip_prefix('[') {
        let (host, after) = rest.split_once(']').ok_or(Unreadable)?;
        let port = match after {
            "" => None,
            p => Some(p.strip_prefix(':').ok_or(Unreadable)?),
        };
        return Ok((host.to_string(), parse_port(port)?));
    }
    match hostport.rsplit_once(':') {
        Some((host, port)) => Ok((host.to_string(), parse_port(Some(port))?)),
        None => Ok((hostport.to_string(), None)),
    }
}

fn parse_port(port: Option<&str>) -> std::result::Result<Option<u16>, Unreadable> {
    match port {
        None => Ok(None),
        Some(p) => match p.parse::<u16>() {
            Ok(0) | Err(_) => Err(Unreadable),
            Ok(p) => Ok(Some(p)),
        },
    }
}

/// Percent-decoding, for the one place a URL carries arbitrary bytes.
///
/// A relay password routinely holds `/`, `:`, `@` and `+`, so a provider that
/// prints a URL prints it encoded. `+` is left alone: it is a form-encoding
/// convention and not a URL one, and a password containing a literal `+` is
/// commoner here than one that meant a space.
fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or_default();
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests;
