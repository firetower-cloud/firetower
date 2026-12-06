//! The one place a limit policy is set: which plans work may run on, and who
//! orders them.
//!
//! A policy is a **set of plans and a way of ordering them**, and both halves
//! belong to the workspace. There is no per-session, per-team or per-profile
//! override, and a child resolves its lead's workspace policy rather than
//! carrying a copy — `docs/delegation.md` is why: *"A field is a commitment or
//! a question, never a default that something else may quietly outrank."*
//!
//! **The selection is a boundary, not a preference.** Ticking a plan
//! authorises spending it, which is what lets Smart move without asking. It is
//! also why nothing outside the selection is ever reached for, including when
//! every plan inside it is spent — [`Policy::chain`] is the only thing that
//! answers "what next", and it can only return members of `selection`.
//!
//! Attached, not Placed (`docs/paths-and-ownership.md` §2): a policy has no
//! path and moves with its workspace, so "may I read this" is already answered
//! by `filed_where` on `workspaces`.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::access::{filed_where, Level};

/// How many plans a selection may hold.
///
/// The ceiling the per-session fallback list carried, kept: a selection is a
/// list somebody ticks and reads back, and past a certain length it is neither.
pub const SELECTION_LIMIT: usize = 20;

/// Who sorts the authorised plans.
///
/// `Smart` and `Manual` run the same list and differ only in who put it in that
/// order. `Ask` stops and asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Smart,
    Manual,
    Ask,
}

impl Mode {
    pub fn stored(&self) -> &'static str {
        match self {
            Mode::Smart => "smart",
            Mode::Manual => "manual",
            Mode::Ask => "ask",
        }
    }

    pub fn parse(stored: &str) -> Option<Mode> {
        match stored {
            "smart" => Some(Mode::Smart),
            "manual" => Some(Mode::Manual),
            "ask" => Some(Mode::Ask),
            _ => None,
        }
    }
}

/// Why automatic switching is off, for a notice somebody can act on.
///
/// Only ever written after a **genuine** switch failure. A transient one — an
/// unreachable host, a worker between reconnects — leaves switching enabled and
/// writes nothing, which is the correction this ticket makes to the behaviour
/// that disabled recovery permanently on any error at all.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Stopped {
    /// Which plan the switch was aiming at. Null where it failed before any
    /// plan was tried.
    pub account_id: Option<String>,
    pub at: chrono::DateTime<chrono::Utc>,
}

/// A named set of plans, saved so somebody with three clients can switch
/// between them rather than re-ticking twelve boxes.
///
/// The name is optional: somebody with one selection never meets the concept
/// and is not made to name anything.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SavedSelection {
    /// Absent on the way in means *make a new one*.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Null rather than absent when nobody named it, so a client reads one
    /// shape whether or not the name was given.
    #[serde(default)]
    pub name: Option<String>,
    pub account_ids: Vec<String>,
}

/// One workspace's limit policy, whole.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    pub mode: Mode,
    /// The authorised accounts. The boundary; order is irrelevant here.
    pub selection: Vec<String>,
    /// Meaningful only under [`Mode::Manual`]; always a subset of `selection`.
    pub order: Vec<String>,
    pub switching_enabled: bool,
    pub stopped: Option<Stopped>,
    pub selections: Vec<SavedSelection>,
    /// Bumped by every write that can change what is authorised.
    ///
    /// Carried by the automatic switcher from the moment it ranked to the
    /// moment it claims, so a plan revoked in between does not still receive
    /// work. A mismatch abandons that attempt; the next sweep ranks against
    /// what the policy says then.
    pub revision: i64,
    /// How many plans in this policy the person reading it may not be told
    /// about.
    ///
    /// **A count, never the ids.** A workspace shared with a colleague can
    /// hold plans filed in somebody's own space, and D4 seeded those
    /// selections for everybody on upgrade — so a Viewer who could read the
    /// policy verbatim learned the ids of private subscriptions, and their
    /// association with whatever a saved selection is named after. Nought for
    /// somebody who can see all of them, which is the ordinary case.
    ///
    /// The authoritative list stays on the server, so a partial write from a
    /// client that was shown less cannot erase what it could not see.
    #[serde(default)]
    pub hidden: usize,
}

impl Default for Policy {
    /// What a workspace with no row of its own answers.
    ///
    /// **Empty, not everything.** A workspace that somehow has no policy has
    /// authorised nothing, and the honest reading of an empty selection is
    /// "work cannot start" rather than "anything goes". The migration is what
    /// gives every existing workspace a real one; `ensure` is what gives a new
    /// one its own.
    fn default() -> Self {
        Self {
            mode: Mode::Smart,
            selection: Vec::new(),
            order: Vec::new(),
            switching_enabled: true,
            stopped: None,
            selections: Vec::new(),
            revision: 0,
            hidden: 0,
        }
    }
}

impl Policy {
    /// Whether this plan is authorised at all.
    ///
    /// The single question in front of every switch. Nothing outside the
    /// selection is ever reached for.
    pub fn authorises(&self, account_id: &str) -> bool {
        self.selection.iter().any(|a| a == account_id)
    }

    /// The order the plans would be tried in, under this mode.
    ///
    /// Under `Manual`, the saved order first — then anything ticked since that
    /// order was written, so a plan added to the selection is reachable without
    /// somebody having to re-sort the list. Under `Smart` and `Ask`, the
    /// selection as it stands; ranking it is [`crate::api::accounts`]'s job,
    /// because it needs readings this type does not hold.
    ///
    /// Every element is a member of `selection`, by construction. That is the
    /// one property this function exists to guarantee.
    pub fn chain(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        if self.mode == Mode::Manual {
            for id in &self.order {
                if self.authorises(id) && !out.contains(&id.as_str()) {
                    out.push(id);
                }
            }
        }
        for id in &self.selection {
            if !out.contains(&id.as_str()) {
                out.push(id);
            }
        }
        out
    }
}

/// A partial write. Absent means *leave it alone*.
///
/// `Option` on every field for the reason `NewRole` has them: this is a
/// whole-object write, and a client that has never heard of a field must not be
/// able to revoke what somebody set by omitting it.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PolicyEdit {
    pub mode: Option<Mode>,
    pub selection: Option<Vec<String>>,
    pub order: Option<Vec<String>>,
    /// The whole saved set, replacing what is there. An entry with no `id` is
    /// a new one.
    pub selections: Option<Vec<SavedSelection>>,
}

/// Why a write was refused, in the words the form puts under the field.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    #[error("choose up to {SELECTION_LIMIT} plans")]
    TooMany,
    #[error("each plan can only appear once")]
    Repeated,
    #[error("order only the plans that are ticked")]
    OrderOutsideSelection,
    #[error("choose a selection name between 1 and 80 characters, or leave it unnamed")]
    BadName,
    #[error("that saved selection is not this workspace's")]
    NoSuchSelection,
}

/// Reading and writing one workspace's policy.
#[derive(Clone)]
pub struct Limits {
    pool: crate::db::Pool,
    home: crate::org::Home,
}

impl Limits {
    pub fn new(pool: crate::db::Pool) -> Self {
        Self {
            pool,
            home: crate::org::Home::default(),
        }
    }

