//! **Does every statement bind as many parameters as its SQL names?**
//!
//! The one defect class in this crate that nothing else can see. There are
//! **697** `sqlx::query` statements in its product code, 1,163 counting its
//! tests, and **no `query!` macros** — so every statement is a runtime
//! string: a `$7` with six binds compiles cleanly and fails when the
//! statement runs, with
//!
//! ```text
//! bind message supplies 2 parameters, but prepared statement
//! "sqlx_s_102" requires 3
//! ```
//!
//! Not a type error, not a lint, and not something the surfaces suite finds
//! unless a surface happens to exercise that exact method.
//!
//! ## Why it is worth a gate rather than a careful review
//!
//! Step 2 gave `access::filed_where`, `filed_within` and `reachable` an
//! `org` parameter, so **64 call sites each had to bind one more thing than
//! they used to**. The engineer who moved them — the author of this file —
//! swept them by hand and reported them **all moved**. This rule then found
//! **four that were not**:
//!
//! | | what was missing |
//! |---|---|
//! | `skills::inside` | the organisation bind, found at run time by one surface |
//! | `skills::review` | the same, found by nothing — no surface reads a held version |
//! | `skills::first_of_that_name` | the same, **and** `JOIN principals me ON me.id = $1`, resolving a person by account id |
//! | `db::tx_overhead::query_for` | one bind for a statement that now names two, in a benchmark that is `#[ignore]`d and so runs nowhere |
//!
//! The third is the one to keep in mind, because it was invisible to every
//! other instrument this programme has. [`super::joins`] cannot see it: the
//! right-hand side is a *placeholder*, not a column, so there is no foreign
//! key to audit. A `grep` cannot see it either, because a search for the id
//! equality finds the shape you thought of — `p.id = u.id` — and not
//! `me.id = $1`.
//!
//! The fourth is the cheapest argument for a static rule over a test: that
//! benchmark is `#[ignore]`d, so no suite would ever have run the statement
//! and no amount of coverage would have reached it.
//!
//! ## Narrow on purpose
//!
//! Only the three predicates, not all 697. A first version did try all of
//! them and reported 56 disagreements with 584 statements it could not read
//! at all — noise, in which four real defects would have been invisible.
//! The three predicates are the ones whose parameter count *moved this
//! release*, which is where a mismatch is likely rather than hypothetical.
//!
//! ## Two statement shapes, needing opposite search directions
//!
//! ```text
//! sqlx::query(&format!("… {visible}", visible = filed_where(…)))
//!     .bind(a).bind(b).fetch_one(…)                 <- the query is BEFORE
//!
//! let sql = format!("… {visible}", visible = filed_where(…));
//! sqlx::query(&sql).bind(a).bind(b).fetch_one(…)    <- the query is AFTER
//! ```
//!
//! **Searching one direction flags the other shape's neighbour.** Forward
//! only called four correct sites wrong; backward only called twenty-nine
//! wrong. Both were caught by reading a flagged site and finding nothing
//! wrong with it, which is the only reason to read them — and it is the same
//! direction mistake [`super::joins`] made on the same afternoon, in a
//! different tool, for a different relationship. So the statement is chosen
//! by **containment**: the span from `sqlx::query(` to the `.fetch_*` or
//! `.execute` that closes its chain, and only if no span encloses the
//! predicate, the next one after it.
//!
//! `tools/audit/binds_and_placeholders.py` is the prototype, kept for the
//! same reason the join one is: it runs over a tree without a test harness.
//! **This is the copy that decides.**

use std::collections::BTreeMap;

/// Call sites whose placeholder indices are computed rather than literal.
///
/// Three builders and two benchmarks. Each takes the indices as arguments
/// and is checked where it is *called*, which this rule does reach — so
/// these are not holes, they are the same sites counted once rather than
/// twice.
///
/// `(file, what it is)`.
const COMPUTED: &[(&str, &str)] = &[
    (
        "db.rs",
        "`visible_project_id` and `session_columns`, which take the person \
         and organisation as arguments and are interpolated into whichever \
         statement calls them",
    ),
    (
        "projects.rs",
        "`columns`, the same shape: a function so the predicate can have the \
         person, and `$1` is the person at every caller",
    ),
    (
        "environments.rs",
        "`columns`, `projects.rs`'s shape and for its reason: a function so \
         the predicate counting the projects that point at an environment \
         can have the person, and `$1` is the person at every caller",
    ),
    (
        "db/tx_overhead.rs",
        "`sessions_page_sql`, `hosts_for_sql` and the poll's, which build the \
         SQL the transaction-overhead benchmark times. The binds are all in \
         `query_for`, several functions away, which decides the count from \
         the SQL — and which was binding one parameter for a statement that \
         names two until this rule said so",
    ),
];

