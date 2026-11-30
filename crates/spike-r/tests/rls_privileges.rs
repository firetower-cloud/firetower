//! **Throwaway spike. Do not build on this and do not merge it.**
//!
//! Question 2: the minimum privilege arrangement that makes RLS not inert,
//! proved rather than asserted — plus the channels RLS does not close.
//!
//! The previous spike measured RLS at 2 of 2 rows visible because the control
//! plane owns its tables and is superuser in the shipped compose file. This
//! builds the arrangement that fixes that and then tries to get round it.
//!
//! ```text
//! DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55601/firetower \
//!   cargo test -p spike-r --test rls_privileges -- --ignored --nocapture --test-threads=1
//! ```

use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::{Executor, Row};
use std::sync::atomic::{AtomicUsize, Ordering};

const OWNER: &str = "spike_r_owner";
const APP: &str = "spike_r_app";
const BYPASS: &str = "spike_r_bypass";

fn url() -> Option<String> {
    std::env::var("DATABASE_URL").ok()
}

fn as_role(url: &str, role: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap();
    let after_at = rest.rsplit_once('@').map(|(_, h)| h).unwrap_or(rest);
    format!("{scheme}://{role}:spike@{after_at}")
}

fn tag(what: &str) -> String {
    static N: AtomicUsize = AtomicUsize::new(0);
    format!("rp_{what}_{}", N.fetch_add(1, Ordering::Relaxed))
}

async fn ensure_roles(admin: &PgPool) {
    for (role, extra) in [
        (OWNER, "NOSUPERUSER NOBYPASSRLS"),
        (APP, "NOSUPERUSER NOBYPASSRLS"),
        (BYPASS, "NOSUPERUSER BYPASSRLS"),
    ] {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = $1)")
                .bind(role)
                .fetch_one(admin)
                .await
                .unwrap();
        if !exists {
            admin
                .execute(&*format!(
                    "CREATE ROLE {role} LOGIN PASSWORD 'spike' {extra}"
                ))
                .await
                .unwrap();
        }
        admin
            .execute(&*format!("GRANT CREATE, USAGE ON SCHEMA public TO {role}"))
            .await
            .unwrap();
    }
}

struct Lab {
    admin: PgPool,
    owner: PgPool,
    url: String,
}

impl Lab {
    async fn new() -> Option<Self> {
        let url = url()?;
        let admin = PgPoolOptions::new()
            .max_connections(3)
            .connect(&url)
            .await
            .unwrap();
        ensure_roles(&admin).await;
        let owner = PgPoolOptions::new()
            .max_connections(3)
            .connect(&as_role(&url, OWNER))
            .await
            .unwrap();
        Some(Self { admin, owner, url })
    }

    fn url_for(&self, role: &str) -> String {
        as_role(&self.url, role)
    }

    /// A pool for `role` whose connections start with `app.current_org` set to
    /// `org` — the sound shape from question 1, reduced to its essence.
    async fn pool_as(&self, role: &str, org: Option<&'static str>) -> PgPool {
        let mut o = PgPoolOptions::new().max_connections(2);
        if let Some(org) = org {
            o = o.after_connect(move |conn, _| {
                Box::pin(async move {
                    sqlx::query("SELECT set_config('app.current_org', $1, false)")
                        .bind(org)
                        .execute(&mut *conn)
                        .await?;
                    Ok(())
                })
            });
        }
        o.connect(&self.url_for(role)).await.unwrap()
    }

    async fn two_org_table(&self, t: &str) {
        self.owner
            .execute(&*format!("DROP TABLE IF EXISTS {t}"))
            .await
            .unwrap();
        self.owner
            .execute(&*format!(
                "CREATE TABLE {t} (org_id text not null, name text not null, ciphertext text not null,
                                   primary key (org_id, name))"
            ))
            .await
            .unwrap();
        self.owner
            .execute(&*format!(
                "INSERT INTO {t} VALUES ('org-a','github','org-a-github-token'),
                                        ('org-b','github','org-b-github-token')"
            ))
            .await
            .unwrap();
        self.owner
            .execute(&*format!(
                "GRANT SELECT, INSERT, UPDATE, DELETE ON {t} TO {APP}, {BYPASS}"
            ))
            .await
            .unwrap();
    }

    async fn drop(&self, t: &str) {
        let _ = self
            .owner
            .execute(&*format!("DROP TABLE IF EXISTS {t} CASCADE"))
            .await;
    }

    async fn done(self) {
        self.owner.close().await;
        self.admin.close().await;
    }
}

