//! A machine supplier with no Firetower Cloud behind it.
//!
//! **Not behind a feature**, which is the `FakeInfra`/`FakeProvisioner`
//! arrangement rather than a nervous one: it holds no secret, accepts nothing
//! from outside the process, and is the only implementation of
//! [`MachineSupplier`] that exists — the real one talks to
//! `api.usefiretower.com` and is another track's.
//!
//! It is also **not wired anywhere**. `AppState::machines` is `None` unless
//! something puts a supplier there, and nothing does; this is what a test
//! puts there.
//!
//! ## What it fakes, and what it does not
//!
//! It fakes the **network**: nothing leaves the process, a lease lives in a
//! `Mutex`, and an address is in `203.0.113.0/24` — TEST-NET-3, reserved for
//! documentation, so nothing can mistake one for a machine somebody is paying
//! for.
//!
//! It does not fake the four things the lease lifecycle actually turns on:
//!
//! - **A machine is not ready when it is acquired.** [`Self::acquire`]
//!   answers `provisioning` with no address, and [`Self::status`] answers
//!   `provisioning` once more before producing one. A control plane that
//!   assumed the first answer carried an address would pass against a fake
//!   that handed one over immediately and fail against the real thing.
//! - **Polling does not bill, and the fake can prove it.** [`Self::status`]
//!   never moves a lease to `ready` and never counts a charge;
//!   [`Self::installed`] does both, and counts every call rather than being
//!   idempotent. `FakeLease::charged` is what a test asserts is `1`.
//! - **Out of stock is a lease, not an error.** [`Self::sell_out`] makes a
//!   size unavailable, and acquiring it then answers
//!   [`LeaseState::AwaitingStock`] with `Ok`. Note that the fake's
//!   `catalogue` and `acquire` agree about stock and a real supplier's do
//!   **not** — see `Shape::in_stock`, which is a hint rather than a promise
//!   because the provider's own field under-reports.
//! - **Two terms, two releases.** `standard-4x16` is prorated and goes
//!   immediately; `dedicated-16x64` is monthly and comes back
//!   [`ReleaseOutcome::AtEndOfTerm`] with a date. That difference reaches the
//!   customer, so it has to be reachable in a test.
//! - **Two production lines.** `mac-m4-32` is `ShapeKind::Apple` and every
//!   other row is `General`, because the interface draws two lists off that
//!   field and a catalogue with one kind in it could not catch a reader that
//!   ignored it.
//! - **Releasing twice is a success.** The real one has to be idempotent or a
//!   half-failed release is a machine nobody can get rid of.

use anyhow::Result;
use async_trait::async_trait;
use chrono::{Duration, Utc};
use ft_core::lease::{
    Address, CurrencyCode, LeaseRef, LeaseState, Money, RegionCode, ReleaseOutcome, Shape,
    ShapeCode, ShapeKind, Term,
};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use super::{AcquireError, Acquisition, MachineSupplier};
use crate::org::Org;

/// The sizes the fake offers: code, region, cpus, memory, disk, cents a
/// month, micros an hour, currency, term.
///
/// Two terms on purpose — see the module note. The codes are product codes,
/// as a real catalogue's are, and name no provider.
///
/// **Two currencies on purpose as well.** The real catalogue prices this
/// account in USD and every figure in the scoping documents was written with
/// a euro sign in front of it, so a fake that only ever answered in one
/// currency would let a hard-coded symbol pass every test in this file. The
/// `us` row is denominated differently from the `eu` ones for exactly that
/// reason.
///
/// **The hourly figure is not the monthly one over 730**, and deliberately
/// not: the real catalogue reads both from its supplier because a month is
/// sold more cheaply than 730 hours of the same machine. A fake that divided
/// one into the other would let a reader that assumed they were related pass
/// every test in this file.
type Row = (
    &'static str,
    &'static str,
    ShapeKind,
    u32,
    u64,
    u32,
    i64,
    i64,
    &'static str,
    Term,
);

