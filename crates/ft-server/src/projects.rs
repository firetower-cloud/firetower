//! Projects: what a workspace belongs *with*, as against who can reach it.
//!
//! Firetower already answers the second question. A workspace carries an
//! `ltree` path and that path **is** the access check, so filing one into
//! `d/backend` hands it over. This answers the first, and the two are
//! orthogonal: a workspace can be in a project *and* filed in a directory, and
//! joining or leaving a project leaves its path byte-identical.
//!
//! | | asks | answered by |
//! | --- | --- | --- |
//! | Directory | who can reach this | the path's first two labels |
//! | Project | what this belongs with | `workspaces.project_id` |
//!
//! A project is **Placed** — see `docs/paths-and-ownership.md`. It has a path,
//! so [`filed_where`] is what decides who may see one, and nothing here invents
//! a second way to answer that.
//!
//! **Filed under an existing root, never as a new one.** `u.kevin.acme` is
//! three labels, so `subpath(path, 0, 2)` is `u.kevin` — Kevin's own space,
//! which is also the permission root of the workspaces in it. A project never
//! creates a permission root and never appears in one, and an access check
//! written *against a project* is the mistake §8 of the ADR lists five times.
//! Every read below asks the same question of the project's path that it would
//! ask of a workspace's.
//!
//! **A read takes `Viewer` and anything that changes something takes `Writer`,
//! and they are separate methods.** [`Projects::one`] is for watching;
//! [`Projects::one_to_change`] is for renaming, describing and deleting. A
//! handler that names the wrong one reads wrongly at the call site, which is the
//! point — the second mistake in §8 is a mutation that went through a read.
//!
//! **Absent, not refused.** A project somebody holds no grant on is a 404.
//! Telling them it exists is itself something they were not meant to learn.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use utoipa::ToSchema;

use crate::access::{filed_where, Level};

/// How long a description may be.
///
/// Generous for the two lines the form draws and short enough that nobody
/// pastes a document into a field the list renders on one line. A later phase
/// puts shared context on a project, and that is a different field with a
/// different limit rather than this one quietly growing.
const DESCRIPTION_LIMIT: usize = 500;

/// A project, as the list reads it.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    /// Slashes on the wire, dots in the database — `ft_core::ResourcePath` is
    /// the only place either spelling is written by hand.
    pub path: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// How many workspaces are in it. Mirrors the counts the directories read
    /// model returns, and is what lets the list say "7 workspaces" without a
    /// second request. Zero is an ordinary answer: an empty project is one you
    /// made before you filled it.
    pub workspaces: i64,
    /// Whether the person asking may rename, describe or delete it.
    pub may_write: bool,
    /// Which environment every session started here begins with, if any.
    ///
    /// An id rather than the environment itself: a project's list draws a
    /// dozen rows and would otherwise carry a dozen setup scripts, and the
    /// environment is a request of its own with its own access check.
    ///
    /// **Read with no second predicate, and that is safe rather than
    /// overlooked.** D3 holds a project and the environment it points at
    /// under one permission root — `crate::environments::select` enforces it
    /// on the way in and `Access::transfer_in` releases the projects a move
    /// leaves behind — so anybody who can see this project can see that
    /// environment. The day D3 is relaxed this needs a predicate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment_id: Option<ft_core::EnvironmentId>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// A project somebody is making. Name, a description if they wrote one, and
/// where it goes.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewProject {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// Which directory to file it in, and therefore who will be able to see
    /// it — and the workspaces put in it afterwards.
    ///
    /// Omit for your own space, which is where a project starts unless
    /// somebody says otherwise. Naming one files it at the one moment when
    /// nobody has to be told it changed hands, exactly as `NewSession`'s own
    /// `directory_id` does for a workspace.
    ///
    /// Born there rather than made and then moved: a project's path is its
    /// identity and names are unique per root, so creating one in the wrong
    /// place and transferring it would check the name against a root it was
    /// never meant to be in.
    #[serde(default)]
    pub directory_id: Option<ft_core::DirectoryId>,
    /// Which environment every session in it starts with.
    ///
    /// Omit for none, which is where a project starts unless somebody says
    /// otherwise — the same shape `directory_id` above has, and the same
    /// reason: this is a thing the form may or may not have been told.
    ///
    /// **One field rather than a `create` followed by a `select`.** The
    /// sequence is buildable by any client today and buys a failure nobody
    /// has words for: the project exists, the pointer does not, and the sheet
    /// is holding a Create button that must not be pressed again. Here the
    /// two land together or neither does.
    ///
    /// D3 is checked against the destination root before the insert, with
    /// [`crate::environments::elsewhere`]'s sentence — the one
    /// [`crate::environments::Environments::select`] already refuses with.
    #[serde(default)]
    pub environment_id: Option<ft_core::EnvironmentId>,
}

/// What an edit may change: the two things a person wrote.
///
/// **Not the path.** Renaming a project changes what people read and must never
/// rewrite the label in the path, for the same reason renaming a directory does
/// not: a path is an identity, and rewriting one moves everything that found it
/// there. `ft_core::slug` runs once, at creation.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectEdit {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// Where a project is being made: somebody's own space, or a directory.
///
/// **Two roots and only two**, which is the ADR's first sentence. A type
/// rather than a formatted string so that the one place a root is spelled is
/// here — `u.<slug>` written by hand in a third file is how two spellings of
/// the same thing start disagreeing.
///
/// Carries the slug, not the id: a slug is what appears in a path and what the
/// unique index is per. The caller resolves the directory and checks they may
/// put something in it; this only builds the path.
///
/// **[`crate::environments`] builds its paths from this one too**, rather than
/// declaring a second enum with the same two arms. That is the paragraph above
/// taken at its word: a third file writing `u.<slug>` by hand is how two
/// spellings of one thing start disagreeing, and an environment's root is the
/// same root as a project's.
#[derive(Debug, Clone)]
pub enum Root {
    /// `u.<their slug>` — needs no grant, and nobody else is there.
    Personal(String),
    /// `d.<slug>` — whoever that directory grants, which is the whole point of
    /// being able to make one here.
    Directory { slug: String, name: String },
}

impl Root {
    pub fn to_ltree(&self) -> String {
        match self {
            Root::Personal(slug) => format!("{}.{slug}", ft_core::path::PERSONAL),
            Root::Directory { slug, .. } => format!("{}.{slug}", ft_core::path::DIRECTORY),
        }
    }

    /// This root, with a leaf on the end.
    pub(crate) fn with(&self, leaf: &str) -> ft_core::ResourcePath {
        match self {
            Root::Personal(slug) => ft_core::ResourcePath::personal(slug, leaf),
            Root::Directory { slug, .. } => ft_core::ResourcePath::in_directory(slug, leaf),
        }
    }

    /// Whose it is, in the word a refusal puts in front of "already" — and
    /// `None` for the asker's own space, which [`taken`] says as "You".
    ///
    /// Only a directory is looked up, and only by name: the caller named the
    /// directory to create in, so it is theirs to be told about. A personal
    /// root here is always the asker's, because that is the only one this
    /// endpoint will build.
    ///
    /// `pub(crate)`, with [`Root::with`], so [`crate::environments`] can reach
    /// them. See the note on [`Root`].
    pub(crate) fn whose(&self) -> Option<&str> {
        match self {
            Root::Personal(_) => None,
            Root::Directory { name, .. } => Some(name),
        }
    }
}

/// Why a write was refused, in a sentence somebody can act on.
///
/// The same shape `agent_teams::Refused` has and for the same reason: these
/// come back through the API as a 400 carrying the sentence, and the sentence
/// is what the form puts under the field.
#[derive(Debug)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// Something the request named is not there, or not theirs to see.
///
/// **A 404 rather than a refusal, and it carries no sentence of its own.**
/// `api::projects` turns it into `ApiError::not_found`, which is where the
/// words *no such environment* come from — the same ones the handler already
/// answers with when the `directoryId` on the way in names a directory this
/// person cannot reach. Absent and unreadable are one answer here, as they
/// are everywhere else in this module: telling somebody a thing exists is
/// itself something they were not meant to learn.
#[derive(Debug)]
pub struct Missing(pub &'static str);

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "no such {}", self.0)
    }
}

impl std::error::Error for Missing {}

fn no(what: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(Refused(what.into()))
}

/// A name somebody typed, trimmed, or a sentence saying why not.
///
/// The same two rules `access::check_name` applies to a directory. Local
/// rather than shared, like `roles` and `agent_teams` keep theirs: it is two
/// lines, and one more thing to find is worse than two lines repeated.
fn check_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(no("a project needs a name"));
    }
    if name.chars().count() > 80 {
        return Err(no("that name is too long"));
    }
    Ok(name.to_string())
}

/// A description, trimmed, with empty meaning none.
///
/// The limit is said with its number: "too long" leaves somebody to find the
/// edge by deleting words.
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

/// What every read of a project selects.
///
/// The count is `project_id`, not a path predicate: the link is a foreign key
/// and a workspace in a project keeps whatever path it had. Counting by path
/// here would be counting what is filed under the project's *root*, which is
/// everything the owner has.
///
/// **And it is counted through [`filed_where`], like every other read.** An
/// exception is written on one row, so a project and the workspaces in it do
/// not have the same audience — that is the hole the security review found in
/// A9's subset claim, and it is what makes a bare `count(*)` here a
/// disclosure: somebody named on the project alone, holding nothing on its
/// workspaces, would be told how many there are. They are told zero, which is
/// how many of them they could open.
///
/// A function rather than a `const` because the predicate needs the person,
/// and `$1` is the person's id in every caller — the convention the whole
/// module already binds by.
fn columns(person: usize, org: usize) -> String {
    format!(
        "p.id, p.path::text AS path, p.name, p.description, p.environment_id, \
         p.created_at, p.updated_at, \
         (SELECT count(*) FROM workspaces w \
           WHERE w.project_id = p.id AND w.org_id = ${org} AND {visible}) AS workspaces",
        visible = filed_where("w", person, org, Level::Viewer),
    )
}

