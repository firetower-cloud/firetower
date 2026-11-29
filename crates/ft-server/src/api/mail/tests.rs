//! The mail routes, against a real database, a real router and a real SMTP
//! conversation.
//!
//! The handlers are called directly where the question is about the handler,
//! and through the assembled router where the question is about a *request* —
//! which is the whole of A4: a forged `Host` header is something only a real
//! request can carry, and the assertion is that carrying it changes nothing
//! about the message that arrives.

use super::*;
use crate::mail::sink::Sink;
use std::sync::Arc;

struct Fixture {
    state: AppState,
    /// The signed-in administrator.
    admin: Principal,
    /// A signed-in member, for the refusals.
    member: Principal,
}

async fn fixture() -> Fixture {
    let db = crate::db::Db::open_for_test().await.unwrap();
    let accounts = crate::accounts::Accounts::new(db.pool().clone());
    let admin_user = accounts
        .create_first_admin("dan", "first-password")
        .await
        .unwrap();
    let admin_user = accounts
        .set_email(&admin_user.id, "dan@westlabs.com")
        .await
        .unwrap();
    let (member_user, _temporary) = accounts
        .create_user(&admin_user.org_id, "ana", "ana@westlabs.com", "member")
        .await
        .unwrap();

    let vault = Arc::new(crate::vault::Vault::new(
        db.pool().clone(),
        crate::vault::crypto::RootKey::generate(),
    ));
    let names = crate::preview::Names::from_vault(&vault);
    let connections = crate::providers::Connections::opened(db.pool().clone())
        .await
        .unwrap();
    let fleet = crate::fleet::Fleet::new(db.clone());
    let state = AppState {
        skills: crate::skills::Skills::new(db.pool().clone()),
        roles: crate::roles::Roles::new(db.pool().clone()),
        agent_teams: crate::agent_teams::AgentTeams::new(db.pool().clone()),
        updates: crate::updates::Updates::new(db.pool().clone()),
        policy: crate::auth::Policy::open(db.pool().clone()),
        access: crate::access::Access::new(db.pool().clone()),
        connections,
        db,
        accounts,
        fleet,
        vault,
        names,
        key_source: "test".into(),
        deployment: crate::SELF_HOSTED,
        home: std::env::temp_dir(),
        pending: Default::default(),
        renewals: Default::default(),
        forwards: Default::default(),
        previews: Default::default(),
        mail: Default::default(),
        public_url: "http://localhost:3000".into(),
        api_url: "http://localhost:4400".into(),
    };

    Fixture {
        state,
        admin: Principal {
            subject: "dan".into(),
            via: crate::auth::Via::Session,
            user: Some(admin_user),
        },
        member: Principal {
            subject: "ana".into(),
            via: crate::auth::Via::Session,
            user: Some(member_user),
        },
    }
}

/// A relay on the sink's port, in the clear, as the pane would post it.
fn draft_for(sink: &Sink) -> SetMailSettings {
    SetMailSettings {
        host: Some("127.0.0.1".into()),
        port: Some(sink.port),
        security: Some(Security::None),
        username: Some("westlabs".into()),
        password: Some("hunter2".into()),
        from: Some("Westlabs Firetower <no-reply@westlabs.com>".into()),
        public_url: Some("https://ft-e1.tail9c2b.ts.net".into()),
    }
}

/* ── A2: no mail configured, said rather than failed ───────────────────── */

#[tokio::test]
async fn an_unconfigured_firetower_says_it_cannot_send_rather_than_erroring() {
    let f = fixture().await;

    let read = mail_settings(State(f.state.clone()), Extension(f.admin.clone()))
        .await
        .expect("reading the settings is not an error on a deployment with none");
    assert!(!read.available);
    assert_eq!(read.host, None);
    assert_eq!(read.from, None);
    assert!(!read.has_secret);
    assert!(read.locked.is_empty());
    assert_eq!(read.trouble, None);

    // And a test send is refused with something a person can act on rather
    // than a 500.
    let refused = send_test_mail(State(f.state.clone()), Extension(f.admin.clone()))
        .await
        .expect_err("there is nothing to send with");
    assert_eq!(refused.message, copy::CANNOT_SEND_YET);
}

