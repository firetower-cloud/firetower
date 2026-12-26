//! Renting a machine — **the routes that only exist when there is a
//! supplier.**
//!
//! Four routes over [`MachineSupplier`](crate::machines::MachineSupplier),
//! every one of them behind
//! [`MachinePermission`](crate::machines::MachinePermission).
//!
//! ## Mounted conditionally, and published anyway
//!
//! [`router`] is merged into the application's router **only when
//! `AppState::machines` is `Some`**, which in a self-hosted installation it
//! never is. It *is* in `api/openapi.json`, and that is a change from how
//! this module was first written — the argument then was that a contract
//! promising four routes almost no installation serves would have the
//! desktop generating calls that 404 everywhere.
//!
//! Three things answer it, and the owner took the decision:
//!
//! 1. **A generated method that is never called does not 404.** The
//!    capability gate is in the interface — with no supplier the verb is
//!    absent, not disabled — so nothing calls these on an installation that
//!    does not serve them.
//! 2. **Unpublished means a hand-written client**, diverging from every
//!    other call in three applications generated from one document.
//! 3. **The `spec` job reads what `gen-openapi` reads.** Leaving these out
//!    left four routes with four new bodies unchecked by the contract — new
//!    routes with new bodies being exactly when a contract check earns its
//!    keep.
//!
//! `api::router` is still *every route an installation always has*, and
//! `api::contract` is what is published. The pair is asserted by
//! `api::tests::the_machines_routes_are_absent_without_a_supplier` and
//! `the_published_contract_carries_the_rented_machine_routes`: published,
//! and still not served.
//!
//! ## Admins only, here rather than in `backend`
//!
//! Every handler starts with [`may_rent`]. `backend` authorises the
//! *tenant*; this authorises the *person*, because `backend` has no role
//! model to do it with. `crate::machines::permission` carries the argument.
//!
//! ## What a person reads
//!
//! Nothing in here writes a sentence. Every string a customer sees is in
//! `crate::machines::copy`, and Firetower Cloud's own words never reach a
//! screen — they go to the log, trimmed, and this side says what happened
//! in its own voice.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use ft_core::lease::{Lease, LeaseRef, ReleaseOutcome, Shape, ShapeCode};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use super::access::acting_in;
use super::{Acting, ApiError, ApiResult, ErrorCode};
use crate::accounts::User;
use crate::auth::Principal;
use crate::machines::{copy, AcquireError, Denied, MachinePermission, MachineSupplier};
use crate::AppState;

/// Whoever is asking, if they may read the price list.
///
/// **Signed in, and nothing more.** It is deliberately not [`may_rent`],
/// and the separation is the point: `may_rent` means *administrator of an
/// organisation* and must go on meaning that for the three handlers that
/// actually spend money. Reading what a machine costs is not renting one.
///
/// ## Why this is not a disclosure
///
/// `CloudSupplier::catalogue` sends exactly one query parameter,
/// `tenantId`, sourced from `FIRETOWER_CLOUD_TENANT` — process-wide
/// deployment configuration captured at start-up. **Nothing caller-derived
/// reaches the upstream request**: no organisation, no user, no session, no
/// header. Two callers of one installation produce a byte-identical
/// upstream request, so whatever the backend varies by tenant cannot vary
/// between them.
///
/// The response is not proxied either. It is parsed into
/// `wire::MachineCatalogue` and only `catalogue.shapes` is returned, so any
/// field the backend adds that [`Shape`] does not declare is dropped by
/// serde and never reaches a client. `Shape` is a closed allowlist and it
/// lives in this repository. The one quota on the wire,
/// `entitlements.maxAttachedMachines`, is dropped before this handler sees
/// it.
///
/// And the gate had no confidentiality value to give up: anybody may create
/// their own free organisation in one call and administer it, which is what
/// reading this list required.
///
/// ## What it is for
///
/// The onboarding asks *where should it run* **before** it asks anybody to
/// pay, so at that point there is no organisation and no membership and
/// therefore no `admin` role. Under `may_rent` the step had a price list it
/// could not read, and the interface had to choose between showing no
/// figure and inventing one.
fn may_read_the_catalogue(principal: &Principal) -> ApiResult<&User> {
    principal.user.as_ref().ok_or_else(|| {
        ApiError::new(
            // `Forbidden`, never `Unauthorized`, for `may_rent`'s reason:
            // the interface reads a 401 as a session that has ended and
            // signs somebody out of everything.
            ErrorCode::Forbidden,
            copy::NOBODY_IS_SIGNED_IN_TO_RENT,
        )
    })
}

