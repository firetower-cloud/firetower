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
//! **Filing a project is not an endpoint of its own.** It is a transfer, and
//! `PUT /api/v1/directories/{id}/items` is the one place a thing changes
//! hands — a project names itself there as `FiledKind::Project` like every
//! other kind. What filing one does is move the workspaces in it to the same
//! root, so the directory grants them by their own paths; a project is never
//! what lets anybody in. `Access::transfer_in` is where that is written, once.
//!
//! Creating one *in* a directory is here, because a project is born at a root
//! rather than made and then moved: its path is its identity and names are
//! unique per root.

use super::access::{at_least, whoever};
use super::{Acting, ApiError, ApiResult, ErrorCode};
use crate::access::Level;
use crate::auth::Principal;
use crate::projects::{Missing, NewProject, Project, ProjectEdit, Refused, Root};
use crate::AppState;
use axum::{extract::Path, http::StatusCode, Extension, Json};

/// A refusal somebody can act on, rather than a 500 with a backtrace in it.
///
/// The sentences come from `projects.rs` and are what the form puts under the
/// field, so they are written there, together, rather than assembled here.
pub(super) fn wrote(e: anyhow::Error) -> ApiError {
    match e.downcast::<Refused>() {
        Ok(no) => ApiError::new(ErrorCode::InvalidRequest, no.to_string()),
        // A thing the request named that is not there, or not theirs to see —
        // the same 404 this handler already gives for a `directoryId` it
        // cannot reach, and the same words, so the two cannot drift.
        Err(e) => match e.downcast::<Missing>() {
            Ok(gone) => ApiError::not_found(gone.0),
            Err(e) => e.into(),
        },
    }
}

/// Every project this person can see.
#[utoipa::path(
    get, path = "/api/v1/projects", tag = "projects",
    responses((status = 200, body = Vec<Project>), (status = 401, body = ApiError)),
)]
pub(super) async fn list_projects(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
) -> ApiResult<Json<Vec<Project>>> {
    let me = whoever(&principal)?;
    Ok(Json(state.projects.visible(me.id.as_str()).await?))
}