async fn visible(pool: &PgPool, t: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(&format!("SELECT count(*) FROM {t}"))
        .fetch_one(pool)
        .await
}

/// The policy the report recommends.
const FAIL_CLOSED: &str = "USING (org_id = nullif(current_setting('app.current_org', true), '')) \
     WITH CHECK (org_id = nullif(current_setting('app.current_org', true), ''))";

// ── 1. what makes RLS apply at all ─────────────────────────────────────────

/// `ENABLE` alone, with the table's **owner** asking. Not a superuser this
/// time — just the owner, which is what `db.rs:108` makes the application
/// today by running the migrations through its own pool.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn enable_without_force_is_inert_for_the_owner() {
    let Some(lab) = Lab::new().await else { return };
    let t = tag("enable");
    lab.two_org_table(&t).await;
    lab.owner
        .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("CREATE POLICY one_org ON {t} {FAIL_CLOSED}"))
        .await
        .unwrap();

    let is_super: bool =
        sqlx::query_scalar("SELECT usesuper FROM pg_user WHERE usename = current_user")
            .fetch_one(&lab.owner)
            .await
            .unwrap();
    // The owner, no org set.
    let seen = visible(&lab.owner, &t).await.unwrap();
    lab.drop(&t).await;
    lab.done().await;

    assert!(
        !is_super,
        "the owner role must not be superuser for this to measure anything"
    );
    assert_eq!(seen, 2, "ENABLE alone does not bind the owner");
    eprintln!("ENABLE, non-superuser OWNER, no org set: {seen} of 2 rows. RLS is inert.");
}

/// `FORCE` binds the owner. This is the one line missing from the handoff.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn force_binds_the_owner() {
    let Some(lab) = Lab::new().await else { return };
    let t = tag("force");
    lab.two_org_table(&t).await;
    lab.owner
        .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("CREATE POLICY one_org ON {t} {FAIL_CLOSED}"))
        .await
        .unwrap();

    let seen = visible(&lab.owner, &t).await.unwrap();
    lab.drop(&t).await;
    lab.done().await;
    assert_eq!(seen, 0);
    eprintln!("FORCE, non-superuser OWNER, no org set: {seen} of 2 rows. Fails closed.");
}

/// The application role: no ownership, no `BYPASSRLS`, no superuser. With no
/// org set it must see nothing — not everything, and not an error that a
/// handler swallows into an empty list.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn the_application_role_is_denied_by_default() {
    let Some(lab) = Lab::new().await else { return };
    let t = tag("deny");
    lab.two_org_table(&t).await;
    lab.owner
        .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("CREATE POLICY one_org ON {t} {FAIL_CLOSED}"))
        .await
        .unwrap();

    let unset = lab.pool_as(APP, None).await;
    let a = lab.pool_as(APP, Some("org-a")).await;
    let none = visible(&unset, &t).await.unwrap();
    let mine = visible(&a, &t).await.unwrap();
    unset.close().await;
    a.close().await;
    lab.drop(&t).await;
    lab.done().await;

    assert_eq!(none, 0, "no org set must be zero rows");
    assert_eq!(mine, 1, "org-a sees its own row");
    eprintln!("APP ROLE: no org → {none} rows; org-a → {mine} row. Deny by default holds.");
}

