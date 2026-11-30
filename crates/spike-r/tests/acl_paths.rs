//! **Throwaway spike. Do not build on this and do not merge it.**
//!
//! Question 4: `access.rs` compares ACL paths and exception keys with no
//! organisation qualifier, while principal and directory slugs are unique only
//! *per organisation*. Under row-per-tenant that is a cross-tenant reach.
//!
//! Run against the **real migrations**, in a schema of their own, with the
//! predicate copied verbatim from `crates/ft-server/src/access.rs` — and an
//! assertion that the copy still matches the source, so this cannot drift into
//! proving something about a predicate the product does not use.
//!
//! ```text
//! DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55601/firetower \
//!   cargo test -p spike-r --test acl_paths -- --ignored --nocapture --test-threads=1
//! ```

use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::{Executor, Row};
use std::path::Path;

fn url() -> Option<String> {
    std::env::var("DATABASE_URL").ok()
}

/// `access.rs:137`, copied. `{alias}` is the table being filtered, `${person}`
/// the signed-in principal. Note what is absent: any mention of an org.
fn filed_where(alias: &str, person: usize, rank: i32) -> String {
    format!(
        "(EXISTS (SELECT 1 FROM principals me \
                   WHERE me.id = ${person} AND {alias}.path <@ ('u.' || me.slug)::ltree) \
          OR EXISTS (SELECT 1 FROM directories dd \
                       JOIN directory_access da ON da.directory_id = dd.id \
                      WHERE da.user_id = ${person} AND da.rank >= {rank} \
                        AND {alias}.path <@ ('d.' || dd.slug)::ltree) \
          OR ({alias}.extra_perms ? (SELECT 'u/' || me.slug FROM principals me \
                                      WHERE me.id = ${person} AND me.retired_at IS NULL) \
              AND level_rank({alias}.extra_perms ->> \
                    (SELECT 'u/' || me.slug FROM principals me WHERE me.id = ${person})) \
                  >= {rank}) \
          OR ({alias}.extra_perms ?| (SELECT array_agg('t/' || p.slug) \
                                        FROM team_members m \
                                        JOIN principals p ON p.id = m.team_id \
                                       WHERE m.user_id = ${person}) \
              AND EXISTS (SELECT 1 FROM jsonb_each_text({alias}.extra_perms) e \
                           WHERE level_rank(e.value) >= {rank} \
                             AND e.key = ANY (SELECT 't/' || p.slug \
                                                FROM team_members m \
                                                JOIN principals p ON p.id = m.team_id \
                                               WHERE m.user_id = ${person}))))"
    )
}

/// The cheapest candidate fix: one more conjunct, resolving the asker's org
/// once and requiring the row to be in it.
fn filed_where_org_qualified(alias: &str, person: usize, rank: i32) -> String {
    format!(
        "({alias}.org_id = (SELECT me.org_id FROM principals me WHERE me.id = ${person}) \
          AND {})",
        filed_where(alias, person, rank)
    )
}

const SRC: &str = "/../ft-server/src/access.rs";

/// If this fails, the predicate moved and the rest of this file is measuring
/// something the product no longer does.
#[test]
fn the_copy_above_still_matches_access_rs() {
    // `cargo test` runs with the package root as the working directory.
    let src =
        std::fs::read_to_string(format!("{}{SRC}", env!("CARGO_MANIFEST_DIR"))).expect("access.rs");
    for fragment in [
        "{alias}.path <@ ('u.' || me.slug)::ltree",
        "{alias}.path <@ ('d.' || dd.slug)::ltree",
        "'u/' || me.slug",
        "'t/' || p.slug",
    ] {
        assert!(
            src.contains(fragment),
            "access.rs no longer contains `{fragment}`"
        );
    }
    // And the defect itself: neither predicate mentions an organisation.
    let body = &src[src.find("pub fn filed_where").expect("filed_where")..];
    let body = &body[..body
        .find("/// A level as the database spells it")
        .unwrap_or(body.len())];
    assert!(
        !body.contains("org_id"),
        "filed_where now mentions org_id — re-read this spike"
    );
    let reach = &src[src.find("pub fn reachable").expect("reachable")..];
    let reach = &reach[..reach.find("pub fn filed_within").unwrap()];
    assert!(!reach.contains("org_id"), "reachable now mentions org_id");
    eprintln!("CONFIRMED IN SOURCE: neither `reachable` nor `filed_where` mentions org_id.");
}

