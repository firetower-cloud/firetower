//! How many first-sign-in codes one network address may ask for, and why
//! this door needs a bound of its own at all.
//!
//! ## The residual [`crate::auth::signups`] left open
//!
//! That budget bounds **the rate accounts are manufactured. It does not
//! bound the stock of them**, and the difference is the whole of this
//! module.
//!
//! Accounts accumulate. Five an hour is 480 a day from one address, every
//! one of them password-less, and a password-less account is a fresh
//! [`crate::auth::challenge`] allowance of five codes per fifteen minutes
//! that nothing ages out. `POST /auth/first-signin` is unauthenticated, it
//! is what turns one of those accounts into an email, and before this it had
//! **no caller-keyed limit at all** — so one address with a day's stock
//! behind it could ask for roughly 2,400 codes inside one window, to
//! addresses it chose, out of this deployment's relay.
//!
//! The damage is the one the signup ticket named and is unchanged: **the
//! sending domain's reputation**, which is slow and expensive to get back.
//!
//! ## Why it is keyed here and not at `challenge::open`
//!
//! [`crate::auth::challenge::open`] is where the five-per-account allowance
//! lives, and bounding *it* by caller would protect every code-issuing path
//! at once. That is exactly why it is wrong, and `signups` declined it for
//! this reason: `open_challenge` and `first_signin` are reached on **every
//! installation**, signed up or not, so a limit there would start refusing
//! an invited person completing their account on a self-hosted office of
//! six. That reasoning was right and it still is.
//!
//! ## Inert where signup is not offered, which is how this one is affordable
//!
//! `signups` made its budget safe by consulting it **after**
//! `signup_is_offered`, so nothing is counted on an installation that sells
//! nothing. This one is reached on a door that *is* offered everywhere, so
//! the ordering trick is not available — and the gate is taken instead.
//!
//! **The budget is consulted only where `billing.is_on()`**, which is the
//! `FIRETOWER_BILLING_URL` half of `signup_is_offered` and the one condition
//! that separates a deployment anybody can mint an account on from one where
//! every account arrives by invitation. A self-hoster has never set it, so
//! on their installation this module is not reached, nothing is counted,
//! nothing is remembered, and the invitation path is byte-for-byte what it
//! was. `api::auth::tests::a_deployment_that_invites_rather_than_sells_
//! spends_nobodys_allowance` is what holds it, on
//! `a_deployment_that_sells_nothing_spends_nobodys_allowance`'s model.
//!
//! **What that costs, said out loud:** a cloud deployment that turned
//! `FIRETOWER_BILLING_URL` off would stop counting, and the stock already
//! built would be harvestable again. Turning billing off is also what makes
//! signup refuse every call, so no new stock can be built — and it is an
//! operator's deliberate act, not a state anybody reaches by accident.
//!
//! ## The bound, and how many colleagues it lets in at once
//!
//! See [`ALLOWED`].
//!
//! ## **On Firetower Cloud this is currently keyed on the load balancer**
//!
//! Not a risk. The state today, and it is the first thing to fix after this.
//!
//! [`crate::auth::Caller`] is the peer of the TCP connection, and nothing in
//! this crate reads a forwarded-for header — `signups` says so where
//! `Caller` is defined, and the reason it gives is still true: the only
//! upstream list here is `FIRETOWER_TRUSTED_PROXY`, which is about
//! *identity* rather than about addresses.
//!
//! Production sits behind a Google external HTTPS load balancer and admits
//! only the front-end ranges on the control plane's port, so **the peer is
//! always a front end and never the customer.** Both budgets therefore
//! collapse onto one key:
//!
//! * `signups` is five signups per fifteen minutes **for the whole
//!   deployment**, not per caller;
//! * this one is [`ALLOWED`] codes per fifteen minutes **across every
//!   organisation**, so one customer onboarding a team can refuse another's.
//!
//! **The bound is not what is wrong; the key is.** Every measurement behind
//! these numbers was taken where the peer genuinely is the client, and they
//! all hold once the key is right. Keyed on a load balancer this is still
//! strictly better than what it replaces — before it there was no limit on
//! this endpoint at all, and an unbounded amplifier is worse than a shared
//! one — but it is not the protection the numbers describe.
//!
//! **What fixing it needs**, and it belongs to `Caller` rather than to
//! either budget, so it fixes both: an address header believed only from
//! inside `FIRETOWER_TRUSTED_PROXY`, indexed **from the right** by a
//! configured number of trusted hops, falling back to the peer whenever it
//! cannot be satisfied. Indexing from the left is the trap — `X-Forwarded-For`
//! is caller-controllable, a value the client prepends sits in front of the
//! one the proxy appended, and a limiter that read it would hand every
//! request a fresh allowance while looking present. `crate::auth` already
//! refuses outright rather than guessing when its *identity* header arrives
//! twice, for exactly this reason, and that is the precedent to follow.
//!
//! Self-hosted installations must keep using the peer, unconfigured and
//! unchanged — which this module is already inert for.
//!
//! ## What is not bounded here

//!
//! `POST /auth/first-signin/answer` and `.../password` send nothing. They are
//! reached only by somebody holding a code that was emailed, and neither
//! amplifies anything, so neither is counted. The amplifier is the one
//! endpoint that hands a message to the relay.

