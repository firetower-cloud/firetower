//! A hook's life: registered when a trigger is turned on, removed when it is
//! turned off, deleted or offboarded.
//!
//! The **hook** is what Firetower owns on github.com. The **trigger** is the
//! row here. Either can outlive the other wrongly, and everything in this
//! file is about the order in which that is prevented.
//!
//! ## Registration happens on activation, and that is the only seam
//!
//! Not on create. D15 says an agent may propose a trigger and only a person
//! activates it; D8 says the hook is created with the owner's token.
//! Registering at create time breaks both at once — an agent's proposal
//! would cause a write of access to github.com, on somebody else's token,
//! before any person had approved it. So the seam is
//! [`crate::api::schedules::approve_schedule`] and the resume beside it, and
//! a person's `Create and turn on` is create-then-activate through that one
//! seam: one registration path, two acts behind one button.
//!
//! A trigger that exists and has never been turned on therefore has no hook
//! and is not listening. **That is a correct resting state and carries no
//! tag**, which is the distinction the `listening_at` column exists to keep.
//!
//! ## Pausing does not remove the hook, and that is load-bearing
//!
//! **No pause touches github.com** — not a person's, not an agent's through
//! the MCP tool, not a schedule stopping itself on the streak. A paused
//! trigger keeps its registration, GitHub keeps delivering, and Firetower is
//! the one ignoring it: the receiver writes `Nothing started. This trigger
//! was paused.` against each delivery, which is exactly what the facts rail
//! promises in advance.
//!
//! Three things rest on it, and each would break if a pause were a write to
//! the host:
//!
//! * **A phone may pause and may not create** (D18), and the whole of why is
//!   that pausing writes no access of any kind. A pause that deleted a hook
//!   would be a write of access to github.com on somebody's token, so mobile
//!   could no longer do it — and the prototype calls pausing from a phone
//!   "plausibly the most valuable mobile case in the product".
//! * **`Last heard` keeps ticking while paused**, because GitHub is still
//!   delivering. A paused trigger whose hook had gone would read as dead
//!   rather than paused, which is the collapse D17 chose a timestamp over an
//!   assertion to prevent.
//! * **Resuming is free.** It is not a re-registration, so it cannot fail,
//!   and nothing about turning a trigger back on depends on GitHub being
//!   reachable at that moment.
//!
//! ## What does remove it, and why an edit is in that class
//!
//! Deleting the trigger, and offboarding its owner. Both destroy the
//! registration *record*, which is the thing that makes the hook addressable
//! at all — so the removal has to happen while the row and the credential are
//! still there.
//!
//! **An edit is in the same class, and that is not obvious.**
//! `api::schedules::update_schedule` reaches `Db::replace_triggers`, which
//! deletes the trigger rows — and `schedule_trigger_hooks.trigger_id` is
//! `on delete cascade`, so the registration goes with them. That is the
//! offboarding problem in miniature: after the edit there is no row left to
//! address the hook with, and a hook nobody can account for is the one
//! outcome this file exists to prevent. So the removal goes ahead of
//! `write_one`, for the same reason it goes ahead of the transaction.
//!
//! A pause destroys no record, which is why it is the one that does not.
//!
//! ## The secret and the hook id must never meet in a log
//!
//! `github::Registration` is where the payload URL and
//! the generated secret are assembled into one request, and the redaction is
//! on that type rather than on the discipline of this file. What is left
//! here is the other half of the same rule: nothing below logs the payload
//! URL, the secret, or Firetower's own id for the registration — which is
//! the path segment GitHub posts to, and therefore the address half.
//!
//! ## Deletion is best effort, and outside any transaction
//!
//! D9. `offboarding.md` insists its own deletion is one transaction, and a
//! call to a third party cannot be inside one. What makes that safe rather
//! than untidy is the receiver refusing hook ids it does not recognise: an
//! orphan posts forever and is answered with a generic refusal forever.
//!
//! What is *not* tolerable is a hook nobody can account for, and
//! offboarding is where that happens. `accounts::delete_user_in` deletes the
//! owner's secrets inside the transaction `api::users::offboard_user`
//! commits, and the same cascade takes their schedules and their triggers,
//! because `schedules.owner_id` is `on delete cascade`. After it commits,
//! removing the hook needs a credential **and** a registration record and
//! neither exists — so a reconciliation sweep cannot repair it by existing,
//! because there is no inventory left to sweep and no token to sweep with.
//!
//! So: [`remove_for_owner`] runs **ahead** of that transaction while the
//! token is still alive, and anything it could not remove leaves an
//! `orphaned_hooks` row, which T1 built with no foreign key to `users` and
//! none to `schedules` precisely so the cascade cannot take it.

