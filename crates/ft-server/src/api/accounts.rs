//! Named agent connections — somebody's Claude or Codex subscription.
//!
//! **An account can be lent without being handed over.** Filed in a directory
//! like everything else, so granting a team a look at the directory holding your
//! subscription lets them pick it for a run. What does *not* move is the
//! credential: the vault seals a secret against its owner, so the token still
//! opens under the person who authorized it, and the run that borrows it is
//! spending their quota with their name on it.
//!
//! Which is why reads and writes part company here. [`usable`] is grant-aware —
//! somebody else's account, selected for your run. [`mine`] is not, and every
//! mutation goes through it: renaming, reconnecting, disabling and choosing a
//! default are decisions about somebody's own subscription, and a grant to use
//! one is not a grant to reorganise it.
use super::access::acting_in;
use super::{ApiError, ApiResult, ErrorCode};
use crate::access::{filed_where, Level};
use crate::{
    auth::Principal,
    vault::{self, Key},
    AppState,
};
use axum::{
    extract::{Path, State},
    Extension, Json,
};
use ft_core::{Agent, AgentMode, ResourcePath, SessionId, TurnEvent};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    /// Whose subscription this is.
    ///
    /// Not sent: an id is no use to a client and the name beside it is. What it
    /// is for is the vault — a borrowed account's credential opens under its
    /// owner, never under whoever is running.
    #[serde(skip)]
    #[schema(ignore)]
    pub user_id: String,
    /// What to call the owner, so a list can say whose an account is.
    pub owner_name: Option<String>,
    /// Where it is filed, and therefore who may pick it.
    ///
    /// A `ResourcePath`, like every other kind sends — **not** the `String` that
    /// used to be here. `a.path::text` is the text of an `ltree`, so it comes
    /// back dotted (`d.backend.mine`), and a client that splits a path on `/`
    /// to read its root found one part, matched neither `u` nor `d`, and fell
    /// through to printing a bare `d/`. Every agent account showed the same
    /// wrong directory whoever owned it, because the path was never read at
    /// all.
    #[sqlx(try_from = "String")]
    pub path: ResourcePath,
    pub kind: String,
    pub name: String,
    pub mode: String,
    #[serde(skip)]
    #[schema(ignore)]
    pub credential_key: String,
    /// Who its credential is sealed against — see [`ACCOUNT_COLUMNS`]. Absent
    /// when nothing is stored yet.
    #[serde(skip)]
    #[schema(ignore)]
    pub credential_owner: Option<String>,
    pub is_default: bool,
    pub enabled: bool,
    pub state: String,
    pub identity: Option<String>,
    pub revision: i64,
    pub credential_set: bool,
    #[sqlx(skip)]
    pub limits: Vec<Limit>,
}

impl Account {
    /// The vault key its credential is under.
    ///
    /// **Never build one of these by hand.** The owner is not the person asking
    /// and it is not always `user_id`: a borrowed account opens under whoever
    /// holds it, and a filed one under the directory. Every place that got this
    /// wrong reported a connected subscription as needing to be set up.
    ///
    /// Falls back to `user_id` for an account with nothing stored yet, which is
    /// where a first `connect` writes.
    pub(super) fn credential<'a>(&'a self, org: &'a crate::org::Org) -> Key<'a> {
        Key::of(
            org,
            vault::AGENT,
            &self.credential_key,
            self.credential_owner.as_deref().unwrap_or(&self.user_id),
        )
    }
}

pub(super) fn owner(p: &Principal) -> Result<&str, ApiError> {
    p.owner().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unauthorized,
            "connecting an account requires signing in",
        )
    })
}
fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::InvalidRequest, message)
}
fn name(value: &str) -> Result<&str, ApiError> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 80 {
        return Err(invalid(
            "choose an account name between 1 and 80 characters",
        ));
    }
    Ok(value)
}
/// What every read of an account selects.
///
/// `credential_set` is asked of the vault's table rather than decrypting
/// anything — a screen saying whether a connection is complete has no business
/// opening it. `owner_name` is here because a borrowed account has to be able to
/// say whose it is, and looking the organisation's people up is an
/// administrator's request.
/// `credential_owner` is asked rather than assumed. It used to be `a.user_id`,
/// and that was true until an account could change hands: filing a subscription
/// into a directory re-seals its credential under that directory
/// ([`crate::access::Access::transfer`]), so the owner half of the vault key is
/// no longer the person who connected it. Reading it back from the row that
/// exists is the only account of it that cannot drift.
///
/// `a.path::text` after `a.*` on purpose, and it has to come second: `a.*`
/// brings `path` through as an `ltree`, which nothing here can decode, and a
/// later column of the same name is the one a lookup by name finds.
///
/// **Both vault subqueries filter by organisation, and it is correlated
/// rather than bound.** `a.org_id` — the column ticket C3 put on
/// `agent_accounts` — rather than a parameter this const would have to
/// renumber at six call sites. Every surrounding query already restricts `a`
/// to one organisation, so this reads the same answer back off the row.
///
/// Unscoped, this was worse than a leak. `credential_key` is not unique:
/// before agent accounts existed it was the agent's name, so two
/// organisations each holding a `ClaudeCode` row make `(SELECT s.owner …)`
/// return two rows, and a scalar subquery that returns two rows is a Postgres
/// error. The accounts screen would not have leaked quietly; it would have
/// stopped answering.
const ACCOUNT_COLUMNS: &str = "a.*, a.path::text AS path, \
     (SELECT s.owner FROM secrets s \
       WHERE s.scope='agent' AND s.name=a.credential_key \
         AND s.org_id=a.org_id) \
       AS credential_owner, \
     EXISTS(SELECT 1 FROM secrets sec \
             WHERE sec.scope='agent' AND sec.name=a.credential_key \
               AND sec.org_id=a.org_id) \
       AS credential_set, \
     (SELECT username FROM users WHERE users.id=a.user_id) AS owner_name";

/// One of this person's own accounts.
///
/// Every mutation starts here. A grant lets somebody *use* a subscription, and
/// nothing more — renaming or disconnecting one is its owner's.
pub(super) async fn mine(db: &crate::db::Db, owner: &str, id: &str) -> Result<Account, ApiError> {
    let scoped = db.scoped().await?;
    sqlx::query_as::<_, Account>(&format!(
        "SELECT {ACCOUNT_COLUMNS} FROM agent_accounts a \
          WHERE a.user_id=$1 AND a.id=$2 AND a.org_id=$3"
    ))
    .bind(owner)
    .bind(id)
    .bind(scoped.org_id())
    .fetch_optional(scoped.pool())
    .await?
    .ok_or_else(|| ApiError::not_found("account"))
}

/// One account this person may be told exists, by id.
///
/// **Viewer, not Writer** — the bar [`list_accounts`] sets rather than the one
/// [`usable`] sets, and the difference between them is the whole of the
/// disclosure question #354 asked. A screen saying a colleague has a
/// subscription is telling you it exists; picking it spends their quota. An
/// export writes the subscription's *name*, which is the first of those, so it
/// resolves here.
pub(crate) async fn nameable(
    db: &crate::db::Db,
    person: &str,
    id: &str,
) -> Result<Option<Account>, ApiError> {
    let scoped = db.scoped().await?;
    Ok(sqlx::query_as::<_, Account>(&format!(
        "SELECT {ACCOUNT_COLUMNS} FROM agent_accounts a \
          WHERE a.id=$2 AND a.org_id=$3 AND {visible}",
        visible = filed_where("a", 1, Level::Viewer)
    ))
    .bind(person)
    .bind(id)
    .bind(scoped.org_id())
    .fetch_optional(scoped.pool())
    .await?)
}

