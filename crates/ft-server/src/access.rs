//! Who may see what, and how much of it.
//!
//! One column used to answer this. Everything a person made carried their id,
//! and every read said `WHERE user_id = $me` — a complete answer to "is this
//! mine" and no answer to "may I see yours".
//!
//! Three nouns now, and they are the smallest set that says what a team says:
//!
//! * a **team** is a named group of people, so a grant given to five of them
//!   does not become five rows that drift apart when somebody joins;
//! * a **directory** is a named bag of things to hold a grant over, because
//!   nobody maintains a grant per workspace;
//! * a **grant** is: a person or a team, may look or work or administer, in a
//!   directory.
//!
//! **Everything has a path, and the path says who can reach it.** Two roots:
//! `u.<person>` is somebody's own space, needs no grant and has no row;
//! `d.<directory>` is a directory, and a grant on it reaches everything filed
//! under it. So "I administer what I just created" is not a rule in the code —
//! what somebody makes is born in their own root, where nobody else is.
//!
//! **Filing something into a directory hands it over.** The path is the only
//! statement of where a thing lives, so moving it is moving it; the person who
//! put it there keeps access as somebody the directory grants, and no more.
//! `created_by` is what survives the change of hands.
//!
//! **[`filed_where`] is the only place "may see this" is written down.** Every
//! read that enforces access builds its predicate from it. That is the whole
//! defence against the failure this module exists to prevent: not a wrong
//! design, but a query added next spring that forgets the predicate and quietly
//! returns everybody's rows. One function, and `grep` finds every caller.
//!
//! **An administrator of the organisation is not automatically a reader of it.**
//! They can create teams, make directories and hand out grants — somebody has
//! to be able to unstick a directory nobody can administer — but seeing
//! somebody's work means granting themselves, which leaves a row in the grant
//! list with their name on it. The alternative is an administrator who can read
//! every conversation on the installation and leaves no trace of having done
//! it.

use anyhow::{bail, Context, Result};
use ft_core::{DirectoryId, OrgId, ResourcePath, TeamId, UserId};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Row, Transaction};
use utoipa::ToSchema;

/// Said here as well as in `ft_core`, because a caller reaching for a level is
/// already reaching for this module.
pub use ft_core::{Level, SubjectKind};

/// Who a principal is being written for.
///
/// **Not [`SubjectKind`], which is the same distinction asked of a grant.**
/// That one answers *what kind of thing holds this grant* and is a column on
/// `grants`; this one answers *which row am I writing* and carries the id,
/// because after `20261215120000_a_principal_is_a_membership.sql` a person's
/// principal has two ids on it — `principals.id` and `principals.user_id` —
/// and nothing may let them disagree.
///
/// Today they agree for everybody: the backfill set `user_id = id` and
/// [`Access::provision_principal`] writes the account id into both. **That
/// equality is an artefact, not a fact to read.** It means *the organisation
/// this account was created in*, and a principal minted for a second
/// organisation will have an id of its own — a third variant here, which is a
/// compile error at `provision_principal`'s `match` until somebody writes the
/// column it needs.
#[derive(Debug, Clone, Copy)]
pub enum Whose<'a> {
    /// A person's own principal, in the organisation their account belongs to.
    Person(&'a UserId),
    /// A team's. It has no `user_id`, which is how `kind = 'user' AND user_id
    /// IS NULL` comes to mean *a person whose account has been deleted*
    /// rather than *a team*.
    Team(&'a TeamId),
    /// A person's principal in a **further** organisation — the one step 2
    /// makes reachable.
    ///
    /// Carries only the account, because the principal's own id cannot be it:
    /// `principals.id` is a primary key and their first principal has already
    /// taken that value. The id is minted inside
    /// [`Access::provision_principal_on`] so that no caller picks it.
    ///
    /// **This is the variant that makes `principals.id = users.id` stop being
    /// universal.** It remains true of everybody's *first* principal, which is
    /// why no existing row moves; it is false of these, which is why nothing
    /// may read the equality as a fact. See
    /// `docs/a-principal-per-membership.md`.
    PersonAlsoIn(&'a UserId),
}

/// The same question as [`filed_where`], asked once instead of once per row.
///
/// `filed_where` resolves a person's reach inside the predicate, so every row
/// re-runs it — including `directory_access`, which is a view over three
/// `UNION`ed selects. For a few hundred hosts that is free. On a fact table it
/// is the whole query: grouping a year of `consumption_events` took 2.0 s with
/// it and 29 ms without, and the difference was 51,298 evaluations of the same
/// handful of rows.
///
/// So the reach is resolved first, into [`REACHABLE`], and each row then asks a
/// containment question against a tiny materialised set. Same answer, measured:
/// see `reach_resolved_once_sees_exactly_what_filed_where_sees`.
///
/// **This does not replace `filed_where`.** Per-row is the right shape for a
/// query that already touches few rows, and it needs no prelude. Reach for this
/// one only where the row count is large enough to notice — and never write a
/// third version of the question.
pub fn reachable(person: usize, org: usize, at_least: Level) -> String {
    let rank = at_least.rank();
    format!(
        "reachable AS MATERIALIZED (\
             SELECT ('u.' || me.slug)::ltree AS prefix \
               FROM principals me \
              WHERE me.user_id = ${person} AND me.org_id = ${org} \
             UNION ALL \
             SELECT ('d.' || dd.slug)::ltree \
               FROM directories dd \
               JOIN directory_access da ON da.directory_id = dd.id \
              WHERE da.user_id = ${person} AND da.rank >= {rank} \
                AND dd.org_id = ${org}), \
         named AS MATERIALIZED (\
             SELECT 'u/' || me.slug AS key \
               FROM principals me \
              WHERE me.user_id = ${person} AND me.org_id = ${org} \
                AND me.retired_at IS NULL \
             UNION ALL \
             SELECT 't/' || p.slug \
               FROM team_members m JOIN principals p ON p.id = m.team_id \
              WHERE m.user_id = ${person} AND p.org_id = ${org})"
    )
}

/// The predicate that goes with [`reachable`]. Both, or neither.
///
/// It takes the person *and the organisation* [`reachable`] was given, for the
/// one reason [`filed_where`] does: `reachable` resolves names, and a name is
/// a tenant's. The organisation is the request's, bound as `${org}` — the two
/// must be the same pair or the prelude resolves one organisation's names and
/// the predicate judges another's rows.
///
/// **`_person` is deliberately unused and deliberately still a parameter.**
/// Every name this predicate decides by was resolved by [`reachable`] into
/// the two CTEs, so there is nothing left here for a person's id to do. What
/// the parameter is for is the pairing: a caller has to hand this function the
/// same person it handed the prelude, and dropping it would let the two drift
/// apart silently — a `reachable` built for one person with a `filed_within`
/// written for another is a predicate that reads as scoped and judges rows
/// against somebody else's reach. Keeping it costs one argument; the
/// alternative has no symptom.
pub fn filed_within(alias: &str, _person: usize, org: usize, at_least: Level) -> String {
    let rank = at_least.rank();
    format!(
        "({alias}.org_id = ${org} \
          AND (EXISTS (SELECT 1 FROM reachable r WHERE {alias}.path <@ r.prefix) \
               OR EXISTS (SELECT 1 FROM named n \
                           WHERE {alias}.extra_perms ? n.key \
                             AND level_rank({alias}.extra_perms ->> n.key) >= {rank})))"
    )
}

/// What "this is filed where they may look" means, as SQL.
///
/// **The one definition.** A read that enforces access calls this and pastes
/// the result into its `WHERE`; nothing else spells the condition out. The
/// reason is not tidiness — the dangerous mistake here is a query written next
/// spring that leaves the condition off altogether, and one function with one
/// set of callers is something a reviewer can check by grepping.
///
/// Four ways in, `OR`ed — which is the same as taking the most generous, and is
/// why two of them can never contradict each other:
///
/// * it is in **their own space**, `u.<their slug>.…`, which needs no grant and
///   no row — a personal root is implicit, and that is the whole of why there
///   is no per-person directory to create, own and clean up;
/// * it is in a **directory** they hold a grant on at `at_least`;
/// * the row **names them** in `extra_perms`;
/// * the row **names a team they are in**.
///
/// `<@` is "is a descendant of", against a GiST index. Only the first two
/// labels decide anything, so a path nested five deep costs the same as one
/// nested none — and there is no recursion, because depth grants nothing.
///
/// **Both exception clauses lead with a key test, and that is deliberate.**
/// `extra_perms ? key` and `?| keys` are what the GIN index can answer;
/// `level_rank(extra_perms ->> key) >= n` is an opaque expression over a dynamic
/// key and would be a sequential scan on every list query in the product. So the
/// index narrows to the few rows that name this person at all, and the level is
/// rechecked on those.
///
/// The team clause is **uncorrelated** — its subquery never mentions `{alias}` —
/// so Postgres builds the array of their team keys once and hits the index with
/// it, rather than walking `team_members` per candidate row.
///
/// It takes no kind. Every table a person can file has `path` and
/// `extra_perms`, and the question is the same for all of them, which is the
/// point.
///
/// **The organisation is bound, and it is the *request's* rather than the
/// person's.** `${org}` is the organisation `auth::admit` resolved and
/// `api::access::acting_in` handed over.
///
/// **It is cheaper than the subquery it replaces, which is worth recording
/// because the old form's cost was the thing its comment was most careful
/// about.** `org_of` was
/// `(SELECT me.org_id FROM principals me WHERE me.id = $person)` — correlated
/// with nothing, so Postgres hoisted it to an `InitPlan` and ran it once per
/// statement, leaving `org_id = <constant>` against the row. Measured on
/// `hosts`, that turned `Seq Scan … Filter` into `Index Scan using
/// hosts_path_unique (org_id, path), Index Cond: (org_id = (InitPlan
/// 1).col1)`. A bound parameter is that without the `InitPlan`: the same index
/// condition, one fewer node. Nothing about the plan got worse by taking the
/// organisation as a parameter.
///
/// What is lost is the old form's one safety property — it answered `NULL`
/// for a person who does not exist, and `org_id = NULL` is never true, so a
/// bad id reached nothing. `${org}` cannot be null, so **that fail-closed
/// behaviour now rests on the clauses**: each resolves the asker through
/// `principals` by `(user_id, org_id)`, and a person who is not in this
/// organisation matches no row in any of the four. Every one of the four clauses decides
/// by a *name* — a principal's slug in the first and the third, a directory's
/// in the second, a team principal's in the fourth — and every one of those
/// names is unique within an organisation and not across the installation,
/// since `principals_by_slug` and `directories_by_slug` are both
/// `(org_id, slug)`. So two organisations that each have an `admin` file at
/// the identical `u.admin` and name the identical `u/admin` key, and every
/// name has to be resolved in one organisation and matched against a row in
/// the same one.
///
/// ## The organisation is pinned in every clause, and that paragraph used to
/// say the opposite
///
/// **What this comment said until step 2 was that pinning the row alone was
/// *stronger* than an equality per clause**, on the grounds that a per-clause
/// equality "would hold only as long as a grant and a team membership never
/// cross an organisation". That argument was correct when it was written and
/// is false now, and the thing that changed is not the schema — it is the
/// world. It rested on an unstated premise: that the asker belongs to one
/// organisation, so *all* their grants and team memberships are in it and
/// pinning the row pins them too. A person with two principals breaks the
/// premise, and the clauses stop being pinned by anything.
///
/// **Measured rather than argued, on 17.11.** Ana is a member of two
/// organisations. Both have a team called `eng`, so both produce the
/// `extra_perms` key `t/eng`; both have a directory called `shared`, so both
/// are reached at the path `d.shared`.
///
/// | with only the row pinned | she reaches |
/// |---|---|
/// | in orgB's `eng` team, asking in orgA | **orgA's machine** that names `t/eng` |
/// | granted on orgB's `shared`, asking in orgA | **two orgA machines** under `d.shared` |
///
/// With `p.org_id = ${org}` and `dd.org_id = ${org}` added, both answer
/// nothing. So the equality is now *per clause as well as* on the row, which
/// is the shape the old comment rejected.
///
/// **It was not exploitable, and that distinction is worth keeping.** Both
/// figures above were taken as the table owner, which is a superuser, so
/// row-level security was bypassed. Through the real tenant path —
/// `firetower_tenant` with `firetower.org_id` set — both answer nothing even
/// *without* the fix, because `principals` and `directories` carry `org_id`
/// and the `org_isolation` policy, so Ana's orgB principal and orgB's
/// directory are invisible to a connection set to orgA. The control for that
/// is in the same run: put her in orgA's *own* `eng` team and the unpinned
/// clause matches, so the negatives are the policy working rather than a
/// clause that can never match.
///
/// So this is defence in depth, and the depth is the point: `grants` and
/// `team_members` carry no `org_id` and therefore no policy at all, and are
/// reachable only *through* the two tables that do. A future table that loses
/// its policy, or a caller that reaches this predicate through
/// `Pool::unguarded`, would have nothing else left. `isolation::surfaces`
/// deliberately runs with the policies off, which is where these clauses are
/// the only guard there is.
pub fn filed_where(alias: &str, person: usize, org: usize, at_least: Level) -> String {
    let rank = at_least.rank();
    format!(
        "({alias}.org_id = ${org} \
          AND (EXISTS (SELECT 1 FROM principals me \
                        WHERE me.user_id = ${person} AND me.org_id = ${org} \
                          AND {alias}.path <@ ('u.' || me.slug)::ltree) \
               OR EXISTS (SELECT 1 FROM directories dd \
                            JOIN directory_access da ON da.directory_id = dd.id \
                           WHERE da.user_id = ${person} AND da.rank >= {rank} \
                             AND dd.org_id = ${org} \
                             AND {alias}.path <@ ('d.' || dd.slug)::ltree) \
               OR ({alias}.extra_perms ? (SELECT 'u/' || me.slug FROM principals me \
                                           WHERE me.user_id = ${person} AND me.org_id = ${org} \
                                             AND me.retired_at IS NULL) \
                   AND level_rank({alias}.extra_perms ->> \
                         (SELECT 'u/' || me.slug FROM principals me \
                           WHERE me.user_id = ${person} AND me.org_id = ${org})) \
                       >= {rank}) \
               OR ({alias}.extra_perms ?| (SELECT array_agg('t/' || p.slug) \
                                             FROM team_members m \
                                             JOIN principals p ON p.id = m.team_id \
                                            WHERE m.user_id = ${person} \
                                              AND p.org_id = ${org}) \
                   AND EXISTS (SELECT 1 FROM jsonb_each_text({alias}.extra_perms) e \
                                WHERE level_rank(e.value) >= {rank} \
                                  AND e.key = ANY (SELECT 't/' || p.slug \
                                                     FROM team_members m \
                                                     JOIN principals p ON p.id = m.team_id \
                                                    WHERE m.user_id = ${person} \
                                                      AND p.org_id = ${org})))))"
    )
}

/// Whether an **attached** row is sealed against a directory this person holds
/// `at_least` on.
///
/// The other half of [`filed_where`], and only the other half: that predicate
/// decides by `path`, and an attached row has none — `path IS NULL` is what
/// *attached* means. An environment's variables and an agent account's
/// credential are sealed against the root the thing they belong to is under,
/// so the owner column is a root's id and the question "may this person reach
/// it" is the question "do they hold the level on that root".
///
/// **`path IS NULL` is in the predicate rather than left to the caller**, so
/// nothing with a path can be decided by two rules at once. A filed secret
/// carries both an owner and a path, and [`filed_where`] is the answer for it;
/// adding a second route to the same row is how two answers start disagreeing
/// about one grant.
///
/// Only the directory half, because the personal half is already the owner
/// equality every caller writes beside this — a row sealed against somebody's
/// own root has their principal as its owner.
///
/// `owner` rather than an aliased column name, because the only table with one
/// is `secrets`: this is a predicate about a vault row, written here with
/// [`filed_where`] so the directory join is spelled once.
pub fn sealed_under(alias: &str, person: usize, org: usize, at_least: Level) -> String {
    let rank = at_least.rank();
    format!(
        "({alias}.path IS NULL           AND EXISTS (SELECT 1 FROM directories dd                         JOIN directory_access da ON da.directory_id = dd.id                        WHERE da.user_id = ${person} AND da.rank >= {rank}                          AND dd.org_id = ${org} AND dd.id = {alias}.owner))"
    )
}

/// A level as the database spells it.
///
/// Its own function so the error becomes this crate's, with the column named:
/// a row that will not decode is a schema disagreement, and "viewer, writer or
/// admin" alone does not say where to look.
fn parse_level(stored: &str) -> Result<Level> {
    Level::parse(stored).map_err(|e| anyhow::anyhow!("reading a grant: {e}"))
}

fn parse_subject(stored: &str) -> Result<SubjectKind> {
    SubjectKind::parse(stored).map_err(|e| anyhow::anyhow!("reading a grant: {e}"))
}

/// What every read of a directory selects.
///
/// The counts are `<@` against each kind's path index — "everything filed under
/// this root" — which is the same question the access check asks and the reason
/// a directory needs no join to know what it holds.
///
/// **And each one names an organisation.** `directories_by_slug` is
/// `(org_id, slug)`, so `d.shared` is a root two organisations can both have,
/// and a count matching on the path alone would tell one of them how much work
/// the other has filed there. `secrets` is counted the same way: it gained its
/// `org_id` with the vault's own slice, and a path there is `d.<slug>` on a
/// slug that is unique only within an organisation.
fn directory_columns(org: usize) -> String {
    format!(
        "d.id, d.name, d.slug, \
     (SELECT count(*) FROM workspaces     x WHERE x.path <@ ('d.' || d.slug)::ltree AND x.org_id = ${org}) AS workspaces, \
     (SELECT count(*) FROM hosts          x WHERE x.path <@ ('d.' || d.slug)::ltree AND x.org_id = ${org}) AS hosts, \
     (SELECT count(*) FROM agent_accounts x WHERE x.path <@ ('d.' || d.slug)::ltree AND x.org_id = ${org}) AS agent_accounts, \
     (SELECT count(*) FROM secrets        x WHERE x.path <@ ('d.' || d.slug)::ltree AND x.org_id = ${org}) AS secrets, \
     (SELECT count(*) FROM skills         x WHERE x.path <@ ('d.' || d.slug)::ltree AND x.org_id = ${org}) AS skills, \
     (SELECT count(*) FROM projects       x WHERE x.path <@ ('d.' || d.slug)::ltree AND x.org_id = ${org}) AS projects, \
     (SELECT count(*) FROM environments   x WHERE x.path <@ ('d.' || d.slug)::ltree AND x.org_id = ${org}) AS environments"
    )
}

/// A named group of people.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Team {
    pub id: TeamId,
    pub name: String,
    /// True for the one team that is everybody in the organisation. It has no
    /// membership rows: whoever exists now is who it means.
    pub everyone: bool,
    /// How many people are in it. The whole organisation, for `everyone`.
    pub members: i64,
}

/// A bag of things a grant is held over.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Directory {
    pub id: DirectoryId,
    pub name: String,
    /// What appears in a path. Derived from the name once, and stable after —
    /// renaming a directory must not rewrite every path underneath it.
    pub slug: String,

    /// What the person asking may do here. Absent when nothing was asked for.
    pub level: Option<Level>,
    /// What is filed here, so a list can say so and a deletion can refuse.
    pub workspaces: i64,
    pub hosts: i64,
    pub agent_accounts: i64,
    pub secrets: i64,
    pub skills: i64,
    /// **Counted so a directory holding one cannot be deleted.** Directory
    /// slugs are reusable, and §5 of the ADR says that exemption "rests
    /// entirely on `delete_directory` requiring emptiness" — nothing can be
    /// pointing at `d/backend` at the moment it dies. A project is Placed and
    /// can be filed in one now, so leaving it out of this count would free
    /// the slug with `d.backend.acme` still on it, and the next `Backend`
    /// would inherit somebody else's project along with whatever is in it.
    pub projects: i64,
    /// **Counted so a directory holding one cannot be deleted**, for exactly
    /// the reason a project is: a directory slug is reusable, and that
    /// exemption rests entirely on `delete_directory` requiring emptiness. An
    /// environment left at `d.backend.acme_ci` after the directory died would
    /// be handed to the next `Backend` somebody made — along with a setup
    /// script and a set of variables nobody there chose.
    pub environments: i64,
}

impl Directory {
    /// Whether anything at all is filed here.
    pub fn holds_anything(&self) -> bool {
        self.workspaces
            + self.hosts
            + self.agent_accounts
            + self.secrets
            + self.skills
            + self.projects
            + self.environments
            > 0
    }
}

/// How somebody came by the access they have to a directory.
///
/// Not `Route`, which is taken: the sharing sheet already has one, meaning
/// *owner, directory or exception*. Two schemas of the same name do not
/// collide loudly — one silently replaces the other in every generated client,
/// and the first sign is a field typed as something unrelated.
///
/// Flattened, `directory_access` answers *what* they may do and loses *why* —
/// which is the only thing that matters when the question is how to take it
/// away. Revoking a grant that was never theirs to begin with changes nothing;
/// the team is what has to be left.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", tag = "how")]
pub enum HowReached {
    /// A grant naming them.
    Direct,
    /// A grant naming a team they are in.
    Team { name: String },
    /// A grant naming the team that is everybody. Leaving is not possible;
    /// only the grant can go.
    Everyone,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReachedDirectory {
    pub directory_id: String,
    pub name: String,
    pub slug: String,
    /// The most generous of the routes below.
    pub level: Level,
    pub through: Vec<HowReached>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Named {
    pub kind: FiledKind,
    pub id: String,
    pub name: String,
    pub level: Level,
    /// Named personally, or through a team they are in.
    pub through: HowReached,
}

/// Everything one person can reach, and everything that is theirs.
///
/// **Answered for a person, which is the opposite of how access is stored.**
/// Every other read asks "may this person see this thing" and lets
/// [`filed_where`] answer it per row. This asks the reverse, and nothing else
/// needs it — only offboarding, where deciding about somebody means seeing what
/// goes with them before it goes.
///
/// Each field is a list so the shape can grow a kind without breaking a client:
/// a reader that does not know about a new one ignores it rather than failing.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Administered {
    pub directory_id: String,
    pub name: String,
    pub slug: String,
    /// Nobody else administers it. Not a blocker — an organisation
    /// administrator can administer any directory, which is the fallback that
    /// makes a directory whose last administrator left fixable. It is said
    /// because the people who *work* there would lose the ability to file
    /// anything out of it.
    pub alone: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Reach {
    pub teams: Vec<Team>,
    /// Directories they can work in, and how they came by each.
    pub directories: Vec<ReachedDirectory>,
    /// Resources naming them personally, or naming a team they are in.
    pub exceptions: Vec<Named>,
    /// Filed in their own root. This is what a deletion takes with it.
    pub owns: Vec<Filed>,
    /// Directories they administer, and whether anybody else does.
    pub administers: Vec<Administered>,
    /// They made these and then filed them somewhere else, so the directory
    /// owns them now and they do not go with them. Nothing to decide — shown
    /// because somebody deciding about a person wants the whole picture, and
    /// the absence of an action is the answer to "what happens to the thing
    /// ana built for the backend team".
    pub created: Vec<Filed>,
}

/// One of the things a directory holds.
///
/// Four kinds in one list, because "what is in here" is one question and
/// answering it four times is how a screen ends up with four tables nobody
/// reads. What differs between them is only what the second line says.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Filed {
    pub kind: FiledKind,
    /// Where it is filed — and so who can reach it.
    pub path: ResourcePath,
    /// What identifies it. A secret has no id of its own — it is keyed by
    /// scope, name and owner — so for one of those this is `scope/name/owner`,
    /// and
    /// the owner is whoever is asking. See `Access::place`.
    pub id: String,
    pub name: String,
    /// The second line: the repository, the agent, the scope.
    pub detail: Option<String>,
    /// Whose it is. Absent for a machine, which is the organisation's.
    pub owner_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FiledKind {
    Workspace,
    Machine,
    AgentAccount,
    Secret,
    /// A folder of instructions an agent loads when it needs one.
    Skill,
    /// A page an agent published for somebody to look at.
    Artifact,
    /// A saved kind of agent a lead can start.
    Role,
    /// A lead profile and the tree of positions under it.
    AgentTeam,
    /// A group of workspaces. **It grants nothing**, and filing one is the
    /// only reason it is here.
    ///
    /// A project is Placed — it has a path, so `filed_where` decides who may
    /// see one — and it is orthogonal to permission: no access check is
    /// written against a project, and nothing reaches a workspace *through*
    /// one. What filing a project does is move its workspaces with it, so the
    /// directory still grants them and the path is still the only answer to
    /// "who may reach this". See the arm in [`Access::transfer_in`].
    Project,
    /// What a session started in a project begins with: variables, a setup
    /// script and the repositories it brings.
    ///
    /// Placed, like a project, and here for the same reason — filing one is
    /// what gives a team an environment. It differs from a project in what
    /// goes with it: a project carries its workspaces, and an environment
    /// carries its **variables**, which are Attached vault rows at
    /// `environment:<id>` with no path of their own. SQL cascades a delete
    /// and cannot cascade a move, so [`Access::transfer_in`] is the only
    /// thing that takes them, and leaving them behind would be a team's
    /// credentials sealed in the name of whoever happened to make the
    /// environment.
    Environment,
    /// The one kind that is never in a directory.
    ///
    /// It is in this enum because the screens that list what somebody owns,
    /// and what removing them destroys, read exactly one list. Leaving
    /// repositories out of it is how they stayed invisible to offboarding
    /// while being perfectly visible to everybody else.
    Repository,
}

impl FiledKind {
    pub fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "workspace" => FiledKind::Workspace,
            "machine" => FiledKind::Machine,
            "agentAccount" => FiledKind::AgentAccount,
            "secret" => FiledKind::Secret,
            "skill" => FiledKind::Skill,
            "artifact" => FiledKind::Artifact,
            "role" => FiledKind::Role,
            "agentTeam" => FiledKind::AgentTeam,
            "project" => FiledKind::Project,
            "environment" => FiledKind::Environment,
            "repository" => FiledKind::Repository,
            other => bail!("{other} is not something a directory holds"),
        })
    }

    /// In words, for a refusal somebody reads.
    pub fn singular(self) -> &'static str {
        match self {
            FiledKind::Workspace => "workspace",
            FiledKind::Machine => "machine",
            FiledKind::AgentAccount => "agent account",
            FiledKind::Secret => "secret",
            FiledKind::Skill => "skill",
            FiledKind::Artifact => "artifact",
            FiledKind::Role => "role",
            FiledKind::AgentTeam => "agent team",
            FiledKind::Project => "project",
            FiledKind::Environment => "environment",
            FiledKind::Repository => "repository",
        }
    }

    /// Whether a directory can hold one of these at all.
    ///
    /// Only repositories cannot. They are personal in the strong sense — what
    /// opens one is the token of whoever connected it — so there is no filing
    /// one anywhere, by anybody. `may_share` would refuse it too, because the
    /// path is personal and personal paths are excluded from the administrator
    /// bypass, but a sentence that names the rule beats a sentence about roots.
    pub fn is_filable(self) -> bool {
        !matches!(self, FiledKind::Repository)
    }

    /// What a directory has to grant before one of these may be filed into it.
    ///
    /// **Per kind, because the kinds are not alike.** Filing is otherwise one
    /// line shared by all of them, and for most of them a lower level is the
    /// right answer: putting your own work somewhere you may work is ordinary,
    /// and `Writer` is what `api::access::file_items` asks. What filing one of
    /// those changes is who can *see* it.
    ///
    /// `Environment` is the exception, and it is the first filable kind that
    /// carries anything **executable**. It holds a setup script the worker runs
    /// under `sh -lc`, and a set of variable *names* — `BASH_ENV`,
    /// `LD_PRELOAD`, `GIT_SSH_COMMAND` — each of which executes somebody's code
    /// in a teammate's session with no setup script involved at all. So filing
    /// one into a directory is handing every member of that directory a shell
    /// command, which is an administrator's decision rather than a writer's.
    /// `crate::environments` writes every method it has at `Admin` for the same
    /// reason, and this is the level that makes the shared route agree with
    /// them: filing an environment now requires admin on the destination,
    /// matching every other write that goes through `Environments`.
    ///
    /// This is deliberately not a change for the other kinds. Raising theirs
    /// would turn an ordinary act into an administrator's, and the question
    /// they raise is about disclosure rather than about code running.
    pub fn filing_level(self) -> Level {
        match self {
            FiledKind::Environment => Level::Admin,
            FiledKind::Workspace
            | FiledKind::Machine
            | FiledKind::AgentAccount
            | FiledKind::Secret
            | FiledKind::Skill
            | FiledKind::Artifact
            | FiledKind::Role
            | FiledKind::AgentTeam
            | FiledKind::Project
            // Never filed at all — `is_filable` refuses first. Named rather
            // than swept up by a `_` so that a kind added later has to say
            // which of the two it is.
            | FiledKind::Repository => Level::Writer,
        }
    }
}