/// Two roles that walk straight through `FORCE`, for the record. Both are
/// easy to create by accident: `POSTGRES_USER` in the shipped compose file is
/// the bootstrap superuser, and `BYPASSRLS` is what somebody grants to make a
/// migration or a backup job work.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn superuser_and_bypassrls_both_walk_through_force() {
    let Some(lab) = Lab::new().await else { return };
    let t = tag("bypass");
    lab.two_org_table(&t).await;
    lab.owner
        .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("CREATE POLICY one_org ON {t} {FAIL_CLOSED}"))
        .await
        .unwrap();

    let su = visible(&lab.admin, &t).await.unwrap();
    let by = lab.pool_as(BYPASS, None).await;
    let byn = visible(&by, &t).await.unwrap();
    by.close().await;
    lab.drop(&t).await;
    lab.done().await;

    assert_eq!(su, 2);
    assert_eq!(byn, 2);
    eprintln!("SUPERUSER saw {su} of 2; BYPASSRLS saw {byn} of 2. Neither is bound by FORCE.");
}

// ── 2. fail closed versus fail open, side by side ──────────────────────────

/// Five policy bodies, one table, no org set. The first three deny; the last
/// two admit everything. Writing them next to each other is the point.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn the_policy_forms_that_fail_open() {
    let Some(lab) = Lab::new().await else { return };
    let forms: [(&str, &str); 5] = [
        ("strict        ", "org_id = current_setting('app.current_org')"),
        ("missing_ok    ", "org_id = current_setting('app.current_org', true)"),
        ("nullif + ok   ", "org_id = nullif(current_setting('app.current_org', true), '')"),
        ("coalesce-self ", "org_id = coalesce(current_setting('app.current_org', true), org_id)"),
        ("or-is-null    ", "current_setting('app.current_org', true) IS NULL OR org_id = current_setting('app.current_org', true)"),
    ];
    let mut report = Vec::new();
    for (name, body) in forms {
        let t = tag("form");
        lab.two_org_table(&t).await;
        // A row whose org is the empty string: a half-written migration, a
        // backfill that defaulted, a tenant deleted but its rows left behind.
        lab.owner
            .execute(&*format!(
                "INSERT INTO {t} VALUES ('', 'orphan', 'an-orphaned-row')"
            ))
            .await
            .unwrap();
        lab.owner
            .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
            .await
            .unwrap();
        lab.owner
            .execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY"))
            .await
            .unwrap();
        lab.owner
            .execute(&*format!("CREATE POLICY one_org ON {t} USING ({body})"))
            .await
            .unwrap();

        let unset = lab.pool_as(APP, None).await;
        let unset_seen = visible(&unset, &t)
            .await
            .map_err(|e| e.to_string().lines().next().unwrap_or("error").to_string());
        unset.close().await;

        // And the case the empty string creates.
        let empty = PgPoolOptions::new()
            .max_connections(1)
            .after_connect(|conn, _| {
                Box::pin(async move {
                    conn.execute("SELECT set_config('app.current_org', '', false)")
                        .await?;
                    Ok(())
                })
            })
            .connect(&lab.url_for(APP))
            .await
            .unwrap();
        let empty_seen = visible(&empty, &t)
            .await
            .map_err(|e| e.to_string().lines().next().unwrap_or("error").to_string());
        empty.close().await;
        lab.drop(&t).await;
        report.push((name, unset_seen, empty_seen));
    }
    lab.done().await;

    eprintln!("POLICY FORMS, 3 rows in the table (org-a, org-b, and one with org_id = ''):");
    for (name, unset, empty) in &report {
        let f = |r: &Result<i64, String>| match r {
            Ok(n) => format!("{n} rows"),
            Err(e) => format!("ERROR: {e}"),
        };
        eprintln!(
            "  {name} | GUC never set: {:<40} | GUC = '': {}",
            f(unset),
            f(empty)
        );
    }
    // The two that fail open.
    assert_eq!(
        report[3].1.as_ref().ok(),
        Some(&3),
        "coalesce-self admits everything"
    );
    assert_eq!(
        report[4].1.as_ref().ok(),
        Some(&3),
        "or-is-null admits everything"
    );
    // The one to write.
    assert_eq!(report[2].1.as_ref().ok(), Some(&0));
    assert_eq!(report[2].2.as_ref().ok(), Some(&0));
}