/// One account this person may run on — their own, or one lent to them.
///
/// Writer, not viewer. Picking somebody's subscription spends their quota and
/// puts their name on what it does, so being allowed to see that it exists is
/// deliberately not enough.
pub(crate) async fn usable(
    db: &crate::db::Db,
    person: &str,
    id: &str,
) -> Result<Account, ApiError> {
    let scoped = db.scoped().await?;
    sqlx::query_as::<_, Account>(&format!(
        "SELECT {ACCOUNT_COLUMNS} FROM agent_accounts a \
          WHERE a.id=$2 AND a.org_id=$3 AND {visible}",
        visible = filed_where("a", 1, Level::Writer)
    ))
    .bind(person)
    .bind(id)
    .bind(scoped.org_id())
    .fetch_optional(scoped.pool())
    .await?
    .ok_or_else(|| ApiError::not_found("account"))
}
pub(super) async fn selected(
    db: &crate::db::Db,
    owner: &str,
    session: &SessionId,
) -> anyhow::Result<Option<Account>> {
    // Which account a run is on, for anybody who may read the run. Reached
    // through the session's workspace rather than through the account's own
    // directory: a colleague watching a shared session is being told what it is
    // authenticating as, which is a fact about the session in front of them.
    let scoped = db.scoped().await?;
    Ok(sqlx::query_as::<_, Account>(&format!(
        "SELECT {ACCOUNT_COLUMNS} FROM sessions s
           JOIN workspaces w ON w.id = s.workspace_id
           JOIN agent_accounts a ON a.id = s.agent_account_id
          WHERE s.id=$2 AND s.org_id=$3 AND w.org_id=$3 AND a.org_id=$3 AND {visible}",
        visible = filed_where("w", 1, Level::Viewer)
    ))
    .bind(owner)
    .bind(session.as_str())
    .bind(scoped.org_id())
    .fetch_optional(scoped.pool())
    .await?)
}
pub(super) async fn default_account(
    db: &crate::db::Db,
    owner: &str,
    kind: Agent,
) -> anyhow::Result<Option<Account>> {
    // Their own, always. A default is a preference somebody set for themselves,
    // and inheriting a colleague's would start runs on a subscription nobody
    // chose in the moment.
    let scoped = db.scoped().await?;
    Ok(sqlx::query_as::<_, Account>(&format!(
        "SELECT {ACCOUNT_COLUMNS} FROM agent_accounts a
          WHERE a.user_id=$1 AND a.kind=$2 AND a.org_id=$3
            AND a.is_default AND a.enabled AND a.state='connected'"
    ))
    .bind(owner)
    .bind(format!("{kind:?}"))
    .bind(scoped.org_id())
    .fetch_optional(scoped.pool())
    .await?)
}
pub(super) async fn validate(
    state: &AppState,
    org: &crate::org::Org,
    owner: &str,
    id: &str,
    kind: Agent,
) -> Result<Account, ApiError> {
    let a = usable(&state.db, owner, id).await?;
    if a.kind != format!("{kind:?}") || !a.enabled || a.state != "connected" {
        return Err(invalid("that account is not connected for this agent"));
    }
    // `a.credential()`, never a key built here. On a borrowed or filed account
    // the owner half is not the person asking, and the vault seals against
    // whoever it was stored for — asking under the borrower's name finds
    // nothing, which would report a connected subscription as needing to be set
    // up.
    if !state.vault.holds(a.credential(org)).await? {
        return Err(invalid("this account uses host-local authentication; connect a portable credential before selecting it"));
    }
    Ok(a)
}
/// What is known of one subscription's allowance, oldest window first.
pub(crate) async fn limits_of(db: &crate::db::Db, id: &str) -> Result<Vec<Limit>, sqlx::Error> {
    let scoped = db
        .scoped()
        .await
        .map_err(|e| sqlx::Error::Configuration(e.into()))?;
    sqlx::query_as::<_, Limit>(
        "SELECT scope, status, resets_at, observed_at, \
             used_percent::float4 AS used_percent \
        FROM agent_account_limits WHERE account_id=$1 AND org_id=$2 ORDER BY scope",
    )
    .bind(id)
    .bind(scoped.org_id())
    .fetch_all(scoped.pool())
    .await
}

/// Every subscription this person could actually spend, for a tool that offers
/// them.
///
/// **Writer, not Viewer** — the bar [`usable`] sets, and for its reason:
/// picking somebody's subscription spends their quota and puts their name on
/// what it does, so being allowed to see that it exists is deliberately not
/// enough. `GET /api/v1/agent-accounts` lists at Viewer because a screen
/// saying a colleague has one is telling you it exists, which is a different
/// act from offering it.
///
/// And every other gate [`validate`] applies, because a tool that lists one the
/// spawn then refuses has offered a choice that was never there — a fresh
/// instance of the failure this is part of removing.
pub(crate) async fn spendable(state: &AppState, owner: &str) -> Result<Vec<Account>, ApiError> {
    let scoped = state.db.scoped().await?;
    let rows = sqlx::query_as::<_, Account>(&format!(
        "SELECT {ACCOUNT_COLUMNS} FROM agent_accounts a
          WHERE a.enabled AND a.state = 'connected' AND a.org_id=$2 AND {visible}
          ORDER BY (a.user_id=$1) DESC, a.kind, a.is_default DESC, a.created_at",
        visible = filed_where("a", 1, Level::Writer)
    ))
    .bind(owner)
    .bind(scoped.org_id())
    .fetch_all(scoped.pool())
    .await?;
    let mut held = Vec::new();
    for mut account in rows {
        // A host-local credential cannot travel to whatever machine a child
        // gets, so it is not one this could spend — `validate` refuses it, and
        // offering it first would only make that refusal a surprise.
        if !state.vault.holds(account.credential(scoped.org())).await? {
            continue;
        }
        account.limits = limits_of(&state.db, &account.id).await?;
        held.push(account);
    }
    Ok(held)
}

pub(super) async fn pin(
    state: &AppState,
    org: &crate::org::Org,
    owner: &str,
    session: &SessionId,
    id: &str,
    kind: Agent,
) -> Result<(), ApiError> {
    validate(state, org, owner, id, kind).await?;
    let scoped = state.db.scoped().await?;
    sqlx::query("UPDATE sessions SET agent_account_id=$1 WHERE id=$2 AND user_id=$3 AND org_id=$4")
        .bind(id)
        .bind(session.as_str())
        .bind(owner)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
    Ok(())
}

#[utoipa::path(get, path="/api/v1/agent-accounts", tag="accounts", responses((status=200, body=Vec<Account>)))]
pub(super) async fn list_accounts(
    State(state): State<AppState>,
    Extension(p): Extension<Principal>,
) -> ApiResult<Json<Vec<Account>>> {
    // Theirs and anything lent to them, their own first — a list that buried
    // somebody's own subscription among a team's would be a list nobody could
    // pick from quickly.
    let scoped = state.db.scoped().await?;
    let mut rows = sqlx::query_as::<_, Account>(&format!(
        "SELECT {ACCOUNT_COLUMNS} FROM agent_accounts a
          WHERE a.org_id=$2 AND {visible}
          ORDER BY (a.user_id=$1) DESC, a.kind, a.is_default DESC, a.created_at",
        visible = filed_where("a", 1, Level::Viewer)
    ))
    .bind(owner(&p)?)
    .bind(scoped.org_id())
    .fetch_all(scoped.pool())
    .await?;
    for account in &mut rows {
        account.limits = limits_of(&state.db, &account.id).await?;
    }
    Ok(Json(rows))
}
#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateAccount {
    pub kind: Agent,
    pub name: String,
    pub mode: AgentMode,
    pub secret: Option<String>,
}