    /// The same reads and writes, keyed to an organisation somebody has
    /// resolved.
    ///
    /// **Both halves move, and leaving either behind is a defect that does
    /// not crash.** The [`crate::org::Home`] decides the `WHERE org_id = $1`
    /// the methods below bind; the pool key decides which organisation the
    /// row-level-security policies are set to. A handle whose filter says B
    /// and whose key says A answers nothing; one whose key says A and whose
    /// statement has no filter hands back A's rows.
    ///
    /// Reached through [`crate::AppState::acting_in`], which is what an
    /// `Acting<AppState>` handler is given. Taking an [`crate::org::Org`] is
    /// the whole of the check: it has no public constructor.
    pub fn as_org(&self, org: &crate::org::Org) -> Self {
        Self {
            pool: self.pool.as_org(org.as_str()),
            home: crate::org::Home::fixed(org.clone()),
        }
    }

    /// The pool these statements run through, for the one test that has to
    /// ask what a careless statement would see.
    ///
    /// `isolation::resolution::an_unfiltered_read_through_a_handlers_state_sees_one_organisation`
    /// is the caller. It reaches the handle rather than a method here on
    /// purpose: what it is about is the **key** on the handle, which is what
    /// the row-level-security policies are set from, and every method here
    /// would answer it with its own `WHERE` clause instead.
    #[cfg(test)]
    pub(crate) fn pool(&self) -> &crate::db::Pool {
        &self.pool
    }

    async fn scoped(&self) -> Result<crate::org::Scoped> {
        self.home.scoped(&self.pool).await
    }

    /// The policy in force for a session — its workspace's, never its own.
    ///
    /// **This is the whole of how a child resolves its lead's policy.** A child
    /// shares its lead's workspace, or was started into one; either way the
    /// answer comes from the workspace row and there is nothing copied onto the
    /// session to drift. There is deliberately no `of_session` that reads a
    /// per-session column, because there is no such column.
    pub async fn of_session(&self, session_id: &str) -> Result<Policy> {
        match self.governing_workspace(session_id).await? {
            Some(id) => self.of_workspace(&id).await,
            // **Fail closed.** A session we cannot place has authorised
            // nothing, and `Policy::default` is an empty selection, so every
            // gate that asks `authorises` refuses. An unplaceable session that
            // could spend anything is the failure this whole review is about.
            None => Ok(Policy::default()),
        }
    }

    /// The workspace whose policy governs this session.
    ///
    /// **The root of the delegation tree, not the session's own workspace.**
    /// A child spawned with `placement: "new"` lives in a workspace of its
    /// own, and that workspace having a policy of its own was a second
    /// boundary seeded from its owner's remembered default — so a lead
    /// restricted to one client's plan could spawn a child that, on a refusal,
    /// moved itself onto another client's. There is one governing policy per
    /// delegation tree and it belongs to the session nobody delegated.
    ///
    /// Resolved by walking rather than copied down, for the reason the whole
    /// setting is resolved rather than inherited: a copy drifts the moment
    /// somebody edits one end of it.
    ///
    /// The depth cap is a cycle guard. `parent_id` is a self-reference and
    /// nothing in the schema forbids a loop; a sweep that spun here would take
    /// the control plane with it.
    pub async fn governing_workspace(&self, session_id: &str) -> Result<Option<String>> {
        let scoped = self.scoped().await?;
        Ok(sqlx::query_scalar(
            "WITH RECURSIVE up(id, parent_id, workspace_id, depth) AS ( \
                 SELECT s.id, s.parent_id, s.workspace_id, 0 \
                   FROM sessions s WHERE s.id=$1 AND s.org_id=$2 \
                 UNION ALL \
                 SELECT p.id, p.parent_id, p.workspace_id, up.depth + 1 \
                   FROM sessions p JOIN up ON p.id = up.parent_id \
                  WHERE p.org_id=$2 AND up.depth < 64 \
             ) \
             SELECT workspace_id FROM up ORDER BY depth DESC LIMIT 1",
        )
        .bind(session_id)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?
        .flatten())
    }

    /// The policy governing work started **in a place**, rather than by a
    /// session.
    ///
    /// Same rule, asked the other way round: a second agent added to a
    /// workspace is held to whatever governs that workspace, and for a
    /// subordinate workspace — one holding only delegated sessions — that is
    /// the root of the tree, not the workspace itself. Reading the workspace's
    /// own row here was how a cross-engine continuation of a `placement:
    /// "new"` child found an empty boundary and refused itself.
    ///
    /// A workspace with no sessions at all is its own governor: there is
    /// nothing to be subordinate to, and the first session started in it is
    /// what the boundary will be read from.
    pub async fn of_place(&self, workspace_id: &str) -> Result<Policy> {
        let scoped = self.scoped().await?;
        let governing: Option<String> = sqlx::query_scalar(
            "WITH RECURSIVE seed AS ( \
                 SELECT s.id, s.parent_id, s.workspace_id FROM sessions s \
                  WHERE s.workspace_id=$1 AND s.org_id=$2 ORDER BY s.id LIMIT 1 \
             ), up(id, parent_id, workspace_id, depth) AS ( \
                 SELECT id, parent_id, workspace_id, 0 FROM seed \
                 UNION ALL \
                 SELECT p.id, p.parent_id, p.workspace_id, up.depth + 1 \
                   FROM sessions p JOIN up ON p.id = up.parent_id \
                  WHERE p.org_id=$2 AND up.depth < 64 \
             ) \
             SELECT workspace_id FROM up ORDER BY depth DESC LIMIT 1",
        )
        .bind(workspace_id)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?
        .flatten();
        self.of_workspace(governing.as_deref().unwrap_or(workspace_id))
            .await
    }

    /// The governing workspace for something about to be *started* under a
    /// lead, before it has a row of its own.
    ///
    /// Same answer as [`Limits::governing_workspace`] would give the child
    /// once it exists, asked of its parent — which is what lets a launch
    /// resolve the boundary before it has anything to resolve it from.
    pub async fn governing_workspace_under(&self, parent: &str) -> Result<Option<String>> {
        self.governing_workspace(parent).await
    }

    /// One workspace's policy, whoever is asking.
    ///
    /// For the parts of the control plane that act on their own — the switcher,
    /// a lead moving a child — where there is no request and so nobody to check
    /// against. An API handler reaches [`Limits::readable`] instead.
    pub async fn of_workspace(&self, workspace_id: &str) -> Result<Policy> {
        let scoped = self.scoped().await?;
        let row: Option<Stored> = sqlx::query_as(
            "SELECT revision, mode, selection, \"order\", switching_enabled, \
                    stopped_account_id, stopped_at \
               FROM workspace_limit_policies WHERE workspace_id=$1 AND org_id=$2",
        )
        .bind(workspace_id)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?;
        let Some(row) = row else {
            return Ok(Policy::default());
        };
        let selections = sqlx::query_as::<_, StoredSelection>(
            "SELECT id, name, account_ids FROM workspace_limit_selections \
              WHERE workspace_id=$1 AND org_id=$2 ORDER BY created_at, id",
        )
        .bind(workspace_id)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;
        Ok(row.into_policy(selections))
    }

    /// One workspace's policy, if this person may *see* the workspace.
    ///
    /// Absent rather than refused when they may not, for `session_of`'s reason:
    /// a 403 and a 404 differ only in confirming the workspace exists.
    pub async fn readable(&self, person: &str, workspace_id: &str) -> Result<Option<Policy>> {
        if !self.may(person, workspace_id, Level::Viewer).await? {
            return Ok(None);
        }
        let mut policy = self.of_workspace(workspace_id).await?;
        self.hide_what_they_cannot_see(person, &mut policy).await?;
        Ok(Some(policy))
    }

