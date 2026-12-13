//! The bodies this control plane sends to Firetower Cloud, and reads back.
//!
//! Six calls on `api.usefiretower.com`:
//!
//! | call | sends | gets |
//! |---|---|---|
//! | `GET /v1/machines/shapes` | nothing | [`MachineCatalogue`] |
//! | `POST /v1/machines` | [`CreateMachine`] | [`MachineAccepted`] |
//! | `GET /v1/machines/{ref}` | nothing | [`MachineStatus`] |
//! | `POST /v1/machines/{ref}/installed` | nothing | [`MachineStatus`] |
//! | `POST /v1/machines/{ref}/resize` | [`ResizeMachine`] | [`MachineResized`] |
//! | `DELETE /v1/machines/{ref}` | nothing | [`MachineReleased`] |
//!
//! ## Polling and billing are different routes on purpose
//!
//! `GET /v1/machines/{ref}` is the poll. It advances nothing and charges
//! nothing, so a control plane may ask it every two seconds for an hour.
//!
//! `POST /v1/machines/{ref}/installed` is called **once**, on the `ft-proto`
//! hello from the worker this control plane just installed. It is the only
//! call that moves a lease to `ready` and the only one that starts a charge.
//!
//! They were one route — `POST /v1/machines/{ref}/ready`, specified as both
//! *safe to call repeatedly* and *where billing starts*. Both cannot hold:
//! a poll would charge for a machine whose worker install had not finished.
//! Two routes make polling structurally unable to bill rather than
//! conventionally unlikely to.
//!
//! ## How these are kept in step with the other side's copy
//!
//! **Two struct sets and one shared JSON fixture.** `fixtures/machines-v1.json`
//! is committed **identically here and in the `backend` repository**. Each
//! side declares its own structs; each side has a test that compares the key
//! set of what its structs produce against that file —
//! [`tests::the_bodies_match_the_shared_fixture`] here, and
//! `ft_cloud_machines::wire::tests::the_bodies_match_the_shared_fixture`
//! there. `backend`'s CI then diffs its copy against this repository's, which
//! is the half of the check that can only live over there: this repository is
//! public and that one is not.
//!
//! This is not a new arrangement. It is exactly what
//! `fixtures/digest-v1.json` already does for the telemetry digest, between
//! the same two programs, and `telemetry.rs` gives the reason the two are not
//! one crate:
//!
//! > committed identically here and in the backend repository, which is
//! > deliberately not a shared crate: this is AGPL and that service is
//! > private. Two structs and one file, instead of a licence problem.
//!
//! The alternatives, and why not:
//!
//! - **A shared crate.** The licence question above, plus a git pin between
//!   two things their operators upgrade independently.
//! - **Rust generated from the published OpenAPI document.** `backend` has
//!   done the cross-repository version of this and deleted it: a vendored
//!   contract checked by a script with a cross-repository token **drifted by
//!   eight items**, every one of them green on both sides. Its
//!   `contract.yml` carries the post-mortem.
//! - **Two hand-maintained copies and no check.** The thing the fixture is
//!   for.
//!
//! ## This is not `ft-proto`
//!
//! `PROTOCOL_VERSION` is the worker protocol, between a control plane and the
//! `firetower-worker` binaries in its fleet, and a bump there stops every
//! worker in every fleet until it is reinstalled. Nothing here touches it.
//! [`MACHINES_WIRE_VERSION`] is a different wire between two things that
//! upgrade on their own schedules, and it starts at 1.

use ft_core::lease::{Address, LeaseRef, LeaseState, RegionCode, ReleaseOutcome, ShapeCode};
use serde::{Deserialize, Serialize};

/// Bumped when a field is removed or changes meaning, never for an addition.
///
/// **Not `ft_proto::PROTOCOL_VERSION`.** See the module note.
/// **An addition that is required, which this number deliberately does not
/// record.** `orgId` arrived on `CreateMachine` in the slice that moved
/// billing onto an organisation, and a sender that omits it is refused —
/// which is a break an old peer cannot survive. It is left at 1 because the
/// rule above says additions do not bump, and because there was no sender to
/// break: the rented-machine routes mount only where a control plane has a
/// supplier, and no deployment had one when this landed. If that rule should
/// have given way here, this is the line to change.
pub const MACHINES_WIRE_VERSION: u32 = 1;

