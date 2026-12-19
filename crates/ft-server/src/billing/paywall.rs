//! Whether a request may act in this organisation at all, given that
//! somebody has to have paid for it.
//!
//! # The hardest standing constraint on this seam: no regression for
//! self-hosters
//!
//! **Almost every Firetower is self-hosted, and a paywall that leaked onto
//! one would be a worse day than any number of free accounts.** Read that as
//! a rule rather than as a preference, because it is the thing this module is
//! shaped around rather than something it is careful about.
//!
//! The rule is held by construction and not by a check anybody has to
//! remember: [`Paywall::default`] is a deployment that sells nothing, it
//! refuses nobody, and it is what every [`crate::auth::Gate`] assembled
//! without a [`Selling`] carries. A self-hosted installation sets neither
//! `FIRETOWER_CLOUD_URL` nor `FIRETOWER_TO_CLOUD_TOKEN`, so `AppState::
//! selling` is `None`, so this is [`Paywall::nothing_is_sold`], so
//! [`Paywall::admits`] answers yes before it has looked at anything — no
//! query, no network, no column read, nothing in the log. The
//! `subscription_seen_at` column is null on every row of every such
//! installation and is never read.
//!
//! `a_self_hosted_installation_is_never_gated` is that asserted, and it is
//! one of the two tests a mutation run has to redden.
//!
//! ## Why `selling` and not `billing.is_on()`
//!
//! The two agree on every deployment that starts — `billing::Billing::
//! from_env` refuses a deployment where they disagree — so the choice is
//! about which one *means* the right thing rather than which one is set.
//!
//! [`crate::billing::Billing`] is an address a browser is sent to. It says
//! *somebody can buy here*. `AppState::selling` is a client that can ask
//! Firetower Cloud whether a particular organisation did. A gate wants the
//! second, and the difference is not academic: a gate mounted on the first
//! could refuse an organisation with nothing it could ever ask to let it
//! back in. The condition for refusing somebody and the ability to stop
//! refusing them should be the same object, and here it is literally the
//! same `Option`.
//!
//! # What it asks, which is less than it could
//!
//! *Is this organisation paid for.* Never how much, never which plan, never
//! whose card. [`crate::billing::cloud`]'s module rule — no Stripe key, no
//! price and no card in this repository — is unchanged by this module, which
//! reads two fields of [`Subscription`] and ignores the other six.
//!
//! # Where the answer comes from, and what an outage does
//!
//! Asking Firetower Cloud on every request is not viable: it is a network
//! hop on the hot path, and an outage there would lock out every paying
//! customer on the installation. So the answer is cached in this
//! installation's own database, on `organizations.subscription_seen_at`, and
//! **the outage question is answered by which side of that column a request
//! falls on**:
//!
//! | this installation has | Firetower Cloud says | outcome |
//! |---|---|---|
//! | a confirmation, fresh | *not asked* | **admitted**, with no network at all |
//! | a confirmation, stale | *not waited for* | **admitted**, and refreshed behind the request |
//! | a confirmation, stale | `canceled` | the column is cleared; refused from the next request |
//! | a confirmation, stale | nothing — it is down | **admitted**. The confirmation stands |
//! | nothing | a live subscription | the column is written; **admitted** |
//! | nothing | no subscription | **refused** |
//! | nothing | nothing — it is down | **refused** |
//!
//! **Fail open or fail closed is not one decision here, and that is the
//! point.** It is decided by whether this installation has ever seen a
//! payment for this organisation:
//!
//! * **Open where it has.** A Stripe or network blip cannot lock out a
//!   paying customer, because nothing is asked about them — their
//!   confirmation is a column in the database they are already querying. The
//!   blip has to outlast [`CONFIRMED_FOR`] before it is even noticed, and
//!   then it still admits them.
//! * **Closed where it has not.** An organisation this installation has
//!   never seen a payment for is refused whether the far side answers or
//!   not. The hole does not reopen for the length of an outage, which is
//!   what it would do if "we could not find out" were generous.
//!
//! Taking a single answer for both would be wrong in one direction or the
//! other: fail closed everywhere locks out customers who are paying, and
//! fail open everywhere means a Stripe blip is a free-Firetower window
//! advertised by its own status page.
//!
//! # A cache, and deliberately not a latch
//!
//! `subscription_seen_at` is a **timestamp and not a boolean**, and that is
//! the whole of a hazard rather than a preference. A boolean cannot be
//! stale, so a boolean can only be a one-way latch — and a one-way latch
//! turns *cancel your plan* into *free Firetower for ever*. The owner's
//! billing page is about to put a one-click cancel in front of every
//! customer, so a latch would be the same hole this module closes, arriving
//! through the front door.
//!
//! So a confirmation expires after [`CONFIRMED_FOR`], is re-asked, and the
//! answer is written back **in both directions**: a live subscription
//! refreshes it, and a `canceled` one writes null and closes the gate again.
//!
//! ## What is missing for that to fire, which is not in this repository
//!
//! **Today the only thing that makes Firetower Cloud answer `canceled` is
//! deleting the organisation**, and that deletes the row here as well — so
//! the clearing path above is correct, tested, and currently unreachable in
//! production. The reason is one repository along and worth meeting here
//! rather than from a customer who has not paid since March:
//!
//! `ft-cloud-api` writes `organisation_subscriptions.status` from exactly
//! three places — `record_stripe_subscription` at purchase, `set_seats`, and
//! `record_cancellation`, whose only caller is `DELETE /v1/organisations/
//! {orgId}/subscription`, whose only caller is this control plane's
//! delete-an-organisation flow. Its Stripe webhook routes
//! `customer.subscription.*` into `tenants::upsert_subscription`, which
//! writes the **`subscriptions`** table of the hosted console estate and
//! never touches `organisation_subscriptions`.
//!
//! So somebody who cancels in Stripe's own Customer Portal — which
//! `checkout::create_billing_portal` already mints a link to, and which the
//! billing page is about to make one click away — leaves that row reading
//! `active` for ever. **No question this control plane can ask will learn
//! about it.**
//!
//! What is missing is one webhook handler on the far side, routing
//! `customer.subscription.deleted` into `organisation_subscriptions::
//! record_cancellation`. The day it lands, nothing in this repository
//! changes: the next stale re-ask reads `canceled` and the column clears
//! itself. That is why the clearing half is built now rather than left for
//! then — it is the half that is cheap here and expensive to retrofit.
//!
//! # Firetower Cloud can say *ask again*, and that is all it can say
//!
//! [`CONFIRMED_FOR`] is a ceiling on how long a cancelled organisation keeps
//! working, and six hours is a long time to be wrong in. So Firetower Cloud
//! tells this installation when something has happened that could change the
//! answer — a subscription deleted, a status moved, a payment failed, a
//! payment cured — and [`Paywall::ask_again`] asks it the question again
//! there and then instead of waiting the window out.
//!
//! **It invalidates; it does not decide.** What arrives is *your
//! confirmation for this organisation is out of date*, never *refuse this
//! organisation*. The message carries no verdict and there is nothing in it
//! to believe: what it causes is [`ask`], the same call the stale branch
//! above makes, answered by the same [`subscribed`] over the same
//! [`Subscription`]. A webhook that carried a verdict would put this
//! module's policy in two repositories, and the day they disagreed the
//! wrong one would be the one holding the money.
//!
//! **It is a promptness optimisation and not a correctness mechanism, and
//! that is a rule rather than an observation.** Nothing here is load-bearing
//! on it:
//!
//! * a call that is dropped, refused, or lands on a control plane that is
//!   restarting changes nothing at all — the confirmation stands and
//!   [`CONFIRMED_FOR`] expires it on exactly the schedule it does today;
//! * a self-hosted installation has no Firetower Cloud to be told by, no
//!   route to be told on, and a [`Paywall::nothing_is_sold`] that returns
//!   before it has looked at anything;
//! * nothing is *less* correct because this exists. The answer written back
//!   is the far side's own, so the worst an invalidation can do is make this
//!   installation right sooner.
//!
//! Anything that would make a dropped invalidation matter belongs in
//! [`CONFIRMED_FOR`] instead.
//!
//! # A lapsed subscription is a different ticket
//!
//! This module is about an organisation that **never paid at all**. An
//! organisation whose payment later fails, or is disputed, is ticket #31 and
//! has its own `suspended` state, its own retry window and its own
//! decisions about what a customer sees. Nothing here builds that.
//!
//! The one place the two touch is [`subscribed`], which names exactly one
//! provider status — `canceled` — and deliberately none of the others.
//! `past_due`, `unpaid` and `incomplete` all leave an organisation admitted
//! here, because what to do about them is a decision nobody has made. If
//! #31 lands on this mechanism it will be by adding statuses to that one
//! function, which is the shape it should be.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::cloud::{CloudError, Selling, Subscription};
use crate::accounts::Accounts;
use crate::org::Org;