/// Somebody named on one resource, over and above where it is filed.
///
/// Deliberately the same shape as [`Grant`] minus the directory: a screen shows
/// the two in one list, because "who can access this" does not care which route
/// somebody arrived by.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Exception {
    pub subject_kind: SubjectKind,
    pub subject_id: String,
    pub level: Level,
}

/// Somebody to put in a directory, and how much they may do there.
///
/// Lives here rather than in `api::access` because the access layer is what
/// consumes it — `create_directory` takes a list of these — and a type that
/// crosses the boundary should belong to the side that acts on it.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewGrant {
    pub subject_kind: SubjectKind,
    pub subject_id: String,
    pub level: Level,
}

/// One line of who may do what in a directory.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub subject_kind: SubjectKind,
    pub subject_id: String,
    /// The person's username or the team's name, so a list needs one read.
    pub subject_name: String,
    pub level: Level,
}

/// The same question against a pool or a transaction.
///
/// Free-standing so a write can authorise its destination **inside** the
/// transaction it writes in: the import applies a whole drop or none of it, and
/// a grant read on a second connection is a grant read before the lock. The
/// method on [`Access`] is this with the pool handed in, so there is one
/// spelling of what a grant is.
pub async fn level_on_in<'e, E>(x: E, person: &str, directory: &str) -> Result<Option<Level>>
where
    E: sqlx::PgExecutor<'e>,
{
    let row =
        sqlx::query("SELECT level FROM directory_access WHERE user_id = $1 AND directory_id = $2")
            .bind(person)
            .bind(directory)
            .fetch_optional(x)
            .await
            .context("reading a grant")?;

    row.map(|r| parse_level(&r.get::<String, _>("level")))
        .transpose()
}

/// Teams, directories and grants, over the control plane's pool.
#[derive(Clone)]
pub struct Access {
    pool: crate::db::Pool,
    /// Which organisation the reads here belong to — see [`crate::org::Home`].
    ///
    /// Access is decided by *path*, and a path is built from slugs that are
    /// unique within an organisation rather than across the installation. So
    /// `u.kevin.…` and `d.shared.…` are not answers on their own: the
    /// organisation is the other half of the question, and this is where it
    /// comes from.
    home: crate::org::Home,
}

impl Access {
    /// The pool, scoped to this installation's organisation.
    ///
    /// For the reads with no request in front of them. A read that *does*
    /// have one goes through [`Self::acting_in`] instead, with the
    /// organisation `auth::admit` resolved.
    async fn scoped(&self) -> Result<crate::org::Scoped> {
        self.home.scoped(&self.pool).await
    }

    /// The pool, **keyed to the organisation a request resolved**.
    ///
    /// `Accounts::acting_in` carries the argument in full. The short version:
    /// the pool key is what the row-level-security policies are set from, so
    /// a statement filtered on organisation B through a handle that resolved
    /// the installation's A is held to A by the database and answers nothing.
    /// Every method here that is handed an organisation runs through this, so
    /// the filter and the policy follow one resolved answer.
    fn acting_in(&self, org: &crate::org::Org) -> crate::org::Scoped {
        crate::org::Scoped::new(&self.pool, org.clone())
    }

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

    // ── asking ─────────────────────────────────────────────────────────

    /// How much this person may do in this directory, if anything.
    pub async fn level_on(&self, person: &str, directory: &str) -> Result<Option<Level>> {
        level_on_in(&self.pool, person, directory).await
    }

    /// The same question, refusing rather than answering `None`.
    ///
    /// Absent and not-enough are one sentence on purpose. Telling somebody that
    /// a directory exists but is not theirs is telling them something they were
    /// not meant to learn, and the two cases are indistinguishable to a caller
    /// that only wants to know whether to go on.
    pub async fn require(&self, person: &str, directory: &str, at_least: Level) -> Result<Level> {
        match self.level_on(person, directory).await? {
            Some(level) if level >= at_least => Ok(level),
            _ => bail!("no directory here you can do that in"),
        }
    }

    /// The directory the whole organisation works in.
    ///
    /// Made on first boot and found by its slug, because that slug is what
    /// appears in `d.shared.…` and the migration wrote it into every path it
    /// backfilled. Renaming it changes what people read, never where things
    /// are.
    pub async fn shared(&self, org: &crate::org::Org) -> Result<DirectoryId> {
        let id: Option<String> =
            sqlx::query_scalar("SELECT id FROM directories WHERE org_id = $1 AND slug = 'shared'")
                .bind(org.as_str())
                .fetch_optional(self.acting_in(org).pool())
                .await
                .context("looking for the shared directory")?;

        id.map(DirectoryId::from_stored)
            .ok_or_else(|| anyhow::anyhow!("this organisation has no shared directory"))
    }

    /// The team that is everybody.
    pub async fn everyone_team(&self, org: &crate::org::Org) -> Result<TeamId> {
        let id: Option<String> =
            sqlx::query_scalar("SELECT id FROM teams WHERE org_id = $1 AND everyone")
                .bind(org.as_str())
                .fetch_optional(self.acting_in(org).pool())
                .await
                .context("looking for the everyone team")?;

        id.map(TeamId::from_stored)
            .ok_or_else(|| anyhow::anyhow!("this organisation has no everyone team"))
    }

    // ── teams ──────────────────────────────────────────────────────────

    /// Every team in the organisation, `Everyone` first, then by name.
    pub async fn teams(&self, org: &crate::org::Org) -> Result<Vec<Team>> {
        let rows = sqlx::query(
            "SELECT t.id, t.name, t.everyone,
                    CASE WHEN t.everyone
                         -- `memberships`, not `users.org_id`: who is in an
                         -- organisation is the membership table's question
                         -- after M3, and the column it used to be goes.
                         THEN (SELECT count(*) FROM memberships m WHERE m.org_id = t.org_id)
                         ELSE (SELECT count(*) FROM team_members m WHERE m.team_id = t.id)
                    END AS members
               FROM teams t
              WHERE t.org_id = $1
              ORDER BY t.everyone DESC, lower(t.name)",
        )
        .bind(org.as_str())
        .fetch_all(self.acting_in(org).pool())
        .await
        .context("reading the teams")?;

        Ok(rows
            .into_iter()
            .map(|r| Team {
                id: TeamId::from_stored(r.get::<String, _>("id")),
                name: r.get("name"),
                everyone: r.get("everyone"),
                members: r.get("members"),
            })
            .collect())
    }

    /// Who is in one. Empty for `everyone`, which has no rows by design —
    /// callers show the organisation instead.
    pub async fn members(&self, team: &str) -> Result<Vec<UserId>> {
        let rows = sqlx::query(
            "SELECT m.user_id FROM team_members m
               JOIN users u ON u.id = m.user_id
              WHERE m.team_id = $1
              ORDER BY lower(u.username)",
        )
        .bind(team)
        .fetch_all(&self.pool)
        .await
        .context("reading a team's members")?;

        Ok(rows
            .into_iter()
            .map(|r| UserId::from_stored(r.get::<String, _>("user_id")))
            .collect())
    }

    /// Takes an [`Org`](crate::org::Org) rather than an id: it writes a row
    /// into one organisation, and the type is what says the request was
    /// entitled to act in it. M3.
    pub async fn create_team(&self, org: &crate::org::Org, name: &str) -> Result<Team> {
        let name = check_name(name, "a team")?;
        let acting = self.acting_in(org);
        let mut tx = acting.pool().begin().await?;
        let org = &OrgId::from_stored(org.as_str().to_string());
        let id = TeamId::new();

        // The identity first: `teams.id` references it, and a team is a
        // principal like a person — it can be granted, it can be named in an
        // exception, and its name must never be reissued to a second team.
        Self::provision_principal(tx.tx(), org, Whose::Team(&id), &name).await?;

        let done = sqlx::query(
            "INSERT INTO teams (id, org_id, name) VALUES ($1, $2, $3)
             ON CONFLICT DO NOTHING",
        )
        .bind(id.as_str())
        .bind(org.as_str())
        .bind(&name)
        .execute(&mut *tx)
        .await
        .context("creating a team")?;

        if done.rows_affected() == 0 {
            bail!("there is already a team called {name}");
        }
        tx.commit().await?;

        Ok(Team {
            id,
            name,
            everyone: false,
            members: 0,
        })
    }

    pub async fn rename_team(&self, team: &str, name: &str) -> Result<()> {
        let name = check_name(name, "a team")?;
        let done = sqlx::query("UPDATE teams SET name = $1 WHERE id = $2 AND NOT everyone")
            .bind(&name)
            .bind(team)
            .execute(&self.pool)
            .await
            // The only way this fails is the unique index, and the sentence for
            // it is about the name rather than about SQL.
            .map_err(|_| anyhow::anyhow!("there is already a team called {name}"))?;

        if done.rows_affected() == 0 {
            bail!("no team here to rename — the team that is everybody cannot be renamed");
        }
        Ok(())
    }

    /// Remove a team, and with it every grant it held.
    ///
    /// The grants go by cascade, which is the whole reason a team is worth
    /// having: taking a group's access away is one delete rather than a hunt
    /// through every directory somebody thought to share.
    pub async fn delete_team(&self, team: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;

        // The organisation comes off the row being removed rather than from a
        // caller, the way `accounts::delete_user_in` takes it off the user:
        // `forget_exceptions` below is keyed by a slug, and a slug means one
        // team here and a different team next door.
        let identity: Option<(String, String)> =
            sqlx::query_as("SELECT slug, org_id FROM principals WHERE id = $1")
                .bind(team)
                .fetch_optional(&mut *tx)
                .await?;

        // **This statement is unpoliced and must stay behind the one below.**
        // `grants` carries no `org_id`, so
        // `20261206120000_row_level_security.sql` gave it no policy — it finds
        // its tables by asking the catalogue for that column. So this delete
        // is *not* held to the acting organisation by anything, and for
        // another organisation's team id it would remove that team's grants.
        //
        // What stops it is the `teams` delete below: `teams` **is** policed,
        // so it matches no row for a team next door, `rows_affected()` is 0,
        // and the `bail!` rolls this statement back with the transaction.
        //
        // **That is a security property resting on statement order and an
        // error path rather than on a check.** Moving this after the `teams`
        // delete is safe; moving the `teams` delete after *this* is not, and
        // neither is softening its `bail!` into a warning on the grounds that
        // removing a team that is already gone is not an error. Both are
        // plausible tidy-ups. See the matching note below.
        sqlx::query("DELETE FROM grants WHERE subject_kind = 'team' AND subject_id = $1")
            .bind(team)
            .execute(&mut *tx)
            .await
            .context("revoking a team's grants")?;

        // **This one is policed, and the `bail!` under it is what makes the
        // unpoliced delete above safe** — not a nicety about missing teams.
        // `teams` carries `org_id` and the `org_isolation` policy, so a team
        // next door matches nothing here, and rolling back is the only thing
        // undoing the `grants` delete. Keep this statement after that one and
        // keep the refusal an error.
        let done = sqlx::query("DELETE FROM teams WHERE id = $1 AND NOT everyone")
            .bind(team)
            .execute(&mut *tx)
            .await
            .context("removing a team")?;

        if done.rows_affected() == 0 {
            bail!("no team here to remove — the team that is everybody cannot be removed");
        }

        // The identity stays, retired. A second team called `Backend` gets
        // `backend_2`, so an exception naming `t/backend` cannot be inherited by
        // it — the same rule as a person.
        if let Some((slug, org)) = identity {
            Self::forget_exceptions(tx.tx(), &OrgId::from_stored(org), &format!("t/{slug}"))
                .await?;
        }
        Self::retire_principal(tx.tx(), team).await?;

        tx.commit().await?;
        Ok(())
    }

    /// Put somebody in a team. Already in it is not an error.
    pub async fn add_member(&self, team: &str, person: &str) -> Result<()> {
        let everyone: Option<bool> = sqlx::query_scalar("SELECT everyone FROM teams WHERE id = $1")
            .bind(team)
            .fetch_optional(&self.pool)
            .await?;

        match everyone {
            None => bail!("no team here"),
            // Refused rather than ignored: a row here would be a second,
            // disagreeing account of who is in it, and the person adding it
            // believes something about this team that is not true.
            Some(true) => bail!("everybody is already in that team"),
            Some(false) => {}
        }

        sqlx::query(
            "INSERT INTO team_members (team_id, user_id) VALUES ($1, $2)
             ON CONFLICT DO NOTHING",
        )
        .bind(team)
        .bind(person)
        .execute(&self.pool)
        .await
        .context("adding somebody to a team")?;
        Ok(())
    }

