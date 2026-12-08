//! The one place a supplier is chosen, and the one variable that chooses it.
//!
//! **Unset is the answer almost everywhere.** `FIRETOWER_MACHINES` is not a
//! required field, it has no default to override and a Firetower that has
//! never heard of it behaves exactly as it did before this module existed:
//! [`from_env`] answers `None`, [`crate::api::router_for`] mounts nothing,
//! and start-up says nothing at all. That absence is asserted, not trusted —
//! see `api::tests::the_machines_routes_are_absent_without_a_supplier` and
//! `nothing_about_a_missing_supplier_is_logged`, which greps this file too.
//!
//! The variable exists for two installations and no others:
//!
//! - `FIRETOWER_MACHINES=fake` — **local use.** The whole rent flow against
//!   [`FakeSupplier`], with no Firetower Cloud, no Stripe and no provider
//!   anywhere near it. Nothing is made and nothing is charged.
//! - `FIRETOWER_MACHINES=cloud` — a tenant that has been told where its
//!   Firetower Cloud is, which it says in the three `FIRETOWER_CLOUD_*`
//!   variables [`CloudSupplier::from_env`] reads.
//!
//! ## And no third one, which is a rule rather than an omission
//!
//! **A provider's own API never appears in this crate.** This control plane
//! is open source. A driver here would publish which provider is behind a
//! rented machine, its SKUs, and — standing next to the prices — the margin
//! on every tier. Renting is a Firetower Cloud service, and the account,
//! the token and the driver all live on the other side of
//! [`CloudSupplier`], which carries a tenant credential and nothing else.
//!
//! There was briefly a third arm that drove a provider's API directly. It
//! let the owner provision real machines from a laptop before the backend
//! could make any, and it was a useful harness — but it put a provider
//! token inside the open-source binary, and its shape ladder held the
//! supplier's part numbers and the retail price in one `const`. It is gone,
//! and `machines_names_no_provider` fails the build if anything like it
//! returns. Write the harness on the backend side instead.
//!
//! This is not the same question as *connecting a machine you already own*.
//! That is every installation's, self-hosted or not, it is
//! `api::hosts::create_host`, and it has no supplier in it at all.
//! ## Why the fake is wrapped rather than used directly
//!
//! [`FakeSupplier`] hands over an address on the *second* ask, and the
//! provisioning watcher asks every two seconds — so a machine stops saying
//! *coming up* about two seconds after it is asked for, which is faster
//! than the sheet closes. The state most worth looking at is the one
//! nobody can see.
//!
//! [`Paced`] holds the answer back to [`COMING_UP_FOR`] without touching the
//! fake, which stays exactly as the 29 tests around it describe. It is a
//! wrapper in this file rather than a flag on the fake for that reason: the
//! fake's job is to be precise about call counts, and a sleep in it would
//! make every test slower in exchange for nothing.
//!
//! ## What a fake machine cannot do
//!
//! Reach `ready`. The address the fake invents is in TEST-NET-3 and there is
//! no machine on it, so the worker never says hello, [`MachineSupplier::installed`]
//! is never called and the lease stops at `installing` — with the host in
//! *needs setup*, which is exactly where a real machine Firetower cannot ssh
//! to would stop. The lease lifecycle up to that point is real, and resize
//! and release work on it.
//!
//! [`FAKE_ADDRESS_ENV`] is the way past it, for somebody who wants to watch
//! the whole thing: name a machine you already have and Firetower installs a
//! worker on it over ssh, exactly as it would on a rented one. It is off
//! unless it is set, because it is the only setting here that touches a real
//! machine.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use async_trait::async_trait;
use ft_core::lease::{Address, LeaseRef, LeaseState, ReleaseOutcome, Shape, ShapeCode};

use super::{AcquireError, Acquisition, CloudSupplier, FakeSupplier, MachineSupplier};

/// Which supplier this deployment rents from, if any.
pub const MACHINES_ENV: &str = "FIRETOWER_MACHINES";

/// A machine to pretend the fake just made, as `user@host` or `user@host:port`.
///
/// Only read when the fake is on. See the module note for why it is the one
/// setting here with a real machine on the other end of it.
pub const FAKE_ADDRESS_ENV: &str = "FIRETOWER_MACHINES_FAKE_ADDRESS";

/// How long a fake machine says *coming up*.
///
/// Long enough to watch and short enough to sit through. A real one is
/// nearer a minute, and the point of this number is that the state is
/// legible, not that it is accurate.
pub const COMING_UP_FOR: Duration = Duration::from_secs(12);

