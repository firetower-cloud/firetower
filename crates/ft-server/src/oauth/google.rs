//! Signing in **to Firetower** with Google, and why it is not in the module
//! around it.
//!
//! ## This is not a git host
//!
//! Everything else under `oauth/` authorizes Firetower against somebody
//! else's repository server: a device-authorization grant or a pasted token,
//! stored in the vault, spent on `git push`. This asks a different question
//! — *who is at the keyboard* — and the answer is a Firetower session rather
//! than a credential anybody keeps. Nothing is written to the vault, no
//! grant is stored, and `oauth::grant::Renewals` is not reached: the token
//! Google issues is spent once, inside the request that asked for it, and
//! dropped.
//!
//! It lives here anyway because this is where an operator looks for the word
//! OAuth, and because [`crate::oauth::client`] is the one HTTP client this
//! crate talks to other people's servers with.
//!
//! ## What was already here, and what was not
//!
//! `crate::connectors` is the authorization-code flow this follows, down to
//! the shape of the `state` handle. It has [`crate::connectors::Pkce`],
//! `authorize_url`, `exchange` and a `connector_pending` table whose row is
//! deleted on first use — a complete OAuth 2.1 client with Google-specific
//! parameters already written. `oauth::grant`, which reads like the obvious
//! neighbour, gives almost nothing: it is a vault token-lifecycle helper,
//! and its `read` drops `id_token` on the floor.
//!
//! What is genuinely new is three things:
//!
//! 1. **The `id_token`**, which is where the address is. See [`Identity`].
//! 2. **A `nonce`**, which `connectors` has no use for and OpenID Connect
//!    requires: it binds the token to the request that asked for it.
//! 3. **The state store**, which is in memory here rather than in a table.
//!    `connector_pending` belongs to a person who is already signed in; this
//!    one is minted for somebody who is not, so there is nobody to file the
//!    row against. `crate::auth::challenge` is the precedent and the reason
//!    — a sign-in nobody finished should not survive a restart.
//!
//! ## Why the `id_token`'s signature is not checked
//!
//! **Because of where it came from, not because it is cheap.** The token is
//! read out of the body of a response to a request *this process* made,
//! over TLS, to a hostname pinned in [`TOKEN_URL`], carrying a client secret
//! only this installation holds. OpenID Connect Core §3.1.3.7 says so in as
//! many words: where the ID token arrives by direct communication between
//! the client and the token endpoint, TLS server validation *may* be used in
//! place of checking the signature. Google's own documentation says the same
//! thing about this flow.
//!
//! What that saves is a JWKS fetch, a key cache, a rotation story and an
//! RS256 verifier on the sign-in path — four things that fail at the worst
//! moment and none of which would be checking anything TLS has not already
//! established.
//!
//! **What is still checked, because TLS says nothing about it**: `iss`,
//! `aud`, `exp`, `nonce` and `email_verified`. [`Identity::read`] is where,
//! and each has a test naming what it would admit.
//!
//! **What would make this wrong** is reading an `id_token` out of anything
//! but that response — a fragment in a redirect, a header, a parameter a
//! browser carried. There is no such path here, and
//! [`Identity::read`] is private to this module so there cannot be one
//! without a change to this file.

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::connectors::Pkce;
use crate::oauth::client;

/// The client id, which is not a secret.
///
/// **An environment variable rather than a row**, for
/// `auth::policy::google_client_registered`'s reason: configuration that
/// must not outlive the container is read from the container.
pub const CLIENT_ID_ENV: &str = "FIRETOWER_GOOGLE_CLIENT_ID";

/// The client secret, which is.
///
/// Held as a plain `String` and never logged, printed or returned. It is not
/// in the vault: the vault is per-organisation and encrypted with a root key
/// this process already holds, and a deployment-wide credential that the
/// operator supplies has nothing to gain from being re-encrypted by the
/// process that was given it.
pub const CLIENT_SECRET_ENV: &str = "FIRETOWER_GOOGLE_CLIENT_SECRET";

/// Where a browser is sent.
///
/// Fixed rather than discovered. `connectors::discover` exists because an
/// MCP server is whatever somebody installed; Google's endpoints are
/// published, stable, and the same for every installation on earth — and a
/// discovery round trip on the sign-in path is a second thing that can be
/// down when somebody is trying to get in.
const AUTHORIZE_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";

