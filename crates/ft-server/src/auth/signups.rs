//! How many accounts one address may make, and why the key is the address
//! the request came from rather than the one somebody typed.
//!
//! ## What this is for, and it is not the rows
//!
//! `POST /auth/signup` writes two rows and sends nothing. Measured, one call
//! costs two inserts, about seven round trips and a quarter of a second of a
//! tokio task — survivable, and not what this exists to stop.
//!
//! **It is mail amplification.** [`crate::auth::challenge::open`] allows five
//! codes per fifteen minutes **keyed on `user_id`**, and signup *manufactures*
//! `user_id`s. So N signups buy 5N emails per window, out of this
//! deployment's own relay, to addresses the caller chose, claimable through
//! `POST /auth/first-signin`. A per-account allowance is not a limit on
//! somebody who can mint accounts: it is a limit per unit of the thing signup
//! produces.
//!
//! The damage is not load. It is **the sending domain's reputation**, which
//! is slow and expensive to get back once a relay has been used as an open
//! one.
//!
//! ## Why the key is the peer address
//!
//! Two keys were considered and one of them is not a limit at all.
//!
//! **The address typed into the form** is the caller's to choose, so counting
//! against it bounds nothing: a different local part is a different bucket
//! and there is an infinite supply of them.
//!
//! **The address the request came from** is not chosen by whoever sent it. It
//! is what the connection says, and `crate::auth::require` already reads it
//! to decide whether to believe a proxy's header — this is the same value,
//! handed to a handler through [`crate::auth::Caller`].
//!
//! ## What it costs people who share one address
//!
//! Everything behind one office's network address shares one allowance, and
//! that is the whole price of a key the caller cannot pick. [`ALLOWED`] is
//! set where it is so that the case the ticket names — an office signing up
//! three people — has room to spare, and so that the fourth and fifth are
//! still fine. The sixth inside one [`WINDOW`] is refused and told to come
//! back, which is a wait rather than a door closing: nothing is remembered
//! past the window, no account is marked, and no administrator has to be
//! asked.
//!
//! It is also the uncommon path. Colleagues arrive by invitation, which is
//! `POST /auth/first-signin` and never touches this endpoint; signing up is
//! what one person does to buy an organisation for the rest of them.
//!
//! ## In memory, like the two counters beside it
//!
//! The password lockout in `api::auth` and `challenge`'s per-account
//! allowance are both in-process maps, for a reason that holds here too:
//! losing this on restart costs an attacker one restart's worth of patience,
//! and the alternative is a table, a sweep and a row-level-security decision
//! for a value whose whole life is fifteen minutes.
//!
//! **What it does not claim.** One process. A deployment running two control
//! planes behind a balancer has two allowances, so the real bound is
//! [`ALLOWED`] per address per window *per process* — and a caller with a
//! thousand source addresses has a thousand allowances. This bounds what one
//! address can do; it does not make the endpoint free of a botnet, and it is
//! not a reason to run without a limiter at the network layer. What it does
//! is make the protection **visible from this repository**, which is the
//! condition that produced the ticket.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How many signups one address may make inside a [`WINDOW`].
///
/// Five, for the same reason [`crate::auth::challenge`] issues five codes:
/// it is comfortably above every legitimate use anybody could name and far
/// below the rate that makes an amplifier worth building. An office that
/// signs up three people has two spare; a caller who wants a thousand
/// accounts needs a thousand addresses or two days.
pub const ALLOWED: usize = 5;

/// How long those signups are counted over.
///
/// The fifteen minutes `challenge`'s window and the password lockout both
/// use, deliberately: three speed bumps on one door should not have three
/// different ideas of how long "a while" is. It is also the window the
/// amplification is measured in — five codes per account per fifteen minutes
/// — so the two numbers multiply into one sentence.
pub const WINDOW: Duration = Duration::from_secs(15 * 60);

