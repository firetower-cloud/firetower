//! The secret store.
//!
//! Everything Firetower holds on your behalf lives here: the token a git host
//! issued, the token an agent authenticates with. One table, encrypted, with a
//! log of every time a value was read and what it was read for.
//!
//! **Why the database and not the system keychain.** A keychain belongs to one
//! machine and one logged-in human. Firetower hands credentials to workers on
//! other machines, and to a container with no desktop session at all — so the
//! store has to be somewhere every part of the control plane can reach, and
//! that is the database. Which means the database now holds credentials, which
//! means they have to be encrypted, which is what [`crypto`] is for.
//!
//! **What is never in the log.** The value. Entries record what was touched and
//! why, never what it was, and nothing here writes a secret into a log line, an
//! error message, or a `Debug`.
//!
//! Three ways to open one, and they are different events on purpose:
//! [`Vault::holds`] decrypts nothing and is what a screen calls to ask whether
//! one is set; [`Vault::get`] is a session about to use a credential;
//! [`Vault::reveal`] is a person looking at one. Only the last two log.
//!
//! **What workers get.** A value, once, over the stream, at the moment a
//! workspace starts — as an environment variable for the process that needs it.
//! No worker stores one. Losing a worker loses nothing; the store is here.

pub mod crypto;
mod log;
pub mod root;

use crate::org::Org;
use anyhow::{Context, Result};
use crypto::{Identity, RootKey, Sealed, SealedWith};
use sqlx::{Postgres, Row, Transaction};
use zeroize::Zeroizing;

/// Tokens for a git host, keyed by provider id.
pub const GIT: &str = "git";
/// Tokens an agent authenticates with, keyed by agent kind.
pub const AGENT: &str = "agent";
/// Keys for a task tracker that is not a git host, keyed by tracker id.
pub const TRACKER: &str = "tracker";
/// A plugin connector's authorization, keyed by the plugin it belongs to.
///
/// The connector travels with a plugin through a directory or a profile; this
/// does not. Per person, like every other key here, so a colleague reading the
/// same plugin's row gets their own answer.
pub const CONNECTOR: &str = "connector";

/// The OAuth *application* behind a connector, rather than a person's grant.
///
/// **Owned by the installation, not by anybody.** Most MCP servers register a
/// client for us on the spot; GitHub, Slack and Google do not, and want one
/// created by hand in their own console. That client's secret belongs to this
/// Firetower and is used for everybody who connects, which is exactly why it
/// cannot sit under an owner.
pub const CONNECTOR_CLIENT: &str = "connector-client";

/// The password this Firetower hands to its mail server.
///
/// **Nobody's, so no owner** — the same shape as [`CONNECTOR_CLIENT`] and for
/// the same reason: one relay sends for everybody here, and a credential under
/// a person would stop working the day they left.
///
/// The organisation on the key is the **installation's**, resolved from the
/// `installation` row and never from the caller. `mail_settings` is a
/// singleton with no `org_id`, so a secret keyed to whoever happened to be
/// signed in would be unreadable by every other organisation sharing that row.
/// `mail::where_the_secret_is_filed` carries the argument and the one thing
/// that is a stand-in about it.
///
/// Written by the `Mail` pane and read only by the transport. `mail_settings`
/// carries `has_secret` and never the value, so nothing on the API surface can
/// return it and nothing in the interface can ask for it.
pub const MAIL: &str = "mail";

/// Which secret, and whose.
///
/// The owner is part of the key rather than part of the name, because a token
/// is a person's: two people on one Firetower each authorize GitHub as
/// themselves, and `git/github` has to be able to mean two different rows.
///
/// The empty owner is the install's own — something that belongs to the
/// deployment rather than to anybody in it. Empty rather than absent because
/// this is half of a primary key, and a null there would mean no two rows
/// could ever agree on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key<'a> {
    /// Which organisation's vault this is.
    ///
    /// On the key rather than passed beside it, so the compiler finds every
    /// place a secret is reached for. A `Key` that could be built without one
    /// would let a call site forget, and a forgotten filter here is one
    /// tenant reading another's git tokens — the worst thing this programme
    /// could ship.
    pub org: &'a str,
    pub scope: &'a str,
    pub name: &'a str,
    pub owner: &'a str,
}

impl<'a> Key<'a> {
    /// A secret belonging to one person.
    pub fn of(org: &'a Org, scope: &'a str, name: &'a str, owner: &'a str) -> Self {
        Self {
            org: org.as_str(),
            scope,
            name,
            owner,
        }
    }

    /// A secret belonging to the organisation rather than to anybody in it.
    ///
    /// Was "belonging to the install" — the distinction this ticket draws is
    /// that an installation can now hold more than one organisation, and a
    /// shared secret is shared within *one of them*.
    pub fn shared(org: &'a Org, scope: &'a str, name: &'a str) -> Self {
        Self {
            org: org.as_str(),
            scope,
            name,
            owner: "",
        }
    }
}

impl std::fmt::Display for Key<'_> {
    /// For a log line or an error. Never the value, only which one.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.owner.is_empty() {
            write!(f, "{}/{}", self.scope, self.name)
        } else {
            write!(f, "{}/{} ({})", self.scope, self.name, self.owner)
        }
    }
}

/// One secret the store holds, for a screen. Names only, never values.
#[derive(Debug, Clone)]
pub struct Held {
    pub scope: String,
    pub name: String,
    /// Whose. Empty for the install's own.
    ///
    /// A person's id, or — once it has been filed into a directory — that
    /// directory's. It is half of the primary key and half of what the value is
    /// sealed against, which is why handing one over re-seals it rather than
    /// updating a column: see [`Vault::hand_over`].
    pub owner: String,
    /// Where it is filed, and so who may reach it.
    ///
    /// Absent for an *attached* secret — an agent account's credential, a
    /// repository's variable, the install's own. Those belong to something else
    /// and move when it moves, so a path of their own is a second answer that
    /// could disagree with the first.
    pub path: Option<ft_core::ResourcePath>,
}

fn held_from_row(r: &sqlx::postgres::PgRow) -> Held {
    Held {
        scope: r.get("scope"),
        name: r.get("name"),
        owner: r.get("owner"),
        path: r
            .get::<Option<String>, _>("path")
            .map(ft_core::ResourcePath::from_stored),
    }
}

/// One entry in the access log. Note what is absent.
#[derive(Debug, Clone)]
pub struct Access {
    pub id: i64,
    pub scope: String,
    pub name: String,
    pub owner: String,
    pub action: String,
    pub reason: String,
    pub at: chrono::DateTime<chrono::Utc>,
}

/// What walking the chain found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verification {
    Intact {
        entries: usize,
    },
    /// The first entry whose digest doesn't follow from the one before it.
    /// Everything after it is suspect too; this is where to start looking.
    Broken {
        at: i64,
    },
}

