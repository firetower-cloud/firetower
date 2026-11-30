//! Projects: what a workspace belongs with.
//!
//! Five endpoints and no sixth. Every read pastes `filed_where` through
//! [`crate::projects`], so a project somebody holds no grant on is **absent
//! rather than refused** — the same rule as every other kind, and the reason a
//! 403 here would be a disclosure: it confirms the thing exists.
//!
//! **Reads name the read method and writes name the write one.** `one` passes
//! at `Viewer`; `one_to_change`, `change` and `delete` pass at `Writer`. That
//! split is the second of the five mistakes in `docs/paths-and-ownership.md`,
//! where every session mutation went through a read and a colleague given a
//! look at a directory could end the sessions in it.
//!
//! Filing a project into a directory is not here. A project is born in its
//! creator's own space and v1 has no control for moving one, so there is no
//! endpoint pretending otherwise.

use super::access::whoever;
use super::{ApiError, ApiResult, ErrorCode};
use crate::auth::Principal;
use crate::projects::{NewProject, Project, ProjectEdit, Refused};
use crate::AppState;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Extension, Json,
};

/// A refusal somebody can act on, rather than a 500 with a backtrace in it.
///
/// The sentences come from `projects.rs` and are what the form puts under the
/// field, so they are written there, together, rather than assembled here.
fn wrote(e: anyhow::Error) -> ApiError {
    match e.downcast::<Refused>() {
        Ok(no) => ApiError::new(ErrorCode::InvalidRequest, no.to_string()),
        Err(e) => e.into(),
    }
}

/// Every project this person can see.
#[utoipa::path(
    get, path = "/api/v1/projects", tag = "projects",
    responses((status = 200, body = Vec<Project>), (status = 401, body = ApiError)),
)]
pub(super) async fn list_projects(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<Vec<Project>>> {
    let me = whoever(&principal)?;
    Ok(Json(state.projects.visible(me.id.as_str()).await?))
}

/// A new project, in the asker's own space.
#[utoipa::path(
    post, path = "/api/v1/projects", tag = "projects",
    request_body = NewProject,
    responses((status = 201, body = Project), (status = 400, body = ApiError)),
)]
pub(super) async fn create_project(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(new): Json<NewProject>,
) -> ApiResult<(StatusCode, Json<Project>)> {
    let me = whoever(&principal)?;
    let id = state
        .projects
        .create(me.org_id.as_str(), me.id.as_str(), &me.slug, &new)
        .await
        .map_err(wrote)?;
    let made = state
        .projects
        .one(me.id.as_str(), id.as_str())
        .await?
        .ok_or_else(|| ApiError::not_found("project"))?;
    tracing::info!(by = %me.username, project = %made.name, path = %made.path, "project created");
    Ok((StatusCode::CREATED, Json(made)))
}

#[utoipa::path(
    get, path = "/api/v1/projects/{id}", tag = "projects",
    params(("id" = String, Path, description = "Project id")),
    responses((status = 200, body = Project), (status = 404, body = ApiError)),
)]
pub(super) async fn one_project(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<Json<Project>> {
    let me = whoever(&principal)?;
    state
        .projects
        .one(me.id.as_str(), &id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("project"))
}

/// Rename a project, or change what it says it is.
///
/// **The path does not follow the name.** `…/q4_launch` is what the project is
/// found at and it outlives every rename, exactly as a directory's slug does.
#[utoipa::path(
    patch, path = "/api/v1/projects/{id}", tag = "projects",
    params(("id" = String, Path, description = "Project id")),
    request_body = ProjectEdit,
    responses((status = 200, body = Project), (status = 400, body = ApiError), (status = 404, body = ApiError)),
)]
pub(super) async fn change_project(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(edit): Json<ProjectEdit>,
) -> ApiResult<Json<Project>> {
    let me = whoever(&principal)?;
    // Absent rather than refused when they may not change it, for the reason
    // every other read gives: a project you cannot reach is one you are not
    // told exists.
    if !state
        .projects
        .change(me.id.as_str(), &me.slug, &id, &edit)
        .await
        .map_err(wrote)?
    {
        return Err(ApiError::not_found("project"));
    }
    state
        .projects
        .one(me.id.as_str(), &id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("project"))
}