#[utoipa::path(post, path="/api/v1/agent-accounts", tag="accounts", request_body=CreateAccount, responses((status=200, body=Account)))]
pub(super) async fn create_account(
    State(state): State<AppState>,
    Extension(p): Extension<Principal>,
    Json(req): Json<CreateAccount>,
) -> ApiResult<Json<Account>> {
    let owner = owner(&p)?;
    let label = name(&req.name)?;
    if !matches!(
        req.kind,
        Agent::ClaudeCode | Agent::Codex | Agent::KimiCode | Agent::CursorAgent
    ) || req.mode == AgentMode::NotNeeded
    {
        return Err(invalid(
            "choose an available agent and an authentication method",
        ));
    }
    if req.kind == Agent::CursorAgent && req.mode != AgentMode::Subscription {
        return Err(invalid("Cursor Agent requires subscription sign-in"));
    }
    let secret = req
        .secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if secret.is_none() && !(req.kind.signs_in_with_a_code() && req.mode == AgentMode::Subscription)
    {
        return Err(invalid("paste the subscription token or API key"));
    }
    if req.kind.signs_in_with_a_code() && req.mode == AgentMode::Subscription && secret.is_some() {
        return Err(invalid("connect this subscription using browser sign-in"));
    }
    let id = ulid::Ulid::new().to_string();
    let key = format!("account:{id}");
    // Filed in this person's own space. Lending it is a later, deliberate move
    // — the same as a workspace, and for the same reason.
    //
    // The name is slugged and the id's first characters go on the end: two
    // subscriptions can be called the same thing in two directories, and the
    // path has to stay unique without the name having to be.
    let path = format!(
        "u.{}.{}_{}",
        state.db.slug_of(owner).await?,
        ft_core::slug(&req.name),
        id[..8].to_lowercase()
    );
    // The organisation comes out of the owner's row rather than being bound,
    // so there is no value here to get wrong; the `WHERE` on it refuses the
    // insert outright for a person outside this scope.
    let scoped = state.db.scoped().await?;
    let result = sqlx::query("INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,path) SELECT $1,u.id,u.org_id,$3,$4,$5,$6,'pending',$7::ltree FROM users u WHERE u.id=$2 AND u.org_id=$8")
        .bind(&id).bind(owner).bind(format!("{:?}", req.kind)).bind(label).bind(format!("{:?}",req.mode)).bind(&key).bind(&path).bind(scoped.org_id()).execute(scoped.pool()).await;
    if let Err(e) = result {
        if e.as_database_error()
            .is_some_and(|e| e.is_unique_violation())
        {
            return Err(invalid("an account with that name already exists"));
        }
        return Err(e.into());
    }
    if let Some(secret) = secret {
        if let Err(e) = connect(&state.db, &state.vault, scoped.org(), owner, &id, secret).await {
            sqlx::query("DELETE FROM agent_accounts WHERE id=$1 AND org_id=$2 AND state='pending'")
                .bind(&id)
                .bind(scoped.org_id())
                .execute(scoped.pool())
                .await?;
            return Err(e);
        }
    }
    Ok(Json(mine(&state.db, owner, &id).await?))
}