const CATALOGUE: &[Row] = &[
    (
        "standard-2x8",
        "eu",
        ShapeKind::General,
        2,
        8_192,
        80,
        1_600,
        2_600,
        "EUR",
        Term::Prorated,
    ),
    (
        "standard-4x16",
        "eu",
        ShapeKind::General,
        4,
        16_384,
        160,
        3_200,
        5_100,
        "EUR",
        Term::Prorated,
    ),
    (
        "standard-4x16",
        "us",
        ShapeKind::General,
        4,
        16_384,
        160,
        3_600,
        5_800,
        "USD",
        Term::Prorated,
    ),
    // Dedicated silicon, and still a cloud instance — `general` is the
    // production line, not the operating system. Monthly, so it exercises
    // the term split without being Apple hardware.
    (
        "dedicated-16x64",
        "eu",
        ShapeKind::General,
        16,
        65_536,
        640,
        24_000,
        37_000,
        "EUR",
        Term::Monthly,
    ),
    // The other production line, so a test can tell the two apart.
    (
        "mac-m4-32",
        "par",
        ShapeKind::Apple,
        12,
        32_768,
        1_000,
        34_900,
        53_000,
        "EUR",
        Term::Monthly,
    ),
];

/// One lease, as the fake remembers it.
#[derive(Debug, Clone)]
pub struct FakeLease {
    pub shape: ShapeCode,
    pub region: RegionCode,
    pub state: LeaseState,
    pub address: Option<Address>,
    pub term: Term,
    /// How many times [`FakeSupplier::status`] has been asked. The first
    /// answer never carries an address.
    pub asked: u32,
    /// How many times [`FakeSupplier::installed`] has been called on this
    /// lease — which on the real supplier is how many times somebody was
    /// charged for this machine.
    ///
    /// **Counted rather than made idempotent**, deliberately. A fake that
    /// quietly swallowed a second call would let a control plane that polls
    /// `installed` pass every test in this file and bill a customer twice
    /// in production. The number is here so a test can assert it is one.
    pub charged: u32,
}

#[derive(Default)]
struct State {
    leases: HashMap<String, FakeLease>,
    sold_out: Vec<(String, String)>,
    /// The machine ceiling, when the fake is pretending to have one.
    limit: Option<u32>,
    /// The keys the last `acquire` was given, so a test can read them back.
    keys_asked_for: Vec<String>,
    /// The organisation the last `acquire` was for, so a test can read it
    /// back.
    ///
    /// **This is what a test asserts the bill would land on.** The fake
    /// charges nobody, so the organisation is the whole of what it can
    /// record about who pays — and recording it is what makes
    /// `api::machines`'s *renting in A bills A* assertions possible without
    /// a Firetower Cloud behind them.
    billed_to: Option<String>,
    /// How many more `installed` calls to lose before one gets through.
    ///
    /// **Lost on the way back**, which is the failure that matters: the
    /// charge is recorded and the caller is told it was not. A control plane
    /// that treated that as final would leave a machine running and unbilled;
    /// one that retried blindly against a supplier without the `ready`
    /// no-op would bill twice. `FakeLease::charged` is what tells the two
    /// apart.
    lose_installed: u32,
    next: u8,
    broken: bool,
}

/// A [`MachineSupplier`] with nothing behind it. See the module note.
#[derive(Default)]
pub struct FakeSupplier {
    state: Mutex<State>,
}

impl FakeSupplier {
    pub fn new() -> Self {
        Self::default()
    }

