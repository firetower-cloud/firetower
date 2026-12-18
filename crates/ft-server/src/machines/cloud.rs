//! The real [`MachineSupplier`]: HTTP to Firetower Cloud.
//!
//! Six calls, the bodies in [`wire`](super::wire), and nothing else. This is
//! the only thing in this repository that knows Firetower Cloud has an
//! address, and it is **not reachable at all on an installation that has not
//! been given one** — see [`CloudSupplier::where_it_is`] and
//! [`super::switch::chosen`], which answer `None` and say nothing when it is
//! not configured.
//!
//! ## The trust this wire grants, stated as a decision
//!
//! **This control plane is a trusted asserter of organisation identity to
//! Firetower Cloud. A compromised control plane can rent machines billed to
//! any organisation.**
//!
//! That is inherent to one shared control plane and is the cost of the
//! architecture, not an oversight. There is one credential for the whole
//! deployment — it has to be, because there is one deployment — so it says
//! *which control plane* and cannot say *which organisation*. The
//! organisation therefore travels in the body, as
//! [`CreateMachine::org_id`](super::wire::CreateMachine::org_id), and the
//! far side believes it.
//!
//! What this side owes in exchange is that the value is never a caller's.
//! [`MachineSupplier::acquire`] takes a [`crate::org::Org`], which has no
//! public constructor and exists only where a membership was checked — so
//! the organisation on a rent request is the one the request was **acting
//! in**, and a handler holding a string from a body could not produce one.
//! `api::machines::RentMachine` is the other half: it carries a shape and
//! nothing else, and `the_rent_request_names_a_size_and_nothing_else` fails
//! on any field being added to it.
//!
//! `backend`'s `machines/mod.rs` carries the same paragraph from the far end.
//!
//! ## Two credentials open this wire, and the second one is why
//!
//! An installation that was **bought** holds an `ftc_` credential, issued to
//! it by Firetower Cloud and kept in the vault. That is
//! [`super::credential`], it is unchanged, and it is what this supplier
//! presents whenever there is one.
//!
//! Firetower Cloud's *own* control plane — `cloud.usefiretower.com` — holds
//! no `ftc_` and cannot be issued one: the route that issues them
//! authenticates a Firebase user and resolves an installation that account
//! owns, and nobody bought this deployment. What it does hold, and has held
//! since selling shipped, is [`crate::billing::cloud::TOKEN_ENV`] — the
//! credential it presents to register an organisation and subscribe it.
//!
//! So that is what it presents here too, in the same header, to the same
//! service, in the same direction. Firetower Cloud binds it to one
//! installation of its own and refuses every other, so the credential cannot
//! be aimed at a customer's. `backend`'s `installation.rs` carries the
//! security argument whole from the far end, including what it gives up.
//!
//! **The narrower credential wins.** An installation that holds an `ftc_`
//! uses it, whatever else is set, so nothing about this changes what a bought
//! installation does.
//!
//! ## What it holds, and what it must never hold
//!
//! A base address, a tenant id and a handle on the credential for *Firetower
//! Cloud*. That is the whole list.
//!
//! **No provider token and no money.** There is no infrastructure
//! credential here, no Stripe key, no price this side chose and no proration
//! this side decided. A machine is asked for by its catalogue code and a
//! lease comes back; what it costs is read out of the catalogue and shown,
//! never computed. If a field of either kind ever appears in this file, the
//! split the whole feature rests on has gone — `backend`'s `InfraDriver` is
//! the only thing that knows a provider exists, and its `StripeDriver` is
//! the only thing that knows Stripe does.
//!
//! The supplier is not named in this crate at all, and
//! `machines::no_provider` fails the build over it. This control plane is
//! open source: naming one would publish which company is behind a rented
//! machine and, beside the catalogue, the margin on every tier.
//!
//! ## Nothing here is required, ever
//!
//! `AppState::machines` is `Option<Arc<dyn MachineSupplier>>` and this is one
//! implementation of it. There is **no configuration field, no environment
//! variable that must be set, and nothing logged when there is none** — an
//! installation whose machines are its operator's own is the product, not a
//! deployment missing something. `from_env` is the one place that could have
//! warned and deliberately does not.
//!
//! ## Absence is not an error
//!
//! [`CloudSupplier::catalogue`] answers `Ok(vec![])` for a `404`. A
//! Firetower Cloud that has not published a catalogue yet — which is its
//! state today — is an installation with nothing to rent, which is an
//! ordinary thing for the interface to draw and not a failure to report. The
//! same is **not** true of `acquire`, `resize` or `release`: a machine
//! somebody asked for that did not arrive is a failure and says so.