use std::sync::Arc;

use crate::api::{ApiError, ErrorCode};
use crate::org::Org;
use crate::providers::Connection;
use crate::schedules::github::{self, Certainty, Rejection, Watching};
use crate::AppState;
use ft_core::ScheduleId;

/// An address GitHub could post to, as far as this process can tell.
///
/// **A refusal that can be made locally, and the only one.** GitHub refuses
/// `localhost` and `127.0.0.1` as payload URLs outright, so an address on
/// either can never receive a delivery and a hook created against one is a
/// row that never fires. Everything else GitHub cares about — whether the
/// name resolves from the internet, whether the certificate is signed by an
/// authority it trusts — cannot be answered from here, and GitHub is the
/// authority on all of it. That is the same fact the reachability dead end
/// exists to tell people, and it applies to the people building this too.
///
/// Read from [`AppState::api_url`], which is "where **this process**
/// answers" — configured by `FIRETOWER_PUBLIC_URL`, and the port this
/// process listens on when there is no configuration. Read once at start-up
/// into the state rather than out of the environment here, for
/// `mail::Env`'s reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reachable(String);

impl Reachable {
    /// The address, if GitHub could post to it.
    pub fn of(address: &str) -> Option<Self> {
        let address = address.trim().trim_end_matches('/');
        if !address.starts_with("http://") && !address.starts_with("https://") {
            return None;
        }
        // The house parser rather than a second one beside it. It answers
        // `host` or `host:port`, lowercased, and refuses a bare label with no
        // dot in it — which is also not a name GitHub could resolve.
        let authority = crate::providers::host_of(address)?;
        let host = authority.split(':').next().unwrap_or_default();
        let loopback = host == "localhost"
            || host.ends_with(".localhost")
            || host == "::1"
            || host == "[::1]"
            || host == "0.0.0.0"
            || host.starts_with("127.");
        match loopback {
            true => None,
            false => Some(Self(address.to_string())),
        }
    }

    /// Where GitHub posts for one registration.
    ///
    /// Built from [`crate::api::hooks::PATH`] rather than from a second copy
    /// of the same path, so a route that moves takes this with it —
    /// `a_payload_url_is_the_route_the_receiver_is_mounted_on` is what says
    /// so on the day it does not.
    fn payload_url(&self, hook: &str) -> String {
        format!(
            "{}{}",
            self.0,
            crate::api::hooks::PATH.replace("{hook}", hook)
        )
    }
}

/// Every sentence a person reads when a hook is registered or removed.
///
/// **All of them are from `docs/triggers/pass-one-copy.tsv`, verbatim**, with
/// that sheet's own id beside each. One module rather than one per call site,
/// so the set can be reviewed and replaced together.
///
/// **The sheet gives two of each and these are the trigger page's**, which
/// are the ones true of this route. The create sheet's variants carry a
/// further sentence — `Nothing was created.` — and the server cannot say it:
/// `Create and turn on` is create-then-activate, so by the time this refuses,
/// a draft schedule exists. Making that sentence true means discarding the
/// draft, which only the client that made it can do, so `trg-err-signin`,
/// `trg-err-admin` and `trg-err-hooklimit` belong to T6 and are not here.
///
/// Nothing here is composed from anything GitHub said. See
/// [`github::Rejection`] for why a host's own words, which are the useful
/// answer when a pull request is refused, are the wrong thing to build a
/// sentence out of here.
pub mod words {
    /// `trg-err-signin-page`.
    pub const SIGNED_OUT: &str = "GitHub no longer accepts your sign-in.";

    /// `trg-dead-head`. The headline of the reachability dead end, which is
    /// met before anything is configured — so reaching it here is somebody
    /// turning a trigger on through the API on a Firetower GitHub cannot
    /// post to, and the dead end's longer lines are the screen's.
    pub const UNREACHABLE: &str = "GitHub cannot reach this Firetower.";

    /// `trg-err-nogithub`. The sheet writes no trigger-page variant of this
    /// one, so it is the sheet's string and the last sentence is true of the
    /// turn-on either way: nothing was created on GitHub.
    pub const NO_ANSWER: &str = "GitHub did not answer. Nothing was created.";

    /// `sch-err-write`. GitHub took the hook and Firetower could not record
    /// it, which is why the hook is removed again before this is answered.
    pub const CANNOT_WRITE: &str = "Firetower could not write that down.";