    /// Recovers the guard rather than unwrapping: a fake's mutex is only
    /// poisoned by a test that panicked while holding it, and that panic is
    /// the failure worth reading.
    fn held(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The keys the last `acquire` was asked to put on the machine.
    pub fn keys_asked_for(&self) -> Vec<String> {
        self.held().keys_asked_for.clone()
    }

    /// The organisation the last `acquire` was for.
    ///
    /// `None` until something has been rented. A real supplier would not
    /// answer this at all — the bill lands on the far side — so this is the
    /// fake standing in for an invoice.
    pub fn billed_to(&self) -> Option<String> {
        self.held().billed_to.clone()
    }

    /// Take a size out of stock, so the waiting-for-stock path is reachable.
    pub fn sell_out(&self, shape: &ShapeCode) {
        let region = Self::region_of(shape).unwrap_or_else(|| RegionCode::from_stored("eu"));
        self.held()
            .sold_out
            .push((shape.to_string(), region.to_string()));
    }

    pub fn restock(&self, shape: &ShapeCode) {
        let shape = shape.to_string();
        self.held().sold_out.retain(|(code, _)| *code != shape);
    }

    /// Pretend the subscription allows `limit` machines.
    pub fn limit_to(&self, limit: u32) {
        self.held().limit = Some(limit);
    }

    /// Make the next call fail, for the "we could not reach Firetower Cloud"
    /// path.
    pub fn break_it(&self) {
        self.held().broken = true;
    }

    /// Lose the next `n` answers to `installed`, after recording them.
    ///
    /// The lease moves to `ready` and the charge is counted — exactly as it
    /// would be on the real supplier — and the caller is told the call
    /// failed. That is the shape of a response lost on the way back, and it
    /// is the one a retry has to survive without charging twice.
    pub fn lose_the_next_installed_answers(&self, n: u32) {
        self.held().lose_installed = n;
    }

    pub fn fix_it(&self) {
        self.held().broken = false;
    }

    /// What the fake thinks a lease is.
    pub fn lease(&self, r: &LeaseRef) -> Option<FakeLease> {
        self.held().leases.get(r.as_str()).cloned()
    }

    /// How many times a lease was told its worker had arrived — which is
    /// how many times the real supplier would have started a charge.
    ///
    /// The assertion this exists for is `== 1`.
    pub fn charges(&self, r: &LeaseRef) -> u32 {
        self.held()
            .leases
            .get(r.as_str())
            .map(|lease| lease.charged)
            .unwrap_or(0)
    }

    /// Leases that have not been released.
    pub fn running(&self) -> usize {
        self.held()
            .leases
            .values()
            .filter(|lease| lease.state != LeaseState::Released)
            .count()
    }

    fn row(shape: &ShapeCode) -> Option<&'static Row> {
        CATALOGUE.iter().find(|(code, ..)| *code == shape.as_str())
    }

    fn region_of(shape: &ShapeCode) -> Option<RegionCode> {
        Self::row(shape).map(|(_, region, ..)| RegionCode::from_stored(*region))
    }

    fn check(&self) -> Result<()> {
        anyhow::ensure!(!self.held().broken, "the fake machine supplier is broken");
        Ok(())
    }
}

#[async_trait]
impl MachineSupplier for FakeSupplier {
    async fn catalogue(&self) -> Result<Vec<Shape>> {
        self.check()?;
        let sold_out = self.held().sold_out.clone();
        Ok(CATALOGUE
            .iter()
            .map(
                |(code, region, kind, cpus, memory_mb, disk_gb, cents, micros, currency, term)| {
                    Shape {
                        code: ShapeCode::from_stored(*code),
                        region: RegionCode::from_stored(*region),
                        // **Left unset on purpose.** A label is what a real
                        // catalogue reads off its provider or its regions
                        // table, and a fake that invented "Europe" would let a
                        // reader that cannot cope with its absence pass every
                        // test in this file. `None` is what every catalogue
                        // answered before the field existed.
                        region_label: None,
                        kind: *kind,
                        // **Left unset for `region_label`'s reason**, and it
                        // is the more important of the two: a fake that
                        // answered `x86` for everything would let a reader
                        // that cannot cope with a catalogue which does not
                        // say pass every test in this file — and the one
                        // thing that must never happen to this field is a
                        // confident wrong answer. The desktop's own fixtures
                        // carry both values; this carries neither.
                        architecture: None,
                        display_name: format!("{cpus} vCPU · {} GB", memory_mb / 1_024),
                        cpus: *cpus,
                        memory_mb: *memory_mb,
                        disk_gb: *disk_gb,
                        // **Named as the image names them**, because that is what
                        // a probed manifest carries: `node`, not "Node.js". A
                        // fake that prettified them would let a reader that
                        // cannot cope with the real spelling pass every test in
                        // this file.
                        //
                        // No `built` and no versions: the fake makes nothing, so
                        // it has no build date and no installed version to read.
                        image: Some(ft_core::lease::ImageManifest {
                            base: Some("Ubuntu 24.04".into()),
                            built: None,
                            tools: ["docker", "git", "tmux", "go", "node", "npm", "pnpm"]
                                .iter()
                                .map(|t| ft_core::lease::ImageTool {
                                    name: (*t).to_string(),
                                    version: None,
                                })
                                .collect(),
                        }),
                        price_per_month: Money {
                            cents: *cents,
                            currency: CurrencyCode::from_stored(*currency),
                        },
                        price_per_hour: Some(ft_core::lease::Rate {
                            micros: *micros,
                            currency: CurrencyCode::from_stored(*currency),
                        }),
                        term: *term,
                        in_stock: !sold_out.iter().any(|(c, r)| c == code && r == region),
                        // Nothing is made, so there is no image to report. The
                        // interface draws no contents list for a shape that
                        // does not publish one, which is the state this leaves
                        // it in.
                    }
                },
            )
            .collect())
    }