#[derive(Clone)]
pub struct Projects {
    pool: crate::db::Pool,
    /// Which organisation the `workspaces` reads below belong to.
    ///
    /// `projects` is this module's own table and already carries `org_id`;
    /// what C3 adds here is that every query reaching *across* into
    /// `workspaces` says which organisation's it means. See
    /// [`crate::org::Home`].
    home: crate::org::Home,
}

impl Projects {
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

    /// The pool, scoped to this installation's organisation.
    /// The pool, **keyed to the organisation a request resolved**.
    ///
    /// `crate::accounts::Accounts::acting_in` carries the argument in full.
    /// The short version: the pool key is what the row-level-security
    /// policies are set from, so a statement filtered on organisation B
    /// through a handle that resolved the installation's A is held to A by
    /// the database and answers nothing. M3 hands the resolved organisation
    /// in here so that the filter and the policy follow one answer.
    fn acting_in(&self, org: &crate::org::Org) -> crate::org::Scoped {
        crate::org::Scoped::new(&self.pool, org.clone())
    }

    async fn scoped(&self) -> Result<crate::org::Scoped> {
        self.home.scoped(&self.pool).await
    }

    /// Every project this person may see.
    ///
    /// `Viewer`, through the one predicate. Somebody holding no grant on a
    /// project's directory does not get a redacted row here; they get no row.
    pub async fn visible(&self, person: &str) -> Result<Vec<Project>> {
        let scoped = self.scoped().await?;
        let sql = format!(
            "SELECT {columns}, {writable} AS may_write \
               FROM projects p WHERE {visible} ORDER BY lower(p.name)",
            columns = columns(1, 2),
            visible = filed_where("p", 1, 2, Level::Viewer),
            writable = filed_where("p", 1, 2, Level::Writer),
        );
        let rows = sqlx::query(&sql)
            .bind(person)
            .bind(scoped.org_id())
            .fetch_all(scoped.pool())
            .await
            .context("reading the projects somebody can see")?;
        rows.into_iter().map(read).collect()
    }

    /// One project, to look at. `Viewer`.
    pub async fn one(&self, person: &str, id: &str) -> Result<Option<Project>> {
        self.fetch(person, id, Level::Viewer).await
    }

    /// One project, to change. `Writer`.
    ///
    /// Separate from [`Self::one`] rather than a level argument, so a handler
    /// about to rename something cannot pass the read.
    pub async fn one_to_change(&self, person: &str, id: &str) -> Result<Option<Project>> {
        self.fetch(person, id, Level::Writer).await
    }

    async fn fetch(&self, person: &str, id: &str, at_least: Level) -> Result<Option<Project>> {
        let scoped = self.scoped().await?;
        let sql = format!(
            "SELECT {columns}, {writable} AS may_write \
               FROM projects p WHERE p.id = $2 AND {visible}",
            columns = columns(1, 3),
            visible = filed_where("p", 1, 3, at_least),
            writable = filed_where("p", 1, 3, Level::Writer),
        );
        sqlx::query(&sql)
            .bind(person)
            .bind(id)
            .bind(scoped.org_id())
            .fetch_optional(scoped.pool())
            .await
            .context("reading a project")?
            .map(read)
            .transpose()
    }

    /// A new project, at the root it was asked for.
    ///
    /// `<root>.<slug of the name>`, built with `ft_core::slug` because
    /// `'Q4 Launch'::ltree` is a syntax error and not a slow query. Three
    /// labels either way, so the permission root is still `u.<them>` or
    /// `d.<directory>` and this has created none of its own.
    ///
    /// **`where_` is the destination root, already authorised.** A project
    /// filed in a directory is reachable by whoever that directory grants, so
    /// the caller is what checks they may put something there — `api::projects`
    /// asks for `Writer`, the same end `file_items` checks. Passed in rather
    /// than resolved here, because this module decides what a project *is* and
    /// `access` decides who may reach one.
    pub async fn create(
        &self,
        org: &crate::org::Org,
        person: &str,
        where_: &Root,
        new: &NewProject,
    ) -> Result<ft_core::ProjectId> {
        let name = check_name(&new.name)?;
        let description = check_description(new.description.as_deref())?;
        let id = ft_core::ProjectId::new();
        let root = where_.to_ltree();

        // Asked before the insert so a refusal names the project they already
        // have rather than a path they never typed. The unique index is what
        // decides; this is what makes the answer readable.
        if self.named(&root, &name).await? {
            return Err(no(taken(where_.whose(), &name)));
        }

        // D3, asked before the insert for the same reason the name is: so the
        // answer names the environment they picked rather than being a row
        // count. The rule is *enforced* by the condition in the insert below;
        // this is what makes the refusal readable, which is exactly the split
        // `Environments::select` makes.
        //
        // **`Viewer`, and the org, on the environment itself** — the two
        // halves `select` checks. Reading `environments` unscoped here would
        // let somebody point a project at a bundle they may not see by
        // guessing an id, and the subpath comparison alone would not catch
        // that: roots are built from slugs unique *per organisation*, so
        // `u.kevin` is a real root in more than one of them.
        //
        // **Stored paths on both sides.** `Environment::path` as the API
        // hands it out is slash-spelled (`u/kevin/acme_ci`) and `Root` is
        // dot-spelled (`u.kevin`); comparing those two is a condition that
        // can only ever be false. `e.path::text` is asked for here so both
        // sides are the database's own spelling.
        if let Some(wanted) = &new.environment_id {
            let found: Option<(String, String)> = sqlx::query_as(&format!(
                "SELECT e.name, e.path::text FROM environments e \
                  WHERE e.id = $2 AND e.org_id = $3 AND {visible}",
                visible = filed_where("e", 1, 3, Level::Viewer),
            ))
            .bind(person)
            .bind(wanted.as_str())
            .bind(org.as_str())
            .fetch_optional(self.acting_in(org).pool())
            .await
            .context("reading the environment a project is to start with")?;
            // Absent and unreadable are one answer, as everywhere else here:
            // telling somebody an environment exists is itself something they
            // were not meant to learn.
            let Some((env_name, env_path)) = found else {
                return Err(anyhow::Error::new(Missing("environment")));
            };
            let theirs = crate::environments::stored_root(&env_path);
            if theirs != root {
                return Err(no(crate::environments::elsewhere(
                    &env_name, &theirs, &root,
                )));
            }
        }

        let base = ft_core::slug(&name);
        let tail = &id.as_str()[id.as_str().len().saturating_sub(8)..];
        // Two attempts. Names collide on a slug without colliding on a name —
        // `Q4 Launch` and `Q4-Launch!` are two names and one `q4_launch` — and
        // the ADR's answer to that is a discriminator, not a refusal. The first
        // attempt is what somebody reads in the path; the second is what they
        // get when the clean one was taken.
        // **D3 as one condition in one statement**, which is what the
        // environments migration asks for in so many words: the rule "cannot
        // be expressed" in the schema, so it is a condition on the way in
        // rather than a trigger, and `Environments::select` is the other
        // place it is written. A project is *born* pointing somewhere, and a
        // rule enforced only by the readable pre-check above would be a rule
        // enforced by a `SELECT` and a race.
        //
        // `$7::text IS NULL` first, so a project with no environment is the
        // insert it always was and pays for no join.
        let guarded = format!(
            "INSERT INTO projects (id, org_id, name, description, path, created_by, environment_id) \
             SELECT $1, $2, $3, $4, $5::ltree, $6, $7 \
              WHERE $7::text IS NULL \
                 OR EXISTS (SELECT 1 FROM environments e \
                             WHERE e.id = $7 \
                               AND subpath(e.path, 0, 2) = subpath($5::ltree, 0, 2) \
                               AND {visible}) \
             ON CONFLICT DO NOTHING",
            // `$6` is the person and `$2` is the organisation, which is what
            // the insert already binds them as.
            visible = filed_where("e", 6, 2, Level::Viewer),
        );
        for leaf in [base.clone(), format!("{base}_{tail}")] {
            let path = where_.with(&leaf);
            let done = sqlx::query(&guarded)
                .bind(id.as_str())
                .bind(org.as_str())
                .bind(&name)
                .bind(&description)
                .bind(path.to_ltree())
                .bind(person)
                .bind(new.environment_id.as_ref().map(|e| e.as_str()))
                .execute(self.acting_in(org).pool())
                .await
                .context("creating a project")?;
            if done.rows_affected() == 1 {
                return Ok(id);
            }
        }

        // A discriminated path cannot collide, so reaching here means either
        // the name index refused between the check above and now, or the
        // environment stopped satisfying D3 in the same window. The first is
        // overwhelmingly the likelier and has a sentence; the second is a
        // race against a move, and `Missing` is the honest answer to "the
        // thing you named is not there to point at any more".
        if new.environment_id.is_some() && !self.named(&root, &name).await? {
            return Err(anyhow::Error::new(Missing("environment")));
        }
        Err(no(taken(where_.whose(), &name)))
    }