/// Where the code is exchanged. **The whole of why the signature is not
/// checked is that this hostname is in the source and the request is ours.**
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

/// What Google puts in `iss`.
///
/// Two spellings, and both are Google's. The `https://` form is what the
/// discovery document publishes and what most tokens carry; the bare form is
/// still issued and is documented as valid. Accepting one would refuse real
/// tokens, and accepting anything would be accepting nothing.
const ISSUERS: [&str; 2] = ["https://accounts.google.com", "accounts.google.com"];

/// What is asked for, and it is the least that identifies anybody.
///
/// `openid` for the `id_token`, `email` for the address the account is keyed
/// on. **Not `profile`**: a name and a picture are not needed to sign
/// somebody in, and a scope asked for is a scope on the consent screen.
const SCOPE: &str = "openid email";

/// How long a started sign-in is worth coming back from.
///
/// `challenge::GOOD_FOR`'s ten minutes would be generous; this is the time
/// between pressing a button and finishing a Google consent screen, which is
/// seconds unless somebody has to sign in to Google first.
const GOOD_FOR: Duration = Duration::from_secs(10 * 60);

/// The application this installation is registered as.
///
/// `crate::billing::Billing`'s shape: loaded once from the environment, held
/// on [`crate::AppState`], and absent on every installation that configured
/// nothing.
#[derive(Clone)]
pub struct Client {
    id: Arc<str>,
    secret: Arc<str>,
}

impl Client {
    /// Read the pair out of the environment, warning about a half of one.
    ///
    /// **It never stops the process, and that is a decision against the
    /// neighbour it most resembles.** `billing::Billing::load` refuses to
    /// start on a comparable mistake, and the argument there is good: a
    /// signup that dead-ends is worse than a container that does not come
    /// up, and nothing an operator waits for will fix it.
    ///
    /// This one is different in the direction that matters. **A deployment
    /// missing half of this is not broken — it is a deployment without
    /// Google**, which is every self-hosted installation and is a perfectly
    /// good state. There is no dead end to protect anybody from, because
    /// [`crate::auth::policy::Reachable`] answers `google: false` with no
    /// client and the way is never advertised: no button is drawn, so
    /// nothing can be pressed and fail.
    ///
    /// What refusing would buy is a louder message. What it would cost is
    /// the control plane not booting because a secret fetch came back empty
    /// — on a service that is replaced to deploy, which means minutes of
    /// 503 over a sign-in method that was simply going to be off.
    /// `STRIPE_PRICE_*` is the precedent and takes the same line.
    pub fn from_env() -> Option<Self> {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        match Self::of(read(CLIENT_ID_ENV), read(CLIENT_SECRET_ENV)) {
            Ok(client) => client,
            Err(said) => {
                // **The operator's copy and the only place it appears**,
                // because nobody signing in will ever see a consequence:
                // there is no button to press.
                tracing::warn!("{said}");
                None
            }
        }
    }

    /// [`Client::from_env`] over values that have already been read.
    ///
    /// `Err` is a **half**-configured deployment and carries the sentence to
    /// warn with. It is not a refusal and no caller treats it as one — see
    /// [`Client::from_env`] — and it is a `Result` rather than a second
    /// `Option` so that the sentence cannot be dropped by a caller that was
    /// only looking for a client.
    ///
    /// A free-standing rule over plain values so both arms can be driven
    /// without a process environment, which `policy::allowed_from_env` is
    /// the precedent for: the suite runs in parallel and `set_var` is
    /// process-wide, so a test that set one of these would be setting it for
    /// every other test at the same time.
    pub fn of(id: Option<String>, secret: Option<String>) -> Result<Option<Self>, String> {
        match (id, secret) {
            (None, None) => Ok(None),
            (Some(id), Some(secret)) => Ok(Some(Self {
                id: Arc::from(id.as_str()),
                secret: Arc::from(secret.as_str()),
            })),
            (Some(_), None) => Err(format!(
                "{CLIENT_ID_ENV} is set and {CLIENT_SECRET_ENV} is not, so Google sign-in \
                 cannot be finished and is not offered. Set both, or neither."
            )),
            (None, Some(_)) => Err(format!(
                "{CLIENT_SECRET_ENV} is set and {CLIENT_ID_ENV} is not, so there is no \
                 application to sign anybody in to. Google sign-in is not offered. Set \
                 both, or neither."
            )),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }
}

/// The secret never reaches a log line, a panic message or a debug print.
impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("google::Client")
            .field("id", &self.id)
            .field("secret", &"…")
            .finish()
    }
}