// ── a two-tenant installation, built on the real migrations ────────────────

struct Two {
    pool: PgPool,
    schema: String,
    admin: PgPool,
}

async fn two_tenants() -> Option<Two> {
    let url = url()?;
    let schema = format!("acl_{}", std::process::id());
    let admin = PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .unwrap();
    admin
        .execute("CREATE EXTENSION IF NOT EXISTS ltree WITH SCHEMA public")
        .await
        .unwrap();
    admin
        .execute(&*format!("DROP SCHEMA IF EXISTS {schema} CASCADE"))
        .await
        .unwrap();
    admin
        .execute(&*format!("CREATE SCHEMA {schema}"))
        .await
        .unwrap();

    let s = schema.clone();
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .after_connect(move |conn, _| {
            let s = s.clone();
            Box::pin(async move {
                conn.execute(&*format!("SET search_path TO {s}, public"))
                    .await?;
                Ok(())
            })
        })
        .connect(&url)
        .await
        .unwrap();

    sqlx::migrate::Migrator::new(Path::new("../../migrations/server"))
        .await
        .expect("the real migrations")
        .run(&pool)
        .await
        .expect("applying them");

    // Two organisations, each with a person called alice and a directory
    // called `shared`. Both are legal: every slug index is `(org_id, slug)`.
    for (org, who) in [("org-a", "alice"), ("org-b", "alice")] {
        let p = format!("p_{org}_{who}");
        pool.execute(&*format!(
            "INSERT INTO organizations (id, name) VALUES ('{org}', '{org}')"
        ))
        .await
        .unwrap();
        pool.execute(&*format!(
            "INSERT INTO principals (id, org_id, kind, slug, name) VALUES ('{p}', '{org}', 'user', '{who}', '{who}')"
        ))
        .await
        .unwrap();
        pool.execute(&*format!(
            "INSERT INTO users (id, org_id, username, password_hash) VALUES ('{p}', '{org}', '{who}', 'x')"
        ))
        .await
        .unwrap();
        pool.execute(&*format!(
            "INSERT INTO directories (id, org_id, name, slug, created_by) \
             VALUES ('dir_{org}', '{org}', 'Shared', 'shared', '{p}')"
        ))
        .await
        .unwrap();
        // And a team called `platform` in each.
        let t = format!("t_{org}");
        pool.execute(&*format!(
            "INSERT INTO principals (id, org_id, kind, slug, name) VALUES ('{t}', '{org}', 'team', 'platform', 'Platform')"
        ))
        .await
        .unwrap();
        pool.execute(&*format!(
            "INSERT INTO teams (id, org_id, name, created_by) VALUES ('{t}', '{org}', 'Platform', '{p}')"
        ))
        .await
        .unwrap();
        pool.execute(&*format!(
            "INSERT INTO team_members (team_id, user_id) VALUES ('{t}', '{p}')"
        ))
        .await
        .unwrap();
    }

    // Alice of org-a holds a viewer grant on **her own** org's `shared`.
    pool.execute(
        "INSERT INTO grants (directory_id, subject_kind, subject_id, level) \
         VALUES ('dir_org-a', 'person', 'p_org-a_alice', 'viewer')",
    )
    .await
    .unwrap();

    Some(Two {
        pool,
        schema,
        admin,
    })
}

async fn host(pool: &PgPool, org: &str, name: &str, path: &str, extra: &str) {
    pool.execute(&*format!(
        "INSERT INTO hosts (id, org_id, name, state, compute, path, extra_perms) \
         VALUES ('h_{name}', '{org}', '{name}', 'ready', '{{}}'::jsonb, '{path}'::ltree, '{extra}'::jsonb)"
    ))
    .await
    .unwrap();
}

async fn names(pool: &PgPool, predicate: &str, person: &str) -> Vec<String> {
    sqlx::query(&format!(
        "SELECT h.name, h.org_id FROM hosts h WHERE {predicate} ORDER BY h.name"
    ))
    .bind(person)
    .fetch_all(pool)
    .await
    .unwrap()
    .iter()
    .map(|r| {
        format!(
            "{}/{}",
            r.get::<String, _>("org_id"),
            r.get::<String, _>("name")
        )
    })
    .collect()
}