    /// **Not in the copy sheet**, and written here. The sheet covers the
    /// triggers screens; this is an API refusal on the destructive paths —
    /// a delete, an edit, an offboarding — and follows the cron validator's
    /// refusals rather than the sheet.
    ///
    /// It is the one failure on those paths that stops them. A hook left on
    /// github.com is tolerable and the receiver makes it harmless; a hook
    /// left there with *no record of it* is not, because after the write that
    /// follows there is nothing left to address it with. So the sentence says
    /// what happened, that nothing was changed, and that pressing the button
    /// again is what may still account for it.
    pub const NOT_ACCOUNTED_FOR: &str =
        "Firetower could not remove a hook from GitHub, and could not record that it is still \
         there. Nothing was changed. Try again.";

    /// `trg-err-admin-page`. Unguessable from outside: pushing to a
    /// repository does not let you hook it.
    pub fn not_an_admin(repo: &str) -> String {
        format!("GitHub needs admin on {repo} to create a hook, and you do not have it.")
    }

    /// `trg-err-hooklimit-page`. The one sentence in the feature that sends
    /// somebody to github.com, because Firetower cannot delete a hook it
    /// does not own.
    pub fn at_the_ceiling(repo: &str) -> String {
        format!(
            "{repo} is at GitHub's limit of 20 hooks for this event. Delete one on GitHub, or \
             choose another repository."
        )
    }

    /// `trg-err-norepo`. GitHub answers 404 for a repository that is gone and
    /// for one this token may not see, which is why the repository is read
    /// before this is chosen over `trg-err-admin-page`.
    pub fn no_repository(repo: &str) -> String {
        format!("{repo} no longer exists on GitHub.")
    }

    /// `trg-err-signin`. **The create sheet's variant**, and the server can
    /// say it here where it could not on the turn-on path: this refusal
    /// happens before `insert_schedule`, so nothing has been created and the
    /// second sentence is true. The two other create-sheet variants —
    /// `trg-err-admin` and `trg-err-hooklimit` — arise from the hook creation
    /// that follows a create, where a draft does exist, so making their
    /// sentence true means discarding it and only the client that made it can
    /// do that.
    pub const SIGNED_OUT_CREATING: &str =
        "GitHub no longer accepts your sign-in. Nothing was created.";
}

/// Why an `orphaned_hooks` row exists.
///
/// Not what it holds. No check constraint on the column, for
/// `schedule_runs.source`'s reason: the reconciliation sweep is a later
/// ticket and may find a third way a hook is orphaned.
pub mod orphaned {
    /// A best-effort removal GitHub would not take, with the trigger's owner
    /// still here. The recoverable one: the token still exists, so a sweep
    /// can try again.
    pub const DELETE_FAILED: &str = "delete_failed";
    /// The removal failed on the way out of an offboarding, so the
    /// credential went with the transaction. **Removable only by another
    /// repository administrator, by hand, on github.com.**
    pub const OWNER_OFFBOARDED: &str = "owner_offboarded";
}

/// What a request asked to watch, as a config that can be written down.
///
/// **The one call to the host on the create path, and it is a read.** The
/// config stores GitHub's numeric id because that is what a hook is addressed
/// by and what a rename does not change, and a person picks a repository by
/// its name — so somebody has to ask, once, while the name is still what was
/// meant. Nothing is registered here: registration is the turn-on, which is
/// the only seam, and an agent's proposal must not cause a write of access to
/// github.com before a person has approved it.
///
/// The branch and the event go through [`Watching::read`] rather than being
/// trusted from the request, so there is one validator for a config whoever
/// wrote it — a person's sheet, an agent's proposal, or a row read back.
pub async fn watching(
    state: &AppState,
    org: &Org,
    owner: &str,
    asked: &crate::api::schedules::NewGithubTrigger,
) -> Result<Watching, ApiError> {
    let Some((conn, token)) = credential(state, org, owner).await else {
        return Err(ApiError::new(
            ErrorCode::ProviderNotConnected,
            words::SIGNED_OUT_CREATING,
        ));
    };

    let repo = github::repository_identified(&conn, &token, asked.repo.trim())
        .await
        .map_err(|rejection| refusal(rejection, asked.repo.trim()))?;

    // **Through the validator, not around it.** A base branch reaches a
    // sentence a person reads — `Nothing started. It merged into develop, not
    // main.` — so it is held to a git ref's shape by the same function that
    // checks a stored config, and the name GitHub answered is held to
    // `owner/name` by the same function that checks what a person typed.
    let config = serde_json::json!({
        "repo": { "id": repo.id, "name": repo.name },
        "event": match asked.event {
            ft_core::schedule::TriggerEvent::PullRequestMerged =>
                github::Event::PullRequestMerged.stored(),
        },
        "base": asked.base.as_deref().map(str::trim).filter(|b| !b.is_empty()),
    });
    Watching::read(&config).map_err(|refused| ApiError::new(ErrorCode::InvalidRequest, refused.0))
}