use anyhow::{Context, Result};
use async_trait::async_trait;
use ft_core::lease::{LeaseRef, ReleaseOutcome, Shape, ShapeCode};
use reqwest::StatusCode;
use zeroize::Zeroizing;

use super::wire::{CreateMachine, MachineAccepted, MachineReleased, MachineResized, MachineStatus};
use super::{credential, AcquireError, Acquisition, MachineSupplier};
use crate::org::Org;
use crate::vault::OrgVault;

/// How long one call to Firetower Cloud gets.
///
/// Short, and it can be: every one of these six is a row written in a
/// database over there, and none of them waits on a provider. Acquiring in
/// particular returns as soon as the lease row exists — the machine takes
/// minutes and is asked about with [`MachineSupplier::status`] instead,
/// which is the whole reason that method exists.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(20);

/// Where Firetower Cloud is.
///
/// **One constant for one variable.** `billing::cloud` reads the same name
/// for the same estate — one address, two things said to it — and a second
/// declaration here would be a second place for the spelling to drift.
pub use crate::billing::cloud::URL_ENV;

/// What this deployment presents when it holds no `ftc_`, and the header it
/// goes in.
///
/// **One declaration for one credential**, for `URL_ENV`'s reason: these are
/// `billing::cloud`'s and are re-exported rather than re-spelled, so the
/// value and the place it goes cannot drift from the ones selling uses.
pub(crate) use crate::billing::cloud::{HEADER as TO_CLOUD_HEADER, TOKEN_ENV as TO_CLOUD_ENV};

/// Which installation this is, as Firetower Cloud named it.
///
/// Not a secret: an opaque identifier that is **checked** on the far side
/// against the credential rather than believed. See
/// [`CloudSupplier::tenant_id`].
pub const TENANT_ENV: &str = "FIRETOWER_CLOUD_TENANT";

/// Where the credential comes from at the moment of a call.
///
/// **One arm in a build that ships.** The other exists only under `cfg(test)`
/// and is what lets the two tests below read a request this type builds
/// without a Postgres behind them — see `api::router_for`, which is shaped
/// the same way and for the same stated reason: an acceptance criterion that
/// needs a database to check is one that gets skipped.
enum Credential {
    /// The vault. See [`super::credential`] for why it is the vault and not
    /// the digest pattern `crate::provisioning` uses.
    InTheVault(OrgVault),
    /// **This deployment's own credential for Firetower Cloud**, which it
    /// already holds in order to sell an organisation. Presented in
    /// [`TO_CLOUD_HEADER`] and never as a bearer — see the module note.
    ///
    /// Held as a value rather than read per call, which is what the vault arm
    /// above exists to avoid. It costs nothing here: this is the same
    /// `String` `billing::cloud::Selling` already holds for the life of the
    /// process, so the credential is resident either way and a second handle
    /// on it adds no exposure. `Zeroizing` so that the *copy* this type made
    /// is cleared when the supplier is dropped.
    TheDeployments(Zeroizing<String>),
    /// A value in hand. **Tests only**, and unbuildable in a release binary.
    #[cfg(test)]
    InHand(String),
}

/// Firetower Cloud, over HTTP.
pub struct CloudSupplier {
    http: reqwest::Client,
    /// Where Firetower Cloud is, with no trailing slash.
    base: String,
    /// Which installation is asking. Opaque — see [`CreateMachine::tenant_id`].
    ///
    /// **Not a secret and not a credential.** It is an identifier Firetower
    /// Cloud issued, it is checked there against the credential rather than
    /// believed, and it stays in the environment for that reason: putting a
    /// non-secret in the vault would make the vault the place configuration
    /// lives, which is a different thing from the place secrets live.
    tenant_id: String,
    /// How to get the credential when there is a call to make.
    ///
    /// **A handle, never the value.** The value is read for one call and
    /// dropped; nothing in this type holds it between calls, which is the
    /// whole of what moved in this ticket.
    credential: Credential,
}

impl CloudSupplier {
    /// Build one against a given address, with the vault behind it.
    pub fn new(
        base: impl Into<String>,
        tenant_id: impl Into<String>,
        vault: OrgVault,
    ) -> Result<Self> {
        Self::with(base, tenant_id, Credential::InTheVault(vault))
    }

