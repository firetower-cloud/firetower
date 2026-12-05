//! **Every table in the schema, and what holds each one to an organisation.**
//!
//! `surfaces.rs` is a list of the surfaces somebody wrote a test for. That is
//! a different thing from a list of the surfaces that exist, and for three
//! slices there was no second file to be the other one. On `main` before
//! this, the suite declared **23** tables while the schema carried **37**
//! with an `org_id` on them — so every isolation claim this programme had made was scoped to
//! about 62% of its surface, `schedules` among the missing, which
//! `docs/org-scoping.md` already recorded as unscoped end to end. No single
//! file was wrong. There was no file whose job was the whole set.
//!
//! This is that file, and the shape is the one the row-level-security
//! migration already uses for its policies: **the set comes from the
//! catalogue, and what is written down here is only the judgement on each
//! member.** A hand-written list checked against itself passes for ever.
//! Asking `pg_attribute` which tables carry an `org_id` cannot miss the next
//! one, because nobody has to remember to add it.
//!
//! Three inventories, and every table in the schema is in exactly one:
//!
//! | | what it is | the rule |
//! |---|---|---|
//! | **org-bearing** | carries `org_id` | planted in by a surface, or in [`EXCUSED`] with a reason |
//! | **inherited** | reaches an organisation only through a foreign key | in [`INHERITED`], with how a query actually reaches it |
//! | **unreached** | no route to an organisation at all | in [`UNREACHED`], with why there is none |
//!
//! ## The two halves of "covered"
//!
//! A table being **scoped** and a table being **proven** are different
//! things, and flattening them is how a gap comes to read as a decision.
//! Most of the tables in [`EXCUSED`] filter on `org_id` in every statement
//! that touches them; what they have not got is a test that would notice if
//! one stopped. So [`Why`] keeps "there is nothing here to prove" apart from
//! "nobody has proved it yet", and `the_gap_list_only_gets_shorter` is what
//! stops the second quietly growing.
//!
//! ## Reading an inherited assessment
//!
//! The question asked of each inherited table is the one that decides what
//! its parent's filter is actually worth: **does anything read it without
//! joining the org-bearing parent?** A child whose every read goes through a
//! filtered parent is held by that filter. A child read directly by its
//! parent's id is held only by the id being unguessable. A child read with no
//! key at all is held by nothing — `connectors` was that one, which is why
//! this ticket has a sibling.
//!
//! **No policies are added to the inherited tables here.** Enumerating them
//! and deciding what to do about them are two decisions, and the second is
//! worth making with the list in front of you. What is here is the list and
//! an assessment of each, which is the input to that decision rather than a
//! substitute for it.
//!
//! ## What "no policy" actually means for these, measured
//!
//! Worth being exact about, because the comfortable reading is wrong. A
//! table with no `org_id` gets neither `ENABLE ROW LEVEL SECURITY` nor a
//! policy — the loop in `20261206120000_row_level_security.sql` is driven by
//! the catalogue's `org_id` column — but it **does** get the grant, because
//! that migration's `alter default privileges` reaches every table created in
//! the schema afterwards. (Found while adding `mail_settings`, which was
//! created several releases later and is granted anyway.)
//!
//! So `firetower_tenant` holds unfiltered `SELECT`, `INSERT`, `UPDATE` and
//! `DELETE` on every table in [`INHERITED`] and [`UNREACHED`] — 28 of them,
//! all `relrowsecurity = false` with zero policies. The gap is therefore not
//! "these are unreachable from the tenant role"; it is **"these are fully
//! reachable by it, and the whole of their protection is the query
//! discipline"** — a filtered parent, or a key nobody can guess. For the nine
//! in [`UNREACHED`] there is nothing to protect. For the nineteen in
//! [`INHERITED`] that is the accurate statement of the risk, and the
//! assessments below are what it has to be read against.
//!
//! `docs/org-scoping.md`, "What the layer does *not* cover", carries the same
//! thing where a reader of the design will find it.

use std::collections::BTreeSet;

use crate::db::Db;

/// The one org-bearing table that is deliberately outside all of this.
///
/// It is the row that *answers* "which organisation is this", so a policy
/// requiring the organisation to already be set would make it unreadable and
/// nothing could ever resolve one. `20261206120000_row_level_security.sql`
/// excludes it for the same reason, and `isolation::rls` checks that it stays
/// excluded.
const THE_ROW_THAT_ANSWERS: &str = "installation";

// ── the org-bearing tables with no surface ────────────────────────────

/// Why an org-bearing table has no surface in `surfaces.rs`.
///
/// **Four kinds, and keeping them apart is the point.** A list with one kind
/// of entry lets a gap read as a decision, which is how an inventory covering
/// 62% of its surface came to look complete.
///
/// There is deliberately no `Deployment` arm. Every one of these tables is
/// read per organisation somewhere — the deployment-wide statements among
/// them are the sweeps `docs/org-scoping.md` already lists, and each carries
/// its reason at the call site. A variant nothing used would read as a
/// category somebody had considered, which is the failure this whole file is
/// about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Why {
    /// Every read of it is by a key that cannot collide across organisations,
    /// and the organisation is read *off* the row rather than filtered to.
    /// `docs/org-scoping.md`, "When a query genuinely does not need scoping".
    ByUniqueKey,
    /// It is only ever reached from a table that *is* covered, so that
    /// surface's negative assertions are what answer for it. Weaker than a
    /// surface of its own, and written down as such.
    Carried,
    /// A cross-organisation test exists and is named here — just not in
    /// `surfaces.rs`.
    Elsewhere,
    /// **A gap with a name.** Nothing asserts about it and something should.
    /// These are not decisions; they are the work this inventory exists to
    /// make countable.
    Unproven,
}

/// An org-bearing table that no surface plants in, and why that is all right
/// — or, for [`Why::Unproven`], why it is not yet.
pub(super) struct Excused {
    pub table: &'static str,
    pub why: Why,
    /// What a row is, and what the judgement rests on. Prose, for a person.
    pub reason: &'static str,
}