    /// Rename a project, or change what it says it is. `Writer`.
    ///
    /// **The path is not touched.** `updated_at` moves; `path` does not, and
    /// `…/q4_launch` outlives every rename of `Q4 Launch`.
    ///
    /// `false` when there is nothing here they may change, which the handler
    /// turns into a 404 rather than a 403.
    pub async fn change(
        &self,
        person: &str,
        person_slug: &str,
        id: &str,
        edit: &ProjectEdit,
    ) -> Result<bool> {
        let Some(project) = self.one_to_change(person, id).await? else {
            return Ok(false);
        };
        let name = check_name(&edit.name)?;
        let description = check_description(edit.description.as_deref())?;

        // Whose root this is, resolved once and used by both refusals below:
        // the one this check makes, and the one the index makes if somebody
        // takes the name between the two. A sentence built after the fact
        // cannot ask the database again.
        let root = root_of(&project.path);
        let whose = self.subject(&root, person_slug).await;
        // Only when the name actually moves. Saving a description without
        // touching the name must not refuse on the project's own row.
        if !name.eq_ignore_ascii_case(&project.name) && self.named(&root, &name).await? {
            return Err(no(taken(whose.as_deref(), &name)));
        }

        sqlx::query(
            "UPDATE projects SET name = $2, description = $3, updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(&name)
        .bind(&description)
        .execute(&self.pool)
        .await
        .map_err(|e| {
            if e.as_database_error()
                .is_some_and(|d| d.is_unique_violation())
            {
                no(taken(whose.as_deref(), &name))
            } else {
                anyhow::Error::new(e).context("writing a project")
            }
        })?;
        Ok(true)
    }

    /// Delete a project. `Writer`, like changing one.
    ///
    /// **It does not have to be empty, and that is deliberate.** A directory
    /// refuses while it holds anything because its slug is reusable and a live
    /// path reference would go stale. A workspace references its project by
    /// `id`, never by path, so nothing can dangle — `on delete set null` on
    /// `workspaces.project_id` releases them, in the database, where no code
    /// path can forget it. Nothing in them stops and none of them move.
    pub async fn delete(&self, person: &str, id: &str) -> Result<bool> {
        let scoped = self.scoped().await?;
        let sql = format!(
            "DELETE FROM projects p WHERE p.id = $2 AND p.org_id = $3 AND {writable}",
            writable = filed_where("p", 1, 3, Level::Writer),
        );
        let done = sqlx::query(&sql)
            .bind(person)
            .bind(id)
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await
            .context("deleting a project")?;
        Ok(done.rows_affected() == 1)
    }

    // ── what is in one ──────────────────────────────────────────────────

    /// Put a workspace in a project, or take it out of the one it is in.
    ///
    /// **D3 — a workspace may only join a project under its own permission
    /// root**, which is the single most important line here:
    ///
    /// ```text
    /// subpath(project.path, 0, 2) = subpath(workspace.path, 0, 2)
    /// ```
    ///
    /// Without it a workspace filed in `d.backend` could carry a `project_id`
    /// pointing at `u.kevin.acme`, and every Backend member reading that
    /// workspace would be shown the name of a project they hold no grant on.
    /// A project's audience is a subset of its workspaces' **by construction**
    /// rather than by a predicate somebody has to remember to paste in.
    ///
    /// **Written in its general form on purpose**, which is what made it
    /// correct the day a project could be filed in a directory rather than a
    /// security bug that had been invisible until then.
    ///
    /// The rule is in the `WHERE` of the statement that does the write, not
    /// only in the checks above it: the checks exist to say *which* thing was
    /// in the way, and the statement is what cannot be raced.
    ///
    /// **And it takes the project's row lock first, which is not belt and
    /// braces.** `Access::transfer` moves a project and the workspaces in it
    /// in one transaction, holding `FOR UPDATE` on the project row. Without
    /// the matching lock here, this could read the project's *old* path under
    /// `READ COMMITTED` while that transfer was in flight, pass D3 against a
    /// root the project was one statement from leaving, and commit a
    /// workspace into a project that had already gone somewhere else — the
    /// one stranded workspace the transfer exists to make impossible, created
    /// a moment after it.
    ///
    /// Taking the same lock makes the two serialise: this waits, then reads
    /// the path the transfer committed, and D3 decides against the truth.
    ///
    /// `Writer` on the workspace, `Viewer` on the project. Putting your work
    /// into something is not administering that thing, and a project you can
    /// only read is still one you can file your own workspace into — the same
    /// asymmetry `destinations` draws for a directory.
    pub async fn assign(&self, person: &str, workspace: &str, project: &str) -> Result<bool> {
        // Asked separately so a refusal can say which of the two was in the
        // way. Both are `None` to somebody with no grant, which the handler
        // turns into a 404 rather than a 403.
        let Some(here) = self.workspace_root(person, workspace).await? else {
            return Ok(false);
        };

        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;
        // The lock a transfer of this project also takes, and everything
        // below reads the project through this same transaction — so the path
        // D3 is decided against is one no transfer can be halfway through
        // changing. Visible at `Viewer`, because putting your work into
        // something is not administering that thing.
        let found: Option<(String, String)> = sqlx::query_as(&format!(
            "SELECT p.name, p.path::text FROM projects p \
              WHERE p.id = $2 AND p.org_id = $3 AND {visible} FOR UPDATE",
            visible = filed_where("p", 1, 3, Level::Viewer),
        ))
        .bind(person)
        .bind(project)
        .bind(scoped.org_id())
        .fetch_optional(&mut *tx)
        .await
        .context("holding a project still while a workspace joins it")?;
        let Some((name, path)) = found else {
            return Ok(false);
        };

        let theirs = path.split('.').take(2).collect::<Vec<_>>().join(".");
        if here != theirs {
            return Err(no(format!(
                "{} is in {} and this workspace is in {}. A project can only hold workspaces \
                 filed in the same place.",
                name,
                spelled(&theirs),
                spelled(&here),
            )));
        }

        // **Both sides of the join, not only the workspace.** A path's first
        // two labels name a permission root, and roots are built from slugs
        // that are unique per organisation rather than across the
        // installation — so `subpath(p.path, 0, 2) = subpath(w.path, 0, 2)`
        // can be true of two rows in different organisations. Saying it of
        // each row is what makes the comparison mean what it reads as.
        let sql = format!(
            "UPDATE workspaces w SET project_id = p.id FROM projects p \
              WHERE w.id = $2 AND p.id = $3 \
                AND w.org_id = $4 AND p.org_id = $4 \
                AND subpath(p.path, 0, 2) = subpath(w.path, 0, 2) \
                AND {writable} AND {visible}",
            writable = filed_where("w", 1, 4, Level::Writer),
            visible = filed_where("p", 1, 4, Level::Viewer),
        );
        let done = sqlx::query(&sql)
            .bind(person)
            .bind(workspace)
            .bind(project)
            .bind(scoped.org_id())
            .execute(&mut *tx)
            .await
            .context("putting a workspace in a project")?;
        tx.commit().await?;
        Ok(done.rows_affected() == 1)
    }

    /// Take a workspace out of whatever project it is in.
    ///
    /// No project to name: a workspace is in zero or one, so "out" is one
    /// state rather than a thing to identify. `Writer` on the workspace, and
    /// **nothing is asked of the project** — leaving one is not an act on it,
    /// and somebody who can work in a workspace can always get it out of a
    /// group they cannot read.
    pub async fn release(&self, person: &str, workspace: &str) -> Result<bool> {
        let scoped = self.scoped().await?;
        let sql = format!(
            "UPDATE workspaces w SET project_id = NULL \
              WHERE w.id = $2 AND w.org_id = $3 AND {writable}",
            writable = filed_where("w", 1, 3, Level::Writer),
        );
        let done = sqlx::query(&sql)
            .bind(person)
            .bind(workspace)
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await
            .context("taking a workspace out of its project")?;
        Ok(done.rows_affected() == 1)
    }

    /// The permission root of a workspace this person may work in.
    ///
    /// `Writer`, because the only caller is about to change something about
    /// it. `None` is "no such workspace, as far as you are concerned".
    async fn workspace_root(&self, person: &str, workspace: &str) -> Result<Option<String>> {
        let scoped = self.scoped().await?;
        let sql = format!(
            "SELECT subpath(w.path, 0, 2)::text FROM workspaces w \
              WHERE w.id = $2 AND w.org_id = $3 AND {writable}",
            writable = filed_where("w", 1, 3, Level::Writer),
        );
        sqlx::query_scalar::<_, String>(&sql)
            .bind(person)
            .bind(workspace)
            .bind(scoped.org_id())
            .fetch_optional(scoped.pool())
            .await
            .context("reading where a workspace is filed")
    }

    // ── saying a name is taken ──────────────────────────────────────────

    /// Whether this permission root already holds a project of this name.
    async fn named(&self, root: &str, name: &str) -> Result<bool> {
        named_in(&self.pool, root, name, None).await
    }

    /// Whose root this is, in the word a refusal puts in front of "already".
    ///
    /// `None` is the asker's own space, which the sentence says as "You". A
    /// directory is called what it is called, not what its slug spells —
    /// `d/backend` is `Backend` to everybody reading the screen.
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

/// Whether this permission root already holds a project of this name.
///
/// The same question `projects_by_name` asks, so the sentence and the index
/// cannot disagree about what counts as a collision. `org_id` is not in it
/// because a root already names one organisation: two installations cannot
/// share a `u.kevin`.
///
/// Free-standing and over any executor, because filing a project asks it
/// **inside** the transaction that moves it — a name read on a second
/// connection is a name read before the lock. [`Access::transfer_in`] is the
/// caller; `Projects::named` is the same question with the pool handed in, so
/// there is one spelling of what a collision is.
///
/// `except` is the project doing the moving. Filing one into the root it is
/// already in must not refuse on its own row.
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
        "SELECT EXISTS (SELECT 1 FROM projects \
                         WHERE subpath(path, 0, 2) = $1::ltree AND lower(name) = lower($2) \
                           AND ($3::text IS NULL OR id <> $3))",
    )
    .bind(root)
    .bind(name)
    .bind(except)
    .fetch_one(x)
    .await
    .context("looking for a project of that name")
}

/// That name is taken where this would have gone.
///
/// **Scoped, because the rule is.** Names are unique per permission root rather
/// than per organisation, so a refusal saying only "that name is taken" would
/// describe a rule nobody can see the edge of. Both sentences live here, next
/// to each other, so the pair can be read as a pair.
///
/// The directory half was unreachable while every project was personal and was
/// removed rather than shipped dead. It is reachable now — a project can be
/// filed in a directory — and it is the prototype's own sentence, restored
/// rather than rewritten.
pub(crate) fn taken(whose: Option<&str>, name: &str) -> String {
    match whose {
        None => format!("You already have a project called {name}."),
        Some(whose) => format!("{whose} already has a project called {name}."),
    }
}