/// Whoever is asking, if they may rent.
///
/// **One line at the top of all four handlers.** The rule and the reason it
/// lives in this repository are in `crate::machines::permission`; this is
/// the translation of its answer into the refusal a client reads.
fn may_rent(principal: &Principal) -> ApiResult<&User> {
    MachinePermission::check(principal).map_err(|denied| {
        ApiError::new(
            // `Forbidden`, never `Unauthorized`: the interface reads a 401
            // as a session that has ended and signs somebody out of
            // everything. Being refused one purchase must not do that.
            ErrorCode::Forbidden,
            match denied {
                Denied::NotAnAdministrator => copy::ONLY_AN_ADMINISTRATOR_RENTS,
                Denied::NobodyIsSignedIn => copy::NOBODY_IS_SIGNED_IN_TO_RENT,
            },
        )
    })
}

/// The supplier, or the refusal a route that should not exist would give.
///
/// Unreachable in practice — these four are not mounted without one — and
/// here because a handler that unwrapped would turn a wiring mistake into a
/// panic in a request thread.
fn supplier(state: &AppState) -> ApiResult<&std::sync::Arc<dyn MachineSupplier>> {
    state
        .machines
        .as_ref()
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, copy::NO_SUCH_MACHINE))
}

/// What asking Firetower Cloud for a machine turned out to be.
fn refusal(why: AcquireError) -> ApiError {
    match why {
        AcquireError::UnknownShape(_) => {
            ApiError::new(ErrorCode::InvalidRequest, copy::NO_SUCH_SIZE)
        }
        AcquireError::LimitReached { limit } => {
            ApiError::new(ErrorCode::NoCapacity, copy::limit_reached(limit))
        }
        // **Worth retrying, and the code says so**, because the interface
        // offers the verb again rather than a dead end.
        AcquireError::Unavailable(why) => {
            tracing::warn!("Firetower Cloud was not reachable: {why}");
            ApiError::new(ErrorCode::SupplierUnavailable, copy::COULD_NOT_REACH)
        }
        // It looked and said no. Retrying is a loop.
        AcquireError::Refused(why) => {
            tracing::warn!("Firetower Cloud refused: {why}");
            ApiError::new(ErrorCode::ActionFailed, copy::REFUSED)
        }
    }
}

/// Anything else that went wrong talking to Firetower Cloud.
///
/// **Firetower Cloud's words go to the log, not to the screen.** The
/// `From<anyhow::Error> for ApiError` beside this one puts `{e:#}` in the
/// message, which on this path is a sentence written for whoever operates
/// the hosted service arriving in front of a customer.
fn unreachable(e: anyhow::Error) -> ApiError {
    tracing::warn!("{e:#}");
    ApiError::new(ErrorCode::SupplierUnavailable, copy::COULD_NOT_REACH)
}

/// Which size to rent. **A size, and nothing else.**
///
/// The organisation billed is the one the request is acting in. There is no
/// field here naming an organisation, an account or a subscription, a body
/// carrying one is refused rather than answered for whoever is signed in,
/// and `the_rent_request_names_a_size_and_nothing_else` is why — it carries
/// the argument and fails on any field being added to this struct.
//
// The reasoning stays on that test rather than here: this doc comment is
// published in `api/openapi.json` and lands in two generated clients, where
// a page of our own rationale is noise to somebody writing a call.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RentMachine {
    /// A code from `GET /api/v1/machines/shapes`.
    pub shape: ShapeCode,
}