    /// Take out the plans this person may not be told exist, and say how many.
    ///
    /// **A workspace grant is not an account grant.** `readable` checked the
    /// workspace ACL and returned the selection, the order, the failed plan
    /// and every saved set verbatim — so a colleague given a look at a shared
    /// workspace learned the ids of subscriptions filed in somebody's own
    /// space, which `GET /agent-accounts` would never have shown them. D4
    /// seeded exactly those into every workspace on upgrade, so this was not a
    /// corner case.
    ///
    /// `Viewer`, which is the bar `list_accounts` sets: being told a
    /// subscription exists is a different act from being allowed to spend it,
    /// and this is the first of the two.
    ///
    /// The count is what is left in its place. Drawing nothing would make a
    /// four-plan selection look like a two-plan one, and somebody would untick
    /// the two they could see believing they had emptied it.
    /// Which of these accounts this person may not even be told exist.
    ///
    /// `Viewer`, the bar `list_accounts` sets: being told a subscription
    /// exists is a different act from being allowed to spend it.
    async fn invisible_to(&self, person: &str, ids: &[String]) -> Result<Vec<String>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let scoped = self.scoped().await?;
        let visible: Vec<String> = sqlx::query_scalar(&format!(
            "SELECT a.id FROM agent_accounts a \
              WHERE a.id = ANY($3) AND a.org_id=$2 AND {visible}",
            visible = filed_where("a", 1, 2, Level::Viewer)
        ))
        .bind(person)
        .bind(scoped.org_id())
        .bind(ids)
        .fetch_all(scoped.pool())
        .await?;
        Ok(ids
            .iter()
            .filter(|id| !visible.contains(id))
            .cloned()
            .collect())
    }

    async fn hide_what_they_cannot_see(&self, person: &str, policy: &mut Policy) -> Result<()> {
        let named: Vec<String> = policy
            .selection
            .iter()
            .chain(policy.order.iter())
            .chain(policy.selections.iter().flat_map(|s| &s.account_ids))
            .chain(policy.stopped.iter().filter_map(|s| s.account_id.as_ref()))
            .cloned()
            .collect();
        let hidden = self.invisible_to(person, &named).await?;
        let may_see = |id: &String| !hidden.contains(id);

        policy.hidden = policy.selection.iter().filter(|id| !may_see(id)).count();
        policy.selection.retain(may_see);
        policy.order.retain(may_see);
        for saved in &mut policy.selections {
            saved.account_ids.retain(may_see);
        }
        if let Some(stopped) = policy.stopped.as_mut() {
            if stopped.account_id.as_ref().is_some_and(|id| !may_see(id)) {
                // The notice still says a switch failed and when; which plan
                // it was aiming at is the part they may not be told.
                stopped.account_id = None;
            }
        }
        Ok(())
    }

    /// Whether this person reaches the workspace at `at_least`.
    async fn may(&self, person: &str, workspace_id: &str, at_least: Level) -> Result<bool> {
        let scoped = self.scoped().await?;
        Ok(sqlx::query_scalar::<_, bool>(&format!(
            "SELECT EXISTS(SELECT 1 FROM workspaces w \
              WHERE w.id=$1 AND w.org_id=$3 AND {visible})",
            visible = filed_where("w", 2, 3, at_least)
        ))
        .bind(workspace_id)
        .bind(person)
        .bind(scoped.org_id())
        .fetch_one(scoped.pool())
        .await?)
    }

    /// What this person last chose for a new workspace.
    ///
    /// `None` where they have never said — which is not the same as an empty
    /// selection, and is why this is an `Option` rather than a `Policy` with
    /// nothing in it. Absent means *fall back to everything they can spend*;
    /// empty means *they ticked nothing*, and work cannot start.
    ///
    /// **Read at one moment and no other**: when a workspace is created
    /// without a policy. A workspace that exists is governed by its own row,
    /// and consulting this afterwards would be the second source of truth
    /// `docs/delegation.md` rules out.
    pub async fn default_for(&self, person: &str) -> Result<Option<Policy>> {
        let scoped = self.scoped().await?;
        let row: Option<(String, serde_json::Value, serde_json::Value)> = sqlx::query_as(
            "SELECT mode, selection, \"order\" FROM user_limit_defaults \
              WHERE user_id=$1 AND org_id=$2",
        )
        .bind(person)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?;
        Ok(row.map(|(mode, selection, order)| Policy {
            mode: Mode::parse(&mode).unwrap_or(Mode::Smart),
            selection: serde_json::from_value(selection).unwrap_or_default(),
            order: serde_json::from_value(order).unwrap_or_default(),
            // Not remembered and never will be: a switch that failed on one
            // workspace is not a preference to carry into the next piece of
            // work, and saved selections belong to the workspace they were
            // saved in.
            ..Policy::default()
        }))
    }

    /// Remember what to start the next workspace with.
    ///
    /// **Only the new-workspace bar writes this.** Changing a policy on a
    /// workspace that already exists deliberately does not, which is the whole
    /// of what the two surfaces are for — one says *kept for new workspaces*
    /// and the other says nothing, because it changes this workspace and only
    /// this one.
    ///
    /// `effective` is what a new workspace would get *now* — the caller's
    /// `seed_for`. It is the merge base when nothing has been remembered yet,
    /// and it is the half QA found: falling back to an empty policy meant one
    /// click on the mode control stored `{mode, selection: []}`, so the next
    /// workspace had nothing ticked and could not run work at all. Somebody
    /// changing the mode of the thing in front of them has not asked to empty
    /// it.
    pub async fn remember_default(
        &self,
        person: &str,
        edit: &PolicyEdit,
        effective: &Policy,
    ) -> Result<Policy> {
        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;
        /* The same merge, under the same lock, for the same reason — and this
        is where it was first seen in the product rather than in a review. One
        click on the new-workspace bar's mode control wrote a remembered
        default whose selection was empty, so the next workspace started with
        nothing ticked and could not run anything at all. An absent field is
        not an instruction to clear; clearing is an explicit `[]`. */
        let now: Option<(i64, String, serde_json::Value, serde_json::Value)> = sqlx::query_as(
            "SELECT 0::bigint, mode, selection, \"order\" FROM user_limit_defaults \
              WHERE user_id=$1 AND org_id=$2 FOR UPDATE",
        )
        .bind(person)
        .bind(scoped.org_id())
        .fetch_optional(&mut *tx)
        .await?;
        let now = now
            .map(|(_, mode, selection, order)| Policy {
                mode: Mode::parse(&mode).unwrap_or(Mode::Smart),
                selection: serde_json::from_value(selection).unwrap_or_default(),
                order: serde_json::from_value(order).unwrap_or_default(),
                ..Policy::default()
            })
            .unwrap_or_else(|| effective.clone());
        let selection = edit.selection.clone().unwrap_or(now.selection);
        let mut order = edit.order.clone().unwrap_or(now.order);
        // The server narrows, as it does for a workspace's own policy.
        order.retain(|id| selection.contains(id));
        check(&selection, &order)?;
        let mode = edit.mode.unwrap_or(now.mode);
        sqlx::query(
            "INSERT INTO user_limit_defaults (user_id, org_id, mode, selection, \"order\") \
             SELECT u.id, $5, $2, $3, $4 FROM users u \
              WHERE u.id=$1 \
                AND EXISTS (SELECT 1 FROM memberships m \
                             WHERE m.user_id = u.id AND m.org_id = $5) \
             ON CONFLICT (user_id) DO UPDATE SET \
                mode=excluded.mode, selection=excluded.selection, \
                \"order\"=excluded.\"order\", updated_at=now()",
        )
        .bind(person)
        .bind(mode.stored())
        .bind(serde_json::json!(selection))
        .bind(serde_json::json!(order))
        .bind(scoped.org_id())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(self.default_for(person).await?.unwrap_or_default())
    }

    /// **What a workspace created right now would be seeded with.**
    ///
    /// The one definition, and it exists because there were about to be two.
    /// The new-workspace bar has to show somebody the policy *before* the
    /// workspace exists, and the only other way to answer that is for a client
    /// to recompute it — which is a client-side mirror of a server rule, which
    /// is precisely what this feature was written to delete. `exhausted()`
    /// disagreeing with `quota.rs` is what that drift looks like a year later.
    ///
    /// So [`Limits::ensure`] and the endpoint behind the bar both call this,
    /// and there is nothing left for them to disagree about.
    ///
    ///   1. What this person last chose for a new workspace, if they have ever
    ///      said; otherwise
    ///   2. `smart` over the accounts handed in, which is the same answer the
    ///      T1 migration gave every workspace that already existed.
    ///
    /// The remembered selection is returned **verbatim**, not intersected with
    /// what is spendable today. A plan that has since been disconnected drops
    /// out when the chain is resolved, which costs nothing; quietly narrowing
    /// it here would mean a plan that happened to be reconnecting disappeared
    /// from somebody's default without anybody deciding that — and the bar that
    /// showed them the policy would have been showing them something else.
    ///
    /// `usable` is the caller's, because deciding it needs the vault and this
    /// type holds a pool. Both callers ask `accounts::spendable`, which is the
    /// one definition of that.
    pub async fn seed_for(&self, person: &str, usable: &[String]) -> Result<Policy> {
        Ok(match self.default_for(person).await? {
            Some(remembered) => remembered,
            None => Policy {
                selection: usable.to_vec(),
                ..Policy::default()
            },
        })
    }

    /// Give a workspace a policy of its own if it has none.
    ///
    /// **Seed-once.** `ON CONFLICT DO NOTHING`, so a child joining its lead's
    /// workspace reads the policy that is already there rather than replacing
    /// it, and nothing re-seeds a workspace that has one.
    ///
    /// What it seeds with is [`Limits::seed_for`]'s answer, which is also what
    /// the new-workspace bar was shown. The two cannot drift, because they are
    /// the same call.
    pub async fn ensure(&self, workspace_id: &str, person: &str, usable: &[String]) -> Result<()> {
        let seed = self.seed_for(person, usable).await?;
        let scoped = self.scoped().await?;
        sqlx::query(
            "INSERT INTO workspace_limit_policies \
                 (workspace_id, org_id, mode, selection, \"order\") \
             SELECT w.id, w.org_id, $2, $3, $4 FROM workspaces w \
              WHERE w.id=$1 AND w.org_id=$5 \
             ON CONFLICT (workspace_id) DO NOTHING",
        )
        .bind(workspace_id)
        .bind(seed.mode.stored())
        .bind(serde_json::json!(seed.selection))
        .bind(serde_json::json!(seed.order))
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// Change a workspace's policy, if this person may work in it.
    ///
    /// Writer, not Viewer — the second of the five mistakes in
    /// `docs/paths-and-ownership.md` is a mutation that went through a read.
    pub async fn change(
        &self,
        person: &str,
        workspace_id: &str,
        edit: &PolicyEdit,
    ) -> Result<Option<Policy>> {
        if !self.may(person, workspace_id, Level::Writer).await? {
            return Ok(None);
        }
        if let Some(saved) = &edit.selections {
            for one in saved {
                if one.account_ids.len() > SELECTION_LIMIT {
                    return Err(Refused::TooMany.into());
                }
                if let Some(name) = &one.name {
                    let trimmed = name.trim();
                    if trimmed.is_empty() || trimmed.chars().count() > 80 {
                        return Err(Refused::BadName.into());
                    }
                }
            }
        }
        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;

        /* **The merge happens inside the transaction, against a locked row.**
        It used to read the whole policy, merge the caller's partial edit into
        it, and write the result — so two overlapping edits lost one of them:
        A reads [Acme, Northwind], B revokes Northwind and commits, A commits
        a *mode* change still carrying the full list, and the revocation is
        undone. Reproduced in review, and seen in the product as a mode click
        on the new-workspace bar storing an empty selection.

        `FOR UPDATE` is what makes "read, merge, write" one act. A second
        writer waits here and then merges against what was actually
        committed. */
        let now: Option<Stored> = sqlx::query_as(
            "SELECT revision, mode, selection, \"order\", switching_enabled, \
                    stopped_account_id, stopped_at \
               FROM workspace_limit_policies \
              WHERE workspace_id=$1 AND org_id=$2 FOR UPDATE",
        )
        .bind(workspace_id)
        .bind(scoped.org_id())
        .fetch_optional(&mut *tx)
        .await?;
        let now = now
            .map(|row| row.into_policy(Vec::new()))
            .unwrap_or_default();

        /* **Absent means unchanged, and never cleared.** A `PUT` naming only
        the mode is a mode change; it is not an instruction to empty the
        selection. Emptying it is a thing somebody can ask for — an explicit
        `[]` — and it is a different request from not mentioning the field. */
        let mut selection = edit.selection.clone().unwrap_or(now.selection.clone());
        /* **A write cannot erase a plan it was never shown.** The read hides
        plans this person may not be told exist, so a client editing the
        selection is editing a shorter list than the one stored — and sending
        it back verbatim would untick somebody's private subscription on their
        behalf, invisibly, as a side effect of ticking something else. The
        authoritative list is here; what they could not see is put back. */
        if edit.selection.is_some() {
            for id in self.invisible_to(person, &now.selection).await? {
                if !selection.contains(&id) {
                    selection.push(id);
                }
            }
        }
        let mut order = edit.order.clone().unwrap_or(now.order);

        /* **The server narrows the order; the client does not have to.** The
        order is bookkeeping over the selection and the selection is the
        boundary, so unticking a plan under Manual is a selection change and
        nothing else. Refusing it because the stored order still named that
        plan made the obvious request — send `{selection}` — fail outright,
        and made every caller responsible for a consistency rule that belongs
        on this side of the wire. */
        order.retain(|id| selection.contains(id));
        check(&selection, &order)?;
        let mode = edit.mode.unwrap_or(now.mode);

        sqlx::query(
            "INSERT INTO workspace_limit_policies \
                 (workspace_id, org_id, mode, selection, \"order\") \
             SELECT w.id, w.org_id, $2, $3, $4 FROM workspaces w \
              WHERE w.id=$1 AND w.org_id=$5 \
             ON CONFLICT (workspace_id) DO UPDATE SET \
                mode=excluded.mode, selection=excluded.selection, \
                \"order\"=excluded.\"order\", \
                revision=workspace_limit_policies.revision + 1, updated_at=now()",
        )
        .bind(workspace_id)
        .bind(mode.stored())
        .bind(serde_json::json!(selection))
        .bind(serde_json::json!(order))
        .bind(scoped.org_id())
        .execute(&mut *tx)
        .await?;
        if let Some(saved) = &edit.selections {
            // The whole set, replaced. A saved selection is a small named list
            // and the sheet writes all of them together; reconciling row by row
            // would be a merge nobody asked for.
            let keep: Vec<String> = saved.iter().filter_map(|s| s.id.clone()).collect();
            sqlx::query(
                "DELETE FROM workspace_limit_selections \
                  WHERE workspace_id=$1 AND org_id=$2 AND NOT (id = ANY($3))",
            )
            .bind(workspace_id)
            .bind(scoped.org_id())
            .bind(&keep)
            .execute(&mut *tx)
            .await?;
            /* **Creating and updating are two statements, and they used to be
            one.** `ON CONFLICT (id) DO UPDATE` matches on a globally unique
            id and nothing else, so an update branch reached by a caller who
            happened to know another workspace's saved-selection id rewrote
            *that* row — keeping its `workspace_id` and `org_id`, so the write
            landed in another workspace and, where a database holds more than
            one, in another organisation. Reproduced in review: an
            `attacker_org` write changed `victim_org`'s saved set.

            An id supplied by the caller now only ever reaches a scoped
            `UPDATE`, which matches on `(id, workspace_id, org_id)` and
            therefore cannot name a row outside the workspace being edited. An
            entry with no id is a new one and gets a server-generated id, so
            the two acts are not reachable from each other. */
            for one in saved {
                match &one.id {
                    Some(id) => {
                        let touched = sqlx::query(
                            "UPDATE workspace_limit_selections \
                                SET name=$4, account_ids=$5 \
                              WHERE id=$1 AND workspace_id=$2 AND org_id=$3",
                        )
                        .bind(id)
                        .bind(workspace_id)
                        .bind(scoped.org_id())
                        .bind(one.name.as_deref().map(str::trim))
                        .bind(serde_json::json!(one.account_ids))
                        .execute(&mut *tx)
                        .await?;
                        // Named a row this workspace does not own. Refused
                        // rather than quietly created under a borrowed id:
                        // the id came from somewhere, and somewhere is the
                        // interesting part.
                        if touched.rows_affected() == 0 {
                            return Err(Refused::NoSuchSelection.into());
                        }
                    }
                    None => {
                        sqlx::query(
                            "INSERT INTO workspace_limit_selections \
                                 (id, workspace_id, org_id, name, account_ids) \
                             SELECT $1, w.id, w.org_id, $3, $4 FROM workspaces w \
                              WHERE w.id=$2 AND w.org_id=$5",
                        )
                        .bind(format!("sel_{}", ulid::Ulid::new()))
                        .bind(workspace_id)
                        .bind(one.name.as_deref().map(str::trim))
                        .bind(serde_json::json!(one.account_ids))
                        .bind(scoped.org_id())
                        .execute(&mut *tx)
                        .await?;
                    }
                }
            }
        }
        tx.commit().await?;
        Ok(Some(self.of_workspace(workspace_id).await?))
    }

    /// Turn automatic switching off, naming the plan that failed and when.
    ///
    /// **Only for a genuine failure.** A transient one never reaches here —
    /// see `accounts::fallback_tick`, which is the one caller and where the two
    /// are told apart.
    pub async fn stop(&self, workspace_id: &str, account_id: Option<&str>) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "INSERT INTO workspace_limit_policies \
                 (workspace_id, org_id, switching_enabled, \
                  stopped_account_id, stopped_at) \
             SELECT w.id, w.org_id, false, $2, now() FROM workspaces w \
              WHERE w.id=$1 AND w.org_id=$3 \
             ON CONFLICT (workspace_id) DO UPDATE SET \
                switching_enabled=false, stopped_account_id=excluded.stopped_account_id, \
                stopped_at=now(), revision=workspace_limit_policies.revision + 1, \
                updated_at=now()",
        )
        .bind(workspace_id)
        .bind(account_id)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// Switching back on, and the notice cleared with it.
    pub async fn resume(&self, person: &str, workspace_id: &str) -> Result<Option<Policy>> {
        if !self.may(person, workspace_id, Level::Writer).await? {
            return Ok(None);
        }
        let scoped = self.scoped().await?;
        sqlx::query(
            "UPDATE workspace_limit_policies \
                SET switching_enabled=true, stopped_account_id=NULL, \
                    stopped_at=NULL, revision=revision + 1, updated_at=now() \
              WHERE workspace_id=$1 AND org_id=$2",
        )
        .bind(workspace_id)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(Some(self.of_workspace(workspace_id).await?))
    }
}