/// The supplier this deployment was configured with, which is usually none.
///
/// Reads the environment once, at start-up, and is the only caller of
/// [`chosen`] that does. **Silent when [`MACHINES_ENV`] is unset** — see the
/// module note.
pub fn from_env() -> Option<Arc<dyn MachineSupplier>> {
    chosen(
        std::env::var(MACHINES_ENV).ok().as_deref(),
        std::env::var(FAKE_ADDRESS_ENV).ok().as_deref(),
    )
}

/// [`from_env`] with the environment handed in, so a test can ask the
/// question without setting a process-wide variable that every other test in
/// the binary would see.
pub fn chosen(value: Option<&str>, fake_address: Option<&str>) -> Option<Arc<dyn MachineSupplier>> {
    // An empty variable is an unset one. `FIRETOWER_MACHINES=` in a compose
    // file is how somebody turns this off, and reading it as a value would
    // make the off switch an unknown-value warning.
    let value = value.map(str::trim).filter(|value| !value.is_empty())?;

    if value.eq_ignore_ascii_case("fake") {
        let address = fake_address.and_then(parse_address);
        tracing::info!("{}", copy::THE_FAKE_IS_ON);
        if let Some(address) = &address {
            tracing::info!(
                "{}",
                copy::the_fake_hands_over(&address.user, &address.host)
            );
        }
        return Some(Arc::new(Paced::around(
            FakeSupplier::new(),
            COMING_UP_FOR,
            address,
        )));
    }

    if value.eq_ignore_ascii_case("cloud") {
        return match CloudSupplier::from_env() {
            Some(cloud) => Some(Arc::new(cloud)),
            // **Half-configured, and said out loud.** This is the one case
            // in this file worth a warning: somebody asked for renting and
            // did not get it, which is not the ordinary silence an unset
            // variable earns.
            None => {
                tracing::warn!("{}", copy::CLOUD_IS_MISSING_ITS_ADDRESS);
                None
            }
        };
    }

    tracing::warn!("{}", copy::not_a_known_value(value));
    None
}

/// `user@host`, or `user@host:port`.
///
/// Anything else is nothing, because a half-read address is a machine
/// Firetower would try to ssh to and should not.
fn parse_address(raw: &str) -> Option<Address> {
    let (user, rest) = raw.trim().split_once('@')?;
    if user.is_empty() || rest.is_empty() {
        return None;
    }
    // One colon is a port. More than one is an IPv6 literal, where the
    // colons are the address — `root@::1` split on the last one would ssh to
    // a host called `::`.
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => (host, Some(port.parse().ok()?)),
        _ => (rest, None),
    };
    if host.is_empty() {
        return None;
    }
    Some(Address {
        host: host.to_string(),
        port,
        user: user.to_string(),
    })
}

/// A [`FakeSupplier`] that takes a believable amount of time, and can be
/// pointed at a machine that exists.
///
/// Every method delegates. The two it does not delegate *verbatim* are
/// [`MachineSupplier::acquire`], which starts a clock, and
/// [`MachineSupplier::status`], which reads it.
pub struct Paced {
    inner: FakeSupplier,
    coming_up_for: Duration,
    /// Substituted for whatever the fake invented, when set.
    address: Option<Address>,
    asked_at: Mutex<HashMap<String, Instant>>,
}

