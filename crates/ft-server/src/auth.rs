//! Who is allowed in.
//!
//! Until accounts existed, the only thing protecting every credential Firetower
//! holds was that it listened on loopback. That is a defence on a laptop and
//! none at all on a server.
//!
//! **Signing in is the way in.** A username and a password produce a session,
//! and the session's token is what every later request carries. What a
//! deployment asks for before it opens a session is [`policy`]'s — a password,
//! a password and then an emailed code, or Google — and the gate does not care
//! which: by the time a token exists, somebody has satisfied whatever this
//! organisation requires.
//!
//! It produces a [`Principal`] carrying the **user**, not a yes. A password
//! that only answered "somebody" would make every later question about who did
//! what unanswerable.
//!
//! ## There was a second way in, and it is gone
//!
//! `FIRETOWER_TRUSTED_PROXY_HEADER` named a header that something in front —
//! Cloudflare Access, Authelia, oauth2-proxy, Caddy's `forward_auth` — set to
//! say who a request was from, believed only from an address in
//! `FIRETOWER_TRUSTED_PROXY`. Firetower did not learn to speak OIDC; it
//! learned to believe something that already did.
//!
//! **It was never a feature in its own right.** It was the reason a password
//! was safe, and the reason was the network rather than the header. Firetower
//! speaks to Google itself now, so anybody who relied on it has a better path
//! than they had before — and deleting it closed two vulnerabilities a security
//! review reproduced against a live container:
//!
//! 1. **A switched-off user was still admitted through the header.** The proxy
//!    path looked people up with `accounts::user_by_name`, which has no
//!    `disabled` filter — unlike `session_user`, which has had one since
//!    offboarding was built. So offboarding was incomplete on exactly the
//!    deployments that had delegated identity to something else.
//! 2. **`FIRETOWER_AUTH=none` with a proxy configured admitted requests
//!    carrying no identity header at all.** The header branch fell through and
//!    the `disabled` branch below it admitted anyone, from anywhere, because
//!    the open mode's loopback restriction was a start-up check on the *bind
//!    address* and a proxy makes the bind address irrelevant.
//!
//! `FIRETOWER_AUTH=none` survives as a development affordance, and the second
//! of those is why it is now enforced per request as well as at start-up: see
//! [`admit`].

use crate::accounts::{Accounts, User};
use anyhow::Result;
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{header, HeaderMap},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

/// Set to `none` to serve with no authentication at all.
///
/// **Loopback only, and enforced in two places.** Start-up refuses to bind
/// anything else with it set, and [`admit`] refuses a request whose peer is
/// not loopback. One check would have been enough while a trusted proxy could
/// legitimately sit in front of an open deployment; that mode is gone, so
/// there is no longer any such thing as a non-loopback request this mode
/// should answer.
pub const MODE_ENV: &str = "FIRETOWER_AUTH";

/// Who made a request, once something has vouched for them.
///
/// Deliberately not a boolean. One administrator could get away with one, but
/// the moment a second person exists — or a proxy supplies a name — throwing it
/// away at the door means every later question about *who* has no answer to
/// reach for.
#[derive(Debug, Clone)]
pub struct Principal {
    /// A name for the log and, later, for an audit trail.
    pub subject: Arc<str>,
    pub via: Via,
    /// Absent only when authentication is off.
    pub user: Option<User>,
}

impl Principal {
    /// Whether this request may do anything beyond replacing its password.
    ///
    /// An administrator whose password came out of a file is signed in and
    /// almost entirely unable to act: the credential is in a file on disk, and
    /// treating that as a working login would make the file the real
    /// credential.
    /// Whose secrets and sessions this request acts on.
    ///
    /// `None` when authentication is switched off, which is a development
    /// mode and not an account: there is nobody to own anything, so callers
    /// that need an owner refuse rather than quietly using the install's own
    /// secrets. Anything shared by the whole install is asked for by name.
    pub fn owner(&self) -> Option<&str> {
        self.user.as_ref().map(|u| u.id.as_str())
    }

