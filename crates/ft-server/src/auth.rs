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
//!    header still has to name somebody who exists here, is a member of this
//!    installation's organisation, and has not been switched off — the last
//!    of those was missing, and an account an administrator switched off went
//!    on signing in behind a proxy because the sessions `set_disabled` ends
//!    are not what this path holds.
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
//! **And the address being right is not enough.** A proxy that *appends* the
//! header instead of replacing it leaves the client's own value in front of
//! the proxy's, where reading "the header" finds it first — and every check
//! above still passes, because the request did come from the proxy. That used
//! to be a line in the deployment notes asking operators to get their Caddy
//! configuration right. It is now a refusal: the header arriving more than
//! once admits nobody, whatever else the request carries.
//!
//! **And `none` is not a way past it.** `FIRETOWER_AUTH=none` and a trusted
//! proxy header are two answers to the same question, and a deployment that
//! set both got the weaker one: every request the proxy had not identified
//! fell past the header and was admitted as a development principal with no
//! user. Nothing had to be forged for that, only omitted. The two settings now
//! stop start-up when they appear together, and a request that does not
//! satisfy a configured header is refused rather than made anonymous.
//!
//! ## What a password is the first step of
//!
//! Signing in is the first of those two and it is no longer always one step.
//! [`policy`] holds what a deployment asks for before it opens a session — a
//! password, a password and then a code emailed to the address on the account,
//! or Google — and the two halves of that question live in two places on
//! purpose:
//!
//! * **[`Policy`] is the environment's**, read once by [`load`] and fixed for
//!   the life of the process. The proxy header, the trusted blocks, whether
//!   authentication is off at all, and the operator's allowlist of ways. This
//!   is what the gate below enforces.
//! * **[`policy::SignIn`] is the administrator's**, read from `auth_policy`
//!   and replaced whole when it changes. Only the door consults it.
//!
//! **The gate asks nothing of the second**, and that is deliberate rather than
//! an oversight: by the time a token reaches [`admit`], somebody has already
//! satisfied whatever this deployment required, so there is nothing left to
//! consult. Changing the stored policy cannot change what an open session is
//! worth.
//!
//! **And a trusted proxy is not a way.** It opens no session and is never
//! asked for a password, so `FIRETOWER_AUTH_METHODS` narrows the password door
//! and says nothing about it. `/bootstrap` reports `proxy` beside the ways for
//! that reason, exactly as it always has.

pub mod budget;
pub mod challenge;
pub mod copy;
pub mod first_signins;
pub mod policy;
pub mod signups;

pub use policy::{SignIn, Step, Way};

use crate::accounts::{Accounts, User};
use anyhow::{bail, Context, Result};
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{header, HeaderMap, HeaderName, Method},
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
///
/// **Two headers are believed from this one list**, and it is one list
/// because it answers one question: *did this request arrive through our own
/// proxy*. [`HEADER_ENV`] carries an identity to admit somebody by;
/// [`CLIENT_HEADER_ENV`] carries the address a rate limit is keyed on.
/// Naming the upstreams does not on its own turn either of them on.
pub const UPSTREAM_ENV: &str = "FIRETOWER_TRUSTED_PROXY";

/// The header a trusted proxy sets to say what address a request came from.
///
/// **Separate from [`HEADER_ENV`] on purpose.** That one hands
/// authentication to whatever is in front; this one hands over an address to
/// count against. A deployment behind a load balancer wants the second
/// without the first — it has its own accounts and does not want its
/// balancer naming people — and a deployment behind Authelia may want the
/// first without the second. One variable for both would make each the price
/// of the other.
///
/// Normally `X-Forwarded-For`. See [`Policy::client_address`] for how it is
/// read, which is the part that has to be right.
pub const CLIENT_HEADER_ENV: &str = "FIRETOWER_CLIENT_ADDRESS_HEADER";

/// How many trailing entries in [`CLIENT_HEADER_ENV`] our own infrastructure
/// appended.
///
/// **One per proxy between the internet and this process**, and it is
/// configuration rather than a guess because it is the one number that
/// differs between topologies. A Google external HTTPS load balancer appends
/// `<client>, <load-balancer>` — one entry after the client, so `1`, which is
/// the default. Two proxies in series is `2`.
///
/// Getting it *too high* reads an address further left than the client and
/// collapses callers together; getting it too low reads our own proxy and
/// collapses them all onto that. Both are strict. There is no value that
/// reads something the caller chose — see [`Policy::client_address`].
pub const CLIENT_HOPS_ENV: &str = "FIRETOWER_CLIENT_ADDRESS_HOPS";

/// How many of our own proxies are assumed when [`CLIENT_HOPS_ENV`] is unset.
const DEFAULT_HOPS: usize = 1;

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
    /// Which organisation this request is acting in.
    ///
    /// **Resolved from the session, and checked against membership on every
    /// request.** `user_sessions.current_org_id` says which organisation this
    /// browser is looking at; `org::of_membership` turns it into an
    /// [`Org`](crate::org::Org) only if `memberships` still pairs it with
    /// this person. A membership revoked while somebody is signed in
    /// therefore stops working on their next request rather than at their
    /// next sign-in, which is the whole reason the check is here and not on
    /// the row that opened the session.
    ///
    /// Everything downstream reads it from here rather than going and asking
    /// the installation, which is what made M3 one file's change rather than
    /// the ~580 places that filter by it. `api::access::acting_in` is how a
    /// handler picks it up.
    ///
    /// `None` in four cases, and a handler refuses in all four:
    ///
    /// * first boot, between the migrations running and the first
    ///   administrator being created, where there is genuinely no
    ///   organisation to act in;
    /// * a session whose `current_org_id` names an organisation this person
    ///   is no longer a member of;
    /// * a session whose `current_org_id` is null, which is the same state
    ///   reached another way —
    ///   `20261210120030_sessions_remember_where_they_were.sql` argues that
    ///   at length, and filled in every session that predates it so no
    ///   upgrade lands anybody here;
    /// * a request identified by a trusted proxy naming somebody who is not
    ///   a member of this installation's organisation.
    pub org: Option<crate::org::Org>,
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

/// What the deployment's **environment** will accept.
///
/// Everything in here is read once by [`load`] and cannot change while the
/// process runs. The administrator's half — which ways in this organisation
/// permits, whether an address has to be proven — is [`policy::SignIn`], which
/// is read from the database and replaced whole.
#[derive(Clone)]
pub struct Policy {
    /// True when `FIRETOWER_AUTH=none`. Sessions are then not consulted.
    disabled: bool,
    header: Option<HeaderName>,
    /// The header the caller's address is read from, where one is configured.
    client_header: Option<HeaderName>,
    /// How many trailing entries of it are ours. See [`CLIENT_HOPS_ENV`].
    client_hops: usize,
    upstreams: Arc<[Cidr]>,
    /// Which ways in the operator permits, where they named any.
    ///
    /// `None` is "they named none", which is *every* way rather than no way.
    /// Never `Some(empty)` — [`from_env`] refuses a variable set to nothing
    /// usable rather than reading it as a locked door.
    ///
    /// **The ceiling, never the floor that gets stored.** `policy::effective`
    /// intersects this with the `auth_policy` row on every evaluation and
    /// never writes it back, so removing the variable removes it from
    /// behaviour with the same row in place.
    ///
    /// Here rather than on [`policy::SignIn`] because it is read from the
    /// environment, beside two settings it interacts with, in the one function
    /// that can refuse to start.
    allowed: Option<Arc<[Way]>>,
}

impl Policy {
    /// Signing in with a password, and nothing else believed.
    ///
    /// The shipped default, named so that a test outside this module can ask
    /// for it. `Policy`'s fields are private on purpose — a policy assembled
    /// field by field is one that can skip `from_env`'s refusals.
    #[cfg(test)]
    pub(crate) fn signing_in() -> Self {
        Self {
            disabled: false,
            header: None,
            client_header: None,
            client_hops: DEFAULT_HOPS,
            upstreams: Arc::from(Vec::new()),
            allowed: None,
        }
    }

    /// Signing in, with the operator having named which ways are permitted.
    ///
    /// For tests outside this module, which cannot reach the fields.
    #[cfg(test)]
    pub(crate) fn permitting(ways: &[Way]) -> Self {
        Self {
            allowed: Some(Arc::from(policy::canonical(ways.iter().copied()))),
            ..Self::signing_in()
        }
    }

    /// Signing in, with something in front that also names people.
    ///
    /// For tests outside this module, which cannot reach the fields. The
    /// address block matters: `admit` believes the header only from inside
    /// it, so a test that wanted it ignored would pass a peer outside.
    #[cfg(test)]
    pub(crate) fn behind_a_proxy() -> Self {
        Self {
            header: Some(HeaderName::from_static("x-forwarded-email")),
            upstreams: Arc::from(vec![Cidr::parse("10.0.0.0/8").expect("a block")]),
            ..Self::signing_in()
        }
    }

    /// Signing in, with something in front that says where requests came
    /// from.
    ///
    /// The shape production runs: a load balancer inside the trusted block,
    /// `X-Forwarded-For`, and one hop. For tests outside this module, which
    /// cannot reach the fields.
    #[cfg(test)]
    pub(crate) fn behind_an_address_proxy(upstreams: &[&str], hops: usize) -> Self {
        Self {
            client_header: Some(HeaderName::from_static("x-forwarded-for")),
            client_hops: hops,
            upstreams: Arc::from(
                upstreams
                    .iter()
                    .map(|c| Cidr::parse(c).expect("a block"))
                    .collect::<Vec<_>>(),
            ),
            ..Self::signing_in()
        }
    }

    /// Nothing is asked of anybody. Only reachable by asking for it.
    pub fn open() -> Self {
        Self {
            disabled: true,
            header: None,
            client_header: None,
            client_hops: DEFAULT_HOPS,
            upstreams: Arc::from(Vec::new()),
            allowed: None,
        }
    }

    /// The address a request came from, as a rate limit should key it.
    ///
    /// ## Indexed from the right, which is the whole safety argument
    ///
    /// `X-Forwarded-For` is a list that **anything upstream may append to,
    /// including the caller.** A client that sends
    /// `X-Forwarded-For: 203.0.113.9` and then goes through our proxy
    /// produces `203.0.113.9, <client>, <balancer>`: their value is at the
    /// front, ours at the back.
    ///
    /// So the client is found by counting **backwards** — past the
    /// [`CLIENT_HOPS_ENV`] entries our own infrastructure appended — and
    /// never by taking the first. Taking the first is the defect this is
    /// written to avoid, and it is worse than having no limiter at all: the
    /// caller picks the key, so every request is a fresh allowance, while the
    /// code, the configuration and the logs all say a limit is in place.
    ///
    /// **Anything the caller prepends only pushes the real value further
    /// left**, so the index from the right does not move. That is a property
    /// of the arithmetic rather than a check that has to be kept correct, and
    /// it is why there is no validation here rejecting "suspicious" values —
    /// there is nothing to reject.
    ///
    /// **Every header line is joined, in order**, because RFC 7230 makes
    /// repeated field lines equivalent to one comma-joined value. Reading
    /// only the first line would let a caller split the list and move the
    /// index. Joining keeps our own appended entries last, where they are.
    ///
    /// ## Everything that can go wrong falls back to the peer
    ///
    /// No header configured, a request from outside [`UPSTREAM_ENV`], no
    /// header on the request, too few entries to count back through, or an
    /// entry that is not an address: all answer the peer of the TCP
    /// connection. That is **strict** — callers behind one proxy share one
    /// allowance — and the one direction this is allowed to be wrong in.
    /// There is no path here that answers something a caller supplied
    /// unchecked.
    ///
    /// **The peer is what the trusted-block test uses**, never the resolved
    /// value. Otherwise a caller could forge the address header to get inside
    /// the block and then forge it again to be believed — the second lock
    /// opened with the key from the first.
    pub(crate) fn client_address(&self, peer: IpAddr, headers: &HeaderMap) -> IpAddr {
        let Some(name) = &self.client_header else {
            return peer;
        };
        if !self.upstreams.iter().any(|c| c.contains(peer)) {
            return peer;
        }

        let forwarded: Vec<&str> = headers
            .get_all(name)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();

        // Count back past our own, and keep the peer if there is nothing
        // left to count back to.
        let Some(index) = forwarded.len().checked_sub(self.client_hops + 1) else {
            unusable(name, forwarded.len(), self.client_hops);
            return peer;
        };
        match parse_address(forwarded[index]) {
            Some(client) => client,
            None => {
                unusable(name, forwarded.len(), self.client_hops);
                peer
            }
        }
    }

    /// Whether anything at all stands in front of the API.
    ///
    /// The one question start-up asks before binding an address the rest of the
    /// world can reach.
    pub fn is_open(&self) -> bool {
        self.disabled && self.header.is_none()
    }