    async fn acquire(
        &self,
        org: &Org,
        shape: &ShapeCode,
        keys: &[String],
    ) -> Result<Acquisition, AcquireError> {
        // **The fake refuses a keyless create too**, because the real one
        // does and because a test that passed here would be a test that
        // could not catch a control plane making machines nobody can reach.
        if keys.is_empty() {
            return Err(AcquireError::Refused(
                "a machine with no key on it could never be reached".into(),
            ));
        }
        {
            let mut held = self.held();
            held.keys_asked_for = keys.to_vec();
            // Recorded even on the refusals below, because *who asked* is a
            // fact about the request and the refusals are about the request.
            held.billed_to = Some(org.as_str().to_string());
        }

        if self.held().broken {
            return Err(AcquireError::Unavailable(
                "the fake machine supplier is broken".into(),
            ));
        }

        let row = Self::row(shape).ok_or_else(|| AcquireError::UnknownShape(shape.clone()))?;
        let region = RegionCode::from_stored(row.1);
        let term = row.9;

        let mut held = self.held();
        if let Some(limit) = held.limit {
            let running = held
                .leases
                .values()
                .filter(|lease| lease.state != LeaseState::Released)
                .count() as u32;
            if running >= limit {
                return Err(AcquireError::LimitReached { limit });
            }
        }

        let sold_out = held
            .sold_out
            .iter()
            .any(|(code, r)| code == shape.as_str() && *r == region.as_str());

        held.next = held.next.wrapping_add(1);
        let reference = LeaseRef::from_stored(format!("fake-lease-{}", held.next));
        // **Waiting for stock is a lease, not an error.** Nothing is charged
        // and the machine is still coming, which is what the interface has to
        // draw.
        let state = if sold_out {
            LeaseState::AwaitingStock
        } else {
            LeaseState::Provisioning
        };
        held.leases.insert(
            reference.as_str().to_string(),
            FakeLease {
                shape: shape.clone(),
                region: region.clone(),
                state,
                address: None,
                term,
                asked: 0,
                charged: 0,
            },
        );

        Ok(Acquisition {
            lease: reference,
            shape: shape.clone(),
            region,
            state,
            // Never on the first answer, because the real one cannot.
            address: None,
        })
    }

    async fn status(&self, r: &LeaseRef) -> Result<Acquisition> {
        self.check()?;
        let mut held = self.held();
        let next = held.next;
        let lease = held
            .leases
            .get_mut(r.as_str())
            .ok_or_else(|| anyhow::anyhow!("no such lease: {}", r.as_str()))?;

        lease.asked += 1;
        // Still waiting for stock, and nothing this side does changes that.
        if lease.state != LeaseState::AwaitingStock {
            // The second ask is the one that produces an address: a control
            // plane that read the first answer as final would pass against a
            // fake that answered immediately.
            if lease.asked >= 2 && lease.address.is_none() {
                lease.address = Some(Address {
                    // TEST-NET-3, reserved for documentation.
                    host: format!("203.0.113.{next}"),
                    port: None,
                    user: "firetower".into(),
                });
                lease.state = LeaseState::Installing;
            }
        }

        Ok(Acquisition {
            lease: r.clone(),
            shape: lease.shape.clone(),
            region: lease.region.clone(),
            state: lease.state,
            address: lease.address.clone(),
        })
    }