/// How many addresses are remembered before the expired ones are dropped.
///
/// A map keyed on something the caller supplies grows as fast as they can
/// vary it, and this one is reached without a credential. The sweep is
/// amortised rather than run every call: below this there is nothing worth
/// walking, above it the walk costs one pass over a map small enough to
/// hold.
///
/// **It bounds the map to the addresses seen inside one window**, not to a
/// fixed size. A caller with a million source addresses still occupies a
/// million entries — tens of megabytes — and is also making a thousand
/// requests a second, which is the network layer's problem rather than this
/// map's. What it stops is the unbounded growth of a process that has been
/// up for a month.
const SWEEP_AT: usize = 4096;

/// More signups from one address than a [`WINDOW`] allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooMany;

/// What one address has done at this door inside a [`WINDOW`].
struct Made {
    count: usize,
    /// When the window started — the first signup in it, and **never moved
    /// by a refusal**. Pushing it forward on every refused attempt would
    /// turn a caller who keeps trying into a caller who is never let back
    /// in, which is a lockout rather than a rate limit and would punish the
    /// retrying office rather than the patient attacker.
    since: Instant,
}

impl Made {
    fn fresh(now: Instant) -> Self {
        Self {
            count: 0,
            since: now,
        }
    }

    /// A window that has passed starts again, so three signups this morning
    /// are not most of this afternoon's allowance.
    fn renewed(self, window: Duration, now: Instant) -> Self {
        if now.saturating_duration_since(self.since) >= window {
            Self::fresh(now)
        } else {
            self
        }
    }
}

/// Every address that has signed somebody up lately.
fn held() -> &'static Mutex<HashMap<IpAddr, Made>> {
    static HELD: OnceLock<Mutex<HashMap<IpAddr, Made>>> = OnceLock::new();
    HELD.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Count one signup against this address, and say whether it was allowed.
///
/// **Every call that reaches it is counted, not only the ones that create a
/// row.** An address that already has an account writes nothing, and a
/// caller who could spend their allowance on those for free would learn
/// which addresses are taken by watching when the refusal arrives — the
/// enumeration oracle `api::auth::signup` exists to shut, rebuilt out of the
/// limiter. So the count is of requests, which is a fact about the caller,
/// and the refusal is identical whatever is in the database.
pub fn take(from: IpAddr) -> Result<(), TooMany> {
    take_in(&mut held().lock().unwrap(), from, WINDOW, Instant::now())
}