impl Paced {
    pub fn around(inner: FakeSupplier, coming_up_for: Duration, address: Option<Address>) -> Self {
        Self {
            inner,
            coming_up_for,
            address,
            asked_at: Mutex::new(HashMap::new()),
        }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, HashMap<String, Instant>> {
        self.asked_at
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Whether this lease is still inside its *coming up* window.
    ///
    /// A lease nothing recorded a clock for is not: `release` forgets them,
    /// and a reference this process never acquired is one the fake will
    /// refuse anyway.
    fn still_coming_up(&self, r: &LeaseRef) -> bool {
        self.held()
            .get(r.as_str())
            .is_some_and(|at| at.elapsed() < self.coming_up_for)
    }

    /// The address a caller should see, which is the configured one when
    /// there is one and the fake's invention when there is not.
    fn address_for(&self, invented: Option<Address>) -> Option<Address> {
        match (&self.address, invented) {
            (Some(real), Some(_)) => Some(real.clone()),
            (_, invented) => invented,
        }
    }
}

#[async_trait]
impl MachineSupplier for Paced {
    async fn catalogue(&self) -> Result<Vec<Shape>> {
        self.inner.catalogue().await
    }

    async fn acquire(
        &self,
        shape: &ShapeCode,
        keys: &[String],
    ) -> Result<Acquisition, AcquireError> {
        let opened = self.inner.acquire(shape, keys).await?;
        // After the fake has agreed, so a refusal starts no clock.
        self.held()
            .insert(opened.lease.as_str().to_string(), Instant::now());
        Ok(opened)
    }

    async fn status(&self, r: &LeaseRef) -> Result<Acquisition> {
        let now = self.inner.status(r).await?;

        // Only the two states the window is about. Waiting for stock is a
        // lease that is genuinely not coming up yet, and a failed or
        // released one is past the question: masking either would draw
        // patience over an answer the interface already has. `Requested` is
        // left alone too, because it is already the state being held.
        let inside = matches!(now.state, LeaseState::Provisioning | LeaseState::Installing)
            && self.still_coming_up(r);

        if inside {
            return Ok(Acquisition {
                state: LeaseState::Provisioning,
                address: None,
                ..now
            });
        }

        Ok(Acquisition {
            address: self.address_for(now.address.clone()),
            ..now
        })
    }

    async fn installed(&self, r: &LeaseRef) -> Result<Acquisition> {
        let now = self.inner.installed(r).await?;
        Ok(Acquisition {
            address: self.address_for(now.address.clone()),
            ..now
        })
    }

    async fn resize(&self, r: &LeaseRef, to: &ShapeCode) -> Result<()> {
        self.inner.resize(r, to).await
    }

    async fn release(&self, r: &LeaseRef) -> Result<ReleaseOutcome> {
        let outcome = self.inner.release(r).await?;
        self.held().remove(r.as_str());
        Ok(outcome)
    }
}

/// Every line this file writes to the log, in one place.
///
/// Nobody reading these is a customer — they are read by whoever started the
/// process, at the moment they started it. They are here rather than inline
/// for the reason [`super::copy`] gives: a set that is reviewed as a set.
mod copy {
    /// Said once, when somebody asks for the fake.
    ///
    /// Renting being on is the fact that changed; none of it being real is
    /// the fact that surprises somebody later. Both fit in two sentences,
    /// and the prices matter because the ladder shows them in euros.
    pub const THE_FAKE_IS_ON: &str = "FIRETOWER_MACHINES=fake: renting is on. No machine is \
                                      created, nothing is charged, and the prices shown are \
                                      not real.";

    /// Said when the fake has been pointed at a machine that exists.
    ///
    /// Names it. This is the one setting in the file that reaches a real
    /// host over ssh, and the person reading should see which host before
    /// they press anything.
    pub fn the_fake_hands_over(user: &str, host: &str) -> String {
        format!(
            "Every rented machine will be {user}@{host}. Firetower connects over ssh and \
             installs a worker on it."
        )
    }

    /// Said when `cloud` was asked for and cannot be built.
    ///
    /// The outcome first: somebody who asked for renting has not got it.
    pub const CLOUD_IS_MISSING_ITS_ADDRESS: &str =
        "Renting is off: FIRETOWER_MACHINES=cloud also needs FIRETOWER_CLOUD_URL, \
         FIRETOWER_CLOUD_TENANT and FIRETOWER_CLOUD_TOKEN.";

    /// Said when the variable holds something this build has never heard of.
    pub fn not_a_known_value(value: &str) -> String {
        format!(
            "Renting is off: FIRETOWER_MACHINES={value} is not a value this build knows. It \
             takes fake or cloud."
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(address: Option<&str>) -> Option<Arc<dyn MachineSupplier>> {
        chosen(Some("fake"), address)
    }

    /// **Row 1 of the gate.** No variable, no supplier.
    #[test]
    fn an_installation_that_was_told_nothing_rents_from_nobody() {
        assert!(chosen(None, None).is_none());
        // And an empty one is an unset one, which is how a compose file
        // turns this off without deleting the line.
        assert!(chosen(Some(""), None).is_none());
        assert!(chosen(Some("   "), None).is_none());
    }

    /// A typo does not quietly become a supplier, and does not become one
    /// quietly either — but it still leaves the installation with none.
    #[test]
    fn a_value_this_build_does_not_know_leaves_it_off() {
        assert!(chosen(Some("a-provider"), None).is_none());
        assert!(chosen(Some("fakes"), None).is_none());
    }

    #[test]
    fn asking_for_the_fake_gets_one() {
        assert!(fake(None).is_some());
        // Spelled however it was typed: this is read off a shell line.
        assert!(chosen(Some("FAKE"), None).is_some());
        assert!(chosen(Some(" fake "), None).is_some());
    }

    /// `cloud` with no Firetower Cloud to point at is an installation with
    /// no supplier, not a start-up failure.
    #[test]
    fn asking_for_cloud_without_an_address_leaves_it_off() {
        // The same reasoning as `cloud::tests`: these are read and never
        // written, and this process is one that has none of them.
        for key in [
            "FIRETOWER_CLOUD_URL",
            "FIRETOWER_CLOUD_TENANT",
            "FIRETOWER_CLOUD_TOKEN",
        ] {
            assert!(
                std::env::var(key).is_err(),
                "{key} is set in this test process, so this assertion proves nothing"
            );
        }
        assert!(chosen(Some("cloud"), None).is_none());
    }

    #[tokio::test]
    async fn the_catalogue_answers_through_the_wrapper() {
        let supplier = fake(None).expect("the fake was asked for");
        let shapes = supplier.catalogue().await.expect("a catalogue");
        assert!(
            shapes.iter().any(|s| s.code.as_str() == "standard-4x16"),
            "the shared fixture's shape is not in the catalogue the fake serves"
        );
        assert!(
            shapes.iter().all(|s| s.price_per_month.cents > 0),
            "a shape with no price is one the ladder cannot draw"
        );
    }

    /// **The state the owner wants to look at is the one that was invisible.**
    ///
    /// The fake hands over an address on the second ask and the watcher asks
    /// every two seconds, so without this a machine says *coming up* for
    /// about as long as it takes the sheet to close.
    #[tokio::test]
    async fn a_machine_says_coming_up_until_the_window_is_over() {
        let supplier = Paced::around(FakeSupplier::new(), Duration::from_secs(30), None);
        let shape = ShapeCode::from_stored("standard-4x16");
        let keys = vec!["ssh-ed25519 AAAA test".to_string()];
        let opened = supplier.acquire(&shape, &keys).await.expect("a lease");

        // The fake would have produced an address on this ask. The window
        // has not passed, so nothing sees one.
        for ask in 1..=4 {
            let now = supplier.status(&opened.lease).await.expect("a status");
            assert_eq!(
                now.state,
                LeaseState::Provisioning,
                "ask {ask} left the coming-up window early"
            );
            assert!(now.address.is_none(), "ask {ask} handed over an address");
        }
    }

    /// And a window of nothing is the fake's own behaviour, unchanged — so
    /// the wrapper adds a delay and takes nothing away.
    #[tokio::test]
    async fn a_zero_window_is_the_fake_underneath() {
        let supplier = Paced::around(FakeSupplier::new(), Duration::ZERO, None);
        let shape = ShapeCode::from_stored("standard-4x16");
        let keys = vec!["ssh-ed25519 AAAA test".to_string()];
        let opened = supplier.acquire(&shape, &keys).await.expect("a lease");

        assert_eq!(opened.state, LeaseState::Provisioning);
        assert!(supplier
            .status(&opened.lease)
            .await
            .unwrap()
            .address
            .is_none());
        let second = supplier.status(&opened.lease).await.unwrap();
        assert_eq!(second.state, LeaseState::Installing);
        let address = second.address.expect("the second ask has an address");
        assert!(address.host.starts_with("203.0.113."), "{address:?}");

        // Resize and release still reach the fake. A size it actually
        // stocks: the shared fixture's resize target is `standard-8x32`,
        // which is a body on the wire rather than a row in this catalogue.
        supplier
            .resize(&opened.lease, &ShapeCode::from_stored("dedicated-16x64"))
            .await
            .expect("a resize");
        supplier.release(&opened.lease).await.expect("a release");
    }

    /// Pointed at a machine that exists, the fake hands that one over
    /// instead of the one it invented.
    #[tokio::test]
    async fn a_named_machine_replaces_the_invented_one() {
        let supplier = Paced::around(
            FakeSupplier::new(),
            Duration::ZERO,
            parse_address("ubuntu@10.0.0.4:2222"),
        );
        let shape = ShapeCode::from_stored("standard-4x16");
        let keys = vec!["ssh-ed25519 AAAA test".to_string()];
        let opened = supplier.acquire(&shape, &keys).await.expect("a lease");
        supplier.status(&opened.lease).await.unwrap();
        let address = supplier
            .status(&opened.lease)
            .await
            .unwrap()
            .address
            .expect("an address");
        assert_eq!(address.host, "10.0.0.4");
        assert_eq!(address.port, Some(2222));
        assert_eq!(address.user, "ubuntu");
    }

    /// A half-read address is a machine Firetower would ssh to by accident.
    #[test]
    fn an_address_it_cannot_read_is_no_address() {
        assert_eq!(
            parse_address("firetower@10.0.0.4"),
            Some(Address {
                host: "10.0.0.4".into(),
                port: None,
                user: "firetower".into()
            })
        );
        assert!(parse_address("10.0.0.4").is_none(), "no account");
        assert!(parse_address("@10.0.0.4").is_none(), "an empty account");
        assert!(parse_address("firetower@").is_none(), "no machine");
        assert!(parse_address("firetower@10.0.0.4:ssh").is_none(), "no port");
        assert!(parse_address("   ").is_none());

        // An IPv6 literal is colons all the way down, and the last one is
        // not a port. Split on it and Firetower ssh's to a host called `::`.
        assert_eq!(
            parse_address("firetower@fd00::1"),
            Some(Address {
                host: "fd00::1".into(),
                port: None,
                user: "firetower".into()
            })
        );
    }
}