/// Where Google sends the browser back to.
///
/// **One function, so the value sent to Google and the value the callback is
/// mounted at cannot drift.** It is also the value an operator has to paste
/// into the Cloud Console, and the one thing there is no second source of
/// truth for: Google compares it byte for byte, and a trailing slash is a
/// different URI.
///
/// Built from `api_url` rather than `public_url`, which is
/// `api::connectors::redirect_uri`'s choice one door along and is the same
/// question: this is an endpoint on the API, and in development the two
/// differ.
pub fn redirect_uri(api_url: &str) -> String {
    format!(
        "{}/api/v1/auth/google/callback",
        api_url.trim_end_matches('/')
    )
}

/// A sign-in that has been started and not finished.
///
/// **In memory, like `crate::auth::challenge`**, and for that module's
/// reason rather than for convenience: there is nobody to file it against.
/// `connector_pending` is a table because the person who starts a connector
/// authorization is already signed in and the row is theirs; whoever presses
/// *Continue with Google* has no account, possibly no account anywhere, and
/// a row keyed on nothing is a row nothing cleans up.
///
/// A restart loses every one of these, which is the same cost
/// `FIRST_SIGNIN_OVER` already pays and is answered by pressing the button
/// again.
struct Started {
    verifier: String,
    nonce: String,
    /// Where to send the browser once this is over. The page that started
    /// it, so somebody who signed in from a deep link lands back on it.
    back_to: String,
    at: Instant,
}

/// Every sign-in waiting on a browser.
fn waiting() -> &'static Mutex<HashMap<String, Started>> {
    static HELD: OnceLock<Mutex<HashMap<String, Started>>> = OnceLock::new();
    HELD.get_or_init(|| Mutex::new(HashMap::new()))
}

/// What a started sign-in hands back.
pub struct Begun {
    /// Where to send the browser.
    pub url: String,
}

/// Start one: mint the handles, remember them, and build the URL.
///
/// **The `state` is the only thing tying a callback to the request that
/// started it**, and it is 24 bytes of the same CSPRNG the vault seals with.
/// It is spent on first use, so a replayed callback finds nothing.
pub fn begin(client: &Client, api_url: &str, back_to: &str) -> Begun {
    let pkce = Pkce::new();
    let state = random_handle();
    let nonce = random_handle();

    sweep();
    waiting().lock().unwrap().insert(
        state.clone(),
        Started {
            verifier: pkce.verifier,
            nonce: nonce.clone(),
            back_to: back_to.to_string(),
            at: Instant::now(),
        },
    );

    let mut url = reqwest::Url::parse(AUTHORIZE_URL).expect("a constant that parses");
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", "code");
        q.append_pair("client_id", client.id());
        q.append_pair("redirect_uri", &redirect_uri(api_url));
        q.append_pair("scope", SCOPE);
        q.append_pair("state", &state);
        q.append_pair("nonce", &nonce);
        q.append_pair("code_challenge", &pkce.challenge);
        q.append_pair("code_challenge_method", "S256");
        // **No `access_type=offline` and no `prompt=consent`**, which is
        // where this parts from `connectors::authorize_url`. Those two ask
        // Google for a refresh token, and a refresh token is for holding a
        // connection open for hours. Nothing here is held: the token is
        // spent inside this request and dropped. Asking for one would be
        // asking a person to approve offline access to sign in.
    }

    Begun {
        url: url.to_string(),
    }
}

/// Why a callback did not produce somebody.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    /// The `state` is unknown: never minted, already spent, past its ten
    /// minutes, or lost to a restart.
    #[error("that sign-in is not one this Firetower started")]
    Unknown,
    /// Google would not exchange the code, or answered something this cannot
    /// read, or the token did not check out.
    #[error("{0}")]
    NotSignedIn(String),
}

/// Who Google says is at the keyboard.
#[derive(Debug)]
pub struct Identity {
    /// Google's own stable identifier for the account. Not used as a key
    /// here — an address is — and carried so a log line can name the
    /// account without naming the address.
    pub subject: String,
    /// The address, lower-cased by Google and verified by it.
    pub email: String,
    /// Where to send the browser back to, as [`begin`] was told.
    pub back_to: String,
}

