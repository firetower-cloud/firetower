//! The one thing in this repository that calls Firetower Cloud about money.
//!
//! Seven calls, server to server, over [`TOKEN_ENV`]. It is the layer the
//! onboarding design found missing: *"the cloud API is finished and the
//! Firetower half of it is almost entirely missing"*, which is why the thing
//! that takes money was not on the surface it belongs on.
//!
//! ## Nothing here is required, and absence is silent
//!
//! `AppState::selling` is an `Option<Arc<Selling>>` and on every self-hosted
//! installation it is `None`: no configuration, no default to override,
//! nothing logged at start-up and nothing that fails.
//! [`crate::api::selling::router_for`] mounts no route without one, so a
//! self-hoster's `/api/v1/organizations/for-me` is a 404 rather than a
//! refusal — there is no feature here to be told you do not have.
//!
//! That is [`crate::machines`]'s arrangement, deliberately, and for the same
//! reason: where an organisation was *bought* is a Firetower Cloud fact, and
//! an installation whose organisations its operator made is the normal
//! product.
//!
//! ## What it holds, and what it must never hold
//!
//! A base address and a credential for Firetower Cloud. That is the list.
//!
//! **No Stripe key, no price and no card.** Nothing in this repository may
//! learn what a seat costs or see a payment method: a plan code and a seat
//! count go out, a URL or a subscription comes back, and the money is taken
//! on a page served by somebody else. A field of either kind appearing in
//! this file is the split the whole feature rests on, gone.
//!
//! ## Two secrets, one per direction
//!
//! [`TOKEN_ENV`] is what **this** service presents when it calls Firetower
//! Cloud. `FIRETOWER_PROVISIONING_TOKEN` is what it *verifies* on calls
//! arriving here. They are deliberately different values: the control plane
//! is internet-facing and runs agent code, the other side holds money, and
//! one shared secret would mean a compromise of either could act on the
//! other. `ft-cloud-api`'s `provisioning.rs` carries that argument whole from
//! the far end.

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Where Firetower Cloud is. Shared with [`crate::machines::cloud`], which
/// reads the same variable for the same estate.
pub const URL_ENV: &str = "FIRETOWER_CLOUD_URL";

/// What this deployment presents to Firetower Cloud.
///
/// **Both halves at once**, which is [`crate::provisioning::TOKEN_ENV`]'s
/// arrangement: setting it enables the calls and its value is the credential,
/// so there is one thing to get right rather than a switch and a secret that
/// can disagree.
pub const TOKEN_ENV: &str = "FIRETOWER_TO_CLOUD_TOKEN";

/// The header Firetower Cloud reads it from.
///
/// `pub(crate)` because [`crate::machines::cloud`] presents the same
/// credential in the same header, for the one deployment that holds no `ftc_`
/// and can never be issued one. **One declaration for one header**, which is
/// [`URL_ENV`]'s arrangement and the reason it is worth copying: a second
/// literal is a second place for the spelling to drift.
pub(crate) const HEADER: &str = "x-firetower-to-cloud";

/// How long one call gets.
///
/// Longer than [`crate::machines::cloud`]'s twenty seconds, because three of
/// these four wait on Stripe rather than on a row being written. A customer
/// standing in front of a payment screen would rather wait than be told to
/// try again.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

/// An organisation to register, as Firetower Cloud takes it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NewOrganisation<'a> {
    org_id: &'a str,
    name: &'a str,
    billing_email: &'a str,
}

/// What is being bought.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Buying {
    /// The plan code. `team` is the only one this surface offers today.
    #[schema(example = "team")]
    pub plan: String,
    /// How many seats to bill for. One for each person who signs in.
    #[schema(example = 3, minimum = 1, maximum = 50)]
    pub seats: i32,
}

/// Where to send the browser, and nothing else.
///
/// **No card field is ever rendered by Firetower**, which is what keeps this
/// repository out of PCI scope and is why this type carries a URL and not a
/// token.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HostedPage {
    /// An absolute URL on the payment provider's domain.
    pub url: String,
}