/// Every org-bearing table `surfaces.rs` does not plant in.
///
/// Alphabetical, so a table is looked up rather than searched for and a
/// duplicate is visible on the line.
pub(super) const EXCUSED: &[Excused] = &[
    Excused {
        table: "agent_account_switches",
        why: Why::Unproven,
        reason: "One agent account being swapped for another part-way through \
                 a session. Every read in `api::accounts` and `db` filters on \
                 the organisation, and the start-up sweep in `lib.rs` is \
                 deployment-wide on purpose and says so at the call site — a \
                 restart kills every organisation's switch, and leaving \
                 another tenant's row saying `switching` wedges their task \
                 behind `ensure_not_switching`. What is missing is an \
                 assertion that the filters are there, not the filters.",
    },
    Excused {
        table: "agent_control_preferences",
        why: Why::Unproven,
        reason: "Which control — model, thinking, permission mode — a person \
                 last chose for an agent, so the next launch opens with it. \
                 `Db::remembered_controls` and the write beside it both carry \
                 the organisation. Nothing asserts it.",
    },
    Excused {
        table: "agent_presence",
        why: Why::Unproven,
        reason: "Whether an agent is installed on a machine, at what version, \
                 and which account it is logged in as. Read by `org_id` and \
                 written beside the host. Nothing asserts it, and `hosts` — \
                 which it hangs off, and which the `machines` surface does \
                 cover — is where a leak would have to start.",
    },
    Excused {
        table: "connector_pending",
        why: Why::ByUniqueKey,
        reason: "One press of Connect that has not come back from the \
                 provider yet. Keyed by `state`, a 24-byte random handle, and \
                 read once by the callback — the only route in the product \
                 with no principal at all. It reads the organisation *off* the \
                 row rather than filtering to one, which is the whole reason \
                 the column was added; \
                 `20261205120000_connector_pending_org.sql` carries the \
                 argument. There is nothing to narrow and nothing a second \
                 organisation could ask for.",
    },
    Excused {
        table: "consumption_tasks",
        why: Why::Carried,
        reason: "The URL and title of a task seen in the ledger, cached so \
                 that a year of spend does not re-resolve one per row. \
                 Reached only as `LEFT JOIN consumption_tasks t ON t.org_id = \
                 c.org_id AND t.task_key = c.task_key` from \
                 `consumption_events`, which the `spend` surface asserts \
                 about — a row of this can only come back behind one of those.",
    },
    Excused {
        table: "deliveries",
        why: Why::Elsewhere,
        reason: "A message waiting for a lead session, queued by a child. \
                 Covered by \
                 `db::tests::a_session_s_controls_and_deliveries_stay_in_their_organisation`, \
                 which queues from each organisation and shows that a delivery \
                 aimed next door is never written rather than written and then \
                 filtered out of the read.",
    },
    Excused {
        table: "directories",
        why: Why::Carried,
        reason: "The folders everything in the product is filed in. Asserted \
                 through the second clause of `access::filed_where` by the \
                 `the_other_three_routes` surface, which plants a machine \
                 under a `d.shared` next door — both organisations get a \
                 Shared directory from `Access::provision_organization` and \
                 `directories_by_slug` is `(org_id, slug)`, so the slug \
                 collides and that clause is the only thing telling the two \
                 apart. Its own reads take an organisation.",
    },
    Excused {
        table: "marketplaces",
        why: Why::Unproven,
        reason: "A plugin catalogue somebody added, and what was last fetched \
                 from it. Every statement in `marketplace.rs` takes an \
                 organisation; the join to it from `skills.rs` does not, and \
                 is reached by a version id. Nothing asserts it.",
    },
    Excused {
        table: "orphaned_hooks",
        why: Why::Unproven,
        reason: "**A hook on github.com that Firetower can no longer remove**, \
                 written outside the cascade that made it unremovable — the \
                 owner's deletion takes their secrets and their triggers in \
                 one transaction, and after it there is no credential and no \
                 registration record left. It carries `org_id` because it has \
                 to be readable after the schedule it came from is gone, so \
                 there is no parent to inherit one from, and \
                 `20261214120000_the_claim_becomes_two_claims.sql` plants the \
                 policy itself for `connectors_org`'s reason. **Nothing reads \
                 or writes it yet**: the registration that fills it and the \
                 reconciliation sweep that drains it are later tickets in the \
                 same pass, and this entry is what they are measured against.",
    },
    Excused {
        table: "owed_teardowns",
        why: Why::Unproven,
        reason: "A workspace a machine still owes a teardown for, written \
                 where the workspace row is about to stop existing. \
                 `Db::owed_cleanup_on` and the delete that clears one both \
                 filter. Nothing asserts it.",
    },
    Excused {
        table: "preview_annotations",
        why: Why::Unproven,
        reason: "A note somebody drew on a preview or a published page, and \
                 the snapshot it was drawn on. Every statement in \
                 `api::annotations` filters, and the insert takes the \
                 organisation off the session rather than off the caller. \
                 Nothing asserts it.",
    },
    Excused {
        table: "schedules",
        why: Why::Unproven,
        reason: "**The loudest entry here, and it was already written down.** \
                 `docs/org-scoping.md` records it: the table carries `org_id`, \
                 set once by the insert, and *nothing in the crate filters on \
                 it*. Every read goes by `owner_id` — a person's id — or by \
                 the schedule's own id, so what holds a schedule to an \
                 organisation today is that the person asking is in it, plus \
                 slice D's policy underneath. `schedule_runs` and \
                 `schedule_triggers` hang off it and carry no organisation at \
                 all. A ticket of its own, and this is where it stops being \
                 invisible.",
    },
    Excused {
        table: "session_controls",
        why: Why::Elsewhere,
        reason: "The model, thinking level and permission mode a session is \
                 running under. Covered by \
                 `db::tests::a_session_s_controls_and_deliveries_stay_in_their_organisation`, \
                 which shows a choice written from the wrong organisation is \
                 not written at all.",
    },
    Excused {
        table: "workspace_repos",
        why: Why::Unproven,
        reason: "The repositories checked out in a workspace, in order, with \
                 the branch and pull-request state of each. Every read \
                 filters, including the join from `sessions`, which carries \
                 the organisation on both sides. Nothing asserts it — and \
                 `repos` beside it needed a surface of its own, which is what \
                 the `repositories` block found.",
    },
];

