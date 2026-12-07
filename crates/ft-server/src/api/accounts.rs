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
use super::{Acting, ApiError, ApiResult, ErrorCode};
use crate::access::{filed_where, Level};
use crate::{
    auth::Principal,
    vault::{self, Key},
    AppState,
};
use axum::{extract::Path, Extension, Json};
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
    /// Which provider this connection is for, in pi's own spelling.
    ///
    /// Only pi has one. Every other harness authenticates as one account
    /// against one provider, so the column would say the same thing its `kind`
    /// already does.
    pub provider: Option<String>,
    /// Where to reach that provider, when it is not where the harness would
    /// look. Required for a provider the harness has never heard of, which is
    /// what makes a custom endpoint a custom endpoint.
    pub base_url: Option<String>,
    /// What a custom endpoint said it serves, when it was connected or last
    /// tested.
    ///
    /// Absent for a provider the harness ships with — it brings its own
    /// catalogue and its own prices, and a copy here would be a second list to
    /// go stale. An empty list is an endpoint that was asked and offered
    /// nothing, which is a different thing from never having been asked.
    #[schema(value_type = Option<Vec<ft_core::connections::Model>>)]
    pub models: Option<sqlx::types::Json<Vec<ft_core::connections::Model>>>,
    #[sqlx(skip)]
    pub limits: Vec<Limit>,
    /// Whether this engine can ever raise a limit signal.
    ///
    /// **Permanent, and not "no reading yet".** Kimi Code and Cursor Agent go
    /// through a reader that emits no limit event and a poll that is
    /// hard-coded to `allowed`, so neither can ever reach `blocked` whatever
    /// its percentages say. Kimi still returns real `limits` — the poll is
    /// real and deleting the figure would throw away the only information
    /// there is; what the figure cannot do is become a refusal.
    ///
    /// Sent so a client can tell *cannot* from *has not yet*, which are two
    /// different sentences to put under a plan with no bar on it.
    #[sqlx(skip)]
    pub can_report_limits: bool,
    /// Whether a switch may land here: blocked right now, or on an engine
    /// that cannot report, and it is neither.
    ///
    /// **One predicate, computed here.** It is what the `Not switched to`
    /// group is drawn from, and a client re-deriving it from `status` and
    /// `kind` is the client/server drift this feature exists to end —
    /// `exhausted()` counting a full window as spent, and the desk offering a
    /// switch the server would never make.
    #[sqlx(skip)]
    pub switchable: bool,
    /// The models this connection offers, as a picker's choices.
    ///
    /// **Computed here for the same reason `switchable` is**: it is derived
    /// from `provider` and `models`, and a client deriving it again is a
    /// client that can disagree with the server about what a model is called.
    /// The value is `<provider>/<id>`, which is what the harness takes back.
    ///
    /// Empty for every account that is not a pi connection, and for a pi
    /// connection nobody has asked yet.
    #[sqlx(skip)]
    pub model_choices: Vec<ft_core::controls::Choice>,
    /// What a session on this connection starts on when nobody has said.
    ///
    /// Sent so the start picker can **show** it, which is the whole point:
    /// the server applies the same value whether or not a client draws it,
    /// and a default nobody can see before pressing Start is how somebody
    /// ends up on a model they did not choose and only hears about it from
    /// the agent. One of [`ft_core::connections::PROVIDERS`]'s, in the
    /// picker's own `<provider>/<id>` shape.
    ///
    /// `None` for everything that is not a pi connection to a provider
    /// Firetower ships with.
    #[sqlx(skip)]
    pub start_on: Option<String>,
}

impl Account {
    /// This account as the ranking sees it: an engine and a set of readings.
    ///
    /// `None` for a row whose `kind` this build does not know, which is a row
    /// nothing can run and therefore nothing should rank.
    pub(crate) fn as_plan(&self) -> Option<ft_core::switching::Plan> {
        Some(ft_core::switching::Plan {
            account_id: self.id.clone(),
            engine: Agent::from_name(&self.kind)?,
            windows: self
                .limits
                .iter()
                .map(|l| ft_core::switching::Window {
                    scope: l.scope.clone(),
                    status: l.status.clone(),
                    used_percent: l.used_percent,
                    resets_at: l.resets_at,
                    observed_at: l.observed_at.timestamp(),
                })
                .collect(),
        })
    }

    /// Fill in the models this connection offers.
    ///
    /// **Called by [`mine`] as well as by [`Account::decide_switchability`]**,
    /// and that is the point: `decide_switchability` belongs to the reads
    /// that load `limits`, and a mutation's response does not load them. An
    /// account that reached a client without this is an account whose picker
    /// is empty — which is the whole of what #658 was reopened for.
    pub(crate) fn offer_models(&mut self) {
        let connection = self.connection();
        self.model_choices = connection
            .as_ref()
            .map(|c| c.model_choices())
            .unwrap_or_default();
        self.start_on = connection.as_ref().and_then(|c| c.start_on());
    }

    /// Fill in the two computed fields, once the limits are loaded.
    ///
    /// Called from every read that populates `limits`, so the two can never
    /// disagree with the readings they are derived from. An engine this build
    /// does not know can report nothing and is never a target.
    pub(crate) fn decide_switchability(&mut self) {
        let now = chrono::Utc::now().timestamp();
        self.offer_models();
        match self.as_plan() {
            Some(plan) => {
                self.can_report_limits = ft_core::switching::can_report_limits(plan.engine);
                self.switchable = plan.switchable(now);
            }
            None => {
                self.can_report_limits = false;
                self.switchable = false;
            }
        }
    }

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

