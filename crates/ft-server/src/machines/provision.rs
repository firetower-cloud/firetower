//! From a lease to a machine Firetower can run work on.
//!
//! **Everything here is the add-a-machine flow, unchanged.** Firetower Cloud
//! makes a machine, injects the public key it was given, and hands back an
//! address; from that point this is exactly what `docs/host-execution.md`
//! describes for a machine somebody added themselves — register a
//! `Compute::Server`, connect over ssh, run `install/worker.sh`, wait for the
//! worker to say hello. The same code, deliberately: renting changes who put
//! the key in `authorized_keys` and nothing else.
//!
//! ## The one call that spends money, and why it is retried
//!
//! [`MachineSupplier::installed`] is at the bottom of [`watch`], after the
//! worker has said hello. It is the only call in this seam that starts a
//! charge, and it is **retried with backoff until Firetower Cloud
//! acknowledges it**.
//!
//! That is the opposite of how this module was first written, and the reason
//! is where the knowledge lives: **only this control plane knows the worker
//! said hello.** Firetower Cloud cannot observe it, so if the call is lost
//! in transit there is no sweep on that side that could ever learn it
//! happened. A reconciler over there can repair a lease that never got a
//! machine; it cannot repair one whose machine is up and running and which
//! nobody told. Giving up after one attempt leaves a **running machine
//! nobody is billing for** — quiet revenue loss, which is the class of bug
//! that is never reported because nothing about it looks wrong.
//!
//! Retrying is safe because the transition is `installing → ready` and
//! happens once: a second call against a lease that is already `ready` is a
//! no-op on the other side rather than a second subscription item.
//!
//! [`MachineSupplier::status`] is the **detector, not the repair**. It is a
//! `GET` and charges nothing however often it is called, so it is the poll
//! above, and it is asked once more before giving up — a lease that reads
//! `ready` is one whose call landed and whose answer was lost, which is a
//! success wearing a transport error. It tells you the lease is still
//! `installing`; it does nothing about it, and the retry is what does.
//!
//! That the two are different methods is what keeps polling structurally
//! unable to charge anybody, which is the property that makes retrying the
//! other one defensible at all.
//!
//! ## A machine that is being made is a row, not a modal
//!
//! The `Host` is written as soon as there is a lease, before there is any
//! address — so the machine appears in the fleet immediately, in a state the
//! panel already knows how to draw, and a control plane that restarts
//! mid-flight has the lease reference written down rather than in a task's
//! stack. `lease.state` is what the row reports; `compute` is a placeholder
//! until the address arrives, and nothing tries to connect before it does.

use std::time::Duration;

use ft_core::lease::{Address, Lease, LeaseState};
use ft_core::{Compute, Host, HostId};

use crate::AppState;

/// How often to ask Firetower Cloud where a machine has got to.
///
/// Two seconds, which is the resolution the interface draws: the panel shows
/// an elapsed figure rather than a prediction, and a reading that is two
/// seconds old is indistinguishable from a live one at that granularity.
///
/// It can be this frequent because the call is a `GET` that advances nothing
/// — see the module note. Against the route this replaced, a poll this
/// often would have been a charge this often.
const ASK_EVERY: Duration = Duration::from_secs(2);

/// How long to keep asking before giving up on a lease.
///
/// Three hours. The ladder's top shape is dedicated hardware that comes off
/// a different production line and is drawn as *ready in hours*, and
/// `awaiting_stock` has no upper bound at all — a Mac can sit in a queue for
/// an afternoon. Giving up earlier would strand a lease somebody is paying
/// for with nothing watching it.
///
/// Giving up is **not** releasing. The lease stays on the row with whatever
/// state it had, the machine is still Firetower Cloud's to account for, and
/// the interface still offers the verb that hands it back. A control plane
/// that destroyed somebody's machine because its own task timed out would be
/// the worst failure in this feature.
const PATIENCE: Duration = Duration::from_secs(3 * 60 * 60);