/// Whether the host still has the hook this schedule's trigger is registered
/// with.
///
/// **One cheap call, and it asks *is my hook alive* rather than *what
/// happened*** — which is why it is not the polling the transport decision
/// rejected. Nothing periodic calls it in pass one, so this is reached only
/// when somebody presses `Check again`.
///
/// Reads and writes nothing here. See
/// [`crate::api::schedules::check_hook`] for why a hook the host does not
/// have is not forgotten, and why `listening_at` is not touched.
pub async fn still_registered(
    state: &AppState,
    org: &Org,
    schedule: &crate::db::ScheduleRow,
) -> Result<bool, ApiError> {
    let Some(registered) = state
        .db
        .hooks_of_schedule(&schedule.id)
        .await?
        .into_iter()
        .next()
    else {
        // No registration, so there is nothing for a host to have. A trigger
        // that has never been turned on is the ordinary way here.
        return Ok(false);
    };

    let Some((conn, token)) = credential(state, org, &schedule.owner_id).await else {
        return Err(ApiError::new(
            ErrorCode::ProviderNotConnected,
            words::SIGNED_OUT,
        ));
    };

    // **By the configured id, and the name it answers.** GitHub's hook API is
    // addressed by `owner/name` with no by-id form, so a check that trusted
    // the stored name would stop working the day somebody renamed the
    // repository — the exact event the id was chosen to survive.
    let Some(watching) = Watching::of(&registered.config) else {
        return Err(ApiError::new(ErrorCode::Internal, words::CANNOT_WRITE));
    };
    let slug = github::repository_named(&conn, &token, watching.repo.id)
        .await
        .map_err(|rejection| refusal(rejection, &watching.repo.name))?;

    github::hook_exists(&conn, &token, &slug, registered.host_hook_id)
        .await
        .map_err(|rejection| refusal(rejection, &slug))
}

/// Register a hook for every GitHub trigger on this schedule that has none.
///
/// **Before the schedule is marked active**, which is what makes a refusal
/// leave things as they were: a hook GitHub would not create produces no
/// listening trigger, and prototype section 10 is explicit that "GitHub
/// refused to create the hook" and "GitHub created it and never used it" are
/// different states.
///
/// A trigger that already has a registration is stepped over rather than
/// re-registered: two live hooks on one trigger is two deliveries for one
/// merge. `schedule_trigger_hooks.trigger_id` is `unique` for the same
/// reason, so this is the cheap half of a rule the schema also holds.
pub async fn register_for(
    state: &AppState,
    org: &Org,
    schedule: &crate::db::ScheduleRow,
) -> Result<(), ApiError> {
    let triggers = state.db.triggers_of(&schedule.id).await?;
    let already: Vec<String> = state
        .db
        .hooks_of_schedule(&schedule.id)
        .await?
        .into_iter()
        .map(|r| r.trigger_id.as_str().to_string())
        .collect();

    for trigger in triggers {
        // A kind this build does not have is stepped over with a log line
        // rather than refused, for `providers.rs`'s reason. A cron is stepped
        // over because it has nothing on a host.
        if crate::schedules::kind_of(&trigger.kind) != Some(ft_core::schedule::TriggerKind::Github)
        {
            continue;
        }
        if already.contains(&trigger.id.as_str().to_string()) {
            continue;
        }
        let Some(watching) = Watching::of(&trigger.config) else {
            tracing::warn!(
                trigger = %trigger.id,
                "a GitHub trigger this build cannot read its config for was not registered"
            );
            continue;
        };
        register_one(state, org, schedule, &trigger.id, &watching).await?;
    }
    Ok(())
}

