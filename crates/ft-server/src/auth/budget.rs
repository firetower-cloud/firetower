//! What one network address has done at one door, inside a window.
//!
//! **The mechanism only.** Which door, how many and why are in the two
//! modules that use it — [`crate::auth::signups`] and
//! [`crate::auth::first_signins`] — because those are two different
//! judgements about two different sets of people, and the only thing they
//! share is the counting.
//!
//! It was extracted from `signups` rather than copied into the second door.
//! The behaviour here is subtler than it looks — a refusal must not move the
//! window, a sweep must not forget somebody halfway through theirs — and a
//! second copy of those two rules is a second thing to keep true. The cases
//! at the bottom are the ones that were written for `signups`, now held once
//! for both doors.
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
//! planes behind a balancer has two allowances, so the real bound is per
//! address per window *per process* — and a caller with a thousand source
//! addresses has a thousand allowances. This bounds what one address can do;
//! it does not make a door free of a botnet, and it is not a reason to run
//! without a limiter at the network layer. What it does is make the
//! protection **visible from this repository**, which is the condition that
//! produced the ticket behind both of them.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How many addresses are remembered before the expired ones are dropped.
///
/// A map keyed on something the caller supplies grows as fast as they can
/// vary it, and both of these are reached without a credential. The sweep is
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

/// More from one address than a [`Budget`]'s window allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooMany;

/// What one address has spent at one door inside a window.
struct Spent {
    count: usize,
    /// When the window started — the first request in it, and **never moved
    /// by a refusal**. Pushing it forward on every refused attempt would
    /// turn a caller who keeps trying into a caller who is never let back
    /// in, which is a lockout rather than a rate limit and would punish the
    /// retrying office rather than the patient attacker.
    since: Instant,
}

impl Spent {
    fn fresh(now: Instant) -> Self {
        Self {
            count: 0,
            since: now,
        }
    }

    /// A window that has passed starts again, so three this morning are not
    /// most of this afternoon's allowance.
    fn renewed(self, window: Duration, now: Instant) -> Self {
        if now.saturating_duration_since(self.since) >= window {
            Self::fresh(now)
        } else {
            self
        }
    }
}

/// One door's allowance, and every address that has spent any of it lately.
pub struct Budget {
    allowed: usize,
    window: Duration,
    held: Mutex<HashMap<IpAddr, Spent>>,
}

impl Budget {
    pub fn of(allowed: usize, window: Duration) -> Self {
        Self {
            allowed,
            window,
            held: Mutex::new(HashMap::new()),
        }
    }

    /// Count one request against this address, and say whether it was
    /// allowed.
    ///
    /// **Every call that reaches it is counted, not only the ones that go on
    /// to do something.** Both doors answer identically whatever they find,
    /// and a caller who spent nothing on the addresses that turned out to be
    /// uninteresting would learn which ones those are by watching when the
    /// refusal arrives — the enumeration oracle both endpoints exist to
    /// shut, rebuilt out of the limiter. So the count is of requests, which
    /// is a fact about the caller, and the refusal is identical whatever is
    /// in the database.
    pub fn take(&self, from: IpAddr) -> Result<(), TooMany> {
        take_in(
            &mut self.held.lock().unwrap(),
            from,
            self.allowed,
            self.window,
            Instant::now(),
        )
    }

    /// Move this address's window into the past, as if the clock had moved
    /// instead.
    ///
    /// **The clock, not the counter**, and the difference is the whole
    /// reason this exists rather than a `forget`. The next [`take`] runs
    /// production's own [`Spent::renewed`] comparison against a `since` that
    /// is genuinely old, so a stock built through this was built across
    /// windows rather than handed to a test by resetting something.
    ///
    /// [`take`]: Budget::take
    #[cfg(test)]
    pub fn wind_back(&self, from: IpAddr, by: Duration) {
        if let Some(spent) = self.held.lock().unwrap().get_mut(&from) {
            spent.since -= by;
        }
    }
}

