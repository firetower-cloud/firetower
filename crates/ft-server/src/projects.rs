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
use sqlx::{PgPool, Row};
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
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// A project somebody is making. Name, and a description if they wrote one.
///
/// **No location.** A project is born in its creator's own space; there is no
/// control for picking one somewhere else and no field here to carry one.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewProject {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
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
const COLUMNS: &str = "p.id, p.path::text AS path, p.name, p.description, \
     p.created_at, p.updated_at, \
     (SELECT count(*) FROM workspaces w WHERE w.project_id = p.id) AS workspaces";

#[derive(Clone)]
pub struct Projects {
    pool: PgPool,
}

impl Projects {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Every project this person may see.
    ///
    /// `Viewer`, through the one predicate. Somebody holding no grant on a
    /// project's directory does not get a redacted row here; they get no row.
    pub async fn visible(&self, person: &str) -> Result<Vec<Project>> {
        let sql = format!(
            "SELECT {COLUMNS}, {writable} AS may_write \
               FROM projects p WHERE {visible} ORDER BY lower(p.name)",
            visible = filed_where("p", 1, Level::Viewer),
            writable = filed_where("p", 1, Level::Writer),
        );
        let rows = sqlx::query(&sql)
            .bind(person)
            .fetch_all(&self.pool)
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
        let sql = format!(
            "SELECT {COLUMNS}, {writable} AS may_write \
               FROM projects p WHERE p.id = $2 AND {visible}",
            visible = filed_where("p", 1, at_least),
            writable = filed_where("p", 1, Level::Writer),
        );
        sqlx::query(&sql)
            .bind(person)
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .context("reading a project")?
            .map(read)
            .transpose()
    }

    /// A new project, in its creator's own space.
    ///
    /// `u.<their slug>.<slug of the name>`, built with `ft_core::slug` because
    /// `'Q4 Launch'::ltree` is a syntax error and not a slow query. Three
    /// labels, so the permission root is still `u.<them>` and this has created
    /// none of its own.
    pub async fn create(
        &self,
        org: &str,
        person: &str,
        person_slug: &str,
        new: &NewProject,
    ) -> Result<ft_core::ProjectId> {
        let name = check_name(&new.name)?;
        let description = check_description(new.description.as_deref())?;
        let id = ft_core::ProjectId::new();
        let root = format!("u.{person_slug}");

        // Asked before the insert so a refusal names the project they already
        // have rather than a path they never typed. The unique index is what
        // decides; this is what makes the answer readable.
        if self.named(&root, &name).await? {
            return Err(no(taken(None, &name)));
        }

        let base = ft_core::slug(&name);
        let tail = &id.as_str()[id.as_str().len().saturating_sub(8)..];
        // Two attempts. Names collide on a slug without colliding on a name —
        // `Q4 Launch` and `Q4-Launch!` are two names and one `q4_launch` — and
        // the ADR's answer to that is a discriminator, not a refusal. The first
        // attempt is what somebody reads in the path; the second is what they
        // get when the clean one was taken.
        for leaf in [base.clone(), format!("{base}_{tail}")] {
            let path = ft_core::ResourcePath::personal(person_slug, &leaf);
            let done = sqlx::query(
                "INSERT INTO projects (id, org_id, name, description, path, created_by) \
                 VALUES ($1, $2, $3, $4, $5::ltree, $6) ON CONFLICT DO NOTHING",
            )
            .bind(id.as_str())
            .bind(org)
            .bind(&name)
            .bind(&description)
            .bind(path.to_ltree())
            .bind(person)
            .execute(&self.pool)
            .await
            .context("creating a project")?;
            if done.rows_affected() == 1 {
                return Ok(id);
            }
        }

        // A discriminated path cannot collide, so reaching here means the name
        // index refused between the check above and now. Same sentence.
        Err(no(taken(None, &name)))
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
        let sql = format!(
            "DELETE FROM projects p WHERE p.id = $2 AND {writable}",
            writable = filed_where("p", 1, Level::Writer),
        );
        let done = sqlx::query(&sql)
            .bind(person)
            .bind(id)
            .execute(&self.pool)
            .await
            .context("deleting a project")?;
        Ok(done.rows_affected() == 1)
    }

    // ── saying a name is taken ──────────────────────────────────────────

    /// Whether this permission root already holds a project of this name.
    ///
    /// The same question `projects_by_name` asks, so the sentence and the index
    /// cannot disagree about what counts as a collision. `org_id` is not in it
    /// because a root already names one organisation: two installations cannot
    /// share a `u.kevin`.
    async fn named(&self, root: &str, name: &str) -> Result<bool> {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM projects \
                             WHERE subpath(path, 0, 2) = $1::ltree AND lower(name) = lower($2))",
        )
        .bind(root)
        .bind(name)
        .fetch_one(&self.pool)
        .await
        .context("looking for a project of that name")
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

/// That name is taken where this would have gone.
///
/// **Scoped, because the rule is.** Names are unique per permission root rather
/// than per organisation, so a refusal saying only "that name is taken" would
/// describe a rule nobody can see the edge of. Both sentences live here, next
/// to each other, so the pair can be read as a pair.
fn taken(whose: Option<&str>, name: &str) -> String {
    match whose {
        None => format!("You already have a project called {name}."),
        Some(whose) => format!("{whose} already has a project called {name}."),
    }
}

