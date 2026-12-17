//! Renting a machine rather than being given one.
//!
//! A **lease** is a machine somebody is paying for by the hour or the month,
//! stood up by Firetower Cloud and handed over as an address. It is a fact
//! about *where the machine came from*, and it is deliberately orthogonal to
//! [`Compute`](crate::Compute), which answers *how we reach one*.
//!
//! ## Why this is not a `Compute` variant
//!
//! It was the obvious first idea and it is wrong. `Compute` is the dialling
//! instructions: an address, an account, a port, a key — the things
//! [`Compute::ssh_destination`](crate::Compute::ssh_destination) assembles.
//! A rented machine is reached in **exactly** the way a machine somebody
//! added by hand is reached, because it is the same thing: an sshd, an
//! account, and Firetower's public key already in `authorized_keys`. The only
//! difference is who put the key there.
//!
//! A `Compute::Leased` variant would therefore have had to carry every field
//! `Compute::Server` carries, plus the lease — and then every piece of code
//! that connects, installs, drains or diagnoses would need to handle two
//! variants that dial identically. The first one somebody forgot would be a
//! rented machine that could not be reached, and nothing about it would fail
//! to compile.
//!
//! So a rented machine **is** a `Compute::Server`, with a `lease` beside it.
//! The lease is what the interface draws a price and a Release button from,
//! and nothing that connects to a machine reads it at all.
//!
//! ## A self-hosted Firetower has none of this
//!
//! [`Host::lease`](crate::Host#structfield.lease) is `None` on every machine
//! in every installation that is not renting, which is the **ordinary** case
//! and not a degraded one. Nothing here is configured, nothing is required,
//! and nothing warns. See `machines` in `ft-server` for the seam, which is an
//! `Option` for the same reason.
//!
//! ## Casing
//!
//! Fields are `camelCase`, like the rest of this crate's API types. Enum
//! values are `snake_case`, which is **not** this crate's habit —
//! [`HostState`](crate::HostState) is `Online` — and is deliberate: these
//! values are minted by Firetower Cloud and stored in a column there, so the
//! spelling is its. One state, one spelling. `ft-cloud-machines`'s `wire`
//! module carries the whole argument.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use utoipa::ToSchema;

/// Firetower Cloud's handle on one lease. **Opaque.**
///
/// Whatever `POST /v1/machines` answered with, carried back on every call
/// about that machine. It is a UUID today and **nothing here may parse it**:
/// the only thing this side knows is that two equal strings are the same
/// lease.
///
/// A `String` newtype rather than one of [`ids`](crate::ids)' prefixed ULIDs,
/// because this id is not ours to mint. There is no `new()` on purpose.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
#[schema(value_type = String)]
pub struct LeaseRef(String);

impl LeaseRef {
    /// Wrap one that came from the wire or from the database.
    pub fn from_stored(reference: impl Into<String>) -> Self {
        Self(reference.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for LeaseRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for LeaseRef {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(s.to_string()))
    }
}

/// Where a lease has got to, in Firetower Cloud's words.
///
/// Eight states and no transitions here: the machine that moves between them
/// is Firetower Cloud's, and this side reads the answer. Two of them are
/// worth knowing because the screen has to draw them specially:
///
/// - `installing` is **this** control plane's work, not Firetower Cloud's.
///   There is an address and `install/worker.sh` is running on it over ssh,
///   exactly as it does for a machine somebody added by hand.
/// - `awaiting_stock` is **not a failure**. The provider has none of this
///   size right now, nothing is being charged, and the machine is still on
///   its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LeaseState {
    Requested,
    Provisioning,
    Installing,
    Ready,
    Releasing,
    Released,
    Failed,
    AwaitingStock,
}

impl LeaseState {
    /// Every state. For a test that walks all of them, and for the migration
    /// that has to accept all of them.
    pub const ALL: [LeaseState; 8] = [
        LeaseState::Requested,
        LeaseState::Provisioning,
        LeaseState::Installing,
        LeaseState::Ready,
        LeaseState::Releasing,
        LeaseState::Released,
        LeaseState::Failed,
        LeaseState::AwaitingStock,
    ];