/// [`Budget::take`], against a given map, allowance, window and clock.
///
/// Split out for `challenge::open_for`'s reason, three parameters further:
/// [`Budget::take`] is this function with a door's map, allowance, window
/// and the real clock bound, so a test supplying its own is exercising the
/// comparisons production runs rather than a branch written for it. The map
/// is a parameter as well as the clock because the real ones are `static` —
/// a test that swept one would be sweeping whatever else the runner has in
/// flight.
fn take_in(
    held: &mut HashMap<IpAddr, Spent>,
    from: IpAddr,
    allowed: usize,
    window: Duration,
    now: Instant,
) -> Result<(), TooMany> {
    let entry = held
        .remove(&from)
        .map(|spent| spent.renewed(window, now))
        .unwrap_or_else(|| Spent::fresh(now));

    if entry.count >= allowed {
        // Put it back untouched: the window is what the refusal is about,
        // and both dropping the entry and restarting its clock here would be
        // a different limit than the one documented above.
        held.insert(from, entry);
        return Err(TooMany);
    }

    if held.len() >= SWEEP_AT {
        held.retain(|_, spent| now.saturating_duration_since(spent.since) < window);
    }

    held.insert(
        from,
        Spent {
            count: entry.count + 1,
            ..entry
        },
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The allowance and window these cases run against.
    ///
    /// Numbers of this module's own rather than either door's: what is held
    /// here is the counting, and a case that read `signups::ALLOWED` would
    /// quietly become a case about whichever door was edited last.
    const ALLOWED: usize = 5;
    const WINDOW: Duration = Duration::from_secs(15 * 60);

    /// A map of this test's own. See [`take_in`].
    fn nobody_elses() -> HashMap<IpAddr, Spent> {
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
                take_in(&mut held, who, ALLOWED, WINDOW, now),
                Ok(()),
                "request {n} of {ALLOWED} was refused"
            );
        }
        assert_eq!(
            take_in(&mut held, who, ALLOWED, WINDOW, now),
            Err(TooMany),
            "the allowance is not a limit"
        );
    }

    /// **The allowance is the one it was given**, and not a number written
    /// inside the mechanism.
    ///
    /// Two doors share this now and they are deliberately set to different
    /// numbers, so a build that counted to a constant of its own would bound
    /// both of them at whichever one it picked — refusing an office of six at
    /// `signups::ALLOWED`, or handing signup six times what it is supposed to
    /// have. Neither is visible to a case that only ever offers one
    /// allowance.
    #[test]
    fn two_doors_get_the_two_allowances_they_asked_for() {
        let mut small = nobody_elses();
        let mut large = nobody_elses();
        let who = address(9);
        let now = Instant::now();

        for _ in 0..2 {
            take_in(&mut small, who, 2, WINDOW, now).expect("a small allowance");
        }
        assert_eq!(take_in(&mut small, who, 2, WINDOW, now), Err(TooMany));

        for n in 1..=7 {
            assert_eq!(
                take_in(&mut large, who, 7, WINDOW, now),
                Ok(()),
                "request {n} of 7 was refused by a door that allows 7"
            );
        }
        assert_eq!(take_in(&mut large, who, 7, WINDOW, now), Err(TooMany));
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
            take_in(&mut held, who, ALLOWED, WINDOW, began).expect("the allowance");
        }

        for after in [
            Duration::ZERO,
            WINDOW / 2,
            WINDOW - Duration::from_millis(1),
        ] {
            assert_eq!(
                take_in(&mut held, who, ALLOWED, WINDOW, began + after),
                Err(TooMany),
                "{after:?} into the window and the allowance was already back"
            );
        }

        assert_eq!(
            take_in(&mut held, who, ALLOWED, WINDOW, began + WINDOW),
            Ok(()),
            "the window never ends, so this is a lockout rather than a rate limit"
        );
    }

    /// One address running out does not refuse anybody else.
    ///
    /// The control on the case above: five requests refusing the sixth says
    /// nothing about a *key* if the counter is one counter.
    #[test]
    fn an_address_that_has_run_out_does_not_spend_anybody_elses() {
        let mut held = nobody_elses();
        let spent = address(3);
        let fresh = address(4);
        let now = Instant::now();

        for _ in 0..ALLOWED {
            take_in(&mut held, spent, ALLOWED, WINDOW, now).expect("the allowance");
        }
        assert_eq!(
            take_in(&mut held, spent, ALLOWED, WINDOW, now),
            Err(TooMany)
        );
        assert_eq!(
            take_in(&mut held, fresh, ALLOWED, WINDOW, now),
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
            take_in(&mut held, address(n), ALLOWED, WINDOW, now).expect("a first request");
        }
        assert_eq!(
            held.len(),
            many,
            "the fixture did not fill the map, so the sweep below proves nothing"
        );

        // One call a window later, which is the only thing that sweeps.
        take_in(&mut held, address(many), ALLOWED, WINDOW, now + WINDOW).expect("a first request");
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
            take_in(&mut held, halfway, ALLOWED, WINDOW, now).expect("the allowance");
        }
        for n in 1..SWEEP_AT + 16 {
            take_in(&mut held, address(n), ALLOWED, WINDOW, now).expect("a first request");
        }

        // Half a window on: everything above is still live, and the sweep
        // runs because the map is over the threshold.
        let later = now + WINDOW / 2;
        take_in(&mut held, address(SWEEP_AT + 99), ALLOWED, WINDOW, later)
            .expect("a first request");
        assert_eq!(
            take_in(&mut held, halfway, ALLOWED, WINDOW, later),
            Err(TooMany),
            "the sweep forgot an address halfway through its window, which \
             hands a caller a fresh allowance for being busy"
        );
    }

    /// Winding an address back is the clock moving, not the counter being
    /// cleared.
    ///
    /// [`Budget::wind_back`] is how the stock-accumulation case in
    /// `api::auth` builds accounts across more than one window, so what it
    /// does has to be exactly what a window passing does — otherwise that
    /// case is driving a fixture rather than the product. Here: spend the
    /// allowance, wind back by less than the window and it is still spent;
    /// wind back by the window and it is back.
    #[test]
    fn winding_an_address_back_is_the_window_passing() {
        let budget = Budget::of(ALLOWED, WINDOW);
        let who = address(5);

        for _ in 0..ALLOWED {
            budget.take(who).expect("the allowance");
        }
        assert_eq!(budget.take(who), Err(TooMany));

        budget.wind_back(who, WINDOW / 2);
        assert_eq!(
            budget.take(who),
            Err(TooMany),
            "half a window back and the allowance was already renewed"
        );

        budget.wind_back(who, WINDOW);
        assert_eq!(
            budget.take(who),
            Ok(()),
            "a whole window back and the allowance is still spent"
        );
    }
}