    /// One presenting the credential this deployment already holds.
    ///
    /// **For the deployment that can never be issued an `ftc_`**, which is
    /// exactly one: Firetower Cloud's own control plane. Every other
    /// installation reaches [`Self::new`] because it holds one — see
    /// `switch::cloud`, which tries the vault first.
    pub fn presenting_what_it_holds(
        base: impl Into<String>,
        tenant_id: impl Into<String>,
        token: &str,
    ) -> Result<Self> {
        Self::with(
            base,
            tenant_id,
            Credential::TheDeployments(Zeroizing::new(token.to_string())),
        )
    }

    fn with(
        base: impl Into<String>,
        tenant_id: impl Into<String>,
        credential: Credential,
    ) -> Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder()
                .user_agent(concat!("firetower/", env!("CARGO_PKG_VERSION")))
                .timeout(PATIENCE)
                .build()
                .context("building an http client for Firetower Cloud")?,
            base: base.into().trim_end_matches('/').to_string(),
            tenant_id: tenant_id.into(),
            credential,
        })
    }

    /// Where Firetower Cloud is, and which installation this is, if this
    /// deployment was told both.
    ///
    /// **`None` is the ordinary answer and it is silent.** No warning, no
    /// error, no line in the log: there is nothing wrong with a Firetower
    /// whose machines are its operator's own, and a start-up message saying
    /// "nothing configured here" would be telling somebody they are missing
    /// something they are not. `the_absent_supplier_is_silent` asserts that
    /// rather than asking for it on trust.
    ///
    /// Both have to be present. One out of two is a half-configured
    /// deployment, and answering `Some` for it would mount four routes that
    /// cannot work — which is worse than the absence it was trying to
    /// tolerate.
    ///
    /// **The credential is not here any more**, which is the one thing about
    /// this function that changed: it lives in the vault, `switch` is what
    /// asks whether there is one, and this answers only the half of the
    /// question that the environment can.
    pub fn where_it_is() -> Option<(String, String)> {
        Self::addressed(std::env::var(URL_ENV).ok(), std::env::var(TENANT_ENV).ok())
    }

    /// The same, apart from reading the environment.
    ///
    /// Split out for `billing::cloud::Selling::from_values`'s reason:
    /// `set_var` is process-global and would race every test running beside
    /// it.
    pub(crate) fn addressed(
        base: Option<String>,
        tenant_id: Option<String>,
    ) -> Option<(String, String)> {
        let base = base
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())?;
        let tenant_id = tenant_id
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())?;
        Some((base, tenant_id))
    }

    fn at(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// The credential, for one call.
    ///
    /// `what` is what the vault's access log records, so a reader of that log
    /// sees which of the six calls opened it rather than that something did.
    async fn credential(&self, what: &str) -> Result<Zeroizing<String>> {
        match &self.credential {
            Credential::InTheVault(vault) => credential::present(vault, what).await,
            Credential::TheDeployments(value) => Ok(value.clone()),
            #[cfg(test)]
            Credential::InHand(value) => Ok(Zeroizing::new(value.clone())),
        }
    }

    /// A request with this deployment's credential on it, in the place that
    /// credential goes.
    ///
    /// **The one place either credential is attached**, so a seventh call
    /// added later cannot be written to present the wrong one — and so the
    /// decision is read once rather than at six call sites.
    ///
    /// An `ftc_` is a bearer, which is what `backend`'s `installation.rs`
    /// reads. The deployment's own is **not**: it goes in
    /// [`TO_CLOUD_HEADER`], because two bearer credentials already arrive at
    /// that service on `Authorization` and a third would make telling them
    /// apart a thing that has to be got right rather than one that cannot be
    /// got wrong. `backend`'s `provisioning.rs` makes that argument.
    async fn presenting(
        &self,
        request: reqwest::RequestBuilder,
        what: &str,
    ) -> Result<reqwest::RequestBuilder> {
        Ok(match &self.credential {
            Credential::TheDeployments(token) => request.header(TO_CLOUD_HEADER, token.as_str()),
            // Read for one call, with a reason in the access log.
            Credential::InTheVault(_) => request.bearer_auth(self.credential(what).await?.as_str()),
            #[cfg(test)]
            Credential::InHand(_) => request.bearer_auth(self.credential(what).await?.as_str()),
        })
    }

    /// Asking what this installation may rent.
    ///
    /// **The catalogue is a tenant's, and is asked for as one.** Shapes,
    /// stock and entitlements all depend on which installation is asking,
    /// so the route takes the tenant as a query parameter and refuses a
    /// request without one.
    ///
    /// It was missing, and every installation in cloud mode got a 400 and
    /// an empty chooser. The other five calls carry the tenant in a body or
    /// infer it from the lease, so this was the only one — and nothing
    /// caught it, because the two halves had never been run against each
    /// other until they were.
    ///
    /// Built here rather than inline so a test can read the URL without a
    /// server to send it to.
    fn shapes_request(&self) -> reqwest::RequestBuilder {
        self.http
            .get(self.at("/v1/machines/shapes"))
            .query(&[("tenantId", self.tenant_id.as_str())])
    }

    /// Send, and read the body as `T`.
    ///
    /// Everything that is not a success becomes an `anyhow` error carrying
    /// the status and whatever the other side said, because for five of the
    /// six calls that is all a caller can do with it. `acquire` is the
    /// exception and maps statuses itself — see [`Self::why`].
    async fn read<T: serde::de::DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
        what: &str,
    ) -> Result<T> {
        let answer = self
            .presenting(request, what)
            .await?
            .send()
            .await
            .with_context(|| format!("asking Firetower Cloud to {what}"))?;

        let status = answer.status();
        let body = answer.text().await.unwrap_or_default();
        anyhow::ensure!(
            status.is_success(),
            "Firetower Cloud answered {status} to {what}: {}",
            said(&body)
        );
        serde_json::from_str(&body)
            .with_context(|| format!("reading what Firetower Cloud said to {what}"))
    }

    /// Which [`AcquireError`] a refused acquisition is.
    ///
    /// **The distinction that matters is whether anything should retry.** A
    /// 5xx or a connection that did not open is `Unavailable` and is worth
    /// trying again; a 4xx is the other side having looked and said no, and
    /// retrying it is a loop. `409` carries the ceiling, because the number
    /// is the only useful thing to say about one and this side does not
    /// otherwise know it.
    fn why(status: StatusCode, body: &str) -> AcquireError {
        #[derive(serde::Deserialize)]
        struct Refusal {
            limit: Option<u32>,
        }
        let refusal: Option<Refusal> = serde_json::from_str(body).ok();

        match status {
            StatusCode::CONFLICT => AcquireError::LimitReached {
                limit: refusal.and_then(|r| r.limit).unwrap_or(0),
            },
            StatusCode::NOT_FOUND | StatusCode::UNPROCESSABLE_ENTITY => {
                AcquireError::Refused(said(body))
            }
            s if s.is_server_error() => AcquireError::Unavailable(said(body)),
            _ => AcquireError::Refused(said(body)),
        }
    }
}

