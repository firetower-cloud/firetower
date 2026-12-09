//! The real [`MachineSupplier`]: HTTP to Firetower Cloud.
//!
//! Six calls, the bodies in [`wire`](super::wire), and nothing else. This is
//! the only thing in this repository that knows Firetower Cloud has an
//! address, and it is **not reachable at all on an installation that has not
//! been given one** — see [`CloudSupplier::from_env`], which answers `None`
//! and says nothing when it is not configured.
//!
//! ## What it holds, and what it must never hold
//!
//! A base address, a tenant id and a credential for *Firetower Cloud*. That
//! is the whole list.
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

use super::wire::{CreateMachine, MachineAccepted, MachineReleased, MachineResized, MachineStatus};
use super::{AcquireError, Acquisition, MachineSupplier};

/// How long one call to Firetower Cloud gets.
///
/// Short, and it can be: every one of these six is a row written in a
/// database over there, and none of them waits on a provider. Acquiring in
/// particular returns as soon as the lease row exists — the machine takes
/// minutes and is asked about with [`MachineSupplier::status`] instead,
/// which is the whole reason that method exists.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(20);

/// Firetower Cloud, over HTTP.
pub struct CloudSupplier {
    http: reqwest::Client,
    /// Where Firetower Cloud is, with no trailing slash.
    base: String,
    /// Which installation is asking. Opaque — see [`CreateMachine::tenant_id`].
    tenant_id: String,
    /// What this installation presents. Sent as a bearer token.
    ///
    /// The credential a control plane presents is not settled yet; whatever
    /// it turns out to be, it goes here and not in a body.
    token: String,
}

impl CloudSupplier {
    /// Build one against a given address.
    pub fn new(
        base: impl Into<String>,
        tenant_id: impl Into<String>,
        token: impl Into<String>,
    ) -> Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder()
                .user_agent(concat!("firetower/", env!("CARGO_PKG_VERSION")))
                .timeout(PATIENCE)
                .build()
                .context("building an http client for Firetower Cloud")?,
            base: base.into().trim_end_matches('/').to_string(),
            tenant_id: tenant_id.into(),
            token: token.into(),
        })
    }

    /// One, if this installation was given a Firetower Cloud to rent from.
    ///
    /// **`None` is the ordinary answer and it is silent.** No warning, no
    /// error, no line in the log: there is nothing wrong with a Firetower
    /// whose machines are its operator's own, and a start-up message saying
    /// "no machine supplier configured" would be telling somebody they are
    /// missing something they are not. `the_absent_supplier_is_silent`
    /// asserts that rather than asking for it on trust.
    ///
    /// All three have to be present. Two out of three is a half-configured
    /// deployment, and answering `Some` for one would mount four routes that
    /// cannot work — which is worse than the absence it was trying to
    /// tolerate.
    pub fn from_env() -> Option<Self> {
        let base = std::env::var("FIRETOWER_CLOUD_URL").ok()?;
        let tenant_id = std::env::var("FIRETOWER_CLOUD_TENANT").ok()?;
        let token = std::env::var("FIRETOWER_CLOUD_TOKEN").ok()?;
        if base.is_empty() || tenant_id.is_empty() || token.is_empty() {
            return None;
        }
        // A client that will not build is worth nothing and is not worth a
        // panic either: the installation has no supplier, which is the state
        // almost every installation is in anyway.
        Self::new(base, tenant_id, token).ok()
    }

    fn at(&self, path: &str) -> String {
        format!("{}{path}", self.base)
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
        let answer = request
            .bearer_auth(&self.token)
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
            .shapes_request()
            .bearer_auth(&self.token)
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

        let answer = self
            .http
            .post(self.at("/v1/machines"))
            .bearer_auth(&self.token)
            .json(&CreateMachine {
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
                    .post(self.at(&format!("/v1/machines/{}/installed", r.as_str()))),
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
    use super::*;

    /// **The catalogue asks on behalf of a tenant.**
    ///
    /// It did not, and the route refuses a request without one: every
    /// installation in cloud mode got a 400 and drew an empty chooser. Two
    /// repositories held the two halves of this contract and neither
    /// compiled against the other, so it only turned up the first time they
    /// were run together.
    #[test]
    fn asking_what_we_may_rent_names_the_tenant() {
        let it = CloudSupplier::new("https://cloud.example", "t_7", "secret")
            .expect("a supplier is built");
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
    #[test]
    fn an_installation_given_no_cloud_has_no_supplier() {
        // Deliberately not `set_var`-and-restore: these three are read, never
        // written, and a test that set them would race every other test in
        // the binary. An installation with none of them set is what this
        // process is, and it is the state being asserted.
        for key in [
            "FIRETOWER_CLOUD_URL",
            "FIRETOWER_CLOUD_TENANT",
            "FIRETOWER_CLOUD_TOKEN",
        ] {
            assert!(
                std::env::var(key).is_err(),
                "{key} is set in this test process, so this assertion proves nothing"
            );
        }
        assert!(CloudSupplier::from_env().is_none());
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