// ── 3. writes ──────────────────────────────────────────────────────────────

/// `USING` with no `WITH CHECK` on a `FOR ALL` policy: Postgres reuses `USING`
/// as the check, so the cross-tenant insert is refused. Written down because
/// it is not obvious and because the *separate* `FOR SELECT` / `FOR INSERT`
/// form below behaves differently.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn with_check_blocks_writing_into_another_org() {
    let Some(lab) = Lab::new().await else { return };
    let mut out = Vec::new();

    for (name, policy) in [
        (
            "FOR ALL USING only          ",
            "USING (org_id = nullif(current_setting('app.current_org', true), ''))".to_string(),
        ),
        ("FOR ALL USING + WITH CHECK  ", FAIL_CLOSED.to_string()),
        (
            "split, FOR INSERT WITH CHECK (true)",
            "USING (org_id = nullif(current_setting('app.current_org', true), ''))".to_string(),
        ),
    ] {
        let t = tag("write");
        lab.two_org_table(&t).await;
        lab.owner
            .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
            .await
            .unwrap();
        lab.owner
            .execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY"))
            .await
            .unwrap();
        if name.starts_with("split") {
            lab.owner
                .execute(&*format!(
                    "CREATE POLICY rd ON {t} FOR SELECT USING (org_id = nullif(current_setting('app.current_org', true), ''))"
                ))
                .await
                .unwrap();
            lab.owner
                .execute(&*format!(
                    "CREATE POLICY wr ON {t} FOR INSERT WITH CHECK (true)"
                ))
                .await
                .unwrap();
        } else {
            lab.owner
                .execute(&*format!("CREATE POLICY one_org ON {t} {policy}"))
                .await
                .unwrap();
        }

        let a = lab.pool_as(APP, Some("org-a")).await;
        let ins = sqlx::query(&format!(
            "INSERT INTO {t} VALUES ('org-b', 'planted', 'org-a-wrote-this')"
        ))
        .execute(&a)
        .await;
        // And the update that moves a row out of its org.
        let upd = sqlx::query(&format!(
            "UPDATE {t} SET org_id = 'org-b' WHERE org_id = 'org-a'"
        ))
        .execute(&a)
        .await;
        a.close().await;
        // What actually landed, seen by the owner with the policy off.
        lab.owner
            .execute(&*format!("ALTER TABLE {t} NO FORCE ROW LEVEL SECURITY"))
            .await
            .unwrap();
        let planted: i64 = sqlx::query_scalar(&format!(
            "SELECT count(*) FROM {t} WHERE ciphertext LIKE 'org-a-wrote%'"
        ))
        .fetch_one(&lab.owner)
        .await
        .unwrap();
        lab.drop(&t).await;
        out.push((
            name.to_string(),
            ins.map(|_| ()).map_err(|e| short(&e)),
            upd.map(|r| r.rows_affected()).map_err(|e| short(&e)),
            planted,
        ));
    }
    lab.done().await;

    eprintln!("WRITES AS org-a, TARGETING org-b:");
    for (name, ins, upd, planted) in &out {
        eprintln!(
            "  {name:<36} INSERT: {:<30} UPDATE→org-b: {:<28} rows planted: {planted}",
            match ins {
                Ok(()) => "ACCEPTED".into(),
                Err(e) => format!("refused ({e})"),
            },
            match upd {
                Ok(n) => format!("{n} rows moved"),
                Err(e) => format!("refused ({e})"),
            },
        );
    }
    assert_eq!(
        out[0].3, 0,
        "FOR ALL USING-only should reuse USING as the check"
    );
    assert_eq!(out[1].3, 0, "USING + WITH CHECK must refuse");
    assert_eq!(
        out[2].3, 1,
        "a separate FOR INSERT WITH CHECK (true) lets org-a plant a row in org-b"
    );
}

fn short(e: &sqlx::Error) -> String {
    e.to_string()
        .lines()
        .next()
        .unwrap_or("error")
        .trim()
        .to_string()
}

// ── 4. the channels RLS does not close ─────────────────────────────────────

