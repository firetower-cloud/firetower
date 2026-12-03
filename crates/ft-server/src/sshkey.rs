//! The key Firetower dials out with.
//!
//! Until this existed, a host named a key by path — and that was right while
//! the control plane ran on the operator's machine. In a container it is not:
//! the path is read inside the container, `~/.ssh/id_ed25519` resolves to a
//! file that only exists on their machine, and no path they can type would
//! work. The two filesystems are not the same one.
//!
//! So Firetower makes a key for itself. That is a narrower thing than holding
//! the operator's key, and worth the distinction: this one is scoped to one
//! organisation, opens nothing else they own, and is revoked by deleting one
//! line on one machine.
//!
//! One pair per organisation, not per host — and not per installation, which
//! is what it used to be. Revoking then cuts every host that organisation
//! reaches at once, which is the behaviour somebody reaching for revocation
//! wants; a key per host would be finer and would multiply the work of adding
//! a machine by the size of the fleet. Per installation is the shape that
//! could not survive a second tenant: two organisations on one Firetower
//! would have dialled each other's machines with the same key, so one
//! tenant's workers would have accepted the other's control plane.
//!
//! **An upgrade does not change anybody's key.** The pair an installation
//! already holds becomes its bootstrap organisation's, by being attributed to
//! that organisation where it lies — see [`SCOPE`]. Generating a new one
//! would have disconnected every worker on every existing installation at
//! once, with no remedy short of re-running the install command on every
//! machine.
//!
//! No passphrase. There is nobody at the keyboard when the control plane
//! reconnects to twelve hosts after a restart, and a passphrase stored beside
//! the key it protects is decoration.

use anyhow::{Context, Result};
use ssh_key::{Algorithm, LineEnding, PrivateKey};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

use crate::org::Org;
use crate::vault::{Key, Vault};

/// Where the pair lives in the vault. One row per organisation.
///
/// **Why every function here takes an `Org`.** Nothing in this module runs on
/// a request: a key is made at start-up, read when a host is dialled, and
/// rotated from a screen that has a principal but hands the work down here.
/// So there is no principal to read the organisation off, and the vault now
/// needs one — which means it is a parameter, threaded from whoever did have
/// the context. Resolving the installation inside these functions would have
/// been shorter and would have made every one of them silently wrong the day
/// a request can act in an organisation other than the installation's own.
///
/// **Why the organisation is not part of `NAME`.** It is already half the
/// key: a vault row is `(org_id, scope, name, owner)`, so `Key::shared(org,
/// SCOPE, NAME)` is a different row for every organisation and two of them
/// cannot reach each other's. Spelling the organisation into the name as
/// well would be a second copy of one fact, and the two copies could
/// disagree.
///
/// It would also have been unshippable, which is the stronger reason. `name`
/// is sealed into the associated data of both layers of the ciphertext, so
/// renaming an existing row does not move it — it makes it undecryptable,
/// and there is no way to recompute an AEAD tag without the plaintext.
/// `vault::tests::a_row_moved_to_another_name_does_not_open` is that
/// property, proved. So the upgrade path is the one B3's
/// `20261202140000_vault_per_org.sql` already ran: fill in `org_id` on every
/// existing row, leave `name` alone, leave the ciphertext alone, and record
/// in `sealed_with` that the row was sealed before organisations existed.
/// A rename, never a recreate — and
/// [`tests::an_upgraded_installation_keeps_the_key_it_had`] is the evidence
/// that it holds for this key in particular, byte for byte.
const SCOPE: &str = "firetower";
const NAME: &str = "ssh-identity";

/// What a person may see.
///
/// The private half is not here and is not returned by anything: it goes from
/// the vault to a file ssh reads, and back out of existence. Every field below
/// is safe on a screen, in a screenshot, and in a provider's web form.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicIdentity {
    /// `ssh-ed25519 AAAAC3… firetower`, exactly as `authorized_keys` wants it.
    pub public_key: String,
    /// `SHA256:…`, to match against `ssh-keygen -lf` on the other machine when
    /// the two disagree about what was installed.
    pub fingerprint: String,
    pub algorithm: String,
    /// The one line to paste on a machine: installs the worker and authorises
    /// this key, so the machine can be added the moment it finishes.
    pub install_command: String,
}