/// A predicate call site the scanner read.
struct Site {
    file: String,
    line: usize,
    predicate: &'static str,
    /// The highest `$n` the statement names, including the predicate's own
    /// person and organisation indices.
    needs: usize,
    /// How many `.bind(` calls its chain has.
    binds: usize,
}

/// Does this byte continue an identifier?
fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Every `(start_of_arguments, end_of_chain)` for a `sqlx::query…` statement.
///
/// The end is the `.fetch_optional` / `.fetch_one` / `.fetch_all` / `.fetch`
/// / `.execute` that closes the chain, which is exact — unlike a line count,
/// which is what a first version used and what made the windows overlap.
fn statements(src: &str) -> Vec<(usize, usize, usize)> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = src[from..].find("sqlx::query") {
        let at = from + rel;
        from = at + 11;
        if at > 0 && is_ident(b[at - 1]) {
            continue;
        }
        // `_as`, `_scalar`, a turbofish, whitespace — then the open paren.
        let mut i = from;
        while i < b.len() && (is_ident(b[i]) || b[i].is_ascii_whitespace()) {
            i += 1;
        }
        if i < b.len() && b[i] == b':' {
            // `::<…>` — skip to its closing `>`.
            match src[i..].find('>') {
                Some(gt) => i += gt + 1,
                None => continue,
            }
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
        }
        if i >= b.len() || b[i] != b'(' {
            continue;
        }
        let args = i + 1;
        let end = [
            "\n.fetch_optional(",
            "\n.fetch_one(",
            "\n.fetch_all(",
            "\n.fetch(",
            "\n.execute(",
        ]
        .iter()
        .filter_map(|m| {
            // `.fetch…` at the start of a (trimmed) line, which is how
            // every chain in this crate is written.
            src[args..]
                .match_indices(m.trim_start_matches('\n'))
                .map(|(at, _)| args + at)
                .find(|at| {
                    src[args..*at]
                        .rsplit('\n')
                        .next()
                        .is_some_and(|last| last.trim().is_empty())
                })
        })
        .min();
        if let Some(end) = end {
            out.push((at, args, end));
        }
    }
    out
}