/// Which size to move to.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ResizeRental {
    pub to: ShapeCode,
}

/// What releasing did.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Released {
    /// **Gone now, or at the end of a term already paid for.** The person who
    /// pressed the button has to be told which, and a date when it is the
    /// second.
    pub outcome: ReleaseOutcome,
}

/// What can be rented, and at what price.
#[utoipa::path(
    get, path = "/api/v1/machines/shapes", tag = "machines",
    responses(
        (status = 200, body = Vec<Shape>,
         description = "`inStock` is a hint and not a promise — the provider's \
                        own availability field under-reports, so a size \
                        marked out of stock may well be available. Offer it \
                        rather than hiding it; asking for one is how a lease \
                        comes to be waiting for it."),
        (status = 502, body = ApiError),
    ),
)]
pub(super) async fn list_shapes(
    // **`State`, not `Acting`.** `Acting<AppState>` refuses a caller who is
    // acting in no organisation before any handler runs, and the onboarding
    // asks what a machine costs before it has made one. Nothing below
    // touches an organisation-scoped component: `supplier` reads the
    // installation's own, and the catalogue is the installation's price
    // list. `isolation::resolution::WITHOUT_AN_ORGANISATION` is where this
    // is written down and held.
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<Vec<Shape>>> {
    may_read_the_catalogue(&principal)?;
    // **An empty catalogue is a 200, not a 404 and not a 502.** Firetower
    // Cloud may have no sizes published — which is its state for as long as
    // stock is being arranged — and "nothing to rent right now" is a list
    // with nothing in it. `CloudSupplier::catalogue` turns the other side's
    // 404 into this; anything else is a real failure and still says so.
    Ok(Json(
        supplier(&state)?.catalogue().await.map_err(unreachable)?,
    ))
}

/// Rent a machine.
///
/// **The installation's own public key goes with the request**, because a
/// machine made without one is unreachable and unrecoverable. It is the
/// same key the Add-a-machine sheet shows somebody to paste, and it is what
/// lets `install/worker.sh` run over ssh a minute later.
///
/// **The customer's own key is not sent, and that is deferred rather than
/// forgotten.** Somebody who rents a machine should be able to ssh into it;
/// where their public key is stored and when it is collected is a product
/// decision that has not been taken, so renting today gives a machine
/// reachable through Firetower and not with their own client.
///
/// **202**: nothing is running yet. The lease comes back `provisioning`, or
/// `awaiting_stock` when there is none of this size — which is not a failure,
/// nothing is charged, and the machine is still coming.
#[utoipa::path(
    post, path = "/api/v1/machines", tag = "machines",
    request_body = RentMachine,
    responses(
        (status = 202, body = Lease,
         description = "The lease, which has no machine behind it yet. \
                        Firetower installs a worker on it and registers a host \
                        as soon as there is an address, the same way it does \
                        for a machine added by hand."),
        (status = 400, body = ApiError),
        (status = 409, body = ApiError, description = "The subscription's machine limit is reached."),
        (status = 502, body = ApiError),
    ),
)]
pub(super) async fn rent_machine(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(req): Json<RentMachine>,
) -> ApiResult<(StatusCode, Json<Lease>)> {
    let me = may_rent(&principal)?;

    // **Who gets the bill**, and the only place it is decided. Read off the
    // principal, which is where `auth::admit` put the organisation this
    // request is acting in after checking a membership for it — never from
    // `req`, which carries a shape and has no field that could say otherwise.
    //
    // It is an `Org` the whole way to the wire for that reason: the type has
    // no public constructor, so the alternative this line could have been
    // written as does not compile.
    let billed = acting_in(&principal)?;

    // **The keys that will be on the machine**, read before anything is
    // asked for. A create with none makes a machine nobody can ever reach
    // and that nothing can recover, so the key is fetched first and a
    // failure here refuses the request rather than opening a lease.
    //
    // `ensure` rather than `public`, for the reason `hosts::ssh_key` gives:
    // start-up makes the pair, and an installation upgraded while running
    // has not been through start-up since.
    let identity = crate::sshkey::ensure(&state.vault, acting_in(&principal)?)
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, format!("{e:#}")))?;

    let got = supplier(&state)?
        .acquire(billed, &req.shape, &[identity.public_key])
        .await
        .map_err(refusal)?;

    let lease = Lease {
        reference: got.lease.clone(),
        shape: got.shape.clone(),
        region: got.region.clone(),
        state: got.state,
        // Nobody has released it.
        releases_at: None,
    };

    // **The row is written before the machine exists.** A lease held only in
    // a background task's stack is a machine somebody is paying for that a
    // restart forgets, and the only copy of the reference that could release
    // it would go with it. So: a host, named, with the lease on it and a
    // placeholder address nothing tries to dial — `provision::watch` fills
    // the address in when Firetower Cloud hands one over.
    //
    // **And if writing it fails, the lease is handed straight back.** Between
    // `acquire` returning and this row existing there is a window where the
    // only copy of the reference is on this stack; a database that refuses
    // here would end it by dropping a machine Firetower Cloud is making for
    // somebody, with nothing left able to name it. Nothing has been charged
    // — billing starts at `installed`, which is hours away — so giving it
    // back costs nothing and leaking it costs a machine until a human
    // notices.
    match write_down(&state, me, &lease).await {
        Ok(host) => {
            crate::machines::provision::watch_in_background(state.clone(), host, lease.clone())
        }
        Err(e) => return Err(unwind(&state, &lease, e).await),
    }

    // 202: the lease is open and there is nothing running yet.
    Ok((StatusCode::ACCEPTED, Json(lease)))
}

