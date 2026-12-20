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

/// Firetower Cloud asked for a subscription to be re-checked without this
/// deployment's provisioning credential.
///
/// **The sibling of [`crate::provisioning::copy::NEEDS_THE_CREDENTIAL`], and
/// held to its two decisions rather than to this module's.** Not configured,
/// absent, empty, wrong, or the header twice: one status, one sentence. A
/// refusal that told *"this deployment has no credential"* apart from *"that
/// is not it"* would be an oracle, and naming the variable would hand a
/// stranger the instructions for the one door here that needs no account.
///
/// **Not the organisation-creation sentence reused**, because it says
/// *creating an organisation* and this call creates nothing. One sentence
/// covering two doors would be a sentence that is wrong at one of them, and
/// the operator reading it in a log is the person who has to act on it.
///
/// The reader is an operator rather than a customer: no screen reaches this,
/// and nobody who could see it has a session. `api::organizations::Door` is
/// what pairs it with the endpoint.
pub const NEEDS_THE_CREDENTIAL_TO_RE_CHECK: &str =
    "Re-checking a subscription needs this Firetower's provisioning credential.";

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

/// Asked to delete the organisation this Firetower runs as.
///
/// `installation.org_id` references `organizations(id)` with `on delete
/// cascade`, so that delete takes the `installation` row with it and the
/// control plane comes back up with nothing to be. Reachable by the most
/// privileged account there is: on a cloud deployment the first
/// administrator administers exactly this organisation.
///
/// **Two sentences, and the second is the one that stops somebody looking
/// for a way round it.** Without it this reads as a permission the right
/// person could be given. There is no remedy because there is nothing to do,
/// and inventing one would be worse than saying so.
pub const THE_INSTALLATIONS_OWN_ORGANISATION: &str =
    "This is the installation's own organisation. Deleting it would delete \
     the installation.";

/// Asked to delete an organisation that still has something running.
///
/// **A refusal that names what is in the way**, because *cannot delete* sends
/// somebody looking for a button that does not exist while *2 machines and a
/// subscription* sends them to the two screens that do.
///
/// ## Why both halves are refusals rather than things this handler undoes
///
/// **The machines.** A rented machine is held by a lease on the `hosts` row,
/// and `hosts` cascades from `organizations` — so deleting would destroy the
/// only record of the lease while Firetower Cloud goes on charging for a
/// Hetzner server, with nothing left anywhere that could release it.
/// Releasing them here is not a substitute: a release can answer *at the end
/// of the term already paid for*, which leaves exactly that orphan.
///
/// **The subscription.** This route used to cancel it on the way through.
/// The owner's ruling is that it should not: *"the user should have no
/// active subscription, no active machine, so the user has to destroy
/// everything on his own before."* Cancelling somebody's billing as a side
/// effect of a different request is a decision taken for them, and there is
/// no undo — the remainder of a paid period is not credited back.
///
/// ## The counting
///
/// Machines are counted and named; the subscription is one or none, so it is
/// named without a number. The remedy sentence lists only the parts that are
/// actually in the way, which is why there are three shapes rather than one
/// with everything in it.
///
/// Nothing here explains what a subscription is. Somebody who bought one
/// knows, and the screen they need is the one the word points at.
pub fn still_in_the_way(machines: usize, subscription: bool) -> String {
    match (machines, subscription) {
        (0, _) => "This organisation still has an active subscription. Cancel it first.".into(),
        (1, false) => "This organisation is still renting a machine. Release it first.".into(),
        (n, false) => {
            format!("This organisation is still renting {n} machines. Release them first.")
        }
        (1, true) => "This organisation still has a machine and a subscription. Release the \
             machine and cancel the subscription first."
            .into(),
        (n, true) => format!(
            "This organisation still has {n} machines and a subscription. Release the machines \
             and cancel the subscription first."
        ),
    }
}

/// Firetower Cloud could not say whether this organisation is still being
/// billed.
///
/// **Refused rather than deleted**, and the direction is the whole of it: a
/// delete that went ahead on *we could not find out* would leave a
/// subscription charging a card every month with nothing in this database
/// naming the organisation it is for, and no screen that could cancel it.
/// Waiting costs the person a few minutes.
pub const CANNOT_TELL_WHAT_IS_RUNNING: &str =
    "We could not reach Firetower Cloud to check what this organisation is \
     still paying for. Nothing was deleted. Try again.";

/// The delete itself failed.
///
/// **Its own sentence rather than the error's.** `api::ApiError`'s
/// `From<anyhow::Error>` would pass the database's words through to somebody
/// who has just typed a word to destroy their company's work, and
/// "error returned from database: ..." is not that. The detail stays in the
/// log line beside it, which is where an operator looks.
///
/// Two sentences and no third: nothing was taken away, nothing was
/// cancelled, and the same request is safe to send again. It replaces
/// `ENDED_BUT_NOT_DELETED`, whose whole content was that the billing had
/// stopped and the delete had not — a window this route no longer has,
/// because it no longer cancels anything.
pub const NOT_DELETED: &str = "The organisation was not deleted. Try again.";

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