/// How many entries may be [`Why::Unproven`].
///
/// **A ceiling, not a target.** Fourteen org-bearing tables had no surface
/// when this inventory landed and nine of them were gaps rather than
/// decisions. Lower it when one closes; a build that needs it raised is
/// adding a gap, which is the thing this file exists to make visible.
///
/// **Raised to ten by `orphaned_hooks`**, and said here rather than only in a
/// pull request body. The table is the offboarding tombstone for a GitHub
/// hook: it carries `org_id` and the policy that goes with one, and it is
/// `Unproven` for the plainest possible reason — nothing in the crate reads
/// or writes it yet, because the registration that fills it and the
/// reconciliation sweep that drains it are later tickets in the same pass.
/// It closes when the sweep lands with a surface, and leaving the ceiling at
/// nine would have meant either a false assessment on the entry or a surface
/// test with no statements to drive.
const GAPS: usize = 10;

// ── the tables that reach an organisation through a parent ────────────

/// How a query actually gets at an inherited table.
///
/// Not "could it be joined to a filtered parent" — what the statements in the
/// crate do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reached {
    /// Read directly, keyed by its parent's id. The organisation is carried
    /// by the id being a ULID rather than by a filter, so an id that leaks —
    /// in a log, a screenshot, a support ticket — is enough to reach the row.
    ByParentId,
    /// Read by a key of its own that names no organisation: a token hash, a
    /// content hash, a path. Nothing about the read narrows to a tenant, and
    /// nothing has to.
    ByOwnKey,
    /// **Read with no key at all** — a statement that returns every
    /// organisation's rows. The sharpest shape on this list, and the reason
    /// the ticket beside this one exists.
    Unkeyed,
    /// Deployment-wide on purpose. Upgrading the control plane is the
    /// deployment's act; the foreign key records who pressed it.
    Deployment,
}

/// A table whose only route to an organisation is a foreign key.
pub(super) struct Inherited {
    pub table: &'static str,
    /// The org-bearing table it reaches, and how many foreign keys away.
    pub parent: &'static str,
    pub hops: u8,
    /// What one row is.
    pub holds: &'static str,
    pub reached: Reached,
    /// The statements the assessment rests on.
    pub note: &'static str,
}