/// How many times to tell Firetower Cloud the worker arrived.
///
/// Twelve, doubling from [`TELL_IT_FIRST_WAIT`] and capped at
/// [`TELL_IT_LONGEST_WAIT`], which is about three quarters of an hour of
/// trying. Generous because the thing at stake is a machine that is up,
/// working and unbilled, and bounded because a loop with no end is a loop
/// nobody notices.
const TELL_IT_ATTEMPTS: u32 = 12;
const TELL_IT_FIRST_WAIT: Duration = Duration::from_secs(2);
const TELL_IT_LONGEST_WAIT: Duration = Duration::from_secs(300);

/// How many times to try putting a worker on a machine before letting it
/// come to rest in *needs setup*.
///
/// Ten, one per poll of [`ASK_EVERY`], so about twenty seconds of trying.
/// Enough to cover the window between an sshd answering and the agent
/// account having the key — see the call site — and short enough that a
/// machine which will never be reachable stops being hammered and starts
/// being visible.
const INSTALL_ATTEMPTS: u32 = 10;

/// Follow one lease until there is a worker on it, or until it fails.
///
/// Spawned, not awaited: acquiring returns as soon as the lease is open,
/// which is minutes before there is a machine.
pub fn watch_in_background(state: AppState, host: HostId, lease: Lease) {
    tokio::spawn(async move {
        if let Err(e) = watch(&state, &host, lease).await {
            // A machine somebody is paying for stopped being followed, which
            // is worth a line even though the row still carries the lease
            // and the interface still offers Destroy.
            tracing::warn!("following a rented machine: {e:#}");
        }
    });
}

async fn watch(state: &AppState, host: &HostId, mut lease: Lease) -> anyhow::Result<()> {
    let Some(supplier) = state.machines.clone() else {
        // The supplier went away between acquiring and here, which on a
        // running process cannot happen — `AppState::machines` is set once.
        // Returning rather than panicking because a background task that
        // panics takes nothing useful with it.
        return Ok(());
    };

    let until = tokio::time::Instant::now() + PATIENCE;
    let mut pointed_at: Option<Address> = None;
    let mut installed = false;
    let mut attempts = 0;

    while tokio::time::Instant::now() < until {
        let now = supplier.status(&lease.reference).await?;

        if now.state != lease.state {
            lease.state = now.state;
            state.db.set_host_lease(host, Some(&lease)).await?;
        }

        match now.state {
            // Nothing to do but wait, and waiting is free in both senses:
            // no charge, and a `GET`.
            LeaseState::Requested | LeaseState::Provisioning | LeaseState::AwaitingStock => {}

            // There is a machine. Everything from here is the ordinary
            // add-a-machine flow.
            LeaseState::Installing | LeaseState::Ready => {
                let Some(address) = now.address.clone() else {
                    // A state that promises an address without one is the
                    // other side mid-write. The next ask has it.
                    tokio::time::sleep(ASK_EVERY).await;
                    continue;
                };

                // Dialling instructions are written once per address: the
                // row is updated and the fleet starts supervising, and
                // doing either again on every poll would churn both.
                if pointed_at.as_ref() != Some(&address) {
                    point_at(state, host, &address).await?;
                    pointed_at = Some(address);
                    installed = false;
                    attempts = 0;
                }

                // **The install is retried; pointing at it is not.**
                //
                // A machine answers ssh before the account Firetower
                // connects as necessarily has the key: the image's
                // `firetower-authorize.service` runs after cloud-init and
                // is deliberately *not* ordered before sshd — ordering it
                // there was a systemd cycle that left one shape with no
                // sshd at all. So the first attempt can land in a window of
                // a second or so where the daemon is up and the account is
                // not ready, and one attempt would leave a machine that is
                // running, billing and stuck in *needs setup* for ever.
                //
                // Bounded, because a machine that will never be reachable —
                // a key that is genuinely wrong — must still come to rest
                // somewhere a person can see it, with the same button
                // beside it that an attached machine gets.
                if !installed {
                    attempts += 1;
                    installed = install_on(state, host).await? || attempts >= INSTALL_ATTEMPTS;
                }

                if is_online(state, host).await? {
                    // **The worker said hello**, which is the one moment
                    // this is said and the one thing only this side knows.
                    // Retried until acknowledged — see the module note.
                    match tell_it_the_worker_arrived(&supplier, &lease.reference).await {
                        Ok(state_now) => {
                            lease.state = state_now;
                            state.db.set_host_lease(host, Some(&lease)).await?;
                        }
                        // **Loud, with the reference, and the row keeps the
                        // lease.** The machine is up and working; what is
                        // wrong is that nothing over there knows, so this
                        // line is the only trace a person has to go on.
                        Err(e) => tracing::error!(
                            lease = %lease.reference,
                            "a rented machine is up and Firetower Cloud was never told: {e:#}. \
                             **It is running and nobody is billing for it.** The lease \
                             reference on this line is what reconciles it by hand."
                        ),
                    }
                    return Ok(());
                }
            }

            // Firetower Cloud could not make it. The row keeps the lease so
            // the panel can say *could not be made* and offer Remove; this
            // side destroys nothing, because there is nothing to destroy and
            // because unwinding somebody's lease is not a background task's
            // decision.
            LeaseState::Failed => return Ok(()),

            // Already on its way out. Nothing to install on.
            LeaseState::Releasing | LeaseState::Released => return Ok(()),
        }

        tokio::time::sleep(ASK_EVERY).await;
    }

    anyhow::bail!(
        "gave up following lease {} after {} hours; it is still on the machine's row and \
         can still be released",
        lease.reference,
        PATIENCE.as_secs() / 3_600
    )
}