    /// Whether `FIRETOWER_AUTH=none` is set.
    ///
    /// Narrower than [`Policy::is_open`], which also asks whether a proxy is
    /// naming people. This one answers "is there a sequence to describe at
    /// all", which is what `policy::standing` wants.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Whether something in front of this Firetower names who a request is
    /// from.
    pub fn names_a_proxy(&self) -> bool {
        self.header.is_some()
    }

    /// Which ways the operator permits, where they named any.
    ///
    /// The interface reads this to know whether to say so: a pane that drew
    /// *not on its own* with no allowlist set would be explaining a constraint
    /// nobody had imposed.
    pub fn allowed(&self) -> Option<&[Way]> {
        self.allowed.as_deref()
    }

    /// How identity arrives other than by signing in, in words, or `None`.
    ///
    /// The ways half of the start-up log line is `policy::SignIn::describe`'s,
    /// because only that half can read the database. This is the rest.
    pub fn describe_identity(&self) -> Option<String> {
        self.header
            .as_ref()
            .map(|h| format!("{} from a trusted proxy", h.as_str()))
    }
}

/// Read the policy from the environment.
pub fn load() -> Result<Policy> {
    from_env(Env {
        mode: std::env::var(MODE_ENV).ok(),
        header: std::env::var(HEADER_ENV).ok(),
        upstreams: std::env::var(UPSTREAM_ENV).ok(),
        methods: std::env::var(policy::METHODS_ENV).ok(),
        client_header: std::env::var(CLIENT_HEADER_ENV).ok(),
        client_hops: std::env::var(CLIENT_HOPS_ENV).ok(),
    })
}

/// The policy, apart from where the environment is read.
///
/// Split out so the two refusals below can be tested without `set_var`, which
/// is process-global and would race every other test running beside it.
/// Everything [`load`] reads, named.
///
/// **Named rather than six positional `Option<String>`s**, which is what
/// this was when there were four and is the shape a seventh would have made
/// dangerous. Two of these are header names and two are address lists; a
/// transposition between [`Env::header`] and [`Env::client_header`] compiles,
/// passes a type check, and silently swaps *who a proxy may say you are*
/// with *where it may say you came from*. Names at the call site are what
/// stops that being a thing a reviewer has to count.
#[derive(Default)]
struct Env {
    mode: Option<String>,
    /// [`HEADER_ENV`] — an identity.
    header: Option<String>,
    upstreams: Option<String>,
    methods: Option<String>,
    /// [`CLIENT_HEADER_ENV`] — an address.
    client_header: Option<String>,
    client_hops: Option<String>,
}

fn from_env(
    Env {
        mode,
        header,
        upstreams,
        methods,
        client_header,
        client_hops,
    }: Env,
) -> Result<Policy> {
    let header = match header {
        Some(name) if !name.trim().is_empty() => Some(
            HeaderName::try_from(name.trim().to_ascii_lowercase())
                .with_context(|| format!("{HEADER_ENV} is not a valid header name"))?,
        ),
        _ => None,
    };

    let upstreams: Vec<Cidr> = match upstreams {
        Some(list) if !list.trim().is_empty() => list
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(Cidr::parse)
            .collect::<Result<_>>()
            .with_context(|| format!("reading {UPSTREAM_ENV}"))?,
        _ => Vec::new(),
    };

    let client_header = match client_header {
        Some(name) if !name.trim().is_empty() => Some(
            HeaderName::try_from(name.trim().to_ascii_lowercase())
                .with_context(|| format!("{CLIENT_HEADER_ENV} is not a valid header name"))?,
        ),
        _ => None,
    };

    let client_hops = match client_hops {
        Some(value) if !value.trim().is_empty() => value
            .trim()
            .parse::<usize>()
            .with_context(|| format!("{CLIENT_HOPS_ENV} is not a whole number"))?,
        _ => DEFAULT_HOPS,
    };

    let disabled = matches!(
        mode.map(|v| v.trim().to_ascii_lowercase()),
        Some(ref v) if v == "none" || v == "off" || v == "disabled"
    );

    // Two answers to the same question, and the weaker one used to win.
    //
    // Before this check, a deployment that set both served every request the
    // proxy had not identified as an anonymous development principal: no
    // header, an empty header, or an address outside the trusted block all
    // fell through the proxy branch in `admit` and landed in the open one.
    // The operator had asked for proxy authentication and got none.
    //
    // Refused here rather than only at the gate because this is a sentence
    // about the deployment, not about a request. Left to request time it is
    // invisible: the deployment comes up, the log says the header is believed
    // from a trusted proxy, every request the operator tries carries the
    // header, and the hole is only in the requests that do not. Start-up is
    // where a contradiction gets read.
    //
    // Checked before the upstream list below, so an operator who set all
    // three is told which setting to delete before being told to fix one of
    // them.
    if disabled && header.is_some() {
        bail!(
            "{MODE_ENV} turns authentication off and {HEADER_ENV} names a header, so a request \
             the proxy has not identified would be admitted with no account at all. Pick one: \
             unset {MODE_ENV} to authenticate by that header, or unset {HEADER_ENV} to serve \
             with no authentication."
        );
    }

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

    // Fail closed, for the reason above one variable along. A deployment that
    // named the address header and no upstreams would believe
    // `X-Forwarded-For` from anybody who can reach the port — and every rate
    // limit keyed on it would then be keyed on a value the caller types,
    // which is not a limit. It would also pass every test an operator could
    // think to run, because the tester sets the header too.
    if client_header.is_some() && upstreams.is_empty() {
        bail!(
            "{CLIENT_HEADER_ENV} is set but {UPSTREAM_ENV} is empty, so anything able to reach \
             this port could name its own address and be a fresh caller every request. Name the \
             proxy: {UPSTREAM_ENV}=130.211.0.0/22,35.191.0.0/16 for a Google load balancer, or \
             the proxy's address."
        );
    }

    // **Zero is the one value that is not strict**, so it is refused rather
    // than allowed through as a tuning choice. Every other count reads an
    // entry some proxy of ours appended, or falls back to the peer; zero
    // reads the *last* entry, which is the last thing appended before the
    // request arrived — and if nothing of ours appends, that is the caller's
    // own. It is the taking-the-first-element defect wearing the other end
    // of the list.
    if client_header.is_some() && client_hops == 0 {
        bail!(
            "{CLIENT_HOPS_ENV}=0 means nothing of ours appends to {CLIENT_HEADER_ENV}, so the \
             entry it reads is one the caller sent and every request would be a fresh allowance. \
             Set it to the number of proxies in front of this process: 1 for a single load \
             balancer."
        );
    }

    // Read after the refusals above, so an operator who set everything is
    // told which setting contradicts which before being told a way in is
    // misspelt. It can refuse on its own account: a variable that names no
    // way in at all is a deployment that thinks it has restricted sign-in and
    // has instead described a door nobody can open.
    let allowed = policy::allowed_from_env(methods)?;

    // **Not a contradiction, and worth saying so where somebody will look for
    // it.** `FIRETOWER_AUTH=none` with an allowlist is an operator who has
    // written down which ways they would permit and then turned the door off
    // — which is the ordinary shape of a development `.env` copied from a
    // deployment's. Unlike the proxy header above, nothing is weakened by it:
    // `policy::standing` answers nothing at all while `disabled` is set, so
    // the allowlist is inert rather than half-honoured, and `modes` says
    // `open`. Refusing would make a development environment fail to start
    // over a variable that changes nothing.
    if disabled && allowed.is_some() {
        tracing::info!(
            "{MODE_ENV} turns authentication off, so {} is not consulted.",
            policy::METHODS_ENV
        );
    }

    // **What the operator can see, and the only thing they can see.** Every
    // way this goes wrong at request time is silent — the request is answered
    // normally, keyed on the peer — so the configuration being echoed at
    // start-up is where somebody checks it against the topology they believe
    // they have. `unusable` is the other half, and fires once if a request
    // ever arrives that this cannot be applied to.
    match &client_header {
        Some(name) => tracing::info!(
            "callers are counted by {name}, read from a trusted proxy, {client_hops} hop(s) from \
             the end"
        ),
        None => tracing::info!(
            "callers are counted by the address they connected from. Behind a proxy that is the \
             proxy: set {CLIENT_HEADER_ENV} and {UPSTREAM_ENV} to count the caller instead"
        ),
    }

    Ok(Policy {
        disabled,
        header,
        client_header,
        client_hops,
        upstreams: Arc::from(upstreams),
        allowed,
    })
}

/// What the gate needs: the rules, and somewhere to look people up.
#[derive(Clone)]
pub struct Gate {
    pub policy: Policy,
    pub accounts: Accounts,
    /// Whether the organisation a request is acting in has been paid for.
    ///
    /// **Default is a deployment that sells nothing**, which is what every
    /// `Gate` assembled without one carries and what every self-hosted
    /// installation is. See [`crate::billing::paywall`], whose header is
    /// where the no-regression-for-self-hosters rule is written down.
    pub paywall: crate::billing::paywall::Paywall,
}

/// The address a request arrived from, for a handler that needs it.
///
/// **An extractor rather than a field on [`Principal`]**, because the
/// handlers with something to key on it are the ones that have no principal.
/// `POST /auth/signup` is reached by somebody who has no account anywhere —
/// requiring one would be requiring the thing it exists to create — so the
/// only thing about that caller which is not of their own choosing is where
/// the connection came from. `auth::signups` is what reads it and why.
///
/// **It is the same value [`require`] checks a trusted proxy's header
/// against**, through the same [`Caller::of`], so there is one rule about a
/// request that arrived without connection information rather than two that
/// drift. Nothing is inserted into the extensions: the value is already
/// there, under `ConnectInfo`, and a second copy would be a second thing to
/// keep true.
///
/// **Behind a proxy it is the caller and not the proxy, where a deployment
/// has said so.** This used to be the peer and nothing else, and on a
/// deployment behind a load balancer that made every rate limit keyed on it
/// a limit on the whole deployment — five signups per fifteen minutes for
/// everybody, rather than per caller. [`Policy::client_address`] is the fix
/// and carries the argument: a header named by [`CLIENT_HEADER_ENV`],
/// believed only from inside [`UPSTREAM_ENV`], indexed from the right.
///
/// **Unconfigured, it is exactly the peer it always was**, which is every
/// self-hosted installation and every test that does not ask otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caller(pub IpAddr);

impl Caller {
    /// What a request with no connection information counts as.
    ///
    /// Not an error and not a 500. `axum::serve` is started with
    /// `into_make_service_with_connect_info`, so anything that arrived over
    /// a socket has one; what has not is a handler called directly by a test
    /// and a tower stack assembled without it. For the proxy check it is an
    /// address that matches no trusted block, which is the safe stand-in.
    /// For a rate limit it is the strict reading rather than the lax one —
    /// every such caller shares one allowance instead of each being handed a
    /// fresh one.
    pub const UNKNOWN: IpAddr = IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED);

    /// One address, in one form.
    ///
    /// **`to_canonical`, and it is a rate limit's problem rather than a
    /// tidiness one.** `1.2.3.4` and `::ffff:1.2.3.4` are one caller and two
    /// `IpAddr` values, so a budget keyed on the raw value hands a caller who
    /// alternates the two forms twice the allowance. A proxy writing the
    /// mapped form for IPv4 clients is enough to do it by accident; a header
    /// the caller influences is enough to do it on purpose.
    fn new(address: IpAddr) -> Self {
        Self(address.to_canonical())
    }

    /// Who this request is from, as `policy` resolves it: the peer, or the
    /// caller in front of a proxy the deployment named.
    ///
    /// **The one place the peer and the header are combined**, and it is a
    /// function rather than two lines in two callers because this already
    /// went wrong once. [`require`] resolved it at the top of the gate;
    /// `reached::probe` runs on the fallback, where the gate does not, and
    /// read the peer on its own. On a deployment behind a load balancer
    /// that meant every matched route named the caller and every probe of
    /// a route that does not exist named the proxy — so on Firetower Cloud
    /// and on any `tls`-profile installation, **every scanner on the
    /// internet collapsed to one address** in exactly the records written
    /// to count them.
    ///
    /// Two callers, one rule. A third cannot read it differently.
    pub(crate) fn resolved(policy: &Policy, request: &Request) -> Self {
        Self::new(policy.client_address(Self::peer(request.extensions()), request.headers()))
    }

    /// The peer of the TCP connection, whatever any header says.
    ///
    /// **What the trusted-block test is made against**, and it has to stay
    /// that way: deciding whether to believe a proxy's headers using a value
    /// one of those headers supplied is the second lock opened with the key
    /// from the first.
    fn peer(extensions: &axum::http::Extensions) -> IpAddr {
        extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(a)| a.ip())
            .unwrap_or(Self::UNKNOWN)
    }

    /// Read it off a request's extensions.
    ///
    /// [`require`] resolves this once and puts it here, because resolving it
    /// needs the [`Policy`], which a handler's extractor has no way to reach.
    /// A request that did not come through the gate — a handler called
    /// directly by a test, a tower stack assembled without it — falls back to
    /// the peer, which is what this always was.
    pub(crate) fn of(extensions: &axum::http::Extensions) -> Self {
        extensions
            .get::<Caller>()
            .copied()
            .unwrap_or_else(|| Self::new(Self::peer(extensions)))
    }
}

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Caller {
    /// There is nothing to refuse. An address that could not be read is
    /// [`Caller::UNKNOWN`], which is a stricter answer than any rejection
    /// would be.
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _: &S,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self::of(&parts.extensions))
    }
}

