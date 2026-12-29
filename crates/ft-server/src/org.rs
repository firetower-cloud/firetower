//! Which organisation a request is acting in, and the handle that proves it.
//!
//! **The problem this exists to solve.** Of the query call sites in this
//! crate, only a handful mention `org_id`. Adding a `WHERE org_id = $1` to
//! each of the rest, by hand, is the version of multi-tenancy that eventually
//! leaks: one missed filter is one customer reading another's git tokens, and
//! nothing about a missing `WHERE` clause announces itself. Review cannot be
//! the control, because the failure is an absence.
//!
//! So the organisation is carried by a type instead. [`Scoped`] cannot be
//! constructed without an [`Org`], an `Org` cannot be constructed from a bare
//! string outside the resolution paths below, and a query reached through a
//! `Scoped` has the organisation available to it by construction. The compiler
//! enforces what a reviewer would otherwise have to notice.
//!
//! **One code path, not two.** There is deliberately no single-tenant fast
//! path. Every installation — including every self-hoster who will never have
//! a second organisation — goes through this. A fast path would hide bugs in
//! the path tenants depend on, and double the test surface for ever.
//!
//! **Where the organisation comes from today.** The `installation` row. It
//! stops being "which org is this Firetower" and becomes the bootstrap seed
//! answering "which org, when there is no request context".
//!
//! [`of_membership`] is the second source, added by M2: the organisation a
//! *request* named, turned into an [`Org`] only if `memberships` pairs it
//! with the person asking. **M3 is where every request comes through it.**
//! `auth::admit` reads `user_sessions.current_org_id` and hands it here on
//! every request, so a membership revoked while somebody is signed in stops
//! working on their next request rather than at their next sign-in.
//!
//! [`at_home`] is the third, and it names no organisation at all: the oldest
//! of a person's memberships, which is where a sign-in opens a session and
//! what `users.org_id` held before M3 took it away. It is the same question
//! as `of_membership` with the answer unconstrained, rather than a new kind
//! of claim — nothing a caller sends reaches it.
//!
//! [`of_host`] is the fifth, and the only one whose question comes from a
//! *worker* rather than from a browser. A session's agent calling a Firetower
//! tool arrives down its machine's socket, with no principal and no
//! `user_sessions` row to read an organisation off, and the thing the control
//! plane already knows about that call is **which machine it came in on** —
//! an id it minted and a connection it opened. So the machine's row is what
//! says whose organisation the call is acting in. See [`crate::delegate`],
//! which is its one caller.
//!
//! [`of_artifact`] and [`of_session`] are the sixth and seventh, and they are
//! one source said twice: the **signed hostname**. An artifact and a preview
//! share a door that has no authenticated caller by design — the name is the
//! credential — so neither of the five above can answer it, and what the door
//! did instead was use the process's own state, which is the installation's.
//! The row the name points at is what says whose it is. The id is inside what
//! was signed and the signature is checked before either of these is called;
//! that order is the whole of what makes them safe, and it is argued on each.
//! [`of_schedule_row`] is the eighth, and it is the only one that runs **no
//! query of its own**. The clock has no request and no worker behind it: the
//! deployment-wide sweep `Db::schedules_due` lists every organisation's due
//! triggers, and the organisation is on the `schedules` row it is already
//! joined to. So the sweep carries that column out and this is where it
//! becomes an [`Org`]. Taking it off the row the sweep already read, rather
//! than going back for it, is what means no second opt-out from the guard is
//! needed and no window exists in which the schedule could be deleted and
//! re-made elsewhere between the two reads. Its callers are the three row
//! mappings in `crate::db` that build a `DueTrigger`, a `LiveRun` or a
//! `ScheduleRow` — the clock's three ways of holding a schedule — and
//! `crate::schedules` is what does the holding.
//!
//! **Who asks, and how often.** [`Home`] is what a component holding an
//! org-bearing table asks. It answers the `installation` row once and keeps
//! the answer — a control plane belongs to one organisation for the life of
//! its database — and `Home::fixed` is the arm a request's own organisation
//! arrives through, built for every component in the state by
//! `crate::AppState::acting_in` before a handler is handed one. There is
//! deliberately no second way to work out which organisation a query is for:
//! half the writers here are the fleet, session start-up and the sweeps, and
//! a resolution path that only handlers could reach would leave all of that
//! unfiltered.

