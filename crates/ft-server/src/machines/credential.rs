//! The credential this control plane presents when it rents a machine, and
//! where it lives now that it is not a field.
//!
//! It was `FIRETOWER_CLOUD_TOKEN`: a plaintext `String` on
//! [`CloudSupplier`](super::CloudSupplier), read once at start-up and held
//! for the life of the process, with no prefix, no table and nothing that
//! could say whether it was set. Its own doc comment said *"the credential a
//! control plane presents is not settled yet"*. It is settled now, and this
//! module is the settlement.
//!
//! ## Why the vault, and why not the digest pattern next door
//!
//! `crate::provisioning` holds a credential as a SHA-256 and compares a
//! SHA-256 of whatever arrives. That is right for a door — it **verifies**
//! something inbound and never needs the value back — and it cannot be
//! reused here, because this credential is **presented**: a digest of it
//! opens nothing.
//!
//! So the vault, which is the one place in this control plane that holds a
//! value it can give back: encrypted at rest, keyed to an organisation,
//! versioned so a copy taken before a rotation cannot be put back, and with
//! every read recorded in `vault::log`. [`crate::vault::MAIL`] and
//! [`crate::vault::CONNECTOR_CLIENT`] are the precedents — both are
//! credentials that belong to the installation rather than to anybody in it,
//! and both are written by a deployment and read only by the one thing that
//! uses them.
//!
//! ## The environment delivers it; it does not keep it
//!
//! [`DELIVERED_BY`] is how a deployment hands this control plane a
//! credential it has never had. [`adopt`] writes it into the vault at
//! start-up and the value is dropped on the next line — nothing holds it in
//! a field, and every later use is a fresh read with a reason attached. Set
//! it to a new value and the next start-up rotates; unset it and the vault
//! keeps what it was given, which is what makes a credential survive a
//! deployment that stops passing it.
//!
//! It is deliberately **not** `FIRETOWER_TO_CLOUD_TOKEN` and not
//! `FIRETOWER_PROVISIONING_TOKEN`. Those are the money direction and the
//! inbound door, and `billing::cloud` and `crate::provisioning` each carry
//! the argument for why one shared value across directions is the wrong
//! trade. This is a third credential for a third thing.
//!
//! ## The prefix
//!
//! [`PREFIX`] is what Firetower Cloud mints its installation credentials
//! with, and requiring it here is what gives a leaked one somewhere to be
//! recognised: a person reading a log, a paste or a screenshot sees what it
//! is, and so does a secret scanner. It is also the cheapest possible check
//! on a deployment that has pasted the wrong one of its three secrets into
//! this variable — which is a mistake that would otherwise present as every
//! rent request being refused with no clue why.
//!
//! **Nothing here ever logs a whole credential.** The prefix is the only
//! part of one that appears in this file.

use anyhow::{Context, Result};
use zeroize::Zeroizing;

use crate::org::Org;
use crate::vault::{Key, OrgVault};

/// The variable a deployment delivers a new credential in.
///
/// Read at start-up, written into the vault, and dropped. **It is not where
/// the credential lives** — see the module note, and [`adopt`], which is the
/// whole of what reads it.
pub const DELIVERED_BY: &str = "FIRETOWER_CLOUD_MACHINES_TOKEN";

/// What a credential for Firetower Cloud begins with.
///
/// **A cross-repository coupling, and the only one in this module**, which is
/// why it is a constant with this paragraph beside it rather than a literal
/// in an `if`. `backend`'s `installation::PREFIX` is the other end of it and
/// mints every credential with these four characters in front.
///
/// Worth having for the reason that repository gives for minting it: a
/// credential in a log, a ticket or a screenshot should be recognisable as
/// one at a glance, by a person and by a secret scanner. Requiring it on the
/// way *in* is the cheap half — a deployment that pasted one of its other
/// two secrets here is told so at start-up instead of discovering it one
/// refused rent request at a time.
pub const PREFIX: &str = "ftc_";