/* ── A3: the secret is never read back ────────────────────────────────── */

#[tokio::test]
async fn the_api_answers_has_secret_and_never_the_secret() {
    let f = fixture().await;
    let sink = Sink::open().await;

    let saved = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(draft_for(&sink)),
    )
    .await
    .unwrap();
    assert!(saved.has_secret);

    // The whole response body, as the client receives it. The password is not
    // in it, and `MailSettings` has no field it could be in.
    let body = serde_json::to_string(&*saved).unwrap();
    assert!(body.contains("\"hasSecret\":true"), "{body}");
    assert!(!body.contains("hunter2"), "{body}");

    // Nor on a later read.
    let read = mail_settings(State(f.state.clone()), Extension(f.admin.clone()))
        .await
        .unwrap();
    assert!(!serde_json::to_string(&*read).unwrap().contains("hunter2"));

    // Saving again without the password keeps it, which is what the pane's
    // *Replace* control relies on.
    let again = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(SetMailSettings {
            password: None,
            ..draft_for(&sink)
        }),
    )
    .await
    .unwrap();
    assert!(again.has_secret);

    // And an empty one removes it.
    let cleared = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(SetMailSettings {
            password: Some(String::new()),
            ..draft_for(&sink)
        }),
    )
    .await
    .unwrap();
    assert!(!cleared.has_secret);
}

/* ── A5: the environment locks a field, and says which variable ────────── */

#[tokio::test]
async fn an_environment_value_locks_the_field_and_the_api_names_the_variable() {
    let mut f = fixture().await;
    f.state.mail = crate::mail::Env {
        smtp_url: Some("smtps://relay:envpass@smtp.postmarkapp.com:465".into()),
        from: Some("Westlabs Firetower <no-reply@westlabs.com>".into()),
        public_url: Some("https://acme.firetower.cloud".into()),
    };

    let read = mail_settings(State(f.state.clone()), Extension(f.admin.clone()))
        .await
        .unwrap();

    // Shown, with the values the container was started with, rather than
    // hidden — and the password still only ever says that there is one.
    assert!(read.available);
    // **Relied on with no test having run**, and saying so. A gate here would
    // boot a hosted instance with the code method unavailable and nobody
    // inside the product who could ever discharge it.
    assert_eq!(read.proven_by, Some(Proof::Environment));
    assert_eq!(read.host.as_deref(), Some("smtp.postmarkapp.com"));
    assert_eq!(read.port, Some(465));
    assert_eq!(read.security, Security::Tls);
    assert_eq!(read.username.as_deref(), Some("relay"));
    assert!(read.has_secret);
    assert_eq!(
        read.public_url.as_deref(),
        Some("https://acme.firetower.cloud")
    );
    assert!(!serde_json::to_string(&*read).unwrap().contains("envpass"));

    // Every field, with the variable that took it.
    let named = |field: Field| {
        read.locked
            .iter()
            .find(|l| l.field == field)
            .map(|l| l.by.clone())
    };
    for field in [
        Field::Host,
        Field::Port,
        Field::Security,
        Field::Username,
        Field::Secret,
    ] {
        assert_eq!(
            named(field).as_deref(),
            Some(crate::mail::SMTP_URL_ENV),
            "{field:?}"
        );
    }
    assert_eq!(
        named(Field::From).as_deref(),
        Some(crate::mail::MAIL_FROM_ENV)
    );
    assert_eq!(
        named(Field::PublicUrl).as_deref(),
        Some(crate::PUBLIC_URL_ENV)
    );
}