/// Tell Firetower Cloud the worker arrived, and keep telling it.
///
/// **The repair, not the detection.** See the module note for why this is
/// here rather than in a sweep on the other side: Firetower Cloud cannot
/// observe a worker saying hello, so a lost call is a fact only this process
/// ever held.
///
/// Before giving up it asks [`MachineSupplier::status`] once more. A lease
/// that reads [`LeaseState::Ready`] is one whose call *did* land and whose
/// answer was lost on the way back — a success wearing a transport error,
/// and reporting it as a failure would send somebody looking for a machine
/// that is already billed correctly.
async fn tell_it_the_worker_arrived(
    supplier: &std::sync::Arc<dyn super::MachineSupplier>,
    lease: &ft_core::lease::LeaseRef,
) -> anyhow::Result<LeaseState> {
    let mut wait = TELL_IT_FIRST_WAIT;
    let mut last: Option<anyhow::Error> = None;

    for attempt in 1..=TELL_IT_ATTEMPTS {
        match supplier.installed(lease).await {
            Ok(now) => return Ok(now.state),
            Err(e) => {
                tracing::warn!(
                    %lease,
                    "telling Firetower Cloud the worker arrived did not get through \
                     (attempt {attempt} of {TELL_IT_ATTEMPTS}): {e:#}"
                );
                last = Some(e);
            }
        }

        // **The answer may already be yes.** A call that landed and whose
        // response was lost leaves the lease `ready` over there, and asking
        // costs nothing.
        if let Ok(now) = supplier.status(lease).await {
            if now.state == LeaseState::Ready {
                tracing::info!(
                    %lease,
                    "the lease is already ready, so the call landed and its answer did not"
                );
                return Ok(now.state);
            }
        }

        if attempt < TELL_IT_ATTEMPTS {
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(TELL_IT_LONGEST_WAIT);
        }
    }

    Err(last.unwrap_or_else(|| anyhow::anyhow!("no attempt was made")))
}