    pub fn must_change_password(&self) -> bool {
        self.user
            .as_ref()
            .map(|u| u.must_change_password)
            .unwrap_or(false)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// Signed in, by whichever way in this deployment permits.
    Session,
    /// Authentication is off. Recorded rather than represented by an absent
    /// principal, so handlers never have to care which it was.
    Open,
}

/// What the deployment will accept.
#[derive(Clone)]
pub struct Policy {
    /// True when `FIRETOWER_AUTH=none`. Sessions are then not consulted.
    disabled: bool,
}

impl Policy {
    /// Nothing is asked of anybody. Only reachable by asking for it.
    pub fn open() -> Self {
        Self { disabled: true }
    }

    /// Whether anything at all stands in front of the API.
    ///
    /// The one question start-up asks before binding an address the rest of the
    /// world can reach.
    pub fn is_open(&self) -> bool {
        self.disabled
    }

    /// How a client may sign in here, for `/bootstrap`.
    ///
    /// Said out loud so a native client can choose its path without guessing:
    /// a password form shown to a deployment that holds no passwords is a dead
    /// end. The client asks before it asks *you* for anything.
    pub fn modes(&self) -> Vec<&'static str> {
        if self.disabled {
            vec!["open"]
        } else {
            vec!["password"]
        }
    }

    /// In words, for the log line at start-up.
    pub fn describe(&self) -> String {
        if self.disabled {
            "nothing — anyone who can reach the port is in".to_string()
        } else {
            "signing in".to_string()
        }
    }
}

/// Read the policy from the environment.
pub fn load() -> Result<Policy> {
    let disabled = matches!(
        std::env::var(MODE_ENV).map(|v| v.trim().to_ascii_lowercase()),
        Ok(ref v) if v == "none" || v == "off" || v == "disabled"
    );

    Ok(Policy { disabled })
}

/// What the gate needs: the rules, and somewhere to look people up.
#[derive(Clone)]
pub struct Gate {
    pub policy: Policy,
    pub accounts: Accounts,
}

/// The gate itself.
pub async fn require(State(gate): State<Gate>, mut request: Request, next: Next) -> Response {
    // Read out of the extensions rather than extracted, so a request that
    // arrived without connection information is a stricter check instead of a
    // 500. The stand-in is unspecified rather than loopback, which is what
    // makes it stricter: `admit` only treats a peer as loopback when it can
    // see that it is, so a request with no address is never admitted by the
    // open mode.
    let address = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(a)| a.ip())
        .unwrap_or(IpAddr::from([0, 0, 0, 0]));

    // Three holes in the gate, all exact paths, all deliberate.
    //
    // `login` because signing in cannot require being signed in, and what is
    // behind it checks a password.
    //
    // `bootstrap` because a client has to be able to tell one Firetower from
    // another *before* it has a credential for either. A native client is given
    // an address and nothing else; without this it would have to send a
    // password to find out whose server it just typed the name of, which is
    // exactly backwards. What it discloses is a version, an organisation name,
    // and which of three ways to sign in — to somebody who can already reach a
    // port that is never on the public internet. That is a real disclosure and
    // it is the price of being able to check whose server this is first.
    // `connectors/callback` because the browser arriving on it is coming back
    // from somebody else's authorization server and carries no credential of
    // ours — it was opened outside the app, so there is no header and no
    // session to present. **It is not unauthenticated.** What authorizes it is
    // the `state` handle: 24 random bytes, minted when the flow started,
    // stored against the person who started it, and deleted on first use. A
    // caller without one gets a page saying so and nothing else happens; a
    // replayed one finds the row already gone. Narrower than a session, and
    // bound to one authorization rather than to everything that person can do.
    if matches!(
        request.uri().path(),
        "/api/v1/auth/login" | "/api/v1/bootstrap" | "/api/v1/connectors/callback"
    ) {
        return next.run(request).await;
    }

    let query = request.uri().query().map(str::to_owned);

    let principal = match admit(&gate, request.headers(), query.as_deref(), address).await {
        Ok(Some(principal)) => principal,
        Ok(None) => {
            tracing::debug!(%address, path = %request.uri().path(), "refused");
            return refusal(
                crate::api::ErrorCode::Unauthorized,
                "sign in to use this Firetower",
            );
        }
        Err(e) => {
            tracing::error!("could not check who this is: {e:#}");
            return refusal(
                crate::api::ErrorCode::Internal,
                "could not check the session",
            );
        }
    };

    // Signed in, and allowed to do exactly one thing.
    if principal.must_change_password() && !permitted_while_locked(&request) {
        return refusal(
            crate::api::ErrorCode::PasswordChangeRequired,
            // Not "came from a file". That is true of the first administrator's
            // and of nobody else's: the same refusal is raised for somebody
            // invited last week and for somebody whose password an
            // administrator reset this morning, and telling either of them to
            // go and find a file is advice about a machine they cannot reach.
            "this password has to be replaced before anything else",
        );
    }

    // Handlers read this to know who they are acting for. It is inserted even
    // where nothing reads it yet, because deciding who someone is and throwing
    // it away is what makes an audit trail impossible to add later.
    request.extensions_mut().insert(principal);
    next.run(request).await
}