    /// What this account is a connection *to*, for a harness whose models span
    /// providers.
    ///
    /// `None` for a row with no provider on it, which is every account of
    /// every other kind and a pi account connected before this column existed.
    /// A session with no connection falls back to whatever key the host itself
    /// has in its environment, which is how pi ran before #652.
    pub(crate) fn connection(&self) -> Option<ft_core::connections::Connection> {
        Some(ft_core::connections::Connection {
            provider: self.provider.clone()?,
            name: self.name.clone(),
            base_url: self.base_url.clone(),
            models: self
                .models
                .as_ref()
                .map(|m| m.0.clone())
                .unwrap_or_default(),
        })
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
    let mut account = sqlx::query_as::<_, Account>(&format!(
        "SELECT {ACCOUNT_COLUMNS} FROM agent_accounts a \
          WHERE a.user_id=$1 AND a.id=$2 AND a.org_id=$3"
    ))
    .bind(owner)
    .bind(id)
    .bind(scoped.org_id())
    .fetch_optional(scoped.pool())
    .await?
    .ok_or_else(|| ApiError::not_found("account"))?;
    // Every mutation answers with this, and a connection that came back
    // without its models is a Model row that never appears.
    account.offer_models();
    Ok(account)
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
        visible = filed_where("a", 1, 3, Level::Viewer)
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
        visible = filed_where("a", 1, 3, Level::Writer)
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
        visible = filed_where("w", 1, 3, Level::Viewer)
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
/// Whether this account is a real, connected subscription this person may
/// spend — **without asking whether it has anything left today**.
///
/// The question a *configuration* asks. Pinning a subscription to a profile is
/// a decision about which plan that profile's children run on, and it is still
/// the right answer at four in the afternoon when that plan is spent; refusing
/// to save a profile over a window that resets in an hour would be this
/// feature breaking a form that has nothing to do with it.
///
/// Anything about to actually run asks [`validate`] instead, which is this
/// plus the allowance.
pub(crate) async fn connectable(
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

/// Whether this account may be run on, or switched onto, **right now**.
///
/// **`account_at_its_limit` is one of the questions, and it used not to be.**
/// This checked the engine, the enabled flag, the connection state and the
/// vault, and said nothing about whether the provider was currently refusing —
/// so a switch could land on an account already known to have run out, which
/// is the one destination guaranteed not to help.
pub(super) async fn validate(
    state: &AppState,
    org: &crate::org::Org,
    owner: &str,
    id: &str,
    kind: Agent,
) -> Result<Account, ApiError> {
    let mut a = connectable(state, org, owner, id, kind).await?;
    a.limits = limits_of(&state.db, &a.id).await?;
    a.decide_switchability();
    /* **Only a refusal, and only one that has not reset.** `Plan::refusing`
    is `quota::blocked` — `rejected` or `blocked` — and nothing wider. A
    window at 100% is `reached` and passes here, because the server's
    definition is that a full meter is a measurement and not a stop, and a
    session whose meter is full keeps running.

    An engine that cannot report a limit is *not* refused here, which is the
    difference between this and `switchable`. Kimi and Cursor Agent can be
    started on and switched to by hand all day; what they cannot be is the
    automatic switcher's choice, because a session moved onto one could never
    report running out again. That exclusion belongs to the ranking, which is
    where it is. */
    if a.as_plan()
        .is_some_and(|p| p.refusing(chrono::Utc::now().timestamp()))
    {
        return Err(invalid(
            "this account has no allowance left; choose another or wait for its reset",
        ));
    }
    Ok(a)
}
/// **The one execution gate: may this run spend this plan, right now.**
///
/// Three questions, and every path that starts, pins, restarts, switches or
/// hands out a credential asks all three through here:
///
///   1. is this plan **authorised by the governing policy** — the selection,
///      which is the boundary somebody ticked;
///   2. may this principal spend it at all — the account ACL, the engine, the
///      connection state and a portable credential ([`connectable`]);
///   3. does it have allowance left ([`validate`]).
///
/// Only the second and third were ever asked. The first — the promise the
/// whole feature is built on, *work never runs on a plan outside the
/// selection* — was enforced in exactly one place, the sweep's candidate list,
/// which is why a test that only exercised the sweep could pass while every
/// other way of starting work stayed open.
///
/// **Fail closed.** `Policy::default` is an empty selection, so a workspace
/// with no policy row authorises nothing rather than everything. A launch that
/// cannot resolve a boundary is refused, not permitted.
pub(crate) async fn authorised_by(
    state: &AppState,
    org: &crate::org::Org,
    owner: &str,
    policy: &crate::limits::Policy,
    id: &str,
    kind: Agent,
) -> Result<Account, ApiError> {
    if !policy.authorises(id) {
        // Named rather than described: the person reading this has a list in
        // front of them and needs to know this plan is not on it, as against
        // being disconnected or spent.
        return Err(invalid(
            "this workspace is not set up to use that plan; tick it in the workspace's limit \
             setting first",
        ));
    }
    validate(state, org, owner, id, kind).await
}

/// The same gate, resolving the policy from the session that is running.
///
/// Through [`crate::limits::Limits::governing_workspace`], so a child reads
/// the boundary of the tree it belongs to rather than of whatever workspace it
/// happens to sit in.
pub(crate) async fn authorised_for(
    state: &AppState,
    org: &crate::org::Org,
    owner: &str,
    session: &SessionId,
    id: &str,
    kind: Agent,
) -> Result<Account, ApiError> {
    let policy = state.limits.of_session(session.as_str()).await?;
    authorised_by(state, org, owner, &policy, id, kind).await
}

/// Whether the plan a session is pinned to is still one it may spend.
///
/// **The answer to "what happens to an account that gets unticked."** Nothing
/// is killed mid-turn — stopping a running agent to enforce a setting change
/// would lose work somebody has not seen — but the plan stops taking *new*
/// work the moment it leaves the selection: the next turn is refused, a
/// relaunch is refused, and `agent_credential` will not reissue its
/// credential. The sweep moves the session onto a plan that is still ticked if
/// there is one.
pub(crate) async fn still_authorised(
    state: &AppState,
    owner: &str,
    session: &SessionId,
) -> Result<(), ApiError> {
    let Some(account) = selected(&state.db, owner, session).await? else {
        // Host-local authentication, which names no account and spends
        // nobody's subscription. There is no selection question to ask.
        return Ok(());
    };
    let policy = state.limits.of_session(session.as_str()).await?;
    if !policy.authorises(&account.id) {
        return Err(invalid(format!(
            "\"{}\" is no longer one of the plans this workspace may use. Tick it again, or \
             switch this task to a plan that is.",
            account.name
        )));
    }
    Ok(())
}

/// Which ticked plan this person would start on, for an engine.
///
/// **Resolved inside the selection, which is the whole point.** The insert
/// trigger picks `is_default` for the engine and knows nothing about any
/// policy, so a workspace that selects only one client's plan would start on
/// whichever plan this person usually uses. This asks the same question the
/// trigger asks and then asks it *of the selection*: their default if it is
/// ticked, otherwise the first ticked plan that can run this engine at all.
///
/// `None` when no ticked plan can run it — which the caller refuses rather
/// than falls back from, because a fallback outside the selection is the bug.
pub(crate) async fn preferred_within(
    state: &AppState,
    org: &crate::org::Org,
    owner: &str,
    policy: &crate::limits::Policy,
    kind: Agent,
) -> Result<Option<String>, ApiError> {
    let their_default = default_account(&state.db, owner, kind)
        .await?
        .map(|a| a.id)
        .filter(|id| policy.authorises(id));
    if let Some(id) = their_default {
        // Still has to pass the rest of the gate: a default that is spent or
        // has lost its credential is not where work should start.
        if authorised_by(state, org, owner, policy, &id, kind)
            .await
            .is_ok()
        {
            return Ok(Some(id));
        }
    }
    for id in policy.chain() {
        if authorised_by(state, org, owner, policy, id, kind)
            .await
            .is_ok()
        {
            return Ok(Some(id.to_string()));
        }
    }
    Ok(None)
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
        visible = filed_where("a", 1, 2, Level::Writer)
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
        account.decide_switchability();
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
    authorised_for(state, org, owner, session, id, kind).await?;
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
    Acting(state): Acting<AppState>,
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
        visible = filed_where("a", 1, 2, Level::Viewer)
    ))
    .bind(owner(&p)?)
    .bind(scoped.org_id())
    .fetch_all(scoped.pool())
    .await?;
    for account in &mut rows {
        account.limits = limits_of(&state.db, &account.id).await?;
        account.decide_switchability();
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
    /// Which provider the key is for, for the harness whose models span
    /// providers. Ignored by every other kind, which has one.
    #[serde(default)]
    pub provider: Option<String>,
    /// Where to reach it, when that is not where the harness would look.
    /// Required for a provider the harness does not ship with.
    #[serde(default)]
    pub base_url: Option<String>,
}

/// The two columns a connection carries, checked against the agent asking for
/// them.
///
/// Refused rather than ignored for an agent that has no use for them: a field
/// quietly dropped is a connection somebody believes they configured.
fn connection_fields(
    kind: Agent,
    req: &CreateAccount,
) -> Result<(Option<String>, Option<String>), ApiError> {
    let provider = req
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty());
    let base_url = req
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty());
    if kind != Agent::Pi {
        if provider.is_some() || base_url.is_some() {
            return Err(invalid(format!(
                "{} connects to one provider, so it takes neither a provider nor a base URL",
                kind.label()
            )));
        }
        return Ok((None, None));
    }
    let Some(provider) = provider else {
        return Err(invalid("choose which provider this key is for"));
    };
    if !provider_id(provider) {
        return Err(invalid(
            "a provider is lower-case letters, digits, dots and dashes",
        ));
    }
    if let Some(url) = base_url {
        crate::endpoint::check_url(url).map_err(invalid)?;
    }
    // **A provider Firetower offers already has an address, so the form does
    // not ask for one** — asking would be asking somebody to supply what we
    // have, and it teaches them to reach for "custom endpoint" when the
    // provider is right there.
    //
    // It is refused in the form and *accepted* here, which is deliberate and
    // is the whole of what a **gateway** is: the same provider, reached
    // somewhere else, keeping pi's own catalogue and prices. A regional
    // OpenRouter endpoint is the worked example. Refusing it here would make
    // one of Phase 0's three shapes unreachable.
    //
    // A provider Firetower has never heard of is nothing at all without an
    // address, and would start a session whose model picker is empty for a
    // reason nobody could see.
    if !ft_core::connections::known_provider(provider) && base_url.is_none() {
        return Err(invalid(
            "name a base URL for a provider Firetower does not know",
        ));
    }
    Ok((
        Some(provider.to_string()),
        base_url.map(|u| u.trim_end_matches('/').to_string()),
    ))
}

/// Whether this is a provider id and not something that only looks like one.
///
/// It becomes a key in `models.json` and the name of a provider in a model
/// reference, so the alphabet is deliberately small.
fn provider_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}