/// **A unique index that does not carry `org_id` leaks existence.** The
/// constraint is checked before the policy, and the error names the colliding
/// value. `settings (key)` is exactly this shape today, and so is
/// `secrets (scope, name, owner)`.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_unique_violation_confirms_a_row_the_policy_hides() {
    let Some(lab) = Lab::new().await else { return };
    let t = tag("unique");
    lab.owner
        .execute(&*format!(
            "CREATE TABLE {t} (org_id text not null, slug text not null unique, body text)"
        ))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!(
            "INSERT INTO {t} VALUES ('org-b', 'acme-production', 'org-b row')"
        ))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("CREATE POLICY one_org ON {t} {FAIL_CLOSED}"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("GRANT SELECT, INSERT ON {t} TO {APP}"))
        .await
        .unwrap();

    let a = lab.pool_as(APP, Some("org-a")).await;
    let can_see = visible(&a, &t).await.unwrap();
    let err = sqlx::query(&format!(
        "INSERT INTO {t} VALUES ('org-a', 'acme-production', 'org-a row')"
    ))
    .execute(&a)
    .await
    .expect_err("a unique violation");
    a.close().await;
    lab.drop(&t).await;

    assert_eq!(can_see, 0, "org-a cannot read org-b's row");
    let db = err.as_database_error().expect("a database error");
    let pg = db.downcast_ref::<sqlx::postgres::PgDatabaseError>();
    eprintln!(
        "UNIQUE LEAK: org-a sees {can_see} rows of that table.\n             code    {}\n    message {}\n    detail  {}\n    constraint {}",
        pg.code(),
        pg.message(),
        pg.detail().unwrap_or("(suppressed)"),
        pg.constraint().unwrap_or("-"),
    );
    assert_eq!(
        pg.code(),
        "23505",
        "a unique violation is a yes/no oracle on the hidden row"
    );

    // Is the missing DETAIL a property of RLS, or just of this error? Same
    // table, same role, policy off.
    let t2 = tag("uniqueopen");
    lab.owner
        .execute(&*format!(
            "CREATE TABLE {t2} (org_id text not null, slug text not null unique, body text)"
        ))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!(
            "INSERT INTO {t2} VALUES ('org-b', 'acme-production', 'org-b row')"
        ))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("GRANT SELECT, INSERT ON {t2} TO {APP}"))
        .await
        .unwrap();
    let a2 = lab.pool_as(APP, Some("org-a")).await;
    let err2 = sqlx::query(&format!(
        "INSERT INTO {t2} VALUES ('org-a', 'acme-production', 'x')"
    ))
    .execute(&a2)
    .await
    .expect_err("a unique violation");
    a2.close().await;
    let pg2 = err2
        .as_database_error()
        .unwrap()
        .downcast_ref::<sqlx::postgres::PgDatabaseError>();
    eprintln!(
        "    same table with NO policy: detail  {}",
        pg2.detail().unwrap_or("(suppressed)")
    );
    lab.drop(&t2).await;
    assert!(
        pg2.detail().is_some_and(|d| d.contains("acme-production")),
        "with no policy the detail quotes the value; with one, Postgres suppresses it"
    );
    lab.done().await;
}

/// The same index with `org_id` in it: no collision, no signal.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_unique_index_that_carries_org_id_leaks_nothing() {
    let Some(lab) = Lab::new().await else { return };
    let t = tag("uniqueorg");
    lab.owner
        .execute(&*format!(
            "CREATE TABLE {t} (org_id text not null, slug text not null, body text, unique (org_id, slug))"
        ))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!(
            "INSERT INTO {t} VALUES ('org-b', 'acme-production', 'org-b row')"
        ))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("CREATE POLICY one_org ON {t} {FAIL_CLOSED}"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("GRANT SELECT, INSERT ON {t} TO {APP}"))
        .await
        .unwrap();

    let a = lab.pool_as(APP, Some("org-a")).await;
    let ok = sqlx::query(&format!(
        "INSERT INTO {t} VALUES ('org-a', 'acme-production', 'org-a row')"
    ))
    .execute(&a)
    .await;
    a.close().await;
    lab.drop(&t).await;
    lab.done().await;
    assert!(ok.is_ok());
    eprintln!("UNIQUE (org_id, slug): the same slug inserts cleanly. No channel.");
}