/// One hook, in the order the steps have to happen in.
async fn register_one(
    state: &AppState,
    org: &Org,
    schedule: &crate::db::ScheduleRow,
    trigger: &ft_core::TriggerId,
    watching: &Watching,
) -> Result<(), ApiError> {
    let Some(at) = Reachable::of(&state.api_url) else {
        return Err(ApiError::new(ErrorCode::InvalidRequest, words::UNREACHABLE));
    };

    let Some((conn, token)) = credential(state, org, &schedule.owner_id).await else {
        return Err(ApiError::new(
            ErrorCode::ProviderNotConnected,
            words::SIGNED_OUT,
        ));
    };

    // **The repository, by the id the config carries**, which is what tells a
    // repository that is gone apart from one this token may not administer.
    // The name it answers is the one every request and every sentence below
    // uses; the stored name is for a screen and is not an identity.
    let slug = match github::repository_named(&conn, &token, watching.repo.id).await {
        Ok(slug) => slug,
        Err(rejection) => return Err(refusal(rejection, &watching.repo.name)),
    };

    // Firetower's own id for the registration, minted here because it is the
    // payload URL's path segment and so has to exist before the request that
    // carries it. Unguessable, and never logged.
    let hook = format!("hk_{}", ulid::Ulid::new().to_string().to_lowercase());
    let secret = mint_secret();

    // **Sealed before the hook exists, and that ordering is the whole of
    // it.** GitHub sends a `ping` the moment a hook is created, and the
    // receiver needs this secret to verify it — so sealing afterwards would
    // race GitHub's own doorbell and lose, leaving a hook that is listening
    // and a trigger that will never be able to say so.
    let key = crate::vault::Key::of(org, crate::vault::HOOK, &hook, &schedule.owner_id);
    if state
        .vault
        .put(key, &secret, "registering a hook on GitHub")
        .await
        .is_err()
    {
        return Err(ApiError::new(ErrorCode::Internal, words::CANNOT_WRITE));
    }

    let host_hook_id = match github::create_hook(
        &conn,
        &token,
        &slug,
        watching.event,
        &at.payload_url(&hook),
        &secret,
    )
    .await
    {
        Ok(id) => id,
        Err(rejection) => {
            // The secret opens nothing now, and keeping it would leave a
            // row in somebody's own drawer for a hook that does not
            // exist.
            forget_secret(state, org, &hook, &schedule.owner_id).await;
            return Err(refusal(rejection, &slug));
        }
    };
    drop(secret);

    // **The row last, and the window it leaves is named rather than
    // hidden.** GitHub has already been told to create the hook, so its
    // `ping` is on its way while this statement runs: a delivery that
    // arrives before the row does finds no binding and is refused, and the
    // trigger reads `Not listening.` until somebody presses `Check again`.
    // One local insert against a fresh connection from the internet is not a
    // race this loses in practice, and it is not one that can be closed —
    // the registration cannot be in a transaction with a call to a third
    // party, which is D9 in the small.
    if state
        .db
        // **Bound here, not re-derived later.** Which GitHub this went to is
        // a fact about the registration, and resolving it again from the
        // owner's authorizations is a different question with a different
        // answer the day somebody connects a second host or signs out of the
        // first. `20261216120000_a_hook_remembers_its_host.sql` carries the
        // three things that go wrong.
        .register_hook(&hook, trigger, host_hook_id, &conn.id)
        .await
        .is_err()
    {
        // GitHub took it and Firetower cannot record it, so the hook is
        // removed again rather than left as one nothing here knows about.
        // The same best-effort rules apply, including the tombstone.
        let orphan = crate::db::Orphan {
            org_id: org.as_str().to_string(),
            owned_by: whose(state, &schedule.owner_id).await,
            hook_id: host_hook_id,
            repo_id: watching.repo.id,
            repo_name: slug.clone(),
            host: Some(conn.base_url.clone()),
            reason: orphaned::DELETE_FAILED.to_string(),
        };
        let removed =
            github::delete_hook(&conn, &token, &slug, host_hook_id, Certainty::Bound).await;
        let accounted = match removed {
            Ok(()) => Ok(()),
            Err(_) => tombstone(state, orphan).await,
        };
        forget_secret(state, org, &hook, &schedule.owner_id).await;
        return Err(match accounted {
            Ok(()) => ApiError::new(ErrorCode::Internal, words::CANNOT_WRITE),
            // Neither removed nor written down, which is the one outcome this
            // file exists to prevent. A different sentence, because the way
            // through is different: pressing the button again is what may
            // still account for it.
            Err(outstanding) => outstanding,
        });
    }

    Ok(())
}

/// Which sentence a rejection is.
///
/// The repository's name is interpolated and nothing else is. It is
/// `owner/name` — validated by [`github::repository_path`], on write for the
/// config and on read for GitHub's own answer — so it cannot carry prose, a
/// newline or a second path segment.
fn refusal(rejection: Rejection, repo: &str) -> ApiError {
    match rejection {
        Rejection::SignedOut => ApiError::new(ErrorCode::ProviderNotConnected, words::SIGNED_OUT),
        Rejection::RepositoryGone => ApiError::new(ErrorCode::NotFound, words::no_repository(repo)),
        Rejection::NotAnAdmin => {
            ApiError::new(ErrorCode::RepoAccessDenied, words::not_an_admin(repo))
        }
        Rejection::AtTheCeiling => {
            ApiError::new(ErrorCode::HookLimitReached, words::at_the_ceiling(repo))
        }
        Rejection::NoAnswer => ApiError::new(ErrorCode::ActionFailed, words::NO_ANSWER),
    }
}

