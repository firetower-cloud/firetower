//! **Is a column joined to a table it does not reference?**
//!
//! `principals.id` and `users.id` held equal values on every installation
//! that existed before
//! `20261215120000_a_principal_is_a_membership.sql`, and both are `text`. So
//! a query could join one where the other was meant and be correct by
//! coincidence. One such join was in the product for months:
//!
//! ```text
//! invitations::outstanding
//!   LEFT JOIN users u ON u.id = i.invited_by      -- references principals
//! ```
//!
//! Right while the two ids coincide. Once an administrator of a second
//! organisation can invite somebody, `invited_by` is a principal id that is
//! no `users` row, the `LEFT JOIN` yields null, and the Invitations list
//! shows an outstanding invitation from nobody. No error — a blank name.
//!
//! **Neither a newtype nor a grep would have caught it.** There is no
//! parameter and no function signature in the defect: it is two table names
//! inside a SQL string, and `sqlx::query` takes a runtime string. A grep
//! finds the shapes you think to look for — this one was found by searching
//! for the *join* rather than for the column, and the two mirror-image
//! instances in `access::filed_under` were found by neither, because there
//! the column is called `user_id` and `added_by`.
//!
//! ## Why this is a Rust test and not the Python prototype
//!
//! `tools/audit/joined_to_the_wrong_table.py` is where the rule was worked
//! out and where its measurements live. It is not a gate and cannot cheaply
//! become one: `backend-ci.yml` has no Python step and no `psql` on the
//! runner — its postgres is a service container — so wiring it would mean
//! adding both. This repository already has the pattern for a
//! catalogue-driven check that needs neither. [`super::rls`] and
//! [`super::inventory`] ask `pg_constraint` and `pg_attribute` directly and
//! run on every pull request, so the rule lives here now and the prototype
//! stays as the instrument for an ad-hoc run against a live schema.
//!
//! **Two copies of one rule can drift, and saying so is not a fix.** What
//! stops it mattering is that this copy is the one with teeth: the prototype
//! reports, this refuses. If they disagree, this is right by definition, and
//! `tools/audit/joined_to_the_wrong_table.py`'s header says so at the top.
//!
//! ## How it decides
//!
//! For every `JOIN <t> <a> ON <x>.<c1> = <y>.<c2>` in the crate's SQL, where
//! one side is the joined table's primary key and the other declares a
//! foreign key, the join lands if and only if **every row of the referenced
//! table is also a row of the joined table**. That is a subset question the
//! catalogue can answer:
//!
//! * same table — fine;
//! * `FK(referenced.id) == joined` — fine, and bucketed separately in
//!   [`DECLARED_CHAIN`], because it lands *only while that foreign key
//!   exists*. That bucket is the hazard list for the release that drops
//!   `users_are_principals`;
//! * otherwise — a finding, unless it is in [`ALLOWED`] with a written
//!   reason.
//!
//! **The direction matters and getting it wrong makes the check useless.**
//! `users.id` references `principals(id)`, so every user id is a principal
//! id — but not every principal id is a user id, and that asymmetry *is* the
//! defect.
//!
//! ## The trap this nearly shipped with, twice
//!
//! **A detector is only trustworthy once it has been shown to find something
//! you already knew was there.** The first version of the subset rule treated
//! "both columns reference the same table" as safe. That is wrong by
//! direction, so `invitations.invited_by` and `users.id` both referencing
//! `principals` made the rule declare the known defect legitimate. It
//! reported **zero findings on a tree containing the defect it was written
//! for**: worthless, and reassuring, which is the worst pair.
//!
//! It then happened a second time from the other end. The catalogue query
//! named tables as `conrelid::regclass::text`, which renders
//! `audit_demo.users` outside the search path; nothing matched the bare names
//! parsed out of the SQL, every join was skipped as unresolvable, and the
//! output was again a confident zero. Two causes, one symptom.
//!
//! So this module has two guards that an ordinary ratchet would not:
//!
//! 1. [`the_rule_still_finds_the_defect_it_was_written_for`] runs the rule
//!    over a synthetic catalogue holding the historic join, and over the two
//!    legitimate shapes beside it. **It is the only assertion here that
//!    cannot pass by the parser falling silent**, which matters more now than
//!    it did when the rule was written: `invitations::outstanding` was fixed
//!    in the release before this one, so the live scan's finding count is
//!    zero and a broken scanner agrees with a clean tree;
//! 2. [`JOINS_AT_LEAST`] floors the number of joins the scan actually judged.
//!    A parser that stops matching does not report a problem, it reports
//!    nothing, and nothing is what success looks like.
//!
//! `tools/mutation/signin_policy.py` lists five traps that have each cost
//! this repository a day. This is the sixth, and it is the one specific to a
//! *static* check: a test that cannot fail announces itself by failing, and a
//! detector that finds nothing announces itself by finding nothing.