pub mod copy;

/// How long a confirmation from Firetower Cloud is taken on trust before it
/// is asked again.
///
/// **This is the window a cancelled organisation keeps working for**, so
/// shorter is better for the boundary; and each period costs one request per
/// organisation the latency of a call to Firetower Cloud, so longer is
/// better for everything else. Six hours is the balance, and it is a
/// constant rather than a literal because the argument for moving it is a
/// real one that somebody will have.
///
/// It costs a paying customer nothing either way: a stale confirmation
/// admits the request and is refreshed *behind* it, so nobody waits for this
/// and nobody is refused because of it.
pub const CONFIRMED_FOR: chrono::Duration = chrono::Duration::hours(6);

/// How long one unanswered question stops the next one being asked.
///
/// **Against our own far side rather than against a caller.** An
/// organisation that is not paid for is refused on every request, and
/// without this every one of those requests would be a fresh call to
/// Firetower Cloud: a tab left reloading on the paywall would be a load
/// generator pointed at the service that takes the money, and each request
/// would hang for [`crate::billing::cloud`]'s thirty-second patience first.
///
/// Recorded **before** the call rather than after it, so that a hundred
/// requests arriving together make one call and not a hundred. The other
/// ninety-nine are refused on the strength of there being no confirmation,
/// which is what they would have been refused on anyway.
const ASK_AGAIN_AFTER: Duration = Duration::from_secs(30);