    /// The one spelling: on the wire, in the stored lease, and in a log line.
    pub fn as_str(&self) -> &'static str {
        match self {
            LeaseState::Requested => "requested",
            LeaseState::Provisioning => "provisioning",
            LeaseState::Installing => "installing",
            LeaseState::Ready => "ready",
            LeaseState::Releasing => "releasing",
            LeaseState::Released => "released",
            LeaseState::Failed => "failed",
            LeaseState::AwaitingStock => "awaiting_stock",
        }
    }
}

impl fmt::Display for LeaseState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Which size is being rented, by Firetower Cloud's catalogue code.
///
/// A code and not a size: what `standard-4x16` costs, how much memory it has
/// and whether it is sold by the hour are the catalogue's answers, read with
/// `MachineSupplier::catalogue`. Carrying only the code means a re-priced
/// catalogue does not have to be mirrored here.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
#[schema(value_type = String, example = "standard-4x16")]
pub struct ShapeCode(String);

impl ShapeCode {
    pub fn from_stored(code: impl Into<String>) -> Self {
        Self(code.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ShapeCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for ShapeCode {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(s.to_string()))
    }
}

/// Where a rented machine is, by Firetower Cloud's region code.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
#[schema(value_type = String, example = "eu")]
pub struct RegionCode(String);

impl RegionCode {
    pub fn from_stored(code: impl Into<String>) -> Self {
        Self(code.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RegionCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for RegionCode {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(s.to_string()))
    }
}

/// Where to reach a rented machine, and as what.
///
/// The same two things adding a machine by hand asks for — *"Then the address
/// and the account"* — which is the point: a rented machine goes through the
/// add-a-machine flow from here on, and this is what fills the form in.
///
/// It carries the account because only whoever made the machine knows which
/// one the image has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Address {
    /// An address or a name that resolves. Goes into an ssh destination as-is.
    pub host: String,
    /// Absent is 22, which is what `Compute::Server` means by an absent port
    /// too.
    pub port: Option<u16>,
    /// The account to connect as, and the account agents will run as.
    pub user: String,
}

/// When a released machine actually goes away.
///
/// **This reaches the customer**, which is the whole reason it is two
/// outcomes. A machine sold by the hour stops being charged for the moment it
/// is released; one sold by the month runs — and is paid for — to the end of
/// the month that is bought. Somebody pressing Release is owed the date in
/// the second case, and one success response would have them believe the
/// first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ReleaseOutcome {
    /// Gone. The charge stops at the same moment.
    Released,
    /// Kept until the end of the term that is paid for, then destroyed. It
    /// keeps working until then and the charge does not change.
    AtEndOfTerm {
        /// When it goes, in UTC. The date to put on screen.
        until: DateTime<Utc>,
    },
}

/// What something costs, in the currency it costs it in.
///
/// **An amount is never carried without its currency**, and that is this
/// type's whole reason to exist. The figures in the scoping documents were
/// written with a euro sign in front of them and the provider's `/pricing`
/// reports `currency: USD` for this account — so every one of those was a
/// dollar figure wearing the wrong symbol. A bare `price_cents_per_month:
/// i64` is the shape that made that mistake possible, and the next place it
/// would have been made is a price on a screen in front of somebody about to
/// pay it.
///
/// So the two travel together, from the catalogue to the button. Nothing on
/// this side converts between currencies, chooses one, or has a default:
/// whatever the catalogue said is what is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Money {
    /// Minor units — cents, pence, öre. **Integer, never a float.**
    pub cents: i64,
    pub currency: CurrencyCode,
}

impl fmt::Display for Money {
    /// For a log line and a panic message, **not for a screen.**
    ///
    /// The interface formats this with the platform's own currency
    /// formatter, which knows where the symbol goes and whether there is a
    /// space after it. `desktop/src/api/money.ts` is that, and this is
    /// deliberately not a second answer to the same question.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.currency, self.cents)
    }
}