/// **In the handler, so a request that went round the pane is answered too.**
#[tokio::test]
async fn a_write_to_a_locked_field_is_refused_and_says_where_to_change_it() {
    let mut f = fixture().await;
    f.state.mail = crate::mail::Env {
        smtp_url: Some("smtps://relay:envpass@smtp.postmarkapp.com:465".into()),
        ..Default::default()
    };

    let cases: &[(SetMailSettings, &str, &str)] = &[
        (
            SetMailSettings {
                host: Some("mine.example.com".into()),
                ..Default::default()
            },
            "The server",
            crate::mail::SMTP_URL_ENV,
        ),
        (
            SetMailSettings {
                password: Some("mine".into()),
                ..Default::default()
            },
            "The password",
            crate::mail::SMTP_URL_ENV,
        ),
        (
            SetMailSettings {
                port: Some(2525),
                ..Default::default()
            },
            "The port",
            crate::mail::SMTP_URL_ENV,
        ),
    ];

    for (body, what, variable) in cases {
        let refused = set_mail_settings(
            State(f.state.clone()),
            Extension(f.admin.clone()),
            Json(SetMailSettings {
                host: body.host.clone(),
                port: body.port,
                security: body.security,
                username: body.username.clone(),
                password: body.password.clone(),
                from: body.from.clone(),
                public_url: body.public_url.clone(),
            }),
        )
        .await
        .expect_err("a locked field was written");
        assert!(matches!(refused.code, ErrorCode::InvalidRequest));
        assert_eq!(
            refused.message,
            copy::set_in_the_environment(what, variable)
        );
        assert!(!refused.message.contains("envpass"));
    }

    // A field the environment has *not* taken is still this administrator's.
    let saved = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(SetMailSettings {
            from: Some("Westlabs <no-reply@westlabs.com>".into()),
            public_url: Some("https://ft-e1.tail9c2b.ts.net".into()),
            ..Default::default()
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        saved.from.as_deref(),
        Some("Westlabs <no-reply@westlabs.com>")
    );
}

/// Saving an unlocked field leaves the locked ones' stored values alone.
///
/// **The case that is invisible while the variable is set.** A save writes the
/// whole row and the pane cannot send a locked field, so without the merge in
/// `set_mail_settings` every locked column would be overwritten with a default
/// — and the deployment would fall back to values nobody chose on the day the
/// variable came out of the environment.
#[tokio::test]
async fn saving_one_field_does_not_overwrite_what_the_environment_has_taken() {
    let mut f = fixture().await;

    // Configured in the pane first, with no environment in the way.
    let sink = Sink::open().await;
    let _saved = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(draft_for(&sink)),
    )
    .await
    .unwrap();
    let before = crate::mail::read(f.state.db.pool()).await.unwrap();

    // Then the container is restarted with the relay in its environment, and
    // somebody changes the one field that is still theirs.
    f.state.mail = crate::mail::Env {
        smtp_url: Some("smtps://relay:envpass@smtp.postmarkapp.com:465".into()),
        ..Default::default()
    };
    let _saved = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(SetMailSettings {
            from: Some("Westlabs <hello@westlabs.com>".into()),
            public_url: Some("https://ft-e1.tail9c2b.ts.net".into()),
            ..Default::default()
        }),
    )
    .await
    .unwrap();

    let after = crate::mail::read(f.state.db.pool()).await.unwrap();
    assert_eq!(after.host, before.host, "the stored host was overwritten");
    assert_eq!(after.port, before.port, "the stored port was overwritten");
    assert_eq!(
        after.security, before.security,
        "the stored encryption was overwritten"
    );
    assert_eq!(
        after.username, before.username,
        "the stored username was overwritten"
    );
    assert!(after.has_secret, "the stored password was dropped");
    // And the field that was theirs did change.
    assert_eq!(after.from.as_deref(), Some("Westlabs <hello@westlabs.com>"));
}