/// Finish one: spend the handle, exchange the code, and read the token.
///
/// **The handle is spent whether or not what follows works**, which is
/// `challenge::claim`'s rule and for its reason: a code that reached the
/// callback has been seen by a browser, and a second attempt at it is
/// somebody replaying rather than somebody retrying.
pub async fn finish(
    client: &Client,
    api_url: &str,
    state: &str,
    code: &str,
) -> Result<Identity, Refused> {
    let Some(started) = waiting().lock().unwrap().remove(state) else {
        return Err(Refused::Unknown);
    };
    if started.at.elapsed() > GOOD_FOR {
        return Err(Refused::Unknown);
    }

    let token = exchange(client, api_url, code, &started.verifier)
        .await
        .map_err(|e| Refused::NotSignedIn(format!("{e:#}")))?;

    let claims = Identity::read(&token, client.id(), &started.nonce)
        .map_err(|e| Refused::NotSignedIn(format!("{e:#}")))?;

    Ok(Identity {
        subject: claims.0,
        email: claims.1,
        back_to: started.back_to,
    })
}

/// The token endpoint's answer, with the one field that matters.
#[derive(Deserialize)]
struct Tokens {
    /// **The whole reason `oauth::grant::read` is not used here.** That
    /// function takes the same body and keeps `access_token`,
    /// `refresh_token` and `expires_in` — everything this does not need and
    /// nothing it does.
    id_token: String,
}

async fn exchange(app: &Client, api_url: &str, code: &str, verifier: &str) -> Result<String> {
    let redirect = redirect_uri(api_url);
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect.as_str()),
        ("client_id", app.id()),
        ("client_secret", &app.secret),
        ("code_verifier", verifier),
    ];

    let r = client()?
        .post(TOKEN_URL)
        .form(&form)
        .send()
        .await
        .context("asking Google to exchange the code")?;

    let status = r.status();
    let body = r.text().await.unwrap_or_default();
    if !status.is_success() {
        // **Google's own words are not in the error.** They are in the log
        // line at the call site; what reaches a person is
        // `copy::GOOGLE_DID_NOT_SIGN_YOU_IN`. `invalid_client` is worth
        // everything to the operator who mistyped a secret and nothing to
        // somebody at a sign-in page.
        bail!("Google refused the code: {status}");
    }

    let tokens: Tokens =
        serde_json::from_str(&body).context("Google's answer carried no id_token")?;
    Ok(tokens.id_token)
}

/// The claims a signed-in person is made of.
#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: String,
    sub: String,
    exp: i64,
    /// Absent is a refusal rather than a pass. See [`Identity::read`].
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default)]
    email: Option<String>,
    /// **Google sends this as a bool or as the string `"true"`**, depending
    /// on the endpoint and the era. Both are in the wild and a deployment
    /// that accepted only one would refuse half its customers.
    #[serde(default)]
    email_verified: Option<serde_json::Value>,
}

impl Identity {
    /// Read the token, and refuse everything TLS does not already settle.
    ///
    /// Returns the subject and the address. Private, and deliberately: the
    /// argument for not checking the signature is an argument about *where
    /// the token came from*, so a second caller handing it a token from
    /// somewhere else would make this module's header false. See that
    /// header.
    ///
    /// Five checks, and each one is a thing that would otherwise be
    /// admitted:
    ///
    /// | | what it would admit |
    /// |---|---|
    /// | `iss` | a token from an issuer that is not Google |
    /// | `aud` | a token Google issued for **a different application**, which is the classic one: anybody with their own Google client could mint one |
    /// | `exp` | a token recovered from somewhere months later |
    /// | `nonce` | a token obtained in a different flow and replayed into this one |
    /// | `email_verified` | a Google account whose address Google has not confirmed |
    fn read(id_token: &str, client_id: &str, nonce: &str) -> Result<(String, String)> {
        let payload = jwt_payload(id_token)?;
        let claims: Claims =
            serde_json::from_slice(&payload).context("reading the token Google sent back")?;

        if !ISSUERS.contains(&claims.iss.as_str()) {
            bail!("that token was not issued by Google");
        }
        if claims.aud != client_id {
            bail!("that token was issued for a different application");
        }
        if claims.exp <= chrono::Utc::now().timestamp() {
            bail!("that token has expired");
        }

        // **An absent nonce fails here, which an `unwrap_or_default`
        // comparison would not.** `begin` always mints one, so a token
        // carrying none is not a token from a sign-in this process started
        // — and `Option<String>` unwrapped to `""` against an empty
        // expectation is how that becomes a pass.
        // `a_token_with_no_nonce_is_refused` is the case.
        if claims.nonce.as_deref() != Some(nonce) || nonce.is_empty() {
            bail!("that token answers a different sign-in");
        }

        let email = claims
            .email
            .map(|e| e.trim().to_lowercase())
            .filter(|e| !e.is_empty())
            .context("that Google account has no email address")?;
        if !verified(claims.email_verified.as_ref()) {
            bail!("Google has not confirmed that address");
        }

        Ok((claims.sub, email))
    }
}