/// A **rate** — an amount per unit of time — in the currency it is in.
///
/// Millionths of a currency unit rather than cents, which is why this is a
/// second type beside [`Money`] rather than a field on it.
///
/// The supplier quotes an hourly figure of $0.0104 for the smallest machine.
/// In cents that is 1.04, which a cents field cannot hold: rounded it is
/// $0.01 and ceiled it is $0.02 — 4% under and 92% over before any margin.
/// A rate is multiplied by hundreds of hours before anybody is billed for
/// it, so the third decimal place is real money by the end of a month.
///
/// [`Money`] is an **amount somebody is billed** — whole, final, read off a
/// screen. A `Rate` is a **figure that gets multiplied**, and what makes it
/// safe is precision rather than roundness. `desktop/src/api/money.ts`
/// renders both and is the only thing that decides how either looks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Rate {
    /// Millionths of a currency unit, per hour. $1.00 an hour is
    /// `1_000_000`. **Integer, never a float.**
    #[schema(example = 14858)]
    pub micros: i64,
    pub currency: CurrencyCode,
}

impl fmt::Display for Rate {
    /// For a log line and a panic message, **not for a screen** — see
    /// [`Money`]'s, which says the same thing for the same reason.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} per hour", self.currency, self.micros)
    }
}

/// Which currency, by ISO 4217 code — `USD`, `EUR`.
///
/// **Opaque, like [`ShapeCode`] and [`RegionCode`] beside it.** It is minted
/// by the catalogue, nothing here parses it, and nothing here has a default
/// for it. A `String` would have been the same three characters and would
/// also have been assignable from any other string in scope, which on a type
/// whose entire job is to stop a figure being shown in the wrong currency is
/// the one property worth paying a newtype for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
#[schema(value_type = String, example = "USD")]
pub struct CurrencyCode(String);

impl CurrencyCode {
    pub fn from_stored(code: impl Into<String>) -> Self {
        Self(code.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CurrencyCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for CurrencyCode {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(s.to_string()))
    }
}

/// Which production line a shape comes off.
///
/// **The catalogue's answer, not an inference.** This was read out of the
/// processor in the client for one release — a code whose processor looked
/// like Apple silicon was a Mac — and that is the wrong home for it: it
/// decides the first step of the buying flow, so being wrong puts a Mac in
/// the Linux list at a tenth of the price, and the server knows.
///
/// `general` and `apple` rather than `linux` and `mac`, because the
/// distinction the catalogue is drawing is *which production line* — shared
/// cloud instances against dedicated Apple hardware — and the operating
/// system is a consequence of that rather than the thing being named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    /// A shared cloud instance. Resizable, prorated, ready in seconds.
    General,
    /// Apple hardware. Not resizable, sold by the month.
    Apple,
}

/// Which instruction set a shape's processor runs.
///
/// **Shown, never substituted.** The owner's rule on this is that we do not
/// fall back to ARM by default — we display ARM when we know we use ARM.
/// `arm` genuinely changes what a customer can run: an x86 container image
/// or a prebuilt x86 binary fails on it, or worse succeeds and produces the
/// wrong artefact. So this is a fact about the machine somebody is buying
/// rather than a detail of how it is built.
///
/// **It is also in [`Shape::display_name`]** — `Linux ARM Large EU` — which
/// is where a reader meets it, because the new codes are
/// platform · architecture · size · region. This field is the same fact in
/// a form a program can check, so that nothing has to parse a display
/// string to know what it is selling. `processor` in the desktop chooser
/// used to read the chip out of `display_name` with a regex and that is
/// exactly the mistake this prevents a second time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Architecture {
    /// 64-bit x86. What every Firetower shape was until Large.
    X86,
    /// 64-bit ARM. Large is the only one, and it is the only machine that
    /// exists in that gap — the x86 machine with Large's specs provisions
    /// one time in nine.
    Arm,
}