/// A relay url that is set and unreadable sends nothing, and says so.
#[tokio::test]
async fn an_unreadable_relay_url_is_reported_without_quoting_it() {
    let mut f = fixture().await;
    f.state.mail = crate::mail::Env {
        smtp_url: Some("user:hunter2@smtp.example.com".into()),
        ..Default::default()
    };

    let read = mail_settings(State(f.state.clone()), Extension(f.admin.clone()))
        .await
        .unwrap();
    assert!(!read.available);
    assert_eq!(read.trouble.as_deref(), Some(copy::UNREADABLE_SMTP_URL));
    assert!(!serde_json::to_string(&*read).unwrap().contains("hunter2"));
}

/* ── Validation, and who may call ──────────────────────────────────────── */

#[tokio::test]
async fn what_cannot_be_saved_says_why() {
    let f = fixture().await;
    let cases: &[(&str, SetMailSettings, &str)] = &[
        (
            "a From line that is not an address",
            SetMailSettings {
                host: Some("smtp.example.com".into()),
                from: Some("no-reply".into()),
                ..Default::default()
            },
            copy::NOT_A_FROM_ADDRESS,
        ),
        (
            "a public address that is not a web address",
            SetMailSettings {
                host: Some("smtp.example.com".into()),
                public_url: Some("acme.firetower.cloud".into()),
                ..Default::default()
            },
            copy::NOT_A_PUBLIC_ADDRESS,
        ),
        (
            "a credential with no server to send it to",
            SetMailSettings {
                username: Some("westlabs".into()),
                password: Some("hunter2".into()),
                ..Default::default()
            },
            copy::NEEDS_A_HOST,
        ),
        (
            "a port that is not a port",
            SetMailSettings {
                host: Some("smtp.example.com".into()),
                port: Some(0),
                ..Default::default()
            },
            copy::NEEDS_A_PORT,
        ),
    ];

    for (why, body, said) in cases {
        let refused = set_mail_settings(
            State(f.state.clone()),
            Extension(f.admin.clone()),
            Json(SetMailSettings {
                host: body.host.clone(),
                port: body.port,
                security: body.security,
                username: body.username.clone(),
                password: body.password.clone(),
                from: body.from.clone(),
                public_url: body.public_url.clone(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(refused.message, *said, "{why}");
    }
}

#[tokio::test]
async fn only_an_administrator_may_read_write_or_test() {
    let f = fixture().await;

    let read = mail_settings(State(f.state.clone()), Extension(f.member.clone()))
        .await
        .unwrap_err();
    assert!(matches!(read.code, ErrorCode::Forbidden));

    let wrote = set_mail_settings(
        State(f.state.clone()),
        Extension(f.member.clone()),
        Json(SetMailSettings::default()),
    )
    .await
    .unwrap_err();
    assert!(matches!(wrote.code, ErrorCode::Forbidden));
    assert_eq!(wrote.message, copy::ONLY_AN_ADMINISTRATOR_MAY_SET);

    let tested = send_test_mail(State(f.state.clone()), Extension(f.member.clone()))
        .await
        .unwrap_err();
    assert!(matches!(tested.code, ErrorCode::Forbidden));
    assert_eq!(tested.message, copy::ONLY_AN_ADMINISTRATOR_MAY_TEST);
}

#[tokio::test]
async fn a_test_needs_an_address_on_your_own_account() {
    let f = fixture().await;
    let sink = Sink::open().await;
    let _saved = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(draft_for(&sink)),
    )
    .await
    .unwrap();

    // The handler reads the address off the principal, which is what the gate
    // puts there — so this is the state a first administrator created from a
    // file is actually in, rather than a contrived row.
    let mut without = f.admin.clone();
    without.user.as_mut().unwrap().email = None;

    let refused = send_test_mail(State(f.state.clone()), Extension(without))
        .await
        .unwrap_err();
    assert_eq!(refused.message, copy::NO_ADDRESS_OF_YOUR_OWN);
    assert!(sink.delivered().is_empty());
}

/* ── A1: a test send delivers, or reports what the relay said ──────────── */

#[tokio::test]
async fn a_test_send_delivers_and_names_where_it_went() {
    let f = fixture().await;
    let sink = Sink::open().await;
    let _saved = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(draft_for(&sink)),
    )
    .await
    .unwrap();

    let sent = send_test_mail(State(f.state.clone()), Extension(f.admin.clone()))
        .await
        .unwrap();
    assert_eq!(sent.to, "dan@westlabs.com");

    let delivered = sink.only();
    assert_eq!(delivered.rcpt_to, vec!["dan@westlabs.com".to_string()]);
    assert_eq!(delivered.mail_from, "no-reply@westlabs.com");
    assert!(delivered.carries("https://ft-e1.tail9c2b.ts.net"));
    assert!(!delivered.carries("hunter2"));
}

/// **The gate, as the pane walks into it.**
///
/// Saving a relay does not make the code method offerable. Pressing *Send a
/// test* and having it get through does — which turns a configured, broken
/// relay from an organisation locked out into a button two inches away.
#[tokio::test]
async fn a_saved_relay_becomes_offerable_only_once_a_test_gets_through() {
    let f = fixture().await;
    let sink = Sink::open().await;

    let saved = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(draft_for(&sink)),
    )
    .await
    .unwrap();
    // Everything filled in, and nothing relying on it yet.
    assert_eq!(saved.host.as_deref(), Some("127.0.0.1"));
    assert_eq!(saved.proven_by, None);
    assert!(!saved.available);

    let _sent = send_test_mail(State(f.state.clone()), Extension(f.admin.clone()))
        .await
        .expect("a test send runs on an unproven relay — that is what proves it");

    let read = mail_settings(State(f.state.clone()), Extension(f.admin.clone()))
        .await
        .unwrap();
    // And it says *why*, which is what makes the state legible rather than
    // silently true.
    assert_eq!(read.proven_by, Some(Proof::Test));
    assert!(read.available);
}

/// A failed test proves nothing, and the settings stay unrelied on.
///
/// Which is what the pane's *Nothing was saved as working. Signing in with a
/// code stays unavailable until a test gets through.* says.
#[tokio::test]
async fn a_refused_test_leaves_the_relay_unproven() {
    let f = fixture().await;
    let sink = Sink::refusing("535 5.7.8 Error: authentication failed").await;
    let _saved = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(draft_for(&sink)),
    )
    .await
    .unwrap();

    let _refused = send_test_mail(State(f.state.clone()), Extension(f.admin.clone()))
        .await
        .unwrap_err();

    let read = mail_settings(State(f.state.clone()), Extension(f.admin.clone()))
        .await
        .unwrap();
    assert_eq!(read.proven_by, None);
    assert!(!read.available);
}

