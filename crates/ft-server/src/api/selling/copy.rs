//! Every sentence these four routes say, in one place.
//!
//! Here rather than inline so the set can be read, reviewed and replaced
//! without reading the handlers — the same arrangement
//! [`crate::provisioning::copy`] and `machines::copy` have.
//!
//! ## Where these came from
//!
//! Two of them are the approved onboarding artifact's, **character for
//! character**, and are the strings its screens draw for these two
//! conditions. They are declared here as well as in the client because the
//! client draws its own for a state it already knows it is in, and this is
//! the answer for everything else that reaches one — a second phrasing of one
//! outcome is a second thing to translate and a second thing to get out of
//! step.
//!
//! The rest are new in this change and went through `human-ui-copy`.
//!
//! ## What is deliberately not here
//!
//! **The plan and seat refusals.** Firetower Cloud already has them —
//! *Choose a plan.*, *Enterprise is arranged with us directly. Get in touch.*,
//! *Buy at least one seat.*, *Get in touch for more than 50 seats.* — written
//! for a customer to read, and `translate` passes its `message` through
//! unchanged. Restating them here would be two sets of words for one refusal
//! and only one of them would ever get corrected.

/// The card was refused.
///
/// The artifact's, verbatim. Four words, and the remedy is the button beside
/// it rather than a second clause: the screen draws **Change card**, which
/// opens the provider's own portal, because that is where a card is changed.
///
/// The fact that matters beyond the four words — that nothing was subscribed
/// — is carried by the screen the person is still on rather than by this
/// sentence, and by Firetower Cloud's own `PAYMENT_DECLINED` where the
/// sentence is all there is.
pub const DECLINED: &str = "Your card was declined.";

/// Firetower Cloud did not answer.
///
/// The artifact's, verbatim, and it names the provider rather than us on
/// purpose: what is wrong, and what would be right. Used on both the calls
/// that can hit it — creating the organisation and recording the payment —
/// *"because it is one condition"*. Nothing was charged either time, and the
/// screen the person is on shows that.
pub const PROVIDER_SILENT: &str = "The payment provider didn't answer. Try again.";

/// Somebody who already has an organisation asked to create one.
///
/// The mirror of the client's `NO_ORGANISATION` — *You are not in an
/// organisation* — so the two read as one pair. No remedy, because there is
/// nothing to do: they have one, and the screen that offers this is one they
/// cannot reach.
///
/// Adding a second organisation is a separate journey and is not this route.
pub const ALREADY_IN_AN_ORGANISATION: &str = "You are already in an organisation.";

/// An organisation that does not exist, or one the caller does not
/// administer.
///
/// **Deliberately one sentence for both.** Distinguishing them would say
/// whether an organisation exists on this installation to somebody who has no
/// business knowing, which is the argument `tenants::owned` makes one
/// repository along.
pub const NO_SUCH_ORGANISATION: &str = "No such organisation.";

/// This deployment does not sell organisations.
///
/// Unreachable through the router, which mounts none of these without a
/// Firetower Cloud to sell through. It exists because a handler needs a value
/// and because a second way to reach one is one route registration away.
pub const NOT_SOLD_HERE: &str = "Organisations are not sold here.";

/// No session.
///
/// `api::auth::me`'s own words, reused rather than rephrased: it is the same
/// condition and the client reads the **code** for it anyway.
pub const NOBODY_IS_SIGNED_IN: &str = "nobody is signed in";

/// The caller has no address to be looked up by.
///
/// `Accounts::adopt_organization` finds the person to administer the new
/// organisation **by address**, and an account made before one was asked for
/// has none. Unreachable from the signup flow, which is an address from its
/// first step — but it is reachable by an installation's first administrator,
/// and a refusal with no remedy in it would be a dead end.
pub const NEEDS_AN_ADDRESS: &str = "Add an email address to your account first.";