/// How a shape is sold, which decides what releasing one does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Term {
    /// Charged for what is used, to the hour. Releasing stops the charge.
    Prorated,
    /// Bought by the month. Releasing takes effect at the end of the month
    /// that is paid for — [`ReleaseOutcome::AtEndOfTerm`].
    Monthly,
}
/// One size a machine can be rented in, as the catalogue offers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Shape {
    pub code: ShapeCode,
    pub region: RegionCode,
    /// What to call [`Shape::region`] on screen — `Europe`.
    ///
    /// **A region code is not a place name.** `eu`, `hel1` and `fsn1` are
    /// how a provider is addressed, and putting one in front of somebody
    /// choosing where their machine goes tells them nothing. The code stays
    /// because it is what the catalogue is keyed on; this is the half a
    /// person reads.
    ///
    /// `None` is "there is no label, draw the code" rather than an error —
    /// which is what every catalogue did before this field existed. It is
    /// the same column `backend`'s `regions.display_name` holds, so the
    /// hosted catalogue can fill it without this side changing.
    ///
    /// **Not the city.** `regions.location_label` is *"Falkenstein,
    /// Germany"* and is deliberately not what goes here: the decision in
    /// front of somebody is which continent their machine and its latency
    /// live on, and a town they have not heard of does not help them take
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_label: Option<String>,
    /// Which of the two lists this belongs in. See [`ShapeKind`].
    pub kind: ShapeKind,
    /// Which instruction set it runs — see [`Architecture`].
    ///
    /// **`None` is "this catalogue does not say", and it is drawn as
    /// nothing.** Not as `x86`: a default in either direction is a claim
    /// about somebody's machine that nothing checked, and the one wearing
    /// the wrong answer breaks a build either way round. It is optional for
    /// `Shape::region_label`'s reason — so the hosted catalogue can fill it
    /// without this side changing — and `region_label`'s note is the same
    /// note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub architecture: Option<Architecture>,
    /// What to call it on screen.
    pub display_name: String,
    pub cpus: u32,
    pub memory_mb: u64,
    pub disk_gb: u32,
    /// What one month of it costs, **and in which currency**.
    ///
    /// One value rather than a number and an assumption — see [`Money`]. A
    /// re-priced or re-denominated catalogue is read, not mirrored here.
    ///
    /// **The catalogue computes this per request** from what the machine
    /// costs its supplier, so it moves when a supplier's price moves. What
    /// it does not move is a machine somebody is already renting: a lease
    /// copies its rate when it is created. So this is what a machine rented
    /// *now* will cost for as long as it runs, which is the thing worth
    /// putting on a button.
    pub price_per_month: Money,
    /// What one hour of it costs, in micros — see [`Rate`].
    ///
    /// Beside the monthly figure and not derived from it: the supplier
    /// answers both in one call, and a month is sold more cheaply than 730
    /// hours of the same machine. Dividing one into the other would throw
    /// that discount away and disagree with the invoice.
    ///
    /// `None` is a catalogue that does not publish one — every supplier
    /// answered without it before this field existed, and a missing rate is
    /// drawn as nothing rather than invented.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_per_hour: Option<Rate>,
    pub term: Term,
    /// What is already on the machine when it is handed over.
    ///
    /// **A property of the image, carried on the shape.** Every shape a
    /// supplier offers off one image repeats one manifest, which is the
    /// cost of this arrangement and is paid deliberately: a catalogue can
    /// hold two production lines — see [`ShapeKind`] — and Apple hardware
    /// does not boot the Linux image, so an installation-wide manifest
    /// beside the list would be a single answer to a question with two.
    /// Keeping it here also leaves `GET /v1/machines/shapes` an array,
    /// rather than turning a published route into a document and every
    /// generated client with it.
    ///
    /// `None` is "this catalogue does not say", and is what every supplier
    /// answers until it can read a real one. **Nothing invents it**: an
    /// interface with no manifest draws no contents list, which is better
    /// than a list that was true when somebody typed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageManifest>,
    /// Whether one is **likely** to be available. A hint, not a promise.
    ///
    /// **Measured on the provider's side: its own availability field
    /// under-reports.** A size reported as unavailable has been created
    /// successfully and the machine booted. So `false` means "put it lower on
    /// the list", and a screen that **hid** a size on the strength of it
    /// would be hiding a machine that works.
    ///
    /// `MachineSupplier::acquire` is the only real answer, and asking for an
    /// out-of-stock size is how a lease comes to be waiting for it — which is
    /// an ordinary thing for a lease to be doing.
    pub in_stock: bool,
}