/// Write the machine down, so its lease has somewhere to live.
async fn write_down(state: &AppState, me: &User, lease: &Lease) -> ApiResult<ft_core::HostId> {
    let name = unused(invent_name(), &existing(state).await?);
    let host = state
        .db
        .ensure_host(&name, placeholder(), me.id.as_str())
        .await?;
    state.db.set_host_lease(&host.id, Some(lease)).await?;
    Ok(host.id)
}

/// Give back a lease this side could not write down.
///
/// **Best effort, and loud either way.** The reference goes in the log at
/// `error` whatever happens, because it is the only thing that can release
/// the machine and this is the last moment anything on this side holds it.
///
/// The caller still gets a refusal: the machine was not made, from the point
/// of view of somebody who pressed a button.
async fn unwind(state: &AppState, lease: &Lease, why: ApiError) -> ApiError {
    let reference = &lease.reference;
    match supplier(state) {
        Ok(supplier) => match supplier.release(reference).await {
            Ok(_) => tracing::error!(
                "could not write down lease {reference}, so it was given back: {}",
                why.message
            ),
            Err(e) => tracing::error!(
                "could not write down lease {reference} and could not give it back either \
                 ({e:#}). **This machine is leaked**: it exists, nothing here can name it, \
                 and the reference is in this line.",
            ),
        },
        Err(_) => {
            tracing::error!("lease {reference} was acquired with no supplier to return it to")
        }
    }
    why
}

/// Drop what this machine's address answered with.
///
/// Best effort and never fatal: the machine is already gone at Firetower
/// Cloud, and a release that failed here because of a `known_hosts` line
/// would be a machine the customer has paid to be rid of and cannot be.
///
/// **Only ever called for a machine with a lease.** For one somebody owns,
/// a remembered key is the whole point of remembering it.
async fn forget_the_address(state: &AppState, host: &ft_core::HostId) {
    let Ok(Some(row)) = state.db.host_by_id(host).await else {
        return;
    };
    match crate::fleet::Fleet::transport_for(&row, &state.home, None) {
        Ok(transport) => {
            if let Err(e) = transport.forget_host_key().await {
                tracing::warn!(host = %host, "could not forget a released machine's host key: {e:#}");
            }
        }
        Err(e) => tracing::warn!(host = %host, "no transport to forget a host key with: {e:#}"),
    }
}