/// Where a secret somebody stores lands: `u.<them>.<scope>.<name>`.
///
/// Computed in SQL rather than in Rust because this is the only place a secret
/// row is created and the owner is an id, not a slug — reading the slug back
/// first would be a second round trip inside a transaction that already has the
/// one fact it needs.
///
/// Three ways this is deliberately `NULL`, which is what *attached* means:
///
/// * the **`agent` scope** is an agent account's own credential. It moves when
///   the account moves ([`crate::access::Access::transfer`]) and a path of its
///   own would be a second answer that could disagree;
/// * the **`env:` scopes** are a repository's variables, which belong to the
///   repository for the same reason — and `env:r_01…` is not a legal ltree
///   label anyway, the colon ends it;
/// * an **owner who is not a person** — the install's own (`''`), or a
///   directory, which only happens by transfer and which already set the path.
///
/// `ON CONFLICT` deliberately leaves `path` alone: replacing the value of a
/// secret that has been filed into a directory must not quietly take it back.
const WHERE_A_NEW_SECRET_LANDS: &str = "CASE \
     WHEN $1 <> 'agent' AND $1 NOT LIKE 'env:%' \
     THEN (SELECT ('u.' || u.slug || '.' || \
                   trim(both '_' from regexp_replace(lower($1), '[^a-z0-9]+', '_', 'g')) || '.' || \
                   trim(both '_' from regexp_replace(lower($2), '[^a-z0-9]+', '_', 'g')))::ltree \
             FROM principals u WHERE u.id = $3) \
   END";

/// Postgres serialises appends to the log on this. A fixed number rather than a
/// row lock, because the first append has no row to lock and two of them would
/// otherwise both believe they are the start of the chain.
const APPEND_LOCK: i64 = 0x_f13e_7043;

/// What [`Vault::derive`] actually asks the root key for.
///
/// **Length-prefixed, for the reason `preview::Names::sign` is.** Joining two
/// strings with a separator means trusting that neither can contain it, and
/// the whole value of this is that no two organisations can be made to derive
/// the same key. The count of bytes says where the purpose ends, so the pair
/// is recoverable from the string and two different pairs cannot write the
/// same one — whatever an organisation id turns out to look like.
///
/// It is also why the organisation is in here rather than appended by each
/// caller: one place decides, so a second derived key cannot arrive next year
/// with a different joining rule and collide with this one.
fn derived_purpose(org: &Org, purpose: &str) -> String {
    format!("{}:{purpose}:{org}", purpose.len())
}

pub struct Vault {
    pool: crate::db::Pool,
    root: RootKey,
}

/// The vault, as one organisation.
///
/// On a request the organisation is read off the principal and handed to each
/// call beside the vault. Off a request there is no principal to read: a
/// supervised host, an ssh connection being made, a credential an agent
/// rotated mid-session. Those are held by something long-lived that already
/// held the vault, and it now has to hold the organisation with it.
///
/// One field rather than two, because the places that hold it hold it
/// optionally — a fleet is startable without a vault, and a host whose ssh key
/// is a path on disk needs nothing from one — and two `Option`s can disagree
/// about whether there is one. This cannot: the organisation arrives with the
/// vault or not at all.
#[derive(Clone)]
pub struct OrgVault {
    vault: std::sync::Arc<Vault>,
    org: Org,
}

impl OrgVault {
    pub fn new(vault: std::sync::Arc<Vault>, org: Org) -> Self {
        Self { vault, org }
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    pub fn org(&self) -> &Org {
        &self.org
    }
}

impl std::fmt::Debug for OrgVault {
    /// The organisation, never anything of the vault's. Nothing here should
    /// ever make it easier to print a credential by accident.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrgVault").field("org", &self.org).finish()
    }
}

impl Vault {
    pub fn new(pool: crate::db::Pool, root: RootKey) -> Self {
        Self { pool, root }
    }

    /// A key for something outside the vault, derived from the root — for one
    /// organisation.
    ///
    /// The root never leaves this type. What comes back is scoped to a purpose
    /// and cannot open anything sealed here — which is what lets a preview
    /// hostname be signed by the same installation without handing the signer
    /// the ability to read a credential.
    ///
    /// **It takes an `Org` for the reason [`Key`] does.** A derived key signs
    /// something a tenant then holds — a preview hostname *is* the credential
    /// that reaches a workspace — so one key for the whole process means one
    /// leak exposes every customer rather than one. A parameter that could be
    /// left off would be left off, and a forgotten one here looks exactly like
    /// a key that never needed one. The compiler is the control.
    pub fn derive(&self, org: &Org, purpose: &str) -> [u8; 32] {
        self.root.derive(&derived_purpose(org, purpose))
    }

    /// Store a value, replacing whatever was there.
    ///
    /// Replacing bumps the version, and the version is sealed into the
    /// ciphertext — so a copy of the row taken before a rotation cannot be put
    /// back afterwards and pass as current.
    pub async fn put(&self, key: Key<'_>, value: &str, reason: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        self.put_in(tx.tx(), key, value, reason).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Publish a credential and its connection metadata in one transaction.
    pub(crate) async fn put_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        key: Key<'_>,
        value: &str,
        reason: &str,
    ) -> Result<()> {
        let version: i32 = sqlx::query(
            "SELECT version FROM secrets
              WHERE org_id = $1 AND scope = $2 AND name = $3 AND owner = $4",
        )
        .bind(key.org)
        .bind(key.scope)
        .bind(key.name)
        .bind(key.owner)
        .fetch_optional(&mut **tx)
        .await?
        .map(|r| r.get::<i32, _>("version") + 1)
        .unwrap_or(1);

        // Always the new shape. A write is the moment a row stops being one
        // of the old ones — there is no path that writes shape 1 again, which
        // is what makes the old shape drain away on its own rather than
        // needing a migration of its own.
        let sealed = self.root.seal(
            Identity {
                scope: key.scope,
                name: key.name,
                owner: key.owner,
                org: Some(key.org),
                version,
            },
            value.as_bytes(),
        )?;

        sqlx::query(&format!(
            "INSERT INTO secrets (scope, name, owner, version, wrapped_key, ciphertext,
                                  updated_at, path, created_by, org_id, sealed_with)
             VALUES ($1, $2, $3, $4, $5, $6, now(), {WHERE_A_NEW_SECRET_LANDS},
                     (SELECT id FROM users WHERE id = $3), $7, $8)
             ON CONFLICT (org_id, scope, name, owner)
             DO UPDATE SET version     = excluded.version,
                           wrapped_key = excluded.wrapped_key,
                           ciphertext  = excluded.ciphertext,
                           updated_at  = excluded.updated_at,
                           sealed_with = excluded.sealed_with"
        ))
        .bind(key.scope)
        .bind(key.name)
        .bind(key.owner)
        .bind(version)
        .bind(&sealed.wrapped_key)
        .bind(&sealed.ciphertext)
        .bind(key.org)
        .bind(SealedWith::WithOrg.as_column())
        .execute(&mut **tx)
        .await?;