/// Write the address Firetower Cloud handed over onto the host row, and start
/// trying to reach it.
///
/// The account comes from the lease rather than from a guess: only whoever
/// made the machine knows which account the image has, and a mismatch there
/// is an ssh failure with no obvious cause.
async fn point_at(state: &AppState, host: &HostId, address: &Address) -> anyhow::Result<()> {
    let compute = Compute::Server {
        host: address.host.clone(),
        user: Some(address.user.clone()),
        port: address.port,
        // The managed key — the same one the add-a-machine sheet shows, and
        // the one Firetower Cloud was given the public half of to inject.
        key: ft_core::SshKey::Managed,
        host_key: None,
    };
    sqlx::query("UPDATE hosts SET compute = $1 WHERE id = $2")
        .bind(serde_json::to_value(&compute)?)
        .bind(host.as_str())
        .execute(state.db.pool())
        .await?;

    let row = row(state, host).await?;
    let transport =
        crate::fleet::Fleet::transport_for(&row, &state.home, Some(&vault(state).await?))?;

    // **Nothing that answered on this address before was this machine.**
    // Providers recycle addresses constantly, and the snapshot regenerates
    // its host keys on first boot — so a machine made a minute ago at an
    // address a destroyed one used will answer with a different key, and
    // `known_hosts` is keyed by address. Dropping the memory here is what
    // makes create → destroy → create work; without it the second machine
    // is refused as a substitution and never comes up.
    //
    // Narrow by construction: this function is only ever reached for a host
    // with a lease. A machine somebody added themselves never passes
    // through here, and for one of those a changed key is the warning the
    // file exists to give.
    if let Err(e) = transport.forget_host_key().await {
        // Not fatal. The worst case is the refusal this is meant to avoid,
        // which `fleet::connect` recovers from on the next attempt.
        tracing::warn!(host = %host, "could not clear the address's old host key: {e:#}");
    }

    state.fleet.supervise(row.id.clone(), transport).await;
    Ok(())
}

/// The vault this machine's key is in.
///
/// **Without it a rented machine can never be reached.** The compute written
/// above says [`ft_core::SshKey::Managed`], and `Fleet::ssh_transport_for`
/// only hands the vault to a transport when the key `is_held()` — so a
/// `None` here produces a transport that authenticates with a key it cannot
/// read, and the install fails with *"this host authenticates with a key
/// Firetower holds, and there is no vault to read it from"*. Every other
/// caller of those two functions passes a vault; these two were the
/// exception, and the only machine they are used on is the one kind that
/// always needs it.
///
/// Invisible against `FakeSupplier`, whose address is in TEST-NET-3 and is
/// never actually dialled. It took a real server to find.
///
/// `installation_org` rather than a principal because this is background
/// work with no request behind it — and the state it holds is the one the
/// rent handler cloned, which `Acting` had already moved to the
/// organisation that did the renting.
async fn vault(state: &AppState) -> anyhow::Result<crate::vault::OrgVault> {
    Ok(state.vault_in(&state.installation_org().await?))
}

/// Run `install/worker.sh` over the connection that was just made.
///
/// Exactly what the Install the worker button does on a machine somebody
/// added themselves — `crate::install::install`, over ssh, pinned to this
/// control plane's version.
///
/// A failure here is **not** fatal to the lease. The machine exists and is
/// reachable; it lands in `needs setup`, which is the state an attached
/// machine lands in for the same reason, with the same button beside it.
async fn install_on(state: &AppState, host: &HostId) -> anyhow::Result<bool> {
    let row = row(state, host).await?;
    let Some(ssh) =
        crate::fleet::Fleet::ssh_transport_for(&row, &state.home, Some(&vault(state).await?))?
    else {
        // Not a machine reached over ssh, so there is nothing to install
        // and nothing to retry. `true` ends the attempts rather than
        // spending all ten of them on a machine of a kind that has no
        // worker.
        return Ok(true);
    };
    if let Err(e) = crate::install::install(&ssh).await {
        tracing::warn!("installing a worker on a rented machine: {e:#}");
        return Ok(false);
    }
    state.fleet.try_now(host).await;
    Ok(true)
}

async fn is_online(state: &AppState, host: &HostId) -> anyhow::Result<bool> {
    Ok(row(state, host).await?.state == ft_core::HostState::Online)
}

async fn row(state: &AppState, host: &HostId) -> anyhow::Result<Host> {
    state
        .db
        .host_by_id(host)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the machine's row went away while it was being made"))
}

#[cfg(test)]
mod tests {
    use super::super::MachineSupplier;
    use super::*;
    use crate::machines::an_org;
    use crate::machines::FakeSupplier;