use std::collections::{BTreeMap, BTreeSet};

use crate::db::Db;

/// **Joins that the rule flags and that are meant to be flagged**, in
/// `DELIBERATELY_UNGUARDED`'s shape: one written reason each, and anything
/// not here is a finding.
///
/// A flagged join is not automatically a defect. The rule asks whether the
/// join is *guaranteed* to land, and a join that may legitimately miss — a
/// `LEFT JOIN` that is meant to, or one narrowed by a `WHERE` the rule cannot
/// see — is correct and still flagged.
///
/// `(file, joined table, its column, the other column, why)`.
const ALLOWED: &[(&str, &str, &str, &str, &str)] = &[
    (
        "access.rs",
        "teams",
        "id",
        "subject_id",
        "`grants.subject_id` is a principal, and this is the join that \
         resolves the *team* ones. `WHERE g.subject_kind = 'team'` beside it \
         is what makes a miss impossible, and the rule cannot see a `WHERE`",
    ),
    (
        "upgrade.rs",
        "teams",
        "id",
        "subject_id",
        "the same join, in the migration audit's own copy of the view \
         definition",
    ),
    (
        "api/accounts.rs",
        "workspace_limit_policies",
        "workspace_id",
        "workspace_id",
        "not every workspace has a limit policy, and this join is meant to \
         miss when there is none",
    ),
];

/// **Joins that land only because a foreign key says they do.**
///
/// Each of these is correct today and correct for a stated reason rather than
/// by coincidence: the referenced table's own id is a foreign key to the
/// joined table, so every row it can name exists there. That is a real
/// guarantee, and it is one the schema is allowed to withdraw.
///
/// So this is the hazard list for the release that drops
/// `users_are_principals` — `docs/a-principal-per-membership.md`'s step 3 —
/// and it is pinned rather than printed. A join that joins this list is a
/// failing test, which is the only way a reviewer finds out that the set a
/// future migration has to walk has grown.
///
/// `(file, joined table, its column, the other table, the other column)`.
///
/// **All three are in `access.rs` and they are two different chains, which
/// is the distinction step 3 needs** — read off `pg_constraint` on 17.11
/// rather than assumed, because the first version of this comment called
/// them one chain and would have put a surviving join on a hazard list:
///
/// | the join | the chain it rests on | after step 3 |
/// |---|---|---|
/// | `agent_accounts.user_id` | → `users`, and `users.id` → `principals` | **breaks** |
/// | `repos.added_by` | → `users`, and `users.id` → `principals` | **breaks** |
/// | `team_members.team_id` | → `teams`, and `teams.id` → `principals` | holds |
///
/// Step 3 drops `users_are_principals`, so the first two stop being
/// guaranteed on that day and the third does not: `teams.id` references
/// `principals(id)` and nothing proposes removing it. A migration that
/// treated the three alike would either break two joins silently or rewrite
/// one for no reason.
const DECLARED_CHAIN: &[(&str, &str, &str, &str, &str)] = &[
    ("access.rs", "principals", "id", "agent_accounts", "user_id"),
    ("access.rs", "principals", "id", "repos", "added_by"),
    ("access.rs", "principals", "id", "team_members", "team_id"),
];