        self.append(tx, key, "Write", reason).await?;
        Ok(())
    }

    /// Hand a secret to somebody else, re-sealing it on the way.
    ///
    /// **Why this cannot be an `UPDATE`.** The owner is in the associated data
    /// of both layers — the wrap and the value — so the tags commit to it. Move
    /// the row to another owner and neither opens: not the value, and not even
    /// the key that would decrypt it. There is no way to recompute an AEAD tag
    /// without the plaintext, so a transfer is open-then-seal, with a fresh key
    /// and a fresh nonce.
    ///
    /// That is the protection working, not a limitation: it is what stops
    /// somebody with write access to the database moving a row into another
    /// person's name and reading it.
    ///
    /// Logged, because the plaintext passes through memory here, and "who was
    /// this handed to, and when" is exactly the question the log exists for.
    pub async fn hand_over(&self, key: Key<'_>, to: &str, reason: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        self.hand_over_in(tx.tx(), key, to, reason).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The same, inside somebody else's transaction.
    ///
    /// **Offboarding is one decision, so it has to be one transaction.** Handing
    /// twelve things over was twelve of them, and a failure on the seventh left
    /// six done with nothing to say which — the same gap by which a transfer
    /// could move an agent account's row and leave its credential sealed to
    /// somebody who no longer holds it.
    pub async fn hand_over_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        key: Key<'_>,
        to: &str,
        reason: &str,
    ) -> Result<()> {
        let row = sqlx::query(
            "SELECT version, wrapped_key, ciphertext, sealed_with FROM secrets
              WHERE org_id = $1 AND scope = $2 AND name = $3 AND owner = $4 FOR UPDATE",
        )
        .bind(key.org)
        .bind(key.scope)
        .bind(key.name)
        .bind(key.owner)
        .fetch_optional(&mut **tx)
        .await?
        .with_context(|| format!("no {key} to hand over"))?;

        let version: i32 = row.get("version");
        // Opened under whatever sealed it, and re-sealed under the new shape:
        // handing a secret over is a write, so the row stops being an old one
        // here the same way it would on any other write.
        let plain = self.root.open(
            Identity {
                scope: key.scope,
                name: key.name,
                owner: key.owner,
                org: match SealedWith::from_column(row.get("sealed_with")) {
                    SealedWith::WithOrg => Some(key.org),
                    SealedWith::WithoutOrg => None,
                },
                version,
            },
            &Sealed {
                wrapped_key: row.get("wrapped_key"),
                ciphertext: row.get("ciphertext"),
            },
        )?;

        let sealed = self.root.seal(
            Identity {
                scope: key.scope,
                name: key.name,
                owner: to,
                org: Some(key.org),
                version: version + 1,
            },
            &plain,
        )?;

        // The owner is half the primary key, so this moves the row rather than
        // editing a column beside it.
        sqlx::query(
            "UPDATE secrets SET owner = $1, version = $2, wrapped_key = $3, ciphertext = $4,
                                updated_at = now(), sealed_with = $5
              WHERE org_id = $6 AND scope = $7 AND name = $8 AND owner = $9",
        )
        .bind(to)
        .bind(version + 1)
        .bind(&sealed.wrapped_key)
        .bind(&sealed.ciphertext)
        .bind(SealedWith::WithOrg.as_column())
        .bind(key.org)
        .bind(key.scope)
        .bind(key.name)
        .bind(key.owner)
        .execute(&mut **tx)
        .await?;

        self.append(tx, key, "Write", reason).await?;
        Ok(())
    }

    /// Read a value so something can use it, and say why.
    ///
    /// `reason` is not decoration — it is the whole point of the log. It should
    /// name the thing being done: `"starting session s_01…"`, not `"read"`.
    ///
    /// `None` means there is nothing stored, which is a normal state and not an
    /// error. A value that is there but doesn't decrypt *is* an error, and it
    /// is recorded before it is returned.
    pub async fn get(&self, key: Key<'_>, reason: &str) -> Result<Option<Zeroizing<String>>> {
        self.open(key, "Read", reason).await
    }

    /// Read a value so a person can look at it.
    ///
    /// Logged as `Reveal` rather than `Read`, because they are not the same
    /// event and an audit that can't tell them apart is worth less. A session
    /// using a token is routine; a human putting one on screen is the thing you
    /// would want to find later.
    pub async fn reveal(&self, key: Key<'_>, reason: &str) -> Result<Option<Zeroizing<String>>> {
        self.open(key, "Reveal", reason).await
    }

    async fn open(
        &self,
        key: Key<'_>,
        action: &str,
        reason: &str,
    ) -> Result<Option<Zeroizing<String>>> {
        let Some(row) = sqlx::query(
            "SELECT version, wrapped_key, ciphertext, sealed_with
             FROM secrets
              WHERE org_id = $1 AND scope = $2 AND name = $3 AND owner = $4",
        )
        .bind(key.org)
        .bind(key.scope)
        .bind(key.name)
        .bind(key.owner)
        .fetch_optional(&self.pool)
        .await?
        else {
            return Ok(None);
        };

        let sealed = Sealed {
            wrapped_key: row.get("wrapped_key"),
            ciphertext: row.get("ciphertext"),
        };
        // **Which shape sealed this row decides how it is opened**, and the
        // row says so. It is emphatically not "we have an organisation, so
        // use it" — every row has one after the migration, and the ones that
        // predate this release were sealed without it.
        let id = Identity {
            scope: key.scope,
            name: key.name,
            owner: key.owner,
            org: match SealedWith::from_column(row.get("sealed_with")) {
                SealedWith::WithOrg => Some(key.org),
                SealedWith::WithoutOrg => None,
            },
            version: row.get("version"),
        };

        let opened = match self.root.open(id, &sealed) {
            Ok(bytes) => bytes,
            Err(e) => {
                // The most interesting line this log can hold: a stored secret
                // that no longer verifies means the root key changed or a row
                // was edited. Record it even though the read failed.
                self.record(key, "Failed", reason).await?;
                return Err(e).with_context(|| {
                    format!(
                        "the stored {key} did not verify. Either the root key is not \
                         the one it was sealed with, or the row was altered"
                    )
                });
            }
        };

        let value = Zeroizing::new(
            String::from_utf8(opened.to_vec()).context("a stored secret is not text")?,
        );

        self.record(key, action, reason).await?;
        Ok(Some(value))
    }

    /// Whether one is set. Decrypts nothing, logs nothing, and is what a screen
    /// should ask — rendering a page is not a reason to touch a credential.
    pub async fn holds(&self, key: Key<'_>) -> Result<bool> {
        let row = sqlx::query(
            "SELECT 1 FROM secrets
                  WHERE org_id = $1 AND scope = $2 AND name = $3 AND owner = $4",
        )
        .bind(key.org)
        .bind(key.scope)
        .bind(key.name)
        .bind(key.owner)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.is_some())
    }

    /// Remove a value. Absent is success — the wanted state is "not there".
    ///
    /// The log entry stays. A record of a credential having existed and been
    /// removed is exactly what an audit wants; deleting the trail with the
    /// secret would defeat the point.
    pub async fn forget(&self, key: Key<'_>, reason: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;

        let removed = sqlx::query(
            "DELETE FROM secrets
                  WHERE org_id = $1 AND scope = $2 AND name = $3 AND owner = $4",
        )
        .bind(key.org)
        .bind(key.scope)
        .bind(key.name)
        .bind(key.owner)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        if removed > 0 {
            self.append(tx.tx(), key, "Delete", reason).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Forget every copy of one secret, whoever holds it.
    ///
    /// For the one event where a credential stops being a credential for
    /// everybody at once: the git host it belonged to has been removed, so
    /// every token anybody held for it is now a string that opens nothing. The
    /// log keeps one entry per row, because each was somebody's.
    pub async fn forget_all(&self, org: &Org, scope: &str, name: &str, reason: &str) -> Result<()> {
        let owners: Vec<String> = sqlx::query_scalar(
            "SELECT owner FROM secrets WHERE org_id = $1 AND scope = $2 AND name = $3",
        )
        .bind(org.as_str())
        .bind(scope)
        .bind(name)
        .fetch_all(&self.pool)
        .await?;

        for owner in owners {
            self.forget(Key::of(org, scope, name, &owner), reason)
                .await?;
        }
        Ok(())
    }

    /// What this person may see, for a screen. Names only.
    ///
    /// Filtered by the same predicate as everything else
    /// ([`crate::access::filed_where`]), plus the rows they own outright. Both
    /// halves are needed and neither is redundant: a secret they stored is
    /// theirs by owner *and* filed in their own root, but one they filed into a
    /// directory has that directory as its owner and is reached only by the
    /// grant — and an *attached* one has no path at all, so only the owner
    /// clause can find it.
    ///
    /// The install's own (`owner = ''`) is never here. It is not anybody's to
    /// read, and [`crate::api::secrets`] decides who may ask for it.
    pub async fn names_for(
        &self,
        org: &Org,
        person: &str,
        at_least: crate::access::Level,
    ) -> Result<Vec<Held>> {
        let rows = sqlx::query(&format!(
            "SELECT s.scope, s.name, s.owner, s.path::text AS path
               FROM secrets s
              WHERE s.org_id = $2 AND (s.owner = $1 OR {visible})
              ORDER BY s.scope, s.name, s.owner",
            visible = crate::access::filed_where("s", 1, at_least)
        ))
        .bind(person)
        .bind(org.as_str())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(held_from_row).collect())
    }

    /// Which row a scope and a name mean, for the person asking.
    ///
    /// A scope and a name are not unique — that is the point of an owner being
    /// half the key, so two people can each authorize GitHub as themselves — so
    /// something has to choose, and what chooses is who is asking. Their own
    /// first, then one filed where they may work. The install's own is not
    /// considered: it belongs to the deployment and is asked for by name.
    pub async fn owner_for(
        &self,
        org: &Org,
        scope: &str,
        name: &str,
        person: &str,
        at_least: crate::access::Level,
    ) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(&format!(
            "SELECT s.owner FROM secrets s
              WHERE s.org_id = $4 AND s.scope = $2 AND s.name = $3
                AND (s.owner = $1 OR {visible})
              ORDER BY (s.owner = $1) DESC LIMIT 1",
            visible = crate::access::filed_where("s", 1, at_least)
        ))
        .bind(person)
        .bind(scope)
        .bind(name)
        .bind(org.as_str())
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Every row one organisation holds, whoever in it may see it.
    ///
    /// The scoped answer to the question [`Self::names`] answers for the whole
    /// installation. Two callers want this one and neither wants the other:
    /// the Secrets screen listing what the deployment itself holds, and a
    /// session collecting a repository's variables. Both arrive on a request,
    /// and a request is always acting in one organisation.
    ///
    /// Ignores who may see what, exactly as `names` does — the two callers
    /// filter on `owner` themselves, and both are about rows nobody owns.
    /// [`Self::names_for`] is the one that answers "what may *this person*
    /// see".
    pub async fn names_in(&self, org: &Org) -> Result<Vec<Held>> {
        let rows = sqlx::query(
            "SELECT s.scope, s.name, s.owner, s.path::text AS path
               FROM secrets s WHERE s.org_id = $1
              ORDER BY s.scope, s.name, s.owner",
        )
        .bind(org.as_str())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(held_from_row).collect())
    }

    /// Every row in every organisation, whoever may see it.
    ///
    /// **Deliberately not scoped**, which is the one exception the convention
    /// in `docs/org-scoping.md` asks to be written down. Its callers are
    /// maintenance over the whole store — re-sealing every secret when the
    /// root key rotates, and the start-up sweep — and both are properties of
    /// the installation rather than of anybody in it. A per-organisation
    /// version would have to be called once per organisation and would miss
    /// any row whose organisation had been removed.
    ///
    /// Not reachable from a request: the two handlers that used to call it now
    /// call [`Self::names_in`], which is the same question asked of one
    /// organisation. `names_for` is what a screen calls to ask what somebody
    /// may see.
    pub async fn names(&self) -> Result<Vec<Held>> {
        let rows = sqlx::query(
            "SELECT s.scope, s.name, s.owner, s.path::text AS path
               FROM secrets s ORDER BY s.scope, s.name, s.owner",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(held_from_row).collect())
    }

    /// The log, most recent first, for one organisation.
    pub async fn access(&self, org: &Org, limit: i64) -> Result<Vec<Access>> {
        let rows = sqlx::query(
            "SELECT id, scope, name, owner, action, reason, at
             FROM secret_access WHERE org_id = $2 ORDER BY id DESC LIMIT $1",
        )
        .bind(limit.clamp(1, 500))
        .bind(org.as_str())
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .iter()
            .map(|r| Access {
                id: r.get("id"),
                scope: r.get("scope"),
                name: r.get("name"),
                owner: r.get("owner"),
                action: r.get("action"),
                reason: r.get("reason"),
                at: r.get("at"),
            })
            .collect())
    }

    /// Walk the chain from the beginning and report the first link that doesn't
    /// hold. Reads every row, so it is something you run, not something a page
    /// calls.
    /// **Deliberately not scoped.** The digest chain is one chain across the
    /// whole installation — each entry's digest follows from the one before
    /// it, whoever owned that one — so walking a per-organisation subset
    /// would find a break at every point the other organisation wrote. The
    /// chain is an installation-level artefact and this verifies all of it.
    pub async fn verify(&self) -> Result<Verification> {
        let key = self.root.log_key();
        let rows = sqlx::query(
            "SELECT id, scope, name, owner, action, reason, at, digest
             FROM secret_access ORDER BY id ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        let mut previous: Option<Vec<u8>> = None;

        for row in &rows {
            let (scope, name, owner, action, reason): (String, String, String, String, String) = (
                row.get("scope"),
                row.get("name"),
                row.get("owner"),
                row.get("action"),
                row.get("reason"),
            );
            let entry = log::Entry {
                scope: &scope,
                name: &name,
                owner: &owner,
                action: &action,
                reason: &reason,
                at: row.get("at"),
            };

            let expected = entry.digest(&*key, previous.as_deref());
            let stored: Vec<u8> = row.get("digest");

            if stored != expected {
                return Ok(Verification::Broken { at: row.get("id") });
            }
            previous = Some(stored);
        }

        Ok(Verification::Intact {
            entries: rows.len(),
        })
    }

    /// Append outside any transaction of ours — used when the work being logged
    /// already happened and must be recorded regardless.
    async fn record(&self, key: Key<'_>, action: &str, reason: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        self.append(tx.tx(), key, action, reason).await?;
        tx.commit().await?;
        Ok(())
    }

    /// One link. Serialised against other appends so the chain has one order.
    async fn append(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        key: Key<'_>,
        action: &str,
        reason: &str,
    ) -> Result<()> {
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(APPEND_LOCK)
            .execute(&mut **tx)
            .await?;

        // **Deliberately not scoped, and it has to match [`Self::verify`].**
        // The digest chain is one chain across the whole installation: each
        // entry follows from the one before it whoever owned that one. Taking
        // the previous digest from this organisation's entries alone would
        // build a chain `verify` cannot walk, because `verify` walks all of
        // them in id order. The entry *written* below carries `org_id`, so the
        // log can still answer whose a touch was; what is unscoped is only
        // which link this one follows.
        let previous: Option<Vec<u8>> =
            sqlx::query("SELECT digest FROM secret_access ORDER BY id DESC LIMIT 1")
                .fetch_optional(&mut **tx)
                .await?
                .map(|r| r.get("digest"));

        // Postgres stores microseconds. Hash the timestamp that will actually
        // be stored, so reading an untouched audit entry verifies on Linux too.
        let at = chrono::DateTime::from_timestamp_micros(chrono::Utc::now().timestamp_micros())
            .expect("the current timestamp fits in chrono");
        let entry = log::Entry {
            scope: key.scope,
            name: key.name,
            owner: key.owner,
            action,
            reason,
            at,
        };
        let digest = entry.digest(&*self.root.log_key(), previous.as_deref());

        sqlx::query(
            "INSERT INTO secret_access
                 (scope, name, owner, action, reason, at, previous, digest, org_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(key.scope)
        .bind(key.name)
        .bind(key.owner)
        .bind(action)
        .bind(reason)
        .bind(at)
        .bind(previous)
        .bind(digest.as_slice())
        .bind(key.org)
        .execute(&mut **tx)
        .await?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    /// **Unguarded, and the reason is the finding rather than the fixture.**
    /// These tests hand the vault an `Org` as an *argument* — `Key::of(&org,
    /// …)` — while it runs on the installation's handle, and the
    /// installation here has no organisation at all. Slice D holds a
    /// statement to the organisation its handle resolved and refuses the ones
    /// it cannot resolve, so this shape is refused.
    ///
    /// It is a shape no request produces: a request acts in the
    /// installation's organisation, which is the handle's own. It will stop
    /// being test-only when slice E lets a request act in another, and the
    /// answer then is that these components take a `crate::org::Scoped`
    /// rather than an `Org` beside a pool that knows nothing about it.
    async fn vault() -> Vault {
        let db = Db::open_for_test().await.unwrap();
        Vault::new(db.pool().unguarded(), RootKey::generate())
    }

    /// The organisation these tests act in.
    ///
    /// `Org::resolved` is crate-visible exactly so that tests can stand in
    /// for the resolution paths — see `crate::org`. Nothing here needs a real
    /// `organizations` row: `secrets.org_id` is a plain column with no
    /// foreign key, because the vault's rows outlive nothing and the
    /// migration that added it had to work on a database where the
    /// organisation was being backfilled.
    fn org() -> Org {
        crate::org::Org::resolved("org_acme")
    }

    /// A second one, for the tests about two of them.
    fn other_org() -> Org {
        crate::org::Org::resolved("org_globex")
    }

    /// A key derived from the root is one organisation's, not the process's.
    ///
    /// The negative is the one that matters: before B6 these two were the
    /// same thirty-two bytes, so the preview hostname signed for one tenant
    /// verified for every other.
    #[tokio::test]
    async fn a_derived_key_is_one_organisations() {
        let vault = vault().await;

        assert_ne!(
            vault.derive(&org(), "preview-hostname-v1"),
            vault.derive(&other_org(), "preview-hostname-v1"),
            "two organisations must not share a derived signer"
        );
        // Still a key per purpose as well, so a second thing derived here
        // cannot be signed with the first's key by accident.
        assert_ne!(
            vault.derive(&org(), "preview-hostname-v1"),
            vault.derive(&org(), "something-else-v1"),
        );
        // And the same organisation and purpose still answer the same, or a
        // restart would invalidate everything signed before it.
        assert_eq!(
            vault.derive(&org(), "preview-hostname-v1"),
            vault.derive(&org(), "preview-hostname-v1"),
        );
    }

    /// What the length prefix in [`derived_purpose`] buys.
    ///
    /// Without it both of these are `a:b:c`, and an organisation named `b:c`
    /// derives the key belonging to purpose `a:b` in organisation `c`. Org
    /// ids are `o_` and a ULID today, so neither pair is reachable now — the
    /// point is that nothing *here* depends on that staying true.
    #[test]
    fn a_purpose_and_an_organisation_cannot_be_read_as_each_other() {
        assert_ne!(
            derived_purpose(&Org::resolved("b:c"), "a"),
            derived_purpose(&Org::resolved("c"), "a:b"),
        );
    }

    /// Two people, one name, two secrets.
    ///
    /// The point of the owner being part of the key: `git/github` has to mean
    /// a different row for each of them, and neither may read the other's.
    #[tokio::test]
    async fn one_persons_token_is_not_another_persons() {
        let vault = vault().await;
        let org = org();

        vault
            .put(
                Key::of(&org, GIT, "github", "u_alice"),
                "alice-token",
                "hers",
            )
            .await
            .unwrap();
        vault
            .put(Key::of(&org, GIT, "github", "u_bob"), "bob-token", "his")
            .await
            .unwrap();

        assert_eq!(
            vault
                .get(Key::of(&org, GIT, "github", "u_alice"), "pushing")
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("alice-token")
        );
        assert_eq!(
            vault
                .get(Key::of(&org, GIT, "github", "u_bob"), "pushing")
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("bob-token")
        );

        // And the install's own is a third thing again, not either of theirs.
        assert!(vault
            .get(Key::shared(&org, GIT, "github"), "?")
            .await
            .unwrap()
            .is_none());

        // Forgetting one leaves the other alone.
        vault
            .forget(Key::of(&org, GIT, "github", "u_alice"), "she left")
            .await
            .unwrap();
        assert!(!vault
            .holds(Key::of(&org, GIT, "github", "u_alice"))
            .await
            .unwrap());
        assert!(vault
            .holds(Key::of(&org, GIT, "github", "u_bob"))
            .await
            .unwrap());
    }

    /// The owner is sealed in, not merely stored beside the ciphertext.
    ///
    /// So moving one person's row into another's place — by editing the
    /// database directly — produces something that will not open, rather than
    /// something that opens as the wrong person's token.
    #[tokio::test]
    async fn a_secret_moved_to_another_owner_does_not_open() {
        let vault = vault().await;
        let org = org();
        vault
            .put(
                Key::of(&org, GIT, "github", "u_alice"),
                "alice-token",
                "hers",
            )
            .await
            .unwrap();

        sqlx::query("UPDATE secrets SET owner = 'u_bob' WHERE owner = 'u_alice'")
            .execute(&vault.pool)
            .await
            .unwrap();

        assert!(
            vault
                .get(Key::of(&org, GIT, "github", "u_bob"), "?")
                .await
                .is_err(),
            "a row wearing somebody else's owner must not decrypt"
        );
    }

    #[tokio::test]
    async fn a_stored_secret_comes_back() {
        let vault = vault().await;
        let org = org();
        vault
            .put(
                Key::shared(&org, AGENT, "ClaudeCode"),
                "a-token",
                "the user pasted it",
            )
            .await
            .unwrap();

        assert_eq!(
            vault
                .get(Key::shared(&org, AGENT, "ClaudeCode"), "starting a session")
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("a-token")
        );
    }

    #[tokio::test]
    async fn nothing_stored_is_not_an_error() {
        let vault = vault().await;
        let org = org();
        assert!(vault
            .get(Key::shared(&org, GIT, "github"), "cloning")
            .await
            .unwrap()
            .is_none());
        assert!(!vault.holds(Key::shared(&org, GIT, "github")).await.unwrap());
    }

    #[tokio::test]
    async fn the_value_is_not_in_the_row() {
        let vault = vault().await;
        let org = org();
        vault
            .put(Key::shared(&org, GIT, "github"), "gho_secret", "authorized")
            .await
            .unwrap();

        let row = sqlx::query("SELECT wrapped_key, ciphertext FROM secrets")
            .fetch_one(&vault.pool)
            .await
            .unwrap();

        for column in ["wrapped_key", "ciphertext"] {
            let blob: Vec<u8> = row.get(column);
            assert!(
                !blob.windows(10).any(|w| w == b"gho_secret"),
                "the token is readable in {column}"
            );
        }
    }

    #[tokio::test]
    async fn replacing_a_secret_bumps_the_version_and_returns_the_new_value() {
        let vault = vault().await;
        let org = org();
        vault
            .put(Key::shared(&org, GIT, "github"), "first", "authorized")
            .await
            .unwrap();
        vault
            .put(Key::shared(&org, GIT, "github"), "second", "re-authorized")
            .await
            .unwrap();

        assert_eq!(
            vault
                .get(Key::shared(&org, GIT, "github"), "cloning")
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("second")
        );
        let version: i32 = sqlx::query("SELECT version FROM secrets WHERE scope = $1")
            .bind(GIT)
            .fetch_one(&vault.pool)
            .await
            .unwrap()
            .get("version");
        assert_eq!(version, 2);
    }

    /// The reason the version is sealed in: putting yesterday's row back must
    /// not yield yesterday's still-valid token.
    #[tokio::test]
    async fn an_old_ciphertext_cannot_be_replayed_into_the_current_row() {
        let vault = vault().await;
        let org = org();
        vault
            .put(Key::shared(&org, GIT, "github"), "first", "authorized")
            .await
            .unwrap();

        let old = sqlx::query("SELECT wrapped_key, ciphertext FROM secrets")
            .fetch_one(&vault.pool)
            .await
            .unwrap();
        let (key, value): (Vec<u8>, Vec<u8>) = (old.get("wrapped_key"), old.get("ciphertext"));

        vault
            .put(Key::shared(&org, GIT, "github"), "second", "rotated")
            .await
            .unwrap();

        sqlx::query("UPDATE secrets SET wrapped_key = $1, ciphertext = $2 WHERE scope = $3")
            .bind(&key)
            .bind(&value)
            .bind(GIT)
            .execute(&vault.pool)
            .await
            .unwrap();

        assert!(
            vault
                .get(Key::shared(&org, GIT, "github"), "cloning")
                .await
                .is_err(),
            "a replayed ciphertext must not open"
        );
    }

    /// And moving a row to another name doesn't grant that name's credential.
    #[tokio::test]
    async fn a_row_moved_to_another_name_does_not_open() {
        let vault = vault().await;
        let org = org();
        vault
            .put(Key::shared(&org, AGENT, "ClaudeCode"), "a-token", "pasted")
            .await
            .unwrap();

        sqlx::query("UPDATE secrets SET name = 'Codex' WHERE name = 'ClaudeCode'")
            .execute(&vault.pool)
            .await
            .unwrap();

        assert!(vault
            .get(Key::shared(&org, AGENT, "Codex"), "starting a session")
            .await
            .is_err());
    }

    #[tokio::test]
    async fn another_root_key_reads_nothing() {
        let db = Db::open_for_test().await.unwrap();
        // Unguarded for `vault()`'s reason.
        let ours = Vault::new(db.pool().unguarded(), RootKey::generate());
        let org = org();
        ours.put(Key::shared(&org, AGENT, "ClaudeCode"), "a-token", "pasted")
            .await
            .unwrap();

        let theirs = Vault::new(db.pool().unguarded(), RootKey::generate());
        assert!(theirs
            .get(Key::shared(&org, AGENT, "ClaudeCode"), "starting")
            .await
            .is_err());
        assert!(
            theirs
                .holds(Key::shared(&org, AGENT, "ClaudeCode"))
                .await
                .unwrap(),
            "it still knows one is set — that much is not a secret"
        );
    }

    #[tokio::test]
    async fn forgetting_removes_the_value_and_keeps_the_trail() {
        let vault = vault().await;
        let org = org();
        vault
            .put(Key::shared(&org, GIT, "github"), "a-token", "authorized")
            .await
            .unwrap();
        vault
            .forget(Key::shared(&org, GIT, "github"), "signed out")
            .await
            .unwrap();

        assert!(!vault.holds(Key::shared(&org, GIT, "github")).await.unwrap());
        assert!(vault
            .access(&org, 50)
            .await
            .unwrap()
            .iter()
            .any(|a| a.action == "Delete" && a.reason == "signed out"));
    }

    #[tokio::test]
    async fn forgetting_what_was_never_there_is_fine() {
        let vault = vault().await;
        let org = org();
        vault
            .forget(Key::shared(&org, GIT, "github"), "signed out")
            .await
            .unwrap();
        assert!(vault.access(&org, 50).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn every_touch_is_recorded_with_its_reason() {
        let vault = vault().await;
        let org = org();
        vault
            .put(
                Key::shared(&org, AGENT, "ClaudeCode"),
                "a-token",
                "the user pasted it",
            )
            .await
            .unwrap();
        vault
            .get(
                Key::shared(&org, AGENT, "ClaudeCode"),
                "starting session s_01",
            )
            .await
            .unwrap();
        vault
            .holds(Key::shared(&org, AGENT, "ClaudeCode"))
            .await
            .unwrap();

        let entries = vault.access(&org, 50).await.unwrap();
        let seen: Vec<_> = entries.iter().map(|a| (&*a.action, &*a.reason)).collect();

        assert_eq!(
            seen,
            vec![
                ("Read", "starting session s_01"),
                ("Write", "the user pasted it"),
            ],
            "asking whether one is set is not a read"
        );
    }

    /// A person looking at a credential and a session using one are different
    /// events, and an audit that couldn't tell them apart would be worth less.
    #[tokio::test]
    async fn revealing_is_recorded_as_its_own_kind_of_read() {
        let vault = vault().await;
        let org = org();
        vault
            .put(Key::shared(&org, GIT, "github"), "a-token", "authorized")
            .await
            .unwrap();

        assert_eq!(
            vault
                .reveal(
                    Key::shared(&org, GIT, "github"),
                    "shown on the Secrets screen"
                )
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("a-token")
        );
        vault
            .get(Key::shared(&org, GIT, "github"), "cloning acme/backend")
            .await
            .unwrap();

        let seen: Vec<_> = vault
            .access(&org, 50)
            .await
            .unwrap()
            .iter()
            .map(|a| a.action.clone())
            .collect();

        assert_eq!(seen, vec!["Read", "Reveal", "Write"]);
    }

    #[tokio::test]
    async fn the_log_never_holds_the_value() {
        let vault = vault().await;
        let org = org();
        vault
            .put(
                Key::shared(&org, AGENT, "ClaudeCode"),
                "sk-ant-oat01-abc",
                "pasted",
            )
            .await
            .unwrap();
        vault
            .get(Key::shared(&org, AGENT, "ClaudeCode"), "starting")
            .await
            .unwrap();

        for entry in vault.access(&org, 50).await.unwrap() {
            let line = format!("{entry:?}");
            assert!(!line.contains("sk-ant"), "the log leaked a value: {line}");
        }
    }

    #[tokio::test]
    async fn a_read_that_fails_is_still_recorded() {
        let db = Db::open_for_test().await.unwrap();
        // Unguarded for `vault()`'s reason.
        let ours = Vault::new(db.pool().unguarded(), RootKey::generate());
        let org = org();
        ours.put(Key::shared(&org, AGENT, "ClaudeCode"), "a-token", "pasted")
            .await
            .unwrap();

        let theirs = Vault::new(db.pool().unguarded(), RootKey::generate());
        let _ = theirs
            .get(
                Key::shared(&org, AGENT, "ClaudeCode"),
                "starting session s_01",
            )
            .await;

        assert!(
            ours.access(&org, 50)
                .await
                .unwrap()
                .iter()
                .any(|a| a.action == "Failed"),
            "a credential that would not open is the entry worth having"
        );
    }

    #[tokio::test]
    async fn an_untouched_log_verifies() {
        let vault = vault().await;
        let org = org();
        vault
            .put(Key::shared(&org, GIT, "github"), "a-token", "authorized")
            .await
            .unwrap();
        vault
            .get(Key::shared(&org, GIT, "github"), "cloning")
            .await
            .unwrap();
        vault
            .forget(Key::shared(&org, GIT, "github"), "signed out")
            .await
            .unwrap();

        assert_eq!(
            vault.verify().await.unwrap(),
            Verification::Intact { entries: 3 }
        );
    }

    #[tokio::test]
    async fn an_edited_entry_is_found() {
        let vault = vault().await;
        let org = org();
        vault
            .put(Key::shared(&org, GIT, "github"), "a-token", "authorized")
            .await
            .unwrap();
        vault
            .get(Key::shared(&org, GIT, "github"), "cloning for the user")
            .await
            .unwrap();
        vault
            .get(Key::shared(&org, GIT, "github"), "cloning again")
            .await
            .unwrap();

        let id: i64 = sqlx::query("SELECT id FROM secret_access ORDER BY id ASC OFFSET 1 LIMIT 1")
            .fetch_one(&vault.pool)
            .await
            .unwrap()
            .get("id");

        sqlx::query("UPDATE secret_access SET reason = 'something innocent' WHERE id = $1")
            .bind(id)
            .execute(&vault.pool)
            .await
            .unwrap();

        assert_eq!(
            vault.verify().await.unwrap(),
            Verification::Broken { at: id }
        );
    }

    #[tokio::test]
    async fn a_deleted_entry_is_found() {
        let vault = vault().await;
        let org = org();
        vault
            .put(Key::shared(&org, GIT, "github"), "a-token", "authorized")
            .await
            .unwrap();
        vault
            .get(
                Key::shared(&org, GIT, "github"),
                "the read someone wants gone",
            )
            .await
            .unwrap();
        vault
            .get(Key::shared(&org, GIT, "github"), "cloning again")
            .await
            .unwrap();

        let ids: Vec<i64> = sqlx::query("SELECT id FROM secret_access ORDER BY id ASC")
            .fetch_all(&vault.pool)
            .await
            .unwrap()
            .iter()
            .map(|r| r.get("id"))
            .collect();

        sqlx::query("DELETE FROM secret_access WHERE id = $1")
            .bind(ids[1])
            .execute(&vault.pool.unguarded())
            .await
            .unwrap();

        assert_eq!(
            vault.verify().await.unwrap(),
            Verification::Broken { at: ids[2] },
            "the entry after the hole is where the chain stops holding"
        );
    }

    /// Someone with the database but not the key cannot re-forge the chain.
    #[tokio::test]
    async fn a_rewritten_chain_without_the_root_key_does_not_verify() {
        let db = Db::open_for_test().await.unwrap();
        // Unguarded for `vault()`'s reason.
        let ours = Vault::new(db.pool().unguarded(), RootKey::generate());
        let org = org();
        ours.put(Key::shared(&org, GIT, "github"), "a-token", "authorized")
            .await
            .unwrap();

        // An impostor appends a plausible entry, computing digests the only way
        // they can: with a key of their own.
        let impostor = Vault::new(db.pool().unguarded(), RootKey::generate());
        impostor
            .record(
                Key::shared(&org, GIT, "github"),
                "Read",
                "entirely routine, honest",
            )
            .await
            .unwrap();

        assert!(matches!(
            ours.verify().await.unwrap(),
            Verification::Broken { .. }
        ));
    }

    // ── Two organisations, one installation ──────────────────────────────
    //
    // The three the ticket turns on. Each is written to fail if the filter it
    // checks is taken out, which is the only property that makes a test about
    // an absence worth anything.

    /// Two organisations hold `git/github` for the same person, and they are
    /// two rows.
    ///
    /// The primary key used to be `(scope, name, owner)`, so this was one row
    /// and the second write replaced the first. The migration widened it to
    /// `(org_id, scope, name, owner)`, and this is what that buys.
    #[tokio::test]
    async fn two_organisations_hold_the_same_name_without_collision() {
        let vault = vault().await;
        let acme = org();
        let globex = other_org();

        vault
            .put(
                Key::of(&acme, GIT, "github", "u_ana"),
                "acme-token",
                "hers at acme",
            )
            .await
            .unwrap();
        vault
            .put(
                Key::of(&globex, GIT, "github", "u_ana"),
                "globex-token",
                "hers at globex",
            )
            .await
            .unwrap();

        // Both are still there — the second write did not land on the first.
        assert_eq!(
            vault
                .get(Key::of(&acme, GIT, "github", "u_ana"), "pushing")
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("acme-token")
        );
        assert_eq!(
            vault
                .get(Key::of(&globex, GIT, "github", "u_ana"), "pushing")
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("globex-token")
        );

        // And two rows, not one that changed its mind. Counted directly so
        // this fails on the schema as well as on the reads.
        // Unscoped on purpose — counting *across* organisations is the whole
        // assertion, and a filter here would make this pass on one row.
        let rows: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM secrets WHERE scope = $1 AND name = $2 AND owner = $3",
        )
        .bind(GIT)
        .bind("github")
        .bind("u_ana")
        .fetch_one(&vault.pool)
        .await
        .unwrap();
        assert_eq!(rows, 2, "one row per organisation, not one shared");
    }

    /// Reading another organisation's secret finds nothing.
    ///
    /// **The assertion is the empty one.** A test that checks acme sees its
    /// own value passes just as happily when acme can also see globex's — it
    /// is the absence that has to be asserted, so every read below is for a
    /// `None` or a `false`.
    #[tokio::test]
    async fn one_organisation_cannot_read_anothers() {
        let vault = vault().await;
        let acme = org();
        let globex = other_org();

        // Only globex stores anything. Nothing below is acme's.
        vault
            .put(
                Key::of(&globex, GIT, "gitlab", "u_bo"),
                "globex-token",
                "theirs",
            )
            .await
            .unwrap();
        vault
            .put(
                Key::shared(&globex, "firetower", "ssh-identity"),
                "globex-ssh-key",
                "theirs",
            )
            .await
            .unwrap();

        // Every door acme could try, and each one answers empty.
        assert_eq!(
            vault
                .get(Key::of(&acme, GIT, "gitlab", "u_bo"), "pushing")
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            None,
            "a read must not reach another organisation's row"
        );
        assert_eq!(
            vault
                .reveal(Key::of(&acme, GIT, "gitlab", "u_bo"), "on screen")
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            None,
            "nor may a reveal"
        );
        assert!(
            !vault
                .holds(Key::of(&acme, GIT, "gitlab", "u_bo"))
                .await
                .unwrap(),
            "nor may the question a screen asks"
        );
        assert!(
            !vault
                .holds(Key::shared(&acme, "firetower", "ssh-identity"))
                .await
                .unwrap(),
            "nor the organisation's own row, which has no owner to tell them apart"
        );
        assert!(
            vault.names_in(&acme).await.unwrap().is_empty(),
            "nor may the listing a screen draws"
        );
        assert!(
            vault.access(&acme, 100).await.unwrap().is_empty(),
            "nor may the audit log, which says what globex did"
        );
        assert_eq!(
            vault
                .owner_for(&acme, GIT, "gitlab", "u_bo", crate::access::Level::Viewer)
                .await
                .unwrap(),
            None,
            "nor may the resolution of whose row a name means"
        );

        // A delete must not reach across either — this one is checked by its
        // effect, because `forget` treats absent as success.
        vault
            .forget(Key::of(&acme, GIT, "gitlab", "u_bo"), "acme tidying up")
            .await
            .unwrap();
        assert!(
            vault
                .holds(Key::of(&globex, GIT, "gitlab", "u_bo"))
                .await
                .unwrap(),
            "acme must not be able to delete globex's row"
        );
        vault
            .forget_all(&acme, GIT, "gitlab", "acme removing a git host")
            .await
            .unwrap();
        assert!(
            vault
                .holds(Key::of(&globex, GIT, "gitlab", "u_bo"))
                .await
                .unwrap(),
            "nor to delete every copy of it"
        );
    }

    /// A secret sealed before this release still opens after the migration.
    ///
    /// **The one that cannot be caught by a test over fresh data**, and the
    /// one that decides whether this ticket is shippable: every credential on
    /// every existing installation was sealed with associated data that had
    /// no organisation in it. If the migration's backfill made the code treat
    /// those rows as new, each would be reopened under an organisation it was
    /// never sealed with and none of them would decrypt.
    ///
    /// So this runs the real migration file over a real pre-migration row:
    ///
    /// 1. the schema is wound back to what it was before `vault_per_org`;
    /// 2. a secret is sealed the way the old code path sealed one — identity
    ///    with `org: None` — and inserted with no `org_id` and no
    ///    `sealed_with`, because those columns do not exist yet;
    /// 3. `20261202140000_vault_per_org.sql` is applied, exactly as it ships;
    /// 4. the row is opened through the ordinary scoped path.
    ///
    /// If `open` ever starts inferring the shape from `org_id` — which the
    /// migration has just filled in on this very row — step 4 fails.
    #[tokio::test]
    async fn a_secret_sealed_before_this_release_still_opens_after_the_migration() {
        let (db, _admin) = Db::open_for_test_owned().await.unwrap();
        let root = RootKey::generate();
        let vault = Vault::new(db.pool().clone(), root.clone());

        // 1. Back to the schema as it was the moment before this migration.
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

        // 2. A secret as the old code path wrote one. `org: None` is the old
        //    associated data, and `crypto`'s own byte-for-byte test is what
        //    pins it to what shipped.
        let sealed = root
            .seal(
                Identity {
                    scope: GIT,
                    name: "github",
                    owner: "u_ana",
                    org: None,
                    version: 1,
                },
                b"gho_from_before_the_migration",
            )
            .unwrap();
        sqlx::query(
            "INSERT INTO secrets (scope, name, owner, version, wrapped_key, ciphertext)
             VALUES ($1, $2, $3, 1, $4, $5)",
        )
        .bind(GIT)
        .bind("github")
        .bind("u_ana")
        .bind(&sealed.wrapped_key)
        .bind(&sealed.ciphertext)
        .execute(db.pool())
        .await
        .unwrap();

        // 3. The migration itself, as it ships. Not a paraphrase of it: the
        //    backfill and the widened key are the things under test.
        sqlx::raw_sql(include_str!(
            "../../../migrations/server/20261202140000_vault_per_org.sql"
        ))
        // A migration runs as the owner, the way `Db::migrated` does: it
        // alters tables the constrained role does not own.
        .execute(&db.pool().unguarded())
        .await
        .unwrap();

        // The migration attributed the row to the installation's organisation
        // and left it marked as sealed under the old shape. Both halves
        // matter: the first is what makes the row reachable, the second is
        // what keeps it readable.
        let org = crate::org::of_installation(db.pool()).await.unwrap();
        let (org_id, sealed_with): (String, i16) =
            sqlx::query_as("SELECT org_id, sealed_with FROM secrets")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(org_id, org.as_str(), "the backfill attributed the row");
        assert_eq!(
            SealedWith::from_column(sealed_with),
            SealedWith::WithoutOrg,
            "and recorded that it was sealed without an organisation"
        );

        // 4. And it opens, through the ordinary scoped read.
        assert_eq!(
            vault
                .get(Key::of(&org, GIT, "github", "u_ana"), "after the migration")
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("gho_from_before_the_migration"),
            "a credential sealed before this release has to keep opening"
        );
    }

    /// Writing an old row again moves it to the new shape, and it still opens.
    ///
    /// The other half of the promise the migration makes: nothing
    /// re-encrypts, old rows drain away as they are written, and there is no
    /// moment in between where the value cannot be read.
    #[tokio::test]
    async fn rewriting_an_old_row_moves_it_to_the_new_shape() {
        let (db, _admin) = Db::open_for_test_owned().await.unwrap();
        let root = RootKey::generate();
        let vault = Vault::new(db.pool().clone(), root.clone());
        let org = crate::org::of_installation(db.pool()).await.unwrap();

        // A row as the migration would have left it: attributed to the
        // organisation, sealed without one.
        let sealed = root
            .seal(
                Identity {
                    scope: GIT,
                    name: "github",
                    owner: "u_ana",
                    org: None,
                    version: 1,
                },
                b"the-old-token",
            )
            .unwrap();
        sqlx::query(
            "INSERT INTO secrets
                 (scope, name, owner, version, wrapped_key, ciphertext, org_id, sealed_with)
             VALUES ($1, $2, $3, 1, $4, $5, $6, 1)",
        )
        .bind(GIT)
        .bind("github")
        .bind("u_ana")
        .bind(&sealed.wrapped_key)
        .bind(&sealed.ciphertext)
        .bind(org.as_str())
        .execute(db.pool())
        .await
        .unwrap();

        // Replacing it is a write, so it is sealed under the new shape.
        vault
            .put(
                Key::of(&org, GIT, "github", "u_ana"),
                "the-new-token",
                "rotated",
            )
            .await
            .unwrap();

        let sealed_with: i16 = sqlx::query_scalar("SELECT sealed_with FROM secrets")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(
            SealedWith::from_column(sealed_with),
            SealedWith::WithOrg,
            "a write moves a row to the new shape"
        );
        assert_eq!(
            vault
                .get(Key::of(&org, GIT, "github", "u_ana"), "after the rotation")
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("the-new-token")
        );
    }

    /// Handing a pre-migration secret to somebody else opens it under the old
    /// shape and re-seals it under the new one.
    ///
    /// `hand_over` is the third place the shape is read, and the only one
    /// that both opens and seals in the same call — so it is the one where
    /// reading the shape from the wrong side would be hardest to notice.
    #[tokio::test]
    async fn an_old_row_can_still_be_handed_over() {
        let (db, _admin) = Db::open_for_test_owned().await.unwrap();
        let root = RootKey::generate();
        let vault = Vault::new(db.pool().clone(), root.clone());
        let org = crate::org::of_installation(db.pool()).await.unwrap();

        let sealed = root
            .seal(
                Identity {
                    scope: GIT,
                    name: "github",
                    owner: "u_ana",
                    org: None,
                    version: 1,
                },
                b"the-old-token",
            )
            .unwrap();
        sqlx::query(
            "INSERT INTO secrets
                 (scope, name, owner, version, wrapped_key, ciphertext, org_id, sealed_with)
             VALUES ($1, $2, $3, 1, $4, $5, $6, 1)",
        )
        .bind(GIT)
        .bind("github")
        .bind("u_ana")
        .bind(&sealed.wrapped_key)
        .bind(&sealed.ciphertext)
        .bind(org.as_str())
        .execute(db.pool())
        .await
        .unwrap();

        vault
            .hand_over(
                Key::of(&org, GIT, "github", "u_ana"),
                "d_backend",
                "filed into a directory",
            )
            .await
            .unwrap();

        assert_eq!(
            vault
                .get(Key::of(&org, GIT, "github", "d_backend"), "using it")
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("the-old-token"),
            "the value survives the move"
        );
        let sealed_with: i16 = sqlx::query_scalar("SELECT sealed_with FROM secrets")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(
            SealedWith::from_column(sealed_with),
            SealedWith::WithOrg,
            "and the row has moved to the new shape"
        );
    }
}