impl Two {
    async fn done(self) {
        self.pool.close().await;
        let _ = self
            .admin
            .execute(&*format!("DROP SCHEMA {} CASCADE", self.schema))
            .await;
        self.admin.close().await;
    }
}

// ── the defect ─────────────────────────────────────────────────────────────

/// **Three independent crossings, one query.** Alice of org-a lists the
/// machines she may see. `hosts_for` (`db.rs:992`) is `WHERE {filed_where} AND
/// {in_the_fleet}` and nothing else — `hosts.org_id` exists and is not used.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn alice_of_org_a_reaches_three_of_org_bs_machines() {
    let Some(two) = two_tenants().await else {
        return;
    };

    // Org A's own, legitimately reachable through her grant.
    host(&two.pool, "org-a", "a-builder", "d.shared.a_builder", "{}").await;
    // Org B's, filed under *its* `shared` directory. Same path prefix.
    host(&two.pool, "org-b", "b-builder", "d.shared.b_builder", "{}").await;
    // Org B's, in *its* alice's personal root.
    host(&two.pool, "org-b", "b-personal", "u.alice.b_personal", "{}").await;
    // Org B's, with an exception naming its own alice by slug.
    host(
        &two.pool,
        "org-b",
        "b-named",
        "u.someone.b_named",
        r#"{"u/alice": "admin"}"#,
    )
    .await;
    // Org B's, with an exception naming its own `platform` team.
    host(
        &two.pool,
        "org-b",
        "b-team",
        "u.someone.b_team",
        r#"{"t/platform": "admin"}"#,
    )
    .await;
    // A control: org B's, filed somewhere alice has no claim on at all.
    host(&two.pool, "org-b", "b-private", "d.finance.b_private", "{}").await;

    let seen = names(&two.pool, &filed_where("h", 1, 1), "p_org-a_alice").await;
    let fixed = names(
        &two.pool,
        &filed_where_org_qualified("h", 1, 1),
        "p_org-a_alice",
    )
    .await;
    two.done().await;

    eprintln!("ALICE OF org-a, `filed_where` as written:        {seen:?}");
    eprintln!("ALICE OF org-a, with one org conjunct added:     {fixed:?}");
    assert_eq!(
        seen,
        vec![
            "org-a/a-builder",
            "org-b/b-builder",
            "org-b/b-named",
            "org-b/b-personal",
            "org-b/b-team"
        ],
        "the predicate reaches four of org-b's machines"
    );
    assert_eq!(fixed, vec!["org-a/a-builder"]);
}

/// The same four crossings, through `reachable` + `filed_within` — the
/// resolved-once form used on the fact tables (`access.rs:104`).
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn the_resolved_once_form_crosses_the_same_way() {
    let Some(two) = two_tenants().await else {
        return;
    };
    host(&two.pool, "org-a", "a-builder", "d.shared.a_builder", "{}").await;
    host(&two.pool, "org-b", "b-builder", "d.shared.b_builder", "{}").await;
    host(
        &two.pool,
        "org-b",
        "b-named",
        "u.someone.b_named",
        r#"{"u/alice": "admin"}"#,
    )
    .await;

    // `reachable` and `filed_within`, copied from access.rs:104 and :127.
    let reachable = "reachable AS MATERIALIZED (\
             SELECT ('u.' || me.slug)::ltree AS prefix FROM principals me WHERE me.id = $1 \
             UNION ALL \
             SELECT ('d.' || dd.slug)::ltree FROM directories dd \
               JOIN directory_access da ON da.directory_id = dd.id \
              WHERE da.user_id = $1 AND da.rank >= 1), \
         named AS MATERIALIZED (\
             SELECT 'u/' || me.slug AS key FROM principals me \
              WHERE me.id = $1 AND me.retired_at IS NULL \
             UNION ALL \
             SELECT 't/' || p.slug FROM team_members m JOIN principals p ON p.id = m.team_id \
              WHERE m.user_id = $1)";
    let within = "(EXISTS (SELECT 1 FROM reachable r WHERE h.path <@ r.prefix) \
                   OR EXISTS (SELECT 1 FROM named n WHERE h.extra_perms ? n.key \
                               AND level_rank(h.extra_perms ->> n.key) >= 1))";
    let rows = sqlx::query(&format!(
        "WITH {reachable} SELECT h.org_id, h.name FROM hosts h WHERE {within} ORDER BY h.name"
    ))
    .bind("p_org-a_alice")
    .fetch_all(&two.pool)
    .await
    .unwrap();
    let seen: Vec<String> = rows
        .iter()
        .map(|r| {
            format!(
                "{}/{}",
                r.get::<String, _>("org_id"),
                r.get::<String, _>("name")
            )
        })
        .collect();
    two.done().await;

    eprintln!("`reachable` + `filed_within`: {seen:?}");
    assert!(seen.contains(&"org-b/b-builder".to_string()));
    assert!(seen.contains(&"org-b/b-named".to_string()));
}