/// What the vault row is called, under [`crate::vault::MACHINES`].
///
/// Named for who it is presented to rather than for what it does, so that a
/// second credential for a second service is a second name here and not an
/// argument about which of two is "the" machines one.
const NAME: &str = "firetower-cloud";

/// Where the credential is filed: **the installation's organisation, never
/// the caller's.**
///
/// This is `mail::where_the_secret_is_filed`'s argument and it is not a
/// detail, so it is restated rather than linked to.
///
/// One control plane rents for every organisation on it. The credential it
/// presents is the deployment's, it is the same credential whoever is asking,
/// and there is exactly one of it. Key it to the organisation a request
/// happens to be acting in and an administrator in A stores a credential that
/// B cannot read: `secrets` carries `org_id` and is under the `org_isolation`
/// policy, so B's read does not fail — it returns nothing, and renting works
/// for whoever configured it last and silently stops for everybody else.
///
/// That mistake is also the *consistent* one, which is why it would ship:
/// reach for an [`OrgVault`] built from the request's organisation and the
/// pool and the key agree, the policy is satisfied, every write succeeds, and
/// the breakage is the silent one above. So the organisation arrives here
/// from `org::of_installation` — one answer for the life of the database,
/// the same for every caller — and nothing in this module takes one from a
/// request.
///
/// It is the installation's organisation standing in for *the deployment*,
/// which `mail.rs` says out loud and this says too: the vault has no slot for
/// a secret belonging to no organisation, because `secrets.org_id` is
/// `not null` and the organisation is sealed into the ciphertext. If the
/// vault ever grows a deployment-wide slot, this is one of the two call sites
/// that should move to it.
fn key<'a>(org: &'a Org) -> Key<'a> {
    Key::shared(org, crate::vault::MACHINES, NAME)
}

/// Whether a value is shaped like a credential for Firetower Cloud.
///
/// Shape only. There is nothing this side can check about whether it is
/// *the* credential — the only thing that knows is Firetower Cloud, and
/// asking it would make start-up depend on a service that is allowed to be
/// down.
pub fn looks_like_one(value: &str) -> bool {
    // The prefix and at least something after it. A bare `ftc_` is somebody
    // who truncated a paste, and it is worth refusing for the same reason a
    // missing one is.
    value
        .strip_prefix(PREFIX)
        .is_some_and(|rest| !rest.trim().is_empty())
}

/// Whether this control plane has a credential at all.
///
/// Decrypts nothing and logs nothing — [`crate::vault::Vault::holds`] is the
/// read for exactly this question, which is why start-up asks it rather than
/// opening the value to find out.
pub async fn held(vault: &OrgVault) -> Result<bool> {
    vault
        .vault()
        .holds(key(vault.org()))
        .await
        .context("asking whether this Firetower has a credential for Firetower Cloud")
}

/// The credential, for one call that is about to be made.
///
/// `reason` is what the access log records, so it should say which of the six
/// calls is being made rather than that one is.
pub async fn present(vault: &OrgVault, reason: &str) -> Result<Zeroizing<String>> {
    vault
        .vault()
        .get(key(vault.org()), reason)
        .await
        .context("reading the credential for Firetower Cloud")?
        // Unreachable on the ordinary path — start-up does not build a cloud
        // supplier without one — and an error rather than an `expect` because
        // the thing to do about a credential that was forgotten mid-run is
        // refuse the request, not stop the process.
        .ok_or_else(|| anyhow::anyhow!("this Firetower has no credential for Firetower Cloud"))
}

/// Why the environment delivered no credential to take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotDelivered {
    /// [`DELIVERED_BY`] is unset or empty, which is every self-hosted
    /// installation and is not a problem. Whatever the vault holds stands.
    Nothing,
    /// It is set and is not shaped like a credential. See [`PREFIX`].
    NotACredential,
}