/// The comment on the key, so it is identifiable in a file of them.
const COMMENT: &str = "firetower";

fn describe(key: &PrivateKey) -> Result<PublicIdentity> {
    let public_key = key
        .public_key()
        .to_openssh()
        .context("encoding the public key")?;
    Ok(PublicIdentity {
        install_command: crate::install::one_liner(Some(&public_key)),
        public_key,
        fingerprint: key.fingerprint(Default::default()).to_string(),
        algorithm: key.algorithm().to_string(),
    })
}

/// Read this organisation's pair, making it the first time.
///
/// Generated at start-up rather than when a host is first added, so that
/// `firetower install` can print the public half with the credentials — the
/// very next thing anyone does is add a machine, and the key has to exist
/// before it can be put on one. Start-up can only do that for the
/// installation's own organisation, so this is also first use for any other:
/// the answer to "show me the key to put on a machine" makes one if that
/// organisation has none.
///
/// It is read-then-make and not make-then-read, which is the whole of why an
/// upgrade costs nobody their fleet: an installation that already holds a
/// pair takes this first branch, and nothing below ever runs.
pub async fn ensure(vault: &Vault, org: &Org) -> Result<PublicIdentity> {
    if let Some(existing) = load(vault, org, "reading Firetower's own ssh key").await? {
        return describe(&existing);
    }

    // ed25519: small enough to paste into a provider's web form without
    // wrapping, and the default every modern sshd accepts.
    let mut key = PrivateKey::random(&mut ssh_key::rand_core::OsRng, Algorithm::Ed25519)
        .context("generating an ssh key")?;
    key.set_comment(COMMENT);

    let openssh = key
        .to_openssh(LineEnding::LF)
        .context("encoding the private key")?;

    vault
        .put(
            Key::shared(org, SCOPE, NAME),
            &openssh,
            "creating Firetower's own ssh key",
        )
        .await?;

    let described = describe(&key)?;
    tracing::info!(fingerprint = %described.fingerprint, "made an ssh key");

    Ok(described)
}

/// The public half, or `None` when no pair has been made yet.
pub async fn public(vault: &Vault, org: &Org) -> Result<Option<PublicIdentity>> {
    match load(vault, org, "showing Firetower's own ssh key").await? {
        Some(key) => Ok(Some(describe(&key)?)),
        None => Ok(None),
    }
}

/// The private half, in OpenSSH's format, for writing where ssh will read it.
///
/// `Zeroizing` all the way through: this is the one string in the process worth
/// being careful about, and it exists only long enough to reach a file.
pub async fn private(vault: &Vault, org: &Org, reason: &str) -> Result<Option<Zeroizing<String>>> {
    vault.get(Key::shared(org, SCOPE, NAME), reason).await
}

/// Write a held key where ssh can read it, and return that path.
///
/// ssh takes a key from a file and offers no way to hand it one otherwise, so
/// there has to be a file. It should not be on the volume: the volume is what
/// gets backed up, and a plaintext key sitting in a backup undoes the point of
/// sealing it in the first place.
///
/// `/dev/shm` is tmpfs — memory, never written to a disk, and empty again after
/// a restart. Where there is no `/dev/shm` (a non-Linux host running the binary
/// directly) it falls back to the state directory, and says so, because that is
/// a different promise and worth one line in the log.
///
/// Written on every connect rather than cached: a rotation has to take effect
/// without a restart, and a few hundred bytes to tmpfs is not worth the
/// staleness. The write is atomic — a temporary file and a rename — so two
/// hosts connecting at once cannot read a half-written key.
///
/// **One file per organisation**, which is the half of this ticket that lives
/// outside the vault. ssh is handed a *path*, not a key, so a single file name
/// here would undo the separation the vault row makes: two organisations
/// dialling at the same moment would write the same path and whichever landed
/// last would be the key offered to both, including on the temporary file the
/// rename comes from.
pub async fn materialise(vault: &Vault, org: &Org, home: &Path, reason: &str) -> Result<PathBuf> {
    let key = private(vault, org, reason)
        .await?
        .context("Firetower has no ssh key of its own yet")?;

    let (dir, in_memory) = match Path::new("/dev/shm") {
        shm if shm.is_dir() => (shm.join("firetower"), true),
        _ => (home.join("ssh"), false),
    };

    if !in_memory {
        tracing::debug!(
            path = %dir.display(),
            "no /dev/shm, so the ssh key is written under the state directory instead"
        );
    }

    write_for_ssh(&dir, org, &key)
}