/// What an organisation is paying for, as Firetower Cloud reports it.
///
/// Passed through rather than modelled: every field here is the far side's
/// and this repository stores none of them. `monthlyCents` is integer money —
/// `seats × priceCentsPerSeat` — and nothing on this side multiplies it.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Subscription {
    pub org_id: String,
    /// Null for an organisation that intended to buy and has not been
    /// subscribed: a declined card, or an attempt that did not finish.
    #[serde(default)]
    pub stripe_subscription_id: Option<String>,
    pub plan: String,
    pub seats: i32,
    pub price_cents_per_seat: i32,
    pub monthly_cents: i64,
    pub currency: String,
    pub status: String,
    /// When the period already paid for ends — the **renewal date**, for a
    /// subscription that renews.
    ///
    /// Null for an organisation with no subscription at the provider, and for
    /// the window before the provider has supplied a period: a completed
    /// checkout carries none. The Billing pane draws no date at all rather
    /// than inventing one.
    #[serde(default)]
    pub current_period_end: Option<DateTime<Utc>>,
    /// Whether the subscription **ends** at [`Self::current_period_end`]
    /// rather than renewing there.
    ///
    /// **Three values, and null is not false.** The far side's own field,
    /// passed through: `false` is the positive claim that money moves again
    /// on that date, `true` is a cancellation already asked for, and `null`
    /// is *nobody has said* — which is what every row written before the
    /// column existed reads, for up to a month. The pane labels the one date
    /// `Renews`, `Ends` and `Paid to` off exactly this, and a client that
    /// read null as false would assert renewal about the customer the column
    /// was added for.
    #[serde(default)]
    pub cancel_at_period_end: Option<bool>,
}

/// What was charged to start, as the **provider** reported it.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FirstInvoice {
    pub id: String,
    pub seats: i32,
    /// Cents due. Integer money.
    pub amount_due_cents: i64,
    pub currency: String,
}

/// A subscription, and the invoice it raised.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Subscribed {
    pub subscription: Subscription,
    /// **Null on a replay**, which is the honest answer: nothing was charged
    /// by that call, and repeating the first invoice would read as a second
    /// one.
    #[serde(default)]
    pub invoice: Option<FirstInvoice>,
}

/// A new seat count, previewed or applied.
///
/// **One request shape for both**, which is the far side's own rule: *"a
/// preview reached by a different path from the change it previews is a
/// preview of something else."* The same validation runs either way, so a
/// seat count that would be refused is refused while somebody is still
/// reading a figure rather than after they have pressed the button.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSeats {
    /// How many seats to bill for after the change.
    #[schema(example = 5, minimum = 1)]
    pub seats: i32,
    /// **False quotes and changes nothing. True applies it.**
    #[serde(default)]
    pub confirm: bool,
}

/// What a seat change costs, as the **provider** computed it.
///
/// Every field is the far side's and nothing here is derived. **Negative
/// `amountDueCents` is a credit**, which is what a reduction produces and
/// what a screen must say out loud rather than render as a charge.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProrationPreview {
    /// Cents due now, prorated across the part of the period still to run.
    /// Negative on a reduction.
    pub amount_due_cents: i64,
    /// Cents per month after the change.
    pub monthly_cents: i64,
    pub currency: String,
    /// When the next ordinary invoice falls due, where the provider says.
    #[serde(default)]
    pub next_invoice_at: Option<DateTime<Utc>>,
}

/// What a seat change did, and what it would have cost.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SeatsChanged {
    pub preview: ProrationPreview,
    /// True when the change was made. False means this was a quote and
    /// nothing was asked of anybody.
    pub applied: bool,
    /// The subscription after the change, and **null on a preview** —
    /// there is no "after" to report.
    #[serde(default)]
    pub subscription: Option<Subscription>,
}

/// What ending an organisation's subscription did, as Firetower Cloud
/// reports it.
///
/// **Two fields, and neither is an amount.** This is the one call here that
/// could plausibly have carried a figure — a refund, a credit, a remaining
/// balance — and it carries none, because nothing in this repository may
/// learn what an organisation was paying. An organisation id goes out and a
/// result comes back. Firetower Cloud's own `SubscriptionCancelled` has no
/// amount on it either, so this is the split held on both sides rather than
/// a field dropped on arrival.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cancelled {
    /// True when **that call** ended a subscription that was still running.
    ///
    /// False for an organisation that never had one, and false for every
    /// call after the first. Either way the organisation is not being
    /// billed, which is the only thing the caller branches on — this is for
    /// the log line that records what a delete actually did.
    pub cancelled: bool,
    /// The payment provider's own word for the subscription now, or `None`
    /// for an organisation that never had one.
    #[serde(default)]
    pub status: Option<String>,
}