/// What an account whose password has to be replaced may still reach.
///
/// Replacing the password, leaving, and the two reads the screen that does it
/// is built from. Anything else would be acting on a credential somebody else
/// chose: a file on the server for the first administrator, and an
/// administrator who read it out for everybody since.
///
/// `setup` is the second of the two reads because `Gate` asks it, beside
/// `auth/me`, what comes once the password is replaced: the setup wizard if
/// the server still has some, the application otherwise. It was also once the
/// only way a native client could learn `publicUrl` and send somebody off to
/// the administration site to do this; the clients have the form themselves
/// now, and the site is gone.
fn permitted_while_locked(request: &Request) -> bool {
    matches!(
        request.uri().path(),
        "/api/v1/auth/password" | "/api/v1/auth/logout" | "/api/v1/auth/me" | "/api/v1/setup"
    )
}

fn refusal(code: crate::api::ErrorCode, message: &str) -> Response {
    let error = crate::api::ApiError::new(code, message);
    (code.status(), Json(error)).into_response()
}

/// Decide who this is, if anyone.
async fn admit(
    gate: &Gate,
    headers: &HeaderMap,
    query: Option<&str>,
    peer: IpAddr,
) -> Result<Option<Principal>> {
    if gate.policy.disabled {
        // **Loopback, checked here and not only at start-up.** The bind check
        // in `run` answers "could anything but this machine reach the port",
        // and it was the only check while a trusted proxy could legitimately
        // forward to an open deployment — which is precisely the hole the
        // audit walked through: a proxy in front made the bind address
        // irrelevant and the mode admitted the internet. There is no longer
        // any such arrangement, so a request from anywhere else is refused
        // rather than explained.
        if !peer.is_loopback() && !is_mapped_loopback(peer) {
            tracing::warn!(
                %peer,
                "refusing a request from off this machine with {MODE_ENV} set. \
                 This mode is for a laptop; put a password in front of anything else."
            );
            return Ok(None);
        }
        return Ok(Some(Principal {
            subject: "anyone".into(),
            via: Via::Open,
            user: None,
        }));
    }

    let Some(token) = offered_token(headers, query) else {
        return Ok(None);
    };

    Ok(gate
        .accounts
        .session_user(&token)
        .await?
        .map(|user| Principal {
            subject: user.username.clone().into(),
            via: Via::Session,
            user: Some(user),
        }))
}