/// Whether an organisation may be acted in, and the one thing that decides
/// it.
///
/// Cheap to clone — it is three handles and a map — because
/// [`crate::auth::Gate`] holds one and the gate is cloned per request by
/// `axum::middleware::from_fn_with_state`.
#[derive(Clone)]
pub struct Paywall(Option<Arc<Selling>>, Option<Arc<Checks>>);

/// The parts that only exist on a deployment that sells organisations.
struct Checks {
    accounts: Accounts,
    /// Which organisation this Firetower **is**, asked through the component
    /// whose job that already is.
    ///
    /// **Deliberately a [`crate::db::Db`] and not an `org::Home` of this
    /// module's own**, and the reason is a pin rather than a preference.
    /// `isolation::resolution::INSTALLATION_KEYED` names every component
    /// that can resolve the installation's organisation, and its other half
    /// — `every_installation_keyed_component_is_moved_by_acting_in` —
    /// requires each of them to be re-keyed to the request's organisation at
    /// the door. **This one must not be.** The installation's organisation
    /// is the *answer* here, not a default that needs moving off: it is one
    /// side of a comparison whose other side is the request's organisation,
    /// and a handle that answered the caller's would exempt every
    /// organisation from the paywall.
    ///
    /// So rather than add a third category to that pin, this asks `Db`,
    /// which is already on the list with its reasons and already caches the
    /// lookup. The `Db` handed over at start-up is the installation's, and
    /// `AppState::acting_in` clones this whole `Paywall` rather than
    /// re-keying anything inside it — see the note on the field there, which
    /// is the other end of this sentence.
    db: crate::db::Db,
    /// When each organisation was last asked about and not confirmed.
    ///
    /// A `std::sync::Mutex` and not a `tokio` one: every critical section
    /// here is a hash lookup with no `await` in it, which is the case the
    /// standard mutex is for and the case tokio's own documentation points
    /// at it for.
    asked: Mutex<HashMap<String, Instant>>,
}

impl Default for Paywall {
    /// A deployment that sells nothing, which is almost every Firetower.
    ///
    /// The important default in this file. Every `Gate` built without one of
    /// these — the three in `upgrade.rs`, the fixtures in the test modules —
    /// gets a paywall that refuses nobody, so adding this field cannot gate
    /// a path by being forgotten at a construction site.
    fn default() -> Self {
        Self::nothing_is_sold()
    }
}

impl std::fmt::Debug for Paywall {
    /// Whether it is on, and never the client — which holds a credential.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Paywall")
            .field("sells_organisations", &self.0.is_some())
            .finish()
    }
}