/// Every table with no `org_id` that reaches one through a foreign key.
pub(super) const INHERITED: &[Inherited] = &[
    Inherited {
        table: "artifact_files",
        parent: "artifacts",
        hops: 2,
        holds: "The bytes of one file in one version of a published page.",
        reached: Reached::ByParentId,
        note: "`Db::artifact_file` reads `WHERE version_id = $1 AND path = $2` \
               to serve the page over HTTP, with no join to `artifacts` at \
               all. What gates that route is the signed hostname B6 made a \
               tenant's, not this read.",
    },
    Inherited {
        table: "artifact_versions",
        parent: "artifacts",
        hops: 1,
        holds: "One revision of a published page — its entry file, its size, \
                when it was published.",
        reached: Reached::ByParentId,
        note: "Joined to `artifacts` for every list and detail, which the \
               `artifacts` surface covers. Numbering, insert and prune are \
               `WHERE artifact_id = $1` with no join.",
    },
    Inherited {
        table: "component_off",
        parent: "skills",
        hops: 1,
        holds: "One component inside a bundle that one person switched off.",
        reached: Reached::ByParentId,
        note: "`library.rs` reads it as `WHERE person_id = $1`, and \
               `skills.rs` as a correlated `NOT EXISTS` beside a row that is \
               already scoped. Both keys are ULIDs of org-bearing parents.",
    },
    Inherited {
        table: "connector_clients",
        parent: "skills",
        hops: 1,
        holds: "The OAuth application a connector authorizes with — \
                endpoints, client id, whether a secret exists. **Never the \
                secret**, which is in the vault.",
        reached: Reached::Unkeyed,
        note: "`library::items` reads `SELECT skill_id FROM connector_clients \
               WHERE client_id IS NULL AND register_url IS NULL` with no key \
               at all, so every organisation's rows come back; the result is \
               then intersected with this organisation's bundle ids, so \
               nothing is drawn from it. Everything else is `WHERE skill_id = \
               $1`. The row is written under the **shared credential key** \
               rather than under the bundle's own id, so it moves with \
               `connectors::credential_key` — which is why that key being a \
               tenant's matters here as well.",
    },
    Inherited {
        table: "connector_tools",
        parent: "skills",
        hops: 1,
        holds: "The tool list a connector advertised, cached with when it was \
                fetched.",
        reached: Reached::ByParentId,
        note: "`api::library` reads and writes it as `WHERE skill_id = $1`. \
               What it holds is the server's own published list, which is the \
               same for everybody who connects to that server.",
    },
    Inherited {
        table: "git_identities",
        parent: "principals",
        hops: 2,
        holds: "The name and email a person's commits are authored with, per \
                git host.",
        reached: Reached::ByParentId,
        note: "Every statement in `db.rs` is `WHERE user_id = $1 AND provider \
               = $2`. \
               \
               **The route moved in M3b and the sentence it used to carry was \
               retired with it.** It said *a person belongs to one \
               organisation, so the id carries it* — which stopped being true \
               the moment `memberships` could hold two rows, and \
               `20261213120200_users_carry_no_organisation.sql` dropped the \
               column it rested on. The foreign-key route is now \
               `git_identities → users → principals`, and `principals` is \
               where a person's *identity* is filed. \
               \
               What the row actually is has not changed and is the reason \
               this is still all right: a git author name is a fact about a \
               **person**, not about an organisation. Somebody in two \
               organisations commits under one name. An `org_id` here would \
               be a column asking a question the row has no second answer \
               for.",
    },
    Inherited {
        table: "grants",
        parent: "directories",
        hops: 1,
        holds: "That a person or a team may reach a directory, at a level.",
        reached: Reached::ByParentId,
        note: "The reads are inside `access::filed_where` and the \
               `directory_access` view, both of which pin the organisation on \
               the asker's row — and the view is `security_invoker` since \
               slice D, so the policies apply through it. Offboarding deletes \
               `WHERE subject_kind = 'person' AND subject_id = $1` with no \
               join. **`docs/org-scoping.md` already flags the shape**: \
               `grants` references `directories(id)` and `principals(id)` \
               separately and nothing in the schema ties the pair to one \
               organisation.",
    },
    Inherited {
        table: "marketplace_entries",
        parent: "marketplaces",
        hops: 1,
        holds: "One plugin in a catalogue — slug, name, logo, scopes, setup \
                links. A copy of something public.",
        reached: Reached::ByParentId,
        note: "Read joined to `marketplaces` for the shelf, and keyed by \
               `marketplace_id` for a refresh or a delete. Nothing in it is a \
               customer's: it is what a public catalogue published.",
    },
    Inherited {
        table: "role_defaults",
        parent: "roles",
        hops: 1,
        holds: "That a person's plain agent opens with a particular profile.",
        reached: Reached::ByParentId,
        note: "Read as a correlated `EXISTS` inside `roles` queries that are \
               already scoped, and written `WHERE user_id = $1 AND role_id = \
               $2`. The `profiles` surface covers `roles` itself.",
    },
    Inherited {
        table: "schedule_runs",
        parent: "schedules",
        hops: 1,
        holds: "One firing of a schedule — when, which session it started, \
                what it cost, how it ended.",
        reached: Reached::ByParentId,
        note: "Keyed by `schedule_id` or by its own id throughout, and joined \
               to `schedules` for the history page. **Its parent is a gap**: \
               `schedules` carries `org_id` and nothing filters on it, so the \
               inheritance here reaches a table that is itself unproven. Two \
               statements are deliberately deployment-wide for \
               `schedules_due`'s reason — the clock fires every \
               organisation's.",
    },
    Inherited {
        table: "schedule_trigger_hooks",
        parent: "schedules",
        hops: 2,
        holds: "The registration on github.com for one trigger — the host's \
                own id for it, and when GitHub last proved it is listening by \
                delivering a `ping`.",
        reached: Reached::ByOwnKey,
        note: "**The receiver has landed, so this is now an assessment of \
               statements rather than of a specification.** It said \
               `ByOwnKey` before there was a reader and it still says it, \
               for the reason it gave: the read that matters is \
               `Db::hook_binding`, and the receiver has no principal at all \
               — nobody is signed in, the row is found by its own id out of \
               the path GitHub posts to, and the organisation is read *off* \
               the trigger behind it. What holds that read is the id being \
               unguessable and the HMAC over the body, not a filter, and the \
               id is in a URL held by a third party, which is a weaker place \
               to keep one than a log. \
               \
               That read is **deliberately unguarded**, which it has to be: \
               it is the statement that answers which organisation this is. \
               It is on `rls::DELIBERATELY_UNGUARDED` with its reason, it \
               joins `organizations` so an organisation that cannot be \
               resolved produces no row, and its handle never leaves the \
               function — `api::hooks::acting_for` scopes the state the \
               handler was given instead, because `Pool::as_org` inherits \
               the guard rather than turning it back on. \
               `Db::heard_from_hook` is the one write, keyed the same way \
               and made only by a delivery that verified. \
               \
               **Registration and removal are still a later ticket**, so \
               nothing here creates the row in anger yet.",
    },
    Inherited {
        table: "schedule_triggers",
        parent: "schedules",
        hops: 1,
        holds: "When a schedule next fires, and on what rule.",
        reached: Reached::ByParentId,
        note: "`WHERE schedule_id = $1` throughout. `schedules_due` joins it \
               to `schedules` deployment-wide on purpose and carries the \
               reason at the call site. Same caveat as `schedule_runs`: the \
               parent is a gap.",
    },
    Inherited {
        table: "skill_defaults",
        parent: "skills",
        hops: 1,
        holds: "That a bundle is on by default for a person, optionally only \
                in one repository.",
        reached: Reached::ByParentId,
        note: "Read `WHERE user_id = $1 AND repo_id = $2` and as a correlated \
               `EXISTS` beside scoped rows. All three parents — `skills`, \
               `users`, `repos` — are covered surfaces.",
    },
    Inherited {
        table: "skill_files",
        parent: "skills",
        hops: 2,
        holds: "The path and content hash of one file in one version of a \
                bundle. The bytes are in `blobs`.",
        reached: Reached::ByParentId,
        note: "`WHERE version_id = $1` throughout, with no join to `skills`. \
               One statement is deliberately deployment-wide: `SELECT \
               count(*) FROM skill_files o WHERE o.hash = f.hash` decides \
               whether a blob is shared before it is deleted, and narrowing it \
               would delete bytes another organisation still points at. What \
               that leaks is a number.",
    },
    Inherited {
        table: "skill_versions",
        parent: "skills",
        hops: 1,
        holds: "One version of a bundle — its frontmatter, its body, its \
                token count, where it was imported from.",
        reached: Reached::ByParentId,
        note: "Joined to `skills` for everything a person sees, which the \
               `skills` surface covers through `filed_where`. Numbering, \
               insert and prune are `WHERE skill_id = $1`.",
    },
    Inherited {
        table: "team_members",
        parent: "teams",
        hops: 1,
        holds: "That a person is in a team.",
        reached: Reached::ByParentId,
        note: "Read inside `access::filed_where`'s fourth clause and the \
               `directory_access` view, both of which pin the organisation on \
               the asker's row; offboarding and the team screen read `WHERE \
               team_id = $1`. **`docs/org-scoping.md` flags the shape**: \
               `team_members` references `teams(id)` and `users(id)` \
               separately and nothing ties the pair to one organisation.",
    },
    Inherited {
        table: "team_positions",
        parent: "agent_teams",
        hops: 1,
        holds: "A position in an agent team — which profile fills it, who it \
                reports to, what it is told beyond the profile.",
        reached: Reached::ByParentId,
        note: "Joined to `agent_teams` for the reads a person makes, which the \
               `agent_teams` surface covers; the edit path is `WHERE team_id = \
               $1`.",
    },
    Inherited {
        table: "trigger_deliveries",
        parent: "schedules",
        hops: 2,
        holds: "One delivery GitHub made — its own delivery id, the event it \
                carried, the idempotency key derived from inside the signed \
                body, and what Firetower did about it or why it did nothing.",
        reached: Reached::ByParentId,
        note: "**The receiver has landed and this is what it writes**, so \
               the assessment is of statements now rather than of a \
               specification. `Db::record_delivery` is the write and \
               `Db::deliveries_of` is the read, and that read is \
               `WHERE trigger_id = $1` as specified — so it inherits exactly \
               what `schedule_triggers` inherits and carries the same caveat: \
               the parent is a gap. Both go through the state keyed to the \
               organisation the hook resolved, which is the guarded one. \
               \
               Worth one more line than that, because a row here is evidence \
               about somebody's repository rather than about their schedule — \
               a pull request number and a commit sha, which say what was \
               merged and when. **And no more than that**: there is no \
               payload column and `detail` is the back door that rule has to \
               cover, so every sentence written there is composed from \
               identifiers and the trigger's own configuration. \
               \
               The screen that draws it is a later ticket.",
    },
    Inherited {
        table: "update_runs",
        parent: "principals",
        hops: 2,
        holds: "One upgrade of the control plane — from and to version, what \
                it targeted, how it went.",
        reached: Reached::Deployment,
        note: "Read with no key at all: `SELECT * FROM update_runs ORDER BY \
               created_at DESC LIMIT $1`, and `WHERE state IN (…)` for the one \
               in flight. Deliberately so — upgrading Firetower is the \
               deployment's act and there is one control plane; the foreign \
               key to `users` records who pressed it, not whose upgrade it is.",
    },
    Inherited {
        table: "update_steps",
        parent: "principals",
        hops: 3,
        holds: "One step of an upgrade and the tail of its log.",
        reached: Reached::Deployment,
        note: "`WHERE run_id = $1` throughout, and follows `update_runs` for \
               the same reason.",
    },
    Inherited {
        table: "user_sessions",
        parent: "principals",
        hops: 2,
        holds: "A signed-in browser session — the hash of its token, when it \
                expires, and which organisation it is looking at.",
        reached: Reached::ByOwnKey,
        note: "Read by `token_hash`, which is globally unique, and by \
               `user_id`. **`current_org_id` is deliberately not called \
               `org_id`**, and the difference is the whole of why this table \
               is here rather than among the org-bearing ones: a session \
               belongs to a *person*, and the column says which organisation \
               that person is looking at, not which one owns the row. A \
               policy on it would be the `installation` mistake one table \
               along — this is a row that *answers* which organisation a \
               request is for, so holding it to one already set would mean \
               the answer could never be read. The sweep that deletes expired \
               rows is deployment-wide and carries its reason.",
    },
    Inherited {
        table: "users",
        parent: "principals",
        hops: 1,
        holds: "Somebody who can sign in: their username, address, password \
                hash, and whether they have been switched off.",
        reached: Reached::ByOwnKey,
        note: "**This table joined this list in M3b, and it is the largest \
               single change this inventory has recorded.** It carried \
               `org_id` and the `org_isolation` policy until \
               `20261213120200_users_carry_no_organisation.sql` dropped both. \
               An account is the installation's now; **which organisations a \
               person is in** is `memberships`, which does carry `org_id`, \
               does keep its policy, and is planted in by the `users` surface \
               in `surfaces.rs`. The fact did not stop being covered — it \
               moved to the table that holds it. \
               \
               **What that costs, stated rather than skipped.** The database \
               no longer backstops a careless `SELECT ... FROM users` with no \
               filter. What answers instead is `accounts::member_of`, the \
               `EXISTS (SELECT 1 FROM memberships …)` every read in \
               `accounts.rs` carries — a `WHERE` clause, which is the layer \
               `docs/org-scoping.md` says cannot be the only one. The \
               mitigation is that the subquery is against a table that *is* \
               under policy, so on the guarded path it can only ever see the \
               organisation the connection is set to: the filter and the \
               backstop are still two layers, one hop further out. \
               \
               **And it is what sign-in requires.** `users_by_username` is \
               unique across the installation and \
               `accounts::authenticate_person` matches on it naming no \
               organisation, because signing in names a person. With the \
               policy still on, somebody whose only membership is in a second \
               organisation could not sign in at all — which is the next \
               ticket's whole subject. \
               \
               The route above is `users.id references principals(id)`, which \
               is where a person's identity is filed and still carries one \
               organisation. That is a fact about the *principal*, not about \
               which organisations the person belongs to, and it is the thing \
               invitations will have to look at next.",
    },
];