/// Why a call to Firetower Cloud did not do what was asked.
///
/// **Three variants, and the split is the point.** Every one of them reaches
/// a person standing in front of a payment screen, and they have different
/// answers: a declined card is permanent and wants a different card, an
/// outage is temporary and wants the same button pressed again, and a refusal
/// is neither.
#[derive(Debug)]
pub enum CloudError {
    /// The card was refused. **Nothing was subscribed**, which the far side
    /// guarantees: either the money moved or no subscription exists.
    Declined,
    /// Firetower Cloud could not be reached, or answered with something this
    /// build cannot read. Worth trying again.
    Unavailable(anyhow::Error),
    /// It answered, and said no. Carries the far side's own `code` and
    /// `message`, which are written for a customer to read.
    Refused { code: String, message: String },
}

impl std::fmt::Display for CloudError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Declined => write!(f, "the card was declined"),
            Self::Unavailable(why) => write!(f, "Firetower Cloud was unavailable: {why:#}"),
            Self::Refused { code, message } => write!(f, "refused as {code}: {message}"),
        }
    }
}

/// Firetower Cloud, over HTTP, for the calls that sell an organisation and
/// then keep it.
pub struct Selling {
    http: reqwest::Client,
    /// Where Firetower Cloud is, with no trailing slash.
    base: String,
    /// What this deployment presents. **Never logged and never in a
    /// response** — [`std::fmt::Debug`] below is what holds that.
    token: String,
}

impl std::fmt::Debug for Selling {
    /// The address, and never the credential.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Selling").field("at", &self.base).finish()
    }
}