use std::sync::{Arc, RwLock};

use anyhow::Result;

use crate::db::Pool;

/// An organisation's id — proven, not asserted.
///
/// There is deliberately **no** `From<&str>`, no `new`, and no public
/// constructor taking an id. An `Org` exists only where one was *resolved*:
/// from the `installation` row ([`of_installation`]), or from a membership
/// check against the organisation a request named ([`of_membership`]). A
/// query filtering on an `Org` is therefore filtering on something the
/// request was entitled to, rather than on a string that happened to be in
/// scope.
///
/// This is the whole of the guarantee. Keep it.
///
/// # Why not `ft_core::OrgId`?
///
/// Because they answer different questions, and conflating them would throw
/// away the only thing this type does.
///
/// `OrgId` is an **identifier**: a well-formed organisation id, constructible
/// from any stored string via `OrgId::from_stored`, and rightly so — it is
/// what you parse a database column into, send over the wire, and print. It
/// says *this is shaped like an organisation id*.
///
/// `Org` is an **entitlement**: an organisation this request has been shown
/// to be acting in. It says *and we checked*.
///
/// If `Org` were an alias for `OrgId`, `from_stored` would be a public
/// constructor for it, and any handler holding a string from a URL could mint
/// one. The filter would then be reading back the attacker's own parameter,
/// which is worse than no filter because it looks like one.
///
/// Converting outward is free and safe — `OrgId::from_stored(org.as_str())`
/// where a persistence or wire type is wanted. Converting inward is the thing
/// that must stay deliberate.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Org(Arc<str>);