/// What a request is allowed to do in an organisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Carry on. Either this deployment sells nothing, or this organisation
    /// is not one that is sold, or somebody has paid for it.
    Allowed,
    /// This organisation has never been paid for, so there is nothing here
    /// to act in yet.
    Unpaid,
}

impl Paywall {
    /// The one for a deployment with no Firetower Cloud to ask.
    ///
    /// **It admits everybody and it does so without looking at anything.**
    /// See the module header: this is the self-hosted guarantee, held as a
    /// variant rather than as a condition somebody has to keep remembering.
    pub fn nothing_is_sold() -> Self {
        Self(None, None)
    }

    /// The one for a deployment that sells organisations.
    ///
    /// Takes the same `Option` `AppState::selling` holds, so a caller cannot
    /// turn the gate on for a deployment that has nothing to ask: `None`
    /// here is [`Self::nothing_is_sold`] and nothing else.
    pub fn selling(selling: Option<Arc<Selling>>, accounts: Accounts, db: crate::db::Db) -> Self {
        let checks = selling.as_ref().map(|_| {
            Arc::new(Checks {
                accounts,
                db,
                asked: Mutex::new(HashMap::new()),
            })
        });
        Self(selling, checks)
    }

    /// Whether anything here is gated at all.
    ///
    /// For `api::auth::me`, which reports the answer to the client so that
    /// `Gate` can route somebody back to the buy flow rather than letting
    /// them walk into a wall of refusals.
    pub fn sells_organisations(&self) -> bool {
        self.0.is_some()
    }

    /// May a request act in this organisation?
    ///
    /// **Three ways to be allowed, checked cheapest first**, and the first
    /// two are the guarantees this module exists to hold rather than
    /// optimisations:
    ///
    /// 1. this deployment sells nothing — see the module header;
    /// 2. this is the installation's **own** organisation;
    /// 3. Firetower Cloud has confirmed a subscription, recently enough.
    ///
    /// `Err` is a failure of this installation's **own** database, and is
    /// deliberately not folded into [`Admission::Unpaid`]: a database that
    /// cannot be read has already broken the request, and telling somebody
    /// their organisation is not paid for because a disk filled up is a
    /// refusal that sends them to a payment page to fix a server fault. A
    /// Firetower Cloud outage is *not* an error here — it is an answer, and
    /// which answer is the table in the module header.
    pub async fn admits(&self, org: &Org) -> anyhow::Result<Admission> {
        // **1. Nothing is sold here.** Before any lookup at all, so that a
        // self-hosted installation does no work and cannot be refused by a
        // later line that is wrong.
        let (Some(selling), Some(checks)) = (&self.0, &self.1) else {
            return Ok(Admission::Allowed);
        };

        // **2. The installation's own organisation, which nobody bought.**
        //
        // `installation.org_id` belongs to the box rather than to a
        // customer: the `admin` account administers it, no checkout ever
        // named it, and `create_my_organisation` refuses to register it for
        // billing. Gating it would lock the operator out of their own
        // deployment on a cloud control plane — where the first
        // administrator administers exactly this organisation and nothing
        // else — and it would do so on the very first request after an
        // upgrade.
        //
        // **This is the same trap the delete feature had to refuse**, and
        // the entry there (`api::selling::delete_my_organisation`, step 2)
        // is the same reasoning about the same row. It is checked rather
        // than assumed for that feature's reason: it is reachable by the
        // most privileged account there is, and nothing else would stop it.
        //
        // Cached inside `Db`, so this is a column read once per process and
        // a clone thereafter. An installation with no `installation` row is
        // first boot, where there is nobody signed in to refuse — the error
        // propagates and the request fails as it already would.
        if org.as_str() == checks.db.org().await? {
            return Ok(Admission::Allowed);
        }

        // **3. What we were last told, and how long ago.**
        //
        // A primary-key read of one column. This is the whole cost of the
        // gate for every paying customer on every request: no network, and
        // nothing that a Firetower Cloud outage can reach.
        let seen = checks.accounts.subscription_seen(org).await?;

        if let Some(seen) = seen {
            if chrono::Utc::now() - seen < CONFIRMED_FOR {
                return Ok(Admission::Allowed);
            }
            // **Stale, and admitted anyway while it is re-asked.**
            //
            // The request does not wait: somebody who has paid should not
            // meet a thirty-second pause once every six hours because of a
            // question that is not about them. The refresh runs behind it
            // and writes the answer back — including, when the answer is
            // `canceled`, clearing the column so the *next* request is
            // refused.
            //
            // An outage means the refresh fails, the column keeps its old
            // value, and this branch is taken again next time: the
            // confirmation stands and keeps being re-asked, which is exactly
            // "a blip must not lock out a paying customer".
            self.refresh_behind(org.clone());
            return Ok(Admission::Allowed);
        }

        // **Nothing on record.** Either this organisation has never been
        // paid for — the hole — or it has just been paid for and the client
        // never got as far as recording it, which is somebody who *has* been
        // charged and must not meet a paywall. The two are told apart by
        // asking, and asking is worth a wait here because this is not a path
        // a paying customer is on twice.
        if !self.may_ask(checks, org) {
            return Ok(Admission::Unpaid);
        }
        Ok(match ask(selling, &checks.accounts, org).await {
            Some(true) => Admission::Allowed,
            // No subscription, or Firetower Cloud could not say. **Closed**,
            // for an organisation this installation has never seen a payment
            // for — see the module header on why this one is not the same
            // decision as the stale branch above.
            _ => Admission::Unpaid,
        })
    }