/// Remove every hook on one schedule. **Best effort, outside any
/// transaction**, with a tombstone for anything the host would not take.
///
/// Called before the thing that makes the registration unreachable — the
/// delete that cascades the row away, or the edit that replaces the triggers
/// — because afterwards there is nothing left to address the hook with.
///
/// **Not from a pause**, which destroys no record and must write nothing to
/// github.com. See the module header for the three things that rest on it.
/// **Best effort is about the host, never about the record.** A call to
/// github.com may fail and the caller carries on; a tombstone that cannot be
/// written stops the caller, because after the delete there is no row left to
/// address the hook with and no later chance to account for it. An inventory
/// that cannot be *read* stops it for the same reason — a removal that skipped
/// the hooks it could not see would report success over them.
pub async fn remove_for_schedule(
    state: &AppState,
    org: &Org,
    schedule: &ScheduleId,
) -> Result<(), ApiError> {
    let registered = state.db.hooks_of_schedule(schedule).await.map_err(|e| {
        tracing::error!("could not read the hooks on a schedule: {e:#}");
        ApiError::new(ErrorCode::ActionFailed, words::NOT_ACCOUNTED_FOR)
    })?;
    for row in registered {
        remove_one(state, org, &row, orphaned::DELETE_FAILED).await?;
    }
    Ok(())
}

/// Remove every hook one person owns, **ahead of the transaction that
/// destroys the credential and the record together**.
///
/// The one place the tombstone is not merely tidy: after that transaction
/// commits there is no token and no registration row, so a hook left here is
/// removable only by another repository administrator, by hand, on
/// github.com. See the module header.
pub async fn remove_for_owner(state: &AppState, org: &Org, owner: &str) -> Result<(), ApiError> {
    let registered = state.db.hooks_of_owner(owner).await.map_err(|e| {
        tracing::error!("could not read somebody's hooks before offboarding them: {e:#}");
        ApiError::new(ErrorCode::ActionFailed, words::NOT_ACCOUNTED_FOR)
    })?;
    for row in registered {
        remove_one(state, org, &row, orphaned::OWNER_OFFBOARDED).await?;
    }
    Ok(())
}

/// One hook, off the host and out of the vault.
///
/// **The row and the secret go whether or not GitHub took the removal**, and
/// that is deliberate. A registration kept here is a hook id the receiver
/// still recognises, and recognising one is what makes it act on a delivery;
/// what keeps an orphan harmless is being answered with the same generic
/// refusal as any other unknown hook. The tombstone is what makes it
/// accountable.
async fn remove_one(
    state: &AppState,
    org: &Org,
    row: &crate::db::Registered,
    reason: &str,
) -> Result<(), ApiError> {
    let watching = Watching::of(&row.config);

    // **The host the registration recorded**, so the delete is addressed at
    // the GitHub the hook is actually on. A null `connection_id` is a row
    // from before that was recorded, and then this is a guess — which is not
    // the same thing and must not be treated as one, because of what a 404
    // means below.
    let on = match &row.connection_id {
        Some(id) => state
            .connections
            .get(id)
            .await
            .map(|c| (c, Certainty::Bound)),
        None => signed_in_github(state, org, &row.owner_id)
            .await
            .map(|c| (c, Certainty::Guessed)),
    };
    let token = match &on {
        Some((conn, _)) => {
            crate::api::git_token(
                state,
                org,
                conn,
                &row.owner_id,
                "removing a hook from GitHub",
            )
            .await
        }
        None => None,
    };

    // The repository's current name, for the same reason registration reads
    // it: GitHub's hook API is addressed by `owner/name` and the config's id
    // is what survives a rename. The stored name is the fallback here rather
    // than a refusal — a removal that could be attempted with a name that is
    // probably right is worth attempting.
    let removed = match (&on, &token, &watching) {
        (Some((conn, certainty)), Some(token), Some(watching)) => {
            let slug = github::repository_named(conn, token, watching.repo.id)
                .await
                .unwrap_or_else(|_| watching.repo.name.clone());
            github::delete_hook(conn, token, &slug, row.host_hook_id, *certainty).await
        }
        // No host, no token, or a config this build cannot read. Either way
        // there is nothing to make the call with, which is the same outcome
        // as a call the host refused.
        _ => Err(anyhow::anyhow!(
            "no GitHub authorization, no recorded host, or no readable configuration"
        )),
    };

    if let Err(e) = removed {
        // No hook id and no repository in the line. What this says is that
        // one is outstanding and where to read about it.
        tracing::warn!(
            trigger = %row.trigger_id,
            "a hook could not be removed from GitHub; writing a tombstone: {e:#}"
        );
        // **No `watching`, no tombstone, and no deletion either.** A row this
        // build cannot read the config of has a hook id and nowhere to say it
        // is outstanding, which is the state the tombstone exists to make
        // impossible — so the caller is stopped rather than proceeding over
        // it.
        let Some(watching) = &watching else {
            return Err(ApiError::new(
                ErrorCode::ActionFailed,
                words::NOT_ACCOUNTED_FOR,
            ));
        };
        tombstone(
            state,
            crate::db::Orphan {
                org_id: row.org_id.clone(),
                owned_by: whose(state, &row.owner_id).await,
                hook_id: row.host_hook_id,
                repo_id: watching.repo.id,
                repo_name: watching.repo.name.clone(),
                host: on.as_ref().map(|(conn, _)| conn.base_url.clone()),
                reason: reason.to_string(),
            },
        )
        .await?;
    }

    forget_secret(state, org, &row.hook, &row.owner_id).await;
    if let Err(e) = state.db.forget_hook(&row.hook).await {
        tracing::error!(trigger = %row.trigger_id, "could not forget a registration: {e:#}");
    }
    Ok(())
}