/// What a machine comes with, **as the image itself reports it**.
///
/// The create screen used to promise *"Node, Rust, Python, Docker"* — a
/// sentence written before the image existed, partly untrue by the time it
/// was read, and wrong in a new way every time the image was rebuilt. This
/// is the opposite arrangement: the image records what was installed on it,
/// the supplier reads that back, and nothing between the two holds a list a
/// person has to remember to update.
///
/// So **nothing here is ever hand-written**. A supplier that cannot read a
/// manifest answers `None` rather than filling one in, and the only honest
/// way to change what this says is to change what the image contains.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImageManifest {
    /// The base image, named for a person: `Ubuntu 24.04`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// When the image was built.
    ///
    /// **Worth showing**, because it is also the answer to "how old is the
    /// software on this": the image carries its packages as of this date and
    /// nothing upgrades them between the build and a machine being handed
    /// over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built: Option<DateTime<Utc>>,
    /// Each tool on it, named as the image names it.
    ///
    /// Empty rather than absent when the image lists none, so a reader does
    /// not have to tell "no tools" from "no manifest" — that is what the
    /// whole [`ImageManifest`] being `None` means.
    #[serde(default)]
    pub tools: Vec<ImageTool>,
}

/// One thing the image has on it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImageTool {
    /// What the image calls it — `node`, `go`, `gh`.
    ///
    /// **Not prettified on the way through.** A map from `node` to
    /// *"Node.js"* would be a hand-maintained list of exactly the kind this
    /// type exists to abolish, and it would go stale the first time the
    /// image gained a tool nobody had written a name for.
    pub name: String,
    /// What version of it, when the image said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// What a machine on this fleet is being rented under.