/// Remove a project. Its workspaces are released, not deleted.
///
/// No emptiness check, and that is the deliberate difference from a directory:
/// `workspaces.project_id` is `on delete set null`, so the database releases
/// them itself and no code path can forget to. See the migration's preamble.
#[utoipa::path(
    delete, path = "/api/v1/projects/{id}", tag = "projects",
    params(("id" = String, Path, description = "Project id")),
    responses((status = 204), (status = 404, body = ApiError)),
)]
pub(super) async fn delete_project(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let me = whoever(&principal)?;
    if !state.projects.delete(me.id.as_str(), &id).await? {
        return Err(ApiError::not_found("project"));
    }
    tracing::info!(by = %me.username, project = %id, "project removed, its workspaces released");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::NewProject;
    use std::sync::Arc;

    /// A database with an organisation and an administrator, and the state to
    /// call a handler with. The arrangement `api/roles.rs` uses, minus the
    /// session and the worker, neither of which a project has.
    async fn fixture() -> (AppState, Principal) {
        let (db, _admin) = crate::db::Db::open_for_test_owned().await.unwrap();
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let user = accounts.user_by_name("admin").await.unwrap().unwrap();
        let principal = Principal {
            subject: "admin".into(),
            via: crate::auth::Via::Session,
            user: Some(user),
        };
        let vault = Arc::new(crate::vault::Vault::new(
            db.pool().clone(),
            crate::vault::crypto::RootKey::generate(),
        ));
        let names = crate::preview::Names::from_vault(&vault);
        let connections = crate::providers::Connections::opened(db.pool().clone())
            .await
            .unwrap();
        let fleet = crate::fleet::Fleet::new(db.clone());
        (
            AppState {
                skills: crate::skills::Skills::new(db.pool().clone()),
                roles: crate::roles::Roles::new(db.pool().clone()),
                agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
                projects: crate::projects::Projects::new(db.pool().clone()),
                updates: crate::updates::Updates::new(db.pool().clone()),
                policy: crate::auth::Policy::open(),
                access: crate::access::Access::new(db.pool().clone()),
                connections,
                db,
                accounts,
                fleet,
                vault,
                names,
                key_source: "test".into(),
                home: std::env::temp_dir(),
                pending: Default::default(),
                renewals: Default::default(),
                forwards: Default::default(),
                previews: Default::default(),
                public_url: "http://localhost:3000".into(),
                api_url: "http://localhost:4400".into(),
            },
            principal,
        )
    }

    /// Somebody who is not an administrator, and the principal to ask as them.
    async fn colleague(state: &AppState, name: &str) -> Principal {
        let org = ft_core::OrgId::from_stored(state.db.org().await.unwrap());
        let (user, _) = state
            .accounts
            .create_user(&org, name, &format!("{name}@example.test"), "member")
            .await
            .unwrap();
        Principal {
            subject: name.into(),
            via: crate::auth::Via::Session,
            user: Some(user),
        }
    }

    fn asked_for(name: &str) -> NewProject {
        NewProject {
            name: name.into(),
            description: None,
        }
    }

    /// The demo line, through the handlers: make it, rename it, see the path
    /// hold, remove it.
    #[tokio::test]
    async fn a_project_is_made_renamed_and_removed_and_the_path_does_not_move() {
        let (state, me) = fixture().await;

        let (status, Json(made)) = create_project(
            State(state.clone()),
            Extension(me.clone()),
            Json(asked_for("Q4 Launch")),
        )
        .await
        .unwrap();
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(made.path, "u/admin/q4_launch");
        assert_eq!(made.workspaces, 0);
        assert!(made.may_write);

        let Json(renamed) = change_project(
            State(state.clone()),
            Extension(me.clone()),
            Path(made.id.clone()),
            Json(ProjectEdit {
                name: "Spring Launch".into(),
                description: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(renamed.name, "Spring Launch");
        assert_eq!(renamed.path, "u/admin/q4_launch");

        let Json(listed) = list_projects(State(state.clone()), Extension(me.clone()))
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);

        let gone = delete_project(
            State(state.clone()),
            Extension(me.clone()),
            Path(made.id.clone()),
        )
        .await
        .unwrap();
        assert_eq!(gone, StatusCode::NO_CONTENT);

        let Json(listed) = list_projects(State(state), Extension(me)).await.unwrap();
        assert!(listed.is_empty());
    }

    /// **Absent, not refused.** A 403 and a 404 differ only in confirming the
    /// thing exists, which is itself something the asker was not meant to
    /// learn.
    #[tokio::test]
    async fn somebody_with_no_grant_gets_a_404_and_never_a_403() {
        let (state, me) = fixture().await;
        let bo = colleague(&state, "bo").await;

        let (_, Json(mine)) = create_project(
            State(state.clone()),
            Extension(me.clone()),
            Json(asked_for("Acme")),
        )
        .await
        .unwrap();

        let Json(theirs) = list_projects(State(state.clone()), Extension(bo.clone()))
            .await
            .unwrap();
        assert!(theirs.is_empty(), "it is not listed for them");

        for refusal in [
            one_project(
                State(state.clone()),
                Extension(bo.clone()),
                Path(mine.id.clone()),
            )
            .await
            .map(|_| ())
            .unwrap_err(),
            change_project(
                State(state.clone()),
                Extension(bo.clone()),
                Path(mine.id.clone()),
                Json(ProjectEdit {
                    name: "Theirs now".into(),
                    description: None,
                }),
            )
            .await
            .map(|_| ())
            .unwrap_err(),
            delete_project(State(state.clone()), Extension(bo.clone()), Path(mine.id))
                .await
                .map(|_| ())
                .unwrap_err(),
        ] {
            assert_eq!(
                refusal.code.status(),
                StatusCode::NOT_FOUND,
                "{} should be absent rather than forbidden",
                refusal.message
            );
        }
    }

    /// The duplicate-name refusal reaches the form as a 400 carrying the
    /// sentence the form puts under the field.
    #[tokio::test]
    async fn a_second_project_of_one_name_is_refused_in_words() {
        let (state, me) = fixture().await;
        let _ = create_project(
            State(state.clone()),
            Extension(me.clone()),
            Json(asked_for("Acme")),
        )
        .await
        .unwrap();

        let refusal = create_project(State(state), Extension(me), Json(asked_for("ACME")))
            .await
            .map(|_| ())
            .unwrap_err();
        assert_eq!(refusal.code.status(), StatusCode::BAD_REQUEST);
        assert_eq!(refusal.message, "You already have a project called ACME.");
    }
}