/// Whether Google has confirmed the address, in either shape it says so.
///
/// **A bool and the string `"true"` are both in the wild**, and a
/// deployment that took one of them would refuse half its customers for a
/// reason nobody could see. Anything else — `false`, `"false"`, a number,
/// absent — is not a yes, which is the direction this has to fail in: an
/// unconfirmed address is an account somebody else may own.
fn verified(said: Option<&serde_json::Value>) -> bool {
    match said {
        Some(serde_json::Value::Bool(yes)) => *yes,
        Some(serde_json::Value::String(text)) => text == "true",
        _ => false,
    }
}

/// The middle segment of a JWT, decoded.
///
/// base64url without padding, which is what a JWT is specified in and what
/// `connectors::b64url` writes. Built on `ft_proto`'s base64 for that
/// function's reason: the alphabet differs in two characters and the padding
/// is dropped, and a second base64 dependency for that is not worth it.
fn jwt_payload(token: &str) -> Result<Vec<u8>> {
    let mut parts = token.split('.');
    let (_header, payload) = (
        parts.next().context("that is not a token")?,
        parts.next().context("that is not a token")?,
    );
    let standard = payload.replace('-', "+").replace('_', "/");
    let padded = match standard.len() % 4 {
        0 => standard,
        n => format!("{standard}{}", "=".repeat(4 - n)),
    };
    ft_proto::decode(&padded).context("that token's claims are not base64")
}

/// 24 bytes of the CSPRNG, as hex.
///
/// `challenge::mint_id`'s shape and its size. The `state` is the only thing
/// standing between a callback and the sign-in it claims to finish.
fn random_handle() -> String {
    use chacha20poly1305::aead::rand_core::RngCore;
    let mut raw = [0u8; 24];
    chacha20poly1305::aead::OsRng.fill_bytes(&mut raw);
    raw.iter().map(|b| format!("{b:02x}")).collect()
}