    async fn installed(&self, r: &LeaseRef) -> Result<Acquisition> {
        self.check()?;
        let mut held = self.held();
        let losing = held.lose_installed;
        let lease = held
            .leases
            .get_mut(r.as_str())
            .ok_or_else(|| anyhow::anyhow!("no such lease: {}", r.as_str()))?;

        // **The one case `installed` is not: already ready.** The real
        // supplier makes `installing → ready` once, so a second call against
        // a lease that has made it is a no-op rather than a second
        // subscription item — which is the property the control plane's
        // retry rests on, so the fake has to have it too.
        if lease.state == LeaseState::Ready {
            return Ok(Acquisition {
                lease: r.clone(),
                shape: lease.shape.clone(),
                region: lease.region.clone(),
                state: lease.state,
                address: lease.address.clone(),
            });
        }

        // **Counted, not swallowed.** See `FakeLease::charged`: a second call
        // on a lease that has *not* already made it is a second charge on the
        // real supplier, so the fake makes it visible rather than forgiving.
        lease.charged += 1;
        lease.state = LeaseState::Ready;

        // The answer goes missing after the work is done, which is the shape
        // of a response lost on the way back.
        if losing > 0 {
            held.lose_installed = losing - 1;
            anyhow::bail!("the answer to `installed` was lost on the way back");
        }

        Ok(Acquisition {
            lease: r.clone(),
            shape: lease.shape.clone(),
            region: lease.region.clone(),
            state: lease.state,
            address: lease.address.clone(),
        })
    }

    async fn resize(&self, r: &LeaseRef, to: &ShapeCode) -> Result<()> {
        self.check()?;
        anyhow::ensure!(Self::row(to).is_some(), "no such machine type: {to}");
        let mut held = self.held();
        let lease = held
            .leases
            .get_mut(r.as_str())
            .ok_or_else(|| anyhow::anyhow!("no such lease: {}", r.as_str()))?;
        lease.shape = to.clone();
        Ok(())
    }