/// What the file holding an organisation's key is called.
///
/// The id is in the name rather than hashed into it, so that a key file found
/// on a machine can be attributed to an organisation without reversing
/// anything.
///
/// Ids are minted as `o_<ulid>`, so the check below never fires in production.
/// It refuses rather than mangling because both of the obvious manglings are
/// worse than an error: replacing the awkward characters could map two
/// organisations onto one file, which is the thing being prevented, and a `/`
/// left in would put a private key somewhere other than the directory this
/// module just tightened the permissions on.
fn key_file(org: &Org) -> Result<String> {
    let id = org.as_str();
    anyhow::ensure!(
        !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
        // Quoted, because the characters this refuses are mostly ones that
        // are invisible unquoted — a space, a newline, a stray tab.
        "Firetower cannot write an ssh key for organisation {id:?}: that id is \
         not usable as a file name"
    );
    Ok(format!("id_ed25519-{id}"))
}

/// The name every organisation's key shared before this ticket.
///
/// Left behind by an upgrade: nothing reads it again, and it is a private key
/// in plaintext. On the `/dev/shm` path it is gone at the next restart anyway,
/// but under the state directory — a non-Linux host running the binary
/// directly — it would sit there for as long as the installation lives.
const BEFORE_ORGANISATIONS: &str = "id_ed25519";

/// Put the key at the name ssh will read it from, atomically.
///
/// Separate from [`materialise`] so that the naming can be tested against a
/// directory of the test's own. Which directory a real one picks is a property
/// of the host rather than of the organisation, and `/dev/shm` on the machine
/// running the suite is the live control plane's.
fn write_for_ssh(dir: &Path, org: &Org, key: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
    restrict(dir, 0o700)?;

    let name = key_file(org)?;
    let path = dir.join(&name);
    let temporary = dir.join(format!("{name}.writing"));

    std::fs::write(&temporary, key.as_bytes())
        .with_context(|| format!("writing {}", temporary.display()))?;
    // Tightened before the rename, so the key is never readable at the name ssh
    // will read it from.
    restrict(&temporary, 0o600)?;
    std::fs::rename(&temporary, &path)
        .with_context(|| format!("renaming into {}", path.display()))?;

    // Best effort, and deliberately not an error: the installation-wide file
    // this one replaces is an orphan the moment the first per-organisation key
    // is written, and leaving a private key on disk that nothing will ever
    // read again is a worse outcome than failing to tidy it.
    //
    // Guarded on the name rather than assumed from it. `key_file` cannot
    // return the old name — the id it appends is never empty — but a tidy-up
    // that could delete the key it had just written would be a bad thing to
    // leave one edit away from true.
    if name != BEFORE_ORGANISATIONS {
        let _ = std::fs::remove_file(dir.join(BEFORE_ORGANISATIONS));
    }

    Ok(path)
}

/// ssh refuses a key other accounts can read, and it is right to.
fn restrict(path: &Path, mode: u32) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .with_context(|| format!("setting {mode:o} on {}", path.display()))?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);

    Ok(())
}

async fn load(vault: &Vault, org: &Org, reason: &str) -> Result<Option<PrivateKey>> {
    let Some(stored) = vault.get(Key::shared(org, SCOPE, NAME), reason).await? else {
        return Ok(None);
    };

    let key = PrivateKey::from_openssh(stored.as_str())
        .context("Firetower's stored ssh key could not be read")?;

    Ok(Some(key))
}