impl Selling {
    pub fn new(base: impl Into<String>, token: impl Into<String>) -> Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder()
                .user_agent(concat!("firetower/", env!("CARGO_PKG_VERSION")))
                .timeout(PATIENCE)
                .build()
                .context("building an http client for Firetower Cloud")?,
            base: base.into().trim_end_matches('/').to_string(),
            token: token.into(),
        })
    }

    /// One, if this installation was given a Firetower Cloud to sell through.
    ///
    /// **`None` is the ordinary answer and it is silent.** See the module
    /// note: there is nothing wrong with a Firetower whose organisations its
    /// operator made.
    ///
    /// Both have to be present. One out of two is a half-configured
    /// deployment, and answering `Some` for it would mount four routes that
    /// cannot work.
    pub fn from_env() -> Option<Self> {
        Self::from_values(std::env::var(URL_ENV).ok(), std::env::var(TOKEN_ENV).ok())
    }

    /// The same, apart from reading the environment.
    ///
    /// Split out for `billing::Billing::from_env`'s reason: `set_var` is
    /// process-global and would race every test running beside it.
    pub(crate) fn from_values(base: Option<String>, token: Option<String>) -> Option<Self> {
        let base = base
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())?;
        let token = token
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())?;
        // A client that will not build is worth nothing and is not worth a
        // panic either: the installation sells nothing, which is the state
        // almost every installation is in anyway.
        Self::new(base, token).ok()
    }

    fn at(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// Send one, and read the answer into [`CloudError`]'s three cases.
    ///
    /// **`402` is the declined card** and it is the only status that becomes
    /// [`CloudError::Declined`]. Reading any other refusal as a decline is
    /// the mistake `ft-cloud-api`'s own `declined` exists to prevent, one
    /// repository along: somebody told their card was declined replaces a
    /// perfectly good card.
    async fn send<T: serde::de::DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
        what: &str,
    ) -> Result<T, CloudError> {
        let response = request
            .header(HEADER, &self.token)
            .send()
            .await
            .map_err(|e| {
                CloudError::Unavailable(anyhow::Error::new(e).context(what.to_string()))
            })?;

        let status = response.status();
        let body = response.text().await.map_err(|e| {
            CloudError::Unavailable(anyhow::Error::new(e).context(what.to_string()))
        })?;

        if status.is_success() {
            return serde_json::from_str(&body).map_err(|e| {
                CloudError::Unavailable(
                    anyhow::Error::new(e).context(format!("{what}: reading the answer")),
                )
            });
        }

        if status == reqwest::StatusCode::PAYMENT_REQUIRED {
            return Err(CloudError::Declined);
        }

        // A refusal the far side wrote a sentence for. **Its sentence, not
        // one invented here**: it knows what happened and it was written for
        // a customer to read.
        let refusal: Option<serde_json::Value> = serde_json::from_str(&body).ok();
        match refusal.as_ref().and_then(|v| v.get("error")) {
            Some(error) => Err(CloudError::Refused {
                code: error
                    .get("code")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown")
                    .to_string(),
                message: error
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
            }),
            // A body in a shape this build cannot read. Retryable rather than
            // refused, because what it most often means is something in front
            // of Firetower Cloud answering instead of it.
            None => Err(CloudError::Unavailable(anyhow::anyhow!(
                "{what}: Firetower Cloud answered {status} with a body this build cannot read"
            ))),
        }
    }

    /// Tell Firetower Cloud an organisation exists, and give it a billing
    /// identity.
    ///
    /// **Safe to call twice.** The far side answers 201 the first time and
    /// 200 every time after, with the same customer and no second one created
    /// at the payment provider. That is what makes the retry in
    /// `api::selling::create_my_organisation` safe when a registration is
    /// interrupted after the organisation is written here.
    pub async fn register(
        &self,
        org_id: &str,
        name: &str,
        billing_email: &str,
    ) -> Result<(), CloudError> {
        let _: serde::de::IgnoredAny = self
            .send(
                self.http
                    .post(self.at("/v1/organisations"))
                    .json(&NewOrganisation {
                        org_id,
                        name,
                        billing_email,
                    }),
                "registering an organisation",
            )
            .await?;
        Ok(())
    }

    /// A page that takes a card and subscribes the organisation.
    ///
    /// **Nothing is charged by this call.** The page charges, on the
    /// provider's own domain; somebody who never opens it leaves nothing
    /// behind.
    pub async fn hosted_page(
        &self,
        org_id: &str,
        buying: &Buying,
    ) -> Result<HostedPage, CloudError> {
        self.send(
            self.http
                .post(self.at(&format!("/v1/organisations/{org_id}/checkout-session")))
                .json(buying),
            "opening a payment page",
        )
        .await
    }

    /// Record what the page bought.
    ///
    /// **Safe to call twice**, which is what makes the return from the
    /// payment page safe to refresh: a replay answers 200, charges nothing
    /// and returns a null invoice.
    pub async fn subscribe(&self, org_id: &str, buying: &Buying) -> Result<Subscribed, CloudError> {
        self.send(
            self.http
                .post(self.at(&format!("/v1/organisations/{org_id}/subscription")))
                .json(buying),
            "recording the subscription",
        )
        .await
    }

    /// What the organisation is paying for.
    pub async fn subscription(&self, org_id: &str) -> Result<Subscription, CloudError> {
        self.send(
            self.http
                .get(self.at(&format!("/v1/organisations/{org_id}/subscription"))),
            "reading the subscription",
        )
        .await
    }

    /// A page on the payment provider where this organisation's card,
    /// invoices and cancellation live.
    ///
    /// **One door for every subscription the organisation holds**, because
    /// the provider's portal is per *customer* and an organisation has one:
    /// the far side resolves it from the id in this path and from nothing
    /// else. A second control going to the same place would be a reader
    /// being asked to work out whether it goes somewhere different.
    ///
    /// **Nothing is written and nothing is charged.** The link is single-use
    /// and short-lived, so this is called each time somebody asks rather than
    /// stored; asking twice mints two links and refuses neither.
    ///
    /// **A cancellation made on that page does not come back through this
    /// call.** It arrives at the far side as a webhook and shows up on the
    /// next [`Self::subscription`] read as `cancelAtPeriodEnd`.
    pub async fn billing_portal(&self, org_id: &str) -> Result<HostedPage, CloudError> {
        self.send(
            self.http
                .post(self.at(&format!("/v1/organisations/{org_id}/billing-portal")))
                // The same `411` as `installed` — see that call. This one has
                // never been exercised in production, so it was waiting to
                // fail the first time somebody pressed the button.
                .header(reqwest::header::CONTENT_LENGTH, 0),
            "opening the billing portal",
        )
        .await
    }

    /// Quote a new seat count, or apply one.
    ///
    /// **The same call for both, which is what makes the quote honest.** A
    /// preview fetched from one route and applied through another is a
    /// preview of something else; the far side states that rule on the
    /// endpoint and this client has no second path that could break it.
    ///
    /// **Nothing here computes a proration.** `seats` and `confirm` go out;
    /// an amount in integer cents comes back, and it is the provider's.
    /// `amountDueCents` is negative on a reduction — the credit — and this
    /// side neither clamps it nor changes its sign.
    ///
    /// **`confirm: true` moves money and is not safe to retry blindly.**
    /// Seat changes bill immediately, so a second confirmed call for a seat
    /// count that has already been applied is a second quote of nothing — the
    /// far side settles the difference between what is billed and what is
    /// asked for, which for an unchanged number is nought.
    pub async fn change_seats(
        &self,
        org_id: &str,
        change: &ChangeSeats,
    ) -> Result<SeatsChanged, CloudError> {
        self.send(
            self.http
                .post(self.at(&format!("/v1/organisations/{org_id}/subscription/seats")))
                .json(change),
            "changing the seat count",
        )
        .await
    }

    /// Stop billing this organisation, because it is being deleted.
    ///
    /// **Ends it now and refunds nothing**, which is Firetower Cloud's
    /// decision and is documented on the route there. Nothing on this side
    /// chooses it, and nothing on this side could: a refund is an amount, and
    /// an amount is the thing this client is drawn to never see.
    ///
    /// **Safe to call twice**, and safe at any distance — there is no
    /// idempotency window here, because the call takes no money and the far
    /// side asks the provider what it is holding every time. A second call
    /// answers `cancelled: false` and charges nothing.
    ///
    /// **An error means the organisation may still be being billed**, and
    /// the caller must not go on to delete it. That is the whole contract of
    /// this call: a failed read at the far side is reported as a failure
    /// rather than as *there was nothing to cancel*, so there is no answer
    /// here that means "we could not find out".
    ///
    /// **Nothing in this repository calls this today.** Its one caller was
    /// `delete_my_organisation`, which cancelled the subscription on the way
    /// through; the owner's ruling is that a delete must refuse while a
    /// subscription is live rather than end one as a side effect, so that
    /// call went. The far side still serves the route and the method is kept
    /// for the screen that cancels deliberately — but it must not come back
    /// onto the delete path.
    pub async fn cancel_subscription(&self, org_id: &str) -> Result<Cancelled, CloudError> {
        self.send(
            self.http
                .delete(self.at(&format!("/v1/organisations/{org_id}/subscription"))),
            "ending the subscription",
        )
        .await
    }
}