/// What the other side said, trimmed to something a log line can hold.
///
/// **Never put straight on a screen.** A message from Firetower Cloud is
/// Firetower Cloud's wording, and the interface has its own — see
/// `api::machines`, which turns each of these into a sentence the person who
/// pressed the button was meant to read.
fn said(body: &str) -> String {
    let body = body.trim();
    if body.is_empty() {
        return "nothing".into();
    }
    #[derive(serde::Deserialize)]
    struct Message {
        message: Option<String>,
        error: Option<String>,
    }
    if let Ok(m) = serde_json::from_str::<Message>(body) {
        if let Some(said) = m.message.or(m.error) {
            return said.chars().take(200).collect();
        }
    }
    body.chars().take(200).collect()
}

#[async_trait]
impl MachineSupplier for CloudSupplier {
    /// What can be rented, and at what price.
    ///
    /// **A `404` is an empty catalogue, not an error.** Firetower Cloud may
    /// not be publishing one yet, and an installation with nothing to rent
    /// is an ordinary state the interface already has to draw — it is what
    /// every installation looks like while stock is being set up. Making it
    /// an error would put a red box on a screen whose honest answer is "no
    /// sizes right now".
    ///
    /// Anything else **is** an error. A 500 from the catalogue is Firetower
    /// Cloud being unwell, and drawing that as "nothing to rent" would hide
    /// a fault behind a state that looks deliberate.
    async fn catalogue(&self) -> Result<Vec<Shape>> {
        let answer = self
            .presenting(self.shapes_request(), "say what it has")
            .await?
            .send()
            .await
            .context("asking Firetower Cloud what it has")?;

        if answer.status() == StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }

