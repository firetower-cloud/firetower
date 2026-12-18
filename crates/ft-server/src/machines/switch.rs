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
//! - `FIRETOWER_MACHINES=cloud` — a deployment that has been told where its
//!   Firetower Cloud is ([`CloudSupplier::where_it_is`]) **and holds a
//!   credential for it**. The address and the installation id are read from
//!   the environment because neither is a secret; the credential is read
//!   from the vault, because it is.
//!
//! ## And the one deployment that can never be issued a credential
//!
//! `FIRETOWER_MACHINES=cloud` used to mean *and holds an `ftc_`*, full stop.
//! It cannot mean only that, because Firetower Cloud's own control plane —
//! `cloud.usefiretower.com` — can never hold one: the route that issues an
//! `ftc_` authenticates a Firebase user and resolves an installation that
//! account owns, and nobody bought this deployment.
//!
//! So [`cloud`] falls back, in that order and no other: **an `ftc_` if there
//! is one**, and otherwise the credential this deployment already holds for
//! Firetower Cloud — [`crate::billing::cloud::TOKEN_ENV`], the one that
//! sells an organisation. Same service, same direction, same header; the far
//! side binds it to one installation of its own and refuses every other.
//! [`super::cloud`] carries that argument and `backend`'s `installation.rs`
//! carries the whole of it.
//!
//! **The order is the whole of the no-regression claim.** An installation
//! that holds an `ftc_` reaches the vault arm and never looks at the second,
//! so nothing about a bought installation changes — and an installation that
//! holds neither is off, loudly, exactly as it was.
//!
//! ## The credential is not a variable any more
//!
//! `FIRETOWER_CLOUD_TOKEN` was a `String` on [`CloudSupplier`], read once
//! here at start-up and held for the life of the process. It is gone.
//! [`super::credential`] is where one lives now: encrypted in the vault,
//! versioned, read for one call at a time with a reason in the access log,
//! and required to carry a prefix so a leaked one is recognisable.
//!
//! `FIRETOWER_CLOUD_MACHINES_TOKEN` is how a deployment *delivers* a
//! credential it has never had — start-up writes it into the vault and drops
//! it. A deployment that stops passing it keeps renting; one that changes it
//! rotates on the next restart.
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

use super::credential::{self, NotDelivered};
use super::{AcquireError, Acquisition, CloudSupplier, FakeSupplier, MachineSupplier};
use crate::org::Org;
use crate::vault::OrgVault;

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
///
/// `vault` is the installation's, and is what the cloud arm reads a
/// credential out of. It is an `Option` because the fake arm needs none and
/// because the one thing this function must never do is make an installation
/// that rents nothing depend on a database read.
pub async fn from_env(vault: Option<&OrgVault>) -> Option<Arc<dyn MachineSupplier>> {
    from_reader(|key| std::env::var(key).ok(), vault).await
}

/// [`from_env`] with the reading handed in, so a test can ask **which
/// variables were read** and not only what was returned.
///
/// ## The switch is read first and alone
///
/// An installation that never heard of renting reads exactly one variable —
/// the one that would have to be read to find out — and this function
/// returns on the next line. The three below are a deployment that asked for
/// something, and a self-hosted Firetower is not one.
///
/// That is the half of *"no variable read"* a return value cannot show, and
/// it is why this seam exists rather than the four reads sitting inline:
/// `tests::an_installation_that_was_told_nothing_reads_one_variable` is the
/// measurement, with a control beside it so an implementation that read
/// nothing at all would fail rather than pass.
///
/// It became worth measuring when the deployment's own credential became a
/// second way into the cloud arm — that variable is set on **every** selling
/// deployment, so reading it before the switch had spoken is the regression
/// a self-hoster would feel.
pub(crate) async fn from_reader(
    read: impl Fn(&str) -> Option<String>,
    vault: Option<&OrgVault>,
) -> Option<Arc<dyn MachineSupplier>> {
    let switch = read(MACHINES_ENV);
    let switch = switch.as_deref().map(str::trim).filter(|v| !v.is_empty())?;

    let fake_address = read(FAKE_ADDRESS_ENV);
    let delivered = read(credential::DELIVERED_BY);
    let deployments = read(super::cloud::TO_CLOUD_ENV);

    chosen(
        Some(switch),
        fake_address.as_deref(),
        delivered.as_deref(),
        deployments.as_deref(),
        vault,
    )
    .await
}