/// [`take`], against a given map, window and clock.
///
/// Split out for `challenge::open_for`'s reason, one parameter further:
/// [`take`] is this function with the process's map, [`WINDOW`] and the real
/// clock bound, so a test supplying its own is exercising the comparisons
/// production runs rather than a branch written for it. The map is a
/// parameter as well as the clock because this one is `static` — a test that
/// swept it would be sweeping whatever else the runner has in flight.
fn take_in(
    held: &mut HashMap<IpAddr, Made>,
    from: IpAddr,
    window: Duration,
    now: Instant,
) -> Result<(), TooMany> {
    let entry = held
        .remove(&from)
        .map(|made| made.renewed(window, now))
        .unwrap_or_else(|| Made::fresh(now));

    if entry.count >= ALLOWED {
        // Put it back untouched: the window is what the refusal is about,
        // and both dropping the entry and restarting its clock here would be
        // a different limit than the one documented above.
        held.insert(from, entry);
        return Err(TooMany);
    }

    if held.len() >= SWEEP_AT {
        held.retain(|_, made| now.saturating_duration_since(made.since) < window);
    }

    held.insert(
        from,
        Made {
            count: entry.count + 1,
            ..entry
        },
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map of this test's own. See [`take_in`].
    fn nobody_elses() -> HashMap<IpAddr, Made> {
        HashMap::new()
    }

    fn address(n: usize) -> IpAddr {
        IpAddr::from(std::net::Ipv6Addr::new(
            0x2001,
            0xdb8,
            0,
            0,
            0,
            0,
            (n >> 16) as u16,
            n as u16,
        ))
    }

    #[test]
    fn an_address_gets_the_allowance_and_not_one_more() {
        let mut held = nobody_elses();
        let who = address(1);
        let now = Instant::now();

        for n in 1..=ALLOWED {
            assert_eq!(
                take_in(&mut held, who, WINDOW, now),
                Ok(()),
                "signup {n} of {ALLOWED} was refused"
            );
        }
        assert_eq!(
            take_in(&mut held, who, WINDOW, now),
            Err(TooMany),
            "the allowance is not a limit"
        );
    }

    /// **The window is a window and not a lockout**, and the refusals inside
    /// it do not push it out.
    ///
    /// The second half is the one a plausible implementation gets wrong: an
    /// entry rewritten on the refusal arm with a fresh `since` means a
    /// caller who keeps trying is never let back in — the office that
    /// presses the button again would be worse off than the attacker who
    /// waits. Here the refusals run right up to the last instant of the
    /// window, and the call one instant later must be allowed.
    #[test]
    fn a_window_that_has_passed_starts_again() {
        let mut held = nobody_elses();
        let who = address(2);
        let began = Instant::now();

        for _ in 0..ALLOWED {
            take_in(&mut held, who, WINDOW, began).expect("the allowance");
        }

        for after in [
            Duration::ZERO,
            WINDOW / 2,
            WINDOW - Duration::from_millis(1),
        ] {
            assert_eq!(
                take_in(&mut held, who, WINDOW, began + after),
                Err(TooMany),
                "{after:?} into the window and the allowance was already back"
            );
        }

        assert_eq!(
            take_in(&mut held, who, WINDOW, began + WINDOW),
            Ok(()),
            "the window never ends, so this is a lockout rather than a rate limit"
        );
    }

    /// One address running out does not refuse anybody else.
    ///
    /// The control on the case above: five signups refusing the sixth says
    /// nothing about a *key* if the counter is one counter.
    #[test]
    fn an_address_that_has_run_out_does_not_spend_anybody_elses() {
        let mut held = nobody_elses();
        let spent = address(3);
        let fresh = address(4);
        let now = Instant::now();

        for _ in 0..ALLOWED {
            take_in(&mut held, spent, WINDOW, now).expect("the allowance");
        }
        assert_eq!(take_in(&mut held, spent, WINDOW, now), Err(TooMany));
        assert_eq!(
            take_in(&mut held, fresh, WINDOW, now),
            Ok(()),
            "one address running out refused a different one"
        );
    }

    /// The map does not grow for ever.
    ///
    /// Keyed on something an unauthenticated caller supplies, so a process
    /// that remembered every address it ever saw would be a slow leak with a
    /// stranger's hand on it.
    #[test]
    fn addresses_nobody_has_used_in_a_window_are_forgotten() {
        let mut held = nobody_elses();
        let now = Instant::now();
        let many = SWEEP_AT + 16;

        for n in 0..many {
            take_in(&mut held, address(n), WINDOW, now).expect("a first signup");
        }
        assert_eq!(
            held.len(),
            many,
            "the fixture did not fill the map, so the sweep below proves nothing"
        );

        // One call a window later, which is the only thing that sweeps.
        take_in(&mut held, address(many), WINDOW, now + WINDOW).expect("a first signup");
        assert_eq!(
            held.len(),
            1,
            "an address nobody has used in a window is still remembered, so a \
             caller varying theirs grows this map until the process runs out"
        );
    }

    /// The sweep does not forget somebody who is still inside their window.
    ///
    /// The bait for the case above: `retain(|_, _| false)` passes it, and
    /// would hand every caller in the map a fresh allowance every time a
    /// busy process crossed the threshold.
    #[test]
    fn the_sweep_keeps_an_address_that_is_still_spending() {
        let mut held = nobody_elses();
        let now = Instant::now();
        let halfway = address(0);

        for _ in 0..ALLOWED {
            take_in(&mut held, halfway, WINDOW, now).expect("the allowance");
        }
        for n in 1..SWEEP_AT + 16 {
            take_in(&mut held, address(n), WINDOW, now).expect("a first signup");
        }

        // Half a window on: everything above is still live, and the sweep
        // runs because the map is over the threshold.
        let later = now + WINDOW / 2;
        take_in(&mut held, address(SWEEP_AT + 99), WINDOW, later).expect("a first signup");
        assert_eq!(
            take_in(&mut held, halfway, WINDOW, later),
            Err(TooMany),
            "the sweep forgot an address halfway through its window, which \
             hands a caller a fresh allowance for being busy"
        );
    }
}