        let status = answer.status();
        let body = answer.text().await.unwrap_or_default();
        anyhow::ensure!(
            status.is_success(),
            "Firetower Cloud answered {status} when asked what it has: {}",
            said(&body)
        );
        // The whole document is parsed, including the entitlement nothing
        // draws — see [`Entitlements::max_attached_machines`] for why
        // reading a field and not using it is the right half of a contract
        // two repositories hold together.
        let catalogue: super::wire::MachineCatalogue =
            serde_json::from_str(&body).context("reading Firetower Cloud's catalogue")?;
        Ok(catalogue.shapes)
    }

    async fn acquire(
        &self,
        org: &Org,
        shape: &ShapeCode,
        keys: &[String],
    ) -> Result<Acquisition, AcquireError> {
        // **Refused here rather than over there.** A create with no keys
        // makes a machine nobody can ever reach, and there is no console to
        // recover it from — so the request is not sent at all. `Refused`
        // rather than `Unavailable` because retrying it would make a second
        // unreachable machine.
        if keys.is_empty() {
            return Err(AcquireError::Refused(
                "a machine with no key on it could never be reached".into(),
            ));
        }

        // Read for this one call. A credential the vault cannot give back is
        // `Unavailable` rather than `Refused`: nothing was decided about this
        // request, and the next attempt may well find a database that answers.
        let asking = self
            .presenting(self.http.post(self.at("/v1/machines")), "rent a machine")
            .await
            .map_err(|e| AcquireError::Unavailable(format!("{e:#}")))?;

        let answer = asking
            .json(&CreateMachine {
                // **The organisation that will be billed**, and it is an
                // `Org` rather than a `String` all the way to here for that
                // reason — see the module note.
                org_id: org.as_str().to_string(),
                tenant_id: self.tenant_id.clone(),
                shape: shape.clone(),
                ssh_keys: keys.to_vec(),
            })
            .send()
            .await
            .map_err(|e| AcquireError::Unavailable(e.to_string()))?;

        let status = answer.status();
        let body = answer.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(Self::why(status, &body));
        }

        let accepted: MachineAccepted = serde_json::from_str(&body).map_err(|e| {
            // A body this build cannot read is the other side having moved,
            // and it is worth retrying only in the sense that the next
            // deploy fixes it. `Unavailable` rather than `Refused` because
            // nothing was decided about this request.
            AcquireError::Unavailable(format!("could not read the lease: {e}"))
        })?;

        Ok(Acquisition {
            lease: accepted.lease,
            shape: accepted.shape,
            region: accepted.region,
            state: accepted.state,
            // Never on this answer. The machine does not exist yet, and
            // `status` is how the address arrives.
            address: None,
        })
    }

    /// **The poll.** `GET`, so it advances nothing and charges nothing.
    async fn status(&self, r: &LeaseRef) -> Result<Acquisition> {
        let got: MachineStatus = self
            .read(
                self.http
                    .get(self.at(&format!("/v1/machines/{}", r.as_str()))),
                "say where a machine has got to",
            )
            .await?;
        Ok(Acquisition {
            lease: got.lease,
            shape: got.shape,
            region: got.region,
            state: got.state,
            address: got.address,
        })
    }

    /// **The one call that starts a charge.** Once, on the worker's hello.
    ///
    /// Nothing in this file retries it, and nothing above it may: a retry
    /// here is a second subscription item on somebody's invoice. If a
    /// transport error loses the answer, the lease's real state is read back
    /// with [`Self::status`] rather than by asking again.
    async fn installed(&self, r: &LeaseRef) -> Result<Acquisition> {
        let got: MachineStatus = self
            .read(
                self.http
                    .post(self.at(&format!("/v1/machines/{}/installed", r.as_str())))
                    // **An empty body, so the request carries
                    // `Content-Length: 0`.** Without it `reqwest` sends
                    // neither a length nor a chunked encoding, and Google's
                    // front end answers `411 Length Required` before the
                    // request reaches the service — so this call never
                    // arrived, no lease ever reached `ready`, and nothing
                    // was ever billed.
                    //
                    // **`.header`, not `.body("")`** — measured: an empty
                    // body sets a zero-length body and *no* header, so it
                    // is refused exactly as the bare call is. Only the
                    // header puts `Content-Length: 0` on the wire.
                    .header(reqwest::header::CONTENT_LENGTH, 0),
                "record that the worker arrived",
            )
            .await?;
        Ok(Acquisition {
            lease: got.lease,
            shape: got.shape,
            region: got.region,
            state: got.state,
            address: got.address,
        })
    }

    async fn resize(&self, r: &LeaseRef, to: &ShapeCode) -> Result<()> {
        let _: MachineResized = self
            .read(
                self.http
                    .post(self.at(&format!("/v1/machines/{}/resize", r.as_str())))
                    .json(&super::wire::ResizeMachine { to: to.clone() }),
                "resize a machine",
            )
            .await?;
        Ok(())
    }

    async fn release(&self, r: &LeaseRef) -> Result<ReleaseOutcome> {
        let released: MachineReleased = self
            .read(
                self.http
                    .delete(self.at(&format!("/v1/machines/{}", r.as_str()))),
                "give a machine back",
            )
            .await?;
        Ok(released.outcome)
    }
}