/// Something of that name is already filed where this project's workspaces
/// would land.
///
/// **Beside [`taken`], because it is the same refusal one level down.** Filing
/// a project moves its workspaces to the same root, and a workspace's path
/// carries a unique index — so the destination can already hold one of the
/// same name, and the whole move is refused rather than half made.
///
/// Two names, because a display name and its label are not the same thing:
/// `Ledger Rounding!` and `ledger rounding` are one label and two names.
/// `theirs` is what is already there, `mine` is the one in the project — and
/// the one the asker can do something about.
///
/// Where is not named, unlike [`taken`] above. The destination is what they
/// chose a click ago, and a holder resolved to say it back would be a second
/// read for a word nobody needs.
///
/// Renaming is not offered as a way out, because renaming a workspace does not
/// move it: `rename_session` writes `name` and never `path`. Taking it out of
/// the project is what leaves it where it is and lets the project go.
pub(crate) fn in_the_way(theirs: &str, mine: &str) -> String {
    format!(
        "There is already a workspace called {theirs} where this would go, so the project \
         stays where it is. Take {mine} out of the project and file the project again."
    )
}

/// `u/kevin/acme` → `u.kevin`. The first two labels and nothing else.
fn root_of(path: &str) -> String {
    path.split('/').take(2).collect::<Vec<_>>().join(".")
}

/// A root as people read it: `u/kevin`, `d/backend`.
///
/// Not "yours". The server does not know who is reading. A refusal is as
/// likely to be read in a log as on the screen of the person it is about, and
/// "yours" addressed to anybody but the owner is false.
fn spelled(root: &str) -> String {
    ft_core::ResourcePath::from_stored(root).to_string()
}