/// A name nothing in the fleet is already called.
///
/// The create sheet takes an optional name and this is the fallback for when
/// it was left alone — `cedar`, then `cedar-2`. Host names are unique, and
/// `ensure_host` answers with the *existing* machine when one of that name
/// is already there, so a collision here would hand somebody back a machine
/// they did not rent.
fn unused(base: &str, taken: &[String]) -> String {
    if !taken.iter().any(|t| t == base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|candidate| !taken.iter().any(|t| t == candidate))
        .expect("there is always a free number")
}

/// What to call a machine nobody named.
///
/// **A word, not a part number.** This was the shape code — so a rented
/// machine arrived called `cx33`, and that is the most-rendered string
/// about it: the fleet list, the composer's where-it-runs control, and
/// every workspace header. A customer should not have to learn a
/// provider's part numbers to tell their own machines apart, and they
/// should never have to learn whose hardware it is.
///
/// The constraints, in the order they bind:
///
/// - **It carries no specification.** `4-vcpu` would be a name that becomes
///   a lie, and the size is on the row beside it anyway.
/// - **It never changes.** A name reaches workspace paths and somebody's
///   memory, so it is fixed at the moment the machine is made and nothing
///   recomputes it.
/// - **Two of them are told apart at a glance.** `machine-2` and
///   `machine-3` in a dropdown are worse than the part number was. Distinct
///   words are the cheapest thing that reads instantly.
///
/// The list is the register `invent_password` already uses — ordinary,
/// concrete, unhurried, and nothing whimsical. A person renames it if they
/// want something else, so this is a default and not a decision they are
/// stuck with.
const NAMES: &[&str] = &[
    "amber", "anchor", "beacon", "cedar", "cobalt", "copper", "ember", "harbor", "hollow", "ivory",
    "kestrel", "lantern", "meadow", "onyx", "quarry", "ridge", "river", "saffron", "silver",
    "summit", "thicket", "timber", "velvet", "walnut", "willow",
];

/// One of [`NAMES`], picked at the moment a machine is made.
///
/// Collisions are not this function's problem: [`unused`] turns a second
/// `cedar` into `cedar-2`, which is the same thing it did for a second
/// machine of one size.
fn invent_name() -> &'static str {
    // The low bits of a fresh ULID, which is the randomness this crate
    // already mints identifiers from. A name does not need more than that
    // and a dependency for it would be a dependency for one word.
    let noise = ulid::Ulid::new().0 as usize;
    NAMES[noise % NAMES.len()]
}

/// Every machine name already taken, so a new one does not collide.
async fn existing(state: &AppState) -> ApiResult<Vec<String>> {
    Ok(state
        .db
        .hosts()
        .await?
        .into_iter()
        .map(|h| h.name)
        .collect())
}

/// Where a machine is before Firetower Cloud says where it is.
///
/// **Nothing dials this.** `provision::point_at` replaces it the moment an
/// address arrives, and until then the row is `Unreachable` with a lease on
/// it, which is exactly what the panel draws as *coming up*. An empty host
/// would have failed `settled`'s validation; a real-looking one would have
/// been something the supervisor tried to reach.
fn placeholder() -> ft_core::Compute {
    ft_core::Compute::Server {
        // TEST-NET-3, reserved for documentation — the same range the fake
        // supplier uses, and for the same reason: nothing can mistake it for
        // a machine somebody is paying for.
        host: "203.0.113.0".into(),
        user: None,
        port: None,
        key: ft_core::SshKey::Managed,
        host_key: None,
    }
}