/// And editing a proven relay through the route puts it back to unproven.
#[tokio::test]
async fn changing_a_setting_through_the_route_clears_the_proof() {
    let f = fixture().await;
    let sink = Sink::open().await;
    let _saved = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(draft_for(&sink)),
    )
    .await
    .unwrap();
    let _sent = send_test_mail(State(f.state.clone()), Extension(f.admin.clone()))
        .await
        .unwrap();
    assert_eq!(
        mail_settings(State(f.state.clone()), Extension(f.admin.clone()))
            .await
            .unwrap()
            .proven_by,
        Some(Proof::Test)
    );

    let edited = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(SetMailSettings {
            from: Some("Westlabs <hello@westlabs.com>".into()),
            ..draft_for(&sink)
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        edited.proven_by, None,
        "a changed From address kept the proof"
    );
    assert!(!edited.available);
}

#[tokio::test]
async fn a_refused_test_send_reports_the_relays_own_answer() {
    let f = fixture().await;
    let said = "535 5.7.8 Error: authentication failed";
    let sink = Sink::refusing(said).await;
    let _saved = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(draft_for(&sink)),
    )
    .await
    .unwrap();

    let refused = send_test_mail(State(f.state.clone()), Extension(f.admin.clone()))
        .await
        .unwrap_err();
    // `ActionFailed`: the relay was reached and said no. Not a 401, which the
    // interface reads as a session that has ended.
    assert!(matches!(refused.code, ErrorCode::ActionFailed));
    assert!(
        refused.message.contains("authentication failed") || refused.message.contains("5.7.8"),
        "the relay's own answer was lost: {}",
        refused.message
    );
    assert!(!refused.message.contains("hunter2"), "{}", refused.message);
}