    /// Take somebody out of a team.
    ///
    /// **The team has to be this organisation's, and nothing but this
    /// statement was checking that.** `team_members` is `(team_id, user_id)`
    /// and carries no `org_id`, so
    /// `20261206120000_row_level_security.sql` — which finds its tables by
    /// asking the catalogue for that column — gave it no policy. There is no
    /// backstop under this statement by construction, and it had no filter of
    /// its own: `DELETE FROM team_members WHERE team_id = $1 AND user_id = $2`
    /// with both ids straight off
    /// `DELETE /api/v1/teams/{id}/members/{person}`, where `org_admin` checks
    /// only that the caller administers *their own* organisation.
    ///
    /// **And the guard was on.** `&self.pool` is not an unguarded handle —
    /// [`crate::db::Pool`] defaults to `Guard::On` and sends
    /// `set_config('role', 'firetower_tenant')` and
    /// `set_config('firetower.org_id', …)` before the statement. The role was
    /// set, the organisation was set, and **none of it could help**: the pool
    /// guard is not a safety net, it is the mechanism by which *policies*
    /// apply, and a table outside the perimeter gets nothing from it.
    ///
    /// That is why the fix is not "use the scoped handle" and why the other
    /// writes to `grants` and `team_members` are not safe merely for being on
    /// a guarded pool. The perimeter is **per table**, and two tables are
    /// outside it — `docs/grants-and-team-members-have-no-organisation.md`.
    ///
    /// Measured before it was fixed: as `firetower_tenant` with
    /// `firetower.org_id` set to one organisation, the statement deleted
    /// another's row.
    ///
    /// **The team is resolved through `teams`, which is policed**, rather
    /// than by an `AND org_id = $n` written into the delete — `teams` carries
    /// the organisation and `team_members` does not, so a hand-written
    /// equality here would have nothing on the row to compare against. That
    /// is also why this is a `scoped()` join rather than a second bound
    /// parameter: a predicate somebody has to remember is the thing that was
    /// forgotten here in the first place, and
    /// [`Self::directories_for`] fourteen lines down was already doing it
    /// correctly.
    ///
    /// Already out of it is not an error, as before.
    pub async fn remove_member(&self, team: &str, person: &str) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "DELETE FROM team_members m \
              USING teams t \
              WHERE t.id = m.team_id \
                AND m.team_id = $1 AND m.user_id = $2 AND t.org_id = $3",
        )
        .bind(team)
        .bind(person)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await
        .context("removing somebody from a team")?;
        Ok(())
    }

    // ── directories ────────────────────────────────────────────────────

    /// Every directory this person may at least look in, with what they may do
    /// and what is filed there.
    pub async fn directories_for(&self, person: &str) -> Result<Vec<Directory>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(&format!(
            "SELECT {columns}, a.level
                   FROM directories d
                   JOIN directory_access a ON a.directory_id = d.id AND a.user_id = $1
                  ORDER BY lower(d.name)",
            columns = directory_columns(2)
        ))
        .bind(person)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await
        .context("reading the directories")?;

        rows.into_iter().map(directory_from_row).collect()
    }

    /// Every directory in the organisation, whoever may see it.
    ///
    /// For an administrator's screen, which has to be able to show a directory
    /// nobody has granted them anything in — otherwise a directory whose last
    /// administrator left is invisible to the one person who could fix it.
    /// `level` is still their own, and still absent when they have none.
    pub async fn directories_in(
        &self,
        org: &crate::org::Org,
        asker: &str,
    ) -> Result<Vec<Directory>> {
        let rows = sqlx::query(&format!(
            "SELECT {columns}, a.level
                   FROM directories d
                   LEFT JOIN directory_access a ON a.directory_id = d.id AND a.user_id = $2
                  WHERE d.org_id = $1
                  ORDER BY lower(d.name)",
            columns = directory_columns(1)
        ))
        .bind(org.as_str())
        .bind(asker)
        .fetch_all(self.acting_in(org).pool())
        .await
        .context("reading every directory")?;

        rows.into_iter().map(directory_from_row).collect()
    }

    pub async fn directory(&self, id: &str) -> Result<Option<Directory>> {
        let scoped = self.scoped().await?;
        let row = sqlx::query(&format!(
            "SELECT {columns}, NULL::text AS level FROM directories d WHERE d.id = $1",
            columns = directory_columns(2)
        ))
        .bind(id)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await
        .context("reading a directory")?;

        row.map(directory_from_row).transpose()
    }

    /// A new directory, administered by whoever made it.
    ///
    /// Anybody may make one. Sharing your own work is the reason the feature
    /// exists, and making that an administrator's errand means it does not
    /// happen.
    /// Takes an [`Org`](crate::org::Org) for [`Self::create_team`]'s
    /// reason.
    pub async fn create_directory(
        &self,
        org: &crate::org::Org,
        name: &str,
        by: &UserId,
        with: &[NewGrant],
    ) -> Result<Directory> {
        let name = check_name(name, "a directory")?;
        let acting = self.acting_in(org);
        let mut tx = acting.pool().begin().await?;
        let org = &OrgId::from_stored(org.as_str().to_string());
        // The slug is derived once and never again. Renaming a directory must
        // not rewrite the path of everything filed under it — the display name
        // is free to change, the label in the path is not.
        let slug = ft_core::slug(&name);
        let id = DirectoryId::new();

        // **Whoever made it, as a principal of *this* organisation.**
        // `directories.created_by` and both columns on the grant below
        // reference `principals`, and all three took the raw account id —
        // which names the maker's anchor, and an anchor lives wherever the
        // account was minted. For everybody who signed up, that is the
        // installation's organisation, so the directory was born naming a row
        // this organisation cannot read: its own administrator rendered as
        // `(gone)` in the grant list, and `directory_access` — which resolves
        // a person grant through `principals` — gave the maker no level on
        // the directory they had just made.
        //
        // **This one refuses when it cannot resolve**, unlike `granted_by`
        // beside it: `grants.subject_id` is `not null` and is what decides
        // access, so a directory whose administrator cannot be named is a
        // locked room with the work inside. Every caller is somebody acting
        // in this organisation, who therefore has a principal in it.
        let mine = Self::named_here(tx.tx(), org.as_str(), SubjectKind::Person, by.as_str())
            .await
            .context("a directory needs somebody here to administer it")?;

        let done = sqlx::query(
            "INSERT INTO directories (id, org_id, name, slug, created_by)
             VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING",
        )
        .bind(id.as_str())
        .bind(org.as_str())
        .bind(&name)
        .bind(&slug)
        .bind(&mine)
        .execute(&mut *tx)
        .await
        .context("creating a directory")?;

        if done.rows_affected() == 0 {
            // Two indexes can refuse this, and they are different mistakes. A
            // name clash is obvious to whoever typed it; a *slug* clash is not —
            // `Ledger work` and `Ledger  Work!` are different names and the same
            // `d/ledger_work`, and saying "there is already a directory called
            // Ledger  Work!" would name a directory that does not exist.
            let taken: Option<String> =
                sqlx::query_scalar("SELECT name FROM directories WHERE org_id = $1 AND slug = $2")
                    .bind(org.as_str())
                    .bind(&slug)
                    .fetch_optional(&mut *tx)
                    .await?;
            match taken {
                Some(other) if other.to_lowercase() != name.to_lowercase() => bail!(
                    "{other} already uses d/{slug}. Pick a name that differs by more than \
                     spacing or punctuation — or put this in {other} instead."
                ),
                _ => bail!("there is already a directory called {name}"),
            }
        }

        sqlx::query(
            "INSERT INTO grants (directory_id, subject_kind, subject_id, level, granted_by)
             VALUES ($1, 'person', $2, 'admin', $2)",
        )
        .bind(id.as_str())
        .bind(&mine)
        .execute(&mut *tx)
        .await
        .context("granting a directory to whoever made it")?;

        // The rest of the people, in the same transaction. `set_grant` is not
        // reused here on purpose: it locks the directory and checks that an
        // administrator survives, and neither can be in question for a directory
        // that is being created with its author as admin two statements up.
        for g in with {
            // **Resolved first, and the skip compares resolved ids.**
            // Whoever is making the directory has two spellings now — the
            // account id the people picker holds and the principal id
            // `grants_on` answers with — and both arrive here through the
            // same field. Comparing the unresolved one skips only the first,
            // so the maker sent under the second fell through to the insert
            // below and `ON CONFLICT … DO UPDATE SET level` **demoted the
            // admin grant two statements up** to whatever the list said.
            // `a_directory_made_with_people_in_it_keeps_its_administrator`
            // sends that spelling.
            let whom =
                Self::named_here(tx.tx(), org.as_str(), g.subject_kind, &g.subject_id).await?;
            if whom == mine {
                continue;
            }
            sqlx::query(
                "INSERT INTO grants (directory_id, subject_kind, subject_id, level, granted_by)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (directory_id, subject_kind, subject_id) DO UPDATE SET level = $4",
            )
            .bind(id.as_str())
            .bind(g.subject_kind.as_str())
            .bind(&whom)
            .bind(g.level.as_str())
            .bind(&mine)
            .execute(&mut *tx)
            .await
            .context("putting somebody in a new directory")?;
        }

        tx.commit().await?;

        Ok(Directory {
            id,
            name,
            slug,
            level: Some(Level::Admin),
            workspaces: 0,
            hosts: 0,
            agent_accounts: 0,
            skills: 0,
            secrets: 0,
            projects: 0,
            environments: 0,
        })
    }

    pub async fn rename_directory(&self, id: &str, name: &str) -> Result<()> {
        let name = check_name(name, "a directory")?;
        let done = sqlx::query("UPDATE directories SET name = $1 WHERE id = $2")
            .bind(&name)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|_| anyhow::anyhow!("there is already a directory called {name}"))?;

        if done.rows_affected() == 0 {
            bail!("no directory here to rename");
        }
        Ok(())
    }

    /// Remove an empty directory.
    ///
    /// Empty is required rather than helpful. The foreign keys cascade, so a
    /// delete that did not check would take the workspaces filed here with it —
    /// and where those things should go instead is a question for a person, not
    /// a default. The cascade exists for removing a *person*, where those rows
    /// are being destroyed anyway.
    ///
    /// There is no personal directory to protect: `u/<somebody>` is implicit and
    /// has no row, which is one of the things paths simplified away — nothing to
    /// create on the way in, and nothing anybody can delete by mistake.
    pub async fn delete_directory(&self, id: &str) -> Result<()> {
        let Some(directory) = self.directory(id).await? else {
            bail!("no directory here to remove");
        };

        if directory.holds_anything() {
            bail!(
                "{} still holds {}. Move them somewhere else first.",
                directory.name,
                what_it_holds(&directory)
            );
        }

        sqlx::query("DELETE FROM directories WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .context("removing a directory")?;
        Ok(())
    }

    // ── what a directory holds ─────────────────────────────────────────

    /// Which table holds each kind, and what its rows are called.
    ///
    /// The one place a kind becomes a table name. Nothing else in this module
    /// formats one into a statement.
    fn table(kind: FiledKind) -> &'static str {
        match kind {
            FiledKind::Workspace => "workspaces",
            FiledKind::Machine => "hosts",
            FiledKind::AgentAccount => "agent_accounts",
            FiledKind::Secret => "secrets",
            FiledKind::Skill => "skills",
            FiledKind::Artifact => "artifacts",
            FiledKind::Role => "roles",
            FiledKind::AgentTeam => "agent_teams",
            FiledKind::Project => "projects",
            FiledKind::Environment => "environments",
            // Never reached by a move: `is_filable` refuses before this, and
            // `may_share` would refuse again on the personal path. Named
            // anyway, because the one place a kind becomes a table name should
            // be able to name them all.
            FiledKind::Repository => "repos",
        }
    }

    /// Everything filed here, whatever kind it is.
    ///
    /// One statement rather than four round trips: this is drawn as a single
    /// list, and four queries would arrive in four orders and need sorting
    /// again anyway.
    ///
    /// Attached things are absent, and that is the rule rather than an
    /// exception — a secret in the `agent` or `env:` scope belongs to an agent
    /// account or a repository, moves when that moves, and has no path of its
    /// own. So does the install's own. `path IS NULL` is what "attached" looks
    /// like in the schema, and this filters on it by asking for descendants of
    /// the root, which a null path can never be.
    pub async fn filed_in(&self, directory_slug: &str) -> Result<Vec<Filed>> {
        self.filed_under(&format!("d.{directory_slug}")).await
    }

    /// The same question asked of any root, including somebody's own.
    ///
    /// `u.<slug>` is what "theirs" means, and asking it is how offboarding
    /// finds out what would go with them. The only difference from a directory
    /// is the first label.
    ///
    /// A retired machine is left out. It is filed under whoever was here first
    /// — the control plane registered its own process at boot and had nobody
    /// else to file it under — so it would otherwise appear on an offboarding
    /// confirmation as a machine called `localhost`, with nothing to say that
    /// agreeing to it destroys every transcript of what ran in that container.
    /// [`crate::accounts`] spares the same row when it deletes, and these two
    /// have to agree: a row offered here and spared there is one an
    /// administrator must confirm destroying and then cannot.
    ///
    /// **The organisation, on every leg.** A path is `d.<slug>` or
    /// `u.<slug>`, and a slug is unique *within an organisation* — see
    /// `directories_by_slug` and `principals_by_slug`, both `(org_id, slug)`.
    /// Two organisations can each have a directory called `backend`, so
    /// `path <@ 'd.backend'` alone names rows in both. On the `secrets` leg
    /// the consequence is somebody's credentials; on the others it is an
    /// offboarding confirmation offering to destroy another tenant's work.
    pub async fn filed_under(&self, under: &str) -> Result<Vec<Filed>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(&format!(
            "SELECT 'workspace' AS kind, w.id, w.path::text, w.name, w.repo AS detail,
                    u.name AS owner_name
               FROM workspaces w LEFT JOIN principals u ON u.id = w.created_by
              WHERE w.path <@ $1::ltree AND w.org_id = $2
             UNION ALL
             SELECT 'machine', h.id, h.path::text, h.name, NULL, u.name
               FROM hosts h LEFT JOIN principals u ON u.id = h.created_by
              WHERE h.path <@ $1::ltree AND h.org_id = $2 AND {fleet}
             UNION ALL
             SELECT 'agentAccount', a.id, a.path::text, a.name, a.kind, u.name
               FROM agent_accounts a LEFT JOIN principals u ON u.id = a.user_id
              WHERE a.path <@ $1::ltree AND a.org_id = $2
             UNION ALL
             SELECT 'secret', s.scope || '/' || s.name || '/' || s.owner,
                    s.path::text, s.name, s.scope,
                    u.name
               FROM secrets s LEFT JOIN principals u ON u.id = s.created_by
              WHERE s.path <@ $1::ltree AND s.org_id = $2
             UNION ALL
             SELECT 'skill', k.id, k.path::text, k.name, NULL, u.name
               FROM skills k LEFT JOIN principals u ON u.id = k.created_by
              WHERE k.path <@ $1::ltree AND k.org_id = $2
             UNION ALL
             SELECT 'repository', r.id, r.path::text, r.slug, r.remote, u.name
               FROM repos r LEFT JOIN principals u ON u.id = r.added_by
              WHERE r.path <@ $1::ltree AND r.org_id = $2
             ORDER BY kind, name",
            fleet = crate::db::in_the_fleet("h")
        ))
        .bind(under)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await
        .context("reading what is filed there")?;

        rows.into_iter()
            .map(|r| {
                Ok(Filed {
                    kind: FiledKind::parse(&r.get::<String, _>("kind"))?,
                    id: r.get("id"),
                    path: ResourcePath::from_stored(r.get::<String, _>("path")),
                    name: r.get("name"),
                    detail: r.get("detail"),
                    owner_name: r.get("owner_name"),
                })
            })
            .collect()
    }

    /// The directory a path's root names.
    ///
    /// `level` is absent: this answers "which directory is `d/<slug>`", and what
    /// the person asking may do there is a second question their caller asks
    /// with their own id. Selected explicitly so the shape of the row says so.
    pub async fn directory_by_slug(
        &self,
        org: &crate::org::Org,
        slug: &str,
    ) -> Result<Option<Directory>> {
        let row = sqlx::query(&format!(
            "SELECT {columns}, NULL::text AS level FROM directories d
              WHERE d.org_id = $1 AND d.slug = $2",
            columns = directory_columns(1)
        ))
        .bind(org.as_str())
        .bind(slug)
        .fetch_optional(self.acting_in(org).pool())
        .await
        .context("looking up a directory by its slug")?;
        row.map(directory_from_row).transpose()
    }

    /// Where something is filed now.
    ///
    /// **Scoped for the `Secret` arm alone.** Every other kind is looked up
    /// by a globally unique id and cannot collide; a secret is addressed by
    /// `scope/name/owner`, and with the organisation's own (`owner = ''`)
    /// that triple names one row per organisation. Without the filter this
    /// returned another tenant's path, or — with two rows back from a
    /// `fetch_optional` — an error on a screen that had asked a perfectly
    /// ordinary question.
    pub async fn path_of(&self, kind: FiledKind, id: &str) -> Result<Option<ResourcePath>> {
        let table = Self::table(kind);
        // `Option<Option<_>>`: no row, and a row whose `path` is null, are two
        // different things that flatten to the same answer. Decoding it as a
        // `String` treated the second as a decoding failure, so asking about an
        // *attached* thing — the install's own secrets, an agent account's
        // credential — answered 500 rather than "it has no path".
        let found: Option<Option<String>> = match kind {
            FiledKind::Secret => {
                let (scope, name, owner) = split_secret(id)?;
                let scoped = self.scoped().await?;
                sqlx::query_scalar(
                    "SELECT path::text FROM secrets
                      WHERE org_id = $1 AND scope = $2 AND name = $3 AND owner = $4",
                )
                .bind(scoped.org_id())
                .bind(scope)
                .bind(name)
                .bind(owner)
                .fetch_optional(scoped.pool())
                .await?
            }
            // Every other kind is keyed by a globally unique id, so there is
            // nothing an organisation would filter away. Those tables gain
            // `org_id` in their own slices; this one is the vault's.
            _ => {
                sqlx::query_scalar(&format!("SELECT path::text FROM {table} WHERE id = $1"))
                    .bind(id)
                    .fetch_optional(&self.pool)
                    .await?
            }
        };
        Ok(found.flatten().map(ResourcePath::from_stored))
    }

    /// Everything one person reaches, and everything that is theirs.
    ///
    /// Four reads rather than one union, because they answer four different
    /// shapes and a single query would have to flatten them back apart in Rust
    /// anyway. None of them is on a hot path: this is asked once, by one
    /// administrator, while deciding about one person.
    pub async fn reach(&self, person: &str) -> Result<Reach> {
        let scoped = self.scoped().await?;
        let slug: Option<String> = sqlx::query_scalar(
            "SELECT slug FROM principals \
              WHERE user_id = $1 AND org_id = $2 AND kind = 'user'",
        )
        .bind(person)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?;
        let Some(slug) = slug else {
            anyhow::bail!("there is nobody here with that id");
        };

        // The slug comes back beside the team because the exception key is
        // `t/<slug>` and a name cannot be turned back into one: two teams whose
        // names differ can slug the same, and the stored slug is the only
        // answer that is not a guess.
        let rows = sqlx::query(
            "SELECT p.id, p.name, p.slug, t.everyone,
                    (SELECT count(*) FROM team_members m2 WHERE m2.team_id = t.id)::int AS members
               FROM team_members m
               JOIN teams t ON t.id = m.team_id
               JOIN principals p ON p.id = t.id
              WHERE m.user_id = $1
              ORDER BY lower(p.name)",
        )
        .bind(person)
        .fetch_all(&self.pool)
        .await
        .context("reading the teams somebody is in")?;

        let mut teams = Vec::new();
        let mut team_slugs = Vec::new();
        for r in rows {
            team_slugs.push((r.get::<String, _>("slug"), r.get::<String, _>("name")));
            teams.push(Team {
                id: TeamId::from_stored(r.get::<String, _>("id")),
                name: r.get("name"),
                everyone: r.get("everyone"),
                members: r.get::<i32, _>("members") as i64,
            });
        }

        // Every route separately, then folded — `directory_access` takes the
        // max and throws away which grant produced it, and which grant produced
        // it is the whole question here.
        let rows = sqlx::query(
            "SELECT d.id, d.name, d.slug, g.level, 'direct' AS how, NULL::text AS team
               FROM grants g JOIN directories d ON d.id = g.directory_id
              WHERE g.subject_kind = 'person' AND g.subject_id = $1
             UNION ALL
             SELECT d.id, d.name, d.slug, g.level, 'team', p.name
               FROM grants g
               JOIN directories d ON d.id = g.directory_id
               JOIN team_members m ON m.team_id = g.subject_id AND m.user_id = $1
               JOIN principals p ON p.id = g.subject_id
              WHERE g.subject_kind = 'team'
             UNION ALL
             SELECT d.id, d.name, d.slug, g.level, 'everyone', NULL
               FROM grants g
               JOIN directories d ON d.id = g.directory_id
               JOIN teams t ON t.id = g.subject_id AND t.everyone
               -- Being in the everyone team is being in the organisation,
               -- which `memberships` is what says after M3.
               JOIN memberships mm ON mm.org_id = t.org_id AND mm.user_id = $1
              WHERE g.subject_kind = 'team'",
        )
        .bind(person)
        .fetch_all(&self.pool)
        .await
        .context("reading what somebody can work in")?;

        let mut directories: Vec<ReachedDirectory> = Vec::new();
        for r in rows {
            let id: String = r.get("id");
            let level = Level::parse(&r.get::<String, _>("level")).unwrap_or(Level::Viewer);
            let route = match r.get::<String, _>("how").as_str() {
                "direct" => HowReached::Direct,
                "everyone" => HowReached::Everyone,
                _ => HowReached::Team {
                    name: r.get::<Option<String>, _>("team").unwrap_or_default(),
                },
            };
            match directories.iter_mut().find(|d| d.directory_id == id) {
                Some(found) => {
                    if level.rank() > found.level.rank() {
                        found.level = level;
                    }
                    found.through.push(route);
                }
                None => directories.push(ReachedDirectory {
                    directory_id: id,
                    name: r.get("name"),
                    slug: r.get("slug"),
                    level,
                    through: vec![route],
                }),
            }
        }
        directories.sort_by_key(|d| d.name.to_lowercase());

        let mut exceptions = Vec::new();
        let mut keys = vec![(format!("u/{slug}"), HowReached::Direct)];
        for (team_slug, name) in &team_slugs {
            keys.push((
                format!("t/{team_slug}"),
                HowReached::Team { name: name.clone() },
            ));
        }
        for (key, route) in keys {
            exceptions.extend(self.named_by(&key, route).await?);
        }

        let administers = sqlx::query(
            "SELECT d.id, d.name, d.slug,
                    (SELECT count(*) FROM directory_access o
                      WHERE o.directory_id = d.id AND o.rank = 3 AND o.user_id <> $1) = 0
                      AS alone
               FROM directory_access a
               JOIN directories d ON d.id = a.directory_id
              WHERE a.user_id = $1 AND a.rank = 3
              ORDER BY lower(d.name)",
        )
        .bind(person)
        .fetch_all(&self.pool)
        .await
        .context("reading what somebody administers")?
        .into_iter()
        .map(|r| Administered {
            directory_id: r.get("id"),
            name: r.get("name"),
            slug: r.get("slug"),
            alone: r.get("alone"),
        })
        .collect();

        // Theirs by creation and filed elsewhere. Agent accounts carry no
        // `created_by`: the person who connected one is `user_id`, and that is
        // already how they are found.
        let mine = format!("u.{slug}");
        let scoped = self.scoped().await?;
        let created = sqlx::query(
            "SELECT 'workspace' AS kind, w.id, w.path::text, w.name, w.repo AS detail,
                    NULL::text AS owner_name
               FROM workspaces w
              WHERE w.created_by = $1 AND w.org_id = $3
                AND w.path IS NOT NULL AND NOT (w.path <@ $2::ltree)
             UNION ALL
             SELECT 'machine', h.id, h.path::text, h.name, NULL, NULL
               FROM hosts h
              WHERE h.created_by = $1 AND h.org_id = $3
                AND h.path IS NOT NULL AND NOT (h.path <@ $2::ltree)
             UNION ALL
             SELECT 'secret', s.scope || '/' || s.name || '/' || s.owner, s.path::text,
                    s.scope || '/' || s.name, s.scope, NULL
               FROM secrets s
              WHERE s.created_by = $1 AND s.org_id = $3
                AND s.path IS NOT NULL AND NOT (s.path <@ $2::ltree)
             ORDER BY kind, name",
        )
        .bind(person)
        .bind(&mine)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await
        .context("reading what somebody made and filed elsewhere")?
        .into_iter()
        .map(|r| {
            Ok(Filed {
                kind: FiledKind::parse(&r.get::<String, _>("kind"))?,
                id: r.get("id"),
                path: ResourcePath::from_stored(r.get::<String, _>("path")),
                name: r.get("name"),
                detail: r.get("detail"),
                owner_name: r.get("owner_name"),
            })
        })
        .collect::<Result<Vec<_>>>()?;

        Ok(Reach {
            teams,
            directories,
            exceptions,
            owns: self.filed_under(&mine).await?,
            administers,
            created,
        })
    }

    /// Everything whose `extra_perms` names one key.
    async fn named_by(&self, key: &str, through: HowReached) -> Result<Vec<Named>> {
        // An exception key is `u/<slug>` or `t/<slug>`, and both slugs are
        // unique per organisation — so without the filter this lists the
        // things another organisation's `kevin` was named on as if they were
        // this one's.
        let scoped = self.scoped().await?;
        let rows = sqlx::query(
            "SELECT 'workspace' AS kind, w.id, w.name, w.extra_perms ->> $1 AS level
               FROM workspaces w WHERE w.extra_perms ? $1 AND w.org_id = $2
             UNION ALL
             SELECT 'machine', h.id, h.name, h.extra_perms ->> $1
               FROM hosts h WHERE h.extra_perms ? $1 AND h.org_id = $2
             UNION ALL
             SELECT 'agentAccount', a.id, a.name, a.extra_perms ->> $1
               FROM agent_accounts a WHERE a.extra_perms ? $1 AND a.org_id = $2
             UNION ALL
             SELECT 'secret', s.scope || '/' || s.name || '/' || s.owner, s.scope || '/' || s.name,
                    s.extra_perms ->> $1
               FROM secrets s WHERE s.extra_perms ? $1 AND s.org_id = $2
             UNION ALL
             SELECT 'skill', k.id, k.name, k.extra_perms ->> $1
               FROM skills k WHERE k.extra_perms ? $1 AND k.org_id = $2",
        )
        .bind(key)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await
        .context("reading what names somebody directly")?;

        rows.into_iter()
            .map(|r| {
                Ok(Named {
                    kind: FiledKind::parse(&r.get::<String, _>("kind"))?,
                    id: r.get("id"),
                    name: r.get("name"),
                    level: Level::parse(&r.get::<Option<String>, _>("level").unwrap_or_default())
                        .unwrap_or(Level::Viewer),
                    through: through.clone(),
                })
            })
            .collect()
    }

    /// Who `u/<slug>` is, as an id and a name to read.
    pub async fn person_by_slug(&self, slug: &str) -> Result<Option<(String, String)>> {
        sqlx::query_as("SELECT id, name FROM principals WHERE slug = $1 AND kind = 'user'")
            .bind(slug)
            .fetch_optional(&self.pool)
            .await
            .context("looking up whose space this is")
    }

    /// What to call a principal, live or retired.
    pub async fn principal_name(&self, id: &str) -> Result<Option<String>> {
        sqlx::query_scalar("SELECT name FROM principals WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .context("looking up a name")
    }

    /// Who a thing filed at this path is sealed against.
    ///
    /// A person's principal id or a directory's id — the owner half of a vault
    /// key, for an *attached* secret that belongs to something Placed. The
    /// caller is whoever writes one: an environment's variables are sealed
    /// against the root the environment is under, so that [`Self::transfer_in`]
    /// can re-seal exactly those rows when it moves.
    ///
    /// Shares its one statement with the move itself — see [`holder_at`].
    pub async fn holder_of(&self, at: &ResourcePath) -> Result<String> {
        let scoped = self.scoped().await?;
        holder_at(scoped.pool(), scoped.org_id(), at).await
    }

    /// The root of somebody's own space — `u/<their slug>`.
    ///
    /// **Resolved by `(user_id, org_id)`, which is the whole of what step 2
    /// changes here.** `person` is an account id. Before this release that
    /// was also their only principal's id, so `WHERE id = $1` found it; a
    /// person with a principal per organisation has one root *per
    /// organisation*, and the right one is the acting organisation's.
    ///
    /// Answering with the wrong one would be worse than answering with none:
    /// every path they file under is built from this, so a root resolved in
    /// the wrong organisation is work filed where nobody can reach it.
    pub async fn personal_root(&self, person: &str) -> Result<String> {
        let scoped = self.scoped().await?;
        let slug: Option<String> =
            sqlx::query_scalar("SELECT slug FROM principals WHERE user_id = $1 AND org_id = $2")
                .bind(person)
                .bind(scoped.org_id())
                .fetch_optional(scoped.pool())
                .await
                .context("looking up a person's slug")?;
        slug.ok_or_else(|| anyhow::anyhow!("{person} is not somebody here"))
    }

    /// Write the identity a person or a team is known by, forever.
    ///
    /// **This runs before the `users` or `teams` row**, because both reference
    /// it. It is the whole of what somebody needs on the way in: there is no
    /// directory to create and no grant to write, because `u/<slug>` is
    /// implicit — the simplification paths bought over a row per person.
    ///
    /// The loop is how a taken slug is settled. It is not a race: the unique
    /// index on `(org_id, slug)` is what decides, and a conflict simply costs
    /// another attempt. That index spans retired principals too, which is why a
    /// second Ana gets `ana_2` rather than the first Ana's access.
    ///
    /// **It ends in a name nothing else can hold** rather than in a refusal.
    /// `ft_core::slug` is lossy enough that the names reducing to one slug
    /// are unlimited, so a caller who chooses the names can fill any number
    /// of them; the last attempt therefore carries the row's own id, and the
    /// loop below has no reachable end. The comment on it has the whole of
    /// why that mattered.
    ///
    /// **It takes a [`Whose`] rather than an id and a kind**, as of
    /// `20261215120000_a_principal_is_a_membership.sql`. The two arguments it
    /// replaces always said the same thing twice at a person's call sites —
    /// `id.as_str()` beside `SubjectKind::Person` — and they are exactly the
    /// two that come apart when somebody holds a principal in a second
    /// organisation. One parameter that names both cannot be given a
    /// `user_id` that disagrees with the id, and a further variant is a
    /// compile error at the `match` below rather than a column somebody
    /// forgot to fill in.
    pub async fn provision_principal(
        tx: &mut Transaction<'_, Postgres>,
        org: &OrgId,
        whose: Whose<'_>,
        name: &str,
    ) -> Result<String> {
        Self::provision_principal_on(tx, org, whose, name).await
    }

    /// The same, on a bare connection.
    ///
    /// **Its own entry point because one caller has no transaction to offer.**
    /// `invitations::seat` runs inside the transaction that stamps
    /// `users.email_proven_at` and is handed a `PgConnection`, not a
    /// `Transaction` — and it is the path that mints a person's principal in a
    /// *second* organisation, so it cannot be the one path that writes an
    /// identity some other way.
    pub async fn provision_principal_on(
        conn: &mut sqlx::PgConnection,
        org: &OrgId,
        whose: Whose<'_>,
        name: &str,
    ) -> Result<String> {
        // Exhaustive and with no catch-all, which is the whole point of the
        // parameter: a principal that is none of these is a decision somebody
        // has to come here and make.
        let minted;
        let (id, kind, person) = match whose {
            Whose::Person(who) => (who.as_str(), "user", Some(who.as_str())),
            Whose::Team(team) => (team.as_str(), "team", None),
            // **A further organisation, so the id cannot be the account's.**
            // `principals.id` is a primary key and the account id is already
            // taken by their first principal, so this one is minted here —
            // no caller chooses it, which is what stops two callers choosing
            // the same one.
            Whose::PersonAlsoIn(who) => {
                // Already there is the ordinary case: `seat` is idempotent
                // because an invitation can complete against a membership
                // that already exists, and `principals_person_per_org`
                // would refuse a second row anyway. Answering with the slug
                // they already have is what makes this safe to call twice.
                if let Some(slug) = sqlx::query_scalar::<_, String>(
                    "SELECT slug FROM principals WHERE user_id = $1 AND org_id = $2",
                )
                .bind(who.as_str())
                .bind(org.as_str())
                .fetch_optional(&mut *conn)
                .await
                .context("looking for an identity this person already has here")?
                {
                    return Ok(slug);
                }
                minted = ft_core::UserId::new();
                (minted.as_str(), "user", Some(who.as_str()))
            }
        };
        let base = ft_core::slug(name);
        // **The numbered names, and then one that cannot be taken.**
        //
        // Numbering is what makes a second Ana `ana_2` rather than
        // `ana_01k9…`, and it is worth keeping for the ordinary collision.
        // What it cannot be is the *end* of the list. `slug` keeps only
        // `[a-z0-9]` and turns every run of anything else into one `_`, so
        // the names that reduce to a single slug are unlimited and a caller
        // who picks the names can always make another one — which, on the
        // unauthenticated path this is reached from, turned "the numbers ran
        // out" into a fact about rows the caller did not write.
        //
        // `id` is the primary key of the row being written, minted for it
        // and held by nothing else, so the last name here is free unless the
        // same id is written twice. There is no sequence of requests that
        // reaches the end of this loop.
        let numbered = (0..20u32).map(|attempt| {
            if attempt == 0 {
                base.clone()
            } else {
                format!("{base}_{}", attempt + 1)
            }
        });
        for slug in numbered.chain(std::iter::once(format!("{base}_{id}"))) {
            let done = sqlx::query(
                // `user_id` is written here rather than patched on afterwards,
                // because the foreign key behind it is `DEFERRABLE INITIALLY
                // DEFERRED` and for a first principal the `users` row does not
                // exist yet — the cycle between `users_are_principals` and
                // `principals_person_is_a_user` is settled at commit, which is
                // this transaction's commit and not a later one.
                "INSERT INTO principals (id, org_id, kind, slug, name, user_id)
                 VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
            )
            .bind(id)
            .bind(org.as_str())
            .bind(kind)
            .bind(&slug)
            .bind(name)
            .bind(person)
            .execute(&mut *conn)
            .await
            .context("writing an identity")?;
            if done.rows_affected() == 1 {
                return Ok(slug);
            }
        }
        // **No `name` in it**, which is not tidiness: `name` is the username
        // a signup derived from the address somebody typed, this `Err`
        // reaches `tracing::error!` in `api::auth::signup`, and that handler
        // states on every arm that the address is never logged. The id and
        // the organisation are the installation's own values.
        bail!(
            "could not find a free name for {kind} {id} in {org}",
            org = org.as_str()
        )
    }

    /// Mark a principal as gone, keeping the row so its slug is never reissued.
    ///
    /// The `users` or `teams` row is deleted by the caller — cascades take the
    /// sessions and memberships with it. This is what survives, and it is the
    /// reason an exception written on somebody else's resource cannot land on a
    /// new person with the same name.
    ///
    /// **No organisation filter.** `principals` carries one, but this is keyed
    /// by `id` — a ULID, unique across every organisation — so there is no
    /// second row for a filter to exclude. Unlike `forget_exceptions` beside
    /// it, nothing here is resolved from a name.
    pub async fn retire_principal(tx: &mut Transaction<'_, Postgres>, id: &str) -> Result<()> {
        sqlx::query(
            "UPDATE principals SET retired_at = now() WHERE id = $1 AND retired_at IS NULL",
        )
        .bind(id)
        .execute(&mut **tx)
        .await
        .context("retiring an identity")?;
        Ok(())
    }

    /// The one row an organisation cannot work without, plus the team that is
    /// everybody.
    pub async fn provision_organization(
        tx: &mut Transaction<'_, Postgres>,
        org: &OrgId,
    ) -> Result<(TeamId, DirectoryId)> {
        let team = TeamId::new();
        Self::provision_principal(tx, org, Whose::Team(&team), "Everyone").await?;
        sqlx::query(
            "INSERT INTO teams (id, org_id, name, everyone) VALUES ($1, $2, 'Everyone', TRUE)",
        )
        .bind(team.as_str())
        .bind(org.as_str())
        .execute(&mut **tx)
        .await
        .context("creating the everyone team")?;

        let directory = DirectoryId::new();
        sqlx::query(
            "INSERT INTO directories (id, org_id, name, slug) VALUES ($1, $2, 'Shared', 'shared')",
        )
        .bind(directory.as_str())
        .bind(org.as_str())
        .execute(&mut **tx)
        .await
        .context("creating the shared directory")?;

        // Writer, not viewer. This is where compute goes when somebody shares
        // it, and everybody could always run on every machine — a viewer grant
        // here would be a permission system that took something away on the
        // way in.
        sqlx::query(
            "INSERT INTO grants (directory_id, subject_kind, subject_id, level)
             VALUES ($1, 'team', $2, 'writer')",
        )
        .bind(directory.as_str())
        .bind(team.as_str())
        .execute(&mut **tx)
        .await
        .context("opening the shared directory to everybody")?;

        Ok((team, directory))
    }

    /// File something somewhere else, and take its attachments with it.
    ///
    /// **The one place a transfer happens.** SQL cascades a delete and cannot
    /// cascade a move: nothing in the schema can say "when this changes hands,
    /// so does that". So the knowledge of what hangs off what lives here, in
    /// one function, the way `filed_where` is the one place access is defined.
    /// A reviewer checks this file, not thirty call sites.
    ///
    /// What moves with what:
    ///
    /// * an **agent account** carries its credential — the secret at
    ///   `agent/<credential_key>`, which is not a thing anybody files on its own
    ///   and would otherwise be left behind in the old owner's name, leaving a
    ///   subscription filed in one place whose token opens in another;
    /// * a **secret** is itself re-sealed, because its owner is in the
    ///   associated data of both crypto layers — see [`Vault::hand_over`];
    /// * a **workspace** and a **machine** carry nothing: what hangs off them —
    ///   runs, events, usage — are records of what happened, and a record of
    ///   the past does not change hands.
    ///
    /// Nothing about the thing itself moves either way: a workspace keeps its
    /// worktree, its branch and the agents running in it. What changes is who
    /// can reach it.
    pub async fn transfer(
        &self,
        vault: &crate::vault::Vault,
        kind: FiledKind,
        id: &str,
        to: &ResourcePath,
        by: &str,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;
        self.transfer_in(tx.tx(), vault, kind, id, to, by).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The same, inside somebody else's transaction — see [`Vault::hand_over_in`].
    ///
    /// Which organisation's row is moving is not derivable from `id`: a
    /// secret is addressed by `scope/name/owner`, and with an empty owner —
    /// the organisation's own — that triple names one row per organisation.
    /// It comes from [`crate::org::Home`] like every other answer to that
    /// question in this crate, and the `Org` it resolves to is what the vault
    /// key is built from.
    pub async fn transfer_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        vault: &crate::vault::Vault,
        kind: FiledKind,
        id: &str,
        to: &ResourcePath,
        // `by` is who did it, spelled the way a person reads it: it ends up in
        // the vault's access log, which is read by somebody trying to find out
        // who moved a credential, and an id there is a lookup they cannot do.
        by: &str,
    ) -> Result<()> {
        let scoped = self.scoped().await?;

        // Who the new root *is*, for anything sealed against an owner. A person
        // or a directory: both are ids, and the vault does not care which.
        let holder = holder_at(&mut **tx, scoped.org_id(), to).await?;

        match kind {
            FiledKind::Secret => {
                let (scope, name, addressed) = split_secret(id)?;
                let owner: String = sqlx::query_scalar(
                    "SELECT owner FROM secrets
                      WHERE org_id = $1 AND scope = $2 AND name = $3 AND owner = $4",
                )
                .bind(scoped.org_id())
                .bind(scope)
                .bind(name)
                .bind(addressed)
                .fetch_optional(&mut **tx)
                .await?
                .context("no secret here to hand over")?;

                if owner != holder {
                    vault
                        .hand_over(
                            crate::vault::Key::of(scoped.org(), scope, name, &owner),
                            &holder,
                            &format!("filed at {to} by {by}"),
                        )
                        .await?;
                }
                // `holder`, not the owner it had: `hand_over` moves the row,
                // because the owner is half the primary key. Either way the row
                // to file is the holder's by the time we are here — and naming
                // it by scope and name alone filed every namesake with it,
                // which is two people's GitHub token on one person's move.
                sqlx::query(
                    "UPDATE secrets SET path = $1::ltree
                      WHERE org_id = $2 AND scope = $3 AND name = $4 AND owner = $5",
                )
                .bind(to.to_ltree())
                .bind(scoped.org_id())
                .bind(scope)
                .bind(name)
                .bind(&holder)
                .execute(&mut **tx)
                .await?;
            }
            FiledKind::AgentAccount => {
                // The credential's owner is read from the row that has it, and
                // never from `agent_accounts.user_id`.
                //
                // `user_id` is who connected the subscription, which stops being
                // who holds its credential the first time one is filed. Taking
                // an account *back* then compared `user_id` with itself, found
                // them equal, and quietly moved nothing — so the account came
                // home and its key stayed with the directory, where its owner
                // could no longer see it and no later move could find it either.
                let credential: String = sqlx::query_scalar(
                    "SELECT credential_key FROM agent_accounts WHERE id = $1 AND org_id = $2",
                )
                .bind(id)
                .bind(scoped.org_id())
                .fetch_optional(&mut **tx)
                .await?
                .context("no agent account here")?;

                let owner: Option<String> = sqlx::query_scalar(
                    "SELECT owner FROM secrets
                      WHERE org_id = $1 AND scope = $2 AND name = $3",
                )
                .bind(scoped.org_id())
                .bind(crate::vault::AGENT)
                .bind(&credential)
                .fetch_optional(&mut **tx)
                .await?;

                // The credential follows the subscription. It is attached, not
                // filed: it has no path, and this is the only thing that ever
                // moves it. Nothing stored yet is nothing to move — a first
                // `connect` writes it under whoever holds the account then.
                if let Some(owner) = owner.filter(|o| o != &holder) {
                    vault
                        .hand_over(
                            crate::vault::Key::of(
                                scoped.org(),
                                crate::vault::AGENT,
                                &credential,
                                &owner,
                            ),
                            &holder,
                            &format!("its subscription was filed at {to} by {by}"),
                        )
                        .await?;
                }

                sqlx::query(
                    "UPDATE agent_accounts SET path = $1::ltree WHERE id = $2 AND org_id = $3",
                )
                .bind(to.to_ltree())
                .bind(id)
                .bind(scoped.org_id())
                .execute(&mut **tx)
                .await?;
            }
            FiledKind::Project => {
                // **The project and every workspace in it, or neither.**
                //
                // A project grants nothing, and nothing reaches a workspace
                // *through* one. What filing a project does is move the
                // workspaces in it to the same root, so the directory grants
                // them by their own paths and the path stays the only answer
                // to "who may reach this" — which is the failure §1 of the
                // ADR exists to prevent. The project is what moves them
                // together; it is never what lets anybody in.
                //
                // **Half-moved is the state that must be impossible.** A
                // workspace left at the old root while its project sits at
                // the new one breaks D3 and is stranded: it is in a project
                // it may not be in, and nothing would ever put it right. Two
                // statements in one transaction, in the one function a
                // transfer goes through, so there is no second call to fail
                // between them and no later caller to forget the second half.
                let held: (String, String) = sqlx::query_as(
                    "SELECT name, path::text FROM projects WHERE id = $1 FOR UPDATE",
                )
                .bind(id)
                .fetch_optional(&mut **tx)
                .await?
                .context("no project here to file")?;
                let (name, was) = held;

                // Names are unique per permission root, so the destination
                // may already have one of this name. Asked before the write
                // so the refusal names the project already there rather than
                // a path nobody typed; the index is still what decides.
                let root = to.to_ltree();
                let root = root.split('.').take(2).collect::<Vec<_>>().join(".");
                if crate::projects::named_in(&mut **tx, &root, &name, Some(id)).await? {
                    bail!(
                        "{}",
                        crate::projects::taken(whose_root(&mut **tx, to).await?.as_deref(), &name)
                    );
                }

                // **And a project leaving its root leaves its environment
                // behind**, which is D3's other half said the way D4 is said
                // for a workspace's project. An environment lives under one
                // root and a project may only point at one under its own, so
                // a move that changes the root is a move away from the
                // environment whether or not anybody says so — and leaving
                // the pointer would be every session in a directory running a
                // setup script from a root nobody there can reach.
                //
                // In the same statement rather than beside it: `path` on the
                // right-hand side of a `SET` is the row's value *before* this
                // update, so one statement compares where it was with where it
                // is going. Nothing to roll back and no code path that can
                // forget.
                let done = sqlx::query(
                    "UPDATE projects SET path = $1::ltree, \
                            environment_id = CASE \
                                WHEN subpath(path, 0, 2) = subpath($1::ltree, 0, 2) \
                                THEN environment_id ELSE NULL END \
                      WHERE id = $2",
                )
                .bind(to.to_ltree())
                .bind(id)
                .execute(&mut **tx)
                .await
                .map_err(|_| anyhow::anyhow!("there is already something filed at {to}"))?;
                anyhow::ensure!(done.rows_affected() == 1, "no project here to file");

                // Anything already filed where one of the workspaces would
                // land. Asked before the write for the same reason the name
                // is: the unique index on `workspaces.path` is what decides,
                // and this is what makes the answer name the two in the way
                // rather than a path nobody typed.
                //
                // Both names, because a display name and its label are not
                // the same thing — `Ledger Rounding!` and `ledger rounding`
                // are one label and two names, and the asker can only act on
                // the one that is in the project.
                let clash: Option<(String, String)> = sqlx::query_as(
                    "SELECT x.name, w.name FROM workspaces w \
                       JOIN workspaces x \
                         ON x.path = subpath($1::ltree, 0, 2) || subpath(w.path, 2) \
                        AND x.id <> w.id AND x.org_id = $3 \
                      WHERE w.project_id = $2 AND w.org_id = $3 \
                      ORDER BY w.name LIMIT 1",
                )
                .bind(to.to_ltree())
                .bind(id)
                .bind(scoped.org_id())
                .fetch_optional(&mut **tx)
                .await
                .context("looking for something already filed there")?;
                if let Some((theirs, mine)) = clash {
                    bail!("{}", crate::projects::in_the_way(&theirs, &mine));
                }

                // The workspaces, to the same root, each keeping the name it
                // already had: `subpath(path, 2)` is everything after the
                // root, so one prefix differs and a move stays legible in a
                // log.
                //
                // **`project_id` is deliberately left alone.** D4 clears it
                // when a workspace's root changes on its own, because a
                // project lives under one root and a workspace that left has
                // left the project. Here the project is going with them, so
                // there is nothing to leave — and D3 holds on the other side
                // because both ended up at the same root.
                //
                // Nothing is re-sealed: a workspace carries no secret of its
                // own. What hangs off one — runs, events, usage — is a record
                // of the past, and a record of the past does not change hands.
                let moved = sqlx::query(
                    "UPDATE workspaces SET path = subpath($1::ltree, 0, 2) || subpath(path, 2) \
                      WHERE project_id = $2 AND org_id = $3",
                )
                .bind(to.to_ltree())
                .bind(id)
                .bind(scoped.org_id())
                .execute(&mut **tx)
                .await
                .context("filing the workspaces in a project")?;

                tracing::info!(
                    project = %name, from = %was, to = %to, by = %by,
                    workspaces = moved.rows_affected(), "project filed, with what it holds",
                );
            }
            FiledKind::Environment => {
                // **The environment and every variable it holds, or
                // neither.**
                //
                // An environment's variables are *Attached*: vault rows at
                // `environment:<id>` with `path IS NULL`, sealed against the
                // holder — the person whose root it is, or the directory it
                // is filed in. The owner is in the associated data of both
                // crypto layers, so moving the environment without re-sealing
                // them leaves a team's variables opening in the name of
                // whoever happened to make it, where no later move can find
                // them. SQL cascades a delete and cannot cascade a move, so
                // this is the only thing that does it.
                //
                // **`hand_over_in` and not `hand_over`**, which is where this
                // arm differs from the two above it. Those re-seal one
                // credential on the vault's own connection; this one may
                // re-seal twenty, and a failure on the seventh would leave six
                // moved with nothing to say which — the gap `hand_over_in`'s
                // own doc comment describes for offboarding, arriving here for
                // the same reason. Filing an environment is one decision, so
                // it is one transaction: the path, the projects it releases
                // and every variable commit together or not at all.
                let held: (String, String) = sqlx::query_as(
                    "SELECT name, path::text FROM environments \
                      WHERE id = $1 AND org_id = $2 FOR UPDATE",
                )
                .bind(id)
                .bind(scoped.org_id())
                .fetch_optional(&mut **tx)
                .await?
                .context("no environment here to file")?;
                let (name, was) = held;

                // Names are unique per permission root, so the destination may
                // already have one of this name. Asked before the write so the
                // refusal names the environment already there rather than a
                // path nobody typed; the index is still what decides.
                let root = to.to_ltree();
                let root = root.split('.').take(2).collect::<Vec<_>>().join(".");
                if crate::environments::named_in(&mut **tx, &root, &name, Some(id)).await? {
                    bail!(
                        "{}",
                        crate::environments::taken(
                            whose_root(&mut **tx, to).await?.as_deref(),
                            &name
                        )
                    );
                }

                let done = sqlx::query(
                    "UPDATE environments SET path = $1::ltree WHERE id = $2 AND org_id = $3",
                )
                .bind(to.to_ltree())
                .bind(id)
                .bind(scoped.org_id())
                .execute(&mut **tx)
                .await
                .map_err(|_| anyhow::anyhow!("there is already something filed at {to}"))?;
                anyhow::ensure!(done.rows_affected() == 1, "no environment here to file");

                // **D3, from the other end.** A project may only point at an
                // environment under its own permission root. Moving the
                // environment is what breaks that for the projects it leaves
                // behind, so they are released here — in the same transaction,
                // by the same rule, rather than left as a pointer across two
                // roots for somebody to find later. A project that is going to
                // the same root keeps it, which is the ordinary case when a
                // whole directory of work is being filed.
                let released = sqlx::query(
                    "UPDATE projects SET environment_id = NULL \
                      WHERE environment_id = $1 AND org_id = $2 \
                        AND subpath(path, 0, 2) <> subpath($3::ltree, 0, 2)",
                )
                .bind(id)
                .bind(scoped.org_id())
                .bind(to.to_ltree())
                .execute(&mut **tx)
                .await
                .context("releasing the projects an environment is leaving")?;

                // The variables. Read by scope inside this transaction, so the
                // set that moves is the set that was there.
                //
                // **Owned by the root this environment is leaving, and not
                // merely sitting at its scope.** An environment's variables are
                // sealed against its holder — that is what `env_scope` rows
                // are, and what `api::environments` writes — so the set that
                // moves with it is the set sealed against where it was. A row
                // at this scope under any other owner is not one of the
                // environment's variables and is not adopted by a move: it is
                // left exactly where it is, under the owner it already had,
                // and no name of it ever becomes the holder's. The scope is
                // addressable by id alone, so what makes these the
                // environment's is the seal rather than the scope.
                //
                // Without the owner on this line a move is an adoption, and
                // the thing adopted is a variable *name* — which the header of
                // `crate::environments` argues is the same kind of thing as a
                // grant, because the worker runs setup under `sh -lc`.
                let leaving =
                    holder_at(&mut **tx, scoped.org_id(), &ResourcePath::from_stored(&was))
                        .await
                        .context("reading who an environment's variables are sealed against")?;
                let scope = crate::environments::env_scope_of(id);
                let variables: Vec<String> = sqlx::query_scalar(
                    "SELECT name FROM secrets \
                      WHERE org_id = $1 AND scope = $2 AND owner = $3 ORDER BY name",
                )
                .bind(scoped.org_id())
                .bind(&scope)
                .bind(&leaving)
                .fetch_all(&mut **tx)
                .await
                .context("reading the variables an environment holds")?;

                let mut resealed = 0usize;
                // Filed where it already is — nothing to re-seal, and
                // `hand_over_in` would open and close the same envelope.
                if leaving != holder {
                    for variable in &variables {
                        vault
                            .hand_over_in(
                                tx,
                                crate::vault::Key::of(scoped.org(), &scope, variable, &leaving),
                                &holder,
                                &format!("its environment was filed at {to} by {by}"),
                            )
                            .await?;
                        resealed += 1;
                    }
                }

                tracing::info!(
                    environment = %name, from = %was, to = %to, by = %by,
                    variables = resealed, projects_released = released.rows_affected(),
                    "environment filed, with what it holds",
                );
            }
            other => {
                // **A profile can be refused for a reason the path does not
                // show.** It carries the key of the folder its `PROFILE.md`
                // was in, `roles_author_key` makes that one profile within one
                // directory, and an import is what writes the first of them.
                // The index answers a clash with a constraint name once the
                // transaction is already aborted, so nothing is left to look
                // the other profile up with — asked here, where it can be
                // named and the person can see which two are in the way.
                if matches!(other, FiledKind::Role) {
                    if let Some(key) = crate::roles::key_of_role(&mut **tx, id).await? {
                        let beside = crate::roles::filed_beside(to);
                        if let Some(held) =
                            crate::roles::keyed_already(&mut **tx, &beside, &key, Some(id)).await?
                        {
                            bail!(
                                "`{held}` is already filed there and carries the key `{key}`, so \
                                 this profile stays where it is. File one of the two somewhere \
                                 else, or rename the folder one of them was imported from."
                            );
                        }
                    }
                }
                let table = Self::table(other);
                // **D4 — a workspace leaving its permission root leaves its
                // project behind.** A project lives under one root and a
                // workspace may only be in a project under its own, so a move
                // that changes the root is a move out of the project whether
                // or not anybody says so. The product already says filing
                // hands a workspace over; this is the same sentence about
                // folders, and the dialog says it before it happens.
                //
                // In the same statement rather than beside it: `path` on the
                // right-hand side of a `SET` is the row's value *before* this
                // update, so one statement can compare where it was with where
                // it is going. Nothing to roll back and no code path that can
                // forget — which is the standard `on delete set null` set for
                // the other half of this rule.
                let releases = if matches!(other, FiledKind::Workspace) {
                    ", project_id = CASE                        WHEN subpath(path, 0, 2) = subpath($1::ltree, 0, 2)                        THEN project_id ELSE NULL END"
                } else {
                    ""
                };
                // Every table this arm can name carries `org_id` — `secrets`,
                // the one that does not, is handled in its own arm above. An
                // id is a ULID and cannot collide, so this is the defence in
                // depth `docs/org-scoping.md` asks of a write by id: an id
                // that leaks in a log or a support ticket is not by itself
                // enough to move another tenant's row.
                let done = sqlx::query(&format!(
                    "UPDATE {table} SET path = $1::ltree{releases} WHERE id = $2 AND org_id = $3"
                ))
                .bind(to.to_ltree())
                .bind(id)
                .bind(scoped.org_id())
                .execute(&mut **tx)
                .await
                .map_err(|_| anyhow::anyhow!("there is already something filed at {to}"))?;
                anyhow::ensure!(
                    done.rows_affected() == 1,
                    "no {} here to file",
                    other.singular()
                );
            }
        }
        Ok(())
    }

    // ── exceptions ─────────────────────────────────────────────────────

    /// The key a principal is named by inside `extra_perms`.
    ///
    /// `u/<slug>` and `t/<slug>` — the same spelling a path uses, because they
    /// name the same things. Built here and nowhere else.
    ///
    /// **Resolved through [`principal_in`], which is what makes sharing work
    /// for an account that signed up.** This read `WHERE id = $1` and nothing
    /// else, on a guarded handle — so the row it was looking for had to be a
    /// principal *in the acting organisation*, and the id the dialog sends is
    /// a `users.id`. Those are the same value only for somebody whose account
    /// was minted inside the organisation they are being shared with.
    /// `create_signup_user` files an account's anchor in the **installation's**
    /// organisation and `adopt_organization` mints a second principal for the
    /// one they go on to run, so on Firetower Cloud they never are.
    /// `docs/a-principal-per-membership.md` and [`Whose::PersonAlsoIn`].
    async fn exception_key(&self, principal: &str) -> Result<String> {
        let scoped = self.scoped().await?;
        let found = principal_in(scoped.pool(), scoped.org_id(), principal)
            .await
            .context("looking up who an exception is for")?;
        let found = found.context(copy::NOT_IN_THIS_ORGANISATION)?;
        Ok(match found.kind.as_str() {
            "team" => format!("t/{slug}", slug = found.slug),
            _ => format!("u/{slug}", slug = found.slug),
        })
    }

    /// Who is named on this resource, over and above where it is filed.
    pub async fn exceptions_on(&self, kind: FiledKind, id: &str) -> Result<Vec<Exception>> {
        let table = Self::table(kind);
        let row: Option<serde_json::Value> = match kind {
            FiledKind::Secret => {
                let (scope, name, owner) = split_secret(id)?;
                let scoped = self.scoped().await?;
                sqlx::query_scalar(
                    "SELECT extra_perms FROM secrets
                      WHERE org_id = $1 AND scope = $2 AND name = $3 AND owner = $4",
                )
                .bind(scoped.org_id())
                .bind(scope)
                .bind(name)
                .bind(owner)
                .fetch_optional(scoped.pool())
                .await?
            }
            _ => {
                sqlx::query_scalar(&format!("SELECT extra_perms FROM {table} WHERE id = $1"))
                    .bind(id)
                    .fetch_optional(&self.pool)
                    .await?
            }
        };
        let Some(serde_json::Value::Object(map)) = row else {
            return Ok(Vec::new());
        };
        if map.is_empty() {
            return Ok(Vec::new());
        }

        // One read for every name, rather than one per entry. The slug is what
        // the blob holds; a person reads the name.
        let slugs: Vec<String> = map
            .keys()
            .filter_map(|k| k.split_once('/').map(|(_, s)| s.to_string()))
            .collect();
        let named: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT id, kind, slug FROM principals WHERE slug = ANY($1) AND retired_at IS NULL",
        )
        .bind(&slugs)
        .fetch_all(&self.pool)
        .await?;

        let mut out = Vec::new();
        for (principal, kind_of, slug) in named {
            let key = if kind_of == "team" {
                format!("t/{slug}")
            } else {
                format!("u/{slug}")
            };
            let Some(level) = map.get(&key).and_then(|v| v.as_str()) else {
                continue;
            };
            out.push(Exception {
                subject_kind: if kind_of == "team" {
                    SubjectKind::Team
                } else {
                    SubjectKind::Person
                },
                subject_id: principal,
                level: parse_level(level)?,
            });
        }
        Ok(out)
    }

    /// Let somebody into one resource, without moving it.
    ///
    /// **Capped at writer.** `admin` is not spellable here: administration
    /// belongs to the path, so exactly one place answers "who may change
    /// permissions". Somebody admin-by-exception could otherwise rewrite the
    /// grants of a directory they were only an exception to.
    pub async fn set_exception(
        &self,
        kind: FiledKind,
        id: &str,
        principal: &str,
        level: Level,
    ) -> Result<()> {
        anyhow::ensure!(
            level < Level::Admin,
            "somebody let into one thing cannot administer it — share the directory it is in instead"
        );
        let key = self.exception_key(principal).await?;
        self.write_exception(kind, id, &key, Some(level)).await
    }

    /// Take one back. Nothing else about the resource changes.
    pub async fn remove_exception(&self, kind: FiledKind, id: &str, principal: &str) -> Result<()> {
        let key = self.exception_key(principal).await?;
        self.write_exception(kind, id, &key, None).await
    }

    /// Only the `Secret` arm names an organisation — every other kind is
    /// keyed by a globally unique id, so there is nothing to filter away.
    async fn write_exception(
        &self,
        kind: FiledKind,
        id: &str,
        key: &str,
        level: Option<Level>,
    ) -> Result<()> {
        let table = Self::table(kind);
        // `||` merges a key in, `-` takes one out. Either way the rest of the
        // blob is untouched, so two people editing different entries at once do
        // not overwrite each other.
        let set = match level {
            Some(_) => "extra_perms = extra_perms || jsonb_build_object($1::text, $2::text)",
            None => "extra_perms = extra_perms - $1::text",
        };
        let level = level.map(|l| l.as_str()).unwrap_or("");

        let done = match kind {
            FiledKind::Secret => {
                let (scope, name, owner) = split_secret(id)?;
                let scoped = self.scoped().await?;
                sqlx::query(&format!(
                    "UPDATE secrets SET {set}
                      WHERE org_id = $3 AND scope = $4 AND name = $5 AND owner = $6"
                ))
                .bind(key)
                .bind(level)
                .bind(scoped.org_id())
                .bind(scope)
                .bind(name)
                .bind(owner)
                .execute(scoped.pool())
                .await?
            }
            _ => {
                sqlx::query(&format!("UPDATE {table} SET {set} WHERE id = $3"))
                    .bind(key)
                    .bind(level)
                    .bind(id)
                    .execute(&self.pool)
                    .await?
            }
        };
        anyhow::ensure!(done.rows_affected() == 1, "no {} here", kind.singular());
        Ok(())
    }

    /// Take a departed principal out of every blob that named them.
    ///
    /// **Hygiene, not the guarantee.** What makes a stale `{"u/ana": "writer"}`
    /// harmless is that `ana` is never issued to anybody again — see
    /// `principals`. This keeps the rows tidy and the screens honest; if a table
    /// is ever added and forgotten here, the cost is a dead entry rather than a
    /// stranger's access.
    ///
    /// **Takes the organisation, because the key is a name.** `u/ana` and
    /// `t/reviewers` are built from a slug, and a slug is unique only within an
    /// organisation — so removing one organisation's `ana` used to strip
    /// `{"u/ana": "writer"}` off every other organisation's workspaces, hosts,
    /// subscriptions, secrets and skills as well. Hygiene there is somebody
    /// else's access quietly revoked, which is the same collision
    /// `access::filed_where` had and the same equality settles it.
    pub async fn forget_exceptions(
        tx: &mut Transaction<'_, Postgres>,
        org: &OrgId,
        key: &str,
    ) -> Result<()> {
        // **`environments` is in this list and `projects` is not**, which is
        // a gap in the older entry rather than a distinction being drawn
        // here: an exception left on any Placed row outlives the person it
        // names. It matters more on this one. `{"u/ana": "writer"}` on an
        // environment is somebody who can read a team's setup script and
        // point their own project at it, and a slug is never reissued only
        // because `principals` keeps the retired row — sweeping the entry is
        // the hygiene that stops the list of who can reach it reading as a
        // name with nobody behind it.
        for table in [
            "workspaces",
            "hosts",
            "agent_accounts",
            "secrets",
            "skills",
            "environments",
        ] {
            sqlx::query(&format!(
                "UPDATE {table} SET extra_perms = extra_perms - $1::text
                  WHERE org_id = $2 AND extra_perms ? $1"
            ))
            .bind(key)
            .bind(org.as_str())
            .execute(&mut **tx)
            .await
            .with_context(|| format!("forgetting exceptions in {table}"))?;
        }
        Ok(())
    }

    // ── grants ─────────────────────────────────────────────────────────

    /// Who may do what here, people first, then teams, by name.
    pub async fn grants_on(&self, directory: &str) -> Result<Vec<Grant>> {
        let rows = sqlx::query(
            "SELECT g.subject_kind, g.subject_id, g.level,
                    COALESCE(p.name, '(gone)') AS subject_name
               FROM grants g
               LEFT JOIN principals p ON p.id = g.subject_id
              WHERE g.directory_id = $1
              ORDER BY g.subject_kind, lower(COALESCE(p.name, ''))",
        )
        .bind(directory)
        .fetch_all(&self.pool)
        .await
        .context("reading the grants on a directory")?;

        rows.into_iter()
            .map(|r| {
                Ok(Grant {
                    subject_kind: parse_subject(&r.get::<String, _>("subject_kind"))?,
                    subject_id: r.get("subject_id"),
                    subject_name: r.get("subject_name"),
                    level: parse_level(&r.get::<String, _>("level"))?,
                })
            })
            .collect()
    }

    /// Give a person or a team a level here, replacing whatever they had.
    ///
    /// Refuses to leave a directory with nobody to administer it. That is the
    /// same rule as the last administrator of the organisation, for the same
    /// reason: a directory nobody can change the grants on is a locked room,
    /// and the things filed in it are inside.
    pub async fn set_grant(
        &self,
        directory: &str,
        kind: SubjectKind,
        subject: &str,
        level: Level,
        by: &UserId,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;

        // Locked for the length of the check, so two people demoting the last
        // two administrators at once cannot both find somebody else still there.
        //
        // **And it answers which organisation this grant is in.** `grants`
        // carries no `org_id` — `docs/grants-and-team-members-have-no-
        // organisation.md` — so the organisation of a grant *is* the
        // organisation of its directory, and reading it off the row that was
        // just locked is the only spelling that cannot disagree with it.
        // Taking it from the handle instead would make the answer depend on
        // whoever keyed the handle, which is the class of defect this whole
        // change is about: `isolation::surfaces` reaches this method on an
        // installation-keyed handle, and so does any future caller that
        // forgets `acting_in`.
        //
        // The handle still has to be able to *see* the directory — the
        // `org_isolation` policy on `directories` is what that `SELECT`
        // passes through — so this reads an organisation the caller has
        // already been admitted to rather than one it named.
        let here: String =
            sqlx::query_scalar("SELECT org_id FROM directories WHERE id = $1 FOR UPDATE")
                .bind(directory)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| anyhow::anyhow!("no directory here"))?;

        // **Resolved before anything is written, and every statement below
        // uses the resolved id.** `keep_an_administrator` counts grants by
        // `subject_id`, so an unresolved id there would ask whether somebody
        // who holds no grant is the last administrator and answer "no, go
        // ahead" to every demotion.
        let subject = Self::named_here(tx.tx(), &here, kind, subject).await?;
        let by = Self::granted_by_here(tx.tx(), &here, by).await?;

        if level < Level::Admin {
            Self::keep_an_administrator(tx.tx(), directory, kind, &subject).await?;
        }

        sqlx::query(
            "INSERT INTO grants (directory_id, subject_kind, subject_id, level, granted_by)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (directory_id, subject_kind, subject_id)
             DO UPDATE SET level = $4, granted_by = $5, granted_at = now()",
        )
        .bind(directory)
        .bind(kind.as_str())
        .bind(&subject)
        .bind(level.as_str())
        .bind(&by)
        .execute(&mut *tx)
        .await
        .context("writing a grant")?;

        tx.commit().await?;
        Ok(())
    }

    pub async fn revoke(&self, directory: &str, kind: SubjectKind, subject: &str) -> Result<()> {
        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;

        // The organisation off the row, for [`Self::set_grant`]'s reason.
        let here: String =
            sqlx::query_scalar("SELECT org_id FROM directories WHERE id = $1 FOR UPDATE")
                .bind(directory)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| anyhow::anyhow!("no directory here"))?;

        // The same resolution the write does, so that taking a grant back
        // reaches the row that giving it wrote. Both ends of the pair take
        // either id.
        let subject = Self::named_here(tx.tx(), &here, kind, subject).await?;

        Self::keep_an_administrator(tx.tx(), directory, kind, &subject).await?;

        sqlx::query(
            "DELETE FROM grants WHERE directory_id = $1 AND subject_kind = $2 AND subject_id = $3",
        )
        .bind(directory)
        .bind(kind.as_str())
        .bind(&subject)
        .execute(&mut *tx)
        .await
        .context("revoking a grant")?;

        tx.commit().await?;
        Ok(())
    }

    /// The principal id a grant must name for this subject, here.
    ///
    /// **Was `exists`, and the rename is the change.** The old one asked
    /// whether an id was a live principal of the right kind and let the
    /// caller write the id it had been given — which is correct only while
    /// `principals.id` and `users.id` are the same value. It is
    /// [`principal_in`] now: the same liveness guarantee, plus the
    /// organisation, plus the id that actually belongs in the column.
    ///
    /// `grants.subject_id` carries a foreign key to `principals`, so the
    /// database catches an id that was never anybody. What it cannot catch is
    /// an id that *was* somebody — a principal outlives the account it
    /// belonged to, on purpose, so that a slug is never reissued — nor one
    /// that is somebody **next door**. Both are this.
    async fn named_here(
        tx: &mut Transaction<'_, Postgres>,
        org_id: &str,
        kind: SubjectKind,
        subject: &str,
    ) -> Result<String> {
        let wanted = match kind {
            SubjectKind::Person => "user",
            SubjectKind::Team => "team",
        };
        match principal_in(&mut **tx, org_id, subject).await? {
            // The kind is checked rather than taken from the row: a caller
            // that says `team` and sends a person's id is asking for a grant
            // whose `subject_kind` and subject disagree, and
            // `directory_access` resolves the two arms by that column.
            Some(found) if found.kind == wanted => Ok(found.id),
            _ => bail!("{}", copy::NOT_IN_THIS_ORGANISATION),
        }
    }

    /// The principal id to record as whoever wrote a grant, if there is one.
    ///
    /// `granted_by` references `principals` too, and took the same
    /// unqualified `users.id`. It is provenance rather than access, so
    /// getting it wrong does not let anybody in — what it does is make the
    /// record of who handed out access point at a row the organisation
    /// cannot read, which is the half of this defect that reads as `(gone)`.
    ///
    /// **It answers `None` rather than refusing, and that is the whole
    /// difference from [`Self::named_here`].** `granted_by` is nullable and
    /// `on delete set null`, so the column already has a spelling for *we do
    /// not know who*. Turning a missing one into an error would convert a
    /// blank name into a failed grant — a worse outcome than the defect
    /// being fixed, and reachable from any caller acting for somebody who is
    /// not a member here. The first version of this change refused, and
    /// `invitations::tests::an_organisation_you_can_use` and
    /// `isolation::surfaces::somebody_in_two_organisations_reaches_each_
    /// through_its_own_names` are what said so.
    async fn granted_by_here(
        tx: &mut Transaction<'_, Postgres>,
        org_id: &str,
        by: &UserId,
    ) -> Result<Option<String>> {
        Ok(principal_in(&mut **tx, org_id, by.as_str())
            .await?
            .map(|found| found.id))
    }

    /// Refuse if taking *this* grant down would leave nobody administering.
    ///
    /// Only when the subject is an administrator here now. A directory with no
    /// administrator at all is not something to defend — it is the state this
    /// rule exists to get out of, and the shared directory a first boot makes is
    /// exactly that: one `writer` grant to the team that is everybody, and no
    /// admin. Counting "others" without first asking whether this subject is one
    /// made every grant on it refuse, which is the locked room the rule was
    /// written to prevent rather than to cause.
    ///
    /// Who unsticks such a directory is an administrator of the organisation —
    /// see `may_administer` in `api::access`, which lets them in without a
    /// grant and leaves a row with their name on it when they give themselves
    /// one.
    async fn keep_an_administrator(
        tx: &mut Transaction<'_, Postgres>,
        directory: &str,
        kind: SubjectKind,
        subject: &str,
    ) -> Result<()> {
        let is_admin_here: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM grants
                             WHERE directory_id = $1 AND level = 'admin'
                               AND subject_kind = $2 AND subject_id = $3)",
        )
        .bind(directory)
        .bind(kind.as_str())
        .bind(subject)
        .fetch_one(&mut **tx)
        .await?;

        if !is_admin_here {
            return Ok(());
        }

        let others: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM grants
              WHERE directory_id = $1 AND level = 'admin'
                AND NOT (subject_kind = $2 AND subject_id = $3)",
        )
        .bind(directory)
        .bind(kind.as_str())
        .bind(subject)
        .fetch_one(&mut **tx)
        .await?;

        if others == 0 {
            bail!("somebody has to be able to administer this directory");
        }
        Ok(())
    }
}

