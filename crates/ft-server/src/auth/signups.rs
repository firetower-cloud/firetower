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
//! ## What this bounds, and what it does not
//!
//! **The rate accounts are manufactured, and not the stock of them.** That
//! distinction was written down as this module's residual when it shipped
//! and it was right: accounts accumulate across windows, and every
//! password-less account stays a five-codes-per-window faucet through
//! `POST /auth/first-signin` for as long as it has no password. One address
//! making its five an hour for a day owns roughly 480 of them, and could
//! then ask all of them for everything they are entitled to from the one
//! address, in one window, through an endpoint with no caller-keyed limit on
//! it at all.
//!
//! [`crate::auth::first_signins`] is the bound on *that*, and the two are
//! different judgements: this one is about how many organisations one
//! address may try to buy, that one is about how many colleagues may accept
//! an invitation at once. They are deliberately not the same number and
//! deliberately not one budget.
//!
//! ## Why the key is the peer address
//!
//! Two keys were considered and one of them is not a limit at all.
//!
//! **The address typed into the form** is the caller's to choose, so counting
//! against it bounds nothing: a different local part is a different bucket
//! and there is an infinite supply of them.
//!
//! **The address the request came from** is not chosen by whoever sent it.
//! [`crate::auth::Caller`] is what hands it to a handler.
//!
//! **Behind a proxy that address is the proxy's**, and this budget shipped
//! keyed on it — which on a deployment behind a load balancer made five
//! signups per window the limit for *everybody*, not per caller. That is
//! corrected on `Caller` rather than here, so both doors were fixed at once:
//! `FIRETOWER_CLIENT_ADDRESS_HEADER` names where the caller's address comes
//! from, believed only from inside `FIRETOWER_TRUSTED_PROXY` and indexed
//! from the right so a value the caller prepends is worth nothing. See
//! [`crate::auth::Policy::client_address`].
//!
//! **Five is the right number once the key is right**, which is why it was
//! not raised to paper over the collapse: an office behind one address
//! signing up three people still has two spare.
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
//! [`crate::auth::budget`] is the counting and says why it is a map in this
//! process rather than a table, and what one process can and cannot claim.

use crate::auth::budget::Budget;
use std::net::IpAddr;
use std::sync::OnceLock;
use std::time::Duration;

pub use crate::auth::budget::TooMany;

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

/// Every address that has signed somebody up lately.
pub(crate) fn budget() -> &'static Budget {
    static HELD: OnceLock<Budget> = OnceLock::new();
    HELD.get_or_init(|| Budget::of(ALLOWED, WINDOW))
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
    budget().take(from)
}

/// Move an address's window into the past, for the stock-accumulation case.
///
/// See [`Budget::wind_back`]. A stock of password-less accounts larger than
/// one window's allowance is the premise
/// `crate::auth::first_signins` exists for, and this is how `api::auth`
/// builds one through the real endpoint rather than by writing rows.
#[cfg(test)]
pub fn wind_back(from: IpAddr, by: Duration) {
    budget().wind_back(from, by);
}