/* ── A4: a forged Host header changes nothing ─────────────────────────── */

/// **Through the router, with a header a request can actually carry.**
///
/// The handler-level half of this is in `mail.rs`: every link is built from
/// `mail::Origin`, which no request can construct. This is the other half, and
/// it is the one the finding is about — a real request, with `Host` and
/// `X-Forwarded-Host` set to somebody else's server, and the assertion that
/// the message which arrives carries the configured address and not theirs.
#[tokio::test]
async fn a_forged_host_header_changes_nothing_about_a_delivered_link() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    let f = fixture().await;
    let sink = Sink::open().await;
    let _saved = set_mail_settings(
        State(f.state.clone()),
        Extension(f.admin.clone()),
        Json(draft_for(&sink)),
    )
    .await
    .unwrap();

    // The router as it is assembled, with the principal put in by hand where
    // the gate would put it — the gate is not what this is about.
    let (router, _) = crate::api::router()
        .with_state(f.state.clone())
        .split_for_parts();
    let principal = f.admin.clone();
    let app = router.layer(axum::middleware::from_fn(
        move |mut req: Request<Body>, next: axum::middleware::Next| {
            let principal = principal.clone();
            async move {
                req.extensions_mut().insert(principal);
                next.run(req).await
            }
        },
    ));

    let forged = Request::builder()
        .method("POST")
        .uri("/api/v1/mail/test")
        .header("host", "evil.example.com")
        .header("x-forwarded-host", "evil.example.com")
        .header("x-forwarded-proto", "http")
        .header("origin", "https://evil.example.com")
        .body(Body::empty())
        .unwrap();

    let answered = app.oneshot(forged).await.unwrap();
    assert_eq!(answered.status(), StatusCode::OK);

    let delivered = sink.only();
    assert!(
        delivered.carries("https://ft-e1.tail9c2b.ts.net"),
        "the configured address is missing from the message"
    );
    assert!(
        !delivered.carries("evil.example.com"),
        "a forged header reached a delivered message"
    );
}

/* ── The seam between mail and policy ──────────────────────────────────────

These are the assertions that were missing when the merged tree shipped a
door offering a code it could never send. Both branches were tested and
both passed: T1 proved `mail::available` answers correctly, T2 proved a way
in that cannot be completed is not advertised — and in between,
`Reachable::of` returned `mail: true` from a literal with T1's call sitting
in a comment beside it.

**Nothing failed, because every policy test supplied its own `Reachable`.**
A test that hands a function its input cannot notice that the production
caller never asks for it. So these drive the real predicate, through a real
`AppState`, and assert on what the **door** is told. */

/// The fixture's own policy is `Policy::open` — nothing is asked of anybody —
/// which answers `["open"]` before any of this is consulted. These tests are
/// about a deployment that *does* ask, so they put a real one on the same
/// database.
async fn asking(f: &Fixture) -> AppState {
    let mut state = f.state.clone();
    state.policy = crate::auth::policy::Policy::opened(
        crate::auth::policy::testing::signing_in(),
        f.state.db.pool().clone(),
    )
    .await
    .unwrap();
    state
}

