//! What this suite found leaking, written down as an executing test rather
//! than as a sentence in a pull request.
//!
//! **One defect, seven reads.** `crate::access::filed_where` is the single
//! definition of "may this person see this", pasted into around sixty query
//! sites. It answers on the **path** alone:
//!
//! ```sql
//! EXISTS (SELECT 1 FROM principals me
//!          WHERE me.id = $person AND k.path <@ ('u.' || me.slug)::ltree)
//! ```
//!
//! and `principals_by_slug` is unique on `(org_id, slug)` — so a slug is a
//! tenant's, not the deployment's. Two organisations that each have somebody
//! called `admin` both file at `u.admin`, and every row under either path
//! satisfies the other's predicate. Nothing about the organisation is in the
//! comparison at all.
//!
//! So organisation A reads organisation B's machines and B's skills, and
//! `skills::detail` hands an agent in A the *instructions* written in B.
//! `skills::undeliverable` — the gate deciding what a launch may hand over —
//! says B's version is fine to deliver. None of these is a missing
//! `WHERE org_id`: the filter was never in `filed_where` to remove.
//!
//! **Why it is not fixed here, and the reason was checked rather than
//! assumed.** Every table `filed_where` reaches — `hosts`, `workspaces`,
//! `skills`, `secrets`, `agent_accounts`, `projects`, `roles`,
//! `agent_teams`, `artifacts`, `principals` — carries `org_id NOT NULL`
//! today, so there is no nullable-column or backfill obstacle. (The live
//! backfill in `crate::backfill` covers `events` and `agent_lines`, which
//! `filed_where` does not touch.) The reasons are these:
//!
//! - **It is not provably one line.** Wrapping the predicate in
//!   `{alias}.org_id = (SELECT me.org_id FROM principals me WHERE
//!   me.id = $person)` is plausible and probably right, but `filed_where`
//!   has four clauses and two of them compare a **jsonb key built from a
//!   slug** — `extra_perms ? ('u/' || me.slug)` and `?| ('t/' || p.slug)` —
//!   which collide across organisations exactly as the paths do. Whether one
//!   wrapping equality settles all four, or each needs its own, is a
//!   question for whoever owns the change.
//! - **It is the central definition of access**, pasted into around sixty
//!   query sites across those tables and effectively every screen in the
//!   product, and adding a correlated subquery to each of them changes plans
//!   that nobody has measured.
//! - **Slice D is row-level security and has not started.** RLS is a
//!   mechanism for exactly this, below the query layer. Hand-patching the
//!   predicate now may be work D throws away, and that is D's call.
//!
//! So it is a ticket of its own, and this suite's job is to make the gap
//! executable rather than to change the product's access control without one.
//!
//! **And one write.** `db::record_agent_line` is a second, unrelated defect
//! found the same way — see
//! [`a_line_can_be_appended_to_a_session_next_door`].
//!
//! **What this module is.** Each read below is performed exactly as
//! `surfaces.rs` would perform it, and the test asserts the leak is *still
//! there*. When somebody fixes it, this fails and says to move the assertion
//! upstairs. It is deliberately not `#[ignore]`: an ignored test is a gap
//! nobody sees again.

use super::surfaces::NEXT_DOOR_SKILL;
use super::*;
use crate::access::Level;

/// Every read this suite found crossing the boundary, by name.
///
/// Sorted, because the test compares the whole list: a leak that is fixed
/// drops out and a read that starts leaking appears, and both have to be
/// noticed.
const STILL_LEAKING: &[&str] = &[
    "db::host_named",
    "db::hosts_for",
    "skills::by_name",
    "skills::detail",
    "skills::one",
    "skills::undeliverable",
    "skills::visible",
];

