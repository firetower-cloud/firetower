//! Who is allowed in.
//!
//! Until accounts existed, the only thing protecting every credential Firetower
//! holds was that it listened on loopback. That is a defence on a laptop and
//! none at all on a server.
//!
//! Two ways to satisfy this, and a deployment picks one:
//!
//! 1. **Signing in.** A username and password produce a session, and the
//!    session's token is what every later request carries. This is the normal
//!    path and the one the interface uses.
//! 2. **A header a proxy sets.** `FIRETOWER_TRUSTED_PROXY_HEADER=X-Forwarded-Email`
//!    hands identity to whatever is already in front — Cloudflare Access,
//!    Authelia, oauth2-proxy, Caddy's `forward_auth`. Firetower does not learn
//!    to speak OIDC; it learns to believe something that already does. The
//!    header still has to name somebody who exists here.
//!
//! Both produce a [`Principal`] carrying the **user**, not a yes. A password
//! that only answered "somebody" would make every later question about who did
//! what unanswerable.
//!
//! **The trap this file exists to avoid.** A trusted header is only worth the
//! network in front of it. If a request can reach Firetower without passing the
//! proxy, anyone can set that header and be anyone — so it is believed only
//! from an address in `FIRETOWER_TRUSTED_PROXY`, and configuring the header
//! without that list stops start-up rather than quietly trusting the internet.
//!
//! **And the trap inside that one.** The address check passing does not mean
//! the *value* came from the proxy. A proxy that appends this header instead
//! of replacing it leaves a client-supplied copy in front of its own, and
//! reading "the header" then reads the client's — from an address that is
//! genuinely trusted, so every other defence here is satisfied. That made
//! identity depend on one line of somebody else's configuration being right.
//! It no longer does: a header that arrives twice refuses the request. See
//! [`only_value`].

use crate::accounts::{Accounts, User};
use anyhow::{bail, Context, Result};
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{header, HeaderMap, HeaderName},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

/// Set to `none` to serve with no authentication at all. Only honoured on
/// loopback, or behind a proxy that authenticates instead.
pub const MODE_ENV: &str = "FIRETOWER_AUTH";

/// The header a trusted proxy sets to say who the request is from.
pub const HEADER_ENV: &str = "FIRETOWER_TRUSTED_PROXY_HEADER";

/// Which addresses that header is believed from. Addresses or CIDR blocks,
/// comma separated.
pub const UPSTREAM_ENV: &str = "FIRETOWER_TRUSTED_PROXY";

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
    /// Signed in with a password.
    Session,
    /// Named by a proxy we believe.
    Proxy,
    /// Authentication is off. Recorded rather than represented by an absent
    /// principal, so handlers never have to care which it was.
    Open,
}

/// What the deployment will accept.
#[derive(Clone)]
pub struct Policy {
    /// True when `FIRETOWER_AUTH=none`. Sessions are then not consulted.
    disabled: bool,
    header: Option<HeaderName>,
    upstreams: Arc<[Cidr]>,
}

impl Policy {
    /// Nothing is asked of anybody. Only reachable by asking for it.
    pub fn open() -> Self {
        Self {
            disabled: true,
            header: None,
            upstreams: Arc::from(Vec::new()),
        }
    }

    /// Whether anything at all stands in front of the API.
    ///
    /// The one question start-up asks before binding an address the rest of the
    /// world can reach.
    pub fn is_open(&self) -> bool {
        self.disabled && self.header.is_none()
    }

    /// How a client may sign in here, for `/bootstrap`.
    ///
    /// Said out loud so a native client can choose its path without guessing:
    /// a password form in the app when that is all there is, and a browser
    /// round trip when identity comes from something in front of us. The
    /// client asks before it asks *you* for anything.
    pub fn modes(&self) -> Vec<&'static str> {
        let mut modes = Vec::new();
        if !self.disabled {
            modes.push("password");
        }
        if self.header.is_some() {
            modes.push("proxy");
        }
        if modes.is_empty() {
            modes.push("open");
        }
        modes
    }

    /// In words, for the log line at start-up.
    pub fn describe(&self) -> String {
        match (self.disabled, &self.header) {
            (false, Some(h)) => format!("signing in, or {} from a trusted proxy", h.as_str()),
            (false, None) => "signing in".to_string(),
            (true, Some(h)) => format!("{} from a trusted proxy", h.as_str()),
            (true, None) => "nothing — anyone who can reach the port is in".to_string(),
        }
    }
}