/// The gate itself.
pub async fn require(State(gate): State<Gate>, mut request: Request, next: Next) -> Response {
    // Read out of the extensions rather than extracted, so a request that
    // arrived without connection information is a stricter check instead of a
    // 500. Nobody asks for one only in tests — and there, an address that
    // matches no trusted block is the safe stand-in.
    let address = Caller::peer(request.extensions());

    // **Resolved once, here, and before the holes below.** A handler's
    // extractor cannot reach the [`Policy`], and the unguarded paths return
    // straight out of this function — which is exactly where the two
    // unauthenticated budgets live, so resolving after them would leave the
    // endpoints that need this the only ones without it.
    //
    // `address` above stays the peer and is what `admit` tests against the
    // trusted block. See [`Caller::peer`].
    let client = Caller::resolved(&gate.policy, &request);
    request.extensions_mut().insert(client);

    // **Here, above every early return below.** `crate::reached::record` is
    // the layer outside this one and it writes a line for every request,
    // refused ones included; an address noted after the holes would leave
    // the unguarded paths — which is where sign-in attempts land — as the
    // only records with nobody and nowhere on them. Does nothing when that
    // layer is absent, which is a handler a test drove directly.
    crate::reached::Noted::came_from(&request, client.0);

    // The holes in the gate, all exact paths, all deliberate. **The count is
    // deliberately not written here**: it said "three" over a list of five
    // for two releases, because a figure in a comment is not held by
    // anything and the list below is. `DELIBERATELY_UNGUARDED`'s own
    // documentation makes the same decision for the same reason — read the
    // set off the `matches!`.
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
    //
    // `auth/challenge` and `auth/challenge/answer` are the two steps of
    // `password+code`, and they are holes for exactly `login`'s reason:
    // signing in cannot require being signed in. **Neither is weaker than
    // `login`.** The first checks the same password `login` does and hands
    // back a handle instead of a session; the second takes a handle nobody
    // was given unless they got that password right, and gives five guesses
    // at eight digits before the attempt is over. See `auth::challenge`.
    //
    // The three `auth/first-signin` paths are the whole of `code+password`,
    // and they are the one way in that asks for **no credential at the first
    // step** — so they are worth reading as a group rather than as three
    // more holes. What makes that safe is not here: it is
    // `users.has_had_a_password`, which a database trigger sets on any write
    // of a password and refuses back to false, so the only accounts these
    // can reach are ones that have never held a credential to be weaker
    // than. `auth::policy::Step::Code` argues it in full, and
    // `api::auth::first_signin` has the rest — every answer is the same
    // answer, the code is `challenge.rs`'s with `challenge.rs`'s limits, and
    // nothing opens a session until a password has been chosen.
    //
    // The two `auth/code` paths are the whole of `code`, and they are the
    // hole that needs reading hardest, because this one asks for no
    // credential at the first step **and** is open to an account that has
    // one. `first-signin` is safe because `users.has_had_a_password` shuts
    // it to every account that has ever held a credential; nothing like
    // that is true here, and nothing like it is claimed.
    //
    // What makes it safe is one layer up and is a deployment's own
    // decision: `Way::Code` is off unless an operator names it in
    // `FIRETOWER_AUTH_METHODS` or an administrator permits it, and
    // `policy::on_by_default` answers `false` for it precisely so that no
    // installation acquires this door by upgrading. On a deployment that
    // has not asked for it, both paths answer *this Firetower doesn't sign
    // in with a code* and reach nothing. `auth::policy::Way::Code` carries
    // the argument, and `auth::copy` the sentences.
    //
    // What one call can do where it *is* standing: send one code, out of
    // `challenge.rs` with `challenge.rs`'s limits — eight digits, five
    // guesses, five codes a window, ten minutes — and, on a deployment that
    // sells organisations, create the same no-password, no-membership
    // account `auth/signup` below creates. The second request opens a
    // session and nothing else.
    //
    // The three `auth/google` paths are holes for `connectors/callback`'s
    // reason rather than for `login`'s, and the middle one is the same
    // shape exactly: **it is not unauthenticated.** What authorizes
    // `callback` is the `state` handle — 24 random bytes, minted when the
    // flow started, held in this process and deleted on first use — and
    // what authorizes `claim` is a second handle of the same size that only
    // a completed callback mints. `start` is the one that genuinely takes
    // nothing, and all it does is mint a handle and answer a URL that is
    // Google's.
    //
    // `auth/signup` is the step in front of those three, and it is a hole for
    // their reason: it is reached by somebody who has no account anywhere, so
    // requiring one would be requiring the thing it exists to create.
    //
    // **What one call can write, exactly.** A `users` row with no password,
    // and the `principals` row `users_are_principals` requires beside it, in
    // the installation's own organisation. **No membership** — so
    // `principal.org` is `None` on every request that account ever makes and
    // `api::access::acting_in` refuses it, which is the whole of what the
    // account can do until the three steps above give it a password.
    // `Accounts::create_signup_user` is where that model is argued.
    //
    // **And it reaches no account that already exists.** The insert collides
    // on `users_by_email` and stops, so an address that is already
    // somebody's is untouched by construction rather than by a check.
    //
    // Everything it answers is the same answer, in body, status and elapsed
    // time alike, because an endpoint on the open internet that varied would
    // say which addresses have accounts here. `api::auth::signup` has the
    // rest, and a deployment that has not set `FIRETOWER_BILLING_URL` refuses
    // every call.
    //
    // `organizations` because creating one is the operator's act and there is
    // no account to make it as — it is the request that *produces* the first
    // one. **It is not unauthenticated**, and it is the same shape as
    // `connectors/callback`: what authorizes it is a credential this
    // deployment's operator put in the environment, compared in
    // `provisioning::Provisioning::permits`, and a deployment that set none
    // refuses every call. Only `POST` reaches a handler — there is no `GET`
    // on this path, so nothing here lists or reads anything.
    //
    // **`organizations/for-existing-account` is listed separately**, which is
    // the right way round: this matcher compares whole paths, so the entry
    // above does not cover anything under it. A second door needs a second
    // line, deliberately — a prefix match here would open every future
    // sub-path of `organizations` without anybody deciding to. It takes an
    // address that already has an account and makes that person the new
    // organisation's administrator; it carries no organisation identifier, so
    // it cannot reach an organisation that already exists, and it is behind
    // the same credential through `api::organizations::permitted`.
    if matches!(
        request.uri().path(),
        "/api/v1/auth/login"
            | "/api/v1/auth/challenge"
            | "/api/v1/auth/challenge/answer"
            | "/api/v1/auth/signup"
            | "/api/v1/auth/first-signin"
            | "/api/v1/auth/first-signin/answer"
            | "/api/v1/auth/first-signin/password"
            | "/api/v1/auth/code"
            | "/api/v1/auth/code/answer"
            | "/api/v1/auth/google/start"
            | "/api/v1/auth/google/callback"
            | "/api/v1/auth/google/claim"
            | "/api/v1/bootstrap"
            | "/api/v1/connectors/callback"
            | "/api/v1/organizations"
            | "/api/v1/organizations/for-existing-account"
    ) {
        return next.run(request).await;
    }

    // **The twelfth hole, and the only conditional one.**
    //
    // `api::selling::subscription_is_stale` is Firetower Cloud saying that
    // what this installation was last told about an organisation's
    // subscription is out of date. It carries no session — there is nobody
    // behind it — and it is authorized the way `organizations` above is, by
    // this deployment's provisioning credential through
    // `api::organizations::permitted`.
    //
    // **The condition is not what keeps it off a self-hoster**, and saying
    // so is worth more than the line it justifies. This middleware is a
    // `layer` on the API router, so it runs only for paths that router
    // *matched*; a self-hoster never merges `selling::router()`, so this path
    // is not matched there and nothing here is consulted about it either way.
    // A plain extra arm on the `matches!` above would have been equally
    // invisible to one. The first version of this comment claimed otherwise —
    // that an unconditional arm would turn a self-hoster's 401 into a 404 —
    // and `tests::the_invalidation_hole_is_only_on_a_deployment_that_sells`
    // was written to that claim and failed on it.
    //
    // What the condition buys is that the hole and the route are governed by
    // **one** `Option` rather than two lines that have to be kept in step.
    // `Paywall::sells_organisations` is `AppState::selling.is_some()`, which
    // is the very value `api::router_for` mounts on. The day somebody moves
    // this route into the unconditional `router()` — one registration, and
    // the kind of change that reads as tidying — the exemption does not
    // silently travel with it, because it is still asking whether this
    // deployment sells anything.
    if gate.paywall.sells_organisations()
        && request.uri().path() == crate::api::selling::STALE_CONFIRMATION_PATH
    {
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

    // **Before the two doors below, not after.** A request refused for an
    // unreplaced password or an unpaid organisation is still a request
    // somebody made, and a 402 that cannot say who was refused is most of
    // the way to no record at all.
    crate::reached::Noted::admitted(&request, &principal);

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

    // Signed in, in an organisation nobody has paid for, and allowed to do
    // about as much.
    //
    // **The second door of exactly the shape above**, and it is here rather
    // than at `api::access::acting_in` for two reasons that are both about
    // coverage. `acting_in` is synchronous, returns a borrowed `&Org`, and
    // cannot make the database read this needs; and it is not on every path
    // — `isolation::resolution::WITHOUT_AN_ORGANISATION` lists seven
    // handlers that are deliberately handed an unmoved state, and a gate
    // with seven documented holes in it is not a gate. This function is the
    // one thing every API request crosses, including the websocket upgrade
    // and the event stream, which carry their credential in a query string
    // and never reach a handler's extractors the same way.
    //
    // **After the password door and not before.** Somebody with a password
    // they must replace is the more urgent of the two states and its
    // allowlist is narrower; running this first would answer a payment
    // refusal to somebody who cannot make any request yet anyway.
    //
    // `principal.org` is `None` for somebody in no organisation at all,
    // which is a different door — `acting_in` refuses it, and the client
    // draws `NoOrganisation`. There is nothing for a paywall to decide about
    // an organisation that was never named.
    if let Some(org) = principal.org.clone() {
        if !permitted_while_unpaid(&request) {
            match gate.paywall.admits(&org).await {
                Ok(crate::billing::paywall::Admission::Allowed) => {}
                Ok(crate::billing::paywall::Admission::Unpaid) => {
                    tracing::debug!(
                        organization = %org,
                        path = %request.uri().path(),
                        "refused: this organisation has no subscription"
                    );
                    return refusal(
                        crate::api::ErrorCode::SubscriptionRequired,
                        crate::billing::paywall::copy::NOT_SUBSCRIBED,
                    );
                }
                // **Not a payment refusal.** This is this installation's own
                // database failing, and telling somebody their organisation
                // is not paid for because a disk filled up would send them
                // to a payment page to fix a server fault. A Firetower Cloud
                // outage does not reach here — that is an answer rather than
                // an error, and `Paywall` decides it.
                Err(e) => {
                    tracing::error!(
                        organization = %org,
                        "could not check whether this organisation is subscribed: {e:#}"
                    );
                    return refusal(
                        crate::api::ErrorCode::Internal,
                        "could not check the subscription",
                    );
                }
            }
        }
    }

    // Handlers read this to know who they are acting for. It is inserted even
    // where nothing reads it yet, because deciding who someone is and throwing
    // it away is what makes an audit trail impossible to add later.
    request.extensions_mut().insert(principal);
    next.run(request).await
}

/// What somebody in an organisation that has not been paid for may still
/// reach.
///
/// **The buy flow has to stay reachable from behind the paywall**, or the
/// paywall has locked somebody out of the only screen that takes their
/// money. That is the whole of this list, and it is deliberately short.
///
/// Four groups, each with a reason:
///
/// * **everything [`permitted_while_locked`] permits.** Both doors are
///   *signed in and allowed to do exactly one thing*, and the set of things
///   that must survive any such door is the same set: replace the password
///   somebody else chose, sign out, and find out where you are. `auth/me`
///   and `setup` are also what `Gate` on the client reads to decide which
///   screen to draw, so refusing them would leave it deciding with nothing.
///   Deriving this rather than restating it means the two cannot drift.
/// * **the selling routes.** Step 1 again (which heals an interrupted
///   registration), the payment page, recording what it bought — which is
///   the one call that lifts this gate — reading the subscription, and
///   deleting the organisation. The last is in because it is the only way
///   out of an organisation somebody decided not to buy: it takes no money,
///   leaks none, and is already behind `administered()`, and without it an
///   account is permanently holding an organisation it can neither use nor
///   remove.
/// * **switching organisation.** Somebody in two organisations, one paid
///   and one not, must be able to leave the one that is refusing them.
///   Without this, one unpaid organisation locks a person out of every
///   other organisation they belong to — a paywall that leaks sideways.
/// * **the machine catalogue.** Step 3 of the buy flow reads it to decide
///   whether the flow has three steps or four, and it runs *before* the
///   subscription exists. It is a price list rather than anybody's data.
///   Renting one is `POST /api/v1/machines` and is not here: that happens
///   after the subscription is recorded, when this gate is already open.
/// * **seeing and deleting a schedule.** An organisation whose subscription
///   lapsed keeps its schedules, and the clock now refuses to fire them
///   (`schedules::due`). Without this the customer could neither look at
///   what is there nor remove it: every schedule route was behind the gate,
///   so the standing automation was invisible and permanent. Reading and
///   deleting is the whole of what opens — see
///   [`a_schedule_route_while_unpaid`], which is where the methods are
///   decided.
///
/// **Whole paths and one shape**, which is [`require`]'s own discipline one
/// screen up: a prefix match over `/api/v1/organizations/` would open every
/// sub-path anybody adds there in future without a decision being made. The
/// organisation id is the only part taken as opaque, and what may follow it
/// is enumerated.
fn permitted_while_unpaid(request: &Request) -> bool {
    let path = request.uri().path();
    permitted_while_locked(request)
        || matches!(
            path,
            "/api/v1/auth/org/switch" | "/api/v1/machines/shapes" | "/api/v1/organizations/for-me"
        )
        || a_selling_route_for_one_organisation(path)
        || a_schedule_route_while_unpaid(request)
}

/// Looking at a schedule, and removing one.
///
/// **The decision this implements**, which is not mine and is written down
/// in the ticket rather than inferred here: *an unpaid organisation's
/// schedules must not fire, and that organisation must still be able to see
/// and delete them*. The first half is `schedules::due`. This is the second.
///
/// **The method decides as much as the path does**, which is new on this
/// list and is the whole reason this is a function rather than two more arms
/// on the `matches!` above. `/api/v1/schedules/{id}` is `GET`, `PATCH` and
/// `DELETE` at one path: reading it and removing it are what the decision
/// opens, and editing it is changing what the clock would do, which belongs
/// behind the gate with approving, pausing, resuming and Run now. A
/// path-only test would have opened the edit with the read.
///
/// **What is deliberately not here, each with its own reason:**
///
/// - `POST /api/v1/schedules` — writing a new one into an organisation that
///   cannot run it. The buy flow is the way out, not a fourth schedule;
/// - `PATCH`, `approve`, `pause`, `resume` — every one of them changes what
///   the clock would do, and the clock is shut. `pause` in particular reads
///   as the obvious kindness and is not one: an unpaid organisation's
///   schedules already do not fire, so pausing changes nothing a customer
///   can observe while adding a path that writes;
/// - `POST /api/v1/schedules/{id}/run` — Run now is a launch. It is the one
///   route here that would spend compute, and it is the one this gate most
///   obviously exists to stop;
/// - `/runs` — a schedule's history, and `/schedules/runs` across all of
///   them. *See and delete them* is about the schedules; their past work is
///   a second question, and opening a read because it would be convenient is
///   how a short list stops being one.
///
/// **Whole paths and one shape**, the discipline `a_selling_route_for_one_
/// organisation` keeps beside this: the schedule id is the only part taken
/// as opaque, and nothing may follow it.
///
/// **The one collision, said out loud**, because the entry beside this one
/// has the same property and says so: a future `GET /api/v1/schedules/<some
/// word>` that is a *collection* rather than a schedule would be opened by
/// this, since an id is opaque and a word is a valid id as far as a router
/// is concerned. Nothing today is in that position — `all_runs` is at
/// `/api/v1/schedule-runs`, a different prefix, and `cadence` is `POST` —
/// and `api::selling::tests::an_unpaid_organisation_can_see_and_delete_a\
/// _schedule_and_nothing_else` drives each of them by name through the real
/// router, so moving one onto this prefix is a failing test rather than a
/// quiet opening.
fn a_schedule_route_while_unpaid(request: &Request) -> bool {
    let path = request.uri().path();
    let method = request.method();

    // The list, which is what *seeing them* means. `POST` to the same path
    // creates one and is not opened.
    if path == "/api/v1/schedules" {
        return method == Method::GET;
    }

    let Some(rest) = path.strip_prefix("/api/v1/schedules/") else {
        return false;
    };
    let mut segments = rest.split('/');
    // The schedule id, whatever it is. Nothing is authorised here: the
    // handlers read and delete through `Db::schedule_of`, which answers
    // `None` for somebody else's, and that is unchanged by this. All this
    // decides is that the paywall is not the thing to refuse them with.
    if segments.next().is_none_or(str::is_empty) {
        return false;
    }
    if segments.next().is_some() {
        // `/approve`, `/pause`, `/resume`, `/run`, `/runs` — all gated.
        return false;
    }
    method == Method::GET || method == Method::DELETE
}

/// `/api/v1/organizations/{orgId}`, and the three things that may follow it.
///
/// The id is opaque — it is whatever the caller sent — and that is safe
/// because nothing here authorises anything. Every one of these routes
/// checks that the caller administers the organisation named, in
/// `api::selling::administered`, before anything leaves the process. This
/// only decides that the paywall is not the thing to refuse them with.
fn a_selling_route_for_one_organisation(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/api/v1/organizations/") else {
        return false;
    };
    let mut segments = rest.split('/');
    // The organisation id, whatever it is.
    if segments.next().is_none_or(str::is_empty) {
        return false;
    }
    match segments.next() {
        // `DELETE /api/v1/organizations/{orgId}`.
        //
        // This also matches `/for-existing-account`, which is not a selling
        // route — and does not matter, because that path returns out of
        // `require` above before anything here is asked. It is credentialed
        // by `provisioning::Provisioning::permits` rather than by a session
        // in any case, so there is no organisation for a paywall to have an
        // opinion about.
        None => true,
        Some("checkout-session") | Some("subscription") => segments.next().is_none(),
        _ => false,
    }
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
///
/// Crate-visible so that `isolation::resolution` can drive the real
/// resolution path rather than building a `Principal` by hand. A test that
/// assembles its own principal is a test about the struct, and the thing
/// under test here is the three statements below it.
pub(crate) async fn admit(
    gate: &Gate,
    headers: &HeaderMap,
    query: Option<&str>,
    peer: IpAddr,
) -> Result<Option<Principal>> {
    // **The installation's own organisation, which is not the request's.**
    //
    // Before M3 these were the same thing and this line answered both. They
    // are now two questions: this one is "which Firetower is this", the
    // bootstrap seed, and it is what the two branches below that have no
    // session fall back to. The session branch resolves its own, from the
    // row, per request.
    //
    // An error is not a refusal: it means this deployment has no
    // `installation` row yet, which is first boot, before the first
    // administrator exists. There is nobody to admit in that state anyway —
    // the lookups below find nothing — so the open-authentication branch is
    // still allowed to answer, and everything else falls through to `None`.
    let installation = gate.accounts.org().await.ok();

    // The proxy first: it knows a name, and a session only knows that whoever
    // holds the token signed in at some point.
    if let Some(name) = &gate.policy.header {
        if gate.policy.upstreams.iter().any(|c| c.contains(peer)) {
            // More than one of it, and nobody gets in.
            //
            // `get` below returns the *first* value of a repeated header. A
            // proxy that appends rather than replaces leaves a value the
            // client sent sitting in front of the one the proxy set — and the
            // address check above still passes, because the request really did
            // come through the proxy. That is identity spoofing with the whole
            // defence resting on somebody's proxy configuration.
            //
            // There is nothing safe to do with two values. Taking the last one
            // assumes the proxy appends; taking the first assumes it prepends;
            // comparing them admits whoever wins a tie. All three are guesses
            // about a deployment that has already proved it does not do what
            // this code believes it does. So the request is refused outright,
            // session token or not: the lie is about *this* deployment, not
            // about this request.
            //
            // Only inside the trusted block, where it means the proxy is
            // misconfigured. Outside it the header is ignored anyway, and
            // warning there would hand anyone who can reach the port a way to
            // fill the log.
            let offered = headers.get_all(name).iter().count();
            if offered > 1 {
                refuse_mixed_claims(peer, name, "repeated", offered);
                return Ok(None);
            }

            if let Some(who) = headers.get(name).and_then(|v| v.to_str().ok()) {
                let who = who.trim();

                // The same misconfiguration wearing one header instead of two.
                //
                // Counting header values is not counting claims. A repeated
                // field may legally be written as one value with the claims
                // comma separated, and a proxy that *combines* rather than
                // appends produces exactly that: `kevin, dana`, one value,
                // past the count above. It was tempting to call this already
                // safe on the grounds that no account is named that — but
                // `create_first_admin` checks only that a username is not
                // empty, so a bootstrapped account holding a comma can exist,
                // and then the combined string matches it.
                //
                // A comma has no business in a name a proxy vouched for. It
                // is refused before the lookup, not after, so this does not
                // depend on which accounts happen to exist.
                if who.contains(',') {
                    refuse_mixed_claims(peer, name, "combined", who.split(',').count());
                    return Ok(None);
                }

                if !who.is_empty() {
                    // The header names somebody. They still have to be
                    // somebody here — otherwise a misconfigured proxy admits
                    // strangers as themselves.
                    //
                    // "Here" means *in this organisation*. Without that, a
                    // header naming `admin` resolves to whichever `admin` the
                    // database returns first, which with two tenants is
                    // somebody signing in to an organisation they have no
                    // account in.
                    //
                    // **The installation's organisation, because a proxy
                    // request has no session to carry one.** There is no row
                    // holding "which organisation is this browser looking
                    // at" — `POST /auth/org/switch` says so in as many words
                    // and refuses — so there is nothing for a switch to have
                    // moved and the installation's own is the only answer
                    // there is. `user_by_name` checks it against
                    // `memberships`, which is where "somebody here" lives
                    // after M3; before it, the same question was
                    // `users.org_id` and the same rows answered it.
                    let Some(org) = &installation else {
                        return Ok(None);
                    };

                    // **And switched off is not somebody here either, which
                    // is the third sign-in path to say so.**
                    //
                    // `accounts::set_disabled` is an administrator locking
                    // somebody out of their own company, and it ends every
                    // session they hold in the same transaction as the
                    // column. Behind `forward_auth` that was not enough,
                    // because this path holds no session to end — the next
                    // request carrying the header resolved the row again and
                    // was admitted. An account switched off on a deployment
                    // behind a proxy went on signing in, for as long as the
                    // proxy went on vouching for the name.
                    //
                    // **Here rather than inside `user_by_name`**, which is a
                    // lookup and not an authorisation — the distinction
                    // [`Accounts::user_by_id`] already draws, and the
                    // argument is written out there. Its other caller is
                    // `ft set-password`, run from a shell on the control
                    // plane's own machine, and "there is no user called
                    // dana" to that operator about a row that exists would
                    // be a worse answer than the one they get now. So this
                    // goes where the decision is, beside the two checks that
                    // were already there: `accounts::password_opens` for both
                    // password paths, and `accounts::session_holder` for a
                    // token. All three refuse in the same place, in the same
                    // way, which is the only arrangement in which the paths
                    // cannot drift apart again.
                    //
                    // **`None`, and not a refusal of its own**, which is the
                    // whole of the shape. It is the same answer as a header
                    // naming nobody, so `require` gives the one 401 it gives
                    // everybody and nothing announces that the account exists
                    // and has been switched off. That is `api::auth::login`'s
                    // one message for "no such user" and "wrong password",
                    // applied to the path that has no password to be wrong.
                    return Ok(gate
                        .accounts
                        .user_by_name(org, who)
                        .await?
                        .filter(|user| !user.disabled)
                        .map(|user| Principal {
                            subject: user.username.clone().into(),
                            via: Via::Proxy,
                            user: Some(user),
                            org: Some(org.clone()),
                        }));
                }
            }
        }
    }

    // Authentication being off is not a way *past* the header above.
    //
    // A deployment that names a trusted proxy header has said that identity
    // comes from the proxy. A request that does not satisfy it has not been
    // identified, and the answer to that is no. There is no third state where
    // it becomes anonymous instead: every case the branch above declines to
    // name — no header, an empty one, an address outside the trusted block —
    // used to fall through to here and be admitted as a development
    // principal with no user at all.
    //
    // `from_env` refuses to start on that combination, so this is no longer
    // reachable from an environment. It stays because the rule belongs where
    // the decision is made rather than only where the process starts: a
    // `Policy` assembled any other way gets it too.
    //
    // Nothing is logged. What the claim said is attacker-controlled and has
    // no business in a log, and `require` already records the refusal against
    // the address and the path.
    if gate.policy.disabled {
        if gate.policy.header.is_some() {
            return Ok(None);
        }

        // The installation's own organisation, for the proxy branch's
        // reason: `FIRETOWER_AUTH=none` opens no session and names no
        // person, so there is neither a row to read an organisation off nor
        // a membership to check one against. A development mode acting as
        // the installation is the behaviour it has always had.
        return Ok(Some(Principal {
            subject: "anyone".into(),
            via: Via::Open,
            user: None,
            org: installation.clone(),
        }));
    }

    let Some(token) = offered_token(headers, query) else {
        return Ok(None);
    };

    // **This is M3.** The token answers identity only, and deliberately so:
    // it is globally unique, so there is no collision to filter away, and a
    // claim bound into it would be one its holder could edit.
    //
    // Which organisation the person is *looking at* is on the session row —
    // `user_sessions.current_org_id`, which M2 added and
    // `POST /auth/org/switch` moves. [`Accounts::session_holder`] reads it
    // beside the user, in the statement that was already sliding the expiry
    // forward, and hands it to `org::of_membership` — so the column is a
    // claim about the past until `memberships` has confirmed it, **on this
    // request**. Revoke somebody's membership while they are signed in and
    // their next request acts in no organisation; it does not wait for their
    // next sign-in.
    //
    // A session that resolves no organisation is still *admitted*, with
    // `org: None`. It has to be: `/auth/me` and `/auth/logout` are how
    // somebody in that state finds out and gets out of it, and refusing the
    // request outright would be a sign-out dressed as a 401. Everything else
    // refuses one layer in, at `api::access::acting_in`.
    Ok(gate
        .accounts
        .session_holder(&token)
        .await?
        .map(|(user, org)| Principal {
            subject: user.username.clone().into(),
            via: Via::Session,
            user: Some(user),
            org,
        }))
}

/// One warning for both shapes of a proxy that did not replace this header.
///
/// `repeated` is two copies of the field; `combined` is one copy carrying two
/// comma-separated claims. They are the same misconfiguration written two
/// ways, they have the same cause and the same fix, and an operator chasing
/// either wants the same line in the log.
///
/// `warn`, where every other refusal in this file is `debug`. The default
/// filter is `info` (`ft-cli/src/main.rs`), so a `debug` here would mean the
/// one piece of evidence that identity is forgeable never appears on a real
/// deployment.
///
/// The address is the point of the line: it names the proxy to go and fix.
/// The values are deliberately absent — they are attacker-controlled identity
/// claims, and writing them into the log is its own problem.
fn refuse_mixed_claims(peer: IpAddr, name: &HeaderName, shape: &'static str, claims: usize) {
    tracing::warn!(
        %peer,
        header = %name.as_str(),
        shape,
        claims,
        "refusing: the trusted proxy header carries more than one identity claim, so \
         which one this proxy set cannot be known. The proxy in front must delete this \
         header and then set it — never append to it, and never combine it with what \
         arrived."
    );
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

/// One entry of a forwarded-for list, as an address.
///
/// Bare addresses are what a load balancer writes. The bracketed and
/// port-suffixed forms are accepted because proxies do emit them and a
/// deployment that hits one would otherwise silently fall back to the peer
/// for every request. `unknown` and obfuscated identifiers parse as nothing,
/// which is the fallback, which is strict.
fn parse_address(entry: &str) -> Option<IpAddr> {
    let entry = entry.trim();
    // `[2001:db8::1]:443`, and `[2001:db8::1]`.
    if let Some(rest) = entry.strip_prefix('[') {
        let (inside, _) = rest.split_once(']')?;
        return inside.parse().ok();
    }
    if let Ok(address) = entry.parse::<IpAddr>() {
        return Some(address);
    }
    // `203.0.113.9:44000`. Only ever IPv4 — a bare IPv6 with a port is
    // ambiguous and is required to be bracketed.
    let (host, port) = entry.rsplit_once(':')?;
    port.parse::<u16>().ok()?;
    host.parse::<std::net::Ipv4Addr>().ok().map(IpAddr::V4)
}

/// Say once that the address header is configured and is not being used.
///
/// **Once, and at `warn`.** Every failure in [`Policy::client_address`] is
/// silent by design — the request is answered normally, keyed on the peer —
/// so an operator who configured the header wrongly sees a limiter that
/// behaves as though it were never configured, with nothing anywhere saying
/// so. A line per request would be a log flood with a stranger's hand on the
/// tap; a line per process is enough to find it, because the condition is
/// about the deployment rather than about one request.
fn unusable(name: &HeaderName, found: usize, hops: usize) {
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    tracing::warn!(
        "{CLIENT_HEADER_ENV} names {name}, and a request from a trusted proxy carried {found} \
         usable entries in it against {CLIENT_HOPS_ENV}={hops}, which needs at least {}. Callers \
         are being counted by the address they connected from, which behind a proxy is the proxy. \
         This is said once.",
        hops + 1,
    );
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
            paywall: Default::default(),
            policy,
            accounts: Accounts::new(db.pool().clone()),
        }
    }

    fn signing_in() -> Policy {
        Policy {
            disabled: false,
            header: None,
            client_header: None,
            client_hops: DEFAULT_HOPS,
            upstreams: Arc::from(Vec::new()),
            allowed: None,
        }
    }

    /// What `/bootstrap` would report for this gate.
    ///
    /// Through the real [`policy::SignIn`] over the gate's own database,
    /// rather than a value assembled here: the answer depends on the stored
    /// row as well as the environment, and a helper that skipped the row
    /// would be asserting about half the question.
    async fn modes_of(policy: Policy, db: &Db) -> Vec<&'static str> {
        let sign_in = policy::SignIn::opened(policy, db.pool().clone())
            .await
            .expect("the policy row the migration seeds");
        sign_in.modes(&policy::Reachable::default()).await
    }

    /// `append`, and deliberately not `insert`.
    ///
    /// `insert` replaces, which makes this helper structurally unable to build
    /// the one request the gate most needs to refuse: the same header twice.
    /// A regression test written against an `insert` helper constructs a
    /// single-header request, passes, and proves nothing — so the same name
    /// twice in `pairs` arrives as two values here, the way it would on the
    /// wire. Every other caller passes distinct names, where the two behave
    /// identically.
    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (k, v) in pairs {
            map.append(
                HeaderName::try_from(*k).unwrap(),
                v.parse().expect("a header value"),
            );
        }
        map
    }

    const SOMEWHERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(203, 0, 113, 7));

    /* ── The caller's address ───────────────────────────────────────── */

    /// What a handler behind the gate is handed as its caller.
    ///
    /// **Through the whole stack rather than through [`Caller::of`]**, which
    /// is the difference between testing the plumbing and testing one
    /// function: the request carries `ConnectInfo` the way `axum::serve`
    /// supplies it, goes through [`require`], and reaches a handler that
    /// extracts [`Caller`]. A middleware that dropped the extension, an
    /// extractor wired to the wrong thing and a gate that answered before
    /// the handler are all invisible to a direct call.
    async fn caller_seen_by_a_handler(connected: Option<SocketAddr>) -> String {
        caller_seen_by(signing_in(), connected, &[]).await
    }

    /// [`caller_seen_by_a_handler`], with a policy and headers of the
    /// caller's choosing.
    ///
    /// **Through the whole stack**, which is the only way this is worth
    /// testing: the gate reads the peer, resolves the address against the
    /// policy, inserts it, and a handler extracts [`Caller`]. A test that
    /// called `client_address` directly would be exercising the arithmetic
    /// and not the wiring, and the wiring is where the last one of these
    /// went wrong — `Caller::of` answered `UNKNOWN` for everybody and no
    /// case noticed, because every case built its `Caller` by hand.
    async fn caller_seen_by(
        policy: Policy,
        connected: Option<SocketAddr>,
        headers: &[(&str, &str)],
    ) -> String {
        use tower::ServiceExt as _;

        // A path the gate lets past, because that is where the one handler
        // keying on this lives: signing up cannot require being signed in.
        const SIGNUP: &str = "/api/v1/auth/signup";

        let app = axum::Router::new()
            .route(
                SIGNUP,
                axum::routing::post(|Caller(address): Caller| async move { address.to_string() }),
            )
            .layer(axum::middleware::from_fn_with_state(
                gate(policy).await,
                require,
            ));

        let mut building = axum::http::Request::builder().method("POST").uri(SIGNUP);
        for (name, value) in headers {
            building = building.header(*name, *value);
        }
        let mut request = building.body(axum::body::Body::empty()).unwrap();
        if let Some(peer) = connected {
            request.extensions_mut().insert(ConnectInfo(peer));
        }

        let response = app.oneshot(request).await.unwrap();
        assert_eq!(
            response.status(),
            axum::http::StatusCode::OK,
            "the gate did not let the request reach the handler"
        );
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        String::from_utf8(body.to_vec()).unwrap()
    }

    /// **The address a handler sees is the one the connection came from.**
    ///
    /// `auth::signups` keys an unauthenticated rate limit on this, and the
    /// whole point of that key is that the caller does not choose it. A
    /// `Caller` reading anything else is a limit on the wrong thing, and one
    /// reading nothing at all is a single allowance shared by the internet —
    /// which fails closed and would take signup down for everybody on the
    /// sixth request of the day.
    ///
    /// Two addresses rather than one, because an extractor returning a
    /// constant passes a test that only ever offers it one.
    #[tokio::test]
    async fn a_handler_is_handed_the_address_the_connection_came_from() {
        for peer in ["203.0.113.7:44000", "[2001:db8::5]:44000"] {
            let connected: SocketAddr = peer.parse().unwrap();
            assert_eq!(
                caller_seen_by_a_handler(Some(connected)).await,
                connected.ip().to_string(),
                "a handler behind the gate was handed something other than \
                 the address {peer} connected from"
            );
        }
    }

    /* ── The address behind a proxy ──────────────────────────────────── */
    //
    // `Caller` is what both unauthenticated budgets are keyed on, and behind
    // a load balancer the peer is the balancer. These are about reading the
    // caller out of a header **without handing the caller the key**, which is
    // the whole difficulty: the header is a list anything upstream may append
    // to, including whoever sent the request.

    /// The load balancer production runs behind, as a block.
    const BALANCER: &str = "203.0.113.0/24";
    /// A front end inside it, which is the peer every request arrives from.
    const FRONT_END: &str = "203.0.113.4:44000";

    fn behind_a_balancer(hops: usize) -> Policy {
        Policy::behind_an_address_proxy(&[BALANCER], hops)
    }

    /// **A value the caller prepends does not become the key.**
    ///
    /// The case this whole mechanism exists to pass, and the one an attacker
    /// actually sends. A client puts its own `X-Forwarded-For` on the
    /// request; the balancer appends the address it really came from and then
    /// its own; the list arrives as *forged, real, balancer*. Reading the
    /// first element — the obvious implementation, and the one most libraries
    /// shipped before they were attacked — hands the caller a fresh allowance
    /// per request while every log and every line of configuration says a
    /// limit is in place.
    ///
    /// **Two different forgeries, because one proves less than it looks.** A
    /// build that read the first element but happened to answer the same
    /// thing twice would pass a single-value check. These must both resolve
    /// to the one real caller, which is what makes the forged values worth
    /// nothing rather than merely unused.
    #[tokio::test]
    async fn a_forged_address_in_front_of_the_proxys_is_ignored() {
        let real = "198.51.100.77";
        let mut seen = Vec::new();
        for forged in ["203.0.113.9", "192.0.2.1, 192.0.2.2"] {
            let resolved = caller_seen_by(
                behind_a_balancer(1),
                Some(FRONT_END.parse().unwrap()),
                &[("x-forwarded-for", &format!("{forged}, {real}, 203.0.113.4"))],
            )
            .await;
            assert_eq!(
                resolved, real,
                "a caller who prepended {forged:?} was counted as somebody \
                 else, so every request they send is a fresh allowance"
            );
            seen.push(resolved);
        }
        assert_eq!(
            seen[0], seen[1],
            "two different forged prefixes gave two different keys, which is \
             the limiter being chosen by the caller"
        );
    }

    /// **Splitting the header across lines does not move the index.**
    ///
    /// RFC 7230 makes repeated field lines equivalent to one comma-joined
    /// value, and a caller can send as many as they like. A build reading
    /// only the first line sees a list the caller controls entirely; one
    /// joining them keeps our own appended entries where they are, at the
    /// end.
    #[tokio::test]
    async fn a_header_split_across_lines_is_still_one_list() {
        let resolved = caller_seen_by(
            behind_a_balancer(1),
            Some(FRONT_END.parse().unwrap()),
            &[
                ("x-forwarded-for", "192.0.2.1"),
                ("x-forwarded-for", "192.0.2.2, 198.51.100.77, 203.0.113.4"),
            ],
        )
        .await;
        assert_eq!(
            resolved, "198.51.100.77",
            "a caller who split the header was counted by a value they sent"
        );
    }

    /// **The header is believed from the trusted block and nowhere else**,
    /// and the block is tested against the peer.
    ///
    /// The second half is the one that would be invisible. If the trusted
    /// test were made against the *resolved* address, a caller outside the
    /// block could name an address inside it and be believed — the second
    /// lock opened with the key from the first. So this request claims to be
    /// a front end, from outside, and must be counted as where it actually
    /// came from.
    #[tokio::test]
    async fn the_header_is_ignored_from_outside_the_trusted_block() {
        let outsider = "192.0.2.50";

        // **The forged list opens with an address inside the block**, and
        // that detail is the test. A build that decided whether to trust the
        // header by looking at the header — rather than at the peer — reads
        // `203.0.113.4` here, finds it inside the block, believes itself, and
        // hands this caller whatever key they asked for. With an innocuous
        // value at the front the case passes against that build, which is
        // where this started: the first draft used one and a mutation showed
        // it could not fail.
        let resolved = caller_seen_by(
            behind_a_balancer(1),
            Some(format!("{outsider}:44000").parse().unwrap()),
            &[("x-forwarded-for", "203.0.113.4, 198.51.100.77, 203.0.113.4")],
        )
        .await;
        assert_eq!(
            resolved, outsider,
            "a caller who cannot reach us through the proxy was believed \
             anyway, so anyone able to reach the port picks their own key"
        );
    }

    /// **The two proxy questions are asked of two different things, and
    /// neither answers the other.**
    ///
    /// *Who are you* is `HEADER_ENV`, tested against the peer. *Where did you
    /// come from* is `CLIENT_HEADER_ENV`, also tested against the peer. The
    /// trap is a build that feeds the second into the first: it would decide
    /// whether to believe a proxy using a value that proxy's own headers
    /// supplied, which is the lock opened with the key from inside it.
    ///
    /// So: a real proxy, inside the block, whose address header names
    /// somewhere far outside it. The identity must still be believed — the
    /// peer is what that question is about — and the resolved address must
    /// still be the named one. Collapse the two and one of these two
    /// assertions gives way.
    #[tokio::test]
    async fn naming_an_untrusted_address_does_not_change_who_the_proxy_says_you_are() {
        let policy = Policy {
            header: Some(HeaderName::from_static("x-forwarded-email")),
            client_header: Some(HeaderName::from_static("x-forwarded-for")),
            client_hops: 1,
            upstreams: Arc::from(vec![Cidr::parse(BALANCER).expect("a block")]),
            ..signing_in()
        };
        let gate = gate(policy.clone()).await;
        gate.accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();

        let peer: IpAddr = "203.0.113.4".parse().unwrap();
        let claim = headers(&[
            ("x-forwarded-email", "kevin"),
            // Somewhere emphatically outside the trusted block.
            ("x-forwarded-for", "192.0.2.50, 203.0.113.4"),
        ]);

        let who = admit(&gate, &claim, None, peer)
            .await
            .expect("the read")
            .expect("the proxy is inside the trusted block, so it is believed");
        assert_eq!(
            who.via,
            Via::Proxy,
            "an address header naming somewhere untrusted stopped the proxy \
             being believed about identity, so the two questions have been \
             wired into each other"
        );

        assert_eq!(
            policy.client_address(peer, &claim).to_string(),
            "192.0.2.50",
            "the address the proxy named was discarded, so a caller behind \
             the balancer is still counted as the balancer"
        );
    }

    /// **An installation that configures nothing sees what it always saw.**
    ///
    /// Every self-hosted Firetower. The header is on the request and is not
    /// read, because nothing named it — the budget keyed on this must not
    /// change for somebody who never asked for any of it.
    #[tokio::test]
    async fn an_unconfigured_deployment_counts_the_address_it_always_did() {
        let resolved = caller_seen_by(
            signing_in(),
            Some(FRONT_END.parse().unwrap()),
            &[("x-forwarded-for", "198.51.100.77, 203.0.113.4")],
        )
        .await;
        assert_eq!(
            resolved, "203.0.113.4",
            "a deployment that named no header read one anyway"
        );
    }

    /// **Every way of being unusable falls back to the peer.**
    ///
    /// Strict, never lax. A list too short to count back through, an entry
    /// that is not an address, and no header at all are all answered by the
    /// address the connection came from — callers collapse onto the proxy,
    /// which is a limit that is too tight rather than one that is not there.
    #[tokio::test]
    async fn anything_unusable_counts_the_peer() {
        let peer = "203.0.113.4";
        for (what, headers) in [
            ("no header at all", vec![]),
            (
                "one entry, which is ours",
                vec![("x-forwarded-for", "203.0.113.4")],
            ),
            ("nothing usable", vec![("x-forwarded-for", " , ,")]),
            (
                "an entry that is not an address",
                vec![("x-forwarded-for", "unknown, 203.0.113.4")],
            ),
            (
                "an obfuscated identifier",
                vec![("x-forwarded-for", "_hidden, 203.0.113.4")],
            ),
            // **With something usable to the left of it, which is the case
            // that can fail.** The two above have nothing before the
            // unreadable entry, so a build that answered an unreadable one
            // by scanning further left — the obvious, helpful-looking
            // repair — passes them both and reaches straight into the part
            // of the list the caller wrote. A mutation run proved it:
            // `forwarded[..=index].iter().rev().find_map(parse)` survived
            // every case here until this one existed. `203.0.113.99` is
            // what that build answers, and it is a value the caller chose.
            (
                "an unreadable entry with the caller's own in front of it",
                vec![("x-forwarded-for", "203.0.113.99, unknown, 203.0.113.4")],
            ),
            (
                "an unreadable entry with several of the caller's in front",
                vec![(
                    "x-forwarded-for",
                    "198.51.100.1, 203.0.113.99, _hidden, 203.0.113.4",
                )],
            ),
        ] {
            let resolved = caller_seen_by(
                behind_a_balancer(1),
                Some(FRONT_END.parse().unwrap()),
                &headers,
            )
            .await;
            assert_eq!(
                resolved, peer,
                "{what} was not answered with the peer, so the fallback is \
                 not the strict one"
            );
        }
    }

    /// **The hop count is the hop count**, and a deployment with two proxies
    /// counts back through two.
    ///
    /// The control on every case above, which all use one: a build that
    /// ignored the setting and always took the second from the end passes all
    /// of them.
    #[tokio::test]
    async fn the_configured_number_of_hops_is_what_is_counted_back_through() {
        let list = "192.0.2.1, 198.51.100.77, 203.0.113.9, 203.0.113.4";
        for (hops, expected) in [
            (1usize, "203.0.113.9"),
            (2, "198.51.100.77"),
            (3, "192.0.2.1"),
        ] {
            let resolved = caller_seen_by(
                behind_a_balancer(hops),
                Some(FRONT_END.parse().unwrap()),
                &[("x-forwarded-for", list)],
            )
            .await;
            assert_eq!(
                resolved, expected,
                "{hops} hop(s) read the wrong entry, so the setting is not \
                 what decides which one is the caller"
            );
        }

        // Past the front of the list, which is strict rather than wrapping
        // round or reading the caller's.
        let resolved = caller_seen_by(
            behind_a_balancer(4),
            Some(FRONT_END.parse().unwrap()),
            &[("x-forwarded-for", list)],
        )
        .await;
        assert_eq!(
            resolved, "203.0.113.4",
            "counting past the list did not fall back"
        );
    }

    /// **One caller is one key, whichever way their address is written.**
    ///
    /// `198.51.100.77` and `::ffff:198.51.100.77` are the same machine and
    /// two `IpAddr` values. Without canonicalising, a caller alternating the
    /// two forms has two allowances at every budget keyed on this — and a
    /// proxy that writes the mapped form for IPv4 clients does it by
    /// accident.
    #[tokio::test]
    async fn one_caller_is_one_key_whichever_form_they_arrive_in() {
        let mut seen = Vec::new();
        for written in ["198.51.100.77", "::ffff:198.51.100.77"] {
            seen.push(
                caller_seen_by(
                    behind_a_balancer(1),
                    Some(FRONT_END.parse().unwrap()),
                    &[("x-forwarded-for", &format!("{written}, 203.0.113.4"))],
                )
                .await,
            );
        }
        assert_eq!(
            seen[0], seen[1],
            "one machine was counted as two callers, so alternating the two \
             spellings doubles every allowance"
        );
    }

    /// The forms a proxy might write an entry in.
    #[test]
    fn an_entry_is_read_as_the_address_it_names() {
        use std::net::{Ipv4Addr, Ipv6Addr};

        assert_eq!(
            parse_address("198.51.100.77"),
            Some(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 77)))
        );
        assert_eq!(
            parse_address("  198.51.100.77  "),
            Some(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 77)))
        );
        assert_eq!(
            parse_address("198.51.100.77:44000"),
            Some(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 77)))
        );
        assert_eq!(
            parse_address("2001:db8::5"),
            Some(IpAddr::V6("2001:db8::5".parse::<Ipv6Addr>().unwrap()))
        );
        assert_eq!(
            parse_address("[2001:db8::5]"),
            Some(IpAddr::V6("2001:db8::5".parse::<Ipv6Addr>().unwrap()))
        );
        assert_eq!(
            parse_address("[2001:db8::5]:443"),
            Some(IpAddr::V6("2001:db8::5".parse::<Ipv6Addr>().unwrap()))
        );

        // Not addresses, and the fallback is the peer.
        for refused in [
            "unknown",
            "_hidden",
            "",
            "   ",
            "198.51.100.77:notaport",
            "[2001:db8::5",
        ] {
            assert_eq!(
                parse_address(refused),
                None,
                "{refused:?} was read as an address"
            );
        }
    }

    /// **Naming the address header without naming the proxies stops
    /// start-up.**
    ///
    /// `HEADER_ENV`'s refusal, one variable along and for a sharper reason:
    /// an identity header believed from anywhere lets anyone be anyone, and
    /// an address header believed from anywhere makes every rate limit keyed
    /// on a value the caller types — which is not a limit, and which passes
    /// every test an operator thinks to run, because the tester sets the
    /// header too.
    #[test]
    fn an_address_header_with_no_proxy_named_refuses_to_start() {
        let refused = match from_env(Env {
            client_header: Some("X-Forwarded-For".to_string()),
            ..Env::default()
        }) {
            Ok(_) => panic!("a deployment that believes anybody's address started"),
            Err(refused) => refused,
        };
        let said = format!("{refused:#}");
        assert!(
            said.contains(CLIENT_HEADER_ENV) && said.contains(UPSTREAM_ENV),
            "the refusal has to name both settings or it cannot be acted on: {said}"
        );

        // Both named is the supported deployment, and starts.
        let configured = from_env(Env {
            client_header: Some("X-Forwarded-For".to_string()),
            upstreams: Some("130.211.0.0/22,35.191.0.0/16".to_string()),
            ..Env::default()
        })
        .expect("a load balancer named beside its header is the whole point");
        assert!(configured.client_header.is_some());
        assert_eq!(configured.client_hops, DEFAULT_HOPS);
    }

    /// **Zero hops stops start-up**, because it is the one count that is not
    /// strict.
    ///
    /// Every other value reads an entry one of our proxies appended, or falls
    /// back to the peer. Zero reads the last entry — the last thing appended
    /// before the request arrived — and if nothing of ours appends, that is
    /// the caller's own. It is the take-the-first-element defect wearing the
    /// other end of the list, so it is refused rather than left as a tuning
    /// choice somebody can get wrong quietly.
    #[test]
    fn zero_hops_refuses_to_start() {
        let base = || Env {
            client_header: Some("X-Forwarded-For".to_string()),
            upstreams: Some("203.0.113.0/24".to_string()),
            ..Env::default()
        };
        let refused = match from_env(Env {
            client_hops: Some("0".to_string()),
            ..base()
        }) {
            Ok(_) => panic!("a deployment reading the caller's own entry started"),
            Err(refused) => refused,
        };
        assert!(
            format!("{refused:#}").contains(CLIENT_HOPS_ENV),
            "the refusal has to name the setting: {refused:#}"
        );

        // One and two are both deployments, and both start.
        for hops in ["1", "2"] {
            let ok = from_env(Env {
                client_hops: Some(hops.to_string()),
                ..base()
            })
            .unwrap_or_else(|e| panic!("{hops} hops is a real topology: {e:#}"));
            assert_eq!(ok.client_hops, hops.parse::<usize>().unwrap());
        }

        // And a value that is not a number is a refusal rather than a
        // silent default, which would be the strict-looking failure that
        // hides a typo.
        assert!(
            from_env(Env {
                client_hops: Some("one".to_string()),
                ..base()
            })
            .is_err(),
            "a hop count that is not a number was quietly defaulted"
        );
    }

    /// A request that arrived with no connection information is one caller.
    ///
    /// The stricter reading, deliberately, and the same one [`require`]
    /// takes for the proxy check: everything in that state shares an
    /// allowance rather than each being handed a fresh one. It is not
    /// reachable over a socket — `axum::serve` is started with
    /// `into_make_service_with_connect_info` — so what this pins is which
    /// way the unreachable case falls.
    #[tokio::test]
    async fn a_request_with_no_connection_information_is_one_caller() {
        assert_eq!(
            caller_seen_by_a_handler(None).await,
            Caller::UNKNOWN.to_string()
        );
    }

    #[tokio::test]
    async fn a_session_token_gets_in_and_anything_else_does_not() {
        let gate = gate(signing_in()).await;
        let admin = gate
            .accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let token = gate
            .accounts
            .open_session_for_test(&admin.id)
            .await
            .unwrap();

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
        let token = gate
            .accounts
            .open_session_for_test(&admin.id)
            .await
            .unwrap();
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
        let token = gate
            .accounts
            .open_session_for_test(&admin.id)
            .await
            .unwrap();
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
            client_header: None,
            client_hops: DEFAULT_HOPS,
            upstreams: Arc::from(vec![Cidr::parse("172.16.0.0/12").unwrap()]),
            allowed: None,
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

    /// The hole the address check cannot see.
    ///
    /// Every other gate in this file passes for this request: the header is
    /// configured, the peer really is the proxy, and the name really is
    /// somebody here. The only thing wrong is that there are two of them —
    /// the client sent one and the proxy appended its own instead of
    /// replacing — and `HeaderMap::get` hands back the first, which is the
    /// client's. Whoever asks gets to be whoever they typed.
    ///
    /// Both names exist here on purpose. If only the spoofed one were real,
    /// this would pass against the unfixed code for the wrong reason, and if
    /// only the proxy's were, it would pass because nobody is named `kevin`.
    /// With both real, the single thing under test is the duplication.
    #[tokio::test]
    async fn a_trusted_header_arriving_twice_admits_nobody() {
        let policy = Policy {
            disabled: false,
            header: Some(HeaderName::from_static("x-forwarded-email")),
            client_header: None,
            client_hops: DEFAULT_HOPS,
            upstreams: Arc::from(vec![Cidr::parse("172.16.0.0/12").unwrap()]),
            allowed: None,
        };
        let gate = gate(policy).await;
        let admin = gate
            .accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        gate.accounts
            .create_user(
                &gate.accounts.org().await.unwrap(),
                "dana",
                "dana@example.com",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();

        let inside: IpAddr = "172.18.0.5".parse().unwrap();

        // What the client set, and then what the proxy appended.
        let spoofed = headers(&[
            ("x-forwarded-email", "kevin"),
            ("x-forwarded-email", "dana"),
        ]);

        // Check the request before checking the gate. A helper that replaced
        // rather than appended would leave one value here, every assertion
        // below would pass against the unfixed code, and this test would be
        // the kind that proves nothing while looking like it does.
        assert_eq!(
            spoofed.get_all("x-forwarded-email").iter().count(),
            2,
            "this test is worthless unless the request really carries two"
        );

        assert!(
            admit(&gate, &spoofed, None, inside)
                .await
                .unwrap()
                .is_none(),
            "a `get` returns the first value, so the client's own claim would win"
        );

        // And the other way round, so this does not quietly become a rule
        // about which value is believed. Neither is.
        let other_way = headers(&[
            ("x-forwarded-email", "dana"),
            ("x-forwarded-email", "kevin"),
        ]);
        assert!(
            admit(&gate, &other_way, None, inside)
                .await
                .unwrap()
                .is_none(),
            "order must not decide it — two values are refused either way"
        );

        // Two copies of the *same* name, refused as well. This is the case
        // that separates counting the values from comparing them: an
        // implementation that read both and admitted the request when they
        // agreed would pass every assertion above and still be wrong, because
        // agreeing proves nothing — the proxy is appending either way, and it
        // appends whatever the client sends the moment the client sends
        // something else. Carried over from the parallel attempt at this
        // ticket (#579), which caught it and this test did not.
        let twice_the_same = headers(&[
            ("x-forwarded-email", "kevin"),
            ("x-forwarded-email", "kevin"),
        ]);
        assert_eq!(
            twice_the_same.get_all("x-forwarded-email").iter().count(),
            2,
            "two identical values are still two values"
        );
        assert!(
            admit(&gate, &twice_the_same, None, inside)
                .await
                .unwrap()
                .is_none(),
            "identical duplicates are the same misconfiguration and must not look benign"
        );

        // A session token does not rescue it. The duplicated header is a fact
        // about the deployment, not about this one request, and a deployment
        // whose proxy appends cannot be trusted to have set the header on any
        // request at all.
        let token = gate
            .accounts
            .open_session_for_test(&admin.id)
            .await
            .unwrap();
        let bearer = format!("Bearer {token}");
        let signed_in_too = headers(&[
            ("x-forwarded-email", "kevin"),
            ("x-forwarded-email", "dana"),
            ("authorization", &bearer),
        ]);
        assert!(
            admit(&gate, &signed_in_too, None, inside)
                .await
                .unwrap()
                .is_none(),
            "an unsafe deployment serves nobody, credential or not"
        );

        // The regression this is most likely to cause: one header is every
        // proxy-mode deployment there is, and it must still work exactly as
        // it did.
        let ordinary = headers(&[("x-forwarded-email", "kevin")]);
        assert_eq!(
            ordinary.get_all("x-forwarded-email").iter().count(),
            1,
            "and the helper must still build a single-value request"
        );
        let who = admit(&gate, &ordinary, None, inside)
            .await
            .unwrap()
            .expect("one header is the normal case and still gets in");
        assert_eq!(who.via, Via::Proxy);
        assert_eq!(&*who.subject, "kevin");

        // Outside the trusted block nothing changes and nothing is logged:
        // the header is ignored there whether it came once or twice, and a
        // warning would be one anybody could provoke.
        assert!(
            admit(&gate, &spoofed, None, SOMEWHERE)
                .await
                .unwrap()
                .is_none(),
            "a forgery from anywhere else is still just a forgery"
        );
    }

    /// The same hole wearing one header instead of two.
    ///
    /// A repeated field may legally be written as a single value with the
    /// claims comma separated, so a proxy that *combines* rather than appends
    /// produces `kevin, dana` in one header — one value, past a count of the
    /// header values, and then looked up whole.
    ///
    /// The first version of this fix called that already safe, reasoning that
    /// no account could be named `kevin, dana`. That was wrong, and this test
    /// is built on exactly why: `create_first_admin` requires only that a
    /// username is not empty, so the account below can be created and the
    /// combined claim then matches it. Found by the security review of #581.
    #[tokio::test]
    async fn a_trusted_header_combining_two_claims_admits_nobody() {
        let policy = Policy {
            disabled: false,
            header: Some(HeaderName::from_static("x-forwarded-email")),
            client_header: None,
            client_hops: DEFAULT_HOPS,
            upstreams: Arc::from(vec![Cidr::parse("172.16.0.0/12").unwrap()]),
            allowed: None,
        };
        let gate = gate(policy).await;

        // The account that makes this exploitable, and proof it can exist:
        // `create_user` rejects a comma, `create_first_admin` does not.
        let admin = gate
            .accounts
            .create_first_admin("kevin, dana", "a long enough password")
            .await
            .expect("the bootstrap path does not check the character set");
        assert_eq!(admin.username, "kevin, dana");
        assert!(
            gate.accounts
                .user_by_name(&gate.accounts.org().await.unwrap(), "kevin, dana")
                .await
                .unwrap()
                .is_some(),
            "and the combined claim really does name somebody, which is the whole risk"
        );

        let inside: IpAddr = "172.18.0.5".parse().unwrap();
        let combined = headers(&[("x-forwarded-email", "kevin, dana")]);

        // One header, so the count check cannot be what refuses this.
        assert_eq!(
            combined.get_all("x-forwarded-email").iter().count(),
            1,
            "this must be the one-header shape or it tests the wrong guard"
        );

        assert!(
            admit(&gate, &combined, None, inside)
                .await
                .unwrap()
                .is_none(),
            "a combined claim must be refused before the lookup, not matched by it"
        );

        // Spacing is the proxy's choice and must not be a way through.
        for value in ["kevin,dana", "kevin , dana", ",kevin", "kevin,"] {
            assert!(
                admit(
                    &gate,
                    &headers(&[("x-forwarded-email", value)]),
                    None,
                    inside
                )
                .await
                .unwrap()
                .is_none(),
                "a comma means claims were combined, however it is spaced: {value:?}"
            );
        }

        // And the account still signs in the ordinary way, so this refuses a
        // shape of claim rather than locking an existing account out of
        // Firetower altogether.
        let token = gate
            .accounts
            .open_session_for_test(&admin.id)
            .await
            .unwrap();
        let bearer = format!("Bearer {token}");
        let who = admit(
            &gate,
            &headers(&[("authorization", &bearer)]),
            None,
            SOMEWHERE,
        )
        .await
        .unwrap()
        .expect("a session is unaffected by what the proxy header may carry");
        assert_eq!(who.via, Via::Session);
    }

    /// Switching an account off has to stop it signing in through the proxy.
    ///
    /// `set_disabled` ends every session the account holds, in the same
    /// transaction as the column. A proxy request holds no session, so there
    /// was nothing for that to end: the next request carrying the header
    /// resolved the row through `user_by_name` — which does not filter
    /// `disabled` — and was admitted. On a deployment behind `forward_auth`,
    /// an administrator switching somebody off did not stop them signing in.
    ///
    /// **The fixture is one where an enabled account and a switched-off one
    /// are treated differently, and that is the whole of why this can
    /// fail.** `dana` is admitted first, through the same header, from the
    /// same address, under the same policy — so when the identical request
    /// is refused below, the only thing that changed is the column. Written
    /// the obvious way round, this would be a test that the proxy path works,
    /// and it would pass against the hole.
    #[tokio::test]
    async fn a_proxy_header_naming_a_switched_off_account_admits_nobody() {
        let policy = Policy {
            disabled: false,
            header: Some(HeaderName::from_static("x-forwarded-email")),
            client_header: None,
            client_hops: DEFAULT_HOPS,
            upstreams: Arc::from(vec![Cidr::parse("172.16.0.0/12").unwrap()]),
            allowed: None,
        };
        let gate = gate(policy).await;
        gate.accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let org = gate.accounts.org().await.unwrap();
        // A member rather than a second administrator: `set_disabled` refuses
        // to switch off the last one, and a fixture that cannot be switched
        // off is a fixture that proves nothing.
        let (dana, _) = gate
            .accounts
            .create_user(
                &org,
                "dana",
                "dana@example.com",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();

        let inside: IpAddr = "172.18.0.5".parse().unwrap();
        let claim = headers(&[("x-forwarded-email", "dana")]);

        // **The control, and it is the same request.** Everything that could
        // refuse the assertion below for some other reason is ruled out here
        // by the request succeeding: the header is configured, the peer is
        // inside the trusted block, the claim carries one name with no comma
        // in it, and `dana` is somebody who exists and is a member of this
        // installation's organisation.
        let who = admit(&gate, &claim, None, inside)
            .await
            .unwrap()
            .expect("an enabled account behind the proxy signs in");
        assert_eq!(who.via, Via::Proxy);
        assert_eq!(&*who.subject, "dana");
        assert!(
            !who.user.as_ref().unwrap().disabled,
            "and she starts out switched on, which is what the next line changes"
        );

        let off = gate
            .accounts
            .set_disabled(&org, &dana.id, true)
            .await
            .unwrap();
        assert!(off.disabled, "the fixture has to actually be switched off");

        // And she is still the row the shared lookup finds. Without this the
        // refusal below could be "no such user" — the hole is precisely that
        // this answers, so a test that let the row disappear would be
        // asserting about a fixture rather than about the gate.
        assert!(
            gate.accounts
                .user_by_name(&org, "dana")
                .await
                .unwrap()
                .is_some_and(|u| u.disabled),
            "the lookup still answers with her; what changed is who may come in"
        );

        assert!(
            admit(&gate, &claim, None, inside).await.unwrap().is_none(),
            "an account an administrator switched off must not be admitted by \
             a header naming it"
        );

        // The other direction, so this is a rule about `disabled` and not
        // about the proxy branch having stopped working: `kevin` was not
        // touched and still gets in through the same header.
        let who = admit(
            &gate,
            &headers(&[("x-forwarded-email", "kevin")]),
            None,
            inside,
        )
        .await
        .unwrap()
        .expect("switching one account off does not close the door");
        assert_eq!(&*who.subject, "kevin");

        // And switching her back on is a way back in, so what is being
        // refused is the state rather than the account.
        gate.accounts
            .set_disabled(&org, &dana.id, false)
            .await
            .unwrap();
        let who = admit(&gate, &claim, None, inside)
            .await
            .unwrap()
            .expect("switched back on, she signs in again");
        assert_eq!(&*who.subject, "dana");
    }

    /// The refusal is the one a stranger gets, to the byte.
    ///
    /// `api::auth::login` gives one message for "no such user" and "wrong
    /// password" because the difference is how somebody learns which
    /// usernames exist. The same reasoning reaches here: a 401 that said the
    /// account was switched off would confirm the account, and the proxy in
    /// front has already decided who this is — so whoever is reading the
    /// response is either that person or somebody who should not be told.
    ///
    /// Through the real middleware rather than `admit`, because the shape is
    /// `require`'s: one status, one body, one code. `admit` answering `None`
    /// is what makes it the same path as a name nobody has, and comparing the
    /// two bodies is the only way to show it rather than assert it.
    #[tokio::test]
    async fn a_switched_off_account_is_refused_in_the_words_a_stranger_gets() {
        use tower::ServiceExt as _;

        let policy = Policy {
            disabled: false,
            header: Some(HeaderName::from_static("x-forwarded-email")),
            client_header: None,
            client_hops: DEFAULT_HOPS,
            upstreams: Arc::from(vec![Cidr::parse("172.16.0.0/12").unwrap()]),
            allowed: None,
        };
        let gate = gate(policy).await;
        gate.accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let org = gate.accounts.org().await.unwrap();
        let (dana, _) = gate
            .accounts
            .create_user(
                &org,
                "dana",
                "dana@example.com",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();
        // `create_user` sets `must_change_password`, and the gate refuses that
        // with a different code on every path but four. Replacing it is what
        // makes the control below a plain 200 — otherwise the enabled case
        // and the switched-off case would both be refusals, and the one thing
        // this test compares would be two shades of no.
        gate.accounts
            .set_password(&org, &dana.id, "a long enough password")
            .await
            .unwrap();

        // Any path the gate actually guards. Not `auth/login` or `bootstrap`,
        // which it lets through, and not one of the four
        // `permitted_while_locked` allows.
        const GUARDED: &str = "/api/v1/sessions";

        // The status and the body `require` produces for a header naming
        // `who`, from inside the trusted block.
        let asked = |who: &'static str| {
            let gate = gate.clone();
            async move {
                let app = axum::Router::new()
                    .route(GUARDED, axum::routing::get(|| async { "ok" }))
                    .layer(axum::middleware::from_fn_with_state(gate, require));
                let mut request = axum::http::Request::builder()
                    .uri(GUARDED)
                    .header("x-forwarded-email", who)
                    .body(axum::body::Body::empty())
                    .unwrap();
                // What `require` reads the peer off. Inserted rather than
                // extracted because `oneshot` is not a listener and nothing
                // else would put it there — and the gate treats an absent one
                // as an address no trusted block matches, which would refuse
                // every request below for the wrong reason.
                request
                    .extensions_mut()
                    .insert(ConnectInfo(SocketAddr::from(([172, 18, 0, 5], 44000))));
                let response = app.oneshot(request).await.unwrap();
                let status = response.status();
                let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                    .await
                    .unwrap();
                (status, String::from_utf8(body.to_vec()).unwrap())
            }
        };

        // The control: while she is switched on the gate lets the request
        // through to the route. Without this the comparison below would hold
        // just as well for a gate that refused everybody.
        let (ok, _) = asked("dana").await;
        assert_eq!(ok, axum::http::StatusCode::OK);

        gate.accounts
            .set_disabled(&org, &dana.id, true)
            .await
            .unwrap();

        let (refused, body) = asked("dana").await;
        let (stranger, expected) = asked("nobody-here").await;

        assert_eq!(
            stranger,
            axum::http::StatusCode::UNAUTHORIZED,
            "a header naming nobody is refused, and is what this is measured against"
        );
        assert_eq!(
            (refused, body.as_str()),
            (stranger, expected.as_str()),
            "a switched-off account and a name nobody has get the same refusal"
        );

        // Said again as a property rather than as a comparison, so a day on
        // which both answers change together cannot quietly make this pass:
        // nothing in the response names the account or its state.
        for giveaway in ["dana", "disabled", "switched off", "suspended"] {
            assert!(
                !body.to_lowercase().contains(giveaway),
                "the refusal must not confirm the account or say why: {giveaway:?} in {body}"
            );
        }
    }

    /// The inverse of the hole above: no identity claim at all.
    ///
    /// `FIRETOWER_AUTH=none` and a trusted proxy header are two answers to the
    /// same question, and a deployment that set both used to get the weaker
    /// one. Every request the proxy branch declines to identify — no header,
    /// an empty header, an address that is not the proxy's — fell past it into
    /// the open-authentication branch and came back `Via::Open`: a principal
    /// with no user, admitted because the deployment that asked for proxy
    /// authentication also happened to say `none`.
    ///
    /// What separates this from the duplicate-header hole is that nothing here
    /// supplies an identity. There, an attacker sends a name and it is wrongly
    /// believed; here they send nothing and are let in as nobody.
    ///
    /// `load` now refuses to start on this combination, so the policy below
    /// cannot come out of an environment any more. The gate still refuses it,
    /// because "a configured header is never satisfied by `none`" belongs
    /// where the decision is made and not only where the process starts.
    #[tokio::test]
    async fn authentication_being_off_is_not_a_way_past_a_configured_proxy_header() {
        let policy = Policy {
            disabled: true,
            header: Some(HeaderName::from_static("x-forwarded-email")),
            client_header: None,
            client_hops: DEFAULT_HOPS,
            upstreams: Arc::from(vec![Cidr::parse("172.16.0.0/12").unwrap()]),
            allowed: None,
        };
        let gate = gate(policy).await;
        gate.accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();

        let inside: IpAddr = "172.18.0.5".parse().unwrap();

        // The positive control, first and deliberately. A proxy-authenticated
        // deployment still works exactly as it did, so every refusal below is
        // about the claim being absent rather than about proxy mode being
        // broken — and `kevin` really does resolve, so "nobody is named that"
        // cannot be what refuses the rest.
        let who = admit(
            &gate,
            &headers(&[("x-forwarded-email", "kevin")]),
            None,
            inside,
        )
        .await
        .unwrap()
        .expect("a claim the proxy really set still names somebody");
        assert_eq!(who.via, Via::Proxy);
        assert_eq!(&*who.subject, "kevin");
        assert!(
            who.user.is_some(),
            "a proxy admits a person, not an absence"
        );

        // No claim. The deployment asked for proxy identity and this request
        // has none, so there is nobody to admit.
        assert!(
            admit(&gate, &HeaderMap::new(), None, inside)
                .await
                .unwrap()
                .is_none(),
            "a request carrying no claim must not be admitted as nobody"
        );

        // An empty claim, which is what a proxy sets when its own lookup found
        // nothing. It reaches the gate as a header that is present and says
        // nothing, and it is no more an identity than the absent one above.
        for value in ["", " ", "   "] {
            assert!(
                admit(
                    &gate,
                    &headers(&[("x-forwarded-email", value)]),
                    None,
                    inside
                )
                .await
                .unwrap()
                .is_none(),
                "an empty claim is not an identity, however it is spaced: {value:?}"
            );
        }

        // The right claim from the wrong place. Outside the trusted block the
        // header is not read at all — which is the point of the block — and
        // what is left is a request with no identity.
        assert!(
            admit(
                &gate,
                &headers(&[("x-forwarded-email", "kevin")]),
                None,
                SOMEWHERE
            )
            .await
            .unwrap()
            .is_none(),
            "a claim from outside the trusted block is not read, so nothing identifies this"
        );
        assert!(
            admit(&gate, &HeaderMap::new(), None, SOMEWHERE)
                .await
                .unwrap()
                .is_none(),
            "and an untrusted address with no claim at all is the same request"
        );
    }

    /// The configuration on every developer's laptop, and the regression this
    /// fix is most likely to cause.
    ///
    /// `FIRETOWER_AUTH=none` with no proxy header named is a deployment that
    /// has declared no identity requirement at all. It is the only state in
    /// which anonymous access is still correct, and refusing it would break
    /// the loopback setup the project is developed on.
    #[tokio::test]
    async fn authentication_off_with_no_proxy_header_still_admits_everyone() {
        // Through `from_env` rather than a literal, so this covers the whole
        // path a laptop takes: `FIRETOWER_AUTH=none` and nothing else set.
        let policy = from_env(Env {
            mode: Some("none".to_string()),
            ..Env::default()
        })
        .expect("the setup this project is developed on must still start");
        assert!(policy.disabled);
        assert!(policy.header.is_none());
        assert!(
            policy.is_open(),
            "nothing is configured, so nothing stands in front of the API"
        );

        let db = Db::open_for_test().await.unwrap();
        assert_eq!(
            modes_of(policy.clone(), &db).await,
            vec!["open"],
            "a client asking how to sign in has to be told there is nothing to do"
        );

        let gate = Gate {
            paywall: Default::default(),
            policy,
            accounts: Accounts::new(db.pool().clone()),
        };

        for peer in [SOMEWHERE, IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)] {
            let who = admit(&gate, &HeaderMap::new(), None, peer)
                .await
                .unwrap()
                .expect("a deployment that asked for nothing still asks for nothing");
            assert_eq!(who.via, Via::Open);
            assert!(who.user.is_none(), "there is nobody to be");
        }
    }

    /// The same contradiction, read at start-up instead of left for a request.
    ///
    /// `run` calls `load` before it binds anything, so a deployment that asks
    /// for proxy identity and for no authentication never reaches a request to
    /// be subtle about. Nothing here touches the environment: `from_env` takes
    /// the three values, which is what makes this testable beside everything
    /// else rather than behind a process-global `set_var`.
    #[test]
    fn authentication_off_beside_a_proxy_header_refuses_to_start() {
        // Every spelling of off, because the refusal must not depend on which
        // one an operator picked out of the documentation.
        for mode in ["none", "off", "disabled", "NONE", "  none  "] {
            // `Policy` has no `Debug`, so this is `match` rather than
            // `expect_err`. Deriving one to write a shorter assertion would
            // put the trusted header's name on any line that printed it.
            let refused = match from_env(Env {
                mode: Some(mode.to_string()),
                header: Some("X-Forwarded-Email".to_string()),
                upstreams: Some("172.16.0.0/12".to_string()),
                ..Env::default()
            }) {
                Ok(_) => panic!(
                    "asking for proxy identity and for no authentication is not a \
                     deployment, and {MODE_ENV}={mode:?} started one"
                ),
                Err(refused) => refused,
            };

            let said = format!("{refused:#}");
            assert!(
                said.contains(MODE_ENV) && said.contains(HEADER_ENV),
                "the refusal has to name both settings or it cannot be acted on: {said}"
            );
        }

        // And both halves on their own still start, which is the whole point
        // of refusing only the combination.
        let proxy = from_env(Env {
            header: Some("X-Forwarded-Email".to_string()),
            upstreams: Some("172.16.0.0/12".to_string()),
            ..Env::default()
        })
        .expect("proxy authentication beside signing in is the supported deployment");
        assert!(!proxy.disabled);
        assert!(proxy.header.is_some());

        let open = from_env(Env {
            mode: Some("none".to_string()),
            ..Env::default()
        })
        .expect("authentication off with no header named is a laptop");
        assert!(open.is_open());

        let passwords =
            from_env(Env::default()).expect("nothing set at all is an ordinary install");
        assert!(!passwords.disabled);
        assert!(passwords.header.is_none());

        // The refusal this one was added beside, which moved below it and
        // must still fire.
        assert!(
            from_env(Env {
                header: Some("X-Forwarded-Email".to_string()),
                ..Env::default()
            })
            .is_err(),
            "a header with nothing to believe it from still stops start-up"
        );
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
        let token = gate
            .accounts
            .open_session_for_test(&admin.id)
            .await
            .unwrap();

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