/// With no relay, the sequence that needs one is not offered.
///
/// The harm this prevents is total rather than cosmetic: a door that asks for
/// a password and then a code that can never arrive, with nothing else in
/// `auth_modes`, locks every account out at once.
#[tokio::test]
async fn a_code_is_not_offered_on_a_deployment_that_cannot_send_one() {
    let f = fixture().await;
    let state = asking(&f).await;
    let sink = Sink::open().await;

    // Nothing configured: the predicate says no, and so does the door.
    assert!(!crate::auth::policy::Reachable::of(&state).await.mail);

    state
        .policy
        .apply(
            &crate::auth::policy::Change {
                permit: vec![crate::auth::Way::Password, crate::auth::Way::PasswordCode],
                ..Default::default()
            },
            None,
        )
        .await
        .unwrap();

    let there = crate::auth::policy::Reachable::of(&state).await;
    assert_eq!(
        state.policy.modes(&there).await,
        vec!["password"],
        "both are permitted; only one of them can be finished"
    );

    // Configured but never proved is still not available — a relay that looks
    // right and delivers nothing is the locked door this guards.
    let _ = set_mail_settings(
        State(state.clone()),
        Extension(f.admin.clone()),
        Json(draft_for(&sink)),
    )
    .await
    .unwrap();
    assert!(
        !crate::auth::policy::Reachable::of(&state).await.mail,
        "configured is not proved"
    );
    let there = crate::auth::policy::Reachable::of(&state).await;
    assert_eq!(state.policy.modes(&there).await, vec!["password"]);

    // A test send that gets through is what opens it.
    let _ = send_test_mail(State(state.clone()), Extension(f.admin.clone()))
        .await
        .expect("the sink takes it");
    assert!(crate::auth::policy::Reachable::of(&state).await.mail);

    let there = crate::auth::policy::Reachable::of(&state).await;
    assert_eq!(
        state.policy.modes(&there).await,
        vec!["password", "password+code"],
        "and now the door may offer the code"
    );
}

/// And the write path refuses to permit it, rather than accepting a policy
/// nobody could use.
///
/// QA drove exactly this: `{"ways":["password+code"]}` was accepted with no
/// relay configured, while `{"ways":["google"]}` was refused — one arm of the
/// same function checked and the other did not.
#[tokio::test]
async fn permitting_only_a_code_is_refused_while_there_is_no_way_to_send_one() {
    let f = fixture().await;
    let state = asking(&f).await;

    let refusal = crate::api::auth::change_sign_in_policy(
        State(state.clone()),
        Extension(f.admin.clone()),
        Json(crate::api::auth::ChangeSignInPolicy {
            permit: vec![crate::auth::Way::PasswordCode],
            forbid: vec![crate::auth::Way::Password, crate::auth::Way::Google],
            ..Default::default()
        }),
    )
    .await
    .expect_err("nobody could sign in");

    assert_eq!(
        refusal.message,
        "password+code needs a way to send mail. Permit a way that works, or set that up first."
    );
}

/// The start-up refusal, `spec.md` §2 A3.
///
/// A hosted deployment permits only sequences that need something it has not
/// got, so it is a locked door and says so at boot rather than at the first
/// sign-in attempt.
#[tokio::test]
async fn a_deployment_whose_every_way_needs_something_it_lacks_is_refused_at_boot() {
    let f = fixture().await;
    let hosted = crate::auth::policy::Policy::opened(
        crate::auth::policy::testing::permitting(&[
            crate::auth::Way::PasswordCode,
            crate::auth::Way::Google,
        ]),
        f.state.db.pool().clone(),
    )
    .await
    .unwrap();

    let there = crate::auth::policy::Reachable::of(&f.state).await;
    let blocked = hosted
        .locked_out(&there)
        .await
        .expect("no mail and no Google client leaves nothing");
    assert_eq!(
        blocked,
        vec![
            (crate::auth::Way::PasswordCode, crate::auth::Step::Code),
            (crate::auth::Way::Google, crate::auth::Step::Google),
        ]
    );

    // A self-hoster's default is not a locked door, which is the case this
    // check must never refuse.
    let plain = crate::auth::policy::Policy::opened(
        crate::auth::policy::testing::signing_in(),
        f.state.db.pool().clone(),
    )
    .await
    .unwrap();
    assert!(plain.locked_out(&there).await.is_none());
}