/// Whether a v4 loopback address arrived wearing a v6 coat.
///
/// A container's listener is dual-stack, so `127.0.0.1` reaches it as
/// `::ffff:127.0.0.1` — which `IpAddr::is_loopback` answers `false` for. The
/// trusted-proxy blocks used to carry this correction and it outlived them:
/// without it, `FIRETOWER_AUTH=none` would stop working on exactly the setup
/// it is most used on, in a way that looks like "it works on my machine".
fn is_mapped_loopback(address: IpAddr) -> bool {
    match address {
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .is_some_and(|v4| IpAddr::V4(v4).is_loopback()),
        IpAddr::V4(_) => false,
    }
}

/// The session token, from wherever it can be.
fn offered_token(headers: &HeaderMap, query: Option<&str>) -> Option<String> {
    if let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some((scheme, rest)) = value.split_once(' ') {
            if scheme.eq_ignore_ascii_case("bearer") && !rest.trim().is_empty() {
                return Some(rest.trim().to_string());
            }
        }
    }

    // Two browser APIs cannot set a header — `WebSocket` and `EventSource` —
    // and both are load-bearing here: the terminal and the live event stream.
    // For those the token has nowhere to go but the query string.
    //
    // Still refused everywhere else, which is what this restriction is for: a
    // query string is copied into access logs and browser history, and a
    // credential should not be in either.
    //
    // This was websocket-only at first, which silently broke every live update
    // in the interface — the stream was refused, EventSource retried forever,
    // and nothing moved until somebody reloaded the page.
    if cannot_set_a_header(headers) {
        return query?
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(k, _)| *k == "t")
            .map(|(_, v)| v.to_string())
            .filter(|v| !v.is_empty());
    }

    None
}