/// Replace one organisation's, and say which hosts now have to be told.
///
/// Rotating does not touch any host: every machine still holds the old public
/// key and none holds the new one, so the fleet is unreachable until each is
/// updated. The caller names them, which is why this returns nothing but the
/// new identity — the list is the caller's to build from its own view of the
/// fleet.
///
/// Which fleet is this organisation's. Rotating in one organisation leaves
/// every other one's machines reachable, because it writes that
/// organisation's vault row and no other.
pub async fn rotate(vault: &Vault, org: &Org) -> Result<PublicIdentity> {
    let mut key = PrivateKey::random(&mut ssh_key::rand_core::OsRng, Algorithm::Ed25519)
        .context("generating an ssh key")?;
    key.set_comment(COMMENT);

    let openssh = key
        .to_openssh(LineEnding::LF)
        .context("encoding the private key")?;

    vault
        .put(
            Key::shared(org, SCOPE, NAME),
            &openssh,
            "rotating Firetower's own ssh key",
        )
        .await?;

    let described = describe(&key)?;
    tracing::warn!(
        fingerprint = %described.fingerprint,
        "rotated the ssh key — every host must be given the new one"
    );

    Ok(described)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::vault::crypto::{Identity, RootKey, SealedWith};

    /// The generated pair has to satisfy ssh itself, not merely round-trip
    /// through this crate. Encoding OpenSSH's private key format is the kind of
    /// thing to get subtly wrong once and find out on somebody else's server.
    #[test]
    fn the_pair_is_one_ssh_would_accept() {
        let mut key =
            PrivateKey::random(&mut ssh_key::rand_core::OsRng, Algorithm::Ed25519).unwrap();
        key.set_comment(COMMENT);

        let private = key.to_openssh(LineEnding::LF).unwrap();
        assert!(private.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----"));
        assert!(private.ends_with("-----END OPENSSH PRIVATE KEY-----\n"));

        // Read back the way ssh would.
        let reread = PrivateKey::from_openssh(private.as_str()).unwrap();
        assert_eq!(reread.public_key(), key.public_key());
        assert_eq!(reread.comment(), COMMENT);

        let described = describe(&key).unwrap();

        // One line, and the shape authorized_keys wants.
        assert!(described
            .public_key
            .starts_with("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5"));
        assert!(described.public_key.ends_with(" firetower"));
        assert!(!described.public_key.contains('\n'));

        assert!(described.fingerprint.starts_with("SHA256:"));
        assert_eq!(described.algorithm, "ssh-ed25519");
    }

    /// The real arbiter. `ssh-key` and `ssh` are different implementations, and
    /// the one that has to accept this key is the one on the far machine.
    #[test]
    fn ssh_keygen_reads_what_we_wrote() {
        use std::os::unix::fs::PermissionsExt;

        let Ok(found) = std::process::Command::new("ssh-keygen").arg("-?").output() else {
            eprintln!("no ssh-keygen here; skipping");
            return;
        };
        let _ = found;

        let mut key =
            PrivateKey::random(&mut ssh_key::rand_core::OsRng, Algorithm::Ed25519).unwrap();
        key.set_comment(COMMENT);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("id_ed25519");
        std::fs::write(&path, key.to_openssh(LineEnding::LF).unwrap().as_bytes()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

        // `-y` derives the public half from the private one. It fails outright
        // on a private key it cannot parse, which is the thing being checked.
        let derived = std::process::Command::new("ssh-keygen")
            .arg("-y")
            .arg("-f")
            .arg(&path)
            .output()
            .unwrap();

        assert!(
            derived.status.success(),
            "ssh-keygen refused the private key: {}",
            String::from_utf8_lossy(&derived.stderr)
        );

        // ssh-keygen -y drops the comment, so compare the two fields that carry
        // the key itself.
        let ours = describe(&key).unwrap().public_key;
        let theirs = String::from_utf8(derived.stdout).unwrap();

        let field = |line: &str| {
            line.split_whitespace()
                .take(2)
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(field(&ours), field(theirs.trim()));
    }

    /// Nobody shares a key: not two installations, and not two organisations
    /// on one installation.
    ///
    /// **The second half is the one that matters, and the first half could
    /// never have caught it.** Two installations have two databases and two
    /// root keys, so asserting that `PrivateKey::random` returns two different
    /// keys is a property of the random number generator. Two organisations on
    /// one installation share a database, a root key and a vault — and until
    /// this ticket they shared the row, so both would have read the one pair
    /// at `firetower/ssh-identity` and each tenant's key would have opened the
    /// other tenant's machines.
    #[tokio::test]
    async fn two_installations_do_not_share_a_key() {
        let one = PrivateKey::random(&mut ssh_key::rand_core::OsRng, Algorithm::Ed25519).unwrap();
        let two = PrivateKey::random(&mut ssh_key::rand_core::OsRng, Algorithm::Ed25519).unwrap();
        assert_ne!(one.public_key(), two.public_key());

        // One installation. One database, one vault, one root key.
        let db = Db::open_for_test().await.unwrap();
        // Unguarded for `vault::tests::vault`'s reason: an `Org` handed in as
        // an argument, on an installation that has none of its own.
        let vault = Vault::new(db.pool().unguarded(), RootKey::generate());
        // `Org::resolved` is crate-visible so that a test can stand in for the
        // resolution paths — see `crate::org`. Two of them here is the same
        // shape production will use when an organisation arrives from a URL.
        let acme = crate::org::Org::resolved("o_acme");
        let globex = crate::org::Org::resolved("o_globex");

        // Neither has one yet, which is the state a second organisation is in
        // the moment it is created: start-up only ever made the
        // installation's own.
        assert!(public(&vault, &acme).await.unwrap().is_none());
        assert!(public(&vault, &globex).await.unwrap().is_none());

        // First use makes one, for each of them.
        let acme_key = ensure(&vault, &acme).await.unwrap();
        let globex_key = ensure(&vault, &globex).await.unwrap();

        assert_ne!(
            acme_key.public_key, globex_key.public_key,
            "two organisations on one installation must not dial out as each other"
        );
        assert_ne!(acme_key.fingerprint, globex_key.fingerprint);

        // The line a person is told to run on a machine authorises its own
        // organisation's key and nothing else. This is the half that leaves
        // the product: a leak here puts one tenant's key into the other
        // tenant's `authorized_keys` by hand, and no later filter undoes that.
        assert!(acme_key
            .install_command
            .contains(acme_key.public_key.trim()));
        assert!(!acme_key
            .install_command
            .contains(globex_key.public_key.trim()));
        assert!(globex_key
            .install_command
            .contains(globex_key.public_key.trim()));
        assert!(!globex_key
            .install_command
            .contains(acme_key.public_key.trim()));

        // And each reads back its own, not whichever was written last.
        assert_eq!(
            public(&vault, &acme).await.unwrap().unwrap().public_key,
            acme_key.public_key
        );
        assert_eq!(
            public(&vault, &globex).await.unwrap().unwrap().public_key,
            globex_key.public_key
        );

        // `ensure` on an organisation that has one hands it back rather than
        // making a second.
        assert_eq!(
            ensure(&vault, &acme).await.unwrap().public_key,
            acme_key.public_key,
            "a key already made must not be replaced by asking for it"
        );

        // Rotating is one organisation's decision. The other's fleet stays
        // reachable, which it would not if there were one row behind both.
        let rotated = rotate(&vault, &acme).await.unwrap();
        assert_ne!(rotated.public_key, acme_key.public_key);
        assert_eq!(
            public(&vault, &acme).await.unwrap().unwrap().public_key,
            rotated.public_key
        );
        assert_eq!(
            public(&vault, &globex).await.unwrap().unwrap().public_key,
            globex_key.public_key,
            "rotating in one organisation must not cut another organisation off its machines"
        );
    }

    /// An installation that already had a key keeps exactly that key.
    ///
    /// **The test this ticket turns on.** Every existing installation's
    /// workers hold one public key in `authorized_keys`, put there by hand on
    /// each machine. If an upgrade generates a new pair, every one of those
    /// machines refuses the control plane at the next connection and the only
    /// remedy is to walk the fleet re-running the install command. So the
    /// requirement is not "two organisations differ" — it is "this one does
    /// not move", and it is proved on the real migration over a real
    /// pre-organisation row rather than over fresh data:
    ///
    /// 1. the schema is wound back to what it was before `vault_per_org`;
    /// 2. an ssh pair is sealed the way the old code sealed it — the fixed
    ///    scope, no owner, associated data with no organisation in it — and
    ///    inserted with no `org_id` and no `sealed_with`, because those
    ///    columns do not exist yet;
    /// 3. `20261202140000_vault_per_org.sql` is applied exactly as it ships;
    /// 4. the pair is read back through the organisation-scoped path and
    ///    compared byte for byte with what went in.
    ///
    /// Step 5 is the one that catches a regeneration specifically: start-up
    /// calls [`ensure`] on every boot, so the first boot after the upgrade
    /// calls it against a row that already exists, and the row must come back
    /// untouched — same bytes, same version.
    #[tokio::test]
    async fn an_upgraded_installation_keeps_the_key_it_had() {
        let (db, _admin) = Db::open_for_test_owned().await.unwrap();
        let root = RootKey::generate();
        let vault = Vault::new(db.pool().clone(), root.clone());

        // 1. The schema as every existing installation holds it.
        sqlx::raw_sql(
            // The policies slice D put on these two tables depend on the
            // column being removed, so they come off first. That is what
            // winding the schema back actually means here: before
            // `vault_per_org` there was no `org_id` to write a policy about.
            // `20261206120000_row_level_security.sql` puts them back when it
            // is reapplied below.
            "ALTER TABLE secret_access DISABLE ROW LEVEL SECURITY; \
             ALTER TABLE secrets        DISABLE ROW LEVEL SECURITY; \
             DROP POLICY IF EXISTS org_isolation ON secret_access; \
             DROP POLICY IF EXISTS org_isolation ON secrets; \
             DROP INDEX IF EXISTS secret_access_by_secret; \
             CREATE INDEX secret_access_by_secret \
                       ON secret_access (scope, name, owner, id); \
             ALTER TABLE secret_access DROP COLUMN org_id; \
             ALTER TABLE secrets DROP CONSTRAINT secrets_pkey; \
             ALTER TABLE secrets ADD PRIMARY KEY (scope, name, owner); \
             ALTER TABLE secrets DROP COLUMN org_id; \
             ALTER TABLE secrets DROP COLUMN sealed_with;",
        )
        .execute(&db.pool().unguarded())
        .await
        .unwrap();

        // 2. The pair that installation has been dialling out with. This
        //    public key is the string sitting in `authorized_keys` on every
        //    machine it reaches.
        let mut had =
            PrivateKey::random(&mut ssh_key::rand_core::OsRng, Algorithm::Ed25519).unwrap();
        had.set_comment(COMMENT);
        let openssh = had.to_openssh(LineEnding::LF).unwrap();
        let before = describe(&had).unwrap();

        let sealed = root
            .seal(
                Identity {
                    scope: SCOPE,
                    name: NAME,
                    // The install's own, which is what it was before an
                    // organisation could own anything.
                    owner: "",
                    org: None,
                    version: 1,
                },
                openssh.as_bytes(),
            )
            .unwrap();
        sqlx::query(
            "INSERT INTO secrets (scope, name, owner, version, wrapped_key, ciphertext)
             VALUES ($1, $2, '', 1, $3, $4)",
        )
        .bind(SCOPE)
        .bind(NAME)
        .bind(&sealed.wrapped_key)
        .bind(&sealed.ciphertext)
        .execute(db.pool())
        .await
        .unwrap();

        // 3. The upgrade, as it ships. Not a paraphrase of it.
        sqlx::raw_sql(include_str!(
            "../../../migrations/server/20261202140000_vault_per_org.sql"
        ))
        // A migration runs as the owner, the way `Db::migrated` does: it
        // alters tables the constrained role does not own.
        .execute(&db.pool().unguarded())
        .await
        .unwrap();

        // A rename, never a recreate — and here is what that means in the
        // table. The row is the bootstrap organisation's now; its version did
        // not move, so nothing wrote it; its ciphertext is the same bytes, so
        // nothing re-encrypted it; and it still says it was sealed before
        // organisations existed, which is what keeps it openable at all.
        let org = crate::org::of_installation(db.pool()).await.unwrap();
        let (org_id, version, sealed_with, ciphertext): (String, i32, i16, Vec<u8>) =
            sqlx::query_as(
                "SELECT org_id, version, sealed_with, ciphertext FROM secrets
                  WHERE scope = $1 AND name = $2",
            )
            .bind(SCOPE)
            .bind(NAME)
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(
            org_id,
            org.as_str(),
            "the key an installation had becomes its bootstrap organisation's"
        );
        assert_eq!(version, 1, "and is not written on the way");
        assert_eq!(ciphertext, sealed.ciphertext, "nor re-encrypted");
        assert_eq!(
            SealedWith::from_column(sealed_with),
            SealedWith::WithoutOrg,
            "and still records the shape it was actually sealed with"
        );

        // 4. The same key, read back the organisation-scoped way. Byte for
        //    byte: one byte of difference is every worker disconnected.
        let after = public(&vault, &org)
            .await
            .unwrap()
            .expect("the key has to survive the upgrade");
        assert_eq!(
            after.public_key, before.public_key,
            "the public key every machine holds must not change across the upgrade"
        );
        assert_eq!(after.fingerprint, before.fingerprint);
        assert_eq!(after.install_command, before.install_command);
        assert_eq!(
            private(&vault, &org, "checking the private half survived")
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some(openssh.as_str()),
            "and the private half is the same file ssh was already reading"
        );

        // 5. Start-up, on the first boot after the upgrade. `ensure` has to
        //    find the key rather than make one — this is the assertion that
        //    goes red if anything here starts regenerating.
        let at_start_up = ensure(&vault, &org).await.unwrap();
        assert_eq!(
            at_start_up.public_key, before.public_key,
            "start-up after an upgrade must not replace the installation's key"
        );
        let version: i32 =
            sqlx::query_scalar("SELECT version FROM secrets WHERE scope = $1 AND name = $2")
                .bind(SCOPE)
                .bind(NAME)
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(version, 1, "and must not have written the row at all");
    }

    /// The file handed to ssh is the organisation's own.
    ///
    /// The vault row is only half of it: ssh is given a *path*, so one file
    /// name for the whole installation would put the separation back where it
    /// was. Two organisations connecting at the same moment would write the
    /// same file and the one that renamed last would be the key both offered.
    #[test]
    fn two_organisations_do_not_write_over_each_others_key_file() {
        let acme = crate::org::Org::resolved("o_acme");
        let globex = crate::org::Org::resolved("o_globex");

        let dir = tempfile::tempdir().unwrap();
        let acme_file = write_for_ssh(dir.path(), &acme, "acme's private key\n").unwrap();
        let globex_file = write_for_ssh(dir.path(), &globex, "globex's private key\n").unwrap();

        assert_ne!(acme_file, globex_file, "two organisations, two files");
        assert_eq!(
            std::fs::read_to_string(&acme_file).unwrap(),
            "acme's private key\n",
            "the second organisation's write must not reach the first's file"
        );
        assert_eq!(
            std::fs::read_to_string(&globex_file).unwrap(),
            "globex's private key\n"
        );

        // The temporary the rename comes from is per-organisation too, and is
        // gone afterwards. Sharing it would be the same collision one step
        // earlier, and harder to see.
        for left in std::fs::read_dir(dir.path()).unwrap() {
            let name = left.unwrap().file_name();
            assert!(
                !name.to_string_lossy().ends_with(".writing"),
                "{name:?} was left behind"
            );
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&acme_file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "ssh refuses a key others can read");
        }
    }

    /// The installation-wide file an upgrade orphans does not stay on disk.
    ///
    /// On the `/dev/shm` path it would go at the next restart. Under the state
    /// directory — a non-Linux host running the binary directly — it is a
    /// plaintext private key that nothing reads again and nothing removes.
    #[test]
    fn the_key_file_from_before_organisations_is_cleared_away() {
        let dir = tempfile::tempdir().unwrap();
        let stale = dir.path().join(BEFORE_ORGANISATIONS);
        std::fs::write(&stale, "the key this installation used to write\n").unwrap();

        let org = crate::org::Org::resolved("o_acme");
        let written = write_for_ssh(dir.path(), &org, "the organisation's key\n").unwrap();

        assert!(!stale.exists(), "the orphaned key file is still there");
        assert!(written.exists());
        assert_ne!(written, stale);
    }

    /// An organisation id that could not safely name a file is refused.
    ///
    /// Ids are minted as `o_<ulid>` so this never fires in production. It is
    /// here because the two alternatives are both worse than an error:
    /// stripping the awkward characters could map two organisations onto one
    /// file, and leaving a `/` in would write a private key outside the
    /// directory whose permissions were just tightened.
    #[test]
    fn an_organisation_id_that_cannot_name_a_file_is_refused() {
        assert!(key_file(&crate::org::Org::resolved("o_01jabcdef")).is_ok());
        assert!(key_file(&crate::org::Org::resolved("o-01-ABC")).is_ok());

        for bad in ["", "../../etc/ssh", "a/b", "o_01 02", "o_01\n"] {
            assert!(
                key_file(&crate::org::Org::resolved(bad)).is_err(),
                "{bad:?} must not name a key file"
            );
        }
    }
}