/// `POST /v1/machines` — ask for a machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateMachine {
    /// **Which organisation is paying.**
    ///
    /// The one the request was *acting in*, and there is no way for it to be
    /// anything else: `MachineSupplier::acquire` takes a
    /// [`crate::org::Org`], which has no public constructor and exists only
    /// where a membership was checked. A handler holding a string out of a
    /// request body cannot produce one, and `api::machines::RentMachine`
    /// carries a shape and nothing else.
    ///
    /// **Believed on the far side**, which is the decision rather than the
    /// oversight: one shared control plane holds one credential, so the
    /// credential says which control plane and cannot say which
    /// organisation. `cloud.rs`'s module note states the property and what it
    /// costs; `backend`'s `machines/mod.rs` states it from the other end.
    ///
    /// **Opaque here and not a uuid.** It is this control plane's own id —
    /// `o_01jf…`, a prefixed lowercase ULID from `ft-core/src/ids.rs` — and a
    /// `String` because the type that proves it is [`crate::org::Org`] and
    /// the type that crosses a wire should not be the one that proves
    /// anything.
    pub org_id: String,
    /// Which installation is asking.
    ///
    /// In the body and **checked** there rather than believed: the far side
    /// compares it against the credential and answers 404 when the two
    /// disagree. It says which *installation* is asking, which with one
    /// shared control plane is one answer for the whole deployment — so it
    /// is not, and can no longer be, what says who is billed. That is
    /// [`CreateMachine::org_id`], one field up.
    ///
    /// **Opaque here.** It is whatever this installation was given when
    /// Firetower Cloud provisioned it — a UUID, as it happens — and nothing
    /// on this side mints or parses one. A `String` rather than a `Uuid` for
    /// that reason, and because validating somebody else's identifier is a
    /// job for the end that issued it.
    pub tenant_id: String,
    pub shape: ShapeCode,
    /// **The keys to put in `authorized_keys`, as whole lines.**
    ///
    /// Required, and a create with none is refused before a lease is opened.
    /// It was not in the agreed contract and had to be: without it the whole
    /// feature produced machines **nobody could log into**. Firetower Cloud
    /// passes these to the provider as key resources rather than through
    /// cloud-init alone, which is what makes non-interactive ssh work —
    /// a server created without them gets an expired root password and then
    /// refuses the key it accepts, which presents as *"ssh does not work"*
    /// with nothing pointing at the cause.
    ///
    /// **This side sends one today: the installation's own public key** —
    /// the same one the Add-a-machine sheet shows somebody to paste, and
    /// the one this control plane connects with. That is everything the
    /// feature needs to work.
    ///
    /// The array carries more because the customer's own key belongs here
    /// too, and **that is deferred rather than forgotten**: where a
    /// customer's public key is stored and when it is collected is a product
    /// decision — a field on the create sheet, or something in the vault
    /// reused across machines, are different products — and it has not been
    /// taken. Until it is, somebody who rents a machine reaches it through
    /// Firetower and not with their own ssh client.
    pub ssh_keys: Vec<String>,
}

/// `POST /v1/machines` — **202**, because nothing is running yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineAccepted {
    pub lease: LeaseRef,
    /// `provisioning` ordinarily, `awaiting_stock` when there is none of this
    /// size. **The second is not a failure** — nothing is charged and the
    /// machine is still coming.
    pub state: LeaseState,
    pub shape: ShapeCode,
    pub region: RegionCode,
}

/// `GET /v1/machines/{ref}` — where a lease has got to, and its address
/// once there is one.
///
/// **The poll's answer, and also what `installed` answers with**: the two
/// routes say the same thing about a lease at two moments, so they return
/// one body rather than two that would drift.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineStatus {
    pub lease: LeaseRef,
    pub state: LeaseState,
    pub shape: ShapeCode,
    pub region: RegionCode,
    /// `null` while the machine is being made. Present from `installing`
    /// onwards, which is the state this control plane's own work puts the
    /// lease into.
    pub address: Option<Address>,
}

/// `POST /v1/machines/{ref}/resize` — change the size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResizeMachine {
    /// **No proration field.** Whether the difference is settled now or on
    /// the next invoice follows from the size's own term, which is the
    /// catalogue's. A control plane that could choose would be one that could
    /// choose its own price.
    pub to: ShapeCode,
}

/// `POST /v1/machines/{ref}/resize` — what it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineResized {
    pub lease: LeaseRef,
    pub state: LeaseState,
    pub shape: ShapeCode,
}

/// `DELETE /v1/machines/{ref}` — give it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineReleased {
    pub lease: LeaseRef,
    pub state: LeaseState,
    /// Gone now, or at the end of a term already paid for. **This reaches the
    /// customer.**
    pub outcome: ReleaseOutcome,
}

/// One size, as the catalogue offers it.
///
/// `GET /v1/machines/shapes` answers with a list of these. The type is
/// [`ft_core::lease::Shape`] rather than one of this module's own, because
/// it is also exactly what this control plane's own clients read — a shape
/// crosses two wires unchanged and gaining a second declaration of it would
/// be gaining a place for the two to disagree.
///
/// **Its price is a [`Money`](ft_core::lease::Money), not a bare count of
/// cents.** The provider prices this account in USD and every figure in the
/// scoping documents was written with a euro sign, so a number without its
/// currency beside it is a mistake this contract has already made once.
pub type Shape = ft_core::lease::Shape;