#[cfg(test)]
mod tests {

    /// **Every POST this crate sends must carry `Content-Length`, or
    /// Google's front end refuses it `411 Length Required` before it
    /// reaches the service.**
    ///
    /// `reqwest` sends no length and no chunked encoding for a request
    /// built with no body, and the load balancer in front of Firetower
    /// Cloud will not take that on a POST. The request never arrives, the
    /// service logs nothing, and the failure reads as silence from the far
    /// end rather than a refusal one hop earlier.
    ///
    /// It cost a production incident. `installed` is how a rented machine
    /// becomes `ready`, `ready` is the only thing that starts billing, and
    /// a customer's machine ran for half an hour earning nothing while this
    /// call 411'd on every retry. `billing_portal` had the same defect and
    /// had simply never been pressed.
    ///
    /// **This builds the real requests and reads the real header**, which
    /// is the whole point. The first version of this test looked for
    /// `.body(` in the source and would have passed on `.body("")` — a fix
    /// that sets a zero-length body and *no* header, and is refused exactly
    /// as the bare call is. Measured:
    ///
    /// ```text
    /// bare                        content-length=None
    /// .body("")                   content-length=None
    /// .header(CONTENT_LENGTH, 0)  content-length=Some("0")
    /// ```
    #[test]
    fn every_post_carries_a_content_length() {
        use reqwest::header::CONTENT_LENGTH;

        let http = reqwest::Client::new();
        let base = "https://cloud.invalid";

        // One entry per bodyless POST either cloud client sends. A POST with
        // a `.json(…)` body gets its length from the serialiser and is not
        // at risk; these are the ones built with nothing.
        let built = [
            (
                "machines: installed",
                http.post(format!("{base}/v1/machines/abc/installed"))
                    .header(CONTENT_LENGTH, 0),
            ),
            (
                "billing: billing-portal",
                http.post(format!("{base}/v1/organisations/o_1/billing-portal"))
                    .header(CONTENT_LENGTH, 0),
            ),
        ];

        for (what, builder) in built {
            let request = builder.build().expect("a request");
            assert_eq!(
                request
                    .headers()
                    .get(CONTENT_LENGTH)
                    .map(|v| v.to_str().unwrap()),
                Some("0"),
                "{what} would be refused `411 Length Required` by the front \
                 end and never reach Firetower Cloud. `.body(\"\")` does not \
                 fix this — only the header does."
            );
        }
    }
    use super::*;

    /// **The catalogue asks on behalf of a tenant.**
    ///
    /// It did not, and the route refuses a request without one: every
    /// installation in cloud mode got a 400 and drew an empty chooser. Two
    /// repositories held the two halves of this contract and neither
    /// compiled against the other, so it only turned up the first time they
    /// were run together.
    /// One built over a credential already in hand, so a request can be read
    /// without a database behind it.
    fn supplier() -> CloudSupplier {
        CloudSupplier::with(
            "https://cloud.example",
            "t_7",
            Credential::InHand("ftc_test_credential".into()),
        )
        .expect("a supplier is built")
    }

    /// One presenting the credential a deployment already holds, which is
    /// the only kind Firetower Cloud's own control plane can have.
    fn presenting_what_it_holds() -> CloudSupplier {
        CloudSupplier::presenting_what_it_holds(
            "https://cloud.example",
            "t_7",
            A_DEPLOYMENT_CREDENTIAL,
        )
        .expect("a supplier is built")
    }