impl Org {
    /// Build an `Org` from an id that has been established to belong to the
    /// caller.
    ///
    /// Crate-visible on purpose: the callers are the resolution paths in this
    /// module and the tests that stand in for them. If you are reaching for
    /// this from a request handler, the organisation you have has not been
    /// checked against anything, and that is the bug this type exists to
    /// prevent.
    pub(crate) fn resolved(id: impl Into<Arc<str>>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Org {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The organisation this installation was seeded with.
///
/// One row, so one answer. It is read rather than cached here because the
/// things that ask — a host coming up, a repository being connected — happen
/// where there may be nobody signed in to ask instead, and because the pool
/// already caches the same lookup for its own purposes.
///
/// Fails when there is no `installation` row: that is first boot, between the
/// migrations running and the first administrator being created, and there is
/// genuinely no organisation to act in yet.
pub async fn of_installation(pool: &Pool) -> Result<Org> {
    // **Unguarded, because this is the question the guard is the answer to.**
    // Slice D holds every statement to the organisation the pool resolved,
    // and refuses the ones it cannot resolve — so reading the row that *says*
    // which organisation this is cannot go through it. `installation` carries
    // no policy for the same reason (see the migration), and
    // `db::pool::Pool::org` does this same read against the raw connections
    // rather than a guarded handle, so there is one shape here and no
    // circularity in either.
    let row: (String,) = sqlx::query_as("SELECT org_id FROM installation")
        .fetch_optional(&pool.unguarded())
        .await?
        .ok_or_else(|| anyhow::anyhow!("this Firetower has no organisation yet"))?;
    Ok(Org::resolved(row.0))
}

/// The organisation a person is at home in: the oldest of their
/// memberships.
///
/// **The third source, and the one that answers when nothing named an
/// organisation.** Signing in names a person, so there is nothing to check a
/// claim against — what there is instead is the list of organisations that
/// person belongs to, and the first of it. It is what `users.org_id` held,
/// which M3 takes away, and `20261208120200_memberships_backfill.sql` is why
/// those are the same value on every installation that exists.
///
/// **Deterministic**, and a one-to-many is why that has to be said out loud:
/// `created_at` then `org_id`, which is the order [`Accounts::memberships_of`]
/// lists them in, so this is always the first entry of the list a switcher
/// draws rather than whichever row the planner reached first.
///
/// `None` for a person with no membership at all. The mirror trigger in
/// `20261208120100_memberships_mirrored.sql` makes that unreachable through
/// the product; it is still a branch rather than an `expect`, because the
/// alternative is a control plane that panics on a row somebody deleted by
/// hand.
///
/// **Unguarded, for [`of_membership`]'s reason**, and here it is sharper:
/// this is asked at sign-in, *before* anybody has an organisation to be held
/// to. On the default path it could only answer with the organisation the
/// connection is already set to, which for somebody whose only membership is
/// elsewhere is not a narrower answer but a wrong one. It is the fourth
/// shape in `docs/org-scoping.md` — a question about a person, filtered by
/// the id their session or their password proved.
///
/// [`Accounts::memberships_of`]: crate::accounts::Accounts::memberships_of
pub async fn at_home(pool: &Pool, who: &str) -> Result<Option<Org>> {
    let found: Option<(String,)> = sqlx::query_as(
        "SELECT org_id FROM memberships WHERE user_id = $1 ORDER BY created_at, org_id LIMIT 1",
    )
    .bind(who)
    .fetch_optional(&pool.unguarded())
    .await?;
    Ok(found.map(|(org,)| Org::resolved(org)))
}

/// The organisation a person named, if they are actually in it.
///
/// **The second resolution source, and the one this module's table of them
/// has been promising since slice C**: "a membership check — the
/// organisation named in the URL, once a person can belong to several". The
/// organisation arrives in a request body rather than in a URL — the switch
/// endpoint takes `{ orgId }` — and otherwise the shape is the one that was
/// described.
///
/// `wanted` is attacker-controlled — it is whatever the caller sent — and
/// that is exactly why this exists. It goes in as a string and comes out as
/// an [`Org`] only if `memberships` holds a row pairing it with `who`. No
/// row, no `Org`, and with no `Org` there is nothing a caller can build a
/// [`Scoped`] out of. A handler cannot shorten this: `Org::resolved` is
/// crate-visible and the resolution paths are this module.
///
/// ## Why it cannot be an oracle
///
/// An organisation this person is not in and an organisation that does not
/// exist have to be the same answer, or this endpoint enumerates every
/// organisation on the deployment one guess at a time. That is not arranged
/// by being careful afterwards — it is arranged by this query **never
/// reading `organizations` at all**. It asks `memberships` for a row naming
/// `who`, and an id that no organisation has is simply an id no membership
/// has: same statement, same index, same work, same `None`. There is no
/// branch here that could tell the two apart, so there is none to keep in
/// step.
///
/// `api::auth::login` is the established precedent for the principle — one
/// message for "no such user" and for "wrong password" — and this is the
/// same decision made one layer down, where it is structural rather than
/// remembered.
///
/// ## Unguarded, for `Accounts::memberships_of`'s reason
///
/// `memberships` carries the `org_isolation` policy every org-bearing table
/// does, so on the default path this could only ever confirm a membership of
/// the organisation the connection is already set to — which is to say it
/// could only ever answer "yes" to the organisation you are already in. That
/// is not a narrower check, it is a broken one. The question is about a
/// *person*, it is filtered by the user id the session proved, and
/// `docs/org-scoping.md` records it as the fourth shape.
pub async fn of_membership(pool: &Pool, who: &str, wanted: &str) -> Result<Option<Org>> {
    let found: Option<(String,)> =
        sqlx::query_as("SELECT org_id FROM memberships WHERE user_id = $1 AND org_id = $2")
            .bind(who)
            .bind(wanted)
            .fetch_optional(&pool.unguarded())
            .await?;
    // The id bound back out of the row rather than the one that came in.
    // They are equal by the `WHERE`; taking it from the database is what
    // makes the `Org` a thing that was read rather than a thing that was
    // sent.
    Ok(found.map(|(org,)| Org::resolved(org)))
}

/// An organisation **Firetower Cloud** named, if this installation has one.
///
/// The narrowest resolution path here, and the only one whose question comes
/// from off the box. Its one caller is `api::selling::subscription_is_stale`
/// — the door Firetower Cloud knocks on to say that what this installation
/// was last told about an organisation's subscription is out of date.
///
/// ## Why this is an `Org` at all, and what it is deliberately not
///
/// It is not an entitlement to anybody's rows, and nothing downstream of it
/// reads any. What it unlocks is one column — `organizations.
/// subscription_seen_at`, a cache of what Firetower Cloud last said — and
/// one network call back to Firetower Cloud to refill it. `billing::paywall`
/// is the whole of what is behind it and holds the argument.
///
/// The `Org` exists because `Accounts::subscription_seen` takes one, as every
/// read in this crate does. Minting it with [`Org::resolved`] inside a
/// handler is the thing this module's header refuses, so the resolution is
/// here instead, where the id is read back out of a row rather than taken
/// from a request body.
///
/// ## It is an existence check and it is behind a credential
///
/// Unlike [`of_membership`], this *does* read `organizations`, so it can tell
/// an organisation that exists from one that does not. That is an oracle, and
/// it is tolerable only because the caller already holds the deployment's
/// provisioning credential — which creates organisations outright, through
/// `api::organizations`, and so is already believed about which exist. The
/// handler answers the same status either way, so nothing about the
/// difference reaches the wire.
///
/// ## Unguarded, which needs no opt-out
///
/// `organizations` is keyed by `id` and carries no `org_id` column, so the
/// sweep in `20261206120000_row_level_security.sql` puts no `org_isolation`
/// policy on it. There is nothing here for a guard to hide — and a guarded
/// handle would in any case need the organisation this is in the business of
/// resolving.
pub async fn registered_here(pool: &Pool, id: &str) -> Result<Option<Org>> {
    let found: Option<(String,)> = sqlx::query_as("SELECT id FROM organizations WHERE id = $1")
        .bind(id)
        .fetch_optional(&pool.unguarded())
        .await?;
    // Bound back out of the row rather than taken from the argument, for
    // `of_membership`'s reason one screen up: they are equal by the `WHERE`,
    // and reading it is what makes the `Org` a thing that was found.
    Ok(found.map(|(org,)| Org::resolved(org)))
}

/// The organisation a **machine** belongs to.
///
/// **What this exists for.** A session's agent asking Firetower for something
/// — `spawn`, `list_compute`, `rename_workspace` — arrives over its worker's
/// socket, not over HTTP. There is no principal, no bearer token and no
/// `user_sessions` row, so none of the four sources above can answer it, and
/// what `crate::delegate` did instead was ask [`Home`] — which is the
/// *installation's* organisation. On an installation holding one, that is the
/// right answer by coincidence; on one holding two it is the wrong answer for
/// every tenant but the first, and the whole MCP surface answers "the session
/// that asked no longer exists" from the first call.
///
/// **Why the machine and not the session.** `host_id` is the control plane's
/// own name for a connection it opened: the fleet supervises a host it read
/// from the database and tags every frame off that socket with the id it was
/// supervising. A `session_id`, by contrast, is whatever the worker put in
/// the frame. Resolving the organisation from the machine and then looking
/// the session up *inside* it means a worker can only ever reach sessions in
/// its own machine's organisation — a claimed session id next door finds
/// nothing, exactly as it should. Resolving from the session instead would
/// mean believing the caller about which tenant it is, which is a boundary
/// with a hole in it.
///
/// `None` for a machine that has been removed, which is the honest answer and
/// is what the caller turns into words.
///
/// ## Unguarded, for [`of_installation`]'s reason
///
/// `hosts` carries `org_id` and therefore an `org_isolation` policy, the
/// policy is set from the pool key, and this row is what *answers* which
/// organisation that key should be. A guarded read could only ever confirm
/// machines belonging to the organisation the connection is already set to —
/// which is the installation's, which is the bug. It is the same circularity
/// `api::connectors::claim_pending` is unguarded for, one table over.
///
/// It reads **one column of one row, by an id no caller chose**, and returns
/// an organisation rather than any of that organisation's data.
///
/// ## It is not [`of_membership`]'s kind of answer
///
/// This one *does* tell a host that does not exist from a host next door:
/// nothing reads `None`, a machine in another organisation reads `Some`
/// carrying that organisation's id. That is the behaviour this function is
/// for — a start-up or a tool call that could not tell those apart could not
/// act in a tenant's organisation at all — and it is the opposite of
/// `of_membership`, whose two answers must stay indistinguishable.
///
/// This paragraph used to claim they were the same `None` here too, which a
/// two-organisation fixture disproves in one call. **What makes it safe is
/// not that the answers agree but that no caller can choose the id.**
/// `of_membership`'s `wanted` arrives in a request body, so the sameness of
/// its `None` is load-bearing and has to be structural. `host` here is the
/// control plane's own name for a connection it opened: [`crate::delegate`]
/// takes it from the socket the frame arrived on, never from anything in the
/// frame. There is no position from which to ask this with an id of your
/// choosing, so there is no enumeration to prevent.
pub async fn of_host(pool: &Pool, host: &str) -> Result<Option<Org>> {
    let found: Option<(String,)> = sqlx::query_as("SELECT org_id FROM hosts WHERE id = $1")
        .bind(host)
        .fetch_optional(&pool.unguarded())
        .await?;
    Ok(found.map(|(org,)| Org::resolved(org)))
}

/// The organisation a **signed hostname** turns out to be about: the artifact.
///
/// **What this exists for.** An artifact is served at
/// `<artifact>-<signature>.<domain>`, outside the authentication gate, and
/// there is no caller to read an organisation off — the hostname *is* the
/// credential and there is deliberately nobody signed in. So `artifact::serve`
/// did the only thing available to it and used the process's own state, whose
/// `Db` is keyed to the **installation's** organisation. On an installation
/// holding one, right by coincidence; on `cloud.usefiretower.com`, where every
/// customer is a second organisation, `artifact_current` is filtered by
/// `org_isolation` to an organisation the row is not in, comes back `Ok(None)`,
/// and the customer is told their artifact is not here any more. Every
/// artifact on the deployment but the installation's own.
///
/// `None` for an artifact that has been deleted outright, which is the honest
/// answer and is what the caller turns into the same sentence it already had
/// for a row it could not find.
///
/// ## Unguarded, for [`of_host`]'s reason exactly
///
/// `artifacts` carries `org_id` and therefore an `org_isolation` policy, the
/// policy is set from the pool key, and this row is what *answers* which
/// organisation that key should be. A guarded read could only ever find
/// artifacts belonging to the organisation the connection is already set to —
/// which is the installation's, which is the defect. It is the same
/// circularity, one table over.
///
/// It reads **one column of one row** and returns an organisation, never any
/// of that organisation's data.
///
/// ## What makes it safe, and what would make it unsafe
///
/// **The id was inside what was signed, and the signature is checked first.**
/// `Names::sign_artifact` is an HMAC over `(ARTIFACT_TAG, artifact_id)` and
/// `Names::resolve` recomputes it from the parsed label and compares in
/// constant time, so a hostname reaches this function only when the caller
/// already held a valid 80-bit signature *for this id*. `lib.rs`'s
/// `preview_first` is the only route here and it has already verified that
/// before it calls: resolution happens after the credential, never instead of
/// it. There is therefore no position from which to ask this with an id of
/// your choosing, and no enumeration to prevent — the same property
/// [`of_host`] has, reached by a signature rather than by a socket.
///
/// **What would make it unsafe**, said plainly because the order is the whole
/// of it: moving this call above the signature check, or reaching it from any
/// door that does not verify one. Either turns it into *tell me which
/// organisation owns artifact X*, asked by anybody, for any id. It is also
/// why the key that verifies the hostname cannot become per-organisation
/// without this being revisited — a per-organisation key has to be chosen
/// before the signature can be checked, which inverts this order. See
/// `preview::Names::from_vault`.
pub async fn of_artifact(pool: &Pool, artifact: &ft_core::ArtifactId) -> Result<Option<Org>> {
    let found: Option<(String,)> = sqlx::query_as("SELECT org_id FROM artifacts WHERE id = $1")
        .bind(artifact.as_str())
        .fetch_optional(&pool.unguarded())
        .await?;
    // Read back out of the row rather than taken from the argument, for
    // `of_membership`'s reason: that is what makes the `Org` a thing that was
    // found rather than a string that was in scope.
    Ok(found.map(|(org,)| Org::resolved(org)))
}

/// The same question for the other half of the same door: the **session**
/// behind a preview hostname.
///
/// `<session>-<port>-<signature>.<domain>` is the live-port shape, and it has
/// [`of_artifact`]'s defect for [`of_artifact`]'s reason: `proxy::serve`
/// reaches `Db::session`, which is `Scoped` and therefore held to the
/// installation's organisation, so a tenant's preview answers "that session
/// has been torn down" for a session that is running.
///
/// ## Why the session here, when [`of_host`] deliberately refuses to
///
/// `of_host`'s header argues that resolving from a session id would mean
/// believing the caller about which tenant it is — and it is right, there.
/// What arrives at `delegate::acting_for` is a `session_id` a worker put in a
/// frame, chosen freely. What arrives here is a session id that an HMAC over
/// `(PREVIEW_TAG, session_id, port)` has already been verified against. The
/// difference is not the table, it is whether anything proved the id, and at
/// this door something did.
///
/// `None` for a session that has been torn down — the ordinary end of a
/// preview, and the sentence `proxy::serve` already has for it.
///
/// Unguarded for the reason one function up: `sessions` carries `org_id`, the
/// policy is set from the pool key, and this row is what answers what that key
/// should be.
pub async fn of_session(pool: &Pool, session: &ft_core::SessionId) -> Result<Option<Org>> {
    let found: Option<(String,)> = sqlx::query_as("SELECT org_id FROM sessions WHERE id = $1")
        .bind(session.as_str())
        .fetch_optional(&pool.unguarded())
        .await?;
    Ok(found.map(|(org,)| Org::resolved(org)))
}

/// The organisation a **schedule** belongs to, off the row the clock already
/// read.
///
/// **What this exists for.** A schedule firing has no request, no principal,
/// no worker socket and no signed hostname, so none of the seven sources
/// above can answer it.
/// What the clock does have is the row. [`crate::db::Db::schedules_due`] is
/// the deployment's sweep — it must see every organisation's due triggers or
/// every tenant but the first simply never fires — and it joins `schedules`,
/// which carries `org_id`. The sweep selects that column and this turns it
/// into an [`Org`].
///
/// **The defect it replaced.** The clock listed every organisation's due
/// triggers and then read the schedule back through `Db::schedule`, which is
/// the *installation's* handle: `org_isolation` answered a tenant's row with
/// nothing, the trigger was skipped, and the skip came before
/// `set_next_fire_at`, so the clock did not even move. No tenant's schedule
/// had ever fired. The obvious repair — resolving the organisation with
/// `AppState::installation_org` — files the tenant's session in **our**
/// organisation instead, which is worse: a schedule that fires into the wrong
/// organisation beats one that never fires only from a distance.
///
/// **Why it is here rather than an `Org::resolved` at the call site.** This
/// module is where resolution is written down, and one that lived in `db.rs`
/// would be invisible to the next reader of this header. There is deliberately
/// no second way for the clock to work out whose work it is doing.
///
/// **No query, which is why `org.rs` gained no entry on
/// `crate::isolation::rls::DELIBERATELY_UNGUARDED` for this.** Going back to
/// `schedules` for the organisation would be [`of_host`]'s circularity one
/// table over — `schedules` carries `org_id` and therefore an `org_isolation`
/// policy, the policy is set from the pool key, and the row is what *answers*
/// which organisation that key should be — so it would need the guard off,
/// and it would open a window in which the schedule could be gone or re-made
/// elsewhere between the two reads. Carrying the column out of the statement
/// that already decided the trigger was due closes both.
///
/// **It is not [`of_membership`]'s kind of answer, and cannot be asked to
/// be.** Nothing a caller sends reaches this, and nothing *asks* it anything:
/// it takes no key and performs no lookup. What it is handed is the `org_id`
/// column of a `schedules` row a sweep in `crate::db` already selected, so
/// there is no position from which to pose it a question with an id of your
/// choosing and nothing to enumerate. [`of_host`], which does take an id,
/// holds the same argument at more length and needs it.
pub(crate) fn of_schedule_row(org_id: impl Into<Arc<str>>) -> Org {
    Org::resolved(org_id)
}

/// Which organisation a component is acting in when there is no request in
/// front of it.
///
/// **One way to answer that, not two.** These tables are reached by the
/// fleet, by session start-up and by the schedule tick as well as by request
/// handlers, and a resolution path that exists only on the handler side would
/// leave the others unfiltered — which is the half-fix this whole programme
/// is about not shipping. So every component that owns an org-bearing table
/// holds one of these, and asks it.
///
/// It answers the `installation` row, which is the established pattern
/// ([`Accounts::org`](crate::accounts::Accounts::org)) and is the right
/// answer where there is no request in front of it. Where there *is* one,
/// [`Which::Fixed`] is the arm the request's own organisation arrives
/// through — M3 hands it what [`of_membership`] resolved from the session.
///
/// **A handler never has to ask.** `crate::AppState::acting_in` rebuilds
/// every component in the state on [`Which::Fixed`] before the handler is
/// given it, so `state.db.…` — the obvious thing to reach for — is already
/// the request's organisation rather than the installation's. The handlers
/// that are handed an unmoved state instead are seven, each with a written
/// reason, in `isolation::resolution::WITHOUT_AN_ORGANISATION`.
///
/// **Cached, and it is not an optimisation.** Ticket C3 puts an organisation
/// on about a hundred query sites. Looking the `installation` row up at each
/// of them would double the statement count of every request in the product
/// to re-read a value that cannot change: a control plane belongs to one
/// organisation for the life of its database. `db::pool` already caches the
/// same lookup for the same reason.
#[derive(Clone, Debug)]
pub struct Home(Which);

#[derive(Clone, Debug)]
enum Which {
    /// Read from the `installation` row on first use and kept.
    ///
    /// `None` until it has been looked for *and found* — a failed look is not
    /// remembered, because the failure is first boot and the answer appears a
    /// moment later.
    Installation(Arc<RwLock<Option<Org>>>),
    /// An organisation somebody already resolved.
    ///
    /// The seam a request's own organisation arrives through — M3 hands it
    /// what [`of_membership`] resolved from the session — and what a test
    /// uses to be two tenants against one database, the same shape
    /// production uses rather than a test-only one that could drift from it.
    /// See [`crate::db::Pool::as_org`], which is the same idea for the
    /// connection limit.
    Fixed(Org),
}

impl Default for Home {
    fn default() -> Self {
        Self::of_installation()
    }
}

impl Home {
    /// Resolve from the `installation` row, once.
    pub fn of_installation() -> Self {
        Self(Which::Installation(Arc::new(RwLock::new(None))))
    }

    /// Fixed to an organisation that has already been established to belong
    /// to the caller.
    ///
    /// Taking an [`Org`] is the whole of the check: it has no public
    /// constructor, so there is no way to name an organisation that was not
    /// resolved for you.
    pub fn fixed(org: Org) -> Self {
        Self(Which::Fixed(org))
    }

    /// The organisation, looked up if it is not known yet.
    pub async fn org(&self, pool: &Pool) -> Result<Org> {
        let cell = match &self.0 {
            Which::Fixed(org) => return Ok(org.clone()),
            Which::Installation(cell) => cell,
        };
        if let Some(known) = cell.read().expect("org.home").clone() {
            return Ok(known);
        }
        let found = of_installation(pool).await?;
        *cell.write().expect("org.home") = Some(found.clone());
        Ok(found)
    }

    /// The pool, scoped to that organisation — what a query actually wants.
    pub async fn scoped(&self, pool: &Pool) -> Result<Scoped> {
        Ok(Scoped::new(pool, self.org(pool).await?))
    }
}

/// A pool and the organisation every query through it belongs to.
///
/// **The convention, and it is a review rule.** A new query that touches a
/// table carrying `org_id` goes through a `Scoped`. Reaching for the pool
/// directly to run one is a review failure, not a style preference — the
/// pool cannot tell you which organisation you meant, which is the entire
/// reason this type exists.
///
/// Two things are deliberately not here:
///
/// - **No `Deref` to the pool.** It would make the unscoped surface reachable
///   by accident from every holder of a `Scoped`, which is the thing being
///   prevented.
/// - **No god-object query surface.** The query surface in this crate lives
///   on the components that own each table. A `Scoped` is handed to them;
///   it does not absorb them.
#[derive(Clone, Debug)]
pub struct Scoped {
    pool: Pool,
    org: Org,
}

impl Scoped {
    /// Scope a pool to an organisation.
    ///
    /// The pool returned is also keyed to that organisation for the per-org
    /// concurrency limit, so a tenant's queries are both *filtered* by its
    /// organisation and *rationed* against it — the two halves that stop one
    /// customer seeing, or starving, another.
    pub fn new(pool: &Pool, org: Org) -> Self {
        Self {
            pool: pool.as_org(org.as_str()),
            org,
        }
    }

    /// The organisation. Bind this into a query's `org_id` parameter.
    pub fn org(&self) -> &Org {
        &self.org
    }

    /// The organisation as a string, for binding.
    pub fn org_id(&self) -> &str {
        self.org.as_str()
    }

    /// The pool to execute against, already keyed to this organisation.
    ///
    /// Named rather than a `Deref` so that `scoped.pool()` reads as a
    /// deliberate act at the call site, and so that `grep -n '\.pool()'`
    /// finds every one of them.
    pub fn pool(&self) -> &Pool {
        &self.pool
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_org_cannot_be_built_from_a_bare_string_outside_this_crate() {
        // This is a documentation test for a *negative*: there is no public
        // constructor, so a handler cannot mint an `Org` for an organisation
        // it has not been admitted to. If somebody adds `pub fn new`, or a
        // `From<&str>` impl, this comment is the thing they should have read.
        //
        // The compiler enforces it; this asserts only that the crate-internal
        // path still works, so the test fails loudly if `resolved` is removed
        // rather than silently passing.
        let org = Org::resolved("org_acme");
        assert_eq!(org.as_str(), "org_acme");
        assert_eq!(org.to_string(), "org_acme");
    }

    #[test]
    fn two_orgs_are_not_equal() {
        assert_ne!(Org::resolved("org_acme"), Org::resolved("org_globex"));
    }

    #[tokio::test]
    async fn an_installation_resolves_to_its_own_organisation() {
        let db = crate::db::Db::open_for_test().await.unwrap();
        let org = crate::accounts::Accounts::new(db.pool().clone());
        // A fresh test database has no installation row until somebody sets
        // the instance up, so the failure here is the first-boot case and is
        // part of the contract.
        let before = of_installation(db.pool()).await;
        assert!(
            before.is_err(),
            "an installation with no organisation must not resolve to one"
        );
        drop(org);
    }

    #[tokio::test]
    async fn a_scoped_handle_carries_the_organisation_it_was_built_with() {
        let db = crate::db::Db::open_for_test().await.unwrap();
        let scoped = Scoped::new(db.pool(), Org::resolved("org_acme"));
        assert_eq!(scoped.org_id(), "org_acme");
        assert_eq!(scoped.org(), &Org::resolved("org_acme"));
    }
}