/// **The path indexes are globally unique.** Two organisations cannot both
/// file a machine at the same path, so the collision is not only an
/// authorisation defect — it is a functional one, and the error is an
/// existence oracle on the other tenant's resources.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn two_orgs_cannot_both_name_a_machine_the_same_thing() {
    let Some(two) = two_tenants().await else {
        return;
    };
    host(&two.pool, "org-a", "builder", "d.shared.builder", "{}").await;
    let clash = two
        .pool
        .execute(
            "INSERT INTO hosts (id, org_id, name, state, compute, path) \
             VALUES ('h_b', 'org-b', 'builder', 'ready', '{}'::jsonb, 'd.shared.builder'::ltree)",
        )
        .await;

    // Every table whose path index has no org in it.
    let globals: Vec<String> = sqlx::query(&format!(
        "SELECT c.relname || ' :: ' || pg_get_indexdef(x.indexrelid) AS d \
           FROM pg_index x JOIN pg_class c ON c.oid = x.indrelid \
           JOIN pg_class i ON i.oid = x.indexrelid \
           JOIN pg_namespace n ON n.oid = c.relnamespace \
          WHERE n.nspname = '{}' AND x.indisunique \
            AND pg_get_indexdef(x.indexrelid) LIKE '%path%' \
          ORDER BY 1",
        two.schema
    ))
    .fetch_all(&two.pool)
    .await
    .unwrap()
    .iter()
    .map(|r| r.get::<String, _>("d"))
    .collect();

    two.done().await;
    let err = clash.expect_err("the global path index should have refused it");
    eprintln!(
        "PATH COLLISION ACROSS TENANTS: {}",
        err.to_string().lines().next().unwrap()
    );
    eprintln!("UNIQUE PATH INDEXES WITH NO ORG IN THEM:");
    for g in &globals {
        eprintln!(
            "  {}",
            g.replace("CREATE UNIQUE INDEX ", "")
                .replace(" USING btree", "")
        );
    }
    assert!(globals.len() >= 6);
}

/// How many call sites the one-conjunct fix touches, and how many of the
/// tables they filter even have an `org_id` to compare.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn what_the_fix_has_to_reach() {
    let Some(two) = two_tenants().await else {
        return;
    };
    let rows = sqlx::query(&format!(
        "SELECT t.tablename, \
                EXISTS (SELECT 1 FROM information_schema.columns c \
                         WHERE c.table_schema = t.schemaname AND c.table_name = t.tablename \
                           AND c.column_name = 'org_id') AS has_org \
           FROM pg_tables t \
          WHERE t.schemaname = '{}' \
            AND EXISTS (SELECT 1 FROM information_schema.columns c \
                         WHERE c.table_schema = t.schemaname AND c.table_name = t.tablename \
                           AND c.column_name = 'path') \
          ORDER BY 1",
        two.schema
    ))
    .fetch_all(&two.pool)
    .await
    .unwrap();
    two.done().await;

    eprintln!("TABLES WITH AN ACL `path`, AND WHETHER THEY COULD ANSWER `org_id = $me`:");
    for r in &rows {
        eprintln!(
            "  {:<22} org_id: {}",
            r.get::<String, _>("tablename"),
            if r.get::<bool, _>("has_org") {
                "yes"
            } else {
                "NO — the fix cannot be written"
            }
        );
    }
}