/// What [`DELIVERED_BY`] holds, if it holds a credential.
///
/// **Pure, and separate from [`adopt`] for that reason.** The decision this
/// makes is the one worth testing and it needs no database to make — which
/// is the same split `machines::switch::chosen` draws against `from_env`,
/// and for the same reason.
pub fn delivered(value: Option<&str>) -> Result<&str, NotDelivered> {
    let value = value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or(NotDelivered::Nothing)?;
    if !looks_like_one(value) {
        return Err(NotDelivered::NotACredential);
    }
    Ok(value)
}

/// Write a delivered credential into the vault.
///
/// **The environment wins when it is set.** A deployment that changes
/// [`DELIVERED_BY`] has rotated the credential and the next start-up has to
/// be the moment that takes effect; a vault row that outranked it would make
/// a rotation in terraform a change that silently did nothing.
///
/// A value identical to the one already stored is **not** rewritten. Writing
/// it would bump the version and put a line in the access log on every
/// restart, which is noise in the one log that exists to be read when
/// something has gone wrong.
pub async fn adopt(vault: &OrgVault, delivered: &str) -> Result<()> {
    debug_assert!(
        looks_like_one(delivered),
        "adopt takes what `delivered` returned"
    );

    // Compared rather than written over. `get` logs a `Read`, which is the
    // honest record of what this does — start-up opened the credential — and
    // is one line per restart against one line plus a version bump.
    let stored = vault
        .vault()
        .get(key(vault.org()), WHY_START_UP_OPENS_IT)
        .await
        .context("reading the credential this Firetower already held")?;
    if stored.as_deref().map(|s| s.as_str()) == Some(delivered) {
        return Ok(());
    }

    vault
        .vault()
        .put(key(vault.org()), delivered, WHY_START_UP_WRITES_IT)
        .await
        .context("storing the credential this deployment was given")
}

/// What the access log records when start-up compares the stored credential
/// against the delivered one.
const WHY_START_UP_OPENS_IT: &str = "checking the credential this deployment was given";

/// And when it replaces it.
const WHY_START_UP_WRITES_IT: &str = "storing the credential this deployment was given";

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape check, which is the whole of what this side can check.
    #[test]
    fn a_credential_is_recognisable_and_nothing_else_is() {
        assert!(looks_like_one("ftc_1f0c8a3e_Yk9sT2p"));
        // The mistake this exists to catch: this estate's other two
        // credentials are opaque random strings with no prefix at all, and
        // one of them pasted here would otherwise present as every rent
        // request being refused with nothing pointing at the cause.
        assert!(
            !looks_like_one("k7qf2x9mra4td8bz0cjn5pvw1hsy6ge3"),
            "a deployment that pasted one of its other secrets here must be told"
        );
        assert!(!looks_like_one(""));
        assert!(!looks_like_one("ftc_"), "a truncated paste is not one");
        assert!(!looks_like_one("ftc_  "));
        // And the prefix has to be at the front. A credential mentioned in
        // the middle of something else is something else.
        assert!(!looks_like_one("Bearer ftc_1f0c8a3e_Yk9sT2p"));
    }

    /// **Nothing delivered is not the same as rubbish delivered**, and they
    /// are separate variants because they lead to different places: one is
    /// every self-hoster and says nothing at all, the other is a deployment
    /// that meant to configure renting and has not.
    ///
    /// No vault is reached on any of these, which is what lets them run with
    /// no database — the decision is made on the value before anything is
    /// opened.
    #[test]
    fn what_the_environment_delivered_is_decided_before_anything_is_opened() {
        assert_eq!(delivered(None), Err(NotDelivered::Nothing));
        assert_eq!(delivered(Some("")), Err(NotDelivered::Nothing));
        assert_eq!(delivered(Some("   ")), Err(NotDelivered::Nothing));
        assert_eq!(
            delivered(Some("not-a-credential")),
            Err(NotDelivered::NotACredential)
        );
        // Trimmed, because this is read off a shell line or a secret manager
        // that may have kept a newline.
        assert_eq!(delivered(Some("  ftc_abc_def\n")), Ok("ftc_abc_def"));
    }
}