/// `scope/name`, as `Filed::id` spells a secret.
///
/// Split once from the left: a scope never contains a slash and a name may —
/// `env:r_01.../DATABASE_URL` is one of ours — so splitting from the right
/// would cut the name in half.
/// `scope/name/owner` — the whole of what identifies a secret.
///
/// **The owner is not optional.** `secrets` is keyed `(scope, name, owner)`
/// precisely so that two people can each authorize GitHub as themselves, so a
/// `scope/name` names *a set of rows*, not a row. It was addressed that way,
/// and the consequence was not a wrong answer but a dangerous one: naming
/// somebody on `global/GITHUB_TOKEN` updated every row with that scope and
/// name, then failed the "exactly one row" check *after* the write and with no
/// transaction to undo it — so the caller saw "no secret here" and the person
/// they named silently gained everybody's.
///
/// The owner is a user id, a directory id, or empty for the install's own —
/// none of which may contain a `/`, so the last segment is the owner and
/// whatever precedes it splits once into scope and name.
fn split_secret(id: &str) -> Result<(&str, &str, &str)> {
    let (head, owner) = id
        .rsplit_once('/')
        .ok_or_else(|| anyhow::anyhow!("{id} does not name a secret"))?;
    let (scope, name) = head
        .split_once('/')
        .ok_or_else(|| anyhow::anyhow!("{id} does not name a secret"))?;
    Ok((scope, name, owner))
}