// ── the tables with no route to an organisation at all ────────────────

/// A table that reaches no organisation, by any foreign key.
pub(super) struct Unreached {
    pub table: &'static str,
    pub holds: &'static str,
    /// Why there is no organisation on it, and why that is right.
    pub why: &'static str,
}

/// Every table with no `org_id` and no foreign key to anything that has one.
pub(super) const UNREACHED: &[Unreached] = &[
    Unreached {
        table: "_sqlx_migrations",
        holds: "Which migrations have been applied, and the checksum of each.",
        why: "sqlx's own. Not ours to put a column on, and a migration is the \
              schema's rather than a tenant's.",
    },
    Unreached {
        table: "auth_policy",
        holds: "What this Firetower asks of somebody signing in: which ways \
                in the administrator permits, which it forbids, whether an \
                address has to have been proven, which email domains may join \
                by Google, and how long a session lasts.",
        why: "**One door lets everybody into one installation, so this is the \
              deployment's and an `org_id` here would be a column that is \
              always the same value.** A singleton row, like `installation`, \
              `update_checks` and `mail_settings` — and `mail_settings` is the \
              closest twin, because the two halves of configuring a deployment \
              are the same kind of thing: the operator's plumbing and the \
              administrator's policy. A tenant that could change one would be \
              changing how somebody else gets in. \
              \
              **Nothing sensitive is in it.** It holds names of ways in and \
              two booleans; there is no credential, no address and no person \
              but `updated_by`, which is a `principals(id)` reference kept so \
              a change has an author. \
              \
              Both statements against it are on `Pool::unguarded`: there is no \
              policy for them to be outside of, and what the guard would do is \
              refuse \"how does anybody sign in here\" — asked at start-up \
              before an installation has claimed itself, and from the door, \
              which has no principal at all. `auth/policy.rs` carries the \
              reason on each one and \
              `the_guard_is_only_turned_off_where_it_is_meant_to_be` counts \
              them.",
    },
    Unreached {
        table: "blobs",
        holds: "The bytes of a file inside a bundle, content-addressed.",
        why: "Keyed by the sha256 of its own contents and **shared between \
              organisations on purpose** — that is what makes two \
              organisations importing one plugin store it once. The foreign \
              key points the other way: `skill_files.hash` references this, so \
              there is no route out of it to an organisation and there should \
              not be. Reaching a row means already holding the digest of the \
              bytes in it.",
    },
    Unreached {
        table: "git_connections",
        holds: "Which git hosts this Firetower talks to, and the application \
                it registered with each.",
        why: "One installation connects to one set of hosts, and the \
              per-person token is in `secrets`, which is org-bearing and \
              covered by a surface. An organisation column here would be a \
              fact nothing could use.",
    },
    Unreached {
        table: "mail_settings",
        holds: "How this Firetower hands a message to a mail server: the \
                relay's host, port, encryption and username, what recipients \
                see in the From line, the address every link is built from, \
                and when a test send last got through.",
        why: "**One relay sends for every organisation on a deployment, so \
              this is the deployment's and an `org_id` here would be a column \
              that is always the same value.** A singleton row, like \
              `installation` and `update_checks` — and like `settings`, which \
              is the closest twin: both are the operator's rather than a \
              tenant's, and both are read before an installation has claimed \
              itself. A tenant that could change one would be changing which \
              server somebody else's mail leaves by. \
              \
              **The password is not in here at all.** It is in `secrets`, \
              which *is* org-bearing and under a policy, filed under the \
              installation's organisation — see \
              `mail::where_the_secret_is_filed` for why that is the \
              installation's and not the caller's. This row carries \
              `has_secret` and nothing else about it, so no query against \
              this table can return a credential. \
              \
              Every statement against it is on `Pool::unguarded`: there is no \
              policy for them to be outside of, and what the guard would do \
              is refuse \"this Firetower cannot send email\" — the ordinary \
              state of almost every self-hosted install — whenever the \
              organisation did not resolve. `mail.rs` carries the reason on \
              each one and `the_guard_is_only_turned_off_where_it_is_meant_to_be` \
              counts them.",
    },
    Unreached {
        table: "org_backfill_progress",
        holds: "How far the `events` and `agent_lines` backfill has got, by \
                table.",
        why: "Bookkeeping for the migration that gave those two an \
              organisation. `backfill` is one of the `unguarded()` \
              sites and has to see every row — its whole question is `WHERE \
              org_id IS NULL`.",
    },
    Unreached {
        table: "organizations",
        holds: "The organisations themselves.",
        why: "Its key is `id`, not `org_id`, so it is not in the org-bearing \
              set and needs no exclusion from the policies. Who may see which \
              row is the next programme's question — membership — and there is \
              one row today.",
    },
    Unreached {
        table: "settings",
        holds: "The operator's settings: telemetry, the update channel, what \
                the deployment is called.",
        why: "**The deliberate twin of `org_settings`**, and the point of \
              their being two tables is that choosing wrongly is visible on \
              the line. The `settings` surface asserts exactly that.",
    },
    Unreached {
        table: "telemetry_digests",
        holds: "One day's anonymised usage figures, and whether they were \
                sent.",
        why: "Computed across the installation and sent as one document. There \
              is no per-organisation telemetry, and a column here would be \
              inventing some.",
    },
    Unreached {
        table: "update_checks",
        holds: "When the deployment last asked whether there is a newer \
                release, and what it was told.",
        why: "One row, `singleton boolean`. There is one control plane to \
              upgrade.",
    },
];