    /// Whether this organisation may be asked about now, recording that it
    /// was.
    ///
    /// Taken and released around a hash lookup, with no `await` inside —
    /// see [`Checks::asked`].
    fn may_ask(&self, checks: &Checks, org: &Org) -> bool {
        let now = Instant::now();
        let mut asked = checks.asked.lock().expect("billing.paywall.asked");
        if let Some(last) = asked.get(org.as_str()) {
            if now.duration_since(*last) < ASK_AGAIN_AFTER {
                return false;
            }
        }
        asked.insert(org.as_str().to_string(), now);
        true
    }

    /// **Firetower Cloud says what we were last told about this
    /// organisation is out of date.** Ask it again, now.
    ///
    /// The push half of [`CONFIRMED_FOR`], and the whole of what this
    /// installation does with an invalidation. The module header carries the
    /// argument; the three things worth having in front of the code are:
    ///
    /// **It invalidates, it does not decide.** The caller supplies an
    /// organisation and nothing else — no status, no verdict, no reason.
    /// What happens next is [`ask`], which is the same call the stale branch
    /// of [`Self::admits`] makes and writes the same answer in both
    /// directions: a live subscription refreshes the confirmation, an ended
    /// one clears it, and a far side that cannot say leaves it alone.
    ///
    /// **Nothing is load-bearing on it arriving.** A caller that never calls,
    /// calls and is dropped, or calls a control plane that is restarting
    /// leaves this installation exactly as it is today — holding a
    /// confirmation that [`CONFIRMED_FOR`] will expire on its own schedule.
    /// That is why there is nothing to report back and no failure to retry.
    ///
    /// **Deliberately not behind [`ASK_AGAIN_AFTER`].** That budget stands
    /// between *unauthenticated request traffic* and the service that takes
    /// the money — a tab left reloading on the paywall. This is a
    /// credentialed call from Firetower Cloud itself, one per provider
    /// event, and coalescing it into an ask that happened twenty seconds ago
    /// would mean a cancellation arriving just after a routine refresh was
    /// silently dropped — which is the six-hour window this exists to close,
    /// reopened at a thirtieth of the size and far harder to see.
    ///
    /// A self-hosted installation never reaches the body: there is no route
    /// to call this from — `api::router_for` merges `selling::router()` only
    /// with a `Selling` — and no `Selling` to ask with if there were.
    pub async fn ask_again(&self, org: &Org) {
        let (Some(selling), Some(checks)) = (&self.0, &self.1) else {
            return;
        };
        ask(selling, &checks.accounts, org).await;
    }

    /// Re-ask about an organisation whose confirmation has gone stale,
    /// without the request waiting for it.
    ///
    /// Behind the same budget the blocking ask uses, so a stale organisation
    /// under load spawns one of these and not one per request.
    ///
    /// Nothing is reported back: the request this was started from has
    /// already been admitted, correctly, on a confirmation that is still the
    /// best thing known. What this changes is the *next* request, by writing
    /// to the column that one will read.
    fn refresh_behind(&self, org: Org) {
        let (Some(selling), Some(checks)) = (self.0.clone(), self.1.clone()) else {
            return;
        };
        if !self.may_ask(&checks, &org) {
            return;
        }
        tokio::spawn(async move {
            ask(&selling, &checks.accounts, &org).await;
        });
    }
}