/// **The floor on how many joins the parser found at all**, and the reason
/// this module has two floors rather than none.
///
/// Every other assertion here is satisfied by a scanner that matches
/// nothing. Two separate causes have already produced exactly that, and both
/// times the output was a confident zero. A floor turns "the parser broke"
/// from a silent pass into a failure that names the number.
///
/// **Measured: 94.** The first number written here was 40, chosen by
/// guessing, and it failed the first run — not because the parser was broken
/// but because it was flooring the wrong quantity. Most of what the parser
/// finds it then declines to judge, and that is correct rather than a
/// shortfall: 67 of the 94 are joins on a column that is not the joined
/// table's primary key, which is an ordinary foreign-key join with nothing to
/// ask about. So the parser's health and the rule's reach are two numbers,
/// and this is the first.
const MATCHED_AT_LEAST: usize = 60;

/// **The floor on how many of those the rule actually judged.**
///
/// The second number, and the one that goes to zero if the *catalogue* stops
/// resolving rather than the parser — which is the other way this check has
/// failed open. `conrelid::regclass::text` renders schema-qualified, nothing
/// matched the bare names, every join was skipped as unresolvable, and the
/// output was a confident zero with the parser working perfectly.
///
/// **Measured: 9**, which agrees with the prototype's seven findings plus its
/// allowlisted pair on the tree it was written against. Small, and that is
/// the nature of the question: a join is only judgeable when one side is a
/// primary key and the other declares a foreign key.
const JUDGED_AT_LEAST: usize = 6;

/// What the catalogue says about the shapes the rule needs.
#[derive(Default)]
struct Catalogue {
    /// `(table, column) -> the table that column references`. Single-column
    /// foreign keys only: a composite one is not an id the SQL below joins.
    fk: BTreeMap<(String, String), String>,
    /// `table -> its single-column primary key`.
    pk: BTreeMap<String, BTreeSet<String>>,
    /// Views have no foreign keys, so there is nothing here to judge.
    views: BTreeSet<String>,
}

impl Catalogue {
    fn fk(&self, table: &str, column: &str) -> Option<&str> {
        self.fk
            .get(&(table.to_string(), column.to_string()))
            .map(String::as_str)
    }

    fn is_pk(&self, table: &str, column: &str) -> bool {
        self.pk.get(table).is_some_and(|c| c.contains(column))
    }
}

/// What the rule decided about one join.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    /// Nothing guarantees the joined table holds a row for that value.
    Finding(String),
    /// Lands, but only while a declared foreign key says so.
    Chain((String, String, String, String, String)),
    /// On [`ALLOWED`], with a reason.
    Allowed,
    /// Not judged, and why.
    Skipped(&'static str),
}

/// A character that can be part of an identifier.
fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The word at `i`, if the bytes there are exactly `word` with an identifier
/// boundary on both sides. Everything scanned here is lowercased first.
fn word_at(s: &[u8], i: usize, word: &str) -> bool {
    let w = word.as_bytes();
    if i + w.len() > s.len() || &s[i..i + w.len()] != w {
        return false;
    }
    let before = i == 0 || !is_ident(s[i - 1]);
    let after = i + w.len() == s.len() || !is_ident(s[i + w.len()]);
    before && after
}