/// `u/kevin/acme` → `u.kevin`. The first two labels and nothing else.
fn root_of(path: &str) -> String {
    path.split('/').take(2).collect::<Vec<_>>().join(".")
}

fn read(r: sqlx::postgres::PgRow) -> Result<Project> {
    Ok(Project {
        id: r.get("id"),
        path: ft_core::ResourcePath::from_stored(r.get::<String, _>("path")).to_string(),
        name: r.get("name"),
        description: r.get("description"),
        workspaces: r.get("workspaces"),
        may_write: r.get("may_write"),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Accounts;
    use crate::db::Db;
    use ft_core::{OrgId, UserId};

    /// A database with an organisation and an administrator.
    async fn set_up() -> (Db, Projects, Accounts, OrgId, UserId, String) {
        let (db, admin) = Db::open_for_test_owned().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let projects = Projects::new(db.pool().clone());
        let org = OrgId::from_stored(db.org().await.unwrap());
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

    async fn person(accounts: &Accounts, org: &OrgId, name: &str) -> UserId {
        accounts
            .create_user(org, name, &format!("{name}@example.test"), "member")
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
        }
    }

    /// `'Q4 Launch'::ltree` is a syntax error, not a slow query. This is the
    /// test that says the display name never reaches the column unslugged.
    #[tokio::test]
    async fn a_display_name_with_a_space_in_it_becomes_a_label_ltree_accepts() {
        let (_db, projects, _accounts, org, me, my_slug) = set_up().await;

        let id = projects
            .create(org.as_str(), me.as_str(), &my_slug, &asked_for("Q4 Launch"))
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
            .create(org.as_str(), me.as_str(), &my_slug, &asked_for("Q4 Launch"))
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
            .create(org.as_str(), me.as_str(), &my_slug, &asked_for("Acme"))
            .await
            .unwrap();

        // Said, and said about the project they already have.
        let again = projects
            .create(org.as_str(), me.as_str(), &my_slug, &asked_for("acme"))
            .await
            .unwrap_err();
        assert_eq!(
            again.downcast_ref::<Refused>().map(|r| r.0.as_str()),
            Some("You already have a project called acme."),
        );

        // Ana's own root is a different root, and the same name is hers to use.
        projects
            .create(org.as_str(), ana.as_str(), &ana_slug, &asked_for("Acme"))
            .await
            .unwrap();
    }

    /// Two names, one slug. The ADR's answer is a discriminator rather than a
    /// refusal, because the names really are different.
    #[tokio::test]
    async fn two_names_that_slug_the_same_both_get_a_path() {
        let (_db, projects, _accounts, org, me, my_slug) = set_up().await;
        let first = projects
            .create(org.as_str(), me.as_str(), &my_slug, &asked_for("Q4 Launch"))
            .await
            .unwrap();
        let second = projects
            .create(
                org.as_str(),
                me.as_str(),
                &my_slug,
                &asked_for("Q4-Launch!"),
            )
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
            .create(org.as_str(), me.as_str(), &my_slug, &asked_for("Acme"))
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
            .create(org.as_str(), ana.as_str(), &ana_slug, &asked_for("Acme"))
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

    /// D6 — deleting a project releases its workspaces rather than deleting
    /// them, and the database is what does it.
    #[tokio::test]
    async fn deleting_a_project_releases_its_workspaces_and_destroys_none() {
        let (db, projects, _accounts, org, me, my_slug) = set_up().await;
        let id = projects
            .create(org.as_str(), me.as_str(), &my_slug, &asked_for("Acme"))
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
            "INSERT INTO workspaces (id, created_by, host_id, name, path, project_id) \
             VALUES ('w_held', $1, 'h_p', 'ledger rounding', $2::ltree, $3)",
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
            .create(org.as_str(), me.as_str(), &my_slug, &asked_for("Acme"))
            .await
            .unwrap();
        assert!(projects.delete(me.as_str(), id.as_str()).await.unwrap());

        let again = projects
            .create(org.as_str(), me.as_str(), &my_slug, &asked_for("Acme"))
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
            .create(org.as_str(), me.as_str(), &my_slug, &asked_for("   "))
            .await
            .unwrap_err();
        assert_eq!(
            empty.downcast_ref::<Refused>().map(|r| r.0.as_str()),
            Some("a project needs a name"),
        );

        let long = projects
            .create(
                org.as_str(),
                me.as_str(),
                &my_slug,
                &NewProject {
                    name: "Acme".into(),
                    description: Some("x".repeat(DESCRIPTION_LIMIT + 1)),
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
            .create(org.as_str(), me.as_str(), &my_slug, &asked_for("Acme"))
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
            .create(org.as_str(), me.as_str(), &my_slug, &asked_for("Acme"))
            .await
            .unwrap();
        let other = projects
            .create(org.as_str(), me.as_str(), &my_slug, &asked_for("Q4 Launch"))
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
}