/// Whether this request comes from a browser API that has no way to send one.
fn cannot_set_a_header(headers: &HeaderMap) -> bool {
    let upgrading = headers
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));

    // `EventSource` asks for exactly this, and nothing else does by accident.
    let streaming = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/event-stream"));

    upgrading || streaming
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderName;
    use crate::db::Db;

    async fn gate(policy: Policy) -> Gate {
        let db = Db::open_for_test().await.unwrap();
        Gate {
            policy,
            accounts: Accounts::new(db.pool().clone()),
        }
    }

    fn signing_in() -> Policy {
        Policy { disabled: false }
    }

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (k, v) in pairs {
            map.insert(
                HeaderName::try_from(*k).unwrap(),
                v.parse().expect("a header value"),
            );
        }
        map
    }

    const SOMEWHERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(203, 0, 113, 7));
    const LOOPBACK: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    #[tokio::test]
    async fn a_session_token_gets_in_and_anything_else_does_not() {
        let gate = gate(signing_in()).await;
        let admin = gate
            .accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let token = gate.accounts.open_session(&admin.id).await.unwrap();

        let bearer = format!("Bearer {token}");
        let who = admit(
            &gate,
            &headers(&[("authorization", &bearer)]),
            None,
            SOMEWHERE,
        )
        .await
        .unwrap()
        .expect("signed in");
        assert_eq!(&*who.subject, "kevin");
        assert_eq!(who.via, Via::Session);
        assert_eq!(who.user.unwrap().id, admin.id);

        assert!(admit(
            &gate,
            &headers(&[("authorization", "Bearer not-a-real-token")]),
            None,
            SOMEWHERE
        )
        .await
        .unwrap()
        .is_none());
        assert!(admit(&gate, &HeaderMap::new(), None, SOMEWHERE)
            .await
            .unwrap()
            .is_none());
    }

    /// The terminal's only option, and deliberately its only option.
    #[tokio::test]
    async fn a_query_token_works_for_a_websocket_and_nowhere_else() {
        let gate = gate(signing_in()).await;
        let admin = gate
            .accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let token = gate.accounts.open_session(&admin.id).await.unwrap();
        let query = format!("cols=80&t={token}");

        assert!(
            admit(
                &gate,
                &headers(&[("upgrade", "websocket")]),
                Some(&query),
                SOMEWHERE
            )
            .await
            .unwrap()
            .is_some(),
            "a browser cannot put a header on a handshake"
        );

        assert!(
            admit(&gate, &HeaderMap::new(), Some(&query), SOMEWHERE)
                .await
                .unwrap()
                .is_none(),
            "an ordinary request must not carry its credential where logs keep it"
        );
    }

    /// The live event stream, which is the other thing in this interface that
    /// cannot send a header.
    ///
    /// This was websocket-only once, and the cost was that nothing in the
    /// interface ever updated by itself: the stream was refused, `EventSource`
    /// retried forever, and every screen showed whatever it had at page load.
    /// A reload hid it, because ordinary queries do send a header.
    #[tokio::test]
    async fn the_event_stream_may_carry_its_token_in_the_query_string() {
        let gate = gate(signing_in()).await;
        let admin = gate
            .accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let token = gate.accounts.open_session(&admin.id).await.unwrap();
        let query = format!("t={token}");

        assert!(
            admit(
                &gate,
                &headers(&[("accept", "text/event-stream")]),
                Some(&query),
                SOMEWHERE
            )
            .await
            .unwrap()
            .is_some(),
            "EventSource cannot set a header, so this is the only way in"
        );

        // And everything else still has to.
        assert!(
            admit(
                &gate,
                &headers(&[("accept", "application/json")]),
                Some(&query),
                SOMEWHERE
            )
            .await
            .unwrap()
            .is_none(),
            "an ordinary request must not carry its credential where logs keep it"
        );
    }

    /// `FIRETOWER_AUTH=none` is for the machine it runs on, and the gate says
    /// so rather than trusting the bind address to have said it.
    ///
    /// **The regression this replaces a start-up check with.** The audit
    /// reproduced an open deployment admitting the internet, because the only
    /// loopback restriction was on the *bind address* and a trusted proxy in
    /// front made that irrelevant. The proxy is gone; this is what makes the
    /// hole unreachable even if something like it comes back.
    #[tokio::test]
    async fn an_open_policy_admits_this_machine_and_nowhere_else() {
        let gate = gate(Policy::open()).await;
        assert!(gate.policy.is_open());

        let who = admit(&gate, &HeaderMap::new(), None, LOOPBACK)
            .await
            .unwrap()
            .expect("the machine it runs on");
        assert_eq!(who.via, Via::Open);
        assert!(who.user.is_none());

        assert!(
            admit(&gate, &HeaderMap::new(), None, SOMEWHERE)
                .await
                .unwrap()
                .is_none(),
            "an open Firetower must not answer anything but the machine it runs on"
        );

        // A container's listener is dual-stack, so this is what loopback
        // actually looks like there.
        assert!(
            admit(
                &gate,
                &HeaderMap::new(),
                None,
                "::ffff:127.0.0.1".parse().unwrap()
            )
            .await
            .unwrap()
            .is_some(),
            "a v4 loopback in a v6 coat is still this machine"
        );

        // And a request that arrived with no address at all is not admitted
        // by it, which is what makes the stand-in in `require` the strict one.
        assert!(
            admit(
                &gate,
                &HeaderMap::new(),
                None,
                IpAddr::from([0, 0, 0, 0])
            )
            .await
            .unwrap()
            .is_none(),
        );
    }

    /// D8, as a test rather than a grep: `proxy` is not a mode any more.
    #[test]
    fn nothing_is_told_about_a_proxy() {
        assert_eq!(signing_in().modes(), vec!["password"]);
        assert_eq!(Policy::open().modes(), vec!["open"]);
        for policy in [signing_in(), Policy::open()] {
            assert!(!policy.modes().contains(&"proxy"));
        }
    }

    #[tokio::test]
    async fn a_password_from_a_file_is_signed_in_and_stuck() {
        let gate = gate(signing_in()).await;
        let admin = gate
            .accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let token = gate.accounts.open_session(&admin.id).await.unwrap();

        let bearer = format!("Bearer {token}");
        let who = admit(
            &gate,
            &headers(&[("authorization", &bearer)]),
            None,
            SOMEWHERE,
        )
        .await
        .unwrap()
        .unwrap();

        assert!(who.must_change_password());
    }

}