use crate::auth::budget::Budget;
use std::net::IpAddr;
use std::sync::OnceLock;
use std::time::Duration;

pub use crate::auth::budget::TooMany;

/// How many first-sign-in codes one address may ask for inside a [`WINDOW`].
///
/// **The number to state is not this one.** What makes a bound on a shared
/// network address reviewable is *how many colleagues can accept an
/// invitation at once*, so: a hundred and fifty is
///
/// * **150 colleagues each asking once**, which is the ordinary case — the
///   code arrives and they use it;
/// * **75 each asking twice**, which is the first code going to spam, or
///   somebody being slow enough that it expired;
/// * **50 each asking three times**;
/// * **30 each exhausting the [`challenge::issued`] codes they are
///   personally entitled to**, which means the relay delivered nothing for
///   any of them — a mail outage rather than a rate limit.
///
/// It degrades in that order, and the common case is the first.
///
/// **It is set from the customer rather than from an office.** Firetower
/// Cloud sells seats to teams, and the onboarding that has to work is a
/// company buying twenty or fifty of them, inviting everybody, and the whole
/// team accepting the same afternoon from one office network. Inviting
/// *emails* each of them (`api::invitations`), so a burst at this door is
/// what the product manufactures rather than an edge case; and
/// [`challenge::open`] replaces the code but still counts it, so a resend is
/// a second message and not a replacement. Twenty seats where every one of
/// them needs a second code is forty requests from one address, and a bound
/// that refused it would be a certainty traded for a risk: the company has
/// paid, and what they see is their colleagues unable to join.
/// `api::auth::tests::a_twenty_seat_organisation_onboards_from_one_office_
/// network` drives exactly that, and it clears this bound by nearly four
/// times.
///
/// **What it leaves a caller who is not a company, and why the size of it
/// matters less than it looks.** A hundred and fifty messages per address
/// per window, against the ~2,400 a day's accumulated stock bought before
/// it. But the win is not the ratio. Before this, the ceiling was
/// `stock × challenge::issued()` and **it grew for as long as the caller
/// kept signing up** — 480 accounts after a day is 2,400 a window, a week is
/// sixteen thousand, and nothing ever ages an account out. It is now flat:
/// a hundred and fifty, whatever the stock, for ever. **That is the residual
/// closed.** The particular figure is a tuning decision that can be lowered
/// the day somebody has data saying it should be, without any of this moving.
///
/// A thousand source addresses are still a thousand allowances; see
/// [`crate::auth::budget`] for what one process does and does not claim.
///
/// **It is deliberately not below what signup already permits**, which the
/// assertion under it holds. One address may make [`signups::ALLOWED`]
/// accounts in a window and each is entitled to [`challenge::issued`] codes,
/// so a bound under that product would refuse a caller for doing no more
/// than the budget beside it had just let them do — two speed bumps on one
/// path disagreeing about the same request.
///
/// [`signups::ALLOWED`]: crate::auth::signups::ALLOWED
/// [`challenge::issued`]: crate::auth::challenge::issued
/// [`challenge::open`]: crate::auth::challenge::open
pub const ALLOWED: usize = 150;

const _: () = assert!(
    ALLOWED >= crate::auth::signups::ALLOWED * crate::auth::challenge::issued(),
    "a first-sign-in bound under what one address may sign up, times the codes \
     each of those accounts is entitled to, refuses a caller for doing exactly \
     what auth::signups just permitted. Raise this one or lower that one."
);

/// How long those codes are counted over.
///
/// `challenge`'s window, the password lockout's and
/// [`crate::auth::signups::WINDOW`]: four speed bumps on one path should not
/// have four ideas of how long "a while" is. It is also the window the
/// amplification is measured in.
pub const WINDOW: Duration = Duration::from_secs(15 * 60);

/// Every address that has asked for a first-sign-in code lately.
///
/// **Its own map, not `signups`'.** Sharing one would mean five signups
/// spent a sixth of an office's codes and an office's codes shut signup, so
/// a number chosen for one door would be silently enforcing the other.
fn budget() -> &'static Budget {
    static HELD: OnceLock<Budget> = OnceLock::new();
    HELD.get_or_init(|| Budget::of(ALLOWED, WINDOW))
}

/// Count one asked-for code against this address, and say whether it was
/// allowed.
///
/// **Every call that reaches it is counted, not only the ones that send.**
/// `first_signin` answers the same 200 for an address with no account, one
/// over its own allowance and one that gets a message, and a budget that
/// charged only for the third would hand back the oracle the uniform answer
/// exists to shut: a caller could probe addresses for nothing and read off
/// which ones have an account waiting by watching when the refusal arrives.
/// So the count is of requests, which is a fact about the caller.
pub fn take(from: IpAddr) -> Result<(), TooMany> {
    budget().take(from)
}

/// Move an address's window into the past, for the stock-accumulation case.
///
/// See [`Budget::wind_back`]. Exposed because the case that matters lives in
/// `api::auth`, where the handler is.
#[cfg(test)]
pub fn wind_back(from: IpAddr, by: Duration) {
    budget().wind_back(from, by);
}
