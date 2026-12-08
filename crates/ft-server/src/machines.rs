//! Renting a machine from Firetower Cloud, instead of being given one.
//!
//! **`None` is the ordinary case.** `AppState::machines` is an
//! `Option<Arc<dyn MachineSupplier>>` and in every self-hosted installation
//! it is `None`: no configuration field, no default to override, no warning
//! at start-up, and nothing that fails. A Firetower with no supplier behaves
//! exactly as it did before this module existed —
//! `the_machines_routes_are_absent_without_a_supplier` in `api.rs` is that
//! asserted rather than asked for on trust.
//!
//! One variable says otherwise, and setting it is the whole of how a
//! supplier comes to exist: see [`switch`], which is also where the two
//! values it takes are written down. Unset is not a degraded deployment and
//! nothing tells anybody it is unset.
//!
//! That is the opposite of how the other seams in this crate are drawn, and
//! deliberately. A `Transport` is how Firetower reaches a machine, and a
//! Firetower that cannot reach a machine is broken. A supplier is where a
//! machine *came from*, and an installation whose machines all came from
//! somebody's own estate is the normal product.
//!
//! ## What the control plane does, and what it does not hand over
//!
//! Firetower Cloud makes a machine, puts Firetower's public key on it, and
//! answers with an address. **Everything after that is this control plane's
//! own work, unchanged**: connect over ssh, run `install/worker.sh`, register
//! a [`Compute::Server`](ft_core::Compute::Server). That is the same sequence
//! `docs/host-execution.md` describes for a machine somebody adds by hand,
//! and it is deliberately the same code — renting changes who put the key in
//! `authorized_keys` and nothing else.
//!
//! **Firetower Cloud never connects to a machine.** It has no ssh key of its
//! own in the arrangement, only the public halves it was given to inject.
//!
//! ## The two methods that are not in the agreed four
//!
//! The agreed set was `catalogue`, `acquire`, `resize`, `release`, and with
//! only those a lease that answers `provisioning` can never be asked about
//! again — there is nowhere to ask from, so the address never arrives.
//! Neither could [`MachineSupplier::acquire`] have absorbed the asking:
//! acquiring has to return as soon as the lease is open, because
//! [`LeaseState::AwaitingStock`] can last for hours and a call that blocked
//! through it would be a request nobody can answer.
//!
//! So there are two, and **they are two rather than one on purpose.**
//!
//! [`MachineSupplier::status`] is `GET /v1/machines/{ref}`. It is the poll:
//! safe to call on a timer, advances no lease and charges nothing.
//!
//! [`MachineSupplier::installed`] is `POST /v1/machines/{ref}/installed`,
//! and this control plane calls it **exactly once**, when the worker on the
//! machine has said hello over `ft-proto`. It is the only call that moves a
//! lease to [`LeaseState::Ready`] and the only one that starts a charge.
//!
//! An earlier draft had one route, `POST /v1/machines/{ref}/ready`,
//! documented as both *safe to call repeatedly* and *where billing starts*.
//! Those cannot both be true: a client polling it would bill a machine whose
//! worker install had not finished and might never. Splitting it makes
//! polling **structurally incapable** of charging somebody, rather than
//! safe-by-convention — which is the property worth having on the one call
//! in this seam that spends money.

pub mod cloud;
pub mod copy;
pub mod fake;
pub mod permission;
pub mod provision;
pub mod switch;
pub mod wire;

pub use cloud::CloudSupplier;
pub use fake::FakeSupplier;
pub use permission::{Denied, MachinePermission};
pub use switch::from_env;

use anyhow::Result;
use async_trait::async_trait;
use ft_core::lease::{Address, LeaseRef, LeaseState, RegionCode, Shape, ShapeCode};

/// A lease, as this side has just been told about it.
///
/// `address` is `None` until there is something to connect to, which is why
/// [`MachineSupplier::status`] exists and returns the same type: the two
/// calls answer the same question at two moments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acquisition {
    /// Firetower Cloud's handle. Opaque — see [`LeaseRef`].
    pub lease: LeaseRef,
    pub shape: ShapeCode,
    pub region: RegionCode,
    pub state: LeaseState,
    /// Where to connect, once there is somewhere.
    ///
    /// `None` while the machine is being made and while the lease is waiting
    /// for stock. Present from [`LeaseState::Installing`] onwards, which is
    /// the state this control plane puts a lease into by starting to install
    /// a worker on it.
    pub address: Option<Address>,
}

/// Why a machine was not rented.
///
/// **There is no `OutOfStock` variant, on purpose.** Running out of a size is
/// not a failure to acquire: the lease is opened, nothing is charged, and
/// [`Acquisition::state`] comes back [`LeaseState::AwaitingStock`] — a
/// machine that is on its way. An error variant would make the interface draw
/// a failure for the one condition it most needs to draw as patience, and
/// somebody would eventually retry it into a second lease.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcquireError {
    /// Not a size the catalogue offers, or one that has been withdrawn.
    UnknownShape(ShapeCode),
    /// The subscription's machine ceiling is already reached.
    ///
    /// Carries the limit because the only useful thing to say about it is the
    /// number, and this side does not otherwise know it.
    LimitReached { limit: u32 },
    /// Firetower Cloud could not be reached, or answered with something this
    /// build cannot read. **Worth retrying.**
    Unavailable(String),
    /// It answered, and refused. **Not worth retrying** without something
    /// changing — an unpaid subscription, a suspended installation.
    Refused(String),
}