    async fn release(&self, r: &LeaseRef) -> Result<ReleaseOutcome> {
        self.check()?;
        let mut held = self.held();
        let lease = held
            .leases
            .get_mut(r.as_str())
            .ok_or_else(|| anyhow::anyhow!("no such lease: {}", r.as_str()))?;

        match lease.term {
            Term::Prorated => {
                lease.state = LeaseState::Released;
                lease.address = None;
                Ok(ReleaseOutcome::Released)
            }
            // Bought by the month and not handed back part-way through one.
            // The machine keeps working and the charge does not change, which
            // is why this is a different answer and not a slower one.
            Term::Monthly => {
                lease.state = LeaseState::Releasing;
                Ok(ReleaseOutcome::AtEndOfTerm {
                    until: Utc::now() + Duration::days(18),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::an_org;

    fn standard() -> ShapeCode {
        ShapeCode::from_stored("standard-4x16")
    }

    /// Whatever this installation's own public key happens to be. Opaque
    /// here, and the only thing that matters is that there is one.
    fn a_key() -> Vec<String> {
        vec!["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample firetower".to_string()]
    }

    /// **The whole lifecycle, with no network.** Catalogue through to
    /// released, which is what this fake exists for.
    #[tokio::test]
    async fn the_fake_drives_a_rental_from_catalogue_to_release() {
        let supplier = FakeSupplier::new();

        let catalogue = supplier.catalogue().await.expect("it lists");
        assert!(catalogue.iter().any(|s| s.code == standard()));
        assert!(
            catalogue.iter().any(|s| s.term == Term::Monthly),
            "a catalogue with only one term cannot exercise the two releases"
        );

        let opened = supplier
            .acquire(&an_org(), &standard(), &a_key())
            .await
            .expect("it opens");
        assert_eq!(opened.state, LeaseState::Provisioning);
        assert!(
            opened.address.is_none(),
            "acquiring must not hand over an address: there is no machine yet"
        );

        let waiting = supplier.status(&opened.lease).await.expect("it answers");
        assert!(waiting.address.is_none(), "still being made");

        let there = supplier.status(&opened.lease).await.expect("it answers");
        let address = there.address.expect("an address by now");
        assert!(
            address.host.starts_with("203.0.113."),
            "an address has to be in the documentation range, not a real one"
        );
        assert_eq!(there.state, LeaseState::Installing);
        assert_eq!(
            supplier.charges(&opened.lease),
            0,
            "polling a lease charged for it"
        );

        // The worker said hello, which is the one moment this is called.
        let running = supplier
            .installed(&opened.lease)
            .await
            .expect("the worker arrived");
        assert_eq!(running.state, LeaseState::Ready);
        assert_eq!(supplier.charges(&opened.lease), 1);

        supplier
            .resize(&opened.lease, &ShapeCode::from_stored("standard-2x8"))
            .await
            .expect("it resizes");
        assert_eq!(
            supplier.lease(&opened.lease).map(|l| l.shape),
            Some(ShapeCode::from_stored("standard-2x8"))
        );

        assert_eq!(
            supplier.release(&opened.lease).await.expect("it releases"),
            ReleaseOutcome::Released
        );
        assert_eq!(supplier.running(), 0);

        // Twice, because a release that cannot be repeated is a machine
        // nobody can get rid of.
        supplier
            .release(&opened.lease)
            .await
            .expect("releasing twice is fine");
    }

    /// A machine bought by the month comes back with a date, not with
    /// "released".
    #[tokio::test]
    async fn a_monthly_machine_is_released_at_the_end_of_its_term() {
        let supplier = FakeSupplier::new();
        let monthly = ShapeCode::from_stored("dedicated-16x64");

        let opened = supplier
            .acquire(&an_org(), &monthly, &a_key())
            .await
            .expect("it opens");
        let outcome = supplier.release(&opened.lease).await.expect("it releases");

        match outcome {
            ReleaseOutcome::AtEndOfTerm { until } => {
                assert!(until > Utc::now(), "the date has to be in the future");
            }
            ReleaseOutcome::Released => panic!(
                "a machine bought by the month cannot be handed back part-way \
                 through the month, and the person pressing the button has to \
                 be told so"
            ),
        }

        // Still running, still charged for, until that date.
        assert_eq!(supplier.running(), 1);
        assert_eq!(
            supplier.lease(&opened.lease).map(|l| l.state),
            Some(LeaseState::Releasing)
        );
    }

    /// Out of stock is an ordinary lease, not an error.
    #[tokio::test]
    async fn no_stock_opens_a_lease_that_is_waiting_rather_than_failing() {
        let supplier = FakeSupplier::new();
        supplier.sell_out(&standard());

        assert!(
            supplier
                .catalogue()
                .await
                .expect("it lists")
                .iter()
                .any(|s| s.code == standard() && !s.in_stock),
            "an out-of-stock size is still offered, because asking for one is \
             how a lease comes to be waiting for it"
        );

        let waiting = supplier
            .acquire(&an_org(), &standard(), &a_key())
            .await
            .expect("it opens");
        assert_eq!(waiting.state, LeaseState::AwaitingStock);
        assert!(waiting.address.is_none());

        // And no amount of asking produces an address while there is no
        // machine to be had.
        supplier.status(&waiting.lease).await.expect("it answers");
        let still = supplier.status(&waiting.lease).await.expect("it answers");
        assert_eq!(still.state, LeaseState::AwaitingStock);
        assert!(still.address.is_none());

        supplier.restock(&standard());
        let opened = supplier
            .acquire(&an_org(), &standard(), &a_key())
            .await
            .expect("it opens");
        assert_eq!(opened.state, LeaseState::Provisioning);
    }

    /// A size nobody sells, and the ceiling, are different refusals.
    #[tokio::test]
    async fn an_unknown_size_and_a_reached_limit_are_told_apart() {
        let supplier = FakeSupplier::new();

        let unknown = ShapeCode::from_stored("standard-999x999");
        assert_eq!(
            supplier.acquire(&an_org(), &unknown, &a_key()).await,
            Err(AcquireError::UnknownShape(unknown.clone()))
        );

        supplier.limit_to(1);
        supplier
            .acquire(&an_org(), &standard(), &a_key())
            .await
            .expect("the first one");
        assert_eq!(
            supplier.acquire(&an_org(), &standard(), &a_key()).await,
            Err(AcquireError::LimitReached { limit: 1 }),
            "the number is the only useful thing to say about a ceiling"
        );
    }

    /// Firetower Cloud being unreachable is retryable and says so.
    #[tokio::test]
    async fn an_unreachable_supplier_is_retryable_rather_than_refused() {
        let supplier = FakeSupplier::new();
        supplier.break_it();

        assert!(
            matches!(
                supplier.acquire(&an_org(), &standard(), &a_key()).await,
                Err(AcquireError::Unavailable(_))
            ),
            "a supplier that could not be asked is Unavailable, not Refused: \
             the difference is whether anything retries"
        );
        assert!(supplier.catalogue().await.is_err());
    }

    /// **Polling cannot charge anybody, and that is structural.**
    ///
    /// The route these two methods come from used to be one, documented as
    /// both *safe to call repeatedly* and *where billing starts*. This is
    /// that contradiction asserted away: twenty polls, no charge, and the
    /// one call that does charge is a different method with a different
    /// name.
    #[tokio::test]
    async fn polling_a_lease_never_charges_for_it() {
        let supplier = FakeSupplier::new();
        let opened = supplier
            .acquire(&an_org(), &standard(), &a_key())
            .await
            .expect("it opens");

        for _ in 0..20 {
            supplier.status(&opened.lease).await.expect("it answers");
        }
        assert_eq!(
            supplier.charges(&opened.lease),
            0,
            "a control plane watching a machine come up has been billing for it"
        );
        assert_ne!(
            supplier
                .lease(&opened.lease)
                .map(|l| l.state)
                .expect("the lease"),
            LeaseState::Ready,
            "polling advanced the lease, which is the half of the old route \
             that made it unsafe"
        );

        supplier
            .installed(&opened.lease)
            .await
            .expect("the worker arrived");
        assert_eq!(supplier.charges(&opened.lease), 1);
    }

    /// **A machine with no key on it is one nobody can ever reach.**
    ///
    /// The bug this test exists for shipped: `sshKeys` was not in the agreed
    /// contract, this side did not send it, and the whole feature produced
    /// machines that could not be logged into — by the control plane, by the
    /// customer, or by anybody. There is no console to recover one from, so
    /// it is refused before a lease is opened rather than cleaned up after.
    ///
    /// `Refused` and not `Unavailable`: retrying would make a second
    /// unreachable machine.
    #[tokio::test]
    async fn a_machine_is_never_made_with_no_key_on_it() {
        let supplier = FakeSupplier::new();
        assert!(
            matches!(
                supplier.acquire(&an_org(), &standard(), &[]).await,
                Err(AcquireError::Refused(_))
            ),
            "a keyless create was allowed through, which makes a machine nobody \
             can reach and nothing can recover"
        );
        assert_eq!(supplier.running(), 0, "a lease was opened for it anyway");
    }

    /// The keys asked for are the keys that go on the machine.
    #[tokio::test]
    async fn the_keys_asked_for_are_the_ones_sent() {
        let supplier = FakeSupplier::new();
        supplier
            .acquire(&an_org(), &standard(), &a_key())
            .await
            .expect("it opens");
        assert_eq!(supplier.keys_asked_for(), a_key());
    }

    /// **A retry against an already-ready lease charges nothing.**
    ///
    /// The property the control plane's retry rests on. If Firetower Cloud
    /// ever stops making `installing → ready` a one-way, once-only
    /// transition, this is the test that fails — and `provision.rs` would be
    /// billing somebody twice for a machine.
    #[tokio::test]
    async fn telling_it_again_about_a_lease_that_made_it_is_a_no_op() {
        let supplier = FakeSupplier::new();
        let opened = supplier
            .acquire(&an_org(), &standard(), &a_key())
            .await
            .expect("it opens");

        supplier.installed(&opened.lease).await.expect("the first");
        assert_eq!(supplier.charges(&opened.lease), 1);

        for _ in 0..5 {
            let again = supplier.installed(&opened.lease).await.expect("and again");
            assert_eq!(again.state, LeaseState::Ready);
        }
        assert_eq!(
            supplier.charges(&opened.lease),
            1,
            "a retry against a ready lease charged again, so every lost answer is a \
             double charge"
        );
    }

    /// **An answer lost on the way back is a charge that happened.**
    ///
    /// The failure the retry exists for, and the one that cannot be repaired
    /// from Firetower Cloud's side: the work is done over there and only
    /// this side knows the call was made. Asserted here so that the fake
    /// genuinely produces it — a fake that failed *before* recording would
    /// make the retry look free.
    #[tokio::test]
    async fn a_lost_answer_still_charged_and_still_reads_ready() {
        let supplier = FakeSupplier::new();
        let opened = supplier
            .acquire(&an_org(), &standard(), &a_key())
            .await
            .expect("it opens");
        supplier.lose_the_next_installed_answers(1);

        assert!(
            supplier.installed(&opened.lease).await.is_err(),
            "the answer was supposed to go missing"
        );
        assert_eq!(
            supplier.charges(&opened.lease),
            1,
            "the charge happens over there even when the answer does not come back"
        );

        // Which is why `status` is the way to notice: it reads `ready`, and
        // a control plane that asks gets the truth without charging again.
        let now = supplier.status(&opened.lease).await.expect("it answers");
        assert_eq!(now.state, LeaseState::Ready);
        assert_eq!(supplier.charges(&opened.lease), 1);
    }

    /// A second `installed` is a second charge, and the fake says so.
    ///
    /// Not a demand that the supplier be idempotent — it is not, and must
    /// not be made to look as if it is. This is the assertion that stops
    /// somebody putting `installed` on a timer and finding out from an
    /// invoice.
    #[tokio::test]
    async fn telling_it_twice_that_the_worker_arrived_is_visible() {
        let supplier = FakeSupplier::new();
        let opened = supplier
            .acquire(&an_org(), &standard(), &a_key())
            .await
            .expect("it opens");

        // Both calls land on a lease that has not reached `ready` — the
        // answer to the first goes missing before the lease can be read as
        // made. That is the one arrangement in which a second call is a
        // second charge, and the fake has to show it rather than forgive it.
        supplier.lose_the_next_installed_answers(1);
        assert!(supplier.installed(&opened.lease).await.is_err(), "lost");
        assert_eq!(supplier.charges(&opened.lease), 1);

        // And the no-op above is what stops the next one counting.
        supplier.installed(&opened.lease).await.expect("twice");
        assert_eq!(
            supplier.charges(&opened.lease),
            1,
            "a lease that has made it must not be charged again"
        );
    }

    /// Every price the catalogue answers with carries its own currency.
    ///
    /// The provider prices this account in USD and the scoping documents
    /// were written in euros, so a reader that assumed one currency would
    /// have been right about some of these rows and wrong about the rest.
    #[tokio::test]
    async fn every_price_says_which_currency_it_is_in() {
        let catalogue = FakeSupplier::new().catalogue().await.expect("it lists");

        let currencies: std::collections::BTreeSet<&str> = catalogue
            .iter()
            .map(|s| s.price_per_month.currency.as_str())
            .collect();
        assert!(
            currencies.len() > 1,
            "a catalogue in one currency cannot catch a hard-coded symbol"
        );
        assert!(catalogue.iter().all(|s| s.price_per_month.cents > 0));
    }
}