/// Read the policy from the environment.
pub fn load() -> Result<Policy> {
    let header = match std::env::var(HEADER_ENV) {
        Ok(name) if !name.trim().is_empty() => Some(
            HeaderName::try_from(name.trim().to_ascii_lowercase())
                .with_context(|| format!("{HEADER_ENV} is not a valid header name"))?,
        ),
        _ => None,
    };

    let upstreams: Vec<Cidr> = match std::env::var(UPSTREAM_ENV) {
        Ok(list) if !list.trim().is_empty() => list
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(Cidr::parse)
            .collect::<Result<_>>()
            .with_context(|| format!("reading {UPSTREAM_ENV}"))?,
        _ => Vec::new(),
    };

    // Fail closed. A header configured with nothing to believe it from is a
    // deployment that thinks it is authenticated and is not — and it would work
    // perfectly in testing, because the tester also sets the header.
    if header.is_some() && upstreams.is_empty() {
        bail!(
            "{HEADER_ENV} is set but {UPSTREAM_ENV} is empty, so anything able to reach this \
             port could set that header and be anyone. Name the proxy: {UPSTREAM_ENV}=172.16.0.0/12 \
             for a container network, or the proxy's address."
        );
    }

    let disabled = matches!(
        std::env::var(MODE_ENV).map(|v| v.trim().to_ascii_lowercase()),
        Ok(ref v) if v == "none" || v == "off" || v == "disabled"
    );

    Ok(Policy {
        disabled,
        header,
        upstreams: Arc::from(upstreams),
    })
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
    // 500. Nobody asks for one only in tests — and there, an address that
    // matches no trusted block is the safe stand-in.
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
    // The proxy first: it knows a name, and a session only knows that whoever
    // holds the token signed in at some point.
    if let Some(name) = &gate.policy.header {
        if gate.policy.upstreams.iter().any(|c| c.contains(peer)) {
            // **Exactly one, or nobody.** See [`only_value`]: the IP check
            // above has already passed by here, so a second copy of this
            // header is the one case left where the request genuinely came
            // from the proxy and still must not be believed.
            let offered = match only_value(headers, name) {
                Ok(value) => value,
                Err(Duplicated) => {
                    // Loud, and at `warn`, because nothing else will ever say
                    // this. The deployment works — people sign in, the proxy
                    // is reachable, every other request is fine — and the
                    // only evidence that identity is forgeable is this line.
                    tracing::warn!(
                        header = %name,
                        %peer,
                        "refused: the trusted proxy header arrived more than once, so the \
                         proxy in front is appending it rather than replacing it. Until that \
                         is fixed a client can supply the first value and be anyone. Set the \
                         proxy to delete the header before setting it."
                    );
                    return Ok(None);
                }
            };
            if let Some(who) = offered.and_then(|v| v.to_str().ok()) {
                let who = who.trim();
                if !who.is_empty() {
                    // The header names somebody. They still have to be
                    // somebody here — otherwise a misconfigured proxy admits
                    // strangers as themselves.
                    return Ok(gate
                        .accounts
                        .user_by_name(who)
                        .await?
                        .map(|user| Principal {
                            subject: user.username.clone().into(),
                            via: Via::Proxy,
                            user: Some(user),
                        }));
                }
            }
        }
    }

    if gate.policy.disabled {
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

/// The header arrived more than once, so none of its values mean anything.
///
/// Its own type rather than an `Option` with a comment, because the two
/// failures it sits beside read identically at the call site and are not: a
/// header that is *absent* falls through to signing in, and a header that is
/// *doubled* refuses. Collapsing them was the original bug.
struct Duplicated;

/// The one value of `name`, or nothing, or a refusal to guess.
///
/// [`HeaderMap::get`] returns the **first** of however many copies there are,
/// and that is the whole vulnerability. A proxy is supposed to delete this
/// header and then set it; one configured to *append* instead leaves the
/// client's value in front of its own, and `get` picks the client's. The
/// trusted-upstream check does not help, because the request really did come
/// from the proxy — it arrived with a passenger.
///
/// So this refuses rather than disambiguating. Taking the last value would
/// work against an appending proxy and be exactly wrong against a prepending
/// one, and there is no way from here to tell which is in front. Two copies
/// means the deployment is not in the state this feature requires, and a
/// request authenticated under those conditions is a guess.
///
/// Counted, not compared. Two *identical* values are refused too: that is
/// still an appending proxy, still forgeable the moment the client sends
/// something different, and treating it as benign would hide the
/// misconfiguration until somebody exploited it.
fn only_value<'a>(
    headers: &'a HeaderMap,
    name: &HeaderName,
) -> std::result::Result<Option<&'a axum::http::HeaderValue>, Duplicated> {
    let mut values = headers.get_all(name).iter();
    let first = values.next();
    match values.next() {
        Some(_) => Err(Duplicated),
        None => Ok(first),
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

/// An address or a block of them.
///
/// Small enough to own rather than take a dependency for, and the only thing
/// asked of it is "is this address inside".
#[derive(Debug, Clone, Copy)]
pub struct Cidr {
    base: IpAddr,
    bits: u8,
}

impl Cidr {
    fn parse(text: &str) -> Result<Self> {
        let (address, bits) = match text.split_once('/') {
            Some((a, b)) => (
                a,
                Some(
                    b.parse::<u8>()
                        .with_context(|| format!("{text}: the part after / must be a number"))?,
                ),
            ),
            None => (text, None),
        };

        let base: IpAddr = address
            .parse()
            .with_context(|| format!("{text} is not an address"))?;

        let full = if base.is_ipv4() { 32 } else { 128 };
        let bits = bits.unwrap_or(full);
        if bits > full {
            bail!("{text}: /{bits} is wider than the address");
        }

        Ok(Self { base, bits })
    }

    fn contains(&self, address: IpAddr) -> bool {
        // A v4 address arriving on a dual-stack socket wears a v6 coat
        // (`::ffff:10.0.0.1`), and it has to be undressed or every v4 block
        // stops matching the moment the listener is `::`.
        let address = match address {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(address),
            other => other,
        };

        match (self.base, address) {
            (IpAddr::V4(base), IpAddr::V4(other)) => {
                prefix_matches(&base.octets(), &other.octets(), self.bits)
            }
            (IpAddr::V6(base), IpAddr::V6(other)) => {
                prefix_matches(&base.octets(), &other.octets(), self.bits)
            }
            _ => false,
        }
    }
}

fn prefix_matches(base: &[u8], other: &[u8], bits: u8) -> bool {
    let whole = (bits / 8) as usize;
    if base[..whole] != other[..whole] {
        return false;
    }
    let leftover = bits % 8;
    if leftover == 0 {
        return true;
    }
    let mask = 0xffu8 << (8 - leftover);
    base[whole] & mask == other[whole] & mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    async fn gate(policy: Policy) -> Gate {
        let db = Db::open_for_test().await.unwrap();
        Gate {
            policy,
            accounts: Accounts::new(db.pool().clone()),
        }
    }

    fn signing_in() -> Policy {
        Policy {
            disabled: false,
            header: None,
            upstreams: Arc::from(Vec::new()),
        }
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

    #[tokio::test]
    async fn a_proxy_header_is_believed_only_from_the_proxy_and_only_for_someone_real() {
        let policy = Policy {
            disabled: false,
            header: Some(HeaderName::from_static("x-forwarded-email")),
            upstreams: Arc::from(vec![Cidr::parse("172.16.0.0/12").unwrap()]),
        };
        let gate = gate(policy).await;
        gate.accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();

        let claim = headers(&[("x-forwarded-email", "kevin")]);
        let inside: IpAddr = "172.18.0.5".parse().unwrap();

        let who = admit(&gate, &claim, None, inside)
            .await
            .unwrap()
            .expect("the proxy is inside the trusted block");
        assert_eq!(who.via, Via::Proxy);
        assert_eq!(&*who.subject, "kevin");

        assert!(
            admit(&gate, &claim, None, SOMEWHERE)
                .await
                .unwrap()
                .is_none(),
            "the same header from anywhere else is a forgery"
        );

        assert!(
            admit(
                &gate,
                &headers(&[("x-forwarded-email", "somebody-else")]),
                None,
                inside
            )
            .await
            .unwrap()
            .is_none(),
            "a header naming nobody here must not admit a stranger"
        );
    }

    /// The appending-proxy case, which every other check in this file passes.
    ///
    /// The peer is inside the trusted block, the header names somebody who
    /// really exists, and the policy is exactly the one a working deployment
    /// has. The only thing wrong is that there are two of them — and before
    /// this, `headers.get` took the first and handed the request whoever the
    /// client said.
    #[tokio::test]
    async fn a_trusted_header_that_arrives_twice_is_refused() {
        let policy = Policy {
            disabled: false,
            header: Some(HeaderName::from_static("x-forwarded-email")),
            upstreams: Arc::from(vec![Cidr::parse("172.16.0.0/12").unwrap()]),
        };
        let gate = gate(policy).await;
        let admin = gate
            .accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        // A second real account, so that the two values below are *both*
        // names this Firetower would otherwise admit. With only one real
        // name, a "take the last value" implementation would pass by luck.
        gate.accounts
            .create_user(&admin.org_id, "mallory", "mallory@example.test", "member")
            .await
            .unwrap();
        let inside: IpAddr = "172.18.0.5".parse().unwrap();

        // What an appending proxy produces: the client's value, then the
        // proxy's. Both name somebody real, so nothing but the count can
        // tell these apart from the legitimate request below.
        let mut doubled = HeaderMap::new();
        doubled.append(
            HeaderName::from_static("x-forwarded-email"),
            "mallory".parse().unwrap(),
        );
        doubled.append(
            HeaderName::from_static("x-forwarded-email"),
            "kevin".parse().unwrap(),
        );

        assert!(
            admit(&gate, &doubled, None, inside)
                .await
                .unwrap()
                .is_none(),
            "a doubled header must refuse rather than believe either value"
        );

        // Not "it picked the wrong one" — it must pick neither. Spelled out
        // because an implementation that took the *last* value would pass the
        // assertion above only by accident of which name came second.
        let mut other_way_round = HeaderMap::new();
        other_way_round.append(
            HeaderName::from_static("x-forwarded-email"),
            "kevin".parse().unwrap(),
        );
        other_way_round.append(
            HeaderName::from_static("x-forwarded-email"),
            "mallory".parse().unwrap(),
        );
        assert!(
            admit(&gate, &other_way_round, None, inside)
                .await
                .unwrap()
                .is_none(),
            "neither order may admit anybody — refusing is not preferring the last value"
        );

        // Two copies of the *same* name is still an appending proxy, and
        // still forgeable the moment the client sends a different one.
        let mut twice_the_same = HeaderMap::new();
        twice_the_same.append(
            HeaderName::from_static("x-forwarded-email"),
            "kevin".parse().unwrap(),
        );
        twice_the_same.append(
            HeaderName::from_static("x-forwarded-email"),
            "kevin".parse().unwrap(),
        );
        assert!(
            admit(&gate, &twice_the_same, None, inside)
                .await
                .unwrap()
                .is_none(),
            "identical duplicates are the same misconfiguration and must not look benign"
        );

        // And the thing this must not have broken: one header, from the
        // proxy, naming somebody real, still gets in exactly as before.
        let who = admit(
            &gate,
            &headers(&[("x-forwarded-email", "kevin")]),
            None,
            inside,
        )
        .await
        .unwrap()
        .expect("one header from the proxy is the ordinary case");
        assert_eq!(who.via, Via::Proxy);
        assert_eq!(&*who.subject, "kevin");
    }

    #[tokio::test]
    async fn an_open_policy_admits_everyone_and_says_so() {
        let gate = gate(Policy::open()).await;
        assert!(gate.policy.is_open());
        let who = admit(&gate, &HeaderMap::new(), None, SOMEWHERE)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(who.via, Via::Open);
        assert!(who.user.is_none());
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

    #[test]
    fn blocks_contain_what_they_should() {
        let block = Cidr::parse("172.16.0.0/12").unwrap();
        assert!(block.contains("172.16.0.1".parse().unwrap()));
        assert!(block.contains("172.31.255.254".parse().unwrap()));
        assert!(!block.contains("172.32.0.1".parse().unwrap()));
        assert!(!block.contains("10.0.0.1".parse().unwrap()));

        let one = Cidr::parse("10.1.2.3").unwrap();
        assert!(one.contains("10.1.2.3".parse().unwrap()));
        assert!(!one.contains("10.1.2.4".parse().unwrap()));
    }

    /// The failure that would otherwise arrive as "it works on my machine and
    /// not in the container", because the container's listener is dual-stack.
    #[test]
    fn a_v4_address_inside_a_v6_coat_still_matches_a_v4_block() {
        let block = Cidr::parse("172.16.0.0/12").unwrap();
        assert!(block.contains("::ffff:172.18.0.5".parse().unwrap()));
    }

    #[test]
    fn nonsense_blocks_are_refused_rather_than_ignored() {
        assert!(Cidr::parse("172.16.0.0/33").is_err());
        assert!(Cidr::parse("not an address").is_err());
        assert!(Cidr::parse("172.16.0.0/wide").is_err());
    }
}