/// A new project, in the asker's own space or in a directory they name.
///
/// **Writer on the destination, not admin.** Putting your own work into a
/// directory you can work in is ordinary; it is taking something *out* that
/// needs administering. The same two ends `file_items` checks, at the one
/// moment when nobody has to be told the project changed hands — because it
/// never did.
#[utoipa::path(
    post, path = "/api/v1/projects", tag = "projects",
    request_body = NewProject,
    responses((status = 201, body = Project), (status = 400, body = ApiError), (status = 404, body = ApiError)),
)]
pub(super) async fn create_project(
    Acting(state): Acting<AppState>,
    Extension(principal): Extension<Principal>,
    Json(new): Json<NewProject>,
) -> ApiResult<(StatusCode, Json<Project>)> {
    let me = whoever(&principal)?;
    let where_ = match &new.directory_id {
        None => Root::Personal(me.slug.clone()),
        Some(directory) => {
            let target = state
                .access
                .directory(directory.as_str())
                .await?
                .ok_or_else(|| ApiError::not_found("directory"))?;
            // The same end `file_items` checks, and the same way round: no
            // grant at all is absent, and a grant that is not enough is
            // refused in words, because a directory they hold *any* grant in
            // is already on their own list.
            at_least(&state, me, directory.as_str(), Level::Writer).await?;
            // By slug, because a slug is what appears in a path and what the
            // name index is unique per. The name is for the refusal.
            Root::Directory {
                slug: target.slug,
                name: target.name,
            }
        }
    };
    let id = state
        .projects
        .create(
            crate::api::access::acting_in(&principal)?,
            me.id.as_str(),
            &where_,
            &new,
        )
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
    Acting(state): Acting<AppState>,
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
    Acting(state): Acting<AppState>,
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
    Acting(state): Acting<AppState>,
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
    use crate::api::sessions;
    use crate::projects::NewProject;
    use std::sync::Arc;

    /// A database with an organisation and an administrator, and the state to
    /// call a handler with. The arrangement `api/roles.rs` uses, minus the
    /// session and the worker, neither of which a project has.
    async fn fixture() -> (AppState, Principal) {
        let (db, _admin) = crate::db::Db::open_for_test_owned().await.unwrap();
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let user = accounts
            .user_by_name(&accounts.org().await.unwrap(), "admin")
            .await
            .unwrap()
            .unwrap();
        let principal = Principal {
            subject: "admin".into(),
            via: crate::auth::Via::Session,
            user: Some(user),
            org: Some(accounts.org().await.unwrap()),
        };
        let vault = Arc::new(crate::vault::Vault::new(
            db.pool().clone(),
            crate::vault::crypto::RootKey::generate(),
        ));
        // The installation's own organisation, through `Db`'s `org::Home` — the
        // one resolution path — because the signing key is derived for one.
        let org = db.scoped().await.unwrap().org().clone();
        let names = crate::preview::Names::from_vault(&vault, &org);
        let connections = crate::providers::Connections::opened(db.pool().clone())
            .await
            .unwrap();
        let fleet = crate::fleet::Fleet::new(db.clone());
        (
            AppState {
                paywall: Default::default(),
                seats: Default::default(),
                // Off, which is every deployment that has not set the variable.
                provisioning: Default::default(),
                billing: Default::default(),
                invitations: crate::invitations::Invitations::new(db.pool().clone()),
                skills: crate::skills::Skills::new(db.pool().clone()),
                roles: crate::roles::Roles::new(db.pool().clone()),
                agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
                projects: crate::projects::Projects::new(db.pool().clone()),
                environments: crate::environments::Environments::new(db.pool().clone()),
                limits: crate::limits::Limits::new(db.pool().clone()),
                updates: crate::updates::Updates::new(db.pool().clone()),
                policy: crate::auth::Policy::open(),
                // Not read: these fixtures stand up components rather than a
                // door. The default row is what every installation has, so a
                // fixture that reached the database for it would be asserting
                // about a value it did not set.
                sign_in: crate::auth::SignIn::new(crate::auth::Policy::open(), db.pool().clone()),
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
                mail: Default::default(),
                public_url: "http://localhost:3000".into(),
                api_url: "http://localhost:4400".into(),
                machines: None,
                selling: None,
                google: None,
            },
            principal,
        )
    }

    /// Somebody who is not an administrator, and the principal to ask as them.
    async fn colleague(state: &AppState, name: &str) -> Principal {
        let org = crate::org::Org::resolved(state.db.org().await.unwrap());
        let (user, _) = state
            .accounts
            .create_user(
                &org,
                name,
                &format!("{name}@example.test"),
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();
        Principal {
            subject: name.into(),
            via: crate::auth::Via::Session,
            user: Some(user),
            org: Some(crate::org::Org::resolved(org.as_str())),
        }
    }

    fn asked_for(name: &str) -> NewProject {
        NewProject {
            name: name.into(),
            description: None,
            directory_id: None,
            environment_id: None,
        }
    }

    /// The demo line, through the handlers: make it, rename it, see the path
    /// hold, remove it.
    #[tokio::test]
    async fn a_project_is_made_renamed_and_removed_and_the_path_does_not_move() {
        let (state, me) = fixture().await;

        let (status, Json(made)) = create_project(
            Acting(state.clone()),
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
            Acting(state.clone()),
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

        let Json(listed) = list_projects(Acting(state.clone()), Extension(me.clone()))
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);

        let gone = delete_project(
            Acting(state.clone()),
            Extension(me.clone()),
            Path(made.id.clone()),
        )
        .await
        .unwrap();
        assert_eq!(gone, StatusCode::NO_CONTENT);

        let Json(listed) = list_projects(Acting(state), Extension(me)).await.unwrap();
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
            Acting(state.clone()),
            Extension(me.clone()),
            Json(asked_for("Acme")),
        )
        .await
        .unwrap();

        let Json(theirs) = list_projects(Acting(state.clone()), Extension(bo.clone()))
            .await
            .unwrap();
        assert!(theirs.is_empty(), "it is not listed for them");

        for refusal in [
            one_project(
                Acting(state.clone()),
                Extension(bo.clone()),
                Path(mine.id.clone()),
            )
            .await
            .map(|_| ())
            .unwrap_err(),
            change_project(
                Acting(state.clone()),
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
            delete_project(Acting(state.clone()), Extension(bo.clone()), Path(mine.id))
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
            Acting(state.clone()),
            Extension(me.clone()),
            Json(asked_for("Acme")),
        )
        .await
        .unwrap();

        let refusal = create_project(Acting(state), Extension(me), Json(asked_for("ACME")))
            .await
            .map(|_| ())
            .unwrap_err();
        assert_eq!(refusal.code.status(), StatusCode::BAD_REQUEST);
        assert_eq!(refusal.message, "You already have a project called ACME.");
    }

    /// A workspace with a session on it, made the way the product makes one.
    async fn a_workspace(state: &AppState, owner: &str, name: &str) -> (String, String) {
        let org = crate::org::Org::resolved(state.db.org().await.unwrap());
        let slug: String = sqlx::query_scalar("SELECT slug FROM principals WHERE id = $1")
            .bind(owner)
            .fetch_one(state.db.pool())
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO hosts (id, org_id, name, state, compute, path, created_by) \
             VALUES ('h_p', $1, 'mac', 'Online', '{}'::jsonb, $2::ltree, $3) \
             ON CONFLICT DO NOTHING",
        )
        .bind(org.as_str())
        .bind(format!("u.{slug}"))
        .bind(owner)
        .execute(state.db.pool())
        .await
        .unwrap();
        let session = ft_core::SessionId::new();
        state
            .db
            .insert_session(
                &session,
                &ft_core::HostId::from_stored("h_p"),
                owner,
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
        let workspace: String =
            sqlx::query_scalar("SELECT workspace_id FROM sessions WHERE id = $1")
                .bind(session.as_str())
                .fetch_one(state.db.pool())
                .await
                .unwrap();
        (session.as_str().to_string(), workspace)
    }

    /// Through the endpoint: in, read back on the session, and out again.
    #[tokio::test]
    async fn a_workspace_is_put_in_a_project_and_taken_out_through_the_session() {
        let (state, me) = fixture().await;
        let who = me.user.as_ref().unwrap().id.as_str().to_string();
        let (session, _) = a_workspace(&state, &who, "ledger rounding").await;
        let (_, Json(project)) = create_project(
            Acting(state.clone()),
            Extension(me.clone()),
            Json(asked_for("Acme")),
        )
        .await
        .unwrap();

        let before = state
            .db
            .session_of(&who, &ft_core::SessionId::from_stored(session.clone()))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(before.project_id, None);

        let Json(now) = sessions::set_project(
            Acting(state.clone()),
            Extension(me.clone()),
            Path(session.clone()),
            Json(sessions::SetProject {
                project_id: Some(project.id.clone()),
            }),
        )
        .await
        .unwrap();
        assert_eq!(now.project_id.as_deref(), Some(project.id.as_str()));
        // The path is the thing that must not have moved.
        assert_eq!(now.path, before.path);

        // The project now says it holds one.
        let Json(listed) = list_projects(Acting(state.clone()), Extension(me.clone()))
            .await
            .unwrap();
        assert_eq!(listed[0].workspaces, 1);

        let Json(out) = sessions::set_project(
            Acting(state.clone()),
            Extension(me.clone()),
            Path(session),
            Json(sessions::SetProject { project_id: None }),
        )
        .await
        .unwrap();
        assert_eq!(out.project_id, None);
        assert_eq!(out.path, before.path);
    }

    /// Somebody else's project is absent, not refused — the same rule every
    /// read here follows.
    #[tokio::test]
    async fn a_project_somebody_cannot_see_is_a_404_when_they_try_to_file_into_it() {
        let (state, me) = fixture().await;
        let bo = colleague(&state, "bo").await;
        let who = me.user.as_ref().unwrap().id.as_str().to_string();
        let (session, _) = a_workspace(&state, &who, "ledger rounding").await;

        // Bo's own project, which I hold nothing on.
        let (_, Json(theirs)) = create_project(
            Acting(state.clone()),
            Extension(bo.clone()),
            Json(asked_for("Theirs")),
        )
        .await
        .unwrap();

        let refusal = sessions::set_project(
            Acting(state.clone()),
            Extension(me.clone()),
            Path(session.clone()),
            Json(sessions::SetProject {
                project_id: Some(theirs.id),
            }),
        )
        .await
        .map(|_| ())
        .unwrap_err();
        assert_eq!(refusal.code.status(), StatusCode::NOT_FOUND);

        // And my workspace is just as absent to them.
        let (_, Json(mine)) = create_project(
            Acting(state.clone()),
            Extension(me.clone()),
            Json(asked_for("Mine")),
        )
        .await
        .unwrap();
        let refusal = sessions::set_project(
            Acting(state.clone()),
            Extension(bo),
            Path(session),
            Json(sessions::SetProject {
                project_id: Some(mine.id),
            }),
        )
        .await
        .map(|_| ())
        .unwrap_err();
        assert_eq!(refusal.code.status(), StatusCode::NOT_FOUND);
    }

    // ── filing one ──────────────────────────────────────────────────────

    /// A directory, and a grant on it.
    async fn a_directory(state: &AppState, who: &Principal, name: &str) -> String {
        let org = crate::org::Org::resolved(state.db.org().await.unwrap());
        let made = state
            .access
            .create_directory(
                &org,
                name,
                &who.user.as_ref().unwrap().id,
                &[crate::access::NewGrant {
                    subject_kind: crate::access::SubjectKind::Person,
                    subject_id: who.user.as_ref().unwrap().id.as_str().into(),
                    level: crate::access::Level::Admin,
                }],
            )
            .await
            .unwrap();
        made.id.as_str().to_string()
    }

    /// **`may_share` answers for a project, with no arm of its own.** It asks
    /// `path_of` and then the root, which is the same question for every kind
    /// — so a project is theirs in their own space, the directory's in a
    /// directory, and absent to everybody else.
    #[tokio::test]
    async fn may_share_answers_for_a_project_the_way_it_does_for_everything() {
        use crate::api::access::may_share;
        let (state, me) = fixture().await;
        let bo = colleague(&state, "bo").await;
        let (_, Json(mine)) = create_project(
            Acting(state.clone()),
            Extension(me.clone()),
            Json(asked_for("Acme")),
        )
        .await
        .unwrap();

        let my_user = me.user.as_ref().unwrap();
        let path = may_share(
            &state,
            my_user,
            crate::api::access::acting_in(&me).unwrap(),
            crate::access::FiledKind::Project,
            &mine.id,
        )
        .await
        .unwrap();
        assert_eq!(path.to_string(), "u/admin/acme");

        // Somebody else's own space is absent, not refused — and being an
        // administrator of the organisation is deliberately no exception to
        // a personal root.
        let refusal = may_share(
            &state,
            bo.user.as_ref().unwrap(),
            crate::api::access::acting_in(&bo).unwrap(),
            crate::access::FiledKind::Project,
            &mine.id,
        )
        .await
        .map(|_| ())
        .unwrap_err();
        assert_eq!(refusal.code.status(), StatusCode::NOT_FOUND);
    }

    /// Made in a directory, from the endpoint: `Writer` on the destination,
    /// and absent to somebody who holds nothing there.
    #[tokio::test]
    async fn a_project_can_be_made_in_a_directory_and_only_by_somebody_who_may() {
        let (state, me) = fixture().await;
        let bo = colleague(&state, "bo").await;
        let directory = a_directory(&state, &me, "Backend").await;

        let (status, Json(made)) = create_project(
            Acting(state.clone()),
            Extension(me.clone()),
            Json(NewProject {
                name: "Q4 Launch".into(),
                description: None,
                directory_id: Some(ft_core::DirectoryId::from_stored(directory.clone())),
                environment_id: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(made.path, "d/backend/q4_launch");

        // Bo holds nothing in Backend, so Backend is absent to them.
        let refusal = create_project(
            Acting(state.clone()),
            Extension(bo.clone()),
            Json(NewProject {
                name: "Theirs".into(),
                description: None,
                directory_id: Some(ft_core::DirectoryId::from_stored(directory)),
                environment_id: None,
            }),
        )
        .await
        .map(|_| ())
        .unwrap_err();
        assert_eq!(refusal.code.status(), StatusCode::NOT_FOUND);
    }

    /// **A workspace started into a project filed in a directory is born at
    /// that directory's root.**
    ///
    /// D3 requires it, so without this the start simply fails: the workspace
    /// lands in the asker's own space and the assignment refuses it for being
    /// in the wrong place — a start that fails for a reason nobody chose. The
    /// project names the directory, and the server is what works that out.
    ///
    /// Asked of `born_in` rather than of `start`, which needs a machine the
    /// fleet will answer for. This is the whole of the rule.
    #[tokio::test]
    async fn a_project_in_a_directory_says_where_a_new_workspace_is_born() {
        use crate::api::sessions::born_in;
        let (state, me) = fixture().await;
        let org = crate::api::access::acting_in(&me).unwrap().clone();
        let bo = colleague(&state, "bo").await;
        let who = me.user.as_ref().unwrap().id.as_str().to_string();
        let directory = a_directory(&state, &me, "Backend").await;

        let (_, Json(theirs)) = create_project(
            Acting(state.clone()),
            Extension(me.clone()),
            Json(NewProject {
                name: "Acme".into(),
                description: None,
                directory_id: Some(ft_core::DirectoryId::from_stored(directory.clone())),
                environment_id: None,
            }),
        )
        .await
        .unwrap();
        let (_, Json(mine)) = create_project(
            Acting(state.clone()),
            Extension(me.clone()),
            Json(asked_for("Ledger")),
        )
        .await
        .unwrap();

        let asking = |project: Option<&str>, dir: Option<&str>| {
            serde_json::from_value::<ft_core::NewSession>(serde_json::json!({
                "prompt": "do a thing",
                "projectId": project,
                "directoryId": dir,
            }))
            .unwrap()
        };

        // The project is in Backend, so that is where the workspace is born.
        assert_eq!(
            born_in(&state, &org, &who, &asking(Some(&theirs.id), None))
                .await
                .unwrap(),
            Some(directory.clone()),
        );

        // A project in the asker's own space implies nothing: that is where a
        // workspace starts anyway.
        assert_eq!(
            born_in(&state, &org, &who, &asking(Some(&mine.id), None))
                .await
                .unwrap(),
            None,
        );

        // Neither, which is the ordinary start.
        assert_eq!(
            born_in(&state, &org, &who, &asking(None, None))
                .await
                .unwrap(),
            None
        );

        // A directory named outright still wins. Naming both is answered
        // rather than resolved — the assignment says so in words if the two
        // disagree.
        assert_eq!(
            born_in(
                &state,
                &org,
                &who,
                &asking(Some(&mine.id), Some(&directory))
            )
            .await
            .unwrap(),
            Some(directory.clone()),
        );

        // A project they cannot see implies nothing, and the assignment then
        // answers it as absent rather than filing them somewhere on the
        // strength of a project they were never told exists.
        let them = bo.user.as_ref().unwrap().id.as_str().to_string();
        assert_eq!(
            born_in(&state, &org, &them, &asking(Some(&theirs.id), None))
                .await
                .unwrap(),
            None,
        );
    }

    /// The acceptance line, end to end: file a project holding three
    /// workspaces into Backend, and somebody with viewer there sees the
    /// project **and** all three — through their own paths, which is the only
    /// route a workspace has.
    #[tokio::test]
    async fn filing_a_project_into_a_directory_takes_its_workspaces_to_the_people_there() {
        let (state, me) = fixture().await;
        let ana = colleague(&state, "ana").await;
        let who = me.user.as_ref().unwrap().id.as_str().to_string();
        let directory = a_directory(&state, &me, "Backend").await;
        state
            .access
            .set_grant(
                &directory,
                crate::access::SubjectKind::Person,
                ana.user.as_ref().unwrap().id.as_str(),
                crate::access::Level::Viewer,
                &me.user.as_ref().unwrap().id,
            )
            .await
            .unwrap();

        let (_, Json(project)) = create_project(
            Acting(state.clone()),
            Extension(me.clone()),
            Json(asked_for("Acme")),
        )
        .await
        .unwrap();
        for name in ["ledger rounding", "invoice retries", "tax tables"] {
            let (session, _) = a_workspace(&state, &who, name).await;
            let _ = sessions::set_project(
                Acting(state.clone()),
                Extension(me.clone()),
                Path(session),
                Json(sessions::SetProject {
                    project_id: Some(project.id.clone()),
                }),
            )
            .await
            .unwrap();
        }

        // Before: Ana is told about nothing at all.
        assert!(
            crate::api::projects::one_project(
                Acting(state.clone()),
                Extension(ana.clone()),
                Path(project.id.clone()),
            )
            .await
            .is_err(),
            "absent until it is filed where she can reach it",
        );

        // The one place a thing changes hands, through the endpoint the rest
        // of the app files with.
        crate::api::access::file_items(
            Acting(state.clone()),
            Extension(me.clone()),
            Path(directory.clone()),
            Json(crate::api::access::Placement {
                items: vec![crate::api::access::FiledRef {
                    kind: crate::access::FiledKind::Project,
                    id: project.id.clone(),
                }],
            }),
        )
        .await
        .unwrap();

        let Json(hers) = crate::api::projects::one_project(
            Acting(state.clone()),
            Extension(ana.clone()),
            Path(project.id.clone()),
        )
        .await
        .unwrap();
        assert_eq!(hers.path, "d/backend/acme");
        assert_eq!(hers.workspaces, 3, "all three came with it");
        assert!(!hers.may_write, "at viewer, which is what she was granted");

        // And every workspace is reachable by her own grant, with its project
        // still on it — D3 holds because both ended up at the same root.
        let theirs = state
            .db
            .sessions(ana.user.as_ref().unwrap().id.as_str())
            .await
            .unwrap();
        assert_eq!(theirs.len(), 3);
        for run in &theirs {
            assert!(
                run.path.to_string().starts_with("d/backend/"),
                "{}",
                run.path
            );
            assert_eq!(run.project_id.as_deref(), Some(project.id.as_str()));
        }
    }
}