/// Every `filed_where` / `filed_within` / `reachable` call, with the
/// statement it is built into.
fn sites(file: &str, src: &str) -> (Vec<Site>, Vec<&'static str>) {
    let spans = statements(src);
    let (mut out, mut computed) = (Vec::new(), Vec::new());
    for predicate in ["filed_where", "filed_within", "reachable"] {
        let mut from = 0;
        while let Some(rel) = src[from..].find(predicate) {
            let at = from + rel;
            from = at + predicate.len();
            if at > 0 && is_ident(src.as_bytes()[at - 1]) {
                continue;
            }
            // **Not a definition.** `pub fn filed_where(alias: &str, person:
            // usize, …)` is three of these in `access.rs` and is not a call
            // site.
            if src[..at].trim_end().ends_with("fn") {
                continue;
            }
            let rest = src[from..].trim_start();
            if !rest.starts_with('(') {
                continue;
            }
            // **The alias string is how `access::filed_where` is told apart
            // from the two local functions of the same name.**
            // `roles::import::filed_where(said, here)` and
            // `roles::tests::reachable(&["dataviz", …])` are different
            // functions that happen to share a name with these, and a
            // scanner keyed on the name alone reported both as sites it
            // could not judge. `access`'s two aliased predicates take a
            // `&str` first and nothing else here does.
            let args = rest[1..].trim_start();
            let args = match predicate {
                "reachable" => args,
                _ => match args.strip_prefix('"') {
                    Some(a) => match a.find('"') {
                        Some(q) => a[q + 1..].trim_start().trim_start_matches(',').trim_start(),
                        None => continue,
                    },
                    // No alias string: not `access::filed_where`.
                    None => continue,
                },
            };
            // `person, org,` — each either a literal index or a plain
            // identifier. Anything else (`&[…]`, a struct, a method call) is
            // some other function.
            let mut parts = args.splitn(3, ',');
            let (Some(person), Some(org)) = (parts.next(), parts.next()) else {
                continue;
            };
            let plain = |a: &str| {
                let a = a.trim().trim_start_matches('_');
                !a.is_empty() && a.bytes().all(is_ident)
            };
            if !plain(person) || !plain(org) {
                continue;
            }
            let line = src[..at].matches('\n').count() + 1;
            let (person, org) = (
                person.trim().trim_start_matches('_').parse::<usize>(),
                org.trim().trim_start_matches('_').parse::<usize>(),
            );
            let (Ok(person), Ok(org)) = (person, org) else {
                computed.push(predicate);
                continue;
            };
            // The span that encloses this call. When none does, the
            // predicate is in a `format!` of its own and the question is
            // whether the binds are **here or elsewhere**.
            //
            // **Decided by whether a function ends in between.** The two
            // shapes are `let sql = format!(…);` — binds following in the
            // same function — and a *builder* like
            // `db::tx_overhead::hosts_for_sql`, where the `format!` is the
            // function's tail expression and the binds are several functions
            // away in a shared helper. Pairing a builder with the next
            // `sqlx::query` in the file reports a number about somebody
            // else's statement.
            //
            // Three attempts, and the first two are worth recording because
            // each looked right: searching for `\nfn ` missed `async fn`,
            // which is the third builder in that file; requiring a `;` after
            // the `format!` missed
            // `an_unknown_person_and_a_stranger_reach_nothing`, where the
            // `format!` is a branch of an `if` assigned to `let sql`. What
            // holds is a **closing brace at function indentation** — a line
            // of at most four spaces then `}` — which is what rustfmt emits
            // for the end of a free function or a method and never for a
            // block inside one.
            let holding = spans
                .iter()
                .filter(|(s, _, e)| *s < at && at < *e)
                .max_by_key(|(s, ..)| *s);
            let forward = || {
                let next = spans
                    .iter()
                    .filter(|(s, ..)| *s > at)
                    .min_by_key(|(s, ..)| *s)?;
                let ends = src[at..next.0].lines().any(|l| {
                    let l = l.trim_end();
                    l.starts_with('}') || (l.len() <= 5 && l.trim_start() == "}")
                });
                (!ends).then_some(next)
            };
            let Some(&(_, args_at, end)) = holding.or_else(forward) else {
                computed.push(predicate);
                continue;
            };
            let binds = src[args_at..end].matches(".bind(").count();
            // The `format!` this predicate is interpolated into, for the
            // literal `$n` the rest of the statement names.
            let sql = match src[..at].rfind("format!") {
                Some(fs) => &src[fs..at],
                None => "",
            };
            let mut needs = person.max(org);
            let mut rest = sql;
            while let Some(d) = rest.find('$') {
                rest = &rest[d + 1..];
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(n) = digits.parse::<usize>() {
                    needs = needs.max(n);
                }
            }
            out.push(Site {
                file: file.to_string(),
                line,
                predicate,
                needs,
                binds,
            });
        }
    }
    (out, computed)
}