    /// **Patience is longer than the slowest thing it waits for.**
    ///
    /// The top shape is drawn as *ready in hours* and `awaiting_stock` has
    /// no bound at all, so a limit under that would strand a lease somebody
    /// is paying for. Asserted because the number reads like an arbitrary
    /// one and is not.
    #[test]
    fn a_lease_is_followed_for_longer_than_a_machine_takes_to_arrive() {
        assert!(PATIENCE >= Duration::from_secs(2 * 60 * 60));
        assert!(ASK_EVERY <= Duration::from_secs(5));
    }

    /// **The retry survives a lost answer and charges once.**
    ///
    /// The whole reason [`tell_it_the_worker_arrived`] exists: the call
    /// lands, the response is lost, and only this side ever knew it
    /// happened. Giving up there leaves a machine up, working and unbilled.
    ///
    /// `charges == 1` is the other half — the retry must not pay for the
    /// repair with a double charge, which it does not because a lease that
    /// has reached `ready` answers `installed` as a no-op.
    #[tokio::test(start_paused = true)]
    async fn a_lost_answer_is_retried_until_it_is_acknowledged() {
        let fake = std::sync::Arc::new(FakeSupplier::new());
        let opened = fake
            .acquire(&an_org(), &standard(), &a_key())
            .await
            .expect("it opens");
        fake.lose_the_next_installed_answers(3);

        let supplier: std::sync::Arc<dyn super::super::MachineSupplier> = fake.clone();
        let got = tell_it_the_worker_arrived(&supplier, &opened.lease)
            .await
            .expect("it got through in the end");

        assert_eq!(got, LeaseState::Ready);
        assert_eq!(
            fake.charges(&opened.lease),
            1,
            "the retry paid for itself with a second charge"
        );
    }

    /// A supplier that never answers is given up on — loudly, and bounded.
    ///
    /// The failure has to end: a loop with no end is a loop nobody notices,
    /// and the whole point of giving up is that somebody can find the line.
    #[tokio::test(start_paused = true)]
    async fn a_supplier_that_never_answers_is_given_up_on() {
        let fake = std::sync::Arc::new(FakeSupplier::new());
        let opened = fake
            .acquire(&an_org(), &standard(), &a_key())
            .await
            .expect("it opens");
        fake.break_it();

        let supplier: std::sync::Arc<dyn super::super::MachineSupplier> = fake.clone();
        assert!(
            tell_it_the_worker_arrived(&supplier, &opened.lease)
                .await
                .is_err(),
            "it has to stop, so that the error above it can be written down"
        );
        assert_eq!(
            fake.charges(&opened.lease),
            0,
            "nothing got through, so nothing was charged"
        );
    }

    /// **A lease that is already ready is a success, not a failure.**
    ///
    /// The call landed and its answer was lost; `status` is how that is
    /// noticed. Reporting it as a failure would send somebody hunting a
    /// machine that is already billed correctly.
    #[tokio::test(start_paused = true)]
    async fn an_answer_lost_after_the_lease_was_made_reads_as_success() {
        let fake = std::sync::Arc::new(FakeSupplier::new());
        let opened = fake
            .acquire(&an_org(), &standard(), &a_key())
            .await
            .expect("it opens");

        // One lost answer, and then the supplier stops answering at all —
        // so the only way out is `status` reading `ready`.
        fake.lose_the_next_installed_answers(1);
        let supplier: std::sync::Arc<dyn super::super::MachineSupplier> = fake.clone();
        let got = tell_it_the_worker_arrived(&supplier, &opened.lease)
            .await
            .expect("the lease had already made it");

        assert_eq!(got, LeaseState::Ready);
        assert_eq!(fake.charges(&opened.lease), 1);
    }

    fn standard() -> ft_core::lease::ShapeCode {
        ft_core::lease::ShapeCode::from_stored("standard-4x16")
    }

    fn a_key() -> Vec<String> {
        vec!["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample firetower".to_string()]
    }
}