/// What a selection and an order have to be true of each other.
fn check(selection: &[String], order: &[String]) -> Result<()> {
    if selection.len() > SELECTION_LIMIT {
        return Err(Refused::TooMany.into());
    }
    let mut seen = std::collections::HashSet::new();
    for id in selection {
        if !seen.insert(id) {
            return Err(Refused::Repeated.into());
        }
    }
    let mut ordered = std::collections::HashSet::new();
    for id in order {
        if !ordered.insert(id) {
            return Err(Refused::Repeated.into());
        }
        // The order is a way of sorting the boundary, never a way past it.
        if !selection.contains(id) {
            return Err(Refused::OrderOutsideSelection.into());
        }
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Stored {
    revision: i64,
    mode: String,
    selection: serde_json::Value,
    order: serde_json::Value,
    switching_enabled: bool,
    stopped_account_id: Option<String>,
    stopped_at: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(sqlx::FromRow)]
struct StoredSelection {
    id: String,
    name: Option<String>,
    account_ids: serde_json::Value,
}

impl Stored {
    fn into_policy(self, saved: Vec<StoredSelection>) -> Policy {
        Policy {
            // An unreadable mode is `smart` rather than an error: the column
            // has a check constraint, so this is unreachable short of a direct
            // write, and a policy that will not decode would take the whole
            // workspace with it.
            mode: Mode::parse(&self.mode).unwrap_or(Mode::Smart),
            selection: serde_json::from_value(self.selection).unwrap_or_default(),
            order: serde_json::from_value(self.order).unwrap_or_default(),
            revision: self.revision,
            hidden: 0,
            switching_enabled: self.switching_enabled,
            stopped: self.stopped_at.map(|at| Stopped {
                account_id: self.stopped_account_id,
                at,
            }),
            selections: saved
                .into_iter()
                .map(|s| SavedSelection {
                    id: Some(s.id),
                    name: s.name,
                    account_ids: serde_json::from_value(s.account_ids).unwrap_or_default(),
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(of: &[&str]) -> Vec<String> {
        of.iter().map(|s| s.to_string()).collect()
    }

    /// **The single thing the feature must never do.** Whatever the mode and
    /// whatever is in the order, the chain is a subset of the selection.
    #[test]
    fn nothing_outside_the_selection_is_ever_in_the_chain() {
        for mode in [Mode::Smart, Mode::Manual, Mode::Ask] {
            let policy = Policy {
                mode,
                selection: ids(&["a", "b"]),
                // A stale order naming a plan that has since been unticked.
                order: ids(&["c", "b", "a"]),
                ..Policy::default()
            };
            let chain = policy.chain();
            assert!(
                chain.iter().all(|id| policy.authorises(id)),
                "{mode:?}: {chain:?} reached outside the selection"
            );
            assert!(!chain.contains(&"c"), "{mode:?} reached an unticked plan");
        }
    }

    #[test]
    fn manual_runs_the_saved_order_first_and_then_whatever_was_ticked_since() {
        let policy = Policy {
            mode: Mode::Manual,
            selection: ids(&["a", "b", "c"]),
            order: ids(&["c", "a"]),
            ..Policy::default()
        };
        assert_eq!(policy.chain(), vec!["c", "a", "b"]);
    }

    /// An empty selection is a valid state and means work cannot start. It is
    /// not "anything goes".
    #[test]
    fn an_empty_selection_authorises_nothing() {
        let policy = Policy::default();
        assert!(policy.chain().is_empty());
        assert!(!policy.authorises("a"));
    }

    #[test]
    fn an_order_may_only_sort_what_is_ticked() {
        assert!(check(&ids(&["a", "b"]), &ids(&["b", "a"])).is_ok());
        assert!(check(&ids(&["a"]), &ids(&["b"])).is_err());
        assert!(check(&ids(&["a", "a"]), &[]).is_err());
        assert!(check(&ids(&["a"]), &ids(&["a", "a"])).is_err());
    }
}

/// **Does the migration keep what people already saved?**
///
/// The one question a migration that folds two systems into one has to answer,
/// and the one an empty database cannot be asked. Every other test here starts
/// from a database with every migration applied, so the rows it sees were
/// written by this ticket's own code — and a fold that quietly dropped an
/// order somebody typed would pass all of them.
///
/// So these apply the real migrations in order, stop **before** this ticket's,
/// seed `agent_fallbacks` the way an existing installation holds it, and then
/// apply that file as it ships — `m.sql`, straight out of `migrations/server/`,
/// never a hand-written equivalent that could drift from it.
///
/// One fixture per pre-existing shape: enabled with an order, disabled with a
/// list, and absent.
#[cfg(test)]
mod across_the_migration {
    use sqlx::Executor;

    /// The migration this ticket ships.
    ///
    /// Named once and asserted to exist: a file renamed without this being
    /// changed would leave the test applying everything and seeding nothing,
    /// which passes.
    const THIS_ONE: i64 = 20261205140000;

    /// A schema with every migration *before* this ticket's applied to it.
    async fn as_it_was() -> sqlx::PgPool {
        let schema = format!("test_{}", ulid::Ulid::new().to_string().to_lowercase());
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(2)
            .after_connect(move |conn, _| {
                let schema = schema.clone();
                Box::pin(async move {
                    conn.execute(format!("CREATE SCHEMA IF NOT EXISTS {schema}").as_str())
                        .await?;
                    conn.execute(format!("SET search_path TO {schema}, public").as_str())
                        .await?;
                    Ok(())
                })
            })
            .connect(&crate::db::pool::test_url())
            .await
            .expect("these tests need Postgres. Start it with `just db`, or set DATABASE_URL");
        let mut applied = 0;
        for m in sqlx::migrate!("../../migrations/server").iter() {
            if m.version >= THIS_ONE {
                break;
            }
            sqlx::raw_sql(&m.sql)
                .execute(&pool)
                .await
                .unwrap_or_else(|e| panic!("applying {}: {e}", m.version));
            applied += 1;
        }
        assert!(
            applied > 0,
            "nothing ran before {THIS_ONE} — the version in this test does not match any file"
        );
        pool
    }

    /// The migration under test, as it ships.
    async fn and_then_this_ticket(pool: &sqlx::PgPool) {
        let this = sqlx::migrate!("../../migrations/server")
            .iter()
            .find(|m| m.version == THIS_ONE)
            .unwrap_or_else(|| {
                panic!("no migration {THIS_ONE} — it was renamed and this test was not")
            })
            .clone();
        sqlx::raw_sql(&this.sql)
            .execute(pool)
            .await
            .expect("the migration this ticket ships");
    }

    /// An organisation with a person, a machine and two connected
    /// subscriptions, filed in that person's own space.
    ///
    /// Written out rather than reached through `Db`, because `Db` runs every
    /// migration including the one under test.
    async fn an_installation(pool: &sqlx::PgPool) {
        for sql in [
            "INSERT INTO organizations (id, name) VALUES ('org', 'org')",
            "INSERT INTO principals (id, org_id, kind, slug, name) \
             VALUES ('p_kevin', 'org', 'user', 'kevin', 'kevin')",
            "INSERT INTO users (id, org_id, username, password_hash) \
             VALUES ('p_kevin', 'org', 'kevin', 'x')",
            "INSERT INTO hosts (id, org_id, name, state, compute, path, created_by) \
             VALUES ('h', 'org', 'fire-01', 'Online', '{}'::jsonb, 'u.kevin'::ltree, 'p_kevin')",
            "INSERT INTO agent_accounts \
                 (id, user_id, org_id, kind, name, mode, credential_key, state, enabled, path) \
             VALUES ('acct_a', 'p_kevin', 'org', 'ClaudeCode', 'Personal', 'Subscription', \
                     'acct_a', 'connected', true, 'u.kevin.acct_a'::ltree), \
                    ('acct_b', 'p_kevin', 'org', 'ClaudeCode', 'Startup', 'Subscription', \
                     'acct_b', 'connected', true, 'u.kevin.acct_b'::ltree), \
                    ('acct_c', 'p_kevin', 'org', 'Codex', 'Work', 'Subscription', \
                     'acct_c', 'connected', true, 'u.kevin.acct_c'::ltree)",
        ] {
            sqlx::query(sql)
                .execute(pool)
                .await
                .unwrap_or_else(|e| panic!("seeding: {e}"));
        }
    }

    /// A workspace with one session in it.
    async fn a_workspace(pool: &sqlx::PgPool, id: &str) {
        sqlx::query(
            "INSERT INTO workspaces (id, org_id, host_id, created_by, name, path) \
             VALUES ($1, 'org', 'h', 'p_kevin', $1, ('u.kevin.' || $1)::ltree)",
        )
        .bind(id)
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("seeding workspace {id}: {e}"));
    }

    /// A session in that workspace, with the fallback row it saved.
    async fn a_session_with(
        pool: &sqlx::PgPool,
        workspace: &str,
        id: &str,
        fallback: Option<(bool, &[&str], &str)>,
    ) {
        // `number` is claimed by the application from a per-organisation
        // counter since `20261204120000`, so the column has no default to fall
        // back on and a seed has to name one. Derived from the id's length so
        // two sessions in one fixture never collide.
        sqlx::query(
            "INSERT INTO sessions \
                 (id, user_id, org_id, workspace_id, title, prompt, agent, status, number) \
             VALUES ($1, 'p_kevin', 'org', $2, $1, 'do it', 'ClaudeCode', 'HandedBack', \
                     (SELECT coalesce(max(number), 0) + 1 FROM sessions))",
        )
        .bind(id)
        .bind(workspace)
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("seeding session {id}: {e}"));
        if let Some((enabled, ids, at)) = fallback {
            sqlx::query(
                "INSERT INTO agent_fallbacks (session_id, org_id, enabled, account_ids, updated_at) \
                 VALUES ($1, 'org', $2, $3, $4::timestamptz)",
            )
            .bind(id)
            .bind(enabled)
            .bind(serde_json::json!(ids))
            .bind(at)
            .execute(pool)
            .await
            .unwrap_or_else(|e| panic!("seeding a fallback on {id}: {e}"));
        }
    }

    async fn policy(pool: &sqlx::PgPool, workspace: &str) -> (String, Vec<String>, Vec<String>) {
        let row: (String, serde_json::Value, serde_json::Value) = sqlx::query_as(
            "SELECT mode, selection, \"order\" FROM workspace_limit_policies WHERE workspace_id=$1",
        )
        .bind(workspace)
        .fetch_one(pool)
        .await
        .unwrap_or_else(|e| panic!("every workspace gets exactly one policy ({workspace}): {e}"));
        (
            row.0,
            serde_json::from_value(row.1).unwrap(),
            serde_json::from_value(row.2).unwrap(),
        )
    }

    /// **The headline.** Each pre-existing shape folds into the policy the
    /// scope contract names, and the order somebody typed survives it exactly.
    #[tokio::test]
    async fn every_saved_fallback_shape_folds_into_the_policy_it_should() {
        let pool = as_it_was().await;
        an_installation(&pool).await;

        // Enabled, with an order somebody typed. The order was deliberate.
        a_workspace(&pool, "w_on").await;
        a_session_with(
            &pool,
            "w_on",
            "s_on",
            Some((true, &["acct_b", "acct_a"], "2026-11-01T10:00:00Z")),
        )
        .await;

        // Drawn up and left off. The list exists; the consent to move without
        // being asked was never given.
        a_workspace(&pool, "w_off").await;
        a_session_with(
            &pool,
            "w_off",
            "s_off",
            Some((false, &["acct_a", "acct_c"], "2026-11-01T10:00:00Z")),
        )
        .await;

        // Nothing saved at all, which is almost every workspace there is.
        a_workspace(&pool, "w_none").await;
        a_session_with(&pool, "w_none", "s_none", None).await;

        and_then_this_ticket(&pool).await;

        assert_eq!(
            policy(&pool, "w_on").await,
            (
                "manual".to_string(),
                vec!["acct_b".to_string(), "acct_a".to_string()],
                vec!["acct_b".to_string(), "acct_a".to_string()],
            ),
            "an enabled fallback is a Manual policy over exactly that order"
        );
        assert_eq!(
            policy(&pool, "w_off").await,
            (
                "ask".to_string(),
                vec!["acct_a".to_string(), "acct_c".to_string()],
                Vec::<String>::new(),
            ),
            "a disabled one contributes its list and nothing else"
        );

        // D4, which is the behaviour change: Smart over everything that person
        // could already spend.
        let (mode, selection, order) = policy(&pool, "w_none").await;
        assert_eq!(mode, "smart");
        assert!(
            order.is_empty(),
            "Smart sorts the list; it does not store one"
        );
        let mut found = selection.clone();
        found.sort();
        assert_eq!(
            found,
            vec![
                "acct_a".to_string(),
                "acct_b".to_string(),
                "acct_c".to_string()
            ],
            "every account already usable in that workspace"
        );
    }

    /// Several sessions in one workspace disagreeing: the most recently
    /// updated row wins and the rest are discarded.
    #[tokio::test]
    async fn the_most_recently_updated_row_wins_and_the_others_are_discarded() {
        let pool = as_it_was().await;
        an_installation(&pool).await;
        a_workspace(&pool, "w").await;
        a_session_with(
            &pool,
            "w",
            "s_old",
            Some((true, &["acct_a"], "2026-10-01T09:00:00Z")),
        )
        .await;
        a_session_with(
            &pool,
            "w",
            "s_new",
            Some((false, &["acct_b", "acct_c"], "2026-11-20T09:00:00Z")),
        )
        .await;
        a_session_with(
            &pool,
            "w",
            "s_middle",
            Some((true, &["acct_c"], "2026-10-15T09:00:00Z")),
        )
        .await;

        and_then_this_ticket(&pool).await;

        assert_eq!(
            policy(&pool, "w").await,
            (
                "ask".to_string(),
                vec!["acct_b".to_string(), "acct_c".to_string()],
                Vec::<String>::new(),
            ),
            "the newest row decides both the mode and the selection"
        );
        let how_many: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM workspace_limit_policies WHERE workspace_id='w'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(how_many, 1, "one workspace, one policy");
    }

    /// An account somebody cannot reach is not ticked for them.
    ///
    /// The bound on D4: turning the feature on for everybody must not hand
    /// anybody a colleague's subscription. A plan filed in a directory this
    /// person holds no grant in is not theirs to spend, so it is not in the
    /// selection the migration writes.
    #[tokio::test]
    async fn turning_smart_on_does_not_tick_somebody_elses_plan() {
        let pool = as_it_was().await;
        an_installation(&pool).await;
        for sql in [
            "INSERT INTO principals (id, org_id, kind, slug, name) \
             VALUES ('p_ana', 'org', 'user', 'ana', 'ana')",
            "INSERT INTO users (id, org_id, username, password_hash) \
             VALUES ('p_ana', 'org', 'ana', 'x')",
            "INSERT INTO agent_accounts \
                 (id, user_id, org_id, kind, name, mode, credential_key, state, enabled, path) \
             VALUES ('acct_ana', 'p_ana', 'org', 'ClaudeCode', 'Ana', 'Subscription', \
                     'acct_ana', 'connected', true, 'u.ana.acct_ana'::ltree)",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        a_workspace(&pool, "w").await;
        a_session_with(&pool, "w", "s", None).await;

        and_then_this_ticket(&pool).await;

        let (_, selection, _) = policy(&pool, "w").await;
        assert!(
            !selection.contains(&"acct_ana".to_string()),
            "a colleague's plan is not ticked by a migration: {selection:?}"
        );
    }

    /// A disabled or half-connected account is not ticked either — the
    /// migration asks the question `spendable` asks, not "every row there is".
    #[tokio::test]
    async fn turning_smart_on_skips_a_plan_that_is_not_connected() {
        let pool = as_it_was().await;
        an_installation(&pool).await;
        sqlx::query("UPDATE agent_accounts SET enabled=false WHERE id='acct_b'")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE agent_accounts SET state='pending' WHERE id='acct_c'")
            .execute(&pool)
            .await
            .unwrap();
        a_workspace(&pool, "w").await;
        a_session_with(&pool, "w", "s", None).await;

        and_then_this_ticket(&pool).await;

        assert_eq!(
            policy(&pool, "w").await.1,
            vec!["acct_a".to_string()],
            "only the one that is enabled and connected"
        );
    }

    /// The two profile columns are gone, and the table they were on is
    /// otherwise untouched.
    #[tokio::test]
    async fn the_profile_limit_columns_are_dropped() {
        let pool = as_it_was().await;
        an_installation(&pool).await;
        let before: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM information_schema.columns \
              WHERE table_schema = current_schema() AND table_name='roles' \
                AND column_name IN ('on_usage_limit','on_child_limit')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(before, 2, "they were there to drop");

        and_then_this_ticket(&pool).await;

        let after: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM information_schema.columns \
              WHERE table_schema = current_schema() AND table_name='roles' \
                AND column_name IN ('on_usage_limit','on_child_limit')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(after, 0, "and they are gone");
    }
}

/// **A new workspace starts on what you last chose, and an existing one is
/// never re-read from it.**
///
/// Seed-once, not inherit. The second half is the one that matters: a
/// remembered default that kept being consulted would be the
/// inherited-and-overridable value `docs/delegation.md` rules out, and the
/// workspace's own row would stop being the answer.
#[cfg(test)]
mod the_remembered_default {
    use super::*;

    /// A person, a machine and a workspace, written out rather than launched:
    /// what is being tested is the seeding, not the launch.
    async fn a_workspace(db: &crate::db::Db, owner: &str, id: &str) {
        let host = db.ensure_test_host("test", owner).await.unwrap();
        sqlx::query(
            "INSERT INTO workspaces (id, org_id, host_id, created_by, name, path) \
             SELECT $1, h.org_id, h.id, $2, $1, ('u.' || (SELECT slug FROM principals \
                 WHERE id=$2) || '.' || $1)::ltree FROM hosts h WHERE h.id=$3",
        )
        .bind(id)
        .bind(owner)
        .bind(host.id.as_str())
        .execute(db.pool())
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_new_workspace_starts_on_what_was_last_chosen() {
        let (db, owner) = crate::db::Db::open_for_test_owned().await.unwrap();
        let limits = Limits::new(db.pool().clone());

        // Nobody has said anything yet, so a new workspace falls back to
        // everything this person can spend.
        assert!(limits.default_for(&owner).await.unwrap().is_none());
        a_workspace(&db, &owner, "w_first").await;
        limits
            .ensure("w_first", &owner, &["acme".into(), "beta".into()])
            .await
            .unwrap();
        let first = limits.of_workspace("w_first").await.unwrap();
        assert_eq!(first.mode, Mode::Smart);
        assert_eq!(
            first.selection,
            vec!["acme".to_string(), "beta".to_string()]
        );

        // Then they scope the next one to a single client, from the
        // new-workspace bar.
        limits
            .remember_default(
                &owner,
                &PolicyEdit {
                    mode: Some(Mode::Manual),
                    selection: Some(vec!["acme".into()]),
                    order: Some(vec!["acme".into()]),
                    ..PolicyEdit::default()
                },
                &Policy::default(),
            )
            .await
            .unwrap();
        a_workspace(&db, &owner, "w_second").await;
        limits
            .ensure("w_second", &owner, &["acme".into(), "beta".into()])
            .await
            .unwrap();
        let second = limits.of_workspace("w_second").await.unwrap();
        assert_eq!(second.mode, Mode::Manual, "the remembered mode");
        assert_eq!(
            second.selection,
            vec!["acme".to_string()],
            "and the remembered selection, rather than everything spendable"
        );
        assert_eq!(second.order, vec!["acme".to_string()]);

        // **Seeded once.** The first workspace is untouched by a default set
        // after it was made.
        assert_eq!(
            limits.of_workspace("w_first").await.unwrap().selection,
            vec!["acme".to_string(), "beta".to_string()],
            "a workspace that exists is governed by its own row"
        );
        // And seeding is idempotent: a child joining a workspace reads the
        // policy that is there rather than replacing it.
        limits
            .ensure("w_second", &owner, &["beta".into()])
            .await
            .unwrap();
        assert_eq!(
            limits.of_workspace("w_second").await.unwrap().selection,
            vec!["acme".to_string()]
        );
    }

    /// **Changing a workspace's policy does not change the default.**
    ///
    /// The distinction the surface exists for. One place says *kept for new
    /// workspaces* and the other says nothing, and a change in the second
    /// leaking into the first would make the first a lie.
    #[tokio::test]
    async fn setting_a_policy_on_a_workspace_is_not_setting_the_default() {
        let (db, owner) = crate::db::Db::open_for_test_owned().await.unwrap();
        let limits = Limits::new(db.pool().clone());
        limits
            .remember_default(
                &owner,
                &PolicyEdit {
                    selection: Some(vec!["acme".into()]),
                    ..PolicyEdit::default()
                },
                &Policy::default(),
            )
            .await
            .unwrap();
        a_workspace(&db, &owner, "w").await;
        limits.ensure("w", &owner, &["acme".into()]).await.unwrap();

        limits
            .change(
                &owner,
                "w",
                &PolicyEdit {
                    mode: Some(Mode::Ask),
                    selection: Some(vec!["beta".into()]),
                    ..PolicyEdit::default()
                },
            )
            .await
            .unwrap()
            .expect("their own workspace");

        let remembered = limits.default_for(&owner).await.unwrap().unwrap();
        assert_eq!(
            remembered.selection,
            vec!["acme".to_string()],
            "the default is untouched by a change to one workspace"
        );
        assert_eq!(remembered.mode, Mode::Smart);
    }

    /// **What the bar was shown is what the workspace gets.**
    ///
    /// The property the `new-workspace` endpoint exists to make true. It and
    /// `ensure` are the same call, so this is really a guard against somebody
    /// later re-deriving the seed in one of the two places — which is exactly
    /// how the client-side mirror this replaced came to exist.
    #[tokio::test]
    async fn the_policy_shown_before_a_workspace_exists_is_the_one_it_gets() {
        let (db, owner) = crate::db::Db::open_for_test_owned().await.unwrap();
        let limits = Limits::new(db.pool().clone());
        let spendable = ["acme".to_string(), "beta".to_string()];

        // Nothing remembered: the answer is Smart over everything spendable,
        // and it is an answer rather than a null.
        let shown = limits.seed_for(&owner, &spendable).await.unwrap();
        assert_eq!(shown.mode, Mode::Smart);
        assert_eq!(shown.selection, spendable.to_vec());
        a_workspace(&db, &owner, "w_one").await;
        limits.ensure("w_one", &owner, &spendable).await.unwrap();
        let got = limits.of_workspace("w_one").await.unwrap();
        assert_eq!(
            (got.mode, got.selection, got.order),
            (shown.mode, shown.selection, shown.order)
        );

        // And with something remembered, still the same on both sides.
        limits
            .remember_default(
                &owner,
                &PolicyEdit {
                    mode: Some(Mode::Manual),
                    selection: Some(vec!["beta".into()]),
                    order: Some(vec!["beta".into()]),
                    ..PolicyEdit::default()
                },
                &Policy::default(),
            )
            .await
            .unwrap();
        let shown = limits.seed_for(&owner, &spendable).await.unwrap();
        a_workspace(&db, &owner, "w_two").await;
        limits.ensure("w_two", &owner, &spendable).await.unwrap();
        let got = limits.of_workspace("w_two").await.unwrap();
        assert_eq!(shown.mode, Mode::Manual);
        assert_eq!(
            (got.mode, got.selection, got.order),
            (shown.mode, shown.selection, shown.order)
        );
    }

    /// An empty remembered selection is an answer, and a different one from
    /// never having said.
    #[tokio::test]
    async fn ticking_nothing_is_remembered_as_ticking_nothing() {
        let (db, owner) = crate::db::Db::open_for_test_owned().await.unwrap();
        let limits = Limits::new(db.pool().clone());
        limits
            .remember_default(
                &owner,
                &PolicyEdit {
                    selection: Some(vec![]),
                    ..PolicyEdit::default()
                },
                &Policy::default(),
            )
            .await
            .unwrap();
        a_workspace(&db, &owner, "w").await;
        limits
            .ensure("w", &owner, &["acme".into(), "beta".into()])
            .await
            .unwrap();
        assert!(
            limits.of_workspace("w").await.unwrap().selection.is_empty(),
            "they ticked nothing, so nothing is authorised and work cannot start"
        );
    }
}