fn read(r: sqlx::postgres::PgRow) -> Result<Project> {
    Ok(Project {
        id: r.get("id"),
        path: ft_core::ResourcePath::from_stored(r.get::<String, _>("path")).to_string(),
        name: r.get("name"),
        description: r.get("description"),
        workspaces: r.get("workspaces"),
        may_write: r.get("may_write"),
        environment_id: r
            .get::<Option<String>, _>("environment_id")
            .map(ft_core::EnvironmentId::from_stored),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Accounts;
    use crate::db::Db;
    use ft_core::UserId;

    /// A database with an organisation and an administrator.
    async fn set_up() -> (Db, Projects, Accounts, crate::org::Org, UserId, String) {
        let (db, admin) = Db::open_for_test_owned().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let projects = Projects::new(db.pool().clone());
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        let slug = slug_of(&db, &admin).await;
        (
            db,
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

    fn asked_for(name: &str) -> NewProject {
        NewProject {
            name: name.into(),
            description: None,
            directory_id: None,
            environment_id: None,
        }
    }

    /// Somebody's own space, which is where a project goes unless a
    /// destination was named.
    fn own(slug: &str) -> Root {
        Root::Personal(slug.to_string())
    }

    /// A machine for workspaces to be made on. One per test schema.
    async fn a_machine(db: &Db, org: &crate::org::Org, who: &str, root: &str) -> String {
        sqlx::query(
            "INSERT INTO hosts (id, org_id, name, state, compute, path, created_by) \
             VALUES ('h_p', $1, 'mac', 'Online', '{}'::jsonb, $2::ltree, $3) \
             ON CONFLICT DO NOTHING",
        )
        .bind(org.as_str())
        .bind(root)
        .bind(who)
        .execute(db.pool())
        .await
        .unwrap();
        "h_p".to_string()
    }

    /// A workspace in somebody's own space, through the one thing that makes
    /// one — so the row is shaped the way the product shapes it rather than
    /// the way a test would.
    async fn a_workspace(
        db: &Db,
        org: &crate::org::Org,
        who: &str,
        root: &str,
        name: &str,
    ) -> String {
        let host = a_machine(db, org, who, root).await;
        let id = ft_core::SessionId::new();
        db.insert_session(
            &id,
            &ft_core::HostId::from_stored(host),
            who,
            None,
            name,
            "do a thing",
            None,
            None,
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            Some(name),
        )
        .await
        .unwrap();
        sqlx::query_scalar::<_, String>("SELECT workspace_id FROM sessions WHERE id = $1")
            .bind(id.as_str())
            .fetch_one(db.pool())
            .await
            .unwrap()
    }

    /// Where a workspace is filed, and what it belongs with.
    async fn placed(db: &Db, workspace: &str) -> (String, Option<String>) {
        sqlx::query_as("SELECT path::text, project_id FROM workspaces WHERE id = $1")
            .bind(workspace)
            .fetch_one(db.pool())
            .await
            .unwrap()
    }

    /// `'Q4 Launch'::ltree` is a syntax error, not a slow query. This is the
    /// test that says the display name never reaches the column unslugged.
    #[tokio::test]
    async fn a_display_name_with_a_space_in_it_becomes_a_label_ltree_accepts() {
        let (_db, projects, _accounts, org, me, my_slug) = set_up().await;

        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Q4 Launch"))
            .await
            .unwrap();

        let made = projects
            .one(me.as_str(), id.as_str())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(made.name, "Q4 Launch");
        assert_eq!(made.path, format!("u/{my_slug}/q4_launch"));
        // Three labels, so the permission root is still the person's own and
        // this project created none of its own.
        assert_eq!(root_of(&made.path), format!("u.{my_slug}"));
    }

    /// Renaming changes what people read. It must never rewrite the path,
    /// because rewriting one moves everything that found the thing there.
    #[tokio::test]
    async fn renaming_never_rewrites_the_path() {
        let (_db, projects, _accounts, org, me, my_slug) = set_up().await;
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Q4 Launch"))
            .await
            .unwrap();

        let changed = projects
            .change(
                me.as_str(),
                &my_slug,
                id.as_str(),
                &ProjectEdit {
                    name: "Spring Launch".into(),
                    description: Some("Everything for the April release.".into()),
                },
            )
            .await
            .unwrap();
        assert!(changed);

        let now = projects
            .one(me.as_str(), id.as_str())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(now.name, "Spring Launch");
        assert_eq!(
            now.description.as_deref(),
            Some("Everything for the April release.")
        );
        assert_eq!(now.path, format!("u/{my_slug}/q4_launch"));
    }

    /// Per permission root, which is what makes two people each having an
    /// `Acme` the ordinary case rather than a collision.
    #[tokio::test]
    async fn one_name_twice_in_a_root_is_refused_and_twice_across_roots_is_not() {
        let (db, projects, accounts, org, me, my_slug) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let ana_slug = slug_of(&db, ana.as_str()).await;

        projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();

        // Said, and said about the project they already have.
        let again = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("acme"))
            .await
            .unwrap_err();
        assert_eq!(
            again.downcast_ref::<Refused>().map(|r| r.0.as_str()),
            Some("You already have a project called acme."),
        );

        // Ana's own root is a different root, and the same name is hers to use.
        projects
            .create(&org, ana.as_str(), &own(&ana_slug), &asked_for("Acme"))
            .await
            .unwrap();
    }

    /// Two names, one slug. The ADR's answer is a discriminator rather than a
    /// refusal, because the names really are different.
    #[tokio::test]
    async fn two_names_that_slug_the_same_both_get_a_path() {
        let (_db, projects, _accounts, org, me, my_slug) = set_up().await;
        let first = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Q4 Launch"))
            .await
            .unwrap();
        let second = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Q4-Launch!"))
            .await
            .unwrap();

        let a = projects
            .one(me.as_str(), first.as_str())
            .await
            .unwrap()
            .unwrap();
        let b = projects
            .one(me.as_str(), second.as_str())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(a.path, format!("u/{my_slug}/q4_launch"));
        assert!(
            b.path.starts_with(&format!("u/{my_slug}/q4_launch_")),
            "{} should be the same leaf with a discriminator",
            b.path
        );
        assert_ne!(a.path, b.path);
    }

    /// Absent, not refused. A stranger is not told the project exists.
    #[tokio::test]
    async fn somebody_with_no_grant_neither_lists_it_nor_reads_it() {
        let (_db, projects, accounts, org, me, my_slug) = set_up().await;
        let bo = person(&accounts, &org, "bo").await;
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();

        assert!(projects.visible(bo.as_str()).await.unwrap().is_empty());
        assert!(projects
            .one(bo.as_str(), id.as_str())
            .await
            .unwrap()
            .is_none());
        // And they cannot change or delete what they cannot see.
        assert!(projects
            .one_to_change(bo.as_str(), id.as_str())
            .await
            .unwrap()
            .is_none());
        assert!(!projects.delete(bo.as_str(), id.as_str()).await.unwrap());
        // Still there.
        assert_eq!(projects.visible(me.as_str()).await.unwrap().len(), 1);
    }

    /// A read passes at Viewer and a write does not. The two are separate
    /// methods precisely so a handler cannot get this wrong quietly.
    #[tokio::test]
    async fn a_viewer_can_see_a_project_and_not_change_it() {
        let (db, projects, accounts, org, me, my_slug) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let ana_slug = slug_of(&db, ana.as_str()).await;

        // Ana's project, filed in her own space, with me named on it as a
        // viewer. `extra_perms` is the fourth route into `filed_where`.
        let id = projects
            .create(&org, ana.as_str(), &own(&ana_slug), &asked_for("Acme"))
            .await
            .unwrap();
        sqlx::query("UPDATE projects SET extra_perms = $2::jsonb WHERE id = $1")
            .bind(id.as_str())
            .bind(format!(r#"{{"u/{my_slug}": "viewer"}}"#))
            .execute(db.pool())
            .await
            .unwrap();

        let seen = projects.one(me.as_str(), id.as_str()).await.unwrap();
        assert!(seen.is_some(), "a viewer can see it");
        assert!(
            !seen.unwrap().may_write,
            "and is told they cannot change it"
        );
        assert!(projects
            .one_to_change(me.as_str(), id.as_str())
            .await
            .unwrap()
            .is_none());
        assert!(!projects.delete(me.as_str(), id.as_str()).await.unwrap());
    }

    /// **The count is what the asker can see, and nothing more.**
    ///
    /// An exception is written on one row, so a project and the workspaces in
    /// it have different audiences — §2 of the ADR, and the hole S1 found in
    /// A9's subset claim. Somebody let into the project alone holds nothing on
    /// its workspaces, and a count that said how many there were would tell
    /// them how much work is in a folder they can see the name of and nothing
    /// else.
    #[tokio::test]
    async fn the_count_tells_somebody_only_what_they_could_open() {
        let (db, projects, accounts, org, me, my_slug) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let root = format!("u.{my_slug}");

        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        for name in ["ledger rounding", "invoice retries", "tax tables"] {
            let w = a_workspace(&db, &org, me.as_str(), &root, name).await;
            assert!(projects.assign(me.as_str(), &w, id.as_str()).await.unwrap());
        }

        // Ana is named on the project and on nothing else. Her route in is
        // `extra_perms` on this one row.
        let ana_slug = slug_of(&db, ana.as_str()).await;
        sqlx::query("UPDATE projects SET extra_perms = $2::jsonb WHERE id = $1")
            .bind(id.as_str())
            .bind(format!(r#"{{"u/{ana_slug}": "viewer"}}"#))
            .execute(db.pool())
            .await
            .unwrap();

        assert_eq!(
            projects
                .one(me.as_str(), id.as_str())
                .await
                .unwrap()
                .unwrap()
                .workspaces,
            3,
            "the owner sees all three",
        );

        let hers = projects.one(ana.as_str(), id.as_str()).await.unwrap();
        assert!(hers.is_some(), "she can see the project itself");
        assert_eq!(
            hers.unwrap().workspaces,
            0,
            "and is told nothing about what is in it",
        );
        // The same count, from the list rather than the single read.
        let listed = projects.visible(ana.as_str()).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].workspaces, 0);
    }

    // ── what a project's workspaces published ───────────────────────────

    /// The session a workspace was made by, which is what an artifact carries.
    async fn session_in(db: &Db, workspace: &str) -> String {
        sqlx::query_scalar::<_, String>("SELECT id FROM sessions WHERE workspace_id = $1")
            .bind(workspace)
            .fetch_one(db.pool())
            .await
            .unwrap()
    }

    /// Publish a page from a session, the way the real path does — provenance
    /// and all, because the provenance is the thing under test.
    async fn published(
        db: &Db,
        org: &crate::org::Org,
        owner: &str,
        session: &str,
        workspace_name: &str,
        slug: &str,
    ) -> ft_core::ArtifactId {
        let files = vec![(
            "index.html".to_string(),
            "text/html; charset=utf-8".to_string(),
            b"<html>a page</html>".to_vec(),
        )];
        db.publish_artifact(
            owner,
            org.as_str(),
            slug,
            slug,
            "index.html",
            &files,
            Some(session),
            Some(workspace_name),
        )
        .await
        .unwrap()
        .0
    }

    /// What an artifact was stamped with, read straight off the row.
    async fn stamped(db: &Db, id: &ft_core::ArtifactId) -> (Option<String>, Option<String>) {
        sqlx::query_as("SELECT from_project_id, from_project_name FROM artifacts WHERE id = $1")
            .bind(id.as_str())
            .fetch_one(db.pool())
            .await
            .unwrap()
    }

    /// **A project's artifacts are not the project's audience.**
    ///
    /// The count leak of `the_count_tells_somebody_only_what_they_could_open`,
    /// in a new place and one table along. An artifact is Placed and is born
    /// at its *owner's* root rather than in the workspace's directory —
    /// deliberately, because filing a mock-up into a team's directory the
    /// moment it exists shares it with everybody by default. So being let into
    /// a project grants nothing over what its workspaces made, and a bare
    /// `WHERE from_project_id = $1` would hand somebody the titles of pages
    /// they hold nothing on.
    ///
    /// She is told about none of them, which is how many she could open.
    #[tokio::test]
    async fn somebody_in_a_project_is_not_shown_artifacts_they_cannot_open() {
        let (db, projects, accounts, org, me, my_slug) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let root = format!("u.{my_slug}");

        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        let w = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        assert!(projects.assign(me.as_str(), &w, id.as_str()).await.unwrap());
        let session = session_in(&db, &w).await;
        published(
            &db,
            &org,
            me.as_str(),
            &session,
            "ledger rounding",
            "pricing",
        )
        .await;

        // Ana is named on the project and on nothing else — the same route in
        // as the count test, because it is the same hole.
        let ana_slug = slug_of(&db, ana.as_str()).await;
        sqlx::query("UPDATE projects SET extra_perms = $2::jsonb WHERE id = $1")
            .bind(id.as_str())
            .bind(format!(r#"{{"u/{ana_slug}": "viewer"}}"#))
            .execute(db.pool())
            .await
            .unwrap();

        let mine = db
            .artifacts_in_project(me.as_str(), id.as_str())
            .await
            .unwrap();
        assert_eq!(mine.len(), 1, "the owner sees what their workspace made");
        assert_eq!(mine[0].title, "pricing");

        assert!(
            projects
                .one(ana.as_str(), id.as_str())
                .await
                .unwrap()
                .is_some(),
            "she can see the project itself",
        );
        assert!(
            db.artifacts_in_project(ana.as_str(), id.as_str())
                .await
                .unwrap()
                .is_empty(),
            "and is told nothing about what was published in it",
        );
    }

    /// An artifact is listed under the project its workspace was in, and one
    /// published outside any project is stamped with nothing and appears
    /// nowhere new.
    #[tokio::test]
    async fn an_artifact_is_listed_under_the_project_it_was_published_from() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let root = format!("u.{my_slug}");

        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();

        let inside = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        assert!(projects
            .assign(me.as_str(), &inside, id.as_str())
            .await
            .unwrap());
        let in_project = published(
            &db,
            &org,
            me.as_str(),
            &session_in(&db, &inside).await,
            "ledger rounding",
            "pricing",
        )
        .await;

        // And one from a workspace that is in no project at all.
        let outside = a_workspace(&db, &org, me.as_str(), &root, "scratch").await;
        let loose = published(
            &db,
            &org,
            me.as_str(),
            &session_in(&db, &outside).await,
            "scratch",
            "notes",
        )
        .await;

        assert_eq!(
            stamped(&db, &in_project).await,
            (Some(id.as_str().to_string()), Some("Acme".to_string())),
            "the project it was published from, by id and by name",
        );
        assert_eq!(
            stamped(&db, &loose).await,
            (None, None),
            "published outside a project, so there is nothing to record",
        );

        let held = db
            .artifacts_in_project(me.as_str(), id.as_str())
            .await
            .unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].title, "pricing");

        // The library is what it was. Both are still there, unfiltered.
        let every = db.artifacts_of(me.as_str()).await.unwrap();
        assert_eq!(every.len(), 2);
    }

    /// **Ending the workspace does not take its artifacts off the project.**
    ///
    /// The reason the stamp exists. `sessions.workspace_id` is
    /// `on delete cascade` and `from_session_id` carries no foreign key, so
    /// the live chain `artifact → session → workspace → project` is cut
    /// within a minute of the last run ending. A join would drop exactly the
    /// rows most worth gathering up.
    #[tokio::test]
    async fn ending_the_workspace_leaves_its_artifacts_in_the_project() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let root = format!("u.{my_slug}");

        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        let w = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        assert!(projects.assign(me.as_str(), &w, id.as_str()).await.unwrap());
        let session = session_in(&db, &w).await;
        published(
            &db,
            &org,
            me.as_str(),
            &session,
            "ledger rounding",
            "pricing",
        )
        .await;

        db.purge_workspace(&ft_core::WorkspaceId::from_stored(w))
            .await
            .unwrap();
        assert!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sessions WHERE id = $1")
                .bind(&session)
                .fetch_one(db.pool())
                .await
                .unwrap()
                == 0,
            "the cascade took the session, which is what breaks the join",
        );

        let held = db
            .artifacts_in_project(me.as_str(), id.as_str())
            .await
            .unwrap();
        assert_eq!(held.len(), 1, "still in the project it was made in");
        assert_eq!(held[0].title, "pricing");
    }

    /// **Deleting the project releases the artifact, and it can still say
    /// which project it was made in.**
    ///
    /// The id is a live relation the database releases — the same rule
    /// `workspaces.project_id` carries. The name is Recorded and survives it,
    /// because a record of the past does not change hands: an id alone would
    /// make the artifact forget it was ever Acme's the moment Acme went,
    /// which is the opposite of artifacts outliving projects.
    #[tokio::test]
    async fn deleting_a_project_releases_its_artifacts_and_leaves_the_name() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let root = format!("u.{my_slug}");

        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        let w = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        assert!(projects.assign(me.as_str(), &w, id.as_str()).await.unwrap());
        let made = published(
            &db,
            &org,
            me.as_str(),
            &session_in(&db, &w).await,
            "ledger rounding",
            "pricing",
        )
        .await;

        assert!(projects.delete(me.as_str(), id.as_str()).await.unwrap());

        assert_eq!(
            stamped(&db, &made).await,
            (None, Some("Acme".to_string())),
            "released by the database, and it still knows whose work it was",
        );
        assert_eq!(
            db.artifacts_of(me.as_str()).await.unwrap().len(),
            1,
            "the artifact outlives the project",
        );
    }

    /// D6 — deleting a project releases its workspaces rather than deleting
    /// them, and the database is what does it.
    #[tokio::test]
    async fn deleting_a_project_releases_its_workspaces_and_destroys_none() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();

        // A workspace of mine, in it. Nothing writes `project_id` yet, so the
        // row is made here — what is under test is the release rule, which is
        // the migration's promise rather than any code path's.
        sqlx::query(
            "INSERT INTO hosts (id, org_id, name, state, compute, path, created_by) \
             VALUES ('h_p', $1, 'mac', 'Online', '{}'::jsonb, $2::ltree, $3)",
        )
        .bind(org.as_str())
        .bind(format!("u.{my_slug}"))
        .bind(me.as_str())
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO workspaces (id, created_by, host_id, org_id, name, path, project_id) \
             SELECT 'w_held', $1, h.id, h.org_id, 'ledger rounding', $2::ltree, $3 \
               FROM hosts h WHERE h.id = 'h_p'",
        )
        .bind(me.as_str())
        .bind(format!("u.{my_slug}.ledger_rounding"))
        .bind(id.as_str())
        .execute(db.pool())
        .await
        .unwrap();

        let held = projects
            .one(me.as_str(), id.as_str())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(held.workspaces, 1, "the read model counts what it holds");

        assert!(projects.delete(me.as_str(), id.as_str()).await.unwrap());

        let still_there =
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM workspaces WHERE id = 'w_held'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        let now_in = sqlx::query_scalar::<_, Option<String>>(
            "SELECT project_id FROM workspaces WHERE id = 'w_held'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(still_there, 1, "the workspace survives its project");
        assert_eq!(now_in, None, "and is no longer in one");
    }

    /// Deleting an empty project frees its name, which the confirmation says.
    #[tokio::test]
    async fn deleting_a_project_frees_its_name_for_use_again() {
        let (_db, projects, _accounts, org, me, my_slug) = set_up().await;
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        assert!(projects.delete(me.as_str(), id.as_str()).await.unwrap());

        let again = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        let made = projects
            .one(me.as_str(), again.as_str())
            .await
            .unwrap()
            .unwrap();
        // The path is free too: the leaf that died is the leaf that comes back,
        // undiscriminated.
        assert_eq!(made.path, format!("u/{my_slug}/acme"));
    }

    /// A name is what somebody typed, trimmed, and it has to be something.
    #[tokio::test]
    async fn a_project_needs_a_name_and_a_short_enough_description() {
        let (_db, projects, _accounts, org, me, my_slug) = set_up().await;

        let empty = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("   "))
            .await
            .unwrap_err();
        assert_eq!(
            empty.downcast_ref::<Refused>().map(|r| r.0.as_str()),
            Some("a project needs a name"),
        );

        let long = projects
            .create(
                &org,
                me.as_str(),
                &own(&my_slug),
                &NewProject {
                    name: "Acme".into(),
                    description: Some("x".repeat(DESCRIPTION_LIMIT + 1)),
                    directory_id: None,
                    environment_id: None,
                },
            )
            .await
            .unwrap_err();
        assert_eq!(
            long.downcast_ref::<Refused>().map(|r| r.0.as_str()),
            Some("keep the description under 500 characters"),
        );
    }

    /// Saving a description without touching the name must not refuse on the
    /// project's own row.
    #[tokio::test]
    async fn keeping_the_name_and_changing_the_description_is_not_a_collision() {
        let (_db, projects, _accounts, org, me, my_slug) = set_up().await;
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();

        assert!(projects
            .change(
                me.as_str(),
                &my_slug,
                id.as_str(),
                &ProjectEdit {
                    name: "Acme".into(),
                    description: Some("The Acme account.".into()),
                },
            )
            .await
            .unwrap());
    }

    /// Renaming onto a name the same root already holds is refused, readably.
    #[tokio::test]
    async fn renaming_onto_a_taken_name_is_refused_with_the_scoped_sentence() {
        let (_db, projects, _accounts, org, me, my_slug) = set_up().await;
        projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        let other = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Q4 Launch"))
            .await
            .unwrap();

        let refused = projects
            .change(
                me.as_str(),
                &my_slug,
                other.as_str(),
                &ProjectEdit {
                    name: "Acme".into(),
                    description: None,
                },
            )
            .await
            .unwrap_err();
        assert_eq!(
            refused.downcast_ref::<Refused>().map(|r| r.0.as_str()),
            Some("You already have a project called Acme."),
        );
    }

    /// The directory half of the same sentence. A project filed in `d/backend`
    /// is Backend's, and the refusal says whose rather than "taken".
    #[tokio::test]
    async fn a_name_taken_in_a_directory_names_the_directory() {
        let (db, projects, _accounts, org, me, _my_slug) = set_up().await;
        sqlx::query(
            "INSERT INTO directories (id, org_id, name, slug) VALUES ('d_b', $1, 'Backend', 'backend')",
        )
        .bind(org.as_str())
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO projects (id, org_id, name, path) \
             VALUES ('p_one', $1, 'Acme', 'd.backend.acme'::ltree)",
        )
        .bind(org.as_str())
        .execute(db.pool())
        .await
        .unwrap();

        assert!(projects.named("d.backend", "acme").await.unwrap());
        let whose = projects.subject("d.backend", "admin").await;
        assert_eq!(
            taken(whose.as_deref(), "Acme"),
            "Backend already has a project called Acme.",
        );
        // And my own root still says the other one.
        assert_eq!(
            taken(None, "Acme"),
            "You already have a project called Acme.",
        );
        let _ = me;
    }

    // ── putting workspaces in projects ──────────────────────────────────

    /// **The claim the whole feature rests on.** Joining a project must leave
    /// the workspace's path byte-identical, because the path is who can reach
    /// it and a project is not about that at all.
    #[tokio::test]
    async fn joining_a_project_leaves_the_path_byte_identical() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let root = format!("u.{my_slug}");
        let w = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        let (before, none) = placed(&db, &w).await;
        assert_eq!(none, None, "it starts in no project");

        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        assert!(projects.assign(me.as_str(), &w, id.as_str()).await.unwrap());

        let (after, now_in) = placed(&db, &w).await;
        assert_eq!(after, before, "the path did not move");
        assert_eq!(now_in.as_deref(), Some(id.as_str()));
        assert_eq!(
            projects
                .one(me.as_str(), id.as_str())
                .await
                .unwrap()
                .unwrap()
                .workspaces,
            1,
        );
    }

    /// **D3, which is the most important line in this ticket.** A workspace
    /// filed in a directory cannot be in somebody's personal project: every
    /// member of that directory reading the workspace would be shown a project
    /// name they hold no grant on.
    #[tokio::test]
    async fn a_workspace_cannot_join_a_project_filed_somewhere_else() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let root = format!("u.{my_slug}");
        let w = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();

        // Filed into a directory by hand: what matters here is the root it
        // ends up at, not how it got there.
        //
        // **With a grant on it, and that is not scene-setting.** Writing the
        // path alone left the asker unable to write the workspace at its new
        // root, so `assign` answered "no such workspace" — correctly — and the
        // D3 refusal was never reached. The test was wrong and the code was
        // right; a grant is what makes the question this test asks the
        // question it gets answered. Being an administrator of the
        // organisation deliberately grants nothing inside a directory.
        sqlx::query(
            "INSERT INTO directories (id, org_id, name, slug) \
             VALUES ('d_b', $1, 'Backend', 'backend')",
        )
        .bind(org.as_str())
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO grants (directory_id, subject_kind, subject_id, level) \
             VALUES ('d_b', 'person', $1, 'writer')",
        )
        .bind(me.as_str())
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "UPDATE workspaces SET path = 'd.backend.ledger_rounding'::ltree WHERE id = $1",
        )
        .bind(&w)
        .execute(db.pool())
        .await
        .unwrap();

        let refused = projects
            .assign(me.as_str(), &w, id.as_str())
            .await
            .unwrap_err();
        // Named in both directions, so the sentence says which two things are
        // in the way rather than only that something is. The slug is the test
        // database's administrator, so the root is matched by shape.
        let said = refused.downcast_ref::<Refused>().unwrap().0.as_str();
        assert!(said.starts_with("Acme is in u/"), "{said}");
        assert!(said.contains("this workspace is in d/backend"), "{said}");
        assert!(
            said.ends_with("A project can only hold workspaces filed in the same place."),
            "{said}",
        );

        // And nothing was written.
        assert_eq!(placed(&db, &w).await.1, None);
    }

    /// The other answer the same move can get, and the two must not be
    /// confused: somebody who cannot write the workspace is told nothing about
    /// it at all, rather than being told which rule they fell foul of.
    #[tokio::test]
    async fn a_workspace_somebody_cannot_write_is_absent_rather_than_refused() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let root = format!("u.{my_slug}");
        let w = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO directories (id, org_id, name, slug) \
             VALUES ('d_b', $1, 'Backend', 'backend')",
        )
        .bind(org.as_str())
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "UPDATE workspaces SET path = 'd.backend.ledger_rounding'::ltree WHERE id = $1",
        )
        .bind(&w)
        .execute(db.pool())
        .await
        .unwrap();

        // No grant on `d_b`, so the workspace is not theirs to decide about —
        // and an organisation administrator is deliberately not an exception.
        assert!(
            !projects.assign(me.as_str(), &w, id.as_str()).await.unwrap(),
            "absent, not refused",
        );
        assert_eq!(placed(&db, &w).await.1, None);
    }

    /// Taking one out is one state, not a thing to identify.
    #[tokio::test]
    async fn taking_a_workspace_out_leaves_it_exactly_where_it_was() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let root = format!("u.{my_slug}");
        let w = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        assert!(projects.assign(me.as_str(), &w, id.as_str()).await.unwrap());
        let (path, _) = placed(&db, &w).await;

        assert!(projects.release(me.as_str(), &w).await.unwrap());
        let (after, now_in) = placed(&db, &w).await;
        assert_eq!(now_in, None);
        assert_eq!(after, path, "taking it out moved nothing");
    }

    /// The P1 criterion, re-asserted through the endpoint that actually writes
    /// the column — P1 could only insert it by hand, because nothing wrote it.
    #[tokio::test]
    async fn deleting_a_project_releases_the_workspaces_assigned_to_it() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let root = format!("u.{my_slug}");
        let w = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        assert!(projects.assign(me.as_str(), &w, id.as_str()).await.unwrap());

        assert!(projects.delete(me.as_str(), id.as_str()).await.unwrap());

        let alive = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM workspaces WHERE id = $1")
            .bind(&w)
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(alive, 1, "the workspace survives its project");
        assert_eq!(placed(&db, &w).await.1, None, "and is no longer in one");
    }

    /// **D4 — filing a workspace into a directory takes it out of its
    /// project**, in the one place a thing changes hands, in the same
    /// statement that moves it.
    #[tokio::test]
    async fn filing_a_workspace_into_a_directory_takes_it_out_of_its_project() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let access = crate::access::Access::new(db.pool().clone());
        let vault =
            crate::vault::Vault::new(db.pool().clone(), crate::vault::crypto::RootKey::generate());
        let root = format!("u.{my_slug}");
        let w = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        assert!(projects.assign(me.as_str(), &w, id.as_str()).await.unwrap());

        sqlx::query(
            "INSERT INTO directories (id, org_id, name, slug) \
             VALUES ('d_b', $1, 'Backend', 'backend')",
        )
        .bind(org.as_str())
        .execute(db.pool())
        .await
        .unwrap();
        let (from, _) = placed(&db, &w).await;
        let to =
            ft_core::ResourcePath::from_stored(from).moved_to(ft_core::path::DIRECTORY, "backend");
        access
            .transfer(
                &vault,
                crate::access::FiledKind::Workspace,
                &w,
                &to,
                "kevin",
            )
            .await
            .unwrap();

        let (now, in_project) = placed(&db, &w).await;
        assert_eq!(now, to.to_ltree());
        assert_eq!(
            in_project, None,
            "leaving your space leaves your folders behind",
        );
        // The project itself is untouched: it is the workspace that moved.
        assert!(projects
            .one(me.as_str(), id.as_str())
            .await
            .unwrap()
            .is_some());
    }

    /// The other half of D4's one statement: a move that does **not** change
    /// the permission root is not a move out of anything.
    #[tokio::test]
    async fn renaming_a_workspace_within_its_own_root_keeps_its_project() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let access = crate::access::Access::new(db.pool().clone());
        let vault =
            crate::vault::Vault::new(db.pool().clone(), crate::vault::crypto::RootKey::generate());
        let root = format!("u.{my_slug}");
        let w = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        assert!(projects.assign(me.as_str(), &w, id.as_str()).await.unwrap());

        let to = ft_core::ResourcePath::personal(&my_slug, "ledger_rounding_again");
        access
            .transfer(
                &vault,
                crate::access::FiledKind::Workspace,
                &w,
                &to,
                "kevin",
            )
            .await
            .unwrap();

        assert_eq!(
            placed(&db, &w).await.1.as_deref(),
            Some(id.as_str()),
            "the root did not change, so nothing was released",
        );
    }

    // ── filing a project ────────────────────────────────────────────────

    /// A directory, and a grant on it for somebody.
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

    /// What a thing is called in its path. A workspace's leaf carries a
    /// discriminator, so it is read rather than guessed.
    fn leaf_of(path: &str) -> String {
        path.rsplit('.').next().unwrap_or_default().to_string()
    }

    fn moving(db: &Db) -> (crate::access::Access, crate::vault::Vault) {
        (
            crate::access::Access::new(db.pool().clone()),
            crate::vault::Vault::new(db.pool().clone(), crate::vault::crypto::RootKey::generate()),
        )
    }

    /// **What this ticket is for.** Filing a project into a directory files
    /// its workspaces there too, so the directory grants them by their own
    /// paths — and nothing reaches a workspace through its project.
    #[tokio::test]
    async fn filing_a_project_takes_its_workspaces_to_the_same_root() {
        let (db, projects, accounts, org, me, my_slug) = set_up().await;
        let (access, vault) = moving(&db);
        let root = format!("u.{my_slug}");
        let ana = person(&accounts, &org, "ana").await;

        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        let mut held = Vec::new();
        for name in ["ledger rounding", "invoice retries", "tax tables"] {
            let w = a_workspace(&db, &org, me.as_str(), &root, name).await;
            assert!(projects.assign(me.as_str(), &w, id.as_str()).await.unwrap());
            held.push(w);
        }
        // One of mine that is *not* in the project. It must stay where it is:
        // the project is what moves things, and it is not moving this.
        let loose = a_workspace(&db, &org, me.as_str(), &root, "spare").await;

        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        granted(&db, "d_b", ana.as_str(), "viewer").await;
        // **Filing hands it over**, so reading it back afterwards is reading
        // it as somebody Backend grants. Administering the organisation
        // deliberately grants nothing inside a directory.
        granted(&db, "d_b", me.as_str(), "admin").await;

        // What each workspace is called in its path. A leaf carries a
        // discriminator — two agents on one branch is the ordinary case — so
        // it is read rather than assumed, and the claim is that it does not
        // change.
        let leaves: Vec<String> = {
            let mut out = Vec::new();
            for w in &held {
                out.push(leaf_of(&placed(&db, w).await.0));
            }
            out
        };

        let before = projects
            .one(me.as_str(), id.as_str())
            .await
            .unwrap()
            .unwrap();
        let to = ft_core::ResourcePath::from_stored(before.path.replace('/', "."))
            .moved_to(ft_core::path::DIRECTORY, "backend");
        access
            .transfer(
                &vault,
                crate::access::FiledKind::Project,
                id.as_str(),
                &to,
                "kevin",
            )
            .await
            .unwrap();

        // The project moved, keeping its leaf.
        assert_eq!(
            projects
                .one(me.as_str(), id.as_str())
                .await
                .unwrap()
                .unwrap()
                .path,
            "d/backend/acme",
        );

        // Every workspace in it moved with it, kept its name, and is still in
        // the project. D3 holds on the other side because both ended up at
        // the same root.
        for (w, leaf) in held.iter().zip(&leaves) {
            let (path, in_project) = placed(&db, w).await;
            assert_eq!(path, format!("d.backend.{leaf}"));
            assert_eq!(in_project.as_deref(), Some(id.as_str()), "still in it");
        }

        // And the one that was not in it did not move.
        assert!(
            placed(&db, &loose).await.0.starts_with(&format!("{root}.")),
            "the project moves what is in it and nothing else",
        );

        // **The acceptance criterion.** Ana holds viewer on Backend and
        // nothing else. She sees the project and all three workspaces, at
        // viewer — through their paths, which is the only route there is.
        let hers = projects
            .one(ana.as_str(), id.as_str())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(hers.workspaces, 3);
        assert!(!hers.may_write, "viewer, not editor");
    }

    /// Taking it back out brings them home with it.
    #[tokio::test]
    async fn taking_a_project_back_brings_its_workspaces_back() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let (access, vault) = moving(&db);
        let root = format!("u.{my_slug}");

        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        let w = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        assert!(projects.assign(me.as_str(), &w, id.as_str()).await.unwrap());
        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        let was = placed(&db, &w).await.0;
        let leaf = leaf_of(&was);

        let there = ft_core::ResourcePath::in_directory("backend", "acme");
        access
            .transfer(
                &vault,
                crate::access::FiledKind::Project,
                id.as_str(),
                &there,
                "kevin",
            )
            .await
            .unwrap();
        assert_eq!(placed(&db, &w).await.0, format!("d.backend.{leaf}"));

        let home = ft_core::ResourcePath::personal(&my_slug, "acme");
        access
            .transfer(
                &vault,
                crate::access::FiledKind::Project,
                id.as_str(),
                &home,
                "kevin",
            )
            .await
            .unwrap();

        let (path, in_project) = placed(&db, &w).await;
        assert_eq!(path, was, "home, byte-identical to where it started");
        assert_eq!(in_project.as_deref(), Some(id.as_str()));
        let _ = root;
    }

    /// **Half-moved is the state that must be impossible.** A workspace that
    /// cannot land refuses the whole move, and nothing — not the project, not
    /// the other workspaces — has gone anywhere.
    #[tokio::test]
    async fn a_workspace_that_cannot_land_refuses_the_whole_move() {
        let (db, projects, accounts, org, me, my_slug) = set_up().await;
        let (access, vault) = moving(&db);
        let root = format!("u.{my_slug}");
        let ana = person(&accounts, &org, "ana").await;
        let ana_slug = slug_of(&db, ana.as_str()).await;

        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        let mine = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        let other = a_workspace(&db, &org, me.as_str(), &root, "tax tables").await;
        for w in [&mine, &other] {
            assert!(projects.assign(me.as_str(), w, id.as_str()).await.unwrap());
        }

        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        // Ana's workspace, already filed in Backend under the very label mine
        // would land on. Two names, one label — which is why the refusal
        // carries both.
        let leaf = leaf_of(&placed(&db, &mine).await.0);
        let hers = a_workspace(&db, &org, ana.as_str(), &format!("u.{ana_slug}"), "x").await;
        sqlx::query(
            "UPDATE workspaces SET path = ('d.backend.' || $2)::ltree, \
                    name = 'Ledger Rounding!' WHERE id = $1",
        )
        .bind(&hers)
        .bind(&leaf)
        .execute(db.pool())
        .await
        .unwrap();

        let to = ft_core::ResourcePath::in_directory("backend", "acme");
        let refused = access
            .transfer(
                &vault,
                crate::access::FiledKind::Project,
                id.as_str(),
                &to,
                "kevin",
            )
            .await
            .unwrap_err();
        assert_eq!(
            format!("{refused}"),
            "There is already a workspace called Ledger Rounding! where this would go, so the \
             project stays where it is. Take ledger rounding out of the project and file the \
             project again.",
            "the one already there by its name, and the one to act on by its",
        );

        // Nothing moved. Not the project, not the workspace that would have
        // been fine, not the one in the way.
        assert_eq!(
            projects
                .one(me.as_str(), id.as_str())
                .await
                .unwrap()
                .unwrap()
                .path,
            format!("u/{my_slug}/acme"),
        );
        assert_eq!(placed(&db, &mine).await.0, format!("{root}.{leaf}"));
        assert!(placed(&db, &other).await.0.starts_with(&format!("{root}.")));
        assert_eq!(placed(&db, &hers).await.0, format!("d.backend.{leaf}"));
    }

    /// Names are unique per permission root, and the destination is a root.
    /// The refusal is the prototype's own directory sentence, which was
    /// unreachable until a project could be filed in one.
    #[tokio::test]
    async fn filing_into_a_root_that_has_the_name_already_is_refused_by_name() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let (access, vault) = moving(&db);
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        sqlx::query(
            "INSERT INTO projects (id, org_id, name, path) \
             VALUES ('p_there', $1, 'ACME', 'd.backend.acme_other'::ltree)",
        )
        .bind(org.as_str())
        .execute(db.pool())
        .await
        .unwrap();

        let to = ft_core::ResourcePath::in_directory("backend", "acme");
        let refused = access
            .transfer(
                &vault,
                crate::access::FiledKind::Project,
                id.as_str(),
                &to,
                "kevin",
            )
            .await
            .unwrap_err();
        assert_eq!(
            format!("{refused}"),
            "Backend already has a project called Acme.",
        );
        assert_eq!(
            projects
                .one(me.as_str(), id.as_str())
                .await
                .unwrap()
                .unwrap()
                .path,
            format!("u/{my_slug}/acme"),
        );
    }

    /// Filing it where it already is is not a collision with itself.
    #[tokio::test]
    async fn filing_a_project_into_the_root_it_is_already_in_is_not_a_collision() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let (access, vault) = moving(&db);
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        let to = ft_core::ResourcePath::personal(&my_slug, "acme");
        access
            .transfer(
                &vault,
                crate::access::FiledKind::Project,
                id.as_str(),
                &to,
                "kevin",
            )
            .await
            .unwrap();
        assert_eq!(
            projects
                .one(me.as_str(), id.as_str())
                .await
                .unwrap()
                .unwrap()
                .path,
            format!("u/{my_slug}/acme"),
        );
    }

    /// §5 of the ADR: directory slugs are reusable **only** because a
    /// directory cannot be deleted while anything is filed in it. A project
    /// is something filed in it.
    #[tokio::test]
    async fn a_directory_holding_a_project_cannot_be_deleted() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let (access, vault) = moving(&db);
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        let to = ft_core::ResourcePath::in_directory("backend", "acme");
        access
            .transfer(
                &vault,
                crate::access::FiledKind::Project,
                id.as_str(),
                &to,
                "kevin",
            )
            .await
            .unwrap();

        let refused = access.delete_directory("d_b").await.unwrap_err();
        assert_eq!(
            format!("{refused}"),
            "Backend still holds 1 project. Move them somewhere else first.",
        );

        // Taken back out, it can go.
        access
            .transfer(
                &vault,
                crate::access::FiledKind::Project,
                id.as_str(),
                &ft_core::ResourcePath::personal(&my_slug, "acme"),
                "kevin",
            )
            .await
            .unwrap();
        access.delete_directory("d_b").await.unwrap();
        let _ = me;
    }

    /// **The stranded workspace, created a moment after the move that exists
    /// to prevent it.**
    ///
    /// `transfer` moves a project and everything in it in one transaction. A
    /// join arriving while that transaction is open used to read the
    /// project's *old* path — `READ COMMITTED` shows the committed value —
    /// pass D3 against a root the project was one statement from leaving, and
    /// write a workspace into a project that had already gone. Exactly the
    /// state the transaction is for, one step later.
    ///
    /// `assign` now takes the project's row lock, so it waits and then reads
    /// the path the transfer committed. D3 decides against the truth and
    /// refuses.
    #[tokio::test]
    async fn a_workspace_cannot_join_a_project_while_it_is_being_filed_away() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let (access, vault) = moving(&db);
        let root = format!("u.{my_slug}");
        let w = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;
        let was = placed(&db, &w).await.0;
        let id = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        // Granted, so that what comes back is the D3 refusal rather than
        // "no such project" — a project filed somewhere you hold nothing is
        // absent, which is a true answer and a different one.
        granted(&db, "d_b", me.as_str(), "admin").await;

        // The transfer, begun and held open: the project row is locked and
        // its new path is written but not yet visible to anybody else.
        let mut tx = db.pool().begin().await.unwrap();
        access
            .transfer_in(
                tx.tx(),
                &vault,
                crate::access::FiledKind::Project,
                id.as_str(),
                &ft_core::ResourcePath::in_directory("backend", "acme"),
                "kevin",
            )
            .await
            .unwrap();

        // The join, arriving in the middle of it.
        let joining = tokio::spawn({
            let projects = projects.clone();
            let (me, w, id) = (me.as_str().to_string(), w.clone(), id.as_str().to_string());
            async move { projects.assign(&me, &w, &id).await }
        });

        // **Waited for rather than slept past, so this cannot pass
        // vacuously.** Holding the lock is the whole claim, and the first
        // version of this test committed immediately — the join then ran
        // entirely after the transfer and the final statement's own D3
        // predicate caught it, which it would have done with no lock at all.
        //
        // So: give the join every chance to get in first. Without the lock it
        // finishes here, in well under a second, having written the thing
        // this test says is impossible. With it, it is still waiting when the
        // wait runs out, which is the only reason this takes five seconds.
        for _ in 0..50 {
            if joining.is_finished() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }

        tx.commit().await.unwrap();

        let answer = tokio::time::timeout(std::time::Duration::from_secs(20), joining)
            .await
            .expect("the join should wait for the transfer, not hang on it")
            .unwrap();

        // Refused, in words, against where the project actually is now.
        let said = answer.unwrap_err();
        let said = said.downcast_ref::<Refused>().unwrap().0.as_str();
        assert!(said.starts_with("Acme is in d/backend"), "{said}");

        // And nothing was written: the workspace is where it was, in no
        // project, rather than in one that has gone somewhere it cannot
        // follow.
        let (now, in_project) = placed(&db, &w).await;
        assert_eq!(now, was);
        assert_eq!(in_project, None);
    }

    /// A project can be born in a directory. Three labels either way, so the
    /// permission root is `d.backend` and the project has created none of its
    /// own.
    #[tokio::test]
    async fn a_project_can_be_made_in_a_directory_and_the_name_is_that_roots() {
        let (db, projects, accounts, org, me, my_slug) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        a_directory(&db, &org, "d_b", "Backend", "backend").await;
        granted(&db, "d_b", me.as_str(), "writer").await;
        granted(&db, "d_b", ana.as_str(), "viewer").await;

        let there = Root::Directory {
            slug: "backend".into(),
            name: "Backend".into(),
        };
        let id = projects
            .create(&org, me.as_str(), &there, &asked_for("Q4 Launch"))
            .await
            .unwrap();
        let made = projects
            .one(me.as_str(), id.as_str())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(made.path, "d/backend/q4_launch");
        assert_eq!(root_of(&made.path), "d.backend");

        // Everybody Backend grants can see it, and nobody else.
        assert!(projects
            .one(ana.as_str(), id.as_str())
            .await
            .unwrap()
            .is_some());
        let bo = person(&accounts, &org, "bo").await;
        assert!(projects
            .one(bo.as_str(), id.as_str())
            .await
            .unwrap()
            .is_none());

        // The name is taken in *that* root and free in mine, and the refusal
        // says whose. This is the prototype's directory sentence, reachable
        // for the first time.
        let again = projects
            .create(&org, me.as_str(), &there, &asked_for("q4 launch"))
            .await
            .unwrap_err();
        assert_eq!(
            again.downcast_ref::<Refused>().map(|r| r.0.as_str()),
            Some("Backend already has a project called q4 launch."),
        );
        projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Q4 Launch"))
            .await
            .unwrap();
    }

    /// A read is not a write. Somebody who may only watch a workspace cannot
    /// decide what it belongs with.
    #[tokio::test]
    async fn somebody_who_can_only_watch_a_workspace_cannot_file_it_into_a_project() {
        let (db, projects, accounts, org, me, my_slug) = set_up().await;
        let ana = person(&accounts, &org, "ana").await;
        let ana_slug = slug_of(&db, ana.as_str()).await;
        let root = format!("u.{my_slug}");
        let w = a_workspace(&db, &org, me.as_str(), &root, "ledger rounding").await;

        // Ana may look at my workspace, and holds nothing on my project.
        sqlx::query("UPDATE workspaces SET extra_perms = $2::jsonb WHERE id = $1")
            .bind(&w)
            .bind(format!(r#"{{"u/{ana_slug}": "viewer"}}"#))
            .execute(db.pool())
            .await
            .unwrap();
        let mine = projects
            .create(&org, me.as_str(), &own(&my_slug), &asked_for("Acme"))
            .await
            .unwrap();
        // Ana's own project, which she may write.
        let hers = projects
            .create(&org, ana.as_str(), &own(&ana_slug), &asked_for("Hers"))
            .await
            .unwrap();

        assert!(
            !projects
                .assign(ana.as_str(), &w, hers.as_str())
                .await
                .unwrap(),
            "a viewer is answered as if the workspace were not there",
        );
        assert!(!projects.release(ana.as_str(), &w).await.unwrap());
        assert!(!projects
            .assign(ana.as_str(), &w, mine.as_str())
            .await
            .unwrap());
        assert_eq!(placed(&db, &w).await.1, None);
    }
}