/// Drop sign-ins nobody came back from.
///
/// Called when one is started rather than on a timer: the map is bounded by
/// how many people press the button inside ten minutes, and a task that
/// exists to clean up a handful of entries is a task to get wrong.
fn sweep() {
    waiting()
        .lock()
        .unwrap()
        .retain(|_, s| s.at.elapsed() <= GOOD_FOR);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A token, as Google's token endpoint would send it. The header and the
    /// signature are not read, so they are not real.
    fn token(claims: serde_json::Value) -> String {
        let b64 = |bytes: &[u8]| {
            ft_proto::encode(bytes)
                .replace('+', "-")
                .replace('/', "_")
                .trim_end_matches('=')
                .to_string()
        };
        format!(
            "{}.{}.{}",
            b64(br#"{"alg":"RS256"}"#),
            b64(claims.to_string().as_bytes()),
            "not-checked-see-the-module-header"
        )
    }

    fn good() -> serde_json::Value {
        serde_json::json!({
            "iss": "https://accounts.google.com",
            "aud": "our-client-id",
            "sub": "1098...",
            "exp": chrono::Utc::now().timestamp() + 300,
            "nonce": "the-nonce",
            "email": "Ana@Acme.test",
            "email_verified": true,
        })
    }

    /// The happy path, and the one normalisation this does to what Google
    /// sent.
    #[test]
    fn a_token_from_google_names_a_lower_cased_address() {
        let (sub, email) =
            Identity::read(&token(good()), "our-client-id", "the-nonce").expect("Google's own");
        assert_eq!(sub, "1098...");
        assert_eq!(
            email, "ana@acme.test",
            "an address is matched case-insensitively everywhere else here, \
             so it is lower-cased once at the edge"
        );
    }

    /// **The five refusals, each named by what it would otherwise admit.**
    ///
    /// Driven one at a time off a token that is otherwise good, so each case
    /// fails for its own reason — a fixture that was wrong in two ways would
    /// pass five assertions and prove one.
    #[test]
    fn every_claim_that_is_checked_refuses_on_its_own() {
        let cases: [(&str, serde_json::Value, &str); 6] = [
            (
                "a token from somebody else's issuer",
                serde_json::json!({"iss": "https://accounts.evil.test"}),
                "not issued by Google",
            ),
            (
                "a token Google minted for a different application",
                serde_json::json!({"aud": "somebody-elses-client-id"}),
                "a different application",
            ),
            (
                "a token that has expired",
                serde_json::json!({"exp": chrono::Utc::now().timestamp() - 1}),
                "expired",
            ),
            (
                "a token obtained in another flow and replayed into this one",
                serde_json::json!({"nonce": "a-different-nonce"}),
                "a different sign-in",
            ),
            (
                "an address Google has not confirmed",
                serde_json::json!({"email_verified": false}),
                "not confirmed",
            ),
            (
                "an account with no address at all",
                serde_json::json!({"email": serde_json::Value::Null}),
                "no email address",
            ),
        ];

        for (what, change, says) in cases {
            let mut claims = good();
            for (k, v) in change.as_object().expect("an object") {
                claims[k] = v.clone();
            }
            let refused =
                Identity::read(&token(claims), "our-client-id", "the-nonce").expect_err(what);
            assert!(format!("{refused:#}").contains(says), "{what}: {refused:#}");
        }

        // **The control.** Every case above mutates one field of `good()`,
        // so a `good()` that was itself refused would make all six pass for
        // the wrong reason.
        assert!(Identity::read(&token(good()), "our-client-id", "the-nonce").is_ok());
    }

    /// A token with no `nonce` at all is refused, which is not the same case
    /// as one whose nonce differs.
    ///
    /// It is the one a `claims.nonce.unwrap_or_default() == nonce`
    /// comparison would admit on an empty nonce, and the reason the check is
    /// written over the payload rather than over an `Option`.
    #[test]
    fn a_token_with_no_nonce_is_refused() {
        let mut claims = good();
        claims.as_object_mut().expect("an object").remove("nonce");
        let refused = Identity::read(&token(claims.clone()), "our-client-id", "the-nonce")
            .expect_err("no nonce");
        assert!(format!("{refused:#}").contains("a different sign-in"));

        // **The case a mutation run found this test could not see.**
        //
        // Written as `claims.nonce.unwrap_or_default() != nonce`, the line
        // above still refuses — `""` is not `"the-nonce"` — and the whole
        // of this module's suite stays green. What that spelling admits is
        // *no nonce in the token* against *no nonce expected*: two empty
        // strings, compared equal, and a token obtained in some other flow
        // signs somebody in.
        //
        // `begin` always mints 24 bytes, so nothing in this build reaches
        // it today. It is pinned anyway, because what would reach it is one
        // edit — a `nonce` threaded through as `Option`, a default on a
        // struct, a second caller — and the failure is silent.
        assert!(
            Identity::read(&token(claims), "our-client-id", "").is_err(),
            "a token with no nonce was accepted against no expected nonce, \
             which is two empty strings comparing equal"
        );
    }

    /// Both spellings Google issues, because accepting one refuses real
    /// tokens and accepting neither refuses all of them.
    #[test]
    fn both_of_googles_issuer_spellings_are_accepted() {
        for said in ISSUERS {
            let mut claims = good();
            claims["iss"] = serde_json::json!(said);
            assert!(
                Identity::read(&token(claims), "our-client-id", "the-nonce").is_ok(),
                "{said}"
            );
        }
    }

    /// `email_verified` arrives as a bool and as the string `"true"`, and a
    /// deployment that took one would refuse half its customers.
    #[test]
    fn email_verified_is_read_in_both_shapes_google_sends() {
        for said in [serde_json::json!(true), serde_json::json!("true")] {
            let mut claims = good();
            claims["email_verified"] = said.clone();
            assert!(
                Identity::read(&token(claims), "our-client-id", "the-nonce").is_ok(),
                "{said}"
            );
        }
        // And the string that is not `"true"` is not a yes.
        let mut claims = good();
        claims["email_verified"] = serde_json::json!("false");
        assert!(Identity::read(&token(claims), "our-client-id", "the-nonce").is_err());
    }

    /// **A deployment with neither variable is not a broken one**, and this
    /// is the assertion a self-hoster's installation rests on.
    ///
    /// Every self-hosted Firetower has neither. If this answered anything
    /// but `Ok(None)` — if it refused, or panicked, or produced a client
    /// with an empty id — the control plane would stop starting for every
    /// installation that upgrades into this release, over a sign-in method
    /// none of them asked for.
    #[test]
    fn a_deployment_with_no_google_variables_is_an_ordinary_one() {
        assert!(
            Client::of(None, None)
                .expect("unset is not an error")
                .is_none(),
            "a self-hosted installation has neither of these and must boot"
        );
        // Empty and whitespace reach `of` as `None` — `from_env` filters
        // them — which is the state a secret fetch that came back blank
        // produces.
        assert!(Client::of(None, None).is_ok());

        // The control: the pair *does* produce a client, or the assertion
        // above is that the feature was never built.
        let both = Client::of(Some("cid".into()), Some("sec".into()))
            .expect("a configured deployment")
            .expect("registered");
        assert_eq!(both.id(), "cid");
    }

    /// **Half of it is warned about and never fatal**, which is the line
    /// this takes against `billing::Billing::load` next door.
    ///
    /// The failure being avoided is concrete: the control plane is replaced
    /// to deploy, so refusing to start over a secret that came back empty
    /// is minutes of 503 in exchange for a sign-in method that was going to
    /// be off either way. Nobody signing in sees a consequence — with no
    /// client the way is not advertised, so there is no button to press.
    #[test]
    fn half_a_google_is_warned_about_rather_than_fatal() {
        let no_secret =
            Client::of(Some("cid".into()), None).expect_err("half a configuration is worth saying");
        assert!(no_secret.contains(CLIENT_SECRET_ENV), "{no_secret}");
        assert!(
            no_secret.contains("is not offered"),
            "the warning has to say what actually happens, which is nothing: {no_secret}"
        );

        let no_id = Client::of(None, Some("sec".into())).expect_err("no application to sign in to");
        assert!(no_id.contains(CLIENT_ID_ENV), "{no_id}");
        assert!(no_id.contains("is not offered"), "{no_id}");

        // **The half that makes this a warning rather than a refusal.**
        // `Err` here is a sentence, not a `bail!`, and `from_env` logs it
        // and answers `None` — so a boot cannot be stopped by it. Asserted
        // on the type: an `anyhow::Error` would have travelled up through
        // `run`'s `?` and taken the process with it.
        let _: Result<Option<Client>, String> = Client::of(None, None);
    }

    /// The secret is not in a debug print, which is where credentials leak
    /// into logs.
    #[test]
    fn the_secret_is_not_printable() {
        let client = Client::of(Some("cid".into()), Some("s3cr3t".into()))
            .unwrap()
            .unwrap();
        let said = format!("{client:?}");
        assert!(!said.contains("s3cr3t"), "{said}");
        assert!(said.contains("cid"), "the id is not a secret: {said}");
    }

    /// **The one value an operator has to paste into the Cloud Console.**
    ///
    /// Google compares it byte for byte, so a trailing slash on `api_url` is
    /// a different URI and a sign-in that fails with `redirect_uri_mismatch`
    /// — which says nothing about which end is wrong.
    #[test]
    fn the_redirect_uri_is_one_string_however_the_address_is_written() {
        assert_eq!(
            redirect_uri("https://cloud.usefiretower.com"),
            "https://cloud.usefiretower.com/api/v1/auth/google/callback"
        );
        assert_eq!(
            redirect_uri("https://cloud.usefiretower.com/"),
            "https://cloud.usefiretower.com/api/v1/auth/google/callback",
            "a trailing slash is a different URI to Google and must not be \
             a different URI to us"
        );
    }

    /// What the browser is sent to, and the three parameters that are not
    /// decoration.
    #[test]
    fn the_authorize_url_carries_pkce_a_nonce_and_our_redirect() {
        let client = Client::of(Some("cid".into()), Some("sec".into()))
            .unwrap()
            .unwrap();
        let begun = begin(&client, "https://cloud.usefiretower.com", "/");
        let url = reqwest::Url::parse(&begun.url).expect("a URL");
        let q: HashMap<_, _> = url.query_pairs().into_owned().collect();

        assert_eq!(url.host_str(), Some("accounts.google.com"));
        assert_eq!(q.get("response_type").map(String::as_str), Some("code"));
        assert_eq!(q.get("client_id").map(String::as_str), Some("cid"));
        assert_eq!(q.get("scope").map(String::as_str), Some("openid email"));
        assert_eq!(
            q.get("redirect_uri").map(String::as_str),
            Some("https://cloud.usefiretower.com/api/v1/auth/google/callback")
        );
        assert_eq!(
            q.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
        assert!(q.get("code_challenge").is_some_and(|c| c.len() > 20));
        assert!(q.get("state").is_some_and(|s| s.len() == 48));
        assert!(q.get("nonce").is_some_and(|s| s.len() == 48));

        // **Not asked for, and the absence is the assertion.** These two are
        // `connectors::authorize_url`'s, and they ask a person to approve
        // offline access in order to sign in.
        assert!(!q.contains_key("access_type"));
        assert!(!q.contains_key("prompt"));
    }

    /// Two sign-ins started at once do not share a handle, and neither can
    /// finish the other.
    #[test]
    fn every_started_sign_in_has_its_own_handle() {
        let client = Client::of(Some("cid".into()), Some("sec".into()))
            .unwrap()
            .unwrap();
        let one = begin(&client, "https://x.test", "/a");
        let two = begin(&client, "https://x.test", "/b");
        let state = |begun: &Begun| {
            reqwest::Url::parse(&begun.url)
                .unwrap()
                .query_pairs()
                .find(|(k, _)| k == "state")
                .map(|(_, v)| v.to_string())
                .unwrap()
        };
        assert_ne!(state(&one), state(&two));

        let held = waiting().lock().unwrap();
        assert_ne!(
            held.get(&state(&one)).map(|s| s.nonce.clone()),
            held.get(&state(&two)).map(|s| s.nonce.clone()),
            "two sign-ins sharing a nonce is two tokens either of them accepts"
        );
        assert_eq!(
            held.get(&state(&one)).map(|s| s.back_to.as_str()),
            Some("/a")
        );
        assert_eq!(
            held.get(&state(&two)).map(|s| s.back_to.as_str()),
            Some("/b")
        );
    }

    /// **A callback nobody started is refused, and a replayed one finds
    /// nothing.**
    #[tokio::test]
    async fn a_state_nobody_minted_or_already_spent_is_refused() {
        let client = Client::of(Some("cid".into()), Some("sec".into()))
            .unwrap()
            .unwrap();

        let made_up = finish(&client, "https://x.test", "never-minted", "code")
            .await
            .expect_err("a callback this Firetower did not start");
        assert!(matches!(made_up, Refused::Unknown), "{made_up:?}");

        // One that was started, spent by hand the way `finish` spends it,
        // and then replayed.
        let begun = begin(&client, "https://x.test", "/");
        let state = reqwest::Url::parse(&begun.url)
            .unwrap()
            .query_pairs()
            .find(|(k, _)| k == "state")
            .map(|(_, v)| v.to_string())
            .unwrap();
        assert!(waiting().lock().unwrap().remove(&state).is_some());

        let replayed = finish(&client, "https://x.test", &state, "code")
            .await
            .expect_err("the handle is spent on first use");
        assert!(matches!(replayed, Refused::Unknown), "{replayed:?}");
    }

    /// A JWT's payload is base64url with the padding dropped, and all three
    /// lengths have to decode.
    #[test]
    fn a_payload_decodes_at_every_padding_length() {
        for claims in [
            serde_json::json!({"a": "1"}),
            serde_json::json!({"a": "12"}),
            serde_json::json!({"a": "123"}),
            serde_json::json!({"a": "1234"}),
        ] {
            let read = jwt_payload(&token(claims.clone())).expect("a payload");
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&read).unwrap(),
                claims
            );
        }

        assert!(jwt_payload("not-a-token").is_err());
        assert!(jwt_payload("one.!!!not-base64!!!.three").is_err());
    }
}