/// A name somebody typed, trimmed, or a sentence saying why not.
fn check_name(name: &str, what: &str) -> Result<String> {
    let name = name.trim();
    anyhow::ensure!(!name.is_empty(), "{what} needs a name");
    anyhow::ensure!(name.chars().count() <= 80, "that name is too long");
    Ok(name.to_string())
}

fn directory_from_row(r: sqlx::postgres::PgRow) -> Result<Directory> {
    Ok(Directory {
        id: DirectoryId::from_stored(r.get::<String, _>("id")),
        name: r.get("name"),
        slug: r.get("slug"),
        // `try_get`, because `level` is what *this person* may do here and not
        // every read asks. A query that leaves it out means "nothing was asked",
        // which is exactly what `None` says — `get` panics instead, and one
        // query that forgot the column took down every request that reached it.
        level: r
            .try_get::<Option<String>, _>("level")
            .ok()
            .flatten()
            .map(|l| parse_level(&l))
            .transpose()?,
        workspaces: r.get("workspaces"),
        hosts: r.get("hosts"),
        agent_accounts: r.get("agent_accounts"),
        secrets: r.get("secrets"),
        skills: r.get("skills"),
        projects: r.get("projects"),
        environments: r.get("environments"),
    })
}

/// What a refusal from this module says to whoever read it.
///
/// One module rather than a literal per call site, so the sentences can be
/// reviewed and replaced as a set. There is one of them and that is
/// deliberate — see [`NOT_IN_THIS_ORGANISATION`].
pub mod copy {
    /// Picked somebody, pressed the control, and the subject is not a live
    /// principal in the organisation the request is acting in.
    ///
    /// **It replaces "there is nobody here to let in"**, which was written for
    /// a principal that does not exist and was being shown to somebody whose
    /// colleague plainly does. It said the list was empty; the list was full.
    ///
    /// **One sentence for every reason the lookup found nothing**, and that
    /// is the security property rather than brevity. The grant and exception
    /// paths take an id from the request body, so a caller may send any
    /// string they like. This answers identically whether that id names
    /// somebody in another organisation, somebody retired, or nobody at all —
    /// so the dialog cannot be used to ask whether an account exists on the
    /// installation. The read behind it cannot see another organisation's
    /// rows either; this is the half that stops the *answer* carrying what
    /// the read already could not.
    pub const NOT_IN_THIS_ORGANISATION: &str = "That person or team is not in this organisation.";
}

/// A live principal in one organisation: the row a grant or an exception may
/// name.
pub(crate) struct Here {
    /// `principals.id`, which is what `grants.subject_id` references.
    pub id: String,
    /// `user` or `team`.
    pub kind: String,
    /// What `u/<slug>` and `t/<slug>` are built from.
    pub slug: String,
}

/// Whoever this subject is **in this organisation**, by either of the two ids
/// a caller can hold.
///
/// ## The assumption this undoes
///
/// Every write in this module that names a person has taken a `users.id` and
/// put it in a `principals.id` column: `grants.subject_id`, `grants.granted_by`,
/// `directories.created_by`, and the `WHERE id = $1` behind an exception key.
/// That was not a mistake when it was written — a person had exactly one
/// principal and the backfill in
/// `20261215120000_a_principal_is_a_membership.sql` set `user_id = id`, so the
/// two ids were the same value and either name found the row.
///
/// `Whose::PersonAlsoIn` ends that. A principal minted for a *further*
/// organisation has an id of its own, and the equality now means only *the
/// organisation this account was created in*. On Firetower Cloud that is the
/// installation's organisation for everybody — `create_signup_user` files the
/// anchor there and `adopt_organization` mints the second principal — so the
/// account id a sharing dialog sends names a row in an organisation the
/// request cannot see, and the lookup answers nothing.
///
/// ## Both ids, because both are already in flight
///
/// `Access::exceptions_on` and `Access::grants_on` answer with
/// `principals.id`; `/api/v1/colleagues` answers with `users.id`; and the
/// client puts both into the same `subjectId` field. Accepting either is what
/// makes those two reads and that one write agree, and it is why no endpoint,
/// request body or generated client moves.
///
/// `ORDER BY (id = $2) DESC` settles which wins if both could match, so the
/// answer does not depend on a scan order: an exact principal id is taken as
/// one, and an account id resolves to that account's principal here.
///
/// ## What it cannot do, which is the point
///
/// **`org_id = $1`, bound from the resolved organisation and run on a guarded
/// handle.** The filter and the row-level-security policy say the same thing,
/// so a subject in another organisation is absent rather than hidden, and
/// this is not a lookup that can be turned into a question about the
/// installation. No `unguarded()`: `isolation::rls`'s count does not move.
///
/// **`retired_at IS NULL`** keeps `Access::exists`'s guarantee — a principal
/// outlives the account it belonged to, so a grant must not land on somebody
/// who has gone.
pub(crate) async fn principal_in<'e, E>(x: E, org_id: &str, subject: &str) -> Result<Option<Here>>
where
    E: sqlx::PgExecutor<'e>,
{
    let found: Option<(String, String, String)> = sqlx::query_as(
        "SELECT id, kind, slug FROM principals \
          WHERE org_id = $1 AND retired_at IS NULL AND (id = $2 OR user_id = $2) \
          ORDER BY (id = $2) DESC \
          LIMIT 1",
    )
    .bind(org_id)
    .bind(subject)
    .fetch_optional(x)
    .await
    .context("looking up who somebody is here")?;
    Ok(found.map(|(id, kind, slug)| Here { id, kind, slug }))
}

/// Who a thing filed here is sealed against — the person whose root it is, or
/// the directory it is in.
///
/// **One spelling, read by both ends of a move and by whoever writes an
/// attached secret in the first place.** The owner is half a secret's primary
/// key and half of what its value is sealed against, so a writer that resolved
/// the holder one way and [`Access::transfer_in`] another would write rows no
/// move could ever find. [`Access::holder_of`] is the same question outside a
/// transaction.
///
/// **Both lookups name the organisation, and that is not belt and braces.**
/// `principals_by_slug` and `directories_by_slug` are both `(org_id, slug)`, so
/// a bare lookup by slug can answer with another organisation's `kevin` or
/// another organisation's `shared` — and the answer is the id a credential gets
/// sealed against. Filing a subscription would hand its token to a stranger
/// with the same name.
async fn holder_at<'e, E>(x: E, org_id: &str, at: &ResourcePath) -> Result<String>
where
    E: sqlx::PgExecutor<'e>,
{
    match at.root() {
        Some((ft_core::path::PERSONAL, slug)) => sqlx::query_scalar(
            "SELECT id FROM principals WHERE slug = $1 AND kind = 'user' AND org_id = $2",
        )
        .bind(slug)
        .bind(org_id)
        .fetch_optional(x)
        .await?
        .with_context(|| format!("no person at u/{slug}")),
        Some((ft_core::path::DIRECTORY, slug)) => {
            sqlx::query_scalar("SELECT id FROM directories WHERE slug = $1 AND org_id = $2")
                .bind(slug)
                .bind(org_id)
                .fetch_optional(x)
                .await?
                .with_context(|| format!("no directory at d/{slug}"))
        }
        _ => bail!("a path starts with u/ or d/"),
    }
}

/// Whose root this is, by the name people read, or `None` for a personal one.
///
/// A project only ever reaches a personal root by its owner taking it back —
/// that is the only route the product offers — so `None` here is the asker's
/// own space, which [`crate::projects::taken`] says as "You".
async fn whose_root<'e, E>(x: E, to: &ResourcePath) -> Result<Option<String>>
where
    E: sqlx::PgExecutor<'e>,
{
    match to.root() {
        Some((ft_core::path::DIRECTORY, slug)) => {
            sqlx::query_scalar::<_, String>("SELECT name FROM directories WHERE slug = $1")
                .bind(slug)
                .fetch_optional(x)
                .await
                .context("looking up where something is going")
        }
        _ => Ok(None),
    }
}