// ── the checks, all of which start from the catalogue ─────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Row as _;

    /// Every table in the schema that carries an `org_id`, asked of
    /// `pg_attribute`.
    ///
    /// **This is the whole design.** Every assertion below starts here rather
    /// than from a list in this file, so a table added by a later migration
    /// is in the answer on the day it lands and nobody has to remember
    /// anything.
    async fn org_bearing(pool: &crate::db::Pool) -> BTreeSet<String> {
        sqlx::query_scalar::<_, String>(
            "SELECT c.relname::text
               FROM pg_class c
               JOIN pg_namespace n ON n.oid = c.relnamespace
               JOIN pg_attribute a ON a.attrelid = c.oid
              WHERE n.nspname = current_schema()
                AND c.relkind = 'r'
                AND a.attname = 'org_id'
                AND a.attnum > 0
                AND NOT a.attisdropped
              ORDER BY 1",
        )
        .fetch_all(pool)
        .await
        .expect("asking the catalogue which tables carry an organisation")
        .into_iter()
        .filter(|t| t != THE_ROW_THAT_ANSWERS)
        .collect()
    }

    /// Every table in the schema that does not.
    async fn without_an_organisation(pool: &crate::db::Pool) -> BTreeSet<String> {
        sqlx::query_scalar::<_, String>(
            "SELECT c.relname::text
               FROM pg_class c
               JOIN pg_namespace n ON n.oid = c.relnamespace
              WHERE n.nspname = current_schema()
                AND c.relkind = 'r'
                AND NOT EXISTS (
                      SELECT 1 FROM pg_attribute a
                       WHERE a.attrelid = c.oid AND a.attname = 'org_id'
                         AND a.attnum > 0 AND NOT a.attisdropped)
              ORDER BY 1",
        )
        .fetch_all(pool)
        .await
        .expect("asking the catalogue which tables carry no organisation")
        .into_iter()
        .collect()
    }

    /// What `surfaces.rs` actually plants rows in, taken from the macro's own
    /// registry rather than from a list written beside it.
    fn covered() -> BTreeSet<String> {
        super::super::surfaces::EVERY_ROW
            .iter()
            .flat_map(|rows| rows.iter().map(|(table, _)| (*table).to_string()))
            .collect()
    }

    fn excused() -> BTreeSet<String> {
        EXCUSED.iter().map(|e| e.table.to_string()).collect()
    }

    /// **The headline, and the thing that stops this recurring.**
    ///
    /// Every table the *catalogue* says carries an organisation is either
    /// planted in by a surface or named in [`EXCUSED`] with a reason. A table
    /// that gains an `org_id` in a later migration and gets neither fails
    /// here on the day it lands.
    ///
    /// Note what this does not do: it does not read a list of expected tables
    /// and check that list is covered. That is the shape this programme has
    /// produced more than ten times, and it passes for ever because the list
    /// and the thing checking it move together.
    /// [`a_table_that_gains_an_organisation_is_noticed`] is the proof that
    /// this one does not.
    #[tokio::test]
    async fn every_org_bearing_table_is_covered_or_excused() {
        let (db, _) = Db::open_for_test_owned().await.unwrap();
        let pool = db.pool().unguarded();

        let covered = covered();
        let excused = excused();
        let unaccounted: Vec<String> = org_bearing(&pool)
            .await
            .into_iter()
            .filter(|t| !covered.contains(t) && !excused.contains(t))
            .collect();

        assert!(
            unaccounted.is_empty(),
            "{} table(s) carry an organisation and this programme has said \
             nothing about them: {unaccounted:?}.\n\nEither give each one a \
             block in `isolation/surfaces.rs` — one edit, and it gets a test, \
             a place in the fixture and a row in the audit — or add it to \
             `isolation::inventory::EXCUSED` with the reason it does not need \
             one. A table arriving here means a migration added an `org_id` \
             and nobody came back to the inventory, which is what this check \
             is for.",
            unaccounted.len()
        );
    }

    /// **That the check above comes from the catalogue, demonstrated rather
    /// than asserted.**
    ///
    /// A coverage test that enumerates a hand-written list and checks that
    /// list is covered cannot fail. So this makes a table with an `org_id` in
    /// the test's own schema — no list anywhere edited, no migration — and
    /// asks the same function the check above asks. It has to come back
    /// naming it.
    ///
    /// The schema belongs to this test and goes with it, so nothing else sees
    /// the table.
    #[tokio::test]
    async fn a_table_that_gains_an_organisation_is_noticed() {
        let (db, _) = Db::open_for_test_owned().await.unwrap();
        let pool = db.pool().unguarded();

        assert!(
            !org_bearing(&pool).await.contains("a_table_nobody_declared"),
            "something has already made this table"
        );

        sqlx::query(
            "CREATE TABLE a_table_nobody_declared \
               (id text PRIMARY KEY, org_id text NOT NULL)",
        )
        .execute(&pool)
        .await
        .expect("a table that gains an organisation");

        assert!(
            org_bearing(&pool).await.contains("a_table_nobody_declared"),
            "a table carrying an `org_id` was added to the schema and the \
             inventory did not see it. Everything in this module rests on the \
             set coming from the catalogue — if it has gone back to a list, \
             every other check here passes for ever"
        );
        assert!(
            !covered().contains("a_table_nobody_declared")
                && !excused().contains("a_table_nobody_declared"),
            "and nothing covers or excuses it, so \
             `every_org_bearing_table_is_covered_or_excused` would have failed"
        );
    }

    /// An excuse names a table that exists, carries an organisation, and is
    /// not also covered.
    ///
    /// **A stale excuse is how a list rots.** One for a table that was
    /// renamed, or that has since got a surface, reads as a considered
    /// judgement and is nothing of the sort — and the next reader takes the
    /// rest of the file on the same trust.
    #[tokio::test]
    async fn no_excuse_is_stale() {
        let (db, _) = Db::open_for_test_owned().await.unwrap();
        let pool = db.pool().unguarded();
        let bearing = org_bearing(&pool).await;
        let covered = covered();

        let mut wrong = Vec::new();
        let mut seen = BTreeSet::new();
        for one in EXCUSED {
            if !seen.insert(one.table) {
                wrong.push(format!("{} is excused twice", one.table));
            }
            if !bearing.contains(one.table) {
                wrong.push(format!(
                    "{} is excused and the schema has no org-bearing table of that name",
                    one.table
                ));
            }
            if covered.contains(one.table) {
                wrong.push(format!(
                    "{} is excused and also planted in by a surface — delete the excuse",
                    one.table
                ));
            }
            if one.reason.trim().is_empty() {
                wrong.push(format!("{} is excused with no reason", one.table));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The gap list only gets shorter.
    ///
    /// [`Why::Unproven`] is the honest answer for a table that filters
    /// everywhere and has nothing asserting that it does. It is also the
    /// cheapest way to make this file go green, which is how a default dies.
    /// So the count has a ceiling, and raising it is a deliberate edit with a
    /// pull request behind it.
    #[test]
    fn the_gap_list_only_gets_shorter() {
        let gaps: Vec<&str> = EXCUSED
            .iter()
            .filter(|e| e.why == Why::Unproven)
            .map(|e| e.table)
            .collect();
        assert!(
            gaps.len() <= GAPS,
            "{} org-bearing tables are excused as unproven and the ceiling is \
             {GAPS}: {gaps:?}. An entry here is a table nothing asserts about \
             — if you are adding one, write the surface instead; if the \
             ceiling genuinely has to move, say which table and why in the \
             pull request body",
            gaps.len()
        );
    }

    /// Every table with no `org_id` is enumerated, and nothing is enumerated
    /// that is not.
    ///
    /// Both directions, from the catalogue. The first half catches a new
    /// child table nobody assessed; the second catches an entry left behind
    /// by a table that went away or that gained an organisation of its own.
    #[tokio::test]
    async fn every_table_without_an_organisation_is_enumerated() {
        let (db, _) = Db::open_for_test_owned().await.unwrap();
        let pool = db.pool().unguarded();

        let declared: BTreeSet<String> = INHERITED
            .iter()
            .map(|i| i.table.to_string())
            .chain(UNREACHED.iter().map(|u| u.table.to_string()))
            .collect();
        assert_eq!(
            declared.len(),
            INHERITED.len() + UNREACHED.len(),
            "a table is in both the inherited and the unreached inventory"
        );

        let actual = without_an_organisation(&pool).await;

        let unassessed: Vec<&String> = actual.difference(&declared).collect();
        assert!(
            unassessed.is_empty(),
            "{} table(s) carry no organisation and nothing in \
             `isolation::inventory` says what holds them to one: \
             {unassessed:?}. Add each to `INHERITED` with the org-bearing \
             table it reaches and how a query actually gets at it, or to \
             `UNREACHED` with why there is no route.",
            unassessed.len()
        );

        let gone: Vec<&String> = declared.difference(&actual).collect();
        assert!(
            gone.is_empty(),
            "{gone:?} are enumerated here and the schema has no such table \
             without an organisation. Either it was removed, or it gained an \
             `org_id` — in which case it belongs in a surface or in `EXCUSED`, \
             not here"
        );
    }

    /// Each inherited table really does reach the parent it claims, at the
    /// distance it claims.
    ///
    /// **An assessment is only worth what the relationship under it is.** An
    /// entry saying "read through `artifacts`" is a judgement about how
    /// exposed the table is; if the foreign key it rests on has gone, the
    /// judgement has gone with it — silently, because prose does not fail.
    #[tokio::test]
    async fn every_inherited_table_reaches_the_parent_it_names() {
        let (db, _) = Db::open_for_test_owned().await.unwrap();
        let pool = db.pool().unguarded();

        let keys: Vec<(String, String)> = sqlx::query(
            "SELECT child.relname::text AS child, parent.relname::text AS parent
               FROM pg_constraint con
               JOIN pg_class child ON child.oid = con.conrelid
               JOIN pg_class parent ON parent.oid = con.confrelid
               JOIN pg_namespace n ON n.oid = child.relnamespace
              WHERE con.contype = 'f' AND n.nspname = current_schema()",
        )
        .fetch_all(&pool)
        .await
        .expect("asking the catalogue for the foreign keys")
        .into_iter()
        .map(|r| (r.get("child"), r.get("parent")))
        .collect();

        let bearing = org_bearing(&pool).await;
        let mut wrong = Vec::new();
        for one in INHERITED {
            if !bearing.contains(one.parent) {
                wrong.push(format!(
                    "{} says it reaches {}, which carries no organisation itself",
                    one.table, one.parent
                ));
                continue;
            }
            // Breadth-first: `seen` holds everything reachable in at most
            // `hop` steps, so the first hop at which the parent appears is
            // the shortest distance to it.
            let mut seen: BTreeSet<&str> = BTreeSet::from([one.table]);
            let mut measured = None;
            for hop in 1..=4u8 {
                let next: BTreeSet<&str> = keys
                    .iter()
                    .filter(|(child, _)| seen.contains(child.as_str()))
                    .map(|(_, parent)| parent.as_str())
                    .collect();
                if next.contains(one.parent) {
                    measured = Some(hop);
                    break;
                }
                if next.is_subset(&seen) {
                    break;
                }
                seen.extend(next);
            }
            match measured {
                Some(hops) if hops == one.hops => {}
                Some(hops) => wrong.push(format!(
                    "{} says it reaches {} in {} hop(s) and the catalogue says {hops}",
                    one.table, one.parent, one.hops
                )),
                None => wrong.push(format!(
                    "{} says it reaches {} and there is no foreign-key route to it",
                    one.table, one.parent
                )),
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Nothing is in two inventories.
    #[tokio::test]
    async fn a_table_is_in_exactly_one_inventory() {
        let (db, _) = Db::open_for_test_owned().await.unwrap();
        let pool = db.pool().unguarded();
        let bearing = org_bearing(&pool).await;

        let enumerated: BTreeSet<&str> = INHERITED
            .iter()
            .map(|i| i.table)
            .chain(UNREACHED.iter().map(|u| u.table))
            .collect();
        let both: Vec<&&str> = enumerated
            .iter()
            .filter(|t| bearing.contains(**t))
            .collect();
        assert!(
            both.is_empty(),
            "{both:?} carry an `org_id` and are also enumerated as reaching one \
             through a parent. A table that gained an organisation belongs in a \
             surface or in `EXCUSED`"
        );
    }

    /// Every entry says what it holds, so the list reads as something to act
    /// on rather than as data for a test.
    #[test]
    fn every_entry_says_what_it_holds() {
        for one in INHERITED {
            assert!(!one.holds.trim().is_empty(), "{} holds nothing", one.table);
            assert!(!one.note.trim().is_empty(), "{} has no note", one.table);
        }
        for one in UNREACHED {
            assert!(!one.holds.trim().is_empty(), "{} holds nothing", one.table);
            assert!(!one.why.trim().is_empty(), "{} has no reason", one.table);
        }
    }

    /// What a reader wants out of this module, printed rather than asserted.
    ///
    /// `cargo test -p ft-server --lib inventory::tests::the_inventory --
    /// --nocapture` prints the three lists with their assessments. It exists
    /// because the decision this ticket deliberately does not make — whether
    /// the inherited tables get policies of their own — is one somebody has
    /// to make with the list in front of them, and a list that is only
    /// readable by opening a Rust file is one fewer person reads.
    #[tokio::test]
    async fn the_inventory() {
        let (db, _) = Db::open_for_test_owned().await.unwrap();
        let pool = db.pool().unguarded();
        let bearing = org_bearing(&pool).await;
        let covered = covered();

        println!("\n{} tables carry an organisation.\n", bearing.len());
        println!("  covered by a surface ({}):", covered.len());
        for one in &covered {
            println!("    {one}");
        }
        println!("\n  excused ({}):", EXCUSED.len());
        for one in EXCUSED {
            println!("    {:<28} {:?}", one.table, one.why);
        }
        println!(
            "\n{} tables reach an organisation only through a foreign key:",
            INHERITED.len()
        );
        for one in INHERITED {
            println!(
                "    {:<22} -> {:<18} {} hop(s)  {:?}",
                one.table, one.parent, one.hops, one.reached
            );
        }
        println!("\n{} reach none at all:", UNREACHED.len());
        for one in UNREACHED {
            println!("    {}", one.table);
        }
        println!();
    }
}