///
/// The one new field on [`Host`](crate::Host), and `None` on every machine in
/// every installation that is not renting. See the module note for why this
/// is beside `compute` rather than inside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Lease {
    /// Firetower Cloud's handle. Opaque, and the only thing needed to resize
    /// or release.
    pub reference: LeaseRef,
    pub shape: ShapeCode,
    pub region: RegionCode,
    pub state: LeaseState,
    /// Set once a release has been asked for and the machine is not gone yet.
    ///
    /// The customer-visible half of [`ReleaseOutcome::AtEndOfTerm`]: a
    /// machine that is still working, still charged for, and has a date on
    /// it. `None` on a machine nobody has released, and on one that went
    /// immediately — there is nothing to say about a machine that is gone.
    #[serde(default)]
    pub releases_at: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spelling this side reads is the spelling Firetower Cloud writes.
    ///
    /// `ft-cloud-machines` has the same assertion over the same eight
    /// strings. Two independent copies of one list is the arrangement
    /// `fixtures/machines-v1.json` exists to hold together, and this is the
    /// half of it that can be checked without the file.
    #[test]
    fn one_state_has_one_spelling() {
        for state in LeaseState::ALL {
            let json = serde_json::to_string(&state).expect("it serialises");
            assert_eq!(json, format!("\"{}\"", state.as_str()));
            assert_eq!(
                serde_json::from_str::<LeaseState>(&json).expect("it comes back"),
                state
            );
        }
    }

    /// A lease reference is a bare string on the wire, because it is opaque.
    #[test]
    fn a_lease_reference_is_an_opaque_string() {
        let reference = LeaseRef::from_stored("b2c4e6a8-1357-4bd9-8e0f-2a4c6e8a0b1d");
        let json = serde_json::to_string(&reference).expect("it serialises");
        assert_eq!(json, "\"b2c4e6a8-1357-4bd9-8e0f-2a4c6e8a0b1d\"");
        assert_eq!(
            serde_json::from_str::<LeaseRef>(&json).expect("it comes back"),
            reference
        );
    }

    /// **An amount never travels without its currency.**
    ///
    /// The field this replaced was `priceCentsPerMonth: 3200`, and every
    /// figure quoted against it in the scoping documents carried a euro sign
    /// while the provider's `/pricing` reported `USD`. The assertion is that
    /// the currency is on the wire beside the number, so neither end can
    /// supply one of its own.
    #[test]
    fn a_price_carries_the_currency_it_is_in() {
        let price = Money {
            cents: 3_200,
            currency: CurrencyCode::from_stored("USD"),
        };
        let json = serde_json::to_value(&price).expect("it serialises");
        assert_eq!(
            json,
            serde_json::json!({ "cents": 3200, "currency": "USD" })
        );
        assert_eq!(
            serde_json::from_value::<Money>(json).expect("it comes back"),
            price
        );

        // A code is a bare string on the wire, like the other three codes
        // this side is handed and does not mint.
        assert_eq!(
            serde_json::to_string(&CurrencyCode::from_stored("EUR")).expect("it serialises"),
            "\"EUR\""
        );
    }

    /// A shape with no currency on its price is not a shape.
    ///
    /// The one failure worth asserting rather than trusting: a catalogue
    /// that answered with a bare number would otherwise be read with
    /// whatever currency the reader assumed.
    #[test]
    fn a_shape_whose_price_has_no_currency_is_refused() {
        let without = serde_json::json!({
            "code": "standard-4x16", "region": "eu", "kind": "general",
            "displayName": "Standard", "cpus": 4, "memoryMb": 16384, "diskGb": 160,
            "pricePerMonth": { "cents": 3200 },
            "term": "prorated", "inStock": true,
        });
        assert!(serde_json::from_value::<Shape>(without).is_err());
    }

    /// **Which list a shape goes in is the catalogue's to say.**
    ///
    /// Required rather than optional, and that is the point: a shape with no
    /// kind is one the interface would have to guess about, and guessing
    /// wrong puts Apple hardware in the list of cloud instances at a tenth
    /// of the price. A catalogue that cannot say is a catalogue this build
    /// refuses to read.
    #[test]
    fn a_shape_says_which_production_line_it_comes_off() {
        for (wire, kind) in [("general", ShapeKind::General), ("apple", ShapeKind::Apple)] {
            assert_eq!(
                serde_json::from_value::<ShapeKind>(serde_json::json!(wire)).expect("it reads"),
                kind
            );
            assert_eq!(
                serde_json::to_value(kind).expect("it writes"),
                serde_json::json!(wire)
            );
        }

        let kindless = serde_json::json!({
            "code": "standard-4x16", "region": "eu",
            "displayName": "Standard", "cpus": 4, "memoryMb": 16384, "diskGb": 160,
            "pricePerMonth": { "cents": 3200, "currency": "USD" },
            "term": "prorated", "inStock": true,
        });
        assert!(serde_json::from_value::<Shape>(kindless).is_err());
    }

    /// **A catalogue that says nothing new looks exactly as it did.**
    ///
    /// `regionLabel`, `image`, `pricePerHour` and `architecture` are all
    /// additive, and all have to be *absent* rather than `null` when unset.
    /// `fixtures/machines-v1.json` is committed identically in `backend` and
    /// compared by key path on both sides, so a `null` here is a key there —
    /// a contract break in a repository this one cannot change, for fields
    /// it is not yet sending.
    #[test]
    fn the_fields_a_catalogue_has_not_filled_in_are_not_on_the_wire() {
        let plain = Shape {
            code: ShapeCode::from_stored("standard-4x16"),
            region: RegionCode::from_stored("eu"),
            region_label: None,
            kind: ShapeKind::General,
            display_name: "Standard".into(),
            cpus: 4,
            memory_mb: 16_384,
            disk_gb: 160,
            price_per_month: Money {
                cents: 3_200,
                currency: CurrencyCode::from_stored("USD"),
            },
            price_per_hour: None,
            architecture: None,
            term: Term::Prorated,
            in_stock: true,
            image: None,
        };
        let json = serde_json::to_value(&plain).expect("it serialises");
        let on_the_wire: Vec<&String> = json.as_object().expect("an object").keys().collect();
        assert!(
            !on_the_wire.iter().any(|k| {
                *k == "regionLabel" || *k == "image" || *k == "pricePerHour" || *k == "architecture"
            }),
            "an unfilled field is on the wire: {on_the_wire:?}"
        );

        // And a catalogue that has never heard of either still reads.
        let older = serde_json::json!({
            "code": "standard-4x16", "region": "eu", "kind": "general",
            "displayName": "Standard", "cpus": 4, "memoryMb": 16384, "diskGb": 160,
            "pricePerMonth": { "cents": 3200, "currency": "USD" },
            "term": "prorated", "inStock": true,
        });
        assert_eq!(
            serde_json::from_value::<Shape>(older).expect("it reads"),
            plain
        );
    }

    /// **`arm` survives the wire, and absent is not `x86`.**
    ///
    /// The one field on a shape that a wrong answer is worse than no answer
    /// on. Large is the only ARM class and an x86 container image fails on
    /// it, or worse succeeds and produces the wrong artefact — so a
    /// catalogue that does not say must read as *not saying*, and a
    /// catalogue that says `arm` must still say `arm` at the other end.
    #[test]
    fn an_architecture_is_carried_and_never_guessed() {
        let large: Shape = serde_json::from_value(serde_json::json!({
            "code": "linux-arm-large-eu", "region": "eu", "kind": "general",
            "architecture": "arm", "displayName": "Linux ARM Large EU",
            "cpus": 8, "memoryMb": 16384, "diskGb": 160,
            "pricePerMonth": { "cents": 5110, "currency": "USD" },
            "pricePerHour": { "micros": 70000, "currency": "USD" },
            "term": "prorated", "inStock": true,
        }))
        .expect("it reads");
        assert_eq!(large.architecture, Some(Architecture::Arm));
        assert_eq!(
            serde_json::to_value(&large).expect("it serialises")["architecture"],
            serde_json::json!("arm"),
            "lower case on the wire, as every other enum on this type is"
        );

        // **And the name says it too**, which is where a reader meets it.
        // Platform, architecture, size, region — so a catalogue whose name
        // and whose field disagree is a catalogue bug this would catch.
        assert!(large.display_name.contains("ARM"));

        // A catalogue that does not say says nothing, rather than `x86`.
        let quiet: Shape = serde_json::from_value(serde_json::json!({
            "code": "standard-4x16", "region": "eu", "kind": "general",
            "displayName": "Standard", "cpus": 4, "memoryMb": 16384, "diskGb": 160,
            "pricePerMonth": { "cents": 3200, "currency": "USD" },
            "term": "prorated", "inStock": true,
        }))
        .expect("it reads");
        assert_eq!(quiet.architecture, None);
    }

    /// **The image says what is on it, and absent is not empty.**
    ///
    /// A reader has to be able to tell *"this catalogue does not publish a
    /// manifest"* from *"this image has nothing on it"*, because the first
    /// draws no contents list and the second would draw an empty one. The
    /// first is `image: None`; the second is a manifest with no tools.
    #[test]
    fn a_manifest_that_is_missing_is_not_a_manifest_that_is_empty() {
        let none: Shape = serde_json::from_value(serde_json::json!({
            "code": "cx23", "region": "hel1", "kind": "general",
            "displayName": "2 vCPU · 4 GB · 40 GB", "cpus": 2,
            "memoryMb": 4096, "diskGb": 40,
            "pricePerMonth": { "cents": 2900, "currency": "USD" },
            "term": "prorated", "inStock": true,
        }))
        .expect("it reads");
        assert!(none.image.is_none());

        let empty: ImageManifest =
            serde_json::from_value(serde_json::json!({ "base": "Ubuntu 24.04" }))
                .expect("it reads");
        assert!(empty.tools.is_empty());
        assert_eq!(empty.base.as_deref(), Some("Ubuntu 24.04"));
        assert!(empty.built.is_none());

        // A tool whose version the image did not record is still a tool.
        let full: ImageManifest = serde_json::from_value(serde_json::json!({
            "base": "Ubuntu 24.04",
            "built": "2026-12-05T20:46:37Z",
            "tools": [{ "name": "go", "version": "1.23.4" }, { "name": "gh" }],
        }))
        .expect("it reads");
        assert_eq!(full.tools.len(), 2);
        assert_eq!(full.tools[1].name, "gh");
        assert!(full.tools[1].version.is_none());
        assert!(full.built.is_some());

        // And a tool with no version does not put a null on the wire.
        let json = serde_json::to_value(&full.tools[1]).expect("it serialises");
        assert_eq!(json, serde_json::json!({ "name": "gh" }));
    }

    /// The two release outcomes are different documents.
    #[test]
    fn a_release_says_which_of_the_two_it_was() {
        assert_eq!(
            serde_json::to_value(ReleaseOutcome::Released).expect("it serialises"),
            serde_json::json!({ "type": "released" })
        );

        let later = serde_json::to_value(ReleaseOutcome::AtEndOfTerm {
            until: "2027-02-01T00:00:00Z"
                .parse::<DateTime<Utc>>()
                .expect("a timestamp"),
        })
        .expect("it serialises");
        assert_eq!(later["type"], "at_end_of_term");
        assert!(later["until"].is_string());
    }
}