/// Ask Firetower Cloud about one organisation and write down what it said.
///
/// `Some(true)` is a live subscription, `Some(false)` is a definite *no*,
/// and `None` is *could not find out* — three outcomes rather than two,
/// because the caller above answers an outage differently depending on what
/// it already knows.
///
/// **It writes in both directions.** A confirmation refreshes the column; a
/// definite no clears it, which is what re-closes the gate on an
/// organisation whose subscription has ended. An outage writes nothing at
/// all, leaving whatever was there.
///
/// A write that fails is logged and otherwise ignored. It is a cache: the
/// next request asks again, and refusing somebody because a cache could not
/// be filled would be the database fault above wearing a paywall's clothes.
async fn ask(selling: &Selling, accounts: &Accounts, org: &Org) -> Option<bool> {
    let answer = match selling.subscription(org.as_str()).await {
        Ok(subscription) => subscribed(&subscription),
        // **An organisation Firetower Cloud has never heard of is not an
        // outage.** It is the clearest *no* there is: step 1 registers an
        // organisation before anything else, so one the far side cannot find
        // was never even put up for sale.
        Err(CloudError::Refused { code, message }) => {
            tracing::debug!(
                organization = %org,
                %code,
                "Firetower Cloud will not say this organisation is subscribed: {message}"
            );
            false
        }
        // Nothing was subscribed, which the far side guarantees.
        Err(CloudError::Declined) => false,
        Err(CloudError::Unavailable(why)) => {
            // **`warn` and not `debug`.** The default filter is `info`, so a
            // `debug` here would mean the one piece of evidence that the
            // paywall is running on stale information never appears on a
            // real deployment. `auth::refuse_mixed_claims` makes the same
            // call for the same reason.
            tracing::warn!(
                organization = %org,
                "could not ask Firetower Cloud whether this organisation is \
                 subscribed, so what is on record stands: {why:#}"
            );
            return None;
        }
    };

    if let Err(e) = accounts.set_subscription_seen(org, answer).await {
        tracing::warn!(
            organization = %org,
            subscribed = answer,
            "could not write down what Firetower Cloud said: {e:#}"
        );
    }
    Some(answer)
}

/// Whether this is a subscription somebody is still entitled to work under.
///
/// **Two fields of eight, and exactly one status named.**
///
/// `stripe_subscription_id` is the far side's own test — its
/// `OrganisationSubscription::is_subscribed` is the same line, and the
/// contract documents null as *"an organisation that intended to buy and has
/// not been subscribed — a declined card, or an attempt that did not
/// finish"*. That is the hole this gate closes.
///
/// It is not sufficient on its own, and the reason is the thing that makes
/// this a cache rather than a latch. `ft-cloud-api` keeps **one row per
/// organisation with no history**, so a subscription that ends leaves its id
/// in place and moves `status` instead. A test on the id alone could never
/// go false, which is the latch the module header refuses.
///
/// **`canceled`, and deliberately not `past_due`, `unpaid` or
/// `incomplete`.** Those are a payment that is failing rather than a
/// subscription that has ended: they have a retry window, they have a
/// `suspended` state of their own, and they are ticket #31's to decide. An
/// organisation in one of them stays admitted here. Naming them would be
/// cutting off a customer whose card expired, during the days the provider
/// is still trying it, which is a decision nobody has made.
///
/// A status this build has never heard of counts as subscribed. The only
/// organisations that reach this line at all have been confirmed paid at
/// least once or are being asked about for the first time, and inventing a
/// refusal for a word Stripe added last week is the wrong way to be wrong.
fn subscribed(subscription: &Subscription) -> bool {
    subscription.stripe_subscription_id.is_some() && subscription.status != CANCELED
}

/// The provider's word for a subscription that has definitively ended.
///
/// One `n`, which is Stripe's spelling and therefore `ft-cloud-api`'s: its
/// `status` is documented as mirroring the provider's vocabulary verbatim.
/// Spelling it the British way here would be a gate that never closes.
const CANCELED: &str = "canceled";

#[cfg(test)]
mod tests;