/// The one this deployment was configured with, which is usually none.
pub fn from_env() -> Option<Arc<Selling>> {
    Selling::from_env().map(Arc::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Unset is a deployment that sells nothing**, and so is half of it.
    ///
    /// Each case on its own, with the both-set control beside them, so that a
    /// `from_values` which answered `None` to everything would fail rather
    /// than pass.
    #[test]
    fn a_deployment_missing_either_half_sells_nothing() {
        let url = || Some("https://api.usefiretower.com".to_string());
        let token = || Some("a-long-enough-credential".to_string());

        assert!(Selling::from_values(None, None).is_none());
        assert!(
            Selling::from_values(url(), None).is_none(),
            "an address with no credential mounted the routes, and every one \
             of them would be refused by Firetower Cloud"
        );
        assert!(
            Selling::from_values(None, token()).is_none(),
            "a credential with nowhere to send it mounted the routes"
        );
        assert!(
            Selling::from_values(Some("  ".into()), token()).is_none(),
            "a variable passed as whitespace is not an address"
        );
        assert!(
            Selling::from_values(url(), Some("   ".into())).is_none(),
            "a variable passed as whitespace is not a credential"
        );

        assert!(
            Selling::from_values(url(), token()).is_some(),
            "the control: both set is a deployment that sells organisations"
        );
    }

    /// A trailing slash on the address does not become a double slash in a
    /// path.
    #[test]
    fn the_address_is_joined_to_a_path_once() {
        let selling = Selling::from_values(
            Some("https://api.usefiretower.com/".into()),
            Some("a-long-enough-credential".into()),
        )
        .expect("a configured deployment");
        assert_eq!(
            selling.at("/v1/organisations"),
            "https://api.usefiretower.com/v1/organisations"
        );
    }

    /// **The credential is not in the debug rendering.**
    ///
    /// It is held for the life of the process and this type ends up inside
    /// `AppState`, which is derived `Debug` in places and logged in others. A
    /// credential that reaches a log is a credential that has to be rotated.
    #[test]
    fn the_credential_is_never_rendered() {
        let selling = Selling::from_values(
            Some("https://api.usefiretower.com".into()),
            Some("nhq2vn7kw4mzx1cdf5pb0rj3sgy8ea6t".into()),
        )
        .expect("a configured deployment");
        let shown = format!("{selling:?}");
        assert!(
            !shown.contains("nhq2vn7kw4mzx1cdf5pb0rj3sgy8ea6t"),
            "the credential is in the debug rendering: {shown}"
        );
        assert!(
            shown.contains("api.usefiretower.com"),
            "the control: the address is, because that is not a secret: {shown}"
        );
    }
}