/// Store first, then publish the connection. Serializing by owner also prevents
/// concurrent sign-ins from both becoming the default or duplicating credentials.
pub(super) async fn connect(
    db: &crate::db::Db,
    vault: &vault::Vault,
    org: &crate::org::Org,
    owner: &str,
    id: &str,
    secret: &str,
) -> Result<(), ApiError> {
    let a = mine(db, owner, id).await?;
    let parsed: serde_json::Value = serde_json::from_str(secret).unwrap_or_default();
    let identity = parsed
        .pointer("/tokens/account_id")
        .and_then(|v| v.as_str());
    let fingerprint = format!(
        "{:x}",
        Sha256::digest(identity.unwrap_or(secret).as_bytes())
    );
    // Legacy credentials keep their encrypted vault names during migration.
    // Compare them only when a person connects another account, never on list.
    let scoped = db.scoped().await?;
    let legacy: Vec<(String,String)> = sqlx::query_as("SELECT name,credential_key FROM agent_accounts WHERE user_id=$1 AND kind=$2 AND org_id=$4 AND fingerprint IS NULL AND id!=$3")
        .bind(owner).bind(&a.kind).bind(id).bind(scoped.org_id()).fetch_all(scoped.pool()).await?;
    for (label, key) in legacy {
        if let Some(previous) = vault
            .get(
                Key::of(org, vault::AGENT, &key, owner),
                "checking for a duplicate agent connection",
            )
            .await?
        {
            let previous_json: serde_json::Value =
                serde_json::from_str(&previous).unwrap_or_default();
            let previous_identity = previous_json
                .pointer("/tokens/account_id")
                .and_then(|v| v.as_str());
            if previous.as_str() == secret || (identity.is_some() && identity == previous_identity)
            {
                return Err(invalid(format!(
                    "this account is already connected as {label}"
                )));
            }
        }
    }
    let mut tx = scoped.pool().begin().await?;
    sqlx::query("SELECT id FROM users WHERE id=$1 AND org_id=$2 FOR UPDATE")
        .bind(owner)
        .bind(scoped.org_id())
        .fetch_one(&mut *tx)
        .await?;
    let duplicate: Option<String> = sqlx::query_scalar("SELECT name FROM agent_accounts WHERE user_id=$1 AND kind=$2 AND fingerprint=$3 AND id!=$4 AND org_id=$5")
        .bind(owner).bind(&a.kind).bind(&fingerprint).bind(id).bind(scoped.org_id()).fetch_optional(&mut *tx).await?;
    if let Some(label) = duplicate {
        return Err(invalid(format!(
            "this account is already connected as {label}"
        )));
    }
    vault
        .put_in(
            tx.tx(),
            a.credential(org),
            secret,
            &format!("connecting {}", a.name),
        )
        .await?;
    sqlx::query("UPDATE agent_accounts SET state='connected', enabled=true, revision=revision+1, fingerprint=$2, identity=$3, is_default=is_default OR NOT EXISTS(SELECT 1 FROM agent_accounts WHERE user_id=$4 AND kind=$5 AND org_id=$6 AND is_default) WHERE id=$1 AND org_id=$6")
        .bind(id).bind(fingerprint).bind(identity).bind(owner).bind(&a.kind).bind(scoped.org_id()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO agents(user_id,org_id,kind,mode,enabled) SELECT u.id,u.org_id,$2,$3,true FROM users u WHERE u.id=$1 AND u.org_id=$4 ON CONFLICT(user_id,kind) DO UPDATE SET enabled=true")
        .bind(owner).bind(&a.kind).bind(&a.mode).bind(scoped.org_id()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

/// Write down what a provider said an account's plan has left.
///
/// The same upsert `record_limits` does for a limit an agent volunteered mid
/// session — the difference is only that nobody volunteered this one, the
/// worker went and asked. By the time it reaches the table the two are
/// indistinguishable, which is the point: one Limits section, one shape.
///
/// Keyed by session for the same reason as everything else the worker reports:
/// it is never told which account it is running.
pub(crate) async fn note_limits(
    db: &crate::db::Db,
    session_id: &str,
    windows: &[ft_proto::LimitWindow],
) -> anyhow::Result<()> {
    // A limit belongs to the subscription it was observed on, so the
    // organisation is read from the account rather than bound — and the join
    // is what refuses a session whose account is another organisation's.
    let scoped = db.scoped().await?;
    for w in windows {
        sqlx::query(
            "INSERT INTO agent_account_limits(account_id,org_id,scope,status,resets_at,used_percent) \
             SELECT a.id,a.org_id,$2,'allowed',$3,$4 FROM sessions s \
               JOIN agent_accounts a ON a.id = s.agent_account_id \
              WHERE s.id=$1 AND s.org_id=$5 AND a.org_id=$5 \
             ON CONFLICT(account_id,scope) DO UPDATE SET \
                status=excluded.status, resets_at=excluded.resets_at, \
                used_percent=excluded.used_percent, observed_at=now()",
        )
        .bind(session_id)
        .bind(&w.window)
        .bind(w.resets_at)
        .bind(f64::from(w.used_percent))
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
    }
    Ok(())
}

/// Replace a vaulted credential with the one the agent rotated to.
///
/// Narrower than [`connect`] on purpose. That one is a person attaching an
/// account: it checks for duplicates, sets a fingerprint, marks the account
/// connected and may make it the default. None of that is true here — this is
/// the same account, the same person, the same identity, and the only thing
/// that has changed is which bytes open it. Running `connect` would re-answer
/// questions nobody asked.
///
/// Keyed by session because the worker is never told which account it runs.
/// Silent when the session has no account, which is a session that was
/// reclaimed between the agent writing the file and the worker noticing.
pub(crate) async fn rotated(
    db: &crate::db::Db,
    vault: &vault::Vault,
    session_id: &str,
    bundle: &str,
) -> anyhow::Result<()> {
    // `credential_key` and not the account id: they are usually `account:<id>`
    // but not always, and the owner is whoever the secret was sealed against
    // rather than whoever the row belongs to. Both are what `Account`
    // reconstructs for exactly this, and getting either wrong writes a second
    // secret beside the real one that nothing will ever read.
    let scoped = db.scoped().await?;
    let found: Option<(String, String, String, String)> = sqlx::query_as(
        // Scoped the same way, and for the same two reasons, as
        // `ACCOUNT_COLUMNS` above: the subquery is not unique across
        // organisations, and a scalar subquery that finds two rows raises
        // rather than picking one. Bound here rather than correlated because
        // this one already has the organisation in hand.
        "SELECT a.id, a.name, a.credential_key, \
                COALESCE((SELECT sec.owner FROM secrets sec \
                           WHERE sec.org_id = $2 AND sec.scope = 'agent' \
                             AND sec.name = a.credential_key), \
                         a.user_id) \
           FROM agent_accounts a \
           JOIN sessions s ON s.agent_account_id = a.id \
          WHERE s.id = $1 AND s.org_id = $2 AND a.org_id = $2",
    )
    .bind(session_id)
    .bind(scoped.org_id())
    .fetch_optional(scoped.pool())
    .await?;
    let Some((id, name, credential_key, owner)) = found else {
        return Ok(());
    };

    // The worker cannot tell a rotation from the credential it was lent — the
    // agent refreshes within seconds of starting, before anything out there has
    // looked once. So it reports what it sees and this decides, which it can,
    // because this is the side that knows what was lent.
    let key = vault::Key::of(scoped.org(), vault::AGENT, &credential_key, &owner);
    let held = vault
        .get(key, "checking whether a credential really changed")
        .await?;
    if held.as_deref().map(String::as_str) == Some(bundle) {
        return Ok(());
    }

    let mut tx = scoped.pool().begin().await?;
    vault
        .put_in(
            tx.tx(),
            key,
            bundle,
            &format!("{name} refreshed its own credential"),
        )
        .await?;
    // The revision is what tells a running session its credential changed
    // underneath it, which is exactly what just happened.
    sqlx::query("UPDATE agent_accounts SET revision = revision + 1 WHERE id = $1 AND org_id = $2")
        .bind(&id)
        .bind(scoped.org_id())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(account = %name, "re-vaulted a rotated agent credential");
    Ok(())
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAccount {
    pub name: Option<String>,
    pub is_default: Option<bool>,
    pub enabled: Option<bool>,
    pub secret: Option<String>,
}
#[utoipa::path(put, path="/api/v1/agent-accounts/{id}", tag="accounts", params(("id"=String,Path)), request_body=UpdateAccount, responses((status=200,body=Account)))]
pub(super) async fn update_account(
    State(state): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<UpdateAccount>,
) -> ApiResult<Json<Account>> {
    let owner = owner(&p)?;
    let a = mine(&state.db, owner, &id).await?;
    if let Some(secret) = req.secret.as_deref() {
        if a.kind == "Codex" && a.mode == "Subscription" {
            return Err(invalid("use device sign-in to reconnect this account"));
        }
        if secret.trim().is_empty() {
            return Err(invalid("paste a credential"));
        }
        connect(
            &state.db,
            &state.vault,
            acting_in(&p)?,
            owner,
            &id,
            secret.trim(),
        )
        .await?;
    }
    let label = req.name.as_deref().map(name).transpose()?;
    if req.is_default == Some(true) && (a.state != "connected" || !req.enabled.unwrap_or(a.enabled))
    {
        return Err(invalid(
            "connect and enable this account before making it the default",
        ));
    }
    let scoped = state.db.scoped().await?;
    let mut tx = scoped.pool().begin().await?;
    sqlx::query("SELECT id FROM users WHERE id=$1 AND org_id=$2 FOR UPDATE")
        .bind(owner)
        .bind(scoped.org_id())
        .fetch_one(&mut *tx)
        .await?;
    if req.is_default == Some(true) {
        sqlx::query(
            "UPDATE agent_accounts SET is_default=false \
              WHERE user_id=$1 AND kind=$2 AND org_id=$3",
        )
        .bind(owner)
        .bind(&a.kind)
        .bind(scoped.org_id())
        .execute(&mut *tx)
        .await?;
    }
    if req.enabled == Some(false) && a.is_default && req.is_default != Some(false) {
        return Err(invalid(
            "choose another default account before disabling this one",
        ));
    }
    let updated = sqlx::query("UPDATE agent_accounts SET name=COALESCE($2,name),is_default=COALESCE($3,is_default),enabled=COALESCE($4,enabled) WHERE id=$1 AND org_id=$5")
        .bind(&id).bind(label).bind(req.is_default).bind(req.enabled).bind(scoped.org_id()).execute(&mut *tx).await;
    if let Err(e) = updated {
        if e.as_database_error()
            .is_some_and(|e| e.is_unique_violation())
        {
            return Err(invalid("an account with that name already exists"));
        }
        return Err(e.into());
    }
    tx.commit().await?;
    Ok(Json(mine(&state.db, owner, &id).await?))
}

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    pub scope: String,
    pub status: String,
    pub resets_at: Option<i64>,
    pub used_percent: Option<f32>,
    /// When this was last heard, which is the only thing that makes the rest of
    /// it readable.
    ///
    /// A limit is **observed, not authoritative**: it is recorded from what an
    /// agent volunteered mid-session, so headroom on a subscription nothing has
    /// run on for a week is a week old. A percentage without its age buys worse
    /// decisions than no percentage at all. Both queries already selected the
    /// column and threw it away.
    pub observed_at: chrono::DateTime<chrono::Utc>,
}
#[derive(Serialize, ToSchema, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Switch {
    pub to_account_id: String,
    pub next_session_id: Option<String>,
    pub state: String,
    pub detail: Option<String>,
    pub after_line: i64,
}
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionAccount {
    pub account: Option<Account>,
    pub limits: Vec<Limit>,
    pub switches: Vec<Switch>,
}

#[utoipa::path(get, path="/api/v1/sessions/{id}/account", tag="accounts", params(("id"=String,Path)), responses((status=200,body=SessionAccount)))]
pub(super) async fn session_account(
    State(state): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<SessionAccount>> {
    let owner = owner(&p)?;
    let id = SessionId::from_stored(id);
    let _session = state
        .db
        .session_of(owner, &id)
        .await?
        .ok_or_else(|| ApiError::not_found("session"))?;
    let account = selected(&state.db, owner, &id).await?;
    let scoped = state.db.scoped().await?;
    let switches = sqlx::query_as::<_, Switch>(
        "SELECT * FROM agent_account_switches WHERE session_id=$1 AND org_id=$2 ORDER BY id",
    )
    .bind(id.as_str())
    .bind(scoped.org_id())
    .fetch_all(scoped.pool())
    .await?;
    let limits = match &account {
        Some(account) => limits_of(&state.db, &account.id).await?,
        None => Vec::new(),
    };
    Ok(Json(SessionAccount {
        account,
        limits,
        switches,
    }))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SwitchAccount {
    pub account_id: String,
    #[serde(default)]
    pub accept_permission_change: bool,
}
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SwitchedAccount {
    pub session_id: String,
}
#[utoipa::path(post, path="/api/v1/sessions/{id}/account", tag="accounts", params(("id"=String,Path)), request_body=SwitchAccount, responses((status=200,body=SwitchedAccount)))]
pub(super) async fn switch_account(
    State(state): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<SwitchAccount>,
) -> ApiResult<Json<SwitchedAccount>> {
    let owner = owner(&p)?.to_string();
    let org = acting_in(&p)?.clone();
    switch_for(&state, &org, &owner, SessionId::from_stored(id), req).await
}

/// Move a conversation onto another account, whatever it is in the middle of.
///
/// **A turn in flight is not a refusal, and neither is an unanswered
/// approval.** Both used to be, and both refusals landed hardest on the one
/// case this exists for: an account that has just hit its limit. That turn
/// cannot finish and that question cannot be answered — answering it spends
/// the allowance which has just run out — so "stop the current turn before
/// switching accounts" and "answer the pending approval or question before
/// switching accounts" asked for two things nobody could do, and the only way
/// out of the workspace was to wait for the reset.
///
/// Neither was ever needed. The switch stops the agent itself, in
/// `continue_with_account`, before it relaunches on the account chosen here —
/// so the turn is ended and the questions are voided by the thing being asked
/// for, rather than being made somebody's prerequisite for asking.
pub(crate) async fn switch_for(
    state: &AppState,
    org: &crate::org::Org,
    owner: &str,
    id: SessionId,
    req: SwitchAccount,
) -> ApiResult<Json<SwitchedAccount>> {
    let session = state
        .db
        .session_to_work_in(owner, &id)
        .await?
        .ok_or_else(|| ApiError::not_found("session"))?;
    if session.forgotten_at.is_some() {
        return Err(invalid("this workspace has been removed"));
    }
    let target = usable(&state.db, owner, &req.account_id).await?;
    let kind = Agent::from_name(&target.kind).ok_or_else(|| invalid("unknown agent"))?;
    validate(state, org, owner, &target.id, kind).await?;
    if kind != session.agent && !req.accept_permission_change {
        return Err(invalid(
            "confirm the destination agent’s default permissions before handing off",
        ));
    }
    if !state
        .db
        .presence()
        .await?
        .iter()
        .any(|p| p.host == session.host_id && p.found.kind == kind && p.found.installed)
    {
        return Err(invalid("install this agent on the workspace's host first"));
    }
    if session.status == ft_core::SessionStatus::Ended {
        return Err(invalid("this workspace has ended"));
    }
    let scoped = state.db.scoped().await?;
    let already_handed_off: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM agent_account_switches WHERE session_id=$1 AND org_id=$2 AND next_session_id IS NOT NULL AND state='continued')")
        .bind(id.as_str()).bind(scoped.org_id()).fetch_one(scoped.pool()).await?;
    if already_handed_off {
        return Err(invalid(
            "this task was already handed off; open its continuation",
        ));
    }
    let source = selected(&state.db, owner, &id).await?;
    if source.as_ref().is_some_and(|a| a.id == target.id) {
        return Err(invalid("this task already uses that account"));
    }
    let line = state.db.last_agent_line(&id).await?;
    let switch = claim(
        &state.db,
        &id,
        source.as_ref().map(|a| a.id.as_str()),
        &target.id,
        line,
    )
    .await?;
    let result =
        super::sessions::continue_with_account(state, org, owner, &session, &target.id, kind).await;
    match result {
        Ok(next) => {
            let detail = format!(
                "Switched from {} to {} · {}",
                source
                    .as_ref()
                    .map(|a| a.name.as_str())
                    .unwrap_or("host account"),
                kind.label(),
                target.name
            );
            sqlx::query("UPDATE agent_account_switches SET state='continued',next_session_id=$2,detail=$3 WHERE id=$1 AND org_id=$4")
                .bind(switch).bind(if next==id {None} else {Some(next.as_str())}).bind(detail).bind(scoped.org_id()).execute(scoped.pool()).await?;
            Ok(Json(SwitchedAccount {
                session_id: next.to_string(),
            }))
        }
        Err(e) => {
            sqlx::query("UPDATE agent_account_switches SET state='failed',detail='The switch did not finish. Your workspace is preserved; retry when the host is ready.' WHERE id=$1 AND org_id=$2").bind(switch).bind(scoped.org_id()).execute(scoped.pool()).await?;
            Err(e)
        }
    }
}

/// Take the switch, or say the task moved out from under it.
///
/// The row is the lock: `one_account_switch_at_a_time` is a unique index over
/// the sessions with one `switching`, so a second attempt collides rather than
/// starting a second hand-off. What it insists on about the session is only
/// that it still names the account being switched away from, and that it is
/// not the one state nothing follows. The status it is *in* is not a condition
/// — a turn in flight and an unanswered question are both things the switch
/// itself ends, and a session that has run its account out of allowance is
/// usually sitting in one of them.
async fn claim(
    db: &crate::db::Db,
    id: &SessionId,
    from: Option<&str>,
    to: &str,
    after_line: i64,
) -> Result<i64, ApiError> {
    // One hop to the organisation now that `sessions` carries one. It took
    // two — `sessions JOIN users` — because the column did not exist; the row
    // written is the same either way, and `s.org_id` is where `u.org_id` was
    // copied from by the backfill in `20261204120000`.
    let scoped = db.scoped().await?;
    sqlx::query_scalar("INSERT INTO agent_account_switches(session_id,org_id,from_account_id,to_account_id,after_line) SELECT s.id,s.org_id,$2,$3,$4 FROM sessions s WHERE s.id=$1 AND s.org_id=$5 AND s.status<>'Ended' AND s.agent_account_id IS NOT DISTINCT FROM $2 RETURNING id")
        .bind(id.as_str()).bind(from).bind(to).bind(after_line).bind(scoped.org_id()).fetch_optional(scoped.pool()).await
        .map_err(|e| if e.as_database_error().is_some_and(|e| e.is_unique_violation()) { invalid("an account switch is already in progress") } else {e.into()})?
        .ok_or_else(|| invalid("the task changed while selecting an account; refresh and try again"))
}

/// Called when the worker publishes a fresh line, even with no browser open.
pub(crate) async fn record_limits(
    db: &crate::db::Db,
    id: &SessionId,
    line: &str,
) -> anyhow::Result<()> {
    let value: serde_json::Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(_) => return Ok(()),
    };
    let scoped = db.scoped().await?;
    let claude = value.get("type").and_then(|v| v.as_str());
    let codex = value.get("method").and_then(|v| v.as_str());
    let successful = (claude == Some("result") && value["subtype"] == "success")
        || (codex == Some("turn/completed") && value["params"]["turn"]["status"] == "completed");
    if successful {
        sqlx::query("UPDATE agent_account_limits SET status='allowed',observed_at=now() WHERE scope='account' AND org_id=$2 AND account_id=(SELECT agent_account_id FROM sessions WHERE id=$1 AND org_id=$2)")
            .bind(id.as_str()).bind(scoped.org_id()).execute(scoped.pool()).await?;
    }
    if !matches!(claude, Some("rate_limit_event" | "error"))
        && !matches!(
            codex,
            Some("account/rateLimits/updated" | "error" | "turn/completed")
        )
    {
        return Ok(());
    }
    let Some((agent, _)) = db.session_agent(id).await? else {
        return Ok(());
    };
    let mut reader = ft_core::normalise::Reader::for_agent(agent);
    for event in reader.push(line) {
        if let TurnEvent::Limited {
            window,
            status,
            resets_at,
            used_percent,
        } = event
        {
            sqlx::query("INSERT INTO agent_account_limits(account_id,org_id,scope,status,resets_at,used_percent) SELECT a.id,a.org_id,$2,$3,$4,$5 FROM sessions s JOIN agent_accounts a ON a.id=s.agent_account_id WHERE s.id=$1 AND s.org_id=$6 AND a.org_id=$6 ON CONFLICT(account_id,scope) DO UPDATE SET status=excluded.status,resets_at=excluded.resets_at,used_percent=excluded.used_percent,observed_at=now()")
                .bind(id.as_str()).bind(window).bind(status).bind(resets_at).bind(used_percent.map(f64::from)).bind(scoped.org_id()).execute(scoped.pool()).await?;
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize, ToSchema, Default)]
#[serde(rename_all = "camelCase")]
pub struct Fallback {
    pub enabled: bool,
    pub account_ids: Vec<String>,
}
#[utoipa::path(get, path="/api/v1/sessions/{id}/fallback", tag="accounts", params(("id"=String,Path)), responses((status=200,body=Fallback)))]
pub(super) async fn get_fallback(
    State(state): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Fallback>> {
    state
        .db
        .session_of(owner(&p)?, &SessionId::from_stored(id.clone()))
        .await?
        .ok_or_else(|| ApiError::not_found("session"))?;
    let scoped = state.db.scoped().await?;
    let row: Option<(bool, serde_json::Value)> = sqlx::query_as(
        "SELECT enabled,account_ids FROM agent_fallbacks WHERE session_id=$1 AND org_id=$2",
    )
    .bind(id)
    .bind(scoped.org_id())
    .fetch_optional(scoped.pool())
    .await?;
    Ok(Json(match row {
        Some((enabled, ids)) => Fallback {
            enabled,
            account_ids: serde_json::from_value(ids).unwrap_or_default(),
        },
        None => Fallback::default(),
    }))
}
#[utoipa::path(put, path="/api/v1/sessions/{id}/fallback", tag="accounts", params(("id"=String,Path)), request_body=Fallback, responses((status=200,body=Fallback)))]
pub(super) async fn set_fallback(
    State(state): State<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<Fallback>,
) -> ApiResult<Json<Fallback>> {
    let owner = owner(&p)?;
    state
        .db
        .session_to_work_in(owner, &SessionId::from_stored(id.clone()))
        .await?
        .ok_or_else(|| ApiError::not_found("session"))?;
    if req.account_ids.len() > 10 || (req.enabled && req.account_ids.is_empty()) {
        return Err(invalid("choose between one and ten fallback accounts"));
    }
    let mut seen = std::collections::HashSet::new();
    for account in &req.account_ids {
        if !seen.insert(account) {
            return Err(invalid("each fallback account can only appear once"));
        }
        let a = usable(&state.db, owner, account).await?;
        let kind = Agent::from_name(&a.kind).ok_or_else(|| invalid("unknown agent"))?;
        if req.enabled {
            validate(&state, acting_in(&p)?, owner, account, kind).await?;
        }
    }
    let scoped = state.db.scoped().await?;
    // One hop, for `claim`'s reason: `sessions` carries the organisation now,
    // so the join through `users` that this used to need is gone.
    sqlx::query("INSERT INTO agent_fallbacks(session_id,org_id,enabled,account_ids) SELECT s.id,s.org_id,$2,$3 FROM sessions s WHERE s.id=$1 AND s.org_id=$4 ON CONFLICT(session_id) DO UPDATE SET enabled=excluded.enabled,account_ids=excluded.account_ids,updated_at=now()")
        .bind(id).bind(req.enabled).bind(serde_json::json!(req.account_ids)).bind(scoped.org_id()).execute(scoped.pool()).await?;
    Ok(Json(req))
}

/// Runs without a browser. Only explicit quota rejection can spend an explicitly
/// selected fallback; percentages, auth failures and throttling never trigger it.
///
/// An unanswered question does not hold this up either — it used to, which left
/// the sessions that most needed recovering as the ones it skipped. The agent
/// that asked is stopped and relaunched on the next account, and the
/// continuation it is handed tells it to ask again for anything still pending.
pub(crate) async fn watch_fallbacks(state: AppState) {
    let mut interval = tokio::time::interval(std::time::Duration::from_secs(5));
    loop {
        interval.tick().await;
        if let Err(e) = fallback_tick(&state).await {
            tracing::warn!("checking account fallbacks: {e:#}");
        }
    }
}
async fn fallback_tick(state: &AppState) -> anyhow::Result<()> {
    // **Scoped, and the consequence is written down.** Everything this loop
    // then does — `selected`, `switch_for`, `usable` — runs in the
    // organisation resolved here, so a row from another one would be read as
    // absent and the sweep would respond by switching that tenant's fallback
    // off. Taking only this organisation's rows is the honest version of the
    // same limit: today the installation has one organisation and this is
    // every row, and a sweep that visits each organisation in turn is a
    // change that belongs with the rest of the background work, not hidden
    // inside a tick.
    let scoped = state.db.scoped().await?;
    let rows: Vec<(String,String,serde_json::Value)> = sqlx::query_as("SELECT s.id,s.user_id,f.account_ids FROM agent_fallbacks f JOIN sessions s ON s.id=f.session_id WHERE f.org_id=$1 AND s.org_id=$1 AND f.enabled AND s.status IN ('HandedBack','Failed') AND EXISTS(SELECT 1 FROM agent_account_limits l WHERE l.account_id=s.agent_account_id AND l.org_id=$1 AND l.status IN ('blocked','rejected') AND (l.resets_at IS NULL OR l.resets_at > extract(epoch from now()))) AND NOT EXISTS(SELECT 1 FROM agent_account_switches x WHERE x.session_id=s.id AND x.org_id=$1 AND (x.state='switching' OR x.next_session_id IS NOT NULL))")
        .bind(scoped.org_id()).fetch_all(scoped.pool()).await?;
    for (session, owner, ids) in rows {
        let id = SessionId::from_stored(session.clone());
        let current = selected(&state.db, &owner, &id).await?;
        let ids: Vec<String> = serde_json::from_value(ids)?;
        let tried: Vec<String> = sqlx::query_scalar("SELECT DISTINCT used.account_id FROM agent_account_switches x JOIN agent_fallbacks f ON f.session_id=x.session_id AND f.org_id=x.org_id CROSS JOIN LATERAL unnest(ARRAY[x.from_account_id,x.to_account_id]) AS used(account_id) WHERE x.session_id=$1 AND x.org_id=$2 AND x.created_at>=f.updated_at AND used.account_id IS NOT NULL")
            .bind(&session).bind(scoped.org_id()).fetch_all(scoped.pool()).await?;
        let target = ids
            .iter()
            .find(|a| !tried.contains(a) && current.as_ref().is_none_or(|c| &c.id != *a));
        let Some(target) = target else {
            continue;
        };
        match switch_for(
            state,
            scoped.org(),
            &owner,
            id,
            SwitchAccount {
                account_id: target.clone(),
                accept_permission_change: true,
            },
        )
        .await
        {
            Ok(Json(next)) if next.session_id != session => {
                // Carry only the untried remainder across an agent handoff.
                let remainder: Vec<_> = ids
                    .iter()
                    .filter(|a| {
                        *a != target
                            && !tried.contains(a)
                            && current.as_ref().is_none_or(|c| &c.id != *a)
                    })
                    .collect();
                sqlx::query("INSERT INTO agent_fallbacks(session_id,org_id,enabled,account_ids) SELECT s.id,s.org_id,$2,$3 FROM sessions s WHERE s.id=$1 AND s.org_id=$4 ON CONFLICT(session_id) DO NOTHING")
                    .bind(next.session_id).bind(!remainder.is_empty()).bind(serde_json::json!(remainder)).bind(scoped.org_id()).execute(scoped.pool()).await?;
                sqlx::query(
                    "UPDATE agent_fallbacks SET enabled=false WHERE session_id=$1 AND org_id=$2",
                )
                .bind(&session)
                .bind(scoped.org_id())
                .execute(scoped.pool())
                .await?;
            }
            Ok(_) => (),
            Err(e) => {
                tracing::warn!(session=%session,"automatic account switch paused: {:?}",e.code);
                sqlx::query(
                    "UPDATE agent_fallbacks SET enabled=false WHERE session_id=$1 AND org_id=$2",
                )
                .bind(&session)
                .bind(scoped.org_id())
                .execute(scoped.pool())
                .await?;
            }
        }
    }
    Ok(())
}

pub(super) async fn ensure_not_switching(
    db: &crate::db::Db,
    id: &SessionId,
) -> Result<(), ApiError> {
    let scoped = db.scoped().await?;
    let changing:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM agent_account_switches WHERE session_id=$1 AND org_id=$2 AND state='switching')")
        .bind(id.as_str()).bind(scoped.org_id()).fetch_one(scoped.pool()).await?;
    if changing {
        return Err(invalid("wait for the account switch to finish"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// The organisation the test database was set up with.
    ///
    /// Read rather than invented: these tests write rows against real users,
    /// so the organisation has to be the one those users are in.
    async fn org(db: &crate::db::Db) -> crate::org::Org {
        crate::org::of_installation(db.pool()).await.unwrap()
    }
    use super::*;
    use crate::db::Db;
    async fn account(db: &Db, owner: &str, id: &str, label: &str) {
        sqlx::query("INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,path) SELECT $1,u.id,u.org_id,'ClaudeCode',$3,'Subscription',$1,'pending',('u.' || (SELECT slug FROM principals WHERE id=$2) || '.' || $1)::ltree FROM users u WHERE u.id=$2")
            .bind(id).bind(owner).bind(label).execute(db.pool()).await.unwrap();
    }
    async fn session(db: &Db, owner: &str) -> SessionId {
        let host = db.ensure_test_host("test", owner).await.unwrap();
        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            owner,
            None,
            "task",
            "do the task",
            None,
            None,
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();
        id
    }
    async fn status(db: &Db, id: &SessionId, status: &str) {
        sqlx::query("UPDATE sessions SET status=$2 WHERE id=$1")
            .bind(id.as_str())
            .bind(status)
            .execute(db.pool())
            .await
            .unwrap();
    }
    async fn running_on(db: &Db, id: &SessionId, account: &str) {
        sqlx::query("UPDATE sessions SET agent_account_id=$2 WHERE id=$1")
            .bind(id.as_str())
            .bind(account)
            .execute(db.pool())
            .await
            .unwrap();
    }

    /// An exhausted account is usually holding the very things that used to be
    /// demanded first — a turn that cannot finish, a question that cannot be
    /// answered — so a switch that waited for them waited for the reset.
    #[tokio::test]
    async fn a_switch_is_taken_from_every_state_a_conversation_can_be_in() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        account(&db, &owner, "spent", "Personal").await;
        account(&db, &owner, "spare", "Startup plan").await;
        for state in [
            "Working",
            "Starting",
            "NeedsYou",
            "HandedBack",
            "Failed",
            "Ready",
        ] {
            let id = session(&db, &owner).await;
            running_on(&db, &id, "spent").await;
            status(&db, &id, state).await;
            assert!(
                claim(&db, &id, Some("spent"), "spare", 0).await.is_ok(),
                "a session that is {state} must be able to leave the account it ran out of"
            );
        }
    }

    #[tokio::test]
    async fn a_switch_is_refused_once_the_workspace_is_gone_or_the_account_moved() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        account(&db, &owner, "spent", "Personal").await;
        account(&db, &owner, "spare", "Startup plan").await;
        account(&db, &owner, "third", "Someone else").await;

        // Nothing follows Ended: there is no workspace left to continue in.
        let ended = session(&db, &owner).await;
        running_on(&db, &ended, "spent").await;
        status(&db, &ended, "Ended").await;
        assert!(claim(&db, &ended, Some("spent"), "spare", 0).await.is_err());

        // What the claim is actually racing: something else moved the session
        // onto another account while this one was being chosen.
        let moved = session(&db, &owner).await;
        running_on(&db, &moved, "third").await;
        status(&db, &moved, "Working").await;
        assert!(claim(&db, &moved, Some("spent"), "spare", 0).await.is_err());

        // And one at a time, which is the index's job rather than a status's.
        let busy = session(&db, &owner).await;
        running_on(&db, &busy, "spent").await;
        status(&db, &busy, "Working").await;
        claim(&db, &busy, Some("spent"), "spare", 0).await.unwrap();
        let again = claim(&db, &busy, Some("spent"), "third", 0).await;
        assert_eq!(
            again.unwrap_err().message,
            "an account switch is already in progress"
        );
    }

    #[tokio::test]
    async fn account_selection_is_pinned_and_owner_scoped() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let vault = vault::Vault::new(db.pool().clone(), vault::crypto::RootKey::generate());
        account(&db, &owner, "first", "Team").await;
        connect(&db, &vault, &org(&db).await, &owner, "first", "team-token")
            .await
            .unwrap();
        let first = session(&db, &owner).await;
        account(&db, &owner, "second", "Personal").await;
        connect(
            &db,
            &vault,
            &org(&db).await,
            &owner,
            "second",
            "personal-token",
        )
        .await
        .unwrap();
        sqlx::query("UPDATE agent_accounts SET is_default=false WHERE id='first'")
            .execute(db.pool())
            .await
            .unwrap();
        sqlx::query("UPDATE agent_accounts SET is_default=true WHERE id='second'")
            .execute(db.pool())
            .await
            .unwrap();
        let second = session(&db, &owner).await;
        assert_eq!(
            selected(&db, &owner, &first).await.unwrap().unwrap().id,
            "first"
        );
        assert_eq!(
            selected(&db, &owner, &second).await.unwrap().unwrap().id,
            "second"
        );
        assert!(mine(&db, "another-user", "first").await.is_err());
        assert!(
            usable(&db, "another-user", "first").await.is_err(),
            "nor may somebody it was never lent to run on it"
        );
        assert!(selected(&db, "another-user", &first)
            .await
            .unwrap()
            .is_none());
        let first_env = super::super::agents::agent_credential(
            &db,
            &vault,
            &org(&db).await,
            Agent::ClaudeCode,
            &owner,
            &first,
            "test",
        )
        .await
        .unwrap();
        let second_env = super::super::agents::agent_credential(
            &db,
            &vault,
            &org(&db).await,
            Agent::ClaudeCode,
            &owner,
            &second,
            "test",
        )
        .await
        .unwrap();
        assert_eq!(first_env[0].1 .0, "team-token");
        assert_eq!(second_env[0].1 .0, "personal-token");
        let public = serde_json::to_string(&mine(&db, &owner, "first").await.unwrap()).unwrap();
        assert!(!public.contains("credentialKey"));
        assert!(!public.contains("team-token"));
    }
    #[tokio::test]
    async fn duplicate_credentials_do_not_replace_the_original() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let vault = vault::Vault::new(db.pool().clone(), vault::crypto::RootKey::generate());
        account(&db, &owner, "a", "Team").await;
        account(&db, &owner, "b", "Personal").await;
        connect(&db, &vault, &org(&db).await, &owner, "a", "one-token")
            .await
            .unwrap();
        assert!(
            connect(&db, &vault, &org(&db).await, &owner, "b", "one-token")
                .await
                .is_err()
        );
        assert!(!vault
            .holds(Key::of(&org(&db).await, vault::AGENT, "b", &owner))
            .await
            .unwrap());
        assert_eq!(mine(&db, &owner, "a").await.unwrap().revision, 1);
    }
    #[tokio::test]
    async fn migration_preserves_credentials_sessions_and_host_local_auth() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        // Reconstruct the immediately preceding schema, then apply the exact
        // upgrade SQL to real existing users, encrypted secrets and sessions.
        // DDL, so it runs as the owner: the constrained role owns none of
        // these tables.
        sqlx::raw_sql("DROP TABLE agent_fallbacks; DROP TABLE agent_account_limits; DROP TABLE agent_account_switches; DROP TRIGGER pin_agent_account ON sessions; DROP FUNCTION pin_agent_account(); ALTER TABLE sessions DROP COLUMN agent_account_id; ALTER TABLE roles DROP COLUMN agent_account_id; DROP TABLE agent_accounts;")
            .execute(&db.pool().unguarded()).await.unwrap();
        db.set_agent_mode(&owner, Agent::ClaudeCode, AgentMode::Subscription, true)
            .await
            .unwrap();
        db.set_agent_mode(&owner, Agent::Codex, AgentMode::Subscription, true)
            .await
            .unwrap();
        let vault = vault::Vault::new(db.pool().clone(), vault::crypto::RootKey::generate());
        vault
            .put(
                Key::of(&org(&db).await, vault::AGENT, "ClaudeCode", &owner),
                "existing-token",
                "test setup",
            )
            .await
            .unwrap();
        let id = session(&db, &owner).await;
        let ciphertext: Vec<u8> =
            sqlx::query_scalar("SELECT ciphertext FROM secrets WHERE org_id=$1 AND owner=$2")
                .bind(org(&db).await.as_str())
                .bind(&owner)
                .fetch_one(db.pool())
                .await
                .unwrap();
        sqlx::raw_sql(include_str!(
            "../../../../migrations/server/20260910130000_agent_accounts.sql"
        ))
        .execute(&db.pool().unguarded())
        .await
        .unwrap();
        // `agent_accounts` has just been rebuilt from the migration that created
        // it, so the columns later ones add went with it: the `path` from
        // `20260929120000_people_teams_and_paths.sql` and the `org_id` from
        // `20261203120000_agents_and_workspaces_org.sql`. Put them back, the
        // way those migrations do, or every read below is about a column that
        // is missing rather than about anything this test came to check.
        //
        // The four satellite tables were recreated empty a moment ago, so
        // their `org_id` goes on with `NOT NULL` and nothing to backfill.
        sqlx::raw_sql(
            // The ids this migration invents are `legacy:<user>:<kind>`, and a
            // colon is not a label — which is exactly why a path is slugged
            // rather than assembled from whatever a row happens to hold.
            "ALTER TABLE agent_accounts ADD COLUMN path ltree; \
             UPDATE agent_accounts a SET path = ('u.' || u.slug || '.' || \
                 trim(both '_' from regexp_replace(lower(a.name || '_' || a.id), \
                                                   '[^a-z0-9]+', '_', 'g')))::ltree \
               FROM principals u WHERE u.id = a.user_id; \
             ALTER TABLE agent_accounts ADD COLUMN org_id text; \
             UPDATE agent_accounts a SET org_id = u.org_id \
               FROM users u WHERE u.id = a.user_id; \
             ALTER TABLE agent_accounts ALTER COLUMN org_id SET NOT NULL; \
             ALTER TABLE agent_account_limits   ADD COLUMN org_id text NOT NULL; \
             ALTER TABLE agent_account_switches ADD COLUMN org_id text NOT NULL; \
             ALTER TABLE agent_fallbacks        ADD COLUMN org_id text NOT NULL;",
        )
        .execute(&db.pool().unguarded())
        .await
        .unwrap();
        let migrated = selected(&db, &owner, &id).await.unwrap().unwrap();
        assert_eq!(migrated.name, "Default account");
        assert_eq!(migrated.credential_key, "ClaudeCode");
        assert!(migrated.credential_set);
        let after: Vec<u8> =
            sqlx::query_scalar("SELECT ciphertext FROM secrets WHERE org_id=$1 AND owner=$2")
                .bind(org(&db).await.as_str())
                .bind(&owner)
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(
            ciphertext, after,
            "migration must not rewrite encrypted credentials"
        );
        assert_eq!(
            vault
                .get(
                    Key::of(&org(&db).await, vault::AGENT, "ClaudeCode", &owner),
                    "after upgrade"
                )
                .await
                .unwrap()
                .unwrap()
                .as_str(),
            "existing-token"
        );
        let host_local = default_account(&db, &owner, Agent::Codex)
            .await
            .unwrap()
            .unwrap();
        assert!(!host_local.credential_set);
        assert_eq!(
            db.session(&id).await.unwrap().unwrap().prompt,
            "do the task"
        );
    }
    #[tokio::test]
    async fn independent_quota_windows_do_not_overwrite_each_other() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        account(&db, &owner, "a", "Team").await;
        sqlx::query("UPDATE agent_accounts SET is_default=true,state='connected' WHERE id='a'")
            .execute(db.pool())
            .await
            .unwrap();
        let id = session(&db, &owner).await;
        record_limits(&db,&id,r#"{"type":"rate_limit_event","rate_limit_info":{"rateLimitType":"five_hour","status":"rejected","resetsAt":9999999999}}"#).await.unwrap();
        record_limits(&db,&id,r#"{"type":"rate_limit_event","rate_limit_info":{"rateLimitType":"seven_day","status":"allowed"}}"#).await.unwrap();
        let rows: Vec<Limit> =
            sqlx::query_as("SELECT * FROM agent_account_limits WHERE account_id='a'")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows
            .iter()
            .any(|l| l.scope == "five_hour" && l.status == "rejected"));
    }
}