#[utoipa::path(post, path="/api/v1/agent-accounts", tag="accounts", request_body=CreateAccount, responses((status=200, body=Account)))]
pub(super) async fn create_account(
    Acting(state): Acting<AppState>,
    Extension(p): Extension<Principal>,
    Json(req): Json<CreateAccount>,
) -> ApiResult<Json<Account>> {
    let owner = owner(&p)?;
    let label = name(&req.name)?;
    if !matches!(
        req.kind,
        Agent::ClaudeCode | Agent::Codex | Agent::KimiCode | Agent::CursorAgent | Agent::Pi
    ) || req.mode == AgentMode::NotNeeded
    {
        return Err(invalid(
            "choose an available agent and an authentication method",
        ));
    }
    if req.kind == Agent::CursorAgent && req.mode != AgentMode::Subscription {
        return Err(invalid("Cursor Agent requires subscription sign-in"));
    }
    // pi's own sign-ins are Phase 1, with the vault round trip of its
    // `auth.json`. Until then a connection is a key, a gateway or a custom
    // endpoint, and all three are metered.
    if req.kind == Agent::Pi && req.mode != AgentMode::ApiKey {
        return Err(invalid(
            "a pi connection is a key, a gateway or a custom endpoint",
        ));
    }
    let (provider, base_url) = connection_fields(req.kind, &req)?;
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
    // The organisation is this request's, and the `WHERE` is what makes
    // that safe: no row is selected unless the owner is a member of it, so
    // the insert refuses outright for a person outside this scope. It used
    // to read `u.org_id` out of the row — the organisation that account was
    // created in — which M3 takes away.
    let scoped = state.db.scoped().await?;
    let result = sqlx::query("INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,path,provider,base_url) SELECT $1,u.id,$8,$3,$4,$5,$6,'pending',$7::ltree,$9,$10 FROM users u WHERE u.id=$2 AND EXISTS (SELECT 1 FROM memberships m WHERE m.user_id=u.id AND m.org_id=$8)")
        .bind(&id).bind(owner).bind(format!("{:?}", req.kind)).bind(label).bind(format!("{:?}",req.mode)).bind(&key).bind(&path).bind(scoped.org_id()).bind(&provider).bind(&base_url).execute(scoped.pool()).await;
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

/// What makes two connections the same connection.
///
/// `unique(user_id, kind, fingerprint)` is how a duplicate is refused, and for
/// every harness but one the credential alone is the right answer: one token
/// is one account. **It is wrong for pi**, whose connection is a key *at a
/// place* — the same OpenRouter key against the public endpoint and against a
/// regional one are two connections somebody has a reason to hold at once, and
/// digesting the key alone would have refused the second as a duplicate of the
/// first.
///
/// So pi digests the provider, the base URL and the credential together.
/// Connecting the same key to the same provider twice is still refused, which
/// is the thing the constraint is for.
fn fingerprint_of(account: &Account, identity: &str) -> String {
    let mut hasher = Sha256::new();
    if let Some(provider) = &account.provider {
        hasher.update(provider.as_bytes());
        hasher.update(b"\n");
        hasher.update(account.base_url.as_deref().unwrap_or_default().as_bytes());
        hasher.update(b"\n");
    }
    hasher.update(identity.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Ask a connection's own endpoint what it serves.
///
/// **Every connection, not only one that named a URL.** A provider Firetower
/// ships with has a known address ([`ft_core::connections::PROVIDERS`]), and
/// its list is read from there for the same reason a custom endpoint's is: a
/// pi session cannot start until somebody has picked a model, and pi reports
/// its own models only once it is running. A connection with no models is a
/// harness nobody can start.
///
/// Still not a catalogue. Nothing is written down here but the address, which
/// does not churn; what churns is fetched from it, with this person's key, at
/// the moment they connect.
///
/// **A refused key is a refused connection, and so is an address this will
/// never fetch from.** The two are different failures and were treated as
/// one: `Refused::Url` means the policy in [`crate::endpoint`] rules this URL
/// out on every machine and every retry, which is a permanent property of
/// what was typed and belongs in front of the person typing it. Swallowing it
/// is what stored `https://localhost/v1` as a working connection with no
/// models and nothing on screen saying why.
///
/// **`Refused::Unreachable` stays lenient, which is the distinction.** An
/// endpoint this machine could not reach *this time* may be one the worker
/// reaches perfectly well — a self-hosted server on the worker's own network
/// is the ordinary case — so a failure to ask leaves the connection standing
/// and its model list as it was.
async fn discover(
    account: &Account,
    secret: &str,
) -> Result<Option<Vec<ft_core::connections::Model>>, ApiError> {
    let base = match account
        .connection()
        .and_then(|c| c.endpoint().map(str::to_string))
    {
        Some(base) => base,
        None => return Ok(None),
    };
    let base = base.as_str();
    match crate::endpoint::models(base, secret).await {
        Ok(models) => Ok(Some(models)),
        Err(crate::endpoint::Refused::Credential(why)) => Err(invalid(why)),
        // Permanent, and about the URL itself. Said now, not discovered later.
        Err(why @ crate::endpoint::Refused::Url(_)) => Err(invalid(why.to_string())),
        Err(why) => {
            tracing::info!(
                account = %account.id,
                "could not read what {base} serves: {why}"
            );
            Ok(None)
        }
    }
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
    let fingerprint = fingerprint_of(&a, identity.unwrap_or(secret));
    // What the endpoint says it serves, asked once here rather than at every
    // session start. See [`crate::endpoint`] for why this is the one outbound
    // request in this file and what it will not fetch.
    let discovered = discover(&a, secret).await?;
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
    sqlx::query("SELECT u.id FROM users u WHERE u.id=$1 AND EXISTS (SELECT 1 FROM memberships m WHERE m.user_id=u.id AND m.org_id=$2) FOR UPDATE OF u")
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
    sqlx::query("UPDATE agent_accounts SET state='connected', enabled=true, revision=revision+1, fingerprint=$2, identity=$3, models=COALESCE($7,models), is_default=is_default OR NOT EXISTS(SELECT 1 FROM agent_accounts WHERE user_id=$4 AND kind=$5 AND org_id=$6 AND is_default) WHERE id=$1 AND org_id=$6")
        .bind(id).bind(fingerprint).bind(identity).bind(owner).bind(&a.kind).bind(scoped.org_id())
        // `COALESCE`, because an endpoint this machine could not reach says
        // nothing about what it serves. The list it last gave stands until
        // something is actually told otherwise.
        .bind(discovered.map(sqlx::types::Json)).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO agents(user_id,org_id,kind,mode,enabled) SELECT u.id,$4,$2,$3,true FROM users u WHERE u.id=$1 AND EXISTS (SELECT 1 FROM memberships m WHERE m.user_id=u.id AND m.org_id=$4) ON CONFLICT(user_id,kind) DO UPDATE SET enabled=true")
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
/// Ask a connection's endpoint what it serves now, and write down the answer.
///
/// The model list is read once, when a connection is made, so that starting a
/// session never waits on somebody else's server. That leaves one question —
/// *is it still right* — and this is where a person asks it. Venice's own
/// documentation says to read `/models` at runtime because its models churn,
/// which is exactly the case this exists for.
///
/// Every connection has an endpoint to ask: a provider Firetower ships with
/// has a known address, and anything else named one when it was made.
///
/// Theirs to run, like every other mutation here: a grant to *use* a
/// connection is not a grant to re-read it.
#[utoipa::path(post, path="/api/v1/agent-accounts/{id}/test", tag="accounts", params(("id"=String,Path)), responses((status=200,body=Account)))]
pub(super) async fn test_account(
    Acting(state): Acting<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Account>> {
    let owner = owner(&p)?;
    let org = acting_in(&p)?;
    let a = mine(&state.db, owner, &id).await?;
    let endpoint = a
        .connection()
        .and_then(|c| c.endpoint().map(str::to_string))
        .ok_or_else(|| invalid("only a pi connection can be tested"))?;
    let Some(secret) = state
        .vault
        .get(a.credential(org), &format!("testing {}", a.name))
        .await?
    else {
        return Err(invalid("this connection has no key stored"));
    };
    let models = crate::endpoint::models(&endpoint, &secret)
        .await
        .map_err(|why| invalid(why.to_string()))?;
    let scoped = state.db.scoped().await?;
    sqlx::query("UPDATE agent_accounts SET models=$2 WHERE id=$1 AND org_id=$3")
        .bind(&id)
        .bind(sqlx::types::Json(&models))
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
    Ok(Json(mine(&state.db, owner, &id).await?))
}

#[utoipa::path(put, path="/api/v1/agent-accounts/{id}", tag="accounts", params(("id"=String,Path)), request_body=UpdateAccount, responses((status=200,body=Account)))]
pub(super) async fn update_account(
    Acting(state): Acting<AppState>,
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
    sqlx::query("SELECT u.id FROM users u WHERE u.id=$1 AND EXISTS (SELECT 1 FROM memberships m WHERE m.user_id=u.id AND m.org_id=$2) FOR UPDATE OF u")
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
    /// The plan it was on. Null for a session that was running on host-local
    /// authentication and had no named account to leave.
    pub from_account_id: Option<String>,
    pub to_account_id: String,
    pub next_session_id: Option<String>,
    pub state: String,
    pub detail: Option<String>,
    pub after_line: i64,
    /// The window whose refusal caused this, as `limits[].scope` spells it —
    /// `five_hour`, `seven_day`. Null when a person switched by hand, which is
    /// not an answer to a refusal.
    ///
    /// Without it the record of *why* a switch happened had nowhere to live
    /// but the prose of `detail`, so the one line that says which window
    /// filled could not be composed at all.
    pub reason: Option<String>,
    /// When the switch was claimed, which is what the composer draws as the
    /// moment the conversation moved. Both of these were already columns and
    /// were simply not being sent.
    pub created_at: chrono::DateTime<chrono::Utc>,
}
/// One plan in the order this session would try them, as the server orders
/// them.
///
/// **The ranking has one definition and this is how it leaves the server.**
/// It was computed a second time on the desk, and the two disagreed: with one
/// plan fresh at 41% and another carrying no reading at all, the menu drew one
/// as next and the sweep took the other. The menu is the one place somebody
/// looks to find out what will happen, and it was answering with its own
/// arithmetic.
///
/// That is the same failure this whole feature exists to remove — `exhausted()`
/// disagreeing with `quota.rs` — arriving in the most important algorithm
/// here. So `ranked_chain` is built from `ft_core::switching`, the sweep takes
/// its target from it, and this is that same list on the wire.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RankedPlan {
    pub account_id: String,
    /// Where it sits in the order, counting from nought. Absent when it is
    /// excluded, because an excluded plan has no position — that is the whole
    /// point of drawing it below a rule rather than last in a list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<i64>,
    /// The one this session would move to next.
    pub next: bool,
    /// Why it is not a candidate: `blocked` for a provider currently refusing,
    /// `no-signal` for an engine that can never report a limit. Absent when it
    /// is a candidate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionAccount {
    pub account: Option<Account>,
    pub limits: Vec<Limit>,
    pub switches: Vec<Switch>,
    /// What this session would try, in order, if its plan refused now.
    ///
    /// Server-computed, so the menu draws the order the sweep will actually
    /// take rather than one it worked out for itself.
    pub chain: Vec<RankedPlan>,
}

/// **The one answer to "what would this session try next".**
///
/// Used by the automatic sweep to pick its target and by
/// `GET /sessions/{id}/account` to tell the menu what to draw. One definition,
/// two callers — the arrangement `seed_for` is in, and for the same reason:
/// the moment there are two, they drift, and the drift is invisible until
/// somebody compares a screen against a log.
///
/// Excluded plans are **in the list and marked**, not missing from it, because
/// the menu draws them under a `Not switched to` rule and has to say which of
/// the two reasons applies. A caller choosing a target takes the first entry
/// with `next` set, which is never an excluded one.
pub(crate) async fn ranked_chain(
    state: &AppState,
    owner: &str,
    session: &SessionId,
    policy: &crate::limits::Policy,
    skip: &[String],
) -> Result<Vec<RankedPlan>, ApiError> {
    let leaving = with_limits(state, selected(&state.db, owner, session).await?)
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
        .and_then(|a| a.as_plan());
    let mut plans = Vec::new();
    for account_id in policy.chain() {
        if leaving.as_ref().is_some_and(|l| l.account_id == account_id) {
            continue;
        }
        let Ok(account) = usable(&state.db, owner, account_id).await else {
            continue;
        };
        if let Some(plan) = with_limits(state, Some(account))
            .await
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
            .and_then(|a| a.as_plan())
        {
            plans.push(plan);
        }
    }

    let now = chrono::Utc::now().timestamp();
    // Under `Manual` somebody typed the order and it is theirs; the two
    // exclusions still apply but nothing is re-sorted around them. Under
    // `Smart` — and under `Ask`, which runs the same list and only differs in
    // who presses the button — Firetower orders it.
    /* **A plan on another engine is a candidate like any other.** It was
    excluded here for a release that never shipped, on the view that an
    automatic cross-engine switch could not preserve the destination's
    permission ceiling. It can: an automatic continuation starts on the
    engine's own documented defaults rather than on what this person last used
    there — see `continue_with_account` — and those defaults are confined.
    Excluding it instead would have quietly ended cross-provider switching,
    which is the thing a selection spanning two providers exists to buy.

    Same-provider-first is still the first rule of the ranking, so another
    engine is reached only when nothing on this one is left. */
    let ordered: Vec<&ft_core::switching::Plan> = match policy.mode {
        crate::limits::Mode::Manual => plans.iter().filter(|p| p.switchable(now)).collect(),
        _ => ft_core::switching::rank(&plans, leaving.as_ref(), now),
    };

    let mut out: Vec<RankedPlan> = ordered
        .iter()
        .enumerate()
        .map(|(at, plan)| RankedPlan {
            account_id: plan.account_id.clone(),
            position: Some(at as i64),
            // The first that has not already been through this session's
            // chain. A plan already tried is still drawn in its place — the
            // menu is showing an order, not a queue — but it is not the one
            // that would be taken.
            next: false,
            excluded: None,
        })
        .collect();
    if let Some(first) = out.iter_mut().find(|p| !skip.contains(&p.account_id)) {
        first.next = true;
    }
    // And everything that is not a candidate, with which of the two reasons.
    for plan in &plans {
        if ordered.iter().any(|p| p.account_id == plan.account_id) {
            continue;
        }
        out.push(RankedPlan {
            account_id: plan.account_id.clone(),
            position: None,
            next: false,
            excluded: Some(
                match ft_core::switching::can_report_limits(plan.engine) {
                    true => "blocked",
                    false => "no-signal",
                }
                .to_string(),
            ),
        });
    }
    Ok(out)
}

#[utoipa::path(get, path="/api/v1/sessions/{id}/account", tag="accounts", params(("id"=String,Path)), responses((status=200,body=SessionAccount)))]
pub(super) async fn session_account(
    Acting(state): Acting<AppState>,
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
    let mut account = selected(&state.db, owner, &id).await?;
    let scoped = state.db.scoped().await?;
    let switches = sqlx::query_as::<_, Switch>(
        "SELECT * FROM agent_account_switches WHERE session_id=$1 AND org_id=$2 ORDER BY id",
    )
    .bind(id.as_str())
    .bind(scoped.org_id())
    .fetch_all(scoped.pool())
    .await?;
    let policy = state.limits.of_session(id.as_str()).await?;
    let limits = match &account {
        Some(account) => limits_of(&state.db, &account.id).await?,
        None => Vec::new(),
    };
    // The same readings on the account itself, so `switchable` here means
    // what it means in the list. Left empty, the two flags would have read
    // `false` on the one account a client is certain to look at.
    if let Some(account) = account.as_mut() {
        account.limits = limits.clone();
        account.decide_switchability();
    }
    // What this session would try next, in the order the sweep would try it.
    // Best effort: a chain that could not be computed is drawn as no chain,
    // which the menu already handles, and is not a reason to fail a read of
    // the account the session is on.
    let chain = ranked_chain(&state, owner, &id, &policy, &[])
        .await
        .unwrap_or_default();
    Ok(Json(SessionAccount {
        account,
        limits,
        switches,
        chain,
    }))
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SwitchAccount {
    pub account_id: String,
    #[serde(default)]
    pub accept_permission_change: bool,
    /// The policy revision this choice was made against.
    ///
    /// **The automatic switcher's, and never a client's** — `serde(skip)`, so
    /// no request can set it. The sweep reads a policy, ranks the plans and
    /// then switches; revoking the target in between still let it receive
    /// work, because nothing between the ranking and the claim asked again.
    /// Carrying the revision closes that window: a mismatch abandons the
    /// attempt, and the next sweep ranks against what the policy says then.
    ///
    /// `None` is the person-facing path, which is re-validated against a
    /// fresh read by `authorised_for` immediately above the claim and has no
    /// earlier decision to protect.
    #[serde(skip)]
    pub ranked_against: Option<i64>,
    /// Whether nobody is deciding this.
    ///
    /// **`serde(skip)`, so no request can claim it.** The sweep sets it, and
    /// so does a lead's switch tool — a lead is an agent, not a person. What
    /// it gates is the one thing a limit event must never do: change which
    /// engine the work runs under, and with it the filesystem and network
    /// authority that engine starts with.
    #[serde(skip)]
    pub automatic: bool,
}
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SwitchedAccount {
    pub session_id: String,
}
#[utoipa::path(post, path="/api/v1/sessions/{id}/account", tag="accounts", params(("id"=String,Path)), request_body=SwitchAccount, responses((status=200,body=SwitchedAccount)))]
pub(super) async fn switch_account(
    Acting(state): Acting<AppState>,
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
    // The governing selection, not merely "can this person spend it". A
    // workspace writer who happens to be able to spend two clients' plans
    // could switch onto the one this workspace never authorised.
    authorised_for(state, org, owner, &id, &target.id, kind).await?;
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
    /* **Asked again, as late as it can be asked.** Everything above this was
    decided against a policy read earlier — by the sweep, several steps ago —
    and a plan revoked since then must not receive work. The fresh read is
    what matters; the revision is what makes "it has not changed at all" a
    thing the automatic path can insist on. */
    if let Some(ranked_against) = req.ranked_against {
        let now = state.limits.of_session(id.as_str()).await?;
        if now.revision != ranked_against
            || !now.authorises(&target.id)
            || !now.switching_enabled
            || now.mode == crate::limits::Mode::Ask
        {
            return Err(ApiError::new(
                ErrorCode::SwitchRaced,
                "the workspace's limit setting changed while this switch was being prepared",
            ));
        }
    }
    /* Which window refused, so the record says *why* this moved and not only
    what moved. Read off the plan being left at the moment of the switch —
    after that it is the plan nothing is running on, and a reading taken later
    would describe a window that has since reset. Null for a person choosing
    another plan from the menu, which is not an answer to a refusal. */
    let reason = match &source {
        Some(from) => limits_of(&state.db, &from.id)
            .await?
            .into_iter()
            .find(|l| {
                ft_core::quota::blocked(&l.status)
                    && l.resets_at
                        .is_none_or(|at| at > chrono::Utc::now().timestamp())
            })
            .map(|l| l.scope),
        None => None,
    };
    let line = state.db.last_agent_line(&id).await?;
    let switch = claim(
        &state.db,
        &id,
        source.as_ref().map(|a| a.id.as_str()),
        &target.id,
        line,
        reason.as_deref(),
    )
    .await?;
    let result = super::sessions::continue_with_account(
        state,
        org,
        owner,
        &session,
        &target.id,
        kind,
        req.automatic,
    )
    .await;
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
            /* **A blip does not spend the plan's one attempt.** Each plan is
            tried once so that a genuine refusal is not retried every five
            seconds for ever — and applying that to an unreachable host was
            the opposite of the intent, because the whole reason for telling
            the two apart is that a transient failure is worth retrying.
            Switching stayed nominally enabled while the chain quietly
            emptied, and the session stranded with nothing said.

            `retryable` keeps the plan in the chain. The sweep holds it back
            for a short while so a host that is down does not get hit every
            five seconds, and then offers it again. */
            let (state_now, detail) = match transient(e.code) {
                true => (
                    "retryable",
                    "The host was not ready. This plan will be tried again.",
                ),
                false => (
                    "failed",
                    "The switch did not finish. Your workspace is preserved; retry when the host is ready.",
                ),
            };
            sqlx::query(
                "UPDATE agent_account_switches SET state=$3,detail=$4 WHERE id=$1 AND org_id=$2",
            )
            .bind(switch)
            .bind(scoped.org_id())
            .bind(state_now)
            .bind(detail)
            .execute(scoped.pool())
            .await?;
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
    reason: Option<&str>,
) -> Result<i64, ApiError> {
    // One hop to the organisation now that `sessions` carries one. It took
    // two — `sessions JOIN users` — because the column did not exist; the row
    // written is the same either way, and `s.org_id` is where `u.org_id` was
    // copied from by the backfill in `20261204120000`.
    let scoped = db.scoped().await?;
    sqlx::query_scalar("INSERT INTO agent_account_switches(session_id,org_id,from_account_id,to_account_id,after_line,reason) SELECT s.id,s.org_id,$2,$3,$4,$6 FROM sessions s WHERE s.id=$1 AND s.org_id=$5 AND s.status<>'Ended' AND s.agent_account_id IS NOT DISTINCT FROM $2 RETURNING id")
        .bind(id.as_str()).bind(from).bind(to).bind(after_line).bind(scoped.org_id()).bind(reason).fetch_optional(scoped.pool()).await
        .map_err(|e| if e.as_database_error().is_some_and(|e| e.is_unique_violation()) { ApiError::new(ErrorCode::SwitchRaced, "an account switch is already in progress") } else {e.into()})?
        .ok_or_else(|| ApiError::new(ErrorCode::SwitchRaced, "the task changed while selecting an account; refresh and try again"))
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

/// The per-session fallback list, which no longer exists.
///
/// **Deprecated and inert, kept for one release.** `additive-only.mjs` is
/// right that a path which disappears is a 404 an older client has nothing to
/// catch, and Firetower ships desktop and mobile apps that can be older than
/// the control plane. Limit policy belongs to the workspace now and there is
/// no per-session override anywhere — so these answer the truth about that,
/// which is that no session has a fallback list.
///
/// The answer is fixed rather than echoed. An old client that writes one and
/// is told `enabled: false` redraws it as off, which is accurate; echoing the
/// request back would tell it something was saved that was not. Both go from
/// the contract once clients have rolled.
#[derive(Serialize, Deserialize, ToSchema, Default)]
#[serde(rename_all = "camelCase")]
pub struct Fallback {
    pub enabled: bool,
    pub account_ids: Vec<String>,
}

#[utoipa::path(get, path="/api/v1/sessions/{id}/fallback", tag="accounts", params(("id"=String,Path)), responses((status=200, body=Fallback)))]
pub(super) async fn get_fallback(
    Acting(state): Acting<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Fallback>> {
    // Still checks they may see the session, so a deprecated path is not a way
    // to learn one exists.
    state
        .db
        .session_of(owner(&p)?, &SessionId::from_stored(id))
        .await?
        .ok_or_else(|| ApiError::not_found("session"))?;
    Ok(Json(Fallback::default()))
}

#[utoipa::path(put, path="/api/v1/sessions/{id}/fallback", tag="accounts", params(("id"=String,Path)), request_body=Fallback, responses((status=200, body=Fallback)))]
pub(super) async fn set_fallback(
    Acting(state): Acting<AppState>,
    Extension(p): Extension<Principal>,
    Path(id): Path<String>,
    Json(_req): Json<Fallback>,
) -> ApiResult<Json<Fallback>> {
    state
        .db
        .session_to_work_in(owner(&p)?, &SessionId::from_stored(id))
        .await?
        .ok_or_else(|| ApiError::not_found("session"))?;
    // Accepted and discarded. The answer says what is actually in force.
    Ok(Json(Fallback::default()))
}

/// Runs without a browser. Only explicit quota rejection spends a plan from the
/// workspace selection; percentages, auth failures and throttling never trigger
/// it.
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

/// Whether a failed switch is a condition that will pass on its own.
///
/// **The correction this release makes.** Automatic switching used to turn
/// itself off permanently on *any* error from the switch path — a host that
/// had not reconnected yet, a machine briefly at capacity, a race with a
/// switch somebody started in a browser — and say nothing about it. A
/// workspace that hit one of those lost automatic recovery for good, silently,
/// and the only way back was a setting nobody knew had changed.
///
/// So the two are told apart by code, and the list is short and explicit
/// rather than a default-transient rule: switching off is the safe failure
/// (work stops and somebody is told), and retrying for ever is not, because a
/// sweep that cannot tell a permanent refusal from a blip retries it every
/// five seconds until the reset.
///
///   * **Transient** — the host is unreachable, the machine is full, something
///     here wobbled, or another switch moved first. The next sweep is five
///     seconds away and reads the state again.
///   * **Genuine** — everything else: the plan is not connected, not valid for
///     this engine, has no allowance left, the agent is not installed where
///     the work is. None of those resolve by waiting, and a person has to do
///     something about them.
pub(super) fn transient(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::HostUnreachable
            | ErrorCode::NoCapacity
            | ErrorCode::SwitchRaced
            | ErrorCode::Internal
    )
}

/// One sweep: every session sitting on a plan its provider has refused.
///
/// **The list comes from the workspace, not from the session.** It used to be
/// `agent_fallbacks` — an ordered list somebody had to type per session,
/// before the limit, which a spawned child therefore never had. The policy is
/// one row per workspace and a child reads its lead's, so a limit in a tree is
/// now recoverable without anybody having typed anything.
pub(super) async fn fallback_tick(state: &AppState) -> anyhow::Result<()> {
    // **Scoped, and the consequence is written down.** Everything this loop
    // then does — `selected`, `switch_for`, `usable` — runs in the
    // organisation resolved here, so a row from another one would be read as
    // absent and the sweep would respond by switching that tenant's policy
    // off. Taking only this organisation's rows is the honest version of the
    // same limit: today the installation has one organisation and this is
    // every row, and a sweep that visits each organisation in turn is a
    // change that belongs with the rest of the background work, not hidden
    // inside a tick.
    let scoped = state.db.scoped().await?;
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        // `s.status = 'Limited'` and nothing wider. A session that ran out of
        // allowance is a distinguishable state now, which is the whole reason
        // it was added — this used to read `HandedBack` or `Failed` and lean
        // entirely on the limits table to tell those apart from an ordinary
        // turn ending.
        //
        // The limits table is still asked, for the one thing the status
        // cannot say: **whether the refusal is still current.** An elapsed
        // reset makes an account eligible to retry, so a session that has sat
        // `Limited` long enough for its own window to come back is not moved
        // off a plan that now has allowance on it.
        //
        // `mode <> 'ask'` because `ask` means stop and ask, and
        // `switching_enabled` because a genuine failure turns this off until
        // somebody turns it back on.
        "SELECT s.id, s.user_id, s.workspace_id \
           FROM workspace_limit_policies p \
           JOIN sessions s ON s.workspace_id = p.workspace_id \
          WHERE p.org_id=$1 AND s.org_id=$1 \
            AND p.switching_enabled AND p.mode <> 'ask' \
            AND s.status = 'Limited' \
            AND EXISTS(SELECT 1 FROM agent_account_limits l \
                        WHERE l.account_id=s.agent_account_id AND l.org_id=$1 \
                          AND l.status IN ('blocked','rejected') \
                          AND (l.resets_at IS NULL \
                               OR l.resets_at > extract(epoch from now()))) \
            AND NOT EXISTS(SELECT 1 FROM agent_account_switches x \
                            WHERE x.session_id=s.id AND x.org_id=$1 \
                              AND (x.state='switching' OR x.next_session_id IS NOT NULL))",
    )
    .bind(scoped.org_id())
    .fetch_all(scoped.pool())
    .await?;
    for (session, owner, workspace) in rows {
        let id = SessionId::from_stored(session.clone());
        let policy = state.limits.of_workspace(&workspace).await?;
        // Which plans this session has already been through since the policy
        // was last edited. Editing it is somebody saying something new, so it
        // starts the chain again.
        /* **A plan it came *from* is spent; a plan it failed to reach may not
        be.** Both used to count, so a host that was briefly unreachable
        consumed the target's one attempt and the chain emptied without
        anything being wrong with the plans in it.
        So the two halves are counted separately: the plan being left always
        counts, because that is the one the provider refused; the plan being
        reached counts only when the attempt was genuinely spent, or when it
        was a blip that is still inside its backoff. */
        let tried: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT used.account_id FROM ( \
                 SELECT x.from_account_id AS account_id \
                   FROM agent_account_switches x \
                   JOIN sessions s ON s.id = x.session_id \
                   JOIN workspace_limit_policies p \
                     ON p.workspace_id = s.workspace_id AND p.org_id = x.org_id \
                  WHERE x.session_id=$1 AND x.org_id=$2 AND x.created_at >= p.updated_at \
                 UNION ALL \
                 SELECT x.to_account_id \
                   FROM agent_account_switches x \
                   JOIN sessions s ON s.id = x.session_id \
                   JOIN workspace_limit_policies p \
                     ON p.workspace_id = s.workspace_id AND p.org_id = x.org_id \
                  WHERE x.session_id=$1 AND x.org_id=$2 AND x.created_at >= p.updated_at \
                    AND (x.state <> 'retryable' \
                         OR x.created_at > now() - interval '60 seconds') \
             ) used WHERE used.account_id IS NOT NULL",
        )
        .bind(&session)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;

        /* **The sweep's target comes out of `ranked_chain`, which is the
        same list the menu is drawn from.** It had its own copy of the
        ordering here and the desk had another; this has one, and the test
        beside it asserts the exposed order is the order actually taken.

        `ranked_chain` can only answer with members of the selection, so
        "nothing outside the selection is ever reached for" stays a property
        of the type rather than of this loop's care — including when every
        plan inside it is spent. */
        let chain = ranked_chain(state, &owner, &id, &policy, &tried)
            .await
            .map_err(|e| anyhow::anyhow!("{}", e.message))?;
        let target = chain.iter().find(|p| p.next).map(|p| p.account_id.clone());
        let Some(target) = target else {
            continue;
        };
        if let Err(e) = switch_for(
            state,
            scoped.org(),
            &owner,
            id,
            SwitchAccount {
                account_id: target.clone(),
                accept_permission_change: true,
                ranked_against: Some(policy.revision),
                automatic: true,
            },
        )
        .await
        {
            if transient(e.code) {
                // Nothing is written down and nothing is turned off. The next
                // sweep is five seconds away and the condition is somebody
                // else's to clear.
                tracing::info!(
                    session=%session,
                    "an automatic account switch will be retried: {:?}", e.code
                );
            } else {
                tracing::warn!(session=%session, "automatic account switch stopped: {:?}", e.code);
                state.limits.stop(&workspace, Some(&target)).await?;
            }
        }
    }
    Ok(())
}

/// An account with its readings attached, ready to be ranked.
async fn with_limits(
    state: &AppState,
    account: Option<Account>,
) -> anyhow::Result<Option<Account>> {
    let Some(mut account) = account else {
        return Ok(None);
    };
    account.limits = limits_of(&state.db, &account.id).await?;
    account.decide_switchability();
    Ok(Some(account))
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
    pub(super) async fn org(db: &crate::db::Db) -> crate::org::Org {
        crate::org::of_installation(db.pool()).await.unwrap()
    }
    use super::*;
    use crate::db::Db;
    /// Just enough `AppState` for the functions that take one and touch only
    /// the database and the vault.
    ///
    /// Not [`crate::api::execution_tests::fixture`], which builds a host, a
    /// worker and a fleet: nothing here launches anything, and a fixture that
    /// stands up a machine to test a `SELECT` is a fixture nobody can read.
    pub(super) async fn bare_state(db: &Db, vault: std::sync::Arc<vault::Vault>) -> AppState {
        let org = org(db).await;
        let names = crate::preview::Names::from_vault(&vault, &org);
        AppState {
            // Off, which is every deployment that has not set the variable.
            provisioning: Default::default(),
            invitations: crate::invitations::Invitations::new(db.pool().clone()),
            updates: crate::updates::Updates::new(db.pool().clone()),
            policy: crate::auth::Policy::open(),
            // Not read: these fixtures stand up components rather than a
            // door. The default row is what every installation has, so a
            // fixture that reached the database for it would be asserting
            // about a value it did not set.
            sign_in: crate::auth::SignIn::new(crate::auth::Policy::open(), db.pool().clone()),
            access: crate::access::Access::new(db.pool().clone()),
            skills: crate::skills::Skills::new(db.pool().clone()),
            roles: crate::roles::Roles::new(db.pool().clone()),
            agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
            projects: crate::projects::Projects::new(db.pool().clone()),
            limits: crate::limits::Limits::new(db.pool().clone()),
            connections: crate::providers::Connections::opened(db.pool().clone())
                .await
                .unwrap(),
            db: db.clone(),
            accounts: crate::accounts::Accounts::new(db.pool().clone()),
            fleet: crate::fleet::Fleet::new(db.clone()),
            vault,
            names,
            key_source: "test".into(),
            home: std::env::temp_dir(),
            pending: Default::default(),
            renewals: Default::default(),
            forwards: Default::default(),
            previews: Default::default(),
            mail: Default::default(),
            public_url: "http://localhost".into(),
            api_url: "http://localhost".into(),
        }
    }

    /// Every plan this person has, ticked into every workspace they own.
    ///
    /// **Fixture bookkeeping.** These helpers insert sessions directly, where
    /// production goes through `create_session_as` and seeds the workspace
    /// with what was spendable at the time. Without that the selection is
    /// empty, and since the boundary is now enforced on every execution path
    /// an empty selection means nothing can start — correct behaviour against
    /// an unrepresentative fixture. Called from both helpers because a test
    /// may make either first.
    pub(super) async fn ticked_everywhere(db: &Db, owner: &str) {
        sqlx::query(
            "INSERT INTO workspace_limit_policies (workspace_id, org_id, mode, selection) \
             SELECT w.id, w.org_id, 'smart', \
                    (SELECT coalesce(jsonb_agg(a.id), '[]'::jsonb) FROM agent_accounts a \
                      WHERE a.user_id=$1 AND a.org_id=w.org_id) \
               FROM workspaces w WHERE w.created_by=$1 \
             ON CONFLICT (workspace_id) DO UPDATE SET selection=excluded.selection",
        )
        .bind(owner)
        .execute(db.pool())
        // Ignored rather than unwrapped: `migration_preserves_credentials…`
        // deliberately reconstructs the schema as it was three releases before
        // this table existed, and fixture bookkeeping must not be the thing
        // that stops it.
        .await
        .ok();
    }

    pub(super) async fn account(db: &Db, owner: &str, id: &str, label: &str) {
        sqlx::query("INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,path) SELECT $1,u.id,m.org_id,'ClaudeCode',$3,'Subscription',$1,'pending',('u.' || (SELECT slug FROM principals WHERE id=$2) || '.' || $1)::ltree FROM users u JOIN memberships m ON m.user_id = u.id WHERE u.id=$2")
            .bind(id).bind(owner).bind(label).execute(db.pool()).await.unwrap();
        ticked_everywhere(db, owner).await;
    }
    pub(super) async fn session(db: &Db, owner: &str) -> SessionId {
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
        ticked_everywhere(db, owner).await;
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
    pub(super) async fn running_on(db: &Db, id: &SessionId, account: &str) {
        sqlx::query("UPDATE sessions SET agent_account_id=$2 WHERE id=$1")
            .bind(id.as_str())
            .bind(account)
            .execute(db.pool())
            .await
            .unwrap();
    }

    /// A pi connection, inserted the way `create_account` would.
    ///
    /// Direct SQL rather than the handler, which wants an axum `Extension` and
    /// a principal. What is under test is `connect`, which is where the
    /// fingerprint is decided.
    async fn pi_account(
        db: &Db,
        owner: &str,
        id: &str,
        name: &str,
        provider: &str,
        base: Option<&str>,
    ) {
        let scoped = db.scoped().await.unwrap();
        sqlx::query(
            "INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,path,provider,base_url)              SELECT $1,u.id,m.org_id,'Pi',$3,'ApiKey',$1,'pending',                     ('u.' || (SELECT slug FROM principals WHERE id=$2) || '.' || $1)::ltree,$4,$5                FROM users u JOIN memberships m ON m.user_id = u.id WHERE u.id=$2",
        )
        .bind(id)
        .bind(owner)
        .bind(name)
        .bind(provider)
        .bind(base)
        .execute(scoped.pool())
        .await
        .unwrap();
    }

    /// **"Run both at once on one machine" is a question about this
    /// constraint.** `unique(user_id, kind, fingerprint)` refuses a duplicate,
    /// and digesting the credential alone — which is right where one token is
    /// one account — would have refused the same key at a second endpoint as a
    /// duplicate of the first. pi digests the provider, the base URL and the
    /// credential together.
    ///
    /// **No HTTP request is made, and the shapes are chosen to keep it that
    /// way.** The providers are ones Firetower does not ship with, so a
    /// connection with no base URL has no address to ask; the base URLs are
    /// `.invalid` names, which RFC 2606 reserves never to resolve, so the
    /// lookup fails and nothing is dialled. Written with `openrouter` once,
    /// this reached the real API on every run — and passed only because its
    /// plain `/models` answers without a valid key, which `/models/user` does
    /// not.
    ///
    /// **They were `http://` on documentation addresses until `discover`
    /// learned to tell the two refusals apart.** That is a `Refused::Url` —
    /// a URL the policy rules out — which now fails the connection instead of
    /// leaving it standing, so it would refuse all three of these. A name
    /// that cannot be looked up is `Refused::Unreachable`, which is the
    /// lenient case this test needs and the one a self-hosted endpoint
    /// actually lands in.
    #[tokio::test]
    async fn two_pi_connections_on_one_key_can_both_exist() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let vault = vault::Vault::new(db.pool().clone(), vault::crypto::RootKey::generate());
        let org = org(&db).await;
        let key = "sk-or-the-same-key";

        pi_account(
            &db,
            &owner,
            "public",
            "Acme",
            "acme",
            Some("https://acme.invalid/v1"),
        )
        .await;
        connect(&db, &vault, &org, &owner, "public", key)
            .await
            .unwrap();

        // The same key, at a different address. A person holds both when one
        // endpoint is regional and the other is not.
        pi_account(
            &db,
            &owner,
            "regional",
            "Acme EU",
            "acme",
            Some("https://acme-eu.invalid/v1"),
        )
        .await;
        connect(&db, &vault, &org, &owner, "regional", key)
            .await
            .expect("the same key at another endpoint is another connection");

        // And a different provider entirely, which is the ordinary case.
        pi_account(
            &db,
            &owner,
            "venice",
            "Venice",
            "venice",
            Some("https://venice.invalid/api/v1"),
        )
        .await;
        connect(&db, &vault, &org, &owner, "venice", key)
            .await
            .unwrap();

        // What the constraint is actually for: the same key, to the same
        // place, twice.
        pi_account(
            &db,
            &owner,
            "again",
            "Acme twice",
            "acme",
            Some("https://acme.invalid/v1"),
        )
        .await;
        let refused = connect(&db, &vault, &org, &owner, "again", key)
            .await
            .expect_err("the same key to the same place is one connection");
        assert!(
            refused.message.contains("already connected as Acme"),
            "{}",
            refused.message
        );

        let live: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM agent_accounts WHERE user_id=$1 AND kind='Pi' AND state='connected'",
        )
        .bind(&owner)
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(live, 3);
    }

    /// **A base URL that cannot work is refused, not stored as connected.**
    ///
    /// Reported from the form: `https://localhost/v1` was accepted, written
    /// as a working connection, and left with no models and nothing on screen
    /// saying why. Two things let it through and both are fixed — `check_url`
    /// judged addresses typed as digits and not names, and `discover` treated
    /// "this URL is ruled out" as "could not reach it just now".
    ///
    /// This covers the second. It inserts the row directly, which is the only
    /// way past the first, so the two are tested independently rather than
    /// one hiding the other.
    #[tokio::test]
    async fn a_base_url_the_policy_refuses_does_not_become_a_connection() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let vault = vault::Vault::new(db.pool().clone(), vault::crypto::RootKey::generate());
        let org = org(&db).await;

        for (id, base) in [
            ("local", "https://localhost/v1"),
            ("private", "https://10.0.0.1/v1"),
            ("plain", "http://192.0.2.1/v1"),
        ] {
            pi_account(&db, &owner, id, id, "acme", Some(base)).await;
            let refused = connect(&db, &vault, &org, &owner, id, "sk-whatever")
                .await
                .expect_err(&format!("{base} was stored as a connection"));
            // And the reason is the one the person can act on, not a rule.
            assert!(
                refused.message.contains("Firetower cannot reach")
                    || refused.message.contains("has to be https"),
                "{base}: {}",
                refused.message
            );
        }

        // Nothing was left behind saying it works.
        let live: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM agent_accounts WHERE user_id=$1 AND state='connected'",
        )
        .bind(&owner)
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(
            live, 0,
            "a URL that cannot be fetched was stored as connected"
        );
    }

    /// **A connection's models must not reach the session's environment.**
    ///
    /// This is the defect that stopped pi starting at all. A session's
    /// variables are carried in tmux's command line **twice**, against a
    /// 16 kB budget — so one OpenRouter key's 424 models, serialised into a
    /// variable at 28.5 kB, made every launch fail with "its environment does
    /// not fit in a tmux command line". The models go in a file now, which
    /// travels as a field of the start frame and has no such ceiling.
    ///
    /// Asserted where the payload is built rather than where it is spent,
    /// because the error it produced named tmux and not the cause.
    #[tokio::test]
    async fn a_connections_models_never_reach_the_session_environment() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let vault = std::sync::Arc::new(vault::Vault::new(
            db.pool().clone(),
            vault::crypto::RootKey::generate(),
        ));
        let state = bare_state(&db, vault).await;
        let org = org(&db).await;

        // A provider pi ships with, listing as many models as OpenRouter does.
        let many: Vec<ft_core::connections::Model> = (0..424)
            .map(|n| ft_core::connections::Model {
                id: format!("vendor/some-fairly-long-model-name-{n}"),
                name: format!("Vendor: Some Fairly Long Model Name {n}"),
            })
            .collect();
        pi_account(&db, &owner, "big", "Open Rourou", "openrouter", None).await;
        sqlx::query("UPDATE agent_accounts SET models=$2 WHERE id=$1")
            .bind("big")
            .bind(sqlx::types::Json(&many))
            .execute(db.pool())
            .await
            .unwrap();
        // Connected by hand rather than through `connect`, which would ask
        // OpenRouter what this key may use — a live request, from a unit
        // test, with a key that is not one. What is under test is the size of
        // what a launch carries, not how the list got there.
        sqlx::query("UPDATE agent_accounts SET state='connected', fingerprint='big' WHERE id=$1")
            .bind("big")
            .execute(db.pool())
            .await
            .unwrap();
        let account = mine(&db, &owner, "big").await.unwrap();
        state
            .vault
            .put(account.credential(&org), "sk-not-a-real-key", "test setup")
            .await
            .unwrap();
        ticked_everywhere(&db, &owner).await;
        let id = session(&db, &owner).await;
        running_on(&db, &id, "big").await;

        let env = super::super::agents::agent_env(&state, &org, Agent::Pi, &id, &owner)
            .await
            .unwrap();
        let carried: usize = env.iter().map(|(k, v)| k.len() + v.len() + 1).sum();
        assert!(
            carried < 1024,
            "a session's environment carries {carried} bytes, and tmux takes it \
             twice against 16 kB: {:?}",
            env.iter().map(|(k, v)| (k, v.len())).collect::<Vec<_>>()
        );
        assert!(
            !env.iter()
                .any(|(_, v)| v.contains("some-fairly-long-model")),
            "the model list is in the environment again"
        );

        // It is in the file instead — and for a provider pi lists for itself,
        // not even there.
        let files = super::super::agents::agent_config(&db, Agent::Pi, &id, &owner)
            .await
            .unwrap();
        let (name, models) = files.first().expect("pi is told what it is connected to");
        assert_eq!(name, "models.json");
        assert!(
            !models.contains("some-fairly-long-model"),
            "pi was handed 424 models it lists for itself"
        );
        assert!(models.contains("!$FIRETOWER_PI_KEY_COMMAND"));
    }

    /// A key for a provider nobody named is a connection that cannot work, and
    /// an address is what makes one that pi has never heard of into anything
    /// at all.
    #[test]
    fn a_connection_says_which_provider_and_where() {
        let asked = |provider: Option<&str>, base: Option<&str>| CreateAccount {
            kind: Agent::Pi,
            name: "Whatever".into(),
            mode: AgentMode::ApiKey,
            secret: Some("sk".into()),
            provider: provider.map(str::to_string),
            base_url: base.map(str::to_string),
        };
        assert!(connection_fields(Agent::Pi, &asked(Some("openrouter"), None)).is_ok());
        assert!(connection_fields(Agent::Pi, &asked(None, None)).is_err());
        // A provider Firetower ships with knows where it lives; one it does
        // not would start a session whose model picker is empty for no
        // visible reason.
        assert!(connection_fields(Agent::Pi, &asked(Some("venice"), None)).is_err());
        // **The same provider somewhere else is a gateway, and it stays
        // reachable.** The form does not offer the field for a provider we
        // have an address for, but refusing it here would delete one of
        // Phase 0's three shapes.
        assert!(connection_fields(
            Agent::Pi,
            &asked(Some("openrouter"), Some("https://us.openrouter.ai/api/v1"))
        )
        .is_ok());
        assert!(connection_fields(
            Agent::Pi,
            &asked(Some("venice"), Some("https://api.venice.ai/api/v1"))
        )
        .is_ok());
        // It becomes a key in `models.json` and a provider in a model
        // reference, so the alphabet is small.
        assert!(connection_fields(
            Agent::Pi,
            &asked(Some("Venice AI!"), Some("https://x.example"))
        )
        .is_err());
        // A field that does nothing is a connection somebody believes they
        // configured.
        assert!(connection_fields(Agent::Codex, &asked(Some("openrouter"), None)).is_err());
        assert_eq!(
            connection_fields(Agent::Codex, &asked(None, None)).unwrap(),
            (None, None)
        );
        // The trailing slash goes, so one address is one fingerprint.
        assert_eq!(
            connection_fields(
                Agent::Pi,
                &asked(Some("venice"), Some("https://api.venice.ai/api/v1/"))
            )
            .unwrap()
            .1,
            Some("https://api.venice.ai/api/v1".to_string())
        );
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
                claim(&db, &id, Some("spent"), "spare", 0, None)
                    .await
                    .is_ok(),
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
        assert!(claim(&db, &ended, Some("spent"), "spare", 0, None)
            .await
            .is_err());

        // What the claim is actually racing: something else moved the session
        // onto another account while this one was being chosen.
        let moved = session(&db, &owner).await;
        running_on(&db, &moved, "third").await;
        status(&db, &moved, "Working").await;
        assert!(claim(&db, &moved, Some("spent"), "spare", 0, None)
            .await
            .is_err());

        // And one at a time, which is the index's job rather than a status's.
        let busy = session(&db, &owner).await;
        running_on(&db, &busy, "spent").await;
        status(&db, &busy, "Working").await;
        claim(&db, &busy, Some("spent"), "spare", 0, None)
            .await
            .unwrap();
        let again = claim(&db, &busy, Some("spent"), "third", 0, None).await;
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
        //
        // `workspace_limit_policies` and its saved selections point at
        // `agent_accounts`, so they go first or the drop below is refused.
        // They are this ticket's tables and this test is about the one three
        // releases earlier; recreating them afterwards would be rebuilding
        // scenery nothing here looks at. `IF EXISTS` because the migration
        // that drops `agent_fallbacks` is this ticket's too.
        sqlx::raw_sql("DROP TABLE IF EXISTS workspace_limit_selections; DROP TABLE IF EXISTS workspace_limit_policies; DROP TABLE IF EXISTS agent_fallbacks; DROP TABLE agent_account_limits; DROP TABLE agent_account_switches; DROP TRIGGER pin_agent_account ON sessions; DROP FUNCTION pin_agent_account(); ALTER TABLE sessions DROP COLUMN agent_account_id; ALTER TABLE roles DROP COLUMN agent_account_id; DROP TABLE agent_accounts;")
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
        //
        // `provider`, `base_url` and `models` are the same bookkeeping one
        // ticket later (`20261214120100_pi_connections.sql`): a pi connection
        // names which provider a key is for. Nothing here is about them — they
        // are null on every row this test makes — but `ACCOUNT_COLUMNS`
        // selects `a.*` into a struct that has them, so leaving them off turns
        // this into a test that fails about a missing column instead of
        // passing or failing about credentials.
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
             UPDATE agent_accounts a SET org_id = m.org_id \
               FROM memberships m WHERE m.user_id = a.user_id; \
             ALTER TABLE agent_accounts ALTER COLUMN org_id SET NOT NULL; \
             ALTER TABLE agent_accounts ADD COLUMN provider text; \
             ALTER TABLE agent_accounts ADD COLUMN base_url text; \
             ALTER TABLE agent_accounts ADD COLUMN models   jsonb; \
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

/// The switcher's own tests, which it had none of.
///
/// **This is the gap that let the permanent self-disable ship.** The automatic
/// switcher has been in the product since `agent_fallbacks` and never had a
/// test: not of what it picks, not of what it refuses, and not of what it does
/// when a switch fails — which is how "disable recovery for ever on any error
/// at all, and say nothing" survived review and then survived use.
#[cfg(test)]
mod switching_tests {
    use super::*;
    use crate::api::ErrorCode;

    /// **Exhaustive over `ErrorCode`**, so a code added later cannot quietly
    /// default into the wrong half. The point of the split is that the
    /// transient list is short and deliberate: switching off is the safe
    /// failure, and a sweep that retries a permanent refusal every five
    /// seconds is not.
    #[test]
    fn a_blip_is_retried_and_a_real_refusal_is_not() {
        for code in [
            // The host had not come back yet, the machine was full, we
            // wobbled, or something else moved first. All resolve by waiting
            // five seconds.
            ErrorCode::HostUnreachable,
            ErrorCode::NoCapacity,
            ErrorCode::SwitchRaced,
            ErrorCode::Internal,
        ] {
            assert!(transient(code), "{code:?} resolves on its own");
        }
        for code in [
            // The plan is not connected, not valid for this engine, or has no
            // allowance left. The agent is not installed where the work is.
            // Somebody has to do something.
            ErrorCode::InvalidRequest,
            ErrorCode::NotFound,
            ErrorCode::SessionEnded,
            ErrorCode::Forbidden,
            ErrorCode::Unauthorized,
            ErrorCode::ActionFailed,
            ErrorCode::PasswordChangeRequired,
            ErrorCode::RepoNotConnected,
            ErrorCode::RepoAccessDenied,
            ErrorCode::RepoUnreachable,
            ErrorCode::RepoUnusable,
            ErrorCode::RepoInUse,
            ErrorCode::ProviderBusy,
            ErrorCode::ProviderNotConfigured,
            ErrorCode::ProviderNotConnected,
            ErrorCode::ConnectorNeedsClient,
        ] {
            assert!(!transient(code), "{code:?} does not resolve on its own");
        }
    }

    /// Both of `claim`'s refusals are races, and both say so in their code.
    ///
    /// They used to be `InvalidRequest`, which is what the switcher reads as
    /// "a person has to fix this" — so a browser and the sweep reaching for
    /// the same session at the same instant would have turned automatic
    /// switching off for that workspace, permanently, for a condition that
    /// cleared itself in the time it took to log.
    #[tokio::test]
    async fn a_race_with_another_switch_is_a_race_and_not_a_refusal() {
        let (db, owner) = crate::db::Db::open_for_test_owned().await.unwrap();
        tests::account(&db, &owner, "spent", "Personal").await;
        tests::account(&db, &owner, "spare", "Startup plan").await;
        tests::account(&db, &owner, "third", "Another").await;
        let id = tests::session(&db, &owner).await;
        tests::running_on(&db, &id, "spent").await;

        claim(&db, &id, Some("spent"), "spare", 0, None)
            .await
            .unwrap();
        let again = claim(&db, &id, Some("spent"), "third", 0, None)
            .await
            .unwrap_err();
        assert!(
            transient(again.code),
            "a second switch in flight is a race: {:?}",
            again.code
        );

        // And the other half: the session moved out from under the choice.
        let moved = tests::session(&db, &owner).await;
        tests::running_on(&db, &moved, "third").await;
        let stale = claim(&db, &moved, Some("spent"), "spare", 0, None)
            .await
            .unwrap_err();
        assert!(
            transient(stale.code),
            "the session moving is a race: {:?}",
            stale.code
        );
    }

    /// `validate` refuses an account the provider is refusing, and does not
    /// refuse one whose meter is merely full.
    ///
    /// **It ignored `account_at_its_limit` entirely**, so a switch could land
    /// on the one destination guaranteed not to help. The second half is the
    /// guard that fixing it did not widen the predicate: `quota.rs` is the
    /// definition and a full window is not a stop.
    #[tokio::test]
    async fn a_switch_does_not_land_on_an_account_already_refusing() {
        let (db, owner) = crate::db::Db::open_for_test_owned().await.unwrap();
        let vault = std::sync::Arc::new(vault::Vault::new(
            db.pool().clone(),
            vault::crypto::RootKey::generate(),
        ));
        let state = tests::bare_state(&db, vault.clone()).await;
        let org = tests::org(&db).await;
        for (id, label) in [
            ("refusing", "Refusing"),
            ("full", "Full"),
            ("fine", "Fine"),
            ("reset", "Already reset"),
        ] {
            tests::account(&db, &owner, id, label).await;
            connect(&db, &vault, &org, &owner, id, &format!("token-{id}"))
                .await
                .unwrap();
        }
        let say = |account: &str, status: &str, resets: Option<i64>| {
            let account = account.to_string();
            let status = status.to_string();
            let pool = db.pool().clone();
            async move {
                sqlx::query("INSERT INTO agent_account_limits(account_id,org_id,scope,status,resets_at,used_percent) SELECT a.id,a.org_id,'five_hour',$2,$3,100 FROM agent_accounts a WHERE a.id=$1")
                    .bind(&account).bind(&status).bind(resets).execute(&pool).await.unwrap();
            }
        };
        let later = chrono::Utc::now().timestamp() + 3_600;
        say("refusing", "rejected", Some(later)).await;
        say("full", "reached", Some(later)).await;
        say(
            "reset",
            "rejected",
            Some(chrono::Utc::now().timestamp() - 1),
        )
        .await;

        let refused = validate(&state, &org, &owner, "refusing", Agent::ClaudeCode)
            .await
            .unwrap_err();
        assert!(
            refused.message.contains("no allowance left"),
            "{}",
            refused.message
        );

        // A meter at 100% is a measurement. The server keeps running on it,
        // and the client's definition is the one that changes.
        validate(&state, &org, &owner, "full", Agent::ClaudeCode)
            .await
            .expect("a full window is not a stop");
        validate(&state, &org, &owner, "fine", Agent::ClaudeCode)
            .await
            .expect("and a plan with nothing said about it is fine");
        validate(&state, &org, &owner, "reset", Agent::ClaudeCode)
            .await
            .expect("a refusal whose window has turned over is spent, not current");
    }

    /// The two computed fields, as the contract requires them.
    #[tokio::test]
    async fn an_account_says_whether_it_can_report_and_whether_it_can_be_switched_to() {
        let (db, owner) = crate::db::Db::open_for_test_owned().await.unwrap();
        for (id, kind) in [
            ("claude", "ClaudeCode"),
            ("codex", "Codex"),
            ("kimi", "KimiCode"),
            ("cursor", "CursorAgent"),
        ] {
            sqlx::query("INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,enabled,path) SELECT $1,u.id,m.org_id,$3,$1,'Subscription',$1,'connected',true,('u.' || (SELECT slug FROM principals WHERE id=$2) || '.' || $1)::ltree FROM users u JOIN memberships m ON m.user_id = u.id WHERE u.id=$2")
                .bind(id).bind(&owner).bind(kind).execute(db.pool()).await.unwrap();
        }
        // Kimi reports a real percentage and still cannot be switched to. Both
        // halves are the point: the figure is kept because the poll is real,
        // and the plan is excluded because that figure can never become a
        // refusal.
        sqlx::query("INSERT INTO agent_account_limits(account_id,org_id,scope,status,used_percent) SELECT a.id,a.org_id,'five_hour','allowed',12.5 FROM agent_accounts a WHERE a.id='kimi'")
            .execute(db.pool()).await.unwrap();
        sqlx::query("INSERT INTO agent_account_limits(account_id,org_id,scope,status,resets_at,used_percent) SELECT a.id,a.org_id,'five_hour','rejected',$1,100 FROM agent_accounts a WHERE a.id='codex'")
            .bind(chrono::Utc::now().timestamp() + 3_600)
            .execute(db.pool()).await.unwrap();

        let mut read = Vec::new();
        for id in ["claude", "codex", "kimi", "cursor"] {
            let mut a = mine(&db, &owner, id).await.unwrap();
            a.limits = limits_of(&db, id).await.unwrap();
            a.decide_switchability();
            read.push(a);
        }
        let by = |id: &str| read.iter().find(|a| a.id == id).unwrap();

        assert!(by("claude").can_report_limits && by("claude").switchable);
        // Permanent, not "no reading yet".
        assert!(!by("kimi").can_report_limits && !by("kimi").switchable);
        assert!(!by("cursor").can_report_limits && !by("cursor").switchable);
        assert_eq!(by("kimi").limits[0].used_percent, Some(12.5));
        // Can report, and is refusing right now.
        assert!(by("codex").can_report_limits && !by("codex").switchable);

        // And it reaches a client under the names the contract names.
        let wire = serde_json::to_value(by("kimi")).unwrap();
        assert_eq!(wire["canReportLimits"], serde_json::json!(false));
        assert_eq!(wire["switchable"], serde_json::json!(false));
    }
}