/// Change a rented machine's size.
#[utoipa::path(
    post, path = "/api/v1/machines/{reference}/resize", tag = "machines",
    params(("reference" = String, Path, description = "The lease. Opaque.")),
    request_body = ResizeRental,
    responses(
        (status = 200, body = Lease),
        (status = 400, body = ApiError),
        (status = 404, body = ApiError),
        (status = 502, body = ApiError),
    ),
)]
pub(super) async fn resize_machine(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(reference): Path<LeaseRef>,
    Json(req): Json<ResizeRental>,
) -> ApiResult<Json<Lease>> {
    may_rent(&principal)?;
    let (host, mut lease) = rented(&state, &reference).await?;

    supplier(&state)?
        .resize(&reference, &req.to)
        .await
        .map_err(unreachable)?;

    // The size is this side's to record; what it costs and when it is
    // settled is the catalogue's and Firetower Cloud's.
    lease.shape = req.to;
    state.db.set_host_lease(&host, Some(&lease)).await?;
    Ok(Json(lease))
}

/// The machine this lease is on, and the lease, or a refusal.
///
/// **Scoped to the organisation the request is acting in**, because
/// `Db::hosts` is — a lease reference from another organisation finds
/// nothing here, which is the same answer it would get if the machine had
/// been released. `Acting<AppState>` is what makes that true without this
/// function naming an organisation.
async fn rented(state: &AppState, reference: &LeaseRef) -> ApiResult<(ft_core::HostId, Lease)> {
    state
        .db
        .leased_hosts()
        .await?
        .into_iter()
        .find_map(|h| {
            let lease = h.lease?;
            (lease.reference == *reference).then_some((h.id, lease))
        })
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, copy::NO_SUCH_MACHINE))
}

/// Give a rented machine back.
#[utoipa::path(
    delete, path = "/api/v1/machines/{reference}", tag = "machines",
    params(("reference" = String, Path, description = "The lease. Opaque.")),
    responses(
        (status = 200, body = Released,
         description = "**`outcome` says whether the machine is gone now or at \
                        the end of a term already paid for, and that has to be \
                        shown.** A size sold by the month keeps working, and \
                        keeps being charged for, until the date it carries."),
        (status = 404, body = ApiError),
        (status = 502, body = ApiError),
    ),
)]
pub(super) async fn release_machine(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Path(reference): Path<LeaseRef>,
) -> ApiResult<Json<Released>> {
    may_rent(&principal)?;
    let (host, mut lease) = rented(&state, &reference).await?;

    let outcome = supplier(&state)?
        .release(&reference)
        .await
        .map_err(unreachable)?;

    match outcome {
        // Gone, and the charge stopped with it. Nothing is left to draw, so
        // the row goes the way a removed machine's does.
        ReleaseOutcome::Released => {
            state.fleet.stop_supervising(&host).await;
            // **Do not leave the key behind.** `known_hosts` is keyed by
            // address, the provider recycles addresses constantly, and the
            // snapshot regenerates host keys on first boot — so a memory
            // left here is what refuses the *next* machine that lands on
            // this address as an impersonation. Forgetting on the way out
            // is the half of the fix that stops the problem being created;
            // `provision::point_at` and `fleet::connect` are the halves
            // that cope with one already there.
            forget_the_address(&state, &host).await;
            state.db.delete_host(&host).await?;
        }
        // **Still there, still working, still charged for.** Deleting the
        // row here would take away a machine somebody has paid for to the
        // end of the month, with sessions possibly running on it. It keeps
        // its lease and gains a date, which is what the panel draws.
        ReleaseOutcome::AtEndOfTerm { until } => {
            lease.state = ft_core::lease::LeaseState::Releasing;
            lease.releases_at = Some(until);
            state.db.set_host_lease(&host, Some(&lease)).await?;
        }
    }

    Ok(Json(Released { outcome }))
}