fn skip_ws(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && s[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// Read an identifier at `i`, returning it and the index after it.
fn ident(s: &[u8], i: usize) -> Option<(String, usize)> {
    let mut end = i;
    while end < s.len() && is_ident(s[end]) {
        end += 1;
    }
    (end > i).then(|| (String::from_utf8_lossy(&s[i..end]).into_owned(), end))
}

/// `<table> [AS] <alias>` after a `FROM` or a `JOIN`, where the alias is one
/// of this codebase's short ones.
///
/// Three characters is the cap the prototype used and it is kept: it is what
/// makes `JOIN users ON …` — no alias at all — fail to parse rather than read
/// `on` as an alias. Such a join is skipped silently by both, which is a
/// known limit of the parser rather than a judgement about the join.
fn table_and_alias(s: &[u8], i: usize) -> Option<(String, String, usize)> {
    let (table, i) = ident(s, skip_ws(s, i))?;
    let i = skip_ws(s, i);
    let i = if word_at(s, i, "as") {
        skip_ws(s, i + 2)
    } else {
        i
    };
    let (alias, i) = ident(s, i)?;
    (alias.len() <= 3 && alias.bytes().all(|c| c.is_ascii_lowercase() || c == b'_'))
        .then_some((table, alias, i))
}

/// `<alias>.<column>` at `i`.
fn qualified(s: &[u8], i: usize) -> Option<(String, String, usize)> {
    let (alias, i) = ident(s, skip_ws(s, i))?;
    if alias.len() > 3 || i >= s.len() || s[i] != b'.' {
        return None;
    }
    let (column, i) = ident(s, i + 1)?;
    Some((alias, column, i))
}

/// One join the scanner found: the table joined, its alias, and the two
/// qualified columns the `ON` compares.
struct Join {
    at: usize,
    end: usize,
    table: String,
    alias: String,
    left: (String, String),
    right: (String, String),
}

/// Every `JOIN <t> <a> ON <x>.<c> = <y>.<c>` in a flattened blob.
fn joins(blob: &str) -> Vec<Join> {
    let s = blob.as_bytes();
    let mut found = Vec::new();
    for at in 0..s.len() {
        if !word_at(s, at, "join") {
            continue;
        }
        let Some((table, alias, i)) = table_and_alias(s, at + 4) else {
            continue;
        };
        let i = skip_ws(s, i);
        if !word_at(s, i, "on") {
            continue;
        }
        // `\(*\s*` — a join condition is sometimes parenthesised.
        let mut i = skip_ws(s, i + 2);
        while i < s.len() && (s[i] == b'(' || s[i].is_ascii_whitespace()) {
            i += 1;
        }
        let Some((la, lc, i)) = qualified(s, i) else {
            continue;
        };
        let i = skip_ws(s, i);
        if i >= s.len() || s[i] != b'=' {
            continue;
        }
        let Some((ra, rc, end)) = qualified(s, i + 1) else {
            continue;
        };
        found.push(Join {
            at,
            end,
            table,
            alias,
            left: (la, lc),
            right: (ra, rc),
        });
    }
    found
}

/// How far back the alias declarations for a join are looked for.
///
/// **Aliases are resolved from the statement, not the file.** `a` is
/// `agent_accounts` in one query here and `artifacts` in the next, so a
/// file-wide map makes every short alias ambiguous and skips the join. The
/// window is the text just before the join, which is where its own
/// `FROM`/`JOIN` declarations are.
const WINDOW: usize = 700;

/// Judge every join in one file's flattened SQL.
fn judge(cat: &Catalogue, file: &str, blob: &str) -> Vec<Verdict> {
    let mut out = Vec::new();
    for join in joins(blob) {
        // Walked back to a character boundary: a comment in this crate holds
        // em dashes, so a fixed byte offset is not necessarily one.
        let mut from = join.at.saturating_sub(WINDOW);
        while from > 0 && !blob.is_char_boundary(from) {
            from -= 1;
        }
        let window = &blob[from..join.end];
        let w = window.as_bytes();
        let mut alias: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for at in 0..w.len() {
            if !word_at(w, at, "from") && !word_at(w, at, "join") {
                continue;
            }
            // Both keywords are four bytes, so the table follows at the
            // same offset either way.
            if let Some((table, a, _)) = table_and_alias(w, at + 4) {
                alias.entry(a).or_default().insert(table);
            }
        }
        alias
            .entry(join.alias.clone())
            .or_default()
            .insert(join.table.clone());

        // Which side is the joined table, and which is the other.
        for (side, other) in [(&join.left, &join.right), (&join.right, &join.left)] {
            if side.0 != join.alias {
                continue;
            }
            if !cat.is_pk(&join.table, &side.1) {
                out.push(Verdict::Skipped(
                    "joined column is not the table's primary key",
                ));
                continue;
            }
            let others = alias.get(&other.0);
            if others.is_none_or(|t| t.len() != 1) {
                out.push(Verdict::Skipped("alias is ambiguous or unresolved"));
                continue;
            }
            let ot = others.and_then(|t| t.iter().next()).expect("exactly one");
            if cat.views.contains(ot) || cat.views.contains(&join.table) {
                out.push(Verdict::Skipped("a view has no foreign keys to check"));
                continue;
            }
            let Some(refs) = cat.fk(ot, &other.1) else {
                out.push(Verdict::Skipped("the other column declares no foreign key"));
                continue;
            };
            // **Both sides pointing at the same table is an ordinary join.**
            // `workspace_limit_policies.workspace_id` is its own primary key
            // *and* a reference to `workspaces`, so joining it to
            // `sessions.workspace_id` is correct.
            if refs == join.table {
                continue;
            }
            // **Follow the chain, and the direction matters.** The join is
            // guaranteed a row when every key of the *referenced* table is
            // also a key of the joined one — `teams.id` references
            // `principals(id)`, so a `teams`-referencing column joined to
            // `principals.id` always lands. The reverse is not true:
            // `users.id` references `principals(id)` as well, so every user
            // id is a principal id — but not every principal id is a user
            // id, and that is the whole defect.
            if cat.fk(refs, "id") == Some(join.table.as_str()) {
                out.push(Verdict::Chain((
                    file.to_string(),
                    join.table.clone(),
                    side.1.clone(),
                    ot.clone(),
                    other.1.clone(),
                )));
                continue;
            }
            if ALLOWED.iter().any(|(f, t, c, o, _)| {
                *f == file && *t == join.table && *c == side.1 && *o == other.1
            }) {
                out.push(Verdict::Allowed);
                continue;
            }
            out.push(Verdict::Finding(format!(
                "{file}: JOIN {} ON {}.{} = {}.{}   ← {ot}.{} references {refs}, \
                 and nothing guarantees a {} row",
                join.table, join.alias, side.1, other.0, other.1, other.1, join.table
            )));
        }
    }
    out
}

/// One line per source line, flattened so a join clause split over several of
/// them is seen whole, and lowercased so the parser has one case to handle.
///
/// Crude, and it is what the prototype does: this codebase wraps mid-clause
/// constantly, and `rstrip('\\')` plus `strip('"')` is what turns a Rust
/// string literal continuation back into SQL.
fn flatten(body: &str) -> String {
    body.lines()
        .map(|l| l.trim().trim_end_matches('\\').trim().trim_matches('"'))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// **This file, which the live scan does not read.**
///
/// [`the_rule_still_finds_the_defect_it_was_written_for`] holds the historic
/// defect as a string literal on purpose, so a scan that read this file would
/// flag its own fixture and the gate could never be green. There is no
/// product SQL here to miss: everything in this module is the rule itself.
const SELF: &str = "isolation/joins.rs";

/// Every `.rs` file under `src`, by its path relative to it.
fn sources() -> BTreeMap<String, String> {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = BTreeMap::new();
    let mut stack = vec![src.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("the crate's own source") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let name = path
                .strip_prefix(&src)
                .expect("under src")
                .to_string_lossy()
                .replace('\\', "/");
            if name == SELF {
                continue;
            }
            out.insert(name, std::fs::read_to_string(&path).expect("a source file"));
        }
    }
    assert!(
        out.len() > 50,
        "{} source files were read, which is not this crate. The scan below \
         would be clean because it looked at nothing",
        out.len()
    );
    out
}

/// The catalogue, from a migrated test schema.
///
/// **On the guarded handle, and there is nothing to opt out of.** Every
/// relation read here is `pg_catalog`'s: no `org_id`, so
/// `20261206120000_row_level_security.sql` put no policy on any of them, and
/// `firetower_tenant` can read all three. Turning the guard off here would be
/// an exemption that bought nothing and would have to be written down in
/// `rls::DELIBERATELY_UNGUARDED` as though it had a reason.
///
/// Written that way round deliberately: `rls`'s ratchet counts the literal
/// text, so a doc comment *naming* the opt-out trips it. That is the ratchet
/// being blunt rather than wrong — a comment is as good a place to hide one
/// as a statement — and the first version of this module tripped it from a
/// sentence explaining why it did not need one.
async fn catalogue(pool: &crate::db::Pool) -> Catalogue {
    use sqlx::Row;
    let mut cat = Catalogue::default();

    // `relname` rather than `conrelid::regclass::text`, which is the obvious
    // spelling and silently wrong: outside the search path `regclass` renders
    // `test_01m95….users`, nothing matches the bare names parsed from the
    // SQL, and every join is skipped as unresolvable. The prototype reported
    // zero findings that way.
    //
    // And filtered to `current_schema()`, which is not tidiness: every test
    // here works in a schema of its own and a run leaves one behind, so an
    // unfiltered read returns a full copy of the schema per leftover test.
    // Measured at 125 562 foreign keys against 140 real ones.
    let keys = sqlx::query(
        "SELECT r.relname::text AS t, a.attname::text AS c, f.relname::text AS refs
           FROM pg_constraint con
           JOIN pg_class r ON r.oid = con.conrelid
           JOIN pg_class f ON f.oid = con.confrelid
           JOIN pg_namespace n ON n.oid = r.relnamespace
           JOIN unnest(con.conkey) k(att) ON TRUE
           JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.att
          WHERE con.contype = 'f' AND array_length(con.conkey, 1) = 1
            AND n.nspname = current_schema()",
    )
    .fetch_all(pool)
    .await
    .expect("asking the catalogue for the foreign keys");
    for row in keys {
        cat.fk.insert(
            (row.get::<String, _>("t"), row.get::<String, _>("c")),
            row.get("refs"),
        );
    }

    let pks = sqlx::query(
        "SELECT r.relname::text AS t, a.attname::text AS c
           FROM pg_constraint con
           JOIN pg_class r ON r.oid = con.conrelid
           JOIN pg_namespace n ON n.oid = r.relnamespace
           JOIN unnest(con.conkey) k(att) ON TRUE
           JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.att
          WHERE con.contype = 'p' AND array_length(con.conkey, 1) = 1
            AND n.nspname = current_schema()",
    )
    .fetch_all(pool)
    .await
    .expect("asking the catalogue for the primary keys");
    for row in pks {
        cat.pk.entry(row.get("t")).or_default().insert(row.get("c"));
    }

    cat.views = sqlx::query_scalar::<_, String>(
        "SELECT viewname::text FROM pg_views WHERE schemaname = current_schema()",
    )
    .fetch_all(pool)
    .await
    .expect("asking the catalogue for the views")
    .into_iter()
    .collect();

    // **The catalogue has to have answered.** An empty one makes every join
    // unjudgeable and the scan silently clean — which is one of the two ways
    // this check has already failed open.
    assert!(
        cat.fk.len() > 50 && cat.pk.len() > 20 && !cat.views.is_empty(),
        "the catalogue came back with {} foreign keys, {} tables with a \
         single-column primary key and {} views. That is not this schema, so \
         the scan below would judge nothing and report no findings",
        cat.fk.len(),
        cat.pk.len(),
        cat.views.len()
    );
    assert_eq!(
        cat.fk
            .get(&("users".into(), "id".into()))
            .map(String::as_str),
        Some("principals"),
        "`users.id` no longer references `principals(id)`. That foreign key \
         is the asymmetry this whole rule turns on — every user id is a \
         principal id and not the reverse — so if it has gone, the direction \
         argument above needs rewriting before this test means anything"
    );
    cat
}

/// **No column in the crate's SQL is joined to a table it does not
/// reference**, unless something says why.
#[tokio::test]
async fn no_column_is_joined_to_a_table_it_does_not_reference() {
    let (db, _) = Db::open_for_test_owned().await.unwrap();
    let cat = catalogue(db.pool()).await;

    let mut findings: BTreeSet<String> = Default::default();
    let mut chains: BTreeSet<(String, String, String, String, String)> = Default::default();
    let mut judged = 0usize;
    let mut matched = 0usize;
    let mut skipped: BTreeMap<&str, usize> = Default::default();
    for (file, body) in sources() {
        for verdict in judge(&cat, &file, &flatten(&body)) {
            matched += 1;
            match verdict {
                Verdict::Finding(what) => {
                    judged += 1;
                    findings.insert(what);
                }
                Verdict::Chain(what) => {
                    judged += 1;
                    chains.insert(what);
                }
                Verdict::Allowed => judged += 1,
                Verdict::Skipped(why) => *skipped.entry(why).or_default() += 1,
            }
        }
    }

    // **First, that anything was looked at.** Every assertion below passes on
    // a scan that matched nothing, and a scan that matches nothing is how
    // this rule has already failed twice — once from the parser and once from
    // the catalogue. So both are floored, because each failure is silent in
    // the other's number: a dead parser leaves `matched` at zero with the
    // catalogue perfect, and a schema-qualified catalogue leaves `judged` at
    // zero with the parser perfect.
    assert!(
        matched >= MATCHED_AT_LEAST,
        "the parser found {matched} joins in the crate's SQL and expects at \
         least {MATCHED_AT_LEAST}. A lower number is the parser having \
         stopped matching rather than the crate having fewer joins, which is \
         a failure that otherwise looks exactly like success"
    );
    assert!(
        judged >= JUDGED_AT_LEAST,
        "the parser found {matched} joins and the rule judged {judged} of \
         them, expecting at least {JUDGED_AT_LEAST}. The parser is fine and \
         the catalogue is not: every join is being skipped as unresolvable, \
         which is what a schema-qualified table name does and what produced a \
         confident zero once already. Skipped, by reason: {skipped:?}"
    );

    assert!(
        findings.is_empty(),
        "{} join(s) resolve a value through a table that does not have to \
         hold it. Each is either a defect or an entry for `ALLOWED` with a \
         written reason:\n\n  {}\n\nThe shape to look for: a column whose \
         foreign key names one table, joined to another table's primary key \
         because the two happen to carry equal values.",
        findings.len(),
        findings.iter().cloned().collect::<Vec<_>>().join("\n  ")
    );

    let pinned: BTreeSet<_> = DECLARED_CHAIN
        .iter()
        .map(|(f, t, c, o, oc)| {
            (
                f.to_string(),
                t.to_string(),
                c.to_string(),
                o.to_string(),
                oc.to_string(),
            )
        })
        .collect();
    assert_eq!(
        chains,
        pinned,
        "\nthe set of joins that land only because of a declared foreign key \
         has moved.\n\nFound:\n  {}\n\nPinned in `DECLARED_CHAIN`:\n  {}\n\n\
         This list is the hazard list for the release that drops \
         `users_are_principals` — every one of these stops being guaranteed \
         on the day that foreign key goes. Add what you have added, or take \
         away what you have fixed.",
        chains
            .iter()
            .map(|x| format!("{x:?}"))
            .collect::<Vec<_>>()
            .join("\n  "),
        pinned
            .iter()
            .map(|x| format!("{x:?}"))
            .collect::<Vec<_>>()
            .join("\n  "),
    );
}

/// **The rule still finds the defect it was written for.**
///
/// The one assertion here that a silent parser cannot satisfy, and the reason
/// it exists is in this module's header: `invitations::outstanding` was fixed
/// in the release before this one, so the live scan's finding count is **zero
/// on a healthy tree**, which is also what a broken scanner reports. Without
/// this, every later change to the rules above would be checked against
/// nothing.
///
/// Three shapes, from one synthetic catalogue:
///
/// 1. the historic defect — flagged;
/// 2. a declared chain — bucketed, not flagged;
/// 3. both sides naming the same table — not flagged at all.
#[test]
fn the_rule_still_finds_the_defect_it_was_written_for() {
    let cat = Catalogue {
        fk: [
            (("users", "id"), "principals"),
            (("teams", "id"), "principals"),
            (("invitations", "invited_by"), "principals"),
            (("team_members", "team_id"), "teams"),
            (("sessions", "workspace_id"), "workspaces"),
            (("workspace_limit_policies", "workspace_id"), "workspaces"),
        ]
        .into_iter()
        .map(|((t, c), r)| ((t.to_string(), c.to_string()), r.to_string()))
        .collect(),
        pk: [
            ("users", "id"),
            ("teams", "id"),
            ("principals", "id"),
            ("invitations", "id"),
            ("workspace_limit_policies", "workspace_id"),
        ]
        .into_iter()
        .fold(
            BTreeMap::new(),
            |mut m: BTreeMap<String, BTreeSet<String>>, (t, c)| {
                m.entry(t.to_string()).or_default().insert(c.to_string());
                m
            },
        ),
        views: BTreeSet::new(),
    };

    // 1. The defect, spelled as `invitations::outstanding` spelled it —
    //    which is also the direction trap, because `invitations.invited_by`
    //    and `users.id` both reference `principals` and the first version of
    //    the rule called that safe.
    let found = judge(
        &cat,
        "invitations.rs",
        &flatten("SELECT i.id FROM invitations i LEFT JOIN users u ON u.id = i.invited_by"),
    );
    assert_eq!(
        found
            .iter()
            .filter(|v| matches!(v, Verdict::Finding(_)))
            .count(),
        1,
        "the rule no longer flags `LEFT JOIN users u ON u.id = i.invited_by`, \
         which is the join it was written to find: `invited_by` references \
         `principals`, and a principal in a second organisation is no `users` \
         row. Whatever was just changed above has made this check worthless, \
         and the live scan would not have said so. Got: {found:?}"
    );

    // 2. A declared chain: `team_members.team_id` names `teams`, and
    //    `teams.id` names `principals`, so joining `principals` always lands.
    let found = judge(
        &cat,
        "access.rs",
        &flatten("SELECT 1 FROM team_members m JOIN principals p ON p.id = m.team_id"),
    );
    assert!(
        found.iter().any(|v| matches!(v, Verdict::Chain(_)))
            && !found.iter().any(|v| matches!(v, Verdict::Finding(_))),
        "a join that lands because of a declared foreign key has to be \
         bucketed rather than flagged, or `DECLARED_CHAIN` fills with noise \
         and the real findings are lost in it. Got: {found:?}"
    );

    // 3. The column's own foreign key naming the joined table, which is an
    //    ordinary join and must produce no verdict at all.
    let found = judge(
        &cat,
        "access.rs",
        &flatten("SELECT 1 FROM team_members m JOIN teams t ON t.id = m.team_id"),
    );
    assert!(
        !found.iter().any(|v| matches!(
            v,
            Verdict::Finding(_) | Verdict::Chain(_) | Verdict::Allowed
        )),
        "a column joined to the primary key of the table its own foreign key \
         names is an ordinary join. Flagging it would bury every real finding \
         in the hundred correct joins in this crate. Got: {found:?}"
    );
}