/// `GET /v1/machines/shapes` — what is for sale, and what the plan allows.
///
/// **An object rather than a bare array**, which is the one shape of this
/// contract this side guessed wrong: entitlements are a fact about the
/// installation rather than about any shape, so they could not have hung off
/// a row in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineCatalogue {
    /// What is for sale, in the order to offer it.
    pub shapes: Vec<Shape>,
    pub entitlements: Entitlements,
}

/// What this installation's plan allows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entitlements {
    /// How many machines this installation may **attach**, or `null` for no
    /// stated limit. A rented machine does not consume it.
    ///
    /// **Read and deliberately not drawn.** The interface would show the
    /// remaining count on the *connect* verb, which is what would make
    /// "renting does not eat into this" visible without anything having to
    /// say so — and it is not drawn because **nothing enforces the number**:
    /// it is seeded on a plan, copied onto a tenant, drawn on a plan card
    /// and never checked. A badge that stopped somebody at zero would start
    /// enforcing a limit nobody decided to enforce; one that did not would
    /// be a lie. `desktop/src/ui/config/AddMachine.tsx` carries the whole
    /// argument and the one-line way back.
    ///
    /// It is parsed rather than ignored because the shared fixture compares
    /// whole documents: a field this side stopped reading is one that goes
    /// quietly absent, and this is the half of the contract that would not
    /// fail loudly on its own.
    #[serde(default)]
    pub max_attached_machines: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contract with Firetower Cloud.
    ///
    /// `fixtures/machines-v1.json` is committed identically here and in the
    /// `backend` repository. **Shape rather than values** — the fixture's
    /// figures are invented. What has to match is the set of keys, exactly,
    /// in both directions: a field this side stops reading is one that goes
    /// quietly absent, and a field the fixture has that these structs reject
    /// is a body this build cannot parse at all.
    ///
    /// The same walk as `the_payload_matches_the_shared_fixture` in
    /// `telemetry.rs`, because two checks of two shared documents should fail
    /// the same way.
    #[test]
    fn the_bodies_match_the_shared_fixture() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../../fixtures/machines-v1.json"))
                .expect("the shared fixture is JSON");

        assert_eq!(
            fixture["schema_version"].as_u64(),
            Some(MACHINES_WIRE_VERSION as u64),
            "the fixture and this module disagree about which version of the \
             wire they describe"
        );

        let mut ours = serde_json::Map::new();
        ours.insert(
            "schema_version".into(),
            serde_json::json!(MACHINES_WIRE_VERSION),
        );
        macro_rules! round_trip {
            ($key:literal, $ty:ty) => {
                let parsed: $ty = serde_json::from_value(fixture[$key].clone())
                    .unwrap_or_else(|e| panic!("{} does not fit {}: {e}", $key, stringify!($ty)));
                ours.insert(
                    $key.into(),
                    serde_json::to_value(&parsed).expect("it serialises"),
                );
            };
        }
        round_trip!("create_machine", CreateMachine);
        round_trip!("machine_accepted", MachineAccepted);
        round_trip!("machine_status", MachineStatus);
        round_trip!("machine_installed", MachineStatus);
        round_trip!("resize_machine", ResizeMachine);
        round_trip!("machine_resized", MachineResized);
        round_trip!("machine_released", MachineReleased);
        round_trip!("released_at_end_of_term", MachineReleased);
        round_trip!("shape", Shape);
        round_trip!("machine_catalogue", MachineCatalogue);

        assert_eq!(
            keys(&serde_json::Value::Object(ours)),
            keys(&fixture),
            "the bodies this module reads are not the shape the shared \
             fixture describes. The fixture is committed identically in \
             `backend`; move it here first, copy it there, and change both \
             struct sets in the same pair of pull requests."
        );
    }

    /// Every key path in a document, so two documents can be compared by
    /// shape and not by value.
    fn keys(v: &serde_json::Value) -> Vec<String> {
        fn walk(v: &serde_json::Value, at: &str, out: &mut Vec<String>) {
            match v {
                serde_json::Value::Object(map) => {
                    for (k, child) in map {
                        let here = if at.is_empty() {
                            k.clone()
                        } else {
                            format!("{at}.{k}")
                        };
                        out.push(here.clone());
                        walk(child, &here, out);
                    }
                }
                serde_json::Value::Array(items) => {
                    if let Some(first) = items.first() {
                        walk(first, &format!("{at}[]"), out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        walk(v, "", &mut out);
        out.sort();
        out
    }

    /// **`ft-proto` is not this.**
    ///
    /// A bump of `PROTOCOL_VERSION` stops every worker in every existing
    /// fleet until it is reinstalled, and nothing about renting a machine is
    /// a reason to do that. This is a different wire, between two things
    /// their operators upgrade separately.
    #[test]
    fn this_wire_is_not_the_worker_protocol() {
        assert_eq!(
            ft_proto::PROTOCOL_VERSION,
            24,
            "the worker protocol is not this module's to move"
        );
        assert_eq!(MACHINES_WIRE_VERSION, 1);
    }
}