/// The rented-machine routes.
///
/// Merged into the application's router **only when this installation has a
/// supplier** — see the module note, and
/// `api::tests::the_machines_routes_are_absent_without_a_supplier`.
pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_shapes))
        .routes(routes!(rent_machine))
        .routes(routes!(resize_machine))
        .routes(routes!(release_machine))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Firetower Cloud's own words never reach a screen.**
    ///
    /// Every call into the supplier in this module is mapped — `refusal` or
    /// `unreachable` — rather than propagated with `?`. That matters because
    /// `From<anyhow::Error> for ApiError` puts `{e:#}` in the *message*
    /// field, which is what the interface draws: one `?` on a supplier call
    /// would put a sentence written for whoever operates the hosted service
    /// in front of a customer who pressed a button, with Firetower Cloud's
    /// status codes and internals in it.
    ///
    /// Asserted by reading this module rather than by exercising a failure,
    /// because the failure modes are a network and the property is about
    /// every call site at once — including the ones added next year.
    #[test]
    fn no_answer_from_firetower_cloud_is_propagated_to_a_client() {
        let source = include_str!("machines.rs");
        let mut unmapped = Vec::new();
        for (i, line) in source.lines().enumerate() {
            let code = line.trim();
            if code.starts_with("//") || code.starts_with("///") {
                continue;
            }
            // A supplier call that ends in `?` rather than being mapped.
            let calls_out = [
                "catalogue()",
                "acquire(",
                "status(",
                "installed(",
                "resize(",
                "release(",
            ]
            .iter()
            .any(|m| code.contains(m));
            if calls_out && code.ends_with("?;") && !code.contains("map_err") {
                unmapped.push(format!("{}: {code}", i + 1));
            }
        }
        assert!(
            unmapped.is_empty(),
            "a call to Firetower Cloud is propagated with `?`, so its own message \
             becomes the one a customer reads: {unmapped:?}"
        );
    }

    /// **The rent request names a size and nothing else.**
    ///
    /// The acceptance criterion for who gets charged, held as a property of
    /// the schema rather than as a rule somebody remembers. The organisation
    /// billed is read off the principal — `acting_in`, which is a membership
    /// that was checked — and the thing that would quietly undo that is a
    /// field appearing here that a caller could put an organisation in.
    ///
    /// **It fails on any addition, not on a denylist.** A test that refused
    /// `orgId`, `organisation` and `billTo` would refuse the three names
    /// somebody already thought of; this one refuses the fourth. If a field
    /// genuinely belongs on this body, the expected set below is where it is
    /// argued for — in a diff a reviewer reads — rather than somewhere it
    /// would arrive unremarked.
    #[test]
    fn the_rent_request_names_a_size_and_nothing_else() {
        let schema = <RentMachine as utoipa::PartialSchema>::schema();
        let json = serde_json::to_value(&schema).expect("the schema serialises");
        let mut fields: Vec<String> = json["properties"]
            .as_object()
            .expect("an object schema with properties")
            .keys()
            .cloned()
            .collect();
        fields.sort();

        assert_eq!(
            fields,
            ["shape"],
            "a field has been added to the rent request. The organisation \
             billed is the one the request is acting in, read off the \
             principal and never off a body — a field here that could name \
             an organisation, an account or a subscription is one a caller \
             could use to be billed as somebody else. If the new field is \
             genuinely not that, say so here."
        );

        // And the runtime half: a body carrying anything else is refused
        // rather than answered for whoever is signed in.
        let named_another: Result<RentMachine, _> = serde_json::from_value(serde_json::json!({
            "shape": "standard-4x16",
            "orgId": "o_01jf8s7k3n9q2wz4y6b0t5mxdc",
        }));
        assert!(
            named_another.is_err(),
            "a request naming an organisation it is not acting in was accepted"
        );
        // The control, so a `RentMachine` that refused everything would fail
        // this rather than pass it.
        let plain: RentMachine = serde_json::from_value(serde_json::json!({
            "shape": "standard-4x16",
        }))
        .expect("the ordinary body is still a rent request");
        assert_eq!(plain.shape.as_str(), "standard-4x16");
    }

    /// A second machine of the same size does not land on the first one.
    ///
    /// `Db::ensure_host` returns the existing host for a name already in
    /// use, so without this somebody renting two of a size would be handed
    /// back the one they already had — and the second lease would be
    /// attached to it, losing the first.
    #[test]
    fn a_second_machine_of_one_size_gets_its_own_name() {
        assert_eq!(unused("standard-4x16", &[]), "standard-4x16");
        assert_eq!(
            unused("standard-4x16", &["standard-4x16".into()]),
            "standard-4x16-2"
        );
        assert_eq!(
            unused(
                "standard-4x16",
                &["standard-4x16".into(), "standard-4x16-2".into()]
            ),
            "standard-4x16-3"
        );
    }

    /// **The three handlers that spend money still ask [`may_rent`], and
    /// the one that does not spend money asks the other predicate.**
    ///
    /// This is a ratchet rather than a description, and it is written
    /// because the gap it closes was real: **nothing in this suite asserted
    /// any of these four lines**, so deleting `may_rent(&principal)?;` from
    /// `rent_machine` left the build green. That predates the catalogue
    /// change, and splitting one predicate into two is exactly the kind of
    /// edit that widens it — the next person to reach for
    /// `may_read_the_catalogue` is one line away from putting it on a
    /// handler that acquires a machine.
    ///
    /// Textual, in the shape of
    /// `isolation::resolution::the_handlers_that_take_no_organisation_are_named`:
    /// the question is about the source, so the source is what is read. A
    /// test that called the handlers would need a pool, a supplier and a
    /// principal apiece to assert one line each.
    #[test]
    fn the_handlers_that_spend_money_still_ask_may_rent() {
        let whole = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/api/machines.rs"),
        )
        .expect("this module");
        /* **The handlers only, not this module's tests.** The last handler
           in the file would otherwise run to the end of it and swallow the
           assertions below, which name both predicates and would satisfy
           every check about themselves. That is how the first draft of this
           passed over `release_machine`. */
        let body = whole
            .split_once("#[cfg(test)]")
            .map(|(before, _)| before)
            .expect("this module has tests");

        /// The handler's body: from its `async fn` to the next one.
        fn body_of<'a>(src: &'a str, name: &str) -> &'a str {
            let at = src
                .find(&format!("async fn {name}("))
                .unwrap_or_else(|| panic!("{name} is no longer a handler in this module"));
            let rest = &src[at..];
            /* To the next item at column zero, which is the next handler,
               the next `fn`, or whatever follows the last one. */
            let end = rest[1..]
                .match_indices("\n")
                .find(|(i, _)| {
                    let after = &rest[1 + i + 1..];
                    after.starts_with("async fn ")
                        || after.starts_with("pub(super) async fn ")
                        || after.starts_with("fn ")
                        || after.starts_with("/// ")
                })
                .map(|(i, _)| i + 1)
                .unwrap_or(rest.len());
            &rest[..end]
        }

        /* The control: without it, a `body_of` that returned an empty
           string would satisfy every `!contains` below and three quarters
           of this test. */
        assert!(
            body_of(body, "rent_machine").len() > 200,
            "`body_of` is not finding handler bodies, so the assertions \
             below are about empty strings"
        );

        for name in ["rent_machine", "resize_machine", "release_machine"] {
            assert!(
                body_of(body, name).contains("may_rent(&principal)"),
                "{name} no longer asks `may_rent`. It acquires, resizes or \
                 releases a machine, and `may_rent` is what makes that an \
                 administrator's act. `may_read_the_catalogue` is for the \
                 price list and asserts only that somebody is signed in — \
                 it is not a substitute here."
            );
            assert!(
                !body_of(body, name).contains("may_read_the_catalogue("),
                "{name} asks `may_read_the_catalogue`, which only asserts \
                 that somebody is signed in. On cloud that is anybody with \
                 an email address, and this handler spends money."
            );
        }

        /* The other half, so the pair cannot both be satisfied by a module
           where every predicate was deleted. */
        assert!(
            body_of(body, "list_shapes").contains("may_read_the_catalogue(&principal)"),
            "`list_shapes` no longer asks `may_read_the_catalogue`. It is \
             the one handler here that may be read without an organisation, \
             and it is still behind being signed in."
        );
        assert!(
            !body_of(body, "list_shapes").contains("may_rent("),
            "`list_shapes` asks `may_rent` again, which wants an \
             administrator of an organisation — and the onboarding asks \
             what a machine costs before it has made one."
        );
    }
}