/// **Foreign keys bypass row security by design**, so a child row can point at
/// a parent the policy hides — which both confirms the parent exists and
/// creates a cross-tenant link the application will later follow.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_foreign_key_reaches_across_the_tenant_boundary() {
    let Some(lab) = Lab::new().await else { return };
    let p = tag("fkparent");
    let c = tag("fkchild");
    lab.owner
        .execute(&*format!(
            "CREATE TABLE {p} (id text primary key, org_id text not null)"
        ))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!(
            "CREATE TABLE {c} (id text primary key, org_id text not null, parent text not null references {p}(id))"
        ))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!(
            "INSERT INTO {p} VALUES ('w_orgb_secret', 'org-b')"
        ))
        .await
        .unwrap();
    for t in [&p, &c] {
        lab.owner
            .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
            .await
            .unwrap();
        lab.owner
            .execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY"))
            .await
            .unwrap();
        lab.owner
            .execute(&*format!("CREATE POLICY one_org ON {t} {FAIL_CLOSED}"))
            .await
            .unwrap();
        lab.owner
            .execute(&*format!("GRANT SELECT, INSERT, DELETE ON {t} TO {APP}"))
            .await
            .unwrap();
    }

    let a = lab.pool_as(APP, Some("org-a")).await;
    let can_see = visible(&a, &p).await.unwrap();
    let hit = sqlx::query(&format!(
        "INSERT INTO {c} VALUES ('c1', 'org-a', 'w_orgb_secret')"
    ))
    .execute(&a)
    .await;
    let miss = sqlx::query(&format!(
        "INSERT INTO {c} VALUES ('c2', 'org-a', 'w_does_not_exist')"
    ))
    .execute(&a)
    .await;
    a.close().await;
    let hit_ok = hit.is_ok();
    let miss_err = miss.as_ref().err().map(short);
    lab.drop(&c).await;
    lab.drop(&p).await;
    lab.done().await;

    assert_eq!(can_see, 0, "org-a cannot read org-b's parent row");
    assert!(hit_ok, "but it can reference it");
    eprintln!(
        "FK ORACLE: org-a sees {can_see} parent rows. Referencing org-b's id: {}. \
         Referencing an id that does not exist: {}",
        if hit_ok { "ACCEPTED" } else { "refused" },
        miss_err.unwrap_or_else(|| "accepted".into())
    );
}