/// Write the tombstone, and **stop the caller if it cannot be written**.
///
/// This used to log and return, which defeated the whole of what the row is
/// for: after the delete there is no registration left to address the hook
/// with, and after an offboarding there is no credential either — so a hook
/// with no tombstone is removable only by another repository administrator,
/// by hand, on github.com. Carrying on past a failed insert is choosing that
/// outcome silently.
///
/// Still loud as well as fatal, because the caller's refusal reaches a person
/// and this line reaches whoever is reading the logs about why.
async fn tombstone(state: &AppState, orphan: crate::db::Orphan) -> Result<(), ApiError> {
    let id = format!("oh_{}", ulid::Ulid::new().to_string().to_lowercase());
    state.db.orphan_hook(&id, &orphan).await.map_err(|e| {
        tracing::error!(
            repo = %orphan.repo_name,
            "a hook is outstanding on GitHub and the tombstone could not be written: {e:#}"
        );
        ApiError::new(ErrorCode::ActionFailed, words::NOT_ACCOUNTED_FOR)
    })
}

/// Forget a hook's secret. Best effort, and a failure is not worth stopping
/// a removal for: the secret verifies deliveries to a hook that is gone.
async fn forget_secret(state: &AppState, org: &Org, hook: &str, owner: &str) {
    let key = crate::vault::Key::of(org, crate::vault::HOOK, hook, owner);
    if let Err(e) = state.vault.forget(key, "removing a hook from GitHub").await {
        tracing::warn!("could not forget a hook's secret: {e:#}");
    }
}

/// The GitHub this person is signed in to.
///
/// **One Firetower can hold two GitHubs** — github.com and an Enterprise
/// Server — and a trigger's config says which repository but not which host,
/// so the answer is the first `github` connection the owner holds an
/// authorization for. The same heuristic `api::connection_for_remote` uses
/// when a remote matches more than one connection, and for the same reason: a
/// connection nobody has authorized is a credential that opens nothing.
///
/// **`holds` rather than a read**, so choosing among hosts does not decrypt
/// anything. The read happens once, in [`credential`], on the one that won.
pub(crate) async fn signed_in_github(
    state: &AppState,
    org: &Org,
    owner: &str,
) -> Option<Arc<Connection>> {
    for conn in state.connections.all().await.iter() {
        if conn.kind.id != "github" {
            continue;
        }
        let key = crate::vault::Key::of(org, crate::vault::GIT, &conn.id, owner);
        if state.vault.holds(key).await.unwrap_or(false) {
            return Some(conn.clone());
        }
    }
    None
}

/// The same connection, with the owner's working token.
async fn credential(
    state: &AppState,
    org: &Org,
    owner: &str,
) -> Option<(Arc<Connection>, zeroize::Zeroizing<String>)> {
    let conn = signed_in_github(state, org, owner).await?;
    let token =
        crate::api::git_token(state, org, &conn, owner, "registering a hook on GitHub").await?;
    Some((conn, token))
}