impl std::fmt::Display for AcquireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownShape(shape) => write!(f, "no such machine type: {shape}"),
            Self::LimitReached { limit } => {
                write!(f, "this subscription allows {limit} machines")
            }
            Self::Unavailable(why) => write!(f, "unavailable: {why}"),
            Self::Refused(why) => write!(f, "refused: {why}"),
        }
    }
}

impl std::error::Error for AcquireError {}

/// Where a rented machine comes from.
///
/// One implementation talks to Firetower Cloud over the bodies in [`wire`];
/// [`FakeSupplier`] is the other, and is what every test uses. **Most
/// installations have neither** — see the module note.
#[async_trait]
pub trait MachineSupplier: Send + Sync {
    /// What can be rented, and at what price.
    ///
    /// Read for a screen somebody is choosing from. `Shape::in_stock` is
    /// advisory: stock can go between reading this and asking for a machine,
    /// and an out-of-stock size is still worth offering — asking for one is
    /// how a lease comes to be waiting for it.
    async fn catalogue(&self) -> Result<Vec<Shape>>;

    /// Ask for a machine, and say which keys may get onto it.
    ///
    /// Returns as soon as the lease is open, which is before there is
    /// anything to connect to. [`MachineSupplier::status`] is how the
    /// address arrives.
    ///
    /// **`keys` is not optional and an empty slice is a bug.** They are
    /// whole `authorized_keys` lines, they are put on the machine as the
    /// provider's own key resources, and a machine made without them is one
    /// **nobody can ever reach** — not this control plane, not the customer,
    /// not an operator. It is also unrecoverable: there is no console to
    /// fall back to. The one this side always sends is the installation's
    /// own public key, which is how the worker gets installed at all.
    async fn acquire(
        &self,
        shape: &ShapeCode,
        keys: &[String],
    ) -> Result<Acquisition, AcquireError>;

    /// Where a lease has got to, and its address once it has one.
    ///
    /// **The poll**, and the only one of the six safe to call on a timer:
    /// it advances no lease and charges nothing. `GET /v1/machines/{ref}`.
    async fn status(&self, r: &LeaseRef) -> Result<Acquisition>;

    /// The worker on this machine has said hello. **Call once.**
    ///
    /// `POST /v1/machines/{ref}/installed`, and the only call in this trait
    /// that starts a charge. It belongs at exactly one moment — the
    /// `ft-proto` hello from the machine's own worker — and never on a
    /// timer, never optimistically, and never inside a retry that could
    /// fire twice.
    ///
    /// It is a separate method from [`MachineSupplier::status`] rather than
    /// a flag on it so that polling **cannot** bill somebody, instead of
    /// merely not usually doing so. See the module note for the route this
    /// replaced and why it could not be one call.
    async fn installed(&self, r: &LeaseRef) -> Result<Acquisition>;

    /// Change a rented machine's size.
    ///
    /// What the change costs, and whether it is settled now or on the next
    /// invoice, follows from the size's own term and is **not** this side's
    /// to choose.
    async fn resize(&self, r: &LeaseRef, to: &ShapeCode) -> Result<()>;

    /// Give a machine back.
    ///
    /// The outcome says whether it is gone now or at the end of a term
    /// already paid for, **and that difference has to reach the person who
    /// pressed the button** — see
    /// [`ReleaseOutcome`](ft_core::lease::ReleaseOutcome).
    ///
    /// Safe to call twice: releasing a lease that is already released answers
    /// the same way, because a release that failed halfway through would
    /// otherwise leave a machine nobody can get rid of.
    async fn release(&self, r: &LeaseRef) -> Result<ReleaseOutcome>;
}

pub use ft_core::lease::ReleaseOutcome;

#[cfg(test)]
mod no_provider;

/// Whether a machine's remembered host key may be dropped.
///
/// **This predicate is the whole of the narrowing**, so it lives here and
/// the call sites ask it rather than each writing their own `if` — two
/// copies of a rule like this drift, and the copy that drifts is the one
/// that stops being safe. `fleet::connect` asks it from the host row;
/// `provision::point_at` is narrow by construction, reached only for a host
/// that has a lease.
pub(crate) fn may_forget_host_key(lease: Option<&ft_core::lease::Lease>) -> bool {
    lease.is_some()
}

#[cfg(test)]
mod tests {
    use ft_core::lease::{Lease, LeaseRef, LeaseState, RegionCode, ShapeCode};

    use super::may_forget_host_key as may_forget;

    fn a_lease() -> Lease {
        Lease {
            reference: LeaseRef::from_stored("l_1"),
            shape: ShapeCode::from_stored("standard-4x16"),
            region: RegionCode::from_stored("eu"),
            state: LeaseState::Installing,
            releases_at: None,
        }
    }

    /// **A machine somebody owns keeps its memory, and that is the point.**
    ///
    /// A future reader will see "forget the host key" and be right to be
    /// alarmed. The narrowing is `lease.is_some()` and nothing else: on an
    /// attached machine a changed key is a substitution and the refusal is
    /// the feature.
    ///
    /// The other half — a machine Firetower Cloud made — has no past at an
    /// address it was given a minute ago: whatever answered there before
    /// was a different machine that happened to share an address. Providers
    /// recycle addresses constantly and the snapshot regenerates its host
    /// keys on first boot, which is deliberate, because otherwise every
    /// machine we sell would present the same key and any customer could
    /// impersonate any other.
    #[test]
    fn only_a_machine_we_made_may_forget_what_answered_before() {
        assert!(
            !may_forget(None),
            "an attached machine's host key change is a warning and must keep working"
        );
        assert!(may_forget(Some(&a_lease())));
    }
}