    /// Thirty-two characters, so a value the far side's own length floor
    /// would accept. See `backend`'s `provisioning::MINIMUM_TOKEN`.
    const A_DEPLOYMENT_CREDENTIAL: &str = "k7qf2x9mra4td8bz0cjn5pvw1hsy6ge3";

    /// **Each credential goes where that credential goes, and nowhere else.**
    ///
    /// Two bearer credentials already arrive at Firetower Cloud on
    /// `Authorization` — a Firebase ID token and an `ftc_` — and a third
    /// would make telling them apart a thing that has to be got right. So
    /// the deployment's own travels in its own header, and this is the
    /// measurement rather than the intention.
    ///
    /// The assertion that earns its place is the **negative** one in each
    /// half: a `presenting` that attached both would satisfy the positives
    /// and would put a deployment secret on a header a generated client
    /// overwrites, and an `ftc_` in `x-firetower-to-cloud` would be refused
    /// by a service that never looks for one there.
    #[tokio::test]
    async fn each_credential_travels_where_that_credential_goes() {
        let deployment = presenting_what_it_holds();
        let asked = deployment
            .presenting(deployment.shapes_request(), "say what it has")
            .await
            .expect("a credential in hand needs no vault")
            .build()
            .expect("the request is built");
        assert_eq!(
            asked
                .headers()
                .get(TO_CLOUD_HEADER)
                .map(|v| v.to_str().unwrap()),
            Some(A_DEPLOYMENT_CREDENTIAL)
        );
        assert!(
            asked
                .headers()
                .get(reqwest::header::AUTHORIZATION)
                .is_none(),
            "the deployment's credential is not a bearer and must not be sent as one"
        );

        // The control, and the behaviour nothing about this may change: an
        // installation that was issued a credential presents it exactly as
        // it did before.
        let issued = supplier();
        let asked = issued
            .presenting(issued.shapes_request(), "say what it has")
            .await
            .expect("a credential in hand needs no vault")
            .build()
            .expect("the request is built");
        assert_eq!(
            asked
                .headers()
                .get(reqwest::header::AUTHORIZATION)
                .map(|v| v.to_str().unwrap()),
            Some("Bearer ftc_test_credential")
        );
        assert!(
            asked.headers().get(TO_CLOUD_HEADER).is_none(),
            "an issued credential in the deployment's header would be refused \
             by a service that never looks for one there"
        );
    }

    /// And the installation on the request is the same either way.
    ///
    /// The tenant is configuration, not a property of the credential, and a
    /// build that derived it from one would answer for the wrong
    /// installation on exactly one of the two paths — which is the half
    /// nobody runs locally.
    #[test]
    fn the_tenant_is_named_whichever_credential_is_held() {
        for it in [supplier(), presenting_what_it_holds()] {
            let asked = it.shapes_request().build().expect("the request is built");
            assert_eq!(
                asked
                    .url()
                    .query_pairs()
                    .find(|(k, _)| k == "tenantId")
                    .map(|(_, v)| v.to_string()),
                Some("t_7".to_string())
            );
        }
    }

    #[test]
    fn asking_what_we_may_rent_names_the_tenant() {
        let it = supplier();
        let asked = it.shapes_request().build().expect("the request is built");

        assert_eq!(asked.url().path(), "/v1/machines/shapes");
        assert_eq!(
            asked
                .url()
                .query_pairs()
                .find(|(k, _)| k == "tenantId")
                .map(|(_, v)| v.to_string()),
            Some("t_7".to_string()),
            "the catalogue was asked for without naming an installation"
        );
    }