/// **A view bypasses the RLS of the tables under it** unless it is created
/// `WITH (security_invoker = true)`. `directory_access` in
/// `20260929120000_people_teams_and_paths.sql` is a view over `grants`,
/// `users`, `teams` and `team_members`, and `access.rs` joins it in every
/// authorisation predicate in the product.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_view_bypasses_the_policies_of_its_tables() {
    let Some(lab) = Lab::new().await else { return };
    let mut out = Vec::new();

    for forced in [false, true] {
        let t = tag("viewbase");
        lab.two_org_table(&t).await;
        lab.owner
            .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
            .await
            .unwrap();
        if forced {
            lab.owner
                .execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY"))
                .await
                .unwrap();
        }
        lab.owner
            .execute(&*format!("CREATE POLICY one_org ON {t} {FAIL_CLOSED}"))
            .await
            .unwrap();

        let plain = format!("{t}_v_plain");
        let inv = format!("{t}_v_invoker");
        lab.owner
            .execute(&*format!("CREATE VIEW {plain} AS SELECT * FROM {t}"))
            .await
            .unwrap();
        lab.owner
            .execute(&*format!(
                "CREATE VIEW {inv} WITH (security_invoker = true) AS SELECT * FROM {t}"
            ))
            .await
            .unwrap();
        for v in [&plain, &inv] {
            lab.owner
                .execute(&*format!("GRANT SELECT ON {v} TO {APP}"))
                .await
                .unwrap();
        }

        let a = lab.pool_as(APP, Some("org-a")).await;
        let direct = visible(&a, &t).await.unwrap();
        let through_plain = visible(&a, &plain).await.unwrap();
        let through_invoker = visible(&a, &inv).await.unwrap();
        a.close().await;
        let _ = lab
            .owner
            .execute(&*format!("DROP VIEW {plain}, {inv}"))
            .await;
        lab.drop(&t).await;
        out.push((forced, direct, through_plain, through_invoker));
    }
    lab.done().await;

    eprintln!(
        "A VIEW OWNED BY THE TABLE OWNER, READ BY THE APP ROLE AS org-a (2 rows in the table):"
    );
    for (forced, direct, plain, inv) in &out {
        eprintln!(
            "  {:<18} direct {direct} | plain view {plain} | security_invoker view {inv}",
            if *forced {
                "ENABLE + FORCE"
            } else {
                "ENABLE only"
            }
        );
    }
    // Without FORCE the view runs as the owner, who is exempt, and hands over
    // every org. With FORCE the owner is bound too — and because the policy
    // keys on a session GUC rather than on `current_user`, the view sees
    // exactly what the caller should.
    assert_eq!(out[0].2, 2, "ENABLE-only: the view hands over both orgs");
    assert_eq!(
        out[0].1, 1,
        "ENABLE-only still binds the app role, which does not own the table"
    );
    assert_eq!(out[1].2, 1, "FORCE: the view is bound by the policy too");
    assert_eq!(out[1].1, 1);
}

/// A table added by a later migration with nobody remembering to enable RLS.
/// And the one query that catches it, which is what a test should assert.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_table_nobody_enabled_rls_on_is_wide_open() {
    let Some(lab) = Lab::new().await else { return };
    let t = tag("forgot");
    lab.two_org_table(&t).await;
    // No ALTER TABLE ... ENABLE. This is the whole test.

    let a = lab.pool_as(APP, Some("org-a")).await;
    let seen = visible(&a, &t).await.unwrap();
    a.close().await;

    let unguarded: Vec<String> = sqlx::query(
        "SELECT c.relname FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
          WHERE n.nspname = 'public' AND c.relkind = 'r'
            AND c.relname LIKE 'rp_forgot%'
            AND NOT (c.relrowsecurity AND c.relforcerowsecurity)",
    )
    .fetch_all(&lab.owner)
    .await
    .unwrap()
    .iter()
    .map(|r| r.get::<String, _>("relname"))
    .collect();

    lab.drop(&t).await;
    lab.done().await;
    assert_eq!(seen, 2);
    assert_eq!(unguarded.len(), 1);
    eprintln!(
        "A TABLE WITH NO POLICY: org-a saw {seen} of 2 rows. \
         The catalogue query names it: {unguarded:?}"
    );
}

/// What the application role cannot do, which is the other half of the
/// arrangement: it must not be able to turn the policy off.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn the_application_role_cannot_disarm_the_policy() {
    let Some(lab) = Lab::new().await else { return };
    let t = tag("disarm");
    lab.two_org_table(&t).await;
    lab.owner
        .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("CREATE POLICY one_org ON {t} {FAIL_CLOSED}"))
        .await
        .unwrap();

    // Production must not grant the application role CREATE on the schema.
    lab.admin
        .execute(&*format!("REVOKE CREATE ON SCHEMA public FROM {APP}"))
        .await
        .unwrap();

    let a = lab.pool_as(APP, Some("org-a")).await;
    let attempts = [
        format!("ALTER TABLE {t} DISABLE ROW LEVEL SECURITY"),
        format!("ALTER TABLE {t} NO FORCE ROW LEVEL SECURITY"),
        format!("DROP POLICY one_org ON {t}"),
        format!("CREATE POLICY mine ON {t} USING (true)"),
        format!("ALTER TABLE {t} OWNER TO {APP}"),
        format!("CREATE TABLE {t}_mine (x int)"),
        format!("TRUNCATE {t}"),
    ];
    let mut results = Vec::new();
    for sql in &attempts {
        let r = a.execute(sql.as_str()).await;
        results.push((sql.clone(), r.err().map(|e| short(&e))));
    }
    a.close().await;
    let _ = lab
        .owner
        .execute(&*format!("DROP TABLE IF EXISTS {t}_mine"))
        .await;
    lab.drop(&t).await;
    lab.done().await;

    eprintln!("WHAT THE APPLICATION ROLE CANNOT DO:");
    for (sql, err) in &results {
        eprintln!(
            "  {:<50} {}",
            sql.split(" rp_").next().unwrap_or(sql),
            err.clone().unwrap_or_else(|| "ACCEPTED".into())
        );
    }
    assert!(
        results[5].1.is_some(),
        "CREATE TABLE must be refused once CREATE on the schema is revoked"
    );
    assert!(results[0].1.is_some(), "DISABLE must be refused");
    assert!(results[2].1.is_some(), "DROP POLICY must be refused");
    assert!(results[6].1.is_some(), "TRUNCATE must be refused");
}