/// A secret of this hook's own.
///
/// **Independent of every other, so losing one costs one hook.** 32 bytes
/// from the CSPRNG the vault seals with, as hex: GitHub signs the body with
/// it as an HMAC key, so what matters is the entropy and not the alphabet.
fn mint_secret() -> zeroize::Zeroizing<String> {
    use chacha20poly1305::aead::rand_core::RngCore;

    let mut raw = [0u8; 32];
    chacha20poly1305::aead::OsRng.fill_bytes(&mut raw);
    zeroize::Zeroizing::new(raw.iter().map(|b| format!("{b:02x}")).collect())
}

/// The owner in words, for a tombstone a person reads.
///
/// Their username rather than their id, because after an offboarding the id
/// is a key into a row that no longer exists.
async fn whose(state: &AppState, owner: &str) -> String {
    state
        .accounts
        .user_by_id(&ft_core::UserId::from_stored(owner.to_string()))
        .await
        .ok()
        .flatten()
        .map(|u| u.username)
        .unwrap_or_else(|| owner.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **GitHub refuses `localhost` and `127.0.0.1` outright**, so a hook
    /// created against either is a row that never fires. This is the one
    /// refusal that can be made without asking GitHub, and the test is here
    /// because the default in a laptop install is exactly the address that
    /// has to be refused.
    #[test]
    fn github_cannot_post_to_a_loopback_address() {
        for address in [
            "http://localhost:4400",
            "https://localhost",
            "http://127.0.0.1:4400",
            "http://127.1.2.3",
            "https://firetower.localhost",
            "http://0.0.0.0:4400",
        ] {
            assert!(
                Reachable::of(address).is_none(),
                "{address} is an address GitHub will not post to"
            );
        }
    }

    /// And an address it could, including the shapes a real deployment has.
    #[test]
    fn a_public_address_is_reachable() {
        assert_eq!(
            Reachable::of("https://ft.acme.com/").map(|r| r.0),
            Some("https://ft.acme.com".to_string()),
            "a trailing slash is not part of the address"
        );
        assert!(Reachable::of("https://ft-e1.tail9c2b.ts.net").is_some());
        assert!(Reachable::of("http://ft.acme.com:8099").is_some());
        // Not an address at all, and a bare label with no dot in it is not a
        // name GitHub could resolve either.
        assert!(Reachable::of("").is_none());
        assert!(Reachable::of("ft.acme.com").is_none(), "no scheme");
        assert!(Reachable::of("https://firetower").is_none());
    }

    /// **The payload URL is the route the receiver is mounted on.**
    ///
    /// Two copies of one path is how a hook ends up pointing at a route that
    /// has moved, and the failure is silent: GitHub posts forever to an
    /// address that answers 404, and the trigger reads `Not listening.` with
    /// nothing anywhere saying why.
    #[test]
    fn a_payload_url_is_the_route_the_receiver_is_mounted_on() {
        let at = Reachable::of("https://ft.acme.com").unwrap();
        assert_eq!(
            at.payload_url("hk_01jx"),
            "https://ft.acme.com/hooks/github/hk_01jx"
        );
        assert!(
            !at.payload_url("hk_01jx").contains('{'),
            "the placeholder in `api::hooks::PATH` was not substituted, so the \
             address GitHub is given is a literal `{{hook}}`"
        );
    }

    /// A secret is this hook's and no other's.
    #[test]
    fn a_secret_is_generated_per_hook() {
        let one = mint_secret();
        let two = mint_secret();
        assert_ne!(*one, *two);
        assert_eq!(one.len(), 64, "32 bytes as hex");
    }

    /// **Every string a person reads here is in the copy sheet**, asserted
    /// against the file rather than reviewed against it. `grep -F` is what
    /// the other tickets in this pass did by hand; this is the same check
    /// that cannot be forgotten.
    #[test]
    fn every_sentence_is_in_the_copy_sheet() {
        use crate::schedules::github::copy_sheet;
        let repo = "firetower-cloud/firetower";
        for said in [
            words::SIGNED_OUT.to_string(),
            words::UNREACHABLE.to_string(),
            words::NO_ANSWER.to_string(),
            words::CANNOT_WRITE.to_string(),
            words::not_an_admin(repo),
            words::at_the_ceiling(repo),
            words::no_repository("firetower-cloud/ft-worker"),
        ] {
            assert!(
                copy_sheet::ships(&said),
                "{said:?} is not in the live table of \
                 docs/triggers/pass-one-copy.tsv, so it is invented copy"
            );
        }
    }
}