/// What is in the way of removing a directory, in words.
fn what_it_holds(directory: &Directory) -> String {
    let mut parts = Vec::new();
    for (n, one, many) in [
        (directory.workspaces, "workspace", "workspaces"),
        (directory.hosts, "machine", "machines"),
        (directory.agent_accounts, "agent account", "agent accounts"),
        (directory.secrets, "secret", "secrets"),
        (directory.skills, "skill", "skills"),
        (directory.projects, "project", "projects"),
        (directory.environments, "environment", "environments"),
    ] {
        if n > 0 {
            parts.push(format!("{n} {}", if n == 1 { one } else { many }));
        }
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Accounts;
    use crate::db::Db;
    use crate::vault::{crypto::RootKey, Key, Vault};

    /// A database with an organisation, an administrator, and the two rows a
    /// first boot makes.
    ///
    /// The organisation comes back as an [`crate::org::Org`] — the proven
    /// form — because that is what the scoped calls take after M3. It is
    /// resolved from the `installation` row through `Db::org`, which is the
    /// production path, rather than minted from a literal.
    async fn set_up() -> (Db, Access, Accounts, crate::org::Org, UserId) {
        let (db, admin) = Db::open_for_test_owned().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let access = Access::new(db.pool().clone());
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        (db, access, accounts, org, UserId::from_stored(admin))
    }

    /// A vault, for the tests that move something sealed.
    fn vault(db: &Db) -> Vault {
        Vault::new(db.pool().clone(), RootKey::generate())
    }

    async fn person(accounts: &Accounts, org: &crate::org::Org, name: &str) -> UserId {
        accounts
            .create_user(
                org,
                name,
                &format!("{name}@example.test"),
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0
            .id
    }

    /// One principal's row, read outside everything under test.
    async fn link_of(db: &Db, id: &str) -> Option<(String, Option<String>, String)> {
        sqlx::query_as("SELECT kind, user_id, slug FROM principals WHERE id = $1")
            .bind(id)
            .fetch_optional(&db.pool().unguarded())
            .await
            .expect("reading an identity")
    }

    /// **Every path that writes a principal names whose it is.**
    ///
    /// `principals.user_id` is what
    /// `20261215120000_a_principal_is_a_membership.sql` adds, and a path that
    /// left it null would be a person the read move cannot find — invisible
    /// in their own organisation, which is the defect this whole programme is
    /// about not shipping. There is no `NOT NULL` available to catch it,
    /// because a team's is null on purpose, so this is the control instead.
    ///
    /// **Through the components rather than the SQL.** `provision_principal`
    /// taking a [`Whose`] means a path cannot pass the wrong *kind*; what it
    /// cannot stop is a path nobody wired up, which is what this asks.
    #[tokio::test]
    async fn every_path_that_writes_a_principal_names_whose_it_is() {
        let (db, access, accounts, org, admin) = set_up().await;

        // **The first administrator**, written by `create_first_admin` before
        // the listener binds — the one path every installation has walked.
        assert_eq!(
            link_of(&db, admin.as_str()).await,
            Some((
                "user".into(),
                Some(admin.as_str().to_string()),
                "admin".into()
            )),
            "the account a first boot creates has no link to itself"
        );

        // **Somebody added by an administrator**, which is `POST /api/v1/users`.
        let ana = person(&accounts, &org, "ana").await;
        assert_eq!(
            link_of(&db, ana.as_str()).await,
            Some(("user".into(), Some(ana.as_str().to_string()), "ana".into()))
        );

        // **Somebody invited by address**, which is M4's path and the one that
        // creates an account with no membership.
        let invited = accounts
            .create_invited_user(&org, "bo@example.test", "member")
            .await
            .expect("an invited account");
        assert_eq!(
            link_of(&db, &invited.id).await.expect("their identity").1,
            Some(invited.id.clone()),
            "an account created by an invitation has no link to itself"
        );

        // **A team**, which must have none — `kind = 'user' AND user_id IS
        // NULL` is how a departed person is spelled, and a team with a link
        // would make that reading wrong.
        let team = access
            .create_team(&org, "Engineering")
            .await
            .expect("a team");
        assert_eq!(
            link_of(&db, team.id.as_str()).await,
            Some(("team".into(), None, "engineering".into())),
            "a team was given an account"
        );

        // **And a new organisation's first administrator**, which is slice
        // E's path. Unguarded for `create_organization`'s own reason.
        let made = Accounts::new(db.pool().unguarded())
            .create_organization("Second", "sam", "sam@next-door.test")
            .await
            .expect("an organisation next door");
        assert_eq!(
            link_of(&db, made.administrator.id.as_str())
                .await
                .expect("their identity")
                .1,
            Some(made.administrator.id.as_str().to_string()),
            "the first administrator of a new organisation has no link to \
             themselves"
        );
    }

    /// **An account going away leaves the identity, and unlinks it.**
    ///
    /// Two halves, and the first is the one that already had to be true: a
    /// principal outlives its account so the slug is never reissued, which is
    /// what stops an exception written on somebody's resource landing on the
    /// next colleague of the same name.
    ///
    /// The second is what `20261215120000` adds, and it is the referential
    /// action rather than any statement in the crate: `ON DELETE SET NULL`.
    /// It matters beyond tidiness — the backfilled `user_id` equals the id,
    /// so without the action it would outlive the account and still name it,
    /// and the release that rewrites `directory_access`'s person arm to join
    /// `principals` would hand a departed colleague's grants back. Measured
    /// while the migration was written; held here.
    #[tokio::test]
    async fn an_account_going_away_leaves_the_identity_and_unlinks_it() {
        let (db, _access, accounts, org, _admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;

        // The control: she is linked while she is here. Without it the
        // assertion below is about a row that never had a link.
        assert_eq!(
            link_of(&db, ana.as_str()).await.expect("her identity").1,
            Some(ana.as_str().to_string())
        );

        accounts
            .delete_user(&org, &ana)
            .await
            .expect("removing somebody who is in one organisation");

        assert_eq!(
            link_of(&db, ana.as_str()).await,
            Some(("user".into(), None, "ana".into())),
            "removing an account either took the identity with it — freeing \
             `ana` for the next person of that name, with whatever is still \
             filed under it — or left it still naming an account that is gone"
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM users WHERE id = $1")
                .bind(ana.as_str())
                .fetch_one(&db.pool().unguarded())
                .await
                .expect("counting the account"),
            0,
            "the control on the control: the account really is gone, so the \
             null above is the referential action and not a row that is still \
             there"
        );
    }

    /// **An administrator of one organisation cannot take somebody out of
    /// another organisation's team.**
    ///
    /// `remove_member` was `DELETE FROM team_members WHERE team_id = $1 AND
    /// user_id = $2` with no organisation in it, and `team_members` is
    /// `(team_id, user_id)` — no `org_id`, so
    /// `20261206120000_row_level_security.sql` gave it no policy, because that
    /// migration finds its tables by asking the catalogue for that column.
    /// There was nothing under the statement and nothing in it.
    ///
    /// It was reachable: `DELETE /api/v1/teams/{id}/members/{person}` takes
    /// both ids from the path and `org_admin` checks only that the caller
    /// administers *their own* organisation.
    ///
    /// **Both halves are asserted, and the second is what makes the first
    /// mean anything.** A `remove_member` that removed nothing at all would
    /// pass the cross-tenant half on its own.
    #[tokio::test]
    async fn one_organisation_cannot_take_somebody_out_of_anothers_team() {
        let (db, access, accounts, org, _admin) = set_up().await;

        // Here: a team with somebody in it.
        let ana = person(&accounts, &org, "ana").await;
        let ours = access.create_team(&org, "Reviewers").await.expect("a team");
        access
            .add_member(ours.id.as_str(), ana.as_str())
            .await
            .expect("joining it");

        // Next door, through the supported path, with a team and a member of
        // its own.
        let made = Accounts::new(db.pool().unguarded())
            .create_organization("Second", "sam", "sam@next-door.test")
            .await
            .expect("an organisation next door");
        let next_door = crate::org::Org::resolved(made.organization.id.as_str());
        let theirs = access
            .as_org(&next_door)
            .create_team(&next_door, "Reviewers")
            .await
            .expect("a team next door");
        access
            .as_org(&next_door)
            .add_member(theirs.id.as_str(), made.administrator.id.as_str())
            .await
            .expect("their administrator joining it");

        let members = |team: String| {
            let pool = db.pool().unguarded();
            async move {
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM team_members WHERE team_id = $1")
                    .bind(team)
                    .fetch_one(&pool)
                    .await
                    .expect("counting a team")
            }
        };

        // The control: both teams really do have a member, so neither
        // assertion below is about an empty table.
        assert_eq!(members(ours.id.as_str().to_string()).await, 1);
        assert_eq!(members(theirs.id.as_str().to_string()).await, 1);

        // **Acting here, aimed next door.** This is the request the handler
        // makes, with the ids an administrator could put in the path.
        access
            .as_org(&org)
            .remove_member(theirs.id.as_str(), made.administrator.id.as_str())
            .await
            .expect("the statement runs — it is not refused, it matches nothing");
        assert_eq!(
            members(theirs.id.as_str().to_string()).await,
            1,
            "an administrator of one organisation removed somebody from \
             another organisation's team"
        );

        // **And it still does its job here**, which is the half that stops
        // this passing against a statement that removes nobody.
        access
            .as_org(&org)
            .remove_member(ours.id.as_str(), ana.as_str())
            .await
            .expect("removing somebody from a team here");
        assert_eq!(
            members(ours.id.as_str().to_string()).await,
            0,
            "the control: removing somebody from a team in the acting \
             organisation has to still work"
        );
    }

    /// **Nobody reaches anything: an unknown person, and a real person from
    /// the wrong organisation, see nothing through any of the three.**
    ///
    /// `org_of` used to make this true *by construction*. The predicate's
    /// first conjunct was
    /// `{alias}.org_id = (SELECT me.org_id FROM principals me WHERE me.id =
    /// $person)`, and for an id nobody has that subquery is `NULL` —
    /// `org_id = NULL` is never true, so no row matched whatever the four
    /// clauses did. Step 2 replaced it with a bound `${org}`, which cannot be
    /// null.
    ///
    /// **So the property is now a consequence rather than a construction**,
    /// and it holds only while every clause keeps resolving the asker through
    /// `principals` by `(user_id, org_id)`. That is exactly the shape of claim
    /// this programme has found expiring in comments six times — true when
    /// written, unprotected, and silently wrong later. The difference between
    /// this and those is that this is a test.
    ///
    /// Asked of all three entry points, because they are three
    /// implementations of one question and a clause fixed in one is not fixed
    /// in the others.
    ///
    /// **The control is the same fixture answering for somebody real**, so a
    /// predicate that matched nothing at all could not pass this.
    ///
    /// And the *bait* row is the other half of that: one of this
    /// organisation's rows, filed under the stranger's slug and naming their
    /// `extra_perms` key, so an unpinned clause has something to wrongly
    /// match. Without it this test held for any predicate at all — see
    /// `docs/org-scoping.md`, "A negative assertion needs bait", which this
    /// test is the worked example for.
    #[tokio::test]
    async fn an_unknown_person_and_a_stranger_reach_nothing() {
        let (db, _access, accounts, org, _admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let pool = db.pool();

        // Three rows of this organisation's, one per clause that does not need
        // a grant. **Built unguarded**, for the reason the other probe table
        // here is: `firetower_tenant` has USAGE on the schema and not CREATE.
        // Everything read below goes through the ordinary guarded pool.
        sqlx::query(
            "CREATE TABLE probe (id text primary key, org_id text not null,
                                 path ltree not null,
                                 extra_perms jsonb not null default '{}')",
        )
        .execute(&pool.unguarded())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO probe (id, org_id, path, extra_perms) VALUES
               ('hers',  $1, ('u.' || $2)::ltree, '{}'),
               ('named', $1, 'u.admin',           ('{\"u/' || $2 || '\": \"writer\"}')::jsonb)",
        )
        .bind(org.as_str())
        .bind("ana")
        .execute(&pool.unguarded())
        .await
        .unwrap();

        // Somebody real, in a different organisation, with a principal there
        // — and a **row of this organisation's filed under their slug**, so
        // an unpinned clause has something to wrongly match. Without this the
        // stranger assertion would hold for any predicate at all.
        let made = Accounts::new(db.pool().unguarded())
            .create_organization("Second", "sam", "sam@next-door.test")
            .await
            .expect("an organisation next door");
        let stranger = made.administrator.id.as_str().to_string();
        sqlx::query(
            "INSERT INTO probe (id, org_id, path, extra_perms) VALUES
               ('bait', $1, ('u.' || $2)::ltree,
                ('{\"u/' || $2 || '\": \"writer\"}')::jsonb)",
        )
        .bind(org.as_str())
        .bind(&made.administrator.username)
        .execute(&pool.unguarded())
        .await
        .unwrap();

        let seen = |who: String, fast: bool| {
            let pool = pool.clone();
            let org = org.clone();
            async move {
                let sql = if fast {
                    format!(
                        "WITH {cte} SELECT p.id FROM probe p WHERE {pred} ORDER BY 1",
                        cte = reachable(1, 2, Level::Viewer),
                        pred = filed_within("p", 1, 2, Level::Viewer),
                    )
                } else {
                    format!(
                        "SELECT p.id FROM probe p WHERE {pred} ORDER BY 1",
                        pred = filed_where("p", 1, 2, Level::Viewer),
                    )
                };
                // **Read unguarded, and that is the whole design of this
                // test.** Measured on 17.11: with `me.org_id = $org` removed
                // from clause 1, a guarded read still answers *nothing*,
                // because the `org_isolation` policy on `principals` hides
                // the other organisation's row before the clause can match
                // it. The same read unguarded answers the leaking row. So a
                // guarded assertion here is a check that cannot fail — it
                // would pin the policy, which is already pinned in
                // `isolation::rls`, and not the predicate.
                //
                // This is `isolation::surfaces`'s rationale in one test: with
                // the policies off, the clauses are the only guard there is,
                // which is the layer this release changes.
                sqlx::query_scalar::<_, String>(&sql)
                    .bind(who)
                    .bind(org.as_str())
                    .fetch_all(&pool.unguarded())
                    .await
                    .unwrap()
            }
        };

        for fast in [false, true] {
            let how = if fast {
                "reachable + filed_within"
            } else {
                "filed_where"
            };

            // **The control.** Ana reaches her own rows, so the predicate is
            // live and the two negatives below are not a predicate that
            // matches nothing.
            let hers = seen(ana.as_str().to_string(), fast).await;
            assert!(
                hers.contains(&"hers".to_string()) && hers.contains(&"named".to_string()),
                "{how}: the control failed — somebody real reaches none of their \
                 own rows, so this test cannot see a fail-open: {hers:?}"
            );

            // An id nobody has.
            assert!(
                seen("u_01nobodyhasthisidatall000000".into(), fast)
                    .await
                    .is_empty(),
                "{how}: an unknown person id reached a row. `org_of` made this \
                 impossible by answering NULL; it is now a consequence of every \
                 clause resolving the asker by (user_id, org_id), and one of \
                 them has stopped"
            );

            // A real person — with a real principal — in another organisation.
            assert!(
                seen(stranger.clone(), fast).await.is_empty(),
                "{how}: somebody from another organisation reached a row here. \
                 They have a principal, so this is not the unknown-id case: a \
                 clause is resolving them without pinning the organisation"
            );
        }
    }

    /// The fast predicate and the per-row one answer the same question.
    ///
    /// This is the test that lets `reachable`/`filed_within` exist at all. Two
    /// ways of asking "may they see this" is one way for them to disagree, and
    /// the way they would disagree is by showing somebody a row that is not
    /// theirs. So the pair is checked against the original over every shape
    /// that matters: a personal root, a granted directory, a directory nobody
    /// granted, a sub-path, and both kinds of `extra_perms` exception.
    #[tokio::test]
    async fn reach_resolved_once_sees_exactly_what_filed_where_sees() {
        let (db, _access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let bo = person(&accounts, &org, "bo").await;
        let pool = db.pool();

        // A directory ana may read and bo may not.
        sqlx::query(
            "INSERT INTO directories (id, org_id, name, slug)
             VALUES ('d_t', $1, 'Backend', 'backend'), ('d_x', $1, 'Locked', 'locked')",
        )
        .bind(org.as_str())
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO grants (directory_id, subject_kind, subject_id, level)
             VALUES ('d_t', 'person', $1, 'viewer')",
        )
        .bind(ana.as_str())
        .execute(pool)
        .await
        .unwrap();

        // Something filed in every shape a path can take, plus the two
        // exceptions that bypass paths entirely.
        // `org_id`, because both predicates now lead with it — see
        // `access::org_of`. A probe table without one would be testing a shape
        // no table `filed_where` reaches actually has.
        // The DDL goes through an unguarded handle because slice D's tenant
        // role has USAGE on the schema and not CREATE — it runs queries, it
        // does not build schemas. Everything below still reads `probe`
        // through the ordinary guarded pool: the migration's
        // `alter default privileges` is what grants the new table to that
        // role, so this is also where that grant is exercised.
        sqlx::query(
            "CREATE TABLE probe (id text primary key, org_id text not null,
                                 path ltree not null,
                                 extra_perms jsonb not null default '{}')",
        )
        .execute(&pool.unguarded())
        .await
        .unwrap();
        sqlx::query(
            r#"INSERT INTO probe (id, org_id, path, extra_perms) VALUES
               ('admin-root',  $1, 'u.admin',          '{}'),
               ('ana-root',    $1, 'u.ana',            '{}'),
               ('ana-deep',    $1, 'u.ana.nested.one', '{}'),
               ('granted',     $1, 'd.backend',        '{}'),
               ('granted-deep',$1, 'd.backend.api',    '{}'),
               ('everyones',   $1, 'd.shared',         '{}'),
               ('ungranted',   $1, 'd.locked',         '{}'),
               ('named-ana',   $1, 'u.admin',          '{"u/ana": "writer"}'),
               ('named-team',  $1, 'u.admin',          '{"t/everyone": "viewer"}'),
               ('named-weak',  $1, 'u.admin',          '{"u/ana": "viewer"}')"#,
        )
        .bind(org.as_str())
        .execute(pool)
        .await
        .unwrap();

        let seen = |who: String, level: Level, fast: bool| {
            let pool = pool.clone();
            let org = org.clone();
            async move {
                let sql = if fast {
                    format!(
                        "WITH {cte} SELECT p.id FROM probe p WHERE {pred} ORDER BY 1",
                        cte = reachable(1, 2, level),
                        pred = filed_within("p", 1, 2, level),
                    )
                } else {
                    format!(
                        "SELECT p.id FROM probe p WHERE {pred} ORDER BY 1",
                        pred = filed_where("p", 1, 2, level),
                    )
                };
                sqlx::query_scalar::<_, String>(&sql)
                    .bind(who)
                    .bind(org.as_str())
                    .fetch_all(&pool)
                    .await
                    .unwrap()
            }
        };

        for who in [admin.as_str(), ana.as_str(), bo.as_str()] {
            for level in [Level::Viewer, Level::Writer, Level::Admin] {
                let slow = seen(who.to_string(), level, false).await;
                let fast = seen(who.to_string(), level, true).await;
                assert_eq!(
                    slow, fast,
                    "{who} at {level:?} sees different rows depending on which \
                     predicate asked"
                );
            }
        }

        // And the answers are not trivially empty or trivially everything,
        // which an equal-but-broken pair would also satisfy.
        let ana_sees = seen(ana.to_string(), Level::Viewer, true).await;
        assert!(
            ana_sees.contains(&"granted-deep".to_string()),
            "{ana_sees:?}"
        );
        // `d.shared` is granted to the team that is everybody on first boot, so
        // seeing it is right. `d.locked` is granted to nobody.
        assert!(ana_sees.contains(&"everyones".to_string()), "{ana_sees:?}");
        assert!(!ana_sees.contains(&"ungranted".to_string()), "{ana_sees:?}");
        let bo_sees = seen(bo.to_string(), Level::Viewer, true).await;
        assert!(!bo_sees.contains(&"granted".to_string()), "{bo_sees:?}");
        assert!(!bo_sees.contains(&"ungranted".to_string()), "{bo_sees:?}");
    }

    /// The state a first boot leaves: everybody with a root of their own that
    /// has no row, and one directory everybody works in.
    #[tokio::test]
    async fn everybody_has_a_root_of_their_own_and_one_they_share() {
        let (db, access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;

        assert_eq!(access.personal_root(admin.as_str()).await.unwrap(), "admin");
        assert_eq!(access.personal_root(ana.as_str()).await.unwrap(), "ana");

        // There is no row to find, and that is the simplification paths bought:
        // nothing to create on the way in, nothing to clean up on the way out,
        // and no directory anybody can accidentally delete.
        let all = access.directories_in(&org, admin.as_str()).await.unwrap();
        assert_eq!(all.len(), 1, "one directory exists: the shared one");
        assert_eq!(all[0].slug, "shared");

        // Reached through the team that is everybody — and `ana` was created
        // after both, with no membership row written for her.
        let shared = access.shared(&org).await.unwrap();
        assert_eq!(
            access
                .level_on(ana.as_str(), shared.as_str())
                .await
                .unwrap(),
            Some(Level::Writer),
            "everybody works in the shared directory, including whoever joins later"
        );
        drop(db);
    }

    /// The whole of what a path is for: where a thing is decides who sees it.
    #[tokio::test]
    async fn where_it_is_filed_is_who_can_reach_it() {
        let (db, access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let vault = vault(&db);

        let host = db
            .ensure_test_host("fire-01", admin.as_str())
            .await
            .unwrap();
        assert_eq!(
            host.path.as_str(),
            "u/admin/fire_01",
            "a machine is personal until somebody shares it"
        );

        let seen = |who: &UserId| {
            let db = db.clone();
            let who = who.clone();
            async move { db.hosts_for(who.as_str(), Level::Viewer).await.unwrap() }
        };
        assert_eq!(seen(&admin).await.len(), 1, "his own");
        assert!(seen(&ana).await.is_empty(), "and nobody else's");

        // Filed into the directory everybody works in, and now she has it.
        let shared = access.shared(&org).await.unwrap();
        let to = host.path.moved_to(ft_core::path::DIRECTORY, "shared");
        access
            .transfer(&vault, FiledKind::Machine, host.id.as_str(), &to, "admin")
            .await
            .unwrap();
        assert_eq!(seen(&ana).await.len(), 1, "shared is everybody's");

        // And the directory says so, without a join: the counts are `<@`
        // against the path index.
        let held = access.directory(shared.as_str()).await.unwrap().unwrap();
        assert_eq!(held.hosts, 1);
        let inside = access.filed_in("shared").await.unwrap();
        assert_eq!(inside.len(), 1);
        assert_eq!(inside[0].name, "fire-01");
        assert_eq!(inside[0].path.as_str(), "d/shared/fire_01");
    }

    /// Filing something hands it over. The person who did it keeps whatever the
    /// directory grants them, and nothing else — which is the Windmill rule and
    /// the reason there is only ever one source of authority over a thing.
    #[tokio::test]
    async fn filing_something_hands_it_over() {
        let (db, access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let vault = vault(&db);

        // Hers, in her own space, and his to administer only because he
        // administers the organisation.
        let backend = access
            .create_directory(&org, "Backend", &ana, &[])
            .await
            .unwrap();
        assert_eq!(backend.slug, "backend");

        let host = db
            .ensure_test_host("fire-01", admin.as_str())
            .await
            .unwrap();
        let to = host.path.moved_to(ft_core::path::DIRECTORY, &backend.slug);
        access
            .transfer(&vault, FiledKind::Machine, host.id.as_str(), &to, "admin")
            .await
            .unwrap();

        assert_eq!(
            db.hosts_for(ana.as_str(), Level::Writer)
                .await
                .unwrap()
                .len(),
            1,
            "she administers Backend, so it is hers now"
        );
        assert!(
            db.hosts_for(admin.as_str(), Level::Viewer)
                .await
                .unwrap()
                .is_empty(),
            "and he gave it away — he holds no grant on Backend"
        );

        // What survives the change of hands is who made it.
        let made_by: Option<String> =
            sqlx::query_scalar("SELECT created_by FROM hosts WHERE id = $1")
                .bind(host.id.as_str())
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(made_by.as_deref(), Some(admin.as_str()));
    }

    /// **Sharing a keyed profile into a directory that already holds that key
    /// is refused in a sentence**, not by a constraint.
    ///
    /// `roles_author_key` is unique within the parent path, and the migration
    /// that added it said this would bite as soon as something wrote a key —
    /// which the import does. Before this, the move came back as "there is
    /// already something filed at d/platform", which is about the path and is
    /// not what happened.
    #[tokio::test]
    async fn a_profile_cannot_be_filed_where_its_key_already_is() {
        let (db, access, _accounts, org, admin) = set_up().await;
        let vault = vault(&db);
        let shelf = access
            .create_directory(&org, "Platform", &admin, &[])
            .await
            .unwrap();

        let asked = |name: &str| crate::roles::NewRole {
            name: name.into(),
            does: "designs".into(),
            placement: "lead".into(),
            agent: None,
            machine: None,
            account: None,
            settings: Default::default(),
            instructions: String::new(),
            can_delegate: false,
            delegate_scope: vec![],
            include_always_on: None,
            include_repo_defaults: None,
            skill_scope: vec![],
            directory: None,
        };
        // One `designer` already on the shelf, and one of their own.
        crate::roles::create_in(
            db.pool(),
            org.as_str(),
            admin.as_str(),
            "admin",
            crate::roles::Filing {
                directory: Some(&shelf.slug),
                key: Some("designer"),
            },
            &asked("Design System"),
        )
        .await
        .unwrap();
        let mine = crate::roles::create_in(
            db.pool(),
            org.as_str(),
            admin.as_str(),
            "admin",
            crate::roles::Filing {
                directory: None,
                key: Some("designer"),
            },
            &asked("Designer"),
        )
        .await
        .unwrap();

        let from = access
            .path_of(FiledKind::Role, mine.as_str())
            .await
            .unwrap()
            .unwrap();
        let no = access
            .transfer(
                &vault,
                FiledKind::Role,
                mine.as_str(),
                &from.moved_to(ft_core::path::DIRECTORY, &shelf.slug),
                "admin",
            )
            .await
            .expect_err("two profiles filed together cannot share a key");
        let says = format!("{no:#}");
        assert!(
            says.contains("Design System"),
            "it names the profile: {says}"
        );
        assert!(says.contains("designer"), "and the key: {says}");
        assert!(
            says.contains("File one of the two somewhere else"),
            "and what to do: {says}"
        );
        assert!(
            !says.contains("roles_author_key"),
            "not a constraint: {says}"
        );

        // And it is still where it was.
        assert_eq!(
            access
                .path_of(FiledKind::Role, mine.as_str())
                .await
                .unwrap()
                .unwrap(),
            from
        );
    }

    /// A subscription's credential is *attached*: it has no path, and moving
    /// the account is the only thing that ever moves it.
    ///
    /// The failure this prevents is a subscription filed in one directory whose
    /// token still opens under the person who connected it — a borrowed account
    /// that reports itself as needing to be set up.
    #[tokio::test]
    async fn a_subscription_takes_its_credential_with_it() {
        let (db, access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let vault = vault(&db);

        let backend = access
            .create_directory(&org, "Backend", &ana, &[])
            .await
            .unwrap();

        let id = ulid::Ulid::new().to_string();
        let key = format!("account:{id}");
        sqlx::query(
            "INSERT INTO agent_accounts (id, user_id, org_id, kind, name, mode, credential_key,
                                         state, path)
             SELECT $1, u.id, m.org_id, 'ClaudeCode', 'Work', 'Subscription', $3, 'connected',
                    ('u.admin.work_' || substr($1, 1, 8))::ltree
               FROM users u JOIN memberships m ON m.user_id = u.id WHERE u.id = $2",
        )
        .bind(&id)
        .bind(admin.as_str())
        .bind(&key)
        .execute(db.pool())
        .await
        .unwrap();
        vault
            .put(
                crate::vault::Key::of(&org, crate::vault::AGENT, &key, admin.as_str()),
                "a-token",
                "connecting",
            )
            .await
            .unwrap();

        let at = access
            .path_of(FiledKind::AgentAccount, &id)
            .await
            .unwrap()
            .unwrap();
        access
            .transfer(
                &vault,
                FiledKind::AgentAccount,
                &id,
                &at.moved_to(ft_core::path::DIRECTORY, &backend.slug),
                "admin",
            )
            .await
            .unwrap();

        // Sealed under the directory now, and it still opens — a transfer is
        // open-then-seal, not an `UPDATE`, because the owner is in the
        // associated data of both crypto layers.
        let in_org = &org;
        let held = crate::vault::Key::of(in_org, crate::vault::AGENT, &key, backend.id.as_str());
        assert_eq!(
            vault
                .get(held, "checking it followed")
                .await
                .unwrap()
                .as_deref()
                .map(|s| s.to_string()),
            Some("a-token".to_string())
        );
        assert!(
            !vault
                .holds(crate::vault::Key::of(
                    &org,
                    crate::vault::AGENT,
                    &key,
                    admin.as_str()
                ))
                .await
                .unwrap(),
            "and it is not left behind in his name"
        );

        // It is attached, so it is not something the directory lists: the
        // subscription is.
        let inside = access.filed_in(&backend.slug).await.unwrap();
        assert_eq!(inside.len(), 1);
        assert_eq!(inside[0].kind, FiledKind::AgentAccount);
    }

    /// Looking a directory up by the slug in a path must not need a person.
    ///
    /// The regression: `directory_by_slug` did not select `level` — what *this
    /// person* may do here, which this read has no person to answer for — and
    /// the row reader took it with `get`, which panics. Every request that
    /// reached it died with an empty reply, and the one that reaches it is a
    /// member asking to move something. An administrator never got there:
    /// `may_share` answers for them a line earlier.
    #[tokio::test]
    async fn a_directory_can_be_found_by_its_slug_without_anybody_asking() {
        let (_db, access, _accounts, org, admin) = set_up().await;
        access
            .create_directory(&org, "Ledger work", &admin, &[])
            .await
            .unwrap();

        let found = access
            .directory_by_slug(&org, "ledger_work")
            .await
            .expect("looking one up is not an error")
            .expect("it is there");

        assert_eq!(found.name, "Ledger work");
        assert_eq!(
            found.level, None,
            "nobody was named, so there is nothing to say about what they may do"
        );
        assert!(access
            .directory_by_slug(&org, "nosuch")
            .await
            .unwrap()
            .is_none());
    }

    /// A path five labels deep grants nothing extra, and that is the whole
    /// reason the access check is one indexed predicate.
    #[tokio::test]
    async fn only_the_first_two_labels_decide_anything() {
        let (db, access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let vault = vault(&db);

        let backend = access
            .create_directory(&org, "Backend", &admin, &[])
            .await
            .unwrap();
        access
            .set_grant(
                backend.id.as_str(),
                SubjectKind::Person,
                ana.as_str(),
                Level::Viewer,
                &admin,
            )
            .await
            .unwrap();

        let host = db
            .ensure_test_host("fire-01", admin.as_str())
            .await
            .unwrap();
        // Deliberately nested: extra labels are a name with separators in it.
        let deep = ResourcePath::from_stored("d.backend.eu.west.fire_01");
        access
            .transfer(&vault, FiledKind::Machine, host.id.as_str(), &deep, "admin")
            .await
            .unwrap();

        assert_eq!(
            db.hosts_for(ana.as_str(), Level::Viewer)
                .await
                .unwrap()
                .len(),
            1,
            "her grant on `backend` reaches every depth under it"
        );
        assert!(
            db.hosts_for(ana.as_str(), Level::Writer)
                .await
                .unwrap()
                .is_empty(),
            "and depth never adds to what the grant said"
        );
        assert_eq!(
            access
                .directory(backend.id.as_str())
                .await
                .unwrap()
                .unwrap()
                .hosts,
            1,
            "a directory counts what is under it, however deep"
        );
    }

    /// The case the whole feature was added for.
    ///
    /// Bob makes a workspace and wants Lisa to see it. Before exceptions the
    /// only route was: create a directory holding them both, and hand the
    /// workspace to it — a lot of machinery for "let Lisa in", and it transfers
    /// ownership as a side effect. Now it is one entry, Bob keeps his workspace,
    /// and nothing moves.
    #[tokio::test]
    async fn one_person_can_be_let_into_one_thing() {
        let (db, access, accounts, org, _admin) = set_up().await;
        let bob = person(&accounts, &org, "bob").await;
        let lisa = person(&accounts, &org, "lisa").await;

        let host = db.ensure_test_host("fire-01", bob.as_str()).await.unwrap();
        assert!(
            db.hosts_for(lisa.as_str(), Level::Viewer)
                .await
                .unwrap()
                .is_empty(),
            "it is his"
        );

        access
            .set_exception(
                FiledKind::Machine,
                host.id.as_str(),
                lisa.as_str(),
                Level::Writer,
            )
            .await
            .unwrap();

        assert_eq!(
            db.hosts_for(lisa.as_str(), Level::Writer)
                .await
                .unwrap()
                .len(),
            1,
            "she is named on it"
        );
        // And it is still his. An exception is access, never ownership.
        let after = db.host_by_name("fire-01").await.unwrap().unwrap();
        assert_eq!(after.path.as_str(), "u/bob/fire_01");

        let named = access
            .exceptions_on(FiledKind::Machine, host.id.as_str())
            .await
            .unwrap();
        assert_eq!(named.len(), 1);
        assert_eq!(named[0].subject_id, lisa.as_str());
        assert_eq!(named[0].level, Level::Writer);

        access
            .remove_exception(FiledKind::Machine, host.id.as_str(), lisa.as_str())
            .await
            .unwrap();
        assert!(db
            .hosts_for(lisa.as_str(), Level::Viewer)
            .await
            .unwrap()
            .is_empty());
    }

    /// A team can be named too, and it reaches everybody in it.
    #[tokio::test]
    async fn a_team_can_be_let_into_one_thing() {
        let (db, access, accounts, org, _admin) = set_up().await;
        let bob = person(&accounts, &org, "bob").await;
        let lisa = person(&accounts, &org, "lisa").await;
        let backend = access.create_team(&org, "Backend").await.unwrap();
        access
            .add_member(backend.id.as_str(), lisa.as_str())
            .await
            .unwrap();

        let host = db.ensure_test_host("fire-01", bob.as_str()).await.unwrap();
        access
            .set_exception(
                FiledKind::Machine,
                host.id.as_str(),
                backend.id.as_str(),
                Level::Viewer,
            )
            .await
            .unwrap();

        assert_eq!(
            db.hosts_for(lisa.as_str(), Level::Viewer)
                .await
                .unwrap()
                .len(),
            1,
            "through the team she is in"
        );
        assert!(
            db.hosts_for(lisa.as_str(), Level::Writer)
                .await
                .unwrap()
                .is_empty(),
            "and only as far as the exception said"
        );
    }

    /// The fourth route reaches a secret, not only a machine.
    ///
    /// Every kind reads through [`filed_where`], so this cannot be true of one
    /// and false of another — but a secret is the one where being wrong is
    /// expensive, and until this the exception route was only ever exercised on
    /// a host. It is also the one kind addressed by something other than an id,
    /// which is its own way to be wrong.
    #[tokio::test]
    async fn one_person_can_be_let_into_one_secret() {
        let (db, access, accounts, org, _admin) = set_up().await;
        let bob = person(&accounts, &org, "bob").await;
        let lisa = person(&accounts, &org, "lisa").await;
        let vault = vault(&db);

        vault
            .put(
                Key::of(&org, "global", "STRIPE_KEY", bob.as_str()),
                "sk_live_not_a_real_one",
                "a test",
            )
            .await
            .unwrap();

        assert!(
            vault
                .names_for(&org, lisa.as_str(), Level::Viewer)
                .await
                .unwrap()
                .is_empty(),
            "bob's own space is nobody else's"
        );

        access
            .set_exception(
                FiledKind::Secret,
                &format!("global/STRIPE_KEY/{bob}"),
                lisa.as_str(),
                Level::Viewer,
            )
            .await
            .unwrap();

        assert_eq!(
            vault
                .names_for(&org, lisa.as_str(), Level::Viewer)
                .await
                .unwrap()
                .len(),
            1,
            "named on the one secret, and reaching it"
        );
        assert!(
            vault
                .names_for(&org, lisa.as_str(), Level::Writer)
                .await
                .unwrap()
                .is_empty(),
            "and only as far as the exception said"
        );

        access
            .remove_exception(
                FiledKind::Secret,
                &format!("global/STRIPE_KEY/{bob}"),
                lisa.as_str(),
            )
            .await
            .unwrap();
        assert!(vault
            .names_for(&org, lisa.as_str(), Level::Viewer)
            .await
            .unwrap()
            .is_empty());
    }

    /// Two people each authorizing GitHub as themselves is the point of the
    /// owner being half the key — so naming somebody on one must not name them
    /// on the other.
    ///
    /// It did. `scope/name` matched both rows, the `UPDATE` wrote to both, and
    /// the "exactly one row" check fired afterwards with nothing to roll it
    /// back: the caller was told "no secret here" while the person they named
    /// quietly gained everybody's.
    #[tokio::test]
    async fn naming_somebody_on_one_secret_does_not_name_them_on_a_namesake() {
        let (db, access, accounts, org, _admin) = set_up().await;
        let bob = person(&accounts, &org, "bob").await;
        let ana = person(&accounts, &org, "ana").await;
        let lisa = person(&accounts, &org, "lisa").await;
        let vault = vault(&db);

        for who in [&bob, &ana] {
            vault
                .put(
                    Key::of(&org, "global", "GITHUB_TOKEN", who.as_str()),
                    "t",
                    "a test",
                )
                .await
                .unwrap();
        }

        access
            .set_exception(
                FiledKind::Secret,
                &format!("global/GITHUB_TOKEN/{bob}"),
                lisa.as_str(),
                Level::Viewer,
            )
            .await
            .unwrap();

        let seen = vault
            .names_for(&org, lisa.as_str(), Level::Viewer)
            .await
            .unwrap();
        assert_eq!(seen.len(), 1, "bob's, and not ana's");
        assert_eq!(seen[0].owner, bob.as_str());

        assert_eq!(
            access
                .exceptions_on(FiledKind::Secret, &format!("global/GITHUB_TOKEN/{ana}"))
                .await
                .unwrap()
                .len(),
            0,
            "ana's namesake is untouched"
        );
    }

    /// An *attached* thing has no path, and asking where it is filed is a fair
    /// question with a plain answer.
    ///
    /// It used to be a decoding error: `path` is nullable on every kind, and a
    /// null was read as a broken column rather than as "nowhere". The install's
    /// own SSH identity — the one that opens every machine in the fleet — was
    /// the row that produced it.
    #[tokio::test]
    async fn something_filed_nowhere_says_so_rather_than_failing() {
        let (db, access, _accounts, org, _admin) = set_up().await;
        let vault = vault(&db);
        vault
            .put(
                Key::shared(&org, "firetower", "ssh-identity"),
                "k",
                "a test",
            )
            .await
            .unwrap();

        assert!(access
            .path_of(FiledKind::Secret, "firetower/ssh-identity/")
            .await
            .unwrap()
            .is_none());
        assert!(access
            .path_of(FiledKind::Secret, "firetower/nothing-here/")
            .await
            .unwrap()
            .is_none());
    }

    /// Filing one person's token does not file everybody's.
    ///
    /// The move wrote `path` by scope and name, so two people who had each
    /// authorized GitHub as themselves were one `UPDATE` — one of them filed
    /// something and handed over the other's with it.
    #[tokio::test]
    async fn filing_one_secret_leaves_a_namesake_where_it_was() {
        let (db, access, accounts, org, admin) = set_up().await;
        let bob = person(&accounts, &org, "bob").await;
        let ana = person(&accounts, &org, "ana").await;
        let vault = vault(&db);

        for who in [&bob, &ana] {
            vault
                .put(Key::of(&org, "git", "github", who.as_str()), "t", "a test")
                .await
                .unwrap();
        }

        let shelf = access
            .create_directory(&org, "Shelf", &admin, &[])
            .await
            .unwrap();
        let there = ft_core::path::ResourcePath::from_stored(format!("d.{}.github", shelf.slug));
        access
            .transfer(
                &vault,
                FiledKind::Secret,
                &format!("git/github/{bob}"),
                &there,
                "admin",
            )
            .await
            .unwrap();

        let moved = access
            .path_of(FiledKind::Secret, &format!("git/github/{}", shelf.id))
            .await
            .unwrap()
            .expect("bob's, under the directory that now owns it");
        assert!(
            moved.as_str().starts_with(&format!("d/{}", shelf.slug)),
            "filed where it was sent: {}",
            moved.as_str()
        );

        let untouched = access
            .path_of(FiledKind::Secret, &format!("git/github/{ana}"))
            .await
            .unwrap()
            .expect("ana's is still ana's");
        assert!(
            untouched.as_str().starts_with("u/"),
            "and still in her own space, not dragged along: {}",
            untouched.as_str()
        );
    }

    /// A subscription taken back brings its credential home.
    ///
    /// It did not: the move compared `agent_accounts.user_id` with where the
    /// account was going, and on the way back those are the same person — so it
    /// moved nothing, and the key stayed sealed to the directory while the
    /// account sat in its owner's space. They could no longer see it, and the
    /// next move could not find it either.
    #[tokio::test]
    async fn taking_a_subscription_back_brings_its_credential_with_it() {
        let (db, access, _accounts, org, admin) = set_up().await;
        let vault = vault(&db);
        let shelf = access
            .create_directory(&org, "Shelf", &admin, &[])
            .await
            .unwrap();

        let id = "acct_for_the_take_back";
        sqlx::query(
            "INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,path) \
             SELECT $1,u.id,m.org_id,'ClaudeCode','Mine','Subscription',$1,'pending', \
                    ('u.' || p.slug || '.mine')::ltree \
               FROM users u JOIN principals p ON p.id = u.id \
               JOIN memberships m ON m.user_id = u.id WHERE u.id=$2",
        )
        .bind(id)
        .bind(admin.as_str())
        .execute(db.pool())
        .await
        .unwrap();
        let key = id.to_string();
        vault
            .put(
                Key::of(&org, crate::vault::AGENT, &key, admin.as_str()),
                "t",
                "a test",
            )
            .await
            .unwrap();

        let owner_now = || async {
            sqlx::query_scalar::<_, String>(
                "SELECT owner FROM secrets WHERE org_id = $1 AND scope = $2 AND name = $3",
            )
            .bind(org.as_str())
            .bind(crate::vault::AGENT)
            .bind(&key)
            .fetch_one(db.pool())
            .await
            .unwrap()
        };

        let there = ft_core::path::ResourcePath::from_stored(format!("d.{}.mine", shelf.slug));
        access
            .transfer(&vault, FiledKind::AgentAccount, id, &there, "admin")
            .await
            .unwrap();
        assert_eq!(
            owner_now().await,
            shelf.id.as_str(),
            "filed: the directory holds it"
        );

        let home = ft_core::path::ResourcePath::from_stored("u.admin.mine");
        access
            .transfer(&vault, FiledKind::AgentAccount, id, &home, "admin")
            .await
            .unwrap();
        assert_eq!(
            owner_now().await,
            admin.as_str(),
            "taken back: so is the key"
        );
    }

    /// One API key a team shares: filed into a directory, it answers for
    /// everybody the directory lets in, and for nobody else.
    ///
    /// This is what `Vault::owner_for` is for, and what the tracker reads now
    /// ask instead of assuming the key is the asker's. A Linear workspace key
    /// belongs to the workspace; five people pasting the same string is not an
    /// arrangement a product should require.
    #[tokio::test]
    async fn a_filed_api_key_answers_for_the_directory() {
        let (db, access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let bob = person(&accounts, &org, "bob").await;
        let vault = vault(&db);

        vault
            .put(
                Key::of(&org, crate::vault::TRACKER, "linear", ana.as_str()),
                "lin_key",
                "a test",
            )
            .await
            .unwrap();

        let in_org = &org;
        let resolve = |who: String| {
            let vault = &vault;
            let in_org = &in_org;
            async move {
                vault
                    .owner_for(in_org, crate::vault::TRACKER, "linear", &who, Level::Viewer)
                    .await
                    .unwrap()
            }
        };

        assert_eq!(
            resolve(ana.to_string()).await.as_deref(),
            Some(ana.as_str())
        );
        assert!(
            resolve(bob.to_string()).await.is_none(),
            "not while it is ana's alone"
        );

        let team = access
            .create_directory(&org, "Team", &admin, &[])
            .await
            .unwrap();
        access
            .set_grant(
                team.id.as_str(),
                SubjectKind::Person,
                bob.as_str(),
                Level::Viewer,
                &admin,
            )
            .await
            .unwrap();
        let there =
            ft_core::path::ResourcePath::from_stored(format!("d.{}.tracker.linear", team.slug));
        access
            .transfer(
                &vault,
                FiledKind::Secret,
                &format!("tracker/linear/{ana}"),
                &there,
                "ana",
            )
            .await
            .unwrap();

        assert_eq!(
            resolve(bob.to_string()).await.as_deref(),
            Some(team.id.as_str()),
            "filed where he works, so it answers for him"
        );

        let cleo = person(&accounts, &org, "cleo").await;
        assert!(
            resolve(cleo.to_string()).await.is_none(),
            "and for nobody the directory does not let in"
        );
    }

    /// What one person reaches, and *how* — which is the only part that helps
    /// when the question is how to take it away.
    ///
    /// `directory_access` takes the most generous route and throws the rest
    /// away. That is right for enforcement and useless for offboarding:
    /// revoking a grant somebody never held changes nothing, and a screen that
    /// cannot say "through Backend" sends an administrator to undo the wrong
    /// thing.
    #[tokio::test]
    async fn what_somebody_reaches_says_how_they_reach_it() {
        let (db, access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let vault = vault(&db);

        let backend = access.create_team(&org, "Backend").await.unwrap();
        access
            .add_member(backend.id.as_str(), ana.as_str())
            .await
            .unwrap();

        let prod = access
            .create_directory(&org, "Production", &admin, &[])
            .await
            .unwrap();
        access
            .set_grant(
                prod.id.as_str(),
                SubjectKind::Team,
                backend.id.as_str(),
                Level::Writer,
                &admin,
            )
            .await
            .unwrap();

        let shelf = access
            .create_directory(&org, "Shelf", &admin, &[])
            .await
            .unwrap();
        access
            .set_grant(
                shelf.id.as_str(),
                SubjectKind::Person,
                ana.as_str(),
                Level::Viewer,
                &admin,
            )
            .await
            .unwrap();

        // Hers, so it is what a deletion would take.
        vault
            .put(Key::of(&org, "git", "github", ana.as_str()), "t", "a test")
            .await
            .unwrap();

        let reach = access.reach(ana.as_str()).await.unwrap();

        assert_eq!(reach.teams.len(), 1, "Backend");
        let prod_row = reach
            .directories
            .iter()
            .find(|d| d.slug == prod.slug)
            .expect("Production");
        assert!(
            matches!(prod_row.through.as_slice(), [HowReached::Team { name }] if name == "Backend"),
            "through the team and not directly: {:?}",
            prod_row.through
        );
        let shelf_row = reach
            .directories
            .iter()
            .find(|d| d.slug == shelf.slug)
            .expect("Shelf");
        assert!(matches!(shelf_row.through.as_slice(), [HowReached::Direct]));

        assert_eq!(reach.owns.len(), 1, "her own token goes with her");
        assert_eq!(reach.owns[0].kind, FiledKind::Secret);

        // Shelf is hers to administer and nobody else's — `admin` holds the
        // grant that created it, so she is not alone there.
        access
            .set_grant(
                shelf.id.as_str(),
                SubjectKind::Person,
                ana.as_str(),
                Level::Admin,
                &admin,
            )
            .await
            .unwrap();
        let reach = access.reach(ana.as_str()).await.unwrap();
        let shelf_admin = reach
            .administers
            .iter()
            .find(|a| a.slug == shelf.slug)
            .expect("she administers Shelf");
        assert!(
            !shelf_admin.alone,
            "whoever made it administers it too, so she is not the only one"
        );

        // A machine she added and then filed into a directory. It belongs to
        // the directory now, so it is not hers and does not go with her.
        let host = db.ensure_test_host("fire-02", ana.as_str()).await.unwrap();
        let there = ft_core::path::ResourcePath::from_stored(format!("d.{}.fire_02", shelf.slug));
        access
            .transfer(&vault, FiledKind::Machine, host.id.as_str(), &there, "ana")
            .await
            .unwrap();

        let reach = access.reach(ana.as_str()).await.unwrap();
        assert!(
            reach.owns.iter().all(|o| o.kind != FiledKind::Machine),
            "filed away, so not hers to decide about"
        );
        assert_eq!(reach.created.len(), 1, "but still shown: she made it");
        assert_eq!(reach.created[0].kind, FiledKind::Machine);
    }

    /// `admin` is not spellable as an exception: administration belongs to the
    /// path, so one place answers "who may change permissions".
    #[tokio::test]
    async fn an_exception_cannot_make_somebody_an_administrator() {
        let (db, access, accounts, org, _admin) = set_up().await;
        let bob = person(&accounts, &org, "bob").await;
        let lisa = person(&accounts, &org, "lisa").await;
        let host = db.ensure_test_host("fire-01", bob.as_str()).await.unwrap();

        let refused = access
            .set_exception(
                FiledKind::Machine,
                host.id.as_str(),
                lisa.as_str(),
                Level::Admin,
            )
            .await
            .expect_err("capped at writer");
        assert!(refused.to_string().contains("administer"), "{refused}");
    }

    /// The most generous route wins, and an exception is just a fourth route —
    /// so it can raise what a directory gave, and never lower it.
    #[tokio::test]
    async fn an_exception_adds_to_what_a_directory_already_gave() {
        let (db, access, accounts, org, admin) = set_up().await;
        let lisa = person(&accounts, &org, "lisa").await;
        let vault = vault(&db);

        let shelf = access
            .create_directory(&org, "Shelf", &admin, &[])
            .await
            .unwrap();
        access
            .set_grant(
                shelf.id.as_str(),
                SubjectKind::Person,
                lisa.as_str(),
                Level::Viewer,
                &admin,
            )
            .await
            .unwrap();

        let host = db
            .ensure_test_host("fire-01", admin.as_str())
            .await
            .unwrap();
        access
            .transfer(
                &vault,
                FiledKind::Machine,
                host.id.as_str(),
                &host.path.moved_to(ft_core::path::DIRECTORY, &shelf.slug),
                "admin",
            )
            .await
            .unwrap();

        assert!(
            db.hosts_for(lisa.as_str(), Level::Writer)
                .await
                .unwrap()
                .is_empty(),
            "the directory gave her a look, no more"
        );

        access
            .set_exception(
                FiledKind::Machine,
                host.id.as_str(),
                lisa.as_str(),
                Level::Writer,
            )
            .await
            .unwrap();
        assert_eq!(
            db.hosts_for(lisa.as_str(), Level::Writer)
                .await
                .unwrap()
                .len(),
            1,
            "and the exception raises it, without touching the directory"
        );
    }

    #[tokio::test]
    async fn a_team_carries_a_grant_to_everybody_in_it() {
        let (_db, access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let bob = person(&accounts, &org, "bob").await;

        let backend = access.create_team(&org, "Backend").await.unwrap();
        access
            .add_member(backend.id.as_str(), ana.as_str())
            .await
            .unwrap();

        let shelf = access
            .create_directory(&org, "Ledger work", &admin, &[])
            .await
            .unwrap();
        assert_eq!(
            shelf.slug, "ledger_work",
            "a name with a space in it is not a label, so a slug is derived once"
        );
        access
            .set_grant(
                shelf.id.as_str(),
                SubjectKind::Team,
                backend.id.as_str(),
                Level::Viewer,
                &admin,
            )
            .await
            .unwrap();

        assert_eq!(
            access
                .level_on(ana.as_str(), shelf.id.as_str())
                .await
                .unwrap(),
            Some(Level::Viewer)
        );
        assert_eq!(
            access
                .level_on(bob.as_str(), shelf.id.as_str())
                .await
                .unwrap(),
            None,
            "bob is not in the team"
        );

        // And taking the team away takes the access with it, which is the
        // whole reason a team is worth having.
        access.delete_team(backend.id.as_str()).await.unwrap();
        assert_eq!(
            access
                .level_on(ana.as_str(), shelf.id.as_str())
                .await
                .unwrap(),
            None
        );
    }

    /// Somebody can arrive by several routes at once. The most they were
    /// deliberately given is what they have — which is why two grants never
    /// need a tie-break rule.
    #[tokio::test]
    async fn the_most_generous_route_in_is_the_one_that_counts() {
        let (_db, access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;

        let readers = access.create_team(&org, "Readers").await.unwrap();
        access
            .add_member(readers.id.as_str(), ana.as_str())
            .await
            .unwrap();

        let shelf = access
            .create_directory(&org, "Shelf", &admin, &[])
            .await
            .unwrap();
        access
            .set_grant(
                shelf.id.as_str(),
                SubjectKind::Team,
                readers.id.as_str(),
                Level::Viewer,
                &admin,
            )
            .await
            .unwrap();
        access
            .set_grant(
                shelf.id.as_str(),
                SubjectKind::Person,
                ana.as_str(),
                Level::Writer,
                &admin,
            )
            .await
            .unwrap();

        assert_eq!(
            access
                .level_on(ana.as_str(), shelf.id.as_str())
                .await
                .unwrap(),
            Some(Level::Writer),
            "named directly, she gets more than her team does"
        );
    }

    /// The same rule as the last administrator of the organisation, and for the
    /// same reason: a directory nobody can change the grants on is a locked
    /// room with things inside it.
    #[tokio::test]
    async fn a_directory_cannot_be_left_with_nobody_to_administer_it() {
        let (_db, access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let shelf = access
            .create_directory(&org, "Shelf", &admin, &[])
            .await
            .unwrap();

        assert!(
            access
                .revoke(shelf.id.as_str(), SubjectKind::Person, admin.as_str())
                .await
                .is_err(),
            "the only administrator cannot revoke themselves"
        );
        assert!(
            access
                .set_grant(
                    shelf.id.as_str(),
                    SubjectKind::Person,
                    admin.as_str(),
                    Level::Viewer,
                    &admin
                )
                .await
                .is_err(),
            "nor demote themselves"
        );

        // With a second administrator, both are fine — and the first can now
        // step out.
        access
            .set_grant(
                shelf.id.as_str(),
                SubjectKind::Person,
                ana.as_str(),
                Level::Admin,
                &admin,
            )
            .await
            .unwrap();
        access
            .revoke(shelf.id.as_str(), SubjectKind::Person, admin.as_str())
            .await
            .unwrap();
        assert_eq!(
            access
                .level_on(admin.as_str(), shelf.id.as_str())
                .await
                .unwrap(),
            None
        );
    }

    /// The shared directory a first boot makes has no administrator — one
    /// `writer` grant to the team that is everybody — and every grant on it used
    /// to be refused for that reason. That is the locked room, not the defence
    /// against it.
    #[tokio::test]
    async fn a_directory_with_no_administrator_can_still_be_given_one() {
        let (_db, access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let shared = access.shared(&org).await.unwrap();

        access
            .set_grant(
                shared.as_str(),
                SubjectKind::Person,
                ana.as_str(),
                Level::Viewer,
                &admin,
            )
            .await
            .expect("nothing is being taken away here");

        // `max` still wins: she is in the team that is everybody, which has
        // writer, so a personal viewer grant does not demote her.
        assert_eq!(
            access
                .level_on(ana.as_str(), shared.as_str())
                .await
                .unwrap(),
            Some(Level::Writer),
            "the most generous route in is the one that counts"
        );

        // And once somebody does administer it, the rule bites again.
        access
            .set_grant(
                shared.as_str(),
                SubjectKind::Person,
                admin.as_str(),
                Level::Admin,
                &admin,
            )
            .await
            .unwrap();
        assert!(
            access
                .revoke(shared.as_str(), SubjectKind::Person, admin.as_str())
                .await
                .is_err(),
            "the only administrator cannot step out"
        );
    }

    /// `grants.subject_id` carries no foreign key, so this is the check that
    /// would otherwise be the database's.
    #[tokio::test]
    async fn a_grant_to_nobody_is_refused_rather_than_stored() {
        let (_db, access, _accounts, org, admin) = set_up().await;
        let shelf = access
            .create_directory(&org, "Shelf", &admin, &[])
            .await
            .unwrap();

        assert!(access
            .set_grant(
                shelf.id.as_str(),
                SubjectKind::Person,
                "u_nobody",
                Level::Writer,
                &admin
            )
            .await
            .is_err());
        assert!(access
            .set_grant(
                shelf.id.as_str(),
                SubjectKind::Team,
                "t_nobody",
                Level::Writer,
                &admin
            )
            .await
            .is_err());
    }

    /// Removing a directory with things in it would leave them filed at a root
    /// that no longer exists, reachable by nobody and listed nowhere.
    #[tokio::test]
    async fn a_directory_holding_something_is_not_removable() {
        let (db, access, _accounts, org, admin) = set_up().await;
        let vault = vault(&db);
        let shelf = access
            .create_directory(&org, "Shelf", &admin, &[])
            .await
            .unwrap();

        let host = db
            .ensure_test_host("fire-01", admin.as_str())
            .await
            .unwrap();
        let to = host.path.moved_to(ft_core::path::DIRECTORY, &shelf.slug);
        access
            .transfer(&vault, FiledKind::Machine, host.id.as_str(), &to, "admin")
            .await
            .unwrap();

        let refused = access
            .delete_directory(shelf.id.as_str())
            .await
            .expect_err("a directory holding a machine cannot be removed");
        assert!(
            refused.to_string().contains("1 machine"),
            "the refusal has to say what is in the way, got: {refused}"
        );

        // Taken back into his own space, and now it goes.
        access
            .transfer(
                &vault,
                FiledKind::Machine,
                host.id.as_str(),
                &to.moved_to(ft_core::path::PERSONAL, "admin"),
                "admin",
            )
            .await
            .unwrap();
        access.delete_directory(shelf.id.as_str()).await.unwrap();
    }

    /// Two teams called `Backend` and `backend` are a mistake being made, not a
    /// distinction being drawn.
    #[tokio::test]
    async fn names_collide_without_regard_to_case() {
        let (_db, access, _accounts, org, admin) = set_up().await;
        access.create_team(&org, "Backend").await.unwrap();
        assert!(access.create_team(&org, "backend").await.is_err());

        access
            .create_directory(&org, "Ledger", &admin, &[])
            .await
            .unwrap();
        assert!(access
            .create_directory(&org, "LEDGER", &admin, &[])
            .await
            .is_err());
    }

    /// Making a directory with people already in it — what the desktop does when
    /// somebody picks "A new directory" while sharing.
    #[tokio::test]
    async fn a_directory_can_be_made_with_its_people_at_once() {
        let (_db, access, accounts, org, bob) = set_up().await;
        let lisa = person(&accounts, &org, "lisa").await;
        let delivery = access.create_team(&org, "Delivery").await.unwrap();

        let made = access
            .create_directory(
                &org,
                "Ledger rounding",
                &bob,
                &[
                    NewGrant {
                        subject_kind: SubjectKind::Person,
                        subject_id: lisa.as_str().to_string(),
                        level: Level::Writer,
                    },
                    NewGrant {
                        subject_kind: SubjectKind::Team,
                        subject_id: delivery.id.as_str().to_string(),
                        level: Level::Viewer,
                    },
                ],
            )
            .await
            .unwrap();

        assert_eq!(made.slug, "ledger_rounding");
        assert_eq!(
            access
                .level_on(bob.as_str(), made.id.as_str())
                .await
                .unwrap(),
            Some(Level::Admin),
            "whoever made it administers it, so they keep what they put in it"
        );
        assert_eq!(
            access
                .level_on(lisa.as_str(), made.id.as_str())
                .await
                .unwrap(),
            Some(Level::Writer)
        );

        let on_it = access.grants_on(made.id.as_str()).await.unwrap();
        assert_eq!(on_it.len(), 3, "bob, lisa, and the team");
    }

    /// Nothing is written when one of the people named is not real — the whole
    /// call is one transaction, so a half-made directory cannot survive it.
    #[tokio::test]
    async fn a_directory_is_not_made_at_all_if_somebody_in_it_is_not() {
        let (_db, access, _accounts, org, bob) = set_up().await;

        let refused = access
            .create_directory(
                &org,
                "Ledger rounding",
                &bob,
                &[NewGrant {
                    subject_kind: SubjectKind::Person,
                    subject_id: "u_nobody".into(),
                    level: Level::Writer,
                }],
            )
            .await
            .expect_err("there is no such person");
        // **The sentence stopped naming the kind**, and that is the point of
        // it rather than a rewording: `set_exception` has no kind in its
        // request to name, and a refusal that varies with what was found is
        // a refusal that answers questions about rows the caller cannot
        // read. One sentence for every reason the lookup found nothing —
        // `copy::NOT_IN_THIS_ORGANISATION` has the argument.
        assert!(
            refused.to_string().contains(copy::NOT_IN_THIS_ORGANISATION),
            "{refused}"
        );

        assert!(
            access
                .directory_by_slug(&org, "ledger_rounding")
                .await
                .unwrap()
                .is_none(),
            "and the directory was rolled back with it"
        );
    }

    /// Two names, one slug — and the refusal has to name the directory that
    /// actually holds it, not the name that was just typed.
    #[tokio::test]
    async fn a_slug_collision_names_the_directory_in_the_way() {
        let (_db, access, _accounts, org, bob) = set_up().await;
        access
            .create_directory(&org, "Ledger work", &bob, &[])
            .await
            .unwrap();

        let refused = access
            .create_directory(&org, "Ledger  Work!", &bob, &[])
            .await
            .expect_err("both are d/ledger_work");
        let said = refused.to_string();
        assert!(
            said.contains("Ledger work"),
            "names the one in the way: {said}"
        );
        assert!(said.contains("d/ledger_work"), "and says why: {said}");
    }

    /// Two names that slug the same would be two roots spelled one way, and
    /// every path under them would be ambiguous.
    #[tokio::test]
    async fn two_directories_cannot_share_a_slug() {
        let (_db, access, _accounts, org, admin) = set_up().await;
        access
            .create_directory(&org, "Ledger work", &admin, &[])
            .await
            .unwrap();
        let refused = access
            .create_directory(&org, "Ledger  Work!", &admin, &[])
            .await
            .expect_err("both slug to `ledger_work`");
        assert!(refused.to_string().contains("already"), "{refused}");
    }

    /// Two people whose usernames slug the same still get roots of their own.
    #[tokio::test]
    async fn two_people_never_share_a_root() {
        let (_db, access, accounts, org, _admin) = set_up().await;
        let first = person(&accounts, &org, "ana.lopez").await;
        let second = person(&accounts, &org, "ana-lopez").await;

        let a = access.personal_root(first.as_str()).await.unwrap();
        let b = access.personal_root(second.as_str()).await.unwrap();
        assert_eq!(a, "ana_lopez");
        assert_eq!(b, "ana_lopez_2", "the second is numbered, not overwritten");
    }

    /// The team that is everybody has no membership rows, and adding one would
    /// be a second, disagreeing account of who is in it.
    #[tokio::test]
    async fn nobody_is_added_to_the_team_that_is_everybody() {
        let (_db, access, accounts, org, _admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let everyone = access.everyone_team(&org).await.unwrap();

        assert!(access
            .add_member(everyone.as_str(), ana.as_str())
            .await
            .is_err());
        assert!(
            access
                .rename_team(everyone.as_str(), "Nobody")
                .await
                .is_err(),
            "nor renamed"
        );
        assert!(
            access.delete_team(everyone.as_str()).await.is_err(),
            "nor removed"
        );

        // It still counts everybody, without a row each.
        let teams = access.teams(&org).await.unwrap();
        let everybody = teams.iter().find(|t| t.everyone).unwrap();
        assert_eq!(everybody.members, 2, "the administrator and ana");
    }

    /// Renaming a directory changes what people read, never where things are.
    ///
    /// The slug is in every path underneath it. Rewriting those on a rename
    /// would move everything filed there, which is the one thing a rename must
    /// not do.
    #[tokio::test]
    async fn renaming_a_directory_leaves_every_path_alone() {
        let (db, access, _accounts, org, admin) = set_up().await;
        let vault = vault(&db);
        let shelf = access
            .create_directory(&org, "Shelf", &admin, &[])
            .await
            .unwrap();
        let host = db
            .ensure_test_host("fire-01", admin.as_str())
            .await
            .unwrap();
        access
            .transfer(
                &vault,
                FiledKind::Machine,
                host.id.as_str(),
                &host.path.moved_to(ft_core::path::DIRECTORY, &shelf.slug),
                "admin",
            )
            .await
            .unwrap();

        access
            .rename_directory(shelf.id.as_str(), "Long-term storage")
            .await
            .unwrap();

        let after = access.directory(shelf.id.as_str()).await.unwrap().unwrap();
        assert_eq!(after.name, "Long-term storage");
        assert_eq!(after.slug, "shelf", "the label in the path does not move");
        assert_eq!(after.hosts, 1, "and what was filed here is still here");
    }

    /// An administrator's list has to show a directory they have no grant in,
    /// or one whose last administrator has left is invisible to the only person
    /// who could fix it.
    #[tokio::test]
    async fn an_administrator_can_see_a_directory_they_cannot_open() {
        let (_db, access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let hers = access
            .create_directory(&org, "Hers", &ana, &[])
            .await
            .unwrap();

        let mine = access.directories_for(admin.as_str()).await.unwrap();
        assert!(
            !mine.iter().any(|d| d.id.as_str() == hers.id.as_str()),
            "her directory is not in what is granted to me"
        );

        let all = access.directories_in(&org, admin.as_str()).await.unwrap();
        let hers_seen = all
            .iter()
            .find(|d| d.id.as_str() == hers.id.as_str())
            .expect("an administrator's list is every directory");
        assert_eq!(
            hers_seen.level, None,
            "listed, and still not something they may open"
        );
    }

    /// Nothing may be filed at a root that grants nobody anything.
    #[tokio::test]
    async fn a_path_with_no_root_behind_it_is_refused() {
        let (db, access, _accounts, _org, admin) = set_up().await;
        let vault = vault(&db);
        let host = db
            .ensure_test_host("fire-01", admin.as_str())
            .await
            .unwrap();

        for nowhere in ["d.nosuch.fire_01", "u.nobody.fire_01", "x.y.fire_01"] {
            let refused = access
                .transfer(
                    &vault,
                    FiledKind::Machine,
                    host.id.as_str(),
                    &ResourcePath::from_stored(nowhere),
                    "admin",
                )
                .await
                .expect_err("there is nothing at {nowhere}");
            assert!(
                refused.to_string().contains("no ") || refused.to_string().contains("starts with"),
                "{nowhere}: {refused}"
            );
        }
    }
    // ── a principal per membership, from the outside ───────────────────
    //
    // **Everything below is about one assumption**: that the id a dialog
    // holds for a person — `users.id`, which is what `/api/v1/colleagues`
    // answers with — is also the id of their `principals` row. It was true
    // while somebody had exactly one principal, and
    // `20261215120000_a_principal_is_a_membership.sql` ended it. What makes
    // it *reachable* is Firetower Cloud's signup, where the anchor is filed
    // in the installation's organisation and the one that carries everything
    // a person can do is minted for the organisation they go on to run.
    //
    // Every one of these builds the two organisations through the product's
    // own calls rather than by planting rows, because the thing under test is
    // exactly where those calls put a principal.

    /// Firetower Cloud's shape: an account minted outside the organisation it
    /// administers.
    ///
    /// `create_signup_user` files the identity in the **installation's**
    /// organisation — `users.id references principals(id)` and
    /// `principals.org_id` is `not null`, so an account with no membership
    /// has to have one somewhere — and `adopt_organization` then mints a
    /// second through [`Whose::PersonAlsoIn`]. Returns the account id a
    /// client holds and the organisation they administer, which are the two
    /// values every call below has to reconcile.
    async fn signed_up_then_adopted(
        accounts: &Accounts,
        name: &str,
        email: &str,
    ) -> (UserId, crate::org::Org) {
        let made = accounts
            .create_signup_user(email)
            .await
            .unwrap_or_else(|e| panic!("signing {email} up: {e:#}"));
        let crate::accounts::SignedUp::Created(account) = made else {
            panic!("{email} already had an account");
        };
        let theirs = accounts
            .adopt_organization(name, email)
            .await
            .unwrap_or_else(|e| panic!("an organisation for {email}: {e:#}"));
        (
            UserId::from_stored(account.id),
            crate::org::Org::resolved(theirs.organization.id.as_str().to_string()),
        )
    }

    /// Which organisation a principal is filed in, read outside everything
    /// under test.
    async fn org_of(db: &Db, principal: &str) -> Option<String> {
        sqlx::query_scalar("SELECT org_id FROM principals WHERE id = $1")
            .bind(principal)
            .fetch_optional(&db.pool().unguarded())
            .await
            .expect("reading where an identity is filed")
    }

    /// Somebody already signed up, invited into an organisation that is not
    /// the one their account was minted in — the colleague in the report.
    ///
    /// The invitation completes at once because the address is already
    /// proven, which is `api::invitations::invite`'s `Joined` arm and what
    /// the production log recorded.
    async fn invited_into(
        db: &Db,
        accounts: &Accounts,
        org: &crate::org::Org,
        by: &UserId,
        email: &str,
    ) -> UserId {
        let made = accounts
            .create_signup_user(email)
            .await
            .unwrap_or_else(|e| panic!("signing {email} up: {e:#}"));
        let crate::accounts::SignedUp::Created(account) = made else {
            panic!("{email} already had an account");
        };
        // Proven, so the offer is a membership rather than a wait. Stamped
        // directly because what this fixture needs is the *state* a code at
        // that address leaves, and `prove_email` is a sign-in path with a
        // challenge in front of it.
        sqlx::query("UPDATE users SET email_proven_at = now() WHERE id = $1")
            .bind(&account.id)
            .execute(&db.pool().unguarded())
            .await
            .expect("stamping an address as proven");
        let account = accounts
            .account_at(email)
            .await
            .expect("reading the account back")
            .expect("it was just made");
        crate::invitations::Invitations::new(db.pool().clone())
            .invite(
                org,
                email,
                "member",
                crate::invitations::Inviter {
                    id: by,
                    username: "whoever",
                },
                &account,
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap_or_else(|e| panic!("inviting {email}: {e:#}"));
        UserId::from_stored(account.id)
    }

    /// **The report: sharing one workspace with a colleague who is plainly
    /// here was refused as "there is nobody here to let in".**
    ///
    /// Ana runs an organisation she signed up for. Bo signed up too and she
    /// invited him into it, so he has a membership, a principal and a
    /// personal root in her organisation and appears in her People pane. The
    /// id that pane hands the sharing dialog is his `users.id`, which names
    /// his **anchor** — a principal in the installation's organisation, which
    /// a request acting in Ana's cannot see.
    ///
    /// **The fixture asserts that before it asserts anything else**, because
    /// without it the test would pass on a build where everybody's anchor
    /// happened to be local and the share worked for a reason this is not
    /// about.
    ///
    /// Measured against the code this fixes: `set_exception` answered
    /// `there is nobody here to let in`.
    #[tokio::test]
    async fn one_thing_is_shared_with_a_colleague_whose_anchor_is_next_door() {
        let (db, _access, accounts, installation, _admin) = set_up().await;
        let (ana, hers) = signed_up_then_adopted(&accounts, "Ana Ltd", "ana@example.test").await;
        let bo = invited_into(&db, &accounts, &hers, &ana, "bo@westlabs.test").await;

        // The premise, measured rather than assumed.
        assert_eq!(
            org_of(&db, bo.as_str()).await.as_deref(),
            Some(installation.as_str()),
            "Bo's anchor is not in the installation's organisation, so this \
             test is not set up for the thing it is about"
        );
        assert_ne!(
            installation.as_str(),
            hers.as_str(),
            "Ana's organisation is the installation's, so there is no second \
             organisation in this fixture"
        );

        let access = Access::new(db.pool().clone()).as_org(&hers);
        let host = db
            .as_org(hers.clone())
            .ensure_test_host("fire-01", ana.as_str())
            .await
            .expect("a machine of Ana's");
        let db_hers = db.as_org(hers.clone());
        assert!(
            db_hers
                .hosts_for(bo.as_str(), Level::Viewer)
                .await
                .unwrap()
                .is_empty(),
            "it is hers"
        );

        access
            .set_exception(
                FiledKind::Machine,
                host.id.as_str(),
                bo.as_str(),
                Level::Writer,
            )
            .await
            .expect("Ana lets a colleague of hers into one machine");

        // **Not only that the write was accepted.** An `extra_perms` key
        // built from the wrong slug would be written without complaint and
        // reach nobody, which is this defect one table along.
        assert_eq!(
            db_hers
                .hosts_for(bo.as_str(), Level::Writer)
                .await
                .unwrap()
                .len(),
            1,
            "the entry was written and Bo still cannot reach the machine"
        );

        // And it names him, by the principal Ana's organisation knows him
        // by rather than by the account id the dialog sent.
        let named = access
            .exceptions_on(FiledKind::Machine, host.id.as_str())
            .await
            .unwrap();
        assert_eq!(named.len(), 1, "{named:?}");
        assert_eq!(named[0].level, Level::Writer);
        assert_eq!(
            org_of(&db, &named[0].subject_id).await.as_deref(),
            Some(hers.as_str()),
            "the entry resolves to a principal outside the organisation it \
             was written in"
        );

        // Taking it back reaches the same entry, through the same resolution
        // and from the id the client still holds.
        access
            .remove_exception(FiledKind::Machine, host.id.as_str(), bo.as_str())
            .await
            .expect("Ana takes it back");
        assert!(
            db_hers
                .hosts_for(bo.as_str(), Level::Viewer)
                .await
                .unwrap()
                .is_empty(),
            "the entry was removed and Bo can still reach the machine"
        );
    }

    /// **The second report: a directory lists its own administrator as
    /// `(gone)`, and its maker does not administer it.**
    ///
    /// `grants_on` renders `COALESCE(p.name, '(gone)')` and `directory_access`
    /// resolves a person grant through `principals`. Both are held to the
    /// acting organisation, so a grant naming the maker's anchor renders as
    /// nobody and reaches nobody — in a directory created one statement
    /// earlier, by the person being refused.
    ///
    /// Measured against the code this fixes: the grant read back as `(gone)`
    /// and `directories_for` gave Ana no level at all.
    #[tokio::test]
    async fn a_new_directory_names_its_maker_and_hands_them_the_administration() {
        let (db, _access, accounts, installation, _admin) = set_up().await;
        let (ana, hers) = signed_up_then_adopted(&accounts, "Ana Ltd", "ana@example.test").await;
        assert_eq!(
            org_of(&db, ana.as_str()).await.as_deref(),
            Some(installation.as_str()),
            "Ana's anchor is not next door, so this test is not set up for \
             the thing it is about"
        );

        let access = Access::new(db.pool().clone()).as_org(&hers);
        let made = access
            .create_directory(&hers, "Westlabs", &ana, &[])
            .await
            .expect("anybody may make a directory");

        let grants = access.grants_on(made.id.as_str()).await.unwrap();
        assert_eq!(grants.len(), 1, "{grants:?}");
        assert_ne!(
            grants[0].subject_name, "(gone)",
            "a directory created a statement ago lists its administrator as \
             somebody who has left"
        );
        assert_eq!(grants[0].level, Level::Admin);
        assert_eq!(
            org_of(&db, &grants[0].subject_id).await.as_deref(),
            Some(hers.as_str()),
            "the admin grant names a principal outside the organisation the \
             directory is in"
        );

        // The half a name does not cover: `directory_access` is what decides
        // whether she may change who else gets in, and it resolves the grant
        // through `principals` on its own.
        let mine = access.directories_for(ana.as_str()).await.unwrap();
        assert_eq!(
            mine.iter().find(|d| d.id == made.id).and_then(|d| d.level),
            Some(Level::Admin),
            "whoever makes a directory administers it, and she does not: \
             {mine:?}"
        );

        // `created_by` is the third column on this row that references
        // `principals`, and it carried the same id.
        let created_by: Option<String> =
            sqlx::query_scalar("SELECT created_by FROM directories WHERE id = $1")
                .bind(made.id.as_str())
                .fetch_one(&db.pool().unguarded())
                .await
                .expect("reading who made it");
        assert_eq!(
            org_of(&db, &created_by.expect("somebody made it")).await,
            Some(hers.as_str().to_string()),
            "`created_by` names a principal the organisation cannot read"
        );
    }

    /// **A directory made with people already in it, which is the other door
    /// onto the same statement.**
    ///
    /// `create_directory` takes a list, skips whoever is making it, and
    /// `ON CONFLICT … DO UPDATE SET level` otherwise. With the maker spelled
    /// one way in the admin grant and another in the list, the skip missed
    /// and the second write **demoted the administrator it had just
    /// created** — a directory nobody administers, made by somebody who
    /// asked to administer it.
    #[tokio::test]
    async fn a_directory_made_with_people_in_it_keeps_its_administrator() {
        let (db, _access, accounts, _installation, _admin) = set_up().await;
        let (ana, hers) = signed_up_then_adopted(&accounts, "Ana Ltd", "ana@example.test").await;
        let bo = invited_into(&db, &accounts, &hers, &ana, "bo@westlabs.test").await;
        let access = Access::new(db.pool().clone()).as_org(&hers);

        // **Her own principal id, which is the spelling `grants_on` hands
        // back and therefore the one a list built from an existing
        // directory carries.** The account id is covered by every other
        // test here; this is the spelling the skip has to resolve to see.
        let hers_here: String =
            sqlx::query_scalar("SELECT id FROM principals WHERE user_id = $1 AND org_id = $2")
                .bind(ana.as_str())
                .bind(hers.as_str())
                .fetch_one(&db.pool().unguarded())
                .await
                .expect("Ana's identity in her own organisation");
        assert_ne!(
            hers_here,
            ana.as_str(),
            "the two spellings of Ana are the same string, so this test is \
             not set up for the thing it is about"
        );

        let made = access
            .create_directory(
                &hers,
                "Westlabs",
                &ana,
                &[
                    // Herself, at a level below the one she is about to be
                    // given, and named the way a list read off a directory
                    // names her.
                    NewGrant {
                        subject_kind: SubjectKind::Person,
                        subject_id: hers_here.clone(),
                        level: Level::Viewer,
                    },
                    NewGrant {
                        subject_kind: SubjectKind::Person,
                        subject_id: bo.as_str().to_string(),
                        level: Level::Writer,
                    },
                ],
            )
            .await
            .expect("a directory with somebody in it");

        let grants = access.grants_on(made.id.as_str()).await.unwrap();
        assert_eq!(grants.len(), 2, "{grants:?}");
        assert_eq!(
            access
                .directories_for(ana.as_str())
                .await
                .unwrap()
                .into_iter()
                .find(|d| d.id == made.id)
                .and_then(|d| d.level),
            Some(Level::Admin),
            "the list demoted the maker it was told to skip"
        );
        assert_eq!(
            access
                .directories_for(bo.as_str())
                .await
                .unwrap()
                .into_iter()
                .find(|d| d.id == made.id)
                .and_then(|d| d.level),
            Some(Level::Writer),
            "Bo was put in the directory and cannot reach it"
        );
    }

    /// **Handing a grant out, and taking it back, from the id a client
    /// holds.**
    ///
    /// `PUT /api/v1/directories/{id}/grants` takes `subjectId` straight from
    /// the picker, and the picker's ids are `users.id`. `DELETE` takes it
    /// from `grants_on`, whose ids are `principals.id`. The two have been the
    /// same value for every installation that has existed; they are not on
    /// Firetower Cloud, and both have to reach the same row.
    #[tokio::test]
    async fn a_grant_is_given_and_taken_back_by_either_id_the_client_holds() {
        let (db, _access, accounts, _installation, _admin) = set_up().await;
        let (ana, hers) = signed_up_then_adopted(&accounts, "Ana Ltd", "ana@example.test").await;
        let bo = invited_into(&db, &accounts, &hers, &ana, "bo@westlabs.test").await;
        let access = Access::new(db.pool().clone()).as_org(&hers);

        let made = access
            .create_directory(&hers, "Westlabs", &ana, &[])
            .await
            .expect("a directory");

        // Given by account id, which is what the picker sends.
        access
            .set_grant(
                made.id.as_str(),
                SubjectKind::Person,
                bo.as_str(),
                Level::Writer,
                &ana,
            )
            .await
            .expect("Ana puts a colleague in her directory");
        let grants = access.grants_on(made.id.as_str()).await.unwrap();
        assert_eq!(grants.len(), 2, "{grants:?}");
        assert!(
            grants.iter().all(|g| g.subject_name != "(gone)"),
            "a grant written a statement ago names nobody: {grants:?}"
        );

        // Taken back by the principal id, which is what the list sends.
        let his = grants
            .iter()
            .find(|g| g.level == Level::Writer)
            .expect("the grant just written")
            .subject_id
            .clone();
        assert_ne!(
            his,
            bo.as_str(),
            "the two spellings of Bo are the same string, so neither half of \
             this test is about resolution"
        );
        access
            .revoke(made.id.as_str(), SubjectKind::Person, &his)
            .await
            .expect("Ana takes it back");
        assert_eq!(
            access.grants_on(made.id.as_str()).await.unwrap().len(),
            1,
            "the grant the list named was not the grant that was written"
        );

        // **And the other direction, which is the one `revoke` had to be
        // changed for.** A client that gave by the id the picker holds has
        // to be able to take it back by the same one — otherwise the pair
        // of endpoints agrees only when the dialog happens to have reloaded
        // the list in between. `rows_affected` is not checked by `revoke`,
        // so an unresolved delete matches nothing, reports success, and
        // leaves the access in place.
        access
            .set_grant(
                made.id.as_str(),
                SubjectKind::Person,
                bo.as_str(),
                Level::Writer,
                &ana,
            )
            .await
            .expect("Ana puts him back");
        access
            .revoke(made.id.as_str(), SubjectKind::Person, bo.as_str())
            .await
            .expect("Ana takes it back by the id she gave it with");
        assert_eq!(
            access.grants_on(made.id.as_str()).await.unwrap().len(),
            1,
            "taking a grant back by the id it was given with removed nothing \
             and said it had"
        );
        assert_eq!(
            access
                .directories_for(bo.as_str())
                .await
                .unwrap()
                .into_iter()
                .find(|d| d.id == made.id)
                .and_then(|d| d.level),
            None,
            "the grant was reported revoked and he can still reach the \
             directory"
        );
    }

    /// **Somebody next door cannot be let in, and the refusal says nothing
    /// about them.**
    ///
    /// The enumeration half of this change, and the reason it is not an
    /// `unguarded()` read. `subjectId` is a string in a request body, so a
    /// caller may send any id they like — including one they found in a log,
    /// a support ticket or another organisation they are also in. The
    /// resolution is held to the acting organisation by its own `WHERE` and
    /// by the policy on `principals`, so a stranger is **absent** rather than
    /// hidden, and the sentence that comes back is the same one an id that
    /// was never anybody gets.
    #[tokio::test]
    async fn somebody_in_another_organisation_cannot_be_let_in_and_the_refusal_says_so_the_same_way(
    ) {
        let (db, _access, accounts, _installation, _admin) = set_up().await;
        let (ana, hers) = signed_up_then_adopted(&accounts, "Ana Ltd", "ana@example.test").await;
        let (cal, theirs) =
            signed_up_then_adopted(&accounts, "Next Door", "cal@next-door.test").await;
        assert_ne!(hers.as_str(), theirs.as_str());

        let access = Access::new(db.pool().clone()).as_org(&hers);
        let host = db
            .as_org(hers.clone())
            .ensure_test_host("fire-01", ana.as_str())
            .await
            .expect("a machine of Ana's");

        // Cal's principal in his own organisation — a real id, and one Ana
        // has no business resolving.
        let his: String =
            sqlx::query_scalar("SELECT id FROM principals WHERE user_id = $1 AND org_id = $2")
                .bind(cal.as_str())
                .bind(theirs.as_str())
                .fetch_one(&db.pool().unguarded())
                .await
                .expect("Cal's identity next door");

        let about_a_stranger = access
            .set_exception(FiledKind::Machine, host.id.as_str(), &his, Level::Writer)
            .await
            .expect_err("Ana let somebody from another organisation in");
        let about_nobody = access
            .set_exception(
                FiledKind::Machine,
                host.id.as_str(),
                "u_01thisisnotanybodysid",
                Level::Writer,
            )
            .await
            .expect_err("Ana let an id that is nobody in");
        assert_eq!(
            format!("{about_a_stranger:#}"),
            format!("{about_nobody:#}"),
            "the refusal for somebody who exists next door reads differently \
             from the refusal for nobody at all, which makes this dialog a \
             way to ask whether an account is on the installation"
        );
        assert!(
            format!("{about_a_stranger:#}").contains(copy::NOT_IN_THIS_ORGANISATION),
            "{about_a_stranger:#}"
        );

        // And nothing was written for either.
        assert!(access
            .exceptions_on(FiledKind::Machine, host.id.as_str())
            .await
            .unwrap()
            .is_empty());

        // The same for a grant, which is the other door onto the same
        // resolution and takes the kind from the request as well as the id.
        let made = access
            .create_directory(&hers, "Westlabs", &ana, &[])
            .await
            .expect("a directory");
        let refused = access
            .set_grant(
                made.id.as_str(),
                SubjectKind::Person,
                &his,
                Level::Writer,
                &ana,
            )
            .await
            .expect_err("Ana granted somebody from another organisation");
        assert!(
            format!("{refused:#}").contains(copy::NOT_IN_THIS_ORGANISATION),
            "{refused:#}"
        );
    }

    /// **An outstanding invitation says who sent it.**
    ///
    /// The fourth column this change resolves, and the one that was already
    /// written down as a prediction: `Invitations::outstanding` resolves
    /// `invited_by` through `principals` and its comment says what happens
    /// when the id is an anchor — *"the join yields null and the list shows
    /// an outstanding invitation from nobody"*. It is here rather than in
    /// `invitations/tests.rs` because the fixture above is what makes an
    /// inviter whose anchor is somewhere else, which is the whole premise.
    ///
    /// The address invited is unproven, so the offer stays outstanding and
    /// there is a row to read. That is the other arm of the same handler —
    /// `invited_into` above takes the `Joined` one.
    #[tokio::test]
    async fn an_outstanding_invitation_says_who_sent_it() {
        let (db, _access, accounts, _installation, _admin) = set_up().await;
        let (ana, hers) = signed_up_then_adopted(&accounts, "Ana Ltd", "ana@example.test").await;

        let invitations = crate::invitations::Invitations::new(db.pool().clone()).as_org(&hers);
        let account = accounts
            .as_org(&hers)
            .create_invited_user(&hers, "dee@westlabs.test", "member")
            .await
            .expect("an account for the address");
        invitations
            .invite(
                &hers,
                "dee@westlabs.test",
                "member",
                crate::invitations::Inviter {
                    id: &ana,
                    username: "ana",
                },
                &account,
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .expect("Ana invites somebody into her organisation");

        // Read rather than written down: `outstanding` answers with
        // `users.username`, through `principals.user_id`, and what a signup
        // derives that from is `usernames_for`'s business rather than this
        // test's.
        let hers_own: String = sqlx::query_scalar("SELECT username FROM users WHERE id = $1")
            .bind(ana.as_str())
            .fetch_one(&db.pool().unguarded())
            .await
            .expect("Ana's username");

        let waiting = invitations
            .outstanding(&hers)
            .await
            .expect("reading who has been invited");
        assert_eq!(waiting.len(), 1, "{waiting:?}");
        assert_eq!(
            waiting[0].invited_by.as_deref(),
            Some(hers_own.as_str()),
            "an invitation sent a statement ago is from nobody"
        );
    }

    /// **One organisation on an installation, which is every self-hoster.**
    ///
    /// The control for all of the above. Where an account is minted inside
    /// the organisation it belongs to, `principals.id` and `users.id` hold
    /// the same value — the equality
    /// `20261215120000_a_principal_is_a_membership.sql` leaves standing — and
    /// nothing in this change may make that case behave differently. The
    /// resolution has to be an identity there, and the grant has to name the
    /// id it always named.
    ///
    /// Without this, "resolve a person to their principal here" could have
    /// shipped as something that answered correctly only in the two-
    /// organisation case and quietly moved every self-hosted grant.
    #[tokio::test]
    async fn an_installation_with_one_organisation_is_unchanged() {
        let (db, access, accounts, org, admin) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;

        // The premise: on this installation the two ids are the same value.
        assert_eq!(
            org_of(&db, ana.as_str()).await.as_deref(),
            Some(org.as_str()),
            "an account made by an administrator is not filed in its own \
             organisation"
        );

        // **A team as well as a person**, because the resolution has to be
        // an identity for both: a team's principal has no `user_id` at all,
        // so a resolver written only around people would refuse every team
        // grant on every installation.
        let team = access
            .create_team(&org, "Engineering")
            .await
            .expect("a team");

        let made = access
            .create_directory(
                &org,
                "Backend",
                &admin,
                &[
                    NewGrant {
                        subject_kind: SubjectKind::Person,
                        subject_id: ana.as_str().to_string(),
                        level: Level::Writer,
                    },
                    NewGrant {
                        subject_kind: SubjectKind::Team,
                        subject_id: team.id.as_str().to_string(),
                        level: Level::Viewer,
                    },
                ],
            )
            .await
            .expect("a directory with somebody in it");

        let grants = access.grants_on(made.id.as_str()).await.unwrap();
        let mut named: Vec<(&str, Level)> = grants
            .iter()
            .map(|g| (g.subject_id.as_str(), g.level))
            .collect();
        named.sort_unstable();
        let mut want = vec![
            (admin.as_str(), Level::Admin),
            (ana.as_str(), Level::Writer),
            (team.id.as_str(), Level::Viewer),
        ];
        want.sort_unstable();
        assert_eq!(
            named, want,
            "a grant on a one-organisation installation stopped naming the \
             account id it has always named"
        );
        assert_eq!(
            sqlx::query_scalar::<_, Option<String>>(
                "SELECT created_by FROM directories WHERE id = $1"
            )
            .bind(made.id.as_str())
            .fetch_one(&db.pool().unguarded())
            .await
            .expect("reading who made it"),
            Some(admin.as_str().to_string()),
            "`created_by` stopped naming the account id it has always named"
        );

        // And the exception path, whose key is a slug rather than an id.
        let host = db
            .ensure_test_host("fire-01", admin.as_str())
            .await
            .expect("a machine");
        access
            .set_exception(
                FiledKind::Machine,
                host.id.as_str(),
                ana.as_str(),
                Level::Writer,
            )
            .await
            .expect("an exception on a one-organisation installation");
        assert_eq!(
            db.hosts_for(ana.as_str(), Level::Writer)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    /// **Nothing anywhere may leave a grant naming a principal outside the
    /// organisation of the directory it is on.**
    ///
    /// The whole-class guard rather than one more case. Four writers reach
    /// `grants` — `create_directory` twice, `set_grant`, and the first boot's
    /// shared directory — and this walks every one of them in a world with
    /// two organisations in it and then asks the database a single question
    /// that no call site can answer for itself.
    ///
    /// It is the invariant the defect broke, stated where a fifth writer will
    /// trip over it. `delete_organization` already relies on it in as many
    /// words — *"a grant on another organisation's directory naming a
    /// principal here would be a cross-organisation access rule, nothing in
    /// this product creates one"* — and that sentence was not true when it
    /// was written.
    ///
    /// **Read unguarded, because the question is about rows no organisation
    /// can see.** A guarded read would be held to one of the two and could
    /// not find a grant pointing out of it, which is a check that cannot
    /// fail. `World::audit`'s reason, and the same one `api/selling/tests.rs`
    /// is on the fixture list for.
    #[tokio::test]
    async fn no_grant_names_a_principal_outside_its_directorys_organisation() {
        let (db, _access, accounts, _installation, _admin) = set_up().await;
        let (ana, hers) = signed_up_then_adopted(&accounts, "Ana Ltd", "ana@example.test").await;
        let bo = invited_into(&db, &accounts, &hers, &ana, "bo@westlabs.test").await;
        let access = Access::new(db.pool().clone()).as_org(&hers);

        let made = access
            .create_directory(
                &hers,
                "Westlabs",
                &ana,
                &[NewGrant {
                    subject_kind: SubjectKind::Person,
                    subject_id: bo.as_str().to_string(),
                    level: Level::Viewer,
                }],
            )
            .await
            .expect("a directory with somebody in it");
        access
            .set_grant(
                made.id.as_str(),
                SubjectKind::Person,
                bo.as_str(),
                Level::Writer,
                &ana,
            )
            .await
            .expect("a grant changed");
        let team = access
            .create_team(&hers, "Engineering")
            .await
            .expect("a team");
        access
            .set_grant(
                made.id.as_str(),
                SubjectKind::Team,
                team.id.as_str(),
                Level::Viewer,
                &ana,
            )
            .await
            .expect("a grant to a team");

        let strays: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT g.directory_id, g.subject_id, d.org_id \
               FROM grants g \
               JOIN directories d ON d.id = g.directory_id \
               JOIN principals p ON p.id = g.subject_id \
              WHERE p.org_id <> d.org_id",
        )
        .fetch_all(&db.pool().unguarded())
        .await
        .expect("asking every grant where its subject lives");
        assert!(
            strays.is_empty(),
            "grants name principals in another organisation than their \
             directory, so they resolve to nobody and render as `(gone)`: \
             {strays:?}"
        );

        // The control: the question can fail. Without it an empty `grants`
        // table, or a join that matched nothing, would pass this silently.
        let counted: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM grants g JOIN directories d ON d.id = g.directory_id \
              JOIN principals p ON p.id = g.subject_id",
        )
        .fetch_one(&db.pool().unguarded())
        .await
        .expect("counting the grants this asked about");
        assert!(
            counted >= 3,
            "{counted} grant(s) were examined, so the assertion above is \
             about almost nothing"
        );

        // And the same question of `granted_by`, which references
        // `principals` too and is what the record of who handed access out
        // is read through.
        let by_strays: Vec<(String, String)> = sqlx::query_as(
            "SELECT g.directory_id, g.granted_by \
               FROM grants g \
               JOIN directories d ON d.id = g.directory_id \
               JOIN principals p ON p.id = g.granted_by \
              WHERE p.org_id <> d.org_id",
        )
        .fetch_all(&db.pool().unguarded())
        .await
        .expect("asking every grant who wrote it");
        assert!(by_strays.is_empty(), "{by_strays:?}");
    }
}
