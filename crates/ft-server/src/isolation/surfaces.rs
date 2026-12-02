//! **The one place a table is added.**
//!
//! One block per surface. Each says what it plants in the organisation next
//! door, how many rows that has to leave behind, and what organisation A is
//! then refused. The macro below turns each into its own `#[tokio::test]`,
//! adds the planting to the shared fixture and adds the row counts to the
//! fixture audit — so a new surface is one edit here and nothing anywhere
//! else.
//!
//! Two rules for anything written below.
//!
//! 1. **Every assertion is a negative one.** `w.nothing`, `w.none_of_theirs`,
//!    `w.refused`, `w.denied`, `w.differs`. There is deliberately no positive
//!    counterpart: "A reads its own row" passes on a build where A reads
//!    everybody's.
//! 2. **Give the organisation next door something this one does not have.**
//!    An assertion aimed only at a colliding name can pass by luck when the
//!    filter is removed — two rows match, and which one Postgres hands back
//!    is the planner's choice. So most blocks plant a *second* thing that
//!    exists only next door: with the filter gone that one is returned every
//!    time, and the test fails every time.

use super::*;
use crate::access::Level;
use ft_core::{Agent, AgentMode, ArtifactId, HostId, WorkspaceSize};

/// Declare a surface: what it plants, what that must leave behind, and what
/// organisation A is refused.
///
/// Expands to a module per surface holding one test, plus the two registries
/// the fixture reads — [`plant_everything`] and [`EVERY_ROW`]. Blocks plant
/// in the order they are declared, so a surface may rely on anything above
/// it.
macro_rules! surfaces {
    ($(
        $(#[$about:meta])*
        $surface:ident {
            plants($plant_world:ident) $plants:block
            rows { $($table:literal => $least:expr),* $(,)? }
            refuses($ask_world:ident) $refuses:block
        }
    )*) => {
        $(
            $(#[$about])*
            mod $surface {
                #[allow(unused_imports)]
                use super::*;

                /// What this surface puts in the organisation next door, and
                /// in this one where a collision is the point.
                pub(super) async fn plants($plant_world: &mut World) $plants

                /// How many rows the organisation next door must hold in
                /// each of these tables.
                ///
                /// Counted once, unscoped, after **every** surface has
                /// planted and before any assertion runs — so a count here
                /// is of the whole fixture rather than of this block alone,
                /// and a table two surfaces both write is checked twice at
                /// whichever floor each of them claims. See [`World::audit`].
                pub(super) const ROWS: &[(&str, i64)] = &[$(($table, $least)),*];

                /// Organisation A, reaching for organisation B's.
                #[tokio::test]
                async fn nothing_of_the_organisation_next_door() {
                    let $ask_world = World::built().await;
                    $refuses
                    // Raised together rather than one at a time: when a
                    // shared predicate is wrong, one run should name every
                    // query it reaches.
                    $ask_world.finish();
                }
            }
        )*

        /// Everything every surface plants, in declaration order.
        pub(super) async fn plant_everything(world: &mut World) {
            $( $surface::plants(world).await; )*
        }

        /// Every row every surface claims to have planted.
        pub(super) const EVERY_ROW: &[&[(&str, i64)]] = &[$( $surface::ROWS ),*];

        /// What this suite covers, by name.
        ///
        /// Read by `coverage::the_suite_covers_what_it_says_it_does`, which
        /// is the only thing standing between the list in the pull request
        /// and the list that actually runs.
        pub(super) const COVERED: &[&str] = &[$( stringify!($surface) ),*];
    };
}

surfaces! {

// ── people ────────────────────────────────────────────────────────────

/// `users` — two `admin` accounts, two `deputy` accounts, and one account
/// that exists only next door.
///
/// The deputies are the reason this block is shaped the way it is. Every
/// by-id write below is aimed at a *member* of an organisation that has an
/// administrator besides them, because `set_role`, `set_disabled` and
/// `delete_user` all refuse to touch the last administrator — so a write
/// aimed at B's only admin is refused with or without the organisation
/// filter, and the suite would stay green on a build with the filter deleted.
/// That is the exact failure this programme hit the night before this ticket.
users {
    plants(w) {
        // This organisation's second account, so that B's `deputy` has a
        // name this organisation also uses.
        let (deputy, _) = w.accounts
            .create_user(&w.a.org_id, DEPUTY, "deputy@here.test", "member")
            .await
            .expect("a second account here");
        w.a.plant("deputy", deputy.id.as_str());

        // Next door: the same two names, and one nobody here has.
        let (admin, _) = w.accounts
            .create_user(&w.b.org_id, ADMIN, "admin@next-door.test", "admin")
            .await
            .expect("an administrator next door");
        w.b.plant("admin", admin.id.as_str());

        let (deputy, password) = w.accounts
            .create_user(&w.b.org_id, DEPUTY, "deputy@next-door.test", "member")
            .await
            .expect("a member next door");
        w.b.plant("deputy", deputy.id.as_str());
        w.b.plant("deputy-password", password);

        let (solo, password) = w.accounts
            .create_user(&w.b.org_id, SOLO, "solo@next-door.test", "member")
            .await
            .expect("somebody only next door has");
        w.b.plant("solo", solo.id.as_str());
        w.b.plant("solo-password", password);

        // The collision is the premise, so it is checked rather than
        // assumed: a slug is what every path of theirs is built from, and
        // `filed_where` matches on the path alone.
        assert_eq!(
            w.access.personal_root(w.a.id("admin")).await.unwrap(),
            w.access.personal_root(w.b.id("admin")).await.unwrap(),
            "the two organisations' administrators must slug the same, or \
             nothing below is testing a collision"
        );
    }

    rows { "users" => 3, "principals" => 4 }

    refuses(w) {
        // **The sign-in paths.** Without the filter a header naming `admin`
        // resolves to whichever `admin` the planner returns first, which is
        // somebody signing in to a tenant they have no account in.
        w.none_of_theirs(
            "accounts::user_by_name — the colliding name",
            w.accounts.user_by_name(&w.a.org, ADMIN).await
                .map(|found| found.into_iter().map(|u| u.id.as_str().to_string())),
            &[w.b.id("admin")],
        );
        // And the one that bites every time rather than when the planner
        // feels like it: a username only the organisation next door has.
        w.nothing(
            "accounts::user_by_name — a name only the organisation next door has",
            w.accounts.user_by_name(&w.a.org, SOLO).await,
        );
        w.nothing(
            "accounts::authenticate — somebody else's account and their real password",
            w.accounts
                .authenticate(&w.a.org, SOLO, w.b.id("solo-password"))
                .await,
        );
        w.nothing(
            "accounts::authenticate — the colliding name, next door's password",
            w.accounts
                .authenticate(&w.a.org, DEPUTY, w.b.id("deputy-password"))
                .await,
        );

        // **The seven writes keyed by a user id.** An id is unguessable, so
        // none of these is exploitable today; an id that leaks in a log, a
        // screenshot or a support ticket must still not be enough on its own.
        let theirs = w.b.deputy();
        w.refused(
            "accounts::set_email",
            w.accounts.set_email(&w.a.org, &theirs, "taken@here.test").await,
        );
        w.refused(
            "accounts::set_role",
            w.accounts.set_role(&w.a.org, &theirs, "admin").await,
        );
        w.refused(
            "accounts::set_disabled",
            w.accounts.set_disabled(&w.a.org, &theirs, true).await,
        );
        w.refused(
            "accounts::reset_password",
            w.accounts.reset_password(&w.a.org, &theirs).await,
        );
        w.refused(
            "accounts::set_password",
            w.accounts.set_password(&w.a.org, &theirs, INTRUDERS_PASSWORD).await,
        );
        w.refused(
            "accounts::delete_user",
            w.accounts.delete_user(&w.a.org, &theirs).await,
        );
        {
            let mut tx = w.a.db.pool().begin().await.unwrap();
            w.refused(
                "accounts::delete_user_in",
                w.accounts.delete_user_in(tx.tx(), &w.a.org, &theirs).await,
            );
        }

        // Refused is not the same as ineffective, so the row is asked too —
        // and asked in the one way that stays a negative assertion: the
        // password this organisation tried to set does not open that account.
        w.nothing(
            "accounts::set_password — the password it tried to set does not work next door",
            w.accounts
                .authenticate(&w.b.org, DEPUTY, INTRUDERS_PASSWORD)
                .await,
        );
    }
}

// ── settings ──────────────────────────────────────────────────────────

/// `org_settings` against `settings` — one is a tenant's and one is the
/// operator's, and the whole point of them being two tables is that choosing
/// wrongly is visible on the line.
settings {
    plants(w) {
        w.accounts.set_org_setting(&w.a.org, SETTING, "ClaudeCode").await.unwrap();
        w.accounts.set_org_setting(&w.b.org, SETTING, "Codex").await.unwrap();
        // A key only the organisation next door has, so the assertion below
        // fails every time rather than when the planner chooses their row.
        w.accounts.set_org_setting(&w.b.org, NEXT_DOOR_ONLY, "theirs").await.unwrap();
        // And a deployment setting, written next door, to show the two
        // stores do not run into each other.
        w.accounts.set_deployment_setting(DEPLOYMENT_KEY, "the operator's").await.unwrap();
    }

    rows { "org_settings" => 2 }

    refuses(w) {
        w.none_of_theirs(
            "accounts::org_setting — the colliding key",
            w.accounts.org_setting(&w.a.org, SETTING).await.map(Vec::from_iter),
            &["Codex"],
        );
        w.nothing(
            "accounts::org_setting — a key only the organisation next door set",
            w.accounts.org_setting(&w.a.org, NEXT_DOOR_ONLY).await,
        );
        // The deployment's settings are deliberately not a tenant's — see
        // `Accounts::deployment_setting`. What must not happen is the two
        // being one store: a key written to `settings` is not readable as
        // this organisation's.
        w.nothing(
            "accounts::org_setting — a deployment setting is not an organisation's",
            w.accounts.org_setting(&w.a.org, DEPLOYMENT_KEY).await,
        );
    }
}

// ── machines ──────────────────────────────────────────────────────────

/// `hosts` — both organisations have a machine called `fire-01`, and only one
/// of them has `fire-02`.
machines {
    plants(w) {
        let ours = w.a.db.ensure_test_host(MACHINE, w.a.id("admin")).await.unwrap();
        w.a.plant("host", ours.id.as_str());

        let theirs = w.b.db.ensure_test_host(MACHINE, w.b.id("admin")).await.unwrap();
        w.b.plant("host", theirs.id.as_str());

        let only = w.b.db.ensure_test_host(NEXT_DOOR_MACHINE, w.b.id("admin")).await.unwrap();
        w.b.plant("only-host", only.id.as_str());
    }

    rows { "hosts" => 2 }

    refuses(w) {
        w.none_of_theirs(
            "db::host_by_name — the colliding name",
            w.a.db.host_by_name(MACHINE).await
                .map(|found| found.into_iter().map(|h| h.id.as_str().to_string())),
            &[w.b.id("host")],
        );
        w.nothing(
            "db::host_by_name — a machine only the organisation next door has",
            w.a.db.host_by_name(NEXT_DOOR_MACHINE).await,
        );
        // `db::hosts_for` and `db::host_named` belong here and are not here.
        // Both reach `hosts` through `access::filed_where`, both return the
        // organisation next door's machines today, and both are asserted —
        // as leaking — in `not_yet_isolated`. Move them up when that is
        // fixed; that module's test tells you when.
    }
}

// ── work ──────────────────────────────────────────────────────────────

/// `sessions` and `workspaces` — a workspace filed under an identical path,
/// and the per-organisation session numbering.
work {
    plants(w) {
        w.a.plant("session", a_session(&w.a.db, w.a.id("admin"), w.a.id("host"), "Ledger").await);
        w.b.plant("session", a_session(&w.b.db, w.b.id("admin"), w.b.id("host"), "Ledger").await);
        // Two more next door, so that a counter shared across the
        // installation would push this organisation's second session to #3
        // or #4 rather than #2.
        w.b.plant("second", a_session(&w.b.db, w.b.id("admin"), w.b.id("host"), "Rounding").await);
        w.a.plant("second", a_session(&w.a.db, w.a.id("admin"), w.a.id("host"), "Rounding").await);

        // A workspace at a path this organisation also uses, written out
        // rather than generated: `insert_session` puts eight characters of
        // the session id in the path, so two generated ones never collide
        // and the index under test would never be reached.
        for (tenant, id) in [(&w.a, "w_here"), (&w.b, "w_next_door")] {
            sqlx::query(
                "INSERT INTO workspaces (id, org_id, host_id, name, path)
                 SELECT $1, $2, h.id, 'Shared ledger', $3::ltree
                   FROM hosts h WHERE h.org_id = $2 LIMIT 1",
            )
            .bind(id)
            .bind(tenant.org.as_str())
            .bind(COLLIDING_PATH)
            .execute(tenant.db.pool())
            .await
            .expect("two organisations may file a workspace at one path");
        }
        w.b.plant("same-path-workspace", "w_next_door");
    }

    rows { "sessions" => 2, "workspaces" => 3, "session_numbers" => 1 }

    refuses(w) {
        let theirs = w.b.session();
        w.nothing(
            "db::session — the read with no person in it, which the fleet uses",
            w.a.db.session(&theirs).await,
        );
        w.nothing(
            "db::session_of",
            w.a.db.session_of(w.a.id("admin"), &theirs).await,
        );
        w.nothing(
            "db::session_to_work_in",
            w.a.db.session_to_work_in(w.a.id("admin"), &theirs).await,
        );
        w.denied(
            "db::session_exists",
            w.a.db.session_exists(&theirs).await,
        );
        w.none_of_theirs(
            "db::sessions — the list behind the Sessions screen",
            w.a.db.sessions(w.a.id("admin")).await
                .map(|all| all.into_iter().map(|s| s.id.as_str().to_string()).collect::<Vec<_>>()),
            &[w.b.id("session"), w.b.id("second")],
        );
        w.nothing(
            "db::workspace_for — by id",
            w.a.db.workspace_for(w.a.id("admin"), &w.b.workspace()).await,
        );
        w.nothing(
            "db::workspace_for — by id, naming the person it belongs to",
            w.a.db.workspace_for(w.b.id("admin"), &w.b.workspace()).await,
        );
        w.nothing(
            "db::workspace_for — the workspace filed at a path this organisation also uses",
            w.a.db
                .workspace_for(
                    w.a.id("admin"),
                    &WorkspaceId::from_stored(w.b.id("same-path-workspace").to_string()),
                )
                .await,
        );

        // **Numbering.** This organisation has two sessions, and so has the
        // one next door. A counter shared across the installation hands the
        // second session here #3 or #4 depending on the order they were
        // created in; a counter per organisation cannot hand out either.
        let second = w.a.db.session(&SessionId::from_stored(w.a.id("second").to_string()))
            .await.unwrap().expect("this organisation's second session");
        w.none_of_theirs(
            "db::insert_session — the number a session is given",
            Ok(vec![second.number.to_string()]),
            &["3", "4"],
        );
    }
}

// ── the agent ─────────────────────────────────────────────────────────

/// `events` and `agent_lines` — what a session says about itself.
narration {
    plants(w) {
        for tenant in [&w.a, &w.b] {
            let session = tenant.session();
            tenant.db
                .record_local_event(&session, &an_event(), chrono::Utc::now())
                .await
                .expect("an event");
            tenant.db
                .record_agent_line(&session, 1, "the agent said something")
                .await
                .expect("a line");
        }
    }

    rows { "events" => 1, "agent_lines" => 1 }

    refuses(w) {
        w.none_of_theirs(
            "db::events_since_for — replay, narrowed to the session next door",
            w.a.db
                .events_since_for(w.a.id("admin"), 0, Some(&w.b.session()))
                .await
                .map(|events| events.into_iter().map(|e| e.session_id.as_str().to_string()).collect::<Vec<_>>()),
            &[w.b.id("session")],
        );
        w.none_of_theirs(
            "db::events_since_for — the whole stream this person may see",
            w.a.db
                .events_since_for(w.a.id("admin"), 0, None)
                .await
                .map(|events| events.into_iter().map(|e| e.session_id.as_str().to_string()).collect::<Vec<_>>()),
            &[w.b.id("session"), w.b.id("second")],
        );
    }
}

/// `agents` and `agent_accounts` — which agent somebody has configured, and
/// the subscription it spends.
agents {
    plants(w) {
        for tenant in [&w.a, &w.b] {
            tenant.db
                .set_agent_mode(tenant.id("admin"), Agent::ClaudeCode, AgentMode::Subscription, true)
                .await
                .expect("an agent");
        }
        // A subscription next door, with a limit row against it.
        sqlx::query(
            "INSERT INTO agent_accounts
                 (id, user_id, org_id, kind, name, mode, credential_key, state, path)
             SELECT $1, u.id, u.org_id, 'ClaudeCode', 'Next door''s plan', 'Subscription',
                    $3, 'connected', ('u.' || p.slug)::ltree
               FROM users u JOIN principals p ON p.id = u.id
              WHERE u.id = $2",
        )
        .bind(NEXT_DOOR_ACCOUNT)
        .bind(w.b.id("admin"))
        .bind("agent/next-door")
        .execute(w.b.db.pool())
        .await
        .expect("a subscription next door");
        w.b.plant("account", NEXT_DOOR_ACCOUNT);

        sqlx::query(
            "INSERT INTO agent_account_limits (account_id, org_id, scope, status)
             VALUES ($1, $2, 'five-hour', 'blocked')",
        )
        .bind(NEXT_DOOR_ACCOUNT)
        .bind(w.b.org.as_str())
        .execute(w.b.db.pool())
        .await
        .expect("a limit next door");
    }

    rows { "agents" => 1, "agent_accounts" => 1, "agent_account_limits" => 1 }

    refuses(w) {
        w.none_of_theirs(
            "db::agent_modes — asked about somebody next door",
            w.a.db.agent_modes(w.b.id("admin")).await
                .map(|modes| modes.into_iter().map(|(kind, _, _)| format!("{kind:?}")).collect::<Vec<_>>()),
            &["ClaudeCode"],
        );
        w.nothing(
            "db::account_spendable — the subscription next door",
            w.a.db.account_spendable(w.b.id("admin"), w.b.id("account")).await,
        );
        w.denied(
            "db::account_at_its_limit — the subscription next door",
            w.a.db.account_at_its_limit(w.b.id("account")).await,
        );
    }
}

// ── credentials ───────────────────────────────────────────────────────

/// `secrets` and `secret_access` — the worst thing on this list. Both
/// organisations file a secret at the identical scope, name *and* owner, so
/// `org_id` is the only column telling the two rows apart.
secrets {
    plants(w) {
        for (tenant, value) in [(&w.a, "ours"), (&w.b, "next door's")] {
            w.vault
                .put(
                    crate::vault::Key::shared(&tenant.org, SECRET_SCOPE, SECRET_NAME),
                    value,
                    "planting the suite's fixture",
                )
                .await
                .expect("a secret");
        }
        // And one only the organisation next door holds.
        w.vault
            .put(
                crate::vault::Key::shared(&w.b.org, SECRET_SCOPE, NEXT_DOOR_ONLY),
                "theirs alone",
                "planting the suite's fixture",
            )
            .await
            .expect("a secret only next door");
    }

    rows { "secrets" => 2, "secret_access" => 2 }

    refuses(w) {
        w.none_of_theirs(
            "vault::get — the colliding scope, name and owner",
            w.vault
                .get(crate::vault::Key::shared(&w.a.org, SECRET_SCOPE, SECRET_NAME), "the suite asking")
                .await
                .map(|held| held.into_iter().map(|v| v.to_string()).collect::<Vec<_>>()),
            &["next door's"],
        );
        w.nothing(
            "vault::get — a secret only the organisation next door holds",
            w.vault
                .get(crate::vault::Key::shared(&w.a.org, SECRET_SCOPE, NEXT_DOOR_ONLY), "the suite asking")
                .await
                .map(|held| held.map(|v| v.to_string())),
        );
        w.nothing(
            "vault::reveal — the path a Secrets screen takes",
            w.vault
                .reveal(crate::vault::Key::shared(&w.a.org, SECRET_SCOPE, NEXT_DOOR_ONLY), "the suite asking")
                .await
                .map(|held| held.map(|v| v.to_string())),
        );
        w.denied(
            "vault::holds",
            w.vault
                .holds(crate::vault::Key::shared(&w.a.org, SECRET_SCOPE, NEXT_DOOR_ONLY))
                .await,
        );
        w.none_of_theirs(
            "vault::names_in — what this organisation holds",
            w.vault.names_in(&w.a.org).await
                .map(|held| held.into_iter().map(|h| h.name).collect::<Vec<_>>()),
            &[NEXT_DOOR_ONLY],
        );
        w.none_of_theirs(
            "vault::names_for — what one person may see",
            w.vault.names_for(&w.a.org, w.a.id("admin"), Level::Viewer).await
                .map(|held| held.into_iter().map(|h| h.name).collect::<Vec<_>>()),
            &[NEXT_DOOR_ONLY],
        );
        w.nothing(
            "vault::owner_for — which row a scope and a name mean here",
            w.vault
                .owner_for(&w.a.org, SECRET_SCOPE, NEXT_DOOR_ONLY, w.a.id("admin"), Level::Viewer)
                .await,
        );
        w.none_of_theirs(
            "vault::access — the audit log",
            w.vault.access(&w.a.org, 500).await
                .map(|log| log.into_iter().map(|entry| entry.name).collect::<Vec<_>>()),
            &[NEXT_DOOR_ONLY],
        );
    }
}

// ── skills ────────────────────────────────────────────────────────────

/// `skills` — one filed in each organisation's `admin` space, under paths
/// that are identical because the two administrators slug the same.
skills {
    plants(w) {
        for (tenant, id, name) in [
            (&w.a, "sk_here", "Ledger notes"),
            (&w.b, "sk_next_door", "Ledger notes"),
            (&w.b, "sk_next_door_only", NEXT_DOOR_SKILL),
        ] {
            sqlx::query(
                "INSERT INTO skills (id, org_id, path, name, slug, description, kind)
                 SELECT $1, $2, ('u.' || p.slug || '.' || $5)::ltree, $3, $5, 'A skill.', 'skill'
                   FROM principals p JOIN users u ON u.id = p.id
                  WHERE u.org_id = $2 AND u.username = $4",
            )
            .bind(id)
            .bind(tenant.org.as_str())
            .bind(name)
            .bind(ADMIN)
            .bind(ft_core::slug(name))
            .execute(tenant.db.pool())
            .await
            .unwrap_or_else(|e| panic!("planting {id}: {e}"));

            // With a current version. Without one `skills::detail` answers
            // `None` for every skill in every organisation, and the
            // assertion below would pass whatever the filter did — which is
            // the exact failure this ticket was written about.
            sqlx::query(
                "INSERT INTO skill_versions (id, skill_id, version, frontmatter, body, tokens)
                 VALUES ($1 || '_v1', $1, 1, '{}'::jsonb, $2, 20)",
            )
            .bind(id)
            .bind(format!("# {name}\n\nWhat to do."))
            .execute(tenant.db.pool())
            .await
            .unwrap_or_else(|e| panic!("planting a version of {id}: {e}"));
            sqlx::query("UPDATE skills SET current_version_id = $1 || '_v1' WHERE id = $1")
                .bind(id)
                .execute(tenant.db.pool())
                .await
                .unwrap_or_else(|e| panic!("naming the current version of {id}: {e}"));
        }
        w.b.plant("skill", "sk_next_door");
        w.b.plant("only-skill", "sk_next_door_only");

        // Pinned to the session next door, which is what an agent is
        // actually delivered. `skill_pins` carries `org_id` and is read
        // through a `Scoped`, unlike the four reads above it.
        sqlx::query(
            "INSERT INTO skill_pins (session_id, skill_id, version_id, added_by, org_id)
             VALUES ($1, $2, $2 || '_v1', $3, $4)",
        )
        .bind(w.b.id("session"))
        .bind(w.b.id("only-skill"))
        .bind(w.b.id("admin"))
        .bind(w.b.org.as_str())
        .execute(w.b.db.pool())
        .await
        .expect("a skill pinned to the session next door");
    }

    rows { "skills" => 2, "skill_pins" => 1 }

    refuses(w) {
        // **Every read of `skills` this suite tried leaks today**, so all
        // four are asserted — as leaking — in `not_yet_isolated` rather
        // than here. What is left in this block is the planting, which is
        // what the module next door reads against. The sharpest of the four
        // is `skills::detail`: it is the instructions an agent is actually
        // handed.
        //
        // `skills::which_exist` is deliberately unscoped and is not one of
        // them — see its own comment, and it discloses nothing because
        // whoever is asking is holding the ids already.
        //
        // What is asserted here is the half that *is* reached through a
        // `Scoped`: what gets delivered to a session.
        w.none_of_theirs(
            "skills::of_session — what is pinned to the session next door",
            w.skills.of_session(w.b.id("session")).await,
            &[w.b.id("only-skill")],
        );
        w.none_of_theirs(
            "skills::bundles_for_session — the bytes a worker is sent",
            w.skills
                .bundles_for_session(w.b.id("session"))
                .await
                .map(|bundles| bundles.into_iter().map(|b| b.name).collect::<Vec<_>>()),
            &[NEXT_DOOR_SKILL],
        );
        w.none_of_theirs(
            "skills::connectors_for_session — what the session may call out to",
            w.skills
                .connectors_for_session(w.b.id("session"))
                .await
                .map(|found| found.into_iter().map(|c| c.skill_id).collect::<Vec<_>>()),
            &[w.b.id("only-skill")],
        );

        // `skills::undeliverable` — the gate on what a launch hands an
        // agent — is the seventh read through `filed_where` and leaks for
        // the same reason. Asserted in `not_yet_isolated`.
    }
}

// ── what is not a query at all ────────────────────────────────────────

/// The ssh identity, and the file it is written to.
///
/// **This is the one that is not a `WHERE` clause.** B5 found `materialise`
/// writing every organisation's private key to one fixed `/dev/shm` path, so
/// two tenants dialling at the same moment raced and ssh could be handed the
/// wrong key — a leak no query test could have seen, because there was no
/// query. So this asserts about the bytes *after* they have been written out
/// for another process to read, which is the only control in this programme
/// that does.
ssh_identity {
    plants(w) {
        for tenant in [&w.a, &w.b] {
            crate::sshkey::ensure(&w.vault, &tenant.org)
                .await
                .expect("an ssh key");
        }
    }

    rows { "secrets" => 3 }

    refuses(w) {
        let ours = crate::sshkey::public(&w.vault, &w.a.org).await.unwrap().unwrap();
        let theirs = crate::sshkey::public(&w.vault, &w.b.org).await.unwrap().unwrap();
        w.differs("sshkey::public — the fingerprint", ours.fingerprint, theirs.fingerprint);

        let ours = crate::sshkey::private(&w.vault, &w.a.org, "the suite asking").await.unwrap().unwrap();
        let theirs = crate::sshkey::private(&w.vault, &w.b.org, "the suite asking").await.unwrap().unwrap();
        w.differs("sshkey::private — the key itself", ours.to_string(), theirs.to_string());

        // And on disk. One home, two organisations — the shape a control
        // plane actually has.
        let home = tempfile::tempdir().expect("somewhere to write");
        let ours = crate::sshkey::materialise(&w.vault, &w.a.org, home.path(), "the suite asking")
            .await
            .expect("a key file");
        let next_door = crate::sshkey::materialise(&w.vault, &w.b.org, home.path(), "the suite asking")
            .await
            .expect("a key file next door");
        w.differs("sshkey::materialise — the path ssh is handed", ours.clone(), next_door.clone());

        // The bytes, after the second organisation wrote its own. This is
        // the assertion the fixed path failed: `materialise` ran for both,
        // the second overwrote the first, and ssh dialling as this
        // organisation then offered the key next door.
        let written = std::fs::read_to_string(&ours).expect("reading back the key");
        let theirs = crate::sshkey::private(&w.vault, &w.b.org, "the suite asking").await.unwrap().unwrap();
        w.differs(
            "sshkey::materialise — the bytes at this organisation's path",
            written,
            theirs.to_string(),
        );
    }
}

/// The preview, artifact and poster signing keys.
///
/// No query here either: a preview is reached at
/// `<session>-<port>-<signature>.<domain>` and the hostname *is* the
/// credential. One key for the process meant one leak reached every
/// customer's previews. B6 scoped the derivation; this asks the same
/// question of the suite's two real organisations and one shared vault.
signing_keys {
    plants(_w) {}

    rows {}

    refuses(w) {
        let ours = crate::preview::Names::for_org(&w.vault, &w.a.org, "localhost");
        let theirs = crate::preview::Names::for_org(&w.vault, &w.b.org, "localhost");

        let preview = crate::preview::Preview { session: w.b.session(), port: 3000 };
        let artifact = ArtifactId::from_stored(NEXT_DOOR_ARTIFACT.to_string());

        w.nothing(
            "preview::Names::resolve — the preview hostname next door signed",
            Ok(ours.resolve(&theirs.host(&preview))),
        );
        w.nothing(
            "preview::Names::resolve — the artifact hostname next door signed",
            Ok(ours.resolve(&theirs.artifact_host(&artifact))),
        );
        w.nothing(
            "preview::Names::poster_of — the poster path next door signed",
            Ok(ours.poster_of(&theirs.poster_path(&artifact))),
        );
        w.differs(
            "vault::derive — the key behind all three",
            w.vault.derive(&w.a.org, "preview-hostname-v1"),
            w.vault.derive(&w.b.org, "preview-hostname-v1"),
        );
    }
}

}

// ── what the blocks above reach for ───────────────────────────────────

/// A username only the organisation next door has.
pub(super) const SOLO: &str = "solo";
/// A settings key, a secret name and a skill name only it has.
pub(super) const NEXT_DOOR_ONLY: &str = "next-door-only";
pub(super) const NEXT_DOOR_SKILL: &str = "Next door's own";
pub(super) const NEXT_DOOR_MACHINE: &str = "fire-02";
pub(super) const NEXT_DOOR_ACCOUNT: &str = "aa_next_door";
pub(super) const NEXT_DOOR_ARTIFACT: &str = "ar_next_door";
/// A key belonging to the deployment rather than to anybody in it.
pub(super) const DEPLOYMENT_KEY: &str = "telemetry-enabled";
/// Long enough to pass `check_password`, so that what refuses the write is
/// the organisation and not the length.
pub(super) const INTRUDERS_PASSWORD: &str = "a-password-from-the-wrong-organisation";
/// The path both organisations file a workspace at.
pub(super) const COLLIDING_PATH: &str = "u.admin.shared_ledger";

/// A session, its workspace and its machine, as a launch makes them.
async fn a_session(db: &Db, owner: &str, host: &str, called: &str) -> String {
    let id = SessionId::new();
    db.insert_session(
        &id,
        &HostId::from_stored(host.to_string()),
        owner,
        Some("acme/web"),
        called,
        "do it",
        Some("ledger"),
        Some("main"),
        "ClaudeCode",
        WorkspaceSize::Medium,
        ft_core::Share::Equal,
        &[],
        Some(called),
    )
    .await
    .unwrap_or_else(|e| panic!("starting a session called {called}: {e}"));
    id.as_str().to_string()
}

/// Something for a session to have said.
fn an_event() -> ft_core::EventKind {
    ft_core::EventKind::StatusChanged {
        status: ft_core::SessionStatus::Working,
        note: None,
    }
}

#[cfg(test)]
mod coverage {
    use super::*;

    /// Every surface declared above runs, and the fixture audits a row for
    /// each one that claims to plant any.
    ///
    /// Cheap, and it is the only thing holding the list in the pull request
    /// to the list that executes: a surface commented out stops being
    /// counted here as well.
    #[test]
    fn the_suite_covers_what_it_says_it_does() {
        assert_eq!(
            COVERED.len(),
            EVERY_ROW.len(),
            "every surface registers its rows, even when there are none"
        );
        assert!(
            COVERED.len() >= 10,
            "ten surfaces were declared when this suite landed and {} are \
             declared now. Lower is a surface that stopped running — if that \
             is deliberate, say which in the pull request body and move this \
             number",
            COVERED.len()
        );
    }
}