/// **Every predicate call site binds at least as many parameters as its
/// statement names.**
#[test]
fn every_statement_binds_what_its_sql_asks_for() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut short = Vec::new();
    let mut counted = 0usize;
    let mut computed: BTreeMap<String, usize> = Default::default();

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
            // This file names the three predicates in prose and in strings,
            // and has no SQL of its own.
            if name == "isolation/binds.rs" {
                continue;
            }
            let body = std::fs::read_to_string(&path).expect("a source file");
            let (found, uncounted) = sites(&name, &body);
            if !uncounted.is_empty() {
                *computed.entry(name.clone()).or_default() += uncounted.len();
            }
            for site in found {
                counted += 1;
                if site.binds < site.needs {
                    short.push(site);
                }
            }
        }
    }

    // **That the scan found the call sites at all**, which every assertion
    // below passes without. Measured at 64 after step 2 moved them; a floor
    // rather than the number, because adding a scoped read is ordinary work
    // and should not fail a test.
    assert!(
        counted >= 50,
        "the scan read {counted} predicate call sites and expects at least \
         50. A lower number is the parser having stopped matching rather \
         than the crate having fewer reads, and a parser that matches \
         nothing reports no mismatches — which looks exactly like success"
    );

    assert!(
        short.is_empty(),
        "{} statement(s) bind fewer parameters than their SQL names. Each \
         fails at run time with `bind message supplies N parameters, but \
         prepared statement requires M` — the compiler cannot see it, \
         because `sqlx::query` takes a runtime string:\n\n{}\n\nThe usual \
         cause is a `filed_where` that gained an organisation without the \
         call site gaining a `.bind(scoped.org_id())`.",
        short.len(),
        short
            .iter()
            .map(|s| format!(
                "  {}:{} — {} needs ${} and the chain has {} bind(s)",
                s.file, s.line, s.predicate, s.needs, s.binds
            ))
            .collect::<Vec<_>>()
            .join("\n")
    );

    // The files whose indices are computed are the ones named, and no
    // others: a new builder taking the indices as arguments is a site this
    // rule cannot check, so it has to be said out loud.
    let named: std::collections::BTreeSet<&str> = COMPUTED.iter().map(|(f, _)| *f).collect();
    let unnamed: Vec<&String> = computed
        .keys()
        .filter(|f| !named.contains(f.as_str()))
        .collect();
    assert!(
        unnamed.is_empty(),
        "{unnamed:?} build a predicate with computed placeholder indices and \
         are not in `COMPUTED`. This rule cannot check such a site — it can \
         only check wherever the builder is *called* — so a new one has to be \
         written down with how its indices are decided. Named so far: {:?}",
        named
    );
}

/// **The rule still finds a short bind.**
///
/// The assertion the live scan cannot make, for [`super::joins`]'s reason:
/// three real defects were fixed in the change that added this, so a healthy
/// tree reports zero and so does a broken scanner. Two synthetic statements,
/// one of each shape, because the two shapes need opposite search directions
/// and a rule that handles one is the mistake this was written after.
#[test]
fn the_rule_still_finds_a_short_bind() {
    // `query(&format!(…))` — the statement is *before* the predicate.
    let inline = r#"
        let row = sqlx::query(&format!(
            "SELECT 1 FROM hosts h WHERE h.id = $2 AND {visible}",
            visible = filed_where("h", 1, 3, Level::Viewer),
        ))
        .bind(person)
        .bind(id)
        .fetch_optional(scoped.pool())
        .await?;
"#;
    let (found, _) = sites("made_up.rs", inline);
    assert_eq!(found.len(), 1, "one site, not {}: {inline}", found.len());
    assert_eq!((found[0].needs, found[0].binds), (3, 2));

    // `let sql = format!(…); query(&sql)` — the statement is *after* it.
    let separate = r#"
        let sql = format!(
            "SELECT 1 FROM skills k WHERE k.id = $2 AND {visible}",
            visible = filed_where("k", 1, 3, Level::Viewer),
        );
        let row = sqlx::query(&sql)
            .bind(person)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
"#;
    let (found, _) = sites("made_up.rs", separate);
    assert_eq!(found.len(), 1, "one site, not {}: {separate}", found.len());
    assert_eq!(
        (found[0].needs, found[0].binds),
        (3, 2),
        "the second shape has to be paired with the statement that follows \
         it. Reading only backwards pairs it with whatever came before and \
         called twenty-nine correct sites wrong"
    );

    // And the corrected form is not flagged.
    let fixed = separate.replace(".bind(id)", ".bind(id)\n            .bind(scoped.org_id())");
    let (found, _) = sites("made_up.rs", &fixed);
    assert_eq!(
        (found[0].needs, found[0].binds),
        (3, 3),
        "a site that binds the organisation must not be flagged, or this \
         rule costs an entry on a list every time somebody writes a scoped \
         read"
    );
}