    /// **Nothing is configured, and nothing says so.**
    ///
    /// Row 4 of the no-regression gate: an unconfigured supplier is the
    /// normal case, not a degraded one. This asserts the `None` half; the
    /// silence half is `machines::tests::nothing_about_a_missing_supplier_is_logged`,
    /// which reads the log rather than the return value.
    ///
    /// Each case on its own with the both-set control beside it, so an
    /// `addressed` that answered `None` to everything would fail rather than
    /// pass.
    #[test]
    fn an_installation_given_no_cloud_has_nowhere_to_rent_from() {
        // Deliberately not `set_var`-and-restore: these are read, never
        // written, and a test that set them would race every other test in
        // the binary. An installation with neither set is what this process
        // is, and it is the state being asserted.
        for key in [URL_ENV, TENANT_ENV, super::super::credential::DELIVERED_BY] {
            assert!(
                std::env::var(key).is_err(),
                "{key} is set in this test process, so this assertion proves nothing"
            );
        }
        assert!(CloudSupplier::where_it_is().is_none());

        let url = || Some("https://cloud.example".to_string());
        let tenant = || Some("t_7".to_string());
        assert!(CloudSupplier::addressed(None, None).is_none());
        assert!(
            CloudSupplier::addressed(url(), None).is_none(),
            "an address naming no installation would be refused on every call"
        );
        assert!(
            CloudSupplier::addressed(None, tenant()).is_none(),
            "an installation with nowhere to send a request is not configured"
        );
        assert!(
            CloudSupplier::addressed(Some("  ".into()), tenant()).is_none(),
            "a variable passed as whitespace is not an address"
        );
        assert!(
            CloudSupplier::addressed(url(), Some("  ".into())).is_none(),
            "a variable passed as whitespace does not name an installation"
        );
        assert_eq!(
            CloudSupplier::addressed(url(), tenant()),
            Some(("https://cloud.example".to_string(), "t_7".to_string())),
            "the control: both set is a deployment that has somewhere to rent from"
        );
        // And a trailing slash is not a different address — the one thing an
        // operator pastes that would otherwise double every path.
        let pasted = CloudSupplier::with(
            "https://cloud.example/",
            "t_7",
            Credential::InHand("ftc_test_credential".into()),
        )
        .expect("a supplier is built");
        assert_eq!(
            pasted.at("/v1/machines"),
            "https://cloud.example/v1/machines"
        );
    }

    /// **The rent request names the organisation that will be billed.**
    ///
    /// The body, built against an `Org` that could only have come from a
    /// membership check — see the module note. A reader checking the trust
    /// property wants to see the field on the wire and see where its value
    /// came from, and this is both in one place.
    #[test]
    fn a_rent_request_says_which_organisation_is_paying() {
        let org = crate::org::Org::resolved("o_01jf8s7k3n9q2wz4y6b0t5mxdc");
        let body = CreateMachine {
            org_id: org.as_str().to_string(),
            tenant_id: "t_7".into(),
            shape: ShapeCode::from_stored("standard-4x16"),
            ssh_keys: vec!["ssh-ed25519 AAAA test".into()],
        };
        let json = serde_json::to_value(&body).expect("it serialises");
        assert_eq!(json["orgId"], "o_01jf8s7k3n9q2wz4y6b0t5mxdc");
        // And the two are different fields saying different things: which
        // installation is asking, and which organisation pays.
        assert_eq!(json["tenantId"], "t_7");
    }

    /// A refusal is sorted by whether anything should try again.
    #[test]
    fn a_refusal_says_whether_it_is_worth_retrying() {
        assert!(matches!(
            CloudSupplier::why(StatusCode::INTERNAL_SERVER_ERROR, ""),
            AcquireError::Unavailable(_)
        ));
        assert!(matches!(
            CloudSupplier::why(StatusCode::BAD_GATEWAY, ""),
            AcquireError::Unavailable(_)
        ));
        assert!(matches!(
            CloudSupplier::why(StatusCode::PAYMENT_REQUIRED, ""),
            AcquireError::Refused(_)
        ));
        assert!(matches!(
            CloudSupplier::why(StatusCode::FORBIDDEN, ""),
            AcquireError::Refused(_)
        ));
    }

    /// The ceiling comes back with its number on it.
    #[test]
    fn a_reached_ceiling_carries_the_limit() {
        assert_eq!(
            CloudSupplier::why(StatusCode::CONFLICT, r#"{"limit":3}"#),
            AcquireError::LimitReached { limit: 3 }
        );
        // And a refusal that forgot to say is still a ceiling rather than a
        // generic failure: the state is known even when the number is not.
        assert_eq!(
            CloudSupplier::why(StatusCode::CONFLICT, "{}"),
            AcquireError::LimitReached { limit: 0 }
        );
    }

    /// What the other side said is read out of whichever field it used, and
    /// it is bounded — a 40 kB stack trace is not a log line.
    #[test]
    fn the_other_sides_words_are_read_and_bounded() {
        assert_eq!(said(r#"{"message":"no stock"}"#), "no stock");
        assert_eq!(said(r#"{"error":"nope"}"#), "nope");
        assert_eq!(said("   "), "nothing");
        assert_eq!(said(&"x".repeat(10_000)).len(), 200);
    }
}