/// [`from_env`] with the environment handed in, so a test can ask the
/// question without setting a process-wide variable that every other test in
/// the binary would see.
///
/// **Nothing is read, written or awaited before [`MACHINES_ENV`] has said
/// `cloud`.** An installation that was told nothing returns on the first
/// line, and one asking for the fake never reaches the vault — which is what
/// keeps `api::tests::the_machines_routes_are_there_when_the_fake_is_switched_on`
/// runnable with no Postgres behind it.
pub async fn chosen(
    value: Option<&str>,
    fake_address: Option<&str>,
    delivered: Option<&str>,
    deployments: Option<&str>,
    vault: Option<&OrgVault>,
) -> Option<Arc<dyn MachineSupplier>> {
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
        return cloud(delivered, deployments, vault)
            .await
            .map(|c| Arc::new(c) as _);
    }

    tracing::warn!("{}", copy::not_a_known_value(value));
    None
}

/// The cloud arm: an address, an installation id, and a credential in the
/// vault.
///
/// **Every refusal here is loud.** This is the one place in the file that
/// earns a warning: somebody asked for renting and did not get it, which is
/// not the ordinary silence an unset variable earns. Each of the three has
/// its own sentence, because they are three different things to go and fix.
async fn cloud(
    delivered: Option<&str>,
    deployments: Option<&str>,
    vault: Option<&OrgVault>,
) -> Option<CloudSupplier> {
    let Some((base, tenant_id)) = CloudSupplier::where_it_is() else {
        tracing::warn!("{}", copy::CLOUD_IS_MISSING_ITS_ADDRESS);
        return None;
    };

    // **The issued credential first.** An installation that holds one uses
    // it and never reaches the arm below, which is what makes this change
    // nothing at all for a bought installation.
    //
    // No vault is a process with no database to read a credential from. It
    // is not a deployment state — start-up has one by the time it asks — and
    // it is here so that a test may ask this question without one. It is not
    // a reason to stop, either: the deployment's own credential needs no
    // vault.
    if let Some(vault) = vault {
        // Deliver first, then ask. A deployment that has just been given its
        // first credential should be renting on this boot and not the next
        // one.
        match credential::delivered(delivered) {
            Ok(value) => {
                if let Err(e) = credential::adopt(vault, value).await {
                    tracing::warn!("{}: {e:#}", copy::THE_CREDENTIAL_COULD_NOT_BE_STORED);
                    return None;
                }
            }
            // Nothing delivered. Whatever the vault holds stands, which is
            // what makes a credential outlive the deployment that handed it
            // over.
            Err(NotDelivered::Nothing) => {}
            Err(NotDelivered::NotACredential) => {
                tracing::warn!("{}", copy::THAT_IS_NOT_A_CREDENTIAL);
                return None;
            }
        }

        match credential::held(vault).await {
            // A client that will not build is worth nothing and is not worth
            // a panic either: the installation rents nothing, which is the
            // state almost every installation is in anyway.
            Ok(true) => return CloudSupplier::new(base, tenant_id, vault.clone()).ok(),
            Ok(false) => {}
            // A database that could not be read, which is not the same thing
            // as a credential that is not there and is not fixed the same
            // way. **Not a fall-through**: a vault that cannot be asked may
            // be holding an `ftc_`, and renting over the wider credential
            // instead of the narrower one is not a decision to make on a
            // failed read.
            Err(e) => {
                tracing::warn!("{}: {e:#}", copy::THE_CREDENTIAL_COULD_NOT_BE_READ);
                return None;
            }
        }
    }

    // **No `ftc_`.** The one deployment that can never be issued one is
    // Firetower Cloud's own control plane, and what it does hold is the
    // credential it already presents to sell an organisation. See the module
    // note, and `super::cloud` for what the far side does with it.
    let Some(token) = deployments.map(str::trim).filter(|t| !t.is_empty()) else {
        tracing::warn!("{}", copy::CLOUD_HAS_NO_CREDENTIAL);
        return None;
    };

    tracing::info!("{}", copy::RENTING_OVER_THE_CREDENTIAL_IT_HAS);
    CloudSupplier::presenting_what_it_holds(base, tenant_id, token).ok()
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
        org: &Org,
        shape: &ShapeCode,
        keys: &[String],
    ) -> Result<Acquisition, AcquireError> {
        let opened = self.inner.acquire(org, shape, keys).await?;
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

    /// Said when `cloud` was asked for and there is nowhere to send a
    /// request.
    ///
    /// The outcome first: somebody who asked for renting has not got it.
    pub const CLOUD_IS_MISSING_ITS_ADDRESS: &str =
        "Renting is off: FIRETOWER_MACHINES=cloud also needs FIRETOWER_CLOUD_URL and \
         FIRETOWER_CLOUD_TENANT.";

    /// Said when the address is there and neither credential is.
    ///
    /// Its own sentence rather than a clause in the one above, because it is
    /// a different thing to go and do: the address is configuration and the
    /// credential is a secret, and they are set in different places.
    ///
    /// Three sentences and the third is the exception beside the rule.
    /// Almost everybody reading this wants the first answer; the one
    /// deployment that cannot use it is Firetower Cloud's own control plane,
    /// and sending it to a variable it can never obtain a value for would be
    /// the worst of the three outcomes.
    pub const CLOUD_HAS_NO_CREDENTIAL: &str =
        "Renting is off: this Firetower holds no credential for Firetower Cloud. Set \
         FIRETOWER_CLOUD_MACHINES_TOKEN and restart. Firetower Cloud's own control plane \
         sets FIRETOWER_TO_CLOUD_TOKEN instead.";

    /// Said when renting is on over the credential this deployment already
    /// had.
    ///
    /// Renting being on is the outcome and goes first. Which credential is
    /// the fact that surprises somebody later — it is the selling one, and
    /// an issued credential outranks it the moment there is one — so the
    /// second sentence says what changes that rather than explaining how it
    /// came about.
    pub const RENTING_OVER_THE_CREDENTIAL_IT_HAS: &str =
        "Renting is on, over FIRETOWER_TO_CLOUD_TOKEN. Set \
         FIRETOWER_CLOUD_MACHINES_TOKEN and this Firetower will use that instead.";

    /// Said when the delivered value is not shaped like a credential.
    ///
    /// Names the prefix, because the mistake it catches is one of the other
    /// two secrets pasted into this variable and seeing what one looks like
    /// is what makes that obvious.
    pub const THAT_IS_NOT_A_CREDENTIAL: &str =
        "Renting is off: FIRETOWER_CLOUD_MACHINES_TOKEN is not a Firetower Cloud credential. \
         One begins with ftc_, and is neither FIRETOWER_TO_CLOUD_TOKEN nor \
         FIRETOWER_PROVISIONING_TOKEN.";

    /// Said when the vault could not be asked whether there is a credential.
    ///
    /// Its own sentence rather than [`CLOUD_HAS_NO_CREDENTIAL`], which tells
    /// an operator to set a variable: a database that cannot be read is not
    /// fixed that way, and sending somebody to the wrong file is worse than
    /// saying less.
    pub const THE_CREDENTIAL_COULD_NOT_BE_READ: &str =
        "Renting is off: this Firetower could not read its credential for Firetower Cloud";

    /// Said when the credential arrived and could not be filed.
    ///
    /// A database that cannot be written, which is not a thing an operator
    /// fixes by changing a variable — so the sentence says what was being
    /// done and the cause is appended at the call site.
    pub const THE_CREDENTIAL_COULD_NOT_BE_STORED: &str =
        "Renting is off: the credential in FIRETOWER_CLOUD_MACHINES_TOKEN could not be stored";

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
    use crate::machines::an_org;

    /// Thirty-two characters, so a value that would pass the far side's own
    /// length floor. See `backend`'s `provisioning::MINIMUM_TOKEN`.
    const A_DEPLOYMENT_CREDENTIAL: &str = "k7qf2x9mra4td8bz0cjn5pvw1hsy6ge3";

    /// Whatever the four arguments that are not the switch itself are, for
    /// a test that is only about the switch.
    ///
    /// No credential of either kind and no vault, which is every test below:
    /// the fake arm reaches none of them, and the cloud arm is being asserted
    /// to stop before it would.
    async fn fake(address: Option<&str>) -> Option<Arc<dyn MachineSupplier>> {
        chosen(Some("fake"), address, None, None, None).await
    }

    /// **Row 1 of the gate.** No variable, no supplier.
    ///
    /// Extended when the deployment's own credential became a second way in:
    /// the switch is still the switch, and **every** credential this process
    /// could be holding is tried against it here. A build that read one of
    /// them before the switch had spoken — which is the shape of the
    /// regression a self-hoster would feel — reaches a supplier from the last
    /// two cases.
    #[tokio::test]
    async fn an_installation_that_was_told_nothing_rents_from_nobody() {
        assert!(chosen(None, None, None, None, None).await.is_none());
        // And an empty one is an unset one, which is how a compose file
        // turns this off without deleting the line.
        assert!(chosen(Some(""), None, None, None, None).await.is_none());
        assert!(chosen(Some("   "), None, None, None, None).await.is_none());
        // Including when a credential has been left behind in the
        // environment. The switch is the switch; a credential nothing asked
        // to use is not a deployment that rents.
        assert!(chosen(None, None, Some("ftc_left_over"), None, None)
            .await
            .is_none());
        // And including the credential **every selling deployment already
        // has**, which is the one that would turn renting on for somebody
        // who never asked for it.
        assert!(
            chosen(None, None, None, Some(A_DEPLOYMENT_CREDENTIAL), None)
                .await
                .is_none(),
            "a deployment that sells organisations and was told nothing about \
             machines rents from nobody"
        );
        assert!(chosen(
            None,
            None,
            Some("ftc_left_over"),
            Some(A_DEPLOYMENT_CREDENTIAL),
            None
        )
        .await
        .is_none());
    }

    /// **"No variable read" — measured, not asserted.**
    ///
    /// The other half of `api::tests::nothing_about_a_missing_supplier_is_logged`:
    /// that one reads the source for a line a self-hoster would see, and this
    /// one counts what the process actually asked its environment for.
    ///
    /// The mutation it exists for is one line long and looks harmless —
    /// hoisting the three reads above the `?`. Every other test in this file
    /// stays green through it, because the *return value* is identical.
    ///
    /// The control at the end is what stops this passing against a
    /// `from_reader` that read nothing at all.
    #[tokio::test]
    async fn an_installation_that_was_told_nothing_reads_one_variable() {
        use std::sync::Mutex;

        let asked: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let supplier = from_reader(
            |key| {
                asked.lock().unwrap().push(key.to_string());
                None
            },
            None,
        )
        .await;

        assert!(supplier.is_none());
        assert_eq!(
            *asked.lock().unwrap(),
            vec![MACHINES_ENV.to_string()],
            "an installation with no machine configuration read something \
             other than the switch"
        );

        // The control: a deployment that asked for renting does read the
        // rest. `cloud` with nowhere to send a request still has no
        // supplier, which is not what is being asserted here.
        asked.lock().unwrap().clear();
        let _ = from_reader(
            |key| {
                asked.lock().unwrap().push(key.to_string());
                (key == MACHINES_ENV).then(|| "cloud".to_string())
            },
            None,
        )
        .await;
        let read = asked.lock().unwrap().clone();
        for key in [
            MACHINES_ENV,
            FAKE_ADDRESS_ENV,
            credential::DELIVERED_BY,
            super::super::cloud::TO_CLOUD_ENV,
        ] {
            assert!(
                read.iter().any(|k| k == key),
                "a deployment that asked for renting never read {key}: {read:?}"
            );
        }
    }

    /// A typo does not quietly become a supplier, and does not become one
    /// quietly either — but it still leaves the installation with none.
    #[tokio::test]
    async fn a_value_this_build_does_not_know_leaves_it_off() {
        assert!(chosen(Some("a-provider"), None, None, None, None)
            .await
            .is_none());
        assert!(chosen(Some("fakes"), None, None, None, None)
            .await
            .is_none());
        // A credential in hand does not rescue a value this build cannot
        // read: `FIRETOWER_MACHINES=clod` on a selling deployment is a typo,
        // not a deployment that rents.
        assert!(chosen(
            Some("clod"),
            None,
            None,
            Some(A_DEPLOYMENT_CREDENTIAL),
            None
        )
        .await
        .is_none());
    }

    #[tokio::test]
    async fn asking_for_the_fake_gets_one() {
        assert!(fake(None).await.is_some());
        // Spelled however it was typed: this is read off a shell line.
        assert!(chosen(Some("FAKE"), None, None, None, None).await.is_some());
        assert!(chosen(Some(" fake "), None, None, None, None)
            .await
            .is_some());
    }

    /// `cloud` with no Firetower Cloud to point at is an installation with
    /// no supplier, not a start-up failure.
    #[tokio::test]
    async fn asking_for_cloud_without_an_address_leaves_it_off() {
        // The same reasoning as `cloud::tests`: these are read and never
        // written, and this process is one that has none of them.
        for key in [
            super::super::cloud::URL_ENV,
            super::super::cloud::TENANT_ENV,
            credential::DELIVERED_BY,
            super::super::cloud::TO_CLOUD_ENV,
        ] {
            assert!(
                std::env::var(key).is_err(),
                "{key} is set in this test process, so this assertion proves nothing"
            );
        }
        assert!(chosen(Some("cloud"), None, None, None, None)
            .await
            .is_none());
        // And a credential on its own does not make a deployment that rents:
        // there is still nowhere to present it. Both of them, because either
        // alone would be a way in if the address check were skipped.
        assert!(chosen(Some("cloud"), None, Some("ftc_abc_def"), None, None)
            .await
            .is_none());
        assert!(
            chosen(
                Some("cloud"),
                None,
                None,
                Some(A_DEPLOYMENT_CREDENTIAL),
                None
            )
            .await
            .is_none(),
            "a credential with nowhere to present it is not a deployment that rents"
        );
    }

    #[tokio::test]
    async fn the_catalogue_answers_through_the_wrapper() {
        let supplier = fake(None).await.expect("the fake was asked for");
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
        let opened = supplier
            .acquire(&an_org(), &shape, &keys)
            .await
            .expect("a lease");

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
        let opened = supplier
            .acquire(&an_org(), &shape, &keys)
            .await
            .expect("a lease");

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
        let opened = supplier
            .acquire(&an_org(), &shape, &keys)
            .await
            .expect("a lease");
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