/// The grants the owner has to issue, and the default privileges that keep
/// them true for tables a later migration adds.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn default_privileges_cover_tables_added_later() {
    let Some(lab) = Lab::new().await else { return };
    lab.owner
        .execute(&*format!(
            "ALTER DEFAULT PRIVILEGES FOR ROLE {OWNER} IN SCHEMA public \
             GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO {APP}"
        ))
        .await
        .unwrap();
    let t = tag("later");
    lab.owner
        .execute(&*format!("CREATE TABLE {t} (org_id text not null, x int)"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("INSERT INTO {t} VALUES ('org-a', 1)"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("CREATE POLICY one_org ON {t} {FAIL_CLOSED}"))
        .await
        .unwrap();

    let a = lab.pool_as(APP, Some("org-a")).await;
    let seen = visible(&a, &t).await;
    a.close().await;
    lab.owner
        .execute(&*format!(
            "ALTER DEFAULT PRIVILEGES FOR ROLE {OWNER} IN SCHEMA public \
             REVOKE SELECT, INSERT, UPDATE, DELETE ON TABLES FROM {APP}"
        ))
        .await
        .unwrap();
    lab.drop(&t).await;
    lab.done().await;
    assert_eq!(seen.unwrap(), 1);
    eprintln!("ALTER DEFAULT PRIVILEGES: a table created afterwards was readable by the app role without a new GRANT.");
}

/// A sequence is not a table and carries no policy. Firetower has one —
/// `session_number_seq` — and under row-per-tenant every organisation's
/// session numbers come out of it, so the numbers are globally increasing and
/// each tenant can see roughly how much work every other tenant is doing.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_shared_sequence_counts_across_tenants() {
    let Some(lab) = Lab::new().await else { return };
    let s = tag("seq");
    lab.owner
        .execute(&*format!("CREATE SEQUENCE {s}"))
        .await
        .unwrap();
    lab.owner
        .execute(&*format!("GRANT USAGE ON SEQUENCE {s} TO {APP}"))
        .await
        .unwrap();

    let a = lab.pool_as(APP, Some("org-a")).await;
    let b = lab.pool_as(APP, Some("org-b")).await;
    let a1: i64 = sqlx::query_scalar(&format!("SELECT nextval('{s}')"))
        .fetch_one(&a)
        .await
        .unwrap();
    for _ in 0..9 {
        let _: i64 = sqlx::query_scalar(&format!("SELECT nextval('{s}')"))
            .fetch_one(&b)
            .await
            .unwrap();
    }
    let a2: i64 = sqlx::query_scalar(&format!("SELECT nextval('{s}')"))
        .fetch_one(&a)
        .await
        .unwrap();
    a.close().await;
    b.close().await;
    let _ = lab.owner.execute(&*format!("DROP SEQUENCE {s}")).await;
    lab.done().await;

    assert_eq!(a2 - a1, 10);
    eprintln!(
        "SHARED SEQUENCE: org-a drew {a1} then {a2}. The gap of {} is exactly what org-b did in between.",
        a2 - a1
    );
}