/// The seven reads, and the state they are in.
///
/// Fails in both directions on purpose. Fewer leaks than the list means
/// something was fixed and the assertion belongs in `surfaces.rs` as a
/// negative one. More means a read that used to isolate has stopped.
#[tokio::test]
async fn filed_where_matches_a_path_in_either_organisation() {
    let w = World::built().await;
    let mut leaking: Vec<&str> = Vec::new();

    // The same recording vocabulary `surfaces.rs` uses, read back after each
    // question instead of raised at the end — so this reads as an inventory
    // rather than as an assertion.
    macro_rules! ask {
        ($name:literal, $body:expr) => {{
            w.forget();
            $body;
            if w.reached() {
                leaking.push($name);
            }
            w.forget();
        }};
    }

    // ── hosts ─────────────────────────────────────────────────────────

    ask!(
        "db::hosts_for",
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
        )
    );
    ask!(
        "db::host_named",
        w.nothing(
            "db::host_named — one machine, as a screen reaches it",
            w.a.db
                .host_named(w.a.id("admin"), w.b.id("only-host"))
                .await,
        )
    );

    // ── skills ────────────────────────────────────────────────────────

    ask!(
        "skills::visible",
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
        )
    );
    ask!(
        "skills::one",
        w.nothing(
            "skills::one — one skill by id",
            w.skills
                .one(w.a.id("admin"), w.b.id("only-skill"), Level::Viewer)
                .await,
        )
    );
    // The sharpest of the seven. This is not a list on a screen — it is the
    // text an agent is given to follow.
    ask!(
        "skills::detail",
        w.nothing(
            "skills::detail — the instructions an agent is handed",
            w.skills.detail(w.a.id("admin"), w.b.id("only-skill")).await,
        )
    );
    ask!(
        "skills::by_name",
        w.nothing(
            "skills::by_name — how an agent names a skill",
            w.skills.by_name(w.a.id("admin"), NEXT_DOOR_SKILL).await,
        )
    );
    // And the gate in front of it: which approved versions a launch may hand
    // over. `undeliverable` returns what it refuses, so what it *allows* is
    // what is left — and nothing of the organisation next door's should be.
    ask!("skills::undeliverable", {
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
        )
    });

    leaking.sort_unstable();
    assert_eq!(
        leaking, STILL_LEAKING,
        "the reads crossing the organisation boundary are not the ones this \
         module records.\n\nFewer: something was fixed — move that assertion \
         into surfaces.rs as a negative one and take it out of \
         STILL_LEAKING.\n\nMore: a read that used to isolate has stopped, \
         which is the defect this suite exists to catch."
    );
}

/// A second defect, and it is a **write**.
///
/// `db::record_agent_line` runs through a `Scoped` and then does not use it:
///
/// ```sql
/// INSERT INTO agent_lines (session_id, line_no, line, org_id)
/// VALUES ($1, $2, $3, (SELECT u.org_id FROM sessions s
///                        JOIN users u ON u.id = s.user_id WHERE s.id = $1))
/// ```
///
/// There is no predicate on the caller's organisation anywhere in it. The
/// organisation is *derived from the session named*, so a caller handing it
/// another tenant's session id writes a correctly-filed row into that
/// tenant's transcript — text an agent's conversation then replays as its
/// own. The `Scoped` on the line above chooses the connection and nothing
/// else.
///
/// **Not reachable from a request today**, which is why it is recorded here
/// rather than fixed in a test ticket. Its one production caller is the
/// fleet's worker stream (`fleet.rs`), where the session id arrives on a host
/// connection rather than from a URL, and a session id is an unguessable
/// ULID. That is two accidents away from mattering and it is written down in
/// neither place.
///
/// The fix is the one `set_agent_mode` already uses two hundred lines above
/// it — `… FROM sessions s WHERE s.id = $1 AND s.org_id = $4` — so the insert
/// writes no row when the two disagree. It is left to C2's release 2, which
/// the comment on `record_agent_line` already says owns this statement.
#[tokio::test]
async fn a_line_can_be_appended_to_a_session_next_door() {
    let w = World::built().await;

    let written =
        w.a.db
            .record_agent_line(&w.b.session(), 99, "written by the wrong organisation")
            .await
            .expect("the insert itself");

    assert!(
        written,
        "`db::record_agent_line` now refuses a session in another \
         organisation. Move this into surfaces.rs as a `w.refused(..)` and \
         delete this test."
    );

    // And it landed filed under the organisation next door, which is what
    // makes it readable there rather than merely orphaned.
    let filed: Option<String> =
        sqlx::query_scalar("SELECT org_id FROM agent_lines WHERE session_id = $1 AND line_no = 99")
            .bind(w.b.session().as_str())
            .fetch_optional(w.a.db.pool())
            .await
            .expect("reading the line back");
    assert_eq!(
        filed.as_deref(),
        Some(w.b.org.as_str()),
        "the line was written into the organisation next door's transcript"
    );
}
